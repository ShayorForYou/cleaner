//! Choosing what goes, and the scene while it goes.

use std::sync::atomic::Ordering::Relaxed;

use crate::app::{Act, App, Page, Sheet};
use crate::engine::junk::{GROUPS, Group};
use crate::engine::peek::Target;
use crate::gfx::*;
use crate::screens::{files::peek, preview};
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

pub fn icon(g: Group) -> &'static str {
    match g {
        Group::Temp => icons::CLOCK,
        Group::Browser => icons::GLOBE,
        Group::App => icons::GRID,
        Group::Thumbs => icons::IMAGE,
        Group::Crash => icons::BROKEN,
        Group::Shaders => icons::GAME,
        Group::Logs => icons::LINES,
        Group::Windows => icons::WINDOWS,
        Group::Bin => icons::TRASH,
        Group::Traces => icons::EYE,
        Group::Dev => icons::CODE,
        Group::Empty => icons::FOLDER,
    }
}

const LINE: f32 = 46.0;

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    if app.model.front.is_some() || app.model.done.is_some() {
        return scene(app, ui, a);
    }
    let note = if app.model.scanning { "Looking".to_string() } else { "Only places from a fixed list".into() };
    let b = app.head(ui, a, Page::Clean, &note);
    // Beside the list, or below it when the window is narrow.
    let narrow = b.w < 800.0;
    let side = if narrow { 0.0 } else { 316.0 };
    let view = if narrow { rect(b.x - 8.0, b.y, b.w + 16.0, b.h - 92.0) } else { rect(b.x - 8.0, b.y, b.w - side - 12.0, b.h + 20.0) };
    let w = view.w - 24.0;
    let groups: Vec<(Group, Vec<usize>)> = GROUPS.iter().map(|g| (*g, app.model.group(*g))).filter(|(_, v)| !v.is_empty()).collect();
    if app.model.items.is_none() {
        for i in 0..7 {
            ui.placeholder(rect(b.x, b.y + i as f32 * (ROW + GAP), w, ROW), i);
        }
    } else if groups.is_empty() {
        ui.empty(view, icons::CHECK, "Nothing to clean", "Everything on the list is empty already.");
    }
    // How far each group is unfolded.
    let open: Vec<f32> = groups.iter().map(|(g, _)| ui.spring(id("unfold", *g as usize), if app.unfolded.contains(g) { 1.0 } else { 0.0 }, SOFT).max(0.0)).collect();
    let tall = |i: usize| ROW + GAP + (groups[i].1.len() as f32 * LINE + 8.0) * open[i];
    let content: f32 = (0..groups.len()).map(tall).sum::<f32>() + 16.0;
    app.scrolled(ui, Page::Clean.key(), view, content, |app, ui, dy| {
        let mut y = view.y + dy;
        for (n, (g, items)) in groups.iter().enumerate() {
            let h = tall(n);
            if y + h > view.y && y < view.bottom() {
                let r = rect(b.x, y, w, ROW);
                let fade_out = ui.edge(y, h, view).max(0.0);
                ui.enter(1 + n, 26.0, |ui| ui.faded(fade_out, |ui| group(app, ui, *g, items, r, open[n], h)));
            }
            y += h;
        }
    });
    if narrow {
        ui.enter(3, 26.0, |ui| summary_line(app, ui, rect(b.x, b.bottom() - 80.0, b.w, 84.0)));
    } else {
        ui.enter(3, 26.0, |ui| summary(app, ui, rect(b.right() - side, b.y + 16.0, side, 356.0)));
    }
}

