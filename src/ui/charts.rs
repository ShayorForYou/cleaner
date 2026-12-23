//! Lines, rings, gauges and the dust that drifts while cleaning.

use std::f32::consts::{PI, TAU};

use super::kit::size;
use super::theme::*;
use super::*;

/// One step of the activity chart.
#[derive(Clone, Default)]
pub struct Bucket {
    pub top: String,
    pub bottom: String,
    pub added: u64,
    pub freed: u64,
    pub slots: Vec<u64>,
}

/// A line through points whose corners are rounded.
fn soft_line(pts: &[(f32, f32)], r: f32) -> Builder {
    let mut b = Builder::new();
    b.to(pts[0].0, pts[0].1);
    for i in 1..pts.len() - 1 {
        let (p, q, n) = (pts[i - 1], pts[i], pts[i + 1]);
        let toward = |a: (f32, f32), b: (f32, f32)| {
            let d = (a.0 - b.0).hypot(a.1 - b.1).max(0.001);
            let k = r.min(d / 2.0) / d;
            (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)
        };
        let (s, e) = (toward(q, p), toward(q, n));
        b.line(s.0, s.1);
        let c = |a: (f32, f32)| (a.0 + (q.0 - a.0) * 2.0 / 3.0, a.1 + (q.1 - a.1) * 2.0 / 3.0);
        let (c1, c2) = (c(s), c(e));
        b.cubic(c1.0, c1.1, c2.0, c2.1, e.0, e.1);
    }
    let l = pts[pts.len() - 1];
    b.line(l.0, l.1);
    b
}

impl Ui {
    #[allow(clippy::too_many_arguments)]
    fn trend(&mut self, r: Rect, v: &[f32], c: Color, width: f32, shown: f32) {
        let cell = r.w / v.len() as f32;
        let y = |i: usize| r.bottom() - r.h * v[i];
        let mut pts = vec![(r.x, y(0))];
        pts.extend((0..v.len()).map(|i| (r.x + (i as f32 + 0.5) * cell, y(i))));
        pts.push((r.right(), y(v.len() - 1)));
        if let Some(s) = self.p.shape(&soft_line(&pts, 14.0)) {
            if shown < 1.0 {
                self.p.clip(rect(r.x, r.y - 40.0, r.w * shown, r.h + 80.0));
                self.p.stroke(&s, width, c);
                self.p.unclip();
            } else {
                self.p.stroke(&s, width, c);
            }
        }
    }
    fn lines(&mut self, id0: Id, b: &[Bucket]) -> (Vec<f32>, Vec<f32>) {
        let peak = b.iter().map(|b| b.added.max(b.freed)).max().unwrap_or(0).max(1) as f32;
        let a = b.iter().enumerate().map(|(i, b)| self.spring(id0 ^ (0x200 + i as u64), b.added as f32 / peak, (0.78, 130.0))).collect();
        let f = b.iter().enumerate().map(|(i, b)| self.spring(id0 ^ (0x300 + i as u64), b.freed as f32 / peak, (0.78, 130.0))).collect();
        (a, f)
    }

    /// Two bare lines for a card: rose for what arrived, jade for what was freed.
    pub fn mini_trend(&mut self, id0: Id, r: Rect, b: &[Bucket]) {
        if b.is_empty() {
            return;
        }
        let (added, freed) = self.lines(id0, b);
        let t = in_out(self.reveal(id0, 1300.0, 420.0));
        let c = self.c();
        let r = rect(r.x, r.y + 3.0, r.w, r.h - 6.0);
        self.trend(r, &added, c.second, 1.7, t);
        self.trend(r, &freed, c.accent_line, 1.7, t);
    }

