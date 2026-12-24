//! Installed apps, what starts with Windows, and how busy the PC is.

use crate::app::{Act, App, Page, Sheet};
use crate::engine::{ICON, calendar, files, win};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

impl App {
    /// The icon a program brought along on a tile, or a plain box.
    fn app_icon(&mut self, ui: &mut Ui, spec: &str, r: Rect) {
        if !self.pictures.contains_key(spec)
            && let Some(px) = self.model.icon(spec)
            && let Ok(b) = ui.p.upload(ICON, ICON, px)
        {
            self.pictures.insert(spec.to_string(), b);
        }
        let c = ui.c();
        ui.tile(r, 14.0, c.tile, 8.0);
        match self.pictures.get(spec) {
            Some(b) => ui.p.image(b, r.center(26.0, 26.0)),
            None => ui.icon(icons::BOX, r, 19.0, c.ink),
        }
    }
}

pub fn apps(app: &mut App, ui: &mut Ui, a: Rect) {
    if ui.now < app.apps_until {
        // An uninstaller is at work: see now and then whether the app is gone.
        if ui.now >= app.apps_next {
            app.apps_next = ui.now + 4.0;
            app.model.look_at_programs();
        }
        ui.wake_in(4.0);
    }
    let all = app.model.programs.clone();
    let note = all.as_ref().map_or("Looking".into(), |p| format!("{}  ·  {}", count(p.len(), "app"), size(p.iter().map(|p| p.size).sum())));
    let b = app.head(ui, a, Page::Apps, &note);
    let (q, b) = App::controls(a, b, 544.0);
    ui.enter(1, 14.0, |ui| {
        let mut f = std::mem::take(&mut app.apps_field);
        ui.search(id("apps find", 0), rect(q.x + 244.0, q.y, q.w - 244.0, 44.0), &mut f, &["Search apps", "Search by maker"]);
        app.apps_field = f;
        if let Some(s) = ui.segmented(id("apps sort", 0), rect(q.x, q.y, 230.0, 44.0), &["Name", "Size", "Newest"], app.apps_sort) {
            app.apps_sort = s;
        }
    });
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0);
    let Some(all) = all else {
        for i in 0..8 {
            ui.placeholder(rect(b.x, b.y + i as f32 * (ROW + GAP), b.w, ROW), i);
        }
        return;
    };
    let find = app.apps_field.text.to_lowercase();
    let mut list: Vec<_> = all.iter().filter(|p| find.is_empty() || p.name.to_lowercase().contains(&find) || p.publisher.to_lowercase().contains(&find)).collect();
    match app.apps_sort {
        1 => list.sort_by_key(|p| std::cmp::Reverse(p.size)),
        2 => list.sort_by_key(|p| std::cmp::Reverse(p.installed.unwrap_or(0))),
        _ => {}
    }
    if list.is_empty() {
        ui.empty(view, icons::BOX, "No match", "Try a part of the name, or who made it.");
        return;
    }
    let step = ROW + GAP;
    let (now, n) = (files::now(), list.len());
    app.scrolled(ui, Page::Apps.key(), view, n as f32 * step + 16.0, |app, ui, dy| {
        let first = ((-dy / step).floor().max(0.0) as usize).min(n);
        let last = (((view.h - dy) / step).ceil() as usize).min(n);
        for (i, p) in list.iter().enumerate().take(last).skip(first) {
            let y = view.y + dy + i as f32 * step;
            let r = rect(b.x, y, b.w, ROW);
            let edge = ui.edge(y, step, view);
            ui.enter(1 + i - first, 26.0, |ui| {
                ui.faded(edge, |ui| {
                    ui.glass(r, radius::ROW, 1.0);
                    app.app_icon(ui, &p.icon, rect(r.x + 12.0, r.cy() - 20.0, 40.0, 40.0));
                    let mut note = [p.publisher.as_str(), p.version.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
                    if let Some(t) = p.installed {
                        note += &format!("{}{}", if note.is_empty() { "" } else { "  ·  " }, calendar::ago(t, now, 0));
                    }
                    let bw = ui.small_width("Uninstall");
                    ui.row_text(r, 64.0, &Row { title: &p.name, note: &note, value: &if p.size > 0 { size(p.size) } else { String::new() }, trailing: bw + 14.0, ..Default::default() });
                    if ui.small_button(id(&p.name, 1), r.right() - 16.0 - bw, r.cy(), "Uninstall", false).0 {
                        app.ask(Sheet::Confirm {
                            icon: icons::BOX,
                            title: "Uninstall this app?".into(),
                            note: format!("The uninstaller of {} opens and takes it from there.", p.name),
                            button: "Uninstall",
                            act: Act::Uninstall(p.uninstall.clone()),
                        });
                    }
                });
            });
        }
    });
}

