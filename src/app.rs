//! The app between the model and the window: which screen is open, how screens hand over to each other, sheets,
//! messages and the theme.

use std::collections::{HashMap, HashSet};

use crate::engine::index::Shelf;
use crate::engine::store::Every;
use crate::engine::suggest::Do;
use crate::engine::update::{self, State};
use crate::engine::{Done, win};
use crate::gfx::*;
use crate::model::{Model, Said};
use crate::screens;
use crate::ui::kit::*;
use crate::ui::theme::*;
use crate::ui::*;
use crate::window::{Ask, STRIP};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Home,
    Clean,
    Files(Shelf),
    Twins,
    Apps,
    Startup,
    System,
    Storage,
    History,
    Settings,
}

impl Page {
    pub fn icon(self) -> &'static str {
        match self {
            Page::Home => icons::GRID,
            Page::Clean => icons::SPARKLE,
            Page::Files(s) => shelf_icon(s),
            Page::Twins => icons::TWINS,
            Page::Apps => icons::GRID,
            Page::Startup => icons::ROCKET,
            Page::System => icons::PULSE,
            Page::Storage => icons::DISK,
            Page::History => icons::CLOCK,
            Page::Settings => icons::TUNE,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Page::Home => "Cleaner",
            Page::Clean => "Clean up",
            Page::Files(s) => s.title(),
            Page::Twins => "Duplicates",
            Page::Apps => "Apps",
            Page::Startup => "Startup",
            Page::System => "System",
            Page::Storage => "Storage",
            Page::History => "History",
            Page::Settings => "Settings",
        }
    }
    fn mood(self) -> Mood {
        match self {
            Page::Home => HOME,
            Page::Clean | Page::Twins | Page::Files(_) => BROWSE,
            Page::History | Page::System => ACTIVITY,
            _ => DETAIL,
        }
    }
    /// Key of its icon, which flies between the card on the home screen and the head of the page.
    pub fn key(self) -> Id {
        id(self.title(), 0xF17)
    }
}

pub fn shelf_icon(s: Shelf) -> &'static str {
    match s {
        Shelf::Large => icons::LARGE,
        Shelf::Downloads => icons::EXPORT,
        Shelf::Screenshots => icons::FRAME,
        Shelf::Installers => icons::BOX,
        Shelf::Images => icons::IMAGE,
        Shelf::Videos => icons::VIDEO,
        Shelf::Audio => icons::MUSIC,
        Shelf::Documents => icons::TEXT,
        Shelf::Archives => icons::LAYERS,
        Shelf::All => icons::FILE,
    }
}

/// Something a sheet or a message can lead to.
#[derive(Clone, PartialEq)]
pub enum Act {
    Clean,
    EmptyBin,
    Recycle(Vec<u32>),
    /// The command, and the button that asked for it.
    Uninstall(String, Id),
    OpenBin,
    /// The page about a version.
    News(String),
    /// End the program although it is still at work.
    Quit,
}

#[derive(Clone, PartialEq)]
pub enum Sheet {
    Welcome,
    Confirm { icon: &'static str, title: String, note: String, button: &'static str, act: Act },
}

pub struct Toast {
    text: String,
    act: Option<(&'static str, Act)>,
    since: f64,
}

/// How long the mark has the window for itself, and how long it takes to leave, in seconds.
const SPLASH: f32 = 0.85;
const LEAVE: f32 = 0.26;

/// What a screen has for itself. On very large displays it does not spread any further.
fn area(w: f32, h: f32) -> Rect {
    let aw = (w - 32.0).min(1480.0);
    rect((w - aw) / 2.0, STRIP + 4.0, aw, h - STRIP - 20.0)
}

fn welcome_mark(card: Rect) -> Rect {
    rect(card.cx() - 26.0, card.y + 24.0, 52.0, 52.0)
}

/// The broom gives one sweep, a glint stays behind, and the name comes up below.
fn opening(ui: &mut Ui, x: f32, y: f32, t: f32) {
    let c = ui.c();
    let part = |from: f32, long: f32| ((t - from) / long).clamp(0.0, 1.0);
    let come = out(part(0.0, 0.34));
    ui.p.glow(x, y - 20.0, 150.0, &Palette::light(fade(c.glow_white, 0.9 * come)));
    let p = part(0.04, 0.72);
    let swing = -(p * 2.5 * std::f32::consts::PI).cos() * (1.0 - p) * (1.0 - p);
    let q = part(0.58, 0.36) - 1.0;
    let glint = if q <= -1.0 { 0.0 } else { 1.0 + 2.7 * q * q * q + 1.7 * q * q };
    let s = ui.p.state();
    ui.p.dim(come);
    ui.p.zoom(0.90 + 0.10 * come, x, y - 20.0);
    ui.mark_now(rect(x - 40.0, y - 60.0, 80.0, 80.0), swing, glint);
    ui.p.restore(s);
    name(ui, x, y + 44.0, t);
}

/// The name, letter by letter.
fn name(ui: &mut Ui, x: f32, y: f32, t: f32) {
    const NAME: &str = "Cleaner";
    let c = ui.c();
    let left = x - ui.p.measure(NAME, DISPLAY).0 / 2.0;
    let was = std::mem::replace(&mut ui.p.moving, true);
    for i in 0..NAME.len() {
        let e = out(((t - 0.30 - i as f32 * 0.03) / 0.45).clamp(0.0, 1.0));
        if e > 0.0 {
            let dx = ui.p.measure(&NAME[..i], DISPLAY).0;
            ui.p.text(&NAME[i..i + 1], DISPLAY, left + dx, y + 14.0 * (1.0 - e), fade(c.ink, e));
        }
    }
    ui.p.moving = was;
}

pub struct App {
    pub model: Model,
    pub asks: Vec<Ask>,
    pub maximise_button: Rect,
    /// A message for the tray.
    pub notice: Option<(String, String)>,

