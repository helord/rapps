//! What only macOS does this way.

use crate::work::bad_name;
use std::ffi::{CString, OsStr};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const ADB: &str = "adb";
pub const JAVA: &str = "java";
/// Which files are jadx-gui, in words
pub const JADX_FILE: &str = "이름이 jadx-gui인";
pub const NO_JADX: &str = "디컴파일한 코드를 보려면 jadx가 필요합니다. 터미널에서 아래 명령으로 설치한 뒤 다시 시도하세요.";
/// Installs jadx
pub const JADX_INSTALL: Option<&str> = Some("brew install jadx");
pub const SEARCH_HINT: &str = "앱 이름, 패키지 검색 (Cmd+F)";
pub const REFRESH_HINT: &str = "새로 고침 (Cmd+R)";
pub const REFRESH_KEY: &str = "Cmd+R";
pub const NEW_LINE: &str = "\n";

/// San Francisco and Apple SD Gothic Neo, as in other Mac apps. Read from the system, never shipped.
pub const SYSTEM_FONTS_FIRST: bool = true;
/// The first of each that is there is used
pub const LATIN_FONTS: &[&str] = &["SFNS.ttf"];
pub const KOREAN_FONTS: &[&str] = &["AppleSDGothicNeo.ttc"];
pub const MONO_FONTS: &[&str] = &["Menlo.ttc", "Monaco.ttf"];

pub fn fonts() -> PathBuf {
    PathBuf::from("/System/Library/Fonts")
}

/// A font of the system, for as long as this program runs. Not read into memory, of which all of them
/// would take 62 MB: the pages that are used come from the file.
pub fn font(file: &Path) -> Option<egui::FontData> {
    let f = std::fs::File::open(file).ok()?;
    let len = usize::try_from(f.metadata().ok()?.len()).ok().filter(|n| *n > 0)?;
    // SAFETY: a new mapping of an open file with this length, checked below and never unmapped. The
    // files in /System cannot be changed while macOS runs.
    let data = unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
        if p == libc::MAP_FAILED {
            return std::fs::read(file).ok().map(egui::FontData::from_owned);
        }
        std::slice::from_raw_parts(p.cast::<u8>(), len)
    };
    Some(egui::FontData::from_static(data))
}

pub fn refresh_pressed(i: &egui::InputState) -> bool {
    i.key_pressed(egui::Key::F5) || (i.modifiers.command && i.key_pressed(egui::Key::R))
}

fn user_home() -> Option<PathBuf> {
    std::env::home_dir().filter(|d| d.is_absolute())
}

/// The `.app` folder this program runs from, if it does.
pub fn bundle() -> Option<PathBuf> {
    bundle_of(&std::env::current_exe().ok()?)
}

fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let contents = exe.parent().filter(|d| d.ends_with("Contents/MacOS"))?.parent()?;
    contents.parent().filter(|b| b.extension() == Some(OsStr::new("app"))).map(Path::to_path_buf)
}

/// Where a Mac app keeps its files.
pub fn app_data() -> Option<PathBuf> {
    Some(user_home()?.join("Library/Application Support/rapps"))
}

/// Where else adb may be. Started from the Finder, a program gets none of the shell's PATH.
pub fn adb_dirs() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")];
    v.extend(user_home().map(|h| h.join("Library/Android/sdk/platform-tools")));
    v
}

/// Where else java may be.
pub fn java_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    // The JDK macOS would choose; fails when there is none
    if let Ok(o) = Command::new("/usr/libexec/java_home").stdin(Stdio::null()).stderr(Stdio::null()).output() {
        let home = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if o.status.success() && !home.is_empty() {
            v.push(PathBuf::from(home).join("bin"));
        }
    }
    v.extend(["/opt/homebrew/opt/openjdk/bin", "/usr/local/opt/openjdk/bin", "/Applications/Android Studio.app/Contents/jbr/Contents/Home/bin"].map(PathBuf::from));
    v
}

