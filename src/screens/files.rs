//! Lists of files, and sets of files that are the same.

use std::collections::HashSet;

use crate::app::{Act, App, Page, Sheet, shelf_icon};
use crate::engine::index::{Kind as Type, Shelf};
use crate::engine::tasks::Kind;
use crate::engine::{calendar, files, win};
use crate::gfx::*;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

#[derive(Default)]
pub struct State {
    pub field: Field,
    sort: usize,
    /// The list as shown, and what it was made from.
    pub list: Vec<u32>,
    sum: u64,
    made: Option<(i64, usize, String, usize)>,
}

pub fn kind_icon(k: Type) -> &'static str {
    shelf_icon(match k {
        Type::Image => Shelf::Images,
        Type::Video => Shelf::Videos,
        Type::Audio => Shelf::Audio,
        Type::Document => Shelf::Documents,
        Type::Archive => Shelf::Archives,
        Type::Installer => Shelf::Installers,
        Type::Other => Shelf::All,
    })
}

/// The last two folders of a path: enough to know where it is.
fn short(folder: &str) -> String {
    let p: Vec<&str> = folder.split('\\').filter(|p| !p.is_empty()).collect();
    if p.len() <= 2 { folder.to_string() } else { p[p.len() - 2..].join(" › ") }
}

impl App {
    fn make_list(&mut self, shelf: Shelf) {
        let Some(x) = &self.model.index else {
            self.files.list.clear();
            self.files.made = None;
            return;
        };
        let key = (x.at, x.gone, self.files.field.text.to_lowercase(), self.files.sort);
        if self.files.made.as_ref() == Some(&key) {
            return;
        }
        let mut v = match self.files.sort {
            2 => x.by_name().iter().copied().filter(|i| !x.dead(*i as usize) && shelf.holds(&x.files[*i as usize])).collect(),
            _ => shelf.list(x), // by size, like the index itself
        };
        if !key.2.is_empty() {
            let found = x.matching(&key.2, short);
            v.retain(|i| found(*i));
        }
        if self.files.sort == 1 {
            v.sort_by_key(|i| x.files[*i as usize].modified());
        }
        self.files.sum = v.iter().map(|i| x.files[*i as usize].size).sum();
        self.files.list = v;
        self.files.made = Some(key);
    }

    fn ask_recycle(&mut self) {
        let Some(x) = &self.model.index else { return };
        let mut v: Vec<u32> = self.chosen.iter().copied().collect();
        v.sort_unstable();
        let sum: u64 = v.iter().map(|i| x.files[*i as usize].size).sum();
        self.ask(Sheet::Confirm {
            icon: icons::TRASH,
            title: format!("Remove {}?", count(v.len(), "file")),
            note: format!("{} goes to the Recycle Bin. You can put it back from there until it is emptied.", size(sum)),
            button: "Remove",
            act: Act::Recycle(v),
        });
    }

