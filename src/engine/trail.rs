//! What every folder held at the last look, on the disk, so that the next look reads only the folders that changed.
//!
//! Windows itself writes down each change on a drive in the journal of NTFS. Anyone may read which folders are named
//! there, without being an administrator. A drive without a journal is read as a whole, and so is everything once a week.

use std::collections::HashSet;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::index::{Kind, SMALLEST, kind_of};
use super::junk::DAY;

const MAGIC: &[u8; 8] = b"CLNDIR01";
/// The folder above a folder of the first level.
pub const NOBODY: u32 = u32::MAX;
/// After this long everything is read again, whatever the journals say.
const WEEK: i64 = 7 * DAY;

/// A place in the journal of one drive.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub letter: u8,
    pub journal: u64,
    pub next: i64,
}

/// One folder and the files in it, but not what is in its folders.
#[derive(Default, Debug, PartialEq)]
pub struct Folder {
    /// The number the drive knows it by.
    pub id: u64,
    /// Position of the folder above it in the file. That one always comes first.
    pub parent: u32,
    /// Its name; the whole path on the first level.
    pub name: String,
    /// It was reached as part of a program, and it is one.
    pub given: bool,
    pub apps: bool,
    pub empty: bool,
    pub count: u32,
    /// Bytes, when it belongs to a program. The lists stay empty then.
    pub bytes: u64,
    /// Files too small for a list: when they came, size and kind.
    pub small: Vec<(u32, u16, Kind)>,
    pub large: Vec<Large>,
    /// The names of the large files, one after the other.
    pub text: String,
}
#[derive(Debug, PartialEq)]
pub struct Large {
    pub size: u64,
    pub created: u32,
    pub modified: u32,
    pub length: u16,
}

impl Folder {
    pub fn clear(&mut self) {
        self.name.clear();
        self.small.clear();
        self.large.clear();
        self.text.clear();
        (self.count, self.bytes, self.empty) = (0, 0, false);
    }
    pub fn add(&mut self, size: u64, created: i64, modified: i64, name: &str) {
        let sec = |t: i64| t.clamp(0, u32::MAX as i64) as u32;
        if size < SMALLEST {
            self.small.push((sec(created), size as u16, kind_of(name)));
        } else {
            self.large.push(Large { size, created: sec(created), modified: sec(modified), length: name.len() as u16 });
            self.text.push_str(name);
        }
    }
    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.id.to_le_bytes());
        out.extend(self.parent.to_le_bytes());
        out.extend((self.name.len() as u32).to_le_bytes());
        out.extend(self.name.as_bytes());
        out.push(self.given as u8 | (self.apps as u8) << 1 | (self.empty as u8) << 2);
        out.extend(self.count.to_le_bytes());
        out.extend(self.bytes.to_le_bytes());
        out.extend((self.small.len() as u32).to_le_bytes());
        out.extend((self.large.len() as u32).to_le_bytes());
        out.extend((self.text.len() as u32).to_le_bytes());
        for (t, s, k) in &self.small {
            out.extend(t.to_le_bytes());
            out.extend(s.to_le_bytes());
            out.push(*k as u8);
        }
        for f in &self.large {
            out.extend(f.size.to_le_bytes());
            out.extend(f.created.to_le_bytes());
            out.extend(f.modified.to_le_bytes());
            out.extend(f.length.to_le_bytes());
        }
        out.extend(self.text.as_bytes());
    }
    /// Reads the next one into the same memory. None where the file is broken.
    fn read(&mut self, r: &mut impl Read) -> Option<()> {
        self.clear();
        self.id = u64::from_le_bytes(some(r)?);
        self.parent = u32::from_le_bytes(some(r)?);
        text(r, &mut self.name)?;
        let [flags] = some(r)?;
        (self.given, self.apps, self.empty) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
        self.count = u32::from_le_bytes(some(r)?);
        self.bytes = u64::from_le_bytes(some(r)?);
        let [small, large, length]: [u32; 3] = [u32::from_le_bytes(some(r)?), u32::from_le_bytes(some(r)?), u32::from_le_bytes(some(r)?)];
        for _ in 0..small {
            let b: [u8; 7] = some(r)?;
            self.small.push((u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]), Kind::from(b[6])?));
        }
        for _ in 0..large {
            let f = Large { size: u64::from_le_bytes(some(r)?), created: u32::from_le_bytes(some(r)?), modified: u32::from_le_bytes(some(r)?), length: u16::from_le_bytes(some(r)?) };
            self.large.push(f);
        }
        exactly(r, length, &mut self.text)?;
        // Every name has to lie where it is said to.
        let mut at = 0;
        for f in &self.large {
            self.text.get(at..at + f.length as usize)?;
            at += f.length as usize;
        }
        (at == self.text.len()).then_some(())
    }
}