    pub page: Page,
    back: Vec<Page>,
    /// The page that is leaving, and since when.
    old: Option<(Page, f64)>,
    slot: usize,
    sheet: Option<Sheet>,
    /// Kept while the sheet closes.
    last_sheet: Option<Sheet>,
    toast: Option<Toast>,
    pub ribbon: screens::ribbon::State,
    pub preview: Option<screens::preview::Preview>,
    /// The person knows that work is stopped by quitting.
    leave: bool,
    /// What the buttons at the right end of the strip take.
    pub strip: f32,
    /// The window is on the screen and not in the tray.
    shown: bool,
    dark: bool,
    spread: Option<f64>,
    /// Where the new theme spreads from, when not from its button.
    pub theme_from: Option<(f32, f32)>,
    fresh: bool,
    /// Seconds since the program opened, while the splash plays.
    splash: Option<f32>,
    /// How far the mark had come when it began to leave.
    drawn: f32,

    pub scrolls: HashMap<Id, Scroll>,
    pub unfolded: HashSet<crate::engine::junk::Group>,
    pub files: screens::files::State,
    pub chosen: HashSet<u32>,
    pub apps_field: Field,
    pub apps_sort: usize,
    /// While an uninstaller runs, the list is read again every few seconds until this time.
    pub apps_until: f64,
    pub apps_next: f64,
    /// Which suggestions are on the first screen, and since when they stand like that.
    pub order: (Id, f64),
    /// Buttons that were pressed and whose work belongs to another program, and until when they say so.
    pub begun: Vec<(Id, f64)>,
    pub range: usize,
    pub at: usize,
    /// Number and size of the files on each shelf, for the cards.
    pub sums: HashMap<Shelf, (usize, u64)>,
    pub pictures: HashMap<String, Picture>,
    pub pictures_of: u64,
    pub loads: Vec<f32>,
}

impl App {
    pub fn new() -> App {
        let model = Model::new();
        let mut a = App {
            asks: vec![], maximise_button: Rect::default(), notice: None, page: Page::Home, back: vec![], old: None, slot: 0,
            sheet: (!model.settings.welcomed).then_some(Sheet::Welcome), last_sheet: None, toast: None, ribbon: Default::default(), preview: None, leave: false, strip: 242.0, shown: false, dark: false, spread: None, theme_from: None, fresh: true, splash: Some(0.0), drawn: 0.0,
            scrolls: HashMap::new(), unfolded: HashSet::new(), files: Default::default(), chosen: HashSet::new(), apps_field: Field::default(),
            apps_sort: 0, apps_until: 0.0, apps_next: 0.0, order: (0, 0.0), begun: vec![], range: 0, at: 6, sums: HashMap::new(), pictures: HashMap::new(), pictures_of: 0, loads: vec![], model,
        };
        a.dark = a.wants_dark();
        let s = &mut a.model.settings;
        if s.version != update::NOW {
            let new = s.welcomed;
            s.version = update::NOW.into();
            if new {
                s.save();
                a.say(concat!("Welcome to Cleaner ", env!("CARGO_PKG_VERSION")).into(), Some(("What's new", Act::News(update::NOW.into()))));
            }
        }
        // Pictures of the other screens do not wait for it.
        #[cfg(feature = "dev")]
        if std::env::var_os("CLEANER_OFFSCREEN").is_some() && std::env::var_os("CLEANER_SPLASH").is_none() {
            a.splash = None;
        }
        a
    }

    fn wants_dark(&self) -> bool {
        match self.model.settings.theme {
            0 => false,
            1 => true,
            _ => win::dark_theme(),
        }
    }

    // ── what the window asks ──

