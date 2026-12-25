//! The first screen: what can go, what is worth doing, the way to everything else, and how the week went.

use crate::app::{App, Page};
use crate::engine::index::Shelf;
use crate::engine::suggest::{Do, Suggestion};
use crate::engine::{calendar, files};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

const SPACE: f32 = 10.0;
const HERO_H: f32 = 142.0;
/// A suggestion as a single line, and as a block of its own with its buttons below.
const CARD_H: f32 = 48.0;
const BLOCK_H: f32 = 82.0;
const WEEK_H: f32 = 58.0;
/// The chart of the week with days and numbers needs at least this.
const CHART_H: f32 = 170.0;
/// A panel of tools without its rows, and the least height of a row. From `TALL` on icons stand above their names.
const TOOLS_H: f32 = 38.0;
const CELL: f32 = 52.0;
const TALL: f32 = 88.0;

/// The parts of the screen for one size of the window. Rows of tools share what is left; the rest is fixed.
struct Plan {
    hero: Rect,
    todo: Rect,
    /// How many suggestions there is room for.
    room: usize,
    find: Rect,
    pc: Rect,
    /// Tools of this PC beside each other.
    across: usize,
    week: Rect,
    wide: bool,
}

/// What the screen needs at least at this width.
fn least(w: f32) -> f32 {
    if w >= WIDE { HERO_H + 2.0 * TOOLS_H + 3.0 * CELL + 2.0 * SPACE } else { HERO_H + CARD_H + WEEK_H + TOOLS_H + 2.0 * CELL + 3.0 * SPACE }
}

/// Lays the screen out for `a`, with up to `n` suggestions to show.
fn plan(a: Rect, n: usize) -> Plan {
    let n = n.max(1);
    if a.w >= WIDE {
        // What to do and how it went stand in a column of their own.
        let side = (a.w * 0.34).clamp(290.0, 440.0).floor();
        let w = a.w - side - SPACE;
        let x = a.x + w + SPACE;
        let free = a.h - 2.0 * TOOLS_H - 2.0 * SPACE;
        let cell = ((free - HERO_H) / 3.0).clamp(CELL, 104.0);
        let hero = (free - 3.0 * cell).min(230.0);
        let cell = ((free - hero) / 3.0).min(150.0);
        let hero = rect(a.x, a.y, w, hero);
        let find = rect(a.x, hero.bottom() + SPACE, w, TOOLS_H + 2.0 * cell);
        let pc = rect(a.x, find.bottom() + SPACE, w, TOOLS_H + cell);
        let bottom = pc.bottom();
        let room = (((bottom - a.y - CHART_H - SPACE - HEADING - 6.0) / BLOCK_H) as usize).clamp(1, n);
        let todo = rect(x, a.y, side, HEADING + 6.0 + room as f32 * BLOCK_H);
        let week = rect(x, todo.bottom() + SPACE, side, bottom - todo.bottom() - SPACE);
        return Plan { hero, todo, room, find, pc, across: 4, week, wide: true };
    }
    let free = a.h - HERO_H - CARD_H - WEEK_H - TOOLS_H - 3.0 * SPACE;
    let cell = (free / 2.0).clamp(CELL, TALL + 6.0);
    // Height that nobody needs shows more suggestions first, then a larger week and a larger first card.
    let spare = (free - 2.0 * cell).max(0.0);
    let room = (1 + (spare / CARD_H) as usize).min(n).min(4);
    let spare = spare - (room - 1) as f32 * CARD_H;
    let more = (spare * 0.4).min(60.0);
    let hero = rect(a.x, a.y, a.w, HERO_H + more);
    let todo = rect(a.x, hero.bottom() + SPACE, a.w, room as f32 * CARD_H);
    let (y, h) = (todo.bottom() + SPACE, TOOLS_H + 2.0 * cell);
    let w = ((a.w - SPACE) * 0.62).floor();
    let find = rect(a.x, y, w, h);
    let pc = rect(find.right() + SPACE, y, a.w - w - SPACE, h);
    let week = rect(a.x, find.bottom() + SPACE, a.w, (WEEK_H + spare - more).min(240.0));
    Plan { hero, todo, room, find, pc, across: 2, week, wide: false }
}

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    let least = least(a.w);
    if a.h >= least {
        return all(app, ui, a);
    }
    let view = rect(a.x - 8.0, a.y, a.w + 16.0, a.h + 12.0);
    app.scrolled(ui, Page::Home.key(), view, least + 12.0, |app, ui, dy| all(app, ui, rect(a.x, a.y + dy, a.w, least)));
}

