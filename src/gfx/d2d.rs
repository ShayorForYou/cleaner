//! Direct3D 11 swap chain, Direct2D painter, DirectWrite text, and the caches that keep a frame from allocating.
//!
//! Two things are avoided on purpose because they cost whole-screen passes: Direct2D layers and blur effects.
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

use super::*;

fn d2d(c: Color, alpha: f32) -> D2D1_COLOR_F {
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
    texts: HashMap<u64, TextEntry>,
    squircles: HashMap<(u32, u32, u32), Cached<Mesh>>,
    glyphs: HashMap<usize, Mesh>,
    lines: HashMap<u64, Cached<Mesh>>,
    /// The part of Direct2D that keeps triangles. Missing before Windows 8.1.
    keeper: Option<ID2D1DeviceContext1>,
    shadows: HashMap<(u32, u32, u32, u32, u32), Cached<ID2D1Bitmap1>>,
    linear: HashMap<u64, Cached<ID2D1LinearGradientBrush>>,
    radial: HashMap<u64, Cached<ID2D1RadialGradientBrush>>,
    grain: Option<ID2D1BitmapBrush>,
    snapshot: Option<ID2D1Bitmap1>,
    frame: u64,
    pub scale: f32,
    st: State,
    /// Text keeps its exact position while things move, and snaps to whole pixels when they rest.
    pub moving: bool,
}

