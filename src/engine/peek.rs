//! A look at something before it goes: a picture, the beginning of a text, or what is inside. Nothing is changed, no
//! program is started for it, and nothing is downloaded from the cloud.

use std::io::Read;

use super::files::{self, join};
use super::index::{Kind, kind_of};
use super::junk::{self, Item, Roots};

#[derive(Clone)]
pub enum Target {
    File(String),
    Folder(String),
    /// An entry of the clean-up list.
    Junk(Item),
}

#[derive(Clone)]
pub struct Line {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub dir: bool,
}

pub enum View {
    /// Premultiplied pixels.
    Picture { w: u32, h: u32, px: Vec<u32> },
    Text(String),
    List(Vec<Line>),
    /// Only its name is on this computer.
    Cloud,
    /// There is no picture of it, or it is gone.
    Nothing,
}

pub struct Seen {
    /// Size of a file, or of everything listed.
    pub size: u64,
    /// How many files or entries there are, also when the list shows only the first of them.
    pub count: usize,
    pub modified: i64,
    pub there: bool,
    pub view: View,
}

/// Longer lists end here. The largest come first, so what is left out is small.
const MOST: usize = 500;
/// How much of a text is read.
const HEAD: u64 = 48 * 1024;

pub fn look(t: &Target, kept: &[String]) -> Seen {
    match t {
        Target::File(p) => file(p),
        Target::Folder(p) => folder(p),
        Target::Junk(i) => {
            let (v, size, count) = junk::contents(i, &Roots::of_this_pc(), kept, MOST);
            let list = v.into_iter().map(|(path, size, dir)| Line { name: files::name_of(&path).into(), path, size, dir }).collect();
            Seen { size, count, modified: 0, there: true, view: View::List(list) }
        }
    }
}

fn file(path: &str) -> Seen {
    let Some((size, modified)) = files::stat(path) else {
        return Seen { size: 0, count: 0, modified: 0, there: false, view: View::Nothing };
    };
    if files::in_cloud(path) {
        return Seen { size, count: 1, modified, there: true, view: View::Cloud };
    }
    let ext = path.rsplit_once('.').map_or(String::new(), |e| e.1.to_ascii_lowercase());
    // What may look like text inside but is meant to be seen.
    let drawn = matches!(kind_of(path), Kind::Image | Kind::Video | Kind::Audio) || matches!(ext.as_str(), "pdf" | "rtf");
    let text = || head(path).map(View::Text);
    let picture = || super::win::picture(path).map(|(w, h, px)| View::Picture { w, h, px });
    let view = if drawn { picture().or_else(text) } else { text().or_else(picture) };
    Seen { size, count: 1, modified, there: true, view: view.unwrap_or(View::Nothing) }
}

fn folder(path: &str) -> Seen {
    let (mut list, mut size) = (vec![], 0);
    let there = files::list(path, |e| {
        let s = if e.dir { 0 } else { e.size };
        size += s;
        list.push(Line { path: join(path, &e.name), name: e.name, size: s, dir: e.dir });
    });
    let count = list.len();
    list.sort_by_cached_key(|l| (!l.dir, std::cmp::Reverse(l.size), l.name.to_lowercase()));
    list.truncate(MOST);
    Seen { size, count, modified: files::stat(path).map_or(0, |s| s.1), there, view: View::List(list) }
}

fn head(path: &str) -> Option<String> {
    let mut b = vec![];
    files::open(path).ok()?.take(HEAD).read_to_end(&mut b).ok()?;
    readable(&b)
}

/// The text in these bytes, if they are text. The last character may be cut in half.
fn readable(b: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].as_chunks::<2>().0.iter().map(|c| of(*c)).collect::<Vec<_>>());
    let s = if b.starts_with(&[0xFF, 0xFE]) {
        wide(u16::from_le_bytes)
    } else if b.starts_with(&[0xFE, 0xFF]) {
        wide(u16::from_be_bytes)
    } else {
        if b.is_empty() || b.iter().any(|c| *c < 9 || (14..32).contains(c) && *c != 27) {
            return None;
        }
        match std::str::from_utf8(b) {
            Ok(s) => s.to_string(),
            Err(e) if e.error_len().is_none() => std::str::from_utf8(&b[..e.valid_up_to()]).ok()?.to_string(),
            // Old files in a Western code page, unless much of it is not letters.
            Err(_) if b.iter().filter(|c| **c >= 128).count() * 4 < b.len() => b.iter().map(|c| *c as char).collect(),
            Err(_) => return None,
        }
    };
    let clean = |l: &str| l.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).take(400).collect::<String>();
    Some(s.trim_start_matches('\u{feff}').lines().take(300).map(clean).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_other_things() {
        assert_eq!(readable(b"\xEF\xBB\xBFa\tb\r\nc").as_deref(), Some("a b\nc"));
        assert_eq!(readable(b"caf\xC3").as_deref(), Some("caf"), "cut in the middle of a letter");
        assert_eq!(readable(b"\xFF\xFEh\0i\0").as_deref(), Some("hi"));
        assert_eq!(readable(b"caf\xE9 au lait").as_deref(), Some("caf\u{e9} au lait"));
        assert_eq!((readable(b"MZ\x90\0\x03"), readable(b"")), (None, None));
    }

    #[test]
    fn files_and_folders() {
        let base = std::env::temp_dir().join(format!("cleaner-peek-{}", std::process::id()));
        std::fs::create_dir_all(base.join("inner")).unwrap();
        std::fs::write(base.join("small.txt"), "hello").unwrap();
        std::fs::write(base.join("large.bin"), vec![0u8; 999]).unwrap();
        // Two by one pixels: red and blue.
        let mut bmp = b"BM".to_vec();
        for n in [62u32, 0, 54, 40, 2, 1, 1 | 24 << 16, 0, 8, 0, 0, 0, 0] {
            bmp.extend(n.to_le_bytes());
        }
        bmp.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        std::fs::write(base.join("dots.bmp"), bmp).unwrap();
        let at = |n: &str| base.join(n).to_str().unwrap().to_string();
        let s = folder(base.to_str().unwrap());
        let View::List(l) = &s.view else { panic!() };
        assert_eq!(l.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["inner", "large.bin", "dots.bmp", "small.txt"]);
        assert_eq!((s.count, s.size), (4, 999 + 62 + 5));
        assert!(matches!(file(&at("small.txt")).view, View::Text(t) if t == "hello"));
        assert!(!file(&at("missing")).there && !folder(&at("missing")).there);
        let View::Picture { w, h, px } = file(&at("dots.bmp")).view else { panic!("no picture") };
        assert_eq!(px.len(), (w * h) as usize);
        assert_eq!((px[0], px[px.len() - 1]), (0xFFFF0000, 0xFF0000FF));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
