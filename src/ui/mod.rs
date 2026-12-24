//! A small immediate-mode kit. Screens draw themselves from the model every frame; only motion and input are
//! remembered between frames, by id. A frame is drawn while something moves and never otherwise.

pub mod charts;
pub mod icons;
pub mod kit;
pub mod theme;

use std::collections::HashMap;

use crate::gfx::*;
use theme::*;

pub type Id = u64;

/// An id from a name and a number, stable between frames.
pub fn id(name: &str, n: usize) -> Id {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in name.bytes().chain(n.to_le_bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Clone, Copy)]
struct Anim {
    at: f32,
    speed: f32,
    from: f32,
    to: f32,
    start: f64,
    seen: u64,
}

struct Roll {
    now: String,
    was: String,
    since: f64,
    seen: u64,
}

#[derive(Clone, Copy)]
struct Region {
    id: Id,
    /// What can be hit, in window coordinates.
    hit: Rect,
    /// The whole element, which may be scrolled out of view.
    whole: Rect,
    focusable: bool,
    text: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Escape,
    Enter,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Delete,
    Backspace,
    All,
    Paste,
    Copy,
    Find,
    Refresh,
    Back,
    Settings,
    Theme,
    Quit,
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    pub wheel: f32,
    pub keys: Vec<Key>,
    pub chars: Vec<char>,
    pub paste: Option<String>,
}

