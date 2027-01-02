//! Состояние программы: открытая глава, страницы в памяти, сети, события для окна.

use crate::mask::{polygon, stroke, Mask};
use crate::models::{near_exe, Net, SPECS};
use crate::project::{read_rgb, PageData, PageMeta, Project};
use crate::read::Reader;
use crate::sense::{self, Line, Sense, Spot};
use crate::vision::{self, Kind, Region};
use crate::{clean, margin, project};
use anyhow::{anyhow, bail, Result};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageEncoder, RgbImage};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

/// Сколько страниц держать в памяти.
const KEEP: usize = 6;
/// Через сколько снова пробовать записать страницу, если диск не взял.
const RETRY: Duration = Duration::from_secs(30);
const UNDO_STEPS: usize = 60;
const UNDO_BYTES: usize = 400 << 20;

#[derive(Default)]
struct Nets {
    detector: Option<Net>,
    letters: Option<Net>,
    lama: Option<Net>,
    /// Видеокарта подвела — до перезапуска считаем на процессоре.
    cpu: bool,
    used: Option<Instant>,
}

/// Сети для раскладки по смыслу. Отдельно от клина: он не должен их ждать.
#[derive(Default)]
struct Minds {
    reader: Option<Reader>,
    sense: Option<Sense>,
    used: Option<Instant>,
}

type Slot = Arc<Mutex<Option<PageData>>>;

pub struct App {
    pub data: PathBuf,
    pub ui: PathBuf,
    pub fonts: PathBuf,
    project: Mutex<Option<Project>>,
    /// Пока страница в работе, главу не сменить: иначе баблы и клин одной главы попадут в другую.
    door: RwLock<()>,
    saving: Mutex<()>,
    slots: Mutex<HashMap<usize, Slot>>,
    nets: Mutex<Nets>,
    minds: Mutex<Minds>,
    events: Mutex<(u64, VecDeque<(u64, Value)>)>,
    bell: Condvar,
    stop: AtomicBool,
    busy: AtomicBool,
    /// Номер окна программы, хозяина системных окон.
    pub window: std::sync::atomic::AtomicIsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Мазок из окна.
#[derive(Deserialize)]
pub struct Stroke {
    /// auto — сам выберет заливку или LaMa; letters — внутри контура только буквы; lama; fill; paint — цветом; restore — вернуть оригинал.
    pub tool: String,
    /// brush — кисть, area — замкнутый контур.
    pub shape: String,
    #[serde(default)]
    pub r: f32,
    pub points: Vec<[f32; 2]>,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
}

#[derive(Deserialize)]
pub struct Batch {
    pub pages: Vec<usize>,
    #[serde(default)]
    pub free: bool,
    #[serde(default)]
    pub sfx: bool,
}

impl App {
    pub fn new(data: PathBuf, ui: PathBuf, fonts: PathBuf) -> App {
        App {
            data,
            ui,
            fonts,
            project: Mutex::default(),
            door: RwLock::default(),
            saving: Mutex::default(),
            slots: Mutex::default(),
            nets: Mutex::default(),
            minds: Mutex::default(),
            events: Mutex::default(),
            bell: Condvar::new(),
            stop: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            window: Default::default(),
        }
    }

    // ---------- события ----------

    pub fn emit(&self, mut v: Value) {
        // Окно могло уже открыть другую главу.
        v["c"] = json!(lock(&self.project).as_ref().map(|p| p.id.as_str()));
        let mut e = lock(&self.events);
        e.0 += 1;
        let n = e.0;
        e.1.push_back((n, v));
        if e.1.len() > 400 {
            e.1.pop_front();
        }
        self.bell.notify_all();
    }

    /// Ждёт событий после `since` до 20 секунд.
    pub fn events(&self, since: Option<u64>) -> Value {
        let mut e = lock(&self.events);
        // Первый запрос окна только узнаёт, с какого события слушать, и потому не ждёт.
        let Some(since) = since else { return json!({ "last": e.0, "events": [] }) };
        let until = Instant::now() + Duration::from_secs(20);
        while e.0 <= since {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            e = self.bell.wait_timeout(e, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        let list: Vec<&Value> = e.1.iter().filter(|(n, _)| *n > since).map(|(_, v)| v).collect();
        json!({ "last": e.0, "events": list })
    }

    // ---------- глава ----------

    pub fn with<T>(&self, f: impl FnOnce(&mut Project) -> T) -> Result<T> {
        lock(&self.project).as_mut().map(f).ok_or_else(|| anyhow!("Сначала откройте главу."))
    }

    pub fn meta(&self, i: usize) -> Result<PageMeta> {
        self.with(|p| p.pages.get(i).cloned())?.ok_or_else(|| anyhow!("Нет такой страницы."))
    }

    pub fn current(&self) -> Option<Project> {
        lock(&self.project).clone()
    }

    pub fn save(&self) -> Result<()> {
        self.with(|p| p.save(&self.data))?
    }

    /// Впускает к страницам главы `id` и не даёт сменить её, пока работа не кончится.
    pub fn here(&self, id: &str) -> Result<RwLockReadGuard<'_, ()>> {
        let door = self.door.read().unwrap_or_else(|e| e.into_inner());
        if self.with(|p| p.id != id)? {
            bail!("Уже открыта другая глава.");
        }
        Ok(door)
    }

    pub fn open(&self, paths: &[PathBuf]) -> Result<Project> {
        self.enter(|| Project::open(&self.data, paths))
    }

    pub fn reopen(&self, id: &str) -> Result<Project> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("Неверный номер главы.");
        }
        self.enter(|| {
            let mut p = Project::load(&self.data, id).ok_or_else(|| anyhow!("Эта глава больше не находится."))?;
            if !p.pages.iter().any(|m| m.path.is_file()) {
                bail!("Файлы этой главы перенесли или удалили: {}", p.dir.display());
            }
            p.note = p.renew().unwrap_or_default();
            p.save(&self.data)?;
            Ok(p)
        })
    }

    fn enter(&self, f: impl FnOnce() -> Result<Project>) -> Result<Project> {
        let _door = self.door.write().unwrap_or_else(|e| e.into_inner());
        self.halt();
        self.flush()?;
        let mut p = f()?;
        if p.forget_lost(&self.data) {
            p.save(&self.data)?;
        }
        let _one = lock(&self.saving);
        lock(&self.slots).clear();
        *lock(&self.project) = Some(p.clone());
        Ok(p)
    }

    pub fn close(&self) -> Result<()> {
        let _door = self.door.write().unwrap_or_else(|e| e.into_inner());
        self.halt();
        self.flush()?;
        let _one = lock(&self.saving);
        lock(&self.slots).clear();
        *lock(&self.project) = None;
        Ok(())
    }

