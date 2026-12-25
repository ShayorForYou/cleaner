//! The controls. Every one of them is drawn here; nothing comes from Windows.

use super::icons;
use super::theme::*;
use super::*;

/// Bytes as a number and a unit, the way Explorer counts them.
pub fn bytes(n: u64) -> (String, &'static str) {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 999.5 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    if u < 2 && n > 0 {
        return (format!("{}", v.ceil() as u64), U[u]);
    }
    (if v < 99.95 && u > 0 { format!("{v:.1}") } else { format!("{v:.0}") }, U[u])
}
pub fn size(n: u64) -> String {
    let (a, b) = bytes(n);
    format!("{a} {b}")
}
/// 1234567 as "1,234,567".
pub fn number(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
pub fn count(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        _ if one.ends_with('y') && !one.ends_with("ay") => format!("{} {}ies", number(n as u64), &one[..one.len() - 1]),
        _ if one.ends_with('s') => format!("{} {one}es", number(n as u64)),
        _ => format!("{} {one}s", number(n as u64)),
    }
}

#[derive(Default, Clone)]
pub struct Field {
    pub text: String,
    caret: usize,
    all: bool,
}

pub struct Row<'a> {
    pub icon: &'static str,
    pub title: &'a str,
    pub note: &'a str,
    pub value: &'a str,
    /// Room kept free on the right for a control.
    pub trailing: f32,
    /// Room kept free to the left of the value.
    pub before: f32,
}
impl Default for Row<'_> {
    fn default() -> Self {
        Row { icon: icons::FILE, title: "", note: "", value: "", trailing: 0.0, before: 0.0 }
    }
}

/// Height of a row in a list, and the space between two.
pub const ROW: f32 = 46.0;
pub const GAP: f32 = 6.0;
/// Where the text of a row begins, right of its icon.
pub const TEXT: f32 = 52.0;
/// Height of the controls beside a title, and of the main buttons.
pub const CONTROL: f32 = 34.0;
pub const BUTTON: f32 = 38.0;
/// What the title of a panel takes at its top.
pub const HEADING: f32 = 36.0;

/// From this width on a page has room for two columns, and a list for columns of its own.
pub const WIDE: f32 = 820.0;
/// Height of the line above a list with columns.
pub const HEAD: f32 = 28.0;

/// The columns of a list: what stays free on the left and right, and the share each one has of the rest. The first and
/// the last are what counts; those in between explain.
#[derive(Clone, Copy)]
pub struct Columns {
    pub left: f32,
    pub right: f32,
    pub shares: &'static [f32],
    pub names: &'static [&'static str],
}

/// Place of the icon in a row.
pub fn icon_place(r: Rect) -> Rect {
    rect(r.x + 12.0, r.cy() - 15.0, 30.0, 30.0)
}

impl Ui {
    // ── surfaces ──

    pub fn glass(&mut self, r: Rect, radius: f32, sheen: f32) {
        self.card(r, radius, sheen, 0.0);
    }
    /// A card, `up` from 0 to 1 above the others.
    fn card(&mut self, r: Rect, radius: f32, sheen: f32, up: f32) {
        let c = self.c();
        self.p.shadow(r, radius, 9.0, 3.0 + 3.0 * up, fade(c.shade | 0xFF00_0000, c.card_shadow * (1.0 + 0.9 * up)));
        self.p.glass(r, radius, &c.fill(sheen), &c.edge());
    }

    /// A card that can be pressed. It rises towards the pointer, a soft light follows across it, and a press sends out a
    /// ripple.
    pub fn glass_button(&mut self, id: Id, r: Rect, radius: f32, sheen: f32, depth: f32) -> Press {
        let p = self.press(id, r, radius, depth);
        let up = p.hover.clamp(0.0, 1.0);
        self.p.shift(0.0, -2.0 * up);
        self.card(r, radius, sheen, up);
        self.spot(&p, r, radius);
        p
    }
    pub fn spot(&mut self, p: &Press, r: Rect, radius: f32) {
        if p.hover > 0.01 {
            let s = self.p.to_screen(r);
            let new = ((self.input.x - s.x) * r.w / s.w.max(1.0), (self.input.y - s.y) * r.h / s.h.max(1.0));
            if p.over && !self.lights.iter().any(|l| l.0 == p.id) {
                self.lights.rotate_right(1);
                self.lights[0] = (p.id, new.0, new.1);
            }
            let (x, y) = self.lights.iter().find(|l| l.0 == p.id).map_or(new, |l| (l.1, l.2));
            let a = self.c().spot * p.hover.min(1.0);
            let c = self.c().accent;
            self.p.spotlight(r, radius, (x, y, r.h.max(70.0) * 1.9), c, a);
        }
        self.ripple(p, r, radius);
    }
    fn ripple(&mut self, p: &Press, r: Rect, radius: f32) {
        let Some((id, x, y, since)) = self.ripple else { return };
        let t = (self.now - since) as f32 / 0.62;
        if id == p.id && t < 1.0 && !self.calm {
            self.animating = true;
            let c = self.c().accent;
            self.p.spotlight(r, radius, (x * r.w, y * r.h, 12.0 + r.w.max(r.h) * 1.15 * out(t)), c, 0.85 * (1.0 - t) * (1.0 - t));
        }
    }
    /// Draws an icon that perks up under the pointer.
    pub fn perked(&mut self, hover: f32, r: Rect, draw: impl FnOnce(&mut Ui)) {
        let s = self.p.state();
        if hover > 0.001 {
            self.p.zoom(1.0 + 0.10 * hover, r.cx(), r.cy());
            self.p.turn(-0.10 * hover, r.cx(), r.cy());
        }
        draw(self);
        self.p.restore(s);
    }
    fn hue(icon: &str) -> Hue {
        use icons::*;
        match icon {
            DISK | WINDOWS | FILE | TEXT | LINES | GLOBE | EXPORT | CLOCK => Hue::Sky,
            IMAGE | FRAME | EYE | TWINS | LAYERS => Hue::Violet,
            VIDEO | GAME | ROCKET | TRASH | BROKEN | LARGE => Hue::Coral,
            MUSIC | PULSE | CHECK | SHIELD | GRID => Hue::Leaf,
            _ => Hue::Honey,
        }
    }