    pub fn dark(&self) -> bool {
        self.dark
    }
    pub fn opened(&mut self) {
        self.fresh = true;
        self.shown = true;
        self.model.scan(false);
    }
    pub fn hidden(&mut self) {
        self.shown = false;
        self.model.front = None;
        self.model.done = None;
        self.ribbon = Default::default();
        self.preview = None;
        self.pictures = HashMap::new();
        self.sums = HashMap::new();
        self.files = Default::default();
        self.chosen = HashSet::new();
        crate::engine::forget_icons();
        self.splash = None;
        self.model.icons = HashMap::new();
        self.model.programs = None;
        self.model.watch(false);
        self.model.forget_files();
        (self.page, self.old, self.back) = (Page::Home, None, vec![]);
    }
    pub fn wants_tray(&self) -> bool {
        self.model.settings.tray
    }
    pub fn chores(&mut self, shown: bool) {
        self.model.chores();
        // Nobody is looking, so nobody is interrupted.
        if !shown && self.model.settings.update && matches!(self.model.update, State::Ready(..)) && self.model.tasks.all().is_empty() && !win::busy_screen() {
            self.update(true);
        }
    }
    /// Closes this version and opens the new one, but never in the middle of something.
    pub fn update(&mut self, hidden: bool) {
        if self.model.tasks.removing() {
            return self.say("As soon as nothing is being removed".into(), None);
        }
        self.model.install_update(hidden);
    }
    pub fn receive(&mut self) {
        let had = (self.model.index.as_ref().map(|x| x.at), self.model.load.as_ref().map(|l| l.cpu));
        for d in self.model.receive() {
            self.finished(d);
        }
        if let Some(l) = &self.model.load
            && had.1 != Some(l.cpu)
        {
            self.loads.push(l.cpu);
            let n = self.loads.len().saturating_sub(48);
            self.loads.drain(..n);
        }
        if self.model.index.as_ref().map(|x| x.at) != had.0 {
            // Numbers of files mean something else in a new index.
            self.chosen.clear();
            if matches!(self.sheet, Some(Sheet::Confirm { act: Act::Recycle(_), .. })) {
                self.sheet = None;
                self.say("The list was renewed, so please choose again".into(), None);
            }
            if let Some(p) = &mut self.preview {
                p.file = None;
            }
        }
        for s in std::mem::take(&mut self.model.said) {
            match s {
                Said::Text(t) => self.say(t, None),
                Said::Replaced => {
                    self.leave = true;
                    self.asks.push(Ask::Quit);
                }
                Said::Binned(n, b) => {
                    self.say(format!("{} in the Recycle Bin  ·  {}", count(n, "file"), size(b)), Some(("Open", Act::OpenBin)));
                }
            }
        }
        self.sums = match &self.model.index {
            Some(x) => [Shelf::Large, Shelf::Downloads, Shelf::Screenshots, Shelf::Installers]
                .into_iter()
                .map(|s| (s, x.total(s)))
                .collect(),
            None => HashMap::new(),
        };
    }
    /// A clean without a scene of its own came to an end.
    fn finished(&mut self, d: Done) {
        if d.bytes == 0 && d.files == 0 {
            if !d.auto {
                self.ribbon.end(if d.refused { "Windows did not allow it" } else { "Nothing was removed" }.into());
                if !self.shown {
                    self.notice = Some(("All clean".into(), "There was nothing to remove.".into()));
                }
            }
            return;
        }
        let more = if d.refused { "  ·  Windows' part skipped" } else { "" };
        self.ribbon.end(format!("{} freed{more}", size(d.bytes)));
        // With the window open the ribbon says it already.
        if !self.shown && (self.model.settings.tell || !d.auto) {
            self.notice = Some((format!("{} freed", size(d.bytes)), format!("{} removed. Nothing of yours was touched.", count(d.files, "file"))));
        }
    }
    pub fn ready_bytes(&self) -> u64 {
        self.model.safe_bytes()
    }
    pub fn clean_quietly(&mut self, asked: bool) {
        self.model.clean_quietly(asked);
    }
    /// Asks first when that would stop something half way.
    pub fn may_quit(&mut self) -> bool {
        if self.leave || !self.model.tasks.removing() {
            return true;
        }
        self.ask(Sheet::Confirm {
            icon: icons::SPARKLE,
            title: "Stop and close?".into(),
            note: "Cleaner is still at work. What is not done yet stays as it is.".into(),
            button: "Close",
            act: Act::Quit,
        });
        false
    }
    pub fn quit(&mut self) {
        self.model.stop_all();
        self.model.settings.save();
    }
    pub fn system_theme_changed(&mut self) -> bool {
        let d = self.wants_dark();
        std::mem::replace(&mut self.dark, d) != d
    }
    /// Light, dark, like Windows. The window has just kept a picture of the old one.
    pub fn switch_theme(&mut self, ui: Option<&mut Ui>) {
        self.model.settings.theme = (self.model.settings.theme + 1) % 3;
        self.model.settings.save();
        let changed = self.system_theme_changed();
        if let Some(ui) = ui {
            if changed && !ui.calm {
                self.spread = Some(ui.now);
            } else {
                ui.p.forget();
            }
            ui.animating = true;
        }
    }

    // ── moving around ──

    pub fn go(&mut self, ui: &mut Ui, to: Page) {
        if to == self.page {
            return;
        }
        self.back.push(self.page);
        self.turn_to(ui, to);
    }
    pub fn go_back(&mut self, ui: &mut Ui) {
        if let Some(p) = self.back.pop() {
            self.turn_to(ui, p);
        }
    }
    fn turn_to(&mut self, ui: &mut Ui, to: Page) {
        if self.page == Page::Clean {
            // A clean that is still going on moves into the ribbon.
            self.model.front = None;
            self.model.done = None;
        }
        self.ribbon.open = false;
        self.close_preview();
        self.old = Some((self.page, ui.now));
        self.page = to;
        self.slot = 1 - self.slot;
        ui.flights[self.slot].clear();
        ui.intro = ui.now;
        ui.focus = 0;
        self.chosen.clear();
        self.model.watch(to == Page::System);
        if matches!(to, Page::Files(_) | Page::Twins) {
            self.model.need_files(true);
        }
        match to {
            Page::Twins => self.model.look_for_twins(),
            Page::Apps => self.model.look_at_programs(),
            Page::Startup => self.model.look_at_startup(),
            Page::Files(_) => self.files = Default::default(),
            _ => {}
        }
        // A long list starts at its top again.
        self.scrolls.remove(&to.key());
    }

