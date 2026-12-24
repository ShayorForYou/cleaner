//! A closer look at a file, a folder or an entry of the clean-up list, on a card over the screen it was opened from.

use std::sync::Arc;

use crate::app::{Act, App, Page, Sheet};
use crate::engine::index::{Kind, kind_of};
use crate::engine::junk::Only;
use crate::engine::peek::{Line, Seen, Target, View};
use crate::engine::{calendar, files, win};
use crate::gfx::*;
use crate::screens::files::kind_icon;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;

pub struct Preview {
    target: Target,
    /// Number of the file in the index: then it can be removed, and its neighbours are a key away.
    pub file: Option<u32>,
    /// Where the way led through, to go back to.
    trail: Vec<Target>,
    serial: u64,
    seen: Option<Arc<Seen>>,
    picture: Option<Picture>,
    tall: f32,
    scroll: Scroll,
    closing: bool,
}

impl Preview {
    /// The graphics device is a new one.
    pub fn forget_picture(&mut self) {
        self.picture = None;
    }
}

const LINE: f32 = 46.0;

enum Do {
    Close,
    Back,
    Step(u32),
    Into(Target),
    Remove,
    Show,
    Open,
}

impl App {
    pub fn look_at(&mut self, ui: &mut Ui, target: Target, file: Option<u32>) {
        ui.focus = 0;
        self.ribbon.open = false;
        self.turn_preview(target, file, vec![]);
    }
    pub fn look_at_file(&mut self, ui: &mut Ui, file: u32) {
        let Some(p) = self.model.index.as_ref().map(|x| x.path(&x.files[file as usize])) else { return };
        self.look_at(ui, Target::File(p), Some(file));
    }
    fn turn_preview(&mut self, target: Target, file: Option<u32>, trail: Vec<Target>) {
        let serial = self.model.look(target.clone());
        self.preview = Some(Preview { target, file, trail, serial, seen: None, picture: None, tall: 0.0, scroll: Scroll::default(), closing: false });
    }
    pub fn preview_open(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| !p.closing)
    }
    pub fn close_preview(&mut self) {
        if let Some(p) = &mut self.preview {
            p.closing = true;
        }
    }
    /// One step back on the trail, or out.
    fn preview_back(&mut self) {
        let Some(p) = &mut self.preview else { return };
        match p.trail.pop() {
            Some(t) => {
                let trail = std::mem::take(&mut p.trail);
                self.turn_preview(t, None, trail);
            }
            None => p.closing = true,
        }
    }
    /// The file before or after this one in the list it was opened from.
    fn neighbour(&self, now: Option<u32>, step: isize) -> Option<u32> {
        let now = now?;
        let of = |v: &[u32]| v.iter().position(|i| *i == now).and_then(|i| v.get(i.checked_add_signed(step)?).copied());
        match self.page {
            Page::Files(_) => of(&self.files.list),
            Page::Twins => of(&self.model.twins.iter().flat_map(|t| t.iter()).flat_map(|s| s.files.iter().copied()).collect::<Vec<_>>()),
            _ => None,
        }
    }
    pub fn preview_keys(&mut self, ui: &mut Ui) {
        if ui.key(Key::Escape) {
            self.close_preview();
        }
        if ui.key(Key::Back) || ui.key(Key::Backspace) {
            self.preview_back();
        }
        for (k, step) in [(Key::Left, -1), (Key::Right, 1)] {
            if ui.key(k)
                && let Some(f) = self.neighbour(self.preview.as_ref().and_then(|p| p.file), step)
            {
                self.look_at_file(ui, f);
            }
        }
        if ui.key(Key::Delete) {
            self.remove_previewed();
        }
        // The screen below must not act on anything else that is typed.
        ui.input.keys.retain(|k| matches!(k, Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End));
        ui.input.chars.clear();
    }
    fn remove_previewed(&mut self) {
        let (Some(x), Some(f)) = (&self.model.index, self.preview.as_ref().and_then(|p| p.file)) else { return };
        if x.dead(f as usize) || self.model.leaving.contains(&f) {
            return;
        }
        let bytes = x.files[f as usize].size;
        self.ask(Sheet::Confirm {
            icon: icons::TRASH,
            title: "Remove this file?".into(),
            note: format!("{} goes to the Recycle Bin. You can put it back from there until it is emptied.", size(bytes)),
            button: "Remove",
            act: Act::Recycle(vec![f]),
        });
    }

    pub fn draw_preview(&mut self, ui: &mut Ui, w: f32, h: f32) {
        // Taken out while it is drawn, so that the app can be changed from here.
        let Some(mut p) = self.preview.take() else {
            ui.spring_from(id("preview", 1), 0.0, 0.0, SOFT);
            return;
        };
        let open = !p.closing;
        let t = ui.spring_from(id("preview", 1), 0.0, if open { 1.0 } else { 0.0 }, if open { (0.82, 300.0) } else { (1.0, 560.0) });
        if t < 0.005 && !open {
            return;
        }
        if p.seen.is_none()
            && let Some((s, seen)) = &self.model.looked
            && *s == p.serial
        {
            p.seen = Some(seen.clone());
        }
        let was = ui.live;
        ui.live &= open;
        let c = ui.c();
        let a = t.clamp(0.0, 1.0);
        let all = rect(0.0, 0.0, w, h);
        ui.p.fill(all, fade(if ui.dark { 0xFF00_0000 } else { c.shade }, 0.34 * a));
        let veil = id("preview veil", 0);
        ui.region(veil, all, false, false);
        let mut act = if ui.clicked(veil) { Some(Do::Close) } else { None };
        let r = all.center((w - 48.0).min(860.0), (h - 56.0).min(660.0));
        let s = ui.p.state();
        ui.p.dim(a);
        ui.p.zoom(0.95 + 0.05 * t, r.cx(), r.cy());
        ui.region(id("preview card", 0), r, false, false);
        ui.tile(r, radius::PANEL, c.sheet(), 30.0);
        ui.glass(r, radius::PANEL, 1.0);
        act = card(self, ui, &mut p, r).or(act);
        ui.p.restore(s);
        ui.live = was;

        let target = p.target.clone();
        self.preview = Some(p);
        match act {
            Some(Do::Close) => self.close_preview(),
            Some(Do::Back) => self.preview_back(),
            Some(Do::Step(f)) => self.look_at_file(ui, f),
            Some(Do::Into(t)) => {
                let mut trail = self.preview.as_mut().map(|p| std::mem::take(&mut p.trail)).unwrap_or_default();
                trail.push(target);
                self.turn_preview(t, None, trail);
            }
            Some(Do::Remove) => self.remove_previewed(),
            Some(Do::Show) => show(&target),
            Some(Do::Open) => {
                if let Target::File(f) = &target {
                    win::open(f);
                }
            }
            None => {}
        }
    }
}