fn all(app: &mut App, ui: &mut Ui, a: Rect) {
    // What can go right now is already said by the first card.
    let list: Vec<Suggestion> = app.model.suggestions.iter().filter(|s| s.act != Do::Clean).cloned().collect();
    let p = plan(a, list.len());
    ui.enter(0, 16.0, |ui| ui.by_day(|ui| hero(app, ui, p.hero)));
    ui.shine(p.hero);
    ui.enter(1, 16.0, |ui| suggestions(app, ui, &p, &list));
    tools(app, ui, &p);
    ui.enter(4, 16.0, |ui| week(app, ui, p.week, p.wide || p.week.h >= CHART_H));
}

fn hero(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    ui.p.shadow(r, radius::PANEL, 14.0, 6.0, fade(c.shade | 0xFF00_0000, 0.26));
    ui.p.glass(r, radius::PANEL, &HERO_CARD, &[(0.0, 0xCCFFFFFF), (0.5, 0x33FFFFFF), (1.0, 0x66FFFFFF)]);
    ui.traced(id("hero light", 0), r, radius::PANEL, app.model.busy());
    // A larger card has larger things on it.
    let k = (r.h / HERO_H).min(r.w / 540.0).clamp(1.0, 1.45);
    ui.sized(k, r, |ui, r| hero_of(app, ui, r));
}

fn hero_of(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    let m = &app.model;
    let (busy, ready, known) = (m.busy(), m.safe_bytes(), m.items.is_some());
    let soft = fade(c.ink, 0.74);

    // How full the drive of Windows is.
    let ball = 46.0;
    let used = app.model.system_drive().map(|d| (1.0 - d.free as f32 / d.total.max(1) as f32, format!("{} free of {}", size(d.free), size(d.total))));
    let (ox, oy) = (r.x + 24.0 + ball, r.cy());
    let level = used.as_ref().map_or(0.0, |u| u.0);
    ui.orb(ox, oy, ball, level);
    if used.is_some() {
        let ink = c.liquid_ink(level);
        ui.p.label(&format!("{:.0}%", level * 100.0), DISPLAY, rect(ox - ball, oy - 20.0, 2.0 * ball, 30.0), Align::Center, ink);
        ui.p.label("full", TINY, rect(ox - ball, oy + 8.0, 2.0 * ball, 14.0), Align::Center, ink);
    }

    let x = ox + ball + 24.0;
    let y = r.cy() - 54.0;
    let m = &app.model;
    let label = match (known && ready == 0, m.tasks.removing()) {
        (true, true) => "Being cleaned",
        (true, false) => "Nothing left to clean",
        _ => "Can go right now",
    };
    ui.rolling_label(id("hero label", 0), label, TITLE, rect(x, y + 2.0, 200.0, 18.0), Align::Left, c.ink);
    ui.rolling_bytes(id("hero size", 0), ready, HERO, LARGE, x - 1.0, y + 18.0, false);
    let note = if known && ready == 0 && m.tasks.removing() {
        "In the background".into()
    } else if known {
        let n = m.items.iter().flatten().enumerate().filter(|(n, i)| i.group.safe() && m.open(*n)).count();
        format!("{}  ·  nothing of yours", count(n, "place"))
    } else {
        "One moment".into()
    };
    ui.p.label(&note, META, rect(x, y + 75.0, 240.0, 16.0), Align::Left, soft);
    if let Some((_, text)) = &used {
        ui.p.label(text, META, rect(x, y + 92.0, 240.0, 16.0), Align::Left, soft);
    }

    // When all this was found, and a new look at it.
    let k = rect(r.right() - 40.0, r.y + 10.0, 28.0, 28.0);
    let p = ui.press(id("scan", 0), k, 9.0, 0.88);
    ui.p.slab(k, 9.0, fade(c.ink, 0.10 * p.hover));
    let turn = ui.turning(id("scan turn", 0), busy, 1100.0) - 0.12 * p.hover;
    let s = ui.p.state();
    ui.p.turn(turn * std::f32::consts::TAU, k.cx(), k.cy());
    ui.icon(icons::RESTORE, k, 15.0, c.ink);
    ui.p.restore(s);
    ui.hint(&p, "Look again");
    let again = ui.release(p);
    let m = &app.model;
    let when = if m.indexing() {
        format!("{} files seen", number(m.seen() as u64))
    } else if m.scanning && m.items.is_none() {
        "Looking around".into()
    } else {
        match &m.index {
            Some(i) => format!("Looked {}", calendar::ago(i.at.min(m.looked_at.max(1)), files::now(), m.offset).to_lowercase()),
            None => String::new(),
        }
    };
    ui.p.label(&when, META, rect(k.x - 206.0, k.y, 200.0, k.h), Align::Right, soft);

    let can = known && ready > 0;
    let (bw, qw) = (124.0, 86.0);
    let by = r.bottom() - 20.0 - BUTTON;
    let bx = r.right() - 20.0 - bw;
    if ui.main_button(id("clean now", 0), rect(bx, by, bw, BUTTON), "Clean", Some(icons::SPARKLE), false, can) {
        app.model.pick_safe();
        return app.clean(ui);
    }
    if ui.main_button(id("review", 0), rect(bx - 8.0 - qw, by, qw, BUTTON), "Review", None, true, true) {
        return app.go(ui, Page::Clean);
    }
    if again {
        app.model.scan(true);
    }
}