fn some<const N: usize>(r: &mut impl Read) -> Option<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b).ok()?;
    Some(b)
}
fn exactly(r: &mut impl Read, n: u32, to: &mut String) -> Option<()> {
    to.clear();
    let mut v = std::mem::take(to).into_bytes();
    // Grows with what is there, not with what the number claims.
    let got = r.take(n as u64).read_to_end(&mut v).ok()?;
    *to = String::from_utf8(v).ok()?;
    (got == n as usize).then_some(())
}
fn text(r: &mut impl Read, to: &mut String) -> Option<()> {
    let n = u32::from_le_bytes(some(r)?);
    exactly(r, n, to)
}

/// What the file was made for. Another choice of folders needs another look.
fn choice(home: &str, kept: &[String]) -> String {
    std::iter::once(home).chain(kept.iter().map(|k| k.as_str())).collect::<Vec<_>>().join("\n")
}

/// The last look, read from its beginning to its end.
pub struct Old {
    r: BufReader<std::fs::File>,
    /// When everything was read.
    pub whole: i64,
    pub marks: Vec<Mark>,
    /// Reached the end, and it was all there.
    pub complete: bool,
}

impl Old {
    pub fn open(path: &Path, home: &str, kept: &[String], now: i64) -> Option<Old> {
        let mut r = BufReader::with_capacity(1 << 16, std::fs::File::open(path).ok()?);
        if some(&mut r)? != *MAGIC {
            return None;
        }
        let whole = i64::from_le_bytes(some(&mut r)?);
        let mut c = String::new();
        text(&mut r, &mut c)?;
        if c != choice(home, kept) || !(0..WEEK).contains(&(now - whole)) {
            return None;
        }
        let [n] = some(&mut r)?;
        let marks = (0..n)
            .map(|_| {
                let [letter] = some(&mut r)?;
                Some(Mark { letter, journal: u64::from_le_bytes(some(&mut r)?), next: i64::from_le_bytes(some(&mut r)?) })
            })
            .collect::<Option<_>>()?;
        Some(Old { r, whole, marks, complete: false })
    }
    /// The next folder. False at the end, or where the file is broken.
    pub fn next(&mut self, f: &mut Folder) -> bool {
        match some(&mut self.r) {
            Some([1u8]) => f.read(&mut self.r).is_some(),
            Some([2]) => {
                self.complete = true;
                false
            }
            _ => false,
        }
    }
}

/// The look that is going on. It is written beside the old one and takes its place at the end.
pub struct New {
    w: BufWriter<std::fs::File>,
    path: PathBuf,
    beside: PathBuf,
    ok: bool,
}

impl New {
    pub fn create(path: &Path, home: &str, kept: &[String], whole: i64, marks: &[Mark]) -> Option<New> {
        let beside = path.with_extension("new");
        std::fs::create_dir_all(path.parent()?).ok()?;
        let mut w = BufWriter::with_capacity(1 << 16, std::fs::File::create(&beside).ok()?);
        let c = choice(home, kept);
        let mut head = MAGIC.to_vec();
        head.extend(whole.to_le_bytes());
        head.extend((c.len() as u32).to_le_bytes());
        head.extend(c.as_bytes());
        head.push(marks.len() as u8);
        for m in marks {
            head.push(m.letter);
            head.extend(m.journal.to_le_bytes());
            head.extend(m.next.to_le_bytes());
        }
        w.write_all(&head).ok()?;
        Some(New { w, path: path.into(), beside, ok: true })
    }
    /// A folder as [`Folder::write`] put it down.
    pub fn add(&mut self, folder: &[u8]) {
        self.ok = self.ok && self.w.write_all(&[1]).and_then(|_| self.w.write_all(folder)).is_ok();
    }
    pub fn finish(mut self, good: bool) -> bool {
        self.ok = self.ok && good && self.w.write_all(&[2]).and_then(|_| self.w.flush()).is_ok();
        drop(self.w);
        if self.ok && std::fs::rename(&self.beside, &self.path).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&self.beside);
        false
    }
}

pub fn letter(path: &str) -> u8 {
    match path.as_bytes() {
        [l, b':', ..] => l.to_ascii_uppercase(),
        _ => 0,
    }
}

/// Where the journal of a drive is now. None without a journal.
pub fn mark(letter: u8) -> Option<Mark> {
    os::Volume::open(letter)?.mark().map(|(journal, _, next)| Mark { letter, journal, next })
}
/// The folders in which anything changed since then. None if the journal does not reach back that far.
pub fn changed(since: Mark) -> Option<HashSet<u64>> {
    let v = os::Volume::open(since.letter)?;
    let (journal, first, _) = v.mark()?;
    if journal != since.journal || since.next < first {
        return None;
    }
    v.changed(journal, since.next)
}

#[cfg(windows)]
mod os {
    use std::collections::HashSet;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::core::PCWSTR;

    const QUERY_JOURNAL: u32 = 0x0009_00F4;
    /// The form of reading it that needs no administrator.
    const READ_JOURNAL: u32 = 0x0009_03AB;
    /// Contents, new, gone, renamed, times and attributes, links.
    const REASONS: u32 = 0x7 | 0x100 | 0x200 | 0x1000 | 0x2000 | 0x8000 | 0x1_0000 | 0x10_0000;

