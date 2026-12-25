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
            && let Ok(b) = ui.p.upload(ICON, ICON, &px)
        {
            self.pictures.insert(spec.to_string(), b);
        }
        let c = ui.c();
        ui.tile(r, radius::TILE, c.tile, 6.0);
        match self.pictures.get(spec) {
            Some(b) => ui.p.image(b, r.center(20.0, 20.0)),
            None => ui.icon(icons::BOX, r, 15.0, c.ink),
        }
    }
}

const APPS: Columns = Columns { left: TEXT, right: 100.0, shares: &[0.42, 0.28, 0.16, 0.14], names: &["Name", "Maker", "Installed", "Size"] };
const OPEN: Columns = Columns { left: TEXT, right: 78.0, shares: &[0.56, 0.22, 0.22], names: &["Open apps", "", "Memory"] };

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
    let (q, b) = App::controls(a, b, 420.0);
    ui.enter(1, 14.0, |ui| {
        let mut f = std::mem::take(&mut app.apps_field);
        ui.search(id("apps find", 0), rect(q.x + 198.0, q.y, q.w - 198.0, CONTROL), &mut f, "Search by name or maker");
        app.apps_field = f;
        if let Some(s) = ui.segmented(id("apps sort", 0), rect(q.x, q.y, 190.0, CONTROL), &["Name", "Size", "Newest"], app.apps_sort) {
            app.apps_sort = s;
        }
    });
    let wide = b.w >= WIDE;
    let h = if wide { 42.0 } else { ROW };
    let Some(all) = all else { return ui.waiting(b, h) };
    let find = app.apps_field.text.to_lowercase();
    let mut list: Vec<_> = all.iter().filter(|p| find.is_empty() || p.name.to_lowercase().contains(&find) || p.publisher.to_lowercase().contains(&find)).collect();
    match app.apps_sort {
        1 => list.sort_by_key(|p| std::cmp::Reverse(p.size)),
        2 => list.sort_by_key(|p| std::cmp::Reverse(p.installed.unwrap_or(0))),
        _ => {}
    }
    if list.is_empty() {
        ui.empty(b, icons::BOX, "No match", "Try a part of the name, or who made it.");
        return;
    }
    let now = files::now();
    app.listed(ui, Page::Apps.key(), b, list.len(), h, 0.0, wide.then_some(&APPS), |app, ui, i, r| {
        let p = list[i];
        ui.parting(r, i == 0);
        app.app_icon(ui, &p.icon, icon_place(r));
        let k = id(&p.name, 1);
        // Its uninstaller takes a moment to show up, and once is enough.
        let begun = app.lately(k, ui);
        let text = if begun { "Opening" } else { "Uninstall" };
        let bw = ui.small_width(text);
        let bytes = if p.size > 0 { size(p.size) } else { String::new() };
        let when = p.installed.map_or(String::new(), |t| calendar::ago(t, now, 0));
        if wide {
            ui.columns(r, &APPS, &[&p.name, &p.publisher, &when, &bytes], false);
        } else {
            let note = [p.publisher.as_str(), p.version.as_str(), when.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            ui.row_text(r, TEXT, &Row { title: &p.name, note: &note, value: &bytes, trailing: 86.0, ..Default::default() });
        }
        if ui.small_button(k, r.right() - 14.0 - bw, r.cy(), text, false).0 && !begun {
            app.ask(Sheet::Confirm {
                icon: icons::BOX,
                title: "Uninstall this app?".into(),
                note: format!("The uninstaller of {} opens and takes it from there.", p.name),
                button: "Uninstall",
                act: Act::Uninstall(p.uninstall.clone(), k),
            });
        }
    });
}

