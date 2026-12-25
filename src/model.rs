//! What the app knows and what it can do. The screens read this; workers fill it through [`Model::receive`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::engine::index::{self, Index};
use crate::engine::junk::{self, DAY, Group, Item, Roots};
use crate::engine::store::{self, Clean, Every, Settings, Sizes};
use crate::engine::suggest::{Facts, Suggestion, suggest};
use crate::engine::tasks::{Job, Kind, Outcome, Queue};
use crate::engine::twins::{self, Set};
use crate::engine::update::{self, Amount, State};
use crate::engine::{calendar, files, win, *};
use crate::ui::charts::Bucket;

#[cfg(feature = "dev")]
fn sample() -> bool {
    crate::engine::sample::on()
}

/// For made-up work: takes its time in small steps, and says whether it came to its end. `CLEANER_PACE=4` makes it four
/// times as long.
#[cfg(feature = "dev")]
fn pretend(p: &junk::Progress, ms: u64, mut step: impl FnMut(u64)) -> bool {
    let pace: u64 = std::env::var("CLEANER_PACE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    for _ in 0..50 {
        if p.stop.load(Relaxed) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(ms * pace / 50));
        step(50);
    }
    true
}

/// The Recycle Bin belongs on the list as well, and Windows knows its size at once.
fn with_bin(mut items: Vec<Item>) -> Vec<Item> {
    items.extend(bin_item(win::bin()));
    items
}
fn bin_item((size, files): (u64, usize)) -> Option<Item> {
    (files > 0).then(|| Item { size, files, ..Item::new(Group::Bin, "Recycle Bin", vec![]) })
}

/// Something that just happened, for a short message at the bottom.
pub enum Said {
    Text(String),
    /// Files went to the Recycle Bin.
    Binned(usize, u64),
    /// The new version waits for this one to end.
    Replaced,
}

/// What was found is shown again for this long before the program looks anew by itself.
const FRESH: i64 = DAY;

fn fresh(at: i64) -> bool {
    // A clock that was set back counts as old.
    (0..FRESH).contains(&(files::now() - at))
}

/// Range, day, index and history.
type ChartKey = (usize, i64, i64, usize);

#[derive(Default)]
pub struct Model {
    pub settings: Settings,
    pub history: Vec<Clean>,
    pub items: Option<Vec<Item>>,
    /// Which of the items are to be cleaned.
    pub picked: Vec<bool>,
    /// Which of the items are being cleaned already, or wait for it.
    pub taken: Vec<bool>,
    /// When the sizes of the items were taken.
    pub looked_at: i64,
    /// Often only the sums; see [`Model::need_files`].
    pub index: Option<Arc<Index>>,
    /// A screen shows files, so the list of them stays in memory.
    files_wanted: bool,
    fetching: bool,
    pub twins: Option<Arc<Vec<Set>>>,
    /// Files that are being removed, or wait for it.
    pub leaving: HashSet<u32>,
    pub programs: Option<Arc<Vec<Program>>>,
    /// None while it is being fetched or when there is none.
    pub icons: HashMap<String, Option<Vec<u32>>>,
    pub startup: Option<Vec<Startup>>,
    pub load: Option<Load>,
    pub drives: Vec<Drive>,
    pub bin: (u64, usize),
    pub suggestions: Vec<Suggestion>,
    pub tasks: Queue,
    /// The clean that has the screen for itself. All others work in the background.
    pub front: Option<u64>,
    pub done: Option<Done>,
    pub said: Vec<Said>,
    /// The preview that came in last, and the number of the one asked for last.
    pub looked: Option<(u64, Arc<peek::Seen>)>,
    asked: u64,
    pub update: State,
    /// Someone pressed the button and wants to see the new version, not hear of it later.
    pub now: bool,
    /// Without the internet it tries again an hour later.
    look_again: i64,
    pub scanning: bool,
    /// Something changed while the sizes were being taken, so they are taken once more before they count.
    look_twice: bool,
    /// The window for choosing a folder is open.
    choosing: bool,
    /// Startup entries whose change is on its way to Windows, by name and whether they belong to the user.
    switching: HashSet<(String, bool)>,
    /// Someone asked for duplicates while the index was not there yet.
    want_twins: bool,
    /// The chart as it was made last, and what from.
    chart: Option<(ChartKey, Arc<Vec<Bucket>>)>,
    watch: Option<Arc<AtomicBool>>,
    /// The folders that are never touched, for work that waits: what counts is the list at the moment it begins.
    kept: Arc<Mutex<Vec<String>>>,
    pub offset: i64,
}

impl Model {
    pub fn new() -> Model {
        #[cfg(feature = "dev")]
        if sample() {
            let settings = Settings { version: update::NOW.into(), welcomed: std::env::var_os("CLEANER_WELCOME").is_none(), theme: std::env::var("CLEANER_THEME").ok().and_then(|t| t.parse().ok()).unwrap_or(0), place: std::env::var("CLEANER_PLACE").ok().and_then(|p| p.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<i32>>().try_into().ok()), ..Default::default() };
            return Model { settings, history: sample::history(), drives: sample::drives(), bin: (1360 << 20, 41), ..Default::default() };
        }
        let settings = Settings::load();
        Model { kept: Arc::new(Mutex::new(settings.kept.clone())), settings, history: store::load_history(), offset: win::local_offset(), drives: win::drives(), ..Default::default() }
    }

    // ── reading ──

