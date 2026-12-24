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
    /// Key for the icon to fly to the same icon on the next screen.
    pub shared: Id,
    /// Room kept free on the right for a control.
    pub trailing: f32,
    /// Room kept free to the left of the value.
    pub before: f32,
}
impl Default for Row<'_> {
    fn default() -> Self {
        Row { icon: icons::FILE, title: "", note: "", value: "", shared: 0, trailing: 0.0, before: 0.0 }
    }
}

pub const ROW: f32 = 64.0;
pub const GAP: f32 = 8.0;
pub const PILL: f32 = 32.0;

impl Ui {
    // ── surfaces ──

    pub fn glass(&mut self, r: Rect, radius: f32, sheen: f32) {
        let c = self.c();
        self.p.glass(r, radius, &c.fill(sheen), &c.edge());
    }

    /// A glass element that can be pressed. A soft light follows the pointer across it.
    pub fn glass_button(&mut self, id: Id, r: Rect, radius: f32, sheen: f32, depth: f32) -> Press {
        let p = self.press(id, r, radius, depth);
        self.glass(r, radius, sheen);
        self.spot(&p, r, radius);
        p
    }
    pub fn spot(&mut self, p: &Press, r: Rect, radius: f32) {
        if p.hover > 0.01 {
            let s = self.p.to_screen(r);
            let (x, y) = ((self.input.x - s.x) * r.w / s.w.max(1.0), (self.input.y - s.y) * r.h / s.h.max(1.0));
            let a = self.c().spot * p.hover.min(1.0);
            self.p.spotlight(r, radius, x, y, r.h.max(70.0) * 1.9, a);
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
        let radius = TILE.min(r.w * 0.37) + (r.w - 54.0).max(0.0) * 0.12;
        self.tile(r, radius, c.tile, 8.0);
        self.icon(data, r, r.w * 0.47, c.ink);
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
        self.icon(icon, r, 20.0, c);
        self.hint(&p, tip);
        self.release(p)
    }

    /// The mark: a broom on emerald, like the icon of the program. While `busy` it sweeps.
    pub fn mark(&mut self, id: Id, r: Rect, busy: bool) {
        let t = self.turning(id, busy, 2600.0);
        self.mark_now(r, 0.17 * (t * 2.0 * std::f32::consts::TAU).sin(), 1.0);
    }
    /// `swing` turns the broom, `glint` is the size of the star beside it, from 0 to 1.
    pub fn mark_now(&mut self, r: Rect, swing: f32, glint: f32) {
        let c = self.c();
        let round = TILE * r.w / 44.0;
        self.p.shadow(r, round, 8.0, 3.0, fade(c.shade | 0xFF00_0000, c.tile_shadow));
        self.p.glass(r, round, &EMERALD, &[(0.0, 0x40FFFFFF), (1.0, 0x0DFFFFFF)]);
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
        let p = self.press(id, r, PILL, 0.965);
        let ink = if quiet {
            self.p.slab(r, radius::PILL, mix(c.hair, fade(c.ink, 0.13), p.hover));
            c.ink
        } else {
            self.faded(on, |ui| ui.p.shadow(r, r.h / 2.0, 14.0 + 5.0 * p.hover.clamp(0.0, 1.0).round(), 5.0, fade(c.shade, 0.26)));
            let body = mix(c.ink, c.on_ink, 0.10 * p.hover);
            self.p.slab(r, radius::PILL, mix(mix(c.mist, c.base[1], 0.25), body, on));
            mix(fade(c.ink, 0.45), c.on_ink, on)
        };
        let w = self.p.measure(text, TITLE).0;
        let iw = if icon.is_some() { 26.0 } else { 0.0 };
        let x = r.cx() - (w + iw) / 2.0;
        if let Some(i) = icon {
            let turn = 0.25 * p.hover;
            let s = self.p.state();
            self.p.turn(turn, x + 9.0, r.cy());
            let col = if quiet { c.ink } else { mix(ink, c.accent, on) };
            if i == icons::SPARKLE {
                self.p.glyph_filled(i, x, r.cy() - 9.0, 18.0, col);
            } else {
                self.p.glyph(i, x, r.cy() - 9.0, 18.0, col, 1.3);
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
        let w = self.p.measure(text, META).0 + 26.0;
        let r = rect(x, cy - 16.0, w, 32.0);
        let p = self.press(id, r, 11.0, 0.93);
        if strong {
            self.p.slab(r, 11.0, mix(c.accent, 0xFFFFFFFF, 0.22 * p.hover));
            self.p.label(text, META, r, Align::Center, ON_ACCENT);
        } else {
            self.p.slab(r, 11.0, mix(c.hair, fade(c.ink, 0.14), p.hover));
            self.p.label(text, META, r, Align::Center, c.ink);
        }
        (self.release(p), w)
    }
    pub fn small_width(&mut self, text: &str) -> f32 {
        self.p.measure(text, META).0 + 26.0
    }

    pub fn check(&mut self, id: Id, x: f32, y: f32, on: bool) {
        let c = self.c();
        let t = self.spring(id ^ 0x21, if on { 1.0 } else { 0.0 }, LIVELY);
        let k = t.clamp(0.0, 1.0);
        self.p.ring(x, y, 9.5, 1.4, fade(c.faint, (1.0 - k) * 0.8));
        if t > 0.01 {
            self.p.dot(x, y, 10.5 * t.min(1.15), fade(c.accent, k));
            let s = ((t - 0.25) / 0.75).clamp(0.0, 1.0);
            let mut b = Builder::new();
            b.to(x - 4.3, y + 0.3).line(x - 1.3, y + 3.3).line(x + 4.4, y - 3.1);
            if let Some(g) = self.p.shape(&b.part(0.0, s)) {
                self.p.stroke(&g, 1.8, ON_ACCENT);
            }
        }
    }
    /// A check mark with its own area to press.
    pub fn check_button(&mut self, id: Id, x: f32, y: f32, on: bool) -> bool {
        let r = rect(x - 18.0, y - 18.0, 36.0, 36.0);
        let p = self.press(id, r, 18.0, 0.85);
        if p.hover > 0.01 {
            let c = fade(self.c().ink, 0.07 * p.hover);
            self.p.dot(x, y, 16.0, c);
        }
        self.check(id, x, y, on);
        self.release(p)
    }

    pub fn switch(&mut self, id: Id, x: f32, cy: f32, on: bool) {
        let c = self.c();
        let t = self.spring(id ^ 0x22, if on { 1.0 } else { 0.0 }, LIVELY);
        let r = rect(x, cy - 13.0, 42.0, 26.0);
        self.p.bar(r, 13.0, mix(c.mist, c.accent, t));
        self.p.shadow(rect(x + 3.0 + 16.0 * t, cy - 10.0, 20.0, 20.0), 10.0, 5.0, 1.5, fade(0xFF000000, 0.16));
        self.p.dot(x + 13.0 + 16.0 * t, cy, 10.0, 0xFFFFFFFF);
    }

    /// Choice between a few words. The thumb stretches in the direction it travels.
    pub fn segmented(&mut self, id0: Id, r: Rect, options: &[&str], at: usize) -> Option<usize> {
        let c = self.c();
        self.glass(r, radius::PILL, 1.1);
        let inner = r.inset(4.0);
        let cell = inner.w / options.len() as f32;
        let lead = self.spring(id0 ^ 1, at as f32, (0.8, 520.0));
        let trail = self.spring(id0 ^ 2, at as f32, (0.9, 230.0));
        let (a, b) = (lead.min(trail), lead.max(trail) + 1.0);
        self.tile(rect(inner.x + a * cell, inner.y, (b - a) * cell, inner.h), radius::PILL, c.tile, 8.0);
        let mut hit = None;
        for (i, o) in options.iter().enumerate() {
            let o_r = rect(inner.x + i as f32 * cell, inner.y, cell, inner.h);
            let p = self.press(id0 ^ (16 + i as u64), o_r, radius::PILL, 0.95);
            let near = (1.0 - (lead - i as f32).abs()).clamp(0.0, 1.0).max(p.hover * 0.6);
            self.p.label(o, META, o_r, Align::Center, mix(c.muted, c.ink, near));
            if self.release(p) && i != at {
                hit = Some(i);
            }
        }
        hit
    }

    /// Filter with a count. Returns whether it was pressed, and its width.
    pub fn chip(&mut self, id: Id, x: f32, cy: f32, text: &str, n: Option<&str>, on: bool) -> (bool, f32) {
        let c = self.c();
        let tw = self.p.measure(text, META).0;
        let nw = n.map_or(0.0, |n| self.p.measure(n, TINY).0 + 6.0);
        let r = rect(x, cy - 16.0, tw + nw + 26.0, 32.0);
        let t = self.tween(id ^ 0x23, if on { 1.0 } else { 0.0 }, 260.0, out);
        let p = self.press(id, r, radius::PILL, 0.94);
        self.p.slab(r, radius::PILL, mix(mix(c.chip, fade(c.tile, 0.8), p.hover * 0.6), c.ink, t));
        self.p.label(text, META, rect(r.x + 13.0, r.y, tw + 4.0, r.h), Align::Left, mix(c.ink, c.on_ink, t));
        if let Some(n) = n {
            let sub = if self.dark { c.on_ink } else { c.accent };
            self.p.label(n, TINY, rect(r.x + 19.0 + tw, r.y, nw, r.h), Align::Left, mix(c.muted, sub, t));
        }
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
        let v = self.spring_from(id, 0.0, d as f32, (0.82, 70.0 + place as f32 * 18.0));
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

    /// A number whose digits spin like a counter, with an optional unit, centred on `cx`.
    pub fn rolling_number(&mut self, id0: Id, text: &str, unit: &str, t: Type, ut: Type, cx: f32, y: f32) -> f32 {
        let c = self.c();
        // The width comes from the last frame, which is close enough while digits move and exact once they rest.
        let key = id0 ^ 0x7777;
        let last = self.anims.get(&key).map_or(0.0, |a| a.at);
        let mut w = last;
        if last == 0.0 {
            w = self.p.measure(text, t).0 + if unit.is_empty() { 0.0 } else { self.p.measure(unit, ut).0 + t.size * 0.12 };
        }
        let moving = std::mem::replace(&mut self.p.moving, true);
        let start = cx - w / 2.0;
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
    pub fn rolling_bytes(&mut self, id: Id, n: u64, t: Type, ut: Type, cx: f32, y: f32) -> f32 {
        let (a, b) = bytes(n);
        self.rolling_number(id, &a, b, t, ut, cx, y)
    }

    /// Coloured chip centred on `cx`. Returns its width.
    pub fn accent_chip(&mut self, id: Id, cx: f32, y: f32, text: &str) -> f32 {
        let c = self.c();
        let target = self.p.measure(text, META).0 + 20.0;
        let w = self.spring(id ^ 0x41, target, SOFT);
        let r = rect(cx - w / 2.0, y, w, 26.0);
        self.p.slab(r, CHIP, c.accent);
        self.rolling_label(id, text, META, r, Align::Center, ON_ACCENT);
        w
    }

    /// White pill across the edge of a panel.
    pub fn pill(&mut self, cx: f32, cy: f32, text: &str, strong: &str) -> Rect {
        let c = self.c();
        let a = self.p.measure(text, META).0;
        let b = if strong.is_empty() { 0.0 } else { self.p.measure(strong, META).0 + 6.0 };
        let r = rect(cx - (a + b) / 2.0 - 17.0, cy - PILL / 2.0, a + b + 34.0, PILL);
        self.tile(r, radius::PILL, c.tile, 10.0);
        self.p.label(text, META, rect(r.x + 17.0, r.y, a + 2.0, r.h), Align::Left, if strong.is_empty() { c.ink } else { c.muted });
        if !strong.is_empty() {
            self.p.label(strong, META, rect(r.x + 17.0 + a + 6.0, r.y, b + 2.0, r.h), Align::Left, c.ink);
        }
        r
    }
    pub fn panel(&mut self, r: Rect, title: &str) {
        self.glass(r, PANEL, 1.0);
        self.pill(r.cx(), r.y, title, "");
    }

    // ── rows ──

    pub fn row(&mut self, id: Id, r: Rect, row: &Row) -> Press {
        let p = self.glass_button(id, r, radius::ROW, 1.0, 0.985);
        self.icon_tile(row.icon, rect(r.x + 12.0, r.cy() - 20.0, 40.0, 40.0), row.shared);
        self.row_text(r, 64.0, row);
        p
    }
    pub fn row_text(&mut self, r: Rect, left: f32, row: &Row) {
        let c = self.c();
        let mut room = r.w - left - 18.0 - row.trailing - row.before;
        if !row.value.is_empty() {
            let w = self.p.measure(row.value, BODY).0;
            self.p.label(row.value, BODY, rect(r.right() - 18.0 - row.trailing - w, r.y, w + 2.0, r.h), Align::Left, c.ink);
            room -= w + 14.0;
        }
        if row.note.is_empty() {
            self.p.label(row.title, BODY, rect(r.x + left, r.y, room, r.h), Align::Left, c.ink);
        } else {
            self.p.label(row.title, BODY, rect(r.x + left, r.cy() - 20.0, room, 20.0), Align::Left, c.ink);
            self.p.label(row.note, META, rect(r.x + left, r.cy() + 1.0, room, 18.0), Align::Left, c.muted);
        }
    }
    /// Icon and text without a panel behind them.
    pub fn row_and_icon(&mut self, r: Rect, icon: &'static str, title: &str, note: &str) {
        self.icon_tile_now(icon, rect(r.x, r.cy() - 20.0, 40.0, 40.0));
        self.row_text(r, 56.0, &Row { title, note, ..Default::default() });
    }
    /// A row that has nothing to show yet. A sheen runs across it.
    pub fn placeholder(&mut self, r: Rect, i: usize) {
        let c = self.c();
        self.glass(r, radius::ROW, 0.7);
        let t = self.clock(id("shimmer", 0));
        let a = 0.35 + 0.3 * (t * 3.2 - i as f32 * 0.55).sin();
        let k = |x| fade(c.muted, 0.22 * x);
        self.p.slab(rect(r.x + 12.0, r.cy() - 20.0, 40.0, 40.0), TILE, k(a));
        self.p.bar(rect(r.x + 64.0, r.cy() - 13.0, r.w * 0.26, 9.0), 4.5, k(a));
        self.p.bar(rect(r.x + 64.0, r.cy() + 5.0, r.w * 0.40, 7.0), 3.5, k(a * 0.8));
    }
    pub fn empty(&mut self, r: Rect, icon: &'static str, title: &str, note: &str) {
        let c = self.c();
        let y = r.cy() - 60.0;
        let t = self.reveal(id("empty", 0), 700.0, 0.0);
        let e = out(t);
        self.faded(e, |ui| {
            ui.icon_tile_now(icon, rect(r.cx() - 28.0, y - 10.0 * (1.0 - e), 56.0, 56.0));
            ui.p.label(title, TITLE, rect(r.x, y + 74.0, r.w, 22.0), Align::Center, c.ink);
            ui.p.paragraph(note, META, r.cx() - 150.0, y + 98.0, 300.0, true, c.muted);
        });
    }

    // ── search ──

    pub fn search(&mut self, id0: Id, r: Rect, f: &mut Field, hints: &[&str]) {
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
        self.p.turn(-0.2 * lift, r.x + 26.0, r.cy());
        self.icon(icons::SEARCH, rect(r.x + 16.0, r.y, 20.0, r.h), 18.0, mix(c.muted, c.ink, lift));
        self.p.restore(s2);
        if on {
            self.edit(f);
        }
        let area = rect(r.x + 46.0, r.y, r.w - 90.0, r.h);
        if f.text.is_empty() {
            // The hint rolls on to the next suggestion every few seconds.
            let n = ((self.now / 3.2) as usize) % hints.len();
            self.rolling_label(id0 ^ 2, hints[n], BODY, area, Align::Left, c.faint);
            if hints.len() > 1 {
                self.wake_in(3.2 - self.now % 3.2 + 0.01);
            }
        } else {
            if f.all {
                let w = self.p.measure(&f.text, BODY).0.min(area.w);
                self.p.bar(rect(area.x - 2.0, r.cy() - 11.0, w + 4.0, 22.0), 5.0, fade(c.second, 0.35));
            }
            self.p.label(&f.text, BODY, area, Align::Left, c.ink);
            let k = rect(r.right() - 40.0, r.cy() - 15.0, 30.0, 30.0);
            let pop = self.spring_from(id0 ^ 3, 0.0, 1.0, LIVELY);
            let p = self.press(id0 ^ 4, k, 15.0, 0.85);
            self.p.zoom(pop, k.cx(), k.cy());
            self.tile(k.inset(3.0), radius::PILL, c.tile, 6.0);
            self.icon(icons::CLOSE, k, 14.0, c.ink);
            if self.release(p) {
                *f = Field::default();
                self.focus = id0;
            }
        }
        if on {
            let before: String = f.text.chars().take(f.caret).collect();
            let x = area.x + self.p.measure(&before, BODY).0.min(area.w);
            let blink = (self.now * 1.9).fract() < 0.55;
            self.wake_in(0.12);
            if blink && !f.all {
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
        let stroke = |a: (f32, f32), b: (f32, f32), s: f32, e: f32| {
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

    /// The light behind every screen. Moving between screens slides it; while `busy` it also breathes.
    pub fn backdrop(&mut self, slot: Id, mood: Mood, busy: bool) {
        let c = self.c();
        let (w, h) = (self.p.width(), self.p.height());
        let all = rect(0.0, 0.0, w, h);
        let v: [f32; 6] = std::array::from_fn(|i| self.spring(slot ^ (0x100 + i as u64), mood.0[i], LIGHTS));
        let amount = self.tween(slot ^ 0x110, if busy { 1.0 } else { 0.0 }, 1200.0, in_out);
        let s = if amount > 0.0 && !self.calm { (self.clock(slot ^ 0x111) * 0.75).sin() * amount * 0.07 } else { 0.0 };
        let b = c.base;
        self.p.fill_down(all, &[(0.0, b[0]), (0.5, b[1]), (1.0, b[2])]);
        let reach = w.max(h);
        self.p.glow((v[0] + s) * w, (v[1] + s * 0.6) * h, reach * 0.52, &Palette::light(c.glow_a));
        self.p.glow((v[4] - s) * w, v[5] * h, reach * 0.38, &Palette::light(c.glow_white));
        self.p.glow((v[2] - s) * w, (v[3] - s) * h, reach * 0.36, &Palette::light(c.glow_b));
        self.p.grain();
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
use super::theme::radius::{CHIP, PANEL, TILE};
use super::theme::radius;
