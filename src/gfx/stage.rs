//! The living part of the window: drifting lights, dust in the air and the liquid in the orb. The compositor of Windows
//! moves them on the graphics card by formulas it was given once, so they cost the program no time and no memory while
//! it sleeps. The interface lies above them as one more picture with transparent places. Cards that come in and pages
//! that leave are pictures of their own between the two: painted once, and moved by the compositor as well.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use super::list::{Area, common};
use super::*;

/// A soft round light: its middle and reach as fractions of the window.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Light {
    pub x: f32,
    pub y: f32,
    pub reach: f32,
    pub color: Color,
}
/// A glass ball that is partly full.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Orb {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub level: f32,
    pub back: Color,
    pub front: [Color; 2],
    pub empty: Color,
}
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Scene {
    pub base: [Color; 3],
    pub lights: [Light; 4],
    pub dust: Color,
    /// How far things drift; 0 stands still.
    pub drift: f32,
    pub orb: Option<Orb>,
}

/// How a picture moves, worked out ahead for the compositor: `at` turns the time from 0 to 1 into an offset in pixels,
/// a scale and an opacity.
#[derive(Clone, Copy)]
pub struct Motion {
    pub start: f64,
    pub secs: f32,
    pub how: [f32; 6],
    pub at: fn(&[f32; 6], f32) -> [f32; 4],
}
impl PartialEq for Motion {
    fn eq(&self, o: &Motion) -> bool {
        (self.start, self.secs, self.how) == (o.start, o.secs, o.how)
    }
}
/// A picture that is to be moved.
pub struct Card {
    pub id: u64,
    /// Changes with what is on it.
    pub key: u64,
    pub area: Area,
    pub clip: Option<[f32; 4]>,
    pub motion: Motion,
    /// The orb is on it and moves with it.
    pub orb: bool,
}
/// Paints a card, given the number of it, where to and how far to move everything.
pub type Paint<'a> = &'a mut dyn FnMut(usize, &ID2D1DeviceContext, (i32, i32));

type Later = Box<dyn FnOnce() -> Result<()>>;

/// A card on its way.
struct Carried {
    /// Holds still and cuts off; the picture inside moves.
    hold: IDCompositionVisual2,
    v: IDCompositionVisual2,
    pic: IDCompositionSurface,
    id: u64,
    key: u64,
    area: Area,
    clip: Option<[f32; 4]>,
    motion: Motion,
}

pub const DUST: usize = 12;
/// Place, size and pace of a grain of dust, always the same for the same number.
pub fn grain_of(i: usize) -> [f32; 5] {
    let f = |k: f32| (i as f32 * k + 0.37).fract();
    [f(0.618), f(0.414), 0.5 + 0.9 * f(0.732), 0.03 + 0.03 * f(0.317), 0.05 + 0.07 * f(0.871)]
}

/// Drifts from where it is to `mid` and then swings around it for good.
#[derive(Clone, Copy, Default)]
struct Axis {
    from: f32,
    mid: f32,
    wide: f32,
    pace: f32,
    since: f64,
}
const GLIDE: f64 = 1.6;

impl Axis {
    fn at(&self, now: f64) -> f32 {
        let t = now - self.since;
        if t < GLIDE {
            let k = (t / GLIDE).max(0.0) as f32;
            return self.from + (self.mid - self.from) * k * k * (3.0 - 2.0 * k);
        }
        self.mid + self.wide * (std::f32::consts::TAU * self.pace * (t - GLIDE) as f32).sin()
    }
    /// Goes on from the same place and the same point of its swing.
    fn animation(&self, dev: &IDCompositionDesktopDevice, now: f64) -> Result<IDCompositionAnimation> {
        unsafe {
            let a = dev.CreateAnimation()?;
            let (t, g) = ((now - self.since).max(0.0), GLIDE as f32);
            let left = (GLIDE - t).max(0.0);
            if left > 0.0 {
                // The rest of the way there, written as if it began now.
                let (d, s) = (self.mid - self.from, t as f32);
                let (q, c) = (3.0 * d / (g * g), -2.0 * d / (g * g * g));
                a.AddCubic(0.0, self.from + q * s * s + c * s * s * s, 2.0 * q * s + 3.0 * c * s * s, q + 3.0 * c * s, c)?;
            }
            if self.wide == 0.0 {
                a.End(left.max(0.001), self.mid)?;
            } else {
                let turns = (self.pace as f64 * (t - GLIDE).max(0.0)).fract();
                a.AddSinusoidal(left, self.mid, self.wide, self.pace, (turns * 360.0) as f32)?;
            }
            Ok(a)
        }
    }
    fn turn_to(&mut self, mid: f32, wide: f32, pace: f32, now: f64, first: bool) -> bool {
        if !first && (self.mid, self.wide, self.pace) == (mid, wide, pace) {
            return false;
        }
        *self = Axis { from: if first { mid } else { self.at(now) }, mid, wide, pace, since: now };
        true
    }
}