fn group(app: &mut App, ui: &mut Ui, g: Group, items: &[usize], r: Rect, open: f32, h: f32) {
    let c = ui.c();
    let k = id("group", g as usize);
    let list = app.model.items.as_ref().unwrap();
    let (mut sum, mut picked, mut free, mut files) = (0, 0, 0, 0);
    for i in items {
        sum += list[*i].size;
        files += list[*i].files;
        if app.model.open(*i) {
            free += 1;
            picked += app.model.picked[*i] as usize;
        }
    }
    let value = if g == Group::Empty { number(files as u64) } else { size(sum) };
    let p = ui.row(k, r, &Row { icon: icon(g), title: g.title(), note: g.note(), value: &value, trailing: 74.0, ..Default::default() });
    let s = ui.p.state();
    ui.p.turn(open.min(1.1) * std::f32::consts::PI, r.right() - 72.0, r.cy());
    ui.icon(icons::DOWN, rect(r.right() - 82.0, r.cy() - 10.0, 20.0, 20.0), 16.0, c.muted);
    ui.p.restore(s);
    let hit = ui.release(p);
    let tick = ui.check_button(k ^ 7, r.right() - 34.0, r.cy(), free > 0 && picked == free);
    if picked > 0 && picked < free {
        // Some of it: a small coloured heart in the empty ring.
        ui.p.dot(r.right() - 34.0, r.cy(), 4.0, c.accent);
    }
    if tick {
        app.model.pick_group(g, picked < free);
    } else if hit && !app.unfolded.remove(&g) {
        app.unfolded.insert(g);
    }
    if open < 0.02 {
        return;
    }
    ui.clip(rect(r.x - 6.0, r.bottom(), r.w + 12.0, (h - ROW - GAP).max(0.0)));
    ui.faded(open, |ui| {
        for (n, i) in items.iter().enumerate() {
            let y = r.bottom() + 4.0 + n as f32 * LINE - (1.0 - open) * 14.0;
            let q = rect(r.x + 52.0, y, r.w - 52.0, LINE);
            let item = &app.model.items.as_ref().unwrap()[*i];
            let (name, bytes, busy, files) = (item.name.clone(), item.size, !app.model.open(*i), item.files);
            let why = if item.busy { "Running, so it stays" } else { "Being cleaned" };
            let k = id("item", *i);
            let p = ui.press(k, q.inset(2.0), 14.0, 0.99);
            ui.p.slab(q.inset(2.0), 14.0, fade(c.ink, 0.045 * p.hover));
            let ink = if busy { c.faint } else { c.ink };
            let tail = if busy { why.to_string() } else { format!("{}  ·  {}", count(files, "file"), size(bytes)) };
            let tw = ui.p.label(&tail, META, rect(q.right() - 262.0, q.y, 204.0, q.h), Align::Right, c.muted);
            ui.p.label(&name, BODY, rect(q.x + 12.0, q.y, q.w - 182.0 - tw.max(118.0), q.h), Align::Left, ink);
            if !busy {
                ui.check(k ^ 7, q.right() - 34.0, q.cy(), app.model.picked[*i]);
            }
            let hover = p.hover;
            let hit = ui.release(p);
            // One below the other, unless a value is unusually long.
            let x = q.right() - 58.0 - tw.max(118.0) - 42.0;
            // The bin has a window of its own in Explorer, where things can also be put back.
            let bin = g == Group::Bin;
            if !bin && peek(ui, k ^ 10, x, q.cy(), hover, true) {
                let item = app.model.items.as_ref().unwrap()[*i].clone();
                app.look_at(ui, Target::Junk(item), None);
            } else if peek(ui, k ^ 8, if bin { x } else { x - 36.0 }, q.cy(), hover, false) {
                preview::show(&Target::Junk(app.model.items.as_ref().unwrap()[*i].clone()));
            } else if hit && !busy {
                let on = !app.model.picked[*i];
                app.model.pick(*i, on);
            }
        }
    });
    ui.unclip();
}

