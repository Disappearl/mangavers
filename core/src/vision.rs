//! Поиск баблов, реплик и звуков на странице.

use crate::mask::{window, Mask};
use crate::models::Net;
use anyhow::Result;
use image::{imageops, imageops::FilterType, GrayImage, RgbImage};
use ndarray::Array4;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    /// Текст внутри бабла.
    Bubble,
    /// Текст без бабла: мысли, подписи.
    Free,
    /// Нарисованный звук.
    Sfx,
}

/// Место с текстом. Рамки — [x0, y0, x1, y1) в точках страницы.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Region {
    pub id: u32,
    pub kind: Kind,
    pub area: [i32; 4],
    pub text: [i32; 4],
    /// Рамка текста, как её увидел детектор: по ней ищутся буквы, она не расползается.
    #[serde(default)]
    pub base: [i32; 4],
    pub score: f32,
    /// Ровный фон: хватит заливки, сеть не нужна. Из файла главы не читаем: оценка прошлой версии могла быть другой.
    #[serde(skip_deserializing)]
    pub flat: bool,
    #[serde(skip_deserializing)]
    pub fill: [u8; 3],
    /// Форма бабла для вёрстки: левый и правый край через каждые `step` точек, начиная с `top`.
    pub top: i32,
    pub step: i32,
    pub spans: Vec<[i32; 2]>,
    #[serde(default)]
    pub cleaned: bool,
    /// Надпись на поле листа: реклама, номер страницы. None — ещё не смотрели.
    #[serde(default)]
    pub margin: Option<bool>,
    /// Место отключено: реплики сюда не ставятся.
    #[serde(default)]
    pub off: bool,
    /// Что написано на этом месте в оригинале. None — ещё не читали.
    #[serde(default)]
    pub words: Option<String>,
}

pub fn chw(img: &RgbImage) -> Array4<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let mut a = vec![0f32; 3 * w * h];
    for (i, px) in raw.chunks_exact(3).enumerate() {
        a[i] = px[0] as f32 / 255.0;
        a[w * h + i] = px[1] as f32 / 255.0;
        a[2 * w * h + i] = px[2] as f32 / 255.0;
    }
    Array4::from_shape_vec((1, 3, h, w), a).expect("размер совпадает")
}

/// Начала окон высотой `win` по длине `len` с нахлёстом не меньше `lap`.
fn starts(len: u32, win: u32, lap: u32) -> Vec<u32> {
    if len <= win {
        return vec![0];
    }
    let n = (len - win).div_ceil(win - lap).max(1);
    (0..=n).map(|i| ((len - win) as u64 * i as u64 / n as u64) as u32).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub label: i64,
    pub score: f32,
    pub b: [f32; 4],
}

fn area(b: &[f32; 4]) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

fn overlap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    area(&[a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])])
}

