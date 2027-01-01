//! Клин: заливка ровного фона и LaMa для всего остального.

use crate::mask::Mask;
use crate::models::Net;
use crate::vision::{chw, letters_in, Kind, Region};
use anyhow::Result;
use image::{GrayImage, Rgb, RgbImage};
use ndarray::Array4;

/// Насколько цвет может отличаться от фона, чтобы считаться фоном (сжатие JPEG, бумага).
const NEAR: i32 = 26;

fn close(p: &Rgb<u8>, c: [u8; 3]) -> bool {
    (0..3).all(|i| (p[i] as i32 - c[i] as i32).abs() <= NEAR)
}

fn px(img: &RgbImage, x: i32, y: i32) -> &Rgb<u8> {
    img.get_pixel(x as u32, y as u32)
}

/// Самый частый цвет под маской: сначала грубая ячейка, потом среднее внутри неё.
fn main_color(img: &RgbImage, m: &Mask) -> Option<[u8; 3]> {
    let mut cells = std::collections::HashMap::<[u8; 3], (u32, [u32; 3])>::new();
    for y in 0..m.h {
        for x in 0..m.w {
            if m.d[y * m.w + x] != 0 {
                let p = px(img, m.x + x as i32, m.y + y as i32).0;
                let e = cells.entry(p.map(|v| (v as u16 + 8).min(255) as u8 >> 4)).or_default();
                e.0 += 1;
                (0..3).for_each(|i| e.1[i] += p[i] as u32);
            }
        }
    }
    let (n, s) = cells.into_values().max_by_key(|c| c.0)?;
    let c = s.map(|v| ((v + n / 2) / n) as u8);
    // Почти белый фон в чистовике должен быть белым.
    Some(if c.iter().all(|&v| v >= 249) { [255; 3] } else { c })
}

fn ring(m: &Mask, inner: i32, outer: i32) -> Mask {
    let (a, mut b) = (m.dilate(inner), m.dilate(outer));
    b.d.iter_mut().zip(&a.d).for_each(|(v, &i)| *v &= 1 - i);
    b
}

fn grown(b: [i32; 4], d: i32) -> [f32; 4] {
    [b[0] - d, b[1] - d, b[2] + d, b[3] + d].map(|v| v as f32)
}

