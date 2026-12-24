//! Scripted input and pictures of the window, for checking the real program without a person at the mouse.
//! `CLEANER_SCRIPT="wait 1500; shot home; click 300 400; wait 900; shot clean; quit"`

use std::time::Instant;

use crate::ui::{Key, Ui};

pub struct Script {
    steps: Vec<String>,
    at: usize,
    until: Option<Instant>,
    times: Vec<f32>,
    last: Instant,
    gaps: Vec<f32>,
}

impl Script {
    pub fn new() -> Script {
        let s = std::env::var("CLEANER_SCRIPT").unwrap_or_default();
        Script {
            steps: s.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            at: 0, until: None, times: Vec::new(), last: Instant::now(), gaps: Vec::new(),
        }
    }
    pub fn timed(&mut self, ms: f32) {
        self.times.push(ms);
        self.gaps.push(self.last.elapsed().as_secs_f32() * 1000.0);
        self.last = Instant::now();
    }
    pub fn after(&mut self, ui: &mut Ui) {
        while self.at < self.steps.len() {
            if let Some(u) = self.until {
                if Instant::now() < u {
                    // Only at the end, so that a wait shows whether the window really rests.
                    ui.wake_in((u - Instant::now()).as_secs_f64() + 0.002);
                    return;
                }
                self.until = None;
            }
            let step = self.steps[self.at].clone();
            self.at += 1;
            let mut a = step.split_whitespace();
            let cmd = a.next().unwrap_or("");
            let rest: Vec<&str> = a.collect();
            let n = |i: usize| rest.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            match cmd {
                "wait" => self.until = Some(Instant::now() + std::time::Duration::from_millis(n(0) as u64)),
                "move" => (ui.input.x, ui.input.y) = (n(0), n(1)),
                "click" => {
                    (ui.input.x, ui.input.y) = (n(0), n(1));
                    ui.mouse_down(false);
                    ui.mouse_up();
                    ui.animating = true;
                    self.until = Some(Instant::now());
                    return;
                }
                "wheel" => ui.input.wheel = n(0),
                "type" => ui.input.chars.extend(rest.join(" ").chars()),
                "tab" => ui.tab(false),
                "key" => ui.input.keys.push(match rest[0] {
                    "find" => Key::Find,
                    "back" => Key::Back,
                    "theme" => Key::Theme,
                    "settings" => Key::Settings,
                    "quit" => Key::Quit,
                    "right" => Key::Right,
                    "delete" => Key::Delete,
                    _ => Key::Escape,
                }),
                "shot" => {
                    if let Ok((w, h, px)) = ui.p.read_back() {
                        let mut f = Vec::with_capacity(px.len() + 54);
                        f.extend(b"BM");
                        f.extend((px.len() as u32 + 54).to_le_bytes());
                        f.extend([0u8; 4]);
                        f.extend(54u32.to_le_bytes());
                        f.extend(40u32.to_le_bytes());
                        f.extend((w as i32).to_le_bytes());
                        f.extend((-(h as i32)).to_le_bytes());
                        f.extend([1, 0, 32, 0]);
                        f.extend([0u8; 24]);
                        f.extend(px);
                        let _ = std::fs::write(format!("{}.bmp", rest[0]), f);
                    }
                }
                "count" => {
                    eprintln!("[{}] ms n={}", rest.join(" "), self.times.len());
                    self.times.clear();
                    self.gaps.clear();
                }
                "times" => {
                    let show = |v: &mut Vec<f32>| {
                        v.sort_by(f32::total_cmp);
                        let p = |q: f32| v.get(((v.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(0.0);
                        format!("n={} p50={:.2} p95={:.2} p99={:.2} max={:.2}", v.len(), p(0.5), p(0.95), p(0.99), p(1.0))
                    };
                    eprintln!("[{}] build ms {} | gap ms {}", rest.join(" "), show(&mut self.times), show(&mut self.gaps));
                    self.times.clear();
                    self.gaps.clear();
                }
                // Changes the size of the window in pixels, and says what a point of its outside does.
                "size" => {
                    let (w, h) = (n(0) as i32, n(1) as i32);
                    std::thread::spawn(move || unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::*;
                        let _ = SetWindowPos(crate::window::hwnd(), None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                    });
                }
                "hit" => {
                    let (x, y) = (n(0) as i32, n(1) as i32);
                    std::thread::spawn(move || unsafe {
                        use windows::Win32::Foundation::*;
                        use windows::Win32::UI::WindowsAndMessaging::*;
                        let mut r = RECT::default();
                        let _ = GetWindowRect(crate::window::hwnd(), &mut r);
                        let (px, py) = (if x < 0 { r.right + x } else { r.left + x }, if y < 0 { r.bottom + y } else { r.top + y });
                        let h = SendMessageW(crate::window::hwnd(), WM_NCHITTEST, None, Some(LPARAM((py << 16 | px & 0xFFFF) as isize)));
                        eprintln!("[hit {x} {y}] {} in {}x{}", h.0, r.right - r.left, r.bottom - r.top);
                    });
                }
                "quit" => std::process::exit(0),
                _ => {}
            }
            ui.animating = true;
        }
    }
}
