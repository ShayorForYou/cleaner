//! Files with exactly the same content. Size first, then the beginning, then everything; and before a copy is
//! removed it is compared byte by byte with the one that stays.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::files;
use super::index::Index;
use super::junk::Progress;

/// The first is the one that stays.
#[derive(Clone, Debug)]
pub struct Set {
    pub files: Vec<u32>,
    pub size: u64,
}
impl Set {
    pub fn spare(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

const SMALLEST: u64 = 256 * 1024;

/// Two independent halves; a chance match is out of the question at this size, and removal compares anyway.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Print(u64, u64);

struct Hasher(u64, u64);
impl Hasher {
    fn new() -> Self {
        Hasher(0x9E37_79B9_7F4A_7C15, 0xC2B2_AE3D_27D4_EB4F)
    }
    fn mix(a: u64, b: u64) -> u64 {
        let m = a as u128 * b as u128;
        m as u64 ^ (m >> 64) as u64
    }
    fn eat(&mut self, data: &[u8]) {
        for c in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..c.len()].copy_from_slice(c);
            let (x, y) = (u64::from_le_bytes(b[..8].try_into().unwrap()), u64::from_le_bytes(b[8..].try_into().unwrap()));
            self.0 = Self::mix(self.0 ^ x ^ 0xA076_1D64_78BD_642F, y ^ 0xE703_7ED1_A0B4_28DB) ^ c.len() as u64;
            self.1 = Self::mix(self.1.rotate_left(29) ^ y ^ 0x8EBC_6AF0_9C88_C6E3, x ^ 0x5899_65CC_7537_4CC3).wrapping_add(self.0);
        }
    }
}

fn print(path: &str, whole: bool, size: u64, p: &Progress, buf: &mut [u8]) -> Option<Print> {
    let mut f = files::open(path).ok()?;
    let mut h = Hasher::new();
    if !whole {
        // The beginning and the end together tell most files apart.
        let mut part = [0u8; 16 * 1024];
        f.read_exact(&mut part).ok()?;
        h.eat(&part);
        f.seek(SeekFrom::Start(size - part.len() as u64)).ok()?;
        f.read_exact(&mut part).ok()?;
        h.eat(&part);
        return Some(Print(h.0, h.1));
    }
    let mut total = 0;
    loop {
        if p.stop.load(Relaxed) {
            return None;
        }
        // Fill the buffer, so that the pieces do not depend on how the disk hands them out.
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..]).ok()? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        h.eat(&buf[..n]);
        total += n as u64;
        p.done.fetch_add(n as u64, Relaxed);
    }
    (total == size).then_some(Print(h.0, h.1))
}

