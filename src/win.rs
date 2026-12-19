//! Small Windows helpers shared by the engine and the settings window.
use crate::model::Rect;
use std::{mem, path::PathBuf, ptr};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAKED},
        Gdi::ClientToScreen,
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
    UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
};

// The test build has names of its own, so it never talks to the real one.
#[cfg(not(feature = "dev"))]
pub const ENGINE_TITLE: &str = "MabiCD engine";
#[cfg(not(feature = "dev"))]
pub const SETTINGS_TITLE: &str = "MabiCD Settings";
/// Window property of the engine: set while the layout is being edited.
#[cfg(not(feature = "dev"))]
pub const EDITING: &str = "MabiCDEditing";
/// Window property of the engine: set while the user has the overlays hidden.
#[cfg(not(feature = "dev"))]
pub const HIDDEN: &str = "MabiCDHidden";
#[cfg(not(feature = "dev"))]
pub const INSTANCE: &str = "MabiCDSingleInstance";
#[cfg(feature = "dev")]
pub const ENGINE_TITLE: &str = "MabiCD TEST engine";
#[cfg(feature = "dev")]
pub const SETTINGS_TITLE: &str = "MabiCD TEST Settings";
#[cfg(feature = "dev")]
pub const EDITING: &str = "MabiCDTestEditing";
#[cfg(feature = "dev")]
pub const HIDDEN: &str = "MabiCDTestHidden";
#[cfg(feature = "dev")]
pub const INSTANCE: &str = "MabiCDTestSingleInstance";

/// A yes/no state the engine shares with the settings window, `EDITING` or `HIDDEN`.
pub fn engine_is(state: &str) -> bool {
    find_window(ENGINE_TITLE).is_some_and(|h| unsafe { !GetPropW(h, wide(state).as_ptr()).is_null() })
}

/// Posted to the engine: files changed / run a command (wparam = command, lparam = id).
pub const WM_RELOAD: u32 = WM_APP + 2;
pub const WM_COMMAND_ID: u32 = WM_APP + 3;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn find_window(title: &str) -> Option<HWND> {
    let h = unsafe { FindWindowW(ptr::null(), wide(title).as_ptr()) };
    (!h.is_null()).then_some(h)
}

/// Sends a message to the running engine. False if it isn't running.
pub fn tell_engine(msg: u32, wp: usize, id: u64) -> bool {
    match find_window(ENGINE_TITLE) {
        Some(h) => unsafe {
            // Lets the engine bring the game to the front on our behalf.
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(h, msg, wp, id as LPARAM) != 0
        },
        None => false,
    }
}

/// Titles of normal top-level windows, for choosing the game.
pub fn window_titles() -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut cloaked as *mut u32).cast(), 4);
        let tool = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
        if IsWindowVisible(h) != 0 && cloaked == 0 && !tool {
            let t = title_of(h);
            if !t.is_empty() && t != SETTINGS_TITLE && t != "Program Manager" {
                (*(lp as *mut Vec<String>)).push(t);
            }
        }
        1
    }
    let mut v: Vec<String> = vec![];
    unsafe { EnumWindows(Some(each), &mut v as *mut _ as LPARAM) };
    v.sort_by_key(|t| t.to_lowercase());
    v.dedup();
    v
}

/// The window's content area in screen pixels; None while minimised.
pub fn client_rect(h: HWND) -> Option<Rect> {
    unsafe {
        if IsWindow(h) == 0 || IsIconic(h) != 0 {
            return None;
        }
        let (mut r, mut p): (RECT, POINT) = (mem::zeroed(), mem::zeroed());
        if GetClientRect(h, &mut r) == 0 || ClientToScreen(h, &mut p) == 0 || r.right == 0 {
            return None;
        }
        Some(Rect { x: p.x, y: p.y, w: r.right, h: r.bottom })
    }
}

/// The monitor a window is on.
pub fn monitor_of(h: HWND) -> Rect {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    unsafe {
        let mut mi: MONITORINFO = mem::zeroed();
        mi.cbSize = mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        let m = mi.rcMonitor;
        Rect { x: m.left, y: m.top, w: m.right - m.left, h: m.bottom - m.top }
    }
}

/// The main monitor's area.
pub fn main_monitor() -> Rect {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Rect { x: 0, y: 0, w, h }
}

/// True if the window belongs to this process or is our settings window.
pub fn is_ours(h: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid == unsafe { GetCurrentProcessId() } || title_of(h) == SETTINGS_TITLE
}