pub fn startup(app: &mut App, ui: &mut Ui, a: Rect) {
    let list = app.model.startup.clone();
    let on = list.iter().flatten().filter(|s| s.on).count();
    let note = list.as_ref().map_or("Looking".into(), |l| format!("{on} of {} open when you sign in", l.len()));
    let b = app.head(ui, a, Page::Startup, &note);
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0);
    let Some(list) = list else {
        for i in 0..6 {
            ui.placeholder(rect(b.x, b.y + i as f32 * (ROW + GAP), b.w, ROW), i);
        }
        return;
    };
    if list.is_empty() {
        ui.empty(view, icons::ROCKET, "Nothing starts by itself", "Apps that open when you sign in would be listed here.");
        return;
    }
    let step = ROW + GAP;
    app.scrolled(ui, Page::Startup.key(), view, list.len() as f32 * step + 16.0, |app, ui, dy| {
        for (i, s) in list.iter().enumerate() {
            let y = view.y + dy + i as f32 * step;
            if y + step < view.y || y > view.bottom() {
                continue;
            }
            let r = rect(b.x, y, b.w, ROW);
            let edge = ui.edge(y, step, view);
            ui.enter(1 + i, 26.0, |ui| {
                ui.faded(edge, |ui| {
                    let k = id(&s.name, 2 + s.user as usize);
                    let p = ui.glass_button(k, r, radius::ROW, 1.0, 0.985);
                    app.app_icon(ui, &s.file, rect(r.x + 12.0, r.cy() - 20.0, 40.0, 40.0));
                    let note = if s.user { s.file.clone() } else { format!("For everyone on this PC  ·  {}", s.file) };
                    ui.row_text(r, 64.0, &Row { title: &s.title, note: &note, trailing: 60.0, ..Default::default() });
                    ui.switch(k ^ 9, r.right() - 60.0, r.cy(), s.on);
                    if ui.release(p) {
                        app.model.switch(i);
                    }
                });
            });
        }
    });
}

fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        _ => format!("{} {h} h", count(d as usize, "day")),
    }
}

fn gauge(ui: &mut Ui, k: Id, cx: f32, cy: f32, v: f32, title: &str, note: &str) {
    use std::f32::consts::PI;
    let c = ui.c();
    let r = 62.0;
    let grown = in_out(ui.reveal(k, 1100.0, 150.0));
    let v = ui.spring(k ^ 1, v, (1.0, 60.0));
    ui.p.arc(cx, cy, r, 0.75 * PI, 1.5 * PI, 7.0, c.track);
    // Busy turns it from jade to rose.
    ui.p.arc(cx, cy, r, 0.75 * PI, 1.5 * PI * v.clamp(0.0, 1.0) * grown, 7.0, mix(c.accent_line, c.second, ((v - 0.55) / 0.3).clamp(0.0, 1.0)));
    ui.rolling_number(k ^ 2, &format!("{:.0}", v * 100.0), "%", DISPLAY, META, cx, cy - 26.0);
    ui.p.label(title, BODY, rect(cx - 100.0, cy + 48.0, 200.0, 20.0), Align::Center, c.ink);
    ui.p.label(note, META, rect(cx - 100.0, cy + 69.0, 200.0, 18.0), Align::Center, c.muted);
}