    /// Solid tile that sits above the glass.
    pub fn tile(&mut self, r: Rect, radius: f32, color: Color, lift: f32) {
        let c = self.c();
        self.p.shadow(r, radius, lift, 3.0, fade(c.shade | 0xFF00_0000, c.tile_shadow));
        self.p.slab(r, radius, color);
    }

    pub fn icon(&mut self, data: &'static str, r: Rect, size: f32, c: Color) {
        self.p.glyph(data, r.cx() - size / 2.0, r.cy() - size / 2.0, size, c, 1.3);
    }

    /// A white tile with an icon in it. With a `shared` key it flies to the tile with the same key on the next screen.
    pub fn icon_tile(&mut self, data: &'static str, r: Rect, shared: Id) {
        if shared != 0 {
            let page = self.page;
            self.flights[page].insert(shared, (r, data));
            if self.flying && self.flights[1 - page].contains_key(&shared) {
                return;
            }
        }
        self.icon_tile_now(data, r);
    }
    pub fn icon_tile_now(&mut self, data: &'static str, r: Rect) {
        let c = self.c();
        let radius = TILE.min(r.w * 0.34) + (r.w - 40.0).max(0.0) * 0.2;
        let (back, ink) = c.hues[Self::hue(data) as usize];
        self.tile(r, radius, back, 5.0);
        self.p.glyph(data, r.cx() - r.w * 0.26, r.cy() - r.w * 0.26, r.w * 0.52, ink, 1.6);
    }

    pub fn hint(&mut self, p: &Press, text: &str) {
        let t = self.tween_from(p.id ^ 0x71, 0.0, if p.over && !self.input.down { 1.0 } else { 0.0 }, 1.0, if p.over { 450.0 } else { 0.0 }, linear);
        if t >= 1.0 {
            self.tip = Some((text.to_string(), self.p.to_screen(p.rect)));
        }
    }
    pub fn draw_tip(&mut self) {
        let tip = self.tip.take();
        let show = self.tween(id("tip", 0), if tip.is_some() { 1.0 } else { 0.0 }, 130.0, out);
        let Some((text, at)) = tip else { return };
        let c = self.c();
        let w = self.p.measure(&text, META).0 + 22.0;
        let x = (at.cx() - w / 2.0).clamp(8.0, self.p.width() - w - 8.0);
        let below = at.bottom() + 8.0 + 28.0 < self.p.height();
        let r = rect(x, if below { at.bottom() + 8.0 } else { at.y - 36.0 }, w, 28.0).off(0.0, (1.0 - show) * -4.0);
        self.faded(show, |ui| {
            ui.tile(r, 9.0, c.ink, 10.0);
            ui.p.label(&text, META, r, Align::Center, c.on_ink);
        });
    }

    // ── buttons ──

    pub fn icon_button(&mut self, id: Id, r: Rect, icon: &'static str, tip: &str) -> bool {
        let p = self.glass_button(id, r, TILE, 1.2, 0.9);
        let c = self.c().ink;
        self.icon(icon, r, r.w * 0.5, c);
        self.hint(&p, tip);
        self.release(p)
    }

