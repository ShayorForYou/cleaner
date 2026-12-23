//! The icon next to the clock and its menu.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::gfx::{pcw, wide};
use crate::window::{WM_TRAY, instance};

pub const OPEN: u32 = 1;
pub const CLEAN: u32 = 2;
pub const QUIT: u32 = 3;

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
}

fn copy(to: &mut [u16], s: &str) {
    let n = to.len() - 1;
    for (d, c) in to[..n].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        let icon = unsafe { LoadIconMetric(Some(instance()), crate::ICON, LIM_SMALL).unwrap_or_default() };
        let t = Tray { hwnd, icon };
        let mut d = t.data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = t.icon;
        copy(&mut d.szTip, "Cleanify");
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
        t
    }
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, ..Default::default() }
    }
    pub fn balloon(&self, title: &str, text: &str) {
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, text);
        d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            let _ = DestroyIcon(self.icon);
        }
    }
}

/// Shows the menu at the pointer and returns what was chosen, or 0. It runs its own message loop.
pub fn menu(owner: HWND, ready: u64) -> u32 {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return 0 };
        let clean = if ready > 0 { format!("Clean {} now", crate::ui::kit::size(ready)) } else { "Clean now".into() };
        for (id, text) in [(OPEN, "Open Cleanify"), (CLEAN, clean.as_str()), (0, ""), (QUIT, "Quit")] {
            let t = wide(text);
            let flags = if text.is_empty() { MF_SEPARATOR } else { MF_STRING };
            let _ = AppendMenuW(m, flags, id as usize, if text.is_empty() { PCWSTR::null() } else { pcw(&t) });
        }
        let _ = SetMenuDefaultItem(m, OPEN, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would stay open when the person clicks elsewhere.
        let _ = SetForegroundWindow(owner);
        let c = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_BOTTOMALIGN).0, p.x, p.y, owner, None);
        let _ = PostMessageW(Some(owner), WM_NULL, Default::default(), Default::default());
        let _ = DestroyMenu(m);
        c.0 as u32
    }
}
