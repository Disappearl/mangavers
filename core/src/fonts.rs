//! Шрифты Windows и папка «fonts» рядом с программой.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Serialize, Clone)]
pub struct Font {
    pub id: usize,
    pub family: String,
    /// Полное имя начертания — по нему окно запоминает выбор.
    pub name: String,
    /// Имя PostScript — им пользуются библиотеки TyperTools.
    pub ps: String,
    pub weight: u16,
    pub italic: bool,
    pub cyrillic: bool,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    index: u32,
}

pub fn all(extra: &Path) -> &'static Vec<Font> {
    static FONTS: OnceLock<Vec<Font>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        if extra.is_dir() {
            db.load_fonts_dir(extra);
        }
        let mut v: Vec<Font> = db.faces().filter_map(|f| read(&db, f)).collect();
        v.sort_by_key(|f| (f.family.to_lowercase(), f.weight, f.italic, f.name.clone()));
        v.dedup_by(|a, b| a.name == b.name && a.family == b.family);
        v.iter_mut().enumerate().for_each(|(i, f)| f.id = i);
        v
    })
}

fn read(db: &fontdb::Database, f: &fontdb::FaceInfo) -> Option<Font> {
    let path = match &f.source {
        fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => p.clone(),
        _ => return None,
    };
    let family = f.families.first()?.0.clone();
    let (cyrillic, full) = db.with_face_data(f.id, |d, i| {
        let face = ttf_parser::Face::parse(d, i).ok()?;
        let has = "Жяы".chars().all(|c| face.glyph_index(c).is_some_and(|g| g.0 != 0));
        let names: Vec<_> = face.names().into_iter().filter(|n| n.name_id == ttf_parser::name_id::FULL_NAME && n.is_unicode()).collect();
        // Сначала английское имя: на других языках одно начертание зовётся по-разному.
        let full = names.iter().find(|n| n.language_id == 0x0409).or(names.first()).and_then(|n| n.to_string());
        Some((has, full))
    })??;
    Some(Font {
        id: 0,
        name: full.unwrap_or_else(|| f.post_script_name.clone()),
        ps: f.post_script_name.clone(),
        family,
        weight: f.weight.0,
        italic: f.style != fontdb::Style::Normal,
        cyrillic,
        path,
        index: f.index,
    })
}

/// Файл шрифта. Из сборника (.ttc) браузер возьмёт только первое начертание, поэтому
/// остальные окно подключает по имени.
pub fn bytes(f: &Font) -> Option<Vec<u8>> {
    if f.index != 0 {
        return None;
    }
    std::fs::read(&f.path).ok()
}