    /// The mark: a broom on honey, like the icon of the program. While `busy` it sweeps.
    pub fn mark(&mut self, id: Id, r: Rect, busy: bool) {
        let t = self.turning(id, busy, 2600.0);
        self.mark_now(r, 0.17 * (t * 2.0 * std::f32::consts::TAU).sin(), 1.0);
    }
    /// `swing` turns the broom, `glint` is the size of the star beside it, from 0 to 1.
    pub fn mark_now(&mut self, r: Rect, swing: f32, glint: f32) {
        let c = self.c();
        let round = TILE * r.w / 44.0;
        self.p.shadow(r, round, 8.0, 3.0, fade(c.shade | 0xFF00_0000, c.tile_shadow));
        self.p.glass(r, round, &HONEY, &[(0.0, 0x80FFFFFF), (1.0, 0x26FFFFFF)]);
        let s = self.p.state();
        self.p.turn(swing, r.cx(), r.cy());
        for (part, color) in icons::BROOM {
            self.p.glyph_filled(part, r.x, r.y, r.w, color);
        }
        self.p.restore(s);
        if glint > 0.01 {
            self.star(r.x + r.w * 0.282, r.y + r.w * 0.3, r.w * 0.105 * glint, (1.0 - glint) * 1.2, 0xFFFFFFFF);
        }
    }
    pub fn star(&mut self, x: f32, y: f32, k: f32, turn: f32, c: Color) {
        let s = self.p.state();
        self.p.turn(turn, x, y);
        self.p.glyph_filled(icons::STAR, x - k, y - k, k * 2.0, c);
        self.p.restore(s);
    }

    pub fn main_button(&mut self, id: Id, r: Rect, text: &str, icon: Option<&'static str>, quiet: bool, enabled: bool) -> bool {
        let c = self.c();
        let on = self.tween(id ^ 0x31, if enabled { 1.0 } else { 0.0 }, 260.0, out);
        let was = self.live;
        self.live &= enabled;
        let p = self.press(id, r, r.h / 2.0, 0.965);
        let ink = if quiet {
            self.p.slab(r, radius::PILL, mix(c.hair, fade(c.ink, 0.13), p.hover));
            c.ink
        } else {
            self.faded(on, |ui| ui.p.shadow(r, r.h / 2.0, 9.0 + 4.0 * p.hover.clamp(0.0, 1.0).round(), 3.0, fade(c.shade, 0.22)));
            let body = mix(c.ink, c.on_ink, 0.10 * p.hover);
            self.p.slab(r, radius::PILL, mix(mix(c.mist, c.base[1], 0.25), body, on));
            // A glint runs across it when the pointer arrives.
            let g = self.tween(id ^ 0x33, if p.over && enabled { 1.0 } else { 0.0 }, if p.over { 700.0 } else { 1.0 }, in_out);
            if g > 0.0 && g < 1.0 {
                self.p.spotlight(r, r.h / 2.0, (-30.0 + (r.w + 60.0) * g, r.h / 2.0, 34.0), c.accent, 0.75);
            }
            mix(fade(c.ink, 0.45), c.on_ink, on)
        };
        self.ripple(&p, r, r.h / 2.0);
        let w = self.p.measure(text, TITLE).0;
        let iw = if icon.is_some() { 22.0 } else { 0.0 };
        let x = r.cx() - (w + iw) / 2.0;
        if let Some(i) = icon {
            let turn = 0.25 * p.hover;
            let s = self.p.state();
            self.p.turn(turn, x + 8.0, r.cy());
            let col = if quiet { c.ink } else { mix(ink, c.accent, on) };
            if i == icons::SPARKLE {
                self.p.glyph_filled(i, x, r.cy() - 8.0, 16.0, col);
            } else {
                self.p.glyph(i, x, r.cy() - 8.0, 16.0, col, 1.3);
            }
            self.p.restore(s);
        }
        self.rolling_label(id ^ 0x32, text, TITLE, rect(x + iw, r.y, w + 2.0, r.h), Align::Left, ink);
        let hit = self.release(p);
        self.live = was;
        hit && enabled
    }

    /// A small text button.
    pub fn small_button(&mut self, id: Id, x: f32, cy: f32, text: &str, strong: bool) -> (bool, f32) {
        let c = self.c();
        let w = self.small_width(text);
        let r = rect(x, cy - 13.0, w, 26.0);
        let p = self.press(id, r, SMALL, 0.93);
        if strong {
            self.p.slab(r, SMALL, mix(c.accent, 0xFFFFFFFF, 0.22 * p.hover));
            self.p.label(text, META, r, Align::Center, ON_ACCENT);
        } else {
            self.p.slab(r, SMALL, mix(c.hair, fade(c.ink, 0.14), p.hover));
            self.p.label(text, META, r, Align::Center, c.ink);
        }
        (self.release(p), w)
    }
    pub fn small_width(&mut self, text: &str) -> f32 {
        self.p.measure(text, META).0 + 22.0
    }

    pub fn check(&mut self, id: Id, x: f32, y: f32, on: bool) {
        let c = self.c();
        let t = self.spring(id ^ 0x21, if on { 1.0 } else { 0.0 }, LIVELY);
        let k = t.clamp(0.0, 1.0);
        self.p.ring(x, y, 8.0, 1.3, fade(c.faint, (1.0 - k) * 0.8));
        if t > 0.01 {
            self.p.dot(x, y, 9.0 * t.min(1.15), fade(c.accent, k));
            let s = ((t - 0.25) / 0.75).clamp(0.0, 1.0);
            let mut b = Builder::new();
            b.to(x - 3.7, y + 0.3).line(x - 1.1, y + 2.8).line(x + 3.8, y - 2.7);
            if let Some(g) = self.p.shape(&b.part(0.0, s)) {
                self.p.stroke(&g, 1.6, ON_ACCENT);
            }
        }
    }
    /// A check mark with its own area to press.
    pub fn check_button(&mut self, id: Id, x: f32, y: f32, on: bool) -> bool {
        let r = rect(x - 16.0, y - 16.0, 32.0, 32.0);
        let p = self.press(id, r, 16.0, 0.85);
        if p.hover > 0.01 {
            let c = fade(self.c().ink, 0.07 * p.hover);
            self.p.dot(x, y, 14.0, c);
        }
        self.check(id, x, y, on);
        self.release(p)
    }

