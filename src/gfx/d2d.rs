//! Direct3D 11 swap chain, Direct2D painter, DirectWrite text, and the caches that keep a frame from allocating.
//!
//! A frame is written down first and compared with the one before; only what differs is painted. Two more things are
//! avoided on purpose because they cost whole-screen passes: Direct2D layers and blur effects.
//! Groups fade by multiplying `Painter::alpha` into every colour, and shadows are small pre-blurred bitmaps
//! stretched from their middle.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::{Interface, PCWSTR, Param, w};
pub use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::list::{Area, Fast, Quick, changed, common, empty, hull as around, join};
use super::stage::{Card, DUST, Motion, Orb, Scene, Stage, grain_of, wave};
use super::*;

pub(super) fn d2d(c: Color, alpha: f32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: f(24) * alpha }
}

fn at(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn boxed(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

struct TextEntry {
    layout: IDWriteTextLayout,
    w: f32,
    h: f32,
    seen: u64,
}

struct Cached<T> {
    value: T,
    seen: u64,
}

/// A shape together with its triangles on the graphics card. Shapes that stay the same are cut into triangles once;
/// those that change from frame to frame are drawn from their outline.
struct Mesh {
    path: ID2D1PathGeometry,
    fill: Option<ID2D1GeometryRealization>,
    /// By width.
    strokes: Vec<(u32, ID2D1GeometryRealization)>,
    used: u32,
    /// What it covers.
    hull: Rect,
}

/// Pixels on the graphics card.
pub type Picture = ID2D1Bitmap1;

/// A path that was built once and can be drawn at any place and size.
#[derive(Clone)]
pub struct Shape(u64, Vec<Op>);

/// Position of the painter: scale and offset, plus the opacity of everything drawn.
#[derive(Clone, Copy)]
pub struct State {
    m: Matrix3x2,
    alpha: f32,
}

#[derive(Clone, Copy)]
enum Which {
    Squircle((u32, u32, u32)),
    Glyph(usize),
    Line(u64),
}
#[derive(Clone, Copy)]
enum Paint {
    Ink(Color),
    /// A gradient from one point to another.
    Along(u64, [f32; 4]),
    /// A light: middle, reach and strength.
    Light(u64, [f32; 4]),
}
struct Soft {
    picture: ID2D1Bitmap1,
    to: ([f32; 4], [f32; 4], usize),
    from: ([f32; 4], [f32; 4], usize),
}
/// One thing to paint.
enum Act {
    Box(Rect, Paint),
    Bar(Rect, f32, Color),
    BarEdge(Rect, f32, f32, Color),
    Dot(f32, f32, f32, Color),
    Ring(f32, f32, f32, f32, Color),
    Line([f32; 4], f32, Color),
    Fill(Which, f32, Paint),
    Stroke(Which, f32, f32, bool, Paint),
    Path(ID2D1PathGeometry, Color),
    Shadow(Box<Soft>, f32),
    Picture(ID2D1Bitmap1, Rect),
    Text(IDWriteTextLayout, f32, f32, Color, bool),
    Grain,
    /// A place where the orb behind the interface shows through.
    Hole(Orb),
    Around(f32, f32, f32),
}
struct Cmd {
    op: Act,
    st: State,
    clip: Option<[f32; 4]>,
}
/// Everything in a frame, with a key and the area of each thing.
#[derive(Default)]
struct Frame {
    cmds: Vec<Cmd>,
    marks: Vec<(u64, Area)>,
}

type Outer = (Frame, State, Vec<[f32; 4]>, Option<Orb>);

pub struct Painter {
    factory: ID2D1Factory1,
    dw: IDWriteFactory,
    fonts: IDWriteFontCollection,
    d3dc: ID3D11DeviceContext,
    dc: ID2D1DeviceContext,
    /// None only in development, where frames may go to a texture instead of a window.
    swap: Option<IDXGISwapChain1>,
    latency: Option<HANDLE>,
    target: Option<ID2D1Bitmap1>,
    size: (u32, u32),
    solid: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    formats: Vec<(Type, IDWriteTextFormat)>,
    texts: HashMap<u64, TextEntry, Fast>,
    squircles: HashMap<(u32, u32, u32), Cached<Mesh>, Fast>,
    glyphs: HashMap<usize, Mesh, Fast>,
    lines: HashMap<u64, Cached<Mesh>, Fast>,
    /// The part of Direct2D that keeps triangles. Missing before Windows 8.1.
    keeper: Option<ID2D1DeviceContext1>,
    shadows: HashMap<(u32, u32, u32, u32, u32), Cached<ID2D1Bitmap1>, Fast>,
    linear: HashMap<u64, Cached<ID2D1LinearGradientBrush>, Fast>,
    radial: HashMap<u64, Cached<ID2D1RadialGradientBrush>, Fast>,
    grain: Option<ID2D1BitmapBrush>,
    snapshot: Option<ID2D1Bitmap1>,
    stage: Option<Stage>,
    /// Cards that the compositor moves, in this frame and the one before, with what is on them.
    cards: Vec<Card>,
    sheets: Vec<Frame>,
    orbs: Vec<Option<Orb>>,
    cards_was: Vec<(Card, Frame, Option<Orb>)>,
    /// While a card is written down: the frame around it.
    outer: Option<Outer>,
    /// A card came, changed or went.
    carried: bool,
    /// How far everything is moved while a part of the window is painted.
    base: Matrix3x2,
    scene: Scene,
    now: Frame,
    /// The frame on the screen.
    was: Frame,
    clips: Vec<[f32; 4]>,
    /// What this frame changes, and what the one before changed: the picture painted on now is the one before that.
    news: Vec<Area>,
    late: Vec<Area>,
    whole: bool,
    /// How often the picture has to be painted from scratch after the size changed.
    stale: u8,
    /// A frame went to the screen, so its end can be waited for.
    sent: std::cell::Cell<bool>,
    frame: u64,
    /// The time of the scene.
    since: f64,
    pub scale: f32,
    st: State,
    /// Text keeps its exact position while things move, and snaps to whole pixels when they rest.
    pub moving: bool,
}

fn hash(f: impl FnOnce(&mut Quick)) -> u64 {
    let mut h = Quick::default();
    f(&mut h);
    h.finish()
}

fn stops_key(stops: &Stops) -> u64 {
    hash(|h| {
        for (p, c) in stops {
            p.to_bits().hash(h);
            c.hash(h);
        }
    })
}

/// What the bundled font files call themselves. With any other name Windows quietly takes one of its own fonts.
const FAMILY: PCWSTR = w!("Cleaner Outfit");

/// The bundled font, loaded straight from the executable.
fn load_fonts(dw: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    unsafe {
        let f5: IDWriteFactory5 = dw.cast()?;
        let loader = f5.CreateInMemoryFontFileLoader()?;
        f5.RegisterFontFileLoader(&loader)?;
        let set = f5.CreateFontSetBuilder()?;
        for data in [REGULAR, MEDIUM] {
            let file = loader.CreateInMemoryFontFileReference(&f5, data.as_ptr() as _, data.len() as u32, None)?;
            set.AddFontFile(&file)?;
        }
        f5.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()
    }
}

impl Painter {
    pub fn new(hwnd: HWND, size: (u32, u32), scale: f32) -> Result<Painter> {
        unsafe {
            let mut d3d = None;
            let mut d3dc = None;
            let mut last = Ok(());
            // One thread draws, with nothing newer than Direct3D 10: that keeps the driver from setting aside memory for
            // more. Real graphics hardware first; WARP keeps the app working in virtual machines and remote sessions.
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                last = D3D11CreateDevice(
                    None, kind, HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                    Some(&[D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3]),
                    D3D11_SDK_VERSION, Some(&mut d3d), None, Some(&mut d3dc),
                );
                if last.is_ok() {
                    break;
                }
            }
            last?;
            let (d3d, d3dc) = (d3d.unwrap(), d3dc.unwrap());
            let dxgi: IDXGIDevice1 = d3d.cast()?;
            let _ = dxgi.SetMaximumFrameLatency(1);

            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&dxgi)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dxgi_factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let mut desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0.max(1),
                Height: size.1.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let mut latency = None;
            let hidden = cfg!(feature = "dev") && std::env::var_os("CLEANER_OFFSCREEN").is_some();
            // With the compositor the interface is one of its pictures, and there is no swap chain.
            let stage = if hidden || plain() { None } else { Stage::new(hwnd, &device).ok() };
            let swap = if hidden || stage.is_some() {
                None
            } else {
                let mut swap = dxgi_factory.CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None);
                if swap.is_err() {
                    desc.Flags = 0;
                    desc.Scaling = DXGI_SCALING_STRETCH;
                    desc.AlphaMode = DXGI_ALPHA_MODE_UNSPECIFIED;
                    swap = dxgi_factory.CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None);
                }
                let swap = swap?;
                let _ = dxgi_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
                if desc.Flags != 0
                    && let Ok(s2) = swap.cast::<IDXGISwapChain2>()
                {
                    let _ = s2.SetMaximumFrameLatency(1);
                    let h = s2.GetFrameLatencyWaitableObject();
                    if !h.is_invalid() {
                        latency = Some(h);
                    }
                }
                Some(swap)
            };

            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let fonts = load_fonts(&dw)?;
            let solid = dc.CreateSolidColorBrush(&d2d(!0, 1.0), None)?;
            let round = factory.cast::<ID2D1Factory>()?.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let keeper = if wine() { None } else { dc.cast().ok() };
            let mut p = Painter {
                keeper, factory, dw, fonts, d3dc, dc, swap, latency, target: None, size, solid, round,
                formats: Vec::new(), texts: HashMap::default(), squircles: HashMap::default(), glyphs: HashMap::default(), lines: HashMap::default(),
                shadows: HashMap::default(), linear: HashMap::default(), radial: HashMap::default(), grain: None, snapshot: None,
                stage, cards: vec![], sheets: vec![], orbs: vec![], cards_was: vec![], outer: None, carried: false, base: Matrix3x2::identity(), scene: Scene::default(), now: Frame::default(), was: Frame::default(), clips: Vec::new(), news: Vec::new(), late: Vec::new(),
                whole: true, stale: 2, sent: std::cell::Cell::new(false), since: 0.0, frame: 0, scale, st: State { m: Matrix3x2::identity(), alpha: 1.0 }, moving: false,
            };
            p.grain = p.make_grain().ok();
            p.bind()?;
            Ok(p)
        }
    }

    fn bind(&mut self) -> Result<()> {
        if let Some(s) = &mut self.stage {
            self.stale = 1;
            return s.resize(self.size.0, self.size.1);
        }
        unsafe {
            let target = match &self.swap {
                Some(s) => {
                    let props = bitmap_props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_ALPHA_MODE_IGNORE);
                    self.dc.CreateBitmapFromDxgiSurface(&s.GetBuffer::<IDXGISurface>(0)?, Some(&props))?
                }
                None => self.blank(D2D1_BITMAP_OPTIONS_TARGET)?,
            };
            self.dc.SetTarget(&target);
            self.target = Some(target);
        }
        self.stale = 2;
        Ok(())
    }

    /// An empty bitmap as large as the window.
    fn blank(&self, options: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let props = bitmap_props(options, D2D1_ALPHA_MODE_IGNORE);
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: self.size.0, height: self.size.1 }, None, 0, &props) }
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        if scale != self.scale {
            self.scale = scale;
            self.shadows.clear();
            self.squircles.clear();
            self.glyphs.clear();
            self.lines.clear();
            self.stale = 2;
        }
        if size == self.size || size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        self.size = size;
        self.snapshot = None;
        unsafe {
            self.dc.SetTarget(None);
            self.target = None;
            self.d3dc.ClearState();
            let flags = if self.latency.is_some() { DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT } else { DXGI_SWAP_CHAIN_FLAG(0) };
            if let Some(s) = &self.swap {
                s.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, flags)?;
            }
        }
        self.bind()
    }

    pub fn width(&self) -> f32 {
        self.size.0 as f32 / self.scale
    }
    pub fn height(&self) -> f32 {
        self.size.1 as f32 / self.scale
    }

    /// Waits until the previous frame is on its way to the screen, so input is read as late as possible.
    pub fn wait(&self) {
        if let Some(s) = self.stage.as_ref().filter(|_| self.sent.replace(false)) {
            return s.wait();
        }
        if let Some(h) = self.latency.filter(|_| self.sent.replace(false)) {
            unsafe { WaitForSingleObjectEx(h, 100, true) };
        }
    }

    pub fn begin(&mut self) {
        self.frame += 1;
        self.st = State { m: Matrix3x2 { M11: self.scale, M12: 0.0, M21: 0.0, M22: self.scale, M31: 0.0, M32: 0.0 }, alpha: 1.0 };
        self.now.cmds.clear();
        self.now.marks.clear();
        self.clips.clear();
        self.outer = None;
        let orbs = std::mem::take(&mut self.orbs);
        self.cards_was = self.cards.drain(..).zip(self.sheets.drain(..)).zip(orbs).map(|((c, f), o)| (c, f, o)).collect();
    }

    pub fn end(&mut self) -> Result<()> {
        let all = [0, 0, self.size.0 as i32, self.size.1 as i32];
        self.whole = self.stale > 0;
        self.stale = self.stale.saturating_sub(1);
        self.news = if self.whole { vec![all] } else { changed(&self.was.marks, &self.now.marks) };
        std::mem::swap(&mut self.was, &mut self.now);
        if let Some(mut stage) = self.stage.take() {
            let r = self.lay_out(&mut stage, all);
            self.stage = Some(stage);
            r?;
        } else if !self.news.is_empty() {
            let mut parts = std::mem::replace(&mut self.late, self.news.clone());
            self.news.iter().for_each(|a| join(&mut parts, *a));
            if self.swap.is_none() {
                parts = self.news.clone();
            }
            let frame = std::mem::take(&mut self.was);
            unsafe { self.dc.BeginDraw() };
            parts.iter().for_each(|a| self.paint(&frame, common(*a, all), true));
            self.was = frame;
            unsafe { self.dc.EndDraw(None, None)? };
        }
        // Moving lines are new in every frame.
        if self.frame.is_multiple_of(8) {
            let old = self.frame - 2;
            self.lines.retain(|_, l| l.seen > old);
        }
        if self.frame.is_multiple_of(240) {
            let old = self.frame - 240;
            self.texts.retain(|_, t| t.seen > old);
            self.squircles.retain(|_, t| t.seen > old);
            self.shadows.retain(|_, t| t.seen > old);
            self.linear.retain(|_, t| t.seen > old);
            self.radial.retain(|_, t| t.seen > old);
        }
        Ok(())
    }

    /// Paints what is new on the interface and on the cards of the compositor.
    fn lay_out(&mut self, stage: &mut Stage, all: Area) -> Result<()> {
        let frame = std::mem::take(&mut self.was);
        for a in &self.news.clone() {
            stage.repaint(common(*a, all), |dc, off| self.paint_on(dc, off, &frame, common(*a, all)))?;
        }
        self.was = frame;
        let (cards, sheets) = (std::mem::take(&mut self.cards), std::mem::take(&mut self.sheets));
        let new = stage.carry(&cards, self.since, &mut |i, dc, off| self.paint_on(dc, off, &sheets[i], all));
        (self.cards, self.sheets) = (cards, sheets);
        self.carried = new?;
        Ok(())
    }
    /// Paints with a device context of the compositor. Brushes and shapes belong to both.
    fn paint_on(&mut self, dc: &ID2D1DeviceContext, off: (i32, i32), f: &Frame, area: Area) {
        let own = (std::mem::replace(&mut self.dc, dc.clone()), self.keeper.clone());
        self.keeper = own.1.as_ref().and_then(|_| dc.cast().ok());
        self.base = Matrix3x2::translation(off.0 as f32, off.1 as f32);
        self.paint(f, area, false);
        self.base = Matrix3x2::identity();
        (self.dc, self.keeper) = own;
    }

    // ── cards that move by themselves ──

    /// Whether what is drawn next can be left to the compositor to move.
    pub fn carries(&self) -> bool {
        let m = &self.st.m;
        self.stage.is_some() && self.outer.is_none() && self.st.alpha == 1.0 && (m.M11, m.M12, m.M31, m.M32) == (self.scale, 0.0, 0.0, 0.0)
    }
    /// Whether what is drawn now is on a card.
    pub fn on_card(&self) -> bool {
        self.outer.is_some()
    }
    /// Begins a card. Everything up to [`Painter::close_card`] is on it, drawn where it will come to rest.
    pub fn open_card(&mut self) {
        self.outer = Some((std::mem::take(&mut self.now), self.st, std::mem::take(&mut self.clips), self.scene.orb.take()));
    }
    pub fn close_card(&mut self, id: u64, motion: Motion) {
        let Some((frame, st, clips, orb)) = self.outer.take() else { return };
        let sheet = std::mem::replace(&mut self.now, frame);
        (self.st, self.clips) = (st, clips);
        let own = std::mem::replace(&mut self.scene.orb, orb);
        let Some(area) = sheet.marks.iter().map(|m| m.1).reduce(around) else { return };
        let key = hash(|h| sheet.marks.iter().for_each(|m| h.add(m.0)));
        self.lay(Card { id, key, area, clip: self.clips.last().copied(), motion, orb: own.is_some() }, sheet, own);
    }
    fn lay(&mut self, c: Card, sheet: Frame, orb: Option<Orb>) {
        self.scene.orb = orb.or(self.scene.orb);
        self.orbs.push(orb);
        self.cards.push(c);
        self.sheets.push(sheet);
    }
    /// Keeps a card of the last frame as it is, without drawing it again. False if there is none.
    pub fn hold_card(&mut self, id: u64) -> bool {
        let Some(i) = self.cards_was.iter().position(|c| c.0.id == id) else { return false };
        let (c, f, o) = self.cards_was.swap_remove(i);
        self.lay(c, f, o);
        true
    }

    // ── writing down and painting ──

    /// Notes one thing. `key` stands for what it is, `r` is what it covers before it is moved to its place.
    fn note(&mut self, op: Act, r: Rect, mut key: Quick) {
        if self.st.alpha < 0.002 {
            return;
        }
        let m = &self.st.m;
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())] {
            let (u, v) = (x * m.M11 + y * m.M21 + m.M31, x * m.M12 + y * m.M22 + m.M32);
            b = [b[0].min(u), b[1].min(v), b[2].max(u), b[3].max(v)];
        }
        let clip = self.clips.last().copied();
        if let Some(c) = clip {
            b = [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])];
        }
        let a = [b[0].floor() as i32 - 1, b[1].floor() as i32 - 1, b[2].ceil() as i32 + 1, b[3].ceil() as i32 + 1];
        let a = common(a, [0, 0, self.size.0 as i32, self.size.1 as i32]);
        // Whatever lies outside costs nothing.
        if b[2] <= b[0] || b[3] <= b[1] || empty(a) {
            return;
        }
        key.floats(&[m.M11, m.M12, m.M21, m.M22, m.M31, m.M32, self.st.alpha]);
        key.floats(&clip.unwrap_or_default());
        a.iter().for_each(|v| key.add(*v as u64));
        self.now.marks.push((std::hash::Hasher::finish(&key), a));
        self.now.cmds.push(Cmd { op, st: self.st, clip });
    }

    /// Paints the part of a frame that lies in `area`. `flat` is for pictures, which have no compositor behind them.
    fn paint(&mut self, f: &Frame, area: Area, flat: bool) {
        if empty(area) {
            return;
        }
        let still = self.base;
        let pixels = |c: [f32; 4]| D2D_RECT_F { left: c[0], top: c[1], right: c[2], bottom: c[3] };
        unsafe {
            self.dc.SetTransform(&still);
            self.dc.PushAxisAlignedClip(&pixels(area.map(|v| v as f32)), D2D1_ANTIALIAS_MODE_ALIASED);
            if !flat {
                self.dc.Clear(None);
            }
            let mut clip = None;
            for (c, m) in f.cmds.iter().zip(&f.marks) {
                if empty(common(m.1, area)) {
                    continue;
                }
                if c.clip != clip {
                    self.dc.SetTransform(&still);
                    if clip.is_some() {
                        self.dc.PopAxisAlignedClip();
                    }
                    if let Some(c) = c.clip {
                        self.dc.PushAxisAlignedClip(&pixels(c), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    clip = c.clip;
                }
                self.st = c.st;
                self.dc.SetTransform(&(c.st.m * still));
                self.put_down(&c.op, flat);
            }
            self.dc.SetTransform(&still);
            if clip.is_some() {
                self.dc.PopAxisAlignedClip();
            }
            self.dc.PopAxisAlignedClip();
        }
    }
    fn brush(&self, p: &Paint) -> Option<ID2D1Brush> {
        unsafe {
            match *p {
                Paint::Ink(c) => self.ink(c).cast().ok(),
                Paint::Along(k, v) => {
                    let b = &self.linear.get(&k)?.value;
                    b.SetStartPoint(at(v[0], v[1]));
                    b.SetEndPoint(at(v[2], v[3]));
                    b.SetOpacity(self.st.alpha);
                    b.cast().ok()
                }
                Paint::Light(k, v) => {
                    let b = &self.radial.get(&k)?.value;
                    b.SetCenter(at(v[0], v[1]));
                    b.SetRadiusX(v[2]);
                    b.SetRadiusY(v[2]);
                    b.SetOpacity(self.st.alpha * v[3]);
                    b.cast().ok()
                }
            }
        }
    }
    fn mesh(&mut self, w: Which) -> Option<&mut Mesh> {
        match w {
            Which::Squircle(k) => self.squircles.get_mut(&k).map(|c| &mut c.value),
            Which::Glyph(k) => self.glyphs.get_mut(&k),
            Which::Line(k) => self.lines.get_mut(&k).map(|c| &mut c.value),
        }
    }
    fn put_down(&mut self, op: &Act, flat: bool) {
        if dry() {
            return;
        }
        let round = |r: Rect, k: f32| D2D1_ROUNDED_RECT { rect: boxed(r), radiusX: k, radiusY: k };
        let ball = |x: f32, y: f32, r: f32| D2D1_ELLIPSE { point: at(x, y), radiusX: r, radiusY: r };
        unsafe {
            match op {
                Act::Box(r, p) => {
                    if let Some(b) = self.brush(p) {
                        self.dc.FillRectangle(&boxed(*r), &b);
                    }
                }
                Act::Bar(r, k, c) => self.dc.FillRoundedRectangle(&round(*r, *k), self.ink(*c)),
                Act::BarEdge(r, k, w, c) => self.dc.DrawRoundedRectangle(&round(*r, *k), self.ink(*c), *w, None),
                Act::Dot(x, y, r, c) => self.dc.FillEllipse(&ball(*x, *y, *r), self.ink(*c)),
                Act::Ring(x, y, r, w, c) => self.dc.DrawEllipse(&ball(*x, *y, *r), self.ink(*c), *w, None),
                Act::Line(v, w, c) => self.dc.DrawLine(at(v[0], v[1]), at(v[2], v[3]), self.ink(*c), *w, &self.round),
                Act::Fill(w, fine, p) => {
                    let (dc, keeper) = (self.dc.clone(), self.keeper.clone());
                    if let (Some(b), Some(m)) = (self.brush(p), self.mesh(*w)) {
                        m.fill(&dc, keeper.as_ref(), *fine, &b);
                    }
                }
                Act::Stroke(w, fine, width, soft, p) => {
                    let (dc, keeper, style) = (self.dc.clone(), self.keeper.clone(), soft.then(|| self.round.clone()));
                    if let (Some(b), Some(m)) = (self.brush(p), self.mesh(*w)) {
                        m.stroke(&dc, keeper.as_ref(), *fine, *width, style.as_ref(), &b);
                    }
                }
                Act::Path(g, c) => self.dc.FillGeometry(g, self.ink(*c), None),
                Act::Shadow(s, opacity) => {
                    let Ok(rt) = self.dc.cast::<ID2D1RenderTarget>() else { return };
                    self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                    for j in 0..s.to.2 {
                        for i in 0..s.from.2 {
                            let (dx, sx) = (&s.from.0, &s.from.1);
                            let (dy, sy) = (&s.to.0, &s.to.1);
                            let d = D2D_RECT_F { left: dx[i], top: dy[j], right: dx[i + 1], bottom: dy[j + 1] };
                            let f = D2D_RECT_F { left: sx[i], top: sy[j], right: sx[i + 1], bottom: sy[j + 1] };
                            rt.DrawBitmap(&s.picture, Some(&d), opacity * self.st.alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&f));
                        }
                    }
                    self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                Act::Picture(b, r) => {
                    if let Ok(rt) = self.dc.cast::<ID2D1RenderTarget>() {
                        rt.DrawBitmap(b, Some(&boxed(*r)), self.st.alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }
                }
                Act::Text(l, x, y, c, moving) => {
                    let o = if *moving { D2D1_DRAW_TEXT_OPTIONS_NO_SNAP } else { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT };
                    self.dc.DrawTextLayout(at(*x, *y), l, self.ink(*c), o);
                }
                Act::Grain => {
                    if let Some(b) = &self.grain {
                        b.SetOpacity(self.st.alpha);
                        self.dc.SetTransform(&self.base);
                        self.dc.FillRectangle(&boxed(rect(0.0, 0.0, self.size.0 as f32, self.size.1 as f32)), b);
                    }
                }
                Act::Hole(o) if !flat => {
                    self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                    self.solid.SetColor(&d2d(0, 0.0));
                    self.dc.FillEllipse(&ball(o.x, o.y, o.r), &self.solid);
                    self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
                }
                Act::Hole(o) => {
                    self.dc.FillEllipse(&ball(o.x, o.y, o.r), self.ink(o.empty));
                    for (i, c) in [o.back, o.front[1]].into_iter().enumerate() {
                        if let Ok(g) = self.build(&filled(o, i)) {
                            self.dc.FillGeometry(&g, self.ink(c), None);
                        }
                    }
                }
                Act::Around(x, y, r) => {
                    let _ = self.kept(*x, *y, *r);
                }
            }
        }
    }

    // ── what lives behind the interface ──

    /// Lights, dust and orb. The compositor moves them if it can; otherwise they stand still in the picture.
    pub fn scene(&mut self, s: &Scene, now: f64) {
        self.scene = Scene { orb: None, ..*s };
        if self.stage.is_none() {
            self.write_scene();
        }
        self.since = now;
        self.grain();
    }
    /// The window came into sight, or to the front.
    pub fn resume(&mut self, now: f64, front: bool) {
        if let Some(s) = self.stage.as_mut().filter(|s| front || !s.paused()) {
            let _ = s.resume(now);
        }
    }
    /// Another window has the attention.
    pub fn pause(&mut self, now: f64) {
        if let Some(s) = &mut self.stage {
            let _ = s.pause(now);
        }
    }
    /// Cuts a round window into what was drawn so far, with the orb behind it.
    pub fn orb(&mut self, o: Orb) {
        let mut k = Quick::default();
        k.add(20);
        k.floats(&[o.x, o.y, o.r]);
        if self.stage.is_none() {
            k.floats(&[o.level]);
        }
        let p = self.to_screen(rect(o.x - o.r, o.y - o.r, 2.0 * o.r, 2.0 * o.r));
        if self.st.alpha > 0.02 {
            self.scene.orb = Some(Orb { x: p.cx(), y: p.cy(), r: p.w / 2.0, ..o });
        }
        self.note(Act::Hole(o), rect(o.x - o.r, o.y - o.r, 2.0 * o.r, 2.0 * o.r), k);
    }
    /// The scene as part of a picture.
    fn write_scene(&mut self) {
        let s = self.scene;
        let (w, h) = (self.width(), self.height());
        let b = s.base;
        self.fill_down(rect(0.0, 0.0, w, h), &[(0.0, b[0]), (0.5, b[1]), (1.0, b[2])]);
        let long = w.max(h);
        let soft = |c: Color| [(0.0, c), (0.25, fade(c, 0.61)), (0.5, fade(c, 0.31)), (0.75, fade(c, 0.095)), (1.0, fade(c, 0.0))];
        for l in s.lights {
            self.glow(l.x * w, l.y * h, l.reach * long, &soft(l.color));
        }
        for i in 0..DUST {
            let [x, y, z, ..] = grain_of(i);
            self.glow(x * w, y * h, 9.0 * z, &soft(s.dust));
        }
    }

    /// Shows the frame. Returns false when the window is covered and drawing is pointless.
    /// `every` is the number of refreshes of the display it stays.
    pub fn present(&mut self, every: u32) -> Result<bool> {
        if let Some(s) = &mut self.stage {
            let moved = s.show(&self.scene, (self.size.0 as f32, self.size.1 as f32, self.scale), self.since)?;
            let new = moved || self.carried || !self.news.is_empty();
            if new {
                s.commit()?;
                self.sent.set(true);
            }
            // The wait for the picture to be taken, before the next frame, is one refresh. It overlaps with these.
            self.breathe(if new && every == 1 { 0 } else { every });
            return Ok(true);
        }
        let Some(swap) = &self.swap else {
            unsafe { self.d3dc.Flush() };
            std::thread::sleep(std::time::Duration::from_millis(16 * every as u64));
            return Ok(true);
        };
        if self.news.is_empty() {
            // Nothing to show. Something still moves out of sight, so the next frame comes with the next picture.
            self.breathe(every);
            return Ok(true);
        }
        let mut parts: Vec<RECT> = self.news.iter().map(|a| RECT { left: a[0], top: a[1], right: a[2], bottom: a[3] }).collect();
        let what = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: if self.whole { 0 } else { parts.len() as u32 }, pDirtyRects: parts.as_mut_ptr(), ..Default::default() };
        let hr = unsafe { swap.Present1(every, DXGI_PRESENT(0), &what) };
        hr.ok()?;
        self.sent.set(true);
        Ok(hr != DXGI_STATUS_OCCLUDED)
    }
    /// Waits for some refreshes of the display.
    fn breathe(&self, times: u32) {
        for _ in 0..times {
            if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
    }
    /// Whether the window is still covered. Asks without drawing anything.
    pub fn covered(&self) -> bool {
        self.swap.as_ref().is_some_and(|s| unsafe { s.Present(0, DXGI_PRESENT_TEST) } == DXGI_STATUS_OCCLUDED)
    }
    /// Lets go of graphics memory that can be made again, while the window is minimised.
    pub fn trim(&mut self) {
        self.shadows.clear();
        self.texts.clear();
        self.rest();
    }
    /// Gives back what the graphics device keeps in store for later. The next frame gets it again.
    pub fn rest(&self) {
        unsafe {
            if let Ok(d) = self.dc.GetDevice() {
                d.ClearResources(0);
            }
            self.d3dc.Flush();
            if let Ok(d) = self.d3dc.GetDevice().and_then(|d| d.cast::<IDXGIDevice3>()) {
                d.Trim();
            }
        }
    }

    // ── position and opacity ──

    pub fn state(&self) -> State {
        self.st
    }
    pub fn alpha(&self) -> f32 {
        self.st.alpha
    }
    pub fn restore(&mut self, s: State) {
        self.st = s;
    }
    fn set(&mut self, m: Matrix3x2) {
        self.st.m = m;
    }
    pub fn dim(&mut self, a: f32) {
        self.st.alpha *= a.clamp(0.0, 1.0);
    }
    pub fn shift(&mut self, x: f32, y: f32) {
        let m = Matrix3x2::translation(x, y) * self.st.m;
        self.set(m);
    }
    pub fn zoom(&mut self, s: f32, cx: f32, cy: f32) {
        let m = Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: cx - cx * s, M32: cy - cy * s } * self.st.m;
        self.set(m);
    }
    pub fn turn(&mut self, radians: f32, cx: f32, cy: f32) {
        let (s, c) = radians.sin_cos();
        let m = Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: cx - cx * c + cy * s, M32: cy - cx * s - cy * c } * self.st.m;
        self.set(m);
    }
    /// Where a rectangle ends up on the screen, in DIPs. Only for transforms without rotation.
    pub fn to_screen(&self, r: Rect) -> Rect {
        let m = &self.st.m;
        let s = self.scale;
        rect((r.x * m.M11 + m.M31) / s, (r.y * m.M22 + m.M32) / s, r.w * m.M11 / s, r.h * m.M22 / s)
    }

    pub fn clip(&mut self, r: Rect) {
        let r = self.to_screen(r);
        let k = self.scale;
        let b = [r.x * k, r.y * k, r.right() * k, r.bottom() * k];
        let b = self.clips.last().map_or(b, |c| [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])]);
        self.clips.push(b);
    }
    pub fn unclip(&mut self) {
        self.clips.pop();
    }

    // ── flat shapes ──

    fn ink(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.solid.SetColor(&d2d(c, self.st.alpha)) };
        &self.solid
    }
    fn nothing(&self, c: Color) -> bool {
        (c >> 24) as f32 * self.st.alpha < 0.5
    }
    fn key(kind: u64, c: Color, v: &[f32]) -> Quick {
        let mut k = Quick::default();
        k.add(kind << 32 | c as u64);
        k.floats(v);
        k
    }
    pub fn fill(&mut self, r: Rect, c: Color) {
        if !self.nothing(c) {
            self.note(Act::Box(r, Paint::Ink(c)), r, Self::key(1, c, &[r.x, r.y, r.w, r.h]));
        }
    }
    pub fn bar(&mut self, r: Rect, radius: f32, c: Color) {
        if !self.nothing(c) {
            self.note(Act::Bar(r, radius, c), r, Self::key(2, c, &[r.x, r.y, r.w, r.h, radius]));
        }
    }
    pub fn bar_edge(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        if !self.nothing(c) {
            self.note(Act::BarEdge(r, radius, width, c), r.inset(-width), Self::key(3, c, &[r.x, r.y, r.w, r.h, radius, width]));
        }
    }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Color) {
        if !self.nothing(c) && r > 0.0 {
            self.note(Act::Dot(x, y, r, c), rect(x - r, y - r, 2.0 * r, 2.0 * r), Self::key(4, c, &[x, y, r]));
        }
    }
    pub fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, c: Color) {
        if !self.nothing(c) && r > 0.0 {
            let o = r + width;
            self.note(Act::Ring(x, y, r, width, c), rect(x - o, y - o, 2.0 * o, 2.0 * o), Self::key(5, c, &[x, y, r, width]));
        }
    }
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        if wine() {
            let mut b = Builder::new();
            b.to(x0, y0).line(x1, y1);
            return self.pieces(&b.0, width, c);
        }
        if !self.nothing(c) {
            let r = rect(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()).inset(-width);
            self.note(Act::Line([x0, y0, x1, y1], width, c), r, Self::key(6, c, &[x0, y0, x1, y1, width]));
        }
    }
    /// Part of a circle, starting at `from` and running clockwise for `sweep` (radians, 0 is to the right).
    pub fn arc(&mut self, x: f32, y: f32, r: f32, from: f32, sweep: f32, width: f32, c: Color) {
        if self.nothing(c) || sweep.abs() < 0.001 {
            return;
        }
        if sweep.abs() >= std::f32::consts::TAU - 0.001 {
            return self.ring(x, y, r, width, c);
        }
        let mut b = Builder::new();
        b.arc(x, y, r, from, sweep);
        if let Some(s) = self.shape(&b) {
            self.stroke(&s, width, c);
        }
    }

    /// A line to be drawn with `stroke`. One that is still the same in the next frame is not built again.
    pub fn shape(&mut self, b: &Builder) -> Option<Shape> {
        let key = hash(|h| b.0.iter().for_each(|o| o.hash(h)));
        if let Some(l) = self.lines.get_mut(&key) {
            l.seen = self.frame;
        } else {
            let path = self.build(&b.0).ok()?;
            self.lines.insert(key, Cached { value: Mesh { path, fill: None, strokes: vec![], used: 0, hull: hull(&b.0) }, seen: self.frame });
        }
        Some(Shape(key, if wine() { b.0.clone() } else { vec![] }))
    }
    /// Wine does not know round ends and joins and loses short lines, so strokes are put together from pieces there.
    fn pieces(&mut self, ops: &[Op], width: f32, c: Color) {
        if self.nothing(c) {
            return;
        }
        let (mut last, mut first) = (v2(0.0, 0.0), v2(0.0, 0.0));
        let segment = |p: &mut Painter, a: V2, b: V2| {
            let d = (b.x - a.x).hypot(b.y - a.y).max(1e-4);
            let (nx, ny) = (-(b.y - a.y) / d * width / 2.0, (b.x - a.x) / d * width / 2.0);
            let q = [Op::Move(v2(a.x + nx, a.y + ny)), Op::Line(v2(b.x + nx, b.y + ny)), Op::Line(v2(b.x - nx, b.y - ny)), Op::Line(v2(a.x - nx, a.y - ny)), Op::Close];
            if let Ok(g) = p.build(&q) {
                let r = rect(a.x.min(b.x), a.y.min(b.y), (b.x - a.x).abs(), (b.y - a.y).abs()).inset(-width);
                p.note(Act::Path(g, c), r, Self::key(7, c, &[a.x, a.y, b.x, b.y, width]));
            }
            p.dot(b.x, b.y, width / 2.0, c);
        };
        for op in ops {
            match *op {
                Op::Move(p) => {
                    (first, last) = (p, p);
                    self.dot(p.x, p.y, width / 2.0, c);
                }
                Op::Line(p) => {
                    segment(self, last, p);
                    last = p;
                }
                Op::Cubic(a, b, p) => {
                    let s = last;
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let f = |s: f32, a: f32, b: f32, c: f32| u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * c;
                        let q = v2(f(s.x, a.x, b.x, p.x), f(s.y, a.y, b.y, p.y));
                        segment(self, last, q);
                        last = q;
                    }
                }
                Op::Close => segment(self, last, first),
            }
        }
    }
    pub fn stroke(&mut self, s: &Shape, width: f32, c: Color) {
        if self.nothing(c) {
            return;
        }
        if wine() {
            return self.pieces(&s.1, width, c);
        }
        if let Some(r) = self.lines.get(&s.0).map(|m| m.value.hull) {
            let mut k = Self::key(8, c, &[width]);
            k.add(s.0);
            self.note(Act::Stroke(Which::Line(s.0), 0.08 / self.scale, width, true, Paint::Ink(c)), r.inset(-width), k);
        }
    }

    /// Fills a closed line with a gradient that runs down through `r`.
    pub fn flood(&mut self, s: &Shape, r: Rect, stops: &Stops) {
        let (Some(b), Some(hull)) = (self.gradient(stops), self.lines.get(&s.0).map(|m| m.value.hull)) else { return };
        let mut k = Self::key(25, 0, &[r.y, r.h]);
        k.add(s.0);
        k.add(b);
        self.note(Act::Fill(Which::Line(s.0), 0.1 / self.scale, Paint::Along(b, [r.x, r.y, r.x, r.bottom()])), hull, k);
    }

    fn build(&self, ops: &[Op]) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.factory.cast::<ID2D1Factory>()?.CreatePathGeometry()?;
            let s = g.Open()?;
            s.SetFillMode(D2D1_FILL_MODE_WINDING);
            let mut open = false;
            let (mut pen, mut last) = (v2(0.0, 0.0), v2(0.0, 0.0));
            for op in ops {
                if let Op::Move(p) | Op::Line(p) | Op::Cubic(_, _, p) = *op {
                    last = std::mem::replace(&mut pen, p);
                }
                match *op {
                    Op::Move(p) => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        s.BeginFigure(at(p.x, p.y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Op::Line(p) => s.AddLine(at(p.x, p.y)),
                    // Wine bends curves a little too far out, which shows as notches where they meet a straight side.
                    Op::Cubic(a, b, c) if wine() => (1..=16).for_each(|i| {
                        let t = i as f32 / 16.0;
                        let u = 1.0 - t;
                        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        s.AddLine(at(k0 * last.x + k1 * a.x + k2 * b.x + k3 * c.x, k0 * last.y + k1 * a.y + k2 * b.y + k3 * c.y));
                    }),
                    Op::Cubic(a, b, c) => s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: at(a.x, a.y), point2: at(b.x, b.y), point3: at(c.x, c.y) }),
                    Op::Close => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        open = false;
                    }
                }
            }
            if open {
                s.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            s.Close()?;
            Ok(g)
        }
    }

    // ── squircles, the shape everything here is made of ──

    fn squircle(&mut self, w: f32, h: f32, r: f32) -> Option<(u32, u32, u32)> {
        let q = |v: f32| (v * 4.0).round() as u32;
        let key = (q(w), q(h), q(r));
        if let Some(c) = self.squircles.get_mut(&key) {
            c.seen = self.frame;
            return Some(key);
        }
        let path = self.build(&Builder::squircle(rect(0.0, 0.0, w, h), r).0).ok()?;
        self.squircles.insert(key, Cached { value: Mesh { path, fill: None, strokes: vec![], used: 0, hull: rect(0.0, 0.0, w, h) }, seen: self.frame });
        Some(key)
    }
    fn fill_squircle(&mut self, g: (u32, u32, u32), r: Rect, paint: Paint, mut key: Quick) {
        let s = self.st;
        self.shift(r.x, r.y);
        (g.0 as u64, g.1 as u64, g.2 as u64).hash(&mut key);
        self.note(Act::Fill(Which::Squircle(g), 0.08 / self.scale, paint), rect(0.0, 0.0, r.w, r.h), key);
        self.st = s;
    }

    /// Solid squircle.
    pub fn slab(&mut self, r: Rect, radius: f32, c: Color) {
        if self.nothing(c) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        self.fill_squircle(g, r, Paint::Ink(c), Self::key(9, c, &[]));
    }
    pub fn slab_edge(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        if self.nothing(c) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        let s = self.st;
        self.shift(r.x, r.y);
        let mut k = Self::key(10, c, &[width]);
        g.hash(&mut k);
        self.note(Act::Stroke(Which::Squircle(g), 0.08 / self.scale, width, false, Paint::Ink(c)), rect(0.0, 0.0, r.w, r.h).inset(-width), k);
        self.restore(s);
    }
    /// Frosted panel: a translucent sheen and a bright rim, both running from the top left to the bottom right.
    pub fn glass(&mut self, r: Rect, radius: f32, fill: &Stops, rim: &Stops) {
        if self.st.alpha < 0.004 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        let (Some(fill), Some(rim)) = (self.gradient(fill), self.gradient(rim)) else { return };
        let along = [0.0, 0.0, r.w, r.h];
        let mut k = Self::key(11, 0, &along);
        k.add(fill);
        self.fill_squircle(g, r, Paint::Along(fill, along), k);
        let s = self.st;
        self.shift(r.x, r.y);
        let mut k = Self::key(12, 0, &along);
        k.add(rim);
        g.hash(&mut k);
        self.note(Act::Stroke(Which::Squircle(g), 0.08 / self.scale, 1.0, false, Paint::Along(rim, along)), rect(0.0, 0.0, r.w, r.h).inset(-1.0), k);
        self.restore(s);
    }

    /// Light under the pointer, held inside a squircle. `x, y` count from its corner.
    pub fn spotlight(&mut self, r: Rect, radius: f32, (x, y, reach): (f32, f32, f32), c: Color, strength: f32) {
        let light = [(0.0, c), (0.5, fade(c, 0.38)), (1.0, fade(c, 0.0))];
        let (Some(g), Some(b)) = (self.squircle(r.w, r.h, radius), self.round_light(&light)) else { return };
        let v = [x, y, reach, strength];
        let mut k = Self::key(13, 0, &v);
        k.add(b);
        self.fill_squircle(g, r, Paint::Light(b, v), k);
    }

    fn round_light(&mut self, stops: &Stops) -> Option<u64> {
        let key = stops_key(stops);
        if !self.radial.contains_key(&key) {
            let c = self.collection(stops).ok()?;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { radiusX: 1.0, radiusY: 1.0, ..Default::default() };
            let b = unsafe { self.dc.CreateRadialGradientBrush(&props, None, &c).ok()? };
            self.radial.insert(key, Cached { value: b, seen: 0 });
        }
        self.radial.get_mut(&key)?.seen = self.frame;
        Some(key)
    }

    fn collection(&self, stops: &Stops) -> Result<ID2D1GradientStopCollection> {
        // Wine, which development uses, forgets to multiply the colours of a gradient by their alpha. Windows does it.
        let wine = wine();
        let color = |c: Color| {
            let mut v = d2d(c, 1.0);
            if wine {
                (v.r, v.g, v.b) = (v.r * v.a, v.g * v.a, v.b * v.a);
            }
            v
        };
        let gs: Vec<_> = stops.iter().map(|&(p, c)| D2D1_GRADIENT_STOP { position: p, color: color(c) }).collect();
        unsafe { self.dc.cast::<ID2D1RenderTarget>()?.CreateGradientStopCollection(&gs, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
    }

    fn gradient(&mut self, stops: &Stops) -> Option<u64> {
        let key = stops_key(stops);
        if !self.linear.contains_key(&key) {
            let c = self.collection(stops).ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default();
            let b = unsafe { self.dc.CreateLinearGradientBrush(&props, None, &c).ok()? };
            self.linear.insert(key, Cached { value: b, seen: 0 });
        }
        self.linear.get_mut(&key)?.seen = self.frame;
        Some(key)
    }

    pub fn fill_down(&mut self, r: Rect, stops: &Stops) {
        let Some(b) = self.gradient(stops) else { return };
        let mut k = Self::key(14, 0, &[r.x, r.y, r.w, r.h]);
        k.add(b);
        self.note(Act::Box(r, Paint::Along(b, [r.x, r.y, r.x, r.bottom()])), r, k);
    }

    /// A round light that fades to nothing.
    pub fn glow(&mut self, x: f32, y: f32, radius: f32, stops: &Stops) {
        let Some(b) = self.round_light(stops) else { return };
        let mut k = Self::key(15, 0, &[x, y, radius]);
        k.add(b);
        let r = rect(x - radius, y - radius, 2.0 * radius, 2.0 * radius);
        self.note(Act::Box(r, Paint::Light(b, [x, y, radius, 1.0])), r, k);
    }

    /// Barely visible noise over the lights. Eight bits per channel would otherwise show as bands in the dark theme.
    pub fn grain(&mut self) {
        self.note(Act::Grain, rect(0.0, 0.0, self.width(), self.height()), Self::key(16, 0, &[]));
    }

    fn make_grain(&self) -> Result<ID2D1BitmapBrush> {
        const N: u32 = 128;
        let mut seed = 0x2545_F491u32;
        let px: Vec<u32> = (0..N * N)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                // Premultiplied: white or black at an alpha of one or two steps.
                let a = 1 + (seed >> 9) % 3;
                if seed & 1 == 0 { a << 24 } else { a * 0x0101_0101 }
            })
            .collect();
        let bmp = self.upload(N, N, &px)?;
        unsafe {
            self.dc.cast::<ID2D1RenderTarget>()?.CreateBitmapBrush(
                &bmp,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                }),
                None,
            )
        }
    }

    // ── shadows ──

    /// Soft shadow of a rounded box. The blurred picture is made once per shape and stretched through its flat middle.
    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, dy: f32, c: Color) {
        if self.nothing(c) || r.w < 2.0 || r.h < 2.0 || blur < 0.5 {
            return;
        }
        let s = self.scale;
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
        let m = radius.max(blur) + blur;
        // Inner size of the picture; anything longer is stretched.
        let (iw, ih) = (r.w.min(2.0 * m + 2.0), r.h.min(2.0 * m + 2.0));
        let px = |v: f32| (v * s).round().max(1.0) as u32;
        let (pw, ph, pr, pb) = (px(iw), px(ih), px(radius), px(blur));
        let key = (pw, ph, pr, pb, c & 0xFF_FFFF);
        if !self.shadows.contains_key(&key) {
            let (w, h, data) = blurred(pw, ph, pr as f32, pb, c & 0xFF_FFFF);
            let Ok(b) = self.upload(w, h, &data) else { return };
            self.shadows.insert(key, Cached { value: b, seen: 0 });
        }
        let e = self.shadows.get_mut(&key).unwrap();
        e.seen = self.frame;
        let bmp = e.value.clone();
        let pad = pb as f32 / s;
        let (bw, bh) = ((pw + 2 * pb) as f32, (ph + 2 * pb) as f32);
        let (dw, dh) = (r.w + 2.0 * pad, r.h + 2.0 * pad);
        let (ox, oy) = (r.x - pad, r.y - pad + dy);
        let cut = |dest: f32, src: f32| -> ([f32; 4], [f32; 4], usize) {
            let half = src / 2.0;
            if dest * s <= src + 1.0 {
                ([0.0, dest, 0.0, 0.0], [0.0, src, 0.0, 0.0], 1)
            } else {
                let k = (half - 1.0) / s;
                ([0.0, k, dest - k, dest], [0.0, half - 1.0, half + 1.0, src], 3)
            }
        };
        let (dx, sx, nx) = cut(dw, bw);
        let (dyy, sy, ny) = cut(dh, bh);
        let (a, b) = (ox, oy);
        let soft = Soft { picture: bmp, from: (dx.map(|v| v + a), sx, nx), to: (dyy.map(|v| v + b), sy, ny) };
        let mut k = Self::key(17, c, &[ox, oy, dw, dh]);
        key.hash(&mut k);
        self.note(Act::Shadow(Box::new(soft), (c >> 24) as f32 / 255.0), rect(ox, oy, dw, dh), k);
    }

    // ── pictures ──

    /// Premultiplied BGRA pixels to a picture on the graphics card.
    pub fn upload(&self, w: u32, h: u32, px: &[u32]) -> Result<ID2D1Bitmap1> {
        assert!(px.len() >= (w * h) as usize);
        let props = bitmap_props(D2D1_BITMAP_OPTIONS_NONE, D2D1_ALPHA_MODE_PREMULTIPLIED);
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as _), w * 4, &props) }
    }
    pub fn image(&mut self, b: &ID2D1Bitmap1, r: Rect) {
        let mut k = Self::key(18, 0, &[r.x, r.y, r.w, r.h]);
        k.add(b.as_raw() as u64);
        self.note(Act::Picture(b.clone(), r), r, k);
    }

    // ── icons ──

    /// Strokes a line icon drawn on a 24 by 24 grid.
    pub fn glyph(&mut self, data: &'static str, x: f32, y: f32, size: f32, c: Color, weight: f32) {
        if self.nothing(c) || !self.know_glyph(data) {
            return;
        }
        let k = size / 24.0;
        let s = self.st;
        self.shift(x, y);
        self.zoom(k, 0.0, 0.0);
        if wine() {
            self.pieces(&Builder::svg(data).0, weight / k, c);
        } else {
            let id = data.as_ptr() as usize;
            let mut key = Self::key(19, c, &[weight]);
            key.add(id as u64);
            self.note(Act::Stroke(Which::Glyph(id), 0.08 / self.scale / k, weight / k, true, Paint::Ink(c)), rect(0.0, 0.0, 24.0, 24.0).inset(-weight / k), key);
        }
        self.restore(s);
    }
    pub fn glyph_filled(&mut self, data: &'static str, x: f32, y: f32, size: f32, c: Color) {
        if self.nothing(c) || !self.know_glyph(data) {
            return;
        }
        let s = self.st;
        self.shift(x, y);
        self.zoom(size / 24.0, 0.0, 0.0);
        let id = data.as_ptr() as usize;
        let mut key = Self::key(21, c, &[]);
        key.add(id as u64);
        // One mesh for all sizes, fine enough for a large one.
        self.note(Act::Fill(Which::Glyph(id), 0.03 / self.scale, Paint::Ink(c)), rect(0.0, 0.0, 24.0, 24.0), key);
        self.restore(s);
    }
    fn know_glyph(&mut self, data: &'static str) -> bool {
        let key = data.as_ptr() as usize;
        if !self.glyphs.contains_key(&key) {
            let Ok(path) = self.build(&Builder::svg(data).0) else { return false };
            self.glyphs.insert(key, Mesh { path, fill: None, strokes: vec![], used: 0, hull: rect(0.0, 0.0, 24.0, 24.0) });
        }
        true
    }

    // ── text ──

    fn format(&mut self, t: Type) -> Option<IDWriteTextFormat> {
        if let Some((_, f)) = self.formats.iter().find(|(k, _)| *k == t) {
            return Some(f.clone());
        }
        let f = unsafe {
            self.dw
                .CreateTextFormat(
                    FAMILY, &self.fonts, DWRITE_FONT_WEIGHT(t.weight as i32), DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL, t.size, w!("en-us"),
                )
                .ok()?
        };
        self.formats.push((t, f.clone()));
        Some(f)
    }

    /// Lays out text once and remembers it. `max` cuts with an ellipsis, or breaks lines when `wrap` is set.
    fn layout(&mut self, text: &str, t: Type, max: f32, wrap: bool) -> Option<(IDWriteTextLayout, f32, f32)> {
        let q = if max.is_finite() { (max * 2.0) as u32 } else { u32::MAX };
        let key = hash(|h| {
            text.hash(h);
            (t.size.to_bits(), t.weight, q, wrap).hash(h);
        });
        if let Some(e) = self.texts.get_mut(&key) {
            e.seen = self.frame;
            return Some((e.layout.clone(), e.w, e.h));
        }
        let format = self.format(t)?;
        let utf: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let limit = if max.is_finite() { max.max(1.0) } else { 100_000.0 };
            let layout = self.dw.CreateTextLayout(&utf, &format, limit, 10_000.0).ok()?;
            if t.tracking != 0.0
                && let Ok(l1) = layout.cast::<IDWriteTextLayout1>()
            {
                let _ = l1.SetCharacterSpacing(0.0, t.tracking * t.size, 0.0, DWRITE_TEXT_RANGE { startPosition: 0, length: utf.len() as u32 });
            }
            if !wrap {
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if max.is_finite()
                    && let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&layout)
                {
                    let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                    let _ = layout.SetTrimming(&trim, &sign);
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let e = TextEntry { layout: layout.clone(), w: m.widthIncludingTrailingWhitespace.min(limit), h: m.height, seen: self.frame };
            let (w, h) = (e.w, e.h);
            self.texts.insert(key, e);
            Some((layout, w, h))
        }
    }

    pub fn measure(&mut self, text: &str, t: Type) -> (f32, f32) {
        self.layout(text, t, f32::INFINITY, false).map_or((0.0, 0.0), |l| (l.1, l.2))
    }

    /// `w` and `h` are what the text covers, `size` that of its letters, which may reach a little further.
    fn put(&mut self, l: IDWriteTextLayout, r: Rect, size: f32, (x, y): (f32, f32), c: Color) {
        if self.nothing(c) {
            return;
        }
        let mut k = Self::key(22 + self.moving as u64, c, &[x, y]);
        k.add(l.as_raw() as u64);
        let moving = self.moving;
        self.note(Act::Text(l, x, y, c, moving), r.inset(-size * 0.25), k);
    }

    /// One line at `x, y` (its top left). Returns the width.
    pub fn text(&mut self, text: &str, t: Type, x: f32, y: f32, c: Color) -> f32 {
        let Some((l, w, h)) = self.layout(text, t, f32::INFINITY, false) else { return 0.0 };
        self.put(l, rect(x, y, w, h), t.size, (x, y), c);
        w
    }
    /// One line, centred from top to bottom in `r` and cut to its width.
    pub fn label(&mut self, text: &str, t: Type, r: Rect, align: Align, c: Color) -> f32 {
        let Some((l, w, h)) = self.layout(text, t, r.w.max(1.0), false) else { return 0.0 };
        let x = match align {
            Align::Left => r.x,
            Align::Center => r.x + (r.w - w) / 2.0,
            Align::Right => r.right() - w,
        };
        let y = r.y + (r.h - h) / 2.0;
        self.put(l, rect(x, y, w, h), t.size, (x, y), c);
        w
    }
    /// Several lines from `x, y`, no wider than `max`. Returns the height.
    pub fn paragraph(&mut self, text: &str, t: Type, x: f32, y: f32, max: f32, center: bool, c: Color) -> f32 {
        let Some((l, _, h)) = self.layout(text, t, max, true) else { return 0.0 };
        unsafe {
            let _ = l.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING });
        }
        self.put(l, rect(x, y, max, h), t.size, (x, y), c);
        h
    }

    // ── the picture of the last frame, for the theme change ──

    /// Keeps the frame just drawn. Call between `end` and `present`.
    pub fn keep(&mut self) {
        self.snapshot = self.flat(D2D1_BITMAP_OPTIONS_TARGET).ok();
        self.stale = 2;
    }
    pub fn forget(&mut self) {
        self.snapshot = None;
    }
    /// The last frame together with what the compositor shows behind it, as one picture.
    fn flat(&mut self, options: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let to = self.blank(options)?;
        let (now, st) = (std::mem::take(&mut self.now), self.st);
        let cards = (std::mem::take(&mut self.cards), std::mem::take(&mut self.sheets), std::mem::take(&mut self.orbs));
        self.begin();
        if self.stage.is_some() {
            self.write_scene();
        }
        let (behind, front) = (std::mem::replace(&mut self.now, now), std::mem::take(&mut self.was));
        let all = [0, 0, self.size.0 as i32, self.size.1 as i32];
        unsafe {
            self.dc.SetTarget(&to);
            self.dc.BeginDraw();
            self.paint(&behind, all, true);
            cards.1.iter().for_each(|f| self.paint(f, all, true));
            self.paint(&front, all, true);
            let done = self.dc.EndDraw(None, None);
            match &self.target {
                Some(t) => self.dc.SetTarget(t),
                None => self.dc.SetTarget(None),
            }
            (self.cards, self.sheets, self.orbs) = cards;
            (self.was, self.st) = (front, st);
            done.map(|_| to)
        }
    }
    /// Draws the kept frame everywhere except inside a circle.
    pub fn kept_around(&mut self, x: f32, y: f32, radius: f32) {
        if self.snapshot.is_some() {
            self.note(Act::Around(x, y, radius), rect(0.0, 0.0, self.width(), self.height()), Self::key(24, 0, &[x, y, radius]));
        }
    }
    fn kept(&self, x: f32, y: f32, radius: f32) -> Result<()> {
        let Some(b) = &self.snapshot else { return Ok(()) };
        unsafe {
            let all = boxed(rect(0.0, 0.0, self.width(), self.height()));
            let f: ID2D1Factory = self.factory.cast()?;
            let hole = f.CreateEllipseGeometry(&D2D1_ELLIPSE { point: at(x, y), radiusX: radius, radiusY: radius })?;
            let parts = [Some(f.CreateRectangleGeometry(&all)?.cast::<ID2D1Geometry>()?), Some(hole.cast::<ID2D1Geometry>()?)];
            let g = f.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &parts)?;
            let brush = self.dc.cast::<ID2D1RenderTarget>()?.CreateBitmapBrush(b, None, None)?;
            let k = 1.0 / self.scale;
            brush.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: 0.0, M32: 0.0 });
            self.dc.PushAxisAlignedClip(&all, D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.FillGeometry(&g, &brush, None);
            self.dc.PopAxisAlignedClip();
        }
        Ok(())
    }

    /// The frame just drawn as BGRA rows.
    #[cfg(feature = "dev")]
    pub fn read_back(&mut self) -> Result<(u32, u32, Vec<u8>)> {
        let (w, h) = self.size;
        let b = self.blank(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
        unsafe {
            let from = self.flat(D2D1_BITMAP_OPTIONS_TARGET)?;
            b.CopyFromBitmap(None, &from, None)?;
            let map = b.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), w as usize * 4));
            }
            b.Unmap()?;
            Ok((w, h, out))
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        if let Some(h) = self.latency {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

fn bitmap_props(options: D2D1_BITMAP_OPTIONS, alpha: D2D1_ALPHA_MODE) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: ManuallyDrop::new(None),
    }
}

