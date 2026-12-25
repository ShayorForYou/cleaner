//! The drawing layer: colours, rectangles, paths and a Direct2D [`Painter`].
//!
//! Coordinates are DIPs; colours are `0xAARRGGBB` with straight alpha.

mod d2d;
mod list;
mod stage;
pub use d2d::*;
pub use list::Fast;
pub use stage::{Light, Motion, Orb, Scene};

pub type Color = u32;

pub fn fade(c: Color, a: f32) -> Color {
    let v = ((c >> 24) as f32 * a.clamp(0.0, 1.0) + 0.5) as u32;
    (v << 24) | (c & 0xFF_FFFF)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let f = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        ((x + (y - x) * t + 0.5) as u32) << s
    };
    f(24) | f(16) | f(8) | f(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn has(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn inset(self, d: f32) -> Rect {
        rect(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn off(self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn clip(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    pub fn lerp(self, o: Rect, t: f32) -> Rect {
        let f = |a: f32, b: f32| a + (b - a) * t;
        rect(f(self.x, o.x), f(self.y, o.y), f(self.w, o.w), f(self.h, o.h))
    }
    /// A `w` by `h` box in the middle of this one.
    pub fn center(self, w: f32, h: f32) -> Rect {
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
}

/// A point.
#[derive(Clone, Copy, Debug)]
pub struct V2 {
    pub x: f32,
    pub y: f32,
}
fn v2(x: f32, y: f32) -> V2 {
    V2 { x, y }
}

/// Text style: size, weight (400 or 500) and tracking in em.
#[derive(Clone, Copy, PartialEq)]
pub struct Type {
    pub size: f32,
    pub weight: u16,
    pub tracking: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub type Stops = [(f32, Color)];

static REGULAR: &[u8] = include_bytes!("../../assets/outfit-400.ttf");
static MEDIUM: &[u8] = include_bytes!("../../assets/outfit-500.ttf");

/// A rounded box of `w` by `h` pixels, blurred by three box passes, with room for the blur on every side.
fn blurred(w: u32, h: u32, r: f32, blur: u32, color: u32) -> (u32, u32, Vec<u32>) {
    let (tw, th) = ((w + 2 * blur) as usize, (h + 2 * blur) as usize);
    let mut a = vec![0f32; tw * th];
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    for y in 0..th {
        for x in 0..tw {
            let qx = (x as f32 + 0.5 - tw as f32 / 2.0).abs() - hw + r;
            let qy = (y as f32 + 0.5 - th as f32 / 2.0).abs() - hh + r;
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            a[y * tw + x] = (0.5 - d).clamp(0.0, 1.0);
        }
    }
    let k = (blur as usize / 3).max(1);
    let mut line = Vec::new();
    let mut pass = |a: &mut [f32], n: usize, count: usize, step: usize, stride: usize| {
        for l in 0..count {
            line.clear();
            line.extend((0..n).map(|i| a[l * stride + i * step]));
            let mut sum: f32 = line[..k.min(n)].iter().sum();
            for i in 0..n {
                if i + k < n {
                    sum += line[i + k];
                }
                if i > k {
                    sum -= line[i - k - 1];
                }
                a[l * stride + i * step] = sum / (2 * k + 1) as f32;
            }
        }
    };
    for _ in 0..3 {
        pass(&mut a, tw, th, 1, tw);
        pass(&mut a, th, tw, tw, 1);
    }
    let c = |s: u32| ((color >> s) & 255) as f32;
    let px = a
        .iter()
        .map(|&v| {
            let v = v.clamp(0.0, 1.0);
            (((v * 255.0 + 0.5) as u32) << 24) | (((c(16) * v) as u32) << 16) | (((c(8) * v) as u32) << 8) | (c(0) * v) as u32
        })
        .collect();
    (tw as u32, th as u32, px)
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Move(V2),
    Line(V2),
    Cubic(V2, V2, V2),
    Close,
}

/// Collects the points of a path.
#[derive(Default, Clone)]
pub struct Builder(pub Vec<Op>);

impl std::hash::Hash for Op {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        let mut p = |kind: u8, points: &[V2]| {
            kind.hash(h);
            points.iter().for_each(|v| (v.x.to_bits(), v.y.to_bits()).hash(h));
        };
        match *self {
            Op::Move(a) => p(0, &[a]),
            Op::Line(a) => p(1, &[a]),
            Op::Cubic(a, b, c) => p(2, &[a, b, c]),
            Op::Close => p(3, &[]),
        }
    }
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn to(&mut self, x: f32, y: f32) -> &mut Self {
        self.0.push(Op::Move(v2(x, y)));
        self
    }
    pub fn line(&mut self, x: f32, y: f32) -> &mut Self {
        self.0.push(Op::Line(v2(x, y)));
        self
    }
    #[allow(clippy::too_many_arguments)]
    pub fn cubic(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) -> &mut Self {
        self.0.push(Op::Cubic(v2(a, b), v2(c, d), v2(x, y)));
        self
    }
    pub fn close(&mut self) -> &mut Self {
        self.0.push(Op::Close);
        self
    }

    pub fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, sweep: f32) {
        self.to(x + r * from.cos(), y + r * from.sin());
        self.arc_on(x, y, r, r, from, sweep);
    }
    fn arc_on(&mut self, x: f32, y: f32, rx: f32, ry: f32, from: f32, sweep: f32) {
        let n = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0);
        let d = sweep / n;
        let k = 4.0 / 3.0 * (d / 4.0).tan();
        for i in 0..n as i32 {
            let (a, b) = (from + d * i as f32, from + d * (i + 1) as f32);
            let ((sa, ca), (sb, cb)) = (a.sin_cos(), b.sin_cos());
            self.cubic(x + rx * (ca - k * sa), y + ry * (sa + k * ca), x + rx * (cb + k * sb), y + ry * (sb - k * cb), x + rx * cb, y + ry * sb);
        }
    }

    /// Rounded rectangle whose curvature eases in, like the panels of modern hardware.
    pub fn squircle(b: Rect, radius: f32) -> Builder {
        let mut p = Builder::new();
        let half = b.w.min(b.h) / 2.0;
        let r = radius.min(half);
        let (x, y, w, h) = (b.x, b.y, b.w, b.h);
        if r <= 0.0 {
            p.to(x, y).line(x + w, y).line(x + w, y + h).line(x, y + h).close();
            return p;
        }
        let e = (r * 1.5).min(half).max(r); // where the straight edge ends
        // Chosen so the curve passes through the same diagonal point as a circular corner.
        let c = e * ((8.0 * 0.29289 * r / e - 1.0) / 3.0);
        p.to(x + e, y).line(x + w - e, y).cubic(x + w - c, y, x + w, y + c, x + w, y + e);
        p.line(x + w, y + h - e).cubic(x + w, y + h - c, x + w - c, y + h, x + w - e, y + h);
        p.line(x + e, y + h).cubic(x + c, y + h, x, y + h - c, x, y + h - e);
        p.line(x, y + e).cubic(x, y + c, x + c, y, x + e, y).close();
        p
    }

    /// The first `t` of a path's length, as points along it.
    pub fn part(&self, from: f32, to: f32) -> Builder {
        let pts = self.flat();
        let total: f32 = pts.windows(2).map(|w| dist(w[0], w[1])).sum();
        let mut out = Builder::new();
        let mut ranges = vec![(from.max(0.0) * total, to.min(1.0) * total)];
        if to > 1.0 {
            ranges.push((0.0, (to - 1.0) * total));
        }
        let mut first = true;
        for (a, b) in ranges {
            let mut at = 0.0;
            for w in pts.windows(2) {
                let d = dist(w[0], w[1]);
                let (s, e) = ((a - at).max(0.0), (b - at).min(d));
                if e > s && d > 0.0 {
                    let p = |t: f32| v2(w[0].x + (w[1].x - w[0].x) * t / d, w[0].y + (w[1].y - w[0].y) * t / d);
                    if first {
                        out.0.push(Op::Move(p(s)));
                        first = false;
                    }
                    out.0.push(Op::Line(p(e)));
                }
                at += d;
            }
        }
        out
    }
    fn flat(&self) -> Vec<V2> {
        let mut out: Vec<V2> = Vec::new();
        for op in &self.0 {
            match *op {
                Op::Move(p) | Op::Line(p) => out.push(p),
                Op::Cubic(a, b, c) => {
                    let s = *out.last().unwrap_or(&a);
                    for i in 1..=12 {
                        let t = i as f32 / 12.0;
                        let u = 1.0 - t;
                        let f = |s: f32, a: f32, b: f32, c: f32| u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * c;
                        out.push(v2(f(s.x, a.x, b.x, c.x), f(s.y, a.y, b.y, c.y)));
                    }
                }
                Op::Close => {
                    if let Some(&p) = out.first() {
                        out.push(p)
                    }
                }
            }
        }
        out
    }

    /// The part of SVG path syntax the icons use: M L H V C S A Z, absolute and relative.
    pub fn svg(d: &str) -> Builder {
        let s = d.as_bytes();
        let mut p = Builder::new();
        let (mut i, mut cmd) = (0, b'M');
        let (mut x, mut y, mut sx, mut sy) = (0f32, 0f32, 0f32, 0f32);
        let skip = |i: &mut usize| {
            while *i < s.len() && (s[*i] == b' ' || s[*i] == b',') {
                *i += 1;
            }
        };
        let num = |i: &mut usize| -> f32 {
            skip(i);
            let st = *i;
            if *i < s.len() && (s[*i] == b'-' || s[*i] == b'+') {
                *i += 1;
            }
            let mut point = false;
            while *i < s.len() && (s[*i].is_ascii_digit() || (s[*i] == b'.' && !point)) {
                point |= s[*i] == b'.';
                *i += 1;
            }
            d[st..*i].parse().unwrap_or(0.0)
        };
        loop {
            skip(&mut i);
            if i >= s.len() {
                break;
            }
            if s[i].is_ascii_alphabetic() {
                cmd = s[i];
                i += 1;
                if cmd == b'Z' || cmd == b'z' {
                    p.close();
                    (x, y) = (sx, sy);
                    continue;
                }
            }
            let start = i;
            let rel = cmd.is_ascii_lowercase();
            let (bx, by) = if rel { (x, y) } else { (0.0, 0.0) };
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    (x, y) = (bx + num(&mut i), by + num(&mut i));
                    (sx, sy) = (x, y);
                    p.to(x, y);
                    cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => {
                    (x, y) = (bx + num(&mut i), by + num(&mut i));
                    p.line(x, y);
                }
                b'H' => {
                    x = bx + num(&mut i);
                    p.line(x, y);
                }
                b'V' => {
                    y = by + num(&mut i);
                    p.line(x, y);
                }
                b'C' => {
                    let v: [f32; 6] = std::array::from_fn(|k| num(&mut i) + if k % 2 == 0 { bx } else { by });
                    p.cubic(v[0], v[1], v[2], v[3], v[4], v[5]);
                    (x, y) = (v[4], v[5]);
                }
                b'S' => {
                    let v: [f32; 4] = std::array::from_fn(|k| num(&mut i) + if k % 2 == 0 { bx } else { by });
                    // The first handle mirrors the last one of the curve before.
                    let (a, b) = match p.0.last() {
                        Some(Op::Cubic(_, h, _)) => (2.0 * x - h.x, 2.0 * y - h.y),
                        _ => (x, y),
                    };
                    p.cubic(a, b, v[0], v[1], v[2], v[3]);
                    (x, y) = (v[2], v[3]);
                }
                b'A' => {
                    let v: [f32; 7] = std::array::from_fn(|_| num(&mut i));
                    let (tx, ty) = (bx + v[5], by + v[6]);
                    p.svg_arc(x, y, v[0], v[1], v[3] != 0.0, v[4] != 0.0, tx, ty);
                    (x, y) = (tx, ty);
                }
                _ => break,
            }
            if i == start {
                break; // not a number: give up instead of looping
            }
        }
        p
    }

    /// Endpoint to centre conversion from the SVG specification, without axis rotation.
    #[allow(clippy::too_many_arguments)]
    fn svg_arc(&mut self, x0: f32, y0: f32, rx: f32, ry: f32, large: bool, sweep: bool, x1: f32, y1: f32) {
        let (dx, dy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
        let l = (dx / rx).powi(2) + (dy / ry).powi(2);
        let g = if l > 1.0 { l.sqrt() } else { 1.0 };
        let (rx, ry) = (rx * g, ry * g);
        let den = (rx * dy).powi(2) + (ry * dx).powi(2);
        if den == 0.0 {
            return;
        }
        let mut k = (((rx * ry).powi(2) - den) / den).max(0.0).sqrt();
        if large == sweep {
            k = -k;
        }
        let (cx, cy) = (k * rx * dy / ry, -k * ry * dx / rx);
        let a0 = ((dy - cy) / ry).atan2((dx - cx) / rx);
        let a1 = ((-dy - cy) / ry).atan2((-dx - cx) / rx);
        let mut d = a1 - a0;
        if sweep && d < 0.0 {
            d += std::f32::consts::TAU;
        } else if !sweep && d > 0.0 {
            d -= std::f32::consts::TAU;
        }
        self.arc_on(cx + (x0 + x1) / 2.0, cy + (y0 + y1) / 2.0, rx, ry, a0, d);
    }
}

fn dist(a: V2, b: V2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}