/// What starts with Windows: that of the person, and that of everyone on this PC, below or beside each other.
pub fn startup(app: &mut App, ui: &mut Ui, a: Rect) {
    let list = app.model.startup.clone();
    let on = list.iter().flatten().filter(|s| s.on).count();
    let note = list.as_ref().map_or("Looking".into(), |l| format!("{on} of {} open when you sign in", l.len()));
    let b = app.head(ui, a, Page::Startup, &note);
    let Some(list) = list else { return ui.waiting(b, ROW) };
    if list.is_empty() {
        ui.empty(b, icons::ROCKET, "Nothing starts by itself", "Apps that open when you sign in would be listed here.");
        return;
    }
    let part = |user: bool| (0..list.len()).filter(|i| list[*i].user == user).collect::<Vec<usize>>();
    let parts: Vec<(&str, Vec<usize>)> = [("Only for you", part(true)), ("For everyone on this PC", part(false))].into_iter().filter(|p| !p.1.is_empty()).collect();
    let gap = 10.0;
    let side = b.w >= WIDE && parts.len() == 2;
    let w = if side { (b.w - gap) / 2.0 } else { b.w };
    let tall = |n: usize| HEADING + n as f32 * ROW + 4.0;
    let content = if side { parts.iter().map(|p| tall(p.1.len())).fold(0.0, f32::max) } else { parts.iter().map(|p| tall(p.1.len()) + gap).sum() };
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 12.0);
    app.scrolled(ui, Page::Startup.key(), view, content + 12.0, |app, ui, dy| {
        let (mut x, mut y) = (b.x, view.y + dy);
        for (n, (title, rows)) in parts.iter().enumerate() {
            let r = rect(x, y, w, tall(rows.len()));
            ui.enter(1 + n * 2, 16.0, |ui| {
                ui.panel(r, title);
                let on = rows.iter().filter(|i| list[**i].on).count();
                ui.p.label(&format!("{on} of {} on", rows.len()), META, rect(r.x, r.y + 10.0, r.w - 16.0, 18.0), Align::Right, ui.c().muted);
                for (j, i) in rows.iter().enumerate() {
                    let s = &list[*i];
                    let q = rect(r.x, r.y + HEADING + j as f32 * ROW, r.w, ROW);
                    if q.bottom() < view.y || q.y > view.bottom() {
                        continue;
                    }
                    let k = id(&s.name, 2 + s.user as usize);
                    let p = ui.line(k, q, j == 0);
                    let t = ui.tween(k ^ 3, if s.on { 1.0 } else { 0.0 }, 220.0, out);
                    // What stays closed steps back.
                    ui.faded(0.55 + 0.45 * t, |ui| {
                        app.app_icon(ui, &s.file, icon_place(q));
                        ui.row_text(q, TEXT, &Row { title: &s.title, note: &s.file, trailing: SWITCH + 12.0, ..Default::default() });
                    });
                    ui.switch(k ^ 9, q.right() - 16.0 - SWITCH, q.cy(), s.on);
                    if ui.release(p) {
                        app.model.switch(*i);
                    }
                }
            });
            if side { x += w + gap } else { y += r.h + gap }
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

/// A dial with its number, and beside it what it stands for. `v` moves on in a few steps: nobody asked for this frame.
fn gauge(ui: &mut Ui, k: Id, x: f32, cy: f32, v: f32, title: &str, note: &str) {
    use std::f32::consts::PI;
    let c = ui.c();
    let r = 32.0;
    let cx = x + r;
    let grown = in_out(ui.grow(k, 900.0, 100.0));
    let at = ui.glide(k ^ 1, v);
    ui.p.arc(cx, cy, r, 0.75 * PI, 1.5 * PI, 5.0, c.track);
    // Busy turns it from honey to violet.
    ui.p.arc(cx, cy, r, 0.75 * PI, 1.5 * PI * at.clamp(0.0, 1.0) * grown, 5.0, mix(c.accent_line, c.second, ((at - 0.55) / 0.3).clamp(0.0, 1.0)));
    ui.p.label(&format!("{:.0}%", v * 100.0), LARGE, rect(cx - r, cy - 11.0, 2.0 * r, 22.0), Align::Center, c.ink);
    ui.p.label(title, BODY, rect(x + 78.0, cy - 17.0, 120.0, 18.0), Align::Left, c.ink);
    ui.p.label(note, META, rect(x + 78.0, cy + 1.0, 130.0, 16.0), Align::Left, c.muted);
}

const NOW: f32 = 96.0;

/// The last minutes of the processor.
fn past(app: &App, ui: &mut Ui, line: Rect) {
    let c = ui.c();
    let n = 48;
    for i in 0..n {
        let v = (app.loads.len() + i).checked_sub(n).and_then(|k| app.loads.get(k)).copied().unwrap_or(0.0);
        let h = 3.0 + v * (line.h - 21.0);
        let x = line.x + (i as f32 + 0.5) * line.w / n as f32;
        ui.p.bar(rect(x - 1.0, line.bottom() - 18.0 - h, 2.0, h), 1.0, mix(c.bar, c.accent_line, (i as f32 / n as f32).powi(3) * 0.9));
    }
    ui.p.label("Processor, last two minutes", META, rect(line.x, line.bottom() - 14.0, line.w, 16.0), Align::Left, c.muted);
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
    let memory = format!("{} of {}", size(l.memory), size(l.total));
    let part = l.memory as f32 / l.total.max(1) as f32;
    let gap = 10.0;
    // Dials above the apps, or in a column of their own beside them.
    let list = if b.w >= WIDE {
        let w = (b.w * 0.36).clamp(290.0, 420.0).floor();
        let h = ((b.h - gap) / 2.0).min(230.0);
        let (g, m) = (rect(b.x, b.y, w, h), rect(b.x, b.y + h + gap, w, NOW + 8.0));
        ui.enter(1, 16.0, |ui| {
            ui.glass(g, radius::PANEL, 1.0);
            gauge(ui, id("cpu", 0), g.x + 20.0, g.y + 54.0, l.cpu, "Processor", "All cores");
            past(app, ui, rect(g.x + 20.0, g.y + 100.0, g.w - 40.0, g.h - 114.0));
        });
        ui.enter(2, 16.0, |ui| {
            ui.glass(m, radius::PANEL, 1.0);
            gauge(ui, id("memory", 0), m.x + 20.0, m.cy() + 4.0, part, "Memory", &memory);
        });
        rect(b.x + w + gap, b.y, b.w - w - gap, b.h)
    } else {
        let g = rect(b.x, b.y, b.w, NOW);
        ui.enter(1, 16.0, |ui| {
            ui.glass(g, radius::PANEL, 1.0);
            gauge(ui, id("cpu", 0), g.x + 18.0, g.cy() + 4.0, l.cpu, "Processor", "All cores");
            gauge(ui, id("memory", 0), g.x + 198.0, g.cy() + 4.0, part, "Memory", &memory);
            past(app, ui, rect(g.x + 398.0, g.y + 16.0, g.w - 416.0, g.h - 28.0));
        });
        rect(b.x, b.y + NOW + gap, b.w, b.h - NOW - gap)
    };
    let h = 42.0;
    if l.running.is_empty() {
        return ui.waiting(list, h);
    }
    app.listed(ui, Page::System.key(), list, l.running.len(), h, 0.0, Some(&OPEN), |app, ui, i, q| {
        let r = &l.running[i];
        let k = id(&r.name, 3);
        ui.parting(q, i == 0);
        app.app_icon(ui, &r.file, icon_place(q));
        ui.columns(q, &OPEN, &[&r.name, &count(r.count, "process"), &size(r.memory)], false);
        // It may still ask whether to save. Asked twice, some take that for an answer.
        let asked = app.lately(k, ui);
        let text = if asked { "Closing" } else { "Close" };
        let bw = ui.small_width(text);
        if ui.small_button(k ^ 2, q.right() - 14.0 - bw, q.cy(), text, false).0 && !asked {
            app.begun.push((k, ui.now + 5.0));
            win::close(r);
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
