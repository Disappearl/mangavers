//! Движок «Чистовика»: отдаёт интерфейс и выполняет работу по адресу 127.0.0.1.
//! Запускает его окно программы; закрылось окно — движок сохраняет всё и выходит.

use chistovik::api::{self, Ask, Req};
use chistovik::app::App;
use chistovik::models::near_exe;
use chistovik::update;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tiny_http::{Header, Response, Server};

/// Большие слои текста длинной ленты — самый крупный запрос.
const MAX_BODY: u64 = 1 << 30;

fn say(v: serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let dev = args.iter().any(|a| a == "--dev");
    update::keep_models();
    let root = near_exe("models").parent().map(Path::to_path_buf).unwrap_or_default();
    let data = arg("--data").map(PathBuf::from).unwrap_or_else(|| root.join("data"));
    let app = Arc::new(App::new(data, near_exe("ui"), root.join("fonts")));

    let server = Server::http(("127.0.0.1", arg("--port").and_then(|p| p.parse().ok()).unwrap_or(0u16))).map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    let token = match arg("--token") {
        Some(t) => t,
        None => {
            let mut b = [0u8; 24];
            getrandom::getrandom(&mut b).map_err(|e| anyhow::anyhow!("{e}"))?;
            chistovik::project::hex(&b)
        }
    };
    say(json!({ "port": port, "token": token, "version": update::VERSION }));
    update::refresh_shell();

    if !dev {
        // Окно закрылось — труба оборвалась.
        let a = app.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if let Some(n) = line.strip_prefix("window ").and_then(|n| n.trim().parse().ok()) {
                    a.window.store(n, std::sync::atomic::Ordering::Relaxed);
                }
            }
            a.halt();
            let _ = a.flush();
            std::process::exit(0);
        });
    }

    let a = app.clone();
    std::thread::spawn(move || watch(&a));

    let server = Arc::new(server);
    let gate = Arc::new(Gate { port, token });
    let hands: Vec<_> = (0..10)
        .map(|_| {
            let (s, app, gate) = (server.clone(), app.clone(), gate.clone());
            std::thread::spawn(move || {
                while let Ok(q) = s.recv() {
                    // Сбой в одном запросе не должен уронить движок.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(&app, &gate, q)));
                }
            })
        })
        .collect();
    for h in hands {
        let _ = h.join();
    }
    Ok(())
}

struct Gate {
    port: u16,
    token: String,
}

impl Gate {
    /// Пускает только своё окно: адрес должен быть местным, ключ — нашим.
    fn lets(&self, q: &tiny_http::Request, query: &HashMap<String, String>) -> bool {
        let head = |k: &'static str| q.headers().iter().find(|h| h.field.equiv(k)).map(|h| h.value.as_str()).unwrap_or("");
        let host = head("Host");
        let home = host == format!("127.0.0.1:{}", self.port) || host == format!("localhost:{}", self.port);
        let cookie = head("Cookie").split(';').any(|c| c.trim() == format!("chistovik{}={}", self.port, self.token));
        home && (cookie || query.get("key") == Some(&self.token))
    }
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k, v).expect("заголовок без странных букв")
}

fn answer(app: &Arc<App>, gate: &Gate, mut q: tiny_http::Request) {
    let (path, tail) = q.url().split_once('?').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((q.url().to_string(), String::new()));
    let query: HashMap<String, String> = tail.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (decode(k), decode(v))).collect();
    if !gate.lets(&q, &query) {
        let _ = q.respond(Response::from_string("Откройте программу «Чистовик».").with_status_code(403));
        return;
    }
    let mut body = Vec::new();
    if q.as_reader().take(MAX_BODY).read_to_end(&mut body).is_err() {
        return;
    }
    let req = Req { method: q.method().to_string(), path: decode(&path), query, body };
    match api::handle(app, &req) {
        Ok((r, ask)) => {
            let keep = if r.forever { "private, max-age=31536000, immutable" } else { "no-store" };
            let mut res = Response::from_data(r.body).with_header(header("Content-Type", r.mime)).with_header(header("Cache-Control", keep));
            if req.query.contains_key("key") {
                let c = format!("chistovik{}={}; Path=/; HttpOnly; SameSite=Strict", gate.port, gate.token);
                res = res.with_header(header("Set-Cookie", &c));
            }
            let _ = q.respond(res);
            match ask {
                Ask::Switch(back) => say(json!({ "do": "switch", "back": back })),
                Ask::Bye => say(json!({ "do": "bye" })),
                Ask::Asking => say(json!({ "do": "asking" })),
                Ask::Nothing => {}
            }
        }
        Err(e) => {
            let text = json!({ "error": e.to_string() }).to_string();
            let _ = q.respond(Response::from_string(text).with_status_code(400).with_header(header("Content-Type", "application/json")));
        }
    }
}

/// Раз в секунду: не поправили ли интерфейс, не лежит ли рядом новая версия, не пора ли освободить видеопамять.
fn watch(app: &App) {
    let stamp = |dir: &Path| -> Option<SystemTime> {
        std::fs::read_dir(dir).ok()?.flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max()
    };
    let mut ui = stamp(&app.ui);
    let mut told = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = stamp(&app.ui);
        if now != ui {
            ui = now;
            app.emit(json!({ "kind": "reload" }));
        }
        let next = update::wanted();
        if next.is_some() && next != told {
            app.emit(json!({ "kind": "next", "version": next }));
        }
        told = next;
        app.autosave(Duration::from_secs(2));
        app.rest();
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let byte = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match byte {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(if b[i] == b'+' { b' ' } else { b[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
