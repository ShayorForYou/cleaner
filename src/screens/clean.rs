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

const LINE: f32 = 34.0;

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    if app.model.front.is_some() || app.model.done.is_some() {
        return scene(app, ui, a);
    }
    let note = if app.model.scanning { "Looking".to_string() } else { "Only places from a fixed list".into() };
    let b = app.head(ui, a, Page::Clean, &note);
    // What is chosen stands in a column of its own, or in a bar at the bottom.
    let wide = b.w >= WIDE;
    let side = if wide { (b.w * 0.32).clamp(280.0, 380.0).floor() } else { 0.0 };
    let r = if wide { rect(b.x, b.y, b.w - side - 10.0, b.h) } else { rect(b.x, b.y, b.w, b.h - 64.0) };
    let groups: Vec<(Group, Vec<usize>)> = GROUPS.iter().map(|g| (*g, app.model.group(*g))).filter(|(_, v)| !v.is_empty()).collect();
    if app.model.items.is_none() {
        ui.waiting(r, ROW);
    } else if groups.is_empty() {
        ui.empty(r, icons::CHECK, "Nothing to clean", "Everything on the list is empty already.");
    }
    // How far each group is unfolded.
    let open: Vec<f32> = groups.iter().map(|(g, _)| ui.spring(id("unfold", *g as usize), if app.unfolded.contains(g) { 1.0 } else { 0.0 }, SOFT).max(0.0)).collect();
    let tall = |i: usize| ROW + (groups[i].1.len() as f32 * LINE + 8.0) * open[i];
    let content: f32 = (0..groups.len()).map(tall).sum();
    if content > 0.0 {
        let h = (content + 8.0).min(r.h);
        ui.enter(1, 16.0, |ui| ui.glass(rect(r.x, r.y, r.w, h), radius::PANEL, 1.0));
        let view = rect(r.x, r.y + 4.0, r.w, h - 8.0);
        app.scrolled(ui, Page::Clean.key(), view, content, |app, ui, dy| {
            let mut y = view.y + dy;
            for (n, (g, items)) in groups.iter().enumerate() {
                let h = tall(n);
                if y + h > view.y && y < view.bottom() {
                    let q = rect(r.x, y, r.w, ROW);
                    let fade_out = ui.edge(y, h, view).max(0.0);
                    ui.enter(2 + n, 16.0, |ui| ui.faded(fade_out, |ui| group(app, ui, *g, items, q, open[n], h, n == 0)));
                }
                y += h;
            }
        });
    }
    if wide {
        ui.enter(3, 16.0, |ui| chosen(app, ui, rect(r.right() + 10.0, b.y, side, b.h.min(420.0))));
    } else {
        ui.enter(3, 16.0, |ui| summary(app, ui, rect(b.x, b.bottom() - 54.0, b.w, 54.0)));
    }
}

