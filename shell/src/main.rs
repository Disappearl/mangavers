//! Окно «Чистовика». Сам код программы живёт в app/<версия>, окно только запускает движок и показывает его страницу.
//! Поэтому новая версия ставится, пока программа открыта: поднимаем новый движок, закрываем старый, меняем страницу.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::{fs::OpenOptionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, DragDropEvent, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use windows::core::{w, HSTRING};
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONWARNING, SW_RESTORE};

const NAME: &str = "Чистовик";
const NO_CONSOLE: u32 = 0x0800_0000;

fn warn(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(NAME), MB_ICONWARNING) };
}

struct Core {
    id: u64,
    version: String,
    child: Child,
    /// Пока труба открыта, движок работает; закрылась — сохраняет всё и выходит.
    life: Option<ChildStdin>,
    port: u64,
    token: String,
}

impl Core {
    fn url(&self, tail: &str) -> Url {
        format!("http://127.0.0.1:{}/?key={}{tail}", self.port, self.token).parse().expect("местный адрес")
    }

    fn close(mut self) {
        drop(self.life.take());
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
    }
}

struct Shell {
    root: PathBuf,
    core: Mutex<Option<Core>>,
    ids: AtomicU64,
    leaving: AtomicBool,
    /// Страницу спросили, можно ли закрываться, и она ещё не отозвалась.
    asked: AtomicBool,
    crashes: Mutex<Vec<Instant>>,
    news: mpsc::Sender<(u64, Value)>,
}

fn number(v: &str) -> Option<Vec<u32>> {
    let n: Vec<u32> = v.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (n.len() == 3).then_some(n)
}

impl Shell {
    fn app(&self) -> PathBuf {
        self.root.join("app")
    }

    fn current(&self) -> String {
        std::fs::read_to_string(self.app().join("current.txt")).unwrap_or_default().trim().to_string()
    }

    fn set_current(&self, v: &str) {
        let _ = std::fs::write(self.app().join("current.txt"), v);
    }

    /// Все целые версии, новые первыми.
    fn versions(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.app())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| number(n).is_some() && self.app().join(n).join("chistovik-core.exe").is_file())
            .collect();
        v.sort_by_key(|n| std::cmp::Reverse(number(n)));
        v
    }

    /// Запускает движок и ждёт, пока он назовёт свой адрес.
    fn start(&self, version: &str) -> Result<Core, String> {
        if number(version).is_none() {
            return Err(format!("непонятная версия «{version}»"));
        }
        let dir = self.app().join(version);
        let data = self.root.join("data");
        let _ = std::fs::create_dir_all(&data);
        let log = OpenOptions::new().create(true).append(true).open(data.join("core.log")).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut child = Command::new(dir.join("chistovik-core.exe"))
            .arg("--data")
            .arg(&data)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .creation_flags(NO_CONSOLE)
            .spawn()
            .map_err(|e| format!("движок {version} не запустился: {e}"))?;
        let id = self.ids.fetch_add(1, SeqCst);
        let life = child.stdin.take();
        let out = BufReader::new(child.stdout.take().expect("труба движка"));
        let (tx, rx) = mpsc::channel::<Value>();
        let news = self.news.clone();
        std::thread::spawn(move || {
            let mut lines = out.lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok());
            if let Some(first) = lines.next() {
                let _ = tx.send(first);
                lines.for_each(|v| drop(news.send((id, v))));
            }
            let _ = news.send((id, json!({ "do": "gone" })));
        });
        let hello = rx.recv_timeout(Duration::from_secs(15)).ok();
        match hello.as_ref().and_then(|h| Some((h["port"].as_u64()?, h["token"].as_str()?.to_string()))) {
            Some((port, token)) => Ok(Core { id, version: version.into(), child, life, port, token }),
            None => {
                let _ = child.kill();
                Err(format!("движок {version} не ответил"))
            }
        }
    }

    /// Первый запуск: назначенная версия, а если она сломана — ближайшая живая.
    fn first(&self) -> Result<Core, String> {
        let want = self.current();
        let mut why = match self.start(&want) {
            Ok(c) => return Ok(c),
            Err(e) => e,
        };
        for v in self.versions().into_iter().filter(|v| *v != want) {
            match self.start(&v) {
                Ok(c) => {
                    self.set_current(&v);
                    return Ok(c);
                }
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// Держим рабочую версию и одну предыдущую, остальное убираем.
    fn tidy(&self, now: &str) {
        for v in self.versions().into_iter().filter(|v| number(v) < number(now)).skip(1) {
            let _ = std::fs::remove_dir_all(self.app().join(v));
        }
    }
}

fn page(app: &AppHandle, js: &str) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(js);
    }
}

