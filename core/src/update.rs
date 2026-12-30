//! Обновление на ходу. Код программы лежит в app/<версия>, рабочая версия названа в app/current.txt.
//! Новая версия кладётся рядом, подпись проверяется, и окно переходит на неё, не закрываясь.

use crate::app::App;
use crate::models::{near_exe, SPECS};
use crate::project::{hex, write_safe};
use anyhow::{anyhow, bail, Context, Result};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "Disappearl/mangavers";
/// Открытая половина ключа выпуска; закрытая лежит у автора в ~/.chistovik.
const KEY: &str = include_str!("../release-key.pub");

#[derive(Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub sha256: String,
    pub size: u64,
    pub sig: String,
}

/// Строка, которую подписывает автор выпуска.
pub fn signed_text(version: &str, sha256: &str) -> String {
    format!("chistovik {version} {sha256}")
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.len() % 2 == 0).then(|| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect())?
}

fn check_sign(m: &Manifest, key: &str) -> Result<()> {
    let key: [u8; 32] = unhex(key).and_then(|k| k.try_into().ok()).ok_or_else(|| anyhow!("в программе нет ключа выпуска"))?;
    let sig: [u8; 64] = unhex(&m.sig).and_then(|k| k.try_into().ok()).ok_or_else(|| anyhow!("подпись обновления повреждена"))?;
    VerifyingKey::from_bytes(&key)?
        .verify_strict(signed_text(&m.version, &m.sha256).as_bytes(), &Signature::from_bytes(&sig))
        .map_err(|_| anyhow!("подпись обновления не сошлась, ставить его нельзя"))
}

fn parts(v: &str) -> Option<Vec<u32>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}

pub fn newer(a: &str, b: &str) -> bool {
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a.len() == 3 && a > b)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).user_agent("chistovik").build()
}

/// Откуда брать обновления. Другой адрес нужен проверкам; подделать выпуск он не поможет — подпись всё равно наша.
fn source(file: &str) -> String {
    let base = std::env::var("CHISTOVIK_UPDATES").unwrap_or_else(|_| format!("https://github.com/{REPO}/releases/latest/download"));
    format!("{base}/{file}")
}

fn latest() -> Result<Option<Manifest>> {
    match agent().get(&source("update.json")).call() {
        Ok(r) => Ok(Some(r.into_json()?)),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(anyhow!("GitHub не ответил: {e}")),
    }
}

/// null — на GitHub ещё ничего не выложено; `fresh` — выложенное новее нашего.
pub fn check() -> Result<Value> {
    let Some(m) = latest()? else { return Ok(Value::Null) };
    let fresh = newer(&m.version, VERSION);
    if fresh {
        check_sign(&m, KEY)?;
    }
    Ok(json!({ "version": m.version, "notes": m.notes, "size": m.size, "fresh": fresh }))
}

/// Папка, где лежат версии: <программа>/app.
fn home() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let app = exe.parent().and_then(Path::parent).ok_or_else(|| anyhow!("не нашлась папка программы"))?;
    if app.join("current.txt").is_file() {
        Ok(app.to_path_buf())
    } else {
        bail!("Обновлять можно только установленную программу, эта запущена из папки сборки.")
    }
}

pub fn install(app: &App) -> Result<()> {
    let home = home()?;
    let m = latest()?.filter(|m| newer(&m.version, VERSION)).ok_or_else(|| anyhow!("У вас уже последняя версия."))?;
    check_sign(&m, KEY)?;
    let zip = app.data.join("update.zip");
    fetch(&source("chistovik-update.zip"), &zip, m.size, &m.sha256, |k| app.emit(json!({ "kind": "download", "what": "update", "share": k })))?;
    unpack(&zip, &home, &m.version)?;
    let _ = std::fs::remove_file(&zip);
    write_safe(&home.join("current.txt"), m.version.as_bytes())
}

fn unpack(zip: &Path, home: &Path, version: &str) -> Result<()> {
    let (tmp, to) = (home.join(format!("{version}.new")), home.join(version));
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)?;
    }
    zip::ZipArchive::new(std::fs::File::open(zip)?)?.extract(&tmp).context("архив обновления не распаковался")?;
    if !tmp.join("chistovik-core.exe").is_file() || !tmp.join("ui").join("index.html").is_file() {
        bail!("в обновлении не хватает файлов");
    }
    if !to.exists() {
        std::fs::rename(&tmp, &to)?;
    }
    Ok(())
}