fn icon_of(d: Do) -> &'static str {
    match d {
        Do::Clean | Do::AutoClean => icons::SPARKLE,
        Do::Open(s) => Page::Files(s).icon(),
        Do::Twins => icons::TWINS,
        Do::Startup => icons::ROCKET,
        Do::EmptyBin => icons::TRASH,
        Do::Storage => icons::DISK,
    }
}

/// What is worth doing, most useful first. Each can be followed or put off, and then the next one comes up.
fn suggestions(app: &mut App, ui: &mut Ui, p: &Plan, list: &[Suggestion]) {
    let r = p.todo;
    let (top, h) = if p.wide { (HEADING, BLOCK_H) } else { (0.0, CARD_H) };
    if p.wide {
        ui.panel(r, "Worth doing");
        if list.len() > p.room {
            ui.p.label(&format!("{} more", list.len() - p.room), META, rect(r.x, r.y + 10.0, r.w - 16.0, 18.0), Align::Right, ui.c().muted);
        }
    } else {
        ui.glass(r, radius::CARD, 1.0);
    }
    if list.is_empty() {
        let q = rect(r.x, r.y + top, r.w, r.h - top);
        ui.icon_tile_now(icons::CHECK, icon_place(q));
        return ui.row_text(q, TEXT, &Row { title: "Nothing to do", note: if app.model.busy() { "Still looking around" } else { "This PC is tidy" }, ..Default::default() });
    }
    // When they move up, a second press in the same place would land on another one. For a moment none takes any.
    let order = list.iter().take(p.room).fold(0, |h: Id, s| h.wrapping_mul(31) ^ id(s.key, 0));
    if app.order.0 != order {
        app.order = (order, ui.now);
    }
    let left = app.order.1 + 0.45 - ui.now;
    let live = ui.live;
    if left > 0.0 {
        ui.live = false;
        ui.wake_in(left + 0.01);
    }
    for (i, s) in list.iter().take(p.room).enumerate() {
        let q = rect(r.x, r.y + top + i as f32 * h, r.w, h);
        ui.parting(q, i == 0);
        // With the page the whole card comes in; later only what is new on it.
        let first = if ui.now < ui.intro + 1.0 { 1.0 } else { 0.0 };
        let t = ui.tween_from(id(s.key, 0xCA4D), first, 1.0, 420.0, 0.0, out);
        let more = if i + 1 == p.room && !p.wide { list.len() - p.room } else { 0 };
        ui.faded(t, |ui| suggestion(app, ui, q.off(12.0 * (1.0 - t), 0.0), s, more, p.wide));
    }
    ui.live = live;
}

fn suggestion(app: &mut App, ui: &mut Ui, r: Rect, s: &Suggestion, more: usize, block: bool) {
    let (gw, lw) = (ui.small_width(s.button), ui.small_width("Later"));
    let (gx, lx, y) = if block {
        let line = rect(r.x, r.y + 2.0, r.w, CARD_H);
        ui.icon_tile_now(icon_of(s.act), icon_place(line));
        ui.row_text(line, TEXT, &Row { title: &s.title, note: &s.note, ..Default::default() });
        (r.x + TEXT, r.x + TEXT + gw + 6.0, r.y + CARD_H + 14.0)
    } else {
        ui.icon_tile_now(icon_of(s.act), icon_place(r));
        ui.row_text(r, TEXT, &Row { title: &s.title, note: &s.note, trailing: gw + lw + 48.0, ..Default::default() });
        let right = r.right() - 11.0;
        if more > 0 {
            ui.p.label(&format!("+{more}"), META, rect(right - gw - lw - 46.0, r.y, 34.0, r.h), Align::Right, ui.c().muted);
        }
        (right - gw, right - gw - 6.0 - lw, r.cy())
    };
    // By key and not by place, so that a press cannot land on the one that moves up.
    let go = ui.small_button(id(s.key, 0x60), gx, y, s.button, true).0;
    if ui.small_button(id(s.key, 0x61), lx, y, "Later", false).0 {
        app.model.put_off(s.key);
    }
    if go {
        app.follow(ui, s.act);
    }
}