pub struct Ui {
    pub p: Painter,
    pub input: Input,
    pub now: f64,
    pub dt: f32,
    pub frame: u64,
    pub dark: bool,
    /// The person asked Windows for less motion.
    pub calm: bool,
    pub animating: bool,
    /// Only something that breathes in the background moves; a fast display may skip every other frame.
    pub ambient: bool,
    /// A time at which a frame is needed although nothing moves until then.
    pub wake: Option<f64>,
    pub live: bool,
    pub hand: bool,
    pub ibeam: bool,
    anims: HashMap<Id, Anim>,
    rolls: HashMap<Id, Roll>,
    regions: Vec<Region>,
    prev: Vec<Region>,
    clips: Vec<Rect>,
    pub hover: Id,
    pressed: Id,
    clicked: Id,
    doubled: Id,
    pub focus: Id,
    /// Focus came from the keyboard, so it is shown.
    pub ring: bool,
    /// Start of the current page's entrance; negative infinity once it is over.
    pub intro: f64,
    /// Places of icons that fly between screens: one map for the arriving page and one for the leaving page.
    pub flights: [HashMap<Id, (Rect, &'static str)>; 2],
    /// A hint for the element the pointer rests on, drawn last.
    pub tip: Option<(String, Rect)>,
    pub page: usize,
    pub flying: bool,
    pub theme_at: (f32, f32),
    /// Different for every graphics device, so pictures made for an old one can be told apart.
    pub serial: u64,
}

/// Returned by [`Ui::press`]; hand it back to [`Ui::release`] when the element is drawn.
pub struct Press {
    id: Id,
    rect: Rect,
    radius: f32,
    before: State,
    pub hover: f32,
    pub over: bool,
}

impl Ui {
    pub fn new(p: Painter) -> Ui {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ui {
            p, input: Input { x: -1.0, y: -1.0, ..Default::default() }, now: 0.0, dt: 0.0, frame: 1, dark: false, calm: false,
            animating: false, ambient: false, wake: None, live: true, hand: false, ibeam: false, anims: HashMap::new(), rolls: HashMap::new(),
            regions: Vec::new(), prev: Vec::new(), clips: Vec::new(), hover: 0, pressed: 0, clicked: 0, doubled: 0, focus: 0,
            ring: false, intro: f64::NEG_INFINITY, flights: Default::default(), tip: None, page: 0, flying: false, theme_at: (0.0, 0.0),
            serial: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub fn c(&self) -> &'static Palette {
        if self.dark { &NIGHT } else { &DAY }
    }

    /// Whether the next frame will differ from this one.
    pub fn moving(&self) -> bool {
        self.animating || self.ambient
    }

    pub fn begin(&mut self, now: f64) {
        // The first frame after a rest must not jump by the time spent resting.
        self.dt = ((now - self.now) as f32).clamp(0.0, 0.1);
        if !self.moving() {
            self.dt = self.dt.min(1.0 / 60.0);
        }
        self.now = now;
        self.frame += 1;
        self.animating = false;
        self.ambient = false;
        self.wake = None;
        self.hand = false;
        self.ibeam = false;
        std::mem::swap(&mut self.prev, &mut self.regions);
        self.regions.clear();
        self.hover = self.top(self.input.x, self.input.y);
        self.p.begin();
    }

    pub fn end(&mut self) -> Result<()> {
        if !self.clips.is_empty() {
            debug_assert!(false, "clip left open");
            self.clips.clear();
        }
        self.clicked = 0;
        self.doubled = 0;
        self.input.wheel = 0.0;
        self.input.keys.clear();
        self.input.chars.clear();
        self.input.paste = None;
        if self.frame.is_multiple_of(128) {
            let f = self.frame;
            self.anims.retain(|_, a| a.seen + 2 > f);
            self.rolls.retain(|_, a| a.seen + 2 > f);
        }
        // The element under a resting pointer may have changed, for instance when a sheet opens.
        let under = self.regions.iter().rev().find(|r| r.hit.has(self.input.x, self.input.y));
        self.hand = under.is_some_and(|r| r.focusable && !r.text);
        self.ibeam = under.is_some_and(|r| r.text);
        if under.map_or(0, |r| r.id) != self.hover {
            self.animating = true;
        }
        self.p.end()
    }

    // ── motion ──

    fn anim(&mut self, id: Id, first: f32) -> Anim {
        match self.anims.get(&id) {
            // Something that was off the screen for a while starts afresh.
            Some(a) if a.seen + 1 >= self.frame => *a,
            _ => Anim { at: first, speed: 0.0, from: first, to: first, start: self.now, seen: 0 },
        }
    }

    pub fn spring_from(&mut self, id: Id, first: f32, target: f32, s: Spring) -> f32 {
        let mut a = self.anim(id, first);
        if a.seen != self.frame {
            if self.calm {
                (a.at, a.speed) = (target, 0.0);
            } else if a.at != target || a.speed != 0.0 {
                let c = 2.0 * s.0 * s.1.sqrt();
                let n = (self.dt / 0.004).ceil().max(1.0);
                let h = self.dt / n;
                for _ in 0..n as i32 {
                    a.speed += ((target - a.at) * s.1 - a.speed * c) * h;
                    a.at += a.speed * h;
                }
                let scale = (a.from - target).abs().max(0.001).min(target.abs().max(1.0));
                if (a.at - target).abs() < 0.0008 * scale.max(1.0) && a.speed.abs() < 0.01 * scale.max(1.0) {
                    (a.at, a.speed) = (target, 0.0);
                } else {
                    self.animating = true;
                }
            }
            if a.to != target {
                a.from = a.at;
                a.to = target;
                if a.at != target {
                    self.animating = true;
                }
            }
            a.seen = self.frame;
            self.anims.insert(id, a);
        }
        a.at
    }
    pub fn spring(&mut self, id: Id, target: f32, s: Spring) -> f32 {
        self.spring_from(id, target, target, s)
    }
    /// Puts a spring somewhere at once, for instance under a dragging finger.
    pub fn snap(&mut self, id: Id, at: f32) {
        self.anims.insert(id, Anim { at, speed: 0.0, from: at, to: at, start: self.now, seen: self.frame });
    }

    pub fn tween_from(&mut self, id: Id, first: f32, target: f32, ms: f32, delay: f32, ease: fn(f32) -> f32) -> f32 {
        let mut a = self.anim(id, first);
        if a.seen != self.frame {
            if a.to != target {
                (a.from, a.to, a.start) = (a.at, target, self.now);
            }
            let t = if self.calm { 1.0 } else { ((self.now - a.start) * 1000.0 - delay as f64) as f32 / ms };
            a.at = if t >= 1.0 { target } else { a.from + (a.to - a.from) * ease(t.max(0.0)) };
            if t < 1.0 && a.from != a.to {
                self.animating = true;
            }
            a.seen = self.frame;
            self.anims.insert(id, a);
        }
        a.at
    }
    pub fn tween(&mut self, id: Id, target: f32, ms: f32, ease: fn(f32) -> f32) -> f32 {
        self.tween_from(id, target, target, ms, 0.0, ease)
    }
    /// 0 to 1 once, from the moment the id is first seen.
    pub fn reveal(&mut self, id: Id, ms: f32, delay: f32) -> f32 {
        self.tween_from(id, 0.0, 1.0, ms, delay, linear)
    }
    /// Follows a value without asking for the full frame rate: for progress that runs beside other things.
    pub fn follow(&mut self, id: Id, target: f32) -> f32 {
        let mut a = self.anim(id, target);
        if a.seen != self.frame {
            a.at = if self.calm || (target - a.at).abs() < 0.0005 { target } else { a.at + (target - a.at) * (1.0 - (-self.dt * 9.0).exp()) };
            a.to = target;
            self.ambient |= a.at != target;
            a.seen = self.frame;
            self.anims.insert(id, a);
        }
        a.at
    }
    /// Seconds since the id was first seen, while frames are drawn. Keeps drawing.
    pub fn clock(&mut self, id: Id) -> f32 {
        let mut a = self.anim(id, 0.0);
        a.seen = self.frame;
        self.anims.insert(id, a);
        self.ambient = true;
        (self.now - a.start) as f32
    }
    /// 0 to 1 again and again while `on`; then it completes the turn and rests at 0.
    pub fn turning(&mut self, id: Id, on: bool, ms: f32) -> f32 {
        let mut a = self.anim(id, 0.0);
        if a.seen != self.frame {
            if on || a.at > 0.0 {
                if self.calm && !on {
                    a.at = 0.0;
                } else {
                    a.at += self.dt * 1000.0 / ms;
                    if a.at >= 1.0 {
                        a.at = if on { a.at.fract() } else { 0.0 };
                    }
                    self.ambient = true;
                }
            }
            a.seen = self.frame;
            self.anims.insert(id, a);
        }
        a.at
    }
    pub fn wake_in(&mut self, seconds: f64) {
        let t = self.now + seconds;
        self.wake = Some(self.wake.map_or(t, |w| w.min(t)));
    }

    /// Staggered entrance: element `index` of a page rises into place a moment after the one before it.
    pub fn enter<R>(&mut self, index: usize, rise: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
        let t = if self.calm { 1.0 } else { ((self.now - self.intro) * 1000.0) as f32 };
        let t = (t - index.min(11) as f32 * 48.0) / 520.0;
        if t >= 1.0 {
            return draw(self);
        }
        self.animating = true;
        let e = out(t.max(0.0));
        let s = self.p.state();
        let was = self.p.moving;
        self.p.moving = true;
        self.p.dim(e);
        self.p.shift(0.0, (1.0 - e) * rise);
        let r = draw(self);
        self.p.restore(s);
        self.p.moving = was;
        r
    }

    // ── input ──

    fn top(&self, x: f32, y: f32) -> Id {
        self.prev.iter().rev().find(|r| r.hit.has(x, y)).map_or(0, |r| r.id)
    }
    pub fn covered(&self, x: f32, y: f32) -> bool {
        self.latest(x, y) != 0
    }
    fn latest(&self, x: f32, y: f32) -> Id {
        self.regions.iter().rev().find(|r| r.hit.has(x, y)).map_or(0, |r| r.id)
    }
    pub fn mouse_down(&mut self, double: bool) {
        self.input.down = true;
        self.pressed = self.latest(self.input.x, self.input.y);
        self.focus = self.pressed;
        self.ring = false;
        if double {
            self.doubled = self.pressed;
        }
    }
    pub fn mouse_up(&mut self) {
        self.input.down = false;
        if self.pressed != 0 && self.latest(self.input.x, self.input.y) == self.pressed {
            self.clicked = self.pressed;
        }
        self.pressed = 0;
    }
    pub fn cancel(&mut self) {
        self.input.down = false;
        self.pressed = 0;
    }
    pub fn tab(&mut self, back: bool) {
        let ids: Vec<Id> = self.regions.iter().filter(|r| r.focusable).map(|r| r.id).collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        self.focus = match ids.iter().position(|i| *i == self.focus) {
            Some(i) => ids[if back { (i + n - 1) % n } else { (i + 1) % n }],
            None => ids[if back { n - 1 } else { 0 }],
        };
        self.ring = true;
    }
    /// Enter or space on the focused element. Returns false when nothing has the focus.
    pub fn activate(&mut self) -> bool {
        let on = self.ring && self.regions.iter().any(|r| r.id == self.focus && !r.text);
        if on {
            self.clicked = self.focus;
        }
        on
    }
    pub fn typing(&self) -> bool {
        self.regions.iter().any(|r| r.id == self.focus && r.text)
    }
    pub fn key(&mut self, k: Key) -> bool {
        let n = self.input.keys.len();
        self.input.keys.retain(|x| *x != k);
        n != self.input.keys.len()
    }

    pub fn clip(&mut self, r: Rect) {
        self.p.clip(r);
        let s = self.p.to_screen(r);
        let s = self.clips.last().map_or(s, |c| c.clip(s));
        self.clips.push(s);
    }
    pub fn unclip(&mut self) {
        self.p.unclip();
        self.clips.pop();
    }

    /// Makes an area react to the pointer. The last one drawn is on top.
    pub fn region(&mut self, id: Id, r: Rect, focusable: bool, text: bool) {
        if !self.live || self.p.alpha() < 0.2 {
            return;
        }
        let whole = self.p.to_screen(r);
        let hit = self.clips.last().map_or(whole, |c| c.clip(whole));
        self.regions.push(Region { id, hit, whole, focusable, text });
    }
    pub fn clicked(&self, id: Id) -> bool {
        self.live && self.clicked == id
    }
    pub fn doubled(&self, id: Id) -> bool {
        self.live && self.doubled == id
    }
    pub fn held(&self, id: Id) -> bool {
        self.live && self.pressed == id && self.input.down
    }
    pub fn over(&self, id: Id) -> bool {
        self.live && self.hover == id
    }
    fn focused_area(&self) -> Option<Rect> {
        self.prev.iter().find(|r| r.id == self.focus).map(|r| r.whole)
    }

    /// Starts an element that sinks when pressed. Everything drawn until [`Ui::release`] moves with it.
    pub fn press(&mut self, id: Id, r: Rect, radius: f32, depth: f32) -> Press {
        self.region(id, r, true, false);
        let over = self.over(id);
        let down = self.held(id) && over;
        let k = if down { self.spring(id, 1.0, (1.0, 1400.0)) } else { self.spring(id, 0.0, LIVELY) };
        let hover = self.spring(id ^ 0x55, if over { 1.0 } else { 0.0 }, (1.0, 320.0));
        let before = self.p.state();
        if k != 0.0 {
            self.p.zoom(1.0 + (depth - 1.0) * k, r.cx(), r.cy());
        }
        Press { id, rect: r, radius, before, hover, over }
    }
    pub fn release(&mut self, p: Press) -> bool {
        if self.ring && self.focus == p.id && self.live {
            let c = self.c().ink;
            self.p.slab_edge(p.rect.inset(-2.5), p.radius + 2.5, 1.6, c);
        }
        self.p.restore(p.before);
        self.clicked(p.id)
    }

    // ── scrolling ──

    /// Clips to `view` and moves by the scroll position. Returns the vertical offset to add to the content.
    pub fn scroll(&mut self, id: Id, s: &mut Scroll, view: Rect, content: f32) -> f32 {
        let max = (content - view.h).max(0.0);
        let scr = self.p.to_screen(view);
        let here = self.live && scr.has(self.input.x, self.input.y);
        if here && self.input.wheel != 0.0 {
            s.target -= self.input.wheel;
        }
        if here && !self.typing() {
            for (k, d) in [(Key::PageDown, view.h * 0.9), (Key::PageUp, -view.h * 0.9), (Key::End, 1e7), (Key::Home, -1e7), (Key::Down, 70.0), (Key::Up, -70.0)] {
                if self.key(k) {
                    s.target += d;
                }
            }
        }
        // Keep the element the keyboard is on in view.
        if self.ring && self.live && self.focus != s.shown
            && let Some(f) = self.focused_area()
            && f.x >= scr.x - 4.0 && f.right() <= scr.right() + 4.0
        {
            s.shown = self.focus;
            if f.y < scr.y + 8.0 {
                s.target -= scr.y + 24.0 - f.y;
            } else if f.bottom() > scr.bottom() - 8.0 {
                s.target += f.bottom() - scr.bottom() + 24.0;
            }
        }
        // The thumb can be dragged.
        let grip = id ^ 0x5C;
        if max > 0.0 {
            let h = (view.h / content * view.h).max(36.0);
            let run = view.h - h - 8.0;
            let track = rect(view.right() - 10.0, view.y, 10.0, view.h);
            self.region(grip, track, false, false);
            if self.held(grip) {
                let k = view.h / scr.h;
                s.target = ((self.input.y - scr.y) * k - h / 2.0 - 4.0) / run * max;
                s.at += (s.target - s.at) * 0.5;
            }
        }
        s.target = s.target.clamp(0.0, max);
        let gap = s.target - s.at;
        if gap.abs() < 0.3 || self.calm {
            s.at = s.target;
        } else {
            s.at += gap * (1.0 - (-self.dt * 17.0).exp());
            self.animating = true;
        }
        s.moving = s.at != s.target;
        self.clip(view);
        -s.at
    }
    pub fn end_scroll(&mut self, id: Id, s: &Scroll, view: Rect, content: f32) {
        self.unclip();
        let max = content - view.h;
        if max <= 0.0 {
            return;
        }
        let near = self.over(id ^ 0x5C) || self.held(id ^ 0x5C);
        let show = self.tween(id ^ 0x5D, if s.moving || near { 1.0 } else { 0.0 }, if s.moving || near { 120.0 } else { 700.0 }, in_out);
        let h = (view.h / content * view.h).max(36.0);
        let y = view.y + 4.0 + (view.h - h - 8.0) * s.at / max;
        let w = 3.0 + 2.0 * self.spring(id ^ 0x5E, if near { 1.0 } else { 0.0 }, SOFT);
        let c = fade(self.c().muted, 0.18 + 0.4 * show);
        self.p.bar(rect(view.right() - w - 2.0, y, w, h), w / 2.0, c);
    }
    /// Opacity of a row near the top or bottom of a list, so it dissolves instead of being cut off.
    pub fn edge(&self, y: f32, h: f32, view: Rect) -> f32 {
        let top = (y + h - view.y) / h;
        let bottom = (view.bottom() - y) / h;
        let t = top.min(bottom).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Draws with less opacity.
    pub fn faded<R>(&mut self, a: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
        let s = self.p.state();
        self.p.dim(a);
        let r = draw(self);
        self.p.restore(s);
        r
    }
}

#[derive(Clone, Copy, Default)]
pub struct Scroll {
    pub at: f32,
    pub target: f32,
    moving: bool,
    shown: Id,
}
