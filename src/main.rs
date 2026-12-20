//! MabiCD: watches small screen areas and shows them wherever you want.
//! Reads the screen and draws its own windows. It never opens the game process
//! and never sends input.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod boss;
mod buff_time;
mod detect;
mod digits;
mod engine;
mod grabber;
mod hotkey;
mod item;
mod layout;
mod model;
mod panel;
mod picker;
mod render;
mod slots;
mod sound;
mod surface;
mod timer;
mod ui;
mod update;
mod win;

use std::{path::PathBuf, ptr};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
    System::Threading::CreateMutexW,
    UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
};

/// Options:
///   --minimized     don't open the settings window (used for run at startup)
///   --settings      only the settings window
///   --data <dir>    other settings folder than %APPDATA%\MabiCD
///   --log <file>    write what is detected to a text file
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |n: &str| args.iter().any(|a| a == n);
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if cfg!(feature = "dev") && opt("--data").is_none() {
        // Only started by the test scripts, which always give it its own folder.
        win::error_box("This is a MabiCD test build. Start MabiCD from the Start menu instead.");
        return;
    }
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    let dir = opt("--data").unwrap_or_else(|| {
        let dir = appdata.join("MabiCD");
        // Settings from before the app was called MabiCD move along.
        let old = appdata.join("MabiCooldowns");
        if !dir.exists() && old.is_dir() {
            let _ = std::fs::rename(&old, &dir);
        }
        dir
    });
    win::move_old_startup();
    let store = model::Store { dir };

    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let result = if has("--settings") {
        let select = args.iter().find_map(|a| a.strip_prefix("--select=")?.parse().ok());
        ui::run(store, select, opt("--shots"))
    } else {
        unsafe { CreateMutexW(ptr::null(), 0, win::wide(win::INSTANCE).as_ptr()) };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // Already running: starting it again just opens the settings.
            win::tell_engine(win::WM_COMMAND_ID, engine::cmd::SETTINGS, 0);
            return;
        }
        engine::run(store, opt("--log"), !has("--minimized"))
    };
    if let Err(e) = result {
        win::error_box(&e);
        std::process::exit(1);
    }
}