fn join(a: &[f32; 4], b: &[f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Рамки детектора. Длинные ленты режутся на куски, рамки с общих мест склеиваются.
pub fn find_boxes(net: &mut Net, img: &RgbImage, min: f32) -> Result<Vec<Found>> {
    let (w, h) = img.dimensions();
    let win = if h as f32 > w as f32 * 1.9 { (w as f32 * 1.45) as u32 } else { h };
    let lap = if win < h { win * 3 / 10 } else { 0 };
    let mut all: Vec<Found> = Vec::new();
    for y in starts(h, win, lap) {
        let part = imageops::crop_imm(img, 0, y, w, win).to_image();
        let small = imageops::resize(&part, 640, 640, FilterType::Triangle);
        let (lab, boxes, sc) = net.boxes(chw(&small), (w, win))?;
        for i in 0..lab.shape()[1] {
            let score = sc[[0, i]];
            if score < min {
                continue;
            }
            let b = [0, 1, 2, 3].map(|k| boxes[[0, i, k]]);
            all.push(Found {
                label: lab[[0, i]],
                score,
                b: [b[0].max(0.0), b[1].max(0.0) + y as f32, b[2].min(w as f32), b[3].min(win as f32) + y as f32],
            });
        }
    }
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut out: Vec<Found> = Vec::new();
    for f in all {
        // Один и тот же бабл из соседних кусков: рамки сильно перекрываются — объединяем.
        match out.iter_mut().find(|o| o.label == f.label && overlap(&o.b, &f.b) > 0.55 * area(&o.b).min(area(&f.b))) {
            Some(o) => o.b = if win < h { join(&o.b, &f.b) } else { o.b },
            None => out.push(f),
        }
    }
    Ok(out)
}

/// Карта букв: 0..255 — уверенность, что точка принадлежит букве.
pub fn letter_map(net: &mut Net, img: &RgbImage) -> Result<GrayImage> {
    let (w, h) = img.dimensions();
    let win = w.min(h);
    let lap = win / 6;
    let mut out = GrayImage::new(w, h);
    for y in starts(h, win, lap) {
        for x in starts(w, win, lap) {
            let part = imageops::crop_imm(img, x, y, win, win).to_image();
            let seg = net.letters(chw(&imageops::resize(&part, 1024, 1024, FilterType::Triangle)))?;
            let seg = GrayImage::from_fn(1024, 1024, |u, v| {
                image::Luma([(seg[[0, 0, v as usize, u as usize]].clamp(0.0, 1.0) * 255.0) as u8])
            });
            let seg = imageops::resize(&seg, win, win, FilterType::Triangle);
            for (u, v, p) in seg.enumerate_pixels() {
                let q = out.get_pixel_mut(x + u, y + v);
                q[0] = q[0].max(p[0]);
            }
        }
    }
    Ok(out)
}

/// Буквы внутри рамки, увереннее порога.
pub fn letters_in(map: &GrayImage, b: [f32; 4], min: u8) -> Mask {
    let mut m = window(b, map.width(), map.height());
    for y in 0..m.h {
        for x in 0..m.w {
            m.d[y * m.w + x] = (map.get_pixel((m.x + x as i32) as u32, (m.y + y as i32) as u32)[0] >= min) as u8;
        }
    }
    m
}

/// Собирает места с текстом: баблы, текст без бабла и звуки, которых детектор не назвал.
pub fn regions(img: &RgbImage, found: &[Found], map: &GrayImage) -> Vec<Region> {
    let (w, h) = img.dimensions();
    let page = [0.0, 0.0, w as f32, h as f32];
    let grow = |b: &[f32; 4], d: f32| [(b[0] - d).max(0.0), (b[1] - d).max(0.0), (b[2] + d).min(page[2]), (b[3] + d).min(page[3])];
    let bubbles: Vec<&Found> = found.iter().filter(|f| f.label == 0).collect();
    let mut texts: Vec<(Option<usize>, [f32; 4], f32)> = Vec::new();
    for t in found.iter().filter(|f| f.label != 0) {
        let home = bubbles
            .iter()
            .enumerate()
            .filter(|(_, b)| overlap(&b.b, &t.b) > 0.6 * area(&t.b))
            .min_by(|a, b| area(&a.1.b).total_cmp(&area(&b.1.b)))
            .map(|(i, _)| i);
        // Реплика из нескольких кусков в одном бабле — одна реплика.
        if let Some(o) = texts.iter_mut().find(|o| {
            (home.is_some() && o.0 == home) || (home.is_none() && o.0.is_none() && overlap(&o.1, &t.b) > 0.5 * area(&t.b).min(area(&o.1)))
        }) {
            o.1 = join(&o.1, &t.b);
            o.2 = o.2.max(t.score);
        } else {
            texts.push((home, t.b, t.score));
        }
    }

    let unit = w as f32 / 1000.0;
    let mut out: Vec<Region> = Vec::new();
    let mut taken: Vec<[f32; 4]> = Vec::new();
    for (home, text, score) in texts {
        let kind = if home.is_some() { Kind::Bubble } else { Kind::Free };
        let area = home.map(|i| join(&bubbles[i].b, &text)).unwrap_or(grow(&text, 6.0 * unit));
        taken.push(grow(&area, 4.0 * unit));
        out.push(region(0, kind, area, text, score));
    }

    // Звуки: пятна букв, не попавшие ни в одну реплику. Близкие пятна — одно слово.
    let (sw, sh) = ((w / 4).max(1), (h / 4).max(1));
    let small = imageops::resize(map, sw, sh, FilterType::Triangle);
    let mut m = Mask::new(0, 0, sw as usize, sh as usize);
    for (x, y, p) in small.enumerate_pixels() {
        let (px, py) = (x as f32 * 4.0, y as f32 * 4.0);
        if p[0] >= 90 && !taken.iter().any(|b| px >= b[0] && px < b[2] && py >= b[1] && py < b[3]) {
            m.d[(y * sw + x) as usize] = 1;
        }
    }
    let near = m.dilate((7.0 * unit).max(2.0) as i32);
    let (label, blobs) = near.blobs();
    let mut ink = vec![0usize; blobs.len() + 1];
    for (i, &l) in label.iter().enumerate() {
        ink[l as usize] += m.d[i] as usize;
    }
    let side = 34.0 * unit;
    for (i, b) in blobs.iter().enumerate() {
        let r = [b.x0 as f32 * 4.0, b.y0 as f32 * 4.0, b.x1 as f32 * 4.0, b.y1 as f32 * 4.0];
        let fits = (r[2] - r[0]).max(r[3] - r[1]) > side && (r[2] - r[0]).min(r[3] - r[1]) > side * 0.4;
        if fits && ink[i + 1] as f32 * 16.0 > side * side * 0.18 {
            let r = grow(&r, 0.0);
            out.push(region(0, Kind::Sfx, r, r, 0.5));
        }
    }

    for r in &mut out {
        crate::clean::study(img, map, r);
    }
    out
}

/// Оставляет звуки, в которых и вблизи видны буквы. На целой странице сеть принимает за буквы тени, волосы и узоры,
/// а на том же месте крупным планом — уже нет. `look` — карта букв вырезанного куска.
pub fn only_letters(img: &RgbImage, map: &GrayImage, regions: Vec<Region>, mut look: impl FnMut(&RgbImage) -> Result<GrayImage>) -> Result<Vec<Region>> {
    let (w, h) = img.dimensions();
    let mut out = Vec::new();
    for r in regions {
        if r.kind == Kind::Sfx {
            let b = r.base;
            let n = (((b[2] - b[0]).max(b[3] - b[1]) as f32 * 3.2) as u32).min(w).min(h);
            let at = |a: i32, z: i32, len: u32| ((a + z - n as i32) / 2).clamp(0, (len - n) as i32);
            let (x, y) = (at(b[0], b[2], w), at(b[1], b[3], h));
            let near = look(&imageops::crop_imm(img, x as u32, y as u32, n, n).to_image())?;
            let ink = letters_in(map, b.map(|v| v as f32), 90);
            let (mut far, mut close, mut all) = (0u64, 0u64, 0u64);
            for (i, _) in ink.d.iter().enumerate().filter(|(_, &v)| v != 0) {
                let (px, py) = (ink.x + (i % ink.w) as i32, ink.y + (i / ink.w) as i32);
                if let Some(p) = near.get_pixel_checked((px - x) as u32, (py - y) as u32) {
                    far += map.get_pixel(px as u32, py as u32)[0] as u64;
                    close += p[0] as u64;
                    all += 1;
                }
            }
            // shortcut: порог подобран на девяти страницах, мелкий бледный звук может пропасть; если теряются нужные — снизить.
            if far + 3 * close < 216 * all {
                continue;
            }
        }
        out.push(r);
    }
    Ok(out)
}

fn region(id: u32, kind: Kind, a: [f32; 4], t: [f32; 4], score: f32) -> Region {
    let int = |b: [f32; 4]| [b[0].floor() as i32, b[1].floor() as i32, b[2].ceil() as i32, b[3].ceil() as i32];
    Region { id, kind, area: int(a), text: int(t), base: int(t), score, flat: false, fill: [255; 3], top: 0, step: 1, spans: vec![], ..Default::default() }
}

/// Порядок чтения: ряды сверху вниз, в ряду справа налево (манга) или слева направо.
pub fn sort_reading(rs: &mut Vec<Region>, rtl: bool) {
    let mut left: Vec<Region> = std::mem::take(rs);
    left.sort_by_key(|r| r.text[1]);
    while !left.is_empty() {
        let top = left[0].text;
        let line = top[1] + (top[3] - top[1]) / 2;
        let (mut row, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|r| r.text[1] < line);
        row.sort_by_key(|r| if rtl { -(r.text[0] + r.text[2]) } else { r.text[0] + r.text[2] });
        rs.extend(row);
        left = rest;
    }
}

/// Раздаёт номера. Место, которое уже было на странице, сохраняет прежний: по номеру его помнят тексты и отмена.
/// Сохраняет и решение человека, отключить место или нет.
pub fn number(rs: &mut [Region], old: &[Region]) {
    let mut last = old.iter().map(|r| r.id).max().unwrap_or(0);
    let mut left: Vec<&Region> = old.iter().collect();
    let area = |b: [i32; 4]| (b[2] - b[0]).max(0) as i64 * (b[3] - b[1]).max(0) as i64;
    let common = |a: [i32; 4], b: [i32; 4]| area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]);
    for r in rs {
        let near = (0..left.len()).max_by_key(|&k| common(left[k].text, r.text)).filter(|&k| common(left[k].text, r.text) * 2 > area(left[k].text).max(area(r.text)));
        r.id = match near {
            Some(k) => {
                let o = left.swap_remove(k);
                // Само отключается только место на поле листа.
                if o.off != (o.margin == Some(true)) {
                    r.off = o.off;
                }
                o.id
            }
            None => {
                last += 1;
                last
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cover_the_whole_strip() {
        assert_eq!(starts(900, 1000, 300), [0]);
        let s = starts(17000, 1856, 556);
        assert_eq!(*s.last().unwrap(), 17000 - 1856);
        assert!(s.windows(2).all(|p| p[1] - p[0] <= 1856 - 556));
    }

    #[test]
    fn a_drawing_taken_for_a_sound_is_dropped() {
        let img = RgbImage::new(400, 300);
        // Издалека оба места похожи на буквы одинаково; вблизи — только правое, у самого края листа.
        let map = GrayImage::from_fn(400, 300, |x, y| image::Luma([if (120..180).contains(&y) && ((40..100).contains(&x) || x >= 340) { 150 } else { 0 }]));
        let at = |kind: Kind, x: f32| region(0, kind, [0.0; 4], [x, 120.0, x + 60.0, 180.0], 0.5);
        let all = vec![at(Kind::Sfx, 40.0), at(Kind::Bubble, 200.0), at(Kind::Sfx, 340.0)];
        let mut looks = 0;
        let left = only_letters(&img, &map, all, |c| {
            looks += 1;
            assert_eq!(c.dimensions(), (192, 192));
            Ok(GrayImage::from_fn(192, 192, |x, _| image::Luma([if looks == 2 && x >= 132 { 60 } else { 0 }])))
        });
        assert_eq!(left.unwrap().iter().map(|r| r.text[0]).collect::<Vec<_>>(), [200, 340]);
        assert_eq!(looks, 2);
    }

    #[test]
    fn manga_reads_right_to_left() {
        let at = |x: i32, y: i32| region(0, Kind::Bubble, [0.0; 4], [x as f32, y as f32, x as f32 + 50.0, y as f32 + 100.0], 1.0);
        let mut v = vec![at(100, 0), at(500, 20), at(300, 400)];
        sort_reading(&mut v, true);
        assert_eq!(v.iter().map(|r| r.text[0]).collect::<Vec<_>>(), [500, 100, 300]);
        sort_reading(&mut v, false);
        assert_eq!(v.iter().map(|r| r.text[0]).collect::<Vec<_>>(), [100, 500, 300]);
    }

    #[test]
    fn places_found_again_keep_their_numbers() {
        let at = |x: i32, y: i32| region(0, Kind::Bubble, [0.0; 4], [x as f32, y as f32, x as f32 + 50.0, y as f32 + 100.0], 1.0);
        let mut old = vec![at(500, 20), at(100, 0)];
        number(&mut old, &[]);
        assert_eq!(old.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
        // Второй раз порядок другой, одно место сдвинулось на пару точек, одно новое.
        let mut new = vec![at(102, 3), at(300, 400), at(500, 20)];
        number(&mut new, &old);
        assert_eq!(new.iter().map(|r| r.id).collect::<Vec<_>>(), [2, 3, 1]);

        // Решение человека сильнее нового поиска, а своё прежнее поиск меняет сам.
        for (margin, off, now, want) in [(false, true, false, true), (true, false, true, false), (true, true, false, false), (false, false, true, true)] {
            (old[0].margin, old[0].off, new[2].off) = (Some(margin), off, now);
            number(&mut new, &old);
            assert_eq!(new[2].off, want, "{margin} {off} {now}");
        }
    }

    #[test]
    fn an_old_background_guess_is_not_read_back() {
        let r = Region { flat: true, fill: [255; 3], id: 7, ..Default::default() };
        let r: Region = serde_json::from_value(serde_json::to_value(r).unwrap()).unwrap();
        assert_eq!((r.id, r.flat, r.fill), (7, false, [0; 3]));
    }
}
