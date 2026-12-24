//! What works in the background: a ribbon in the strip above the screen, where it covers nothing. It says what is going
//! on and how far it is; pressed, it unrolls into a list of everything that runs or waits.

use std::sync::atomic::Ordering::Relaxed;

use crate::app::{App, Page};
use crate::engine::tasks::{Kind, Task};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

#[derive(Default)]
pub struct State {
    pub open: bool,
    /// What came to its end last, and since when it says so. Negative until it is drawn.
    ended: Option<(String, f64)>,
    /// What it said last, kept while it leaves.
    last: Option<Look>,
}

impl State {
    pub fn end(&mut self, text: String) {
        self.ended = Some((text, -1.0));
    }
}

#[derive(Clone)]
struct Look {
    icon: &'static str,
    text: String,
    tail: String,
    done: bool,
}

/// Everything the list needs to know about one task.
struct Line {
    id: u64,
    icon: &'static str,
    title: String,
    note: String,
    part: Option<f32>,
    runs: bool,
    /// A clean can come back to the front.
    show: bool,
    /// Windows empties the bin in one go, and nothing can interrupt that.
    stop: bool,
}

const H: f32 = 34.0;
const LINE: f32 = 64.0;
const STAY: f64 = 4.0;
/// What the buttons at the right end of the strip take.
const CAPTION: f32 = 242.0;

