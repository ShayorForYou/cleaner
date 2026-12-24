//! Reading folders, fast and without surprises. Links are reported but never followed, and files that live only in
//! the cloud are marked so that nothing makes Windows download them.

/// One thing in a folder. Times are seconds since 1970.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
    pub created: i64,
    /// A symbolic link or junction: whatever is behind it belongs somewhere else.
    pub link: bool,
    pub cloud: bool,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn join(dir: &str, name: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    if dir.ends_with(sep) { format!("{dir}{name}") } else { format!("{dir}{sep}{name}") }
}
pub fn name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}
#[cfg(any(test, feature = "dev"))]
pub fn parent_of(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| &path[..i])
}
/// Whether `path` is `root` or lies inside it. Windows does not care about case.
pub fn inside(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches(['\\', '/']);
    if path.is_ascii() && root.is_ascii() {
        let (p, r) = (path.as_bytes(), root.as_bytes());
        return !r.is_empty() && p.len() >= r.len() && p[..r.len()].eq_ignore_ascii_case(r) && matches!(p.get(r.len()), None | Some(b'\\' | b'/'));
    }
    let root = root.to_lowercase();
    !root.is_empty() && path.to_lowercase().strip_prefix(&root).is_some_and(|x| x.is_empty() || x.starts_with(['\\', '/']))
}

/// The only ways to remove anything. In test builds they refuse every path outside a test's own sandbox, so a broken
/// rule shows up as a failed test and can never cost a file.
pub fn delete_file(path: &str) -> bool {
    fenced(path) && os::delete_file(path)
}
/// Works on empty folders only.
pub fn delete_folder(path: &str) -> bool {
    fenced(path) && os::delete_folder(path)
}
#[cfg(not(test))]
fn fenced(_: &str) -> bool {
    true
}
#[cfg(test)]
fn fenced(path: &str) -> bool {
    let sandbox = std::env::temp_dir().join("cleaner-test-");
    let ok = path.starts_with(sandbox.to_str().unwrap()) && !path.split(['\\', '/']).any(|p| p == "..");
    assert!(ok, "a test tried to delete {path}");
    ok
}

#[cfg(windows)]
mod os {
    use super::Entry;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Storage::FileSystem::*;
    use windows::core::PCWSTR;

