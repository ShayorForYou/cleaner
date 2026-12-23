//! What the app knows and what it can do. The screens read this; workers fill it through [`Model::receive`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use crate::engine::index::{self, Index};
use crate::engine::junk::{self, DAY, Group, Item, Progress, Roots};
use crate::engine::store::{self, Clean, Every, Settings};
use crate::engine::suggest::{Facts, Suggestion, suggest};
use crate::engine::twins::{self, Set};
use crate::engine::{calendar, files, win, *};
use crate::ui::charts::Bucket;

#[cfg(feature = "dev")]
fn sample() -> bool {
    crate::engine::sample::on()
}

pub struct Cleaning {
    pub progress: Arc<Progress>,
    pub total: u64,
}

/// Something that just happened, for a short message at the bottom.
pub enum Said {
    Text(String),
    /// Files went to the Recycle Bin.
    Binned(usize, u64),
}

#[derive(Default)]
pub struct Model {
    pub settings: Settings,
    pub history: Vec<Clean>,
    pub items: Option<Vec<Item>>,
    /// Which of the items are to be cleaned.
    pub picked: Vec<bool>,
    pub index: Option<Arc<Index>>,
    pub twins: Option<Vec<Set>>,
    pub programs: Option<Vec<Program>>,
    /// None while it is being fetched or when there is none.
    pub icons: HashMap<String, Option<Vec<u32>>>,
    pub startup: Option<Vec<Startup>>,
    pub load: Option<Load>,
    pub drives: Vec<Drive>,
    pub bin: (u64, usize),
    pub suggestions: Vec<Suggestion>,
    pub cleaning: Option<Cleaning>,
    pub done: Option<Done>,
    pub said: Vec<Said>,
    pub scanning: bool,
    pub indexing: bool,
    pub twinning: bool,
    pub quiet: bool,
    pub count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    watch: Option<Arc<AtomicBool>>,
    pub offset: i64,
}

impl Model {
    pub fn new() -> Model {
        #[cfg(feature = "dev")]
        if sample() {
            let settings = Settings { welcomed: std::env::var_os("CLEANIFY_WELCOME").is_none(), theme: std::env::var("CLEANIFY_THEME").ok().and_then(|t| t.parse().ok()).unwrap_or(0), place: std::env::var("CLEANIFY_PLACE").ok().and_then(|p| p.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<i32>>().try_into().ok()), ..Default::default() };
            return Model { settings, history: sample::history(), drives: sample::drives(), bin: (1360 << 20, 41), ..Default::default() };
        }
        Model { settings: Settings::load(), history: store::load_history(), offset: win::local_offset(), drives: win::drives(), ..Default::default() }
    }

    // ── reading ──

    pub fn system_drive(&self) -> Option<&Drive> {
        self.drives.first()
    }
    pub fn free_part(&self) -> f32 {
        self.system_drive().map_or(1.0, |d| d.free as f32 / d.total.max(1) as f32)
    }
    pub fn picked_bytes(&self) -> u64 {
        self.items.iter().flatten().zip(&self.picked).filter(|(i, on)| **on && !i.busy).map(|(i, _)| i.size).sum()
    }
    /// Everything that is safe, whatever is ticked at the moment.
    pub fn safe_bytes(&self) -> u64 {
        self.items.iter().flatten().filter(|i| i.group.safe() && !i.busy).map(|i| i.size).sum()
    }
    pub fn group(&self, g: Group) -> Vec<usize> {
        self.items.iter().flatten().enumerate().filter(|(_, i)| i.group == g).map(|(n, _)| n).collect()
    }
    pub fn freed(&self) -> u64 {
        self.history.iter().map(|c| c.bytes).sum()
    }
    pub fn busy(&self) -> bool {
        self.scanning || self.indexing
    }

    // ── scanning ──

