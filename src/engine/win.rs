//! Everything that talks to Windows itself: installed programs, startup entries, the Recycle Bin, drives, load.

use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use super::junk::{Progress, Roots};
use super::*;
use crate::gfx::{pcw, wide};

// ── registry ──

struct RegKey(HKEY);
impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}
impl RegKey {
    fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<RegKey> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(root, pcw(&wide(path)), None, access, &mut k).ok().ok()? };
        Some(RegKey(k))
    }
    fn create(root: HKEY, path: &str) -> Option<RegKey> {
        let mut k = HKEY::default();
        unsafe { RegCreateKeyExW(root, pcw(&wide(path)), None, None, REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut k, None).ok().ok()? };
        Some(RegKey(k))
    }
    fn raw(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let n = wide(name);
        let (mut kind, mut len) = (REG_VALUE_TYPE(0), 0u32);
        unsafe {
            RegQueryValueExW(self.0, pcw(&n), None, Some(&mut kind), None, Some(&mut len)).ok().ok()?;
            let mut buf = vec![0u8; len as usize];
            RegQueryValueExW(self.0, pcw(&n), None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut len)).ok().ok()?;
            buf.truncate(len as usize);
            Some((kind, buf))
        }
    }
    fn text(&self, name: &str) -> Option<String> {
        let (kind, b) = self.raw(name)?;
        (kind == REG_SZ || kind == REG_EXPAND_SZ).then(|| utf16(&b)).filter(|s| !s.is_empty())
    }
    fn number(&self, name: &str) -> Option<u32> {
        let (kind, b) = self.raw(name)?;
        (kind == REG_DWORD && b.len() >= 4).then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn keys(&self) -> Vec<String> {
        let mut out = vec![];
        for i in 0.. {
            let mut buf = [0u16; 256];
            let mut n = 256;
            if unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
        out
    }
    fn values(&self) -> Vec<String> {
        let mut out = vec![];
        for i in 0.. {
            let mut buf = vec![0u16; 16384];
            let mut n = buf.len() as u32;
            if unsafe { RegEnumValueW(self.0, i, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
        out
    }
    fn set(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
        unsafe { RegSetValueExW(self.0, pcw(&wide(name)), None, kind, Some(data)).is_ok() }
    }
    fn remove(&self, name: &str) {
        unsafe {
            let _ = RegDeleteValueW(self.0, pcw(&wide(name)));
        }
    }
}
fn utf16(b: &[u8]) -> String {
    let v: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&v)
}
fn from_wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

pub fn dark_theme() -> bool {
    RegKey::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", KEY_READ).and_then(|k| k.number("AppsUseLightTheme")) == Some(0)
}

/// A game, a film or a presentation fills the screen: not the moment for housekeeping.
pub fn busy_screen() -> bool {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) => s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE,
        Err(_) => false,
    }
}

// ── drives ──

pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let home = Roots::of_this_pc().windows.to_lowercase();
    let mut out = vec![];
    for i in 0..26 {
        if mask >> i & 1 == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let p = wide(&root);
        unsafe {
            if GetDriveTypeW(pcw(&p)) != 3 {
                continue; // fixed drives only
            }
            let (mut free, mut total) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(pcw(&p), None, Some(&mut total), Some(&mut free)).is_err() || total == 0 {
                continue;
            }
            let mut name = [0u16; 64];
            let _ = GetVolumeInformationW(pcw(&p), Some(&mut name), None, None, None, None);
            out.push(Drive { system: home.starts_with(&root.to_lowercase()), name: from_wide(&name), root, free, total });
        }
    }
    out.sort_by_key(|d| !d.system);
    out
}

// ── Recycle Bin ──

pub fn bin() -> (u64, usize) {
    let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q) } {
        Ok(()) => (q.i64Size.max(0) as u64, q.i64NumItems.max(0) as usize),
        Err(_) => (0, 0),
    }
}
pub fn empty_bin() -> bool {
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND).is_ok() }
}
pub fn open_bin() {
    open("shell:RecycleBinFolder");
}