fn summary(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    ui.panel(r, "Chosen");
    let m = &app.model;
    let bytes = m.picked_bytes();
    let on: Vec<Group> = m.items.iter().flatten().zip(&m.picked).filter(|(_, p)| **p).map(|(i, _)| i.group).collect();
    ui.rolling_bytes(id("chosen", 0), bytes, DISPLAY, LARGE, r.cx(), r.y + 46.0);
    let mut parts: Vec<Group> = on.clone();
    parts.dedup();
    let text = if on.is_empty() { "Nothing yet".to_string() } else { format!("{} in {}", count(on.len(), "place"), count(parts.len(), "group")) };
    ui.rolling_label(id("chosen note", 0), &text, META, rect(r.x, r.y + 98.0, r.w, 18.0), Align::Center, c.muted);
    // Shares of the groups, so it is clear where the weight is.
    let shares: Vec<(u64, Color)> = [
        (&[Group::Temp, Group::Logs, Group::Crash][..], c.second),
        (&[Group::Browser, Group::App, Group::Thumbs][..], c.accent_line),
        (&[Group::Windows, Group::Shaders, Group::Dev][..], c.mist),
        (&[Group::Bin][..], c.ink),
    ]
    .iter()
    .map(|(g, col)| (m.items.iter().flatten().zip(&m.picked).filter(|(i, p)| **p && g.contains(&i.group)).map(|(i, _)| i.size).sum(), *col))
    .collect();
    ui.split_bar(id("shares", 0), rect(r.x + 28.0, r.y + 130.0, r.w - 56.0, 5.0), &shares);
    let cells = ["Safe", "All", "None"];
    let w: Vec<f32> = cells.iter().map(|t| ui.p.measure(t, META).0 + 26.0).collect();
    let mut x = r.cx() - (w.iter().sum::<f32>() + 16.0) / 2.0;
    let state = presets(m);
    let mut preset = None;
    for i in 0..3 {
        if ui.chip(id("preset", i), x, r.y + 172.0, cells[i], None, state[i]).0 {
            preset = Some(i);
        }
        x += w[i] + 8.0;
    }
    let warn = if on.contains(&Group::Windows) {
        "Windows will ask for permission once, for its own leftovers."
    } else if on.iter().any(|g| !g.safe()) {
        "What you chose is gone for good. Nothing on the list is a file of yours, except in the Recycle Bin."
    } else {
        "Caches and leftovers. Programs make new ones when they need them."
    };
    ui.p.paragraph(warn, META, r.x + 30.0, r.y + 208.0, r.w - 60.0, true, c.muted);
    let bin = on.contains(&Group::Bin);
    let enabled = !on.is_empty() && !m.scanning;
    match preset {
        Some(0) => app.model.pick_safe(),
        Some(i) => app.model.pick_all(i == 1),
        None => {}
    }
    if ui.main_button(id("clean chosen", 0), rect(r.x + 24.0, r.bottom() - 78.0, r.w - 48.0, 52.0), &if bytes > 0 { format!("Clean {}", size(bytes)) } else { "Clean".into() }, Some(icons::SPARKLE), false, enabled) {
        begin(app, ui, bin);
    }
}

/// Which of the three choices the ticks stand for: safe, all, none.
fn presets(m: &crate::model::Model) -> [bool; 3] {
    let none = !m.picked.iter().any(|p| *p);
    let safe = m.items.iter().flatten().zip(&m.picked).enumerate().all(|(n, (i, p))| *p == (i.group.safe() && m.open(n)));
    let all = m.picked.iter().enumerate().all(|(n, p)| *p == m.open(n));
    [safe && !none, all && !none && !safe, none]
}

fn begin(app: &mut App, ui: &mut Ui, bin: bool) {
    if !bin {
        return app.clean(ui);
    }
    let n = app.model.bin.1;
    app.ask(Sheet::Confirm {
        icon: icons::TRASH,
        title: "Empty the Recycle Bin too?".into(),
        note: format!("{} in it will be gone for good, along with the rest.", count(n, "item")),
        button: "Clean",
        act: Act::Clean,
    });
}

