//! The part that works: scanning, cleaning, and asking Windows. Everything slow runs on its own thread and reports
//! back through a queue, so the interface never waits.

pub mod calendar;
pub mod files;
pub mod index;
pub mod trail;
pub mod junk;
pub mod peek;
#[cfg(feature = "dev")]
pub mod sample;
pub mod store;
pub mod suggest;
pub mod tasks;
pub mod twins;
pub mod update;
pub mod win;

use std::sync::Mutex;

pub use win::{quiet_thread, saving};

#[derive(Clone, Debug)]
pub struct Drive {
    pub root: String,
    pub name: String,
    pub free: u64,
    pub total: u64,
    /// The one Windows is on.
    pub system: bool,
}

/// Side of a program's icon in pixels.
pub const ICON: u32 = 48;

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub size: u64,
    pub installed: Option<i64>,
    pub uninstall: String,
    pub icon: String,
}

#[derive(Clone, Debug)]
pub struct Startup {
    pub title: String,
    pub name: String,
    pub file: String,
    pub on: bool,
    /// Belongs to this account, not to the whole PC.
    pub user: bool,
    pub list: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Running {
    pub name: String,
    pub file: String,
    pub memory: u64,
    pub count: usize,
    pub windows: Vec<isize>,
}

#[derive(Clone, Debug, Default)]
pub struct Load {
    pub cpu: f32,
    pub memory: u64,
    pub total: u64,
    pub uptime: u64,
    pub running: Vec<Running>,
}

/// What a worker found out.
pub enum News {
    /// What can be cleaned, and when its sizes were taken.
    Junk(Vec<junk::Item>, i64),
    /// The index with its list of files, read from the disk.
    Files(Option<Box<index::Index>>),
    Programs(Vec<Program>),
    Icons(Vec<(String, Option<Vec<u32>>)>),
    Startup(Vec<Startup>),
    /// A startup entry in the state it should have, and whether that worked.
    Switched(Startup, bool),
    Load(Load),
    Drives(Vec<Drive>, (u64, usize)),
    /// The number of a task that came to its end, and what came out of it.
    Over(u64, tasks::Outcome),
    /// The folder that was chosen, if any.
    Keep(Option<String>),
    /// A preview, and the number it was asked for with.
    Looked(u64, Box<peek::Seen>),
    /// The newer version there is, if any.
    Latest(Result<Option<String>, ()>),
    Fetched(Result<update::Package, &'static str>),
    /// The new version is in place and waits for this one to end, or why it is not.
    Replaced(Result<bool, &'static str>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Done {
    pub bytes: u64,
    pub files: usize,
    /// Things that are in use and stayed.
    pub left: usize,
    pub auto: bool,
    /// Permission for Windows' own part was refused, or Windows did not empty the bin.
    pub refused: bool,
}

static NEWS: Mutex<Vec<News>> = Mutex::new(Vec::new());

pub fn tell(n: News) {
    let Ok(mut q) = NEWS.lock() else { return };
    q.push(n);
    // The window takes all of it at once, so one call is enough for many.
    if q.len() == 1 {
        crate::window::poke();
    }
}
pub fn news_waits() -> bool {
    NEWS.lock().is_ok_and(|q| !q.is_empty())
}
pub fn news() -> Vec<News> {
    NEWS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Icons still to be fetched, and whether a worker is on it.
static ICONS: Mutex<(Vec<String>, bool)> = Mutex::new((Vec::new(), false));

/// Fetches icons one after the other, the one asked for last first: that is the one on the screen.
pub fn want_icon(spec: String) {
    let Ok(mut q) = ICONS.lock() else { return };
    q.0.push(spec);
    if std::mem::replace(&mut q.1, true) {
        return;
    }
    work(|| {
        // Handed over in portions: every one of them is a new picture of the window.
        let (mut done, mut since) = (vec![], std::time::Instant::now());
        loop {
            let Ok(mut q) = ICONS.lock() else { return };
            let next = q.0.pop();
            if next.is_none() {
                *q = (Vec::new(), false);
            }
            drop(q);
            if !done.is_empty() && (next.is_none() || since.elapsed().as_millis() > 150) {
                tell(News::Icons(std::mem::take(&mut done)));
                since = std::time::Instant::now();
            }
            let Some(s) = next else { return };
            let i = win::icon(&s);
            done.push((s, i));
        }
    });
}
pub fn forget_icons() {
    if let Ok(mut q) = ICONS.lock() {
        q.0.clear();
    }
}

/// How many threads may work on files at once: half of the processor at most, because the disk is what they wait for and
/// the PC should stay quick for everything else. On battery two have to do.
pub fn threads() -> usize {
    if saving() { 2 } else { std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 6) }
}

/// Runs work away from the interface.
pub fn work(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        quiet_thread();
        f();
    });
}
