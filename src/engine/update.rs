//! New versions of Cleaner itself, from its releases on GitHub. This is the only part that goes online: it asks which
//! release is the latest, and fetches that one when it is newer. Nothing about the PC is sent.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{PCWSTR, PWSTR, w};

use crate::gfx::{pcw, wide};

pub const NOW: &str = env!("CARGO_PKG_VERSION");
const HOME: &str = "https://github.com/ShayorForYou/cleaner";
const SETUP: &str = "Cleaner-Setup-x64.exe";
const ALONE: &str = "Cleaner-x64.exe";
const SUMS: &str = "SHA256SUMS.txt";
/// Many times what Cleaner takes. Whatever is larger is not Cleaner.
const MOST: usize = 64 << 20;

/// How much of the download is there, and how much it will be.
#[derive(Default)]
pub struct Amount {
    pub done: AtomicU64,
    pub total: AtomicU64,
}
impl Amount {
    pub fn part(&self) -> f32 {
        self.done.load(Relaxed) as f32 / self.total.load(Relaxed).max(1) as f32
    }
}

/// A download that was compared with the checksum of its release.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub file: PathBuf,
    sum: String,
}

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    /// There is nothing newer.
    Current,
    Found(String),
    Loading(String, Arc<Amount>),
    Ready(String, Package),
    /// Closes in a moment and comes back as the new version.
    Starting(String),
    Failed(&'static str),
}

fn home() -> String {
    #[cfg(feature = "dev")]
    if let Ok(h) = std::env::var("CLEANER_UPDATE") {
        return h;
    }
    HOME.into()
}
/// The page that tells what is new in a version.
pub fn page(version: &str) -> String {
    format!("{HOME}/releases/tag/{version}")
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let n: Vec<u32> = v.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    n.try_into().ok()
}
/// Whether a version comes after another one. Anything that is not three numbers never does.
fn newer(v: &str, than: &str) -> bool {
    matches!((numbers(v), numbers(than)), (Some(a), Some(b)) if a > b)
}
fn sum_of<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    let line = |l: &'a str| l.split_once(' ').filter(|(s, n)| s.len() == 64 && n.trim_start_matches([' ', '*']).trim_end() == name);
    list.lines().find_map(line).map(|l| l.0)
}
fn sha256(data: &[u8]) -> String {
    let mut h = [0u8; 32];
    let ok = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut h) }.is_ok();
    if ok { h.iter().map(|b| format!("{b:02x}")).collect() } else { String::new() }
}

/// The version of the latest release if it is newer than this one.
pub fn look() -> Result<Option<String>, ()> {
    look_at(&home(), NOW)
}
fn look_at(home: &str, now: &str) -> Result<Option<String>, ()> {
    // This address leads to the page of the latest release, whose name is the version.
    let mut url = format!("{home}/releases/latest");
    for _ in 0..3 {
        let to = get(&url, false, 1 << 20, None).ok_or(())?.location;
        if let Some((_, v)) = to.split_once("/releases/tag/") {
            return Ok(newer(v, now).then(|| v.into()));
        }
        url = to;
    }
    Err(())
}

/// Fetches a version: the installer if Cleaner was installed, otherwise the program on its own.
pub fn fetch(version: &str, amount: &Amount) -> Result<Package, &'static str> {
    fetch_from(&home(), version, if installed().is_some() { SETUP } else { ALONE }, &folder(), amount)
}
fn fetch_from(home: &str, version: &str, name: &str, to: &Path, amount: &Amount) -> Result<Package, &'static str> {
    const LOST: &str = "The download did not finish";
    let at = |n: &str| format!("{home}/releases/download/{version}/{n}");
    let read = |n: &str, most, a| get(&at(n), true, most, a).filter(|r| r.status == 200).map(|r| r.body).ok_or(LOST);
    let sums = String::from_utf8(read(SUMS, 1 << 16, None)?).map_err(|_| LOST)?;
    let sum = sum_of(&sums, name).ok_or("This release has no checksum")?.to_ascii_lowercase();
    let body = read(name, MOST, Some(amount))?;
    if sha256(&body) != sum {
        return Err("The download was damaged, so it was thrown away");
    }
    let file = to.join(name);
    fs::create_dir_all(to).and_then(|_| fs::write(&file, body)).map_err(|_| "There is no room for the download")?;
    Ok(Package { file, sum })
}