fn split(sets: Vec<Vec<u32>>, x: &Index, whole: bool, p: &Progress) -> Vec<Vec<u32>> {
    let jobs: Vec<(usize, u32)> = sets.iter().enumerate().flat_map(|(i, s)| s.iter().map(move |f| (i, *f))).collect();
    let next = AtomicUsize::new(0);
    if whole {
        p.total.store(jobs.iter().map(|j| x.files[j.1 as usize].size).sum(), Relaxed);
    }
    // Two readers keep a disk busy; more only make it jump around.
    let prints: Vec<(usize, u32, Print)> = std::thread::scope(|s| {
        let t: Vec<_> = (0..if whole { 2 } else { 4 })
            .map(|_| {
                s.spawn(|| {
                    super::quiet_thread();
                    let mut buf = vec![0u8; if whole { 1 << 20 } else { 0 }];
                    let mut out = vec![];
                    while let Some((i, id)) = jobs.get(next.fetch_add(1, Relaxed)) {
                        if p.stop.load(Relaxed) {
                            break;
                        }
                        let f = &x.files[*id as usize];
                        if let Some(h) = print(&x.path(f), whole, f.size, p, &mut buf) {
                            out.push((*i, *id, h));
                        }
                    }
                    out
                })
            })
            .collect();
        t.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    let mut by: HashMap<(usize, Print), Vec<u32>> = HashMap::new();
    for (i, f, p) in prints {
        by.entry((i, p)).or_default().push(f);
    }
    by.into_values().filter(|v| v.len() > 1).collect()
}

pub fn find(x: &Index, p: &Progress) -> Vec<Set> {
    let mut by: HashMap<u64, Vec<u32>> = HashMap::new();
    for (i, f) in x.files.iter().enumerate().filter(|(_, f)| f.size >= SMALLEST) {
        by.entry(f.size).or_default().push(i as u32);
    }
    let sets = by.into_values().filter(|v| v.len() > 1).collect();
    let sets = split(split(sets, x, false, p), x, true, p);
    let mut out: Vec<Set> = sets
        .into_iter()
        .map(|mut v| {
            // The original is most likely the oldest one that is not lying in Downloads.
            v.sort_by_key(|i| {
                let f = &x.files[*i as usize];
                (x.folder(f).to_lowercase().contains("download"), x.name(f).contains("copy") || x.name(f).contains('('), f.modified(), x.name(f).len())
            });
            Set { size: x.files[v[0] as usize].size, files: v }
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.spare()));
    out
}

/// Takes one file of every set off the list when all of it was chosen, so something always stays.
pub fn leave_one(sets: &[Set], ids: &mut Vec<u32>) {
    let all: HashSet<u32> = ids.iter().copied().collect();
    let stay: HashSet<u32> = sets.iter().filter(|s| s.files.iter().all(|f| all.contains(f))).map(|s| s.files[0]).collect();
    ids.retain(|i| !stay.contains(i));
}

/// Byte by byte.
pub fn same(a: &str, b: &str) -> bool {
    let (Ok(mut a), Ok(mut b)) = (files::open(a), files::open(b)) else { return false };
    let (mut p, mut q) = (vec![0u8; 1 << 18], vec![0u8; 1 << 18]);
    let fill = |f: &mut std::fs::File, buf: &mut [u8]| {
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(_) => return None,
            }
        }
        Some(n)
    };
    loop {
        let (Some(n), Some(m)) = (fill(&mut a, &mut p), fill(&mut b, &mut q)) else { return false };
        if n != m || p[..n] != q[..m] {
            return false;
        }
        if n == 0 {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn one_file_always_stays() {
        let sets = [Set { files: vec![1, 2, 3], size: 9 }, Set { files: vec![4, 5], size: 9 }];
        let mut ids = vec![3, 1, 2, 5, 8];
        leave_one(&sets, &mut ids);
        assert_eq!(ids, [3, 2, 5, 8]);
    }

    #[test]
    fn finds_copies_and_nothing_else() {
        let base = std::env::temp_dir().join(format!("cleaner-twins-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("Downloads")).unwrap();
        fs::create_dir_all(base.join("Pictures")).unwrap();
        let a: Vec<u8> = (0..900_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut middle = a.clone();
        middle[450_000] ^= 1; // same size, same beginning, same end
        let s = |p: &str| base.join(p).to_str().unwrap().to_string();
        for (p, d) in [("Pictures/a.jpg", &a), ("Downloads/a.jpg", &a), ("Pictures/a copy.jpg", &a), ("Pictures/b.jpg", &middle)] {
            fs::write(s(p), d).unwrap();
        }
        let home = base.to_str().unwrap().to_string();
        let x = super::super::index::build(&[home.clone()], &home, &[], None, &AtomicUsize::new(0), &std::sync::atomic::AtomicBool::new(false));
        let p = Progress::default();
        let sets = find(&x, &p);
        assert_eq!((p.done.load(Relaxed), p.total.load(Relaxed)), (3_600_000, 3_600_000));
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].files.len(), 3);
        assert_eq!(sets[0].spare(), 1_800_000);
        let kept = x.path(&x.files[sets[0].files[0] as usize]);
        assert!(kept.ends_with("a.jpg") && kept.contains("Pictures"), "{kept}");
        assert!(same(&s("Pictures/a.jpg"), &s("Downloads/a.jpg")));
        assert!(!same(&s("Pictures/a.jpg"), &s("Pictures/b.jpg")));
        assert!(!same(&s("Pictures/a.jpg"), &s("missing")));
    }
}