    pub fn switch(&mut self, id: Id, x: f32, cy: f32, on: bool) {
        let c = self.c();
        let t = self.spring(id ^ 0x22, if on { 1.0 } else { 0.0 }, LIVELY);
        let r = rect(x, cy - 10.0, SWITCH, 20.0);
        self.p.bar(r, 10.0, mix(c.mist, c.accent, t));
        self.p.shadow(rect(x + 2.0 + 14.0 * t, cy - 8.0, 16.0, 16.0), 8.0, 4.0, 1.0, fade(0xFF000000, 0.16));
        self.p.dot(x + 10.0 + 14.0 * t, cy, 8.0, 0xFFFFFFFF);
    }

    /// Choice between a few words. The thumb stretches in the direction it travels.
    pub fn segmented(&mut self, id0: Id, r: Rect, options: &[&str], at: impl Into<Option<usize>>) -> Option<usize> {
        let on: Option<usize> = at.into();
        // While none of them holds, the thumb fades where it was.
        let shown = self.tween(id0 ^ 3, if on.is_some() { 1.0 } else { 0.0 }, 200.0, out);
        let at = on.unwrap_or_else(|| self.anims.get(&(id0 ^ 1)).map_or(0, |a| a.to as usize));
        let c = self.c();
        self.glass(r, radius::PILL, 1.1);
        let inner = r.inset(3.0);
        let cell = inner.w / options.len() as f32;
        let lead = self.spring(id0 ^ 1, at as f32, (0.8, 520.0));
        let trail = self.spring(id0 ^ 2, at as f32, (0.9, 230.0));
        let (a, b) = (lead.min(trail), lead.max(trail) + 1.0);
        self.faded(shown, |ui| ui.tile(rect(inner.x + a * cell, inner.y, (b - a) * cell, inner.h), radius::PILL, c.tile, 8.0));
        let mut hit = None;
        for (i, o) in options.iter().enumerate() {
            let o_r = rect(inner.x + i as f32 * cell, inner.y, cell, inner.h);
            let p = self.press(id0 ^ (16 + i as u64), o_r, radius::PILL, 0.95);
            let near = (1.0 - (lead - i as f32).abs()).clamp(0.0, 1.0).min(shown).max(p.hover * 0.6);
            self.p.label(o, META, o_r, Align::Center, mix(c.muted, c.ink, near));
            if self.release(p) && Some(i) != on {
                hit = Some(i);
            }
        }
        hit
    }

    /// One of a few choices. Returns whether it was pressed, and its width.
    pub fn chip(&mut self, id: Id, x: f32, cy: f32, text: &str, on: bool) -> (bool, f32) {
        let c = self.c();
        let tw = self.p.measure(text, META).0;
        let r = rect(x, cy - 13.0, tw + 22.0, 26.0);
        let t = self.tween(id ^ 0x23, if on { 1.0 } else { 0.0 }, 260.0, out);
        let p = self.press(id, r, radius::PILL, 0.94);
        self.p.slab(r, radius::PILL, mix(mix(c.chip, fade(c.tile, 0.8), p.hover * 0.6), c.ink, t));
        self.p.label(text, META, rect(r.x + 11.0, r.y, tw + 4.0, r.h), Align::Left, mix(c.ink, c.on_ink, t));
        (self.release(p), r.w)
    }

    // ── labels that move ──

    /// Text that rolls upwards when it changes.
    pub fn rolling_label(&mut self, id: Id, text: &str, t: Type, r: Rect, align: Align, c: Color) {
        let (now, frame, calm) = (self.now, self.frame, self.calm);
        let e = self.rolls.entry(id).or_insert_with(|| Roll { now: text.into(), was: String::new(), since: f64::NEG_INFINITY, seen: frame });
        if e.seen + 1 < frame {
            (e.now, e.since) = (text.into(), f64::NEG_INFINITY);
        }
        if e.now != text {
            e.was = std::mem::replace(&mut e.now, text.into());
            e.since = now;
        }
        e.seen = frame;
        let ms = ((now - e.since) * 1000.0) as f32;
        if ms >= 440.0 || calm {
            self.p.label(text, t, r, align, c);
            return;
        }
        let was = e.was.clone();
        self.animating = true;
        let moving = std::mem::replace(&mut self.p.moving, true);
        let h = t.size * 0.7;
        let gone = (ms / 170.0).min(1.0);
        let wide = rect(if align == Align::Center { r.x - 100.0 } else { r.x }, r.y, r.w + if align == Align::Right { 0.0 } else { 200.0 }, r.h);
        self.p.label(&was, t, wide.off(0.0, -h * in_out(ms / 220.0)), align, fade(c, 1.0 - gone));
        self.p.label(text, t, r.off(0.0, h * (1.0 - out(ms / 380.0))), align, fade(c, ((ms - 60.0) / 260.0).clamp(0.0, 1.0)));
        self.p.moving = moving;
    }

