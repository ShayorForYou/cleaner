//! One pass over the disks that answers most questions: what kinds of files there are, which are large, old or new,
//! and how big each folder is.
//!
//! What it found is kept on the disk, so opening the program does not read the drives again. In memory there are only
//! the sums; the list of files is read from there while a screen shows it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::path::Path;

use super::files::*;
use super::junk::DAY;
use super::trail::{self, Folder, NOBODY, New, Old};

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
impl Kind {
    pub fn from(n: u8) -> Option<Kind> {
        ALL_KINDS.get(n as usize).copied()
    }
}
const ALL_KINDS: [Kind; KINDS] = [Kind::Image, Kind::Video, Kind::Audio, Kind::Document, Kind::Archive, Kind::Installer, Kind::Other];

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
    /// The list of files is here, and not only on the disk.
    pub full: bool,
    /// All of it is on the disk, so the list may be let go.
    pub stored: bool,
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
    /// Puts files in the order of their names.
    pub fn sort_by_name(&self, ids: &mut [u32]) {
        let low = |i: &u32| self.name(&self.files[*i as usize]).chars().flat_map(char::to_lowercase);
        ids.sort_unstable_by(|a, b| low(a).cmp(low(b)).then(a.cmp(b)));
    }
    /// Lets go of the list of files and keeps the sums.
    pub fn lighten(&mut self) {
        if self.stored {
            (self.folders, self.names, self.files, self.full) = (vec![], String::new(), vec![], false);
        }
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
        self.full = true;
    }
    pub fn folder(&self, f: &File) -> &str {
        &self.folders[f.folder as usize]
    }
    pub fn dead(&self, i: usize) -> bool {
        self.files.get(i).is_none_or(|f| f.size == 0)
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

/// First bytes of the file. Another version of the program with another layout gets another number.
const MAGIC: &[u8; 8] = b"CLNIDX01";
/// Bytes of one file in it.
const RECORD: usize = 24;

/// Reads the file piece by piece. Everything is checked, because a broken file must only mean another look at the disks.
struct Reader<R>(R);
impl<R: std::io::Read> Reader<R> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut b = [0; N];
        self.0.read_exact(&mut b).ok()?;
        Some(b)
    }
    fn n(&mut self) -> Option<u64> {
        self.bytes().map(u64::from_le_bytes)
    }
    fn text(&mut self) -> Option<String> {
        let n = self.n()?;
        let mut v = vec![];
        // Grows with what is there, not with what the number claims.
        let got = std::io::Read::read_to_end(&mut std::io::Read::take(&mut self.0, n), &mut v).ok()?;
        (got as u64 == n).then(|| String::from_utf8(v).ok())?
    }
    fn texts(&mut self) -> Option<Vec<String>> {
        (0..self.n()?).map(|_| self.text()).collect()
    }
}