    /// Удаляет начатую главу вместе с клином. Файлы самой главы лежат не у нас, их это не касается.
    pub fn forget(&self, id: &str) -> Result<()> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("Неверный номер главы.");
        }
        let _door = self.door.write().unwrap_or_else(|e| e.into_inner());
        if self.current().is_some_and(|p| p.id == id) {
            bail!("Эта глава сейчас открыта.");
        }
        Ok(std::fs::remove_dir_all(Project::folder(&self.data, id))?)
    }

    /// Останавливает работу над главой и ждёт, пока текущая страница закончится.
    pub fn halt(&self) {
        self.stop.store(true, SeqCst);
        while self.busy.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(30));
        }
        self.stop.store(false, SeqCst);
    }

    pub fn cancel(&self) {
        self.stop.store(true, SeqCst);
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(SeqCst)
    }

    // ---------- страницы в памяти ----------

    fn slot(&self, i: usize) -> Slot {
        let mut s = lock(&self.slots);
        if s.len() > KEEP && !s.contains_key(&i) {
            // Выгружаем самую давнюю из свободных.
            let old = s
                .iter()
                .filter(|(_, v)| Arc::strong_count(v) == 1)
                .filter_map(|(k, v)| v.try_lock().ok().and_then(|g| g.as_ref().map(|d| (*k, d.used))))
                .min_by_key(|(_, t)| *t);
            if let Some((k, _)) = old {
                // Не записалась — остаётся в памяти: это единственная копия клина.
                if lock(&s[&k]).as_mut().is_none_or(|d| self.store(k, d)) {
                    s.remove(&k);
                }
            }
        }
        s.entry(i).or_default().clone()
    }

    /// Работа со страницей: грузит её с диска, если нужно.
    pub fn page<T>(&self, i: usize, f: impl FnOnce(&mut PageData) -> Result<T>) -> Result<T> {
        let meta = self.meta(i)?;
        let slot = self.slot(i);
        let mut g = lock(&slot);
        if g.is_none() {
            let orig = read_rgb(&meta.path)?;
            let file = self.with(|p| p.clean_file(&self.data, i))?;
            let img = if meta.cleaned { read_rgb(&file).ok().filter(|c| c.dimensions() == orig.dimensions()) } else { None };
            *g = Some(PageData {
                img: img.unwrap_or_else(|| orig.clone()),
                orig,
                map: None,
                undo: vec![],
                redo: vec![],
                dirty: false,
                used: Instant::now(),
            });
        }
        let d = g.as_mut().expect("только что загружена");
        d.used = Instant::now();
        f(d)
    }

    /// Записывает клин страницы, если он изменился. false — не вышло.
    fn store(&self, i: usize, d: &mut PageData) -> bool {
        if d.dirty {
            d.dirty = !self.write_clean(i, &d.img);
            if d.dirty {
                d.used = Instant::now() + RETRY;
            }
        }
        !d.dirty
    }

    fn write_clean(&self, i: usize, img: &RgbImage) -> bool {
        let done = self.with(|p| p.clean_file(&self.data, i)).and_then(|f| {
            let mut out = Vec::new();
            png(img, &mut out)?;
            project::write_safe(&f, &out)
        });
        if let Err(e) = &done {
            eprintln!("страница {} не сохранилась: {e}", i + 1);
            self.emit(json!({ "kind": "error", "text": format!("Клин страницы {} не записался на диск: {e}", i + 1) }));
        }
        done.is_ok()
    }

    /// Раз в секунду записывает страницы, которые пару секунд никто не трогал: сбой не должен стоить готового клина.
    /// Картинка сжимается с копии, чтобы не задерживать кисть.
    pub fn autosave(&self, idle: Duration) {
        let _one = lock(&self.saving);
        let all: Vec<(usize, Slot)> = lock(&self.slots).iter().map(|(k, v)| (*k, v.clone())).collect();
        for (i, s) in all {
            let img = match s.try_lock() {
                Ok(mut g) => match g.as_mut() {
                    Some(d) if d.dirty && d.used.elapsed() >= idle => {
                        d.dirty = false;
                        d.img.clone()
                    }
                    _ => continue,
                },
                Err(_) => continue,
            };
            if !self.write_clean(i, &img) {
                if let Some(d) = lock(&s).as_mut() {
                    d.dirty = true;
                    d.used = Instant::now() + RETRY;
                }
            }
        }
    }

    /// Записывает на диск всё несохранённое.
    pub fn flush(&self) -> Result<()> {
        let _one = lock(&self.saving);
        let all: Vec<(usize, Slot)> = lock(&self.slots).iter().map(|(k, v)| (*k, v.clone())).collect();
        let mut safe = true;
        for (i, s) in all {
            safe &= lock(&s).as_mut().is_none_or(|d| self.store(i, d));
        }
        let _ = self.save();
        if !safe {
            bail!("Клин не записался на диск. Проверьте, есть ли место, и попробуйте ещё раз.");
        }
        Ok(())
    }

    // ---------- сети ----------

    /// Выполняет работу с сетями; если видеокарта не справилась — повторяет на процессоре.
    fn nets<T>(&self, mut f: impl FnMut(&mut Nets) -> Result<T>) -> Result<T> {
        let mut n = lock(&self.nets);
        n.used = Some(Instant::now());
        match f(&mut n) {
            // Модель ещё не скачана — видеокарта ни при чём.
            Err(e) if !n.cpu && SPECS[..3].iter().all(|s| near_exe("models").join(s.file).is_file()) && [&n.detector, &n.letters, &n.lama].iter().any(|x| x.as_ref().is_some_and(|x| x.gpu)) => {
                eprintln!("видеокарта не справилась, повторяю на процессоре: {e}");
                *n = Nets { cpu: true, used: n.used, ..Default::default() };
                self.emit(json!({ "kind": "device", "gpu": false }));
                f(&mut n)
            }
            r => r,
        }
    }

    /// Прогрев: первый проход сети всегда медленный, пусть он случится до первой кисти.
    pub fn warm(&self) {
        let r = self.nets(|n| {
            let img = RgbImage::from_pixel(512, 512, image::Rgb([200; 3]));
            vision::find_boxes(detector(n)?, &img, 0.5)?;
            vision::letter_map(letters(n)?, &img)?;
            let mut m = Mask::new(200, 200, 60, 60);
            m.d.fill(1);
            clean::inpaint(lama(n)?, &mut img.clone(), &m)?;
            Ok(n.lama.as_ref().is_some_and(|l| l.gpu))
        });
        match r {
            Ok(gpu) => self.emit(json!({ "kind": "device", "gpu": gpu })),
            Err(e) => self.emit(json!({ "kind": "error", "text": format!("Нейросети не запустились: {e}") })),
        }
    }

    /// Освобождает видеопамять после десяти минут без дела.
    pub fn rest(&self) {
        if let Ok(mut n) = self.nets.try_lock() {
            if n.used.is_some_and(|t| t.elapsed() > Duration::from_secs(600)) {
                *n = Nets { cpu: n.cpu, ..Default::default() };
            }
        }
        if let Ok(mut m) = self.minds.try_lock() {
            if m.used.is_some_and(|t| t.elapsed() > Duration::from_secs(600)) {
                *m = Minds::default();
            }
        }
    }

    // ---------- работа над страницей ----------

    pub fn detect(&self, i: usize, again: bool) -> Result<Vec<Region>> {
        let meta = self.meta(i)?;
        let rtl = self.with(|p| p.rtl)?;
        if meta.detected && !again {
            let mut seen = meta.regions;
            if seen.iter().all(|r| r.margin.is_some()) {
                return Ok(seen);
            }
            // Главу начали в версии, которая полей ещё не знала.
            let img = self.page(i, |d| Ok(d.orig.clone()))?;
            margin::mark(&img, rtl, &mut seen);
            let regions = self.with(|p| {
                for r in &mut p.pages[i].regions {
                    if let Some(s) = seen.iter().find(|s| s.id == r.id && r.margin.is_none()) {
                        (r.margin, r.off) = (s.margin, s.off);
                    }
                }
                p.pages[i].regions.clone()
            })?;
            self.save()?;
            return Ok(regions);
        }
        let map_file = self.with(|p| p.map_file(&self.data, i))?;
        // Копия страницы: пока сеть думает, окно должно свободно её показывать.
        let img = self.page(i, |d| Ok(d.orig.clone()))?;
        let (found, map) = self.nets(|n| {
            let found = vision::find_boxes(detector(n)?, &img, 0.38)?;
            Ok((found, vision::letter_map(letters(n)?, &img)?))
        })?;
        let places = vision::regions(&img, &found, &map);
        let mut regions = self.nets(|n| {
            let net = letters(n)?;
            vision::only_letters(&img, &map, places.clone(), |part| vision::letter_map(net, part))
        })?;
        margin::mark(&img, rtl, &mut regions);
        if let Some(dir) = map_file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        map.save(&map_file)?;
        self.page(i, |d| {
            d.map = Some(map);
            Ok(())
        })?;
        let regions = self.with(|p| {
            let (rtl, m) = (p.rtl, &mut p.pages[i]);
            // Пока сеть думала, эту же страницу мог найти и начать чистить автоклин.
            if again || !m.detected {
                vision::sort_reading(&mut regions, rtl);
                vision::number(&mut regions, &m.regions);
                (m.regions, m.detected) = (regions, true);
            }
            m.regions.clone()
        })?;
        self.save()?;
        self.emit(json!({ "kind": "regions", "page": i, "regions": regions }));
        Ok(regions)
    }

    fn need_map(&self, i: usize, d: &mut PageData) -> Result<()> {
        if d.map.is_none() {
            let (f, known) = self.with(|p| (p.map_file(&self.data, i), p.pages[i].detected))?;
            let map = match image::open(&f) {
                // Пока места не найдены, карта на диске может быть от прежнего файла страницы.
                Ok(m) if known && (m.width(), m.height()) == d.orig.dimensions() => m.into_luma8(),
                _ => self.nets(|n| vision::letter_map(letters(n)?, &d.orig))?,
            };
            d.map = Some(map);
        }
        Ok(())
    }

    /// Правка картинки в прямоугольнике маски с записью в историю.
    fn edit(&self, i: usize, d: &mut PageData, b: [i32; 4], marks: &[(u32, bool)], by: &str, f: impl FnOnce(&mut PageData) -> Result<()>) -> Result<Value> {
        let at = [b[0] as u32, b[1] as u32, (b[2] - b[0]) as u32, (b[3] - b[1]) as u32];
        let mut patch = d.snapshot(at);
        if let Err(e) = f(d) {
            d.swap(&mut patch);
            return Err(e);
        }
        patch.regions = self.mark(i, marks)?;
        d.redo.clear();
        d.undo.push(patch);
        while d.undo.len() > UNDO_STEPS || d.undo.iter().map(|p| p.px.len()).sum::<usize>() > UNDO_BYTES && d.undo.len() > 1 {
            d.undo.remove(0);
        }
        self.changed(i, d, at, by)
    }

    /// Ставит местам отметку «почищено» и возвращает прежние отметки.
    fn mark(&self, i: usize, marks: &[(u32, bool)]) -> Result<Vec<(u32, bool)>> {
        self.with(|p| {
            let mut old = vec![];
            for r in &mut p.pages[i].regions {
                if let Some(m) = marks.iter().find(|m| m.0 == r.id) {
                    old.push((r.id, r.cleaned));
                    r.cleaned = m.1;
                }
            }
            old
        })
    }

    fn changed(&self, i: usize, d: &mut PageData, at: [u32; 4], by: &str) -> Result<Value> {
        d.dirty = true;
        let v = self.with(|p| {
            let m = &mut p.pages[i];
            m.rev += 1;
            m.cleaned = true;
            let done: Vec<u32> = m.regions.iter().filter(|r| r.cleaned).map(|r| r.id).collect();
            json!({ "kind": "paint", "by": by, "page": i, "rev": m.rev, "at": at, "done": done, "undo": d.undo.len(), "redo": d.redo.len() })
        })?;
        self.save()?;
        self.emit(v.clone());
        Ok(v)
    }

    /// Меняет направление чтения.
    pub fn turn(&self, rtl: bool) -> Result<()> {
        self.with(|p| {
            p.rtl = rtl;
            for m in &mut p.pages {
                vision::sort_reading(&mut m.regions, rtl);
                // Рекламу на полях ищем только у манги: где работы ещё нет, посмотрим страницу заново.
                m.detected &= m.worked();
            }
        })
    }

    /// Включает или отключает место для реплик.
    pub fn set_off(&self, i: usize, id: u32, off: bool) -> Result<()> {
        self.with(|p| p.pages[i].regions.iter_mut().filter(|r| r.id == id).for_each(|r| r.off = off))?;
        self.save()
    }

    /// Подбирает репликам места по смыслу: читает оригинал в баблах и сравнивает с переводом.
    pub fn fit(&self, i: usize, lines: &[Line], ids: &[u32]) -> Result<Value> {
        let spots: Vec<Region> = self.detect(i, false)?.into_iter().filter(|r| ids.contains(&r.id)).collect();
        let unread: Vec<&Region> = spots.iter().filter(|r| r.words.is_none()).collect();
        let cuts: Vec<(u32, RgbImage)> = if unread.is_empty() {
            vec![]
        } else {
            self.page(i, |d| {
                let (w, h) = d.orig.dimensions();
                Ok(unread
                    .iter()
                    .map(|r| {
                        let b = if r.base[2] > r.base[0] { r.base } else { r.text };
                        let p = (w / 200) as i32;
                        let (x, y) = ((b[0] - p).max(0) as u32, (b[1] - p).max(0) as u32);
                        let (x1, y1) = (((b[2] + p).max(1) as u32).min(w), ((b[3] + p).max(1) as u32).min(h));
                        (r.id, image::imageops::crop_imm(&d.orig, x, y, x1.saturating_sub(x).max(1), y1.saturating_sub(y).max(1)).to_image())
                    })
                    .collect())
            })?
        };
        let mut m = lock(&self.minds);
        m.used = Some(Instant::now());
        let mut words: HashMap<u32, String> = spots.iter().filter_map(|r| Some((r.id, r.words.clone()?))).collect();
        if !cuts.is_empty() {
            if m.reader.is_none() {
                m.reader = Some(Reader::load()?);
            }
            let reader = m.reader.as_mut().expect("только что загружен");
            for (k, (id, img)) in cuts.iter().enumerate() {
                self.emit(json!({ "kind": "reading", "page": i, "done": k, "all": cuts.len() }));
                words.insert(*id, reader.read(img)?);
            }
            self.with(|p| {
                for r in &mut p.pages[i].regions {
                    if r.words.is_none() {
                        r.words = words.get(&r.id).cloned();
                    }
                }
            })?;
            self.save()?;
        }
        if m.sense.is_none() {
            m.sense = Some(Sense::load()?);
        }
        let sense = m.sense.as_mut().expect("только что загружена");
        // Место, где букв не прочлось, ни на что не похоже.
        let said: Vec<Spot> = spots.iter().map(|r| Spot { text: words[&r.id].clone(), sound: r.kind == Kind::Sfx }).collect();
        let mut there = Vec::with_capacity(said.len());
        for s in &said {
            let t = sense::plain(&s.text);
            let ways = [Some(t.clone()).filter(|t| !t.is_empty()), sense::calm(&t)];
            there.push(ways.iter().flatten().map(|t| sense.point(t)).collect::<Result<Vec<_>>>()?);
        }
        let (mut near, mut ours) = (Vec::with_capacity(lines.len()), Vec::with_capacity(lines.len()));
        for l in lines {
            let here = sense.point(&sense::plain(&l.text))?;
            near.push(there.iter().map(|w| w.iter().map(|t| t.iter().zip(&here).map(|(a, b)| a * b).sum::<f32>()).fold(0.0, f32::max)).collect::<Vec<f32>>());
            ours.push(here);
        }
        let mid_ours = sense.mid(&lines.iter().map(|l| l.text.as_str()).collect::<String>())?;
        let mid_there = sense.mid(&said.iter().map(|s| s.text.as_str()).collect::<String>())?;
        let sure = |l: usize, s: usize| there[s].iter().map(|t| sense::clear(&ours[l], &mid_ours, t, &mid_there)).fold(-1.0, f32::max);
        let pairs = sense::fit(&near, lines, &said).into_iter().map(|(l, s)| (l, s, sure(l, s))).collect();
        let pairs: Vec<Value> = sense::sift(pairs, lines.len()).into_iter().map(|(l, s, _)| json!([l, spots[s].id])).collect();
        Ok(json!({ "pairs": pairs }))
    }

    pub fn clean(&self, i: usize, ids: &[u32], engine: &str, by: &str) -> Result<Value> {
        let mut all = self.meta(i)?.regions;
        self.page(i, |d| {
            self.need_map(i, d)?;
            let map = d.map.as_ref().expect("карта букв загружена");
            all.iter_mut().filter(|r| ids.contains(&r.id)).for_each(|r| clean::study(&d.orig, map, r));
            let list: Vec<Region> = all.iter().filter(|r| ids.contains(&r.id)).cloned().collect();
            // Чистим второй раз — начинаем с оригинала: прошлая заливка могла лечь на рисунок.
            let again: Vec<Mask> = list
                .iter()
                .filter(|r| r.cleaned && r.margin != Some(true))
                .map(|r| clean::wipe_mask(&d.orig, map, &Region { flat: true, ..r.clone() }, &all, 0))
                .collect();
            let mut flat: Vec<(Mask, [u8; 3])> = vec![];
            let mut hard: Vec<Mask> = vec![];
            let edge = if engine != "lama" && list.iter().any(|r| r.margin == Some(true)) { margin::look(&d.orig) } else { None };
            for r in &list {
                let m = clean::wipe_mask(&d.orig, map, r, &all, 0);
                if let Some(e) = edge.as_ref().filter(|_| r.margin == Some(true)) {
                    flat.extend([e.spare(m), e.junk(r)].into_iter().filter(|m| !m.is_empty()).map(|m| (m, e.paper)));
                    continue;
                }
                if m.is_empty() {
                    continue;
                }
                if engine == "fill" || (engine != "lama" && r.flat) {
                    flat.push((m, r.fill));
                } else {
                    hard.push(m);
                }
            }
            let marks: Vec<(u32, bool)> = list.iter().map(|r| (r.id, true)).collect();
            let Some(b) = flat.iter().map(|f| &f.0).chain(&hard).chain(&again).filter_map(Mask::bbox).reduce(union) else {
                self.mark(i, &marks)?;
                return Ok(Value::Null);
            };
            self.edit(i, d, b, &marks, by, |d| {
                again.iter().for_each(|m| clean::reveal(&mut d.img, &d.orig, m));
                self.wipe(d, &flat, &hard, &all)
            })
        })
    }

    /// Ровные места закрашивает фоном, остальные отдаёт LaMa.
    fn wipe(&self, d: &mut PageData, flat: &[(Mask, [u8; 3])], hard: &[Mask], all: &[Region]) -> Result<()> {
        for (m, c) in flat {
            clean::fill(&mut d.img, m, *c);
        }
        if let Some(b) = hard.iter().filter_map(Mask::bbox).reduce(union) {
            // Все сложные места разом, чтобы сеть не приняла соседние буквы за рисунок.
            let mut hole = Mask::new(b[0], b[1], (b[2] - b[0]) as usize, (b[3] - b[1]) as usize);
            for m in hard {
                hole.or(m);
            }
            self.nets(|n| clean::inpaint(lama(n)?, &mut d.img, &hole))?;
            settle(d, &hole, all);
        }
        Ok(())
    }

    /// Возвращает оригинал в выбранных местах.
    pub fn restore(&self, i: usize, ids: &[u32]) -> Result<Value> {
        let list: Vec<Region> = self.meta(i)?.regions.into_iter().filter(|r| ids.contains(&r.id)).collect();
        self.page(i, |d| {
            let (w, h) = d.img.dimensions();
            let boxes: Vec<[i32; 4]> = list
                .iter()
                .map(|r| {
                    let p = (w / 40) as i32;
                    [(r.text[0] - p).max(0), (r.text[1] - p).max(0), (r.text[2] + p).min(w as i32), (r.text[3] + p).min(h as i32)]
                })
                .collect();
            let Some(b) = boxes.iter().copied().reduce(union) else { return Ok(Value::Null) };
            let marks: Vec<(u32, bool)> = list.iter().map(|r| (r.id, false)).collect();
            self.edit(i, d, b, &marks, "hand", |d| {
                for b in &boxes {
                    let part = image::imageops::crop_imm(&d.orig, b[0] as u32, b[1] as u32, (b[2] - b[0]) as u32, (b[3] - b[1]) as u32).to_image();
                    image::imageops::replace(&mut d.img, &part, b[0] as i64, b[1] as i64);
                }
                Ok(())
            })
        })
    }

    pub fn stroke(&self, i: usize, s: &Stroke) -> Result<Value> {
        if s.points.is_empty() || (s.shape != "brush" && s.points.len() < 3) || s.points.len() > 50_000 {
            return Ok(Value::Null);
        }
        self.page(i, |d| {
            let (w, h) = d.img.dimensions();
            let near = self.meta(i)?.regions;
            let m = if s.shape == "brush" { stroke(&s.points, s.r.clamp(0.5, 600.0), w, h) } else { polygon(&s.points, w, h) };
            let Some(b) = m.bbox() else { return Ok(Value::Null) };
            let only_letters = s.tool == "letters";
            if only_letters || (!near.is_empty() && matches!(s.tool.as_str(), "auto" | "lama")) {
                self.need_map(i, d)?;
            }
            if only_letters {
                let (flat, hard) = letters_inside(d, b, &near);
                if flat.iter().map(|f| &f.0).chain(&hard).any(|m| !m.is_empty()) {
                    // Место, чей текст целиком попал в рамку, больше чистить не нужно.
                    let inside = |t: [i32; 4]| t[0] >= b[0] - 4 && t[1] >= b[1] - 4 && t[2] <= b[2] + 4 && t[3] <= b[3] + 4;
                    let marks: Vec<(u32, bool)> = near.iter().filter(|r| inside(r.text)).map(|r| (r.id, true)).collect();
                    return self.edit(i, d, b, &marks, "hand", |d| self.wipe(d, &flat, &hard, &near));
                }
            }
            let done = self.edit(i, d, b, &[], "hand", |d| {
                match s.tool.as_str() {
                    "restore" => clean::reveal(&mut d.img, &d.orig, &m),
                    "paint" => clean::fill(&mut d.img, &m, s.color.unwrap_or([255; 3])),
                    tool => {
                        let (color, share) = clean::surround(&d.img, &m);
                        if tool == "fill" || (tool != "lama" && share >= 0.97) {
                            clean::fill(&mut d.img, &m, s.color.unwrap_or(color));
                        } else {
                            self.nets(|n| clean::inpaint(lama(n)?, &mut d.img, &m))?;
                            settle(d, &m, &near);
                        }
                    }
                }
                Ok(())
            });
            done.map(|mut v| {
                v["whole"] = json!(only_letters);
                v
            })
        })
    }

    pub fn step(&self, i: usize, back: bool) -> Result<Value> {
        self.page(i, |d| {
            let Some(mut p) = (if back { d.undo.pop() } else { d.redo.pop() }) else { return Ok(Value::Null) };
            d.swap(&mut p);
            p.regions = self.mark(i, &p.regions)?;
            let at = p.at;
            if back { d.redo.push(p) } else { d.undo.push(p) }
            self.changed(i, d, at, "step")
        })
    }

    // ---------- вся глава ----------

    pub fn batch(self: &Arc<Self>, b: Batch) -> Result<()> {
        if self.busy.swap(true, SeqCst) {
            bail!("Уже работаю: дождитесь конца или остановите.");
        }
        self.stop.store(false, SeqCst);
        let app = self.clone();
        std::thread::spawn(move || {
            let total = b.pages.len();
            let (mut spots, mut fails) = (0usize, vec![]);
            let t = Instant::now();
            for (n, &i) in b.pages.iter().enumerate() {
                if app.stop.load(SeqCst) {
                    break;
                }
                app.emit(json!({ "kind": "job", "page": i, "done": n, "total": total }));
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.auto(i, &b)));
                match r {
                    Ok(Ok(k)) => spots += k,
                    Ok(Err(e)) => fails.push(json!({ "page": i, "text": e.to_string() })),
                    Err(_) => fails.push(json!({ "page": i, "text": "сбой движка" })),
                }
            }
            let stopped = app.stop.swap(false, SeqCst);
            app.emit(json!({ "kind": "job-end", "total": total, "spots": spots, "fails": fails, "stopped": stopped, "ms": t.elapsed().as_millis() as u64 }));
            app.busy.store(false, SeqCst);
        });
        Ok(())
    }

    fn auto(&self, i: usize, b: &Batch) -> Result<usize> {
        let rs = self.detect(i, false)?;
        let ours: Vec<&Region> = rs.iter().filter(|r| r.kind == Kind::Bubble || (r.kind == Kind::Free && b.free) || (r.kind == Kind::Sfx && b.sfx)).collect();
        // Просят одну страницу, а на ней всё уже чисто: значит, прошлый клин не понравился.
        let again = b.pages.len() == 1 && ours.iter().all(|r| r.cleaned);
        let ids: Vec<u32> = ours.iter().filter(|r| again || !r.cleaned).map(|r| r.id).collect();
        if !ids.is_empty() {
            self.clean(i, &ids, "auto", "job")?;
        }
        Ok(ids.len())
    }

    // ---------- наружу ----------

    /// Прямоугольник страницы в RGBA для холста.
    pub fn tile(&self, i: usize, original: bool, at: [u32; 4]) -> Result<Vec<u8>> {
        self.page(i, |d| {
            let img = if original { &d.orig } else { &d.img };
            let (w, h) = img.dimensions();
            let (x1, y1) = ((at[0] + at[2]).min(w), (at[1] + at[3]).min(h));
            if at[0] >= x1 || at[1] >= y1 {
                bail!("плитка за краем страницы");
            }
            let raw = img.as_raw();
            let mut out = Vec::with_capacity(((x1 - at[0]) * (y1 - at[1]) * 4) as usize);
            for y in at[1]..y1 {
                let from = ((y * w + at[0]) * 3) as usize;
                for p in raw[from..from + ((x1 - at[0]) * 3) as usize].chunks_exact(3) {
                    out.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
            Ok(out)
        })
    }

    pub fn thumb(&self, i: usize) -> Result<Vec<u8>> {
        let m = self.meta(i)?;
        let file = self.with(|p| p.clean_file(&self.data, i))?;
        // Открытую страницу берём из памяти, остальные читаем с диска, не занимая память.
        let hot = lock(&self.slots).get(&i).cloned();
        let img = hot.and_then(|s| lock(&s).as_ref().map(|d| small(&d.img)));
        let img = match img {
            Some(s) => s,
            None if m.cleaned && file.is_file() => small(&read_rgb(&file)?),
            None => small(&read_rgb(&m.path)?),
        };
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img)?;
        Ok(out)
    }

    /// Сохраняет готовую страницу. `layers` — тексты, нарисованные окном: x, y, w, h (i32) и RGBA. PSD окно собирает целиком само.
    pub fn export(&self, i: usize, dir: &Path, format: &str, quality: u8, layers: &[u8]) -> Result<PathBuf> {
        let psd = format == "psd";
        if psd && !layers.starts_with(b"8BPS") {
            bail!("файл PSD пришёл не целиком");
        }
        let mut img = self.page(i, |d| Ok(d.img.clone()))?;
        let mut rest = if psd { &[][..] } else { layers };
        while rest.len() >= 16 {
            let n = |k: usize| i32::from_le_bytes([rest[k], rest[k + 1], rest[k + 2], rest[k + 3]]);
            let (x, y, w, h) = (n(0), n(4), n(8), n(12));
            let len = (w.max(0) as usize) * (h.max(0) as usize) * 4;
            if w <= 0 || h <= 0 || rest.len() < 16 + len {
                bail!("слой текста пришёл не целиком");
            }
            over(&mut img, x, y, w, &rest[16..16 + len]);
            rest = &rest[16 + len..];
        }
        let kind = if ["png", "jpg", "webp", "psd"].contains(&format) { format } else { "png" };
        let (dir, name) = self.with(|p| (p.out_dir(dir), p.out_name(i, kind)))?;
        std::fs::create_dir_all(&dir)?;
        self.save()?;
        let out = dir.join(name);
        // Настоящие пути: Windows не отличает «001.JPG» от «001.jpg», а «001.jpg» может оказаться и соседней страницей.
        if let Ok(real) = out.canonicalize() {
            if self.with(|p| p.pages.iter().any(|m| m.path.canonicalize().is_ok_and(|s| s == real)))? {
                bail!("Нельзя сохранить поверх оригинала: выберите другую папку.");
            }
        }
        let mut bytes = Vec::new();
        match kind {
            "jpg" => image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(40, 100)).encode_image(&img)?,
            "webp" => image::codecs::webp::WebPEncoder::new_lossless(&mut bytes).write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8)?,
            "psd" => bytes.extend_from_slice(layers),
            _ => PngEncoder::new(&mut bytes).write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8)?,
        }
        project::write_safe(&out, &bytes)?;
        Ok(out)
    }
    /// Кладёт нетронутый скан рядом с сохранённой страницей, в подпапку «Оригинал». false — там уже лежит другой файл.
    pub fn keep_original(&self, i: usize, saved: &Path) -> Result<bool> {
        let src = self.with(|p| p.pages[i].path.clone())?;
        let kind = src.extension().unwrap_or_default().to_string_lossy().to_string();
        let to = saved.with_file_name("Оригинал").join(self.with(|p| p.out_name(i, &kind))?);
        // Готовый файл не трогаем: это может быть чей-то единственный скан.
        let scan = std::fs::read(&src)?;
        if to.exists() {
            return Ok(std::fs::read(&to)? == scan);
        }
        project::write_safe(&to, &scan)?;
        Ok(true)
    }
}

