//! Какая реплика перевода к какому баблу подходит. Смысл сравнивает LaBSE (Google, Apache-2.0): она ставит
//! фразы разных языков рядом, если они об одном. Порядок чтения только подсказывает, но не решает.

use crate::models::{near_exe, Feed, Net};
use anyhow::Result;
use ndarray::{ArrayD, Axis, IxDyn};
use serde::Deserialize;
use std::collections::HashMap;

pub struct Sense {
    net: Net,
    words: HashMap<String, i64>,
    /// Середина обычных фраз каждого языка, считается один раз.
    mids: HashMap<usize, Vec<f32>>,
}

/// Обычные фразы на пяти языках: русский, японский, английский, китайский, корейский.
const PLAIN: &str = include_str!("plain.txt");

const UNKNOWN: i64 = 100;
const START: i64 = 101;
const STOP: i64 = 102;
const LONGEST: usize = 254;

impl Sense {
    pub fn load() -> Result<Sense> {
        let list = std::fs::read_to_string(near_exe("models").join("sense-words.txt"))?;
        let words = list.split('\n').enumerate().map(|(i, w)| (w.trim_end_matches('\r').to_string(), i as i64)).collect();
        Ok(Sense { net: Net::load("sense.onnx", false)?, words, mids: HashMap::new() })
    }

    /// Точка фразы на карте смыслов, длина вектора — единица.
    pub fn point(&mut self, text: &str) -> Result<Vec<f32>> {
        let ids = self.pieces(text);
        let shape = IxDyn(&[1, ids.len()]);
        let n = ids.len();
        let out = self.net.run(vec![
            ("input_ids".into(), Feed::I(ArrayD::from_shape_vec(shape.clone(), ids)?)),
            ("attention_mask".into(), Feed::I(ArrayD::from_shape_vec(shape.clone(), vec![1; n])?)),
            ("token_type_ids".into(), Feed::I(ArrayD::from_shape_vec(shape, vec![0; n])?)),
        ])?;
        let all = out[0].index_axis(Axis(0), 0);
        let v: Vec<f32> = all.index_axis(Axis(0), 0).iter().copied().collect();
        let len = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        Ok(v.into_iter().map(|x| x / len).collect())
    }

    /// Середина обычных фраз языка, на котором написан текст.
    pub fn mid(&mut self, text: &str) -> Result<Vec<f32>> {
        let k = tongue(text);
        if let Some(m) = self.mids.get(&k) {
            return Ok(m.clone());
        }
        let all = PLAIN.lines().filter_map(|l| l.split('\t').nth(k)).map(|t| self.point(t)).collect::<Result<Vec<_>>>()?;
        let m: Vec<f32> = (0..all[0].len()).map(|i| all.iter().map(|v| v[i]).sum::<f32>() / all.len() as f32).collect();
        self.mids.insert(k, m.clone());
        Ok(m)
    }

    /// Разбивка на куски слов, как в BERT: самый длинный известный кусок, потом остаток с «##».
    pub fn pieces(&self, text: &str) -> Vec<i64> {
        let mut ids = Vec::new();
        for word in split(text) {
            let c: Vec<char> = word.chars().collect();
            let (mut from, mut got) = (0, Vec::new());
            while from < c.len() && c.len() <= 100 {
                let hit = (from + 1..=c.len()).rev().find_map(|to| {
                    let body: String = c[from..to].iter().collect();
                    let part = if from > 0 { format!("##{body}") } else { body };
                    self.words.get(&part).map(|id| (*id, to))
                });
                let Some((id, to)) = hit else { break };
                got.push(id);
                from = to;
            }
            if from < c.len() {
                ids.push(UNKNOWN);
            } else {
                ids.extend(got);
            }
        }
        [START].into_iter().chain(ids.into_iter().take(LONGEST)).chain([STOP]).collect()
    }
}

/// Столбец языка в списке обычных фраз.
fn tongue(text: &str) -> usize {
    let has = |a: char, b: char| text.chars().any(|c| (a..=b).contains(&c));
    match () {
        _ if has('\u{400}', '\u{4FF}') => 0,
        _ if has('\u{3041}', '\u{30FA}') => 1,
        _ if has('\u{AC00}', '\u{D7A3}') => 4,
        _ if has('\u{4E00}', '\u{9FFF}') => 3,
        _ => 2,
    }
}

