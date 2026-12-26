//! What only Windows does this way.

use crate::work::bad_name;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const ADB: &str = "adb.exe";
pub const JAVA: &str = "java.exe";
/// Which files are jadx-gui, in words
pub const JADX_FILE: &str = "이름이 jadx-gui로 시작하는 .exe나 .bat";
pub const NO_JADX: &str = "디컴파일한 코드를 보려면 jadx-gui가 필요합니다. 아래에서 jadx-gui 파일을 지정해 주세요.";
/// Installs jadx
pub const JADX_INSTALL: Option<&str> = None;
pub const SEARCH_HINT: &str = "앱 이름, 패키지 검색 (Ctrl+F)";
pub const REFRESH_HINT: &str = "새로 고침 (F5)";
pub const REFRESH_KEY: &str = "F5";
pub const NEW_LINE: &str = "\r\n";

/// Pretendard comes before the fonts below
pub const SYSTEM_FONTS_FIRST: bool = false;
/// The first of each that is there is used
pub const LATIN_FONTS: &[&str] = &["segoeui.ttf"];
pub const KOREAN_FONTS: &[&str] = &["malgun.ttf"];
pub const MONO_FONTS: &[&str] = &["CascadiaMono.ttf", "consola.ttf"];

pub fn fonts() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts")
}

pub fn font(file: &Path) -> Option<egui::FontData> {
    std::fs::read(file).ok().map(egui::FontData::from_owned)
}

pub fn refresh_pressed(i: &egui::InputState) -> bool {
    i.key_pressed(egui::Key::F5)
}

/// Only a Mac app is a bundle.
pub fn bundle() -> Option<PathBuf> {
    None
}

pub fn app_data() -> Option<PathBuf> {
    None
}

/// Where else adb may be.
pub fn adb_dirs() -> Vec<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Android\Sdk\platform-tools")).into_iter().collect()
}

/// Where else java may be.
pub fn java_dirs() -> Vec<PathBuf> {
    std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join(r"Android\Android Studio\jbr\bin")).into_iter().collect()
}

pub fn real_java(_dir: &Path) -> bool {
    true
}

/// Where else jadx-gui may be: installed with winget.
pub fn jadx_dirs() -> Vec<PathBuf> {
    let Some(d) = std::env::var_os("LOCALAPPDATA") else { return Vec::new() };
    let all = std::fs::read_dir(PathBuf::from(d).join(r"Microsoft\WinGet\Packages"));
    all.into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("Skylot.jadx")).map(|e| e.path()).collect()
}

/// `name` is in lower case.
pub fn is_jadx(name: &str) -> bool {
    name.starts_with("jadx-gui") && (name.ends_with(".exe") || name.ends_with(".bat"))
}

pub fn jadx_filter(d: rfd::FileDialog) -> rfd::FileDialog {
    d.add_filter("jadx-gui", &["exe", "bat"])
}

/// jadx finds Java by itself.
pub fn jadx_java(_c: &mut Command) {}

/// Starts a console program without its console.
pub fn no_window(c: &mut Command) -> &mut Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW)
}

pub fn set_temp(c: &mut Command, dir: &Path) {
    c.env("TMP", dir).env("TEMP", dir);
}

pub fn open_folder(dir: &Path) {
    let _ = Command::new("explorer.exe").arg(dir).spawn();
}

/// Id of the process listening on a local TCP port.
pub fn listener(port: u16) -> Option<u32> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    const AF_INET: u32 = 2;
    const ROW: usize = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
    let mut size = 0u32;
    // The table may grow between two calls
    for _ in 0..5 {
        // A count, then the rows, all made of u32
        let mut buf = vec![0u32; size as usize / 4 + 1];
        size = buf.len() as u32 * 4;
        // SAFETY: `buf` has `size` writable bytes and outlives the call
        let r = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        if r == 0 {
            // State, local address, local port in network order, remote address and port, process
            return buf[1..].chunks_exact(ROW).take(buf[0] as usize).find(|r| u16::from_be(r[2] as u16) == port).map(|r| r[5]);
        }
    }
    None
}

/// Whether this process may be this program, running once more. Also when that cannot be found out.
pub fn may_be_us(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject};
    // SAFETY: plain calls on a handle that is checked and closed once; `path` has `len` characters
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return io::Error::last_os_error().raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32);
        }
        // Its id stays taken while someone still holds a handle
        let ended = WaitForSingleObject(h, 0) == WAIT_OBJECT_0;
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let known = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        !ended && (!known || super::named_like_us(Path::new(&String::from_utf16_lossy(&path[..len as usize]))))
    }
}

/// Ends a process if `may` agrees to its program: `ask` asks it to end, and it is killed when it
/// does not.
pub fn stop(pid: u32, may: impl Fn(&Path) -> bool, ask: impl FnOnce()) {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject};
    // SAFETY: plain calls on a handle that is checked and closed once; `path` has `len` characters
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return;
        }
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let known = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len) != 0;
        let path = PathBuf::from(String::from_utf16_lossy(&path[..if known { len as usize } else { 0 }]));
        if may(&path) {
            ask();
            if WaitForSingleObject(h, 3000) != WAIT_OBJECT_0 {
                TerminateProcess(h, 1);
                WaitForSingleObject(h, 1000);
            }
        }
        CloseHandle(h);
    }
}

