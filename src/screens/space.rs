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
    [c.second, c.accent, 0xFFEDBBA6, c.accent_line, 0xFFA596C8, 0xFF6FA6B2, c.mist, c.faint]
}

/// The ring and its legend: one above the other, or side by side when the place is `flat`. Returns the page to open.
fn in_use(app: &App, ui: &mut Ui, r: Rect, flat: bool) -> Option<Page> {
    let c = ui.c();
    let parts = app.model.parts();
    let used: u64 = app.model.drives.iter().map(|d| d.total - d.free).sum();
    let cols = colours(c);
    let mut hover = None;
    let mut hit = None;
    ui.panel(r, "In use");
    let (cx, cy) = if flat { (r.x + r.w * 0.22, r.cy() + 4.0) } else { (r.cx(), r.y + 126.0) };
    let (lx, ly, lw) = if flat { (r.x + r.w * 0.44, r.y + 26.0, r.w * 0.56 - 16.0) } else { (r.x + 16.0, r.y + 228.0, r.w - 32.0) };
    let step = if flat { (r.h - 42.0) / 8.0 } else { ((r.h - 236.0) / 8.0).clamp(29.0, 40.0) };
    // The legend decides which part swells.
    for (i, (name, bytes)) in parts.iter().enumerate() {
        let q = rect(lx, ly + i as f32 * step, lw, step);
        let k = id("part", i);
        let to = [None, Some(Shelf::Videos), Some(Shelf::Images), Some(Shelf::Archives), Some(Shelf::Audio), Some(Shelf::Documents), Some(Shelf::All), None][i];
        let p = ui.press(k, q, 12.0, 0.985);
        if ui.over(k) {
            hover = Some(i);
        }
        ui.p.slab(q, 12.0, fade(c.ink, 0.045 * p.hover));
        ui.p.dot(q.x + 16.0, q.cy(), 4.5, cols[i]);
        ui.p.label(name, BODY, rect(q.x + 32.0, q.y, 160.0, q.h), Align::Left, c.ink);
        ui.p.label(&size(*bytes), BODY, rect(q.right() - 146.0, q.y, 110.0, q.h), Align::Right, c.muted);
        if to.is_some() || i == 0 {
            ui.icon(icons::NEXT, rect(q.right() - 30.0, q.y, 20.0, q.h), 14.0, fade(c.muted, 0.4 + 0.6 * p.hover));
        }
        if ui.release(p) {
            hit = to.map(Page::Files).or((i == 0).then_some(Page::Apps));
        }
    }
    let ring: Vec<(u64, Color)> = parts.iter().zip(cols).map(|(p, c)| (p.1, c)).collect();
    ui.parts_ring(id("ring", 0), cx, cy, 82.0, &ring, hover);
    let (v, label) = match hover {
        Some(i) => (parts[i].1, parts[i].0),
        None => (used, if parts.is_empty() { "Looking" } else { "used" }),
    };
    ui.rolling_bytes(id("used", 0), v, DISPLAY, META, cx, cy - 30.0);
    ui.rolling_label(id("used of", 0), label, META, rect(cx - 90.0, cy + 18.0, 180.0, 18.0), Align::Center, c.muted);
    hit
}