/// What a path covers.
fn hull(ops: &[Op]) -> Rect {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut see = |p: &V2| b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    for o in ops {
        match o {
            Op::Move(p) | Op::Line(p) => see(p),
            Op::Cubic(p, q, r) => [p, q, r].into_iter().for_each(&mut see),
            Op::Close => {}
        }
    }
    rect(b[0], b[1], (b[2] - b[0]).max(0.0), (b[3] - b[1]).max(0.0))
}
/// The liquid of an orb as a shape that ends at the glass.
fn filled(o: &Orb, i: usize) -> Vec<Op> {
    let top = |x: f32| {
        let y = o.y + o.r - 2.0 * o.r * o.level + wave(x / 2.0 + 0.3, i) * 2.0 * o.r;
        let side = o.r * (1.0 - x * x).max(0.0).sqrt();
        (y.clamp(o.y - side, o.y + side), o.y + side)
    };
    let xs: Vec<f32> = (0..=64).map(|n| (n as f32 / 32.0 - 1.0) * 0.9999).collect();
    let up = xs.iter().map(|x| v2(o.x + x * o.r, top(*x).0));
    let down = xs.iter().rev().map(|x| v2(o.x + x * o.r, top(*x).1));
    up.chain(down).enumerate().map(|(n, p)| if n == 0 { Op::Move(p) } else { Op::Line(p) }).chain([Op::Close]).collect()
}

