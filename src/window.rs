//! The window: a custom frame around the drawing, the message loop and frame pacing.
//!
//! The loop draws while something moves, in step with the display, and otherwise sleeps in the message queue. In the
//! tray the graphics device is released altogether, so waiting costs nothing.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

use crate::app::App;
use crate::gfx::{Painter, pcw, wide};
use crate::tray::Tray;
use crate::ui::{Key, Ui};

pub const WM_ENGINE: u32 = WM_APP + 1;
pub const WM_TRAY: u32 = WM_APP + 2;
pub const CLASS: windows::core::PCWSTR = w!("CleanerWindow");
/// Height of the strip at the top that moves the window.
pub const STRIP: f32 = 36.0;
/// Below this the screens would have to leave things out.
const MIN: (f32, f32) = (640.0, 500.0);
const FIRST: (f32, f32) = (700.0, 520.0);
/// NIN_BALLOONUSERCLICK, which the bindings leave out.
const BALLOON_CLICKED: u32 = WM_USER + 5;
/// Radius of the corners where Windows does not round them itself.
const CORNER: f32 = 12.0;
/// How far inside the window its edges can be gripped, and how much of an edge belongs to the corner.
const GRIP: f32 = 6.0;
const GRIP_CORNER: f32 = 16.0;
/// Pictures per second for things that only breathe or wait, and while another window has the attention.
const AMBIENT: u32 = 20;
/// The same for the opening.
const BRISK: u32 = 30;
const ASIDE: u32 = 90;
/// After this long without a frame or a message, memory that is only kept in store goes back to Windows.
const REST: u32 = 2000;
/// Seconds without a hand on mouse or keyboard after which the background stands still.
const DOZE: f64 = 20.0;
const TIMER_MOVE: usize = 1;
const TIMER_CHORES: usize = 2;

/// What a screen may ask the window to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Minimise,
    Maximise,
    Close,
    Quit,
    /// Keep a picture of this frame, then switch the theme.
    Theme,
}

static HWND_NOW: AtomicIsize = AtomicIsize::new(0);

/// Lets a worker thread tell the window that there is news.
pub fn poke() {
    let h = HWND_NOW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_ENGINE, WPARAM(0), LPARAM(0));
        }
    }
}
pub fn hwnd() -> HWND {
    HWND(HWND_NOW.load(Ordering::Relaxed) as _)
}

/// Pictures for checking are drawn larger than the window.
#[cfg(feature = "dev")]
fn zoom() -> f32 {
    std::env::var("CLEANER_ZOOM").ok().and_then(|z| z.parse().ok()).unwrap_or(1.0)
}
#[cfg(not(feature = "dev"))]
fn zoom() -> f32 {
    1.0
}

fn seconds() -> f64 {
    static T: OnceLock<Instant> = OnceLock::new();
    T.get_or_init(Instant::now).elapsed().as_secs_f64()
}

struct Window {
    hwnd: HWND,
    ui: Option<Ui>,
    app: App,
    tray: Option<Tray>,
    dirty: bool,
    shown: bool,
    tracking: bool,
    /// Nothing happened for a while, and the memory was given back.
    rests: bool,
    /// Another window hides this one completely, so nothing is drawn.
    covered: bool,
    /// Windows does not round this window, so its shape is cut here.
    cut: bool,
    /// When someone last did something here, and whether the background stands still because nobody does.
    touched: f64,
    dozes: bool,
    /// Refreshes of the display per second.
    hz: u32,
    taskbar_created: u32,
    show_me: u32,
    #[cfg(feature = "dev")]
    script: crate::dev::Script,
}