impl Index {
    /// Writes everything, the sums first. Beside the old file and then over it, so there is never half of one.
    pub fn save(&mut self, path: &Path) -> bool {
        self.stored = self.full && self.write(path).is_ok();
        self.stored
    }
    fn write(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let new = path.with_extension("new");
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::io::BufWriter::new(std::fs::File::create(&new)?);
        let n = |f: &mut dyn Write, v: u64| f.write_all(&v.to_le_bytes());
        let text = |f: &mut dyn Write, t: &str| n(f, t.len() as u64).and_then(|_| f.write_all(t.as_bytes()));
        f.write_all(MAGIC)?;
        n(&mut f, self.at as u64)?;
        for v in [self.gone as u64, self.apps, self.seen as u64].into_iter().chain(self.kinds) {
            n(&mut f, v)?;
        }
        for (a, b) in self.totals {
            n(&mut f, a as u64)?;
            n(&mut f, b)?;
        }
        for v in &self.added {
            n(&mut f, *v)?;
        }
        n(&mut f, self.top.len() as u64)?;
        for (p, b) in &self.top {
            text(&mut f, p)?;
            n(&mut f, *b)?;
        }
        for list in [&self.empty, &self.folders] {
            n(&mut f, list.len() as u64)?;
            for t in list {
                text(&mut f, t)?;
            }
        }
        text(&mut f, &self.names)?;
        n(&mut f, self.files.len() as u64)?;
        for x in &self.files {
            f.write_all(&x.size.to_le_bytes())?;
            for v in [x.modified, x.folder, x.name] {
                f.write_all(&v.to_le_bytes())?;
            }
            f.write_all(&x.length.to_le_bytes())?;
            f.write_all(&[x.kind as u8, x.marks])?;
        }
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&new, path)
    }
    /// What was written last: only the sums, or with the list of files.
    pub fn load(path: &Path, full: bool) -> Option<Index> {
        let mut r = Reader(std::io::BufReader::new(std::fs::File::open(path).ok()?));
        if r.bytes()? != *MAGIC {
            return None;
        }
        let mut x = Index { at: r.n()? as i64, gone: r.n()? as usize, apps: r.n()?, seen: r.n()? as usize, full, stored: true, ..Default::default() };
        for k in &mut x.kinds {
            *k = r.n()?;
        }
        for t in &mut x.totals {
            *t = (r.n()? as usize, r.n()?);
        }
        x.added = (0..DAYS * 8).map(|_| r.n()).collect::<Option<_>>()?;
        x.top = (0..r.n()?).map(|_| Some((r.text()?, r.n()?))).collect::<Option<_>>()?;
        x.empty = r.texts()?;
        if !full {
            return Some(x);
        }
        x.folders = r.texts()?;
        x.names = r.text()?;
        for _ in 0..r.n()? {
            let b: [u8; RECORD] = r.bytes()?;
            let u = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
            let f = File {
                size: u(0) as u64 | (u(4) as u64) << 32, modified: u(8), folder: u(12), name: u(16), length: u16::from_le_bytes([b[20], b[21]]),
                kind: Kind::from(b[22])?, marks: b[23],
            };
            x.names.get(f.name as usize..f.name as usize + f.length as usize)?;
            x.folders.get(f.folder as usize)?;
            x.files.push(f);
        }
        x.files.shrink_to_fit();
        x.folders.shrink_to_fit();
        Some(x)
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
    /// Of the folder on the drive, or 0.
    id: u64,
    zone: Zone,
    depth: u16,
    /// Index into the list of top folders, or none.
    top: u32,
    /// Its place in what is kept about folders, and the place of the folder above. Nobody if nothing is kept about it.
    nr: u32,
    parent: u32,
}

/// Folders whose content belongs to a program, wherever they are.
const APP_FOLDERS: [&str; 17] = [
    "appdata", "program files", "program files (x86)", "programdata", "steamlibrary", "steamapps", "epic games", "xboxgames", "windowsapps", "gog games",
    "riot games", "node_modules", ".git", "vendor", "venv", "msocache", "perflogs",
];
/// Windows' own. What they take is worked out from the size of the disk instead of being read.
const SKIP: [&str; 5] = ["windows", "$recycle.bin", "system volume information", "recovery", "config.msi"];
/// Smaller files are counted but not listed.
pub const SMALLEST: u64 = 64 * 1024;

struct Shared<'a> {
    jobs: Mutex<(Vec<Job>, usize)>,
    more: Condvar,
    next: AtomicU32,
    look: Look<'a>,
}

/// What stays the same for one look at the drives.
#[derive(Clone, Copy)]
struct Look<'a> {
    home: &'a str,
    kept: &'a [String],
    at: i64,
    count: &'a AtomicUsize,
    stop: &'a AtomicBool,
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
    /// What is kept about folders, and the place and end of each one in it.
    trail: Vec<u8>,
    ends: Vec<(u32, usize)>,
}