/// Показывает страницу движка и говорит ему, над каким окном открывать выбор файлов.
fn show(app: &AppHandle, core: &mut Core, tail: &str) {
    if let Some(w) = app.get_webview_window("main") {
        tell_window(&w, core);
        let _ = w.navigate(core.url(tail));
    }
}

fn tell_window(w: &tauri::WebviewWindow, core: &mut Core) {
    if let (Ok(h), Some(life)) = (w.hwnd(), core.life.as_mut()) {
        let _ = writeln!(life, "window {}", h.0 as isize).and_then(|_| life.flush());
    }
}

/// Слушает движок: пора перейти на новую версию, всё сохранено перед выходом, движок упал.
fn listen(app: AppHandle, sh: Arc<Shell>, rx: mpsc::Receiver<(u64, Value)>) {
    for (id, v) in rx {
        let mine = sh.core.lock().unwrap().as_ref().is_some_and(|c| c.id == id);
        if !mine {
            continue;
        }
        let back = v["back"].as_str().filter(|b| b.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("").to_string();
        match v["do"].as_str() {
            Some("switch") => {
                let want = sh.current();
                match sh.start(&want) {
                    Ok(new) => {
                        // Сначала старый движок дописывает и закрывается, потом новый открывает главу.
                        let old = sh.core.lock().unwrap().replace(new);
                        let from = old.as_ref().map(|c| c.version.clone()).unwrap_or_default();
                        if let Some(old) = old {
                            old.close();
                        }
                        if let Some(c) = sh.core.lock().unwrap().as_mut() {
                            show(&app, c, &format!("&back={back}&from={from}"));
                        }
                        sh.tidy(&want);
                    }
                    Err(e) => {
                        if let Some(c) = sh.core.lock().unwrap().as_ref() {
                            sh.set_current(&c.version);
                        }
                        page(&app, &format!("chistovik.stay({})", json!(format!("Новая версия не запустилась, работаем на прежней: {e}"))));
                    }
                }
            }
            Some("asking") => sh.asked.store(false, SeqCst),
            Some("bye") => leave(&app, &sh),
            Some("gone") if !sh.leaving.load(SeqCst) => {
                let dead = sh.core.lock().unwrap().take();
                let often = {
                    let mut c = sh.crashes.lock().unwrap();
                    c.retain(|t| t.elapsed() < Duration::from_secs(60));
                    c.push(Instant::now());
                    c.len() > 3
                };
                let next = if often { Err("движок закрывается сразу после запуска".to_string()) } else { sh.start(&dead.map(|d| d.version).unwrap_or_else(|| sh.current())) };
                match next {
                    Ok(mut c) => {
                        show(&app, &mut c, "&crash=1");
                        *sh.core.lock().unwrap() = Some(c);
                    }
                    Err(e) => {
                        warn(&format!("Программа не может продолжить: {e}.\n\nПодробности в файле data\\core.log. Сделанное сохранено."));
                        app.exit(1);
                    }
                }
            }
            _ => {}
        }
    }
}

fn leave(app: &AppHandle, sh: &Shell) {
    if sh.leaving.swap(true, SeqCst) {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let core = sh.core.lock().unwrap().take();
    if let Some(c) = core {
        c.close();
    }
    app.exit(0);
}

/// Окно открывается там, где его закрыли.
fn place(file: &Path) -> Option<([f64; 4], bool)> {
    let v: Value = serde_json::from_reader(File::open(file).ok()?).ok()?;
    let n = |k: &str| v[k].as_f64();
    Some(([n("x")?, n("y")?, n("w")?, n("h")?], v["max"].as_bool().unwrap_or(false)))
}

fn main() {
    // Битую версию Windows не должна показывать своим окном: об этом скажем сами и останемся на прежней.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let root = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let data = root.join("data");
    let _ = std::fs::create_dir_all(&data);
    let Ok(_one) = OpenOptions::new().append(true).create(true).share_mode(0).open(data.join("lock")) else {
        unsafe {
            match FindWindowW(None, w!("Чистовик")) {
                Ok(h) => {
                    let _ = ShowWindow(h, SW_RESTORE);
                    let _ = SetForegroundWindow(h);
                }
                Err(_) => warn("Не могу писать в папку программы. Положите её туда, где есть право на запись, например в Документы."),
            }
        }
        return;
    };

    let (news, rx) = mpsc::channel();
    let sh = Arc::new(Shell { root, core: Mutex::new(None), ids: AtomicU64::new(1), leaving: AtomicBool::new(false), asked: AtomicBool::new(false), crashes: Mutex::new(vec![]), news });
    let core = match sh.first() {
        Ok(c) => c,
        Err(e) => return warn(&format!("Не открылось: {e}.\n\nПроверьте, что папки app, models и runtime лежат рядом с программой.")),
    };
    sh.tidy(&core.version);
    let url = core.url("");
    *sh.core.lock().unwrap() = Some(core);

    let spot = data.join("window.json");
    let (keep, events) = (spot.clone(), sh.clone());
    let made = tauri::Builder::default()
        .setup(move |t| {
            let mut b = WebviewWindowBuilder::new(t, "main", WebviewUrl::External(url))
                .title(NAME)
                .decorations(false)
                .shadow(true)
                .inner_size(1440.0, 900.0)
                .min_inner_size(980.0, 620.0)
                .background_color(tauri::window::Color(0x2b, 0x2d, 0x31, 255))
                .data_directory(data.join("webview"))
                .on_navigation(|u| u.host_str() == Some("127.0.0.1"));
            match place(&spot) {
                Some(([x, y, w, h], max)) => b = b.position(x, y).inner_size(w, h).maximized(max),
                None => b = b.center(),
            }
            let window = b.build()?;
            // Монитор могли отключить: окно за краем экрана возвращаем на середину.
            if window.current_monitor().ok().flatten().is_none() {
                let _ = window.center();
            }
            if let Some(c) = sh.core.lock().unwrap().as_mut() {
                tell_window(&window, c);
            }
            let app = t.handle().clone();
            std::thread::spawn(move || listen(app, sh, rx));
            Ok(())
        })
        .on_window_event(move |win, e| match e {
            WindowEvent::DragDrop(d) => {
                let js = match d {
                    DragDropEvent::Enter { .. } => "chistovik.hover(true)".into(),
                    DragDropEvent::Leave => "chistovik.hover(false)".into(),
                    DragDropEvent::Drop { paths, .. } => format!("chistovik.drop({})", json!(paths)),
                    _ => return,
                };
                page(win.app_handle(), &js);
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if events.leaving.load(SeqCst) || events.asked.swap(true, SeqCst) {
                    return;
                }
                let max = win.is_maximized().unwrap_or(false);
                let k = win.scale_factor().unwrap_or(1.0);
                if let (false, false, Ok(p), Ok(s)) = (max, win.is_minimized().unwrap_or(false), win.outer_position(), win.inner_size()) {
                    let v = json!({ "x": p.x as f64 / k, "y": p.y as f64 / k, "w": s.width as f64 / k, "h": s.height as f64 / k, "max": false });
                    let _ = std::fs::write(&keep, v.to_string());
                } else if let Some(([x, y, w, h], _)) = place(&keep) {
                    let _ = std::fs::write(&keep, json!({ "x": x, "y": y, "w": w, "h": h, "max": max }).to_string());
                }
                // Страница спросит человека, если есть что терять, допишет всё и попрощается; молчит — уходим сами.
                page(win.app_handle(), "chistovik.ask ? chistovik.ask() : chistovik.bye()");
                let (app, sh) = (win.app_handle().clone(), events.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(4));
                    if sh.asked.load(SeqCst) {
                        leave(&app, &sh);
                    }
                });
            }
            _ => {}
        })
        .run(tauri::generate_context!());
    if let Err(e) = made {
        warn(&format!("Окно не открылось: {e}"));
    }
}
