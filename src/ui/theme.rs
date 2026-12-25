//! Colours by role, type sizes and easing curves. Sizes and motion are the ones Stack uses on Android; the colours
//! are Cleaner's own: honey, with violet across from it.

use crate::gfx::{Color, Type, fade, mix};

pub struct Palette {
    pub ink: Color,
    /// Text and icons on top of `ink`.
    pub on_ink: Color,
    pub muted: Color,
    pub faint: Color,
    pub hair: Color,
    /// Chips, switches and glints: honey.
    pub accent: Color,
    pub accent_line: Color,
    /// The other colour in charts: violet, across from yellow.
    pub second: Color,
    pub mist: Color,
    pub tile: Color,
    pub chip: Color,
    pub bar: Color,
    pub track: Color,
    pub shade: Color,
    pub red: Color,
    pub tile_shadow: f32,
    /// Shadow below a card.
    pub card_shadow: f32,
    pub glass: [f32; 3],
    pub rim: [f32; 3],
    pub base: [Color; 3],
    pub glow_a: Color,
    pub glow_b: Color,
    pub glow_c: Color,
    pub glow_white: Color,
    pub dust: Color,
    pub spot: f32,
    /// Back wave, front wave from top to bottom, and the glass above them.
    pub liquid: [Color; 4],
    /// Icon tiles and the icons on them, by [`Hue`].
    pub hues: [(Color, Color); 5],
}

/// What an icon stands for, as a colour.
#[derive(Clone, Copy)]
pub enum Hue {
    Honey,
    Sky,
    Violet,
    Coral,
    Leaf,
}

const fn white(a: f32) -> Color {
    ((a * 255.0 + 0.5) as u32) << 24 | 0xFF_FFFF
}

pub static DAY: Palette = Palette {
    ink: 0xFF2B1C06,
    on_ink: 0xFFFFFBF0,
    muted: 0xFF755F3B,
    faint: 0xFF8D7852,
    hair: 0x1A6B4200,
    accent: 0xFFFFC533,
    accent_line: 0xFFE08900,
    second: 0xFF8259D6,
    mist: 0xFFDCCBA5,
    tile: 0xFFFFFFFF,
    chip: white(0.75),
    bar: 0x40D98A00,
    track: 0x2E9A6200,
    shade: 0xFF7A4B00,
    red: 0xFFC23B22,
    tile_shadow: 0.16,
    card_shadow: 0.13,
    glass: [0.92, 0.82, 0.74],
    rim: [1.0, 0.75, 0.95],
    base: [0xFFFFF8E2, 0xFFFFF0C8, 0xFFFFE6B2],
    glow_a: 0xE6FFCB40,
    glow_b: 0xB8FFAE6B,
    glow_c: 0xA6FFE666,
    glow_white: 0xF2FFFDF2,
    dust: 0xB3FFFFFF,
    spot: 0.42,
    liquid: [0xFFFFB02E, 0xFFFF9A14, 0xFFE56A00, 0xB3FFFBEC],
    hues: [(0xFFFFE08A, 0xFF7A4700), (0xFFD3E6FF, 0xFF1F5196), (0xFFE6DCFF, 0xFF5B3AAB), (0xFFFFD8CB, 0xFFA83C1C), (0xFFD2F0D6, 0xFF1F6A3C)],
};

/// The same room by candlelight.
pub static NIGHT: Palette = Palette {
    ink: 0xFFFFF6E2,
    on_ink: 0xFF241703,
    muted: 0xFFC7B48F,
    faint: 0xFFA08E6C,
    hair: 0x24FFE3A6,
    accent: 0xFFFFC94A,
    accent_line: 0xFFFFB52E,
    second: 0xFFB294FF,
    mist: 0xFF6E5B37,
    tile: 0xFF54452A,
    chip: 0x1FFFE3A6,
    bar: 0x3DFFC94A,
    track: 0x26FFE3A6,
    shade: 0xFF000000,
    red: 0xFFFF9B85,
    tile_shadow: 0.34,
    card_shadow: 0.30,
    glass: [0.13, 0.09, 0.07],
    rim: [0.30, 0.08, 0.16],
    base: [0xFF12100D, 0xFF15120E, 0xFF1A1611],
    glow_a: 0x80A06C12,
    glow_b: 0x66803C18,
    glow_c: 0x40665420,
    glow_white: 0x1FFFD98A,
    dust: 0x66FFD372,
    spot: 0.12,
    liquid: [0xFFE08A12, 0xFFFFC23D, 0xFFF08A10, 0x40201300],
    hues: [(0xFF523B0F, 0xFFFFD36B), (0xFF223A5C, 0xFFA6CEFF), (0xFF3C2E66, 0xFFCDB9FF), (0xFF59291B, 0xFFFFB59A), (0xFF20472F, 0xFF9BE6B4)],
};