/// Нарисованный звук сеть видит кусками. Дотягиваем буквы целиком: тот же цвет, та же толщина штриха.
/// Широкие пятна (белый бабл рядом) и тонкие линии рисунка отсекает толщина.
/// `inside` — область, которую выделил человек: в ней берём и те буквы, которых сеть не увидела вовсе.
fn whole_letters(img: &RgbImage, core: Mask, side: i32, inside: Option<[i32; 4]>) -> Mask {
    let Some(color) = main_color(img, &core) else { return core };
    let mut b = [core.x - side, core.y - side, core.x + core.w as i32 + side, core.y + core.h as i32 + side];
    if let Some(a) = inside {
        b = [b[0].min(a[0]), b[1].min(a[1]), b[2].max(a[2]), b[3].max(a[3])];
    }
    let b = b.map(|v| v as f32);
    let mut near = crate::mask::window(b, img.width(), img.height());
    for y in 0..near.h {
        for x in 0..near.w {
            near.d[y * near.w + x] = close(px(img, near.x + x as i32, near.y + y as i32), color) as u8;
        }
    }
    let depth = near.depth();
    let mut inner: Vec<u16> = Vec::new();
    for y in 0..near.h {
        for x in 0..near.w {
            let i = y * near.w + x;
            if near.d[i] != 0 && core.at(near.x + x as i32, near.y + y as i32) {
                inner.push(depth[i]);
            }
        }
    }
    // Сеть и цвет не согласны: маска сети надёжнее.
    if inner.len() * 3 < core.count() {
        return core;
    }
    inner.sort_unstable();
    let half = inner[inner.len() * 97 / 100].max(6) as i32;
    let only = |min: i32| {
        let mut m = near.clone();
        m.d.iter_mut().zip(&depth).for_each(|(v, &d)| *v = (d as i32 >= min) as u8);
        m
    };
    let (thick, wide) = (only((half * 2 / 5).max(4)), only(half * 8 / 5));
    let mut strokes = thick.dilate((half * 2 / 15).max(1) + 1);
    let away = wide.dilate(half * 8 / 15 + 2);
    strokes.d.iter_mut().zip(&near.d).zip(&away.d).for_each(|((s, &n), &a)| *s = *s & n & (1 - a));
    let (label, blobs) = strokes.blobs();
    let (mut hit, mut size, mut marked) = (vec![0usize; blobs.len() + 1], vec![0usize; blobs.len() + 1], vec![0usize; blobs.len() + 1]);
    for (i, &l) in label.iter().enumerate() {
        let (x, y) = (near.x + (i % near.w) as i32, near.y + (i / near.w) as i32);
        size[l as usize] += 1;
        hit[l as usize] += core.at(x, y) as usize;
        marked[l as usize] += inside.is_some_and(|b| x >= b[0] && x < b[2] && y >= b[1] && y < b[3]) as usize;
    }
    // Контур рисунка того же цвета, но тоньше: у буквы толщина почти как у найденных.
    let mut full = vec![0usize; blobs.len() + 1];
    label.iter().zip(&depth).for_each(|(&l, &d)| full[l as usize] += (d as i32 * 10 >= half * 6) as usize);
    // Длинный штрих (девять толщин), и лежит в выделенном почти целиком: это буква, а не окно и не прядь.
    let ours = |l: usize| {
        hit[l] * 2 > size[l] || {
            let b = &blobs[l - 1];
            marked[l] * 2 > size[l] && full[l] * 5 > size[l] && (b.x1 - b.x0).max(b.y1 - b.y0) as i32 > half * 6
        }
    };
    let mut out = near.clone();
    out.d.iter_mut().zip(&label).for_each(|(v, &l)| *v = (l != 0 && ours(l as usize)) as u8);
    if out.count() > core.count() * 7 {
        return core;
    }
    out.or(&core);
    out
}

/// Рядом с баблом сеть слабо подсвечивает рисунок: цветок в волосах, хвостик бабла.
/// Оставляем пятна внутри рамки текста, а снаружи — только продолжение букв, в котором сеть уверена.
fn only_ours(map: &GrayImage, core: &mut Mask, base: [i32; 4], edge: i32) {
    let (label, blobs) = core.blobs();
    let (mut inside, mut sum) = (vec![0usize; blobs.len() + 1], vec![0usize; blobs.len() + 1]);
    for (i, &l) in label.iter().enumerate().filter(|(_, &l)| l != 0) {
        let (x, y) = (core.x + (i % core.w) as i32, core.y + (i / core.w) as i32);
        inside[l as usize] += (x >= base[0] - edge && x < base[2] + edge && y >= base[1] - edge && y < base[3] + edge) as usize;
        sum[l as usize] += map.get_pixel(x as u32, y as u32)[0] as usize;
    }
    let keep: Vec<bool> = (0..=blobs.len())
        .map(|l| {
            let size = if l == 0 { return false } else { blobs[l - 1].area };
            inside[l] * 2 >= size || (inside[l] > 0 && sum[l] >= size * 190)
        })
        .collect();
    core.d.iter_mut().zip(&label).for_each(|(v, &l)| *v = keep[l as usize] as u8);
}

/// Маска букв места: контуры от сети плюс точки букв, которые сеть недокрасила.
pub fn text_mask(img: &RgbImage, map: &GrayImage, r: &Region) -> Mask {
    letters_of(img, map, r, &[], None)
}