fn folder() -> PathBuf {
    std::env::temp_dir().join("Cleaner-update")
}
/// What the last update left behind.
pub fn tidy() {
    for n in [SETUP, ALONE] {
        let _ = fs::remove_file(folder().join(n));
    }
    let _ = fs::remove_dir(folder());
    if let Ok(me) = std::env::current_exe() {
        let _ = fs::remove_file(me.with_extension("old"));
    }
}

/// The folder Cleaner was installed into, if it was not just put somewhere.
fn installed() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("Uninstall.exe").is_file().then_some(dir)
}

/// Puts the new version in place of this one. True means that this one has to end now. The installer closes it by itself,
/// so in that case this only comes back when something went wrong. `hidden`: come back in the tray, without a window.
pub fn install(p: &Package, hidden: bool) -> Result<bool, &'static str> {
    const NOT: &str = "The new version could not be put in place";
    // It has been lying there for a while.
    let body = fs::read(&p.file).map_err(|_| NOT)?;
    if sha256(&body) != p.sum {
        return Err("The download was changed, so it was not opened");
    }
    if let Some(dir) = installed() {
        let mut c = Command::new(&p.file);
        // The folder comes last and without quotes: that is how the installer wants it.
        c.args(["/S", if hidden { "/TRAY" } else { "/OPEN" }]).raw_arg(format!("/D={}", dir.display()));
        c.spawn().and_then(|mut c| c.wait()).map_err(|_| NOT)?;
        return Err(NOT);
    }
    let me = std::env::current_exe().map_err(|_| NOT)?;
    swap(&me, &body).map_err(|_| "Cleaner may not write to its own folder")?;
    let id = std::process::id().to_string();
    let next = Command::new(&me).args(["--after", &id]).args(hidden.then_some("--background")).spawn();
    if next.is_err() {
        // Without the new one the old one has to stay.
        let _ = fs::rename(me.with_extension("old"), &me);
        return Err(NOT);
    }
    Ok(true)
}
/// A program that runs cannot be written to, but it can be renamed.
fn swap(me: &Path, body: &[u8]) -> std::io::Result<()> {
    let (new, old) = (me.with_extension("new"), me.with_extension("old"));
    if let Err(e) = fs::write(&new, body) {
        let _ = fs::remove_file(&new);
        return Err(e);
    }
    let _ = fs::remove_file(&old);
    fs::rename(me, &old)?;
    fs::rename(&new, me).inspect_err(|_| {
        let _ = fs::rename(&old, me);
    })
}

struct Reply {
    status: u32,
    location: String,
    body: Vec<u8>,
}