    /// Slides up while something is chosen.
    fn choice_bar(&mut self, ui: &mut Ui, a: Rect) {
        let n = self.chosen.len();
        let t = ui.spring(id("choice", 0), if n > 0 { 1.0 } else { 0.0 }, SOFT);
        if t < 0.01 {
            return;
        }
        let c = ui.c();
        let sum: u64 = self.model.index.as_ref().map_or(0, |x| self.chosen.iter().map(|i| x.files[*i as usize].size).sum());
        let r = rect(a.cx() - (a.w / 2.0).min(250.0), a.bottom() - 62.0 + (1.0 - t) * 100.0, a.w.min(500.0), 64.0);
        ui.region(id("choice body", 0), r, false, false);
        ui.tile(r, radius::CARD, c.sheet(), 20.0);
        ui.glass(r, radius::CARD, 1.2);
        ui.rolling_label(id("choice n", 0), &count(n, "file"), BODY, rect(r.x + 24.0, r.y + 12.0, 180.0, 20.0), Align::Left, c.ink);
        ui.rolling_label(id("choice size", 0), &size(sum), META, rect(r.x + 24.0, r.y + 33.0, 180.0, 18.0), Align::Left, c.muted);
        if ui.main_button(id("choice no", 0), rect(r.right() - 282.0, r.y + 10.0, 96.0, 44.0), "Clear", None, true, n > 0) {
            self.chosen.clear();
        }
        if ui.main_button(id("choice yes", 0), rect(r.right() - 178.0, r.y + 10.0, 166.0, 44.0), "Remove", Some(icons::TRASH), false, n > 0) || n > 0 && !ui.typing() && ui.key(Key::Delete) {
            self.ask_recycle();
        }
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect, shelf: Shelf) {
    app.make_list(shelf);
    let ready = app.model.index.is_some();
    let n = app.files.list.len();
    let note = if ready { format!("{}  ·  {}", count(n, "file"), size(app.files.sum)) } else { "Looking".into() };
    let page = Page::Files(shelf);
    let b = app.head(ui, a, page, &note);
    let (q, b) = App::controls(a, b, 544.0);
    ui.enter(1, 14.0, |ui| {
        let mut f = std::mem::take(&mut app.files.field);
        ui.search(id("files find", 0), rect(q.x + 244.0, q.y, q.w - 244.0, 44.0), &mut f, &["Search by name", "Search by folder"]);
        app.files.field = f;
        if let Some(s) = ui.segmented(id("files sort", 0), rect(q.x, q.y, 230.0, 44.0), &["Size", "Oldest", "Name"], app.files.sort) {
            app.files.sort = s;
        }
    });
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0);
    if !ready {
        for i in 0..8 {
            ui.placeholder(rect(b.x, b.y + i as f32 * (ROW + GAP), b.w, ROW), i);
        }
        return;
    }
    if n == 0 {
        let (t, d) = if app.files.field.text.is_empty() { ("Nothing here", "No file on this PC fits this list.") } else { ("No match", "Try a part of the name, or of the folder it is in.") };
        ui.empty(view, page.icon(), t, d);
        return;
    }
    if !ui.typing() && ui.key(Key::All) {
        app.chosen = app.files.list.iter().copied().filter(|i| !app.model.leaving.contains(i)).collect();
    }
    let step = ROW + GAP;
    let content = n as f32 * step + 84.0;
    let (now, offset) = (files::now(), app.model.offset);
    app.scrolled(ui, page.key(), view, content, |app, ui, dy| {
        let x = app.model.index.clone().unwrap();
        // Only what can be seen is drawn, however long the list is.
        let first = ((-dy / step).floor().max(0.0) as usize).min(n);
        let last = (((view.h - dy) / step).ceil() as usize).min(n);
        for i in first..last {
            let fid = app.files.list[i];
            let f = &x.files[fid as usize];
            let y = view.y + dy + i as f32 * step;
            let r = rect(b.x, y, b.w, ROW);
            let edge = ui.edge(y, step, view);
            // On its way to the bin already.
            let leaving = app.model.leaving.contains(&fid);
            ui.enter(1 + i - first, 26.0, |ui| {
                ui.faded(if leaving { edge * 0.45 } else { edge }, |ui| {
                    let k = id("file", fid as usize);
                    let note = format!("{}  ·  {}", short(x.folder(f)), calendar::ago(f.modified(), now, offset));
                    let p = ui.row(k, r, &Row { icon: kind_icon(f.kind), title: x.name(f), note: &note, value: &if leaving { "On its way".to_string() } else { size(f.size) }, trailing: 40.0, before: 84.0, ..Default::default() });
                    let on = app.chosen.contains(&fid);
                    ui.check(k ^ 7, r.right() - 34.0, r.cy(), on);
                    let hover = p.hover;
                    if ui.doubled(k) {
                        win::open(&x.path(f));
                    }
                    let hit = ui.release(p);
                    if peek(ui, k ^ 10, r.right() - 182.0, r.cy(), hover, true) {
                        app.look_at_file(ui, fid);
                    } else if peek(ui, k ^ 8, r.right() - 218.0, r.cy(), hover, false) {
                        win::reveal(&x.path(f));
                    } else if hit && !leaving && !app.chosen.remove(&fid) {
                        app.chosen.insert(fid);
                    }
                });
            });
        }
    });
    app.choice_bar(ui, a);
}

/// A small button in a row. The one for a preview is always there, the one for Explorer while the pointer is over the row.
pub fn peek(ui: &mut Ui, k: Id, x: f32, cy: f32, hover: f32, preview: bool) -> bool {
    let t = ui.tween(k ^ 1, if hover > 0.3 || ui.over(k) || ui.ring && ui.focus == k { 1.0 } else { 0.0 }, 160.0, out);
    if t <= 0.0 && !preview {
        return false;
    }
    let mut hit = false;
    ui.faded(if preview { 0.6 + 0.4 * t } else { t }, |ui| {
        let r = rect(x, cy - 16.0, 32.0, 32.0);
        let p = ui.press(k, r, 11.0, 0.88);
        let c = ui.c();
        ui.p.slab(r, 11.0, fade(mix(c.hair, fade(c.ink, 0.14), p.hover), t));
        ui.icon(if preview { icons::EYE } else { icons::FOLDER }, r, 16.0, c.ink);
        ui.hint(&p, if preview { "Preview" } else { "Open its folder" });
        hit = ui.release(p);
    });
    hit
}

const FILE: f32 = 50.0;
const TOP: f32 = 56.0;