fn group(app: &mut App, ui: &mut Ui, g: Group, items: &[usize], r: Rect, open: f32, h: f32, first: bool) {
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
    let p = ui.row(k, r, &Row { icon: icon(g), title: g.title(), note: g.note(), value: &value, trailing: 62.0, ..Default::default() }, first);
    let s = ui.p.state();
    ui.p.turn(open.min(1.1) * std::f32::consts::PI, r.right() - 58.0, r.cy());
    ui.icon(icons::DOWN, rect(r.right() - 67.0, r.cy() - 9.0, 18.0, 18.0), 14.0, c.muted);
    ui.p.restore(s);
    let hit = ui.release(p);
    let tick = ui.check_button(k ^ 7, r.right() - 26.0, r.cy(), free > 0 && picked == free);
    if picked > 0 && picked < free {
        // Some of it: a small coloured heart in the empty ring.
        ui.p.dot(r.right() - 26.0, r.cy(), 3.5, c.accent);
    }
    if tick {
        app.model.pick_group(g, picked < free);
    } else if hit && !app.unfolded.remove(&g) {
        app.unfolded.insert(g);
    }
    if open < 0.02 {
        return;
    }
    let below = rect(r.x, r.bottom(), r.w, (h - ROW).max(0.0));
    ui.clip(below);
    ui.faded(open, |ui| {
        ui.p.slab(rect(r.x + TEXT - 8.0, r.bottom(), r.w - TEXT, items.len() as f32 * LINE + 2.0), radius::TILE, fade(c.hair, 0.5));
        for (n, i) in items.iter().enumerate() {
            let y = r.bottom() + 1.0 + n as f32 * LINE - (1.0 - open) * 14.0;
            let q = rect(r.x + TEXT - 8.0, y, r.w - TEXT + 8.0, LINE);
            let item = &app.model.items.as_ref().unwrap()[*i];
            let (name, bytes, busy, files) = (item.name.clone(), item.size, !app.model.open(*i), item.files);
            let why = if item.busy { "Running, so it stays" } else { "Being cleaned" };
            let k = id("item", *i);
            let p = ui.cell(k, rect(q.x + 2.0, q.y + 2.0, q.w - 12.0, q.h - 4.0), 8.0);
            let ink = if busy { c.faint } else { c.ink };
            let tail = if busy { why.to_string() } else { format!("{}  ·  {}", count(files, "file"), size(bytes)) };
            let tw = ui.p.label(&tail, META, rect(q.right() - 250.0, q.y, 204.0, q.h), Align::Right, c.muted);
            ui.p.label(&name, BODY, rect(q.x + 10.0, q.y, q.w - 142.0 - tw.max(110.0), q.h), Align::Left, ink);
            if !busy {
                ui.check(k ^ 7, q.right() - 26.0, q.cy(), app.model.picked[*i]);
            }
            let hover = p.hover;
            let hit = ui.release(p);
            // One below the other, unless a value is unusually long.
            let x = q.right() - 46.0 - tw.max(110.0) - 36.0;
            // The bin has a window of its own in Explorer, where things can also be put back.
            let bin = g == Group::Bin;
            if !bin && peek(ui, k ^ 10, x, q.cy(), hover, true) {
                let item = app.model.items.as_ref().unwrap()[*i].clone();
                app.look_at(ui, Target::Junk(item), None);
            } else if peek(ui, k ^ 8, if bin { x } else { x - 32.0 }, q.cy(), hover, false) {
                preview::show(&Target::Junk(app.model.items.as_ref().unwrap()[*i].clone()));
            } else if hit && !busy {
                let on = !app.model.picked[*i];
                app.model.pick(*i, on);
            }
        }
    });
    ui.unclip();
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

/// The words about what is chosen, whether it can be cleaned now, and its groups.
fn words(app: &App) -> (String, &'static str, bool, Vec<Group>) {
    let m = &app.model;
    let on: Vec<Group> = m.items.iter().flatten().zip(&m.picked).filter(|(_, p)| **p).map(|(i, _)| i.group).collect();
    let note = if on.is_empty() {
        "Tick what should go"
    } else if on.contains(&Group::Windows) {
        "Windows asks for permission once"
    } else if on.iter().any(|g| !g.safe()) {
        "Gone for good"
    } else {
        "Only caches and leftovers"
    };
    let title = if on.is_empty() { "Nothing chosen".to_string() } else { count(on.len(), "place") };
    (title, note, !on.is_empty() && !m.scanning, on)
}
const PRESETS: [&str; 3] = ["Safe", "Select all", "None"];
fn choose(app: &mut App, preset: Option<usize>) {
    match preset {
        Some(0) => app.model.pick_safe(),
        Some(i) => app.model.pick_all(i == 1),
        None => {}
    }
}

/// What is chosen, three quick choices, and the button.
fn summary(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    ui.glass(r, radius::CARD, 1.0);
    let bytes = app.model.picked_bytes();
    let state = presets(&app.model);
    let (title, note, enabled, on) = words(app);
    ui.rolling_label(id("chosen line", 0), &title, BODY, rect(r.x + 16.0, r.cy() - 17.0, 170.0, 18.0), Align::Left, c.ink);
    ui.rolling_label(id("chosen line", 1), note, META, rect(r.x + 16.0, r.cy() + 1.0, 180.0, 16.0), Align::Left, c.muted);
    let b = rect(r.right() - 150.0, r.cy() - BUTTON / 2.0, 142.0, BUTTON);
    let w: Vec<f32> = PRESETS.iter().map(|t| ui.p.measure(t, META).0 + 22.0).collect();
    let mut x = b.x - 14.0 - w.iter().sum::<f32>() - 12.0;
    let mut preset = None;
    for i in 0..3 {
        if ui.chip(id("preset", i), x, r.cy(), PRESETS[i], state[i]).0 {
            preset = Some(i);
        }
        x += w[i] + 6.0;
    }
    choose(app, preset);
    if ui.main_button(id("clean chosen", 0), b, &if bytes > 0 { format!("Clean {}", size(bytes)) } else { "Clean".into() }, Some(icons::SPARKLE), false, enabled) {
        begin(app, ui, on.contains(&Group::Bin));
    }
}

/// The same as a column: how much, what it is made of, the choices and the button.
fn chosen(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    let (title, note, enabled, on) = words(app);
    let bytes = app.model.picked_bytes();
    let state = presets(&app.model);
    ui.panel(r, "Chosen");
    let (x, w) = (r.x + 18.0, r.w - 36.0);
    ui.rolling_bytes(id("chosen size", 0), bytes, HERO, LARGE, x - 1.0, r.y + 34.0, false);
    ui.rolling_label(id("chosen line", 0), &format!("{title}  ·  {}", note.to_lowercase()), META, rect(x, r.y + 92.0, w, 16.0), Align::Left, c.muted);

    // What it is made of: a bar in parts, and the largest of them by name.
    let mut parts: Vec<(Group, u64)> = vec![];
    for (i, item) in app.model.items.iter().flatten().enumerate() {
        if app.model.picked[i] && app.model.open(i) && item.size > 0 {
            match parts.iter_mut().find(|p| p.0 == item.group) {
                Some(p) => p.1 += item.size,
                None => parts.push((item.group, item.size)),
            }
        }
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));
    let cols = [c.accent_line, c.second, c.hues[1].1, c.hues[3].1, c.hues[4].1, c.faint];
    let bar = rect(x, r.y + 122.0, w, 8.0);
    ui.p.bar(bar, 4.0, c.track);
    let mut at = bar.x;
    let free = w - 2.0 * parts.len().saturating_sub(1) as f32;
    for (i, p) in parts.iter().enumerate() {
        let pw = (free * (p.1 as f64 / bytes.max(1) as f64) as f32).max(2.0).min(bar.right() - at);
        if pw > 0.0 {
            ui.p.bar(rect(at, bar.y, pw, bar.h), 4.0f32.min(pw / 2.0), cols[i.min(5)]);
        }
        at += pw + 2.0;
    }
    let foot = r.bottom() - 18.0 - BUTTON;
    let choices = rect(x, foot - 12.0 - CONTROL, w, CONTROL);
    let rows = ((choices.y - 10.0 - bar.bottom() - 12.0) / 24.0).max(0.0) as usize;
    for (i, p) in parts.iter().take(rows).enumerate() {
        let y = bar.bottom() + 12.0 + i as f32 * 24.0;
        // The last line stands for all that have none.
        let rest = i + 1 == rows && parts.len() > rows;
        let (name, v) = if rest { (format!("{} more", parts.len() - i), parts[i..].iter().map(|p| p.1).sum()) } else { (p.0.title().to_string(), p.1) };
        ui.p.dot(x + 4.0, y + 12.0, 3.5, cols[i.min(5)]);
        ui.p.label(&name, BODY, rect(x + 16.0, y, w - 90.0, 24.0), Align::Left, c.ink);
        ui.p.label(&size(v), META, rect(x, y, w, 24.0), Align::Right, c.muted);
    }
    let preset = ui.segmented(id("presets", 0), choices, &PRESETS, state.iter().position(|s| *s));
    choose(app, preset);
    if ui.main_button(id("clean chosen", 0), rect(x, foot, w, BUTTON), "Clean", Some(icons::SPARKLE), false, enabled) {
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
    // A low window shows the same picture a little smaller, a large one larger.
    let s = ui.p.state();
    let low = (a.h / 440.0).min(a.w / 640.0).clamp(0.6, 1.35);
    ui.p.zoom(low, a.cx(), a.y);
    let cy = a.y + a.h / low * 0.34;
    let k = id("dust", 0);
    ui.dust_ring(k, a.cx(), cy, part.min(0.97), done.is_some());
    ui.rolling_bytes(id("gone", 0), bytes, HERO, LARGE, a.cx(), cy + 98.0, true);
    let title = if done.is_some() { "freed" } else { "Clearing the dust" };
    ui.rolling_label(id("gone title", 0), title, TITLE, rect(a.x, cy + 154.0, a.w, 20.0), Align::Center, c.ink);
    let note = match done {
        None => format!("{} so far", count(files, "file")),
        Some(d) if d.refused => format!("{}  ·  Windows' own part was skipped", count(files, "file")),
        Some(d) if d.left > 0 => format!("{}  ·  {} in use and left alone", count(files, "file"), number(d.left as u64)),
        Some(_) => count(files, "file"),
    };
    ui.p.label(&note, META, rect(a.x, cy + 175.0, a.w, 16.0), Align::Center, c.muted);
    let b = rect(a.cx() - 80.0, cy + 206.0, 160.0, BUTTON);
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
        ui.p.label("Hidden, it goes on in the background while you do other things.", META, rect(a.x, b.bottom() + 10.0, a.w, 16.0), Align::Center, c.muted);
    }
    ui.p.restore(s);
    if done.is_none() {
        // It may go on for minutes, so half as many pictures have to do.
        ui.animating = false;
        (ui.ambient, ui.brisk) = (true, true);
    }
}