    pub fn say(&mut self, text: String, act: Option<(&'static str, Act)>) {
        self.toast = Some(Toast { text, act, since: -1.0 });
    }
    pub fn ask(&mut self, s: Sheet) {
        self.sheet = Some(s);
    }
    pub fn act(&mut self, ui: &mut Ui, a: Act) {
        match a {
            Act::Clean => self.clean(ui),
            Act::EmptyBin => self.model.empty_bin(),
            Act::Recycle(v) => {
                // From here on they are the ribbon's; new ticks are for the next round.
                self.chosen.clear();
                self.close_preview();
                self.model.remove(v);
            }
            Act::Uninstall(c, k) => {
                if win::uninstall(&c) {
                    self.begun.push((k, ui.now + 8.0));
                    self.apps_until = ui.now + 240.0;
                } else {
                    self.say("Its uninstaller could not be started".into(), None);
                }
            }
            Act::OpenBin => win::open_bin(),
            Act::News(v) => win::open(&update::page(&v)),
            Act::Quit => {
                self.leave = true;
                self.asks.push(Ask::Quit);
            }
        }
    }
    /// Cleans what is ticked: in front of everything if it can begin now, otherwise in line behind the others.
    pub fn clean(&mut self, ui: &mut Ui) {
        let Some(id) = self.model.clean() else { return };
        if self.model.tasks.get(id).is_some_and(|t| t.runs()) {
            self.watch_task(ui, id);
        }
    }
    /// Brings a clean back from the ribbon.
    pub fn watch_task(&mut self, ui: &mut Ui, id: u64) {
        self.go(ui, Page::Clean);
        self.model.done = None;
        self.model.front = Some(id);
        self.ribbon.open = false;
    }
    pub fn follow(&mut self, ui: &mut Ui, d: Do) {
        match d {
            Do::Clean => self.go(ui, Page::Clean),
            Do::Open(s) => self.go(ui, Page::Files(s)),
            Do::Twins => self.go(ui, Page::Twins),
            Do::Startup => self.go(ui, Page::Startup),
            Do::Storage => self.go(ui, Page::Storage),
            Do::EmptyBin if self.model.emptying() => {}
            Do::EmptyBin => self.ask(Sheet::Confirm {
                icon: icons::TRASH,
                title: "Empty the Recycle Bin?".into(),
                note: format!("{}, {}, will be gone for good.", count(self.model.bin.1, "item"), size(self.model.bin.0)),
                button: "Empty it",
                act: Act::EmptyBin,
            }),
            Do::AutoClean => {
                self.model.set_every(Every::Week);
                self.say("Cleaning by itself once a week".into(), None);
            }
        }
    }

    // ── drawing ──

    pub fn frame(&mut self, ui: &mut Ui, zoomed: bool) {
        ui.dark = self.dark;
        if std::mem::take(&mut self.fresh) {
            ui.intro = ui.now + 0.05;
        }
        if self.pictures_of != ui.serial {
            self.pictures.clear();
            if let Some(p) = &mut self.preview {
                p.forget_picture();
            }
            self.pictures_of = ui.serial;
        }
        let (w, h) = (ui.p.width(), ui.p.height());
        if self.splash_over(ui, w, h, zoomed) {
            return;
        }
        self.keys(ui);
        let cleaning = self.model.front.is_some();
        // The light breathes only with what is on the screen. Work in the background has the ribbon and costs no frames here.
        ui.backdrop(if cleaning { CLEANING } else { self.page.mood() }, cleaning || self.page == Page::Home && self.model.busy());
        win::taskbar(self.model.tasks.all().iter().find(|t| t.kind.removes() && t.runs()).and_then(|t| t.part()));

        let area = area(w, h);
        let open = self.sheet.is_some();
        ui.live = !open && !self.preview_open();
        ui.flying = false;
        if let Some((p, since)) = self.old {
            if !ui.calm && ui.now - since < Ui::TURN {
                ui.flying = true;
                let (live, intro) = (std::mem::replace(&mut ui.live, false), std::mem::replace(&mut ui.intro, f64::NEG_INFINITY));
                ui.page = 1 - self.slot;
                let page = std::mem::replace(&mut self.page, p);
                ui.leave(since, |ui| self.draw_page(ui, p, area));
                self.page = page;
                (ui.live, ui.intro) = (live, intro);
            } else {
                self.old = None;
                ui.flights[1 - self.slot].clear();
                // The screen that left is no longer drawn, so its files can go.
                self.model.need_files(matches!(self.page, Page::Files(_) | Page::Twins));
                if !matches!(self.page, Page::Apps | Page::Startup | Page::System) {
                    // Neither are the icons of programs.
                    self.pictures = HashMap::new();
                    self.model.icons = HashMap::new();
                    crate::engine::forget_icons();
                }
            }
        }
        ui.page = self.slot;
        self.draw_page(ui, self.page, area);
        if let (true, Some((_, since))) = (ui.flying, self.old) {
            let pairs: Vec<(Id, Rect, Rect, &'static str)> =
                ui.flights[1 - self.slot].iter().filter_map(|(k, a)| ui.flights[self.slot].get(k).map(|b| (*k, a.0, b.0, b.1))).collect();
            for (key, a, b, icon) in pairs {
                ui.fly(since, key, icon, a, b);
            }
        }
        self.caption(ui, w, zoomed);
        self.draw_toast(ui, w, h);
        screens::ribbon::draw(self, ui, w);
        ui.live = !open;
        self.draw_preview(ui, w, h);
        ui.live = true;
        // On the first start the card waits until the mark is gone.
        if self.splash.is_none() {
            self.draw_sheet(ui, w, h);
        }
        ui.draw_tip();
        self.splash_leaves(ui, w, h);

        if let Some(since) = self.spread {
            let t = (ui.now - since) as f32 / 0.72;
            if t < 1.0 {
                let (x, y) = self.theme_from.unwrap_or(ui.theme_at);
                let reach = x.max(w - x).hypot(y.max(h - y));
                ui.p.kept_around(x, y, reach * in_out(t));
                ui.animating = true;
            } else {
                self.spread = None;
                self.theme_from = None;
                ui.p.forget();
            }
        }
    }

    /// The first part of the splash: the broom sweeps and the name appears. Returns true as long as that is all there is.
    /// Reading the PC starts at the same time, so nothing waits for it; a click or a key ends it at once.
    fn splash_over(&mut self, ui: &mut Ui, w: f32, h: f32, zoomed: bool) -> bool {
        if self.splash == Some(0.0) && !ui.calm {
            // The window is not on the screen yet: a good moment to lay out the text of the first screen, unseen.
            let (live, intro, s) = (std::mem::replace(&mut ui.live, false), std::mem::replace(&mut ui.intro, f64::NEG_INFINITY), ui.p.state());
            ui.p.dim(0.0);
            self.draw_page(ui, self.page, area(w, h));
            ui.p.restore(s);
            (ui.live, ui.intro) = (live, intro);
        }
        let Some(was) = self.splash else { return false };
        if ui.calm {
            self.splash = None;
            return false;
        }
        // While the screen comes in underneath, there is more to move than the mark.
        if was >= SPLASH {
            ui.animating = true;
        } else {
            (ui.ambient, ui.brisk) = (true, true);
        }
        // Slow first frames, while the graphics card gets going, must not eat up the motion.
        let t = was + ui.dt.clamp(0.001, 1.0 / 25.0);
        self.splash = Some(t);
        if was >= SPLASH {
            return false;
        }
        // The click that ends it early belongs to the splash and presses nothing on the first screen.
        self.drawn = t.min(SPLASH);
        if t >= SPLASH || ui.input.down || !ui.input.keys.is_empty() {
            self.splash = Some(SPLASH);
            ui.intro = ui.now + 0.06;
        }
        ui.backdrop(OPENING, false);
        opening(ui, w / 2.0, h / 2.0, self.drawn);
        self.caption(ui, w, zoomed);
        true
    }
    /// The second part: mark and name step back and fade while the screen comes in underneath.
    fn splash_leaves(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let Some(t) = self.splash else { return };
        let k = (t - SPLASH) / LEAVE;
        if k >= 1.0 {
            self.splash = None;
            return;
        }
        let s = ui.p.state();
        ui.p.dim((1.0 - k) * (1.0 - k));
        ui.p.zoom(1.0 - 0.06 * k, w / 2.0, h / 2.0);
        opening(ui, w / 2.0, h / 2.0, self.drawn);
        ui.p.restore(s);
    }

    fn keys(&mut self, ui: &mut Ui) {
        if ui.key(Key::Quit) {
            self.asks.push(Ask::Quit);
        }
        if self.sheet.is_some() {
            if ui.key(Key::Escape) && self.sheet != Some(Sheet::Welcome) {
                self.sheet = None;
            }
            return;
        }
        if ui.key(Key::Theme) {
            self.asks.push(Ask::Theme);
        }
        if self.preview_open() {
            return self.preview_keys(ui);
        }
        if ui.key(Key::Settings) {
            self.go(ui, Page::Settings);
        }
        if ui.key(Key::Refresh) {
            if self.page == Page::Apps {
                self.model.look_at_programs();
            } else {
                self.model.scan(true);
            }
        }
        if ui.key(Key::Escape) {
            if self.ribbon.open {
                self.ribbon.open = false;
            } else if ui.typing() {
                ui.focus = 0;
            } else if !self.chosen.is_empty() {
                self.chosen.clear();
            } else {
                self.go_back(ui);
            }
        }
        if ui.key(Key::Back) {
            self.go_back(ui);
        }
    }

    fn draw_page(&mut self, ui: &mut Ui, p: Page, a: Rect) {
        match p {
            Page::Home => screens::home::draw(self, ui, a),
            Page::Clean => screens::clean::draw(self, ui, a),
            Page::Files(s) => screens::files::draw(self, ui, a, s),
            Page::Twins => screens::files::twins(self, ui, a),
            Page::Apps => screens::pc::apps(self, ui, a),
            Page::Startup => screens::pc::startup(self, ui, a),
            Page::System => screens::pc::system(self, ui, a),
            Page::Storage => screens::space::storage(self, ui, a),
            Page::History => screens::space::history(self, ui, a),
            Page::Settings => screens::settings::draw(self, ui, a),
        }
    }

    /// Back button, icon and title of a page. Returns what is left below.
    pub fn head(&mut self, ui: &mut Ui, a: Rect, p: Page, note: &str) -> Rect {
        let c = ui.c();
        ui.enter(0, 14.0, |ui| {
            if ui.icon_button(id("back", 0), rect(a.x, a.y + 2.0, 32.0, 32.0), icons::BACK, "Back") {
                self.go_back(ui);
            }
        });
        ui.icon_tile(p.icon(), rect(a.x + 40.0, a.y + 2.0, 32.0, 32.0), p.key());
        ui.enter(0, 14.0, |ui| {
            ui.p.label(p.title(), LARGE, rect(a.x + 82.0, a.y, a.w * 0.42, 20.0), Align::Left, c.ink);
            ui.rolling_label(id("head note", 0), note, META, rect(a.x + 82.0, a.y + 19.0, a.w * 0.42, 16.0), Align::Left, c.muted);
        });
        rect(a.x, a.y + 46.0, a.w, a.h - 46.0)
    }

    /// Whether this button was pressed a moment ago.
    pub fn lately(&mut self, k: Id, ui: &mut Ui) -> bool {
        self.begun.retain(|b| b.1 > ui.now);
        let Some(b) = self.begun.iter().find(|b| b.0 == k) else { return false };
        ui.wake_in(b.1 - ui.now + 0.01);
        true
    }

    /// Room for controls of this width beside the title of a page, or in a row of their own when the window is narrow.
    /// Returns their place and what is left below.
    pub fn controls(a: Rect, below: Rect, wide: f32) -> (Rect, Rect) {
        if a.w >= wide + 200.0 {
            (rect(a.right() - wide, a.y + 1.0, wide, CONTROL), below)
        } else {
            (rect(below.x, below.y, below.w, CONTROL), rect(below.x, below.y + 42.0, below.w, below.h - 42.0))
        }
    }

    /// A list of `n` rows on one surface, as high as `r` at most. Only what can be seen is drawn, however long it is.
    /// `foot` stays free below the last row when it scrolls; `k` puts the names of the columns above.
    pub fn listed(&mut self, ui: &mut Ui, key: Id, r: Rect, n: usize, h: f32, foot: f32, k: Option<&Columns>, mut draw: impl FnMut(&mut App, &mut Ui, usize, Rect)) {
        let top = if k.is_some() { HEAD } else { 4.0 };
        let rows = n as f32 * h;
        let tall = (top + rows + 4.0).min(r.h);
        ui.enter(1, 16.0, |ui| {
            ui.glass(rect(r.x, r.y, r.w, tall), radius::PANEL, 1.0);
            if let Some(k) = k {
                ui.columns(rect(r.x, r.y + 2.0, r.w, HEAD), k, k.names, true);
            }
        });
        let view = rect(r.x, r.y + top, r.w, tall - top - 4.0);
        let content = if rows > view.h + 0.5 { rows + foot } else { view.h };
        self.scrolled(ui, key, view, content, |app, ui, dy| {
            let first = ((-dy / h).floor().max(0.0) as usize).min(n);
            let last = (((view.h - dy) / h).ceil().max(0.0) as usize).min(n);
            for i in first..last {
                let y = view.y + dy + i as f32 * h;
                let edge = ui.edge(y, h, view);
                ui.enter(2 + i - first, 16.0, |ui| ui.faded(edge, |ui| draw(app, ui, i, rect(r.x, y, r.w, h))));
            }
        });
    }

    pub fn scrolled(&mut self, ui: &mut Ui, key: Id, view: Rect, content: f32, draw: impl FnOnce(&mut App, &mut Ui, f32)) {
        let mut s = self.scrolls.remove(&key).unwrap_or_default();
        let dy = ui.scroll(key, &mut s, view, content);
        draw(self, ui, dy);
        ui.end_scroll(key, &s, view, content);
        self.scrolls.insert(key, s);
    }

    fn caption(&mut self, ui: &mut Ui, w: f32, zoomed: bool) {
        let c = ui.c();
        let mut x = w;
        for (i, a) in [Ask::Close, Ask::Maximise, Ask::Minimise].into_iter().enumerate() {
            x -= if i == 0 { 42.0 } else { 38.0 };
            let r = rect(x, 4.0, 36.0, 28.0);
            if a == Ask::Maximise {
                self.maximise_button = r;
            }
            let k = id("caption", i);
            // Not reachable with Tab: Alt+F4 and Win+arrows do the same.
            ui.region(k, r, false, false);
            let hover = ui.spring(k, if ui.over(k) { 1.0 } else { 0.0 }, (1.0, 320.0));
            let hot = if a == Ask::Close { fade(c.red, hover) } else { fade(c.ink, 0.08 * hover) };
            ui.p.slab(r, 9.0, hot);
            let ink = if a == Ask::Close { mix(c.muted, 0xFFFF_FFFF, hover) } else { mix(c.muted, c.ink, hover) };
            let (cx, cy) = (r.cx(), r.cy());
            match a {
                Ask::Close => {
                    ui.p.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.2, ink);
                    ui.p.line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.2, ink);
                }
                Ask::Maximise => {
                    if zoomed {
                        ui.p.slab_edge(rect(cx - 2.5, cy - 5.0, 7.5, 7.5), 2.4, 1.2, ink);
                        ui.p.slab(rect(cx - 5.0, cy - 2.5, 7.5, 7.5), 2.4, c.base[0]);
                        ui.p.slab_edge(rect(cx - 5.0, cy - 2.5, 7.5, 7.5), 2.4, 1.2, ink);
                    } else {
                        ui.p.slab_edge(rect(cx - 4.5, cy - 4.5, 9.0, 9.0), 2.8, 1.2, ink);
                    }
                }
                _ => ui.p.line(cx - 4.5, cy, cx + 4.5, cy, 1.2, ink),
            }
            if ui.clicked(k) {
                self.asks.push(a);
            }
        }
        x -= 42.0;
        let r = rect(x, 4.0, 32.0, 28.0);
        let k = id("theme", 0);
        let p = ui.press(k, r, 9.0, 0.88);
        ui.p.slab(r, 9.0, fade(c.ink, 0.08 * p.hover));
        ui.theme_glyph(k ^ 0x900, r, self.model.settings.theme);
        ui.hint(&p, ["Light", "Dark", "Like Windows"][self.model.settings.theme]);
        ui.theme_at = (r.cx(), r.cy());
        if ui.release(p) {
            self.asks.push(Ask::Theme);
        }
        x -= 34.0;
        let r = rect(x, 4.0, 32.0, 28.0);
        let p = ui.press(id("settings", 0), r, 9.0, 0.88);
        ui.p.slab(r, 9.0, fade(c.ink, 0.08 * p.hover));
        let s = ui.p.state();
        ui.p.turn(p.hover * 0.35, r.cx(), r.cy());
        ui.icon(icons::TUNE, r, 16.0, c.ink);
        ui.p.restore(s);
        ui.hint(&p, "Settings");
        if ui.release(p) {
            self.go(ui, Page::Settings);
        }
        // A new version is there. The settings tell about it themselves.
        let v = match &self.model.update {
            State::Found(v) | State::Ready(v, _) if self.page != Page::Settings => Some(v.clone()),
            _ => None,
        };
        let t = ui.spring_from(id("update", 0), 0.0, if v.is_some() { 1.0 } else { 0.0 }, SOFT);
        if t > 0.01 {
            let bw = ui.small_width("Update");
            x -= (bw + 6.0) * t.min(1.0);
            let r = rect(x, 6.0, bw, 24.0);
            ui.faded(t, |ui| {
                let p = ui.press(id("update", 1), r, radius::PILL, 0.93);
                ui.p.slab(r, radius::PILL, mix(c.accent, 0xFFFF_FFFF, 0.22 * p.hover));
                ui.p.label("Update", META, r, Align::Center, ON_ACCENT);
                if let Some(v) = &v {
                    ui.hint(&p, &format!("Cleaner {v} is there"));
                }
                if ui.release(p) {
                    self.go(ui, Page::Settings);
                }
            });
        }
        self.strip = w - x + 12.0;
        // The name stands where other windows have it, until the first screen is left.
        let t = ui.tween(id("name", 0), if self.page == Page::Home && self.splash.is_none() { 1.0 } else { 0.0 }, 260.0, out);
        if t > 0.0 {
            ui.faded(t, |ui| {
                ui.mark(id("mark", 0), rect(17.0, 8.0, 20.0, 20.0), self.model.busy());
                ui.p.label("Cleaner", TITLE, rect(45.0, 4.0, 90.0, 28.0), Align::Left, c.ink);
            });
        }
    }

