//! Settings.

use crate::app::{App, Page};
use crate::engine::files::{self, name_of};
use crate::engine::store::Every;
use crate::engine::update::{self, State};
use crate::engine::{calendar, win};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;
use crate::window::Ask;

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let b = app.head(ui, a, Page::Settings, concat!("Cleaner ", env!("CARGO_PKG_VERSION")));
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 12.0);
    let gap = 10.0;
    let across = if b.w >= 1060.0 { 3 } else { 2 };
    let w = ((b.w - gap * (across - 1) as f32) / across as f32).floor();
    let kept = app.model.settings.kept.clone();
    let auto_h = HEADING + 48.0 + 3.0 * LINE;
    let look_h = HEADING + 44.0;
    let run_h = HEADING + 2.0 * LINE + 4.0;
    let kept_h = HEADING + 24.0 + 42.0 + kept.len() as f32 * 38.0;
    let (left, right) = (auto_h + gap + look_h, VERSION + gap + run_h);
    let tall = if across == 3 { left.max(right).max(kept_h) } else { left.max(right + gap + kept_h) };
    let content = tall + 40.0;
    app.scrolled(ui, Page::Settings.key(), view, content, |app, ui, dy| {
        let y = view.y + dy;
        // Automatic cleaning
        let r = rect(b.x, y, w, auto_h);
        ui.enter(1, 16.0, |ui| {
            ui.panel(r, "Clean by itself");
            if let Some(i) = ui.segmented(id("every", 0), rect(r.x + 14.0, r.y + HEADING, r.w - 28.0, CONTROL), &Every::NAMES, app.model.settings.every as usize) {
                app.model.set_every(Every::ALL[i]);
            }
            let s = app.model.settings.clone();
            let mut y = r.y + HEADING + 42.0;
            for (i, (title, note, on)) in [
                ("When the drive is nearly full", "Once a day at most, below 8% free", s.when_low),
                ("Old things in the Recycle Bin", "Thrown away more than 30 days ago", s.old_bin),
                ("Tell me afterwards", "A short note from the tray", s.tell),
            ]
            .into_iter()
            .enumerate()
            {
                if option(ui, id("auto", i), rect(r.x + 8.0, y, r.w - 16.0, LINE), title, note, on) {
                    let s = &mut app.model.settings;
                    match i {
                        0 => {
                            s.when_low = !on;
                            // It has to be running to notice.
                            if s.when_low {
                                (s.startup, s.tray) = (true, true);
                            }
                        }
                        1 => s.old_bin = !on,
                        _ => s.tell = !on,
                    }
                    app.model.saved();
                }
                y += LINE;
            }
        });
        // Look
        let t = rect(b.x, r.bottom() + gap, w, look_h);
        ui.enter(3, 16.0, |ui| {
            ui.panel(t, "Look");
            if let Some(i) = ui.segmented(id("look", 0), rect(t.x + 14.0, t.y + HEADING, t.w - 28.0, CONTROL), &["Light", "Dark", "Like Windows"], app.model.settings.theme) {
                // The window steps to the next one, so stop just before the wanted one.
                app.model.settings.theme = (i + 2) % 3;
                app.theme_from = Some((ui.input.x, ui.input.y));
                app.asks.push(Ask::Theme);
            }
        });
        // The program itself
        let (x, top) = (b.x + w + gap, y);
        ui.enter(2, 16.0, |ui| version(app, ui, rect(x, top, w, VERSION)));
        let top = top + VERSION + gap;
        // Running
        let q = rect(x, top, w, run_h);
        ui.enter(3, 16.0, |ui| {
            ui.panel(q, "Running");
            let s = app.model.settings.clone();
            for (i, (title, note, on)) in [("Start with Windows", "Without opening a window", s.startup), ("Stay in the tray", "Closing the window keeps it ready", s.tray)].into_iter().enumerate() {
                if option(ui, id("run", i), rect(q.x + 8.0, q.y + HEADING - 4.0 + i as f32 * LINE, q.w - 16.0, LINE), title, note, on) {
                    let s = &mut app.model.settings;
                    if i == 0 { s.startup = !on } else { s.tray = !on }
                    if on && (s.every != Every::Off || s.when_low) {
                        app.say("Cleaning by itself needs both of these".into(), None);
                    }
                    app.model.saved();
                }
            }
        });
        // Kept folders
        let k = if across == 3 { rect(x + w + gap, y, w, kept_h) } else { rect(x, q.bottom() + gap, w, kept_h) };
        ui.enter(4, 16.0, |ui| {
            ui.panel(k, "Never touch");
            ui.p.label("Folders that are neither cleaned nor listed.", META, rect(k.x + 16.0, k.y + 30.0, k.w - 32.0, 16.0), Align::Left, c.muted);
            for (i, p) in kept.iter().enumerate() {
                let l = rect(k.x + 16.0, k.y + HEADING + 18.0 + i as f32 * 38.0, k.w - 28.0, 38.0);
                ui.icon(icons::FOLDER, rect(l.x, l.y, 20.0, l.h), 15.0, c.ink);
                ui.p.label(name_of(p), BODY, rect(l.x + 28.0, l.y + 2.0, l.w - 62.0, 18.0), Align::Left, c.ink);
                ui.p.label(p, META, rect(l.x + 28.0, l.y + 19.0, l.w - 62.0, 16.0), Align::Left, c.muted);
                let n = rect(l.right() - 28.0, l.cy() - 14.0, 28.0, 28.0);
                let z = ui.press(id(p, 6), n, 9.0, 0.88);
                ui.p.slab(n, 9.0, fade(c.ink, 0.09 * z.hover));
                ui.icon(icons::CLOSE, n, 13.0, c.muted);
                ui.hint(&z, "Take off the list");
                if ui.release(z) {
                    app.model.drop_kept(i);
                }
            }
            if ui.main_button(id("add kept", 0), rect(k.x + 14.0, k.bottom() - 44.0, k.w - 28.0, 32.0), "Add a folder", Some(icons::PLUS), true, true) {
                app.model.add_kept();
            }
        });
        ui.enter(6, 16.0, |ui| {
            ui.p.label("Only the look for new versions goes online. Settings and history stay in your AppData folder.", META, rect(b.x, y + tall + 12.0, b.w, 16.0), Align::Center, c.muted)
        });
    });
}

