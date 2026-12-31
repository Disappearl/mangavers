//! Глава: список страниц, найденные места, тексты. Исходные файлы никогда не меняются,
//! вся работа лежит в папке данных программы.

use crate::vision::Region;
use anyhow::{anyhow, bail, Context, Result};
use image::{GrayImage, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct PageMeta {
    pub name: String,
    pub path: PathBuf,
    pub w: u32,
    pub h: u32,
    /// Вес и время файла: не изменились — содержимое не перечитываем.
    pub stamp: String,
    /// Отпечаток содержимого: по нему видно, что страницу заменили другой.
    pub sum: String,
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
    /// Страницы с работой, чьи файлы переименовали или убрали: вернётся файл — вернётся и работа.
    pub lost: Vec<PageMeta>,
    /// Размер и время архива, из которого распакованы страницы.
    pub zip: String,
    /// Папки с готовыми страницами: по одной в каждом месте, которое выбирал человек.
    pub outs: Vec<PathBuf>,
    /// Что сказать человеку при открытии.
    #[serde(skip_deserializing)]
    pub note: String,
}

impl PageMeta {
    /// Есть ли на странице что терять.
    pub fn worked(&self) -> bool {
        self.cleaned || self.texts.as_array().is_some_and(|t| !t.is_empty())
    }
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
        std::io::copy(&mut z.by_name(name)?, &mut std::fs::File::create(file)?).with_context(|| format!("архив повреждён, не читается {base}"))?;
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
        let (mut notes, mut p) = (vec![], Project::default());
        let record = folder.join("chapter.json");
        match read_own(&record)? {
            (old, false) => p = old.unwrap_or(p),
            (_, true) => {
                notes.push(format!("Запись этой главы повреждена, начинаем заново. Старая отложена: {}", record.with_extension("bad").display()));
            }
        }
        p.id = id;
        let (files, dir) = if single && first.is_dir() {
            (images_in(first)?, first.clone())
        } else if single && ["zip", "cbz"].contains(&ext(first).as_str()) {
            let (src, new) = (folder.join("source"), folder.join("source.new"));
            let stamp = stamp_of(first);
            if !src.is_dir() || stamp.as_ref().is_some_and(|s| *s != p.zip) {
                // Сначала рядом: сбой посередине не должен оставить полглавы.
                let _ = std::fs::remove_dir_all(&new);
                unpack(first, &new)?;
                if src.is_dir() {
                    std::fs::remove_dir_all(&src)?;
                }
                std::fs::rename(&new, &src)?;
                p.zip = stamp.unwrap_or_default();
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
        let title = match (single, first.is_dir()) {
            (true, true) => first.file_name(),
            (true, false) => first.file_stem(),
            _ => dir.file_name(),
        };
        p.title = title.map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Глава".into());
        p.dir = dir;
        let fresh = p.pages.is_empty();
        let known: Vec<PathBuf> = p.lost.iter().map(|m| m.path.clone()).collect();
        let mut old = std::mem::take(&mut p.pages);
        old.append(&mut p.lost);
        let mut bad = vec![];
        for f in files {
            if let Some(i) = old.iter().position(|o| o.path == f) {
                p.pages.push(old.swap_remove(i));
                continue;
            }
            match size_of(&f) {
                Ok((w, h)) => p.pages.push(PageMeta { name: file_name(&f), path: f, w, h, ..Default::default() }),
                Err(_) => bad.push(file_name(&f)),
            }
        }
        if p.pages.is_empty() {
            bail!("Картинки не читаются: похоже, файлы повреждены.");
        }
        if !bad.is_empty() {
            notes.push(format!("Не открылись и пропущены: {}.", bad.join(", ")));
        }
        p.lost = old.into_iter().filter(PageMeta::worked).collect();
        let gone: Vec<&str> = p.lost.iter().filter(|m| !known.contains(&m.path)).map(|m| m.name.as_str()).collect();
        if !gone.is_empty() {
            notes.push(format!("Нет страниц, на которых вы работали: {}. Верните прежние имена файлов, и клин с текстом вернутся.", gone.join(", ")));
        }
        notes.extend(p.renew());
        p.note = notes.join(" ");
        if fresh {
            // Ленты веб-комиксов читаются слева направо, страницы манги — справа налево.
            p.rtl = !p.pages.iter().any(|m| m.h as f32 > m.w as f32 * 2.2);
        }
        p.at = p.at.min(p.pages.len() - 1);
        p.save(data)?;
        Ok(p)
    }

    /// Сверяет страницы с файлами. Файл заменили — прежние места и клин к нему не подходят, остаётся только текст.
    pub fn renew(&mut self) -> Option<String> {
        let mut names = vec![];
        for m in &mut self.pages {
            let Some(stamp) = stamp_of(&m.path).filter(|s| *s != m.stamp) else { continue };
            let (Ok(all), Ok((w, h))) = (std::fs::read(&m.path), size_of(&m.path)) else { continue };
            let sum = hex(&Sha256::digest(all)[..8]);
            // Отпечатка ещё нет: страница новая или из прежней версии. Тогда судим по размеру в точках.
            if sum == m.sum || (m.sum.is_empty() && (w, h) == (m.w, m.h)) {
                (m.stamp, m.sum) = (stamp, sum);
                continue;
            }
            if m.worked() {
                names.push(m.name.clone());
            }
            let old = std::mem::take(m);
            *m = PageMeta { name: old.name, path: old.path, w, h, stamp, sum, rev: old.rev + 1, texts: old.texts, ..Default::default() };
        }
        (!names.is_empty()).then(|| format!("Файлы страниц заменили другими: {}. Клин для них начат заново, текст остался.", names.join(", ")))
    }

    pub fn load(data: &Path, id: &str) -> Option<Project> {
        read_json(&Project::folder(data, id).join("chapter.json")).ok()?
    }

    pub fn save(&mut self, data: &Path) -> Result<()> {
        self.touched = now();
        write_safe(&Project::folder(data, &self.id).join("chapter.json"), &serde_json::to_vec(self)?)
    }

    /// Папка для готовых страниц в месте, которое выбрал человек. У каждой главы своя: имена страниц в главах одинаковые.
    pub fn out_dir(&mut self, base: &Path) -> PathBuf {
        // Выбрали папку самих сканов: кладём внутрь неё, иначе готовые страницы легли бы поверх них.
        let real = base.canonicalize().ok();
        if real.is_some() && self.pages.iter().any(|m| m.path.parent().and_then(|d| d.canonicalize().ok()) == real) {
            return base.join("Чистовик");
        }
        // Папка рядом со страницами и так принадлежит этой главе.
        if self.pages.iter().any(|m| m.path.parent().is_some_and(|d| base.starts_with(d))) {
            return base.to_path_buf();
        }
        if let Some(d) = self.outs.iter().find(|d| d.parent() == Some(base)) {
            return d.clone();
        }
        let mut d = base.join(&self.title);
        for n in 2.. {
            if !d.exists() {
                break;
            }
            d = base.join(format!("{} ({n})", self.title));
        }
        self.outs.push(d.clone());
        d
    }

    /// Имя готовой страницы. «1.jpg» и «1.png» дали бы один файл, поэтому таким добавляем номер.
    pub fn out_name(&self, i: usize, kind: &str) -> String {
        let stem = |m: &PageMeta| Path::new(&m.name).file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mine = stem(&self.pages[i]);
        let twin = self.pages.iter().enumerate().any(|(k, m)| k != i && stem(m).to_lowercase() == mine.to_lowercase());
        if twin { format!("{mine} (стр. {}).{kind}", i + 1) } else { format!("{mine}.{kind}") }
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

    /// Начатые главы, свежие первыми.
    pub fn recent(data: &Path) -> Vec<Project> {
        let mut v: Vec<Project> = std::fs::read_dir(data.join("chapters"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Project::load(data, &e.file_name().to_string_lossy()))
            .collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.touched));
        v
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn key(m: &PageMeta) -> String {
    hex(&Sha256::digest(m.path.to_string_lossy().as_bytes())[..6])
}

/// Файла нет — None, не читается — ошибка: это не одно и то же, иначе повреждённую запись затрёт пустая.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Запись, которую ведём сами. Повреждённую откладывает рядом, с концовкой .bad, и отвечает true.
/// Занятый другой программой файл цел, поэтому это ошибка: начинать поверх него заново нельзя.
pub fn read_own<T: serde::de::DeserializeOwned>(path: &Path) -> Result<(Option<T>, bool)> {
    match read_json(path) {
        Ok(v) => Ok((v, false)),
        Err(e) if e.is::<std::io::Error>() => Err(e.context(format!("Файл {} занят другой программой. Закройте её и попробуйте снова.", path.display()))),
        Err(_) => {
            std::fs::rename(path, path.with_extension("bad"))?;
            Ok((None, true))
        }
    }
}

fn stamp_of(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok().map(|m| format!("{} {:?}", m.len(), m.modified().ok()))
}

fn size_of(path: &Path) -> Result<(u32, u32)> {
    Ok(image::ImageReader::open(path)?.with_guessed_format()?.into_dimensions()?)
}

/// Запись через временный файл: при сбое остаётся прежний.
pub fn write_safe(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    // Без этого после отключения света новое имя может указать на пустой файл.
    f.sync_all()?;
    drop(f);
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
        let p = Project::open(&data, &[src.clone()]).unwrap();
        assert_eq!(p.pages.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["2.png", "3.png", "10.png"]);
        assert_eq!(p.pages[2].texts[0]["text"], "Привет");

        // Страницу переименовали: работа ждёт прежнего имени, об этом сказано один раз.
        let open = || {
            let mut p = Project::open(&data, &[src.clone()]).unwrap();
            p.save(&data).unwrap();
            p
        };
        std::fs::rename(src.join("10.png"), src.join("9.png")).unwrap();
        assert!(open().note.contains("10.png"));
        assert_eq!(open().note, "");
        std::fs::rename(src.join("9.png"), src.join("10.png")).unwrap();
        assert_eq!(open().pages[2].texts[0]["text"], "Привет");

        // Формат узнаём по содержимому, а не по имени; нечитаемое называем.
        RgbImage::new(20, 30).save_with_format(src.join("11.jpg"), image::ImageFormat::WebP).unwrap();
        std::fs::write(src.join("12.jpg"), "не картинка").unwrap();
        let p = open();
        assert_eq!((p.pages.len(), p.pages[3].name.as_str()), (4, "11.jpg"));
        assert!(p.note.contains("12.jpg"));

        // Страницу заменили другой того же размера в точках: место и клин начаты заново, текст остался. Так и из «Недавних».
        let swap = |by: &dyn Fn() -> Project| {
            let mut p = open();
            (p.pages[2].cleaned, p.pages[2].detected) = (true, true);
            p.save(&data).unwrap();
            assert!(open().pages[2].cleaned);
            // Файл просто переписали тем же содержимым — работа цела.
            let was = std::fs::read(src.join("10.png")).unwrap();
            std::fs::write(src.join("10.png"), &was).unwrap();
            assert!(open().pages[2].cleaned);
            // Одноцветные страницы весят одинаково, различить их можно только по содержимому.
            let red = image::open(src.join("10.png")).unwrap().to_rgb8()[(0, 0)][0];
            RgbImage::from_pixel(20, 30, image::Rgb([red ^ 200, 9, 9])).save(src.join("10.png")).unwrap();
            let p = by();
            assert_eq!((p.pages[2].cleaned, p.pages[2].detected, p.pages[2].texts[0]["text"].as_str()), (false, false, Some("Привет")));
            assert!(p.note.contains("10.png") && !p.pages[0].sum.is_empty());
        };
        swap(&open);
        swap(&|| {
            let mut p = Project::load(&data, &p.id).unwrap();
            p.note = p.renew().unwrap_or_default();
            p
        });

        // Занятую запись не трогаем: она цела.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let file = Project::folder(&data, &p.id).join("chapter.json");
            let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
            assert!(Project::open(&data, &[src.clone()]).is_err());
            drop(held);
            assert_eq!(open().pages[2].texts[0]["text"], "Привет");
        }

        // Повреждённую запись откладываем, а не затираем.
        let file = Project::folder(&data, &p.id).join("chapter.json");
        std::fs::write(&file, [0; 64]).unwrap();
        assert!(open().note.contains("повреждена"));
        assert_eq!(std::fs::read(file.with_extension("bad")).unwrap(), [0; 64]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_archive_replaces_the_old_and_a_broken_one_does_not() {
        let root = std::env::temp_dir().join(format!("chistovik-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (data, file) = (root.join("data"), root.join("Глава.zip"));
        let pack = |n: usize| {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            for i in 0..n {
                let mut b = std::io::Cursor::new(vec![]);
                RgbImage::from_fn(90, 90, |x, y| image::Rgb([(x * y) as u8, x as u8, y as u8])).write_to(&mut b, image::ImageFormat::Png).unwrap();
                z.start_file(format!("{i}.png"), zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(&b.into_inner()).unwrap();
            }
            z.finish().unwrap();
        };
        let open = || {
            let mut p = Project::open(&data, &[file.clone()])?;
            p.save(&data).map(|_| p)
        };
        pack(2);
        assert_eq!(open().unwrap().pages.len(), 2);
        pack(4);
        assert_eq!(open().unwrap().pages.len(), 4);
        // Середина архива испорчена: ошибка, а распакованное раньше цело.
        let mut b = std::fs::read(&file).unwrap();
        let mid = b.len() / 2;
        b[mid..mid + 200].fill(7);
        std::fs::write(&file, b).unwrap();
        assert!(open().is_err());
        let src = std::fs::read_dir(data.join("chapters")).unwrap().next().unwrap().unwrap().path().join("source");
        assert_eq!(std::fs::read_dir(src).unwrap().count(), 4);
        pack(3);
        assert_eq!(open().unwrap().pages.len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_chapter_gets_its_own_folder_and_every_page_its_own_name() {
        let base = std::env::temp_dir().join(format!("chistovik-out-{}", std::process::id()));
        std::fs::create_dir_all(base.join("Глава 1")).unwrap();
        let page = |n: &str| PageMeta { name: n.into(), path: Path::new("C:/манга/1").join(n), ..Default::default() };
        let mut p = Project { title: "Глава 1".into(), pages: vec![page("1.jpg"), page("1.PNG"), page("2.jpg")], ..Default::default() };
        assert_eq!(p.out_dir(&base), base.join("Глава 1 (2)"), "чужую папку не трогаем");
        std::fs::create_dir_all(base.join("Глава 1 (2)")).unwrap();
        assert_eq!(p.out_dir(&base), base.join("Глава 1 (2)"), "свою узнаём");
        assert_eq!(p.out_dir(Path::new("C:/манга/1/Чистовик")), Path::new("C:/манга/1/Чистовик"));
        let scans = base.join("Сканы");
        std::fs::create_dir_all(&scans).unwrap();
        let mut q = Project { pages: vec![PageMeta { name: "1.png".into(), path: scans.join("1.png"), ..Default::default() }], ..Default::default() };
        for same in ["Сканы", "СКАНЫ"] {
            assert_eq!(q.out_dir(&base.join(same)), base.join(same).join("Чистовик"), "поверх сканов не сохраняем");
        }
        assert_eq!([0, 1, 2].map(|i| p.out_name(i, "png")), ["1 (стр. 1).png", "1 (стр. 2).png", "2.png"]);
        std::fs::remove_dir_all(base).unwrap();
    }
}