    /// Looks at everything. `again` also when it was looked at a moment ago.
    pub fn scan(&mut self, again: bool) {
        if self.cleaning.is_some() {
            return;
        }
        self.look_for_junk();
        self.look_at_drives();
        self.look_at_startup();
        let old = self.index.as_ref().is_none_or(|x| files::now() - x.at > 1800);
        if (again || old) && !self.indexing {
            self.indexing = true;
            self.twins = None;
            self.count.store(0, Relaxed);
            self.stop = Arc::default();
            #[cfg(feature = "dev")]
            if sample() {
                let count = self.count.clone();
                return work(move || {
                    for i in 0..24 {
                        count.store(i * 17_000, Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(40));
                    }
                    tell(News::Indexed(Box::new(sample::index())));
                });
            }
            let (count, stop, kept, drives) = (self.count.clone(), self.stop.clone(), self.settings.kept.clone(), self.drives.clone());
            work(move || {
                let home = Roots::of_this_pc().home;
                let mut roots: Vec<String> = drives.into_iter().map(|d| d.root).collect();
                if !home.is_empty() {
                    roots.push(home.clone());
                }
                let x = index::build(&roots, &home, &kept, &count, &stop);
                if !stop.load(Relaxed) {
                    tell(News::Indexed(Box::new(x)));
                }
            });
        }
    }
    pub fn look_for_junk(&mut self) {
        if self.scanning || self.cleaning.is_some() {
            return;
        }
        self.scanning = true;
        #[cfg(feature = "dev")]
        if sample() {
            return work(|| {
                std::thread::sleep(std::time::Duration::from_millis(900));
                tell(News::Junk(sample::junk()));
            });
        }
        let kept = self.settings.kept.clone();
        work(move || {
            let r = Roots::of_this_pc();
            let mut items = junk::measure(junk::catalog(&r), &r, &kept);
            let (size, files) = win::bin();
            if files > 0 {
                items.push(Item { size, files, ..Item::new(Group::Bin, "Recycle Bin", vec![]) });
            }
            tell(News::Junk(items));
        });
    }
    fn look_at_drives(&mut self) {
        #[cfg(feature = "dev")]
        if sample() {
            return;
        }
        work(|| tell(News::Drives(win::drives(), win::bin())));
    }
    pub fn look_at_startup(&mut self) {
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Startup(sample::startup()));
        }
        work(|| tell(News::Startup(win::startup())));
    }
    pub fn look_at_programs(&mut self) {
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Programs(sample::programs()));
        }
        work(|| tell(News::Programs(win::programs())));
    }
    pub fn look_for_twins(&mut self) {
        if self.twinning || self.twins.is_some() {
            return;
        }
        let Some(x) = self.index.clone() else { return };
        self.twinning = true;
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Twins(sample::twins(&x)));
        }
        let stop = self.stop.clone();
        work(move || {
            let t = twins::find(&x, &stop);
            // The index has to be this thread's no more before the news arrives, so it can be changed in place.
            drop(x);
            if !stop.load(Relaxed) {
                tell(News::Twins(t));
            }
        });
    }
    /// Samples the load while someone looks at it.
    pub fn watch(&mut self, on: bool) {
        if on == self.watch.is_some() {
            return;
        }
        if let Some(w) = self.watch.take() {
            w.store(false, Relaxed);
            return;
        }
        let run = Arc::new(AtomicBool::new(true));
        self.watch = Some(run.clone());
        work(move || {
            let mut before = (0, 0);
            #[cfg(feature = "dev")]
            let mut t = 0;
            while run.load(Relaxed) {
                #[cfg(feature = "dev")]
                if sample() {
                    t += 1;
                    tell(News::Load(sample::load(t)));
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                    continue;
                }
                let first = before == (0, 0);
                tell(News::Load(win::load(&mut before)));
                std::thread::sleep(std::time::Duration::from_millis(if first { 300 } else { 1500 }));
            }
        });
    }
    /// The icon of a program. The first call fetches it.
    pub fn icon(&mut self, spec: &str) -> Option<&Vec<u32>> {
        if spec.is_empty() {
            return None;
        }
        if !self.icons.contains_key(spec) {
            self.icons.insert(spec.into(), None);
            want_icon(spec.to_string());
        }
        self.icons.get(spec).and_then(|i| i.as_ref())
    }

    // ── choosing ──

    pub fn pick(&mut self, i: usize, on: bool) {
        // Windows' own part is cleaned by a helper that does all of it or nothing.
        let Some(items) = &self.items else { return };
        let g = items[i].group;
        for (n, item) in items.iter().enumerate() {
            if n == i || g == Group::Windows && item.group == g {
                self.picked[n] = on && !item.busy;
            }
        }
    }
    pub fn pick_group(&mut self, g: Group, on: bool) {
        for i in self.group(g) {
            self.pick(i, on);
        }
    }
    pub fn pick_safe(&mut self) {
        self.picked = self.items.iter().flatten().map(|i| i.group.safe() && !i.busy).collect();
    }
    pub fn pick_all(&mut self, on: bool) {
        self.picked = self.items.iter().flatten().map(|i| on && !i.busy).collect();
    }

    // ── doing ──

    /// Removes what is ticked.
    pub fn clean(&mut self) {
        let chosen: Vec<Item> = self.items.iter().flatten().zip(&self.picked).filter(|(i, on)| **on && !i.busy).map(|(i, _)| i.clone()).collect();
        if chosen.is_empty() || self.cleaning.is_some() || self.quiet {
            return;
        }
        let progress = Arc::new(Progress::default());
        self.cleaning = Some(Cleaning { progress: progress.clone(), total: chosen.iter().map(|i| i.size).sum::<u64>().max(1) });
        self.done = None;
        #[cfg(feature = "dev")]
        if sample() {
            return work(move || {
                let total: u64 = chosen.iter().map(|i| i.size).sum();
                for _ in 0..40 {
                    progress.bytes.fetch_add(total / 40, Relaxed);
                    progress.files.fetch_add(311, Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                tell(News::Cleaned(Done { bytes: total, files: 12_440, left: 3, ..Default::default() }));
            });
        }
        let kept = self.settings.kept.clone();
        work(move || {
            let r = Roots::of_this_pc();
            let has = |g: Group| chosen.iter().any(|i| i.group == g);
            let mine: Vec<Item> = chosen.iter().filter(|i| !matches!(i.group, Group::Windows | Group::Bin)).cloned().collect();
            junk::clean(&mine, &r, &kept, &progress);
            if has(Group::Bin) && !progress.stop.load(Relaxed) {
                let (size, n) = win::bin();
                if win::empty_bin() {
                    progress.bytes.fetch_add(size, Relaxed);
                    progress.files.fetch_add(n, Relaxed);
                }
            }
            let mut refused = false;
            if has(Group::Windows) && !progress.stop.load(Relaxed) {
                match win::clean_system() {
                    Some(b) => {
                        progress.bytes.fetch_add(b, Relaxed);
                    }
                    None => refused = true,
                }
            }
            tell(News::Cleaned(Done { bytes: progress.bytes.load(Relaxed), files: progress.files.load(Relaxed), left: progress.failed.load(Relaxed), auto: false, refused }));
        });
    }
    pub fn stop_cleaning(&self) {
        if let Some(c) = &self.cleaning {
            c.progress.stop.store(true, Relaxed);
        }
    }
    /// Cleans only what is safe, without a window. `asked` from the tray menu, otherwise because it was due.
    pub fn clean_quietly(&mut self, asked: bool) {
        if self.cleaning.is_some() || self.quiet {
            return;
        }
        self.quiet = true;
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Cleaned(Done { bytes: 1 << 30, files: 900, auto: !asked, ..Default::default() }));
        }
        let (kept, old_bin) = (self.settings.kept.clone(), self.settings.old_bin && !asked);
        work(move || {
            let r = Roots::of_this_pc();
            let items: Vec<Item> = junk::catalog(&r).into_iter().filter(|i| i.group.safe()).collect();
            let p = Progress::default();
            junk::clean(&items, &r, &kept, &p);
            if old_bin {
                win::trim_bin(30, &p);
            }
            tell(News::Cleaned(Done { bytes: p.bytes.load(Relaxed), files: p.files.load(Relaxed), left: p.failed.load(Relaxed), auto: !asked, refused: false }));
        });
    }
    /// Once a minute.
    pub fn chores(&mut self) {
        if self.settings.due(files::now(), self.free_part()) && !win::busy_screen() {
            self.clean_quietly(false);
        } else if self.settings.when_low {
            self.look_at_drives();
        }
    }

    /// Moves files to the Recycle Bin. Copies are first compared byte by byte with the one that stays.
    pub fn remove(&mut self, mut ids: Vec<u32>) {
        let Some(x) = &self.index else { return };
        twins::leave_one(self.twins.as_deref().unwrap_or_default(), &mut ids);
        // For every copy, the path of the file it has to be equal to.
        let twin = |id: u32| self.twins.iter().flatten().find(|s| s.files.contains(&id)).and_then(|s| s.files.iter().find(|f| !ids.contains(f))).map(|k| x.path(&x.files[*k as usize]));
        let jobs: Vec<(u32, String, Option<String>)> = ids.iter().map(|i| (*i, x.path(&x.files[*i as usize]), twin(*i))).collect();
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Recycled(jobs.into_iter().map(|j| (j.0, true)).collect()));
        }
        work(move || {
            let (go, stay): (Vec<_>, Vec<_>) = jobs.into_iter().partition(|(_, p, twin)| twin.as_ref().is_none_or(|t| twins::same(p, t)));
            let gone = win::recycle(&go.iter().map(|j| j.1.clone()).collect::<Vec<_>>());
            let mut out: Vec<(u32, bool)> = go.iter().zip(gone).map(|(j, g)| (j.0, g)).collect();
            out.extend(stay.iter().map(|j| (j.0, false)));
            tell(News::Recycled(out));
        });
    }
    pub fn empty_bin(&mut self) {
        let size = self.bin.0;
        #[cfg(feature = "dev")]
        if sample() {
            return tell(News::Cleaned(Done { bytes: size, files: self.bin.1, ..Default::default() }));
        }
        let files = self.bin.1;
        work(move || {
            let ok = win::empty_bin();
            tell(News::Cleaned(Done { bytes: if ok { size } else { 0 }, files, ..Default::default() }));
        });
    }
    pub fn switch(&mut self, i: usize) {
        let Some(s) = self.startup.as_mut().and_then(|s| s.get_mut(i)) else { return };
        s.on = !s.on;
        let s = s.clone();
        #[cfg(feature = "dev")]
        if sample() {
            return;
        }
        work(move || {
            let ok = win::set_startup(&s, s.on);
            tell(News::Switched(s.name, s.on, ok));
        });
    }
    pub fn add_kept(&mut self) {
        work(|| {
            if let Some(p) = win::pick_folder() {
                tell(News::Keep(p));
            }
        });
    }
    pub fn drop_kept(&mut self, i: usize) {
        self.settings.kept.remove(i);
        self.kept_changed();
    }
    fn kept_changed(&mut self) {
        self.settings.save();
        self.forget_files();
        self.items = None;
        self.scan(true);
    }
    pub fn put_off(&mut self, key: &str) {
        self.settings.later.retain(|l| l.0 != key);
        self.settings.later.push((key.into(), files::now() + 30 * DAY));
        self.settings.save();
        self.think();
    }
    /// Automatic cleaning needs the app to be there, so it starts with Windows and waits in the tray.
    pub fn set_every(&mut self, e: Every) {
        if e != Every::Off && self.settings.every == Every::Off {
            self.settings.startup = true;
            self.settings.tray = true;
            // The first one comes after a full interval and not the moment the switch is touched.
            self.settings.last_auto = files::now();
        }
        self.settings.every = e;
        self.saved();
    }
    /// Stores the settings and applies those that live in Windows.
    pub fn saved(&mut self) {
        self.settings.save();
        #[cfg(feature = "dev")]
        if sample() {
            return self.think();
        }
        win::start_with_windows(self.settings.startup);
        self.think();
    }

    /// Gives up what takes memory; it is read again when the window opens.
    pub fn forget_files(&mut self) {
        self.stop.store(true, Relaxed);
        self.indexing = false;
        self.twinning = false;
        self.index = None;
        self.twins = None;
    }

    // ── news from the workers ──

    pub fn think(&mut self) {
        self.suggestions = suggest(&Facts {
            junk: self.safe_bytes(), index: self.index.as_deref(), twins: self.twins.as_deref(), bin: self.bin, startup: self.startup.as_deref(),
            drive: self.drives.first(), settings: &self.settings, now: files::now(),
        });
    }

    /// Takes in what workers found. Returns a finished clean that happened without a window.
    pub fn receive(&mut self) -> Option<Done> {
        let mut quiet = None;
        for n in news() {
            match n {
                News::Junk(mut items) => {
                    self.scanning = false;
                    if let Some(e) = self.index.as_ref().and_then(|x| junk::empty_folders(&x.empty)) {
                        items.retain(|i| i.group != Group::Empty);
                        items.push(e);
                    }
                    self.take_items(items);
                }
                News::Indexed(x) => {
                    self.indexing = false;
                    if let Some(mut items) = self.items.take() {
                        items.retain(|i| i.group != Group::Empty);
                        items.extend(junk::empty_folders(&x.empty));
                        self.take_items(items);
                    }
                    self.index = Some(Arc::from(x));
                }
                News::Twins(t) => {
                    self.twinning = false;
                    self.twins = Some(t);
                }
                News::Programs(p) => self.programs = Some(p),
                News::Icon(s, i) => {
                    self.icons.insert(s, i);
                    continue;
                }
                News::Startup(s) => self.startup = Some(s),
                News::Switched(name, on, ok) => {
                    if !ok {
                        if let Some(s) = self.startup.iter_mut().flatten().find(|s| s.name == name) {
                            s.on = !on;
                        }
                        self.said.push(Said::Text("Windows did not allow that change".into()));
                    }
                }
                News::Load(l) => {
                    self.load = Some(l);
                    continue;
                }
                News::Drives(d, bin) => {
                    self.drives = d;
                    self.bin = bin;
                }
                News::Cleaned(d) => {
                    let shown = self.cleaning.take().is_some();
                    self.quiet = false;
                    if d.bytes > 0 || d.files > 0 {
                        self.history.push(Clean { at: files::now(), bytes: d.bytes, files: d.files, auto: d.auto });
                        #[cfg(feature = "dev")]
                        let keep = !sample();
                        #[cfg(not(feature = "dev"))]
                        let keep = true;
                        if keep {
                            store::save_history(&self.history);
                        }
                    }
                    if d.auto {
                        self.settings.last_auto = files::now();
                        self.settings.save();
                    }
                    if shown {
                        self.done = Some(d);
                    } else {
                        quiet = Some(d);
                    }
                    #[cfg(feature = "dev")]
                    if sample() {
                        self.bin = (0, 0);
                        self.items = Some(sample::junk().into_iter().filter(|i| i.busy).collect());
                        self.pick_safe();
                        continue;
                    }
                    self.items = None;
                    self.look_for_junk();
                    self.look_at_drives();
                }
                News::Recycled(r) => {
                    let gone: Vec<u32> = r.iter().filter(|r| r.1).map(|r| r.0).collect();
                    if let Some(x) = &mut self.index {
                        let bytes = gone.iter().map(|i| x.files[*i as usize].size).sum();
                        Arc::make_mut(x).forget(&gone);
                        for s in self.twins.iter_mut().flatten() {
                            s.files.retain(|f| !gone.contains(f));
                        }
                        self.twins.iter_mut().for_each(|t| t.retain(|s| s.files.len() > 1));
                        if !gone.is_empty() {
                            self.said.push(Said::Binned(gone.len(), bytes));
                        }
                    }
                    if gone.len() < r.len() {
                        self.said.push(Said::Text(format!("{} stayed where they were", crate::ui::kit::count(r.len() - gone.len(), "file"))));
                    }
                    self.look_at_drives();
                }
                News::Keep(p) => {
                    if !self.settings.kept.iter().any(|k| k.eq_ignore_ascii_case(&p)) {
                        self.settings.kept.push(p);
                        self.kept_changed();
                    }
                }
            }
        }
        self.think();
        quiet
    }

    /// New sizes; ticks that were set stay as they were.
    fn take_items(&mut self, items: Vec<Item>) {
        let old: Vec<((Group, String), bool)> = self.items.iter().flatten().zip(&self.picked).map(|(i, p)| ((i.group, i.name.clone()), *p)).collect();
        self.picked = items
            .iter()
            .map(|i| !i.busy && old.iter().find(|(k, _)| k.0 == i.group && k.1 == i.name).map_or(i.group.safe(), |(_, p)| *p))
            .collect();
        self.items = Some(items);
    }

    /// Steps of the activity chart: the last seven days, five weeks or six months.
    pub fn buckets(&self, range: usize) -> Vec<Bucket> {
        let now = files::now() + self.offset;
        let today = now.div_euclid(DAY);
        // First day of every step, oldest first, and a last border after today.
        let mut edges: Vec<i64> = match range {
            0 => (0..7).map(|i| today - 6 + i).collect(),
            1 => (0..5).map(|i| today - calendar::weekday(today) as i64 - 28 + i * 7).collect(),
            _ => {
                let (y, m, _) = calendar::date(today);
                (0..6).map(|i| y * 12 + m - 1 - 5 + i).map(|k| calendar::days(k.div_euclid(12), k.rem_euclid(12) + 1, 1)).collect()
            }
        };
        edges.push(today + 1);
        let slots = [8, 7, 10][range.min(2)];
        let mut out: Vec<Bucket> = edges
            .windows(2)
            .map(|e| {
                let (_, m, d) = calendar::date(e[0]);
                let month = calendar::MONTHS[m as usize - 1].to_string();
                let (top, bottom) = match range {
                    0 => (d.to_string(), if e[0] == today { "Today".into() } else { calendar::WEEK[calendar::weekday(e[0])].to_string() }),
                    1 => (format!("{d}"), month),
                    _ => (month, calendar::date(e[0]).0.to_string()),
                };
                Bucket { top, bottom, slots: vec![0; slots], ..Default::default() }
            })
            .collect();
        let place = |t: i64| {
            let i = edges.windows(2).position(|e| (e[0] * DAY..e[1] * DAY).contains(&t))?;
            let span = (edges[i + 1] - edges[i]) * DAY;
            // The step that is still going on keeps the width of a whole one.
            let whole = if range == 1 { 7 * DAY } else if range == 2 { 31 * DAY } else { span };
            Some((i, (((t - edges[i] * DAY) * slots as i64 / whole) as usize).min(slots - 1)))
        };
        if let Some(x) = &self.index {
            for (i, v) in x.added.iter().enumerate().filter(|(_, v)| **v > 0) {
                if let Some((b, s)) = place(x.at + self.offset - i as i64 * DAY / 8) {
                    out[b].added += v;
                    out[b].slots[s] += v;
                }
            }
        }
        for c in &self.history {
            if let Some((b, _)) = place(c.at + self.offset) {
                out[b].freed += c.bytes;
            }
        }
        out
    }

    /// What fills the drives, with names for the legend.
    pub fn parts(&self) -> Vec<(&'static str, u64)> {
        let used: u64 = self.drives.iter().map(|d| d.total - d.free).sum();
        let Some(x) = &self.index else { return vec![] };
        let k = &x.kinds;
        let named = x.apps + k.iter().sum::<u64>();
        vec![
            ("Apps", x.apps), ("Videos", k[1]), ("Images", k[0]), ("Archives", k[4] + k[5]), ("Audio", k[2]), ("Documents", k[3]), ("Other", k[6]),
            ("Windows and more", used.saturating_sub(named)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(items: Vec<Item>) -> Model {
        let mut m = Model::default();
        m.take_items(items);
        m
    }
    fn item(g: Group, n: &str, size: u64, busy: bool) -> Item {
        Item { size, files: 1, busy, ..Item::new(g, n, vec![]) }
    }

    #[test]
    fn only_safe_things_are_ticked_at_first() {
        let mut m = with(vec![item(Group::Temp, "a", 10, false), item(Group::Browser, "b", 5, true), item(Group::Bin, "c", 100, false), item(Group::Dev, "d", 7, false)]);
        assert_eq!((m.picked_bytes(), m.safe_bytes()), (10, 10));
        m.pick_all(true);
        assert_eq!(m.picked_bytes(), 117, "a running program is never ticked");
        m.pick_group(Group::Browser, true);
        assert!(!m.picked[1]);
    }
    #[test]
    fn ticks_survive_a_new_scan() {
        let mut m = with(vec![item(Group::Temp, "a", 10, false), item(Group::Bin, "c", 100, false)]);
        m.pick(0, false);
        m.pick(1, true);
        m.take_items(vec![item(Group::Bin, "c", 50, false), item(Group::Temp, "a", 12, false), item(Group::App, "new", 1, false)]);
        assert_eq!(m.picked, [true, false, true]);
    }
    #[test]
    fn windows_own_part_is_all_or_nothing() {
        let mut m = with(vec![item(Group::Windows, "a", 1, false), item(Group::Windows, "b", 2, false), item(Group::Logs, "c", 4, false)]);
        m.pick(0, true);
        assert_eq!(m.picked, [true, true, false]);
    }
    #[test]
    fn the_chart_puts_everything_in_the_right_step() {
        let now = files::now();
        let mut x = Index::sample(&[]);
        x.added[0] = 5;
        x.added[8 * 2] = 7;
        let mut m = Model { index: Some(Arc::new(x)), ..Default::default() };
        m.history = vec![Clean { at: now, bytes: 3, files: 1, auto: false }, Clean { at: now - 40 * DAY, bytes: 9, files: 1, auto: true }];
        let week = m.buckets(0);
        assert_eq!((week.len(), week[6].added, week[6].freed, week[4].added), (7, 5, 3, 7));
        assert_eq!(week[6].slots.iter().sum::<u64>(), 5);
        assert_eq!(m.buckets(1).iter().map(|b| b.added).sum::<u64>(), 12);
        let half = m.buckets(2);
        assert_eq!((half.len(), half.iter().map(|b| b.freed).sum::<u64>()), (6, 12));
    }
}