/// A file's last change as `2026-01-31 09:05`, empty when unknown.
pub fn changed(file: &Path) -> String {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let Ok(m) = std::fs::metadata(file) else { return String::new() };
    let t = m.last_write_time();
    let t = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all pointers are to live values; null means the current time zone
    let ok = unsafe { FileTimeToSystemTime(&t, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) != 0 };
    if ok { format!("{:04}-{:02}-{:02} {:02}:{:02}", here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute) } else { String::new() }
}

/// Command line that runs `remote` on the phone, with a terminal.
fn console_line(adb: &Path, serial: &str, remote: &str) -> io::Result<String> {
    let adb = adb.display().to_string();
    if [adb.as_str(), serial, remote].iter().any(|s| s.contains(['"', '\0', '\r', '\n']) || s.ends_with('\\')) {
        return Err(bad_name());
    }
    Ok(format!("\"{adb}\" -s \"{serial}\" shell -t \"{remote}\""))
}

/// Opens a console window running `remote` on the phone. adb runs in it directly, without cmd or
/// PowerShell in between.
pub fn open_console(adb: &Path, serial: &str, title: &str, remote: &str) -> io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let mut line = wide(&console_line(adb, serial, remote)?);
    let mut title = wide(title);
    // std's Command would hand over our own console, if we have one, instead of the new one
    let info = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpTitle: title.as_mut_ptr(), ..Default::default() };
    let mut p = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is null or to a zero-ended buffer or struct that outlives the call
    unsafe {
        if CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NEW_CONSOLE, std::ptr::null(), std::ptr::null(), &info, &mut p) == 0 {
            return Err(io::Error::last_os_error());
        }
        CloseHandle(p.hThread);
        CloseHandle(p.hProcess);
    }
    Ok(())
}

/// Windows title bar in the app's theme. winit's own theme command did not always repaint the
/// caption, so set the DWM attribute on the app's top-level windows directly and redraw the frame.
/// Cheap when nothing changed: call it every frame.
pub fn sync_titlebar(ctx: &egui::Context, dark: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    static LAST: AtomicU8 = AtomicU8::new(2);
    // winit may set its own theme while the window is first shown, so apply again a few times early on
    // (by time, not by frames: an idle window hardly draws any)
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static STEP: AtomicU8 = AtomicU8::new(0);
    let step = (START.get_or_init(std::time::Instant::now).elapsed().as_millis() / 250).min(12) as u8;
    let early = STEP.swap(step, Ordering::Relaxed) != step;
    if step < 12 {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let want = dark as u8;
    if LAST.load(Ordering::Relaxed) == want && !early {
        return;
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                let v: i32 = lp as i32;
                DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &v as *const i32 as *const _, 4);
                // Windows 11: paint the caption in the app's own chrome colour (ignored on Windows 10)
                let t = crate::theme::tokens(v != 0);
                let bgr = |c: egui::Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
                let (cap, txt) = (bgr(t.chrome), bgr(t.text));
                DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR as u32, &cap as *const u32 as *const _, 4);
                DwmSetWindowAttribute(h, DWMWA_TEXT_COLOR as u32, &txt as *const u32 as *const _, 4);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                use windows_sys::Win32::Graphics::Gdi::{RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow};
                RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
            }
            1
        }
    }
    let mut found = 0u32;
    unsafe extern "system" fn count(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                *(lp as *mut u32) += 1;
            }
            1
        }
    }
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(count), &mut found as *mut u32 as LPARAM);
        if found == 0 {
            return; // window not shown yet: try again next frame
        }
        EnumThreadWindows(GetCurrentThreadId(), Some(each), want as LPARAM);
    }
    LAST.store(want, Ordering::Relaxed);
}

/// The memory of this PC in bytes.
pub fn memory() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 { 0 } else { m.ullTotalPhys }
}

/// Makes `dir/name` lead to the folder `to`, a path from `dir`. A junction: a real link would need
/// administrator rights. Neither may have characters that mean something to cmd.
pub fn link_dir(dir: &Path, name: &str, to: &str) -> io::Result<()> {
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b".\\".contains(&b));
    // cmd does not start in a network folder but in that of Windows
    let network = matches!(dir.components().next(), Some(std::path::Component::Prefix(p)) if !matches!(p.kind(), std::path::Prefix::Disk(_)));
    if !plain(name) || !plain(to) || network {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mut c = Command::new("cmd.exe");
    let out = no_window(c.args(["/d", "/c", "mklink", "/J", name, to]).current_dir(dir)).output()?;
    // It also succeeds when the folder is not there
    if out.status.success() && dir.join(name).is_dir() { Ok(()) } else { Err(io::ErrorKind::Unsupported.into()) }
}

/// Removes such a link and nothing it leads to.
pub fn unlink_dir(link: &Path) -> io::Result<()> {
    std::fs::remove_dir(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_can_leave_its_quotes() {
        assert!(console_line(Path::new("adb.exe"), "a\" & calc \"", "sh").is_err());
        assert_eq!(console_line(Path::new(r"C:\a b\adb.exe"), "S", "cd /; exec sh").unwrap(), r#""C:\a b\adb.exe" -s "S" shell -t "cd /; exec sh""#);
    }

    #[test]
    fn jadx_names() {
        assert!(is_jadx("jadx-gui-1.5.5.exe") && is_jadx("jadx-gui.bat"));
        assert!(!is_jadx("jadx.bat") && !is_jadx("jadx-gui"));
    }
}
