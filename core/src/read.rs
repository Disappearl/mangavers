//! Чтение текста в бабле. Японский, английский, китайский — Baberu OCR (genshiai-daichi, Apache-2.0):
//! картинка → признаки → буквы по одной; порядок действий — как в примере автора onnx_infer.py.
//! Корейский — PP-OCRv5 (PaddlePaddle, Apache-2.0): она читает по одной строке, поэтому бабл сначала режем на строки.

use crate::models::{near_exe, Feed, Net};
use anyhow::{anyhow, Result};
use image::{imageops, imageops::FilterType, GrayImage, RgbImage};
use ndarray::{ArrayD, Axis, IxDyn};

const SIDE: u32 = 224;
const BEGIN: i64 = 1;
const END: usize = 2;
/// Номера 0..3 служебные, буквы идут после них.
const FIRST: usize = 4;
const LONGEST: usize = 256;

pub struct Reader {
    eyes: Net,
    first: Net,
    next: Net,
    chars: Vec<String>,
    /// Появился позже остальных: пока не скачан, читаем без него.
    korean: Option<Korean>,
}

impl Reader {
    pub fn load() -> Result<Reader> {
        // На процессоре: сети маленькие, а видеокарта в это время свободна для клина.
        Ok(Reader {
            eyes: Net::load("read-eyes.onnx", false)?,
            first: Net::load("read-first.onnx", false)?,
            next: Net::load("read-next.onnx", false)?,
            chars: serde_json::from_slice(&std::fs::read(near_exe("models").join("read-chars.json"))?)?,
            korean: Korean::load().ok(),
        })
    }

    pub fn read(&mut self, img: &RgbImage) -> Result<String> {
        if self.korean.is_none() {
            self.korean = Korean::load().ok();
        }
        if let Some(text) = self.korean.as_mut().map(|k| k.read(img)).transpose()?.flatten() {
            return Ok(text);
        }
        let seen = self.eyes.run(vec![("pixel_values".into(), Feed::F(pixels(img)))])?.remove(0);
        let mut at = seen.shape()[1] as i64 + 1;
        let mut out = self.first.run(vec![("vision_embeds".into(), Feed::F(seen)), ("input_ids".into(), one(BEGIN))])?;
        let mut said: Vec<usize> = Vec::new();
        while said.len() < LONGEST {
            let last = out[0].index_axis(Axis(0), 0);
            let mut odds: Vec<f32> = last.index_axis(Axis(0), last.shape()[0] - 1).iter().copied().collect();
            self.calm(&mut odds, &said);
            let best = (0..odds.len()).max_by(|a, b| odds[*a].total_cmp(&odds[*b])).ok_or_else(|| anyhow!("пустой ответ сети"))?;
            if best == END {
                break;
            }
            said.push(best);
            let mut feed = vec![("input_ids".to_string(), one(best as i64)), ("position_ids".to_string(), one(at))];
            for (i, past) in out.drain(..).skip(1).enumerate() {
                feed.push((format!("past_{}{}", if i < 6 { 'k' } else { 'v' }, i % 6), Feed::F(past)));
            }
            out = self.next.run(feed)?;
            at += 1;
        }
        Ok(said.iter().filter_map(|i| self.chars.get(i.wrapping_sub(FIRST))).map(String::as_str).collect())
    }

    /// Не даёт сети зациклиться: повторы дешевеют, а длинный ряд одинаковых букв обрывается.
    fn calm(&self, odds: &mut [f32], said: &[usize]) {
        let mut seen: Vec<usize> = said.to_vec();
        seen.push(BEGIN as usize);
        seen.sort_unstable();
        seen.dedup();
        for i in seen {
            odds[i] = if odds[i] < 0.0 { odds[i] * 1.2 } else { odds[i] / 1.2 };
        }
        let Some(&last) = said.last() else { return };
        let run = said.iter().rev().take_while(|c| **c == last).count();
        let letter = self.chars.get(last.wrapping_sub(FIRST)).and_then(|s| s.chars().next()).is_some_and(|c| c.is_alphanumeric() && !"ーｰ〜~".contains(c));
        if run >= if letter { 12 } else { 16 } {
            odds[last] = f32::NEG_INFINITY;
        }
    }
}

struct Korean {
    net: Net,
    chars: Vec<String>,
}

impl Korean {
    fn load() -> Result<Korean> {
        let list = std::fs::read_to_string(near_exe("models").join("read-korean.yml"))?;
        Ok(Korean { net: Net::load("read-korean.onnx", false)?, chars: letters(&list) })
    }