    /// Paths longer than 260 characters need this form.
    pub fn long(path: &str) -> Vec<u16> {
        let p = if path.starts_with(r"\\?\") {
            path.to_string()
        } else if let Some(unc) = path.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{unc}")
        } else {
            format!(r"\\?\{}", path.replace('/', "\\"))
        };
        p.encode_utf16().chain([0]).collect()
    }
    fn secs(t: FILETIME) -> i64 {
        ((((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) / 10_000_000) as i64 - 11_644_473_600
    }

    pub fn list(dir: &str, mut each: impl FnMut(Entry)) -> bool {
        const SYMLINK: u32 = 0xA000_000C;
        const JUNCTION: u32 = 0xA000_0003;
        let pattern = long(&super::join(dir, "*"));
        let mut d = WIN32_FIND_DATAW::default();
        unsafe {
            let Ok(h) = FindFirstFileExW(
                PCWSTR(pattern.as_ptr()), FindExInfoBasic, &mut d as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH,
            ) else {
                return false;
            };
            loop {
                let n = d.cFileName.iter().position(|c| *c == 0).unwrap_or(d.cFileName.len());
                // A name that is not valid text could not be found again, so it is left alone.
                if let Ok(name) = String::from_utf16(&d.cFileName[..n])
                    && name != "."
                    && name != ".."
                {
                    let a = d.dwFileAttributes;
                    let reparse = a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
                    each(Entry {
                        name,
                        dir: a & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
                        size: ((d.nFileSizeHigh as u64) << 32) | d.nFileSizeLow as u64,
                        modified: secs(d.ftLastWriteTime),
                        created: secs(d.ftCreationTime),
                        link: reparse && matches!(d.dwReserved0, SYMLINK | JUNCTION),
                        cloud: a & AWAY != 0,
                    });
                }
                if FindNextFileW(h, &mut d).is_err() {
                    break;
                }
            }
            let _ = FindClose(h);
        }
        true
    }
    pub fn delete_file(path: &str) -> bool {
        unsafe { DeleteFileW(PCWSTR(long(path).as_ptr())).is_ok() }
    }
    pub fn delete_folder(path: &str) -> bool {
        unsafe { RemoveDirectoryW(PCWSTR(long(path).as_ptr())).is_ok() }
    }
    pub fn stat(path: &str) -> Option<(u64, i64)> {
        let mut d = WIN32_FILE_ATTRIBUTE_DATA::default();
        unsafe { GetFileAttributesExW(PCWSTR(long(path).as_ptr()), GetFileExInfoStandard, &mut d as *mut _ as _).ok()? };
        Some((((d.nFileSizeHigh as u64) << 32) | d.nFileSizeLow as u64, secs(d.ftLastWriteTime)))
    }
    /// Whether reading the file would download it.
    pub fn in_cloud(path: &str) -> bool {
        let a = unsafe { GetFileAttributesW(PCWSTR(long(path).as_ptr())) };
        a != INVALID_FILE_ATTRIBUTES && a & AWAY != 0
    }
    pub fn open(path: &str) -> std::io::Result<std::fs::File> {
        let w = long(path);
        std::fs::File::open(String::from_utf16_lossy(&w[..w.len() - 1]))
    }
    /// What marks a file whose contents are elsewhere.
    const AWAY: u32 = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;
    /// Whether a program holds the file open.
    pub fn in_use(path: &str) -> bool {
        use windows::Win32::Foundation::{CloseHandle, ERROR_SHARING_VIOLATION, GENERIC_READ};
        unsafe {
            match CreateFileW(PCWSTR(long(path).as_ptr()), GENERIC_READ.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) {
                Ok(h) => {
                    let _ = CloseHandle(h);
                    false
                }
                Err(e) => e.code() == ERROR_SHARING_VIOLATION.to_hresult(),
            }
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::Entry;
    use std::os::unix::fs::MetadataExt;
    pub fn list(dir: &str, mut each: impl FnMut(Entry)) -> bool {
        let Ok(d) = std::fs::read_dir(dir) else { return false };
        for e in d.flatten() {
            let (Ok(m), Ok(name)) = (e.metadata(), e.file_name().into_string()) else { continue };
            each(Entry { name, dir: m.is_dir(), size: m.len(), modified: m.mtime(), created: m.mtime(), link: m.is_symlink(), cloud: false });
        }
        true
    }
    /// Cleaning is a Windows matter; elsewhere only the tests may remove their own files.
    pub fn delete_file(p: &str) -> bool {
        cfg!(test) && std::fs::remove_file(p).is_ok()
    }
    pub fn delete_folder(p: &str) -> bool {
        cfg!(test) && std::fs::remove_dir(p).is_ok()
    }
    pub fn stat(p: &str) -> Option<(u64, i64)> {
        std::fs::metadata(p).ok().map(|m| (m.len(), m.mtime()))
    }
    pub fn open(p: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(p)
    }
    pub fn in_cloud(_: &str) -> bool {
        false
    }
    pub fn in_use(_: &str) -> bool {
        false
    }
}
pub use os::{in_cloud, in_use, list, open, stat};

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn inside_means_whole_names() {
        for (p, r, yes) in [
            ("C:\\Users\\me\\a", "c:\\users\\ME\\", true), ("C:\\Users\\me", "C:\\Users\\me", true), ("C:\\Users\\meg", "C:\\Users\\me", false),
            ("C:\\Users", "C:\\Users\\me", false), ("C:\\Users", "", false), ("C:\\École\\a", "c:\\éCOLE", true), ("C:\\Écoles", "C:\\École", false),
        ] {
            assert_eq!(inside(p, r), yes, "{p} in {r}");
        }
    }
}