thread_local! {
    static WINDOW: Cell<*mut Window> = const { Cell::new(null_mut()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// Same as `Window::cut`, for messages that arrive in the middle of other work.
    static CUT: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on the window, unless a message arrived in the middle of other work on it.
fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    let p = WINDOW.get();
    if p.is_null() || BUSY.get() {
        return None;
    }
    BUSY.set(true);
    // Safety: one thread owns the window, and BUSY rules out a second reference.
    let r = f(unsafe { &mut *p });
    BUSY.set(false);
    Some(r)
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}

/// How often the display under the window shows a new picture, per second.
fn refresh(hwnd: HWND) -> u32 {
    let mut m = MONITORINFOEXW::default();
    m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe {
        let ok = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut m as *mut _ as _).as_bool()
            && EnumDisplaySettingsW(windows::core::PCWSTR(m.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d).as_bool();
        if ok && d.dmDisplayFrequency > 1 { d.dmDisplayFrequency } else { 60 }
    }
}

impl Window {
    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0 * zoom() }
    }
    fn client(&self) -> (u32, u32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        let k = zoom();
        (((r.right - r.left).max(0) as f32 * k) as u32, ((r.bottom - r.top).max(0) as f32 * k) as u32)
    }

    fn ready(&mut self) -> bool {
        if self.ui.is_none() {
            match Painter::new(self.hwnd, self.client(), self.scale()) {
                Ok(p) => {
                    let mut ui = Ui::new(p);
                    let mut on = BOOL(1);
                    unsafe {
                        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default());
                    }
                    ui.calm = !on.as_bool();
                    ui.intro = seconds() + 0.05;
                    self.ui = Some(ui);
                }
                Err(e) => {
                    crate::log(&format!("graphics: {e}"));
                    #[cfg(feature = "dev")]
                    std::process::exit(9);
                    #[cfg(not(feature = "dev"))]
                    return false;
                }
            }
        }
        true
    }

    /// Draws and shows one frame. Returns false when the window is covered.
    fn frame(&mut self) -> bool {
        if !self.ready() {
            self.dirty = true;
            return false; // tried again a little later
        }
        let ui = self.ui.as_mut().unwrap();
        ui.p.wait();
        self.dirty = false;
        self.rests = false;
        ui.begin(seconds());
        #[cfg(feature = "dev")]
        let t = Instant::now();
        self.app.frame(ui, unsafe { IsZoomed(self.hwnd).as_bool() });
        if self.cut && !unsafe { IsZoomed(self.hwnd).as_bool() } {
            // The cut has hard edges; a fine line softens them.
            let all = crate::gfx::rect(0.5, 0.5, ui.p.width() - 1.0, ui.p.height() - 1.0);
            ui.p.bar_edge(all, CORNER, 1.0, crate::gfx::fade(ui.c().ink, 0.16));
        }
        let drawn = ui.end();
        #[cfg(feature = "dev")]
        self.script.timed(t.elapsed().as_secs_f32() * 1000.0);
        let asks = std::mem::take(&mut self.app.asks);
        if drawn.is_ok() && asks.contains(&Ask::Theme) {
            ui.p.keep();
        }
        #[cfg(feature = "dev")]
        self.script.after(ui);
        let visible = match drawn.and_then(|_| ui.p.present(if ui.ambient && !ui.animating { (self.hz / if ui.brisk { BRISK } else { AMBIENT }).clamp(1, 4) } else { 1 })) {
            Ok(v) => v,
            Err(e) => {
                // The graphics device went away: a driver update, a crash, or a switch of graphics cards.
                crate::log(&format!("device lost: {e}"));
                self.ui = None;
                self.dirty = true;
                true
            }
        };
        for a in asks {
            unsafe {
                match a {
                    Ask::Theme => {
                        self.app.switch_theme(self.ui.as_mut());
                        self.colour_frame();
                    }
                    Ask::Minimise => {
                        let _ = PostMessageW(Some(self.hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
                    }
                    Ask::Maximise => {
                        let c = if IsZoomed(self.hwnd).as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
                        let _ = PostMessageW(Some(self.hwnd), WM_SYSCOMMAND, WPARAM(c as usize), LPARAM(0));
                    }
                    Ask::Close => {
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    Ask::Quit => {
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(2), LPARAM(0));
                    }
                }
            }
            self.dirty = true;
        }
        visible
    }

    fn colour_frame(&self) {
        let dark = BOOL(self.app.dark() as i32);
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        }
    }

    /// Round corners: Windows 11 makes them, with its own shadow. Where it does not know how, the window cuts its shape.
    fn round_corners(&mut self) {
        let round = DWMWCP_ROUND;
        let done = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4) };
        // Wine says yes to everything.
        self.cut = done.is_err() || crate::gfx::wine();
    }

    fn show(&mut self) {
        if !self.shown {
            self.app.opened();
            self.shown = true;
            self.frame();
        }
        // For checks beside a person at work: behind all other windows, and without the keyboard.
        #[cfg(feature = "dev")]
        if std::env::var_os("CLEANER_ASIDE").is_some() {
            unsafe {
                let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            self.dirty = true;
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if IsIconic(self.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.dirty = true;
    }

    /// Hides to the tray and gives all graphics memory back.
    fn hide(&mut self) {
        self.shown = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.ui = None;
        self.app.hidden();
        self.rest();
    }

    /// Gives back all memory that is not needed to wait. What is needed again comes back by itself.
    fn rest(&mut self) {
        self.rests = true;
        if let Some(ui) = &self.ui {
            ui.p.rest();
        }
        unsafe {
            if let Ok(h) = GetProcessHeap() {
                HeapCompact(h, Default::default());
            }
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    /// Takes in what the workers found.
    fn news(&mut self) {
        self.app.receive();
        self.dirty = true;
        self.rests = false;
        self.update_tray();
    }

    fn update_tray(&mut self) {
        let want = self.app.wants_tray();
        if want && self.tray.is_none() {
            self.tray = Some(Tray::new(self.hwnd));
        } else if !want {
            self.tray = None;
        }
        if let (Some(t), Some((title, text))) = (&self.tray, self.app.notice.take()) {
            t.balloon(&title, &text);
        }
    }

    /// Someone is at the window, so what is behind the interface moves.
    fn touched(&mut self) {
        self.touched = seconds();
        if std::mem::take(&mut self.dozes)
            && let Some(ui) = &mut self.ui
        {
            ui.p.resume(self.touched, true);
        }
    }
    /// Lets the background stand still after a while without anyone at the window, so that the graphics card can rest as
    /// well. Returns the milliseconds until then.
    fn doze(&mut self) -> u32 {
        if self.dozes || unsafe { GetForegroundWindow() } != self.hwnd {
            return u32::MAX;
        }
        let left = self.touched + DOZE - seconds();
        if left > 0.0 {
            return (left * 1000.0).ceil() as u32 + 1;
        }
        if let Some(ui) = &mut self.ui {
            ui.p.pause(seconds());
            self.dozes = true;
        }
        u32::MAX
    }

    fn at(&mut self, l: LPARAM, screen: bool) {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        if screen {
            unsafe {
                let _ = ScreenToClient(self.hwnd, &mut p);
            }
        }
        let s = self.scale();
        if let Some(ui) = &mut self.ui {
            let (x, y) = (p.x as f32 / s, p.y as f32 / s);
            if ui.input.x != x || ui.input.y != y {
                (ui.input.x, ui.input.y) = (x, y);
                // As long as it stays on the same thing, there is nothing new to see.
                self.dirty |= ui.pointer_matters();
                self.touched();
            }
        }
    }

    fn mouse(&mut self, down: bool, double: bool) {
        if let Some(ui) = &mut self.ui {
            if down { ui.mouse_down(double) } else { ui.mouse_up() }
            self.dirty = true;
            self.touched();
        }
    }

    fn key(&mut self, vk: VIRTUAL_KEY) -> bool {
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
        self.touched();
        let Some(ui) = &mut self.ui else { return false };
        self.dirty = true;
        let k = match vk {
            VK_TAB => {
                ui.tab(shift);
                return true;
            }
            VK_RETURN | VK_SPACE if ui.activate() => return true,
            VK_ESCAPE => Key::Escape,
            VK_RETURN => Key::Enter,
            VK_UP => Key::Up,
            VK_DOWN => Key::Down,
            VK_LEFT if alt => Key::Back,
            VK_LEFT => Key::Left,
            VK_RIGHT => Key::Right,
            VK_PRIOR => Key::PageUp,
            VK_NEXT => Key::PageDown,
            VK_HOME => Key::Home,
            VK_END => Key::End,
            VK_DELETE => Key::Delete,
            VK_BACK => Key::Backspace,
            VK_F5 => Key::Refresh,
            VK_OEM_COMMA if ctrl => Key::Settings,
            VK_A if ctrl => Key::All,
            VK_C if ctrl => Key::Copy,
            VK_F if ctrl => Key::Find,
            VK_R if ctrl => Key::Refresh,
            VK_T if ctrl => Key::Theme,
            VK_Q if ctrl => Key::Quit,
            VK_V if ctrl => {
                ui.input.paste = crate::engine::win::clipboard_text();
                Key::Paste
            }
            _ => return false,
        };
        ui.input.keys.push(k);
        true
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let default = || DefWindowProcW(hwnd, msg, wp, lp);
        let done = LRESULT(0);
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 => {
                // Keep the invisible borders Windows uses for resizing, and take the title bar away.
                let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                // A window that cuts its own shape has no borders outside of it.
                if CUT.get() && !IsZoomed(hwnd).as_bool() {
                    return done;
                }
                let top = p.rgrc[0].top;
                default();
                p.rgrc[0].top = top;
                if IsZoomed(hwnd).as_bool() {
                    let dpi = GetDpiForWindow(hwnd);
                    p.rgrc[0].top += GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                }
                done
            }
            WM_NCHITTEST => {
                let hit = default();
                if hit.0 != HTCLIENT as isize {
                    return hit;
                }
                let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut p);
                with(|w| {
                    let s = w.scale();
                    let (x, y) = (p.x as f32 / s, p.y as f32 / s);
                    let zoomed = IsZoomed(hwnd).as_bool();
                    let (cw, ch) = w.client();
                    if let Some(g) = grip(x, y, cw as f32 / s, ch as f32 / s).filter(|_| !zoomed) {
                        return LRESULT(g as isize);
                    }
                    if w.app.maximise_button.has(x, y) {
                        return LRESULT(HTMAXBUTTON as isize); // brings up the snap layouts of Windows 11
                    }
                    let free = w.ui.as_ref().is_some_and(|u| !u.covered(x, y));
                    LRESULT(if y < STRIP && free { HTCAPTION } else { HTCLIENT } as isize)
                })
                .unwrap_or(hit)
            }
            WM_NCMOUSEMOVE => {
                with(|w| {
                    w.at(lp, true);
                    track(hwnd, &mut w.tracking, true);
                });
                if wp.0 == HTMAXBUTTON as usize { done } else { default() }
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 == HTMAXBUTTON as usize => {
                with(|w| w.mouse(true, false));
                done
            }
            WM_NCLBUTTONUP if wp.0 == HTMAXBUTTON as usize => {
                with(|w| w.mouse(false, false));
                done
            }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
                with(|w| {
                    w.tracking = false;
                    if let Some(ui) = &mut w.ui {
                        (ui.input.x, ui.input.y) = (-1.0, -1.0);
                        w.dirty = true;
                    }
                });
                done
            }
            WM_MOUSEMOVE => {
                with(|w| {
                    w.at(lp, false);
                    track(hwnd, &mut w.tracking, false);
                });
                done
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(hwnd);
                with(|w| {
                    w.at(lp, false);
                    w.mouse(true, msg == WM_LBUTTONDBLCLK);
                });
                done
            }
            WM_LBUTTONUP => {
                with(|w| {
                    w.at(lp, false);
                    w.mouse(false, false);
                });
                let _ = ReleaseCapture();
                done
            }
            WM_CAPTURECHANGED => {
                with(|w| {
                    if let Some(ui) = &mut w.ui
                        && ui.input.down
                    {
                        ui.cancel();
                    }
                });
                done
            }
            WM_XBUTTONUP if (wp.0 >> 16) & 1 == 1 => {
                with(|w| {
                    if let Some(ui) = &mut w.ui {
                        ui.input.keys.push(Key::Back);
                    }
                    w.dirty = true;
                });
                LRESULT(1)
            }
            WM_MOUSEWHEEL => {
                let mut lines = 3u32;
                let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as _), Default::default());
                let turn = (wp.0 >> 16) as i16 as f32 / 120.0;
                with(|w| {
                    if let Some(ui) = &mut w.ui {
                        ui.input.wheel += turn * if lines == u32::MAX { 500.0 } else { lines as f32 * 34.0 };
                        w.dirty = true;
                        w.touched();
                    }
                });
                done
            }
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let c = with(|w| w.ui.as_ref().map(|u| (u.hand, u.ibeam))).flatten().unwrap_or_default();
                let shape = if c.1 { IDC_IBEAM } else if c.0 { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, shape).ok());
                LRESULT(1)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if with(|w| w.key(VIRTUAL_KEY(wp.0 as u16))) == Some(true) && msg == WM_KEYDOWN { done } else { default() }
            }
            WM_CHAR => {
                with(|w| {
                    if let (Some(ui), Some(c)) = (&mut w.ui, char::from_u32(wp.0 as u32))
                        && !c.is_control()
                    {
                        ui.input.chars.push(c);
                        w.dirty = true;
                    }
                });
                done
            }
            WM_GETMINMAXINFO => {
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                let m = &mut *(lp.0 as *mut MINMAXINFO);
                m.ptMinTrackSize = POINT { x: (MIN.0 * s) as i32, y: (MIN.1 * s) as i32 };
                done
            }
            WM_SIZE => {
                if wp.0 != SIZE_MINIMIZED as usize {
                    with(|w| {
                        let (size, scale) = (w.client(), w.scale());
                        if let Some(ui) = &mut w.ui
                            && ui.p.resize(size, scale).is_err()
                        {
                            w.ui = None;
                        }
                        w.dirty = true;
                        if w.shown {
                            w.frame();
                        }
                    });
                    cut(hwnd);
                } else {
                    with(|w| w.ui.iter_mut().for_each(|u| u.p.trim()));
                }
                done
            }
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                done
            }
            WM_ACTIVATE => {
                with(|w| {
                    (w.touched, w.dozes) = (seconds(), false);
                    if wp.0 & 0xFFFF != 0 {
                        // Something may have been thrown away meanwhile.
                        w.app.model.look_at_drives();
                    }
                    w.ui.iter_mut().for_each(|u| match wp.0 & 0xFFFF {
                        0 => u.p.pause(seconds()),
                        _ => u.p.resume(seconds(), true),
                    })
                });
                default()
            }
            // It was shown or came in front of others.
            WM_WINDOWPOSCHANGED => {
                if (*(lp.0 as *const WINDOWPOS)).flags & SWP_NOZORDER == Default::default() {
                    with(|w| w.ui.iter_mut().for_each(|u| u.p.resume(seconds(), false)));
                }
                default()
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                with(|w| w.dirty = true);
                done
            }
            // While the window is dragged Windows runs its own loop, so a timer keeps the drawing alive.
            WM_ENTERSIZEMOVE => {
                SetTimer(Some(hwnd), TIMER_MOVE, 10, None);
                done
            }
            WM_DISPLAYCHANGE => {
                with(|w| w.hz = refresh(hwnd));
                default()
            }
            WM_EXITSIZEMOVE => {
                let _ = KillTimer(Some(hwnd), TIMER_MOVE);
                with(|w| w.hz = refresh(hwnd));
                done
            }
            WM_TIMER => {
                with(|w| {
                    if wp.0 == TIMER_MOVE {
                        if w.shown && w.ui.as_ref().is_some_and(|u| u.moving() || w.dirty) {
                            w.frame();
                        }
                    } else {
                        w.rests = false;
                        w.app.chores(w.shown);
                        w.update_tray();
                    }
                });
                done
            }
            WM_ENGINE => {
                with(|w| w.news());
                done
            }
            WM_TRAY => {
                match lp.0 as u32 & 0xFFFF {
                    WM_LBUTTONUP | BALLOON_CLICKED => {
                        with(|w| w.show());
                    }
                    WM_CONTEXTMENU | WM_RBUTTONUP => {
                        let ready = with(|w| w.app.ready_bytes()).unwrap_or(0);
                        match crate::tray::menu(hwnd, ready) {
                            crate::tray::OPEN => {
                                with(|w| w.show());
                            }
                            crate::tray::CLEAN => {
                                with(|w| w.app.clean_quietly(true));
                            }
                            crate::tray::QUIT => {
                                let _ = DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                done
            }
            WM_SETTINGCHANGE => {
                with(|w| {
                    if w.app.system_theme_changed() {
                        w.colour_frame();
                        w.dirty = true;
                    }
                });
                default()
            }
            WM_CLOSE => {
                // 1 is the installer, which has to go on in any case; 2 is a person who asked to quit.
                let stay = wp.0 == 0 && with(|w| w.app.wants_tray()).unwrap_or(false);
                if stay {
                    with(|w| w.hide());
                } else if wp.0 == 1
                    || with(|w| {
                        w.dirty = true;
                        w.app.may_quit()
                    })
                    .unwrap_or(true)
                {
                    let _ = DestroyWindow(hwnd);
                }
                done
            }
            WM_DESTROY => {
                with(|w| {
                    w.remember_place();
                    w.tray = None;
                    w.app.quit();
                });
                PostQuitMessage(0);
                done
            }
            WM_ENDSESSION if wp.0 != 0 => {
                with(|w| w.app.quit());
                done
            }
            _ => {
                let mine = with(|w| {
                    if msg != 0 && msg == w.taskbar_created {
                        w.tray = None;
                        w.update_tray();
                    } else if msg != 0 && msg == w.show_me {
                        w.show();
                        return true;
                    }
                    false
                });
                if mine == Some(true) { LRESULT(1) } else { default() }
            }
        }
    }
}

/// Gives the window its shape after its size changed. Not inside of [`with`], because Windows answers with messages.
fn cut(hwnd: HWND) {
    let Some((true, scale)) = with(|w| (w.cut, w.scale() / zoom())) else { return };
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            SetWindowRgn(hwnd, None, true);
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            let d = (CORNER * 2.0 * scale) as i32;
            // The region belongs to Windows from here on.
            SetWindowRgn(hwnd, Some(CreateRoundRectRgn(0, 0, r.right - r.left + 1, r.bottom - r.top + 1, d, d)), true);
        }
    }
}

