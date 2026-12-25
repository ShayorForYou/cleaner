//! What counts as junk, how much of it there is, and removing it.
//!
//! Rules that keep this safe:
//! * only the places listed here are ever touched, and only what is inside them;
//! * links are not followed;
//! * temporary files must be a day old, because an installer may still need the fresh ones;
//! * a cache whose program is running is left alone;
//! * whatever cannot be deleted is in use, and stays.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::files::*;

pub const DAY: i64 = 86_400;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Group {
    Temp,
    Browser,
    App,
    Thumbs,
    Crash,
    Shaders,
    Logs,
    Windows,
    Bin,
    Traces,
    Dev,
    Empty,
}
use Group::*;

pub const GROUPS: [Group; 12] = [Temp, Browser, App, Thumbs, Crash, Shaders, Logs, Windows, Bin, Traces, Dev, Empty];

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Temp => "Temporary files",
            Browser => "Browser caches",
            App => "App caches",
            Thumbs => "Thumbnails",
            Crash => "Crash reports",
            Shaders => "Graphics caches",
            Logs => "Old logs",
            Windows => "Windows leftovers",
            Bin => "Recycle Bin",
            Traces => "Recent items",
            Dev => "Developer caches",
            Empty => "Empty folders",
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            Temp => "Left behind by programs",
            Browser => "You stay signed in",
            App => "Rebuilt as you use them",
            Thumbs => "Explorer makes new ones",
            Crash => "Details of past crashes",
            Shaders => "Games start slower once",
            Logs => "Older than a week",
            Windows => "Asks for permission",
            Bin => "Gone for good when emptied",
            Traces => "Shortcuts to what you opened",
            Dev => "Downloaded again when needed",
            Empty => "Nothing inside at all",
        }
    }
    /// Safe to remove without asking: nothing of the person's own, and nothing they would notice missing.
    pub fn safe(self) -> bool {
        matches!(self, Temp | Browser | App | Thumbs | Crash)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Only {
    All,
    /// Files whose names start with this, directly in the folder.
    Starts(&'static str),
    /// Files whose names end with this, directly in the folder.
    Ends(&'static str),
    /// One file, or one empty folder.
    Itself,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub path: String,
    /// Seconds a file must have been left alone.
    pub older: i64,
    pub only: Only,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub group: Group,
    pub name: String,
    pub places: Vec<Place>,
    pub size: u64,
    pub files: usize,
    /// The program is running, so its cache is left alone.
    pub busy: bool,
}

impl Item {
    pub fn new(group: Group, name: &str, places: Vec<Place>) -> Item {
        Item { group, name: name.into(), places, size: 0, files: 0, busy: false }
    }
}

/// The folders everything starts from. Tests put their own here.
#[derive(Clone, Debug, Default)]
pub struct Roots {
    pub home: String,
    pub local: String,
    pub roaming: String,
    pub temp: String,
    pub windows: String,
    pub program_data: String,
}

impl Roots {
    pub fn of_this_pc() -> Roots {
        let v = |k: &str| std::env::var(k).unwrap_or_default().trim_end_matches('\\').to_string();
        Roots { home: v("USERPROFILE"), local: v("LOCALAPPDATA"), roaming: v("APPDATA"), temp: v("TEMP"), windows: v("SystemRoot"), program_data: v("ProgramData") }
    }
}

fn path(root: &str, rest: &str) -> String {
    if root.is_empty() {
        return String::new();
    }
    rest.split('\\').filter(|p| !p.is_empty()).fold(root.to_string(), |a, b| join(&a, b))
}
fn all(p: String) -> Place {
    Place { path: p, older: 0, only: Only::All }
}
fn aged(p: String, days: i64) -> Place {
    Place { path: p, older: days * DAY, only: Only::All }
}
fn folders(dir: &str) -> Vec<String> {
    let mut v = vec![];
    if !dir.is_empty() {
        list(dir, |e| {
            if e.dir && !e.link {
                v.push(e.name)
            }
        });
    }
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// The cache folders every Chromium keeps in a profile.
const CHROMIUM: [&str; 6] = ["Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache"];
const CHROMIUM_SHARED: [&str; 3] = ["ShaderCache", "GrShaderCache", "GraphiteDawnCache"];

/// Chromium keeps an index open as long as it runs.
fn chromium_busy(profile: &str) -> bool {
    ["Cache\\Cache_Data\\index", "Cache\\index", "Code Cache\\js\\index", "GPUCache\\index"].iter().any(|f| in_use(&path(profile, f)))
}

fn browsers(r: &Roots) -> Vec<Item> {
    let mut out = vec![];
    for (name, dir) in [
        ("Google Chrome", "Google\\Chrome\\User Data"),
        ("Microsoft Edge", "Microsoft\\Edge\\User Data"),
        ("Brave", "BraveSoftware\\Brave-Browser\\User Data"),
        ("Vivaldi", "Vivaldi\\User Data"),
        ("Chromium", "Chromium\\User Data"),
        ("Opera", "Opera Software\\Opera Stable"),
        ("Opera GX", "Opera Software\\Opera GX Stable"),
    ] {
        let data = path(&r.local, dir);
        let mut item = Item::new(Browser, name, CHROMIUM_SHARED.iter().map(|c| all(path(&data, c))).collect());
        let mut profiles: Vec<String> =
            folders(&data).into_iter().filter(|n| n == "Default" || n.starts_with("Profile ") || n == "Guest Profile").map(|n| join(&data, &n)).collect();
        if name.starts_with("Opera") {
            profiles.push(data.clone());
        }
        for p in profiles {
            item.busy |= chromium_busy(&p);
            item.places.extend(CHROMIUM.iter().map(|c| all(path(&p, c))));
        }
        out.push(item);
    }
    let fox = path(&r.local, "Mozilla\\Firefox\\Profiles");
    let mut item = Item::new(Browser, "Firefox", vec![]);
    for p in folders(&fox) {
        // The lock sits next to the bookmarks, in the roaming half of the profile.
        item.busy |= in_use(&path(&r.roaming, &format!("Mozilla\\Firefox\\Profiles\\{p}\\parent.lock")));
        item.places.extend(["cache2", "startupCache", "shader-cache"].iter().map(|c| all(path(&fox, &format!("{p}\\{c}")))));
    }
    out.push(item);
    out
}

fn nice(name: &str) -> String {
    if name.eq_ignore_ascii_case("code") {
        return "Visual Studio Code".into();
    }
    let mut c = name.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn apps(r: &Roots) -> Vec<Item> {
    let mut out = vec![];
    // Any app built with Electron is recognised by the folders Chromium makes, so new ones need no entry here.
    for root in [&r.roaming, &r.local] {
        for n in folders(root) {
            let dir = join(root, &n);
            let has = |c: &str| stat(&path(&dir, c)).is_some();
            if has("Code Cache") && has("GPUCache") {
                let mut item = Item::new(App, &nice(&n), CHROMIUM.iter().map(|c| all(path(&dir, c))).collect());
                item.places.extend(["CachedData", "CachedExtensionVSIXs", "component_crx_cache"].iter().map(|c| all(path(&dir, c))));
                item.busy = chromium_busy(&dir);
                out.push(item);
            }
        }
    }
    let l = |p: &str| path(&r.local, p);
    let mut fixed = |name: &str, p: Vec<String>| out.push(Item::new(App, name, p.into_iter().map(all).collect()));
    fixed("Steam", vec![l("Steam\\htmlcache")]);
    fixed("Spotify", vec![l("Spotify\\Browser\\Cache"), l("Spotify\\Browser\\Code Cache"), l("Spotify\\Browser\\GPUCache")]);
    let epic = l("EpicGamesLauncher\\Saved");
    fixed("Epic Games", folders(&epic).into_iter().filter(|n| n.starts_with("webcache")).map(|n| join(&epic, &n)).collect());
    let teams = l("Packages\\MSTeams_8wekyb3d8bbwe\\LocalCache\\Microsoft\\MSTeams\\EBWebView");
    let mut t = Item::new(App, "Microsoft Teams", vec![]);
    for p in folders(&teams).into_iter().filter(|n| n.starts_with("WV2Profile") || n == "Default").map(|n| join(&teams, &n)) {
        t.busy |= chromium_busy(&p);
        t.places.extend(CHROMIUM.iter().map(|c| all(path(&p, c))));
    }
    out.push(t);
    out
}

/// Everything that may be cleaned on this PC, without sizes yet.
pub fn catalog(r: &Roots) -> Vec<Item> {
    let l = |p: &str| path(&r.local, p);
    let h = |p: &str| path(&r.home, p);
    let mut out = vec![];

    let mut temps = vec![r.temp.clone(), l("Temp")];
    temps.retain(|t| {
        // Someone may point TEMP at a folder with other things in it. Only one that says so in its name is emptied.
        let n = name_of(t).to_lowercase();
        n.contains("temp") || n.contains("tmp")
    });
    temps.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out.push(Item::new(Temp, "Temporary files", temps.into_iter().map(|t| aged(t, 1)).collect()));
    out.push(Item::new(Temp, "Windows web cache", vec![aged(l("Microsoft\\Windows\\INetCache\\IE"), 1)]));
    out.extend(browsers(r));
    out.extend(apps(r));
    out.push(Item::new(Thumbs, "Explorer thumbnails", vec![Place { path: l("Microsoft\\Windows\\Explorer"), older: 0, only: Only::Starts("thumbcache_") }]));
    out.push(Item::new(Crash, "Crash dumps", vec![all(l("CrashDumps"))]));
    out.push(Item::new(Crash, "Error reports", vec![all(l("Microsoft\\Windows\\WER\\ReportArchive")), all(l("Microsoft\\Windows\\WER\\ReportQueue"))]));
    out.push(Item::new(Shaders, "DirectX", vec![all(l("D3DSCache"))]));
    out.push(Item::new(Shaders, "NVIDIA", vec![all(l("NVIDIA\\DXCache")), all(l("NVIDIA\\GLCache")), all(h("AppData\\LocalLow\\NVIDIA\\PerDriverVersion\\DXCache"))]));
    out.push(Item::new(Shaders, "AMD", ["DxCache", "DxcCache", "GLCache", "VkCache"].iter().map(|c| all(l(&format!("AMD\\{c}")))).collect()));
    out.push(Item::new(Shaders, "Intel", vec![all(h("AppData\\LocalLow\\Intel\\ShaderCache"))]));
    let mut logs = Item::new(Logs, "App logs", vec![]);
    for n in folders(&r.roaming) {
        let p = path(&r.roaming, &format!("{n}\\logs"));
        if stat(&p).is_some() {
            logs.places.push(aged(p, 7));
        }
    }
    out.push(logs);
    out.extend(system(r));
    out.push(Item::new(Traces, "Recent files", vec![Place { path: path(&r.roaming, "Microsoft\\Windows\\Recent"), older: 0, only: Only::Ends(".lnk") }]));
    for (name, p) in [
        ("npm", l("npm-cache")),
        ("Yarn", l("Yarn\\Cache")),
        ("pip", l("pip\\Cache")),
        ("NuGet downloads", l("NuGet\\v3-cache")),
        ("Gradle", h(".gradle\\caches")),
        ("Cargo downloads", h(".cargo\\registry\\cache")),
        ("Go builds", l("go-build")),
    ] {
        out.push(Item::new(Dev, name, vec![all(p)]));
    }
    out.retain(|i| i.places.iter().any(|p| !p.path.is_empty()));
    out
}

/// The part that belongs to Windows itself and needs administrator rights.
pub fn system(r: &Roots) -> Vec<Item> {
    let w = |p: &str| path(&r.windows, p);
    let d = |p: &str| path(&r.program_data, p);
    vec![
        Item::new(Windows, "Windows temporary files", vec![aged(w("Temp"), 1)]),
        // A week, so an update that is being installed right now is left alone.
        Item::new(Windows, "Finished update downloads", vec![aged(w("SoftwareDistribution\\Download"), 7)]),
        Item::new(Windows, "System crash dumps", vec![
            all(w("Minidump")), all(w("LiveKernelReports")), Place { path: w("MEMORY.DMP"), older: 0, only: Only::Itself },
        ]),
        Item::new(Windows, "System error reports", vec![all(d("Microsoft\\Windows\\WER\\ReportArchive")), all(d("Microsoft\\Windows\\WER\\ReportQueue"))]),
        Item::new(Windows, "Servicing logs", vec![aged(w("Logs\\CBS"), 14)]),
    ]
}

/// Refuses anything that is not clearly a folder deep inside the PC, or that holds something personal.
fn allowed(p: &str, r: &Roots) -> bool {
    let parts: Vec<&str> = p.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.len() < 3 || parts.iter().any(|s| *s == ".." || *s == ".") {
        return false;
    }
    let protected = [&r.home, &r.local, &r.roaming, &r.windows, &r.program_data];
    if protected.iter().any(|x| !x.is_empty() && inside(x, p)) {
        return false; // the place itself, or something above it
    }
    let personal = ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "OneDrive"];
    !personal.iter().map(|n| path(&r.home, n)).any(|x| inside(&x, p) || inside(p, &x))
}

fn wanted(only: Only, name: &str) -> bool {
    let name = name.to_lowercase();
    match only {
        Only::All => true,
        Only::Starts(s) => name.starts_with(s),
        Only::Ends(s) => name.ends_with(s),
        Only::Itself => false,
    }
}

/// Progress of a clean, read by the interface while it runs.
#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub files: AtomicUsize,
    pub failed: AtomicUsize,
    pub stop: AtomicBool,
    /// Steps done, for work that is not counted in freed bytes, and how much there is in all.
    pub done: AtomicU64,
    pub total: AtomicU64,
}

struct Pass<'a> {
    kept: &'a [String],
    now: i64,
    /// None only adds up.
    delete: Option<&'a Progress>,
    /// Collects paths and sizes for a preview.
    names: Option<Vec<(String, u64, bool)>>,
    /// How many of them are kept, the largest first.
    most: usize,
    size: u64,
    files: usize,
}

impl Pass<'_> {
    fn keeps(&self, p: &str) -> bool {
        self.kept.iter().any(|k| inside(p, k))
    }
    fn stopped(&self) -> bool {
        self.delete.is_some_and(|d| d.stop.load(Relaxed))
    }
    fn file(&mut self, path: &str, size: u64) {
        if let Some(d) = self.delete {
            if !delete_file(path) {
                d.failed.fetch_add(1, Relaxed);
                return;
            }
            d.bytes.fetch_add(size, Relaxed);
            d.files.fetch_add(1, Relaxed);
        }
        self.size += size;
        self.files += 1;
        self.note(path, size, false);
    }
    fn note(&mut self, path: &str, size: u64, dir: bool) {
        let most = self.most;
        if let Some(v) = &mut self.names {
            v.push((path.into(), size, dir));
            if v.len() > most * 4 {
                v.sort_unstable_by_key(|n| std::cmp::Reverse(n.1));
                v.truncate(most);
            }
        }
    }
    fn folder(&mut self, dir: &str, p: &Place, depth: usize) {
        if depth > 60 || self.stopped() || self.keeps(dir) {
            return;
        }
        let mut entries = vec![];
        list(dir, |e| entries.push(e));
        for e in entries {
            if self.stopped() {
                return;
            }
            if e.link || !wanted(p.only, &e.name) {
                continue;
            }
            let fresh = p.older > 0 && self.now - e.modified.max(e.created) < p.older;
            // Adding up needs no path, and there can be a hundred thousand files.
            if self.delete.is_none() && self.names.is_none() && self.kept.is_empty() && !e.dir {
                if !fresh {
                    self.size += if e.cloud { 0 } else { e.size };
                    self.files += 1;
                }
                continue;
            }
            let path = join(dir, &e.name);
            if self.keeps(&path) {
                continue;
            }
            if e.dir {
                if p.only == Only::All {
                    self.folder(&path, p, depth + 1);
                    if self.delete.is_some() && !fresh {
                        delete_folder(&path); // only succeeds when nothing is left inside
                    }
                }
            } else if !fresh {
                self.file(&path, if e.cloud { 0 } else { e.size });
            }
        }
    }
    fn place(&mut self, p: &Place, r: &Roots) {
        if !allowed(&p.path, r) || self.keeps(&p.path) {
            return;
        }
        // Someone may have moved a cache elsewhere with a link. What is behind it was not checked, so it stays.
        if std::fs::symlink_metadata(&p.path).is_ok_and(|m| m.is_symlink()) {
            return;
        }
        if p.only != Only::Itself {
            self.folder(&p.path, p, 0);
        } else if let Some((size, _)) = stat(&p.path) {
            self.file(&p.path, size);
        }
    }
}

/// Adds sizes to the catalog, several places at a time, and drops what is not there.
pub fn measure(mut items: Vec<Item>, r: &Roots, kept: &[String]) -> Vec<Item> {
    let next = AtomicUsize::new(0);
    let work = || {
        super::quiet_thread();
        let mut out = vec![];
        loop {
            let i = next.fetch_add(1, Relaxed);
            let Some(item) = items.get(i) else { return out };
            let mut pass = Pass { kept, now: now(), delete: None, names: None, most: 0, size: 0, files: 0 };
            item.places.iter().for_each(|p| pass.place(p, r));
            out.push((i, pass.size, pass.files));
        }
    };
    let sized: Vec<(usize, u64, usize)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..super::threads()).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    for (i, size, files) in sized {
        (items[i].size, items[i].files) = (size, files);
    }
    items.retain(|i| i.files > 0);
    items
}