    pub struct Volume(HANDLE);
    impl Drop for Volume {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    impl Volume {
        pub fn open(letter: u8) -> Option<Volume> {
            if !letter.is_ascii_uppercase() {
                return None;
            }
            let p: Vec<u16> = format!(r"\\.\{}:", letter as char).encode_utf16().chain([0]).collect();
            unsafe { CreateFileW(PCWSTR(p.as_ptr()), FILE_TRAVERSE.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok().map(Volume) }
        }
        fn ask(&self, code: u32, what: &[u64], out: &mut [u64]) -> Option<usize> {
            let mut n = 0;
            let from = (!what.is_empty()).then_some(what.as_ptr() as *const _);
            unsafe { DeviceIoControl(self.0, code, from, size_of_val(what) as u32, Some(out.as_mut_ptr() as _), size_of_val(out) as u32, Some(&mut n), None).ok()? };
            Some(n as usize)
        }
        /// Number of the journal, its first entry and the one that comes next.
        pub fn mark(&self) -> Option<(u64, i64, i64)> {
            let mut d = [0u64; 10];
            (self.ask(QUERY_JOURNAL, &[], &mut d)? >= 56).then_some((d[0], d[1].max(d[3]) as i64, d[2] as i64))
        }
        pub fn changed(&self, journal: u64, from: i64) -> Option<HashSet<u64>> {
            let mut out = HashSet::new();
            let mut buf = vec![0u64; 1 << 13];
            let mut at = from;
            loop {
                // First entry, reasons and no waiting, time, bytes to wait for, journal.
                let n = self.ask(READ_JOURNAL, &[at as u64, REASONS as u64, 0, 0, journal], &mut buf)?;
                let b = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
                let word = |i: usize| b.get(i..i + 8).map(|v| u64::from_le_bytes(v.try_into().unwrap()));
                let next = word(0)? as i64;
                let mut i = 8;
                while let Some(head) = word(i) {
                    let (len, version) = (head as u32 as usize, (head >> 32) as u16);
                    if version != 2 || len < 60 {
                        return None;
                    }
                    out.insert(word(i + 16)?);
                    i += len;
                }
                if next <= at || n <= 8 {
                    return Some(out);
                }
                at = next;
            }
        }
    }
}
#[cfg(not(windows))]
mod os {
    pub struct Volume;
    impl Volume {
        pub fn open(_: u8) -> Option<Volume> {
            None
        }
        pub fn mark(&self) -> Option<(u64, i64, i64)> {
            None
        }
        pub fn changed(&self, _: u64, _: i64) -> Option<std::collections::HashSet<u64>> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_survive_on_the_disk_and_broken_files_do_not() {
        let dir = std::env::temp_dir().join(format!("cleaner-trail-{}", std::process::id()));
        let file = dir.join("folders.bin");
        let mut a = Folder { id: 7, parent: NOBODY, name: "C:\\École".into(), given: false, apps: false, empty: false, count: 3, ..Default::default() };
        a.add(10, 1_700_000_000, 5, "a.txt");
        a.add(SMALLEST, 1_700_000_001, 1_700_000_002, "Émile.mp4");
        a.add(5 << 30, -4, 1_700_000_003, "b.zip");
        let b = Folder { id: 8, parent: 0, name: "x".into(), given: true, apps: true, count: 9, bytes: 123, ..Default::default() };
        let marks = [Mark { letter: b'C', journal: 5, next: 99 }];
        let kept = ["C:\\k".to_string()];
        let mut n = New::create(&file, "C:\\me", &kept, 1000, &marks).unwrap();
        for f in [&a, &b] {
            let mut v = vec![];
            f.write(&mut v);
            n.add(&v);
        }
        assert!(n.finish(true));
        let read = || {
            let mut o = Old::open(&file, "C:\\me", &kept, 1000 + DAY)?;
            let (mut v, mut f) = (vec![], Folder::default());
            while o.next(&mut f) {
                v.push(std::mem::take(&mut f));
            }
            o.complete.then_some((o.marks, v))
        };
        assert_eq!(read(), Some((marks.to_vec(), vec![a, b])));
        assert!(Old::open(&file, "C:\\me", &[], 1000).is_none(), "other folders are kept now");
        assert!(Old::open(&file, "C:\\me", &kept, 1000 + WEEK).is_none(), "too old");
        assert!(!New::create(&file, "C:\\me", &[], 1000, &marks).unwrap().finish(false), "half a look");
        assert!(read().is_some(), "leaves the old one alone");
        let good = std::fs::read(&file).unwrap();
        for cut in 0..good.len() {
            std::fs::write(&file, &good[..cut]).unwrap();
            assert!(read().is_none(), "{cut}");
        }
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xFF;
            std::fs::write(&file, &bad).unwrap();
            read();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