    /// Pale bars show when inside each step files arrived; the lines add them up. Drag or press to move the marker.
    pub fn trend_chart(&mut self, id0: Id, r: Rect, b: &[Bucket], at: usize) -> Option<usize> {
        let c = self.c();
        let n = b.len();
        let plot = rect(r.x, r.y, r.w, r.h - 56.0);
        self.region(id0, r, false, false);
        let mut pick = None;
        if self.held(id0) {
            let s = self.p.to_screen(r);
            let i = (((self.input.x - s.x) / s.w * n as f32).max(0.0) as usize).min(n - 1);
            if i != at {
                pick = Some(i);
            }
        }
        let shown = in_out(self.reveal(id0, 1300.0, 180.0));
        let peak = b.iter().flat_map(|b| &b.slots).max().copied().unwrap_or(0).max(1) as f32;
        let total: usize = b.iter().map(|b| b.slots.len()).sum();
        let step = plot.w / total.max(1) as f32;
        let tall = plot.h - 40.0;
        for (i, v) in b.iter().flat_map(|b| &b.slots).enumerate() {
            let grown = out(((shown * 1.5 - i as f32 / total as f32) / 0.5).clamp(0.0, 1.0));
            let k = self.spring(id0 ^ (0x400 + i as u64), *v as f32 / peak, (0.78, 130.0)).max(0.0);
            let h = (5.0 + (tall - 5.0) * k) * grown;
            self.p.bar(rect(plot.x + (i as f32 + 0.5) * step - 1.0, plot.bottom() - h, 2.0, h), 1.0, c.bar);
        }
        let (added, freed) = self.lines(id0, b);
        let l = rect(plot.x, plot.y + 58.0, plot.w, plot.h - 68.0);
        self.trend(l, &added, c.second, 2.2, shown);
        self.trend(l, &freed, c.accent_line, 2.2, shown);

        let m = self.spring(id0 ^ 1, at as f32, (0.72, 320.0));
        let show = ((shown - 0.6) / 0.4).clamp(0.0, 1.0);
        if show > 0.0 {
            let x = plot.x + (m + 0.5) * plot.w / n as f32;
            let f = m.clamp(0.0, n as f32 - 1.0);
            let (i, j) = (f as usize, (f as usize + 1).min(n - 1));
            let v = |a: &[f32]| a[i] + (a[j] - a[i]) * (f - i as f32);
            let y = l.bottom() - l.h * v(&added).max(v(&freed));
            self.p.line(x, plot.bottom(), x, plot.bottom() - (plot.bottom() - y) * show, 1.6, c.ink);
            self.p.dot(x, y, 6.0 * show, c.on_ink);
            self.p.dot(x, y, 4.2 * show, c.ink);
            let text = format!("{} new  ·  {} freed", size(b[at].added), size(b[at].freed));
            let tw = self.p.measure(&text, META).0 + 24.0;
            let w = self.spring(id0 ^ 2, tw, SOFT);
            let t = rect((x - w / 2.0).clamp(plot.x + 4.0, (plot.right() - w - 4.0).max(plot.x + 4.0)), y - 42.0, w, 29.0);
            self.faded(show, |ui| {
                ui.tile(t, 9.0, c.ink, 10.0);
                ui.p.label(&text, META, t, Align::Center, c.on_ink);
            });
        }
        let cell = r.w / n as f32;
        for (i, k) in b.iter().enumerate() {
            let on = self.tween(id0 ^ (0x500 + i as u64), if i == at { 1.0 } else { 0.0 }, 220.0, out);
            let ink = mix(c.faint, c.ink, on);
            let q = rect(r.x + i as f32 * cell, r.bottom() - 46.0, cell, 22.0);
            self.p.label(&k.top, BODY, q, Align::Center, ink);
            self.p.label(&k.bottom, META, q.off(0.0, 21.0), Align::Center, ink);
        }
        pick
    }

    /// Ring of parts. The arcs sweep out from the top and the one in `focus` swells.
    pub fn parts_ring(&mut self, id0: Id, cx: f32, cy: f32, r: f32, parts: &[(u64, Color)], focus: Option<usize>) {
        let c = self.c();
        let sweep = in_out(self.reveal(id0, 1250.0, 160.0));
        self.p.ring(cx, cy, r, 1.0, c.track);
        let total: u64 = parts.iter().map(|p| p.0).sum();
        if total == 0 {
            return;
        }
        let present = parts.iter().filter(|p| p.0 > 0).count();
        let base = 7.0;
        // Round ends stick out by half the stroke on both sides, so the gap has to include them.
        let gap = if present > 1 { (base + 4.0) / r } else { 0.0 };
        let free = (TAU - gap * present as f32).max(0.1);
        let mut a = -PI / 2.0 + gap / 2.0;
        for (i, (v, col)) in parts.iter().enumerate() {
            let swell = self.spring(id0 ^ (0x600 + i as u64), if focus == Some(i) { 1.0 } else { 0.0 }, LIVELY).max(0.0);
            let share = self.spring(id0 ^ (0x700 + i as u64), *v as f32 / total as f32, SOFT);
            if *v == 0 {
                continue;
            }
            let arc = free * share * sweep;
            self.p.arc(cx, cy, r, a, arc.max(0.002), base + 6.0 * swell, *col);
            a += arc + gap * sweep;
        }
    }