/// Близость двух фраз, если вычесть то общее, что есть у любых реплик. По ней чужое отличается от своего заметнее.
pub fn clear(a: &[f32], mid_a: &[f32], b: &[f32], mid_b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for i in 0..a.len() {
        let (x, y) = (a[i] - mid_a[i], b[i] - mid_b[i]);
        (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
    }
    ab / (aa * bb).sqrt().max(1e-6)
}

/// Слова и знаки по отдельности; иероглифы — каждый сам по себе.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for c in text.chars() {
        if c.is_whitespace() {
            open = false;
        } else if c.is_control() || c == '\u{fffd}' {
            continue;
        } else if sign(c) || matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2CEAF}') {
            out.push(c.into());
            open = false;
        } else if open {
            out.last_mut().expect("слово начато").push(c);
        } else {
            out.push(c.into());
            open = true;
        }
    }
    out
}

fn sign(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(c, '¡' | '§' | '«' | '¶' | '·' | '»' | '¿' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{2043}' | '\u{2045}'..='\u{2051}'
            | '\u{2053}'..='\u{205E}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301F}' | '\u{3030}' | '\u{30FB}'
            | '\u{FF01}'..='\u{FF03}' | '\u{FF05}'..='\u{FF0A}' | '\u{FF0C}'..='\u{FF0F}' | '\u{FF1A}' | '\u{FF1B}' | '\u{FF1F}' | '\u{FF20}'
            | '\u{FF3B}'..='\u{FF3D}' | '\u{FF3F}' | '\u{FF5B}' | '\u{FF5D}' | '\u{FF5F}'..='\u{FF65}')
}