/// Removes what has been in the bin longer than `days`. Each thing in it has a small `$I` file that says where it came
/// from, written at the moment it was thrown away, and an `$R` twin with the content.
pub fn trim_bin(days: i64, progress: &Progress) {
    let Some(sid) = own_sid() else { return };
    let limit = files::now() - days * junk::DAY;
    for d in drives() {
        let dir = format!("{}$Recycle.Bin\\{sid}", d.root);
        let mut old = vec![];
        files::list(&dir, |e| {
            if !e.dir && e.name.starts_with("$I") && e.modified < limit {
                old.push(e.name)
            }
        });
        for n in old {
            let twin = files::join(&dir, &format!("$R{}", &n[2..]));
            if empty_out(&twin, progress) {
                files::delete_file(&files::join(&dir, &n));
            }
        }
    }
}
/// Removes a thing that is in the bin. A link is removed itself; what it points to stays.
fn empty_out(path: &str, p: &Progress) -> bool {
    use std::os::windows::fs::FileTypeExt;
    let Ok(m) = std::fs::symlink_metadata(path) else { return true };
    if m.is_dir() {
        let mut names = vec![];
        files::list(path, |e| names.push(e.name));
        names.iter().for_each(|n| {
            empty_out(&files::join(path, n), p);
        });
        return files::delete_folder(path);
    }
    if m.file_type().is_symlink_dir() {
        return files::delete_folder(path);
    }
    let gone = files::delete_file(path);
    if gone {
        p.bytes.fetch_add(m.len(), Relaxed);
        p.files.fetch_add(1, Relaxed);
    }
    gone
}
fn own_sid() -> Option<String> {
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::*;
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let mut buf = [0u64; 32];
        let mut n = 0;
        let ok = GetTokenInformation(t, TokenUser, Some(buf.as_mut_ptr() as _), 256, &mut n);
        let _ = CloseHandle(t);
        ok.ok()?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).ok()?;
        let r = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as _)));
        r
    }
}

/// Moves files to the Recycle Bin and says for each whether it is gone. If Windows cannot recycle one, it asks the
/// person itself before anything is deleted for good.
pub fn recycle(paths: &[String]) -> Vec<bool> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let run = || -> windows::core::Result<()> {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT)?;
            let _ = op.SetOwnerWindow(crate::window::hwnd());
            for p in paths {
                if let Ok(i) = SHCreateItemFromParsingName::<_, _, IShellItem>(pcw(&wide(p)), None) {
                    op.DeleteItem(&i, None)?;
                }
            }
            op.PerformOperations()
        };
        if let Err(e) = run() {
            crate::log(&format!("recycle: {e}"));
        }
        CoUninitialize();
    }
    paths.iter().map(|p| files::stat(p).is_none()).collect()
}

// ── opening things ──

fn shell(verb: PCWSTR, file: &str, args: &str) -> bool {
    let (f, a) = (wide(file), wide(args));
    unsafe { ShellExecuteW(None, verb, pcw(&f), if args.is_empty() { PCWSTR::null() } else { pcw(&a) }, None, SW_SHOWNORMAL).0 as isize > 32 }
}
pub fn open(path: &str) {
    shell(w!("open"), path, "");
}
/// Waits until a program has ended, but not for ever.
pub fn wait_for(id: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
            WaitForSingleObject(h, 15_000);
            let _ = CloseHandle(h);
        }
    }
}
/// Shows a file in Explorer.
pub fn reveal(path: &str) {
    shell(w!("open"), "explorer.exe", &format!("/select,\"{path}\""));
}
/// Runs an uninstaller the way Windows' own list does. The uninstaller asks everything else itself.
pub fn uninstall(command: &str) -> bool {
    #[cfg(feature = "dev")]
    if super::sample::on() {
        return true;
    }
    let mut line = wide(command);
    let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        match CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, Default::default(), None, None, &si, &mut pi) {
            Ok(()) => {
                let _ = CloseHandle(pi.hProcess);
                let _ = CloseHandle(pi.hThread);
                true
            }
            Err(e) if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() => {
                let (file, args) = split_command(command);
                shell(w!("runas"), &file, &args)
            }
            Err(_) => false,
        }
    }
}
/// A command line as program and arguments. Paths with spaces are often not quoted.
pub fn split_command(c: &str) -> (String, String) {
    let c = c.trim();
    if let Some(r) = c.strip_prefix('"')
        && let Some(i) = r.find('"')
    {
        return (r[..i].into(), r[i + 1..].trim().into());
    }
    match c.to_ascii_lowercase().find(".exe") {
        Some(i) => (c[..i + 4].into(), c[i + 4..].trim().into()),
        None => c.split_once(' ').map_or((c.into(), String::new()), |(a, b)| (a.into(), b.trim().into())),
    }
}