/// macOS comes with a /usr/bin/java that only asks to install Java.
pub fn real_java(dir: &Path) -> bool {
    dir != Path::new("/usr/bin")
}

/// Where else jadx-gui may be: installed with Homebrew.
pub fn jadx_dirs() -> Vec<PathBuf> {
    vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()]
}

/// `name` is in lower case.
pub fn is_jadx(name: &str) -> bool {
    name == "jadx-gui"
}

/// The file has no extension to filter by.
pub fn jadx_filter(d: rfd::FileDialog) -> rfd::FileDialog {
    d
}

/// jadx-gui is a script that needs JAVA_HOME or java on PATH. Not our own small Java: jadx needs
/// more of it than APKEditor.
pub fn jadx_java(c: &mut Command) {
    let java = crate::export::installed_java().and_then(|j| j.canonicalize().ok());
    if let Some(home) = java.as_deref().and_then(Path::parent).and_then(Path::parent) {
        c.env("JAVA_HOME", home);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
}

/// Nothing to hide: programs get no console here.
pub fn no_window(c: &mut Command) -> &mut Command {
    c
}

pub fn set_temp(c: &mut Command, dir: &Path) {
    c.env("TMPDIR", dir);
}

/// Runs `open`, waiting for it so that it does not stay behind as a zombie.
fn open(what: &Path) -> io::Result<()> {
    let st = Command::new("/usr/bin/open").arg(what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if st.success() { Ok(()) } else { Err(io::Error::other(format!("열지 못했습니다: {}", what.display()))) }
}

pub fn open_folder(dir: &Path) {
    let _ = open(dir);
}

/// Id of the process listening on a local TCP port.
pub fn listener(port: u16) -> Option<u32> {
    let o = Command::new("/usr/sbin/lsof").args(["-nP", "-t", "-sTCP:LISTEN", &format!("-iTCP:{port}")]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().next()?.trim().parse().ok()
}

fn program_of(pid: i32) -> Option<PathBuf> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` has as many writable bytes as the call is told
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| PathBuf::from(OsStr::from_bytes(&buf[..n as usize])))
}

/// Whether this process may be this program, running once more. Also when that cannot be found out.
pub fn may_be_us(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    match program_of(pid) {
        Some(p) => super::named_like_us(&p),
        None => {
            // SAFETY: signal 0 only asks whether it is there
            let there = unsafe { libc::kill(pid, 0) };
            there == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
        }
    }
}

/// Ends a process if `may` agrees to its program: `ask` asks it to end, and it is killed when it
/// does not.
pub fn stop(pid: u32, may: impl Fn(&Path) -> bool, ask: impl FnOnce()) {
    let Ok(pid) = i32::try_from(pid) else { return };
    // Looked up again each time: the id may go to another program
    let there = || program_of(pid).is_some_and(|p| may(&p));
    if !there() {
        return;
    }
    ask();
    for (signal, wait) in [(libc::SIGTERM, 3000), (libc::SIGKILL, 1000)] {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(wait) {
            if !there() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: a plain call
        unsafe { libc::kill(pid, signal) };
    }
}

/// A file's last change as `2026-01-31 09:05`, empty when unknown.
pub fn changed(file: &Path) -> String {
    let Ok(m) = std::fs::metadata(file) else { return String::new() };
    let t: libc::time_t = m.mtime();
    // SAFETY: `tm` is made of numbers and a pointer that may be null; both pointers are to live values
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return String::new();
        }
        tm
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

/// `s` as one word of a shell command, whatever is in it.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Script that runs `remote` on the phone, with a terminal, and removes itself first.
fn console_script(adb: &Path, serial: &str, title: &str, remote: &str) -> io::Result<String> {
    let adb = adb.to_str().ok_or_else(bad_name)?;
    if [adb, serial, title, remote].iter().any(|s| s.contains(char::is_control)) {
        return Err(bad_name());
    }
    Ok(format!("#!/bin/sh\nrm -f -- \"$0\"\nrmdir -- \"${{0%/*}}\"\ncd /\nprintf '\\033]0;%s\\007' {}\nclear\nexec {} -s {} shell -t {}\n", quote(title), quote(adb), quote(serial), quote(remote)))
}

/// Opens a console window running `remote` on the phone. A `.command` file opens in the user's
/// terminal program; telling Terminal directly would need a permission.
pub fn open_console(adb: &Path, serial: &str, title: &str, remote: &str) -> io::Result<()> {
    let text = console_script(adb, serial, title, remote)?;
    let name = CString::new(std::env::temp_dir().join("rapps-XXXXXX").as_os_str().as_bytes())?;
    let mut name = name.into_bytes_with_nul();
    // SAFETY: `name` is writable and zero-ended
    if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    name.pop();
    let dir = PathBuf::from(OsStr::from_bytes(&name));
    let file = dir.join("rapps.command");
    let r = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&file).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|_| open(&file));
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    r
}

/// winit's own theme command is enough here.
pub fn sync_titlebar(_ctx: &egui::Context, _dark: bool) {}

/// The memory of this Mac in bytes.
pub fn memory() -> u64 {
    let (mut n, mut len) = (0u64, size_of::<u64>());
    let r = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut n).cast(), &mut len, std::ptr::null_mut(), 0) };
    if r == 0 { n } else { 0 }
}

/// Makes `dir/name` lead to the folder `to`, a path from `dir`.
pub fn link_dir(dir: &Path, name: &str, to: &str) -> io::Result<()> {
    std::os::unix::fs::symlink(to, dir.join(name))
}

/// Removes such a link and nothing it leads to.
pub fn unlink_dir(link: &Path) -> io::Result<()> {
    std::fs::remove_file(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_can_leave_its_quotes() {
        let odd = r#"a'b"c$(id)`id`;\ &"#;
        let out = Command::new("/bin/sh").arg("-c").arg(format!("printf %s {}", quote(odd))).output().unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), odd);
        assert!(console_script(Path::new("/x/adb"), "S\nreboot", "t", "sh").is_err());
        let s = console_script(Path::new("/a b/adb"), "S", "t", "su -c 'cd /; exec sh'").unwrap();
        assert!(s.ends_with(&format!("exec '/a b/adb' -s 'S' shell -t {}\n", quote("su -c 'cd /; exec sh'"))), "{s}");
    }

    #[test]
    fn fonts_are_whole() {
        for f in [LATIN_FONTS, KOREAN_FONTS, MONO_FONTS].map(|all| all.iter().map(|f| fonts().join(f)).find(|f| f.is_file()).unwrap()) {
            let data = font(&f).unwrap();
            assert!((*data.font).as_ref() == std::fs::read(&f).unwrap().as_slice(), "{}", f.display());
        }
        assert!(font(Path::new("/System/Library/Fonts/none")).is_none());
    }

    #[test]
    fn jadx_names() {
        assert!(is_jadx("jadx-gui"));
        assert!(!is_jadx("jadx") && !is_jadx("jadx-gui-1.5.5.jar") && !is_jadx("jadx-gui.bat"));
    }

    #[test]
    fn bundles() {
        assert_eq!(bundle_of(Path::new("/Applications/rapps.app/Contents/MacOS/rapps")), Some("/Applications/rapps.app".into()));
        assert_eq!(bundle_of(Path::new("/x/target/debug/rapps")), None);
    }

    #[test]
    fn stops_only_what_it_may() {
        let mut c = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        stop(c.id(), |_| false, || panic!("not asked"));
        assert!(c.try_wait().unwrap().is_none());
        // Reaped at once, as a server that is not our child would be
        let id = c.id();
        let t = std::thread::spawn(move || c.wait().unwrap());
        stop(id, |p| p.ends_with("sleep"), || {});
        assert!(!t.join().unwrap().success());
    }
}