/// Убирает заикание «Ч-Что», звёздочки и лишние знаки: смысл они только сбивают.
pub fn plain(text: &str) -> String {
    let t: String = text.chars().filter(|c| !matches!(c, '*' | '/' | '~' | '〜' | '♥' | '♡' | '♪')).collect();
    let words = t.split_whitespace().map(|w| {
        let c: Vec<char> = w.chars().collect();
        let mut at = 0;
        while at + 2 < c.len() && matches!(c[at + 1], '-' | '–' | '—') && c[at].is_alphabetic() && c[at].to_lowercase().eq(c[at + 2].to_lowercase()) {
            at += 2;
        }
        c[at..].iter().collect::<String>()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Японское заикание пишется без черты: «ああありがとう». Второй вариант — без повтора; какой ближе, тот и верный.
pub fn calm(text: &str) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    (c.len() > 2 && c[0] == c[1] && matches!(c[0], '\u{3041}'..='\u{30FA}')).then(|| c[1..].iter().collect())
}

/// Реплика из сценария.
#[derive(Deserialize, Clone)]
pub struct Line {
    pub text: String,
    /// Нарисованный звук, а не речь.
    #[serde(default)]
    pub loud: bool,
}

pub struct Spot {
    pub text: String,
    pub sound: bool,
}

/// Ниже этой близости считаем, что реплика сюда не подходит.
const ENOUGH: f32 = 0.66;

/// На столько близость двух пар может проиграть, если зато сохранится порядок чтения.
const CLOSE: f32 = 0.1;

/// Раздаёт реплики по местам: `near[i][j]` — близость реплики i и места j. Обе стороны в порядке чтения.
/// Возвращает (реплика, место); кому пары по смыслу нет — тех в ответе нет.
pub fn fit(near: &[Vec<f32>], lines: &[Line], spots: &[Spot]) -> Vec<(usize, usize)> {
    if lines.is_empty() || spots.is_empty() {
        return Vec::new();
    }
    let tail = |s: &str| {
        let end: Vec<char> = s.trim_end_matches(['»', '"', '」', '』', ')', '）']).chars().rev().take(3).collect();
        let has = |set: &str| end.iter().any(|c| set.contains(*c));
        [has("?？"), has("!！")]
    };
    let score = |i: usize, j: usize| {
        let (a, b) = (tail(&lines[i].text), tail(&spots[j].text));
        let asks = if a[0] == b[0] { 0.015 } else { -0.03 };
        let shouts = if a[1] == b[1] { 0.01 } else { -0.01 };
        let kind = match (lines[i].loud, spots[j].sound) {
            (false, true) => -0.06,
            (true, false) => -0.12,
            (true, true) => 0.06,
            _ => 0.0,
        };
        near[i][j] + asks + shouts + kind
    };
    let score: Vec<Vec<f32>> = (0..lines.len()).map(|i| (0..spots.len()).map(|j| score(i, j)).collect()).collect();
    // Опоры: взаимно лучшие пары с явным отрывом. Относительно них видно, где реплика нарушает порядок чтения.
    let firm: Vec<(usize, usize)> = (0..lines.len())
        .filter_map(|i| {
            let j = (0..spots.len()).max_by(|a, b| score[i][*a].total_cmp(&score[i][*b]))?;
            let own = score[i][j];
            let rivals = score[i].iter().filter(|v| **v > own - 0.05).count() + score.iter().filter(|r| r[j] > own - 0.05).count();
            (own > 0.76 && rivals == 2).then_some((i, j))
        })
        .collect();
    let worth = |i: usize, j: usize| {
        let crossed = firm.iter().filter(|(a, b)| (*a < i && *b > j) || (*a > i && *b < j)).count();
        let drift = (i as f32 / lines.len() as f32 - j as f32 / spots.len() as f32).abs();
        score[i][j] - (crossed as f32 * 0.03).min(0.12) - drift * 0.04 - ENOUGH
    };
    let worth: Vec<Vec<f32>> = (0..lines.len()).map(|i| (0..spots.len()).map(|j| worth(i, j)).collect()).collect();
    let mut out = assign(&worth);
    // Две реплики почти одинаково подходят к обоим местам — решает порядок чтения.
    let mut moved = true;
    while moved {
        moved = false;
        for a in 0..out.len() {
            for b in a + 1..out.len() {
                let ((i, j), (k, l)) = (out[a], out[b]);
                if j > l && worth[i][l] > 0.0 && worth[k][j] > 0.0 && worth[i][l] + worth[k][j] + CLOSE > worth[i][j] + worth[k][l] {
                    (out[a].1, out[b].1) = (l, j);
                    moved = true;
                }
            }
        }
    }
    out
}

/// Пара, где общего меньше этого, — случайная.
const FAINT: f32 = 0.2;
/// Своя страница набирает в среднем от 0,54, чужая — до 0,41.
const SAME_PAGE: f32 = 0.47;

/// Отсеивает случайные пары (третье число — `clear`). Пусто, если текст вообще не от этой страницы.
pub fn sift(mut pairs: Vec<(usize, usize, f32)>, lines: usize) -> Vec<(usize, usize, f32)> {
    let mean = pairs.iter().map(|p| p.2).sum::<f32>() / pairs.len().max(1) as f32;
    // По одной-двум строкам сценария о странице судить рано.
    if lines > 2 && mean < SAME_PAGE {
        pairs.clear();
    }
    pairs.retain(|p| p.2 >= FAINT);
    pairs
}

/// Лучшая раздача в сумме (венгерский метод). Пара дешевле нуля хуже, чем никакой.
fn assign(worth: &[Vec<f32>]) -> Vec<(usize, usize)> {
    let (n, m) = (worth.len(), worth[0].len());
    // Лишние n столбцов — «оставить без места».
    let cost = |i: usize, j: usize| if j <= m { -worth[i - 1][j - 1] as f64 } else { 0.0 };
    let all = m + n;
    let (mut u, mut v, mut who, mut way) = (vec![0.0; n + 1], vec![0.0; all + 1], vec![0usize; all + 1], vec![0usize; all + 1]);
    for i in 1..=n {
        who[0] = i;
        let mut j0 = 0;
        let (mut least, mut used) = (vec![f64::INFINITY; all + 1], vec![false; all + 1]);
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (who[j0], f64::INFINITY, 0);
            for j in 1..=all {
                if !used[j] {
                    let c = cost(i0, j) - u[i0] - v[j];
                    if c < least[j] {
                        (least[j], way[j]) = (c, j0);
                    }
                    if least[j] < delta {
                        (delta, j1) = (least[j], j);
                    }
                }
            }
            for j in 0..=all {
                if used[j] {
                    u[who[j]] += delta;
                    v[j] -= delta;
                } else {
                    least[j] -= delta;
                }
            }
            j0 = j1;
            if who[j0] == 0 {
                break;
            }
        }
        while j0 != 0 {
            who[j0] = who[way[j0]];
            j0 = way[j0];
        }
    }
    let mut out: Vec<(usize, usize)> = (1..=m).filter(|j| who[*j] > 0).map(|j| (who[j] - 1, j - 1)).collect();
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(near: &[Vec<f32>], l: &[&str], s: &[&str]) -> Vec<(usize, usize)> {
        let l: Vec<Line> = l.iter().map(|t| Line { text: t.to_string(), loud: false }).collect();
        let s: Vec<Spot> = s.iter().map(|t| Spot { text: t.to_string(), sound: false }).collect();
        fit(near, &l, &s)
    }

    #[test]
    fn a_line_goes_where_it_belongs_and_an_ad_stays_empty() {
        // Первое место — реклама: на неё ничего не похоже, и сдвига реплик нет.
        let near = [vec![0.4, 0.9, 0.5, 0.5], vec![0.5, 0.5, 0.6, 0.88]];
        assert_eq!(pairs(&near, &["а", "б"], &["www", "a", "x", "b"]), [(0, 1), (1, 3)]);
    }

    #[test]
    fn equal_sighs_keep_the_reading_order() {
        let near = [vec![0.8, 0.8, 0.5], vec![0.8, 0.8, 0.5], vec![0.5, 0.5, 0.9]];
        assert_eq!(pairs(&near, &["Ха…", "Ха…", "Нет"], &["はぁ…", "はぁ…", "いや"]), [(0, 0), (1, 1), (2, 2)]);
    }

    #[test]
    fn a_near_tie_follows_the_reading_order() {
        let near = [vec![0.80, 0.84], vec![0.84, 0.83]];
        assert_eq!(pairs(&near, &["Помолвка?", "Женишься?"], &["婚約？", "逆タマ？"]), [(0, 0), (1, 1)]);
        let near = [vec![0.70, 0.90], vec![0.90, 0.70]];
        assert_eq!(pairs(&near, &["а", "б"], &["b", "a"]), [(0, 1), (1, 0)], "явный смысл важнее порядка");
    }

    #[test]
    fn a_stranger_is_left_out() {
        let near = [vec![0.9, 0.5], vec![0.55, 0.5]];
        assert_eq!(pairs(&near, &["а", "чужая"], &["a", "b"]), [(0, 0)]);
        assert!(pairs(&[vec![0.2]], &["а"], &["b"]).is_empty());
    }

    #[test]
    fn a_text_from_another_page_is_refused() {
        let own = vec![(0, 0, 0.6), (1, 1, 0.4), (2, 2, 0.9), (3, 3, 0.1)];
        assert_eq!(sift(own, 4).len(), 3, "уходит только случайная пара");
        assert!(sift(vec![(0, 0, 0.4), (1, 1, 0.41), (2, 2, 0.1)], 3).is_empty());
        assert!(sift(vec![(0, 0, 0.4)], 4).is_empty(), "из четырёх строк подошла одна, и та слабо");
        assert_eq!(sift(vec![(0, 0, 0.4)], 1).len(), 1);
    }

    #[test]
    fn common_phrases_are_whole_and_tongues_are_told_apart() {
        assert!(PLAIN.lines().count() >= 30 && PLAIN.lines().all(|l| l.split('\t').filter(|t| !t.trim().is_empty()).count() == 5));
        assert_eq!(["Да", "いや", "No", "不是", "気になる", "정말?"].map(tongue), [0, 1, 2, 3, 1, 4]);
        assert!(clear(&[1.0, 0.9], &[1.0, 0.0], &[1.0, 0.8], &[1.0, 0.0]) > 0.99);
        assert!(clear(&[1.0, 0.1], &[1.0, 0.0], &[1.0, -0.1], &[1.0, 0.0]) < -0.99);
    }

    #[test]
    fn stutter_and_marks_do_not_matter() {
        assert_eq!(plain("Ч-Чего?!"), "Чего?!");
        assert_eq!(plain("В-в-Все *не* так! / Кто-то"), "Все не так! Кто-то");
        assert_eq!(calm("ああありがとう").as_deref(), Some("あありがとう"));
        assert_eq!(calm("あなた"), None);
        assert_eq!(split("Эй, 気Y!"), ["Эй", ",", "気", "Y", "!"]);
    }
}