impl Local {
    fn new() -> Local {
        Local { added: vec![0; DAYS * 8], ..Default::default() }
    }
    /// Takes in one folder. `path` is asked for only when something in it is listed by name.
    fn take(&mut self, f: &Folder, at: i64, top: u32, path: impl Fn() -> String) {
        self.seen += f.count as usize;
        self.apps += f.bytes;
        let mut sum = f.bytes;
        let mut arrived = |created: u32, size: u64| {
            if let Some(a) = self.added.get_mut(((at - created as i64).max(0) / (DAY / 8)) as usize) {
                *a += size;
            }
            sum += size;
        };
        for (created, size, kind) in &f.small {
            self.kinds[*kind as usize] += *size as u64;
            arrived(*created, *size as u64);
        }
        if !f.large.is_empty() {
            self.folders.push(path());
            let mut start = 0;
            for l in &f.large {
                let name = &f.text[start..start + l.length as usize];
                start += name.len();
                let kind = kind_of(name);
                self.kinds[kind as usize] += l.size;
                arrived(l.created, l.size);
                self.files.push(File { size: l.size, modified: l.modified, folder: self.folders.len() as u32 - 1, name: self.names.len() as u32, length: l.length, kind, marks: 0 });
                self.names.push_str(name);
            }
        }
        if f.empty {
            self.empty.push(path());
        }
        if top != u32::MAX {
            *self.top.entry(top).or_default() += sum;
        }
    }
}

impl Look<'_> {
    /// Reads one folder. The folders in it go to `dirs`, with their numbers.
    fn read(&self, path: &str, depth: u16, given: Zone, entries: &mut Vec<Entry>, f: &mut Folder, dirs: &mut Vec<(String, u64)>) {
        entries.clear();
        dirs.clear();
        f.clear();
        let there = list(path, |e| entries.push(e));
        let (mut exe, mut dll) = (false, false);
        for e in entries.iter().filter(|e| !e.dir) {
            f.count += 1;
            let n = e.name.as_bytes();
            exe |= n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(b".exe");
            dll |= n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(b".dll");
        }
        // A program someone unpacked by hand: its files belong together.
        f.given = given == Zone::Apps;
        f.apps = f.given || exe && dll;
        f.empty = there && entries.is_empty() && !f.apps && depth >= 2 && inside(path, self.home);
        for e in entries.drain(..).filter(|e| !e.link) {
            let size = if e.cloud { 0 } else { e.size };
            if e.dir {
                // The root folders were split up before; do not walk them twice.
                if depth > 0 && (self.kept.is_empty() || !self.kept.iter().any(|k| inside(&join(path, &e.name), k))) {
                    dirs.push((e.name, e.id));
                }
            } else if f.apps {
                f.bytes += size;
            } else {
                f.add(size, e.created, e.modified, &e.name);
            }
        }
        self.count.fetch_add(f.count as usize, Relaxed);
    }
}