/// Processor and memory right now, and the last minute.
fn right_now(app: &App, ui: &mut Ui, l: &crate::engine::Load, g: Rect) {
    let c = ui.c();
    ui.panel(g, "Right now");
    let half = (g.w * 0.23).min(150.0);
    gauge(ui, id("cpu", 0), g.cx() - half, g.y + 108.0, l.cpu, "Processor", "all cores together");
    gauge(ui, id("memory", 0), g.cx() + half, g.y + 108.0, l.memory as f32 / l.total.max(1) as f32, "Memory", &format!("{} of {}", size(l.memory), size(l.total)));
    // The last minute of the processor.
    let line = rect(g.x + 26.0, g.y + 232.0, g.w - 52.0, 84.0);
    let n = 48;
    for i in 0..n {
        let v = (app.loads.len() + i).checked_sub(n).and_then(|k| app.loads.get(k)).copied().unwrap_or(0.0);
        let h = ui.spring(id("past", i), 4.0 + v * (line.h - 4.0), (1.0, 160.0));
        let x = line.x + (i as f32 + 0.5) * line.w / n as f32;
        ui.p.bar(rect(x - 1.5, line.bottom() - h, 3.0, h), 1.5, mix(c.bar, c.accent_line, (i as f32 / n as f32).powi(3) * 0.9));
    }
    ui.p.label("Processor, last minute", META, rect(g.x, g.bottom() - 40.0, g.w, 18.0), Align::Center, c.muted);
}

pub fn system(app: &mut App, ui: &mut Ui, a: Rect) {
    // Lent out while the screen is drawn; nothing else looks at it meanwhile.
    let l = app.model.load.take();
    system_of(app, ui, a, l.as_ref().unwrap_or(&Default::default()));
    app.model.load = l;
}

fn system_of(app: &mut App, ui: &mut Ui, a: Rect, l: &crate::engine::Load) {
    let note = if l.total > 0 { format!("Running for {}", uptime(l.uptime)) } else { "One moment".into() };
    let b = app.head(ui, a, Page::System, &note);
    let c = ui.c();
    let narrow = b.w < 800.0;
    let w = 380.0;
    let step = ROW + GAP;
    let view = if narrow { rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0) } else { rect(b.x + w + 12.0, b.y, b.w - w - 4.0, b.h + 20.0) };
    if !narrow {
        ui.enter(1, 26.0, |ui| right_now(app, ui, l, rect(b.x, b.y + 16.0, w, 372.0)));
    }
    // In a narrow window the gauges are the first thing in the list.
    let above = if narrow { 16.0 + 372.0 + 16.0 } else { 0.0 };
    let (x, rw) = (view.x + 8.0, view.w - 16.0);
    app.scrolled(ui, Page::System.key(), view, above + l.running.len().max(6) as f32 * step + 76.0, |app, ui, dy| {
        let top = view.y + dy + above;
        if narrow {
            ui.enter(1, 26.0, |ui| right_now(app, ui, l, rect(x, view.y + dy + 16.0, rw, 372.0)));
        }
        if l.running.is_empty() {
            for i in 0..6 {
                ui.placeholder(rect(x, top + 16.0 + i as f32 * step, rw, ROW), i);
            }
            return;
        }
        ui.enter(2, 26.0, |ui| ui.p.label("Open apps by memory. Closing one asks it nicely, so it can still save.", META, rect(x + 4.0, top + 6.0, rw, 18.0), Align::Left, c.muted));
        for (i, r) in l.running.iter().enumerate() {
            // Rows glide to their new place when the order changes.
            let k = id(&r.name, 3);
            let at = ui.spring(k ^ 1, i as f32, SOFT);
            let y = top + 36.0 + at * step;
            if y + step < view.y || y > view.bottom() {
                continue;
            }
            let q = rect(x, y, rw, ROW);
            let edge = ui.edge(y, step, view);
            ui.enter(2 + i, 26.0, |ui| {
                ui.faded(edge, |ui| {
                    ui.glass(q, radius::ROW, 1.0);
                    app.app_icon(ui, &r.file, rect(q.x + 12.0, q.cy() - 20.0, 40.0, 40.0));
                    let bw = ui.small_width("Close");
                    ui.row_text(q, 64.0, &Row { title: &r.name, note: &if r.count == 1 { "1 process".to_string() } else { format!("{} processes", r.count) }, value: &size(r.memory), trailing: bw + 14.0, ..Default::default() });
                    if ui.small_button(k ^ 2, q.right() - 16.0 - bw, q.cy(), "Close", false).0 {
                        win::close(r);
                    }
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn uptime_in_words() {
        assert_eq!([59 * 60, 3 * 3600 + 120, 86_400 + 60, 9 * 86_400 + 7200].map(super::uptime), ["59 min", "3 h 2 min", "1 day 0 h", "9 days 2 h"]);
    }
}
