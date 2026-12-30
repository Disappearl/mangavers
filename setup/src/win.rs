//! Всё, что спрашивает и пишет Windows: окна, ярлыки, список приложений.

use crate::NAME;
use std::cell::Cell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::core::{w, Interface, BOOL, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::{RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellLinkW, SHGetKnownFolderPath, ShellLink, FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, SendMessageW, MB_ICONINFORMATION, MB_ICONWARNING};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Chistovik");
const WEBVIEW: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
const SETUP: &str = "Установка «Чистовика»";
const NO_CONSOLE: u32 = 0x0800_0000;

pub enum Go {
    Install,
    Other,
    Leave,
}

pub fn say(text: &str, bad: bool) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(NAME), if bad { MB_ICONWARNING } else { MB_ICONINFORMATION }) };
}

struct Page<'a> {
    title: &'a str,
    head: &'a str,
    text: &'a str,
    buttons: &'a [(i32, &'a str)],
    tick: Option<(&'a str, bool)>,
}

/// Показывает окно и возвращает нажатую кнопку и галочку.
fn dialog(p: Page) -> (i32, bool) {
    let s = |t: &str| HSTRING::from(t);
    let (title, head, text, tick) = (s(p.title), s(p.head), s(p.text), s(p.tick.map(|t| t.0).unwrap_or("")));
    let names: Vec<HSTRING> = p.buttons.iter().map(|b| s(b.1)).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = p.buttons.iter().zip(&names).map(|(b, n)| TASKDIALOG_BUTTON { nButtonID: b.0, pszButtonText: PCWSTR(n.as_ptr()) }).collect();
    let mut c = TASKDIALOGCONFIG { cbSize: size_of::<TASKDIALOGCONFIG>() as u32, ..Default::default() };
    c.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS | if p.tick.is_some_and(|t| t.1) { TDF_VERIFICATION_FLAG_CHECKED } else { TASKDIALOG_FLAGS(0) };
    c.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    c.pszWindowTitle = PCWSTR(title.as_ptr());
    c.pszMainInstruction = PCWSTR(head.as_ptr());
    c.pszContent = PCWSTR(text.as_ptr());
    c.cButtons = buttons.len() as u32;
    c.pButtons = buttons.as_ptr();
    if p.tick.is_some() {
        c.pszVerificationText = PCWSTR(tick.as_ptr());
    }
    let (mut hit, mut on) = (0, BOOL(0));
    let r = unsafe { TaskDialogIndirect(&c, Some(&mut hit), None, Some(&mut on)) };
    (if r.is_ok() { hit } else { 0 }, on.as_bool())
}

pub fn ask_place(version: &str, dir: &Path, desk: &mut bool) -> Go {
    let again = dir.join("app").join("current.txt").is_file();
    let head = if again { format!("Обновить «{NAME}» до {version}?") } else { format!("Установить «{NAME}» {version}?") };
    let text = format!("Папка: {}\n\n{}", dir.display(), if again { "Главы, клин и настройки останутся на месте." } else { "Права администратора не нужны. Нейросети, около 470 МБ, программа скачает сама при первом запуске." });
    let (hit, on) = dialog(Page { title: SETUP, head: &head, text: &text, buttons: &[(100, if again { "Обновить" } else { "Установить" }), (101, "Выбрать другую папку")], tick: Some(("Значок на рабочем столе", *desk)) });
    *desk = on;
    match hit {
        100 => Go::Install,
        101 => Go::Other,
        _ => Go::Leave,
    }
}

/// None — передумали; иначе — удалять ли начатые главы.
pub fn ask_remove() -> Option<bool> {
    let (hit, on) = dialog(Page { title: "Удаление «Чистовика»", head: &format!("Удалить «{NAME}»?"), text: "Исходные страницы и сохранённые картинки останутся.", buttons: &[(100, "Удалить")], tick: Some(("Стереть и начатые главы", false)) });
    (hit == 100).then_some(on)
}

pub fn need_webview() -> Result<(), String> {
    let (hit, _) = dialog(Page {
        title: SETUP,
        head: "Осталось поставить Microsoft WebView2",
        text: "На нём работает окно программы, обычно он уже есть в Windows. Поставьте его и откройте «Чистовик» значком на рабочем столе.",
        buttons: &[(100, "Скачать с сайта Microsoft")],
        tick: None,
    });
    if hit == 100 {
        let _ = Command::new("rundll32").args(["url.dll,FileProtocolHandler", WEBVIEW]).spawn();
    }
    Ok(())
}

