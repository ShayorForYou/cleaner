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
        let Some(x) = self.model.index.as_ref().filter(|x| x.full) else {
            self.files.list.clear();
            self.files.made = None;
            return;
        };
        let key = (x.at, x.gone, self.files.field.text.to_lowercase(), self.files.sort);
        if self.files.made.as_ref() == Some(&key) {
            return;
        }
        let mut v = shelf.list(x); // by size, like the index itself
        if !key.2.is_empty() {
            let found = x.matching(&key.2, short);
            v.retain(|i| found(*i));
        }
        match self.files.sort {
            1 => v.sort_by_key(|i| x.files[*i as usize].modified()),
            2 => x.sort_by_name(&mut v),
            _ => {}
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
        let r = rect(a.cx() - (a.w / 2.0).min(200.0), a.bottom() - 50.0 + (1.0 - t) * 90.0, a.w.min(400.0), 52.0);
        ui.region(id("choice body", 0), r, false, false);
        ui.tile(r, radius::CARD, c.sheet(), 20.0);
        ui.glass(r, radius::CARD, 1.2);
        ui.rolling_label(id("choice n", 0), &count(n, "file"), BODY, rect(r.x + 18.0, r.y + 9.0, 150.0, 18.0), Align::Left, c.ink);
        ui.rolling_label(id("choice size", 0), &size(sum), META, rect(r.x + 18.0, r.y + 27.0, 150.0, 16.0), Align::Left, c.muted);
        if ui.main_button(id("choice no", 0), rect(r.right() - 208.0, r.y + 8.0, 76.0, 36.0), "Clear", None, true, n > 0) {
            self.chosen.clear();
        }
        if ui.main_button(id("choice yes", 0), rect(r.right() - 124.0, r.y + 8.0, 116.0, 36.0), "Remove", Some(icons::TRASH), false, n > 0) || n > 0 && !ui.typing() && ui.key(Key::Delete) {
            self.ask_recycle();
        }
    }
}

/// With enough room a file is a single line with its parts below each other, and more of them fit.
const COLUMNS: Columns = Columns { left: TEXT, right: 112.0, shares: &[0.42, 0.30, 0.14, 0.14], names: &["Name", "Folder", "Changed", "Size"] };