fn letters_of(img: &RgbImage, map: &GrayImage, r: &Region, others: &[Region], inside: Option<[i32; 4]>) -> Mask {
    let unit = img.width() as f32 / 1000.0;
    let pad = (20.0 * unit).max(14.0) as i32;
    let base = if r.base == [0; 4] { r.text } else { r.base };
    let mut core = letters_in(map, grown(base, pad), 76);
    // Буквы соседней реплики — не наши.
    let near = (6.0 * unit) as i32;
    for b in others.iter().filter(|o| o.id != r.id && o.kind != Kind::Sfx).map(|o| o.text) {
        core.cut([b[0] - near, b[1] - near, b[2] + near, b[3] + near]);
    }
    if r.kind != Kind::Sfx {
        only_ours(map, &mut core, base, (4.0 * unit) as i32);
    }
    if core.is_empty() {
        return core;
    }
    if r.kind == Kind::Sfx {
        let side = (r.area[2] - r.area[0]).max(r.area[3] - r.area[1]) * 2 / 5;
        let mut m = whole_letters(img, core, side.max(20), inside);
        for b in others.iter().filter(|o| o.id != r.id && o.kind != Kind::Sfx).map(|o| o.text) {
            m.cut([b[0] - near, b[1] - near, b[2] + near, b[3] + near]);
        }
        return m;
    }
    let edge = ring(&core, 2, (5.0 * unit).max(4.0) as i32);
    let Some(bg) = main_color(img, &edge) else { return core };
    // Недокрашенное: не фон, целиком внутри рамки текста и касается найденных букв рядом.
    let mut rest = Mask::new(core.x, core.y, core.w, core.h);
    let mut same = 0usize;
    let mut total = 0usize;
    for y in 0..core.h {
        for x in 0..core.w {
            let i = y * core.w + x;
            let bgish = close(px(img, core.x + x as i32, core.y + y as i32), bg);
            rest.d[i] = !bgish as u8;
            if edge.d[i] != 0 {
                total += 1;
                same += bgish as usize;
            }
        }
    }
    let mut out = core.clone();
    if same * 100 >= total * 80 {
        let near = core.dilate((6.0 * unit).max(4.0) as i32);
        let (label, blobs) = rest.blobs();
        // Точка над «i» или кусок буквы — внутри рамки текста; рисунок у края бабла — нет.
        let edge = (7.0 * unit).max(5.0) as i32;
        let inside = |b: &crate::mask::Blob| {
            let at = |x: usize, y: usize| (core.x + x as i32, core.y + y as i32);
            let ((x0, y0), (x1, y1)) = (at(b.x0, b.y0), at(b.x1, b.y1));
            x0 >= base[0] - edge && y0 >= base[1] - edge && x1 <= base[2] + edge && y1 <= base[3] + edge
        };
        let mut touch = vec![false; blobs.len() + 1];
        label.iter().zip(&near.d).for_each(|(&l, &n)| touch[l as usize] |= n != 0);
        for (i, &l) in label.iter().enumerate() {
            if l != 0 && touch[l as usize] && inside(&blobs[l as usize - 1]) {
                out.d[i] = 1;
            }
        }
    }
    out
}

/// Цвет вокруг маски и доля точек кольца, которые ему равны: 1.0 — вокруг ровный фон.
pub fn surround(img: &RgbImage, m: &Mask) -> ([u8; 3], f32) {
    let unit = img.width() as f32 / 1000.0;
    let (inner, outer) = ((3.0 * unit).max(3.0) as i32, (8.0 * unit).max(7.0) as i32);
    // Кольцо может выходить за окно маски — берём окно с запасом.
    let b = [m.x - outer, m.y - outer, m.x + m.w as i32 + outer, m.y + m.h as i32 + outer].map(|v| v as f32);
    let mut wide = crate::mask::window(b, img.width(), img.height());
    wide.or(m);
    let around = ring(&wide, inner, outer);
    let bg = main_color(img, &around).unwrap_or([255; 3]);
    let (mut same, mut total) = (0usize, 0usize);
    for y in 0..around.h {
        for x in 0..around.w {
            if around.d[y * around.w + x] != 0 {
                total += 1;
                same += close(px(img, around.x + x as i32, around.y + y as i32), bg) as usize;
            }
        }
    }
    (bg, if total == 0 { 0.0 } else { same as f32 / total as f32 })
}