/// The catalog with sizes from an earlier look, without reading the places again. Which programs run is as of now.
pub fn remembered(items: Vec<Item>, s: &super::store::Sizes) -> Vec<Item> {
    let known: std::collections::HashMap<(usize, &str), (u64, usize)> = s.list.iter().map(|(g, n, b, f)| ((*g, n.as_str()), (*b, *f))).collect();
    let sized = |mut i: Item| {
        (i.size, i.files) = *known.get(&(i.group as usize, i.name.as_str()))?;
        (i.files > 0).then_some(i)
    };
    items.into_iter().filter_map(sized).collect()
}

/// What [`clean`] would remove for this item, by the same rules: the largest files with their sizes and whether they are
/// folders, then the size and number of all.
pub fn contents(item: &Item, r: &Roots, kept: &[String], most: usize) -> (Vec<(String, u64, bool)>, u64, usize) {
    let mut pass = Pass { kept, now: now(), delete: None, names: Some(vec![]), most, size: 0, files: 0 };
    for p in &item.places {
        if item.group != Empty {
            pass.place(p, r);
        } else if !pass.keeps(&p.path) {
            pass.files += 1;
            pass.note(&p.path, 0, true);
        }
    }
    let mut v = pass.names.unwrap_or_default();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(most);
    (v, pass.size, pass.files)
}