    pub fn system_drive(&self) -> Option<&Drive> {
        self.drives.first()
    }
    pub fn free_part(&self) -> f32 {
        self.system_drive().map_or(1.0, |d| d.free as f32 / d.total.max(1) as f32)
    }
    /// Whether an item can be cleaned: its program does not run, and nothing else is cleaning it.
    pub fn open(&self, i: usize) -> bool {
        self.items.as_ref().is_some_and(|v| !v[i].busy) && !self.taken.get(i).is_some_and(|t| *t)
    }
    pub fn picked_bytes(&self) -> u64 {
        self.items.iter().flatten().enumerate().filter(|(n, _)| self.picked[*n] && self.open(*n)).map(|(_, i)| i.size).sum()
    }
    /// Everything that is safe, whatever is ticked at the moment.
    pub fn safe_bytes(&self) -> u64 {
        self.items.iter().flatten().enumerate().filter(|(n, i)| i.group.safe() && self.open(*n)).map(|(_, i)| i.size).sum()
    }
    pub fn group(&self, g: Group) -> Vec<usize> {
        self.items.iter().flatten().enumerate().filter(|(_, i)| i.group == g).map(|(n, _)| n).collect()
    }
    pub fn freed(&self) -> u64 {
        self.history.iter().map(|c| c.bytes).sum()
    }
    pub fn indexing(&self) -> bool {
        self.tasks.of(Kind::Index).is_some()
    }
    /// How many files the index has seen so far.
    pub fn seen(&self) -> usize {
        self.tasks.of(Kind::Index).map_or(0, |t| t.progress.files.load(Relaxed))
    }
    pub fn busy(&self) -> bool {
        self.scanning || self.indexing()
    }
    /// The Recycle Bin is being emptied or will be, by itself or as part of a clean.
    pub fn emptying(&self) -> bool {
        self.tasks.all().iter().any(|t| t.items.iter().any(|i| i.0 == Group::Bin))
    }

    // ── work in the background ──

    fn add(&mut self, kind: Kind, total: u64, items: Vec<(Group, String)>, paths: Vec<String>, job: Job) -> u64 {
        // They are taken anew afterwards. If the program ends before that, old ones would be wrong.
        if kind.removes() && self.on_disk() {
            store::forget_sizes();
        }
        let id = self.tasks.add(kind, total, items, paths, job);
        self.mark();
        self.pump();
        self.think();
        id
    }
    /// Starts whatever may start now.
    fn pump(&mut self) {
        for (id, progress, job) in self.tasks.start() {
            work(move || {
                let o = job(&progress);
                tell(News::Over(id, o));
            });
        }
    }
    /// Finds out which items and files are taken care of already.
    fn mark(&mut self) {
        let items: HashSet<&(Group, String)> = self.tasks.all().iter().flat_map(|t| &t.items).collect();
        self.taken = self.items.iter().flatten().map(|i| items.contains(&(i.group, i.name.clone()))).collect();
        let paths: HashSet<&str> = self.tasks.all().iter().flat_map(|t| &t.paths).map(|p| p.as_str()).collect();
        self.leaving = self.index.as_ref().map(|x| x.find(&paths).into_iter().collect()).unwrap_or_default();
    }
    pub fn stop(&mut self, id: u64) {
        self.tasks.stop(id);
        if self.front == Some(id) && self.tasks.get(id).is_none() {
            self.front = None;
        }
        self.mark();
        self.pump();
        self.think();
    }
    /// The program ends.
    pub fn stop_all(&mut self) {
        self.tasks.stop_all(|_| true);
    }

    // ── new versions of Cleaner ──

    pub fn look_for_update(&mut self, asked: bool) {
        if !matches!(self.update, State::Idle | State::Current | State::Failed(_)) {
            // It is at it already, but from here on someone waits for the answer.
            self.now |= asked;
            return;
        }
        self.now = asked;
        self.update = State::Checking;
        self.look_again = files::now() + 3600;
        #[cfg(feature = "dev")]
        if sample() && std::env::var_os("CLEANER_UPDATE").is_none() {
            return work(|| {
                pretend(&Default::default(), 700, |_| {});
                tell(News::Latest(Ok(std::env::var("CLEANER_LATEST").ok())));
            });
        }
        work(|| tell(News::Latest(update::look())));
    }
    pub fn fetch_update(&mut self) {
        let State::Found(v) = &self.update else { return };
        let (v, a) = (v.clone(), Arc::new(Amount::default()));
        self.update = State::Loading(v.clone(), a.clone());
        #[cfg(feature = "dev")]
        if sample() && std::env::var_os("CLEANER_UPDATE").is_none() {
            a.total.store(1 << 20, Relaxed);
            return work(move || {
                pretend(&Default::default(), 2500, |n| {
                    a.done.fetch_add((1 << 20) / n, Relaxed);
                });
                tell(News::Fetched(Ok(Default::default())));
            });
        }
        work(move || tell(News::Fetched(update::fetch(&v, &a))));
    }
    /// Closes this version and opens the new one.
    pub fn install_update(&mut self, hidden: bool) {
        let State::Ready(v, p) = &self.update else { return };
        let p = p.clone();
        self.update = State::Starting(v.clone());
        self.settings.save();
        work(move || tell(News::Replaced(update::install(&p, hidden))));
    }

    // ── scanning ──