pub fn draw(app: &mut App, ui: &mut Ui, a: Rect, shelf: Shelf) {
    app.make_list(shelf);
    let ready = app.model.index.as_ref().is_some_and(|x| x.full);
    let n = app.files.list.len();
    let note = if ready { format!("{}  ·  {}", count(n, "file"), size(app.files.sum)) } else { "Looking".into() };
    let page = Page::Files(shelf);
    let b = app.head(ui, a, page, &note);
    let (q, b) = App::controls(a, b, (a.w - 240.0).clamp(420.0, 540.0));
    // Everything the list shows, so after a search only what was found. What was chosen before stays chosen.
    let free = |app: &App| -> Vec<u32> { app.files.list.iter().copied().filter(|i| !app.model.leaving.contains(i)).collect() };
    let all = !app.chosen.is_empty() && n > 0 && app.files.list.iter().all(|i| app.chosen.contains(i) || app.model.leaving.contains(i));
    ui.enter(1, 14.0, |ui| {
        let find = rect(q.x + 184.0, q.y, q.w - 184.0 - 106.0, CONTROL);
        let mut f = std::mem::take(&mut app.files.field);
        ui.search(id("files find", 0), find, &mut f, if find.w < 210.0 { "Search" } else { "Search by name or folder" });
        app.files.field = f;
        if let Some(s) = ui.segmented(id("files sort", 0), rect(q.x, q.y, 176.0, CONTROL), &["Size", "Oldest", "Name"], app.files.sort) {
            app.files.sort = s;
        }
        if ui.main_button(id("all files", 0), rect(q.right() - 98.0, q.y, 98.0, CONTROL), if all { "Select none" } else { "Select all" }, None, true, n > 0) {
            for i in free(app) {
                if all { app.chosen.remove(&i) } else { app.chosen.insert(i) };
            }
        }
    });
    let wide = b.w >= WIDE;
    let h = if wide { 40.0 } else { ROW };
    if !ready {
        return ui.waiting(b, h);
    }
    if n == 0 {
        let (t, d) = if app.files.field.text.is_empty() { ("Nothing here", "No file on this PC fits this list.") } else { ("No match", "Try a part of the name, or of the folder it is in.") };
        ui.empty(b, page.icon(), t, d);
        return;
    }
    if !ui.typing() && ui.key(Key::All) {
        app.chosen.extend(free(app));
    }
    let (now, offset) = (files::now(), app.model.offset);
    let Some(x) = app.model.index.clone() else { return };
    app.listed(ui, page.key(), b, n, h, 64.0, wide.then_some(&COLUMNS), |app, ui, i, r| {
        let fid = app.files.list[i];
        let f = &x.files[fid as usize];
        // On its way to the bin already.
        let leaving = app.model.leaving.contains(&fid);
        ui.faded(if leaving { 0.45 } else { 1.0 }, |ui| {
            let k = id("file", fid as usize);
            let p = ui.line(k, r, i == 0);
            ui.perked(p.hover, icon_place(r), |ui| ui.icon_tile_now(kind_icon(f.kind), icon_place(r)));
            let (name, folder, when) = (x.name(f), short(x.folder(f)), calendar::ago(f.modified(), now, offset));
            let value = if leaving { "On its way".to_string() } else { size(f.size) };
            if wide {
                ui.columns(r, &COLUMNS, &[name, &folder, &when, &value], false);
            } else {
                ui.row_text(r, TEXT, &Row { title: name, note: &format!("{folder}  ·  {when}"), value: &value, trailing: 98.0, ..Default::default() });
            }
            let on = app.chosen.contains(&fid);
            ui.check(k ^ 7, r.right() - 26.0, r.cy(), on);
            let hover = p.hover;
            if ui.doubled(k) {
                win::open(&x.path(f));
            }
            let hit = ui.release(p);
            if peek(ui, k ^ 10, r.right() - 72.0, r.cy(), hover, true) {
                app.look_at_file(ui, fid);
            } else if peek(ui, k ^ 8, r.right() - 104.0, r.cy(), hover, false) {
                win::reveal(&x.path(f));
            } else if hit && !leaving && !app.chosen.remove(&fid) {
                app.chosen.insert(fid);
            }
        });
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
        let r = rect(x, cy - 14.0, 28.0, 28.0);
        let p = ui.press(k, r, 9.0, 0.88);
        let c = ui.c();
        ui.p.slab(r, 9.0, fade(mix(c.hair, fade(c.ink, 0.14), p.hover), t));
        ui.icon(if preview { icons::EYE } else { icons::FOLDER }, r, 14.0, c.ink);
        ui.hint(&p, if preview { "Preview" } else { "Open its folder" });
        hit = ui.release(p);
    });
    hit
}

const GUTTER: f32 = 10.0;
const FILE: f32 = 40.0;
const TOP: f32 = 44.0;

pub fn twins(app: &mut App, ui: &mut Ui, a: Rect) {
    app.model.look_for_twins(); // when the index came in after the page was opened
    let sets = app.model.twins.clone().filter(|_| app.model.index.as_ref().is_some_and(|x| x.full));
    let spare: u64 = sets.iter().flat_map(|s| s.iter()).map(|s| s.spare()).sum();
    let note = match &sets {
        Some(s) => format!("{}  ·  {} in copies", count(s.len(), "set"), size(spare)),
        None => app.model.tasks.of(Kind::Twins).and_then(|t| t.part()).map_or("Comparing".into(), |p| format!("Comparing  ·  {:.0}%", p * 100.0)),
    };
    let b = app.head(ui, a, Page::Twins, &note);
    let view = rect(b.x - 8.0, b.y, b.w + 16.0, b.h + 12.0);
    let Some(sets) = sets else {
        ui.waiting(b, ROW);
        ui.wake_in(0.5);
        return;
    };
    if sets.is_empty() {
        ui.empty(view, icons::TWINS, "No duplicates", "No two larger files have the same content.");
        return;
    }
    let copies: HashSet<u32> = sets.iter().flat_map(|s| s.files[1..].iter().copied()).filter(|f| !app.model.leaving.contains(f)).collect();
    ui.enter(1, 14.0, |ui| {
        let all = copies == app.chosen;
        let text = if all { "Select none" } else { "Select all copies" };
        if ui.main_button(id("all copies", 0), rect(a.right() - 150.0, a.y + 2.0, 150.0, CONTROL), text, None, true, true) {
            app.chosen = if all { HashSet::new() } else { copies };
        }
    });
    let tall = |n: usize| TOP + FILE * n as f32 + 6.0;
    // One below the other, or in two columns where the next one goes to the shorter.
    let n = if b.w >= WIDE { 2 } else { 1 };
    let w = (b.w - GUTTER * (n - 1) as f32) / n as f32;
    let mut ends = [0.0f32; 2];
    let spots: Vec<Rect> = sets
        .iter()
        .map(|s| {
            let i = (n == 2 && ends[1] < ends[0]) as usize;
            let r = rect(b.x + i as f32 * (w + GUTTER), ends[i], w, tall(s.files.len()));
            ends[i] += r.h + GUTTER;
            r
        })
        .collect();
    let content = ends[0].max(ends[1]) + 64.0;
    let (now, offset) = (files::now(), app.model.offset);
    app.scrolled(ui, Page::Twins.key(), view, content, |app, ui, dy| {
        let Some(x) = app.model.index.clone() else { return };
        let mut shown = 0;
        for (s, r) in sets.iter().zip(&spots) {
            let r = r.off(0.0, view.y + dy);
            if r.bottom() > view.y && r.y < view.bottom() {
                shown += 1;
                ui.enter(shown, 16.0, |ui| set(app, ui, &x, s, r, now, offset));
            }
        }
    });
    app.choice_bar(ui, a);
}