/// Выравнивает фон в баблах, которых коснулась сеть. Каждый смотрим заново: в файле главы оценки фона нет.
fn settle(d: &mut PageData, hole: &Mask, all: &[Region]) {
    let (Some(map), Some(b)) = (&d.map, hole.bbox()) else { return };
    let mut near: Vec<Region> = all.iter().filter(|r| touch(r.area, b)).cloned().collect();
    near.iter_mut().for_each(|r| clean::study(&d.orig, map, r));
    clean::settle(&mut d.img, hole, &near);
}

fn touch(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

fn detector(n: &mut Nets) -> Result<&mut Net> {
    let gpu = !n.cpu;
    get(&mut n.detector, SPECS[1].file, gpu)
}

fn letters(n: &mut Nets) -> Result<&mut Net> {
    let gpu = !n.cpu;
    get(&mut n.letters, SPECS[2].file, gpu)
}

fn lama(n: &mut Nets) -> Result<&mut Net> {
    let gpu = !n.cpu;
    get(&mut n.lama, SPECS[0].file, gpu)
}

fn get<'a>(slot: &'a mut Option<Net>, file: &str, gpu: bool) -> Result<&'a mut Net> {
    if slot.is_none() {
        *slot = Some(Net::load(file, gpu)?);
    }
    Ok(slot.as_mut().expect("только что загружена"))
}