/// The edge or corner of a window of `w` by `h` that is gripped at this point.
fn grip(x: f32, y: f32, w: f32, h: f32) -> Option<u32> {
    let (left, right, top, bottom) = (x < GRIP, x >= w - GRIP, y < GRIP, y >= h - GRIP);
    if !(left || right || top || bottom) {
        return None;
    }
    // Near a corner either edge pulls both ways.
    let (l, r, t, b) = (x < GRIP_CORNER, x >= w - GRIP_CORNER, y < GRIP_CORNER, y >= h - GRIP_CORNER);
    Some(match () {
        _ if t && l => HTTOPLEFT,
        _ if t && r => HTTOPRIGHT,
        _ if b && l => HTBOTTOMLEFT,
        _ if b && r => HTBOTTOMRIGHT,
        _ if top => HTTOP,
        _ if bottom => HTBOTTOM,
        _ if left => HTLEFT,
        _ => HTRIGHT,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_edge_and_corner_can_be_gripped() {
        let at = |x, y| grip(x, y, 800.0, 600.0);
        assert_eq!([at(2.0, 300.0), at(798.0, 300.0), at(400.0, 2.0), at(400.0, 598.0)], [HTLEFT, HTRIGHT, HTTOP, HTBOTTOM].map(Some));
        assert_eq!([at(12.0, 2.0), at(798.0, 12.0), at(2.0, 590.0), at(790.0, 598.0)], [HTTOPLEFT, HTTOPRIGHT, HTBOTTOMLEFT, HTBOTTOMRIGHT].map(Some));
        assert_eq!([at(400.0, 300.0), at(10.0, 300.0), at(770.0, 20.0)], [None; 3]);
    }
}

impl Window {
    fn remember_place(&mut self) {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe {
            if GetWindowPlacement(self.hwnd, &mut p).is_ok() {
                let r = p.rcNormalPosition;
                self.app.model.settings.place = Some([r.left, r.top, r.right - r.left, r.bottom - r.top, (p.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32]);
            }
        }
    }
}

fn track(hwnd: HWND, on: &mut bool, nc: bool) {
    if !*on {
        let mut t = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: if nc { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE },
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            *on = TrackMouseEvent(&mut t).is_ok();
        }
    }
}

pub fn show_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("Cleaner.Show")) }
}

