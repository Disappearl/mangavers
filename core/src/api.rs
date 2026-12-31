//! Запросы окна: всё, что умеет движок, по адресу 127.0.0.1 с одноразовым ключом.

use crate::app::{App, Batch, Stroke};
use crate::project::{read_json, read_own, write_safe, Project};
use crate::{fonts, update};
use anyhow::{anyhow, bail, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub body: Vec<u8>,
}

pub struct Res {
    pub mime: &'static str,
    pub body: Vec<u8>,
    /// Адрес содержит номер правки — ответ можно хранить вечно.
    pub forever: bool,
}

impl Res {
    fn new(mime: &'static str, body: Vec<u8>, forever: bool) -> Res {
        Res { mime, body, forever }
    }
}

impl Req {
    fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.body).map_err(|e| anyhow!("запрос не разобран: {e}"))
    }

    fn num(&self, k: &str) -> Result<u32> {
        self.query.get(k).and_then(|v| v.parse().ok()).ok_or_else(|| anyhow!("нет числа {k}"))
    }

    fn arg(&self, k: &str) -> &str {
        self.query.get(k).map(String::as_str).unwrap_or("")
    }
}

/// Просьбы, которые выполняет оболочка окна.
pub enum Ask {
    Nothing,
    /// Перейти на новую версию и открыть там эту главу.
    Switch(String),
    /// Всё сохранено, окно можно закрывать.
    Bye,
    /// Человека спрашивают, закрывать ли: окну ждать.
    Asking,
}

/// Окно программы — хозяин системных окон выбора: без него они прячутся за программой.
struct Owner(std::num::NonZeroIsize);

impl raw_window_handle::HasWindowHandle for Owner {
    fn window_handle(&self) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = raw_window_handle::Win32WindowHandle::new(self.0);
        // Номер окна прислала сама оболочка, окно живёт дольше движка.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(h.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for Owner {
    fn display_handle(&self) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

fn dialog(app: &App) -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    match std::num::NonZeroIsize::new(app.window.load(std::sync::atomic::Ordering::Relaxed)) {
        Some(h) => d.set_parent(&Owner(h)),
        None => d,
    }
}