/// How the week went: a line of numbers and curves, or with enough room a chart with its days.
fn week(app: &mut App, ui: &mut Ui, r: Rect, large: bool) {
    let c = ui.c();
    let p = ui.glass_button(id("week", 0), r, if large { radius::PANEL } else { radius::CARD }, 1.0, 0.99);
    let b = app.model.buckets(0);
    let sum = |f: fn(&charts::Bucket) -> u64| b.iter().map(f).sum::<u64>();
    let parts = [(sum(|b| b.freed), "freed", c.accent_line), (sum(|b| b.added), "new", c.second)];
    if large {
        ui.p.label("This week", TITLE, rect(r.x + 16.0, r.y + 10.0, r.w - 60.0, 18.0), Align::Left, c.ink);
        ui.icon(icons::NEXT, rect(r.right() - 32.0, r.y + 10.0, 18.0, 18.0), 14.0, c.muted);
        for (i, (v, what, col)) in parts.into_iter().enumerate() {
            let x = r.x + 16.0 + i as f32 * ((r.w - 32.0) / 2.0).min(170.0);
            let (n, unit) = bytes(v);
            ui.p.dot(x + 3.0, r.y + 47.0, 3.0, col);
            ui.p.label(&format!("{n} {unit}"), LARGE, rect(x + 12.0, r.y + 36.0, 110.0, 22.0), Align::Left, c.ink);
            ui.p.label(what, META, rect(x + 12.0, r.y + 56.0, 100.0, 16.0), Align::Left, c.muted);
        }
        let plot = rect(r.x + 16.0, r.y + 84.0, r.w - 32.0, r.h - 84.0 - 32.0);
        ui.mini_trend(id("week line", 1), plot, &b);
        let step = plot.w / b.len() as f32;
        for (i, d) in b.iter().enumerate() {
            let last = i + 1 == b.len();
            ui.p.label(&d.bottom, META, rect(plot.x + i as f32 * step, r.bottom() - 26.0, step, 16.0), Align::Center, if last { c.ink } else { c.muted });
        }
    } else {
        ui.p.label("This week", BODY, rect(r.x + 16.0, r.y, 80.0, r.h), Align::Left, c.ink);
        for (i, (v, what, col)) in parts.into_iter().enumerate() {
            let y = r.cy() - 9.0 + 18.0 * i as f32;
            ui.p.dot(r.x + 106.0, y, 3.0, col);
            ui.p.label(&format!("{} {what}", size(v)), META, rect(r.x + 116.0, y - 8.0, 100.0, 16.0), Align::Left, c.muted);
        }
        ui.mini_trend(id("week line", 0), rect(r.x + 222.0, r.y + 12.0, r.w - 240.0, r.h - 24.0), &b);
    }
    if ui.release(p) {
        app.go(ui, Page::History);
    }
}

/// Two panels: where room can be found, and what this PC does. Every tool has the one number that says whether it is
/// worth a visit.
fn tools(app: &mut App, ui: &mut Ui, p: &Plan) {
    let m = &app.model;
    let shelf = |s: Shelf| match app.sums.get(&s) {
        Some((0, _)) => "None".to_string(),
        Some((_, b)) => size(*b),
        None => "Looking".into(),
    };
    let on = m.startup.iter().flatten().filter(|s| s.on).count();
    let find = [
        (Page::Clean, "Clean up", m.items.as_ref().map_or("Looking".into(), |v| size(v.iter().enumerate().filter(|(n, _)| m.open(*n)).map(|(_, i)| i.size).sum()))),
        (Page::Files(Shelf::Large), "Large files", shelf(Shelf::Large)),
        (Page::Files(Shelf::Downloads), "Downloads", shelf(Shelf::Downloads)),
        (Page::Twins, "Duplicates", m.twins.as_ref().map_or("Compare".into(), |t| if t.is_empty() { "None".into() } else { size(t.iter().map(|s| s.spare()).sum()) })),
        (Page::Files(Shelf::Screenshots), "Screenshots", shelf(Shelf::Screenshots)),
        (Page::Files(Shelf::Installers), "Installers", shelf(Shelf::Installers)),
    ];
    let pc = [
        (Page::Storage, "Storage", m.system_drive().map_or(String::new(), |d| format!("{:.0}% full", 100.0 - 100.0 * d.free as f32 / d.total.max(1) as f32))),
        (Page::Apps, "Apps", "Uninstall".to_string()),
        (Page::Startup, "Startup", if m.startup.is_some() { format!("{on} on") } else { String::new() }),
        (Page::System, "System", "Right now".into()),
    ];
    // The bin can be emptied from here at any time, however little is in it.
    let ((held, things), emptying, known) = (m.bin, m.emptying(), !m.drives.is_empty());
    let (mut hit, mut empty) = (None, false);
    ui.enter(2, 16.0, |ui| {
        panel_of(ui, p.find, "Find room", &find, 3, &mut hit);
        let (right, cy) = (p.find.right() - 12.0, p.find.y + 19.0);
        if things > 0 && !emptying {
            let text = format!("Empty Recycle Bin  ·  {}", size(held));
            let w = ui.small_width(&text);
            empty = ui.small_button(id("empty bin", 0), right - w, cy, &text, false).0;
        } else if known || emptying {
            let text = if emptying { "Emptying the Recycle Bin" } else { "Recycle Bin is empty" };
            ui.p.label(text, META, rect(right - 204.0, cy - 9.0, 200.0, 18.0), Align::Right, ui.c().muted);
        }
    });
    ui.enter(3, 16.0, |ui| panel_of(ui, p.pc, "This PC", &pc, p.across, &mut hit));
    if empty {
        app.follow(ui, Do::EmptyBin);
    } else if let Some(p) = hit {
        app.go(ui, p);
    }
}

