//! One pass over the disks that answers most questions: what kinds of files there are, which are large, old or new,
//! and how big each folder is.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

use super::files::*;
use super::junk::DAY;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Installer,
    Other,
}
pub const KINDS: usize = 7;

pub fn kind_of(name: &str) -> Kind {
    // In lower case without a copy: this runs once for every file on the PC.
    let e = name.rsplit_once('.').map_or("", |x| x.1).as_bytes();
    let mut low = [0u8; 12];
    if e.len() > low.len() {
        return Kind::Other;
    }
    low[..e.len()].copy_from_slice(e);
    low.make_ascii_lowercase();
    match std::str::from_utf8(&low[..e.len()]).unwrap_or("") {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "avif" | "tif" | "tiff" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "psd" | "svg" | "ico" => Kind::Image,
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "ts" | "flv" | "3gp" => Kind::Video,
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "aiff" => Kind::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv" | "rtf" | "odt" | "ods" | "epub" => Kind::Document,
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "iso" | "img" | "vhd" | "vhdx" => Kind::Archive,
        "exe" | "msi" | "msix" | "appx" | "msixbundle" | "appxbundle" => Kind::Installer,
        _ => Kind::Other,
    }
}

/// One listed file. There can be hundreds of thousands, so it is small and its name lies with all others in one text.
#[derive(Clone, Debug)]
pub struct File {
    pub size: u64,
    modified: u32,
    folder: u32,
    name: u32,
    length: u16,
    pub kind: Kind,
    /// Which of the shelves in `MARKED` it is on.
    marks: u8,
}

impl File {
    pub fn modified(&self) -> i64 {
        self.modified as i64
    }
}

/// Three-hour steps of new files, reaching back this many days.
pub const DAYS: usize = 220;

#[derive(Default, Clone)]
pub struct Index {
    folders: Vec<String>,
    names: String,
    pub files: Vec<File>,
    /// The files in the order of their names.
    by_name: Vec<u32>,
    /// Number and size of what is on the shelves in `MARKED`.
    totals: [(usize, u64); 4],
    /// How many files were taken off the list since.
    pub gone: usize,
    pub kinds: [u64; KINDS],
    pub apps: u64,
    /// Bytes that arrived, by three-hour step, newest first.
    pub added: Vec<u64>,
    /// The largest folders a person made, with their sizes.
    pub top: Vec<(String, u64)>,
    pub empty: Vec<String>,
    pub seen: usize,
    pub at: i64,
}