fn set(app: &mut App, ui: &mut Ui, x: &crate::engine::index::Index, s: &crate::engine::twins::Set, r: Rect, now: i64, offset: i64) {
    let c = ui.c();
    let first = &x.files[s.files[0] as usize];
    ui.glass(r, radius::CARD, 1.0);
    ui.icon_tile_now(kind_icon(first.kind), rect(r.x + 12.0, r.y + 8.0, 30.0, 30.0));
    ui.row_text(rect(r.x, r.y, r.w, 46.0), TEXT, &Row { title: x.name(first), note: &format!("{} each", size(s.size)), value: &format!("{} spare", size(s.spare())), ..Default::default() });
    for (i, fid) in s.files.iter().enumerate() {
        let f = &x.files[*fid as usize];
        let q = rect(r.x + TEXT - 10.0, r.y + TOP + i as f32 * FILE, r.w - TEXT + 4.0, FILE);
        let k = id("twin", *fid as usize);
        let p = ui.cell(k, q.inset(1.0), 10.0);
        // Files that are on their way to the bin already count as chosen, and stay so.
        let leaving = app.model.leaving.contains(fid);
        let on = leaving || app.chosen.contains(fid);
        let gone = ui.tween(k ^ 3, if on { 1.0 } else { 0.0 }, 220.0, out);
        ui.p.label(x.name(f), BODY, rect(q.x + 10.0, q.y + 3.0, q.w - 160.0, 18.0), Align::Left, mix(c.ink, c.faint, gone));
        ui.p.label(&format!("{}  ·  {}", short(x.folder(f)), calendar::ago(f.modified(), now, offset)), META, rect(q.x + 10.0, q.y + 20.0, q.w - 160.0, 16.0), Align::Left, c.muted);
        // Where only one is left unticked, that is the one that stays, and it cannot be ticked as well.
        let last = !on && s.files.iter().filter(|f| !app.chosen.contains(f) && !app.model.leaving.contains(f)).count() == 1;
        let stay = ui.tween(k ^ 4, if last { 1.0 } else { 0.0 }, 260.0, out);
        if stay > 0.0 {
            ui.faded(stay, |ui| {
                ui.accent_chip(k ^ 5, q.right() - 32.0, q.cy() - 11.0, "Stays");
            });
        }
        ui.faded(1.0 - stay, |ui| ui.check(k ^ 7, q.right() - 20.0, q.cy(), on));
        let hover = p.hover;
        let hit = ui.release(p);
        if peek(ui, k ^ 10, q.right() - 96.0, q.cy(), hover, true) {
            app.look_at_file(ui, *fid);
        } else if peek(ui, k ^ 8, q.right() - 128.0, q.cy(), hover, false) {
            win::reveal(&x.path(f));
        } else if hit && !last && !leaving && !app.chosen.remove(fid) {
            app.chosen.insert(*fid);
        }
    }
}
