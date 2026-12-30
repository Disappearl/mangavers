//! Поля страницы: всё, что напечатано за рамками кадров. Там живут реклама журнала и номера страниц.
//! Реплики туда не ставятся, а при клине надпись уходит вместе со своей плашкой и линейками.

use crate::mask::{Blob, Mask};
use crate::vision::{Kind, Region};
use image::RgbImage;

/// Насколько точка должна отличаться от бумаги, чтобы считаться краской.
const INK: i32 = 40;

pub struct Margin {
    pub paper: [u8; 3],
    /// Рамки кадров в точках страницы.
    pub panels: Vec<[i32; 4]>,
    w: usize,
    h: usize,
    label: Vec<u32>,
    blobs: Vec<Blob>,
}

/// Цвет бумаги по кромке листа. Рисунок уходит за край — полей нет.
fn paper(img: &RgbImage) -> Option<[u8; 3]> {
    let (w, h) = img.dimensions();
    let edge = (0..w).step_by(3).flat_map(|x| [(x, 2), (x, h - 3)]).chain((0..h).step_by(3).flat_map(|y| [(2, y), (w - 3, y)]));
    let seen: Vec<[u8; 3]> = edge.map(|(x, y)| img.get_pixel(x, y).0).collect();
    let mut mid = [0u8; 3];
    for (i, m) in mid.iter_mut().enumerate() {
        let mut v: Vec<u8> = seen.iter().map(|p| p[i]).collect();
        v.sort_unstable();
        *m = v[v.len() / 2];
    }
    let same = seen.iter().filter(|p| (0..3).all(|i| (p[i] as i32 - mid[i] as i32).abs() < INK)).count();
    (same * 100 >= seen.len() * 85).then_some(if mid.iter().all(|&v| v >= 249) { [255; 3] } else { mid })
}

/// Разбирает лист на кадры и мелочь вокруг них. Ленту вебтуна не трогает: там текст между кадрами — рассказ.
pub fn look(img: &RgbImage) -> Option<Margin> {
    let (fw, fh) = img.dimensions();
    if fw < 200 || fh > fw * 2 {
        return None;
    }
    let paper = paper(img)?;
    let (w, h) = ((fw / 2) as usize, (fh / 2) as usize);
    let mut ink = Mask::new(0, 0, w, h);
    for (i, v) in ink.d.iter_mut().enumerate() {
        let (x, y) = ((i % w) as u32 * 2, (i / w) as u32 * 2);
        *v = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().any(|(a, b)| {
            let p = img.get_pixel(x + a, y + b);
            (0..3).any(|c| (p[c] as i32 - paper[c] as i32).abs() > INK)
        }) as u8;
    }
    let (label, blobs) = ink.blobs();
    let panels = blobs
        .iter()
        .filter(|b| (b.x1 - b.x0) * 100 >= w * 13 && (b.y1 - b.y0) * 100 >= h * 7)
        .map(|b| [b.x0 as i32 * 2, b.y0 as i32 * 2, b.x1 as i32 * 2, b.y1 as i32 * 2])
        .collect::<Vec<_>>();
    (!panels.is_empty()).then_some(Margin { paper, panels, w, h, label, blobs })
}

impl Margin {
    /// Надпись на поле: вне кадров, у края листа, и между ней и краем кадров нет.
    pub fn holds(&self, r: &Region) -> bool {
        if r.kind == Kind::Bubble {
            return false;
        }
        let (x, y) = ((r.text[0] + r.text[2]) / 2, (r.text[1] + r.text[3]) / 2);
        let (w, h) = (self.w as i32 * 2, self.h as i32 * 2);
        let across = |b: &[i32; 4]| y >= b[1] && y < b[3];
        let along = |b: &[i32; 4]| x >= b[0] && x < b[2];
        if self.panels.iter().any(|b| across(b) && along(b)) {
            return false;
        }
        let clear = |hit: &dyn Fn(&[i32; 4]) -> bool| !self.panels.iter().any(hit);
        (x < w / 6 && clear(&|b| across(b) && b[0] < x))
            || (x > w - w / 6 && clear(&|b| across(b) && b[2] > x))
            || (y < h / 8 && clear(&|b| along(b) && b[1] < y))
            || (y > h - h / 8 && clear(&|b| along(b) && b[3] > y))
    }