fn line(t: &Task) -> Line {
    let p = &t.progress;
    let files = p.files.load(Relaxed);
    let (icon, title, note) = match t.kind {
        Kind::Clean | Kind::Quiet => (
            if t.kind == Kind::Clean { icons::SPARKLE } else { icons::CLOCK },
            if t.kind == Kind::Clean { format!("Cleaning {}", size(p.total.load(Relaxed))) } else { "Cleaning by itself".into() },
            format!("{} freed  ·  {}", size(p.bytes.load(Relaxed)), count(files, "file")),
        ),
        Kind::EmptyBin => (icons::TRASH, "Emptying the Recycle Bin".into(), "One moment".into()),
        Kind::Recycle => (icons::TRASH, format!("Removing {}", count(t.paths.len(), "file")), "To the Recycle Bin".into()),
        Kind::Index => (icons::SEARCH, "Looking around".into(), format!("{} seen", count(files, "file"))),
        Kind::Twins => match (p.done.load(Relaxed), p.total.load(Relaxed)) {
            (_, 0) => (icons::TWINS, "Comparing files".into(), "Those of the same size first".into()),
            (d, n) => (icons::TWINS, "Comparing files".into(), format!("{} of {} read", size(d), size(n))),
        },
    };
    Line {
        id: t.id,
        icon,
        title,
        note: if t.stopping() { "Stopping".into() } else if t.runs() { note } else { "Waits for its turn".into() },
        part: t.part(),
        runs: t.runs(),
        show: t.kind == Kind::Clean && t.runs(),
        stop: !t.stopping() && !(t.kind == Kind::EmptyBin && t.runs()),
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, w: f32) {
    // What a screen shows itself does not need the ribbon as well.
    let mut lines: Vec<Line> = app
        .model
        .tasks
        .all()
        .iter()
        .filter(|t| match t.kind {
            Kind::Clean => app.model.front != Some(t.id),
            Kind::Index => app.page != Page::Home,
            Kind::Twins => app.page != Page::Twins,
            _ => true,
        })
        .map(line)
        .collect();
    // What runs comes first; the first of all is what the ribbon itself tells about.
    lines.sort_by_key(|l| !l.runs);

    let mut ended = None;
    if let Some((text, since)) = &mut app.ribbon.ended {
        if *since < 0.0 {
            *since = ui.now;
        }
        let left = *since + if lines.is_empty() { STAY } else { STAY / 2.0 } - ui.now;
        if left > 0.0 {
            ended = Some(text.clone());
            ui.wake_in(left + 0.01);
        } else {
            app.ribbon.ended = None;
        }
    }
    let first = lines.first();
    let part = first.and_then(|l| l.part);
    let look = match (&ended, first) {
        (Some(t), _) => Some(Look { icon: icons::CHECK, text: t.clone(), tail: String::new(), done: true }),
        (None, Some(l)) => {
            let tail = part.map_or(String::new(), |p| format!("{:.0}%", p * 100.0));
            Some(Look { icon: l.icon, text: l.title.clone(), tail, done: false })
        }
        _ => None,
    };
    let here = look.is_some();
    if here {
        app.ribbon.last = look;
    }
    app.ribbon.open &= !lines.is_empty();
    let t = ui.spring_from(id("ribbon", 0), 0.0, if here { 1.0 } else { 0.0 }, if here { (0.74, 260.0) } else { (1.0, 320.0) });
    let o = ui.spring_from(id("ribbon open", 0), 0.0, if app.ribbon.open { 1.0 } else { 0.0 }, if app.ribbon.open { (0.8, 340.0) } else { (1.0, 620.0) });
    if t < 0.005 && !here {
        app.ribbon.last = None;
        return;
    }
    let Some(look) = app.ribbon.last.clone() else { return };
    let c = ui.c();

    if o > 0.005 {
        unrolled(app, ui, &lines, w, o);
    }

    // The ribbon
    let more = if lines.len() > 1 && !look.done { format!("+{}", lines.len() - 1) } else { String::new() };
    let mw = if more.is_empty() { 0.0 } else { ui.p.measure(&more, META).0 + 22.0 };
    let tail = if look.tail.is_empty() { 0.0 } else { 40.0 };
    let arrow = if lines.is_empty() { 0.0 } else { 22.0 };
    let tw = ui.p.measure(&look.text, META).0;
    let wish = (tw + tail + mw + arrow + 62.0).clamp(if look.done { 120.0 } else { 210.0 }, (w - CAPTION - 14.0).min(380.0));
    let pw = ui.spring(id("ribbon width", 0), wish, SOFT);
    let r = rect((w / 2.0).min(w - CAPTION - pw / 2.0).max(14.0 + pw / 2.0) - pw / 2.0, 6.0 - 48.0 * (1.0 - t), pw, H);
    let k = id("ribbon body", 0);
    let p = ui.press(k, r, H / 2.0, 0.97);
    ui.tile(r, radius::PILL, c.tile, 10.0);
    // How far it is fills the ribbon itself. While nobody knows, a light runs through it.
    if !look.done && !lines.is_empty() {
        let (x, fw) = match part {
            Some(p) => (r.x, r.w * ui.follow(id("ribbon part", lines[0].id as usize), p)),
            None => {
                let at = (ui.clock(id("ribbon run", 0)) / 1.7).fract();
                (r.x + r.w * (1.3 * in_out(at) - 0.3), r.w * 0.3)
            }
        };
        let f = rect(x, r.y - 2.0, fw, r.h + 4.0).clip(rect(r.x, r.y - 2.0, r.w, r.h + 4.0));
        if f.w > 0.5 {
            ui.clip(f);
            ui.p.slab(r, radius::PILL, fade(c.accent, if ui.dark { 0.42 } else { 0.55 }));
            ui.unclip();
        }
        // Numbers move on about four times a second; that is as often as anyone reads them.
        ui.wake_in(0.25);
    }
    ui.p.slab(r, radius::PILL, fade(c.ink, 0.04 * p.hover));
    let ir = rect(r.x + 9.0, r.cy() - 10.0, 20.0, 20.0);
    if look.done {
        ui.p.dot(ir.cx(), ir.cy(), 9.0, c.accent);
        ui.icon(icons::CHECK, ir, 13.0, ON_ACCENT);
    } else {
        ui.icon(look.icon, ir, 17.0, c.ink);
    }
    let end = r.right() - 14.0 - arrow;
    ui.rolling_label(id("ribbon text", 0), &look.text, META, rect(r.x + 36.0, r.y, end - mw - tail - r.x - 36.0, r.h), Align::Left, c.ink);
    if tail > 0.0 {
        ui.p.label(&look.tail, META, rect(end - mw - 40.0, r.y, 38.0, r.h), Align::Right, c.ink);
    }
    if mw > 0.0 {
        let q = rect(end - mw + 8.0, r.cy() - 10.0, mw - 8.0, 20.0);
        ui.p.slab(q, radius::PILL, c.hair);
        ui.p.label(&more, META, q, Align::Center, c.ink);
    }
    if arrow > 0.0 {
        let s = ui.p.state();
        ui.p.turn(o.min(1.1) * std::f32::consts::PI, r.right() - 21.0, r.cy());
        ui.icon(icons::DOWN, rect(r.right() - 29.0, r.cy() - 8.0, 16.0, 16.0), 14.0, c.muted);
        ui.p.restore(s);
    }
    if ui.release(p) && !lines.is_empty() {
        app.ribbon.open = !app.ribbon.open;
    }
}

fn unrolled(app: &mut App, ui: &mut Ui, lines: &[Line], w: f32, o: f32) {
    let c = ui.c();
    // A press anywhere else rolls it up again.
    if app.ribbon.open {
        let veil = id("ribbon veil", 0);
        ui.region(veil, rect(0.0, 0.0, w, ui.p.height()), false, false);
        if ui.clicked(veil) {
            app.ribbon.open = false;
        }
    }
    let shown = &lines[..lines.len().min(6)];
    let pw = 392.0f32.min(w - 28.0);
    let x = (w / 2.0).min(w - CAPTION - 105.0) - pw / 2.0;
    let r = rect(x.clamp(14.0, w - pw - 14.0), 6.0 + H + 8.0, pw, shown.len() as f32 * LINE + 16.0);
    let live = ui.live;
    ui.live &= app.ribbon.open;
    let s = ui.p.state();
    ui.p.dim(o);
    ui.p.zoom(0.94 + 0.06 * o, r.cx(), r.y);
    ui.region(id("ribbon list", 0), r, false, false);
    ui.tile(r, 24.0, c.sheet(), 24.0);
    ui.glass(r, 24.0, 1.0);
    let (mut stop, mut show) = (None, None);
    for (i, l) in shown.iter().enumerate() {
        let k = id("ribbon line", l.id as usize);
        // Lines move up when one above them is done.
        let at = ui.spring(k, i as f32, SOFT);
        let q = rect(r.x + 8.0, r.y + 8.0 + at * LINE, r.w - 16.0, LINE);
        ui.icon_tile_now(l.icon, rect(q.x + 8.0, q.y + 10.0, 38.0, 38.0));
        let sw = if l.show { ui.small_width("Show") + 8.0 } else { 0.0 };
        let value = l.part.map_or(String::new(), |p| format!("{:.0}%", p * 100.0));
        ui.row_text(rect(q.x, q.y - 3.0, q.w, LINE), 58.0, &Row { title: &l.title, note: &l.note, value: &value, trailing: 32.0 + sw, ..Default::default() });
        if l.runs {
            let b = rect(q.x + 58.0, q.bottom() - 9.0, q.w - 74.0, 3.0);
            ui.p.bar(b, 1.5, c.hair);
            if let Some(p) = l.part {
                let f = ui.follow(k ^ 1, p);
                ui.p.bar(rect(b.x, b.y, (b.w * f).max(3.0), b.h), 1.5, c.accent_line);
            }
        }
        if l.show && ui.small_button(k ^ 2, q.right() - 36.0 - sw, q.y + 29.0, "Show", false).0 {
            show = Some(l.id);
        }
        if l.stop {
            let n = rect(q.right() - 38.0, q.y + 13.0, 32.0, 32.0);
            let p = ui.press(k ^ 3, n, 11.0, 0.88);
            ui.p.slab(n, 11.0, fade(c.ink, 0.09 * p.hover));
            ui.icon(icons::CLOSE, n, 16.0, c.muted);
            ui.hint(&p, if l.runs { "Stop" } else { "Take off the list" });
            if ui.release(p) {
                stop = Some(l.id);
            }
        }
    }
    ui.p.restore(s);
    ui.live = live;
    if let Some(i) = stop {
        app.model.stop(i);
    }
    if let Some(i) = show {
        app.watch_task(ui, i);
    }
}