    /// None — это не корейский.
    fn read(&mut self, img: &RgbImage) -> Result<Option<String>> {
        let rows = rows(&imageops::grayscale(img));
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Ok(None) };
        let (mut text, mut sure) = self.lines(img, &rows)?;
        // Слово в один-два слога («고», «으응») само распадается по высоте: пробуем и целиком.
        if (2..=3).contains(&rows.len()) {
            let whole = self.lines(img, &[[first[0].min(last[0]), first[1], first[2].max(last[2]), last[3]]])?;
            if whole.1 > sure - 0.14 && hangul(&whole.0) <= 2 {
                (text, sure) = whole;
            }
        }
        let all = text.chars().filter(|c| c.is_alphabetic()).count();
        Ok((hangul(&text) * 2 > all && sure > 0.6).then_some(text))
    }

    /// Строки текста через пробел и средняя уверенность сети.
    fn lines(&mut self, img: &RgbImage, rows: &[[u32; 4]]) -> Result<(String, f32)> {
        let (mut text, mut sum, mut n) = (Vec::new(), 0.0, 0);
        for &[x0, y0, x1, y1] in rows {
            let (w, h) = (x1 - x0, y1 - y0);
            let line = imageops::crop_imm(img, x0, y0, w, h).to_image();
            let wide = (w * ROW / h).clamp(16, 3200);
            let line = imageops::resize(&line, wide, ROW, FilterType::CatmullRom);
            let feed = ArrayD::from_shape_fn(IxDyn(&[1, 3, ROW as usize, wide as usize]), |i| line[(i[3] as u32, i[2] as u32)][2 - i[1]] as f32 / 127.5 - 1.0);
            let out = self.net.run(vec![("x".into(), Feed::F(feed))])?.remove(0);
            // Ответ — буква на каждую полоску строки: повторы подряд — одна буква, ноль — пусто.
            let (mut said, mut before) = (String::new(), 0);
            for odds in out.index_axis(Axis(0), 0).axis_iter(Axis(0)) {
                let (best, p) = odds.iter().enumerate().fold((0, 0.0), |m, (i, &p)| if p > m.1 { (i, p) } else { m });
                if best != 0 && best != before {
                    said.push_str(self.chars.get(best - 1).map_or("", String::as_str));
                    sum += p;
                    n += 1;
                }
                before = best;
            }
            text.push(said);
        }
        Ok((text.join(" ").trim().to_string(), sum / (n as f32).max(1.0)))
    }
}

fn hangul(text: &str) -> usize {
    text.chars().filter(|c| matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{3131}'..='\u{318E}')).count()
}

/// Высота строки, которую ждёт сеть корейского.
const ROW: u32 = 48;

/// Буквы сети из её описания: список в конце файла, последним она знает пробел.
fn letters(list: &str) -> Vec<String> {
    let from = list.find("character_dict:").unwrap_or(list.len());
    let bare = |c: &str| match c.strip_prefix('\'').and_then(|c| c.strip_suffix('\'')) {
        Some(c) => c.replace("''", "'"),
        None => c.to_string(),
    };
    list[from..].lines().skip(1).map_while(|l| l.strip_prefix("  - ")).map(bare).chain([" ".to_string()]).collect()
}

/// Рамки строк [x0, y0, x1, y1] сверху вниз: полосы, где есть хоть что-то не цвета фона.
fn rows(img: &GrayImage) -> Vec<[u32; 4]> {
    let (w, h) = img.dimensions();
    let mut count = [0u32; 16];
    img.pixels().for_each(|p| count[p[0] as usize / 16] += 1);
    let paper = (0..16).max_by_key(|&i| count[i]).unwrap_or(15) as i32 * 16 + 8;
    let ink = |x: u32, y: u32| (img.get_pixel(x, y)[0] as i32 - paper).abs() > 70;
    let mut bands: Vec<[u32; 2]> = Vec::new();
    for y in (0..h).filter(|&y| (0..w).any(|x| ink(x, y))) {
        match bands.last_mut() {
            Some(b) if b[1] == y => b[1] = y + 1,
            _ => bands.push([y, y + 1]),
        }
    }
    // Низкая полоска — часть соседней строки: черта «ㅡ», точка, крапинка.
    let tall = bands.iter().map(|b| b[1] - b[0]).max().unwrap_or(0);
    let mut out: Vec<[u32; 2]> = Vec::new();
    for b in bands {
        match out.last_mut() {
            Some(a) if b[1] - a[0] <= tall || ((b[1] - b[0]).min(a[1] - a[0]) * 2 < tall && (b[0] - a[1]) * 3 < tall) => a[1] = b[1],
            _ => out.push(b),
        }
    }
    out.into_iter()
        .filter(|b| (b[1] - b[0]) * 3 > tall)
        .map(|[y0, y1]| {
            let cols: Vec<u32> = (0..w).filter(|&x| (y0..y1).any(|y| ink(x, y))).collect();
            let pad = (y1 - y0) / 8 + 1;
            [cols[0].saturating_sub(pad), y0.saturating_sub(pad), (cols[cols.len() - 1] + 1 + pad).min(w), (y1 + pad).min(h)]
        })
        .collect()
}

fn one(v: i64) -> Feed {
    Feed::I(ArrayD::from_elem(IxDyn(&[1, 1]), v))
}

fn pixels(img: &RgbImage) -> ArrayD<f32> {
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const DEV: [f32; 3] = [0.229, 0.224, 0.225];
    let small = imageops::resize(img, SIDE, SIDE, FilterType::CatmullRom);
    ArrayD::from_shape_fn(IxDyn(&[1, 3, SIDE as usize, SIDE as usize]), |i| (small[(i[3] as u32, i[2] as u32)][i[1]] as f32 / 255.0 - MEAN[i[1]]) / DEV[i[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_cut_and_the_alphabet_is_whole() {
        // Две строки: во второй под буквами низкая черта, сверху — крапинка.
        let mut img = GrayImage::from_pixel(200, 120, image::Luma([255]));
        for [x0, y0, x1, y1] in [[100, 2, 102, 4], [40, 20, 160, 50], [60, 70, 140, 94], [60, 97, 140, 100]] {
            (y0..y1).for_each(|y| (x0..x1).for_each(|x| img.put_pixel(x, y, image::Luma([0]))));
        }
        assert_eq!(rows(&img), [[36, 16, 164, 54], [56, 66, 144, 104]]);
        assert!(rows(&GrayImage::from_pixel(50, 50, image::Luma([255]))).is_empty());
        assert_eq!(letters("name: x\n  character_dict:\n  - 가\n  - ''''\n  - '!'\nend: 1\n  - 나"), ["가", "'", "!", " "]);
        assert_eq!((hangul("응."), hangul("気Y")), (1, 0));
    }
}