struct Floater {
    v: IDCompositionVisual2,
    x: Axis,
    y: Axis,
}

struct Bowl {
    v: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    empty: IDCompositionVisual2,
    waves: [IDCompositionVisual2; 2],
    level: Axis,
    shown: bool,
    /// The card it is on.
    ride: Option<Motion>,
}

pub struct Stage {
    dev: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    _root: IDCompositionVisual2,
    /// The interface, and its picture.
    top: IDCompositionVisual2,
    ui: Option<IDCompositionSurface>,
    between: IDCompositionVisual2,
    cards: Vec<Carried>,
    later: std::cell::RefCell<Vec<Later>>,
    base: IDCompositionVisual2,
    lights: Vec<Floater>,
    dust: Vec<Floater>,
    bowl: Bowl,
    scene: Scene,
    size: (f32, f32, f32),
    first: bool,
    /// Since when everything stands still.
    paused: Option<f64>,
    /// When the waves began to run.
    rolling: f64,
}

fn scaled(sx: f32, sy: f32) -> Matrix3x2 {
    Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: 0.0, M32: 0.0 }
}

const GLOW: u32 = 128;
/// Pixels around a card.
const ROOM: i32 = 10;

impl Stage {
    pub fn new(hwnd: HWND, d2d: &ID2D1Device) -> Result<Stage> {
        unsafe {
            let dev: IDCompositionDesktopDevice = DCompositionCreateDevice3(d2d)?;
            let target = dev.CreateTargetForHwnd(hwnd, true)?;
            let root = dev.CreateVisual()?;
            root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            let child = |to: &IDCompositionVisual2| -> Result<IDCompositionVisual2> {
                let v = dev.CreateVisual()?;
                // With nothing named as the neighbour, "below" means above everything that is there already.
                to.AddVisual(&v, false, None::<&IDCompositionVisual>)?;
                Ok(v)
            };
            let base = child(&root)?;
            let floater = || Ok(Floater { v: child(&root)?, x: Axis::default(), y: Axis::default() });
            let lights = (0..4).map(|_| floater()).collect::<Result<_>>()?;
            let dust = (0..DUST).map(|_| floater()).collect::<Result<_>>()?;
            let v = child(&root)?;
            let clip = dev.CreateRectangleClip()?;
            v.SetClip(&clip)?;
            let bowl = Bowl { empty: child(&v)?, waves: [child(&v)?, child(&v)?], v, clip, level: Axis::default(), shown: false, ride: None };
            let (between, top) = (child(&root)?, child(&root)?);
            target.SetRoot(&root)?;
            dev.Commit()?;
            Ok(Stage { dev, _target: target, _root: root, top, ui: None, between, cards: vec![], later: Default::default(), base, lights, dust, bowl, scene: Scene::default(), size: (0.0, 0.0, 0.0), first: true, paused: None, rolling: 0.0 })
        }
    }

