//! A made-up PC for pictures and for trying the interface. Development builds only, with `CLEANER_SAMPLE` set; with it
//! nothing real is read or removed.

use super::index::*;
use super::junk::{DAY, Group, Item};
use super::store::Clean;
use super::twins::Set;
use super::*;

pub fn on() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("CLEANER_SAMPLE").is_some())
}

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

pub fn junk() -> Vec<Item> {
    use Group::*;
    [
        (Temp, "Temporary files", 1240, 3127, false),
        (Temp, "Windows web cache", 86, 412, false),
        (Browser, "Google Chrome", 912, 5210, false),
        (Browser, "Microsoft Edge", 418, 2204, false),
        (Browser, "Firefox", 236, 1190, true),
        (App, "Discord", 384, 1022, false),
        (App, "Spotify", 512, 803, false),
        (App, "Visual Studio Code", 297, 1544, true),
        (App, "Microsoft Teams", 141, 690, false),
        (Thumbs, "Explorer thumbnails", 124, 12, false),
        (Crash, "Crash dumps", 208, 6, false),
        (Crash, "Error reports", 18, 44, false),
        (Shaders, "NVIDIA", 642, 318, false),
        (Shaders, "DirectX", 95, 201, false),
        (Logs, "App logs", 64, 88, false),
        (Windows, "Finished update downloads", 1810, 940, false),
        (Windows, "Windows temporary files", 260, 377, false),
        (Bin, "Recycle Bin", 1360, 41, false),
        (Traces, "Recent files", 1, 148, false),
        (Dev, "Gradle", 2480, 8120, false),
        (Dev, "npm", 730, 9034, false),
        (Empty, "Empty folders", 0, 23, false),
    ]
    .into_iter()
    .map(|(g, n, mb, files, busy)| Item { size: mb * MB, files, busy, ..Item::new(g, n, vec![]) })
    .collect()
}

pub fn index() -> Index {
    let u = "C:\\Users\\sam\\";
    let list: Vec<(String, u64, i64)> = [
        ("Videos\\Captures\\Hollow Knight 2026-03-14.mp4", 4812, 41),
        ("Videos\\Lisbon\\GX010231.mp4", 3920, 160),
        ("Videos\\Lisbon\\GX010232.mp4", 2811, 160),
        ("Downloads\\ubuntu-26.04-desktop-amd64.iso", 5930, 96),
        ("Downloads\\Blender 5.0 demo files.zip", 1420, 210),
        ("Downloads\\obs-studio-setup.exe", 148, 88),
        ("Downloads\\node-v24-x64.msi", 31, 120),
        ("Downloads\\DaVinci_Resolve_Installer.exe", 2790, 64),
        ("Downloads\\lecture-notes.zip", 212, 75),
        ("Downloads\\Lisbon flight.pdf", 2, 12),
        ("Documents\\Backups\\phone-2025.zip", 8600, 320),
        ("Documents\\Thesis\\thesis-final.pdf", 38, 9),
        ("Documents\\Thesis\\thesis-final (1).pdf", 38, 8),
        ("Documents\\Taxes\\2025.pdf", 6, 200),
        ("Pictures\\Lisbon\\IMG_2204.dng", 48, 158),
        ("Pictures\\Lisbon\\IMG_2205.dng", 47, 158),
        ("Pictures\\Lisbon\\IMG_2210.jpg", 9, 158),
        ("Pictures\\IMG_2210.jpg", 9, 158),
        ("Downloads\\IMG_2210.jpg", 9, 150),
        ("Pictures\\Screenshots\\Screenshot 2026-11-02 101512.png", 3, 51),
        ("Pictures\\Screenshots\\Screenshot 2026-11-18 224001.png", 2, 35),
        ("Pictures\\Screenshots\\Screenshot 2026-12-01 093044.png", 4, 22),
        ("Music\\Field recordings\\harbour.wav", 610, 400),
        ("Music\\Field recordings\\tram 28.wav", 384, 400),
        ("Videos\\Captures\\boss fight.mkv", 1904, 20),
        ("Desktop\\boss fight.mkv", 1904, 19),
    ]
    .iter()
    .map(|(p, mb, d)| (format!("{u}{p}"), mb * MB, *d))
    .chain((0..240).map(|i| (format!("{u}Pictures\\2025\\IMG_{:04}.jpg", 3000 + i * 7), 6 * MB + i * 13_577, 200 + i as i64 % 90)))
    .collect();
    let refs: Vec<(&str, u64, i64)> = list.iter().map(|(p, s, d)| (p.as_str(), *s, *d)).collect();
    let mut x = Index::sample(&refs);
    x.kinds = [38 * GB, 61 * GB, 9 * GB, 6 * GB, 19 * GB, 4 * GB, 11 * GB];
    x.apps = 146 * GB;
    x.seen = 412_806;
    for (i, v) in x.added.iter_mut().enumerate() {
        let day = i / 8;
        let wave = ((i as f32 * 1.7).sin() * 0.5 + 0.5) * ((day as f32 * 0.9).cos() * 0.4 + 0.6);
        *v = if i % 8 < 2 { 0 } else { (wave * 260.0) as u64 * MB };
    }
    x.top = [("Users\\sam\\Videos", 61), ("Program Files", 74), ("SteamLibrary", 58), ("Users\\sam\\Pictures", 38), ("Users\\sam\\Documents", 21), ("Users\\sam\\Downloads", 14)]
        .iter()
        .map(|(p, g)| (format!("C:\\{p}"), g * GB))
        .collect();
    x.top.sort_by_key(|t| std::cmp::Reverse(t.1));
    x.empty = (0..23).map(|i| format!("{u}Documents\\old {i}")).collect();
    x
}