/// The same choice in one line, for narrow windows.
fn summary_line(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    ui.glass(r, radius::CARD, 1.0);
    let m = &app.model;
    let on: Vec<Group> = m.items.iter().flatten().zip(&m.picked).filter(|(_, p)| **p).map(|(i, _)| i.group).collect();
    let bytes = m.picked_bytes();
    let state = presets(m);
    let enabled = !on.is_empty() && !m.scanning;
    let (title, note) = if on.contains(&Group::Windows) {
        ("Chosen", "Windows asks for permission once")
    } else if on.iter().any(|g| !g.safe()) {
        ("Chosen", "Gone for good")
    } else {
        ("Chosen", "Only caches and leftovers")
    };
    let title = if on.is_empty() { "Nothing chosen".to_string() } else { format!("{title}  ·  {}", count(on.len(), "place")) };
    ui.rolling_label(id("chosen line", 0), &title, BODY, rect(r.x + 22.0, r.y + 21.0, 180.0, 20.0), Align::Left, c.ink);
    ui.rolling_label(id("chosen line", 1), if on.is_empty() { "Tick what should go" } else { note }, META, rect(r.x + 22.0, r.y + 43.0, 190.0, 18.0), Align::Left, c.muted);
    let b = rect(r.right() - 188.0, r.y + 17.0, 170.0, 50.0);
    let cells = ["Safe", "All", "None"];
    let w: Vec<f32> = cells.iter().map(|t| ui.p.measure(t, META).0 + 26.0).collect();
    let mut x = b.x - 14.0 - w.iter().sum::<f32>() - 12.0;
    let mut preset = None;
    for i in 0..3 {
        if ui.chip(id("preset", i), x, r.cy(), cells[i], None, state[i]).0 {
            preset = Some(i);
        }
        x += w[i] + 6.0;
    }
    match preset {
        Some(0) => app.model.pick_safe(),
        Some(i) => app.model.pick_all(i == 1),
        None => {}
    }
    if ui.main_button(id("clean chosen", 0), b, &if bytes > 0 { format!("Clean {}", size(bytes)) } else { "Clean".into() }, Some(icons::SPARKLE), false, enabled) {
        begin(app, ui, on.contains(&Group::Bin));
    }
}

/// Dust drifts into a ring while things are removed; at the end the ring closes and stars fly off.
fn scene(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let done = app.model.done;
    let task = app.model.front.and_then(|i| app.model.tasks.get(i));
    let (bytes, files, part) = match (task, done) {
        (_, Some(d)) => (d.bytes, d.files, 1.0),
        (Some(t), _) => {
            ui.animating = true;
            (t.progress.bytes.load(Relaxed), t.progress.files.load(Relaxed), t.part().unwrap_or(0.0))
        }
        _ => return,
    };
    let stopping = task.is_some_and(|t| t.stopping());
    // A low window shows the same picture a little smaller.
    let s = ui.p.state();
    let low = (a.h / 590.0).min(1.0);
    ui.p.zoom(low, a.cx(), a.y);
    let cy = a.y + a.h / low * 0.36;
    let k = id("dust", 0);
    ui.dust_ring(k, a.cx(), cy, part.min(0.97), done.is_some());
    ui.rolling_bytes(id("gone", 0), bytes, HERO, LARGE, a.cx(), cy + 130.0);
    let title = if done.is_some() { "freed" } else { "Clearing the dust" };
    ui.rolling_label(id("gone title", 0), title, TITLE, rect(a.x, cy + 208.0, a.w, 24.0), Align::Center, c.ink);
    let note = match done {
        None => format!("{} so far", count(files, "file")),
        Some(d) if d.refused => format!("{}  ·  Windows' own part was skipped", count(files, "file")),
        Some(d) if d.left > 0 => format!("{}  ·  {} in use and left alone", count(files, "file"), number(d.left as u64)),
        Some(_) => count(files, "file"),
    };
    ui.p.label(&note, META, rect(a.x, cy + 234.0, a.w, 18.0), Align::Center, c.muted);
    let b = rect(a.cx() - 100.0, cy + 276.0, 200.0, 50.0);
    if done.is_some() {
        let t = ui.reveal(id("done", 0), 500.0, 500.0);
        ui.faded(out(t), |ui| {
            if ui.main_button(id("done go", 0), b, "Done", None, false, true) || ui.key(Key::Enter) {
                app.go_back(ui);
            }
        });
    } else {
        let w = (b.w + 60.0 - 10.0) / 2.0;
        let x = b.cx() - w - 5.0;
        if ui.main_button(id("stop", 0), rect(x, b.y, w, b.h), if stopping { "Stopping" } else { "Stop" }, None, true, !stopping)
            && let Some(i) = app.model.front
        {
            app.model.stop(i);
        }
        if ui.main_button(id("hide", 0), rect(x + w + 10.0, b.y, w, b.h), "Hide", None, false, true) || ui.key(Key::Enter) {
            app.go_back(ui);
        }
        ui.p.label("Hidden, it goes on in the background while you do other things.", META, rect(a.x, b.bottom() + 12.0, a.w, 18.0), Align::Center, c.muted);
    }
    ui.p.restore(s);
}