pub fn pick_folder() -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let pick = || -> windows::core::Result<String> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            d.SetTitle(w!("Choose a folder Cleaner should never touch"))?;
            d.Show(Some(crate::window::hwnd()))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            Ok(s)
        };
        let r = pick().ok().filter(|s| !s.is_empty());
        CoUninitialize();
        r
    }
}

pub fn clipboard_text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let mut out = None;
        if let Ok(h) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if !p.is_null() {
                out = PCWSTR(p).to_string().ok();
                let _ = GlobalUnlock(g);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

// ── administrator rights ──

fn elevated(args: &str) -> Option<u32> {
    let exe = std::env::current_exe().ok()?.to_str()?.to_string();
    let (f, a) = (wide(&exe), wide(args));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC, hwnd: crate::window::hwnd(), lpVerb: w!("runas"),
        lpFile: pcw(&f), lpParameters: pcw(&a), nShow: SW_HIDE.0, ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut i).ok()?; // fails when the person says no
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut code = 0;
        let ok = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        ok.ok().map(|_| code)
    }
}
/// Cleans the parts that belong to Windows. Asks for permission once. None when that was refused.
pub fn clean_system() -> Option<u64> {
    elevated("--clean-system").map(|kb| kb as u64 * 1024)
}
/// The other side of [`clean_system`]. It takes no paths, only does its fixed job, and reports kilobytes in its exit
/// code. Its folders come from Windows and not from environment variables, which any program could have changed.
pub fn system_main() -> u32 {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut b)) } as usize;
    let program_data = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT, None) }.ok().map(|p| unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    });
    let (true, Some(program_data)) = (n > 0 && n < b.len(), program_data) else { return 0 };
    let r = Roots { windows: from_wide(&b), program_data, ..Default::default() };
    let p = Progress::default();
    junk::clean(&junk::system(&r), &r, &[], &p);
    (p.bytes.load(Relaxed) / 1024).min(u32::MAX as u64) as u32
}

// ── installed programs ──

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn programs() -> Vec<Program> {
    let mut out: Vec<Program> = vec![];
    for (root, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, KEY_WOW64_64KEY)] {
        let Some(all) = RegKey::open(root, UNINSTALL, KEY_READ | view) else { continue };
        for k in all.keys() {
            let Some(r) = RegKey::open(all.0, &k, KEY_READ | view) else { continue };
            // The same things Windows leaves out of its own list.
            let (Some(name), Some(uninstall)) = (r.text("DisplayName"), r.text("UninstallString")) else { continue };
            if r.number("SystemComponent") == Some(1) || r.text("ParentKeyName").is_some() || r.text("ReleaseType").is_some_and(|t| t.contains("Update")) {
                continue;
            }
            // Windows Installer packages register a repair command here; /X removes them.
            let uninstall = if r.number("WindowsInstaller") == Some(1) { format!("MsiExec.exe /X{k}") } else { uninstall };
            out.push(Program {
                name: name.trim().into(),
                publisher: r.text("Publisher").unwrap_or_default().trim().into(),
                version: r.text("DisplayVersion").unwrap_or_default(),
                size: r.number("EstimatedSize").unwrap_or(0) as u64 * 1024,
                installed: r.text("InstallDate").as_deref().and_then(date),
                uninstall,
                icon: r.text("DisplayIcon").map(|i| expand(i.trim_matches('"'))).unwrap_or_default(),
            });
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name && a.version == b.version);
    out
}