pub fn twins(app: &mut App, ui: &mut Ui, a: Rect) {
    app.model.look_for_twins(); // when the index came in after the page was opened
    let sets = app.model.twins.clone();
    let spare: u64 = sets.iter().flat_map(|s| s.iter()).map(|s| s.spare()).sum();
    let note = match &sets {
        Some(s) => format!("{}  ·  {} in copies", count(s.len(), "set"), size(spare)),
        None => app.model.tasks.of(Kind::Twins).and_then(|t| t.part()).map_or("Comparing".into(), |p| format!("Comparing  ·  {:.0}%", p * 100.0)),
    };
    let b = app.head(ui, a, Page::Twins, &note);
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 20.0);
    let Some(sets) = sets else {
        for i in 0..7 {
            ui.placeholder(rect(b.x, b.y + i as f32 * (ROW + GAP), b.w, ROW), i);
        }
        ui.wake_in(0.25);
        return;
    };
    if sets.is_empty() {
        ui.empty(view, icons::TWINS, "No duplicates", "No two larger files have the same content.");
        return;
    }
    let copies: HashSet<u32> = sets.iter().flat_map(|s| s.files[1..].iter().copied()).filter(|f| !app.model.leaving.contains(f)).collect();
    ui.enter(1, 14.0, |ui| {
        let all = copies == app.chosen;
        let text = if all { "Choose none" } else { "Choose all copies" };
        if ui.main_button(id("all copies", 0), rect(a.right() - 190.0, a.y + 4.0, 190.0, 44.0), text, None, true, true) {
            app.chosen = if all { HashSet::new() } else { copies };
        }
    });
    let tall = |n: usize| TOP + FILE * n as f32 + 12.0 + 14.0;
    let content = sets.iter().map(|s| tall(s.files.len())).sum::<f32>() + 90.0;
    let (now, offset) = (files::now(), app.model.offset);
    app.scrolled(ui, Page::Twins.key(), view, content, |app, ui, dy| {
        let Some(x) = app.model.index.clone() else { return };
        let mut y = view.y + dy;
        let mut shown = 0;
        for s in sets.iter() {
            let h = tall(s.files.len());
            if y + h > view.y && y < view.bottom() {
                shown += 1;
                let r = rect(b.x, y, b.w, h - 14.0);
                ui.enter(shown, 26.0, |ui| set(app, ui, &x, s, r, now, offset));
            }
            y += h;
        }
    });
    app.choice_bar(ui, a);
}

fn set(app: &mut App, ui: &mut Ui, x: &crate::engine::index::Index, s: &crate::engine::twins::Set, r: Rect, now: i64, offset: i64) {
    let c = ui.c();
    let first = &x.files[s.files[0] as usize];
    ui.glass(r, radius::CARD, 1.0);
    ui.icon_tile_now(kind_icon(first.kind), rect(r.x + 12.0, r.y + 10.0, 40.0, 40.0));
    ui.row_text(rect(r.x, r.y, r.w, 60.0), 64.0, &Row { title: x.name(first), note: &format!("{} each", size(s.size)), value: &format!("{} spare", size(s.spare())), ..Default::default() });
    for (i, fid) in s.files.iter().enumerate() {
        let f = &x.files[*fid as usize];
        let q = rect(r.x + 52.0, r.y + TOP + 6.0 + i as f32 * FILE, r.w - 60.0, FILE);
        let k = id("twin", *fid as usize);
        let p = ui.press(k, q.inset(2.0), 14.0, 0.99);
        ui.p.slab(q.inset(2.0), 14.0, fade(c.ink, 0.045 * p.hover));
        // Files that are on their way to the bin already count as chosen, and stay so.
        let leaving = app.model.leaving.contains(fid);
        let on = leaving || app.chosen.contains(fid);
        let gone = ui.tween(k ^ 3, if on { 1.0 } else { 0.0 }, 220.0, out);
        ui.p.label(x.name(f), BODY, rect(q.x + 12.0, q.y + 6.0, q.w - 190.0, 20.0), Align::Left, mix(c.ink, c.faint, gone));
        ui.p.label(&format!("{}  ·  {}", short(x.folder(f)), calendar::ago(f.modified(), now, offset)), META, rect(q.x + 12.0, q.y + 26.0, q.w - 190.0, 18.0), Align::Left, c.muted);
        // Where only one is left unticked, that is the one that stays, and it cannot be ticked as well.
        let last = !on && s.files.iter().filter(|f| !app.chosen.contains(f) && !app.model.leaving.contains(f)).count() == 1;
        let stay = ui.tween(k ^ 4, if last { 1.0 } else { 0.0 }, 260.0, out);
        if stay > 0.0 {
            ui.faded(stay, |ui| {
                ui.accent_chip(k ^ 5, q.right() - 42.0, q.cy() - 13.0, "Stays");
            });
        }
        ui.faded(1.0 - stay, |ui| ui.check(k ^ 7, q.right() - 26.0, q.cy(), on));
        let hover = p.hover;
        let hit = ui.release(p);
        if peek(ui, k ^ 10, q.right() - 122.0, q.cy(), hover, true) {
            app.look_at_file(ui, *fid);
        } else if peek(ui, k ^ 8, q.right() - 158.0, q.cy(), hover, false) {
            win::reveal(&x.path(f));
        } else if hit && !last && !leaving && !app.chosen.remove(fid) {
            app.chosen.insert(*fid);
        }
    }
}