/// Opens the folder something is in, in Explorer.
pub fn show(t: &Target) {
    match t {
        Target::File(p) => win::reveal(p),
        Target::Folder(p) => win::open(p),
        Target::Junk(i) if i.places.is_empty() => win::open_bin(),
        Target::Junk(i) => match i.places.iter().find(|p| files::stat(&p.path).is_some()) {
            Some(p) if p.only == Only::Itself => win::reveal(&p.path),
            Some(p) => win::open(&p.path),
            None => {}
        },
    }
}

fn card(app: &App, ui: &mut Ui, p: &mut Preview, r: Rect) -> Option<Do> {
    let c = ui.c();
    let mut act = None;
    let (icon, title, place) = match &p.target {
        Target::File(f) => (kind_icon(kind_of(f)), files::name_of(f).to_string(), f.clone()),
        Target::Folder(f) => (icons::FOLDER, files::name_of(f).to_string(), f.clone()),
        Target::Junk(i) => (crate::screens::clean::icon(i.group), i.name.clone(), if i.busy { "It is running, so all of this stays" } else { "This is what would go" }.into()),
    };
    // Head
    let mut x = r.x + 24.0;
    if !p.trail.is_empty() {
        if ui.icon_button(id("preview back", 0), rect(x, r.y + 22.0, 44.0, 44.0), icons::BACK, "Back") {
            act = Some(Do::Back);
        }
        x += 56.0;
    }
    ui.icon_tile_now(icon, rect(x, r.y + 22.0, 44.0, 44.0));
    if ui.icon_button(id("preview close", 0), rect(r.right() - 68.0, r.y + 22.0, 44.0, 44.0), icons::CLOSE, "Close") {
        act = Some(Do::Close);
    }
    let mut end = r.right() - 80.0;
    if p.file.is_some() {
        for (i, (step, turn, tip)) in [(1, icons::NEXT, "Next"), (-1, icons::BACK, "Previous")].into_iter().enumerate() {
            let to = app.neighbour(p.file, step);
            let q = rect(end - 44.0, r.y + 22.0, 44.0, 44.0);
            ui.faded(if to.is_some() { 1.0 } else { 0.35 }, |ui| {
                if ui.icon_button(id("preview step", i), q, turn, tip) {
                    act = to.map(Do::Step);
                }
            });
            end -= 52.0;
        }
    }
    ui.p.label(&title, LARGE, rect(x + 58.0, r.y + 21.0, end - x - 66.0, 25.0), Align::Left, c.ink);
    ui.p.label(&place, META, rect(x + 58.0, r.y + 47.0, end - x - 66.0, 18.0), Align::Left, c.muted);

    // Body
    let b = rect(r.x + 24.0, r.y + 84.0, r.w - 48.0, r.h - 84.0 - 84.0);
    ui.p.slab(b, radius::ROW, c.hair);
    let seen = p.seen.clone();
    match seen.as_deref() {
        None => {
            // Most things are there at once; only what takes a while says so.
            if ui.reveal(id("preview wait", p.serial as usize), 1.0, 180.0) >= 1.0 {
                (0..((b.h - 16.0) / (ROW + GAP)) as usize).for_each(|i| ui.placeholder(rect(b.x + 8.0, b.y + 8.0 + i as f32 * (ROW + GAP), b.w - 16.0, ROW), i));
            }
        }
        Some(s) => match &s.view {
            View::Picture { w, h, px } => {
                if p.picture.is_none() {
                    p.picture = ui.p.upload(*w, *h, px).ok();
                }
                if let Some(pic) = &p.picture {
                    let room = b.inset(10.0);
                    // Small pictures are shown larger, but not beyond recognition.
                    let k = (room.w / *w as f32).min(room.h / *h as f32).min(3.0);
                    let t = out(ui.reveal(id("preview picture", p.serial as usize), 260.0, 0.0));
                    ui.faded(t, |ui| ui.p.image(pic, b.center(*w as f32 * k, *h as f32 * k)));
                }
            }
            View::Text(text) => {
                let key = id("preview", 0);
                let content = p.tall + 32.0;
                let dy = ui.scroll(key, &mut p.scroll, b, content);
                p.tall = ui.p.paragraph(text, BODY, b.x + 20.0, b.y + 16.0 + dy, b.w - 44.0, false, c.ink);
                ui.end_scroll(key, &p.scroll, b, content);
            }
            View::List(l) if !l.is_empty() => {
                let key = id("preview", 0);
                let more = s.count.saturating_sub(l.len());
                let content = l.len() as f32 * LINE + 16.0 + if more > 0 { 40.0 } else { 0.0 };
                let dy = ui.scroll(key, &mut p.scroll, b, content);
                let first = ((-dy - 8.0) / LINE).floor().max(0.0) as usize;
                for (i, l) in l.iter().enumerate().skip(first).take((b.h / LINE) as usize + 2) {
                    if line(ui, l, i, rect(b.x + 8.0, b.y + 8.0 + dy + i as f32 * LINE, b.w - 22.0, LINE)) {
                        act = Some(Do::Into(if l.dir { Target::Folder(l.path.clone()) } else { Target::File(l.path.clone()) }));
                    }
                }
                if more > 0 {
                    ui.p.label(&format!("and {} more", number(more as u64)), META, rect(b.x, b.y + dy + content - 44.0, b.w, 30.0), Align::Center, c.muted);
                }
                ui.end_scroll(key, &p.scroll, b, content);
            }
            _ => {
                let (t, d) = match (&s.view, &p.target) {
                    _ if !s.there => ("Not there", "It is gone, or Windows does not let anyone look inside."),
                    (View::Cloud, _) => ("In the cloud", "Only its name is on this computer. Looking inside would download it."),
                    (View::List(_), Target::Junk(_)) => ("Nothing to remove", "Everything here is in use, too new, or kept by you."),
                    (View::List(_), _) => ("Empty", "Nothing is in this folder."),
                    _ => ("No preview", "Windows has no picture of this file."),
                };
                ui.empty(b, icon, t, d);
            }
        },
    }

    // Foot
    let y = r.bottom() - 68.0;
    let mut x = r.right() - 24.0;
    let mut button = |ui: &mut Ui, n: usize, w: f32, text: &str, icon, quiet, on| {
        x -= w;
        let hit = ui.main_button(id("preview do", n), rect(x, y, w, 48.0), text, icon, quiet, on);
        x -= 10.0;
        hit
    };
    if let Some(f) = p.file {
        let leaving = app.model.leaving.contains(&f);
        let on = !leaving && app.model.index.as_ref().is_some_and(|x| !x.dead(f as usize));
        if button(ui, 0, 142.0, if leaving { "On its way" } else { "Remove" }, Some(icons::TRASH), false, on) {
            act = Some(Do::Remove);
        }
    }
    if button(ui, 1, 168.0, if matches!(p.target, Target::File(_)) { "Show in folder" } else { "Open folder" }, None, true, true) {
        act = Some(Do::Show);
    }
    // Programs and scripts are not started from here.
    if let Target::File(f) = &p.target
        && !matches!(kind_of(f), Kind::Installer | Kind::Other)
        && button(ui, 2, 92.0, "Open", None, true, true)
    {
        act = Some(Do::Open);
    }
    if let Some(s) = &p.seen
        && s.there
    {
        let when = if s.modified > 0 { calendar::ago(s.modified, files::now(), app.model.offset) } else { String::new() };
        let (a, b) = match &p.target {
            Target::File(_) => (size(s.size), when),
            Target::Folder(_) => (count(s.count, "entry"), format!("{} in its own files", size(s.size))),
            Target::Junk(_) => (size(s.size), count(s.count, "file")),
        };
        ui.p.label(&a, BODY, rect(r.x + 28.0, y + 5.0, x - r.x - 36.0, 20.0), Align::Left, c.ink);
        ui.p.label(&b, META, rect(r.x + 28.0, y + 26.0, x - r.x - 36.0, 18.0), Align::Left, c.muted);
    }
    act
}

fn line(ui: &mut Ui, l: &Line, i: usize, r: Rect) -> bool {
    let c = ui.c();
    let p = ui.press(id("preview line", i), r.inset(1.0), 14.0, 0.99);
    ui.p.slab(r.inset(1.0), 14.0, fade(c.ink, 0.05 * p.hover));
    ui.icon(if l.dir { icons::FOLDER } else { kind_icon(kind_of(&l.name)) }, rect(r.x + 10.0, r.y, 24.0, r.h), 18.0, c.ink);
    let tail = if l.dir { "Folder".to_string() } else { size(l.size) };
    let tw = ui.p.label(&tail, META, rect(r.right() - 134.0, r.y, 120.0, r.h), Align::Right, c.muted);
    ui.p.label(&l.name, BODY, rect(r.x + 46.0, r.y, r.w - 78.0 - tw, r.h), Align::Left, c.ink);
    ui.release(p)
}