/// "20260314" as seconds since 1970.
pub fn date(s: &str) -> Option<i64> {
    if s.len() != 8 || !s.is_ascii() {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (s[..4].parse().ok()?, s[4..6].parse().ok()?, s[6..].parse().ok()?);
    ((1980..2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then(|| calendar::days(y, m, d) * junk::DAY)
}

/// Icon of a program as premultiplied BGRA, [`ICON`] pixels wide and high.
pub fn icon(spec: &str) -> Option<Vec<u32>> {
    const N: i32 = ICON as i32;
    let (file, index) = match spec.rsplit_once(',') {
        Some((f, i)) if i.trim().parse::<i32>().is_ok() => (f.trim_matches('"'), i.trim().parse().unwrap_or(0)),
        _ => (spec, 0),
    };
    let w = wide(file);
    if file.is_empty() || w.len() > 260 {
        return None;
    }
    let mut name = [0u16; 260];
    name[..w.len()].copy_from_slice(&w);
    unsafe {
        let mut h = [HICON::default(); 1];
        let n = PrivateExtractIconsW(&name, index, N, N, Some(&mut h), None, 0);
        if n == 0 || n == u32::MAX || h[0].is_invalid() {
            return None;
        }
        let mut i = ICONINFO::default();
        let mut px = vec![0u32; (N * N) as usize];
        let mut ok = false;
        if GetIconInfo(h[0], &mut i).is_ok() {
            let dc = CreateCompatibleDC(None);
            let mut b = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: N, biHeight: -N, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            ok = GetDIBits(dc, i.hbmColor, 0, N as u32, Some(px.as_mut_ptr() as _), &mut b, DIB_RGB_COLORS) == N;
            let _ = DeleteDC(dc);
            let _ = DeleteObject(i.hbmColor.into());
            let _ = DeleteObject(i.hbmMask.into());
        }
        let _ = DestroyIcon(h[0]);
        // Very old icons have no alpha at all and would come out invisible.
        if !ok || px.iter().all(|p| p >> 24 == 0) {
            return None;
        }
        for p in &mut px {
            let a = *p >> 24;
            let f = |s: u32| ((*p >> s & 255) * a / 255) << s;
            *p = a << 24 | f(16) | f(8) | f(0);
        }
        Some(px)
    }
}

/// A picture of a file as Explorer would show it, or read from the file itself. Fits into a square of this side.
const PICTURE: u32 = 1024;
pub fn picture(path: &str) -> Option<(u32, u32, Vec<u32>)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let p = thumbnail(path).or_else(|| decoded(path).ok());
        CoUninitialize();
        p
    }
}
/// Turned the right way, and also of films and documents.
unsafe fn thumbnail(path: &str) -> Option<(u32, u32, Vec<u32>)> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(pcw(&wide(path)), None).ok()?;
        let h = f.GetImage(SIZE { cx: PICTURE as i32, cy: PICTURE as i32 }, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY).ok()?;
        let mut b = BITMAP::default();
        GetObjectW(h.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _));
        let (w, n) = (b.bmWidth, b.bmHeight.abs());
        let mut px = vec![];
        let mut ok = false;
        if (1..=4096).contains(&w) && (1..=4096).contains(&n) {
            px = vec![0u32; (w * n) as usize];
            let mut i = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -n, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            ok = GetDIBits(dc, h, 0, n as u32, Some(px.as_mut_ptr() as _), &mut i, DIB_RGB_COLORS) == n;
            let _ = DeleteDC(dc);
        }
        let _ = DeleteObject(h.into());
        // Some answer with an empty picture instead of none.
        ok &= px.iter().any(|p| *p != 0);
        // Films and photos come without alpha.
        if px.iter().all(|p| p >> 24 == 0) {
            px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
        }
        ok.then_some((w as u32, n as u32, px))
    }
}
unsafe fn decoded(path: &str) -> windows::core::Result<(u32, u32, Vec<u32>)> {
    use windows::Win32::Graphics::Imaging::*;
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = f.CreateDecoderFromFilename(pcw(&wide(path)), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = (PICTURE as f32 / w.max(h).max(1) as f32).min(1.0);
        let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let small = f.CreateBitmapScaler()?;
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let out = f.CreateFormatConverter()?;
        out.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut px = vec![0u32; (w * h) as usize];
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        out.CopyPixels(std::ptr::null(), w * 4, bytes)?;
        Ok((w, h, px))
    }
}