/// Вылезли ли буквы за контур бабла на ровный серый рисунок: заливка оставила бы там белую кляксу и дыру в контуре.
/// Белую бумагу за контуром она не замечает, там дыру находит `cuts_line`.
fn over_edge(img: &RgbImage, text: &Mask, bg: [u8; 3]) -> bool {
    let unit = img.width() as f32 / 1000.0;
    let zone = ring(text, (5.0 * unit).max(4.0) as i32, (16.0 * unit).max(12.0) as i32);
    let (w, h) = (img.width() as i32, img.height() as i32);
    // Сама точка и все соседи темнее фона, но не чёрные: шум сжатия и края линий так не выглядят.
    let gray = |x: i32, y: i32| {
        let off = (0..3).map(|c| (px(img, x, y)[c] as i32 - bg[c] as i32).abs()).max().unwrap_or(0);
        (7..=120).contains(&off)
    };
    let (mut all, mut hit) = (0usize, 0usize);
    for (i, _) in zone.d.iter().enumerate().filter(|(_, &v)| v != 0) {
        let (x, y) = (zone.x + (i % zone.w) as i32, zone.y + (i / zone.w) as i32);
        all += 1;
        hit += (x > 0 && y > 0 && x < w - 1 && y < h - 1 && (y - 1..=y + 1).all(|v| (x - 1..=x + 1).all(|u| gray(u, v)))) as usize;
    }
    hit * 100 > all * 3
}

/// Перережет ли заливка линию: буква лежит на контуре бабла, и по обе стороны от неё остаются оборванные концы.
/// shortcut: у букв с белой обводкой концы отстоят от букв, и на белой бумаге их не заметит; понадобится — искать пару концов напротив.
fn cuts_line(img: &RgbImage, text: &Mask, bg: [u8; 3]) -> bool {
    let unit = img.width() as f32 / 1000.0;
    // Вплотную к буквам заливка красит всё, дальше — только фон (см. `around`).
    let (gone, near) = (text.dilate((2.0 * unit).max(2.0) as i32), text.dilate((16.0 * unit).max(12.0) as i32));
    let dark = |x: i32, y: i32| (0..3).any(|c| (px(img, x, y)[c] as i32 - bg[c] as i32).abs() > 90);
    let on_page = |x: i32, y: i32| x >= 0 && y >= 0 && x < img.width() as i32 && y < img.height() as i32;
    let around = |x: i32, y: i32| (y - 1..=y + 1).flat_map(move |v| (x - 1..=x + 1).map(move |u| (u, v)));
    let mut seen = vec![false; near.d.len()];
    let mut ends = 0;
    for i in 0..near.d.len() {
        let (x, y) = (near.x + (i % near.w) as i32, near.y + (i / near.w) as i32);
        let free = |x: i32, y: i32| near.at(x, y) && !gone.at(x, y) && dark(x, y);
        if seen[i] || !free(x, y) || !around(x, y).any(|(u, v)| gone.at(u, v) && dark(u, v)) {
            continue;
        }
        // Идём по линии от букв: дошла до края окрестности — это рисунок, а не остаток буквы.
        let (mut way, mut out) = (vec![(x, y)], false);
        seen[i] = true;
        while let Some((x, y)) = way.pop() {
            for (u, v) in around(x, y).filter(|&(u, v)| on_page(u, v)) {
                if !near.at(u, v) {
                    out |= dark(u, v);
                } else if free(u, v) {
                    let k = (v - near.y) as usize * near.w + (u - near.x) as usize;
                    if !std::mem::replace(&mut seen[k], true) {
                        way.push((u, v));
                    }
                }
            }
        }
        ends += out as u32;
    }
    ends >= 2
}

