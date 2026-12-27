//! Copies an app's APK files from the phone, as they are or merged into one signed APK.
//! Merging is done by APKEditor (Apache-2.0), which is built into this program and needs Java.

use crate::{adb, os, settings, sign};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

pub static APKEDITOR: &[u8] = include_bytes!("../assets/APKEditor-1.4.9.jar");
/// Classes that name the smali files faster on Windows, see assets/names
static NAMES: &[u8] = include_bytes!("../assets/APKEditor-1.4.9-names.jar");
/// A class that writes the resource table in one go, see assets/names
static WRITE: &[u8] = include_bytes!("../assets/APKEditor-1.4.9-write.jar");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Original,
    Single,
}

/// What to export, fixed when the menu item is clicked.
#[derive(Clone, Debug)]
pub struct Request {
    pub kind: Kind,
    pub serial: String,
    pub package: String,
    pub version: Option<String>,
}

impl Request {
    /// File name without extension.
    pub fn stem(&self) -> String {
        stem(&self.package, self.version.as_deref())
    }
}

/// Name for what is made from this version of an app.
pub fn stem(package: &str, version: Option<&str>) -> String {
    let p = safe_name(package);
    match version {
        Some(v) => format!("{p}-{}", safe_name(v)),
        None => p,
    }
}

#[derive(Debug)]
pub struct Done {
    pub path: PathBuf,
    pub note: String,
}

/// Names come from the phone: keep only what is harmless in a file name.
pub fn safe_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let s = s.trim_matches('.');
    if s.is_empty() { "app".to_string() } else { s.to_string() }
}

/// Removes a folder of ours when dropped, unless it was kept.
pub struct Folder(Option<PathBuf>);