pub fn storage(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let drives = app.model.drives.clone();
    let free: u64 = drives.iter().map(|d| d.free).sum();
    let b = app.head(ui, a, Page::Storage, &format!("{} free on {}", size(free), count(drives.len(), "drive")));
    let w = 384.0;
    let mut hit = None;
    // The panel needs its height for the legend. Without it, it lies down and scrolls along with the list.
    let flat = b.w < 800.0 || b.h < 484.0;
    let above = if flat { 300.0 + 16.0 } else { 0.0 };
    if !flat {
        ui.enter(1, 26.0, |ui| hit = in_use(app, ui, rect(b.x, b.y + 16.0, w, b.h - 16.0), false));
    }
    let view = if flat { rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0) } else { rect(b.x + w + 12.0, b.y, b.w - w - 4.0, b.h + 20.0) };
    let (x, rw) = (view.x + 8.0, view.w - 16.0);
    let top = app.model.index.as_ref().map(|i| i.top.iter().take(12).cloned().collect::<Vec<_>>()).unwrap_or_default();
    let dh = 104.0;
    let content = above + 16.0 + drives.len() as f32 * (dh + 12.0) + 44.0 + top.len().max(1) as f32 * (ROW + GAP) + 16.0;
    app.scrolled(ui, Page::Storage.key(), view, content, |app, ui, dy| {
        let mut y = view.y + dy + 16.0;
        if flat {
            ui.enter(1, 26.0, |ui| hit = in_use(app, ui, rect(x, y, rw, above - 16.0), true));
            y += above;
        }
        for (i, d) in drives.iter().enumerate() {
            let r = rect(x, y, rw, dh);
            ui.enter(2 + i, 26.0, |ui| {
                let p = ui.glass_button(id("drive", i), r, radius::CARD, 1.0, 0.985);
                let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
                ui.icon_tile_now(if d.system { icons::WINDOWS } else { icons::DISK }, rect(r.x + 14.0, r.y + 14.0, 40.0, 40.0));
                let title = format!("{} {}", if d.name.is_empty() { "Drive" } else { &d.name }, d.root.trim_end_matches('\\'));
                ui.row_text(rect(r.x, r.y + 2.0, r.w, 64.0), 66.0, &Row { title: &title, note: &format!("{} free of {}", size(d.free), size(d.total)), value: &format!("{:.0}%", used * 100.0), ..Default::default() });
                ui.ticks(id("drive fill", i), rect(r.x + 18.0, r.bottom() - 34.0, r.w - 36.0, 22.0), used);
                if ui.release(p) {
                    win::open(&d.root);
                }
            });
            y += dh + 12.0;
        }
        ui.enter(4, 26.0, |ui| ui.p.label("Largest folders", BODY, rect(x + 4.0, y + 8.0, rw, 24.0), Align::Left, c.ink));
        y += 44.0;
        if top.is_empty() {
            ui.placeholder(rect(x, y, rw, ROW), 0);
        }
        let most = top.first().map_or(1, |t| t.1).max(1);
        for (i, (path, bytes)) in top.iter().enumerate() {
            let r = rect(x, y + i as f32 * (ROW + GAP), rw, ROW);
            if r.bottom() < view.y || r.y > view.bottom() {
                continue;
            }
            let edge = ui.edge(r.y, ROW + GAP, view);
            ui.enter(5 + i, 26.0, |ui| {
                ui.faded(edge, |ui| {
                    let p = ui.row(id("top", i), r, &Row { icon: icons::FOLDER, title: name_of(path), note: path, value: &size(*bytes), before: 44.0, ..Default::default() });
                    let grown = out(ui.reveal(id("top bar", i), 900.0, 250.0 + i as f32 * 40.0));
                    ui.p.bar(rect(r.x + 64.0, r.bottom() - 5.0, (r.w - 90.0) * *bytes as f32 / most as f32 * grown, 2.0), 1.0, fade(c.accent_line, 0.8));
                    let hover = p.hover;
                    let hit = ui.release(p);
                    if crate::screens::files::peek(ui, id("top open", i), r.right() - 134.0, r.cy(), hover, false) {
                        win::open(path);
                    } else if hit {
                        app.look_at(ui, crate::engine::peek::Target::Folder(path.clone()), None);
                    }
                });
            });
        }
    });
    if let Some(p) = hit {
        app.go(ui, p);
    }
}

pub fn history(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let b = app.head(ui, a, Page::History, &format!("{} freed in all", size(app.model.freed())));
    let buckets = app.model.buckets(app.range);
    app.at = app.at.min(buckets.len() - 1);
    ui.enter(1, 14.0, |ui| {
        if let Some(s) = ui.segmented(id("range", 0), rect(a.right() - 300.0, a.y + 4.0, 300.0, 44.0), &["Week", "Month", "Half year"], app.range) {
            app.range = s;
            app.at = usize::MAX; // the newest step; brought into range on the next frame
        }
    });
    let r = rect(b.x, b.y + 16.0, b.w, (b.h * 0.52).max(260.0));
    ui.enter(1, 26.0, |ui| {
        ui.panel(r, "New and freed");
        for (i, (t, col)) in [("New files", c.second), ("Freed", c.accent_line)].into_iter().enumerate() {
            let x = r.x + 28.0 + i as f32 * 96.0;
            ui.p.dot(x, r.y + 32.0, 3.5, col);
            ui.p.label(t, META, rect(x + 11.0, r.y + 22.0, 80.0, 20.0), Align::Left, c.muted);
        }
        // The kind of step is part of the id, so the lines draw themselves anew.
        if let Some(i) = ui.trend_chart(id("trend", app.range), rect(r.x + 24.0, r.y + 40.0, r.w - 48.0, r.h - 56.0), &buckets, app.at) {
            app.at = i;
        }
    });
    let view = rect(b.x - 8.0, r.bottom() + 12.0, b.w + 16.0, a.bottom() - r.bottom() + 8.0);
    let list: Vec<_> = app.model.history.iter().rev().take(200).copied().collect();
    if list.is_empty() {
        ui.p.label("Your cleans will be listed here.", BODY, view, Align::Center, c.muted);
        return;
    }
    let step = ROW + GAP;
    let (now, offset) = (files::now(), app.model.offset);
    app.scrolled(ui, Page::History.key(), view, list.len() as f32 * step + 20.0, |_, ui, dy| {
        for (i, h) in list.iter().enumerate() {
            let y = view.y + dy + 6.0 + i as f32 * step;
            if y + step < view.y || y > view.bottom() {
                continue;
            }
            let q = rect(b.x, y, b.w, ROW);
            let edge = ui.edge(y, step, view);
            ui.enter(3 + i, 26.0, |ui| {
                ui.faded(edge, |ui| {
                    ui.glass(q, radius::ROW, 1.0);
                    ui.icon_tile_now(if h.auto { icons::CLOCK } else { icons::SPARKLE }, rect(q.x + 12.0, q.cy() - 20.0, 40.0, 40.0));
                    ui.row_text(q, 64.0, &Row { title: &calendar::ago(h.at, now, offset), note: &format!("{}{}", if h.auto { "By itself  ·  " } else { "" }, count(h.files, "file")), value: &size(h.bytes), ..Default::default() });
                });
            });
        }
    });
}