/// Text and icons on the accent, which stays light in both themes.
pub const ON_ACCENT: Color = 0xFF2B1C06;

/// The tile of the mark, from top to bottom: the same in both themes, like the icon of the program.
pub const HONEY: [(f32, Color); 2] = [(0.0, 0xFFFFCB3D), (1.0, 0xFFF08A00)];

/// The large card of the first screen. It is lit in both themes, so what is on it is drawn by day.
pub const HERO_CARD: [(f32, Color); 3] = [(0.0, 0xFFFFDF75), (0.5, 0xFFFFC93A), (1.0, 0xFFFFAC38)];

impl Palette {
    pub fn fill(&self, sheen: f32) -> [(f32, Color); 3] {
        let g = self.glass.map(|a| white((a * sheen).min(1.0)));
        [(0.0, g[0]), (0.5, g[1]), (1.0, g[2])]
    }
    pub fn edge(&self) -> [(f32, Color); 3] {
        let g = self.rim.map(white);
        [(0.0, g[0]), (0.5, g[1]), (1.0, g[2])]
    }
    /// Something solid behind the glass, for sheets that lie over other content.
    pub fn sheet(&self) -> Color {
        mix(self.base[1], self.base[0], 0.35)
    }
    pub fn liquid_ink(&self, level: f32) -> Color {
        if level > 0.45 { ON_ACCENT } else { self.ink }
    }
    pub fn light(c: Color) -> [(f32, Color); 3] {
        [(0.0, c), (0.45, fade(c, 0.5)), (1.0, fade(c, 0.0))]
    }
}

const fn t(size: f32, weight: u16, tracking: f32) -> Type {
    Type { size, weight, tracking }
}
pub const HERO: Type = t(46.0, 500, -0.035);
pub const DISPLAY: Type = t(26.0, 500, -0.025);
pub const LARGE: Type = t(16.0, 400, -0.005);
pub const TITLE: Type = t(13.5, 500, 0.0);
pub const BODY: Type = t(13.0, 400, 0.0);
pub const META: Type = t(11.5, 400, 0.005);
pub const TINY: Type = t(10.5, 500, 0.01);

/// Corner radii.
pub mod radius {
    pub const PANEL: f32 = 18.0;
    pub const CARD: f32 = 15.0;
    pub const ROW: f32 = 13.0;
    pub const TILE: f32 = 10.0;
    pub const PILL: f32 = 100.0;
    pub const CHIP: f32 = 7.0;
}

fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let f = |a: f32, b: f32, t: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..18 {
        let m = (lo + hi) / 2.0;
        if f(x1, x2, m) < x { lo = m } else { hi = m }
    }
    f(y1, y2, (lo + hi) / 2.0)
}

/// Fast start, long soft landing. Used for everything that enters.
pub fn out(x: f32) -> f32 {
    bezier(0.16, 1.0, 0.3, 1.0, x)
}
/// Comes in fast, goes a little too far and settles.
pub fn bounce(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.4 * t * t * t + 1.4 * t * t
}
pub fn in_out(x: f32) -> f32 {
    bezier(0.65, 0.0, 0.35, 1.0, x)
}
pub fn linear(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Damping ratio and stiffness.
pub type Spring = (f32, f32);
pub const SOFT: Spring = (0.86, 260.0);
pub const LIVELY: Spring = (0.62, 420.0);

/// Where the three lights stand, as fractions of the window. Every screen has its own arrangement.
#[derive(Clone, Copy, PartialEq)]
pub struct Mood(pub [f32; 6]);
pub const HOME: Mood = Mood([0.05, 0.34, 1.05, 0.60, 0.55, 0.78]);
pub const BROWSE: Mood = Mood([0.95, 0.08, -0.05, 0.72, 0.6, 0.45]);
pub const ACTIVITY: Mood = Mood([0.55, 0.02, 1.08, 0.56, 0.3, 0.3]);
pub const DETAIL: Mood = Mood([0.02, 0.14, 1.02, 0.30, 0.5, 0.7]);
pub const CLEANING: Mood = Mood([0.18, 0.18, 0.80, 0.84, 0.45, 0.40]);
/// Behind the mark while the program opens.
pub const OPENING: Mood = Mood([0.30, 0.30, 0.72, 0.72, 0.50, 0.46]);