impl Index {
    pub fn path(&self, f: &File) -> String {
        join(&self.folders[f.folder as usize], self.name(f))
    }
    pub fn name(&self, f: &File) -> &str {
        &self.names[f.name as usize..f.name as usize + f.length as usize]
    }
    pub fn total(&self, s: Shelf) -> (usize, u64) {
        MARKED.iter().position(|m| *m == s).map_or((0, 0), |i| self.totals[i])
    }
    /// All files, by name.
    pub fn by_name(&self) -> &[u32] {
        &self.by_name
    }
    /// Files whose name or place contains `text`, which has to be in lower case.
    pub fn matching(&self, text: &str, place: impl Fn(&str) -> String) -> impl Fn(u32) -> bool {
        let folders: Vec<bool> = self.folders.iter().map(|f| place(f).to_lowercase().contains(text)).collect();
        move |i| {
            let f = &self.files[i as usize];
            folders[f.folder as usize] || has(self.name(f), text)
        }
    }
    /// The last steps of making an index: marks, totals and orders, so that no screen has to go through all files.
    fn finish(&mut self) {
        let mut names = std::mem::take(&mut self.names);
        names.shrink_to_fit();
        self.names = names;
        self.files.sort_unstable_by_key(|f| std::cmp::Reverse(f.size));
        self.files.shrink_to_fit();
        self.folders.shrink_to_fit();
        let places: Vec<(bool, bool)> = self.folders.iter().map(|f| (has_part(f, "Downloads"), has_part(f, "Screenshots"))).collect();
        for i in 0..self.files.len() {
            let f = &self.files[i];
            let (downloads, screenshots) = places[f.folder as usize];
            let on = [
                f.size >= LARGE,
                downloads && self.at - f.modified() > OLD,
                f.kind == Kind::Image && (screenshots || self.name(f).get(..10).is_some_and(|n| n.eq_ignore_ascii_case("screenshot"))),
                downloads && f.kind == Kind::Installer,
            ];
            let size = f.size;
            for (n, _) in on.iter().enumerate().filter(|(_, on)| **on) {
                self.files[i].marks |= 1 << n;
                self.totals[n].0 += 1;
                self.totals[n].1 += size;
            }
        }
        let mut order: Vec<u32> = (0..self.files.len() as u32).collect();
        order.sort_unstable_by(|a, b| {
            let low = |i: &u32| self.name(&self.files[*i as usize]).chars().flat_map(char::to_lowercase);
            low(a).cmp(low(b)).then(a.cmp(b))
        });
        self.by_name = order;
    }
    pub fn folder(&self, f: &File) -> &str {
        &self.folders[f.folder as usize]
    }
    pub fn dead(&self, i: usize) -> bool {
        self.files[i].size == 0
    }
    /// The files at these paths that are still there.
    pub fn find(&self, paths: &HashSet<&str>) -> Vec<u32> {
        if paths.is_empty() {
            return vec![];
        }
        let names: HashSet<&str> = paths.iter().map(|p| name_of(p)).collect();
        (0..self.files.len() as u32)
            .filter(|&i| {
                let f = &self.files[i as usize];
                f.size > 0 && names.contains(self.name(f)) && paths.contains(self.path(f).as_str())
            })
            .collect()
    }
    /// Marks files that are gone, so lists can skip them without another scan.
    pub fn forget(&mut self, ids: &[u32]) {
        for i in ids {
            let f = &mut self.files[*i as usize];
            self.kinds[f.kind as usize] = self.kinds[f.kind as usize].saturating_sub(f.size);
            if f.size > 0 {
                self.gone += 1;
                for (_, t) in self.totals.iter_mut().enumerate().filter(|(n, _)| f.marks & 1 << n != 0) {
                    *t = (t.0 - 1, t.1 - f.size);
                }
            }
            f.size = 0;
        }
    }
}