    /// A row of fine ticks, lit up to `v` by a wave that runs through once.
    pub fn ticks(&mut self, id0: Id, r: Rect, v: f32) {
        let c = self.c();
        let wave = in_out(self.reveal(id0, 1500.0, 200.0));
        let v = self.spring(id0 ^ 1, v, SOFT);
        let n = (r.w / 8.0) as i32;
        let step = r.w / n as f32;
        let lit = if v <= 0.0 { 0 } else { ((v * n as f32).round() as i32).max(1) };
        for i in 0..n {
            let passed = ((wave * 1.35 - i as f32 / n as f32) / 0.35).clamp(0.0, 1.0);
            let crest = (passed * PI).sin();
            let on = i < lit;
            let h = if on { r.h * 0.6 } else { r.h * 0.36 } + crest * r.h * 0.4;
            self.p.bar(rect(r.x + i as f32 * step + step / 2.0 - 1.0, r.cy() - h / 2.0, 2.0, h), 1.0, if on { mix(c.bar, c.accent_line, passed) } else { c.bar });
        }
    }

    /// A thin bar split into parts.
    pub fn split_bar(&mut self, id0: Id, r: Rect, parts: &[(u64, Color)]) {
        let total = parts.iter().map(|p| p.0).sum::<u64>().max(1) as f32;
        let t = out(self.reveal(id0, 900.0, 100.0));
        let mut x = r.x;
        for (v, c) in parts.iter().filter(|p| p.0 > 0) {
            let w = ((r.w * *v as f32 / total) * t - 2.0).max(2.0);
            self.p.bar(rect(x, r.y, w, r.h), r.h / 2.0, *c);
            x += w + 2.0;
        }
    }

    /// Dust drifts into the ring until it closes; then a tick is written and stars fly off.
    pub fn dust_ring(&mut self, id0: Id, cx: f32, cy: f32, progress: f32, done: bool) {
        const DUST: usize = 96;
        let c = self.c();
        let r = 78.0;
        let fill = self.tween_from(id0 ^ 1, 0.0, if done { 1.0 } else { progress }, 700.0, 0.0, out);
        let burst = self.tween_from(id0 ^ 2, 0.0, if done { 1.0 } else { 0.0 }, 1250.0, 0.0, out);
        let tick = self.tween_from(id0 ^ 3, 0.0, if done { 1.0 } else { 0.0 }, 620.0, 180.0, in_out);
        self.p.ring(cx, cy, r, 7.0, c.track);
        self.p.arc(cx, cy, r, -PI / 2.0, TAU * fill.min(1.0), 7.0, c.accent_line);
        if burst < 1.0 && !self.calm {
            let time = self.clock(id0 ^ 4);
            self.animating = true;
            let rnd = |i: usize, k: u32| {
                let mut h = (i as u32 * 8 + k).wrapping_mul(0x9E37_79B1);
                h = (h ^ h >> 15).wrapping_mul(0x85EB_CA77);
                h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE3D);
                ((h ^ h >> 16) >> 12) as f32 / 1_048_576.0
            };
            for i in 0..DUST {
                let t = (rnd(i, 1) + time * (0.32 + rnd(i, 2) * 0.42)).fract();
                let pull = t * t;
                let away = r * (1.75 - 1.6 * pull);
                let a = rnd(i, 3) * TAU + pull * 1.9;
                let shade = (t * PI).sin() * (1.0 - burst);
                let bright = i % 3 == 0;
                let s = (0.8 + rnd(i, 4) * 1.9) * (1.0 - 0.55 * pull);
                self.p.dot(cx + a.cos() * away, cy + a.sin() * away, s, fade(if bright { c.accent_line } else { c.ink }, shade * if bright { 0.9 } else { 0.5 }));
            }
        }
        if tick > 0.0 {
            let u = r / 12.0;
            let mut b = Builder::new();
            b.to(cx - 4.6 * u, cy + 0.4 * u).line(cx - 1.4 * u, cy + 3.6 * u).line(cx + 4.8 * u, cy - 3.2 * u);
            if let Some(s) = self.p.shape(&b.part(0.0, tick)) {
                self.p.stroke(&s, 5.0, c.ink);
            }
        }
        if burst > 0.001 && burst < 0.999 {
            for i in 0..12 {
                let a = i as f32 * TAU / 12.0 + 0.3;
                let away = r * (1.05 + (0.35 + 0.24 * (i % 3) as f32) * burst);
                let k = (3.0 + 2.6 * (i % 3) as f32) * (burst * PI).sin();
                self.star(cx + a.cos() * away, cy + a.sin() * away, k, burst * 1.2, if i % 2 == 0 { c.accent } else { c.second });
            }
        }
    }

}