const LINE: f32 = 44.0;
const VERSION: f32 = HEADING + 44.0 + LINE + 4.0;

/// The mark, the version, and everything about newer ones.
fn version(app: &mut App, ui: &mut Ui, r: Rect) {
    let c = ui.c();
    ui.panel(r, "Version");
    let state = app.model.update.clone();
    let at_work = matches!(state, State::Checking | State::Loading(..) | State::Starting(_));
    ui.mark(id("version mark", 0), rect(r.x + 16.0, r.y + HEADING, 34.0, 34.0), at_work);
    let (note, button) = match &state {
        State::Idle if app.model.settings.last_look > 0 => {
            (format!("Last look  ·  {}", calendar::ago(app.model.settings.last_look, files::now(), app.model.offset)), "Look for updates")
        }
        State::Idle => ("Not looked yet".to_string(), "Look for updates"),
        State::Checking => ("Looking for a new version".into(), ""),
        State::Current => ("This is the newest version".into(), "Look again"),
        State::Found(v) => (format!("Version {v} is there"), "Update"),
        State::Loading(v, a) => (format!("Fetching {v}  ·  {:.0}%", a.part().min(1.0) * 100.0), ""),
        State::Ready(v, _) => (format!("Version {v} is ready"), "Restart"),
        State::Starting(v) => (format!("Back in a moment as {v}"), ""),
        State::Failed(e) => (e.to_string(), "Try again"),
    };
    let mut end = r.right() - 14.0;
    if !button.is_empty() {
        end -= ui.small_width(button);
        let strong = matches!(state, State::Found(_) | State::Ready(..));
        if ui.small_button(id("version do", 0), end, r.y + HEADING + 17.0, button, strong).0 {
            match state {
                State::Found(_) => {
                    app.model.now = true;
                    app.model.fetch_update();
                }
                State::Ready(..) => app.update(false),
                _ => app.model.look_for_update(true),
            }
        }
        end -= 6.0;
    }
    if let State::Found(v) | State::Ready(v, _) = &app.model.update.clone() {
        let nw = ui.small_width("What's new");
        // In a narrow column the version matters more.
        if end - nw - r.x > 200.0 {
            end -= nw;
            if ui.small_button(id("version news", 0), end, r.y + HEADING + 17.0, "What's new", false).0 {
                win::open(&update::page(v));
            }
            end -= 6.0;
        }
    }
    let tw = end - r.x - 62.0;
    ui.p.label(concat!("Cleaner ", env!("CARGO_PKG_VERSION")), TITLE, rect(r.x + 60.0, r.y + HEADING - 1.0, tw, 18.0), Align::Left, c.ink);
    if at_work {
        // The numbers in it change too often to roll.
        ui.p.label(&note, META, rect(r.x + 60.0, r.y + HEADING + 17.0, tw, 16.0), Align::Left, c.muted);
    } else {
        ui.rolling_label(id("version note", 0), &note, META, rect(r.x + 60.0, r.y + HEADING + 17.0, tw, 16.0), Align::Left, c.muted);
    }
    if let State::Loading(_, a) = &app.model.update {
        let bar = rect(r.x + 60.0, r.y + HEADING + 35.0, r.w - 76.0, 2.0);
        ui.p.bar(bar, 1.5, c.hair);
        let f = ui.follow(id("version part", 0), a.part().min(1.0));
        ui.p.bar(rect(bar.x, bar.y, (bar.w * f).max(3.0), bar.h), 1.5, c.accent_line);
        ui.wake_in(0.1);
    }
    let on = app.model.settings.update;
    if option(ui, id("version auto", 0), rect(r.x + 8.0, r.y + HEADING + 42.0, r.w - 16.0, LINE), "Update by itself", "Looks once a day at the releases on GitHub", on) {
        app.model.settings.update = !on;
        app.model.settings.save();
        if !on {
            app.model.now = false;
            app.model.fetch_update();
        }
    }
}

fn option(ui: &mut Ui, k: Id, r: Rect, title: &str, note: &str, on: bool) -> bool {
    let p = ui.cell(k, r, 11.0);
    ui.row_text(r, 8.0, &Row { title, note, trailing: SWITCH, ..Default::default() });
    ui.switch(k ^ 9, r.right() - 8.0 - SWITCH, r.cy(), on);
    ui.release(p)
}