/// Определяет фон места, нужна ли сеть, и форму бабла для вёрстки.
pub fn study(img: &RgbImage, map: &GrayImage, r: &mut Region) {
    let m = text_mask(img, map, r);
    let (bg, share) = surround(img, &m);
    r.fill = bg;
    r.flat = share >= if r.kind == Kind::Bubble { 0.93 } else { 0.97 } && !over_edge(img, &m, bg) && !cuts_line(img, &m, bg);
    // Рамка текста — по буквам, если они нашлись.
    if let Some(b) = m.bbox() {
        r.text = b;
    }
    shape(img, r, &m);
}

/// Форма бабла: для каждой строки — отрезок фона вокруг середины текста.
fn shape(img: &RgbImage, r: &mut Region, text: &Mask) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let a = [r.area[0].max(0), r.area[1].max(0), r.area[2].min(w), r.area[3].min(h)];
    let step = ((a[3] - a[1]) / 48).max(2);
    let mid = ((r.text[0] + r.text[2]) / 2).clamp(a[0], a[2] - 1);
    let letters = text.dilate(4);
    let free = |x: i32, y: i32| letters.at(x, y) || close(px(img, x, y), r.fill);
    r.top = a[1];
    r.step = step;
    r.spans.clear();
    if r.kind != Kind::Bubble || !r.flat {
        // Фон неровный: форма неизвестна, берём овал, вписанный в рамку.
        let (cy, ry, rx) = ((a[1] + a[3]) as f32 / 2.0, (a[3] - a[1]) as f32 / 2.0, (a[2] - a[0]) as f32 / 2.0);
        for y in (a[1]..a[3]).step_by(step as usize) {
            let t = (y as f32 - cy) / ry.max(1.0);
            let half = if r.kind == Kind::Bubble { rx * (1.0 - t * t).max(0.0).sqrt() } else { rx };
            let c = (a[0] + a[2]) as f32 / 2.0;
            r.spans.push([(c - half) as i32, (c + half) as i32]);
        }
        return;
    }
    for y in (a[1]..a[3]).step_by(step as usize) {
        if !free(mid, y) {
            r.spans.push([mid, mid]);
            continue;
        }
        let run = |dir: i32| {
            let (mut x, mut last, mut gap) = (mid, mid, 0);
            while x > a[0] && x < a[2] - 1 && gap < 3 {
                x += dir;
                if free(x, y) {
                    last = x;
                    gap = 0;
                } else {
                    gap += 1;
                }
            }
            last
        };
        r.spans.push([run(-1), run(1) + 1]);
    }
}

/// Закрашивает маску одним цветом.
pub fn fill(img: &mut RgbImage, m: &Mask, c: [u8; 3]) {
    for y in 0..m.h {
        for x in 0..m.w {
            if m.d[y * m.w + x] != 0 {
                img.put_pixel((m.x + x as i32) as u32, (m.y + y as i32) as u32, Rgb(c));
            }
        }
    }
}

/// Возвращает под маской оригинал.
pub fn reveal(img: &mut RgbImage, orig: &RgbImage, m: &Mask) {
    for (i, _) in m.d.iter().enumerate().filter(|(_, &v)| v != 0) {
        let (x, y) = ((m.x + (i % m.w) as i32) as u32, (m.y + (i / m.w) as i32) as u32);
        img.put_pixel(x, y, *orig.get_pixel(x, y));
    }
}

/// Сеть дорисовывает белый бабл чуть сероватым. Внутри ровных баблов почти фон становится фоном.
pub fn settle(img: &mut RgbImage, m: &Mask, regions: &[Region]) {
    for r in regions.iter().filter(|r| r.flat && r.kind == Kind::Bubble) {
        for y in r.area[1].max(0)..r.area[3].min(img.height() as i32) {
            for x in r.area[0].max(0)..r.area[2].min(img.width() as i32) {
                if m.at(x, y) && close(px(img, x, y), r.fill) {
                    img.put_pixel(x as u32, y as u32, Rgb(r.fill));
                }
            }
        }
    }
}

