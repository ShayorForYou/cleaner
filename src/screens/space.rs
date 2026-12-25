//! What fills the drives, and what happened over time.

use crate::app::{App, Page};
use crate::engine::files::name_of;
use crate::engine::index::Shelf;
use crate::engine::{calendar, files, win};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

/// Colours of the parts, in the order of [`crate::model::Model::parts`]. Neighbours differ in lightness as well as in hue.
fn colours(c: &Palette) -> [Color; 8] {
    [0xFFFFB01F, 0xFFFF7A59, c.second, 0xFF45B07C, 0xFFE45C96, 0xFF4F92F2, c.mist, c.faint]
}

/// The ring, and its legend beside it. Returns the page to open.
fn in_use(app: &App, ui: &mut Ui, r: Rect) -> Option<Page> {
    let c = ui.c();
    let parts = app.model.parts();
    let used: u64 = app.model.drives.iter().map(|d| d.total - d.free).sum();
    let cols = colours(c);
    let mut hover = None;
    let mut hit = None;
    ui.panel(r, "In use");
    // The legend stands in two columns beside the ring, or in one where the panel is high.
    let high = r.h > 220.0;
    let (cx, cy) = if high { (r.x + r.w * 0.27, r.cy() + 8.0) } else { (r.x + r.w * 0.19, r.cy() + 10.0) };
    let lx = r.x + r.w * if high { 0.53 } else { 0.38 };
    let (per, across) = if high { (8, 1) } else { (4, 2) };
    let (lw, step) = ((r.right() - lx - 12.0) / across as f32, (r.h - 28.0) / per as f32);
    // The legend decides which part swells.
    for (i, (name, bytes)) in parts.iter().enumerate() {
        let q = rect(lx + (i / per) as f32 * lw, r.y + 14.0 + (i % per) as f32 * step, lw, step);
        let k = id("part", i);
        let to = [None, Some(Shelf::Videos), Some(Shelf::Images), Some(Shelf::Archives), Some(Shelf::Audio), Some(Shelf::Documents), Some(Shelf::All), None][i];
        let p = ui.cell(k, q, 10.0);
        if ui.over(k) {
            hover = Some(i);
        }
        ui.p.dot(q.x + 13.0, q.cy() - 8.0, 3.5, cols[i]);
        ui.p.label(name, BODY, rect(q.x + 24.0, q.cy() - 17.0, lw - 46.0, 18.0), Align::Left, c.ink);
        ui.p.label(&size(*bytes), META, rect(q.x + 24.0, q.cy(), lw - 46.0, 16.0), Align::Left, c.muted);
        if to.is_some() || i == 0 {
            ui.icon(icons::NEXT, rect(q.right() - 24.0, q.y, 16.0, q.h), 12.0, fade(c.muted, 0.4 + 0.6 * p.hover));
        }
        if ui.release(p) {
            hit = to.map(Page::Files).or((i == 0).then_some(Page::Apps));
        }
    }
    let ring: Vec<(u64, Color)> = parts.iter().zip(cols).map(|(p, c)| (p.1, c)).collect();
    ui.parts_ring(id("ring", 0), cx, cy, if high { (r.w * 0.19).clamp(58.0, 84.0) } else { 58.0 }, &ring, hover);
    let (v, label) = match hover {
        Some(i) => (parts[i].1, parts[i].0),
        None => (used, if parts.is_empty() { "Looking" } else { "used" }),
    };
    ui.rolling_bytes(id("used", 0), v, DISPLAY, META, cx, cy - 23.0, true);
    ui.rolling_label(id("used of", 0), label, META, rect(cx - 55.0, cy + 11.0, 110.0, 16.0), Align::Center, c.muted);
    hit
}

pub fn storage(app: &mut App, ui: &mut Ui, a: Rect) {
    let drives = app.model.drives.clone();
    let free: u64 = drives.iter().map(|d| d.free).sum();
    let b = app.head(ui, a, Page::Storage, &format!("{} free on {}", size(free), count(drives.len(), "drive")));
    let mut hit = None;
    let gap = 10.0;
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 12.0);
    let top = app.model.index.as_ref().map(|i| i.top.iter().take(12).cloned().collect::<Vec<_>>()).unwrap_or_default();
    // All in one column, or the folders in a second one beside the rest.
    let wide = b.w >= WIDE;
    let w = if wide { (b.w * 0.46).floor() } else { b.w };
    let (ring_h, dh) = (if wide { 300.0 } else { 176.0 }, 52.0);
    let drives_h = HEADING + drives.len() as f32 * dh + 4.0;
    let folders_h = HEADING + top.len().max(1) as f32 * ROW + 4.0;
    let left = ring_h + gap + drives_h;
    let content = if wide { left.max(folders_h) } else { left + gap + folders_h };
    app.scrolled(ui, Page::Storage.key(), view, content + 12.0, |app, ui, dy| {
        let y = view.y + dy;
        ui.enter(1, 16.0, |ui| hit = in_use(app, ui, rect(b.x, y, w, ring_h)));
        let r = rect(b.x, y + ring_h + gap, w, drives_h);
        ui.enter(2, 16.0, |ui| {
            ui.panel(r, "Drives");
            for (i, d) in drives.iter().enumerate() {
                drive(ui, rect(r.x, r.y + HEADING + i as f32 * dh, r.w, dh), i, d);
            }
        });
        let r = if wide { rect(b.x + w + gap, y, b.w - w - gap, folders_h) } else { rect(b.x, r.bottom() + gap, w, folders_h) };
        ui.enter(3, 16.0, |ui| {
            ui.panel(r, "Largest folders");
            if top.is_empty() {
                ui.placeholder(rect(r.x, r.y + HEADING, r.w, ROW), 0);
            }
            let most = top.first().map_or(1, |t| t.1).max(1);
            for (i, t) in top.iter().enumerate() {
                let q = rect(r.x, r.y + HEADING + i as f32 * ROW, r.w, ROW);
                if q.bottom() > view.y && q.y < view.bottom() {
                    folder(app, ui, q, i, t, most);
                }
            }
        });
    });
    if let Some(p) = hit {
        app.go(ui, p);
    }
}