fn union(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// Буквы внутри рамки `b`: на ровном фоне — с его цветом, остальные — для LaMa. За рамку маски не выходят.
fn letters_inside(d: &PageData, b: [i32; 4], all: &[Region]) -> (Vec<(Mask, [u8; 3])>, Vec<Mask>) {
    let map = d.map.as_ref().expect("карта букв загружена");
    let (mut flat, mut hard) = (vec![], vec![]);
    let mut add = |m: Mask, r: &Region| {
        if !m.is_empty() {
            if r.flat { flat.push((m, r.fill)) } else { hard.push(m) }
        }
    };
    let ours = all.iter().filter(|r| touch(r.text, b)).cloned();
    let mut rest = vision::letters_in(map, b.map(|v| v as f32), 76);
    for mut r in ours {
        clean::study(&d.orig, map, &mut r);
        add(clean::wipe_inside(&d.orig, map, &r, all, b), &r);
        rest.cut(r.text);
    }
    // Буквы, которых нет ни в одном найденном месте.
    if let Some(t) = rest.bbox().filter(|_| rest.count() > 12) {
        let mut r = Region { id: u32::MAX, kind: Kind::Free, area: b, text: t, base: t, ..Default::default() };
        clean::study(&d.orig, map, &mut r);
        if !r.flat {
            r.kind = Kind::Sfx;
        }
        add(clean::wipe_inside(&d.orig, map, &r, all, b), &r);
    }
    (flat, hard)
}

fn png(img: &RgbImage, out: &mut Vec<u8>) -> Result<()> {
    let e = PngEncoder::new_with_quality(out, CompressionType::Fast, FilterType::Up);
    e.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8)?;
    Ok(())
}