/// Маска для чистки места: буквы с запасом, без контура бабла.
pub fn wipe_mask(img: &RgbImage, map: &GrayImage, r: &Region, others: &[Region], extra: i32) -> Mask {
    around(img, r, letters_of(img, map, r, others, None), extra)
}

/// То же внутри области, которую выделил человек.
pub fn wipe_inside(img: &RgbImage, map: &GrayImage, r: &Region, others: &[Region], b: [i32; 4]) -> Mask {
    let mut m = around(img, r, letters_of(img, map, r, others, Some(b)), 0);
    m.clip(b);
    m
}

/// Буквы вместе с каймой, которую тоже надо убрать.
fn around(img: &RgbImage, r: &Region, text: Mask, extra: i32) -> Mask {
    let unit = img.width() as f32 / 1000.0;
    if !r.flat {
        // У звуков вокруг букв обычно ещё обводка или тень.
        let halo = if r.kind == Kind::Sfx { 9.0 } else { 6.0 };
        return text.dilate((halo * unit).max(5.0) as i32 + extra);
    }
    // На ровном фоне закрашиваем широко, но только сам фон: так уходят крапинки JPEG вокруг букв,
    // а контур бабла (не фон и не буква) остаётся. Ближняя кайма букв красится целиком.
    let mut m = text.dilate((16.0 * unit).max(12.0) as i32);
    let halo = text.dilate((2.0 * unit).max(2.0) as i32 + extra);
    for y in 0..m.h {
        for x in 0..m.w {
            let i = y * m.w + x;
            if m.d[i] != 0 && halo.d[i] == 0 && !close(px(img, m.x + x as i32, m.y + y as i32), r.fill) {
                m.d[i] = 0;
            }
        }
    }
    m
}

const SIDES: [i32; 4] = [512, 768, 1024, 1536];

/// Перерисовывает закрашенное маской через LaMa.
/// Окно вокруг пятна берётся с запасом рисунка, большие пятна идут по частям.
pub fn inpaint(net: &mut Net, img: &mut RgbImage, mask: &Mask) -> Result<()> {
    let (pw, ph) = (img.width() as i32, img.height() as i32);
    let mut left = mask.clone();
    let groups = {
        let near = mask.dilate(24);
        let (_, blobs) = near.blobs();
        let mut g: Vec<[i32; 4]> = blobs
            .iter()
            .map(|b| [b.x0 as i32 + mask.x, b.y0 as i32 + mask.y, b.x1 as i32 + mask.x, b.y1 as i32 + mask.y])
            .collect();
        g.sort_by_key(|b| b[1]);
        g
    };
    for g in groups {
        const CELL: i32 = 860;
        for y in (g[1]..g[3]).step_by(CELL as usize) {
            for x in (g[0]..g[2]).step_by(CELL as usize) {
                let c = [x, y, (x + CELL).min(g[2]), (y + CELL).min(g[3])];
                tile(net, img, &mut left, c, pw, ph)?;
            }
        }
    }
    Ok(())
}

