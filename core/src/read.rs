//! Чтение текста в бабле: Baberu OCR (genshiai-daichi, Apache-2.0). Японский, английский, китайский.
//! Картинка → признаки → буквы по одной; порядок действий — как в примере автора onnx_infer.py.

use crate::models::{near_exe, Feed, Net};
use anyhow::{anyhow, Result};
use image::{imageops, imageops::FilterType, RgbImage};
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
}

impl Reader {
    pub fn load() -> Result<Reader> {
        // На процессоре: сети маленькие, а видеокарта в это время свободна для клина.
        Ok(Reader {
            eyes: Net::load("read-eyes.onnx", false)?,
            first: Net::load("read-first.onnx", false)?,
            next: Net::load("read-next.onnx", false)?,
            chars: serde_json::from_slice(&std::fs::read(near_exe("models").join("read-chars.json"))?)?,
        })
    }

    pub fn read(&mut self, img: &RgbImage) -> Result<String> {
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

fn one(v: i64) -> Feed {
    Feed::I(ArrayD::from_elem(IxDyn(&[1, 1]), v))
}

fn pixels(img: &RgbImage) -> ArrayD<f32> {
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const DEV: [f32; 3] = [0.229, 0.224, 0.225];
    let small = imageops::resize(img, SIDE, SIDE, FilterType::CatmullRom);
    ArrayD::from_shape_fn(IxDyn(&[1, 3, SIDE as usize, SIDE as usize]), |i| (small[(i[3] as u32, i[2] as u32)][i[1]] as f32 / 255.0 - MEAN[i[1]]) / DEV[i[1]])
}