    /// Shows what is known and looks at what is not. What was found less than a day ago is taken from the disk, unless
    /// `again` asks for a new look.
    pub fn scan(&mut self, again: bool) {
        if self.index.is_none() && !again && self.on_disk() {
            self.index = Index::load(&store::index_file(), false).map(Arc::new);
        }
        if again {
            if !self.scanning {
                self.look_for_junk();
            }
        } else {
            self.recall_junk();
        }
        self.look_at_drives();
        self.look_at_startup();
        self.think();
        let old = self.index.as_ref().is_none_or(|x| !fresh(x.at));
        if (again || old) && !self.indexing() {
            // Numbers of files mean something else in a new index, so what compares the old one starts over.
            self.want_twins |= self.tasks.of(Kind::Twins).is_some();
            self.tasks.stop_all(|k| k == Kind::Twins);
            self.twins = None;
            let job = self.index_job();
            self.add(Kind::Index, 0, vec![], vec![], job);
        }
    }
    fn index_job(&self) -> Job {
        #[cfg(feature = "dev")]
        if sample() {
            return Box::new(|p| {
                pretend(p, 1000, |n| {
                    p.files.fetch_add(412_806 / n as usize, Relaxed);
                });
                Outcome::Indexed(Box::new(sample::index()))
            });
        }
        let (kept, drives) = (self.settings.kept.clone(), self.drives.clone());
        Box::new(move |p| {
            let home = Roots::of_this_pc().home;
            let mut roots: Vec<String> = drives.into_iter().map(|d| d.root).collect();
            if !home.is_empty() {
                roots.push(home.clone());
            }
            let mut x = index::build(&roots, &home, &kept, Some(&store::folders_file()), &p.files, &p.stop);
            // Half a look is worth nothing.
            if !p.stop.load(Relaxed) {
                x.save(&store::index_file());
            }
            Outcome::Indexed(Box::new(x))
        })
    }
    /// Whether what was found is kept on the disk. A made-up PC is not, and tests leave the real one alone.
    fn on_disk(&self) -> bool {
        #[cfg(feature = "dev")]
        if sample() {
            return false;
        }
        !cfg!(test)
    }
    /// A screen that shows files opens or closes. Only in between is the list of them in memory.
    pub fn need_files(&mut self, on: bool) {
        self.files_wanted = on;
        let Some(x) = &mut self.index else { return };
        if !on && x.full && x.stored {
            Arc::make_mut(x).lighten();
        } else if on && !x.full && !self.fetching {
            self.fetching = true;
            work(|| tell(News::Files(Index::load(&store::index_file(), true).map(Box::new))));
        }
    }
    /// The index with its files, read right now if they are not in memory.
    fn whole(&mut self) -> Option<Arc<Index>> {
        if self.index.as_ref().is_some_and(|x| !x.full) {
            self.take_files(Index::load(&store::index_file(), true));
        }
        self.index.clone()
    }
    /// The list of files came from the disk. Without it there is nothing to show, so the drives are read again.
    fn take_files(&mut self, x: Option<Index>) {
        match x {
            Some(x) if self.index.as_ref().is_none_or(|i| i.at == x.at) => self.index = Some(Arc::new(x)),
            // A newer look came in between.
            Some(_) => self.need_files(self.files_wanted),
            None if self.index.as_ref().is_some_and(|i| !i.full) => {
                self.index = None;
                if !self.indexing() {
                    let job = self.index_job();
                    self.add(Kind::Index, 0, vec![], vec![], job);
                }
            }
            None => {}
        }
    }
    /// Sizes from the last look. Only what they belong to is read anew, which takes a moment.
    fn recall_junk(&mut self) {
        let Some(s) = self.on_disk().then(Sizes::load).flatten().filter(|s| fresh(s.at)) else { return self.look_for_junk() };
        if self.scanning || self.tasks.removing() {
            return;
        }
        self.scanning = true;
        work(move || {
            let items = junk::remembered(junk::catalog(&Roots::of_this_pc()), &s);
            tell(News::Junk(with_bin(items), s.at));
        });
    }
    pub fn look_for_junk(&mut self) {
        // While something is removed the sizes would be wrong a moment later. It is looked at again afterwards.
        if self.scanning || self.tasks.removing() {
            self.look_twice |= self.scanning;
            return;
        }
        self.scanning = true;
        self.look_twice = false;
        #[cfg(feature = "dev")]
        if sample() {
            return work(|| {
                std::thread::sleep(std::time::Duration::from_millis(900));
                tell(News::Junk(sample::junk(), files::now()));
            });
        }
        let kept = self.settings.kept.clone();
        work(move || {
            let r = Roots::of_this_pc();
            let items = junk::measure(junk::catalog(&r), &r, &kept);
            let at = files::now();
            Sizes { at, list: items.iter().map(|i| (i.group as usize, i.name.clone(), i.size, i.files)).collect() }.save();
            tell(News::Junk(with_bin(items), at));
        });
    }
    /// Free room, and what is in the Recycle Bin. Both change outside of this program as well.
    pub fn look_at_drives(&mut self) {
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
    /// Compares files, as soon as there is an index to take them from.
    pub fn look_for_twins(&mut self) {
        if self.twins.is_some() || self.tasks.of(Kind::Twins).is_some() {
            return;
        }
        let Some(x) = self.index.clone().filter(|_| !self.indexing()) else {
            self.want_twins = true;
            return;
        };
        self.want_twins = false;
        #[cfg(feature = "dev")]
        if sample() {
            let job: Job = Box::new(move |p| {
                pretend(p, 4000, |n| {
                    p.done.fetch_add((9 << 30) / n, Relaxed);
                });
                Outcome::Twins(sample::twins(&x))
            });
            self.add(Kind::Twins, 9 << 30, vec![], vec![], job);
            return;
        }
        // The job owns the index and lets go of it before the news arrives, so it can be changed in place again.
        let job: Job = Box::new(move |p| {
            if x.full {
                return Outcome::Twins(twins::find(&x, p));
            }
            let list = Index::load(&store::index_file(), true).filter(|f| f.at == x.at);
            Outcome::Twins(list.map(|x| twins::find(&x, p)).unwrap_or_default())
        });
        self.add(Kind::Twins, 0, vec![], vec![], job);
    }
    /// Fetches a preview. It comes in as `looked` with the number returned here.
    pub fn look(&mut self, t: peek::Target) -> u64 {
        self.asked += 1;
        self.looked = None;
        let id = self.asked;
        #[cfg(feature = "dev")]
        if sample() {
            tell(News::Looked(id, Box::new(sample::look(&t))));
            return id;
        }
        let kept = self.settings.kept.clone();
        work(move || tell(News::Looked(id, Box::new(peek::look(&t, &kept)))));
        id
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
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    continue;
                }
                let first = before == (0, 0);
                tell(News::Load(win::load(&mut before)));
                std::thread::sleep(std::time::Duration::from_millis(if first { 300 } else { 2500 }));
            }
        });
    }
    /// Hands over the icon of a program. The first call fetches it. Once it is on the graphics card nobody needs it here.
    pub fn icon(&mut self, spec: &str) -> Option<Vec<u32>> {
        if spec.is_empty() {
            return None;
        }
        if !self.icons.contains_key(spec) {
            self.icons.insert(spec.into(), None);
            want_icon(spec.to_string());
        }
        self.icons.get(spec)?.as_ref()?;
        self.icons.remove(spec).flatten()
    }

    // ── choosing ──

    pub fn pick(&mut self, i: usize, on: bool) {
        // Windows' own part is cleaned by a helper that does all of it or nothing.
        let Some(items) = &self.items else { return };
        let g = items[i].group;
        for (n, item) in items.iter().enumerate() {
            if n == i || g == Group::Windows && item.group == g {
                self.picked[n] = on && !item.busy && !self.taken.get(n).is_some_and(|t| *t);
            }
        }
    }
    pub fn pick_group(&mut self, g: Group, on: bool) {
        for i in self.group(g) {
            self.pick(i, on);
        }
    }
    pub fn pick_safe(&mut self) {
        self.picked = self.items.iter().flatten().enumerate().map(|(n, i)| i.group.safe() && self.open(n)).collect();
    }
    pub fn pick_all(&mut self, on: bool) {
        self.picked = (0..self.items.iter().flatten().count()).map(|n| on && self.open(n)).collect();
    }

    // ── doing ──

    /// Removes what is ticked, after whatever is being removed already. Returns the number of the task.
    pub fn clean(&mut self) -> Option<u64> {
        let chosen: Vec<Item> = self.items.iter().flatten().enumerate().filter(|(n, _)| self.picked[*n] && self.open(*n)).map(|(_, i)| i.clone()).collect();
        if chosen.is_empty() {
            return None;
        }
        let total = chosen.iter().map(|i| i.size).sum::<u64>().max(1);
        let names = chosen.iter().map(|i| (i.group, i.name.clone())).collect();
        self.done = None;
        self.picked.fill(false);
        #[cfg(feature = "dev")]
        if sample() {
            let job: Job = Box::new(move |p| {
                pretend(p, 5000, |n| {
                    p.bytes.fetch_add(total / n, Relaxed);
                    p.files.fetch_add(249, Relaxed);
                });
                Outcome::Cleaned(Done { bytes: p.bytes.load(Relaxed), files: p.files.load(Relaxed), left: 3, ..Default::default() })
            });
            return Some(self.add(Kind::Clean, total, names, vec![], job));
        }
        let kept = self.kept.clone();
        let job: Job = Box::new(move |p| {
            let kept = kept.lock().map(|k| k.clone()).unwrap_or_default();
            let r = Roots::of_this_pc();
            let has = |g: Group| chosen.iter().any(|i| i.group == g);
            // It may have waited for a while, and a browser may have been opened since.
            let busy: HashSet<(Group, String)> = junk::catalog(&r).into_iter().filter(|i| i.busy).map(|i| (i.group, i.name)).collect();
            let mine: Vec<Item> =
                chosen.iter().filter(|i| !matches!(i.group, Group::Windows | Group::Bin) && !busy.contains(&(i.group, i.name.clone()))).cloned().collect();
            junk::clean(&mine, &r, &kept, p);
            if has(Group::Bin) && !p.stop.load(Relaxed) {
                let (size, n) = win::bin();
                if win::empty_bin() {
                    p.bytes.fetch_add(size, Relaxed);
                    p.files.fetch_add(n, Relaxed);
                }
            }
            let mut refused = false;
            if has(Group::Windows) && !p.stop.load(Relaxed) {
                match win::clean_system() {
                    Some(b) => {
                        p.bytes.fetch_add(b, Relaxed);
                    }
                    None => refused = true,
                }
            }
            Outcome::Cleaned(Done { bytes: p.bytes.load(Relaxed), files: p.files.load(Relaxed), left: p.failed.load(Relaxed), auto: false, refused })
        });
        Some(self.add(Kind::Clean, total, names, vec![], job))
    }
    /// Cleans only what is safe, without a window. `asked` from the tray menu, otherwise because it was due.
    pub fn clean_quietly(&mut self, asked: bool) {
        if self.tasks.of(Kind::Quiet).is_some() {
            return;
        }
        let total = self.safe_bytes();
        let names: Vec<(Group, String)> = self.items.iter().flatten().enumerate().filter(|(n, i)| i.group.safe() && self.open(*n)).map(|(_, i)| (i.group, i.name.clone())).collect();
        // A clean that is going on has all of it already.
        if names.is_empty() && self.tasks.of(Kind::Clean).is_some() {
            return;
        }
        #[cfg(feature = "dev")]
        if sample() {
            let job: Job = Box::new(move |_| Outcome::Cleaned(Done { bytes: 1 << 30, files: 900, auto: !asked, ..Default::default() }));
            self.add(Kind::Quiet, total, names, vec![], job);
            return;
        }
        let (kept, old_bin) = (self.kept.clone(), self.settings.old_bin && !asked);
        let job: Job = Box::new(move |p| {
            let kept = kept.lock().map(|k| k.clone()).unwrap_or_default();
            let r = Roots::of_this_pc();
            let items: Vec<Item> = junk::catalog(&r).into_iter().filter(|i| i.group.safe()).collect();
            junk::clean(&items, &r, &kept, p);
            if old_bin && !p.stop.load(Relaxed) {
                win::trim_bin(30, p);
            }
            Outcome::Cleaned(Done { bytes: p.bytes.load(Relaxed), files: p.files.load(Relaxed), left: p.failed.load(Relaxed), auto: !asked, refused: false })
        });
        self.add(Kind::Quiet, total, names, vec![], job);
    }
    /// Once a minute.
    pub fn chores(&mut self) {
        if self.settings.look_due(files::now()) && files::now() > self.look_again {
            self.look_for_update(false);
        }
        if self.settings.due(files::now(), self.free_part()) && !self.tasks.removing() && !win::busy_screen() {
            self.clean_quietly(false);
        } else if self.settings.when_low {
            self.look_at_drives();
        }
    }

    /// Moves files to the Recycle Bin. Copies are first compared byte by byte with the one that stays.
    pub fn remove(&mut self, mut ids: Vec<u32>) {
        let Some(x) = self.whole() else { return };
        ids.retain(|i| !self.leaving.contains(i) && !x.dead(*i as usize));
        let sets = self.twins.clone().unwrap_or_default();
        twins::leave_one(&sets, &mut ids);
        if ids.is_empty() {
            return;
        }
        // For every copy, the path of the file it has to be equal to: one that is not leaving as well. If all others
        // are on their way, it is compared with one of those, finds it gone, and stays.
        let chosen: HashSet<u32> = ids.iter().copied().collect();
        let mut twin: HashMap<u32, u32> = HashMap::new();
        for s in sets.iter() {
            let rest = || s.files.iter().filter(|f| !chosen.contains(f));
            if let Some(stays) = rest().find(|f| !self.leaving.contains(f)).or_else(|| rest().next()) {
                twin.extend(s.files.iter().filter(|f| chosen.contains(f)).map(|f| (*f, *stays)));
            }
        }
        let path = |i: u32| x.path(&x.files[i as usize]);
        let jobs: Vec<(String, u64, Option<String>)> = ids.iter().map(|i| (path(*i), x.files[*i as usize].size, twin.get(i).map(|t| path(*t)))).collect();
        let paths = jobs.iter().map(|j| j.0.clone()).collect();
        // One step for the comparison and one for the removal of each.
        let total = jobs.len() as u64 * 2;
        #[cfg(feature = "dev")]
        if sample() {
            let job: Job = Box::new(move |p| {
                let mut i = 0;
                pretend(p, 2500, |n| {
                    i += 1;
                    p.done.store(total * i / n, Relaxed);
                });
                Outcome::Recycled(jobs.into_iter().map(|j| (j.0, j.1, true)).collect())
            });
            self.add(Kind::Recycle, total, vec![], paths, job);
            return;
        }
        let job: Job = Box::new(move |p| {
            let mut out = vec![];
            // In portions, so that it can be stopped and shows how far it is.
            for part in jobs.chunks(50) {
                if p.stop.load(Relaxed) {
                    break;
                }
                let mut go = vec![];
                for (path, size, twin) in part {
                    if twin.as_ref().is_none_or(|t| twins::same(path, t)) {
                        go.push((path.clone(), *size));
                    } else {
                        out.push((path.clone(), *size, false));
                    }
                    p.done.fetch_add(1, Relaxed);
                }
                let gone = win::recycle(&go.iter().map(|g| g.0.clone()).collect::<Vec<_>>());
                out.extend(go.into_iter().zip(gone).map(|(g, gone)| (g.0, g.1, gone)));
                p.done.fetch_add(part.len() as u64, Relaxed);
            }
            Outcome::Recycled(out)
        });
        self.add(Kind::Recycle, total, vec![], paths, job);
    }
    pub fn empty_bin(&mut self) {
        if self.emptying() {
            return;
        }
        let items = vec![(Group::Bin, "Recycle Bin".to_string())];
        #[cfg(feature = "dev")]
        if sample() {
            let (bytes, files) = self.bin;
            let job: Job = Box::new(move |p| {
                pretend(p, 2000, |_| ());
                Outcome::Cleaned(Done { bytes, files, ..Default::default() })
            });
            self.add(Kind::EmptyBin, 0, items, vec![], job);
            return;
        }
        let job: Job = Box::new(|_| {
            // Files may have come in while it waited.
            let (size, files) = win::bin();
            let ok = win::empty_bin();
            Outcome::Cleaned(if ok { Done { bytes: size, files, ..Default::default() } } else { Done { refused: files > 0, ..Default::default() } })
        });
        self.add(Kind::EmptyBin, 0, items, vec![], job);
    }
    pub fn switch(&mut self, i: usize) {
        let Some(s) = self.startup.as_mut().and_then(|s| s.get_mut(i)) else { return };
        // Two changes at once could reach Windows in the wrong order.
        if self.switching.contains(&(s.name.clone(), s.user)) {
            return;
        }
        s.on = !s.on;
        let s = s.clone();
        #[cfg(feature = "dev")]
        if sample() {
            return;
        }
        self.switching.insert((s.name.clone(), s.user));
        work(move || {
            let ok = win::set_startup(&s, s.on);
            tell(News::Switched(s, ok));
        });
    }
    pub fn add_kept(&mut self) {
        if std::mem::replace(&mut self.choosing, true) {
            return;
        }
        work(|| tell(News::Keep(win::pick_folder())));
    }
    pub fn drop_kept(&mut self, i: usize) {
        self.settings.kept.remove(i);
        self.kept_changed();
    }
    fn kept_changed(&mut self) {
        if let Ok(mut k) = self.kept.lock() {
            k.clone_from(&self.settings.kept);
        }
        self.settings.save();
        self.forget_files();
        let was = self.scanning;
        self.items = None;
        if self.on_disk() {
            store::forget_found();
        }
        self.scan(true);
        // A look that was going on already knows nothing of the change.
        self.look_twice |= was;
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
        self.tasks.stop_all(|k| !k.removes());
        self.want_twins = false;
        self.index = None;
        self.files_wanted = false;
        self.twins = None;
        self.leaving = HashSet::new();
        self.chart = None;
    }

    // ── news from the workers ──

    pub fn think(&mut self) {
        self.suggestions = suggest(&Facts {
            junk: self.safe_bytes(), index: self.index.as_deref(), twins: self.twins.as_ref().map(|t| t.as_slice()),
            // What is on its way out is nothing to suggest any more.
            bin: if self.emptying() { (0, 0) } else { self.bin }, startup: self.startup.as_deref(),
            drive: self.drives.first(), settings: &self.settings, now: files::now(),
        });
    }

    /// Takes in what workers found. Returns the cleans that came to an end in the background.
    pub fn receive(&mut self) -> Vec<Done> {
        let mut quiet = vec![];
        let mut changed = false;
        for n in news() {
            match n {
                News::Files(x) => {
                    self.fetching = false;
                    // The screen may have been left again.
                    if self.files_wanted {
                        self.take_files(x.map(|x| *x));
                        self.mark();
                    }
                }
                News::Junk(mut items, at) => {
                    self.scanning = false;
                    // Something was cleaned or a folder was kept while it looked. Old sizes would bring back what is gone.
                    if self.look_twice {
                        self.look_twice = false;
                        self.look_for_junk();
                        if self.scanning {
                            continue;
                        }
                    }
                    self.looked_at = at;
                    if let Some(e) = self.index.as_ref().and_then(|x| junk::empty_folders(&x.empty)) {
                        items.retain(|i| i.group != Group::Empty);
                        items.push(e);
                    }
                    self.take_items(items);
                }
                News::Programs(p) => self.programs = Some(Arc::new(p)),
                News::Icons(v) => {
                    self.icons.extend(v);
                    continue;
                }
                News::Looked(id, s) => {
                    // A slow one may come in after the next was asked for.
                    if id == self.asked {
                        self.looked = Some((id, Arc::from(s)));
                    }
                    continue;
                }
                News::Latest(r) => {
                    if r.is_ok() {
                        self.settings.last_look = files::now();
                        self.settings.save();
                    }
                    self.update = match r {
                        Ok(Some(v)) => State::Found(v),
                        Ok(None) => State::Current,
                        // Nobody asked, so nobody has to know.
                        Err(()) if !self.now => State::Idle,
                        Err(()) => State::Failed("GitHub cannot be reached right now"),
                    };
                    if self.settings.update {
                        self.fetch_update();
                    }
                    continue;
                }
                News::Fetched(r) => {
                    let State::Loading(v, _) = &self.update else { continue };
                    self.update = match r {
                        Ok(p) => State::Ready(v.clone(), p),
                        Err(_) if !self.now => State::Idle,
                        Err(e) => State::Failed(e),
                    };
                    continue;
                }
                News::Replaced(r) => {
                    match r {
                        Ok(_) => self.said.push(Said::Replaced),
                        Err(e) => self.update = State::Failed(e),
                    }
                    continue;
                }
                News::Startup(s) => self.startup = Some(s),
                News::Switched(it, ok) => {
                    self.switching.remove(&(it.name.clone(), it.user));
                    if !ok {
                        if let Some(s) = self.startup.iter_mut().flatten().find(|s| (&s.name, s.user) == (&it.name, it.user)) {
                            s.on = !it.on;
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
                    self.bin_is(bin);
                }
                News::Over(id, o) => {
                    // Work that was given up may still report. Nobody waits for it.
                    let Some(t) = self.tasks.finish(id) else { continue };
                    match o {
                        Outcome::Cleaned(d) => {
                            self.cleaned(d, &t.items, t.stopping());
                            if self.front == Some(id) {
                                self.front = None;
                                self.done = Some(d);
                            } else {
                                quiet.push(d);
                            }
                        }
                        Outcome::Recycled(r) => self.recycled(&r),
                        Outcome::Indexed(x) => self.indexed(*x),
                        Outcome::Twins(mut t) => {
                            // Some may have gone to the bin while the rest was still being compared.
                            if let Some(x) = self.whole() {
                                t.iter_mut().for_each(|s| s.files.retain(|f| !x.dead(*f as usize)));
                                t.retain(|s| s.files.len() > 1);
                            }
                            self.twins = Some(Arc::new(t));
                        }
                    }
                    self.mark();
                    self.need_files(self.files_wanted);
                    if t.kind.removes() {
                        self.look_for_junk();
                        self.look_at_drives();
                    }
                    self.pump();
                }
                News::Keep(p) => {
                    self.choosing = false;
                    if let Some(p) = p.filter(|p| !self.settings.kept.iter().any(|k| k.eq_ignore_ascii_case(p))) {
                        self.settings.kept.push(p);
                        self.kept_changed();
                    }
                }
            }
            changed = true;
        }
        // Icons and load come in by the dozen and change nothing about the suggestions.
        if changed {
            self.think();
        }
        quiet
    }

    fn cleaned(&mut self, d: Done, items: &[(Group, String)], stopped: bool) {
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
        self.drop_items(&d, items, stopped);
    }
    /// What was cleaned leaves the list at once; the next look finds what is left of it.
    fn drop_items(&mut self, d: &Done, items: &[(Group, String)], stopped: bool) {
        if !stopped && (d.bytes > 0 || d.files > 0) {
            let gone = |i: &Item| items.iter().any(|(g, n)| *g == i.group && *n == i.name) && !(d.refused && i.group == Group::Windows);
            if let Some(mut v) = self.items.take() {
                let mut on = std::mem::take(&mut self.picked).into_iter();
                let mut picked = vec![];
                v.retain(|i| {
                    let on = on.next().unwrap_or(false);
                    let stays = !gone(i);
                    if stays {
                        picked.push(on);
                    }
                    stays
                });
                (self.items, self.picked) = (Some(v), picked);
            }
            if items.iter().any(|i| i.0 == Group::Bin) {
                self.bin = (0, 0);
            }
        }
    }
    fn recycled(&mut self, r: &[(String, u64, bool)]) {
        let gone: Vec<&(String, u64, bool)> = r.iter().filter(|r| r.2).collect();
        if !gone.is_empty() {
            self.whole();
        }
        if let Some(x) = &mut self.index {
            // By path, because the index may be a newer one by now.
            let ids: HashSet<u32> = x.find(&gone.iter().map(|g| g.0.as_str()).collect()).into_iter().collect();
            let x = Arc::make_mut(x);
            x.forget(&ids.iter().copied().collect::<Vec<_>>());
            // A list that could not be written stays in memory.
            if x.stored {
                x.save(&store::index_file());
            }
            if let Some(t) = &mut self.twins {
                let t = Arc::make_mut(t);
                t.iter_mut().for_each(|s| s.files.retain(|f| !ids.contains(f)));
                t.retain(|s| s.files.len() > 1);
            }
        }
        if !gone.is_empty() {
            self.said.push(Said::Binned(gone.len(), gone.iter().map(|g| g.1).sum()));
        }
        if gone.len() < r.len() {
            self.said.push(Said::Text(format!("{} stayed where they were", crate::ui::kit::count(r.len() - gone.len(), "file"))));
        }
    }
    fn indexed(&mut self, x: Index) {
        if let Some(mut items) = self.items.take() {
            items.retain(|i| i.group != Group::Empty);
            items.extend(junk::empty_folders(&x.empty));
            self.take_items(items);
        }
        self.index = Some(Arc::new(x));
        self.chart = None;
        if std::mem::take(&mut self.want_twins) {
            self.look_for_twins();
        }
    }

    /// The list of the clean-up says the same about the bin as the first screen.
    fn bin_is(&mut self, bin: (u64, usize)) {
        self.bin = bin;
        let listed = self.items.iter().flatten().find(|i| i.group == Group::Bin).map_or((0, 0), |i| (i.size, i.files));
        if listed != bin && !self.emptying() && let Some(mut items) = self.items.clone() {
            items.retain(|i| i.group != Group::Bin);
            items.extend(bin_item(bin));
            self.take_items(items);
        }
    }

    /// New sizes; ticks that were set stay as they were.
    fn take_items(&mut self, items: Vec<Item>) {
        let old: Vec<((Group, String), bool)> = self.items.iter().flatten().zip(&self.picked).map(|(i, p)| ((i.group, i.name.clone()), *p)).collect();
        self.picked = items
            .iter()
            .map(|i| !i.busy && old.iter().find(|(k, _)| k.0 == i.group && k.1 == i.name).map_or(i.group.safe(), |(_, p)| *p))
            .collect();
        self.items = Some(items);
        self.mark();
    }

    /// Steps of the activity chart. They are made again only when something about them changed.
    pub fn buckets(&mut self, range: usize) -> Arc<Vec<Bucket>> {
        let key = (range, (files::now() + self.offset).div_euclid(DAY), self.index.as_ref().map_or(0, |x| x.at), self.history.len());
        if let Some((k, b)) = &self.chart
            && *k == key
        {
            return b.clone();
        }
        let b = Arc::new(self.make_buckets(range));
        self.chart = Some((key, b.clone()));
        b
    }
    /// The last seven days, five weeks or six months.
    fn make_buckets(&self, range: usize) -> Vec<Bucket> {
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

    #[test]
    fn a_look_is_good_for_a_day() {
        let now = files::now();
        assert_eq!([now, now - DAY + 60, now - DAY - 1, now + 3600].map(fresh), [true, true, false, false]);
    }
    #[test]
    fn remembered_sizes_go_to_what_still_exists() {
        let s = Sizes { at: 1, list: vec![(Group::Temp as usize, "a".into(), 10, 2), (Group::App as usize, "b".into(), 5, 1), (Group::App as usize, "gone".into(), 9, 1)] };
        let got = junk::remembered(vec![item(Group::Temp, "a", 0, true), item(Group::Browser, "b", 0, false), item(Group::App, "b", 0, false)], &s);
        assert_eq!(got.iter().map(|i| (i.group, i.size, i.files, i.busy)).collect::<Vec<_>>(), [(Group::Temp, 10, 2, true), (Group::App, 5, 1, false)]);
    }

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
    fn waiting(m: &mut Model, k: Kind, items: &[(Group, &str)]) -> u64 {
        m.tasks.add(k, 1, items.iter().map(|i| (i.0, i.1.to_string())).collect(), vec![], Box::new(|_| Outcome::Cleaned(Done::default())))
    }
    #[test]
    fn what_is_being_cleaned_cannot_be_chosen_again() {
        let mut m = with(vec![item(Group::Temp, "a", 10, false), item(Group::App, "b", 5, false), item(Group::Bin, "c", 100, false)]);
        let id = waiting(&mut m, Kind::Clean, &[(Group::Temp, "a")]);
        m.mark();
        assert_eq!((m.safe_bytes(), m.taken.clone()), (5, vec![true, false, false]));
        m.pick_all(true);
        assert_eq!((m.picked.clone(), m.picked_bytes()), (vec![false, true, true], 105));
        m.pick(0, true);
        assert!(!m.picked[0]);
        // New sizes that come in meanwhile do not free it.
        m.take_items(vec![item(Group::App, "b", 6, false), item(Group::Temp, "a", 3, false)]);
        assert_eq!(m.taken, [false, true]);
        m.stop(id);
        assert_eq!((m.taken.clone(), m.safe_bytes()), (vec![false, false], 9));
    }
    #[test]
    fn the_bin_is_emptied_once_and_not_suggested_meanwhile() {
        let suggested = |m: &Model| m.suggestions.iter().any(|s| s.key == "bin");
        // By itself, and as a part of a clean that may still wait.
        for k in [Kind::EmptyBin, Kind::Clean] {
            let mut m = with(vec![item(Group::Bin, "Recycle Bin", 5 << 30, false)]);
            m.bin = (5 << 30, 7);
            m.think();
            assert!(suggested(&m) && !m.emptying());
            waiting(&mut m, k, &[(Group::Bin, "Recycle Bin")]);
            m.mark();
            m.think();
            assert!(!suggested(&m) && m.emptying() && !m.open(0), "{k:?}");
            m.empty_bin();
            assert_eq!(m.tasks.all().len(), 1, "{k:?}: a second press adds nothing");
        }
    }
    #[test]
    fn the_list_knows_what_is_in_the_bin_now() {
        let mut m = with(vec![item(Group::Temp, "a", 10, false), item(Group::Bin, "Recycle Bin", 100, false)]);
        m.pick_all(true);
        m.bin_is((300, 3));
        assert_eq!((m.picked_bytes(), m.picked.clone()), (310, vec![true, true]), "a new size, and the tick stays");
        m.bin_is((0, 0));
        assert_eq!((m.items.as_ref().unwrap().len(), m.picked.len(), m.taken.len()), (1, 1, 1));
        m.bin_is((50, 1));
        assert_eq!(m.picked, [true, false], "what comes in later is not ticked");
    }
    #[test]
    fn sizes_from_before_a_clean_are_taken_again() {
        let mut m = Model { scanning: true, ..Default::default() };
        m.look_for_junk();
        assert!(m.look_twice, "it was looking already, and what it finds is old");
        m.look_twice = false;
        m.scanning = false;
        waiting(&mut m, Kind::Clean, &[]);
        m.look_for_junk();
        assert!(!m.look_twice && !m.scanning, "after the clean it is looked at in any case");
    }
    #[test]
    fn a_startup_entry_changes_once_at_a_time() {
        let s = Startup { title: "a".into(), name: "a".into(), file: String::new(), on: true, user: true, list: "" };
        let mut m = Model { startup: Some(vec![s]), ..Default::default() };
        m.switching.insert(("a".into(), true));
        m.switch(0);
        assert!(m.startup.as_ref().unwrap()[0].on, "the change before is not through yet");
    }
    #[test]
    fn what_was_cleaned_leaves_the_list_and_the_other_ticks_stay() {
        let list = || with(vec![item(Group::Temp, "a", 10, false), item(Group::Windows, "w", 7, false), item(Group::App, "b", 5, false)]);
        let done = Done { bytes: 17, files: 2, refused: true, ..Default::default() };
        let names = [(Group::Temp, "a".to_string()), (Group::Windows, "w".to_string())];
        let left = |m: &Model| m.items.iter().flatten().map(|i| i.name.clone()).collect::<Vec<_>>();
        let mut m = list();
        m.picked = vec![false, false, true];
        m.drop_items(&done, &names, false);
        assert_eq!((left(&m), m.picked.clone()), (vec!["w".to_string(), "b".into()], vec![false, true]), "Windows' own part was refused, so it is still there");
        let mut m = list();
        m.drop_items(&done, &names, true);
        assert_eq!(left(&m).len(), 3, "after a stop only a new look can tell");
    }
    #[test]
    fn files_on_their_way_are_known_by_path() {
        let x = Index::sample(&[("C:\\me\\a.zip", 9 << 20, 1), ("C:\\me\\b.zip", 8 << 20, 1)]);
        let path = x.path(&x.files[1]);
        let mut m = Model { index: Some(Arc::new(x)), ..Default::default() };
        m.tasks.add(Kind::Recycle, 1, vec![], vec![path.clone()], Box::new(|_| Outcome::Recycled(vec![])));
        m.mark();
        assert_eq!(m.leaving, HashSet::from([1]));
        // Another scan gives the same file another number.
        m.index = Some(Arc::new(Index::sample(&[("C:\\me\\b.zip", 8 << 20, 1), ("C:\\me\\c.zip", 7 << 20, 1)])));
        m.recycled(&[(path, 8 << 20, true), ("C:\\me\\gone.zip".into(), 1, false)]);
        let x = m.index.as_ref().unwrap();
        assert_eq!((x.dead(0), x.dead(1), m.said.len()), (true, false, 2));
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