fn tile(net: &mut Net, img: &mut RgbImage, left: &mut Mask, c: [i32; 4], pw: i32, ph: i32) -> Result<()> {
    let side = |a: i32, b: i32, page: i32| {
        let len = b - a;
        let want = len + 2 * (len / 2).clamp(80, 300);
        let s = SIDES.into_iter().find(|&s| s >= want).unwrap_or(1536);
        let size = s.min(page);
        let from = ((a + b) / 2 - size / 2).clamp(0, page - size);
        (from, size)
    };
    let (x0, w) = side(c[0], c[2], pw);
    let (y0, h) = side(c[1], c[3], ph);
    // Стороны кратны 8: недостающее дополняем отражением края.
    let (w8, h8) = ((w + 7) / 8 * 8, (h + 7) / 8 * 8);
    let flip = |v: i32, n: i32| if v < n { v } else { (2 * n - 2 - v).max(0) };
    let mut part = RgbImage::new(w8 as u32, h8 as u32);
    let mut hole = Array4::<f32>::zeros((1, 1, h8 as usize, w8 as usize));
    let mut any = false;
    let mut gray = true;
    for y in 0..h8 {
        for x in 0..w8 {
            let (sx, sy) = (x0 + flip(x, w), y0 + flip(y, h));
            let p = *px(img, sx, sy);
            if left.at(sx, sy) {
                hole[[0, 0, y as usize, x as usize]] = 1.0;
                any = true;
            } else if gray {
                let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                gray = hi - lo <= 8;
            }
            part.put_pixel(x as u32, y as u32, p);
        }
    }
    if !any {
        return Ok(());
    }
    let out = net.inpaint(chw(&part), hole)?;
    for y in c[1].max(y0)..c[3].min(y0 + h) {
        for x in c[0].max(x0)..c[2].min(x0 + w) {
            if !left.at(x, y) {
                continue;
            }
            let (u, v) = ((x - x0) as usize, (y - y0) as usize);
            let mut p = [0, 1, 2].map(|k| (out[[0, k, v, u]].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            if gray {
                // Чёрно-белая страница остаётся чёрно-белой.
                p = [((p[0] as u16 + p[1] as u16 + p[2] as u16) / 3) as u8; 3];
            }
            img.put_pixel(x as u32, y as u32, Rgb(p));
            left.d[(y - left.y) as usize * left.w + (x - left.x) as usize] = 0;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greyish_patches_inside_a_white_bubble_become_white() {
        let mut img = RgbImage::from_pixel(40, 40, Rgb([240, 241, 239]));
        img.put_pixel(20, 20, Rgb([90, 90, 90]));
        let mut m = Mask::new(0, 0, 40, 40);
        m.d.fill(1);
        let r = Region { id: 1, kind: Kind::Bubble, flat: true, fill: [255; 3], area: [10, 10, 30, 30], ..Region::default() };
        settle(&mut img, &m, &[r]);
        assert_eq!(img.get_pixel(15, 15).0, [255; 3]);
        assert_eq!(img.get_pixel(20, 20).0, [90; 3]);
        assert_eq!(img.get_pixel(5, 15).0, [240, 241, 239]);
        assert_eq!(img.get_pixel(15, 35).0, [240, 241, 239]);
    }

    #[test]
    fn letters_over_the_outline_go_to_the_network() {
        // Белый бабл с чёрным контуром: верхняя буква вылезла за контур или лежит внутри.
        let page = |top: u32, paper: u8| {
            let mut img = RgbImage::from_pixel(1000, 600, Rgb([paper; 3]));
            let mut ink = |b: [u32; 4], c: u8| (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| img.put_pixel(x, y, Rgb([c; 3]))));
            ink([400, 200, 600, 500], 0);
            ink([403, 203, 597, 497], 255);
            // На сером рисунке у буквы ещё и белая обводка.
            if paper != 255 {
                ink([480, top - 5, 520, top + 45], 255);
            }
            let mut map = GrayImage::new(1000, 600);
            for y in [top, 300, 360] {
                ink([485, y, 515, y + 40], 0);
                (y..y + 40).for_each(|y| (485..515).for_each(|x| map.put_pixel(x, y, image::Luma([255]))));
            }
            let mut r = Region { kind: Kind::Bubble, area: [400, top as i32, 600, 500], base: [485, top as i32, 515, 400], ..Region::default() };
            study(&img, &map, &mut r);
            r.flat
        };
        for paper in [232, 255] {
            assert!(!page(180, paper), "буква на контуре — работа для сети");
            assert!(page(240, paper), "буквы внутри бабла заливаем цветом");
        }
    }
}