/// Окно с полосой: живёт, пока доля не дойдёт до ста.
pub fn progress(share: &AtomicU32) {
    unsafe extern "system" fn step(h: HWND, m: TASKDIALOG_NOTIFICATIONS, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
        let send = |msg: TASKDIALOG_MESSAGES, a: usize| unsafe { SendMessageW(h, msg.0 as u32, Some(WPARAM(a)), Some(LPARAM(0))) };
        thread_local!(static OVER: Cell<bool> = const { Cell::new(false) });
        let p = unsafe { &*(data as *const AtomicU32) }.load(Relaxed);
        if m == TDN_TIMER {
            send(TDM_SET_PROGRESS_BAR_POS, p as usize);
            if p >= 100 {
                OVER.set(true);
                send(TDM_CLICK_BUTTON, 2);
            }
        }
        // Закрыть раньше времени нельзя: осталась бы половина программы.
        if m == TDN_BUTTON_CLICKED && !OVER.get() {
            return HRESULT(1);
        }
        S_OK
    }
    let (title, head) = (HSTRING::from(SETUP), HSTRING::from("Кладу файлы…"));
    let mut c = TASKDIALOGCONFIG { cbSize: size_of::<TASKDIALOGCONFIG>() as u32, ..Default::default() };
    c.dwFlags = TDF_SHOW_PROGRESS_BAR | TDF_CALLBACK_TIMER | TDF_ALLOW_DIALOG_CANCELLATION;
    c.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    c.pszWindowTitle = PCWSTR(title.as_ptr());
    c.pszMainInstruction = PCWSTR(head.as_ptr());
    c.pfCallback = Some(step);
    c.lpCallbackData = share as *const AtomicU32 as isize;
    let _ = unsafe { TaskDialogIndirect(&c, None, None, None) };
}

fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

pub fn usual_place() -> PathBuf {
    known(&FOLDERID_LocalAppData).unwrap_or_default().join("Programs").join(NAME)
}

pub fn pick_folder() -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS).ok()?;
        d.Show(None).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn shortcuts() -> [Option<PathBuf>; 2] {
    [&FOLDERID_Programs, &FOLDERID_Desktop].map(|f| known(f).map(|d| d.join(format!("{NAME}.lnk"))))
}

pub fn links(dir: &Path, desk: bool) -> Result<(), String> {
    let make = |to: &Path| -> windows::core::Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(dir.join("Чистовик.exe").as_path()))?;
            l.SetWorkingDirectory(&HSTRING::from(dir))?;
            l.SetDescription(w!("Клин и тайп манги и веб-комиксов"))?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(to), true)
        }
    };
    for to in shortcuts().into_iter().take(1 + desk as usize).flatten() {
        make(&to).map_err(|e| format!("Программа установлена, но ярлык не создался: {e}"))?;
    }
    Ok(())
}

fn read(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = (b.len() * 2) as u32;
    unsafe { RegGetValueW(root, key, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)])).filter(|s| !s.is_empty())
}

/// Куда программу ставили в прошлый раз.
pub fn installed() -> Option<PathBuf> {
    read(HKEY_CURRENT_USER, KEY, w!("InstallLocation")).map(PathBuf::from).filter(|d| d.join("app").join("current.txt").is_file())
}

/// Запись в «Параметры → Приложения», чтобы программу можно было удалить оттуда.
pub fn register(dir: &Path, version: &str) {
    let text = |name: PCWSTR, v: &str| {
        let v: Vec<u16> = v.encode_utf16().chain([0]).collect();
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_SZ.0, Some(v.as_ptr() as *const _), (v.len() * 2) as u32) };
    };
    let flag = |name: PCWSTR| {
        let one = 1u32;
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some(&one as *const u32 as *const _), 4) };
    };
    text(w!("DisplayName"), NAME);
    text(w!("DisplayVersion"), version);
    text(w!("Publisher"), "Disappearl");
    text(w!("DisplayIcon"), &dir.join("Чистовик.exe").to_string_lossy());
    text(w!("InstallLocation"), &dir.to_string_lossy());
    text(w!("UninstallString"), &format!("\"{}\"", dir.join("Удалить.exe").display()));
    flag(w!("NoModify"));
    flag(w!("NoRepair"));
}

/// Убирает ярлыки и запись, но только свои: программу могли поставить и во вторую папку.
pub fn forget(dir: &Path) {
    if read(HKEY_CURRENT_USER, KEY, w!("InstallLocation")).is_some_and(|d| Path::new(&d) == dir) {
        shortcuts().into_iter().flatten().for_each(|f| drop(std::fs::remove_file(f)));
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, KEY) };
    }
}

/// Работающий файл сам себя удалить не может: это сделает командная строка через пару секунд. Непустую папку rmdir не тронет.
pub fn vanish(dir: &Path, me: &str) {
    let line = format!("/d /c ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"", dir.join(me).display(), dir.display());
    let _ = Command::new("cmd").raw_arg(line).current_dir(std::env::temp_dir()).creation_flags(NO_CONSOLE).spawn();
}

/// Окну программы нужен Edge WebView2; на Windows 11 он есть всегда.
pub fn has_webview() -> bool {
    const ID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let ok = |root: HKEY, at: &str| read(root, PCWSTR(HSTRING::from(format!("{at}\\{ID}")).as_ptr()), w!("pv")).is_some_and(|v| v != "0.0.0.0");
    ok(HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients") || ok(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients") || ok(HKEY_CURRENT_USER, "Software\\Microsoft\\EdgeUpdate\\Clients")
}