/// Closes what WinHTTP opened.
struct Handle(*mut core::ffi::c_void);
impl Handle {
    fn new(h: *mut core::ffi::c_void) -> Option<Handle> {
        (!h.is_null()).then_some(Handle(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Reads an address, with the proxy and the certificates of Windows. Only encrypted ones, except while testing.
fn get(url: &str, follow: bool, most: usize, amount: Option<&Amount>) -> Option<Reply> {
    let (safe, rest) = match url.split_once("://")? {
        ("https", r) => (true, r),
        ("http", r) if cfg!(any(test, feature = "dev")) => (false, r),
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if safe { 443 } else { 80 }),
    };
    unsafe {
        let s = Handle::new(WinHttpOpen(w!("Cleaner"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 20_000).ok()?;
        let c = Handle::new(WinHttpConnect(s.0, pcw(&wide(host)), port, 0))?;
        let flags = if safe { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let r = Handle::new(WinHttpOpenRequest(c.0, w!("GET"), pcw(&wide(path)), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        if !follow {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_le_bytes())).ok()?;
        }
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let number = |what: u32| {
            let (mut n, mut size) = (0u32, 4u32);
            WinHttpQueryHeaders(r.0, what | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut n as *mut _ as _), &mut size, std::ptr::null_mut()).ok().map(|_| n)
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE)?;
        if let (Some(a), Some(n)) = (amount, number(WINHTTP_QUERY_CONTENT_LENGTH)) {
            a.total.store(n as u64, Relaxed);
        }
        let mut text = [0u16; 2048];
        let mut size = size_of_val(&text) as u32;
        let ok = WinHttpQueryHeaders(r.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(text.as_mut_ptr() as _), &mut size, std::ptr::null_mut()).is_ok();
        let location = if ok { PWSTR(text.as_mut_ptr()).to_string().ok()? } else { String::new() };
        let mut body = vec![];
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, part.as_mut_ptr() as _, part.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some(Reply { status, location, body });
            }
            body.extend(&part[..n as usize]);
            if body.len() > most {
                return None;
            }
            if let Some(a) = amount {
                a.done.store(body.len() as u64, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn versions_are_compared_by_number() {
        assert!(newer("1.10.0", "1.9.9") && newer("2.0.0", "1.9.9") && newer("1.0.2", "1.0.1"));
        assert!(!newer("1.0.1", "1.0.1") && !newer("1.0.0", "1.0.1"));
        for bad in ["", "1.2", "1.2.3.4", "9.0.0-beta1", "../9.0.0", "v9.0.0"] {
            assert!(!newer(bad, "1.0.0"), "{bad}");
        }
    }
    #[test]
    fn checksums() {
        let a = sha256(b"abc");
        assert_eq!(a, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let list = format!("{}  other.exe\r\n{a}  {SETUP}\n{a} *{ALONE}\n", "0".repeat(64));
        assert_eq!((sum_of(&list, SETUP), sum_of(&list, ALONE), sum_of(&list, "Cleaner")), (Some(&a[..]), Some(&a[..]), None));
    }
    #[test]
    fn a_running_program_is_replaced_and_kept_until_then() {
        let dir = std::env::temp_dir().join(format!("cleaner-swap-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let me = dir.join("Cleaner.exe");
        fs::write(&me, "one").unwrap();
        swap(&me, b"two").unwrap();
        swap(&me, b"three").unwrap();
        assert_eq!((fs::read(&me).unwrap(), fs::read(me.with_extension("old")).unwrap()), (b"three".to_vec(), b"two".to_vec()));
        assert!(!me.with_extension("new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A small GitHub: the latest release is 9.0.0, its files move once, and one of them is not what the list says.
    fn github() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}/me/app", l.local_addr().unwrap());
        let base = home.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let text = String::from_utf8_lossy(&b[..n]).to_string();
                let path = text.split(' ').nth(1).unwrap_or("").to_string();
                let good = "x".repeat(200_000);
                let (status, more, body) = match path.strip_prefix("/me/app/releases/").unwrap_or(&path) {
                    "latest" => ("302 Found", format!("Location: {base}/releases/tag/9.0.0\r\n"), String::new()),
                    "download/9.0.0/SHA256SUMS.txt" => ("200 OK", String::new(), format!("{}  {SETUP}\n{}  {ALONE}\n", sha256(good.as_bytes()), sha256(b"else"))),
                    "download/9.0.0/Cleaner-Setup-x64.exe" => ("302 Found", "Location: /files/setup\r\n".into(), String::new()),
                    "/files/setup" | "download/9.0.0/Cleaner-x64.exe" => ("200 OK", String::new(), good),
                    _ => ("404 Not Found", String::new(), "no".into()),
                };
                let _ = write!(s, "HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        home
    }
    #[test]
    fn a_release_is_found_and_fetched() {
        let home = github();
        let dir = std::env::temp_dir().join(format!("cleaner-fetch-{}", std::process::id()));
        assert_eq!(look_at(&home, "1.0.0"), Ok(Some("9.0.0".into())));
        assert_eq!(look_at(&home, "9.0.0"), Ok(None));
        assert_eq!(look_at("http://127.0.0.1:1/me/app", "1.0.0"), Err(()));
        let a = Amount::default();
        let p = fetch_from(&home, "9.0.0", SETUP, &dir, &a).unwrap();
        assert_eq!((fs::read(&p.file).unwrap().len(), a.part()), (200_000, 1.0));
        assert!(fetch_from(&home, "9.0.0", ALONE, &dir, &a).unwrap_err().contains("damaged"));
        assert!(!dir.join(ALONE).exists(), "nothing damaged is kept");
        assert!(fetch_from(&home, "9.0.1", SETUP, &dir, &a).is_err());
        // What was changed after the download is not opened.
        fs::write(&p.file, "something else").unwrap();
        assert!(install(&p, false).unwrap_err().contains("changed"));
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn only_encrypted_addresses_in_the_program() {
        assert!(HOME.starts_with("https://"));
        assert!(get("ftp://127.0.0.1/x", true, 9, None).is_none());
    }
    /// Asks the real releases. Needs the internet.
    #[test]
    #[ignore]
    fn github_answers() {
        let v = look_at(HOME, "0.0.1").unwrap().unwrap();
        let dir = std::env::temp_dir().join(format!("cleaner-real-{}", std::process::id()));
        for n in [SETUP, ALONE] {
            println!("{v} {n} {:?}", fetch_from(HOME, &v, n, &dir, &Amount::default()).unwrap());
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