    fn digit(&mut self, id: Id, d: u32, place: usize, t: Type, x: f32, y: f32, c: Color) -> f32 {
        // It spins when it changes, not every time it comes into sight.
        let v = self.spring(id, d as f32, (0.82, 70.0 + place as f32 * 18.0));
        const S: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        let at = v.clamp(0.0, 9.0);
        let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
        let (a, b) = (self.p.measure(S[lo], t).0, self.p.measure(S[hi], t).0);
        let w = a + (b - a) * (at - at.floor());
        for (i, s) in S.iter().enumerate().take(hi + 2).skip(lo.saturating_sub(1)) {
            let away = i as f32 - v;
            if away.abs() < 0.74 {
                let g = self.p.measure(s, t).0;
                self.p.text(s, t, x + (w - g) / 2.0, y + away * t.size * 0.72, fade(c, 1.0 - away.abs() * 1.35));
            }
        }
        w
    }

    /// A number whose digits spin like a counter, with an optional unit. It begins at `x0`, or is centred on it.
    pub fn rolling_number(&mut self, id0: Id, text: &str, unit: &str, t: Type, ut: Type, x0: f32, y: f32, center: bool) -> f32 {
        let c = self.c();
        // The width comes from the last frame, which is close enough while digits move and exact once they rest.
        let key = id0 ^ 0x7777;
        let last = self.anims.get(&key).map_or(0.0, |a| a.at);
        let mut w = last;
        if last == 0.0 {
            w = self.p.measure(text, t).0 + if unit.is_empty() { 0.0 } else { self.p.measure(unit, ut).0 + t.size * 0.12 };
        }
        let moving = std::mem::replace(&mut self.p.moving, true);
        let start = if center { x0 - w / 2.0 } else { x0 };
        let mut x = start;
        let n = text.chars().count();
        // Places count from the point, so units stay units when a digit is added.
        let point = text.chars().position(|c| c == '.').unwrap_or(n);
        for (i, ch) in text.chars().enumerate() {
            let place = if i < point { point - i } else { 32 + i - point };
            if let Some(d) = ch.to_digit(10) {
                x += self.digit(id0 ^ ((place as u64 + 1) << 20), d, place % 32, t, x, y, c.ink);
            } else {
                x += self.p.text(&ch.to_string(), t, x, y, c.ink);
            }
        }
        if !unit.is_empty() {
            x += t.size * 0.12;
            x += self.p.text(unit, ut, x, y + (t.size - ut.size), c.muted);
        }
        self.p.moving = moving;
        self.snap(key, x - start);
        x - start
    }
    pub fn rolling_bytes(&mut self, id: Id, n: u64, t: Type, ut: Type, x: f32, y: f32, center: bool) -> f32 {
        let (a, b) = bytes(n);
        self.rolling_number(id, &a, b, t, ut, x, y, center)
    }

    /// Coloured chip centred on `cx`. Returns its width.
    pub fn accent_chip(&mut self, id: Id, cx: f32, y: f32, text: &str) -> f32 {
        let c = self.c();
        let target = self.p.measure(text, META).0 + 16.0;
        let w = self.spring(id ^ 0x41, target, SOFT);
        let r = rect(cx - w / 2.0, y, w, 22.0);
        self.p.slab(r, CHIP, c.accent);
        self.rolling_label(id, text, META, r, Align::Center, ON_ACCENT);
        w
    }

    /// A surface with a title in its upper left corner. What is inside begins [`HEADING`] below its top.
    pub fn panel(&mut self, r: Rect, title: &str) {
        self.glass(r, PANEL, 1.0);
        let c = self.c().ink;
        self.p.label(title, TITLE, rect(r.x + 16.0, r.y + 10.0, r.w - 32.0, 18.0), Align::Left, c);
    }

    // ── rows ──