// ── what starts with Windows ──

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

fn hive(user: bool) -> HKEY {
    if user { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE }
}
/// Task Manager keeps its switches here: the first byte is even for on and odd for off.
fn approved(user: bool, list: &str, name: &str) -> bool {
    RegKey::open(hive(user), &format!("{APPROVED}\\{list}"), KEY_READ | KEY_WOW64_64KEY).and_then(|k| k.raw(name)).is_none_or(|(_, b)| b.first().is_none_or(|v| v & 1 == 0))
}

pub fn startup() -> Vec<Startup> {
    let mut out = vec![];
    for (user, view, list) in [(true, KEY_WOW64_64KEY, "Run"), (false, KEY_WOW64_64KEY, "Run"), (false, KEY_WOW64_32KEY, "Run32")] {
        let Some(k) = RegKey::open(hive(user), RUN, KEY_READ | view) else { continue };
        for name in k.values().into_iter().filter(|n| !n.is_empty() && n != "Cleaner") {
            let command = expand(&k.text(&name).unwrap_or_default());
            let file = split_command(&command).0;
            out.push(Startup { title: described(&file).unwrap_or_else(|| name.clone()), on: approved(user, list, &name), name, file, user, list });
        }
    }
    let r = Roots::of_this_pc();
    for (user, root) in [(true, &r.roaming), (false, &r.program_data)] {
        let dir = files::join(root, r"Microsoft\Windows\Start Menu\Programs\Startup");
        files::list(&dir, |e| {
            if !e.dir && !e.name.eq_ignore_ascii_case("desktop.ini") {
                out.push(Startup {
                    title: e.name.rsplit_once('.').map_or(e.name.clone(), |x| x.0.into()), on: approved(user, "StartupFolder", &e.name), file: files::join(&dir, &e.name),
                    name: e.name, user, list: "StartupFolder",
                });
            }
        });
    }
    out.sort_by_key(|s| s.title.to_lowercase());
    out
}
/// Turns an entry on or off just like Task Manager does. Entries of the whole PC ask for permission.
pub fn set_startup(s: &Startup, on: bool) -> bool {
    if s.user {
        write_startup(true, s.list, &s.name, on)
    } else {
        !s.name.contains('"') && !s.name.ends_with('\\') && elevated(&format!("--startup {} {} \"{}\"", s.list, on as u8, s.name)) == Some(0)
    }
}
pub fn write_startup(user: bool, list: &str, name: &str, on: bool) -> bool {
    if !["Run", "Run32", "StartupFolder"].contains(&list) {
        return false;
    }
    let mut data = [0u8; 12];
    data[0] = if on { 2 } else { 3 };
    if !on {
        let t = unsafe { GetSystemTimeAsFileTime() };
        data[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        data[8..].copy_from_slice(&t.dwHighDateTime.to_le_bytes());
    }
    RegKey::create(hive(user), &format!("{APPROVED}\\{list}")).is_some_and(|k| k.set(name, REG_BINARY, &data))
}
pub fn start_with_windows(on: bool) {
    let Some(k) = RegKey::create(HKEY_CURRENT_USER, RUN) else { return };
    match std::env::current_exe().ok().and_then(|e| e.to_str().map(|s| s.to_string())).filter(|_| on) {
        Some(e) => {
            let v: Vec<u8> = wide(&format!("\"{e}\" --background")).iter().flat_map(|c| c.to_le_bytes()).collect();
            k.set("Cleaner", REG_SZ, &v);
        }
        None => k.remove("Cleaner"),
    }
}

fn expand(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.into();
    }
    let mut b = vec![0u16; 4096];
    let n = unsafe { ExpandEnvironmentStringsW(pcw(&wide(s)), Some(&mut b)) };
    if n == 0 || n as usize > b.len() { s.into() } else { from_wide(&b) }
}
/// The name a program gives itself.
fn described(file: &str) -> Option<String> {
    let f = wide(file);
    unsafe {
        let n = GetFileVersionInfoSizeW(pcw(&f), None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(pcw(&f), None, n, b.as_mut_ptr() as _).ok()?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut p, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = [(p as *const u16).read_unaligned(), (p as *const u16).add(1).read_unaligned()];
        let q = wide(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, pcw(&q), &mut p, &mut len).as_bool() || len < 2 {
            return None;
        }
        let text: Vec<u16> = (0..len as usize).map(|i| (p as *const u16).add(i).read_unaligned()).collect();
        Some(from_wide(&text).trim().to_string()).filter(|s| !s.is_empty() && s.chars().count() < 60)
    }
}

// ── load ──

fn ticks() -> (u64, u64) {
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        let _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user));
    }
    (t(idle), t(kernel) + t(user))
}

