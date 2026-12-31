//! Установщик «Чистовика» одним файлом. К самой программе сзади приклеен архив с её файлами (это делает tools/build.mjs).
//! Он же без архива лежит в папке программы под именем «Удалить.exe».
//!   /S            без вопросов        /D=<папка>    куда ставить        /NOLINKS    без ярлыков и записи в «Приложения»
#![windows_subsystem = "windows"]

mod win;

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const NAME: &str = "Чистовик";
const REMOVER: &str = "Удалить.exe";
/// Всё, что мы кладём в папку программы. Удаляем только это: в выбранной папке могут лежать и чужие файлы.
const FOLDERS: [&str; 3] = ["app", "models", "runtime"];
const FILES: [&str; 4] = ["Чистовик.exe", "Чистовик.old.exe", "README.md", "ЛИЦЕНЗИИ.md"];

type Result<T> = std::result::Result<T, String>;

fn number(v: &str) -> Option<Vec<u32>> {
    let n: Vec<u32> = v.trim().split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (n.len() == 3).then_some(n)
}

/// Кладёт файл на место. Занятый (программа открыта) Windows заменить не даст, зато даст отодвинуть.
fn put(to: &Path, body: &[u8]) -> Result<()> {
    if fs::metadata(to).is_ok_and(|m| m.len() == body.len() as u64) && fs::read(to).is_ok_and(|b| b == body) {
        return Ok(());
    }
    let oops = |e: std::io::Error| format!("Не получилось записать {}: {e}", to.display());
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(oops)?;
    }
    let part = to.with_extension("part");
    File::create(&part).and_then(|mut f| f.write_all(body)).map_err(oops)?;
    if fs::rename(&part, to).is_err() {
        let old = to.with_extension("old.exe");
        let _ = fs::remove_file(&old);
        fs::rename(to, &old).and_then(|_| fs::rename(&part, to)).map_err(oops)?;
    }
    Ok(())
}

fn payload() -> Result<zip::ZipArchive<File>> {
    let me = std::env::current_exe().and_then(File::open).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(me).map_err(|_| "Файл установщика скачался не полностью. Скачайте его ещё раз.".to_string())
}

/// Какую версию несёт установщик.
fn version() -> Result<String> {
    let mut v = String::new();
    payload()?.by_name("app/current.txt").map_err(|e| e.to_string())?.read_to_string(&mut v).map_err(|e| e.to_string())?;
    Ok(v.trim().to_string())
}

fn install(dir: &Path, tick: &dyn Fn(u32)) -> Result<()> {
    let mut z = payload()?;
    let total: u64 = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().map(|f| f.size())).sum();
    let (mut done, mut new) = (0u64, String::new());
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = f.enclosed_name().filter(|_| f.is_file()) else { continue };
        let mut body = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut body).map_err(|_| "Файл установщика повреждён. Скачайте его ещё раз.".to_string())?;
        if name == Path::new("app/current.txt") {
            new = String::from_utf8_lossy(&body).trim().to_string();
        } else {
            put(&dir.join(name), &body)?;
        }
        done += body.len() as u64;
        tick((done * 100 / total.max(1)) as u32);
    }
    // Без неё движок положил бы модели в папку версии, и обновление их стёрло бы.
    fs::create_dir_all(dir.join("models")).map_err(|e| format!("Не создалась папка models: {e}"))?;
    // Последним: по этому файлу окно, открытое прямо сейчас, само перейдёт на новую версию. Более новую не откатываем.
    let now = dir.join("app").join("current.txt");
    if number(&fs::read_to_string(&now).unwrap_or_default()) < number(&new) {
        put(&now, new.as_bytes())?;
    }
    Ok(())
}

/// Открыта ли программа: её файл lock занят, пока она работает.
fn running(dir: &Path) -> bool {
    let lock = dir.join("data").join("lock");
    lock.exists() && OpenOptions::new().append(true).share_mode(0).open(lock).is_err()
}