fn hash(f: impl FnOnce(&mut std::hash::DefaultHasher)) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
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
            // Real graphics hardware first; WARP keeps the app working in virtual machines and remote sessions.
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                last = D3D11CreateDevice(
                    None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3]),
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
            let dc = factory.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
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
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let mut latency = None;
            let swap = if cfg!(feature = "dev") && std::env::var_os("CLEANER_OFFSCREEN").is_some() {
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
                formats: Vec::new(), texts: HashMap::new(), squircles: HashMap::new(), glyphs: HashMap::new(), lines: HashMap::new(),
                shadows: HashMap::new(), linear: HashMap::new(), radial: HashMap::new(), grain: None, snapshot: None,
                frame: 0, scale, st: State { m: Matrix3x2::identity(), alpha: 1.0 }, moving: false,
            };
            p.grain = p.make_grain().ok();
            p.bind()?;
            Ok(p)
        }
    }

    fn bind(&mut self) -> Result<()> {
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
        if let Some(h) = self.latency {
            unsafe { WaitForSingleObjectEx(h, 100, true) };
        }
    }

    pub fn begin(&mut self) {
        self.frame += 1;
        self.st = State { m: Matrix3x2 { M11: self.scale, M12: 0.0, M21: 0.0, M22: self.scale, M31: 0.0, M32: 0.0 }, alpha: 1.0 };
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&self.st.m);
        }
    }

    pub fn end(&mut self) -> Result<()> {
        unsafe { self.dc.EndDraw(None, None)? };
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

    /// Shows the frame. Returns false when the window is covered and drawing is pointless.
    /// `every` is the number of refreshes of the display it stays.
    pub fn present(&self, every: u32) -> Result<bool> {
        let Some(swap) = &self.swap else {
            unsafe { self.d3dc.Flush() };
            std::thread::sleep(std::time::Duration::from_millis(16 * every as u64));
            return Ok(true);
        };
        let hr = unsafe { swap.Present(every, DXGI_PRESENT(0)) };
        hr.ok()?;
        Ok(hr != DXGI_STATUS_OCCLUDED)
    }
    /// Whether the window is still covered. Asks without drawing anything.
    pub fn covered(&self) -> bool {
        self.swap.as_ref().is_some_and(|s| unsafe { s.Present(0, DXGI_PRESENT_TEST) } == DXGI_STATUS_OCCLUDED)
    }
    /// Lets go of graphics memory that can be made again, while the window is minimised.
    pub fn trim(&mut self) {
        self.shadows.clear();
        self.texts.clear();
        unsafe {
            if let Ok(d) = self.dc.GetDevice() {
                d.ClearResources(0);
            }
            self.d3dc.ClearState();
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
        unsafe { self.dc.SetTransform(&s.m) };
    }
    fn set(&mut self, m: Matrix3x2) {
        self.st.m = m;
        unsafe { self.dc.SetTransform(&m) };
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
        unsafe { self.dc.PushAxisAlignedClip(&boxed(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
    pub fn unclip(&mut self) {
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    // ── flat shapes ──

    fn ink(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.solid.SetColor(&d2d(c, self.st.alpha)) };
        &self.solid
    }
    fn nothing(&self, c: Color) -> bool {
        (c >> 24) as f32 * self.st.alpha < 0.5 || dry()
    }
    pub fn fill(&self, r: Rect, c: Color) {
        if !self.nothing(c) {
            unsafe { self.dc.FillRectangle(&boxed(r), self.ink(c)) };
        }
    }
    pub fn bar(&self, r: Rect, radius: f32, c: Color) {
        if !self.nothing(c) {
            let rr = D2D1_ROUNDED_RECT { rect: boxed(r), radiusX: radius, radiusY: radius };
            unsafe { self.dc.FillRoundedRectangle(&rr, self.ink(c)) };
        }
    }
    pub fn bar_edge(&self, r: Rect, radius: f32, width: f32, c: Color) {
        if !self.nothing(c) {
            let rr = D2D1_ROUNDED_RECT { rect: boxed(r), radiusX: radius, radiusY: radius };
            unsafe { self.dc.DrawRoundedRectangle(&rr, self.ink(c), width, None) };
        }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Color) {
        if !self.nothing(c) && r > 0.0 {
            unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: at(x, y), radiusX: r, radiusY: r }, self.ink(c)) };
        }
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, width: f32, c: Color) {
        if !self.nothing(c) && r > 0.0 {
            unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: at(x, y), radiusX: r, radiusY: r }, self.ink(c), width, None) };
        }
    }
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        if wine() {
            let mut b = Builder::new();
            b.to(x0, y0).line(x1, y1);
            return self.pieces(&b.0, width, c);
        }
        if !self.nothing(c) {
            unsafe { self.dc.DrawLine(at(x0, y0), at(x1, y1), self.ink(c), width, &self.round) };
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
            self.lines.insert(key, Cached { value: Mesh { path, fill: None, strokes: vec![], used: 0 }, seen: self.frame });
        }
        Some(Shape(key, if wine() { b.0.clone() } else { vec![] }))
    }
    /// Wine does not know round ends and joins and loses short lines, so strokes are put together from pieces there.
    fn pieces(&self, ops: &[Op], width: f32, c: Color) {
        if self.nothing(c) {
            return;
        }
        let (mut last, mut first) = (v2(0.0, 0.0), v2(0.0, 0.0));
        let segment = |a: V2, b: V2| {
            let d = (b.x - a.x).hypot(b.y - a.y).max(1e-4);
            let (nx, ny) = (-(b.y - a.y) / d * width / 2.0, (b.x - a.x) / d * width / 2.0);
            let q = [Op::Move(v2(a.x + nx, a.y + ny)), Op::Line(v2(b.x + nx, b.y + ny)), Op::Line(v2(b.x - nx, b.y - ny)), Op::Line(v2(a.x - nx, a.y - ny)), Op::Close];
            if let Ok(g) = self.build(&q) {
                unsafe { self.dc.FillGeometry(&g, self.ink(c), None) };
            }
            self.dot(b.x, b.y, width / 2.0, c);
        };
        for op in ops {
            match *op {
                Op::Move(p) => {
                    (first, last) = (p, p);
                    self.dot(p.x, p.y, width / 2.0, c);
                }
                Op::Line(p) => {
                    segment(last, p);
                    last = p;
                }
                Op::Cubic(a, b, p) => {
                    let s = last;
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let f = |s: f32, a: f32, b: f32, c: f32| u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * c;
                        let q = v2(f(s.x, a.x, b.x, p.x), f(s.y, a.y, b.y, p.y));
                        segment(last, q);
                        last = q;
                    }
                }
                Op::Close => segment(last, first),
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
        let ink = self.ink(c).clone();
        if let Some(m) = self.lines.get_mut(&s.0) {
            m.value.stroke(&self.dc, self.keeper.as_ref(), 0.08 / self.scale, width, Some(&self.round), &ink);
        }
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
        self.squircles.insert(key, Cached { value: Mesh { path, fill: None, strokes: vec![], used: 0 }, seen: self.frame });
        Some(key)
    }
    fn fill_squircle<B: Param<ID2D1Brush> + Copy>(&mut self, key: (u32, u32, u32), brush: B) {
        let fine = 0.08 / self.scale;
        if let Some(m) = self.squircles.get_mut(&key) {
            m.value.fill(&self.dc, self.keeper.as_ref(), fine, brush);
        }
    }

    /// Solid squircle.
    pub fn slab(&mut self, r: Rect, radius: f32, c: Color) {
        if self.nothing(c) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        let s = self.st;
        self.shift(r.x, r.y);
        let ink = self.ink(c).clone();
        self.fill_squircle(g, &ink);
        self.restore(s);
    }
    pub fn slab_edge(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        if self.nothing(c) || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        let s = self.st;
        self.shift(r.x, r.y);
        if let Some(m) = self.squircles.get(&g) {
            unsafe { self.dc.DrawGeometry(&m.value.path, self.ink(c), width, None) };
        }
        self.restore(s);
    }
    /// Frosted panel: a translucent sheen and a bright rim, both running from the top left to the bottom right.
    pub fn glass(&mut self, r: Rect, radius: f32, fill: &Stops, rim: &Stops) {
        if self.st.alpha < 0.004 || r.w <= 0.0 || r.h <= 0.0 || dry() {
            return;
        }
        let Some(g) = self.squircle(r.w, r.h, radius) else { return };
        let (Some(fill), Some(rim)) = (self.gradient(fill, 0.0, 0.0, r.w, r.h), self.gradient(rim, 0.0, 0.0, r.w, r.h)) else { return };
        let s = self.st;
        self.shift(r.x, r.y);
        self.fill_squircle(g, &fill);
        if let Some(m) = self.squircles.get_mut(&g) {
            m.value.stroke(&self.dc, self.keeper.as_ref(), 0.08 / self.scale, 1.0, None, &rim);
        }
        self.restore(s);
    }

    /// Light under the pointer, held inside a squircle. `x, y` count from its corner.
    pub fn spotlight(&mut self, r: Rect, radius: f32, x: f32, y: f32, reach: f32, strength: f32) {
        const LIGHT: [(f32, Color); 3] = [(0.0, 0xFFFFFFFF), (0.5, 0x60FFFFFF), (1.0, 0x00FFFFFF)];
        if dry() {
            return;
        }
        let (Some(g), Some(b)) = (self.squircle(r.w, r.h, radius), self.round_light(&LIGHT)) else { return };
        let s = self.st;
        self.shift(r.x, r.y);
        unsafe {
            b.SetCenter(at(x, y));
            b.SetRadiusX(reach);
            b.SetRadiusY(reach);
            b.SetOpacity(self.st.alpha * strength);
        }
        self.fill_squircle(g, &b);
        self.restore(s);
    }

    fn round_light(&mut self, stops: &Stops) -> Option<ID2D1RadialGradientBrush> {
        let key = stops_key(stops);
        if !self.radial.contains_key(&key) {
            let c = self.collection(stops).ok()?;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { radiusX: 1.0, radiusY: 1.0, ..Default::default() };
            let b = unsafe { self.dc.CreateRadialGradientBrush(&props, None, &c).ok()? };
            self.radial.insert(key, Cached { value: b, seen: 0 });
        }
        let e = self.radial.get_mut(&key)?;
        e.seen = self.frame;
        Some(e.value.clone())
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

    fn gradient(&mut self, stops: &Stops, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<ID2D1LinearGradientBrush> {
        let key = stops_key(stops);
        if !self.linear.contains_key(&key) {
            let c = self.collection(stops).ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default();
            let b = unsafe { self.dc.CreateLinearGradientBrush(&props, None, &c).ok()? };
            self.linear.insert(key, Cached { value: b, seen: 0 });
        }
        let e = self.linear.get_mut(&key)?;
        e.seen = self.frame;
        unsafe {
            e.value.SetStartPoint(at(x0, y0));
            e.value.SetEndPoint(at(x1, y1));
            e.value.SetOpacity(self.st.alpha);
        }
        Some(e.value.clone())
    }

    pub fn fill_down(&mut self, r: Rect, stops: &Stops) {
        if let Some(b) = self.gradient(stops, r.x, r.y, r.x, r.bottom()).filter(|_| !dry()) {
            unsafe { self.dc.FillRectangle(&boxed(r), &b) };
        }
    }

    /// A round light that fades to nothing.
    pub fn glow(&mut self, x: f32, y: f32, radius: f32, stops: &Stops) {
        let Some(brush) = self.round_light(stops) else { return };
        unsafe {
            brush.SetCenter(at(x, y));
            brush.SetRadiusX(radius);
            brush.SetRadiusY(radius);
            brush.SetOpacity(self.st.alpha);
            let (l, t) = ((x - radius).max(0.0), (y - radius).max(0.0));
            let (r, b) = ((x + radius).min(self.width()), (y + radius).min(self.height()));
            if r > l && b > t && !dry() {
                self.dc.FillRectangle(&D2D_RECT_F { left: l, top: t, right: r, bottom: b }, &brush);
            }
        }
    }

    /// Barely visible noise over the lights. Eight bits per channel would otherwise show as bands in the dark theme.
    pub fn grain(&self) {
        if let Some(b) = self.grain.as_ref().filter(|_| !dry()) {
            unsafe {
                b.SetOpacity(self.st.alpha);
                self.dc.SetTransform(&Matrix3x2::identity());
                let all = D2D_RECT_F { left: 0.0, top: 0.0, right: self.size.0 as f32, bottom: self.size.1 as f32 };
                self.dc.FillRectangle(&all, b);
                self.dc.SetTransform(&self.st.m);
            }
        }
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
        let opacity = (c >> 24) as f32 / 255.0 * self.st.alpha;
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
        unsafe {
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for j in 0..ny {
                for i in 0..nx {
                    let d = D2D_RECT_F { left: ox + dx[i], top: oy + dyy[j], right: ox + dx[i + 1], bottom: oy + dyy[j + 1] };
                    let f = D2D_RECT_F { left: sx[i], top: sy[j], right: sx[i + 1], bottom: sy[j + 1] };
                    self.dc.cast::<ID2D1RenderTarget>().unwrap().DrawBitmap(&bmp, Some(&d), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&f));
                }
            }
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    // ── pictures ──

    /// Premultiplied BGRA pixels to a picture on the graphics card.
    pub fn upload(&self, w: u32, h: u32, px: &[u32]) -> Result<ID2D1Bitmap1> {
        assert!(px.len() >= (w * h) as usize);
        let props = bitmap_props(D2D1_BITMAP_OPTIONS_NONE, D2D1_ALPHA_MODE_PREMULTIPLIED);
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as _), w * 4, &props) }
    }
    pub fn image(&self, b: &ID2D1Bitmap1, r: Rect) {
        unsafe {
            if let Ok(rt) = self.dc.cast::<ID2D1RenderTarget>() {
                rt.DrawBitmap(b, Some(&boxed(r)), self.st.alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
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
            let ink = self.ink(c).clone();
            if let Some(m) = self.glyphs.get_mut(&(data.as_ptr() as usize)) {
                m.stroke(&self.dc, self.keeper.as_ref(), 0.08 / self.scale / k, weight / k, Some(&self.round), &ink);
            }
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
        let ink = self.ink(c).clone();
        if let Some(m) = self.glyphs.get_mut(&(data.as_ptr() as usize)) {
            // One mesh for all sizes, fine enough for a large one.
            m.fill(&self.dc, self.keeper.as_ref(), 0.03 / self.scale, &ink);
        }
        self.restore(s);
    }
    fn know_glyph(&mut self, data: &'static str) -> bool {
        let key = data.as_ptr() as usize;
        if !self.glyphs.contains_key(&key) {
            let Ok(path) = self.build(&Builder::svg(data).0) else { return false };
            self.glyphs.insert(key, Mesh { path, fill: None, strokes: vec![], used: 0 });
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

    fn put(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        if self.nothing(c) {
            return;
        }
        let o = if self.moving { D2D1_DRAW_TEXT_OPTIONS_NO_SNAP } else { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT };
        unsafe { self.dc.DrawTextLayout(at(x, y), l, self.ink(c), o) };
    }

    /// One line at `x, y` (its top left). Returns the width.
    pub fn text(&mut self, text: &str, t: Type, x: f32, y: f32, c: Color) -> f32 {
        let Some((l, w, _)) = self.layout(text, t, f32::INFINITY, false) else { return 0.0 };
        self.put(&l, x, y, c);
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
        self.put(&l, x, r.y + (r.h - h) / 2.0, c);
        w
    }
    /// Several lines from `x, y`, no wider than `max`. Returns the height.
    pub fn paragraph(&mut self, text: &str, t: Type, x: f32, y: f32, max: f32, center: bool, c: Color) -> f32 {
        let Some((l, _, h)) = self.layout(text, t, max, true) else { return 0.0 };
        unsafe {
            let _ = l.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING });
        }
        self.put(&l, x, y, c);
        h
    }

    // ── the picture of the last frame, for the theme change ──

    /// Keeps the frame just drawn. Call between `end` and `present`.
    pub fn keep(&mut self) {
        self.snapshot = self.blank(D2D1_BITMAP_OPTIONS_NONE).ok().filter(|b| {
            let target = self.target.as_ref();
            target.is_some_and(|t| unsafe { b.CopyFromBitmap(None, t, None) }.is_ok())
        });
    }
    pub fn forget(&mut self) {
        self.snapshot = None;
    }
    /// Draws the kept frame everywhere except inside a circle.
    pub fn kept_around(&mut self, x: f32, y: f32, radius: f32) {
        let Some(b) = &self.snapshot else { return };
        let draw = || -> Result<()> {
            unsafe {
                let (w, h) = (self.width(), self.height());
                let f: ID2D1Factory = self.factory.cast()?;
                let all = f.CreateRectangleGeometry(&boxed(rect(0.0, 0.0, w, h)))?;
                let hole = f.CreateEllipseGeometry(&D2D1_ELLIPSE { point: at(x, y), radiusX: radius, radiusY: radius })?;
                let parts = [Some(all.cast::<ID2D1Geometry>()?), Some(hole.cast::<ID2D1Geometry>()?)];
                let g = f.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &parts)?;
                let brush = self.dc.cast::<ID2D1RenderTarget>()?.CreateBitmapBrush(b, None, None)?;
                let k = 1.0 / self.scale;
                brush.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: 0.0, M32: 0.0 });
                self.dc.PushAxisAlignedClip(&boxed(rect(0.0, 0.0, w, h)), D2D1_ANTIALIAS_MODE_ALIASED);
                self.dc.FillGeometry(&g, &brush, None);
                self.dc.PopAxisAlignedClip();
            }
            Ok(())
        };
        let _ = draw();
    }

    /// The frame just drawn as BGRA rows.
    #[cfg(feature = "dev")]
    pub fn read_back(&self) -> Result<(u32, u32, Vec<u8>)> {
        let (w, h) = self.size;
        let b = self.blank(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
        unsafe {
            b.CopyFromBitmap(None, self.target.as_ref().unwrap(), None)?;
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

/// UTF-16 with a closing zero.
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