    /// Вся краска рекламы вокруг надписи: буквы, плашка, линейки. Кадры не задевает.
    pub fn junk(&self, r: &Region) -> Mask {
        let pad = (self.w / 100).max(3) as i32;
        let b = [r.area[0] / 2 - pad, r.area[1] / 2 - pad, r.area[2] / 2 + pad, r.area[3] / 2 + pad];
        let mut take = vec![false; self.blobs.len() + 1];
        for (i, l) in self.blobs.iter().enumerate() {
            let c = [l.x0 as i32, l.y0 as i32, l.x1 as i32, l.y1 as i32];
            let full = [c[0] * 2, c[1] * 2, c[2] * 2, c[3] * 2];
            take[i + 1] = c[0] < b[2] && c[2] > b[0] && c[1] < b[3] && c[3] > b[1] && !self.panels.contains(&full);
        }
        let Some(a) = self.blobs.iter().zip(&take[1..]).filter(|t| *t.1).map(|(l, _)| [l.x0, l.y0, l.x1, l.y1]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]) else {
            return Mask::new(0, 0, 0, 0);
        };
        // Маска в точках листа, с запасом на серую кайму букв.
        let (x0, y0) = (a[0].saturating_sub(2), a[1].saturating_sub(2));
        let (x1, y1) = ((a[2] + 2).min(self.w), (a[3] + 2).min(self.h));
        let mut m = Mask::new(x0 as i32 * 2, y0 as i32 * 2, (x1 - x0) * 2, (y1 - y0) * 2);
        let w = m.w;
        for (i, v) in m.d.iter_mut().enumerate() {
            *v = take[self.label[(y0 + i / w / 2) * self.w + x0 + i % w / 2] as usize] as u8;
        }
        self.spare(m.dilate(3))
    }

    /// Убирает из маски кадры вместе с их рамкой и всё, что вышло за край листа.
    pub fn spare(&self, mut m: Mask) -> Mask {
        for p in &self.panels {
            m.cut([p[0] - 1, p[1] - 1, p[2] + 1, p[3] + 1]);
        }
        m.clip([0, 0, self.w as i32 * 2, self.h as i32 * 2]);
        m
    }
}

/// Помечает надписи на полях. Уже решённые человеком места не меняет.
pub fn mark(img: &RgbImage, rtl: bool, rs: &mut [Region]) {
    let page = rtl.then(|| look(img)).flatten();
    for r in rs.iter_mut().filter(|r| r.margin.is_none()) {
        let on = page.as_ref().is_some_and(|p| p.holds(r));
        r.margin = Some(on);
        r.off |= on;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn sheet() -> RgbImage {
        let mut img = RgbImage::from_pixel(400, 600, Rgb([255; 3]));
        let mut ink = |b: [u32; 4], c: u8| (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| img.put_pixel(x, y, Rgb([c; 3]))));
        ink([30, 40, 360, 560], 0);
        ink([33, 43, 357, 557], 200);
        ink([370, 100, 390, 300], 180);
        ink([374, 110, 386, 290], 0);
        ink([180, 575, 200, 585], 0);
        img
    }

    fn text(id: u32, kind: Kind, b: [i32; 4]) -> Region {
        Region { id, kind, area: b, text: b, base: b, ..Region::default() }
    }

    #[test]
    fn an_ad_beside_the_panels_is_switched_off() {
        let img = sheet();
        let mut rs = vec![
            text(1, Kind::Free, [374, 110, 386, 290]),
            text(2, Kind::Sfx, [180, 575, 200, 585]),
            text(3, Kind::Free, [60, 80, 120, 140]),
            text(4, Kind::Bubble, [370, 400, 390, 440]),
        ];
        mark(&img, true, &mut rs);
        assert_eq!(rs.iter().map(|r| r.off).collect::<Vec<_>>(), [true, true, false, false]);
        // Человек включил место обратно — второй проход его не выключает.
        rs[0].off = false;
        mark(&img, true, &mut rs);
        assert!(!rs[0].off);
        let mut strip = vec![text(1, Kind::Free, [374, 110, 386, 290])];
        mark(&img, false, &mut strip);
        assert!(!strip[0].off, "в веб-комиксе полей не ищем");
    }

    #[test]
    fn the_ad_goes_with_its_plate_and_the_panel_stays() {
        let img = sheet();
        let m = look(&img).unwrap().junk(&text(1, Kind::Free, [374, 110, 386, 290]));
        assert!(m.at(371, 101) && m.at(380, 200) && m.at(389, 299), "плашка целиком");
        assert!(!m.at(358, 200) && !m.at(190, 580), "кадр и номер страницы не тронуты");
        let mut wide = Mask::new(350, 30, 40, 40);
        wide.d.fill(1);
        let wide = look(&img).unwrap().spare(wide);
        assert!(!wide.at(358, 41) && wide.at(370, 60), "рамка кадра цела, поле стирается");
    }
}