pub fn handle(app: &Arc<App>, q: &Req) -> Result<(Res, Ask)> {
    let parts: Vec<&str> = q.path.trim_matches('/').split('/').collect();
    if parts[0] != "api" {
        return Ok((file(&app.ui, &q.path)?, Ask::Nothing));
    }
    let mut ask = Ask::Nothing;
    let post = q.method == "POST";
    let v = match (post, &parts[1..]) {
        (false, ["state"]) => state(app)?,
        (false, ["events"]) => app.events(q.arg("since").parse().ok()),
        (true, ["settings"]) => {
            let v: Value = q.json()?;
            write_safe(&app.data.join("settings.json"), &serde_json::to_vec_pretty(&v)?)?;
            json!(true)
        }

        (true, ["open"]) => {
            let v: Vec<PathBuf> = q.json()?;
            opened(app, app.open(&v)?)
        }
        (true, ["reopen"]) => opened(app, app.reopen(&q.json::<String>()?)?),
        (true, ["close"]) => {
            app.close()?;
            json!(true)
        }
        (true, ["forget"]) => {
            app.forget(&q.json::<String>()?)?;
            recent(app)
        }
        (true, ["pick", what]) => {
            let d = dialog(app);
            let v: Option<Vec<PathBuf>> = match *what {
                "folder" => d.set_title("Папка с главой").pick_folder().map(|p| vec![p]),
                "files" => d
                    .set_title("Страницы или архив")
                    .add_filter("Страницы и архивы", &["jpg", "jpeg", "png", "webp", "bmp", "zip", "cbz"])
                    .pick_files(),
                "out" => d.set_title("Куда сохранить").pick_folder().map(|p| vec![p]),
                _ => bail!("нет такого окна"),
            };
            json!(v)
        }
        (false, ["typertools"]) => typertools()?,
        (true, ["save-file"]) => {
            // Библиотека стилей в файл, чтобы отдать коллеге.
            let (name, text): (String, String) = q.json()?;
            let to = dialog(app).set_title("Сохранить стили").set_file_name(name).add_filter("Стили", &["json"]).save_file();
            if let Some(p) = &to {
                std::fs::write(p, text)?;
            }
            json!(to)
        }
        (true, ["reveal"]) => {
            let p: PathBuf = q.json()?;
            if !p.is_dir() {
                bail!("Папки уже нет.");
            }
            std::process::Command::new("explorer").arg(p).spawn()?;
            json!(true)
        }

        (true, ["chapter"]) => {
            // Правки главы целиком: сценарий, направление чтения, текущая страница.
            let v: Value = q.json()?;
            let _here = app.here(q.arg("c"))?;
            if let Some(r) = v["rtl"].as_bool() {
                app.turn(r)?;
            }
            app.with(|p| {
                if let Some(s) = v.get("script") {
                    p.script = s.clone();
                }
                if let Some(a) = v["at"].as_u64() {
                    p.at = (a as usize).min(p.pages.len() - 1);
                }
            })?;
            app.save()?;
            // С новым направлением у мест другой порядок.
            json!(app.with(|p| v["rtl"].is_boolean().then(|| p.pages.iter().map(|m| json!({ "regions": m.regions, "detected": m.detected })).collect::<Vec<_>>()))?)
        }
        (true, ["batch"]) => {
            let _here = app.here(q.arg("c"))?;
            app.batch(q.json::<Batch>()?)?;
            json!(true)
        }
        (true, ["cancel"]) => {
            app.cancel();
            json!(true)
        }

        (false, ["fonts"]) => json!(fonts::all(&app.fonts)),
        (false, ["font", id]) => {
            let all = fonts::all(&app.fonts);
            let f = id.parse().ok().and_then(|i: usize| all.get(i)).ok_or_else(|| anyhow!("нет такого шрифта"))?;
            let b = fonts::bytes(f).ok_or_else(|| anyhow!("шрифт из сборника"))?;
            return Ok((Res::new("font/ttf", b, false), ask));
        }

        (false, ["update"]) => update::check()?,
        (true, ["update"]) => {
            update::install(app)?;
            json!(true)
        }
        (true, ["models"]) => {
            update::fetch_models(app, q.json::<Value>()? == json!(true))?;
            update::models()
        }
        (true, ["switch"]) => {
            if app.is_busy() {
                bail!("Идёт клин, перейду на новую версию после него.");
            }
            app.flush()?;
            ask = Ask::Switch(app.current().map(|p| p.id).unwrap_or_default());
            json!(true)
        }
        (true, ["asking"]) => {
            ask = Ask::Asking;
            json!(true)
        }
        (true, ["bye"]) => {
            app.halt();
            let _ = app.flush();
            ask = Ask::Bye;
            json!(true)
        }

        (p, ["page", n, act]) => {
            let i: usize = n.parse()?;
            return page(app, q, p, i, act).map(|r| (r, ask));
        }
        _ => bail!("нет такого запроса"),
    };
    Ok((as_json(&v)?, ask))
}

fn as_json(v: &Value) -> Result<Res> {
    Ok(Res::new("application/json", serde_json::to_vec(v)?, false))
}