fn has_part(path: &str, name: &str) -> bool {
    path.split(['\\', '/']).any(|p| p.eq_ignore_ascii_case(name))
}
/// Whether `name` contains `text`, whatever its case. Plain names are compared as they are, without a copy.
fn has(name: &str, text: &str) -> bool {
    if name.is_ascii() {
        text.is_empty() || name.as_bytes().windows(text.len()).any(|w| w.eq_ignore_ascii_case(text.as_bytes()))
    } else {
        name.to_lowercase().contains(text)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Zone {
    /// A person's own files: listed one by one.
    Mine,
    /// Programs and their data: only added up. Deleting single files here breaks things.
    Apps,
}

struct Job {
    path: String,
    zone: Zone,
    depth: u16,
    /// Index into the list of top folders, or none.
    top: u32,
}

/// Folders whose content belongs to a program, wherever they are.
const APP_FOLDERS: [&str; 17] = [
    "appdata", "program files", "program files (x86)", "programdata", "steamlibrary", "steamapps", "epic games", "xboxgames", "windowsapps", "gog games",
    "riot games", "node_modules", ".git", "vendor", "venv", "msocache", "perflogs",
];
/// Windows' own. What they take is worked out from the size of the disk instead of being read.
const SKIP: [&str; 5] = ["windows", "$recycle.bin", "system volume information", "recovery", "config.msi"];
/// Smaller files are counted but not listed.
const SMALLEST: u64 = 64 * 1024;

struct Shared {
    jobs: Mutex<(Vec<Job>, usize)>,
    more: Condvar,
}

#[derive(Default)]
struct Local {
    folders: Vec<String>,
    names: String,
    files: Vec<File>,
    kinds: [u64; KINDS],
    apps: u64,
    added: Vec<u64>,
    top: HashMap<u32, u64>,
    empty: Vec<String>,
    seen: usize,
}

/// Reads all roots with several threads. `count` is the running number of files, for the counter on screen.
pub fn build(roots: &[String], home: &str, kept: &[String], count: &AtomicUsize, stop: &AtomicBool) -> Index {
    let at = now();
    let mut jobs: Vec<Job> = vec![];
    let mut names: Vec<String> = vec![];
    for r in roots {
        // The first level becomes the folders the storage screen shows.
        let mut dirs = vec![];
        list(r, |e| {
            if e.dir && !e.link {
                dirs.push(e.name)
            }
        });
        for d in dirs {
            let p = join(r, &d);
            if inside(home, &p) || SKIP.iter().any(|s| s.eq_ignore_ascii_case(&d)) {
                continue; // the home folder is a root of its own
            }
            names.push(p.clone());
            jobs.push(Job { zone: zone(&d, Zone::Mine), path: p, depth: 1, top: names.len() as u32 - 1 });
        }
        jobs.push(Job { path: r.clone(), zone: Zone::Mine, depth: 0, top: u32::MAX });
    }
    let threads = super::threads();
    let shared = Shared { jobs: Mutex::new((jobs, 0)), more: Condvar::new() };
    let locals: Vec<Local> = std::thread::scope(|s| {
        let t: Vec<_> = (0..threads).map(|_| s.spawn(|| work(&shared, home, kept, count, stop, at))).collect();
        t.into_iter().filter_map(|t| t.join().ok()).collect()
    });

    let mut out = Index { at, added: vec![0; DAYS * 8], ..Default::default() };
    let mut tops = vec![0u64; names.len()];
    out.files.reserve_exact(locals.iter().map(|l| l.files.len()).sum());
    out.names.reserve_exact(locals.iter().map(|l| l.names.len()).sum());
    for l in locals {
        let base = out.folders.len() as u32;
        out.folders.extend(l.folders);
        let text = out.names.len() as u32;
        out.names.push_str(&l.names);
        out.files.extend(l.files.into_iter().map(|mut f| {
            f.folder += base;
            f.name += text;
            f
        }));
        (0..KINDS).for_each(|i| out.kinds[i] += l.kinds[i]);
        out.apps += l.apps;
        l.added.iter().enumerate().for_each(|(i, v)| out.added[i] += v);
        l.top.iter().for_each(|(i, v)| tops[*i as usize] += v);
        out.empty.extend(l.empty);
        out.seen += l.seen;
    }
    out.top = names.into_iter().zip(tops).filter(|t| t.1 > 0).collect();
    out.top.sort_by_key(|t| std::cmp::Reverse(t.1));
    out.empty.sort();
    out.finish();
    out
}

fn zone(name: &str, parent: Zone) -> Zone {
    if parent == Zone::Apps || name.starts_with('.') || APP_FOLDERS.iter().any(|a| a.eq_ignore_ascii_case(name)) { Zone::Apps } else { Zone::Mine }
}

fn work(shared: &Shared, home: &str, kept: &[String], count: &AtomicUsize, stop: &AtomicBool, at: i64) -> Local {
    super::quiet_thread();
    let mut l = Local { added: vec![0; DAYS * 8], ..Default::default() };
    let mut entries: Vec<Entry> = Vec::with_capacity(256);
    loop {
        let job = {
            let mut g = shared.jobs.lock().unwrap();
            loop {
                if stop.load(Relaxed) {
                    shared.more.notify_all();
                    return l;
                }
                if let Some(j) = g.0.pop() {
                    g.1 += 1;
                    break j;
                }
                if g.1 == 0 {
                    shared.more.notify_all();
                    return l;
                }
                g = shared.more.wait(g).unwrap();
            }
        };
        entries.clear();
        list(&job.path, |e| entries.push(e));
        let mut found = vec![];
        let (mut exe, mut dll, mut files) = (false, false, 0);
        for e in &entries {
            if e.dir {
                // The root folders were split up before; do not walk them twice.
                if !e.link && job.depth > 0 {
                    let p = join(&job.path, &e.name);
                    if !kept.iter().any(|k| inside(&p, k)) {
                        found.push(Job { zone: zone(&e.name, job.zone), path: p, depth: job.depth + 1, top: job.top });
                    }
                }
            } else {
                files += 1;
                let n = e.name.as_bytes();
                exe |= n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(b".exe");
                dll |= n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(b".dll");
            }
        }
        // A program someone unpacked by hand: its files belong together.
        let zone = if exe && dll { Zone::Apps } else { job.zone };
        if zone == Zone::Apps {
            found.iter_mut().for_each(|j| j.zone = Zone::Apps);
        }
        if entries.is_empty() && zone == Zone::Mine && job.depth >= 2 && inside(&job.path, home) {
            l.empty.push(job.path.clone());
        }
        let mut folder = None;
        let mut sum = 0;
        for e in entries.drain(..).filter(|e| !e.dir && !e.link) {
            let size = if e.cloud { 0 } else { e.size };
            sum += size;
            if zone == Zone::Apps {
                l.apps += size;
                continue;
            }
            let kind = kind_of(&e.name);
            l.kinds[kind as usize] += size;
            let age = (at - e.created).max(0) / (DAY / 8);
            if (age as usize) < l.added.len() {
                l.added[age as usize] += size;
            }
            if size >= SMALLEST {
                let f = *folder.get_or_insert_with(|| {
                    l.folders.push(job.path.clone());
                    l.folders.len() as u32 - 1
                });
                l.files.push(File { size, modified: e.modified.clamp(0, u32::MAX as i64) as u32, folder: f, name: l.names.len() as u32, length: e.name.len() as u16, kind, marks: 0 });
                l.names.push_str(&e.name);
            }
        }
        if job.top != u32::MAX {
            *l.top.entry(job.top).or_default() += sum;
        }
        l.seen += files;
        count.fetch_add(files, Relaxed);
        let mut g = shared.jobs.lock().unwrap();
        g.1 -= 1;
        let n = found.len();
        g.0.append(&mut found);
        if n > 1 || g.1 == 0 {
            shared.more.notify_all();
        } else if n == 1 {
            shared.more.notify_one();
        }
    }
}

/// Collections on the home screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Shelf {
    Large,
    Downloads,
    Screenshots,
    Installers,
    Images,
    Videos,
    Audio,
    Documents,
    Archives,
    All,
}
/// The shelves of the home screen. Every file knows whether it is on them.
const MARKED: [Shelf; 4] = [Shelf::Large, Shelf::Downloads, Shelf::Screenshots, Shelf::Installers];
pub const LARGE: u64 = 100 << 20;
pub const OLD: i64 = 60 * DAY;

impl Shelf {
    pub fn title(self) -> &'static str {
        match self {
            Shelf::Large => "Large files",
            Shelf::Downloads => "Old downloads",
            Shelf::Screenshots => "Screenshots",
            Shelf::Installers => "Installers",
            Shelf::Images => "Images",
            Shelf::Videos => "Videos",
            Shelf::Audio => "Audio",
            Shelf::Documents => "Documents",
            Shelf::Archives => "Archives",
            Shelf::All => "All files",
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            Shelf::Large => "Over 100 MB each",
            Shelf::Downloads => "Untouched for 60 days",
            Shelf::Screenshots => "Often needed only once",
            Shelf::Installers => "Already installed, most likely",
            _ => "",
        }
    }
    pub fn holds(self, f: &File) -> bool {
        match self {
            Shelf::Large => f.marks & 1 != 0,
            Shelf::Downloads => f.marks & 2 != 0,
            Shelf::Screenshots => f.marks & 4 != 0,
            Shelf::Installers => f.marks & 8 != 0,
            Shelf::Images => f.kind == Kind::Image,
            Shelf::Videos => f.kind == Kind::Video,
            Shelf::Audio => f.kind == Kind::Audio,
            Shelf::Documents => f.kind == Kind::Document,
            Shelf::Archives => f.kind == Kind::Archive,
            Shelf::All => true,
        }
    }
    pub fn list(self, x: &Index) -> Vec<u32> {
        (0..x.files.len() as u32).filter(|&i| !x.dead(i as usize) && self.holds(&x.files[i as usize])).collect()
    }
}