    fn draw_toast(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let now = ui.now;
        let Some(t) = &mut self.toast else { return };
        if t.since < 0.0 {
            t.since = now;
        }
        let age = (now - t.since) as f32;
        const STAY: f32 = 4.2;
        if age > STAY + 0.35 {
            self.toast = None;
            return;
        }
        let (e, a) = if ui.calm { (1.0, 1.0) } else { (out(age / 0.5), (age / 0.2).min(1.0) * (1.0 - ((age - STAY) / 0.35).clamp(0.0, 1.0))) };
        if age < 0.5 || age > STAY {
            ui.animating = true;
        } else {
            ui.wake_in((STAY - age) as f64 + 0.01);
        }
        let (text, act) = (t.text.clone(), t.act.clone());
        let c = ui.c();
        let tw = ui.p.measure(&text, BODY).0;
        let bw = act.as_ref().map_or(0.0, |a| ui.small_width(a.0) + 6.0);
        // Above the bar that appears while files are chosen.
        let r = rect((w - tw - bw - 34.0) / 2.0, h - 56.0 - if self.chosen.is_empty() { 0.0 } else { 58.0 } + 24.0 * (1.0 - e), tw + bw + 34.0, 38.0);
        let mut hit = None;
        ui.faded(a, |ui| {
            ui.region(id("toast", 0), r, false, false);
            ui.tile(r, radius::PILL, c.ink, 16.0);
            ui.p.label(&text, BODY, rect(r.x + 17.0, r.y, tw + 4.0, r.h), Align::Left, c.on_ink);
            if let Some((label, act)) = act
                && ui.small_button(id("toast act", 0), r.x + 27.0 + tw, r.cy(), label, true).0
            {
                hit = Some(act);
            }
        });
        if let Some(a) = hit {
            self.toast = None;
            self.act(ui, a);
        }
    }