fn drive(ui: &mut Ui, r: Rect, i: usize, d: &crate::engine::Drive) {
    let c = ui.c();
    let p = ui.line(id("drive", i), r, i == 0);
    let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
    ui.perked(p.hover, icon_place(r), |ui| ui.icon_tile_now(if d.system { icons::WINDOWS } else { icons::DISK }, icon_place(r)));
    let title = format!("{} {}", if d.name.is_empty() { "Drive" } else { &d.name }, d.root.trim_end_matches('\\'));
    let half = (r.w * 0.46).floor();
    ui.row_text(rect(r.x, r.y, half, r.h), TEXT, &Row { title: &title, note: &format!("{} free of {}", size(d.free), size(d.total)), ..Default::default() });
    ui.ticks(id("drive fill", i), rect(r.x + half, r.cy() - 9.0, r.w - half - 62.0, 18.0), used);
    ui.p.label(&format!("{:.0}%", used * 100.0), BODY, rect(r.right() - 56.0, r.y, 40.0, r.h), Align::Right, c.ink);
    if ui.release(p) {
        win::open(&d.root);
    }
}

fn folder(app: &mut App, ui: &mut Ui, r: Rect, i: usize, (path, bytes): &(String, u64), most: u64) {
    let c = ui.c();
    let p = ui.row(id("top", i), r, &Row { icon: icons::FOLDER, title: name_of(path), note: path, value: &size(*bytes), before: 36.0, ..Default::default() }, true);
    let grown = out(ui.grow(id("top bar", i), 900.0, 250.0 + i as f32 * 40.0));
    ui.p.bar(rect(r.x + TEXT, r.bottom() - 4.5, (r.w - 64.0) * *bytes as f32 / most as f32 * grown, 2.0), 1.0, fade(c.accent_line, 0.8));
    let hover = p.hover;
    let hit = ui.release(p);
    if crate::screens::files::peek(ui, id("top open", i), r.right() - 112.0, r.cy(), hover, false) {
        win::open(path);
    } else if hit {
        app.look_at(ui, crate::engine::peek::Target::Folder(path.clone()), None);
    }
}

pub fn history(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let b = app.head(ui, a, Page::History, &format!("{} freed in all", size(app.model.freed())));
    let buckets = app.model.buckets(app.range);
    app.at = app.at.min(buckets.len() - 1);
    ui.enter(1, 14.0, |ui| {
        if let Some(s) = ui.segmented(id("range", 0), rect(a.right() - 240.0, a.y + 1.0, 240.0, CONTROL), &["Week", "Month", "Half year"], app.range) {
            app.range = s;
            app.at = usize::MAX; // the newest step; brought into range on the next frame
        }
    });
    // The chart above the cleans, or beside them.
    let wide = b.w >= WIDE;
    let r = if wide { rect(b.x, b.y, (b.w * 0.6).floor(), b.h.min(460.0)) } else { rect(b.x, b.y, b.w, (b.h * 0.54).clamp(220.0, 340.0)) };
    ui.enter(1, 16.0, |ui| {
        ui.panel(r, "New and freed");
        for (i, (t, col)) in [("New files", c.second), ("Freed", c.accent_line)].into_iter().enumerate() {
            let x = r.right() - 134.0 + i as f32 * 74.0;
            ui.p.dot(x, r.y + 19.0, 3.0, col);
            ui.p.label(t, META, rect(x + 9.0, r.y + 11.0, 62.0, 16.0), Align::Left, c.muted);
        }
        // The kind of step is part of the id, so the lines draw themselves anew.
        if let Some(i) = ui.trend_chart(id("trend", app.range), rect(r.x + 16.0, r.y + 32.0, r.w - 32.0, r.h - 40.0), &buckets, app.at) {
            app.at = i;
        }
    });
    let q = if wide { rect(r.right() + 10.0, b.y, b.right() - r.right() - 10.0, b.h) } else { rect(b.x, r.bottom() + 10.0, b.w, b.bottom() - r.bottom() - 10.0) };
    let list: Vec<_> = app.model.history.iter().rev().take(200).copied().collect();
    if list.is_empty() {
        if wide {
            ui.empty(q, icons::SPARKLE, "No cleans yet", "They will be listed here.");
        } else {
            ui.p.label("Your cleans will be listed here.", BODY, q, Align::Center, c.muted);
        }
        return;
    }
    let (now, offset) = (files::now(), app.model.offset);
    app.listed(ui, Page::History.key(), q, list.len(), ROW, 0.0, None, |_, ui, i, r| {
        let h = &list[i];
        ui.parting(r, i == 0);
        ui.icon_tile_now(if h.auto { icons::CLOCK } else { icons::SPARKLE }, icon_place(r));
        ui.row_text(r, TEXT, &Row { title: &calendar::ago(h.at, now, offset), note: &format!("{}{}", if h.auto { "By itself  ·  " } else { "" }, count(h.files, "file")), value: &size(h.bytes), ..Default::default() });
    });
}