pub fn twins(x: &Index) -> Vec<Set> {
    let find = |n: &str| x.files.iter().enumerate().filter(|(_, f)| x.name(f).starts_with(n)).map(|(i, _)| i as u32).collect::<Vec<_>>();
    ["boss fight", "thesis-final", "IMG_2210"].iter().map(|n| find(n)).filter(|v| v.len() > 1).map(|files| Set { size: x.files[files[0] as usize].size, files }).collect()
}

pub fn programs() -> Vec<Program> {
    [
        ("Blender", "Blender Foundation", "5.0.1", 1310, 60),
        ("DaVinci Resolve", "Blackmagic Design", "20.1", 5900, 210),
        ("Discord", "Discord Inc.", "1.0.9200", 410, 420),
        ("Figma", "Figma, Inc.", "125.8", 380, 90),
        ("Git", "The Git Development Community", "2.52.0", 340, 30),
        ("Google Chrome", "Google LLC", "143.0", 690, 610),
        ("Hollow Knight: Silksong", "Team Cherry", "1.0", 8120, 100),
        ("Mozilla Firefox", "Mozilla", "146.0", 250, 500),
        ("OBS Studio", "OBS Project", "32.0", 420, 88),
        ("Spotify", "Spotify AB", "1.2.77", 320, 260),
        ("Steam", "Valve Corporation", "2.10", 1120, 700),
        ("Visual Studio Code", "Microsoft Corporation", "1.107", 460, 15),
    ]
    .iter()
    .map(|(n, p, v, mb, d)| Program { name: n.to_string(), publisher: p.to_string(), version: v.to_string(), size: mb * MB, installed: Some(files::now() - d * DAY), ..Default::default() })
    .collect()
}

pub fn startup() -> Vec<Startup> {
    [("Discord", true, true), ("Epic Games Launcher", true, true), ("Microsoft Teams", true, true), ("OneDrive", true, true), ("Realtek Audio Console", true, false), ("Spotify", false, true), ("Steam", true, true), ("Windows Security", true, false)]
        .iter()
        .map(|(n, on, user)| Startup { title: n.to_string(), name: n.to_string(), file: format!("C:\\Program Files\\{n}\\{n}.exe"), on: *on, user: *user, list: "Run" })
        .collect()
}