/// Goes through what is kept from the last look and reads only the folders that changed since. Whatever is not in it
/// goes to `jobs`. Returns the sums and how many folders were put down.
fn retrace(look: &Look, old: &mut Old, new: &mut New, changed: &HashMap<u8, HashSet<u64>>, first: &mut HashMap<String, (u64, u32)>, jobs: &mut Vec<Job>) -> (Local, u32) {
    /// A folder of the last look: where its name is, the folder above, and whether it is still there.
    struct Was {
        name: (u32, u32),
        parent: u32,
        nr: u32,
        top: u32,
        depth: u16,
        letter: u8,
        apps: bool,
    }
    let mut l = Local::new();
    let mut was: Vec<Was> = vec![];
    let mut names = String::new();
    // What is in the folders that were read again, until it turns up.
    let mut fresh: HashMap<u32, HashMap<String, u64>> = HashMap::new();
    let (mut f, mut entries, mut dirs, mut out, mut next) = (Folder::default(), vec![], vec![], vec![], 0u32);
    fn whole(was: &[Was], names: &str, mut i: u32) -> String {
        let mut parts = vec![];
        while let Some(w) = was.get(i as usize) {
            parts.push(&names[w.name.0 as usize..w.name.1 as usize]);
            i = w.parent;
        }
        parts.reverse();
        parts.join("\\")
    }
    while old.next(&mut f) {
        if look.stop.load(Relaxed) {
            return (l, next);
        }
        let i = was.len() as u32;
        let mut w = Was { name: (names.len() as u32, 0), parent: f.parent, nr: NOBODY, top: 0, depth: 1, letter: trail::letter(&f.name), apps: f.apps };
        let here = if f.parent == NOBODY {
            let known = changed.contains_key(&w.letter) && first.get(&f.name).is_some_and(|x| x.0 == f.id);
            if known {
                w.top = first.remove(&f.name).unwrap().1;
            }
            known
        } else {
            match was.get(f.parent as usize) {
                Some(p) if p.nr != NOBODY => {
                    (w.depth, w.top, w.letter) = (p.depth.saturating_add(1), p.top, p.letter);
                    match fresh.get_mut(&f.parent) {
                        Some(now) if now.get(&f.name) == Some(&f.id) => now.remove(&f.name).is_some(),
                        Some(_) => false,
                        None => true,
                    }
                }
                _ => false,
            }
        };
        if here {
            names.push_str(&f.name);
            w.name.1 = names.len() as u32;
            (w.nr, next) = (next, next + 1);
        }
        let nr = w.nr;
        was.push(w);
        if !here {
            continue;
        }
        let w = &was[i as usize];
        f.parent = was.get(w.parent as usize).map_or(NOBODY, |p| p.nr);
        if changed[&w.letter].contains(&f.id) {
            let path = whole(&was, &names, i);
            let (id, parent, name, given) = (f.id, f.parent, std::mem::take(&mut f.name), f.given);
            look.read(&path, w.depth, if given { Zone::Apps } else { Zone::Mine }, &mut entries, &mut f, &mut dirs);
            (f.id, f.parent, f.name) = (id, parent, name);
            if f.apps == w.apps {
                fresh.insert(i, dirs.drain(..).collect());
            } else {
                // Everything below counts differently now, so it is read anew.
                let (depth, top, own) = (w.depth, w.top, if f.apps { Zone::Apps } else { Zone::Mine });
                jobs.extend(dirs.drain(..).map(|(n, id)| Job { path: join(&path, &n), id, zone: zone(&n, own), depth: depth + 1, top, nr: 0, parent: nr }));
                fresh.insert(i, HashMap::new());
            }
        } else {
            look.count.fetch_add(f.count as usize, Relaxed);
        }
        l.take(&f, look.at, was[i as usize].top, || whole(&was, &names, i));
        out.clear();
        f.write(&mut out);
        new.add(&out);
    }
    for (i, left) in fresh {
        let (w, path) = (&was[i as usize], whole(&was, &names, i));
        let own = if w.apps { Zone::Apps } else { Zone::Mine };
        jobs.extend(left.into_iter().map(|(n, id)| Job { path: join(&path, &n), id, zone: zone(&n, own), depth: w.depth + 1, top: w.top, nr: 0, parent: w.nr }));
    }
    (l, next)
}