impl Mesh {
    /// Whether it was drawn often enough to be worth keeping.
    fn stays(&mut self) -> bool {
        self.used = self.used.saturating_add(1);
        self.used > 4
    }
    fn fill<B: Param<ID2D1Brush> + Copy>(&mut self, dc: &ID2D1DeviceContext, keeper: Option<&ID2D1DeviceContext1>, fine: f32, brush: B) {
        unsafe {
            if self.stays() && self.fill.is_none() {
                self.fill = keeper.and_then(|k| k.CreateFilledGeometryRealization(&self.path, fine).ok());
            }
            match (&self.fill, keeper) {
                (Some(f), Some(k)) => k.DrawGeometryRealization(f, brush),
                _ => dc.FillGeometry(&self.path, brush, None),
            }
        }
    }
    fn stroke<B: Param<ID2D1Brush> + Copy>(&mut self, dc: &ID2D1DeviceContext, keeper: Option<&ID2D1DeviceContext1>, fine: f32, width: f32, style: Option<&ID2D1StrokeStyle>, brush: B) {
        let key = width.to_bits();
        unsafe {
            if self.stays()
                && self.strokes.len() < 8
                && !self.strokes.iter().any(|s| s.0 == key)
                && let Some(m) = keeper.and_then(|k| k.CreateStrokedGeometryRealization(&self.path, fine, width, style).ok())
            {
                self.strokes.push((key, m));
            }
            match (self.strokes.iter().find(|s| s.0 == key), keeper) {
                (Some(s), Some(k)) => k.DrawGeometryRealization(&s.1, brush),
                _ => dc.DrawGeometry(&self.path, brush, width, style),
            }
        }
    }
}