    fn draw_sheet(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let open = self.sheet.is_some();
        if open {
            self.last_sheet = self.sheet.clone();
        }
        let t = ui.spring_from(id("sheet", 0), 0.0, if open { 1.0 } else { 0.0 }, if open { (0.78, 300.0) } else { (1.0, 520.0) });
        if t < 0.005 && !open {
            self.last_sheet = None;
            return;
        }
        let Some(sheet) = self.last_sheet.clone() else { return };
        ui.live = open;
        let c = ui.c();
        let a = t.clamp(0.0, 1.0);
        let all = rect(0.0, 0.0, w, h);
        ui.p.fill(all, fade(if ui.dark { 0xFF00_0000 } else { c.shade }, 0.34 * a));
        let veil = id("veil", 0);
        ui.region(veil, all, false, false);
        if ui.clicked(veil) && sheet != Sheet::Welcome {
            self.sheet = None;
        }
        let r = all.center(372.0, if sheet == Sheet::Welcome { 406.0 } else { 214.0 });
        let s = ui.p.state();
        ui.p.dim(a);
        ui.p.zoom(0.92 + 0.08 * t, r.cx(), r.cy());
        ui.region(id("sheet body", 0), r, false, false);
        ui.tile(r, radius::PANEL, c.sheet(), 30.0);
        ui.glass(r, radius::PANEL, 1.0);
        match sheet {
            Sheet::Welcome => self.welcome(ui, r),
            Sheet::Confirm { icon, title, note, button, act } => {
                ui.icon_tile_now(icon, rect(r.cx() - 20.0, r.y + 22.0, 40.0, 40.0));
                ui.p.label(&title, LARGE, rect(r.x + 20.0, r.y + 72.0, r.w - 40.0, 22.0), Align::Center, c.ink);
                ui.p.paragraph(&note, BODY, r.x + 32.0, r.y + 97.0, r.w - 64.0, true, c.muted);
                let bw = (r.w - 48.0) / 2.0;
                let y = r.bottom() - 56.0;
                if ui.main_button(id("sheet no", 0), rect(r.x + 20.0, y, bw, BUTTON), "Not now", None, true, true) {
                    self.sheet = None;
                }
                if ui.main_button(id("sheet yes", 0), rect(r.x + 28.0 + bw, y, bw, BUTTON), button, None, false, true) || open && ui.key(Key::Enter) {
                    self.sheet = None;
                    self.act(ui, act);
                }
            }
        }
        ui.p.restore(s);
        ui.live = true;
    }

