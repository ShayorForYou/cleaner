//! What is worth doing right now. Plain rules over what is already known, most useful first, and nothing that nags:
//! a suggestion that was put off stays away for a month.

use super::index::{Index, Shelf};
use super::store::{Every, Settings};
use super::twins::Set;
use super::{Drive, Startup};
use crate::ui::kit::{count, size};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Clean,
    Open(Shelf),
    Twins,
    Startup,
    EmptyBin,
    AutoClean,
    Storage,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Suggestion {
    /// Name under which it can be put off.
    pub key: &'static str,
    pub title: String,
    pub note: String,
    pub button: &'static str,
    pub act: Do,
    weight: f32,
}

pub struct Facts<'a> {
    pub junk: u64,
    pub index: Option<&'a Index>,
    pub twins: Option<&'a [Set]>,
    pub bin: (u64, usize),
    pub startup: Option<&'a [Startup]>,
    pub drive: Option<&'a Drive>,
    pub settings: &'a Settings,
    pub now: i64,
}

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

pub fn suggest(f: &Facts) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = vec![];
    let mut add = |key, weight: f32, title: String, note: String, button, act| out.push(Suggestion { key, title, note, button, act, weight });
    let gb = |b: u64| b as f32 / GB as f32;
    if let Some(d) = f.drive
        && (d.free as f64) < d.total as f64 * 0.1
    {
        add("full", 1000.0, format!("Drive {} is nearly full", d.root.trim_end_matches('\\')), format!("Only {} left. See what takes the room.", size(d.free)), "Show me", Do::Storage);
    }
    if f.junk > 500 * MB {
        add("junk", 20.0 + gb(f.junk), format!("{} can go right now", size(f.junk)), "Caches and temporary files. Nothing of yours.".into(), "Review", Do::Clean);
    }
    if let Some(s) = f.twins {
        let spare: u64 = s.iter().map(|s| s.spare()).sum();
        if spare > 100 * MB {
            add("twins", 12.0 + gb(spare) * 2.0, format!("{} in copies", size(spare)), format!("{} of files that are exactly the same.", count(s.len(), "set")), "Compare", Do::Twins);
        }
    }
    if let Some(x) = f.index {
        for (key, shelf, least, text) in [
            ("downloads", Shelf::Downloads, 300 * MB, "you have not touched for 60 days"),
            ("installers", Shelf::Installers, 200 * MB, "that most likely did their job"),
        ] {
            let (n, sum) = x.total(shelf);
            if sum > least {
                add(key, 8.0 + gb(sum), format!("{} of {}", size(sum), shelf.title().to_lowercase()), format!("{} {text}.", count(n, "file")), "Look", Do::Open(shelf));
            }
        }
    }
    if f.bin.0 > GB {
        add("bin", 6.0 + gb(f.bin.0), format!("The Recycle Bin holds {}", size(f.bin.0)), "That space is only free once it is emptied.".into(), "Empty it", Do::EmptyBin);
    }
    if let Some(s) = f.startup {
        let on = s.iter().filter(|s| s.on).count();
        if on >= 6 {
            add("startup", 5.0 + on as f32 * 0.3, format!("{on} apps start with Windows"), "Fewer make signing in quicker.".into(), "Choose", Do::Startup);
        }
    }
    if f.settings.every == Every::Off {
        add("auto", 4.0, "Never think about it again".into(), "Let Cleanify clear the safe things once a week.".into(), "Turn on", Do::AutoClean);
    }
    out.retain(|s| !f.settings.later.iter().any(|(k, until)| k == s.key && *until > f.now));
    out.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(free: u64) -> Drive {
        Drive { root: "C:\\".into(), name: String::new(), free, total: 100 * GB, system: true }
    }
    #[test]
    fn a_tidy_pc_is_left_in_peace() {
        let s = Settings { every: Every::Week, ..Default::default() };
        let x = Index::sample(&[("C:\\Users\\me\\Pictures\\a.jpg", 5 << 20, 900)]);
        let f = Facts { junk: 90 * MB, index: Some(&x), twins: Some(&[]), bin: (0, 0), startup: Some(&[]), drive: Some(&drive(50 * GB)), settings: &s, now: 0 };
        assert_eq!(suggest(&f), vec![]);
    }
    #[test]
    fn the_most_urgent_comes_first_and_putting_off_works() {
        let mut s = Settings::default();
        let keys = |s: &Settings| {
            let f = Facts { junk: 3 * GB, index: None, twins: None, bin: (2 * GB, 4), startup: None, drive: Some(&drive(GB)), settings: s, now: 100 };
            suggest(&f).iter().map(|s| s.key).collect::<Vec<_>>()
        };
        assert_eq!(keys(&s), ["full", "junk", "bin", "auto"]);
        s.later = vec![("junk".into(), 200), ("bin".into(), 50)];
        assert_eq!(keys(&s), ["full", "bin", "auto"]);
    }
}