/// Everything in one picture, without the compositor.
fn plain() -> bool {
    #[cfg(feature = "dev")]
    return wine() || std::env::var_os("CLEANER_PLAIN").is_some();
    #[cfg(not(feature = "dev"))]
    false
}

/// Times the interface without the drawing. Development only.
fn dry() -> bool {
    #[cfg(feature = "dev")]
    {
        static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *D.get_or_init(|| std::env::var_os("CLEANER_DRY").is_some())
    }
    #[cfg(not(feature = "dev"))]
    false
}

/// Whether the pictures are made in Wine, whose Direct2D has a few gaps. Always false in a release build.
pub fn wine() -> bool {
    #[cfg(feature = "dev")]
    {
        static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *W.get_or_init(|| unsafe {
            use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
            GetModuleHandleW(w!("ntdll.dll")).is_ok_and(|n| GetProcAddress(n, windows::core::s!("wine_get_version")).is_some())
        })
    }
    #[cfg(not(feature = "dev"))]
    false
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn pcw(v: &[u16]) -> PCWSTR {
    PCWSTR(v.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fonts_go_by_the_name_that_is_asked_for() {
        let name: Vec<u8> = unsafe { FAMILY.as_wide() }.iter().flat_map(|c| c.to_be_bytes()).collect();
        for data in [REGULAR, MEDIUM] {
            assert!(data.windows(name.len()).any(|w| w == name));
        }
    }
}
