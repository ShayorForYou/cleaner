//! Colours by role, type sizes and easing curves. Sizes and motion are the ones Stack uses on Android; the colours
//! are Cleanify's own: jade and blush.

use crate::gfx::{Color, Type, fade, mix};

pub struct Palette {
    pub ink: Color,
    /// Text and icons on top of `ink`.
    pub on_ink: Color,
    pub muted: Color,
    pub faint: Color,
    pub hair: Color,
    /// Chips, switches and glints: soft jade.
    pub accent: Color,
    pub accent_line: Color,
    /// The other colour in charts: rose.
    pub second: Color,
    pub mist: Color,
    pub tile: Color,
    pub chip: Color,
    pub bar: Color,
    pub track: Color,
    pub shade: Color,
    pub red: Color,
    pub tile_shadow: f32,
    pub glass: [f32; 3],
    pub rim: [f32; 3],
    pub base: [Color; 3],
    pub glow_a: Color,
    pub glow_b: Color,
    pub glow_white: Color,
    pub spot: f32,
}

const fn white(a: f32) -> Color {
    ((a * 255.0 + 0.5) as u32) << 24 | 0xFF_FFFF
}

pub static DAY: Palette = Palette {
    ink: 0xFF0B1412,
    on_ink: 0xFFFFFFFF,
    muted: 0xFF52605B,
    faint: 0xFF6C7A75,
    hair: 0x140B1412,
    accent: 0xFF8FD6B9,
    accent_line: 0xFF23906F,
    second: 0xFFD67F92,
    mist: 0xFFB7CAC3,
    tile: 0xFFFFFFFF,
    chip: white(0.45),
    bar: white(0.9),
    track: white(0.55),
    shade: 0xFF2F4A43,
    red: 0xFFB3412F,
    tile_shadow: 0.13,
    glass: [0.50, 0.34, 0.22],
    rim: [0.95, 0.35, 0.70],
    base: [0xFFD9E7E2, 0xFFEAEDEB, 0xFFEEE2E1],
    glow_a: 0xFF9FD8C4,
    glow_b: 0xD9E59CA6,
    glow_white: 0xE6FFFFFF,
    spot: 0.55,
};

/// The same room after dark: the lights stay where they are and are turned down.
pub static NIGHT: Palette = Palette {
    ink: 0xFFF0F5F3,
    on_ink: 0xFF0E1916,
    muted: 0xFFA5B3AE,
    faint: 0xFF879690,
    hair: 0x1FFFFFFF,
    accent: 0xFF84CFB0,
    accent_line: 0xFF3BA586,
    second: 0xFFD08396,
    mist: 0xFF586B65,
    tile: 0xFF22352F,
    chip: white(0.09),
    bar: white(0.26),
    track: white(0.12),
    shade: 0xFF000000,
    red: 0xFFF0907E,
    tile_shadow: 0.30,
    glass: [0.115, 0.075, 0.05],
    rim: [0.26, 0.07, 0.15],
    base: [0xFF0A1613, 0xFF101816, 0xFF1A1315],
    glow_a: 0xCC1B5C4C,
    glow_b: 0x8C7C3449,
    glow_white: 0x1F9FD0C0,
    spot: 0.10,
};

/// Text and icons on the accent, which stays light in both themes.
pub const ON_ACCENT: Color = 0xFF0B1412;

/// The tile of the mark, from top to bottom: the same in both themes, like the icon of the program.
pub const EMERALD: [(f32, Color); 2] = [(0.0, 0xFF2AA07D), (1.0, 0xFF0C5846)];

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
    pub fn light(c: Color) -> [(f32, Color); 3] {
        [(0.0, c), (0.45, fade(c, 0.5)), (1.0, fade(c, 0.0))]
    }
}

const fn t(size: f32, weight: u16, tracking: f32) -> Type {
    Type { size, weight, tracking }
}
pub const HERO: Type = t(60.0, 400, -0.035);
pub const DISPLAY: Type = t(38.0, 400, -0.03);
pub const LARGE: Type = t(19.0, 400, -0.01);
pub const TITLE: Type = t(15.5, 400, 0.0);
pub const BODY: Type = t(14.0, 400, 0.0);
pub const META: Type = t(12.0, 400, 0.005);
pub const TINY: Type = t(11.0, 500, 0.01);

/// Corner radii.
pub mod radius {
    pub const PANEL: f32 = 30.0;
    pub const CARD: f32 = 22.0;
    pub const ROW: f32 = 20.0;
    pub const TILE: f32 = 14.0;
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
pub const LIGHTS: Spring = (1.0, 22.0);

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