/// Removes what the items stand for. Everything is looked at again, so files that changed since are judged afresh.
pub fn clean(items: &[Item], r: &Roots, kept: &[String], progress: &Progress) {
    for item in items.iter().filter(|i| !i.busy) {
        let mut pass = Pass { kept, now: now(), delete: Some(progress), names: None, most: 0, size: 0, files: 0 };
        for p in &item.places {
            if item.group == Empty {
                if !pass.keeps(&p.path) && delete_folder(&p.path) {
                    progress.files.fetch_add(1, Relaxed);
                }
            } else {
                pass.place(p, r);
            }
        }
    }
}

pub fn empty_folders(paths: &[String]) -> Option<Item> {
    let mut i = Item::new(Empty, "Empty folders", paths.iter().map(|p| Place { path: p.clone(), older: 0, only: Only::Itself }).collect());
    i.files = paths.len();
    (!paths.is_empty()).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A make-believe PC in a fresh folder. `files::delete_*` refuse everything outside such folders during tests.
    fn sandbox(name: &str) -> Roots {
        use std::sync::atomic::AtomicU32;
        static N: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!("cleaner-test-{name}-{}-{}-{}", std::process::id(), now(), N.fetch_add(1, Relaxed)));
        let s = |p: &str| {
            let d = p.split('/').fold(base.clone(), |a, b| a.join(b));
            fs::create_dir_all(&d).unwrap();
            d.to_str().unwrap().to_string()
        };
        Roots { home: s("Users/me"), local: s("Users/me/AppData/Local"), roaming: s("Users/me/AppData/Roaming"), temp: s("Users/me/AppData/Local/Temp"), windows: s("Windows"), program_data: s("ProgramData") }
    }
    fn put(root: &str, rest: &str, len: usize, days_old: u64) -> String {
        let p = path(root, rest);
        fs::create_dir_all(parent_of(&p)).unwrap();
        fs::write(&p, vec![7u8; len]).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days_old * 86_400 + 60);
        #[allow(unused_mut)]
        let mut times = fs::FileTimes::new().set_modified(t);
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            times = times.set_created(t);
        }
        fs::File::options().write(true).open(&p).unwrap().set_times(times).unwrap();
        p
    }
    fn exists(p: &str) -> bool {
        fs::symlink_metadata(p).is_ok()
    }
    fn run(r: &Roots, kept: &[String]) -> (Vec<Item>, Progress) {
        let items = measure(catalog(r), r, kept);
        let p = Progress::default();
        clean(&items, r, kept, &p);
        (items, p)
    }

    #[test]
    fn old_temporary_files_go_and_fresh_ones_stay() {
        let r = sandbox("temp");
        let old = put(&r.temp, "setup\\old.tmp", 1000, 3);
        let fresh = put(&r.temp, "fresh.tmp", 500, 0);
        let (items, p) = run(&r, &[]);
        let t = items.iter().find(|i| i.group == Temp).unwrap();
        assert_eq!((t.size, t.files), (1000, 1));
        assert!(!exists(&old) && exists(&fresh));
        assert_eq!(p.bytes.load(Relaxed), 1000);
    }

    #[test]
    fn browser_caches_go_and_everything_personal_stays() {
        let r = sandbox("browser");
        let user = "Google\\Chrome\\User Data\\Default";
        let cache = put(&r.local, &format!("{user}\\Cache\\Cache_Data\\f_0001"), 4096, 0);
        let mine = ["Bookmarks", "Cookies", "Login Data", "History", "Local Storage\\leveldb\\1.ldb"].map(|f| put(&r.local, &format!("{user}\\{f}"), 10, 400));
        let fox = put(&r.local, "Mozilla\\Firefox\\Profiles\\a.default\\cache2\\entries\\X", 99, 0);
        let (items, _) = run(&r, &[]);
        assert_eq!(items.iter().filter(|i| i.group == Browser).map(|i| i.size).sum::<u64>(), 4096 + 99);
        assert!(!exists(&cache) && !exists(&fox));
        assert!(mine.iter().all(|f| exists(f)));
    }

    #[test]
    fn electron_apps_are_recognised_by_their_folders() {
        let r = sandbox("electron");
        put(&r.roaming, "discord\\Code Cache\\js\\a", 10, 0);
        put(&r.roaming, "discord\\GPUCache\\b", 20, 0);
        let keep = put(&r.roaming, "discord\\settings.json", 5, 0);
        let other = put(&r.roaming, "Other\\Cache\\c", 40, 0); // not Electron, so no claim is made about it
        let (items, _) = run(&r, &[]);
        let a: Vec<_> = items.iter().filter(|i| i.group == App).collect();
        assert_eq!((a.len(), a[0].name.as_str(), a[0].size), (1, "Discord", 30));
        assert!(exists(&keep) && exists(&other));
    }

    #[test]
    fn kept_folders_are_neither_counted_nor_cleaned() {
        let r = sandbox("kept");
        let a = put(&r.temp, "keep\\a.tmp", 10, 9);
        let b = put(&r.temp, "go\\b.tmp", 20, 9);
        let (items, _) = run(&r, &[path(&r.temp, "KEEP")]);
        assert_eq!(items.iter().find(|i| i.group == Temp).unwrap().size, 20);
        assert!(exists(&a) && !exists(&b));
    }

    /// Only asks the guard; nothing is deleted here.
    #[test]
    fn the_guard_refuses_roots_and_personal_folders() {
        let r = Roots {
            home: "C:\\Users\\me".into(), local: "C:\\Users\\me\\AppData\\Local".into(), roaming: "C:\\Users\\me\\AppData\\Roaming".into(),
            temp: "C:\\Users\\me\\AppData\\Local\\Temp".into(), windows: "C:\\Windows".into(), program_data: "C:\\ProgramData".into(),
        };
        for bad in [
            "", "C:", "C:\\", "/", "\\", "C:\\Users", "C:\\Users\\me", "c:\\users\\ME\\", "C:\\Users\\me\\AppData", "C:\\Users\\me\\AppData\\Local", "C:\\Windows",
            "C:\\Users\\me\\Documents", "C:\\Users\\me\\Documents\\temp", "C:\\Users\\me\\Pictures\\x\\y", "C:\\Users\\me\\AppData\\Local\\Temp\\..\\..",
        ] {
            assert!(!allowed(bad, &r), "{bad}");
        }
        for good in [&r.temp, "C:\\Windows\\Temp", "C:\\Users\\me\\AppData\\Local\\CrashDumps"] {
            assert!(allowed(good, &r), "{good}");
        }
        // Everything the catalog lists passes, so no rule is silently dead.
        for i in catalog(&r) {
            for p in &i.places {
                assert!(allowed(&p.path, &r), "{}", p.path);
            }
        }
    }

    #[test]
    fn a_temp_variable_that_points_elsewhere_is_not_listed() {
        let mut r = sandbox("elsewhere");
        r.temp = path(&r.home, "Documents");
        assert!(catalog(&r).iter().flat_map(|i| &i.places).all(|p| p.path != r.temp));
    }

    #[test]
    fn links_are_not_followed() {
        let r = sandbox("links");
        let target = put(&r.home, "Elsewhere\\thesis.docx", 10, 900);
        let link = path(&r.temp, "link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(parent_of(&target), &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(parent_of(&target), &link).is_err() {
            return; // needs a privilege this account may not have
        }
        run(&r, &[]);
        assert!(exists(&target) && exists(&link));
    }

    #[test]
    fn a_cache_that_is_itself_a_link_is_left_alone() {
        let r = sandbox("moved");
        let target = put(&r.home, "Elsewhere\\x.bin", 10, 900);
        let link = path(&r.local, "npm-cache");
        #[cfg(unix)]
        std::os::unix::fs::symlink(parent_of(&target), &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(parent_of(&target), &link).is_err() {
            return;
        }
        run(&r, &[]);
        assert!(exists(&target));
    }

    #[test]
    fn a_running_program_keeps_its_cache() {
        let r = sandbox("busy");
        let c = put(&r.local, "Vivaldi\\User Data\\Default\\GPUCache\\x", 10, 0);
        let mut items = measure(catalog(&r), &r, &[]);
        items.iter_mut().for_each(|i| i.busy = true);
        clean(&items, &r, &[], &Progress::default());
        assert!(exists(&c));
    }

    #[cfg(windows)]
    #[test]
    fn an_open_cache_index_means_the_program_runs() {
        use std::os::windows::fs::OpenOptionsExt;
        let r = sandbox("open");
        let i = put(&r.local, "Vivaldi\\User Data\\Default\\GPUCache\\index", 10, 0);
        let busy = || catalog(&r).iter().any(|i| i.name == "Vivaldi" && i.busy);
        assert!(!busy());
        let held = fs::File::options().read(true).write(true).share_mode(3).open(i).unwrap();
        assert!(busy());
        drop(held);
        assert!(!busy());
    }

    #[test]
    fn only_shortcuts_leave_the_recent_folder() {
        let r = sandbox("recent");
        let lnk = put(&r.roaming, "Microsoft\\Windows\\Recent\\a.docx.LNK", 10, 0);
        let pins = put(&r.roaming, "Microsoft\\Windows\\Recent\\AutomaticDestinations\\pins.ms", 10, 0);
        run(&r, &[]);
        assert!(!exists(&lnk) && exists(&pins));
    }

    #[test]
    fn empty_folders_are_removed_only_while_empty() {
        let r = sandbox("empty");
        let e = path(&r.home, "Documents\\nothing");
        fs::create_dir_all(&e).unwrap();
        let f = put(&r.home, "Documents\\something\\a.txt", 1, 0);
        let i = empty_folders(&[e.clone(), parent_of(&f).to_string()]).unwrap();
        clean(&[i], &r, &[], &Progress::default());
        assert!(!exists(&e) && exists(&f));
    }

    #[test]
    fn the_preview_lists_exactly_what_a_clean_removes() {
        let r = sandbox("contents");
        let old = put(&r.temp, "a\\old.bin", 50, 3);
        let small = put(&r.temp, "small.bin", 5, 3);
        let kept = put(&r.temp, "keep\\mine.bin", 70, 3);
        let fresh = put(&r.temp, "fresh.bin", 90, 0);
        let keep = vec![parent_of(&kept).to_string()];
        let item = Item::new(Temp, "t", vec![aged(r.temp.clone(), 1)]);
        let (v, size, n) = contents(&item, &r, &keep, 10);
        assert_eq!((v.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), size, n), (vec![old.clone(), small.clone()], 55, 2));
        assert_eq!(contents(&item, &r, &keep, 1).0.len(), 1);
        assert!([&old, &small, &kept, &fresh].iter().all(|p| fs::metadata(p).is_ok()), "looking removes nothing");
        clean(&[item], &r, &keep, &Progress::default());
        assert_eq!([&old, &small, &kept, &fresh].map(|p| fs::metadata(p).is_ok()), [false, false, true, true]);
    }
}