/// Reads all roots with several threads. With a place for the `trail`, only what changed since the last look is read.
/// `count` is the running number of files, for the counter on screen.
pub fn build(roots: &[String], home: &str, kept: &[String], trail: Option<&Path>, count: &AtomicUsize, stop: &AtomicBool) -> Index {
    let at = now();
    let look = Look { home, kept, at, count, stop };
    // Before anything is read: what changes meanwhile is in the journal after this.
    let letters: std::collections::BTreeSet<u8> = roots.iter().map(|r| trail::letter(r)).collect();
    let marks: Vec<_> = trail.iter().flat_map(|_| &letters).filter_map(|l| trail::mark(*l)).collect();
    let mut old = trail.filter(|_| !marks.is_empty()).and_then(|t| Old::open(t, home, kept, at));
    let mut changed: HashMap<u8, HashSet<u64>> = HashMap::new();
    for m in old.iter().flat_map(|o| &o.marks) {
        if marks.iter().any(|n| n.letter == m.letter)
            && let Some(c) = trail::changed(*m)
        {
            changed.insert(m.letter, c);
        }
    }
    let mut names: Vec<String> = vec![];
    let mut jobs: Vec<Job> = vec![];
    let mut first = HashMap::new();
    for r in roots {
        // The first level becomes the folders the storage screen shows.
        let mut dirs = vec![];
        list(r, |e| {
            if e.dir && !e.link {
                dirs.push((e.name, e.id))
            }
        });
        for (d, id) in dirs {
            let p = join(r, &d);
            // The home folder is a root of its own.
            if !inside(home, &p) && !SKIP.iter().any(|s| s.eq_ignore_ascii_case(&d)) && !kept.iter().any(|k| inside(&p, k)) {
                first.insert(p.clone(), (id, names.len() as u32));
                names.push(p);
            }
        }
        jobs.push(Job { path: r.clone(), id: 0, zone: Zone::Mine, depth: 0, top: u32::MAX, nr: NOBODY, parent: NOBODY });
    }
    let mut new = trail.filter(|_| !marks.is_empty()).and_then(|t| New::create(t, home, kept, old.as_ref().map_or(at, |o| o.whole), &marks));
    let mut locals = vec![];
    let mut put = 0;
    if let (Some(o), Some(n)) = (&mut old, &mut new) {
        let mut found = vec![];
        let (l, k) = retrace(&look, o, n, &changed, &mut first, &mut found);
        if !o.complete && !stop.load(Relaxed) {
            // The file is broken: as if there were none.
            drop((old, new));
            if let Some(t) = trail {
                let _ = std::fs::remove_file(t);
            }
            count.store(0, Relaxed);
            return build(roots, home, kept, trail, count, stop);
        }
        locals.push(l);
        jobs.extend(found);
        put = k;
    }
    for (p, (id, top)) in first {
        let kept_about = if marks.iter().any(|m| m.letter == trail::letter(&p)) { 0 } else { NOBODY };
        jobs.push(Job { zone: zone(name_of(&p), Zone::Mine), path: p, id, depth: 1, top, nr: kept_about, parent: NOBODY });
    }
    for j in jobs.iter_mut().filter(|j| j.nr != NOBODY) {
        (j.nr, put) = (put, put + 1);
    }
    let shared = Shared { jobs: Mutex::new((jobs, 0)), more: Condvar::new(), next: AtomicU32::new(put), look };
    locals.extend(std::thread::scope(|s| {
        let t: Vec<_> = (0..super::threads()).map(|_| s.spawn(|| work(&shared))).collect();
        t.into_iter().filter_map(|t| t.join().ok()).collect::<Vec<_>>()
    }));
    if let Some(mut n) = new {
        // In the order of their numbers, so every folder comes after the one it is in.
        let mut order: Vec<(u32, u32, u32)> = locals.iter().enumerate().flat_map(|(k, l)| l.ends.iter().enumerate().map(move |(i, e)| (e.0, k as u32, i as u32))).collect();
        order.sort_unstable();
        for (_, k, i) in order {
            let l = &locals[k as usize];
            let from = if i == 0 { 0 } else { l.ends[i as usize - 1].1 };
            n.add(&l.trail[from..l.ends[i as usize].1]);
        }
        n.finish(!stop.load(Relaxed));
    }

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

fn work(shared: &Shared) -> Local {
    super::quiet_thread();
    let look = &shared.look;
    let mut l = Local::new();
    let (mut f, mut entries, mut dirs) = (Folder::default(), Vec::with_capacity(256), vec![]);
    loop {
        let job = {
            let mut g = shared.jobs.lock().unwrap();
            loop {
                if look.stop.load(Relaxed) {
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
        look.read(&job.path, job.depth, job.zone, &mut entries, &mut f, &mut dirs);
        l.take(&f, look.at, job.top, || job.path.clone());
        if job.nr != NOBODY {
            (f.id, f.parent) = (job.id, job.parent);
            f.name.push_str(if job.parent == NOBODY { &job.path } else { name_of(&job.path) });
            f.write(&mut l.trail);
            l.ends.push((job.nr, l.trail.len()));
        }
        let own = if f.apps { Zone::Apps } else { Zone::Mine };
        let n = dirs.len();
        // Numbers in a row, all after the one of this folder.
        let from = if job.nr == NOBODY { 0 } else { shared.next.fetch_add(n as u32, Relaxed) };
        let found = dirs.drain(..).enumerate().map(|(i, (name, id))| Job {
            path: join(&job.path, &name), id, zone: zone(&name, own), depth: job.depth + 1, top: job.top, nr: if job.nr == NOBODY { NOBODY } else { from + i as u32 }, parent: job.nr,
        });
        let mut g = shared.jobs.lock().unwrap();
        g.1 -= 1;
        g.0.extend(found);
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
        build(&[home.to_string()], home, kept, None, &AtomicUsize::new(0), &AtomicBool::new(false))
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

    /// Everything that must be the same however it was found.
    fn sums(x: &Index) -> impl PartialEq + std::fmt::Debug + use<> {
        let mut files: Vec<_> = x.files.iter().map(|f| (x.path(f), f.size, f.modified, f.marks)).collect();
        files.sort();
        (files, x.kinds, x.apps, x.top.clone(), x.empty.clone(), x.seen, x.added.iter().sum::<u64>())
    }

    #[test]
    fn a_second_look_reads_only_what_changed() {
        let k = 100 * 1024;
        let base = tree("again", &[
            ("Pictures/a.png", k), ("Pictures/trip/b.png", k), ("Pictures/trip/deep/c.png", 9), ("Documents/d.pdf", 10), ("Documents/old/e.pdf", k), ("Tools/run.exe", k),
            ("Tools/data/movie.mp4", k), ("AppData/x/y.bin", 5), ("Videos/raw/v.mp4", k), ("top.zip", k),
        ]);
        let trail = std::env::temp_dir().join(format!("cleaner-index-again-{}.bin", std::process::id()));
        let _ = fs::remove_file(&trail);
        let p = |f: &str| f.split('/').fold(std::path::PathBuf::from(&base), |a, b| a.join(b));
        let go = |kept: &[String]| build(&[base.clone()], &base, kept, Some(&trail), &AtomicUsize::new(0), &AtomicBool::new(false));
        assert_eq!(sums(&go(&[])), sums(&index(&base, &[])));
        if !trail.exists() {
            return; // a drive without a journal
        }
        assert_eq!(sums(&go(&[])), sums(&index(&base, &[])), "nothing changed");
        let steps: [(&str, &dyn Fn()); 9] = [
            ("a file grows", &|| fs::write(p("Pictures/trip/deep/c.png"), vec![1; 3 * k]).unwrap()),
            ("new and gone", &|| {
                fs::create_dir_all(p("Music/new/one")).unwrap();
                fs::write(p("Music/new/one/s.mp3"), vec![1; k]).unwrap();
                fs::remove_dir_all(p("Documents/old")).unwrap();
            }),
            ("moved with all that is in it", &|| fs::rename(p("Pictures/trip"), p("Documents/journey")).unwrap()),
            ("another name", &|| fs::rename(p("Documents/journey/deep"), p("Documents/journey/DEEP")).unwrap()),
            ("becomes a program", &|| fs::write(p("Tools/lib.dll"), [1]).unwrap()),
            ("and no longer is one", &|| fs::remove_file(p("Tools/run.exe")).unwrap()),
            ("the same name, but another folder", &|| {
                fs::remove_dir_all(p("Videos")).unwrap();
                fs::create_dir_all(p("Videos/raw/x")).unwrap();
            }),
            ("only the root", &|| fs::remove_file(p("top.zip")).unwrap()),
            ("two take each other's place", &|| {
                fs::rename(p("Music"), p("m")).unwrap();
                fs::rename(p("Documents"), p("Music")).unwrap();
                fs::rename(p("m"), p("Documents")).unwrap();
            }),
        ];
        for (what, step) in steps {
            step();
            assert_eq!(sums(&go(&[])), sums(&index(&base, &[])), "{what}");
        }
        let kept = [join(&base, "Documents")];
        assert_eq!(sums(&go(&kept)), sums(&index(&base, &kept)), "another choice");
        // A broken file is a reason to read everything, and nothing more.
        let good = fs::read(&trail).unwrap();
        for cut in [0, 30, good.len() / 2, good.len() - 1] {
            fs::write(&trail, &good[..cut]).unwrap();
            assert_eq!(sums(&go(&kept)), sums(&index(&base, &kept)), "{cut}");
        }
        // Stopped half way, the last whole look stays.
        let before = fs::read(&trail).unwrap();
        build(&[base.clone()], &base, &kept, Some(&trail), &AtomicUsize::new(0), &AtomicBool::new(true));
        assert_eq!(fs::read(&trail).unwrap(), before);
        fs::remove_file(&trail).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }

    /// Two looks at the real drives, only reading. Run by hand with a place for the kept file in CLEANER_TRAIL.
    #[test]
    #[ignore]
    fn this_pc_twice() {
        let trail = std::path::PathBuf::from(std::env::var("CLEANER_TRAIL").unwrap());
        let home = std::env::var("USERPROFILE").unwrap();
        let roots: Vec<String> = ["C:\\", "D:\\", "F:\\"].map(String::from).into_iter().chain([home.clone()]).collect();
        let cpu = || {
            use windows::Win32::{Foundation::FILETIME, System::Threading::*};
            let mut t = [FILETIME::default(); 4];
            let [a, b, k, u] = &mut t;
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u).unwrap() };
            (k.dwLowDateTime as u64 + u.dwLowDateTime as u64) / 10_000
        };
        for n in 0..2 {
            let (t, c) = (std::time::Instant::now(), cpu());
            let x = build(&roots, &home, &[], Some(&trail), &AtomicUsize::new(0), &AtomicBool::new(false));
            println!("{n}: {:?}, cpu {} ms, {} files seen, {} listed, {} MB kept", t.elapsed(), cpu() - c, x.seen, x.files.len(), fs::metadata(&trail).unwrap().len() >> 20);
        }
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
        let mut by_name = [0, 1, 2, 3];
        x.sort_by_name(&mut by_name);
        assert_eq!(by_name.map(|i| x.name(&x.files[i as usize])), ["alpha.exe", "Screenshot 1.png", "Zoo.zip", "Émile.mp3"]);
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
    fn what_was_found_survives_on_the_disk() {
        let dir = std::env::temp_dir().join(format!("cleaner-index-disk-{}", std::process::id()));
        let file = dir.join("index.bin");
        let mut x = Index::sample(&[("C:\\me\\Downloads\\Émile.zip", 200 << 20, 90), ("C:\\me\\b.jpg", 1 << 20, 3)]);
        x.empty = vec!["C:\\me\\nothing".into()];
        x.top = vec![("C:\\me".into(), 7)];
        x.added[3] = 11;
        x.forget(&[1]);
        assert!(x.save(&file));
        let y = Index::load(&file, true).unwrap();
        assert_eq!((y.at, y.gone, y.kinds, y.totals, &y.added, &y.top, &y.empty), (x.at, 1, x.kinds, x.totals, &x.added, &x.top, &x.empty));
        assert_eq!(y.files.iter().map(|f| (y.path(f), f.size, f.modified, f.marks)).collect::<Vec<_>>(), x.files.iter().map(|f| (x.path(f), f.size, f.modified, f.marks)).collect::<Vec<_>>());
        let sums = Index::load(&file, false).unwrap();
        assert!(!sums.full && sums.files.is_empty() && sums.total(Shelf::Large) == x.total(Shelf::Large));
        assert!(sums.dead(0), "nobody may take a file from a list that is not there");
        // Only what is on the disk may be let go.
        x.lighten();
        assert!(!x.full && x.total(Shelf::Large).0 == 1);
        assert!(!x.save(&file), "sums alone never replace the list");
        let mut z = Index::sample(&[("C:\\a.zip", 1 << 20, 1)]);
        z.lighten();
        assert!(z.full);
        // Whatever happens to the file, it is no more than a reason to look again.
        let good = std::fs::read(&file).unwrap();
        for cut in [0, 7, 8, 100, good.len() / 2, good.len() - 1] {
            std::fs::write(&file, &good[..cut]).unwrap();
            assert!(Index::load(&file, true).is_none(), "{cut}");
        }
        for i in (good.len() - 60..good.len()).chain(0..40) {
            let mut bad = good.clone();
            bad[i] = 0xFF;
            std::fs::write(&file, &bad).unwrap();
            if let Some(b) = Index::load(&file, true) {
                b.files.iter().for_each(|f| drop(b.path(f)));
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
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
        println!("made in {:?}, {} MB for {} files, {} bytes each", t.elapsed(), (x.files.capacity() * size_of::<File>() + x.names.capacity()) >> 20, x.files.len(), size_of::<File>());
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
        let x = build(&[h.clone()], &h, &[], None, &AtomicUsize::new(0), &AtomicBool::new(true));
        assert_eq!(x.seen, 0);
    }
}