fn panel_of(ui: &mut Ui, r: Rect, title: &str, tools: &[(Page, &str, String)], across: usize, hit: &mut Option<Page>) {
    let c = ui.c();
    ui.panel(r, title);
    let in_ = rect(r.x + 6.0, r.y + TOOLS_H - 6.0, r.w - 12.0, r.h - TOOLS_H);
    let rows = tools.len().div_ceil(across);
    let (cw, ch) = (in_.w / across as f32, in_.h / rows as f32);
    for (i, (page, title, value)) in tools.iter().enumerate() {
        let q = rect(in_.x + (i % across) as f32 * cw, in_.y + (i / across) as f32 * ch, cw, ch).inset(1.5);
        let k = id("tool", page.key() as usize);
        if ch >= TALL {
            ui.p.slab(q.inset(1.5), radius::ROW, fade(c.accent, if ui.dark { 0.05 } else { 0.10 }));
        }
        let p = ui.cell(k, if ch >= TALL { q.inset(1.5) } else { q }, radius::ROW);
        // High cells carry a large icon with the name below it, flat ones have both side by side.
        let (icon, x, y) = if ch >= TALL {
            let d = (ch * 0.36).clamp(30.0, 46.0);
            let top = q.y + (q.h - d - 40.0) / 2.0;
            (rect(q.x + 14.0, top, d, d), q.x + 15.0, top + d + 5.0)
        } else {
            let d = if cw < 124.0 { 26.0 } else { 30.0 };
            (rect(q.x + 7.0, q.cy() - d / 2.0, d, d), q.x + 7.0 + d + 9.0, q.cy() - 17.0)
        };
        let w = q.right() - x - 2.0;
        ui.p.label(title, BODY, rect(x, y, w, 18.0), Align::Left, c.ink);
        ui.rolling_label(k ^ 5, value, META, rect(x, y + 17.0, w, 16.0), Align::Left, c.muted);
        ui.perked(p.hover, icon, |ui| ui.icon_tile(page.icon(), icon, page.key()));
        if ui.release(p) {
            *hit = Some(*page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_of_the_window_is_filled_without_overlaps() {
        for w in (608..1500).step_by(37) {
            for h in (440..1300).step_by(41) {
                for n in 0..6 {
                    let a = rect(16.0, 40.0, w as f32, (h as f32).max(least(w as f32)));
                    let p = plan(a, n);
                    let all = [p.hero, p.todo, p.find, p.pc, p.week];
                    for (i, r) in all.iter().enumerate() {
                        assert!(r.x >= a.x && r.right() <= a.right() + 0.5 && r.y >= a.y && r.bottom() <= a.bottom() + 0.5, "{i} at {w} x {h}: {r:?}");
                        for o in &all[i + 1..] {
                            let c = r.clip(*o);
                            assert!(c.w <= 0.0 || c.h <= 0.0, "{i} at {w} x {h}: {r:?} {o:?}");
                        }
                    }
                    assert!(p.week.h >= if p.wide { CHART_H - 1.0 } else { WEEK_H }, "{w} x {h}: {:?}", p.week);
                }
            }
        }
    }
}
