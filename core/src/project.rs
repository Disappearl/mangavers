//! Глава: список страниц, найденные места, тексты. Исходные файлы никогда не меняются,
//! вся работа лежит в папке данных программы.

use crate::vision::Region;
use anyhow::{anyhow, bail, Context, Result};
use image::{GrayImage, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct PageMeta {
    pub name: String,
    pub path: PathBuf,
    pub w: u32,
    pub h: u32,
    pub detected: bool,
    pub cleaned: bool,
    /// Растёт с каждой правкой картинки: по нему окно понимает, что плитки устарели.
    pub rev: u32,
    pub regions: Vec<Region>,
    /// Тексты страницы — хозяин этих данных окно.
    pub texts: Value,
    /// Отпечаток страницы, какой её последний раз сохранили в файл.
    pub saved: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub dir: PathBuf,
    pub rtl: bool,
    pub touched: u64,
    pub at: usize,
    pub script: Value,
    pub pages: Vec<PageMeta>,
}

pub struct Patch {
    pub at: [u32; 4],
    pub px: Vec<u8>,
    pub regions: Vec<(u32, bool)>,
}

/// Страница в памяти.
pub struct PageData {
    pub orig: RgbImage,
    pub img: RgbImage,
    pub map: Option<GrayImage>,
    pub undo: Vec<Patch>,
    pub redo: Vec<Patch>,
    pub dirty: bool,
    pub used: Instant,
}

impl PageData {
    /// Запоминает прямоугольник [x, y, w, h] до правки.
    pub fn snapshot(&self, at: [u32; 4]) -> Patch {
        let px = image::imageops::crop_imm(&self.img, at[0], at[1], at[2], at[3]).to_image().into_raw();
        Patch { at, px, regions: vec![] }
    }

    pub fn swap(&mut self, p: &mut Patch) {
        let now = self.snapshot(p.at).px;
        let old = RgbImage::from_raw(p.at[2], p.at[3], std::mem::replace(&mut p.px, now)).expect("размер снимка");
        image::imageops::replace(&mut self.img, &old, p.at[0] as i64, p.at[1] as i64);
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

const KINDS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "bmp"];

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn is_image(p: &Path) -> bool {
    KINDS.contains(&ext(p).as_str())
}

/// «2.jpg» раньше «10.jpg»: куски текста и чисел по очереди.
pub fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out = vec![];
    let low = s.to_lowercase();
    let mut it = low.chars().peekable();
    while it.peek().is_some() {
        let mut text = String::new();
        while let Some(c) = it.next_if(|c| !c.is_ascii_digit()) {
            text.push(c);
        }
        let mut num = String::new();
        while let Some(c) = it.next_if(|c| c.is_ascii_digit()) {
            num.push(c);
        }
        out.push((0, text));
        out.push((num.parse().unwrap_or(0), String::new()));
    }
    out
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_string()
}

fn images_in(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("не открылась папка {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_image(p))
        .collect();
    v.sort_by_key(|p| natural(&file_name(p)));
    Ok(v)
}

fn unpack(zip: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?).context("архив не читается")?;
    let mut names: Vec<String> = z.file_names().filter(|n| is_image(Path::new(n)) && !n.contains("__MACOSX")).map(String::from).collect();
    names.sort_by_key(|n| natural(n));
    for (k, name) in names.iter().enumerate() {
        // Из имени берём только последнюю часть и ставим номер: чужие пути из архива не выполняем.
        let base = name.rsplit(['/', '\\']).next().unwrap_or("page").replace([':', '*', '?', '"', '<', '>', '|'], "_");
        let file = to.join(format!("{:03} {base}", k + 1));
        std::io::copy(&mut z.by_name(name)?, &mut std::fs::File::create(file)?)?;
    }
    Ok(())
}

impl Project {
    pub fn folder(data: &Path, id: &str) -> PathBuf {
        data.join("chapters").join(id)
    }

    /// Открывает папку, архив или список картинок. Уже начатая глава продолжается с того же места.
    pub fn open(data: &Path, paths: &[PathBuf]) -> Result<Project> {
        let first = paths.first().ok_or_else(|| anyhow!("ничего не выбрано"))?;
        let mut key: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        key.sort();
        let id = hex(&Sha256::digest(key.join("|"))[..8]);
        let folder = Project::folder(data, &id);
        let single = paths.len() == 1;
        let (files, dir) = if single && first.is_dir() {
            (images_in(first)?, first.clone())
        } else if single && ["zip", "cbz"].contains(&ext(first).as_str()) {
            let src = folder.join("source");
            if !src.is_dir() {
                unpack(first, &src)?;
            }
            (images_in(&src)?, first.parent().unwrap_or(first).to_path_buf())
        } else {
            let mut v: Vec<PathBuf> = paths.iter().filter(|p| is_image(p)).cloned().collect();
            v.sort_by_key(|p| natural(&file_name(p)));
            (v, first.parent().unwrap_or(first).to_path_buf())
        };
        if files.is_empty() {
            bail!("Тут нет картинок. Подойдут JPG, PNG, WebP и BMP, а ещё архивы ZIP и CBZ.");
        }
        let mut p = Project::load(data, &id).unwrap_or_else(|| Project { id, ..Default::default() });
        let title = match (single, first.is_dir()) {
            (true, true) => first.file_name(),
            (true, false) => first.file_stem(),
            _ => dir.file_name(),
        };
        p.title = title.map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Глава".into());
        p.dir = dir;
        let fresh = p.pages.is_empty();
        let mut old = std::mem::take(&mut p.pages);
        for f in files {
            if let Some(i) = old.iter().position(|o| o.path == f) {
                p.pages.push(old.swap_remove(i));
                continue;
            }
            let Ok((w, h)) = image::image_dimensions(&f) else { continue };
            p.pages.push(PageMeta { name: file_name(&f), path: f, w, h, ..Default::default() });
        }
        if p.pages.is_empty() {
            bail!("Картинки не читаются: похоже, файлы повреждены.");
        }
        if fresh {
            // Ленты веб-комиксов читаются слева направо, страницы манги — справа налево.
            p.rtl = !p.pages.iter().any(|m| m.h as f32 > m.w as f32 * 2.2);
        }
        p.at = p.at.min(p.pages.len() - 1);
        p.save(data)?;
        Ok(p)
    }

    pub fn load(data: &Path, id: &str) -> Option<Project> {
        serde_json::from_slice(&std::fs::read(Project::folder(data, id).join("chapter.json")).ok()?).ok()
    }

    pub fn save(&mut self, data: &Path) -> Result<()> {
        self.touched = now();
        write_safe(&Project::folder(data, &self.id).join("chapter.json"), &serde_json::to_vec(self)?)
    }

    /// Если записанного клина страницы больше нет, снимает с неё отметки «очищено». Говорит, изменилось ли что-то.
    pub fn forget_lost(&mut self, data: &Path) -> bool {
        let lost: Vec<usize> = (0..self.pages.len()).filter(|&i| self.pages[i].cleaned && !self.clean_file(data, i).is_file()).collect();
        for &i in &lost {
            self.pages[i].cleaned = false;
            self.pages[i].regions.iter_mut().for_each(|r| r.cleaned = false);
        }
        !lost.is_empty()
    }

    pub fn clean_file(&self, data: &Path, i: usize) -> PathBuf {
        Project::folder(data, &self.id).join(format!("{}.clean.png", key(&self.pages[i])))
    }

    pub fn map_file(&self, data: &Path, i: usize) -> PathBuf {
        Project::folder(data, &self.id).join(format!("{}.letters.png", key(&self.pages[i])))
    }

    /// Недавние главы, свежие первыми.
    pub fn recent(data: &Path) -> Vec<Project> {
        let mut v: Vec<Project> = std::fs::read_dir(data.join("chapters"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Project::load(data, &e.file_name().to_string_lossy()))
            .filter(|p| p.pages.iter().any(|m| m.path.is_file()))
            .collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.touched));
        v.into_iter().take(12).collect()
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn key(m: &PageMeta) -> String {
    hex(&Sha256::digest(m.path.to_string_lossy().as_bytes())[..6])
}

/// Запись через временный файл: при сбое остаётся прежний.
pub fn write_safe(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_rgb(path: &Path) -> Result<RgbImage> {
    let img = image::ImageReader::open(path)
        .with_context(|| format!("нет файла {}", path.display()))?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("не читается {}", path.display()))?;
    if !img.color().has_alpha() {
        return Ok(img.into_rgb8());
    }
    // Прозрачное — на белую бумагу.
    let a = img.into_rgba8();
    Ok(RgbImage::from_fn(a.width(), a.height(), |x, y| {
        let p = a.get_pixel(x, y);
        let k = p[3] as u32;
        image::Rgb([0, 1, 2].map(|i| ((p[i] as u32 * k + 255 * (255 - k)) / 255) as u8))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_go_in_natural_order() {
        let mut v = ["10.jpg", "2.jpg", "1.jpg", "p1-12.png", "p1-3.png"];
        v.sort_by_key(|s| natural(s));
        assert_eq!(v, ["1.jpg", "2.jpg", "10.jpg", "p1-3.png", "p1-12.png"]);
    }

    #[test]
    fn chapter_is_reopened_with_its_work() {
        let root = std::env::temp_dir().join(format!("chistovik-test-{}", std::process::id()));
        let src = root.join("глава 1");
        std::fs::create_dir_all(&src).unwrap();
        for n in ["2.png", "10.png"] {
            RgbImage::new(20, 30).save(src.join(n)).unwrap();
        }
        let data = root.join("data");
        let mut p = Project::open(&data, &[src.clone()]).unwrap();
        assert_eq!((p.title.as_str(), p.pages[0].name.as_str(), p.rtl), ("глава 1", "2.png", true));
        p.pages[1].texts = serde_json::json!([{"text": "Привет"}]);
        p.save(&data).unwrap();
        // Добавили страницу — старая работа на месте.
        RgbImage::new(20, 30).save(src.join("3.png")).unwrap();
        let p = Project::open(&data, &[src]).unwrap();
        assert_eq!(p.pages.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["2.png", "3.png", "10.png"]);
        assert_eq!(p.pages[2].texts[0]["text"], "Привет");
        std::fs::remove_dir_all(root).unwrap();
    }
}
