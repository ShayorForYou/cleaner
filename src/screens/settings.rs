//! Settings.

use crate::app::{App, Page};
use crate::engine::files::name_of;
use crate::engine::store::Every;
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;
use crate::window::Ask;

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect) {
    let c = ui.c();
    let b = app.head(ui, a, Page::Settings, concat!("Cleaner ", env!("CARGO_PKG_VERSION")));
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0);
    let gap = 20.0;
    let narrow = b.w < 760.0;
    let w = if narrow { b.w } else { ((b.w - gap) / 2.0).floor() };
    let line = 62.0;
    let kept = app.model.settings.kept.clone();
    let auto_h = 116.0 + 3.0 * line;
    let kept_h = 122.0 + kept.len() as f32 * 48.0;
    let (left, right) = (auto_h + 40.0 + 142.0, 40.0 + 2.0 * line + 40.0 + kept_h);
    let tall = if narrow { left + 40.0 + right } else { left.max(right) };
    let content = tall + 100.0;
    app.scrolled(ui, Page::Settings.key(), view, content, |app, ui, dy| {
        let y = view.y + dy + 16.0;
        // Automatic cleaning
        let r = rect(b.x, y, w, auto_h);
        ui.enter(1, 26.0, |ui| {
            ui.panel(r, "Clean by itself");
            if let Some(i) = ui.segmented(id("every", 0), rect(r.x + 20.0, r.y + 32.0, r.w - 40.0, 46.0), &Every::NAMES, app.model.settings.every as usize) {
                app.model.set_every(Every::ALL[i]);
            }
            let s = app.model.settings.clone();
            let mut y = r.y + 96.0;
            for (i, (title, note, on)) in [
                ("When the drive is nearly full", "Once a day at most, below 8% free", s.when_low),
                ("Old things in the Recycle Bin", "Thrown away more than 30 days ago", s.old_bin),
                ("Tell me afterwards", "A short note from the tray", s.tell),
            ]
            .into_iter()
            .enumerate()
            {
                if option(ui, id("auto", i), rect(r.x + 8.0, y, r.w - 16.0, line), title, note, on) {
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
                y += line;
            }
        });
        // Look
        let t = rect(b.x, r.bottom() + 40.0, w, 142.0);
        ui.enter(3, 26.0, |ui| {
            ui.panel(t, "Look");
            if let Some(i) = ui.segmented(id("look", 0), rect(t.x + 20.0, t.y + 32.0, t.w - 40.0, 46.0), &["Light", "Dark", "Like Windows"], app.model.settings.theme) {
                // The window steps to the next one, so stop just before the wanted one.
                app.model.settings.theme = (i + 2) % 3;
                app.theme_from = Some((ui.input.x, ui.input.y));
                app.asks.push(Ask::Theme);
            }
            ui.p.label("Motion follows the animation setting of Windows.", META, rect(t.x, t.y + 94.0, t.w, 20.0), Align::Center, c.muted);
        });
        // Running
        let (x, top) = if narrow { (b.x, y + left + 40.0) } else { (b.x + w + gap, y) };
        let q = rect(x, top, w, 40.0 + 2.0 * line);
        ui.enter(2, 26.0, |ui| {
            ui.panel(q, "Running");
            let s = app.model.settings.clone();
            for (i, (title, note, on)) in [("Start with Windows", "Without opening a window", s.startup), ("Stay in the tray", "Closing the window keeps it ready", s.tray)].into_iter().enumerate() {
                if option(ui, id("run", i), rect(q.x + 8.0, q.y + 26.0 + i as f32 * line, q.w - 16.0, line), title, note, on) {
                    let s = &mut app.model.settings;
                    if i == 0 { s.startup = !on } else { s.tray = !on }
                    if on && s.every != Every::Off {
                        app.say("Cleaning by itself needs both of these".into(), None);
                    }
                    app.model.saved();
                }
            }
        });
        // Kept folders
        let k = rect(x, q.bottom() + 40.0, w, kept_h);
        ui.enter(4, 26.0, |ui| {
            ui.panel(k, "Never touch");
            ui.p.label("Folders that are neither cleaned nor listed.", META, rect(k.x, k.y + 28.0, k.w, 20.0), Align::Center, c.muted);
            for (i, p) in kept.iter().enumerate() {
                let l = rect(k.x + 20.0, k.y + 58.0 + i as f32 * 48.0, k.w - 40.0, 48.0);
                ui.icon(icons::FOLDER, rect(l.x, l.y, 24.0, l.h), 18.0, c.ink);
                ui.p.label(name_of(p), BODY, rect(l.x + 36.0, l.y + 4.0, l.w - 84.0, 20.0), Align::Left, c.ink);
                ui.p.label(p, META, rect(l.x + 36.0, l.y + 24.0, l.w - 84.0, 18.0), Align::Left, c.muted);
                let n = rect(l.right() - 32.0, l.cy() - 16.0, 32.0, 32.0);
                let z = ui.press(id(p, 6), n, 11.0, 0.88);
                ui.p.slab(n, 11.0, fade(c.ink, 0.09 * z.hover));
                ui.icon(icons::CLOSE, n, 16.0, c.muted);
                ui.hint(&z, "Take off the list");
                if ui.release(z) {
                    app.model.drop_kept(i);
                }
            }
            if ui.main_button(id("add kept", 0), rect(k.cx() - 90.0, k.bottom() - 60.0, 180.0, 42.0), "Add a folder", Some(icons::PLUS), true, true) {
                app.model.add_kept();
            }
        });
        ui.enter(6, 26.0, |ui| {
            ui.p.label("Cleaner never goes online. Settings and history stay in your AppData folder.", META, rect(b.x, y + tall + 28.0, b.w, 20.0), Align::Center, c.muted)
        });
    });
}

fn option(ui: &mut Ui, k: Id, r: Rect, title: &str, note: &str, on: bool) -> bool {
    let c = ui.c();
    let p = ui.press(k, r, 18.0, 0.985);
    ui.p.slab(r, 18.0, fade(c.ink, 0.045 * p.hover));
    ui.row_text(r, 14.0, &Row { title, note, trailing: 50.0, ..Default::default() });
    ui.switch(k ^ 9, r.right() - 56.0, r.cy(), on);
    ui.release(p)
}