/// Какую версию велено запускать; отличается от нашей — пора переходить.
pub fn wanted() -> Option<String> {
    let v = std::fs::read_to_string(home().ok()?.join("current.txt")).ok()?.trim().to_string();
    let mine = std::env::current_exe().ok()?.parent()?.file_name()?.to_string_lossy().to_string();
    (v != mine && !v.is_empty()).then_some(v)
}

/// Окно обновляется вместе с версией: её движок приносит с собой shell.exe и подменяет им файл программы.
/// Открытое окно Windows держит, но переименовать даёт; новое откроется при следующем запуске.
pub fn refresh_shell() {
    let (Ok(home), Ok(me)) = (home(), std::env::current_exe()) else { return };
    let (Some(root), Some(dir)) = (home.parent(), me.parent()) else { return };
    let (new, now, old) = (dir.join("shell.exe"), root.join("Чистовик.exe"), root.join("Чистовик.old.exe"));
    let _ = std::fs::remove_file(&old);
    let (Ok(want), Ok(have)) = (std::fs::read(&new), std::fs::read(&now)) else { return };
    if want == have || std::fs::rename(&now, &old).is_err() {
        return;
    }
    if std::fs::copy(&new, &now).is_err() {
        let _ = std::fs::remove_file(&now);
        let _ = std::fs::rename(&old, &now);
    }
}

/// Скачивает файл, проверяет размер и сумму и только потом кладёт на место.
fn fetch(url: &str, to: &Path, size: u64, sha256: &str, tick: impl Fn(f32)) -> Result<()> {
    let tmp = to.with_extension("part");
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut from = agent().get(url).call().map_err(|e| anyhow!("не скачалось: {e}"))?.into_reader().take(size + 1);
    let mut file = std::fs::File::create(&tmp)?;
    let (mut hash, mut got, mut told) = (Sha256::new(), 0u64, 0.0f32);
    let mut buf = vec![0u8; 1 << 18];
    loop {
        let n = from.read(&mut buf).context("связь оборвалась")?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n])?;
        hash.update(&buf[..n]);
        got += n as u64;
        let share = got as f32 / size.max(1) as f32;
        if share - told > 0.01 {
            told = share;
            tick(share);
        }
    }
    drop(file);
    if got != size || hex(&hash.finalize()) != sha256 {
        let _ = std::fs::remove_file(&tmp);
        bail!("файл скачался не целиком или изменился, попробуйте ещё раз");
    }
    std::fs::rename(&tmp, to)?;
    Ok(())
}

pub fn models() -> Value {
    let dir = near_exe("models");
    SPECS
        .iter()
        .map(|s| {
            let ok = std::fs::metadata(dir.join(s.file)).is_ok_and(|m| m.len() == s.size);
            json!({ "file": s.file, "title": s.title, "size": s.size, "source": s.source, "extra": s.extra, "ok": ok })
        })
        .collect()
}

pub fn fetch_models(app: &App, extra: bool) -> Result<()> {
    let dir = near_exe("models");
    for s in SPECS.iter().filter(|s| extra || !s.extra) {
        if !std::fs::metadata(dir.join(s.file)).is_ok_and(|m| m.len() == s.size) {
            fetch(s.url, &dir.join(s.file), s.size, s.sha256, |k| app.emit(json!({ "kind": "download", "what": s.title, "share": k })))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn only_a_newer_version_counts() {
        assert!(newer("0.2.0", "0.1.9") && newer("0.10.0", "0.9.0"));
        assert!(!newer("0.1.0", "0.1.0") && !newer("0.0.9", "0.1.0") && !newer("мусор", "0.1.0") && !newer("../1.0.0", "0.1.0"));
    }

    #[test]
    fn a_foreign_signature_is_refused() {
        let mine = SigningKey::from_bytes(&[7; 32]);
        let key = hex(mine.verifying_key().as_bytes());
        let mut m = Manifest { version: "1.0.0".into(), notes: String::new(), sha256: "ab".into(), size: 1, sig: String::new() };
        m.sig = hex(&mine.sign(signed_text("1.0.0", "ab").as_bytes()).to_bytes());
        assert!(check_sign(&m, &key).is_ok());
        m.version = "2.0.0".into();
        assert!(check_sign(&m, &key).is_err());
        m.sig = hex(&SigningKey::from_bytes(&[8; 32]).sign(signed_text("2.0.0", "ab").as_bytes()).to_bytes());
        assert!(check_sign(&m, &key).is_err());
    }
}