fn page(app: &Arc<App>, q: &Req, post: bool, i: usize, act: &str) -> Result<Res> {
    let _here = app.here(q.arg("c"))?;
    let v = match (post, act) {
        (false, "tile") => {
            let at = [q.num("x")?, q.num("y")?, q.num("w")?, q.num("h")?];
            return Ok(Res::new("application/octet-stream", app.tile(i, q.arg("layer") == "orig", at)?, true));
        }
        (false, "thumb") => return Ok(Res::new("image/jpeg", app.thumb(i)?, true)),
        (true, "detect") => json!(app.detect(i, q.arg("again") == "1")?),
        (true, "clean") => app.clean(i, &q.json::<Vec<u32>>()?, q.arg("engine"), "hand")?,
        (true, "restore") => app.restore(i, &q.json::<Vec<u32>>()?)?,
        (true, "stroke") => app.stroke(i, &q.json::<Stroke>()?)?,
        (true, "undo") => app.step(i, true)?,
        (true, "redo") => app.step(i, false)?,
        (true, "off") => {
            let v: Value = q.json()?;
            app.set_off(i, v["id"].as_u64().unwrap_or(0) as u32, v["off"].as_bool().unwrap_or(false))?;
            json!(true)
        }
        (true, "fit") => {
            #[derive(serde::Deserialize)]
            struct Wish {
                lines: Vec<crate::sense::Line>,
                spots: Vec<u32>,
            }
            let a: Wish = q.json()?;
            app.fit(i, &a.lines, &a.spots)?
        }
        (true, "saved") => {
            // Каким страница ушла в файл: окно сверяет с этим, есть ли что терять при закрытии.
            let v: String = q.json()?;
            app.meta(i)?;
            app.with(|p| p.pages[i].saved = v)?;
            app.save()?;
            json!(true)
        }
        (true, "texts") => {
            let v: Value = q.json()?;
            app.meta(i)?;
            app.with(|p| p.pages[i].texts = v)?;
            app.save()?;
            json!(true)
        }
        (true, "export") => {
            let dir = Path::new(q.arg("dir"));
            if !dir.is_absolute() {
                bail!("Не выбрана папка.");
            }
            let out = app.export(i, dir, q.arg("format"), q.num("quality").unwrap_or(95) as u8, &q.body)?;
            let stale = q.arg("orig") == "1" && !app.keep_original(i, &out)?;
            json!({ "file": out, "stale": stale })
        }
        _ => bail!("нет такого запроса"),
    };
    as_json(&v)
}

fn opened(app: &Arc<App>, p: Project) -> Value {
    let a = app.clone();
    std::thread::spawn(move || a.warm());
    json!(p)
}

/// Стили из TyperTools, расширения фотошопа; None — его на компьютере нет. Текст, который человек там набирает, не берём.
fn typertools() -> Result<Value> {
    let file = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Adobe\CEP\extensions\typertools\storage");
    let mut v: Value = read_json(&file).map_err(|_| anyhow!("Файл стилей TyperTools не читается."))?.unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("text");
    }
    Ok(v)
}

fn recent(app: &App) -> Value {
    Project::recent(&app.data)
        .iter()
        .map(|p| {
            let texts = p.pages.iter().filter(|m| m.texts.as_array().is_some_and(|t| !t.is_empty())).count();
            let cleaned = p.pages.iter().filter(|m| m.cleaned).count();
            let gone = !p.pages.iter().any(|m| m.path.is_file());
            json!({ "id": p.id, "title": p.title, "dir": p.dir, "pages": p.pages.len(), "cleaned": cleaned, "typed": texts, "touched": p.touched, "gone": gone })
        })
        .collect()
}

fn state(app: &App) -> Result<Value> {
    // Пустые настройки окно сразу перезапишет своими, поэтому пустыми они бывают, только если прежних нет.
    let (settings, broken) = read_own::<Value>(&app.data.join("settings.json"))?;
    Ok(json!({
        "version": update::VERSION,
        "models": update::models(),
        "settings": settings.unwrap_or(json!({})),
        "broken": broken,
        "recent": recent(app),
        "chapter": app.current(),
    }))
}

fn file(ui: &Path, path: &str) -> Result<Res> {
    let name = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
    if name.split(['/', '\\']).any(|p| p.is_empty() || p.starts_with('.') || p.contains(':')) {
        bail!("нет такого файла");
    }
    let mime = match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    };
    Ok(Res::new(mime, std::fs::read(ui.join(name)).map_err(|_| anyhow!("нет файла {name}"))?, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_outside_the_interface_are_refused() {
        for p in ["/../Cargo.toml", "/a/../../x", "/C:/Windows/win.ini", "//server/x", "/.git/config", "/..\\x"] {
            assert!(file(Path::new("."), p).is_err(), "{p}");
        }
    }
}