impl Folder {
    pub fn path(&self) -> &Path {
        self.0.as_deref().unwrap()
    }
    pub fn keep(mut self) -> PathBuf {
        self.0.take().unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// Creates `dir/name`, or `dir/name (2)` and so on: never touches what is already there.
pub fn new_folder(dir: &Path, name: &str) -> io::Result<Folder> {
    for n in 1..1000 {
        let p = dir.join(if n == 1 { name.to_string() } else { format!("{name} ({n})") });
        match std::fs::create_dir(&p) {
            Ok(()) => return Ok(Folder(Some(p))),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("같은 이름의 폴더가 너무 많습니다."))
}

pub fn work_folder() -> io::Result<Folder> {
    static N: AtomicU32 = AtomicU32::new(0);
    let root = settings::home().join("temp");
    std::fs::create_dir_all(&root)?;
    new_folder(&root, &format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// Work folders in `root` that a program which was ended by force left behind. Not those of one that
/// is running, nor new ones: on a shared folder it may run on another PC.
pub fn leftovers(root: &Path, age: Duration, running: impl Fn(u32) -> bool) -> Vec<PathBuf> {
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t >= age);
    let left = |e: &std::fs::DirEntry| {
        let name = e.file_name();
        let Some((pid, n)) = name.to_str().and_then(|n| n.split_once('-')) else { return false };
        e.file_type().is_ok_and(|t| t.is_dir()) && n.starts_with(|c: char| c.is_ascii_digit()) && pid.parse().is_ok_and(|p| !running(p)) && old(e)
    };
    std::fs::read_dir(root).into_iter().flatten().flatten().filter(left).map(|e| e.path()).collect()
}

/// Deletes such folders, away from the window. To be called before this program makes its first.
pub fn sweep() {
    let all = leftovers(&settings::home().join("temp"), Duration::from_secs(24 * 60 * 60), |pid| pid != std::process::id() && os::may_be_us(pid));
    if !all.is_empty() {
        std::thread::spawn(move || all.iter().for_each(|d| drop(std::fs::remove_dir_all(d))));
    }
}

pub fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) { Err(io::Error::new(io::ErrorKind::Interrupted, "취소했습니다.")) } else { Ok(()) }
}

/// java in a `jre` folder next to this program, else one installed on this PC.
pub fn find_java() -> Option<PathBuf> {
    Some(settings::program().join("jre").join("bin").join(os::JAVA)).filter(|p| p.is_file()).or_else(installed_java)
}

/// java in JAVA_HOME, PATH, or Android Studio.
pub fn installed_java() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("JAVA_HOME") {
        dirs.push(PathBuf::from(d).join("bin"));
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    dirs.extend(os::java_dirs());
    dirs.into_iter().filter(|d| os::real_java(d)).map(|d| d.join(os::JAVA)).find(|p| p.is_file())
}

/// Copies the app's APK files into `dir`; returns their names.
pub fn pull_all(r: &Request, remote: &[String], dir: &Path, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = Vec::new();
    for (i, path) in remote.iter().enumerate() {
        let name = safe_name(path.rsplit('/').next().unwrap_or(path));
        let to = dir.join(&name);
        if out.contains(&to) {
            return Err(io::Error::other(format!("같은 이름의 APK가 두 개 있습니다: {name}")));
        }
        let mut shown = u64::MAX;
        adb::pull(&r.serial, path, &mut File::create(&to)?, |done, total| {
            let pct = if total == 0 { 0 } else { done * 100 / total };
            if pct != shown {
                shown = pct;
                step(format!("복사 중 {}/{} · {name} {pct}%", i + 1, remote.len()));
            }
            check(cancel)
        })?;
        out.push(to);
    }
    Ok(out)
}

/// Runs the export. `dest` is a folder for `Original` and the file to write for `Single`.
pub fn run(r: &Request, dest: &Path, keys: &Path, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Done> {
    step("APK 위치 확인 중".to_string());
    let remote = adb::apk_paths(&r.serial, &r.package)?;
    if r.kind == Kind::Original {
        let folder = new_folder(dest, &r.stem())?;
        pull_all(r, &remote, folder.path(), cancel, step)?;
        let note = if remote.len() == 1 { "APK 1개를 원본 그대로 저장했습니다.".to_string() } else { format!("APK {}개를 원본 그대로 저장했습니다. 설치할 때는 adb install-multiple로 모두 함께 설치하세요.", remote.len()) };
        return Ok(Done { path: folder.keep(), note });
    }

    let work = work_folder()?;
    let input = work.path().join("in");
    std::fs::create_dir(&input)?;
    if remote.len() == 1 {
        let files = pull_all(r, &remote, &input, cancel, step)?;
        put(&files[0], dest)?;
        return Ok(Done { path: dest.to_path_buf(), note: "원래 APK가 하나인 앱이라 원본 그대로 저장했습니다. 서명도 원본입니다.".to_string() });
    }
    let java = find_java().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "단일 APK로 합치려면 Java가 필요합니다. Java를 설치하거나, 이 프로그램 옆의 jre 폴더에 넣어 주세요. 원본 추출은 Java 없이도 됩니다."))?;
    // Before the long work, so a problem with the key shows at once
    let signer = sign::Signer::load(keys)?;
    pull_all(r, &remote, &input, cancel, step)?;
    step(format!("APK {}개 합치는 중", remote.len()));
    apkeditor(&java, work.path(), &["m", "-clean-meta", "-i", "in", "-o", "out.apk"], cancel, "APK를 합치지 못했습니다.")?;
    check(cancel)?;
    step("서명하는 중".to_string());
    let merged = work.path().join("out.apk");
    sign::sign(&merged, &signer)?;
    put(&merged, dest)?;
    Ok(Done { path: dest.to_path_buf(), note: format!("APK {}개를 하나로 합쳤습니다. 분석용입니다. 서명이 원본과 달라서 금융 앱처럼 무결성을 검사하는 앱은 실행되지 않을 수 있습니다.", remote.len()) })
}

/// Copies next to `dest` first, so a failed copy leaves an existing file alone.
fn put(from: &Path, dest: &Path) -> io::Result<()> {
    let mut part = dest.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    let r = std::fs::copy(from, &part).and_then(|_| std::fs::rename(&part, dest));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

/// Runs APKEditor in the folder `dir`. Without perf data, which Java would leave in %TEMP%. Names in `args` are relative to it, so its path may contain
/// any characters. `fail` starts the message when it does not succeed.
pub fn apkeditor(java: &Path, dir: &Path, args: &[&str], cancel: &AtomicBool, fail: &str) -> io::Result<()> {
    run_apkeditor(java, dir, false, args, cancel, fail)
}

/// The same, with `quick` naming the smali files the faster way. That is only for Windows.
pub fn run_apkeditor(java: &Path, dir: &Path, quick: bool, args: &[&str], cancel: &AtomicBool, fail: &str) -> io::Result<()> {
    let (jar, names, write, log) = (dir.join("apkeditor.jar"), dir.join("names.jar"), dir.join("write.jar"), dir.join("log.txt"));
    let run = || {
        std::fs::write(&jar, APKEDITOR)?;
        std::fs::write(&write, WRITE)?;
        let mut c = Command::new(java);
        c.arg("-XX:-UsePerfData");
        // Of two classes with the same name Java takes the first
        let mut jars = vec!["write.jar", "apkeditor.jar"];
        if quick {
            std::fs::write(&names, NAMES)?;
            jars.insert(0, "names.jar");
        }
        c.args(["-cp", &jars.join(if cfg!(windows) { ";" } else { ":" }), "com.reandroid.apkeditor.Main"]);
        run_logged(c.args(args).current_dir(dir), &log, cancel)
    };
    let r = run();
    let _ = std::fs::remove_file(&jar);
    let _ = std::fs::remove_file(&write);
    if quick {
        let _ = std::fs::remove_file(&names);
    }
    let _ = std::fs::remove_file(&log);
    let (ok, text) = r?;
    if ok { Ok(()) } else { Err(io::Error::other(format!("{fail}\n{}", reason(&text)))) }
}

/// The lines that say what went wrong, without progress and stack trace.
fn reason(text: &str) -> String {
    // Stack traces are indented by a tab; a plain "at file:[line=3]" is what the user needs
    let noise = |l: &str| l.trim().is_empty() || l.contains(" I: [") || l.starts_with('\t');
    let text = text.split_once("ERROR:").map_or(text, |(_, t)| t);
    let mut v: Vec<&str> = Vec::new();
    for l in text.lines().filter(|l| !noise(l)).map(str::trim) {
        if !v.contains(&l) {
            v.push(l);
        }
    }
    v.truncate(8);
    v.join("\n")
}

/// Runs a program without a window, stopping it on `cancel`; returns whether it succeeded and what
/// it printed (kept in the file `log` meanwhile).
pub fn run_logged(c: &mut Command, log: &Path, cancel: &AtomicBool) -> io::Result<(bool, String)> {
    let out = File::create(log)?;
    let err = out.try_clone()?;
    let mut child = os::no_window(c).stdin(Stdio::null()).stdout(out).stderr(err).spawn()?;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if let Err(e) = check(cancel) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    Ok((status.success(), String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_was_left_behind() {
        let w = work_folder().unwrap();
        for n in ["11-0", "11-3 (2)", "22-0", "11", "a-1", "11-x", "mine"] {
            std::fs::create_dir(w.path().join(n)).unwrap();
        }
        std::fs::write(w.path().join("11-9"), "a file").unwrap();
        let find = |age| {
            let mut v: Vec<String> = leftovers(w.path(), age, |pid| pid == 22).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(find(Duration::ZERO), ["11-0", "11-3 (2)"]);
        assert!(find(Duration::from_secs(60)).is_empty(), "new ones may be in use on another PC");
        assert!(leftovers(&w.path().join("none"), Duration::ZERO, |_| false).is_empty());
    }

    #[test]
    fn knows_whether_it_is_running() {
        assert!(os::may_be_us(std::process::id()));
        // Another program, then none at all
        let mut c = if cfg!(windows) { Command::new("ping.exe") } else { Command::new("/bin/sleep") };
        let mut c = os::no_window(&mut c).args(if cfg!(windows) { &["-n", "30", "127.0.0.1"][..] } else { &["30"] }).stdout(Stdio::null()).spawn().unwrap();
        assert!(!os::may_be_us(c.id()));
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(!os::may_be_us(c.id()));
    }

    #[test]
    fn names_from_the_phone_cannot_leave_the_folder() {
        for bad in ["..", "..\\..\\x", "C:evil", "a/b", ""] {
            let s = safe_name(bad);
            assert!(!s.is_empty() && !s.starts_with('.') && !s.contains(['\\', '/', ':']), "{bad} -> {s}");
        }
        assert_eq!(safe_name("split_config.arm64_v8a.apk"), "split_config.arm64_v8a.apk");
    }

    #[test]
    fn reasons_without_the_noise() {
        let log = "00.013 I: [BUILD] Building\n -i = src\nERROR:\njava.io.IOException: bad\nat src\\A.smali:[line=3]\n\tat a.b(C.java:1)\nCaused by: x\nCaused by: x\n\t... 10 more\n";
        assert_eq!(reason(log), "java.io.IOException: bad\nat src\\A.smali:[line=3]\nCaused by: x");
    }

    #[test]
    fn folders_are_never_reused() {
        let w = work_folder().unwrap();
        let a = new_folder(w.path(), "x").unwrap().keep();
        let b = new_folder(w.path(), "x").unwrap();
        assert!(a.ends_with("x") && b.path().ends_with("x (2)"));
        let gone = b.path().to_path_buf();
        drop(b);
        assert!(!gone.exists() && a.exists());
    }

    /// With a real phone: RAPPS_SERIAL, RAPPS_PACKAGE and RAPPS_OUT (a folder), then
    /// `cargo test phone -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn phone() {
        let v = |k: &str| std::env::var(k).expect(k);
        let out = PathBuf::from(v("RAPPS_OUT"));
        for p in v("RAPPS_PACKAGE").split(',') {
            for kind in [Kind::Original, Kind::Single] {
                let r = Request { kind, serial: v("RAPPS_SERIAL"), package: p.to_string(), version: None };
                let dest = if kind == Kind::Original { out.clone() } else { out.join(format!("{p}-merged.apk")) };
                let d = run(&r, &dest, &out.join("keys"), &AtomicBool::new(false), &|_| {}).unwrap();
                println!("{p} {kind:?}: {} | {}", d.path.display(), d.note);
            }
        }
    }
}