    /// Draws `k` times as large. `draw` gets the same place in its own measure.
    pub fn sized<R>(&mut self, k: f32, r: Rect, draw: impl FnOnce(&mut Ui, Rect) -> R) -> R {
        let s = self.p.state();
        if k != 1.0 {
            self.p.zoom(k, r.x, r.y);
        }
        let out = draw(self, rect(r.x, r.y, r.w / k, r.h / k));
        self.p.restore(s);
        out
    }
    /// Something to press on a surface it shares with others: it only lights up.
    pub fn cell(&mut self, id: Id, r: Rect, radius: f32) -> Press {
        let p = self.press(id, r, radius, 0.985);
        if p.hover > 0.0 {
            let c = self.c();
            self.p.slab(r, radius, fade(c.accent, if self.dark { 0.13 } else { 0.24 } * p.hover));
        }
        self.ripple(&p, r, radius);
        p
    }
    /// A row of a list, without its text. A fine line parts it from the one above.
    pub fn line(&mut self, id: Id, r: Rect, first: bool) -> Press {
        self.parting(r, first);
        self.cell(id, rect(r.x + 4.0, r.y + 2.0, r.w - 8.0, r.h - 4.0), radius::TILE)
    }
    pub fn parting(&mut self, r: Rect, first: bool) {
        if !first {
            let c = self.c().hair;
            self.p.bar(rect(r.x + 14.0, r.y - 0.5, r.w - 28.0, 1.0), 0.0, c);
        }
    }
    /// A row of a list with icon, title and note.
    pub fn row(&mut self, id: Id, r: Rect, row: &Row, first: bool) -> Press {
        let p = self.line(id, r, first);
        self.perked(p.hover, icon_place(r), |ui| ui.icon_tile_now(row.icon, icon_place(r)));
        self.row_text(r, TEXT, row);
        p
    }
    /// The texts of a row in columns, or with `head` their names.
    pub fn columns(&mut self, r: Rect, k: &Columns, texts: &[&str], head: bool) {
        let c = self.c();
        let room = r.w - k.left - k.right;
        let mut x = r.x + k.left;
        for (i, (t, s)) in texts.iter().zip(k.shares).enumerate() {
            let (w, last) = (room * s, i + 1 == k.shares.len());
            let (kind, ink) = if head { (TINY, c.muted) } else if i == 0 || last { (BODY, c.ink) } else { (META, c.muted) };
            self.p.label(t, kind, rect(x, r.y, w - if last { 0.0 } else { 16.0 }, r.h), if last { Align::Right } else { Align::Left }, ink);
            x += w;
        }
    }
    pub fn row_text(&mut self, r: Rect, left: f32, row: &Row) {
        let c = self.c();
        let mut room = r.w - left - 14.0 - row.trailing - row.before;
        if !row.value.is_empty() {
            let w = self.p.measure(row.value, BODY).0;
            self.p.label(row.value, BODY, rect(r.right() - 14.0 - row.trailing - w, r.y, w + 2.0, r.h), Align::Left, c.ink);
            room -= w + 12.0;
        }
        if row.note.is_empty() {
            self.p.label(row.title, BODY, rect(r.x + left, r.y, room, r.h), Align::Left, c.ink);
        } else {
            self.p.label(row.title, BODY, rect(r.x + left, r.cy() - 17.0, room, 18.0), Align::Left, c.ink);
            self.p.label(row.note, META, rect(r.x + left, r.cy(), room, 16.0), Align::Left, c.muted);
        }
    }
    /// Icon and text without a panel behind them.
    pub fn row_and_icon(&mut self, r: Rect, icon: &'static str, title: &str, note: &str) {
        self.icon_tile_now(icon, rect(r.x, r.cy() - 16.0, 32.0, 32.0));
        self.row_text(r, 44.0, &Row { title, note, ..Default::default() });
    }
    /// A row that has nothing to show yet. A sheen runs across it.
    pub fn placeholder(&mut self, r: Rect, i: usize) {
        let c = self.c();
        // After a few waves it stands still. Whatever takes that long says itself how far it is.
        let t = self.glided(id("shimmer", 0), 4.0);
        let a = 0.35 + 0.3 * (t * 3.2 - i as f32 * 0.55).sin();
        let k = |x| fade(c.muted, 0.22 * x);
        self.p.slab(icon_place(r), TILE, k(a));
        self.p.bar(rect(r.x + TEXT, r.cy() - 11.0, r.w * 0.26, 8.0), 4.0, k(a));
        self.p.bar(rect(r.x + TEXT, r.cy() + 4.0, r.w * 0.40, 6.0), 3.0, k(a * 0.8));
    }
    /// A list that has nothing to show yet.
    pub fn waiting(&mut self, r: Rect, h: f32) {
        let n = ((r.h / h) as usize).min(9);
        let all = rect(r.x, r.y, r.w, n as f32 * h);
        self.glass(all, PANEL, 1.0);
        for i in 0..n {
            let q = rect(r.x, r.y + i as f32 * h, r.w, h);
            self.parting(q, i == 0);
            self.placeholder(q, i);
        }
    }
    pub fn empty(&mut self, r: Rect, icon: &'static str, title: &str, note: &str) {
        let c = self.c();
        let y = r.cy() - 60.0;
        let t = self.reveal(id("empty", 0), 700.0, 0.0);
        let e = out(t);
        self.faded(e, |ui| {
            ui.icon_tile_now(icon, rect(r.cx() - 22.0, y + 12.0 - 10.0 * (1.0 - e), 44.0, 44.0));
            ui.p.label(title, TITLE, rect(r.x, y + 68.0, r.w, 20.0), Align::Center, c.ink);
            ui.p.paragraph(note, META, r.cx() - 150.0, y + 90.0, 300.0, true, c.muted);
        });
    }

    // ── search ──

