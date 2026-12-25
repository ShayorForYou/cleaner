#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "dev")]
mod dev;
mod engine;
mod gfx;
mod model;
mod screens;
mod tray;
mod ui;
mod window;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, FindWindowW, SendMessageW};
use windows::core::{PCWSTR, w};

/// The program's icon in its resources.
pub const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));

/// Problems go to a small file next to the settings, so there is something to look at when a PC misbehaves.
pub fn log(text: &str) {
    #[cfg(feature = "dev")]
    eprintln!("{text}");
    let file = engine::store::folder().join("log.txt");
    let _ = std::fs::create_dir_all(engine::store::folder());
    let mut all = std::fs::read_to_string(&file).unwrap_or_default();
    if all.len() > 32_000 {
        all = all.lines().rev().take(100).collect::<Vec<_>>().into_iter().rev().map(|l| format!("{l}\n")).collect();
    }
    all += &format!("{} {text}\n", engine::files::now());
    let _ = std::fs::write(file, all);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map_or("", |s| s.as_str());
    // The two jobs that need administrator rights. They take no paths and do nothing else.
    if first == "--clean-system" {
        std::process::exit(engine::win::system_main() as i32);
    }
    if let ["--startup", list, on, name] = args.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
        std::process::exit(!engine::win::write_startup(false, list, name, on == "1") as i32);
    }
    // Removes the entry that starts Cleaner with Windows; the uninstaller asks for it.
    if first == "--forget" {
        return engine::win::start_with_windows(false);
    }

    std::panic::set_hook(Box::new(|p| log(&format!("stopped: {p}"))));
    // After an update the old version needs a moment to leave.
    let mut first = first;
    if first == "--after" {
        engine::win::wait_for(args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0));
        first = args.get(2).map_or("", |s| s.as_str());
    }
    // One Cleaner is enough: a second start brings the first one to the front.
    let lock = unsafe { CreateMutexW(None, false, w!("Local\\Cleaner")) };
    let second = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // Pictures are taken several at a time, and one with its own data stands beside the real one.
    #[cfg(feature = "dev")]
    let second = second && std::env::var_os("CLEANER_OFFSCREEN").is_none() && std::env::var_os("CLEANER_DATA").is_none();
    if second {
        if first != "--background" {
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                if let Ok(h) = FindWindowW(window::CLASS, None) {
                    SendMessageW(h, window::show_message(), Some(WPARAM(0)), Some(LPARAM(0)));
                }
            }
        }
        return;
    }
    engine::work(engine::update::tidy);
    if let Err(e) = window::run(app::App::new(), first == "--background") {
        log(&format!("window: {e}"));
    }
    drop(lock);
}