pub fn load(t: u64) -> Load {
    let run = |n: &str, mb: u64, count| Running { name: n.into(), memory: mb * MB, count, ..Default::default() };
    Load {
        cpu: 0.21 + 0.13 * (t as f32 * 0.7).sin(), memory: 9 * GB + (t % 7) * 90 * MB, total: 16 * GB, uptime: 3 * 86_400 + 7 * 3600,
        running: vec![run("Google Chrome", 2310, 24), run("Visual Studio Code", 1480, 11), run("Discord", 610, 6), run("Spotify", 388, 5), run("Steam", 342, 7), run("Notepad", 44, 1)],
    }
}

pub fn drives() -> Vec<Drive> {
    vec![
        Drive { root: "C:\\".into(), name: "Windows".into(), free: 87 * GB, total: 476 * GB, system: true },
        Drive { root: "D:\\".into(), name: "Archive".into(), free: 402 * GB, total: 931 * GB, system: false },
    ]
}

pub fn history() -> Vec<Clean> {
    let now = files::now();
    [(180, 5100, false), (150, 2400, true), (120, 3800, true), (92, 1900, true), (60, 4200, false), (28, 2300, true), (21, 1700, true), (14, 2900, true), (7, 1300, true), (5, 640, false), (3, 1900, false), (1, 720, true)]
        .iter()
        .map(|(d, mb, auto)| Clean { at: now - d * DAY, bytes: mb * MB, files: (*mb as usize) * 3, auto: *auto })
        .collect()
}

/// Previews of files that do not exist.
pub fn look(t: &peek::Target) -> peek::Seen {
    use peek::*;
    let rows = |base: &str, v: &[(&str, u64, bool)]| v.iter().map(|(n, kb, dir)| Line { name: n.to_string(), path: format!("{base}\\{n}"), size: kb << 10, dir: *dir }).collect::<Vec<_>>();
    let list = |v: Vec<Line>, count| Seen { size: v.iter().map(|l| l.size).sum(), count, modified: files::now() - 9 * DAY, there: true, view: View::List(v) };
    match t {
        Target::Folder(p) => list(rows(p, &[("Captures", 0, true), ("Lisbon", 0, true), ("boss fight.mkv", 1_949_696, false), ("notes.txt", 14, false), ("cover.png", 840, false)]), 5),
        Target::Junk(i) => list(rows("C:\\Users\\sam\\AppData\\Local\\Temp", &[("setup_4f21.tmp", 412_300, false), ("update.log", 88_120, false), ("chunk_0012.bin", 20_480, false), ("thumbs.jpg", 912, false), ("session.json", 48, false)]), i.files),
        Target::File(p) => {
            let view = match kind_of(p) {
                Kind::Image | Kind::Video => {
                    let (w, h) = (960u32, 640u32);
                    let px = (0..w * h).map(|i| {
                        let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                        let hill = 0.62 + 0.10 * (x * 7.0).sin() + 0.05 * (x * 17.0).cos();
                        let sun = (x - 0.7).hypot((y - 0.3) * 0.67) < 0.07;
                        let (r, g, b) = if sun {
                            (255.0, 236.0, 200.0)
                        } else if y > hill {
                            (30.0, 96.0 - 60.0 * (y - hill), 84.0)
                        } else {
                            (150.0 + 90.0 * y, 190.0 - 20.0 * y, 200.0 - 50.0 * y)
                        };
                        0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
                    });
                    View::Picture { w, h, px: px.collect() }
                }
                Kind::Document | Kind::Other => View::Text((1..60).map(|i| format!("{i}. The harbour was quiet, and the first tram had not left yet.")).collect::<Vec<_>>().join("\n")),
                _ => View::Nothing,
            };
            Seen { size: 9 << 20, count: 1, modified: files::now() - 20 * DAY, there: true, view }
        }
    }
}
