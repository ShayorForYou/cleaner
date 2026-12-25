//! Settings and the history of cleans, as plain text in %APPDATA%\Cleaner.

use std::fs;
use std::path::PathBuf;

use super::files::now;
use super::junk::DAY;

pub fn folder() -> PathBuf {
    #[cfg(feature = "dev")]
    if let Ok(d) = std::env::var("CLEANER_DATA") {
        return d.into();
    }
    PathBuf::from(std::env::var("APPDATA").unwrap_or_else(|_| ".".into())).join("Cleaner")
}
/// The list of files, and the sizes of what can be cleaned. Both can be made again at any time.
const INDEX: &str = "index.bin";
const SIZES: &str = "sizes.txt";
const FOLDERS: &str = "folders.bin";
pub fn index_file() -> PathBuf {
    folder().join(INDEX)
}
/// What every folder held, so the next look can leave out what did not change.
pub fn folders_file() -> PathBuf {
    folder().join(FOLDERS)
}
/// What was found belongs to a choice of folders that is no longer the same.
pub fn forget_found() {
    let _ = fs::remove_file(index_file());
    let _ = fs::remove_file(folders_file());
    forget_sizes();
}
pub fn forget_sizes() {
    let _ = fs::remove_file(folder().join(SIZES));
}

fn write(name: &str, text: &str) {
    let dir = folder();
    let _ = fs::create_dir_all(&dir);
    let new = dir.join(format!("{name}.new"));
    // Written beside the old file and then moved over it, so a power cut never leaves half a file.
    if fs::write(&new, text).is_ok() {
        let _ = fs::rename(&new, dir.join(name));
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Every {
    Off,
    Day,
    #[default]
    Week,
    Month,
}
impl Every {
    pub const ALL: [Every; 4] = [Every::Off, Every::Day, Every::Week, Every::Month];
    pub const NAMES: [&'static str; 4] = ["Off", "Daily", "Weekly", "Monthly"];
    pub fn seconds(self) -> i64 {
        [i64::MAX, DAY, 7 * DAY, 30 * DAY][self as usize]
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    /// 0 light, 1 dark, 2 like Windows.
    pub theme: usize,
    pub every: Every,
    /// Also clean when the system drive is nearly full.
    pub when_low: bool,
    /// Empty the parts of the Recycle Bin that are older than 30 days.
    pub old_bin: bool,
    pub tell: bool,
    pub startup: bool,
    pub tray: bool,
    pub kept: Vec<String>,
    pub last_auto: i64,
    /// Suggestions that were put off, and until when.
    pub later: Vec<(String, i64)>,
    /// Kept as `frame`; `place` was that of the large window up to 1.1.
    pub place: Option<[i32; 5]>,
    pub welcomed: bool,
    /// Look for new versions once a day and install them.
    pub update: bool,
    pub last_look: i64,
    /// The version that ran last.
    pub version: String,
}

impl Default for Settings {
    fn default() -> Self {
        // Automatic cleaning is offered on the first start; nothing is removed before someone says yes.
        Settings {
            theme: 0, every: Every::Off, when_low: false, old_bin: false, tell: true, startup: false, tray: false, kept: vec![], last_auto: 0, later: vec![],
            place: None, welcomed: false, update: true, last_look: 0, version: String::new(),
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let on = v == "1";
            match k {
                "theme" => s.theme = v.parse().unwrap_or(0).min(2),
                "every" => s.every = Every::ALL[v.parse().unwrap_or(0usize).min(3)],
                "when_low" => s.when_low = on,
                "old_bin" => s.old_bin = on,
                "tell" => s.tell = on,
                "startup" => s.startup = on,
                "tray" => s.tray = on,
                "welcomed" => s.welcomed = on,
                "update" => s.update = on,
                "last_look" => s.last_look = v.parse().unwrap_or(0),
                "version" => s.version = v.into(),
                "last_auto" => s.last_auto = v.parse().unwrap_or(0),
                "keep" if !v.is_empty() => s.kept.push(v.into()),
                "later" => {
                    if let Some((t, n)) = v.split_once(' ')
                        && let Ok(t) = t.parse()
                    {
                        s.later.push((n.into(), t));
                    }
                }
                "frame" => {
                    let n: Vec<i32> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
                    s.place = n.try_into().ok();
                }
                _ => {}
            }
        }
        s
    }
    pub fn text(&self) -> String {
        let b = |v: bool| v as u8;
        let mut t = format!(
            "theme={}\nevery={}\nwhen_low={}\nold_bin={}\ntell={}\nstartup={}\ntray={}\nwelcomed={}\nlast_auto={}\nupdate={}\nlast_look={}\nversion={}\n",
            self.theme, self.every as usize, b(self.when_low), b(self.old_bin), b(self.tell), b(self.startup), b(self.tray), b(self.welcomed), self.last_auto,
            b(self.update), self.last_look, self.version
        );
        self.kept.iter().for_each(|k| t += &format!("keep={k}\n"));
        self.later.iter().filter(|l| l.1 > now()).for_each(|(n, u)| t += &format!("later={u} {n}\n"));
        if let Some(p) = self.place {
            t += &format!("frame={}\n", p.map(|v| v.to_string()).join(" "));
        }
        t
    }
    pub fn load() -> Settings {
        fs::read_to_string(folder().join("settings.txt")).map(|t| Settings::parse(&t)).unwrap_or_default()
    }
    pub fn save(&self) {
        write("settings.txt", &self.text());
    }
    /// Whether it is time to look for a new version.
    pub fn look_due(&self, now: i64) -> bool {
        self.update && self.welcomed && !(0..DAY).contains(&(now - self.last_look))
    }
    /// Whether it is time for an automatic clean. `free` is the free part of the system drive, 0 to 1.
    pub fn due(&self, now: i64, free: f32) -> bool {
        let since = now - self.last_auto;
        // A clock that was set back must not switch automatic cleaning off for years.
        if since < 0 {
            return self.every != Every::Off;
        }
        since >= self.every.seconds() || self.when_low && free < 0.08 && since >= DAY
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clean {
    pub at: i64,
    pub bytes: u64,
    pub files: usize,
    pub auto: bool,
}

pub fn parse_history(text: &str) -> Vec<Clean> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split(' ');
            Some(Clean { at: p.next()?.parse().ok()?, bytes: p.next()?.parse().ok()?, files: p.next()?.parse().ok()?, auto: p.next()? == "1" })
        })
        .collect()
}
pub fn load_history() -> Vec<Clean> {
    fs::read_to_string(folder().join("history.txt")).map(|t| parse_history(&t)).unwrap_or_default()
}
pub fn save_history(h: &[Clean]) {
    let from = h.len().saturating_sub(2000);
    write("history.txt", &h[from..].iter().map(|c| format!("{} {} {} {}\n", c.at, c.bytes, c.files, c.auto as u8)).collect::<String>());
}

/// How large everything was that could be cleaned, and when that was looked at.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sizes {
    pub at: i64,
    /// Group, name, bytes and files.
    pub list: Vec<(usize, String, u64, usize)>,
}
impl Sizes {
    pub fn parse(text: &str) -> Option<Sizes> {
        let mut l = text.lines();
        let at = l.next()?.parse().ok()?;
        let list = l.filter_map(|l| {
            let mut p = l.splitn(4, ' ');
            let (g, b, f) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            Some((g, p.next()?.to_string(), b, f))
        });
        Some(Sizes { at, list: list.collect() })
    }
    pub fn text(&self) -> String {
        std::iter::once(format!("{}\n", self.at)).chain(self.list.iter().map(|(g, n, b, f)| format!("{g} {b} {f} {n}\n"))).collect()
    }
    pub fn load() -> Option<Sizes> {
        Sizes::parse(&fs::read_to_string(folder().join(SIZES)).ok()?)
    }
    pub fn save(&self) {
        write(SIZES, &self.text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let s = Settings {
            theme: 2, every: Every::Month, when_low: true, old_bin: true, tell: false, startup: true, tray: true, kept: vec!["D:\\Work = mine\\x".into(), "C:\\a b".into()],
            last_auto: 77, later: vec![("old downloads".into(), now() + 500)], place: Some([-8, 0, 900, 700, 1]), welcomed: true, update: false, last_look: 88, version: "1.2.3".into(),
        };
        assert_eq!(Settings::parse(&s.text()), s);
    }
    #[test]
    fn sizes_survive_a_round_trip() {
        let s = Sizes { at: 99, list: vec![(1, "Google Chrome  beta".into(), 1 << 40, 7), (0, "a".into(), 0, 0)] };
        assert_eq!(Sizes::parse(&s.text()), Some(s));
        assert_eq!((Sizes::parse(""), Sizes::parse("x\n1 2 3 a")), (None, None));
        assert_eq!(Sizes::parse("5\nbad\n1 2 3 a\n").unwrap().list.len(), 1);
    }
    #[test]
    fn nonsense_does_no_harm() {
        assert_eq!(Settings::parse("theme=99\nevery=x\nframe=1 2\nfoo\n=\nkeep=\n"), Settings { theme: 2, ..Default::default() });
        assert_eq!(parse_history("1 2 3 1\nbad\n4 5\n").len(), 1);
    }
    #[test]
    fn new_versions_are_looked_for_once_a_day() {
        let mut s = Settings { welcomed: true, last_look: 10 * DAY, ..Default::default() };
        assert!(s.look_due(11 * DAY) && s.look_due(9 * DAY) && !s.look_due(10 * DAY + 5));
        s.update = false;
        assert!(!s.look_due(90 * DAY));
    }
    #[test]
    fn automatic_cleaning_comes_due() {
        let mut s = Settings { every: Every::Week, last_auto: 100 * DAY, ..Default::default() };
        assert!(!s.due(106 * DAY, 0.5) && s.due(107 * DAY, 0.5) && s.due(DAY, 0.5));
        s.every = Every::Off;
        assert!(!s.due(900 * DAY, 0.01));
        s.when_low = true;
        assert!(s.due(101 * DAY, 0.05) && !s.due(101 * DAY, 0.2) && !s.due(100 * DAY + 50, 0.05));
    }
}