pub fn load(before: &mut (u64, u64)) -> Load {
    let now = ticks();
    let all = now.1.saturating_sub(before.1);
    let cpu = if before.1 == 0 || all == 0 { 0.0 } else { 1.0 - now.0.saturating_sub(before.0) as f32 / all as f32 };
    *before = now;
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    Load { cpu: cpu.clamp(0.0, 1.0), memory: m.ullTotalPhys - m.ullAvailPhys, total: m.ullTotalPhys, uptime: unsafe { GetTickCount64() } / 1000, running: running() }
}

/// Programs with a window, by the memory of all their processes together.
fn running() -> Vec<Running> {
    let mut windows: HashMap<u32, isize> = HashMap::new();
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && GetWindow(h, GW_OWNER).is_err() {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                (*(l.0 as *mut HashMap<u32, isize>)).entry(pid).or_insert(h.0 as isize);
            }
        }
        true.into()
    }
    let mut by: HashMap<String, Running> = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize));
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut p).is_ok();
        while more {
            let pid = p.th32ProcessID;
            let exe = from_wide(&p.szExeFile);
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut m = PROCESS_MEMORY_COUNTERS::default();
                let _ = K32GetProcessMemoryInfo(h, &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
                let e = by.entry(exe.to_lowercase()).or_insert_with(|| {
                    let mut b = [0u16; 1024];
                    let mut n = 1024;
                    let _ = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
                    let name = if exe.to_lowercase().ends_with(".exe") { exe[..exe.len() - 4].to_string() } else { exe.clone() };
                    Running { name, file: from_wide(&b), memory: 0, count: 0, windows: vec![] }
                });
                e.memory += m.WorkingSetSize as u64;
                e.count += 1;
                e.windows.extend(windows.get(&pid));
                let _ = CloseHandle(h);
            }
            more = Process32NextW(snap, &mut p).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    // Explorer is the desktop itself, and closing Cleaner from inside Cleaner would be odd.
    let hidden = ["explorer", "cleaner", "textinputhost", "applicationframehost"];
    let mut v: Vec<Running> = by.into_values().filter(|r| !r.windows.is_empty() && !hidden.contains(&r.name.to_lowercase().as_str())).collect();
    v.sort_by_key(|r| std::cmp::Reverse(r.memory));
    v.truncate(20);
    for r in &mut v {
        if let Some(d) = described(&r.file) {
            r.name = d;
        }
    }
    v
}
/// Asks a program to close, like its own close button. It can still offer to save.
pub fn close(r: &Running) {
    #[cfg(feature = "dev")]
    if super::sample::on() {
        return;
    }
    for h in &r.windows {
        unsafe {
            let _ = PostMessageW(Some(HWND(*h as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Progress on the button in the taskbar. Only for the thread of the window.
pub fn taskbar(part: Option<f32>) {
    thread_local! {
        static BAR: Option<ITaskbarList3> = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            CoCreateInstance(&TaskbarList, None, CLSCTX_ALL).ok()
        };
        static LAST: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
    }
    let now = part.map_or(-1, |p| (p.clamp(0.0, 1.0) * 100.0) as i32);
    if LAST.replace(now) == now {
        return;
    }
    let h = crate::window::hwnd();
    BAR.with(|b| {
        if let Some(b) = b {
            unsafe {
                let _ = if now < 0 { b.SetProgressState(h, TBPF_NOPROGRESS) } else { b.SetProgressValue(h, now as u64, 100) };
            }
        }
    });
}

/// Whether the PC runs on battery, or was asked to save energy.
pub fn saving() -> bool {
    use windows::Win32::System::Power::*;
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && (s.ACLineStatus == 0 || s.SystemStatusFlag == 1) }
}
/// Lets the interface and everything else go first. On battery Windows may also use the cores and the speed that take
/// the least energy.
pub fn quiet_thread() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        if saving() {
            let s = THREAD_POWER_THROTTLING_STATE {
                Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            };
            let _ = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, &s as *const _ as _, size_of_val(&s) as u32);
        }
    }
}
/// Seconds between local time and UTC.
pub fn local_offset() -> i64 {
    use windows::Win32::System::Time::*;
    let mut z = TIME_ZONE_INFORMATION::default();
    let r = unsafe { GetTimeZoneInformation(&mut z) };
    -60 * (z.Bias + if r == 2 { z.DaylightBias } else { z.StandardBias }) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_split_into_program_and_arguments() {
        let s = |c: &str| split_command(c);
        assert_eq!(s(r#""C:\Program Files\a b\u.exe" /S"#), (r"C:\Program Files\a b\u.exe".into(), "/S".into()));
        assert_eq!(s(r"C:\Program Files\a b\u.exe --x y"), (r"C:\Program Files\a b\u.exe".into(), "--x y".into()));
        assert_eq!(s("MsiExec.exe /X{1}"), ("MsiExec.exe".into(), "/X{1}".into()));
    }
    #[test]
    fn install_dates() {
        assert_eq!(date("19800101"), Some(315_532_800));
        assert_eq!(date("20260314"), Some(1_773_446_400));
        assert_eq!((date("3/14/2026"), date("20261399")), (None, None));
    }
    #[test]
    fn reading_the_system_works() {
        assert!(!drives().is_empty() && drives()[0].system);
        let mut b = (0, 0);
        load(&mut b);
        let l = load(&mut b);
        assert!(l.total > 0 && l.memory <= l.total && (0.0..=1.0).contains(&l.cpu));
        programs();
        startup();
        bin();
        assert!(local_offset().abs() <= 14 * 3600);
        assert!(own_sid().is_some_and(|s| s.starts_with("S-1-")));
    }
    /// Uses an entry of its own that no program has, and takes it out again.
    #[test]
    fn startup_switches_only_write_to_known_lists() {
        assert!(!write_startup(true, r"..\Evil", "x", true));
        let name = "cleaner-test-entry";
        assert!(write_startup(true, "Run", name, false) && !approved(true, "Run", name));
        assert!(write_startup(true, "Run", name, true) && approved(true, "Run", name));
        if let Some(k) = RegKey::create(HKEY_CURRENT_USER, &format!("{APPROVED}\\Run")) {
            k.remove(name);
        }
    }
}