    fn welcome(&mut self, ui: &mut Ui, r: Rect) {
        let c = ui.c();
        ui.mark(id("welcome mark", 0), welcome_mark(r), true);
        ui.p.label("Room for what matters", LARGE, rect(r.x, r.y + 86.0, r.w, 22.0), Align::Center, c.ink);
        for (i, (icon, a, b)) in [
            (icons::SHIELD, "Nothing of yours is touched", "Only leftovers from a fixed list of places"),
            (icons::TRASH, "Files you remove can come back", "They go to the Recycle Bin first"),
            (icons::GLOBE, "Everything stays on this PC", "No account, no ads, no tracking"),
        ]
        .into_iter()
        .enumerate()
        {
            let t = out(ui.reveal(id("welcome", i), 800.0, 140.0 + i as f32 * 90.0).clamp(0.0, 1.0));
            let y = r.y + 122.0 + i as f32 * 46.0 + 12.0 * (1.0 - t);
            ui.faded(t, |ui| ui.row_and_icon(rect(r.x + 26.0, y, r.w - 52.0, 42.0), icon, a, b));
        }
        let auto = rect(r.x + 20.0, r.y + 272.0, r.w - 40.0, 50.0);
        let on = self.model.settings.every != Every::Off;
        let k = id("welcome auto", 0);
        let p = ui.glass_button(k, auto, radius::ROW, 1.0, 0.985);
        ui.row_text(auto, 16.0, &Row { title: "Clean by itself once a week", note: "Starts with Windows and waits in the tray", trailing: 46.0, ..Default::default() });
        ui.switch(k ^ 9, auto.right() - 14.0 - SWITCH, auto.cy(), on);
        if ui.release(p) {
            self.model.set_every(if on { Every::Off } else { Every::Week });
            if on {
                (self.model.settings.startup, self.model.settings.tray) = (false, false);
                self.model.saved();
            }
        }
        if ui.main_button(id("welcome go", 0), rect(r.x + 20.0, r.bottom() - 60.0, r.w - 40.0, 40.0), "Let's go", Some(icons::SPARKLE), false, true) || self.sheet.is_some() && ui.key(Key::Enter) {
            self.model.settings.welcomed = true;
            self.model.settings.save();
            self.sheet = None;
        }
    }
}