fn remove(dir: &Path, chapters: bool) -> Result<()> {
    if running(dir) {
        return Err("«Чистовик» открыт. Закройте его и попробуйте ещё раз.".into());
    }
    let oops = |e: std::io::Error| format!("Удалилось не всё: {e}");
    for f in FOLDERS.iter().chain(chapters.then_some(&"data")) {
        if dir.join(f).is_dir() {
            fs::remove_dir_all(dir.join(f)).map_err(oops)?;
        }
    }
    for f in FILES {
        let _ = fs::remove_file(dir.join(f));
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |k: &str| args.iter().any(|a| a.eq_ignore_ascii_case(k));
    let me = std::env::current_exe().unwrap_or_default();
    let quiet = has("/S");
    let end = if me.file_name().is_some_and(|n| n == REMOVER) { uninstall(me.parent().unwrap_or(Path::new("")), quiet) } else { setup(&args, quiet, has("/NOLINKS")) };
    if let Err(e) = end {
        if quiet {
            eprintln!("{e}");
        } else {
            win::say(&e, true);
        }
        std::process::exit(1);
    }
}

fn setup(args: &[String], quiet: bool, bare: bool) -> Result<()> {
    let v = version()?;
    let mut dir = args.iter().find_map(|a| a.strip_prefix("/D=")).map(PathBuf::from).or_else(win::installed).unwrap_or_else(win::usual_place);
    let mut desk = true;
    if !quiet {
        loop {
            match win::ask_place(&v, &dir, &mut desk) {
                win::Go::Install => break,
                win::Go::Other => {
                    if let Some(d) = win::pick_folder() {
                        // Папка с чужими файлами не подходит: в ней делаем свою.
                        let empty = fs::read_dir(&d).map(|mut r| r.next().is_none()).unwrap_or(false);
                        dir = if empty || d.join("app").join("current.txt").is_file() || d.ends_with(NAME) { d } else { d.join(NAME) };
                    }
                }
                win::Go::Leave => return Ok(()),
            }
        }
    }
    if quiet {
        install(&dir, &|_| {})?;
    } else {
        let (share, out) = (Arc::new(AtomicU32::new(0)), Arc::new(Mutex::new(None)));
        let (s, o, d) = (share.clone(), out.clone(), dir.clone());
        let work = std::thread::spawn(move || {
            let r = install(&d, &|p| s.store(p.min(99), Relaxed));
            *o.lock().unwrap() = Some(r);
            s.store(100, Relaxed);
        });
        win::progress(&share);
        let _ = work.join();
        out.lock().unwrap().take().unwrap_or(Err("Установка прервалась.".into()))?;
    }
    if !bare {
        win::links(&dir, desk)?;
        win::register(&dir, &v);
    }
    if !quiet {
        if !win::has_webview() {
            return win::need_webview();
        }
        std::process::Command::new(dir.join("Чистовик.exe")).current_dir(&dir).spawn().map_err(|e| format!("Программа установлена, но не запустилась: {e}"))?;
    }
    Ok(())
}

fn uninstall(dir: &Path, quiet: bool) -> Result<()> {
    if !dir.join("app").join("current.txt").is_file() {
        return Err("Рядом нет «Чистовика», удалять нечего.".into());
    }
    let Some(chapters) = (if quiet { Some(false) } else { win::ask_remove() }) else { return Ok(()) };
    remove(dir, chapters)?;
    win::forget(dir);
    win::vanish(dir, REMOVER);
    if !quiet {
        win::say(if chapters { "«Чистовик» удалён." } else { "«Чистовик» удалён. Начатые главы остались в папке data." }, false);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_or_foreign_file_is_handled() {
        let d = std::env::temp_dir().join(format!("chistovik-setup-{}", std::process::id()));
        fs::create_dir_all(d.join("app")).unwrap();
        put(&d.join("app/a.txt"), b"1").unwrap();
        put(&d.join("app/a.txt"), b"22").unwrap();
        assert_eq!(fs::read(d.join("app/a.txt")).unwrap(), b"22");
        // Чужие файлы и главы переживают удаление.
        fs::write(d.join("чужое.txt"), "x").unwrap();
        fs::create_dir_all(d.join("data/chapters")).unwrap();
        remove(&d, false).unwrap();
        assert!(!d.join("app").exists() && d.join("чужое.txt").exists() && d.join("data/chapters").exists());
        fs::create_dir_all(d.join("app")).unwrap();
        let _held = OpenOptions::new().append(true).create(true).share_mode(0).open(d.join("data/lock")).unwrap();
        assert!(remove(&d, true).is_err() && d.join("app").exists(), "открытую программу не трогаем");
        drop(_held);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(number("0.10.0") > number("0.9.9") && number("") < number("0.0.1"));
    }
}