    pub fn search(&mut self, id0: Id, r: Rect, f: &mut Field, hint: &str) {
        let c = self.c();
        if self.key(Key::Find) {
            self.focus = id0;
            f.all = !f.text.is_empty();
        }
        let on = self.live && self.focus == id0;
        let lift = self.spring(id0 ^ 1, if on { 1.0 } else { 0.0 }, SOFT);
        let s = self.p.state();
        self.p.zoom(1.0 + 0.010 * lift, r.cx(), r.cy());
        if self.dark {
            self.glass(r, radius::PILL, 1.3 + (lift.clamp(0.0, 1.0) * 5.0).round() * 0.1);
        } else {
            self.p.shadow(r, r.h / 2.0, 18.0, 6.0, fade(c.shade, 0.12 * lift));
            self.p.slab(r, radius::PILL, fade(c.tile, 0.55 * lift));
            self.glass(r, radius::PILL, 1.3);
        }
        self.region(id0, r, true, true);
        let s2 = self.p.state();
        self.p.turn(-0.2 * lift, r.x + 20.0, r.cy());
        self.icon(icons::SEARCH, rect(r.x + 11.0, r.y, 18.0, r.h), 15.0, mix(c.muted, c.ink, lift));
        self.p.restore(s2);
        if on {
            self.edit(f);
        }
        let area = rect(r.x + 35.0, r.y, r.w - 68.0, r.h);
        if f.text.is_empty() {
            self.p.label(hint, BODY, area, Align::Left, c.faint);
        } else {
            if f.all {
                let w = self.p.measure(&f.text, BODY).0.min(area.w);
                self.p.bar(rect(area.x - 2.0, r.cy() - 10.0, w + 4.0, 20.0), 5.0, fade(c.second, 0.35));
            }
            self.p.label(&f.text, BODY, area, Align::Left, c.ink);
            let k = rect(r.right() - 31.0, r.cy() - 13.0, 26.0, 26.0);
            let pop = self.spring_from(id0 ^ 3, 0.0, 1.0, LIVELY);
            let p = self.press(id0 ^ 4, k, 13.0, 0.85);
            self.p.zoom(pop, k.cx(), k.cy());
            self.tile(k.inset(3.0), radius::PILL, c.tile, 6.0);
            self.icon(icons::CLOSE, k, 12.0, c.ink);
            if self.release(p) {
                *f = Field::default();
                self.focus = id0;
            }
        }
        if on {
            let before: String = f.text.chars().take(f.caret).collect();
            let x = area.x + self.p.measure(&before, BODY).0.min(area.w);
            // It blinks twice in a bit more than a second, and needs a picture only when it comes or goes.
            let beat = (self.now * 1.9).fract();
            self.wake_in(if beat < 0.55 { 0.55 - beat } else { 1.0 - beat } / 1.9 + 0.01);
            if beat < 0.55 && !f.all {
                self.p.bar(rect(x, r.cy() - 9.0, 1.5, 18.0), 0.75, c.ink);
            }
        }
        self.p.restore(s);
    }

    fn edit(&mut self, f: &mut Field) {
        let mut chars: Vec<char> = f.text.chars().collect();
        f.caret = f.caret.min(chars.len());
        let mut typed: Vec<char> = std::mem::take(&mut self.input.chars);
        if self.key(Key::Paste)
            && let Some(p) = self.input.paste.take()
        {
            typed.extend(p.chars().filter(|c| !c.is_control()).take(200));
        }
        let erase = self.key(Key::Backspace);
        let delete = self.key(Key::Delete);
        if f.all && (!typed.is_empty() || erase || delete) {
            chars.clear();
            f.caret = 0;
            f.all = false;
        } else if erase && f.caret > 0 {
            f.caret -= 1;
            chars.remove(f.caret);
        } else if delete && f.caret < chars.len() {
            chars.remove(f.caret);
        }
        for c in typed {
            chars.insert(f.caret, c);
            f.caret += 1;
        }
        for (k, to) in [(Key::Left, f.caret.saturating_sub(1)), (Key::Right, (f.caret + 1).min(chars.len())), (Key::Home, 0), (Key::End, chars.len())] {
            if self.key(k) {
                f.caret = to;
                f.all = false;
            }
        }
        if self.key(Key::All) {
            f.all = !chars.is_empty();
            f.caret = chars.len();
        }
        if self.pressed == self.focus {
            f.all = false;
            f.caret = chars.len();
        }
        f.text = chars.into_iter().collect();
    }

    // ── theme ──