    /// A new picture for the interface. All of it has to be painted next.
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        unsafe {
            let s = self.dev.CreateSurface(w.max(1), h.max(1), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            self.top.SetContent(&s)?;
            self.ui = Some(s);
        }
        Ok(())
    }
    /// Opens a part of the interface for painting. `draw` gets the distance by which everything has to be moved.
    pub fn repaint(&self, a: Area, draw: impl FnOnce(&ID2D1DeviceContext, (i32, i32))) -> Result<()> {
        match &self.ui {
            Some(s) => Self::on(s, a, draw),
            None => Ok(()),
        }
    }
    fn on(s: &IDCompositionSurface, a: Area, draw: impl FnOnce(&ID2D1DeviceContext, (i32, i32))) -> Result<()> {
        unsafe {
            let mut off = POINT::default();
            let r = RECT { left: a[0], top: a[1], right: a[2], bottom: a[3] };
            let dc: ID2D1DeviceContext = s.BeginDraw(Some(&r), &mut off)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            draw(&dc, (off.x - a[0], off.y - a[1]));
            s.EndDraw()
        }
    }
    /// Everything changed since the last time appears together in one picture on the screen.
    pub fn commit(&self) -> Result<()> {
        unsafe { self.dev.Commit()? };
        let later = self.later.take();
        if later.is_empty() {
            return Ok(());
        }
        later.into_iter().try_for_each(|f| f())?;
        unsafe { self.dev.Commit() }
    }
    /// Until its first picture the compositor takes an animated number for 0, unless it had a value before. So everything
    /// is put where it starts, and its motion follows with the next commit.
    fn later(&self, f: impl FnOnce() -> Result<()> + 'static) {
        self.later.borrow_mut().push(Box::new(f));
    }
    fn slide(&self, v: &IDCompositionVisual2, x: IDCompositionAnimation, y: IDCompositionAnimation) {
        let v = v.clone();
        self.later(move || unsafe { v.SetOffsetX(&x).and_then(|_| v.SetOffsetY(&y)) });
    }
    /// Moves a light or a grain of dust on its way from where it is now.
    fn sway(&self, f: &Floater, now: f64) -> Result<()> {
        unsafe {
            f.v.SetOffsetX2(f.x.at(now))?;
            f.v.SetOffsetY2(f.y.at(now))?;
        }
        self.slide(&f.v, f.x.animation(&self.dev, now)?, f.y.animation(&self.dev, now)?);
        Ok(())
    }
    pub fn wait(&self) {
        let _ = unsafe { self.dev.WaitForCommitCompletion() };
    }