#[cfg(any(test, feature = "dev"))]
impl Index {
    /// For tests and pictures: an index from a plain list of path, size and days since the last change.
    pub fn sample(list: &[(&str, u64, i64)]) -> Index {
        let mut x = Index { at: now(), added: vec![0; DAYS * 8], ..Default::default() };
        for (p, size, days) in list {
            let dir = parent_of(p).to_string();
            let folder = x.folders.iter().position(|f| *f == dir).unwrap_or_else(|| {
                x.folders.push(dir);
                x.folders.len() - 1
            }) as u32;
            let kind = kind_of(p);
            x.kinds[kind as usize] += size;
            x.files.push(File { size: *size, modified: (x.at - days * DAY) as u32, folder, name: x.names.len() as u32, length: name_of(p).len() as u16, kind, marks: 0 });
            x.names.push_str(name_of(p));
        }
        x.finish();
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree(name: &str, files: &[(&str, usize)]) -> String {
        let base = std::env::temp_dir().join(format!("cleaner-index-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for (f, n) in files {
            let p = f.split('/').fold(base.clone(), |a, b| a.join(b));
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![1u8; *n]).unwrap();
        }
        base.to_str().unwrap().to_string()
    }
    fn index(home: &str, kept: &[String]) -> Index {
        build(&[home.to_string()], home, kept, &AtomicUsize::new(0), &AtomicBool::new(false))
    }

    #[test]
    fn counts_every_file_once() {
        let k = 100 * 1024;
        let h = tree("once", &[("a.jpg", k), ("Pictures/b.png", k), ("Pictures/deep/er/c.mp4", k), ("Documents/d.pdf", 10)]);
        let x = index(&h, &[]);
        assert_eq!(x.seen, 4);
        assert_eq!(x.kinds[Kind::Image as usize], 2 * k as u64);
        assert_eq!(x.kinds[Kind::Document as usize], 10);
        assert_eq!(x.files.len(), 3, "small files are counted, not listed");
        assert_eq!(x.added.iter().sum::<u64>(), 3 * k as u64 + 10);
        assert_eq!(x.top[0], (join(&h, "Pictures"), 2 * k as u64));
        assert!(x.files.iter().all(|f| fs::metadata(x.path(f)).is_ok()));
    }

    #[test]
    fn files_of_programs_are_added_up_but_never_offered() {
        let k = 100 * 1024;
        let h = tree("apps", &[("AppData/x/big.mp4", k), ("code/node_modules/p/i.png", k), ("Tools/run.exe", k), ("Tools/lib.dll", k), ("Tools/data/movie.mp4", k), (".ssh/key.zip", k), ("Videos/mine.mp4", k)]);
        let x = index(&h, &[]);
        assert_eq!(x.files.iter().map(|f| x.name(f)).collect::<Vec<_>>(), ["mine.mp4"]);
        assert_eq!(x.apps, 6 * k as u64);
    }

    #[test]
    fn finds_empty_folders_below_the_first_level_only() {
        let h = tree("empty", &[("Documents/a.txt", 1)]);
        fs::create_dir_all(format!("{h}/Documents/old/nothing")).unwrap();
        fs::create_dir_all(format!("{h}/Saved Games")).unwrap();
        assert_eq!(index(&h, &[]).empty, [join(&join(&join(&h, "Documents"), "old"), "nothing")]);
    }

    #[test]
    fn kept_folders_are_not_listed() {
        let h = tree("kept", &[("Videos/raw/a.mp4", 100_000), ("Videos/b.mp4", 100_000)]);
        let x = index(&h, &[join(&join(&h, "Videos"), "raw")]);
        assert_eq!(x.files.len(), 1);
    }

    #[test]
    fn shelves() {
        let x = Index::sample(&[("C:\\Users\\me\\Downloads\\old.zip", 200 << 20, 90), ("C:\\Users\\me\\Downloads\\new.exe", 5 << 20, 2), ("C:\\Users\\me\\Pictures\\Screenshots\\a.png", 1 << 20, 1)]);
        let n = |s: Shelf| s.list(&x).len();
        assert_eq!([Shelf::Large, Shelf::Downloads, Shelf::Installers, Shelf::Screenshots, Shelf::All].map(n), [1, 1, 1, 1, 3]);
    }

    #[test]
    fn totals_orders_and_search_agree_with_the_list() {
        let mut x = Index::sample(&[
            ("C:\\Users\\me\\Downloads\\Zoo.zip", 200 << 20, 90), ("C:\\Users\\me\\Downloads\\alpha.exe", 5 << 20, 70), ("C:\\Users\\me\\Music\\Émile.mp3", 9 << 20, 1),
            ("C:\\Users\\me\\Pictures\\Screenshot 1.png", 1 << 20, 1),
        ]);
        let check = |x: &Index| {
            for s in MARKED {
                let l = s.list(x);
                assert_eq!(x.total(s), (l.len(), l.iter().map(|i| x.files[*i as usize].size).sum()));
            }
        };
        check(&x);
        assert_eq!(x.total(Shelf::Downloads).0, 2);
        assert_eq!(x.by_name().iter().map(|i| x.name(&x.files[*i as usize])).collect::<Vec<_>>(), ["alpha.exe", "Screenshot 1.png", "Zoo.zip", "Émile.mp3"]);
        let find = |t: &str| {
            let m = x.matching(t, |f| f.to_string());
            (0..4).filter(|i| m(*i)).count()
        };
        assert_eq!(["zoo", "émile", "downloads", "nothing", ""].map(find), [1, 1, 2, 0, 4]);
        let at = x.path(&x.files[0]);
        assert_eq!(x.find(&HashSet::from([at.as_str(), "C:\\elsewhere\\alpha.exe"])), [0]);
        // Taking a file off twice counts once.
        x.forget(&[0, 0]);
        assert_eq!((x.gone, x.total(Shelf::Large)), (1, (0, 0)));
        check(&x);
        assert!(x.find(&HashSet::from([at.as_str()])).is_empty(), "it is gone");
    }

    #[test]
    fn kinds_whatever_the_case() {
        assert_eq!(["A.JPG", "b.MsixBundle", "c.tar.gz", "none", "d.averylongextension", "é.é"].map(kind_of), [Kind::Image, Kind::Installer, Kind::Archive, Kind::Other, Kind::Other, Kind::Other]);
    }

    /// What a full PC costs. Run by hand: `cargo test --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_very_full_pc() {
        let list: Vec<(String, u64, i64)> = (0..300_000u64).map(|i| (format!("C:\\Users\\me\\{}\\f{}\\IMG_{:06}.jpg", ["Pictures", "Downloads"][i as usize % 2], i % 40, i * 7919 % 1_000_003), 70_000 + i * 31, (i % 400) as i64)).collect();
        let l: Vec<(&str, u64, i64)> = list.iter().map(|x| (x.0.as_str(), x.1, x.2)).collect();
        let t = std::time::Instant::now();
        let x = Index::sample(&l);
        println!("made in {:?}, {} MB for {} files, {} bytes each", t.elapsed(), (x.files.capacity() * size_of::<File>() + x.names.capacity() + x.by_name.capacity() * 4) >> 20, x.files.len(), size_of::<File>());
        let time = |n: &str, f: &dyn Fn() -> usize| {
            let t = std::time::Instant::now();
            let r = f();
            println!("{n}: {:?} ({r})", t.elapsed());
        };
        time("totals", &|| MARKED.iter().map(|s| x.total(*s).0).sum());
        time("list of a shelf", &|| Shelf::Images.list(&x).len());
        time("search", &|| {
            let m = x.matching("img_00", |f| f.to_string());
            (0..300_000).filter(|i| m(*i)).count()
        });
    }

    #[test]
    fn stopping_ends_the_scan() {
        let h = tree("stop", &[("a/b/c.txt", 1)]);
        let x = build(&[h.clone()], &h, &[], &AtomicUsize::new(0), &AtomicBool::new(true));
        assert_eq!(x.seen, 0);
    }
}