    /// A sun whose rays pull in while a shadow slides across it and leaves a crescent; for automatic it grows and an A
    /// is written inside.
    pub fn theme_glyph(&mut self, id0: Id, r: Rect, mode: usize) {
        let v = self.spring(id0 ^ 1, if mode == 1 { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.2);
        let auto = self.spring(id0 ^ 2, if mode == 2 { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
        let turn = self.tween(id0 ^ 3, if mode == 2 { std::f32::consts::TAU } else { 0.0 }, 900.0, out);
        let c = self.c().ink;
        let u = 20.0 / 24.0;
        let (x, y) = (r.cx(), r.cy());
        let radius = (4.0 + 3.6 * v + 2.9 * auto) * u;
        // The bite comes in from the upper right and stops where the crescent looks best.
        let (bx, by, br) = (x + (12.0 - 8.0 * v) * u, y + (-12.0 + 8.0 * v) * u, radius * 0.86);
        let d = (bx - x).hypot(by - y);
        let tau = std::f32::consts::TAU;
        if d >= radius + br {
            self.p.ring(x, y, radius, 1.4, c);
        } else {
            let a = ((radius * radius + d * d - br * br) / (2.0 * radius * d)).clamp(-1.0, 1.0).acos();
            let b = ((br * br + d * d - radius * radius) / (2.0 * br * d)).clamp(-1.0, 1.0).acos();
            let to = (by - y).atan2(bx - x);
            self.p.arc(x, y, radius, to + a, tau - 2.0 * a, 1.4, c);
            self.p.arc(bx, by, br, to + tau / 2.0 - b, 2.0 * b, 1.4, c);
        }
        let mut stroke = |a: (f32, f32), b: (f32, f32), s: f32, e: f32| {
            let t = ((auto - s) / (e - s)).clamp(0.0, 1.0);
            if t > 0.0 {
                self.p.line(x + a.0 * u, y + a.1 * u, x + (a.0 + (b.0 - a.0) * t) * u, y + (a.1 + (b.1 - a.1) * t) * u, 1.4, c);
            }
        };
        stroke((-2.7, 3.2), (0.0, -3.6), 0.3, 0.6);
        stroke((0.0, -3.6), (2.7, 3.2), 0.6, 0.85);
        stroke((-1.7, 1.0), (1.7, 1.0), 0.85, 1.0);
        let rays = (1.0 - v * 1.6).clamp(0.0, 1.0);
        if rays > 0.0 {
            for i in 0..8 {
                let a = i as f32 * tau / 8.0 + v - turn;
                let (s, k) = a.sin_cos();
                let from = 7.0 + 2.2 * auto;
                let to = from + (2.3 - 0.7 * auto) * rays;
                self.p.line(x + k * from * u, y + s * from * u, x + k * to * u, y + s * to * u, 1.4, fade(c, rays));
            }
        }
    }

    /// What lives behind every screen. Moving between screens slides the lights; while `busy` they roam further.
    pub fn backdrop(&mut self, mood: Mood, busy: bool) {
        let c = self.c();
        let m = mood.0;
        let light = |x, y, reach, color| Light { x, y, reach, color };
        let s = Scene {
            base: c.base,
            lights: [
                light(m[0], m[1], 0.56, c.glow_a),
                light(1.0 - m[0], 1.0 - m[1] * 0.5, 0.40, c.glow_c),
                light(m[4], m[5], 0.36, c.glow_white),
                light(m[2], m[3], 0.44, c.glow_b),
            ],
            dust: c.dust,
            drift: if self.calm { 0.0 } else if busy { 1.7 } else { 1.0 },
            orb: None,
        };
        self.p.scene(&s, self.now);
    }

    /// A glass ball filled up to `level`, with liquid that moves by itself.
    pub fn orb(&mut self, x: f32, y: f32, r: f32, level: f32) {
        let c = self.c();
        let [back, top, bottom, empty] = c.liquid;
        self.p.shadow(rect(x - r, y - r, 2.0 * r, 2.0 * r), r, 10.0, 4.0, fade(c.shade | 0xFF00_0000, 0.30));
        self.p.orb(Orb { x, y, r, level, back, front: [top, bottom], empty });
        self.p.ring(x, y, r, 2.5, 0xCCFFFFFF);
        self.p.arc(x, y, r - 7.0, 3.55, 0.75, 3.0, 0x99FFFFFF);
        self.p.dot(x - (r - 7.0) * 0.52, y - (r - 7.0) * 0.855, 1.6, 0x99FFFFFF);
    }

    /// Runs a light around the outline of a panel while `on`.
    pub fn traced(&mut self, id0: Id, r: Rect, radius: f32, on: bool) {
        let a = self.tween(id0 ^ 1, if on { 1.0 } else { 0.0 }, 500.0, out);
        if a <= 0.0 {
            return;
        }
        let t = self.clock(id0 ^ 2);
        let c = self.c().accent_line;
        let path = Builder::squircle(r, radius);
        let head = (t / 2.6).fract();
        // A tail that thins out behind the head.
        for i in 0..6 {
            let len = 0.045;
            let from = (head - (i + 1) as f32 * len + 1.0).fract();
            if let Some(s) = self.p.shape(&path.part(from, from + len + 0.002)) {
                self.p.stroke(&s, 1.9 - 0.2 * i as f32, fade(c, a * (1.0 - i as f32 / 6.0)));
            }
        }
    }
}
/// Width of a switch.
pub const SWITCH: f32 = 34.0;
const SMALL: f32 = 9.0;

use super::theme::radius::{CHIP, PANEL, TILE};
use super::theme::radius;