    /// One number of a motion over the time that is left of it.
    fn play(&self, m: &Motion, now: f64, pick: impl Fn([f32; 4]) -> f32) -> Result<IDCompositionAnimation> {
        const STEPS: usize = 12;
        let v = |t: f32| pick((m.at)(&m.how, t));
        let (wait, from) = ((m.start - now).max(0.0), ((now - m.start) as f32 / m.secs).clamp(0.0, 1.0));
        let step = (1.0 - from) / STEPS as f32;
        unsafe {
            let a = self.dev.CreateAnimation()?;
            if wait > 0.0 || step <= 0.0 {
                a.AddCubic(0.0, v(from), 0.0, 0.0, 0.0)?;
            }
            if step <= 0.0 {
                a.End(0.001, v(1.0))?;
                return Ok(a);
            }
            for i in 0..STEPS {
                // A curve through both ends with the slopes that the motion has there.
                let (t0, t1, h) = (from + step * i as f32, from + step * (i + 1) as f32, step * m.secs);
                let e = step * 0.02;
                let (v0, v1) = (v(t0), v(t1));
                let (d0, d1) = ((v(t0 + e) - v0) / (e * m.secs), (v1 - v(t1 - e)) / (e * m.secs));
                a.AddCubic(wait + (h * i as f32) as f64, v0, d0, (3.0 * (v1 - v0) / h - 2.0 * d0 - d1) / h, (2.0 * (v0 - v1) / h + d0 + d1) / (h * h))?;
            }
            a.End(wait + ((1.0 - from) * m.secs) as f64, v(1.0))?;
            Ok(a)
        }
    }
    /// Lets a picture whose corner is at `x`, `y` follow a motion.
    fn ride(&self, v: &IDCompositionVisual2, x: f32, y: f32, m: &Motion, now: f64) -> Result<()> {
        unsafe {
            let k = (m.at)(&m.how, ((now - m.start) as f32 / m.secs).clamp(0.0, 1.0));
            v.SetOffsetX2(k[0] + k[2] * x)?;
            v.SetOffsetY2(k[1] + k[2] * y)?;
            self.slide(v, self.play(m, now, |k| k[0] + k[2] * x)?, self.play(m, now, |k| k[1] + k[2] * y)?);
            if [0.0, 0.5, 1.0].iter().any(|t| (m.at)(&m.how, *t)[2] != 1.0) {
                let s = self.dev.CreateScaleTransform()?;
                s.SetScaleX2(k[2])?;
                s.SetScaleY2(k[2])?;
                v.SetTransform(&s)?;
                let a = self.play(m, now, |k| k[2])?;
                self.later(move || s.SetScaleX(&a).and_then(|_| s.SetScaleY(&a)));
            }
            let e = self.dev.CreateEffectGroup()?;
            e.SetOpacity2(k[3])?;
            v.SetEffect(&e)?;
            let a = self.play(m, now, |k| k[3])?;
            self.later(move || e.SetOpacity(&a));
            Ok(())
        }
    }
    /// Shows these cards and no others. Those that are on their way already go on. Returns whether anything changed.
    pub fn carry(&mut self, cards: &[Card], now: f64, paint: Paint) -> Result<bool> {
        if cards.is_empty() && self.cards.is_empty() && self.bowl.ride.is_none() {
            return Ok(false);
        }
        let mut new = false;
        unsafe {
            for (i, c) in cards.iter().enumerate() {
                let was = self.cards.iter().find(|o| o.id == c.id && common(o.area, c.area) == c.area);
                // Room for a card that lifts under the pointer, so it can stay the same picture.
                let area = was.map_or([c.area[0] - ROOM, c.area[1] - ROOM, c.area[2] + ROOM, c.area[3] + ROOM], |o| o.area);
                let c = &Card { area, ..*c };
                let (w, h) = ((c.area[2] - c.area[0]) as u32, (c.area[3] - c.area[1]) as u32);
                let mut was = self.cards.iter().position(|o| o.id == c.id).map(|n| self.cards.swap_remove(n));
                if let Some(o) = was.take_if(|o| (o.area, o.clip) != (c.area, c.clip) || o.motion != c.motion) {
                    self.between.RemoveVisual(&o.hold)?;
                }
                let on = match was {
                    Some(mut o) => {
                        if o.key != c.key {
                            Self::on(&o.pic, [0, 0, w as i32, h as i32], |dc, off| paint(i, dc, (off.0 - c.area[0], off.1 - c.area[1])))?;
                            o.key = c.key;
                            new = true;
                        }
                        o
                    }
                    None => {
                        let (hold, v) = (self.dev.CreateVisual()?, self.dev.CreateVisual()?);
                        let pic = self.dev.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                        Self::on(&pic, [0, 0, w as i32, h as i32], |dc, off| paint(i, dc, (off.0 - c.area[0], off.1 - c.area[1])))?;
                        v.SetContent(&pic)?;
                        self.ride(&v, c.area[0] as f32, c.area[1] as f32, &c.motion, now)?;
                        if let Some(b) = c.clip {
                            hold.SetClip2(&D2D_RECT_F { left: b[0], top: b[1], right: b[2], bottom: b[3] })?;
                        }
                        hold.AddVisual(&v, false, None::<&IDCompositionVisual>)?;
                        self.between.AddVisual(&hold, false, None::<&IDCompositionVisual>)?;
                        new = true;
                        Carried { hold, v, pic, id: c.id, key: c.key, area: c.area, clip: c.clip, motion: c.motion }
                    }
                };
                self.cards.push(on);
            }
            // What is left in front was not asked for any more.
            for o in self.cards.drain(..self.cards.len() - cards.len()) {
                o.v.SetContent(None::<&windows::core::IUnknown>)?;
                self.between.RemoveVisual(&o.hold)?;
                new = true;
            }
        }
        let ride = cards.iter().find(|c| c.orb).map(|c| c.motion);
        if ride != self.bowl.ride {
            self.bowl.ride = ride;
            self.place_bowl(now)?;
            new = true;
        }
        Ok(new)
    }
    /// Puts the orb where it belongs, or on the card it comes in with.
    fn place_bowl(&self, now: f64) -> Result<()> {
        let Some(o) = self.scene.orb else { return Ok(()) };
        let (k, v) = (self.size.2, &self.bowl.v);
        let (x, y) = ((o.x - o.r) * k, (o.y - o.r) * k);
        unsafe {
            v.SetTransform(None::<&IDCompositionTransform>)?;
            match &self.bowl.ride {
                Some(m) => self.ride(v, x, y, m, now),
                None => {
                    v.SetEffect(None::<&IDCompositionEffect>)?;
                    v.SetOffsetX2(x)?;
                    v.SetOffsetY2(y)
                }
            }
        }
    }