/// True if window `a` is in front of window `b`.
pub fn in_front(a: HWND, b: HWND) -> bool {
    let mut h = b;
    // The order can change while we walk it, so don't follow it forever.
    for _ in 0..2000 {
        h = unsafe { GetWindow(h, GW_HWNDPREV) };
        if h.is_null() {
            return false;
        }
        if h == a {
            return true;
        }
    }
    false
}

/// Puts a window in front of everything without activating it.
pub fn raise(h: HWND) {
    unsafe { SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// True if some other window lies over this screen point of the game.
pub fn covers_game(game: HWND, x: i32, y: i32) -> bool {
    unsafe {
        let h = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        if h.is_null() || h == game {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let mut affinity = 0;
        // Windows kept out of captures don't hide the game from us.
        pid != GetCurrentProcessId()
            && !(GetWindowDisplayAffinity(h, &mut affinity) != 0 && affinity == WDA_EXCLUDEFROMCAPTURE)
    }
}

pub fn set_hidden_from_capture(h: HWND, on: bool) {
    unsafe { SetWindowDisplayAffinity(h, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
}

/// Title bar colours (Windows 11) and dark mode flag.
pub fn set_title_bar(h: HWND, dark: bool, caption: [u8; 3], text: [u8; 3], border: [u8; 3]) {
    let rgb = |c: [u8; 3]| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16;
    for (attr, v) in [(20, dark as u32), (35, rgb(caption)), (36, rgb(text)), (34, rgb(border))] {
        unsafe { DwmSetWindowAttribute(h, attr, (&v as *const u32).cast(), 4) };
    }
}

/// The exe's own icon at the size Windows asks for.
pub fn app_icon(big: bool) -> HICON {
    unsafe {
        let (mx, my) = if big { (SM_CXICON, SM_CYICON) } else { (SM_CXSMICON, SM_CYSMICON) };
        let m = GetModuleHandleW(ptr::null());
        LoadImageW(m, 1 as _, IMAGE_ICON, GetSystemMetrics(mx), GetSystemMetrics(my), LR_DEFAULTCOLOR)
    }
}

pub fn set_window_icon(h: HWND) {
    unsafe {
        SendMessageW(h, WM_SETICON, ICON_SMALL as usize, app_icon(false) as LPARAM);
        SendMessageW(h, WM_SETICON, ICON_BIG as usize, app_icon(true) as LPARAM);
    }
}

pub fn system_prefers_dark() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map_or(true, |v| v == 0)
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "MabiCD";

/// "Start with Windows" from before the rename points at the old name: move it over.
pub fn move_old_startup() {
    if cfg!(feature = "dev") {
        return;
    }
    let Ok(key) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_ALL_ACCESS) else { return };
    if key.get_value::<String, _>("MabiCooldowns").is_ok() {
        let _ = key.delete_value("MabiCooldowns");
        let _ = set_startup(true);
    }
}

pub fn runs_at_startup() -> bool {
    if cfg!(feature = "dev") {
        return false;
    }
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

pub fn set_startup(on: bool) -> std::io::Result<()> {
    if cfg!(feature = "dev") {
        // The test build never touches the real startup entry.
        return Err(std::io::Error::other("the test build can't start with Windows"));
    }
    let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        key.set_value(RUN_VALUE, &format!("\"{}\" --minimized", std::env::current_exe()?.display()))
    } else {
        match key.delete_value(RUN_VALUE) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Windows open / save dialog. `kind` = (label, extension).
pub fn file_dialog(save: bool, kind: (&str, &str), name: &str) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    buf[..1023].iter_mut().zip(name.encode_utf16()).for_each(|(a, b)| *a = b);
    let filter = wide(&format!("{}\0*.{}\0", kind.0, kind.1));
    let ext = wide(kind.1);
    unsafe {
        let mut o: OPENFILENAMEW = mem::zeroed();
        o.lStructSize = mem::size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = find_window(SETTINGS_TITLE).unwrap_or(ptr::null_mut());
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = buf.as_mut_ptr();
        o.nMaxFile = buf.len() as u32;
        o.lpstrDefExt = ext.as_ptr();
        o.Flags = OFN_NOCHANGEDIR | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST };
        let ok = if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) };
        if ok == 0 {
            return None;
        }
    }
    let n = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

pub fn open(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let (n, verb, t) = (ptr::null(), wide("open"), wide(target));
    unsafe { ShellExecuteW(ptr::null_mut(), verb.as_ptr(), t.as_ptr(), n, n, SW_SHOWNORMAL) };
}

pub fn error_box(text: &str) {
    unsafe { MessageBoxW(ptr::null_mut(), wide(text).as_ptr(), wide("MabiCD").as_ptr(), MB_ICONERROR) };
}