/// Миниатюра шириной 180: у длинной ленты — верх.
fn small(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let h = h.min(w * 3 / 2);
    let top = image::imageops::crop_imm(img, 0, 0, w, h).to_image();
    image::imageops::thumbnail(&top, 180, (180 * h / w).max(1))
}

/// Кладёт слой RGBA поверх картинки.
fn over(img: &mut RgbImage, x: i32, y: i32, w: i32, px: &[u8]) {
    for (k, p) in px.chunks_exact(4).enumerate() {
        let (u, v) = (x + k as i32 % w, y + k as i32 / w);
        if p[3] == 0 || u < 0 || v < 0 || u >= img.width() as i32 || v >= img.height() as i32 {
            continue;
        }
        let q = img.get_pixel_mut(u as u32, v as u32);
        let a = p[3] as u32;
        for c in 0..3 {
            q[c] = ((p[c] as u32 * a + q[c] as u32 * (255 - a) + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (Arc<App>, PathBuf) {
        let root = std::env::temp_dir().join(format!("chistovik-{name}-{}", std::process::id()));
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        RgbImage::from_pixel(100, 140, image::Rgb([250; 3])).save(src.join("1.png")).unwrap();
        let app = Arc::new(App::new(root.join("data"), root.join("ui"), root.join("fonts")));
        app.open(&[src]).unwrap();
        (app, root)
    }

    fn paint(tool: &str, color: [u8; 3]) -> Stroke {
        Stroke { tool: tool.into(), shape: "brush".into(), r: 5.0, points: vec![[20.0, 20.0], [60.0, 20.0]], color: Some(color) }
    }

    fn at(app: &App, x: u32, y: u32) -> [u8; 3] {
        app.page(0, |d| Ok(d.img.get_pixel(x, y).0)).unwrap()
    }

    #[test]
    fn the_first_question_does_not_wait_and_loses_nothing() {
        let app = App::new(std::env::temp_dir(), PathBuf::new(), PathBuf::new());
        let t = Instant::now();
        let first = app.events(None);
        assert!(t.elapsed() < Duration::from_secs(2));
        app.emit(json!({ "kind": "next" }));
        let v = app.events(first["last"].as_u64());
        assert_eq!(v["events"][0]["kind"], "next");
    }

    #[test]
    fn undo_and_redo_walk_the_same_road() {
        let (app, root) = fixture("undo");
        app.stroke(0, &paint("paint", [10; 3])).unwrap();
        app.stroke(0, &paint("paint", [90; 3])).unwrap();
        assert_eq!(at(&app, 40, 20), [90; 3]);
        app.step(0, true).unwrap();
        assert_eq!(at(&app, 40, 20), [10; 3]);
        app.step(0, true).unwrap();
        assert_eq!(at(&app, 40, 20), [250; 3]);
        assert!(app.step(0, true).unwrap().is_null());
        app.step(0, false).unwrap();
        app.step(0, false).unwrap();
        assert_eq!(at(&app, 40, 20), [90; 3]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn work_survives_a_restart_and_the_source_is_untouched() {
        let (app, root) = fixture("restart");
        let src = app.meta(0).unwrap().path;
        let before = std::fs::read(&src).unwrap();
        app.stroke(0, &paint("paint", [10; 3])).unwrap();
        app.flush().unwrap();
        let id = app.current().unwrap().id;
        let next = App::new(root.join("data"), root.join("ui"), root.join("fonts"));
        next.reopen(&id).unwrap();
        assert_eq!(at(&next, 40, 20), [10; 3]);
        next.stroke(0, &paint("restore", [0; 3])).unwrap();
        assert_eq!(at(&next, 40, 20), [250; 3]);
        assert_eq!(std::fs::read(&src).unwrap(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clean_reaches_the_disk_by_itself_and_a_lost_file_clears_the_marks() {
        let (app, root) = fixture("autosave");
        app.stroke(0, &paint("paint", [10; 3])).unwrap();
        let (id, file) = app.with(|p| (p.id.clone(), p.clean_file(&app.data, 0))).unwrap();
        app.autosave(Duration::from_secs(60));
        assert!(!file.exists(), "пока со страницей работают, диск не трогаем");
        app.autosave(Duration::ZERO);
        // Движок «упал»: flush не вызывали.
        let next = App::new(root.join("data"), root.join("ui"), root.join("fonts"));
        next.reopen(&id).unwrap();
        assert_eq!(at(&next, 40, 20), [10; 3]);

        std::fs::remove_file(&file).unwrap();
        let last = App::new(root.join("data"), root.join("ui"), root.join("fonts"));
        assert!(!last.reopen(&id).unwrap().pages[0].cleaned);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_area_loses_its_letters_and_keeps_the_drawing() {
        let (app, root) = fixture("area");
        let ink = |img: &mut RgbImage, b: [u32; 4]| (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| img.put_pixel(x, y, image::Rgb([0; 3]))));
        let (letter, line, far) = ([40, 30, 45, 50], [25, 85, 75, 87], [40, 115, 45, 125]);
        app.page(0, |d| {
            let mut map = image::GrayImage::new(100, 140);
            for b in [letter, far] {
                ink(&mut d.orig, b);
                (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| map.put_pixel(x, y, image::Luma([255]))));
            }
            ink(&mut d.orig, line);
            d.img = d.orig.clone();
            d.map = Some(map);
            Ok(())
        })
        .unwrap();
        let area = Stroke { tool: "letters".into(), shape: "area".into(), r: 0.0, points: vec![[20.0, 20.0], [80.0, 20.0], [80.0, 100.0], [20.0, 100.0]], color: None };
        let v = app.stroke(0, &area).unwrap();
        assert!(v["whole"].is_null());
        assert!(at(&app, 42, 40)[0] > 240, "буква внутри рамки стёрта");
        assert_eq!(at(&app, 50, 86), [0; 3], "рисунок внутри рамки цел");
        assert_eq!(at(&app, 42, 120), [0; 3], "за рамкой ничего не тронуто");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_blends_text_layers_and_never_overwrites_the_source() {
        let (app, root) = fixture("export");
        let mut layer = vec![];
        for v in [10i32, 10, 1, 2] {
            layer.extend(v.to_le_bytes());
        }
        layer.extend([0, 0, 0, 255, 0, 0, 0, 0]);
        let out = app.export(0, &root.join("out"), "png", 95, &layer).unwrap();
        assert!(app.keep_original(0, &out).unwrap());
        assert!(app.keep_original(0, &out).unwrap(), "тот же скан — не повод предупреждать");
        let kept = out.with_file_name("Оригинал").join("1.png");
        assert_eq!(std::fs::read(&kept).unwrap(), std::fs::read(root.join("src/1.png")).unwrap());
        std::fs::write(&kept, "чужой").unwrap();
        assert!(!app.keep_original(0, &out).unwrap());
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "чужой");
        let img = image::open(out).unwrap().to_rgb8();
        assert_eq!((img.get_pixel(10, 10).0, img.get_pixel(10, 11).0), ([0; 3], [250; 3]));
        // PSD собирает окно, движок кладёт его как есть и обрывок не пишет.
        let psd = app.export(0, &root.join("out"), "psd", 95, b"8BPS...").unwrap();
        assert_eq!((psd.extension().unwrap().to_str(), std::fs::read(&psd).unwrap()), (Some("psd"), b"8BPS...".to_vec()));
        assert!(app.export(0, &root.join("out"), "psd", 95, &layer).is_err());
        // Выбрали папку самих сканов: готовое ложится в подпапку, скан цел.
        let src = root.join("src");
        let scan = std::fs::read(src.join("1.png")).unwrap();
        assert_eq!(app.export(0, &src, "png", 95, &layer).unwrap(), src.join("Чистовик").join("1.png"));
        assert_eq!(std::fs::read(src.join("1.png")).unwrap(), scan);
        // Скан из самой подпапки: туда сохранить уже нельзя. Для Windows «2.PNG» и «2.png» — один файл.
        let twin = src.join("Чистовик").join("2.PNG");
        std::fs::write(&twin, &scan).unwrap();
        app.open(&[src.join("1.png"), twin.clone()]).unwrap();
        assert!(app.export(1, &src, "png", 95, &layer).is_err());
        assert_eq!(std::fs::read(&twin).unwrap(), scan);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_late_request_does_not_touch_another_chapter() {
        let (app, root) = fixture("door");
        let old = app.current().unwrap().id;
        assert!(app.here(&old).is_ok());
        let two = root.join("two");
        std::fs::create_dir_all(&two).unwrap();
        RgbImage::new(50, 50).save(two.join("1.png")).unwrap();
        // Пока страница в работе, глава не меняется.
        let work = app.here(&old).unwrap();
        let (a, dir) = (app.clone(), two.clone());
        let t = std::thread::spawn(move || a.open(&[dir]).unwrap().id);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(app.current().unwrap().id, old);
        drop(work);
        let new = t.join().unwrap();
        assert!(app.here(&old).is_err() && app.here(&new).is_ok());
        assert!(app.forget(&new).is_err() && app.forget("../..").is_err());
        app.forget(&old).unwrap();
        assert!(!Project::folder(&app.data, &old).exists() && root.join("src/1.png").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_page_that_did_not_reach_the_disk_stays_in_memory() {
        let (app, root) = fixture("full");
        for n in 2..=12 {
            RgbImage::new(20, 20).save(root.join(format!("src/{n}.png"))).unwrap();
        }
        app.open(&[root.join("src")]).unwrap();
        app.stroke(0, &paint("paint", [10; 3])).unwrap();
        // На месте файла клина стоит папка: запись не проходит.
        let file = app.with(|p| p.clean_file(&app.data, 0)).unwrap();
        std::fs::create_dir_all(file.join("x")).unwrap();
        for i in 1..12 {
            at_page(&app, i);
        }
        assert_eq!(at(&app, 40, 20), [10; 3]);
        assert!(app.close().is_err(), "главу с незаписанным клином не закрываем");
        std::fs::remove_dir_all(&file).unwrap();
        app.close().unwrap();
        assert!(file.is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn at_page(app: &App, i: usize) {
        app.page(i, |d| Ok(d.img.width())).unwrap();
    }

    #[test]
    fn a_second_clean_starts_from_the_original() {
        let (app, root) = fixture("again");
        let ink = |img: &mut RgbImage, b: [u32; 4], c: u8| (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| img.put_pixel(x, y, image::Rgb([c; 3]))));
        app.page(0, |d| {
            let mut map = image::GrayImage::new(100, 140);
            ink(&mut d.orig, [45, 60, 50, 80], 0);
            (60..80).for_each(|y| (45..50).for_each(|x| map.put_pixel(x, y, image::Luma([255]))));
            d.img = d.orig.clone();
            // Прошлая версия оставила вокруг буквы чёрную кляксу.
            ink(&mut d.img, [38, 52, 57, 88], 0);
            d.map = Some(map);
            Ok(())
        })
        .unwrap();
        let spot = Region { id: 1, kind: Kind::Bubble, cleaned: true, margin: Some(false), area: [20, 40, 80, 100], text: [45, 60, 50, 80], base: [45, 60, 50, 80], ..Default::default() };
        app.with(|p| (p.pages[0].regions, p.pages[0].detected) = (vec![spot], true)).unwrap();
        // Одну страницу, где всё чисто, просят почистить ещё раз.
        assert_eq!(app.auto(0, &Batch { pages: vec![0, 1], free: true, sfx: false }).unwrap(), 0);
        assert_eq!(app.auto(0, &Batch { pages: vec![0], free: true, sfx: false }).unwrap(), 1);
        for (x, y) in [(47, 70), (40, 70), (47, 54)] {
            assert!(at(&app, x, y)[0] > 240, "{x} {y}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn flat_paper_is_filled_without_a_network() {
        let (app, root) = fixture("flat");
        app.stroke(0, &paint("paint", [10; 3])).unwrap();
        let wide = Stroke { r: 9.0, color: None, ..paint("auto", [0; 3]) };
        app.stroke(0, &wide).unwrap();
        assert_eq!(at(&app, 40, 20), [255; 3], "почти белая бумага становится белой");
        std::fs::remove_dir_all(root).unwrap();
    }
}