    /// A small picture for the compositor, drawn in its own pixels.
    fn picture(&self, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<IDCompositionSurface> {
        unsafe {
            let s = self.dev.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut off = POINT::default();
            let dc: ID2D1DeviceContext = s.BeginDraw(None, &mut off)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&Matrix3x2::translation(off.x as f32, off.y as f32));
            dc.Clear(None);
            let drawn = draw(&dc);
            s.EndDraw()?;
            drawn.map(|_| s)
        }
    }
    fn stops(dc: &ID2D1DeviceContext, stops: &[(f32, Color)]) -> Result<ID2D1GradientStopCollection> {
        let gs: Vec<_> = stops.iter().map(|&(p, c)| D2D1_GRADIENT_STOP { position: p, color: d2d(c, 1.0) }).collect();
        unsafe { dc.cast::<ID2D1RenderTarget>()?.CreateGradientStopCollection(&gs, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
    }
    fn down(dc: &ID2D1DeviceContext, h: f32, stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
        let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: 0.0 }, endPoint: Vector2 { X: 0.0, Y: h } };
        unsafe { dc.CreateLinearGradientBrush(&p, None, &Self::stops(dc, stops)?) }
    }
    fn glow(&self, c: Color) -> Result<IDCompositionSurface> {
        self.picture(GLOW, GLOW, |dc| unsafe {
            let r = GLOW as f32 / 2.0;
            // Eased towards the rim, so that no edge shows when it is stretched over half a window.
            let s: Vec<_> = (0..=8).map(|i| (i as f32 / 8.0, fade(c, (1.0 - i as f32 / 8.0).powf(1.7)))).collect();
            let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: r, Y: r }, radiusX: r, radiusY: r, ..Default::default() };
            let b = dc.CreateRadialGradientBrush(&p, None, &Self::stops(dc, &s)?)?;
            dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: 2.0 * r, bottom: 2.0 * r }, &b);
            Ok(())
        })
    }

    /// Shows a scene. `size` is that of the window in pixels and the scale. What is as before stays as it is. Returns
    /// whether anything changed.
    pub fn show(&mut self, s: &Scene, size: (f32, f32, f32), now: f64) -> Result<bool> {
        if self.scene == *s && self.size == size {
            return Ok(false);
        }
        let (w, h, k) = size;
        let all = self.first || self.size != size;
        let old = std::mem::replace(&mut self.scene, *s);
        self.size = size;
        unsafe {
            if self.first || old.base != s.base {
                let pic = self.picture(8, 256, |dc| {
                    let b = Self::down(dc, 256.0, &[(0.0, s.base[0]), (0.5, s.base[1]), (1.0, s.base[2])])?;
                    dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: 8.0, bottom: 256.0 }, &b);
                    Ok(())
                })?;
                self.base.SetContent(&pic)?;
            }
            if all {
                // A little larger than the window: its border is soft.
                self.base.SetTransform2(&scaled((w + 8.0) / 8.0, (h + 8.0) / 256.0))?;
                self.base.SetOffsetX2(-4.0)?;
                self.base.SetOffsetY2(-4.0)?;
            }
            let long = w.max(h);
            for (i, l) in s.lights.iter().enumerate() {
                if self.first || old.lights[i].color != l.color {
                    let pic = self.glow(l.color)?;
                    self.lights[i].v.SetContent(&pic)?;
                }
                let r = l.reach * long;
                if all || old.lights[i].reach != l.reach {
                    self.lights[i].v.SetTransform2(&scaled(2.0 * r / GLOW as f32, 2.0 * r / GLOW as f32))?;
                }
                // Never the same period twice, so the whole never repeats.
                let (px, py) = ([0.071, 0.059, 0.083, 0.047][i], [0.053, 0.077, 0.043, 0.067][i]);
                let f = &mut self.lights[i];
                if f.x.turn_to(l.x * w - r, 0.13 * w * s.drift, px, now, all) | f.y.turn_to(l.y * h - r, 0.12 * h * s.drift, py, now, all) {
                    self.sway(&self.lights[i], now)?;
                }
            }
            if self.first || old.dust != s.dust {
                let pic = self.glow(s.dust)?;
                for f in &self.dust {
                    f.v.SetContent(&pic)?;
                }
            }
            for i in 0..DUST {
                let f = &mut self.dust[i];
                let [x, y, z, px, py] = grain_of(i);
                let r = 9.0 * z * k;
                if all {
                    f.v.SetTransform2(&scaled(2.0 * r / GLOW as f32, 2.0 * r / GLOW as f32))?;
                }
                if f.x.turn_to(x * w - r, 0.06 * w * s.drift, px, now, all) | f.y.turn_to(y * h - r, 0.22 * h * s.drift, py, now, all) {
                    self.sway(&self.dust[i], now)?;
                }
            }
            self.pour(&old, s, k, now, all)?;
        }
        self.first = false;
        Ok(true)
    }

    /// Hands all motion over once more. Windows leaves out what was begun while the window could not be seen.
    pub fn resume(&mut self, now: f64) -> Result<()> {
        if self.first {
            return Ok(());
        }
        // After a pause everything goes on from where it stopped.
        let gap = self.paused.take().map_or(0.0, |p| now - p);
        self.rolling += gap;
        self.lights.iter_mut().chain(&mut self.dust).flat_map(|f| [&mut f.x, &mut f.y]).chain([&mut self.bowl.level]).for_each(|a| a.since += gap);
        for f in self.lights.iter().chain(&self.dust) {
            self.sway(f, now)?;
        }
        if let Some(o) = self.scene.orb.filter(|_| self.bowl.shown) {
            self.roll((2.0 * o.r * self.size.2).ceil(), now)?;
            self.rise(now)?;
        }
        self.commit()
    }
    /// Everything stops where it is, so an open window that nobody uses costs nothing at all.
    pub fn pause(&mut self, now: f64) -> Result<()> {
        if self.first || self.paused.is_some() {
            return Ok(());
        }
        self.paused = Some(now);
        // The ball must not stay half empty: it says how full the drive is.
        self.bowl.level.since = self.bowl.level.since.min(now - GLIDE);
        unsafe {
            for f in self.lights.iter().chain(&self.dust) {
                f.v.SetOffsetX2(f.x.at(now))?;
                f.v.SetOffsetY2(f.y.at(now))?;
            }
            if let Some(o) = self.scene.orb.filter(|_| self.bowl.shown) {
                for (i, v) in self.bowl.waves.iter().enumerate() {
                    v.SetOffsetX2(self.wave_at(i, (2.0 * o.r * self.size.2).ceil(), now).0)?;
                    v.SetOffsetY2(self.bowl.level.at(now))?;
                }
            }
        }
        self.commit()
    }
    pub fn paused(&self) -> bool {
        self.paused.is_some()
    }
    /// Where a wave is, where it starts over, its speed and the seconds it has left until then.
    fn wave_at(&self, i: usize, d: f32, now: f64) -> (f32, f32, f32, f32) {
        let (from, to, secs) = if i == 0 { (0.0, -d, 5.3) } else { (-d, 0.0, 3.4) };
        let k = ((now - self.rolling).max(0.0) / secs as f64).fract() as f32;
        (from + (to - from) * k, from, (to - from) / secs, secs * (1.0 - k))
    }
    /// The waves run on for ever, one to the left and one to the right.
    fn roll(&self, d: f32, now: f64) -> Result<()> {
        for (i, v) in self.bowl.waves.iter().enumerate() {
            unsafe {
                if self.scene.drift > 0.0 {
                    let (at, from, speed, left) = self.wave_at(i, d, now);
                    let (left, whole) = (left as f64, (d / speed).abs() as f64);
                    let a = self.dev.CreateAnimation()?;
                    a.AddCubic(0.0, at, speed, 0.0, 0.0)?;
                    a.AddCubic(left, from, speed, 0.0, 0.0)?;
                    a.AddRepeat(left + whole, whole)?;
                    v.SetOffsetX2(at)?;
                    let v = v.clone();
                    self.later(move || v.SetOffsetX(&a));
                } else {
                    v.SetOffsetX2(-0.3 * d)?;
                }
            }
        }
        Ok(())
    }
    /// Both waves follow the level of the liquid.
    fn rise(&self, now: f64) -> Result<()> {
        for v in &self.bowl.waves {
            unsafe { v.SetOffsetY2(self.bowl.level.at(now))? };
            let (v, a) = (v.clone(), self.bowl.level.animation(&self.dev, now)?);
            self.later(move || unsafe { v.SetOffsetY(&a) });
        }
        Ok(())
    }

    /// The orb: two waves that run past each other behind a round window.
    fn pour(&mut self, old: &Scene, s: &Scene, k: f32, now: f64, all: bool) -> Result<()> {
        unsafe {
            let Some(o) = s.orb else {
                if self.bowl.shown {
                    self.bowl.shown = false;
                    self.bowl.empty.SetContent(None::<&windows::core::IUnknown>)?;
                    for v in &self.bowl.waves {
                        v.SetContent(None::<&windows::core::IUnknown>)?;
                    }
                }
                return Ok(());
            };
            let was = old.orb.filter(|_| self.bowl.shown && !all);
            let d = (2.0 * o.r * k).ceil();
            let look = |o: &Orb| (o.r, o.back, o.front, o.empty);
            if was.as_ref().map(look) != Some(look(&o)) {
                for set in [IDCompositionRectangleClip::SetRight2, IDCompositionRectangleClip::SetBottom2] {
                    set(&self.bowl.clip, d)?;
                }
                let round = d / 2.0;
                let c = &self.bowl.clip;
                c.SetLeft2(0.0)?;
                c.SetTop2(0.0)?;
                c.SetTopLeftRadiusX2(round)?;
                c.SetTopLeftRadiusY2(round)?;
                c.SetTopRightRadiusX2(round)?;
                c.SetTopRightRadiusY2(round)?;
                c.SetBottomLeftRadiusX2(round)?;
                c.SetBottomLeftRadiusY2(round)?;
                c.SetBottomRightRadiusX2(round)?;
                c.SetBottomRightRadiusY2(round)?;
                let full = D2D_RECT_F { left: 0.0, top: 0.0, right: d, bottom: d };
                let pic = self.picture(d as u32, d as u32, |dc| {
                    dc.FillRectangle(&full, &Self::down(dc, d, &[(0.0, o.empty), (1.0, o.empty)])?);
                    Ok(())
                })?;
                self.bowl.empty.SetContent(&pic)?;
                for (i, colors) in [[o.back, o.back], o.front].into_iter().enumerate() {
                    // Two crests wide, so that one can leave while the next comes in.
                    let pic = self.picture(2 * d as u32, (d * 1.2) as u32, |dc| {
                        let b = Self::down(dc, d * 1.1, &[(0.0, colors[0]), (1.0, colors[1])])?;
                        let f: ID2D1Factory = dc.GetFactory()?;
                        let g = f.CreatePathGeometry()?;
                        let to = g.Open()?;
                        to.BeginFigure(Vector2 { X: 0.0, Y: d * 1.2 }, D2D1_FIGURE_BEGIN_FILLED);
                        for n in 0..=96 {
                            let x = n as f32 / 96.0 * 2.0 * d;
                            to.AddLine(Vector2 { X: x, Y: wave(x / d, i) * d + d * 0.08 });
                        }
                        to.AddLine(Vector2 { X: 2.0 * d, Y: d * 1.2 });
                        to.EndFigure(D2D1_FIGURE_END_CLOSED);
                        to.Close()?;
                        dc.FillGeometry(&g, &b, None);
                        Ok(())
                    })?;
                    self.bowl.waves[i].SetContent(&pic)?;
                }
                self.rolling = now;
                self.roll(d, now)?;
            }
            if was.map(|w| (w.x, w.y)) != Some((o.x, o.y)) {
                self.place_bowl(now)?;
            }
            let y = d * (1.0 - o.level.clamp(0.04, 0.97)) - d * 0.08;
            if was.is_none() {
                // It is poured in when it appears.
                self.bowl.level = Axis { from: d, mid: d, ..Default::default() };
            }
            if self.bowl.level.turn_to(y, 0.012 * d * s.drift, 0.21, now, false) || was.is_none() {
                self.rise(now)?;
            }
            self.bowl.shown = true;
        }
        Ok(())
    }
}

/// Height of a wave above and below its middle, both as parts of the orb. It repeats after 1.
pub fn wave(x: f32, i: usize) -> f32 {
    let t = std::f32::consts::TAU * x;
    if i == 0 { 0.034 * (t + 1.9).sin() } else { 0.030 * t.sin() + 0.009 * (2.0 * t + 0.6).sin() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_close_and_lights_move_without_a_jump() {
        for i in 0..2 {
            assert!((wave(0.0, i) - wave(1.0, i)).abs() < 1e-4);
        }
        let mut a = Axis::default();
        a.turn_to(10.0, 4.0, 0.1, 0.0, true);
        assert_eq!(a.at(0.0), 10.0);
        let before = a.at(3.3);
        assert!(a.turn_to(50.0, 4.0, 0.1, 3.3, false));
        assert!((a.at(3.3) - before).abs() < 1e-4);
        assert!((a.at(3.3 + GLIDE) - 50.0).abs() < 1e-3);
        assert!(!a.turn_to(50.0, 4.0, 0.1, 9.0, false));
    }
}