pub fn run(app: App, background: bool) -> Result<()> {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: instance(),
            hIcon: LoadIconW(Some(instance()), crate::ICON).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let title = wide("Cleaner");
        let place = app.model.settings.place;
        let hwnd = CreateWindowExW(
            // The compositor has all the pictures, so Windows needs to keep none of its own.
            WS_EX_NOREDIRECTIONBITMAP, CLASS, pcw(&title), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 800, 600, None, None, Some(instance()), None,
        )?;
        HWND_NOW.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut w = Box::new(Window {
            hwnd, ui: None, app, tray: None, dirty: true, shown: false, tracking: false, rests: false, covered: false, cut: false, touched: seconds(), dozes: false, hz: 60,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")), show_me: show_message(),
            #[cfg(feature = "dev")]
            script: crate::dev::Script::new(),
        });
        w.colour_frame();
        w.round_corners();
        CUT.set(w.cut);

        // Where it was last time if that is still on a screen, otherwise in the middle.
        let s = w.scale() / zoom();
        let mut spot = RECT::default();
        let mut placed = false;
        if let Some([x, y, cx, cy, _]) = place {
            spot = RECT { left: x, top: y, right: x + cx, bottom: y + cy };
            placed = cx > 200 && !MonitorFromRect(&spot, MONITOR_DEFAULTTONULL).is_invalid();
        }
        if !placed {
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut m);
            let a = m.rcWork;
            let (aw, ah) = (a.right - a.left, a.bottom - a.top);
            let (cw, ch) = (((FIRST.0 * s) as i32).min(aw), ((FIRST.1 * s) as i32).min(ah));
            let (x, y) = (a.left + (aw - cw) / 2, a.top + (ah - ch) / 2);
            spot = RECT { left: x, top: y, right: x + cw, bottom: y + ch };
        }
        let _ = SetWindowPos(hwnd, None, spot.left, spot.top, spot.right - spot.left, spot.bottom - spot.top, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);

        let raw = Box::into_raw(w);
        WINDOW.set(raw);
        // Every five minutes or a little later, together with whatever else wakes the processor then.
        SetCoalescableTimer(Some(hwnd), TIMER_CHORES, 300_000, None, 60_000);
        with(|w| w.hz = refresh(hwnd));
        with(|w| w.update_tray());
        cut(hwnd);
        if !background {
            with(|w| w.show());
            if place.is_some_and(|p| p[4] == 1) {
                let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            }
        } else {
            with(|w| w.app.hidden());
            with(|w| w.rest());
        }

        let mut msg = MSG::default();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    WINDOW.set(null_mut());
                    drop(Box::from_raw(raw));
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Work may have reported in the middle of something else, when nobody could listen.
            if crate::engine::news_waits() {
                with(|w| w.news());
            }
            let wait = with(|w| {
                if !w.shown || IsIconic(w.hwnd).as_bool() {
                    return u32::MAX;
                }
                let doze = w.doze();
                let due = w.ui.as_ref().and_then(|u| u.wake).is_some_and(|t| seconds() >= t);
                if w.covered {
                    w.covered = w.ui.as_ref().is_some_and(|u| u.p.covered());
                    if w.covered {
                        return 250;
                    }
                    w.dirty = true;
                }
                if w.dirty || due || w.ui.as_ref().is_none_or(|u| u.moving()) {
                    if w.frame() {
                        // While another window has the attention, what only breathes does so in larger steps.
                        let resting = w.ui.as_ref().is_some_and(|u| u.ambient && !u.brisk && !u.animating) && !w.dirty;
                        return if resting && GetForegroundWindow() != w.hwnd { ASIDE } else { 0 };
                    }
                    w.covered = w.ui.is_some();
                    return 100;
                }
                w.ui.as_ref().and_then(|u| u.wake).map_or(u32::MAX, |t| ((t - seconds()) * 1000.0).ceil().max(1.0) as u32).min(doze)
            })
            .unwrap_or(10);
            if wait > 0 {
                let rests = with(|w| w.rests).unwrap_or(true);
                let quiet = wait > REST && !rests;
                let r = MsgWaitForMultipleObjectsEx(None, if quiet { REST } else { wait }, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                if quiet && r == WAIT_TIMEOUT {
                    with(|w| w.rest());
                }
            }
        }
    }
}
