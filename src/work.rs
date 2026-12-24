//! What the workspace of one app can do: decompile, install, remove, and open a console in the
//! app's folders on the phone. Names and paths come from the phone and end up in shell commands,
//! so they are checked first and never pass through cmd or PowerShell.

use crate::adb::{self, App};
use crate::export;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// A way to reach an app's private data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// adb itself runs as root
    Adbd,
    /// `su` of emulators and userdebug builds
    Su,
    /// `su -c` of a rooted phone
    SuC,
    /// The app is debuggable
    RunAs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub user: u32,
    /// `None`: the phone does not let us in
    pub how: Option<How>,
}

fn valid_package(p: &str) -> bool {
    p.starts_with(|c: char| c.is_ascii_alphabetic()) && p.chars().all(|c| c.is_ascii_alphanumeric() || "._".contains(c))
}

/// Safe in a shell command without quotes.
fn valid_path(p: &str) -> bool {
    p.starts_with('/') && p.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+=~@".contains(c))
}

fn bad_name() -> io::Error {
    io::Error::other("폰이 알려 준 이름이나 경로에 허용하지 않는 문자가 있어 실행하지 않았습니다.")
}

/// Where the current user's copy of the app keeps its data.
pub fn data_dir(user: u32, package: &str) -> String {
    if user == 0 { format!("/data/data/{package}") } else { format!("/data/user/{user}/{package}") }
}

/// The folder an app's APK is in.
pub fn app_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("/", |(d, _)| if d.is_empty() { "/" } else { d })
}

/// Finds out how to reach the app's data. A rooted phone may ask its owner first.
pub fn access(serial: &str, package: &str) -> io::Result<Access> {
    if !valid_package(package) {
        return Err(bad_name());
    }
    let user = adb::current_user(serial)?;
    let id = |cmd: &str| adb::shell(serial, cmd).ok().and_then(|s| s.trim().parse::<u32>().ok());
    let how = if id("id -u") == Some(0) {
        Some(How::Adbd)
    } else if id("su 0 id -u 2>/dev/null") == Some(0) {
        Some(How::Su)
    } else if id("su -c 'id -u' 2>/dev/null") == Some(0) {
        Some(How::SuC)
    } else {
        id(&format!("run-as {package} --user {user} id -u 2>/dev/null")).map(|_| How::RunAs)
    };
    Ok(Access { user, how })
}

/// Phone command for a shell in the app's data folder.
pub fn data_command(a: &Access, package: &str) -> io::Result<String> {
    if !valid_package(package) {
        return Err(bad_name());
    }
    let dir = data_dir(a.user, package);
    Ok(match a.how {
        Some(How::Adbd) => format!("cd {dir}; exec sh"),
        Some(How::Su) => format!("su 0 sh -c 'cd {dir}; exec sh'"),
        Some(How::SuC) => format!("su -c 'cd {dir}; exec sh'"),
        // Starts in the data folder by itself
        Some(How::RunAs) => format!("run-as {package} --user {} sh", a.user),
        None => return Err(io::Error::other("이 폰에서는 앱 데이터에 접근할 수 없습니다.")),
    })
}

/// Phone command for a shell in the folder of the app's APK.
pub fn app_command(path: &str) -> io::Result<String> {
    let dir = app_dir(path);
    if valid_path(dir) { Ok(format!("cd {dir}; exec sh")) } else { Err(bad_name()) }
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
pub fn open_console(serial: &str, title: &str, remote: &str) -> io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    let adb = adb::find_adb().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "adb.exe를 찾지 못했습니다."))?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let mut line = wide(&console_line(&adb, serial, remote)?);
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

/// The jadx-gui the user chose while it is there, else one next to this program, on PATH, or
/// installed with winget.
pub fn find_jadx(chosen: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = chosen.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        dirs.extend([d.join("jadx"), d.join(r"jadx\bin"), d]);
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        let all = std::fs::read_dir(PathBuf::from(d).join(r"Microsoft\WinGet\Packages"));
        dirs.extend(all.into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("Skylot.jadx")).map(|e| e.path()));
    }
    dirs.iter().filter(|d| d.is_absolute()).find_map(|d| {
        // The file name has the version in it
        std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).find(|p| is_jadx(p) && p.is_file())
    })
}

pub fn is_jadx(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    n.starts_with("jadx-gui") && (n.ends_with(".exe") || n.ends_with(".bat"))
}

pub fn open_jadx(jadx: &Path, apk: &Path) -> io::Result<()> {
    // jadx may outlive this program: working in our folder, it would keep that from being deleted.
    // Only a .bat would show a console.
    let dir = jadx.parent().unwrap_or(jadx);
    // What it leaves goes into our folder, to be deleted with it
    let cache = crate::settings::dir().join("jadx-cache");
    std::fs::create_dir_all(&cache)?;
    Command::new(jadx).arg(apk).current_dir(dir).env("JADX_CACHE_DIR", &cache).env("TMP", &cache).env("TEMP", &cache).creation_flags(export::CREATE_NO_WINDOW).spawn()?;
    Ok(())
}

/// Whether an install failed because the installed app has another signature.
pub fn other_signature(error: &str) -> bool {
    error.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE")
}

/// Installs one APK, or the parts of a split one, for the phone's current user. Data is kept.
pub fn install(serial: &str, files: &[PathBuf], cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<String> {
    // Also makes sure the adb server runs, so the adb below does not have to start it
    let user = adb::current_user(serial)?;
    let adb = adb::find_adb().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "adb.exe를 찾지 못했습니다."))?;
    let work = export::work_folder()?;
    step(format!("APK {}개 설치 중", files.len()));
    let mut c = Command::new(adb);
    c.args(["-s", serial, if files.len() == 1 { "install" } else { "install-multiple" }, "-r", "-t", "--user", &user.to_string()]).args(files);
    let (ok, text) = export::run_logged(&mut c, &work.path().join("log.txt"), cancel)?;
    if ok && text.contains("Success") { Ok("설치했습니다.".to_string()) } else { Err(io::Error::other(explain(&text))) }
}

/// The likely reason in words, then what the phone said.
fn explain(text: &str) -> String {
    let why = [
        ("INSTALL_FAILED_UPDATE_INCOMPATIBLE", "설치된 앱과 서명이 다릅니다. 덮어쓰려면 먼저 앱을 삭제해야 하며, 삭제하면 앱 데이터도 사라집니다."),
        ("INSTALL_FAILED_VERSION_DOWNGRADE", "설치된 앱보다 낮은 버전입니다."),
        ("INSTALL_FAILED_MISSING_SPLIT", "split APK의 일부만 골랐습니다. base.apk와 나머지를 모두 함께 선택하세요."),
        ("INSTALL_FAILED_NO_MATCHING_ABIS", "이 기기의 CPU를 지원하지 않는 APK입니다."),
        ("INSTALL_FAILED_OLDER_SDK", "이 기기의 Android 버전이 너무 낮습니다."),
        ("INSTALL_FAILED_INSUFFICIENT_STORAGE", "기기의 저장 공간이 부족합니다."),
        ("INSTALL_PARSE_FAILED_NO_CERTIFICATES", "서명이 없는 APK입니다."),
        ("DELETE_FAILED_DEVICE_POLICY_MANAGER", "기기 관리자로 등록된 앱이라 삭제할 수 없습니다."),
        ("DELETE_FAILED_INTERNAL_ERROR", "이 앱은 삭제할 수 없습니다."),
    ];
    let raw = text.trim();
    match why.iter().find(|(k, _)| raw.contains(k)) {
        Some((_, w)) => format!("{w}\n\n{raw}"),
        None if raw.is_empty() => "폰이 결과를 알려 주지 않았습니다.".to_string(),
        None => raw.to_string(),
    }
}

/// Removes an app, a system app only for the current user (its APK cannot be deleted).
pub fn remove(serial: &str, app: &App) -> io::Result<String> {
    if !valid_package(&app.package) {
        return Err(bad_name());
    }
    let user = if app.system { format!("--user {} ", adb::current_user(serial)?) } else { String::new() };
    let out = adb::shell(serial, &format!("pm uninstall {user}{}", app.package))?;
    if out.contains("Success") { Ok(format!("삭제했습니다: {}", app.package)) } else { Err(io::Error::other(explain(&out))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{Kind, Request};
    use crate::project;

    #[test]
    fn commands() {
        let a = |user, how| Access { user, how };
        let run = |user, how| data_command(&a(user, Some(how)), "com.x").unwrap();
        assert_eq!(run(10, How::Su), "su 0 sh -c 'cd /data/user/10/com.x; exec sh'");
        assert_eq!(run(0, How::SuC), "su -c 'cd /data/data/com.x; exec sh'");
        assert_eq!(run(0, How::RunAs), "run-as com.x --user 0 sh");
        assert!(data_command(&a(0, None), "com.x").is_err());
        assert_eq!(app_command("/data/app/~~a-_==/com.x-b==/base.apk").unwrap(), "cd /data/app/~~a-_==/com.x-b==; exec sh");
        assert!(app_command("/apex/com.a@340821000/A.apk").is_ok());
    }

    #[test]
    fn nothing_from_the_phone_can_add_a_command() {
        for bad in ["", "-x", "a;reboot", "a b", "a'b", "a\"b", "a$(id)", "a`id`", "a|b", "a&b", "a\nb", "../x"] {
            assert!(data_command(&Access { user: 0, how: Some(How::Su) }, bad).is_err(), "{bad}");
            assert!(app_command(&format!("/data/{bad};/base.apk")).is_err(), "{bad}");
        }
        assert!(console_line(Path::new("adb.exe"), "a\" & calc \"", "sh").is_err());
        assert_eq!(console_line(Path::new(r"C:\a b\adb.exe"), "S", "cd /; exec sh").unwrap(), r#""C:\a b\adb.exe" -s "S" shell -t "cd /; exec sh""#);
    }

    #[test]
    fn install_errors_are_explained() {
        let t = explain("adb: failed to install x.apk: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures]");
        assert!(t.contains("서명이 다릅니다") && t.contains("signatures"));
        assert_eq!(explain("odd\n"), "odd");
    }

    #[test]
    fn jadx_names() {
        assert!(is_jadx(Path::new("jadx-gui-1.5.5.exe")) && is_jadx(Path::new("jadx-gui.bat")));
        assert!(!is_jadx(Path::new("jadx.bat")) && !is_jadx(Path::new("jadx-gui")));
    }

    /// Installs, copies, merges and REMOVES an app on a real phone: RAPPS_SERIAL, RAPPS_PACKAGE,
    /// RAPPS_APKS (its files, separated by ;) and RAPPS_OUT. Refuses if it is already installed.
    #[test]
    #[ignore]
    fn round_trip() {
        let v = |k: &str| std::env::var(k).expect(k);
        let (serial, package, out) = (v("RAPPS_SERIAL"), v("RAPPS_PACKAGE"), PathBuf::from(v("RAPPS_OUT")));
        let files: Vec<PathBuf> = v("RAPPS_APKS").split(';').map(PathBuf::from).collect();
        let find = || adb::list_apps(&serial).unwrap().into_iter().find(|a| a.package == package);
        assert!(find().is_none(), "already installed: not touching it");
        let go = AtomicBool::new(false);
        println!("{}", install(&serial, &files, &go, &|_| {}).unwrap());
        let app = find().expect("installed");
        println!("{app:?}\n{:?}", access(&serial, &package).unwrap());
        assert_eq!(adb::apk_paths(&serial, &package).unwrap().len(), files.len());
        let r = Request { kind: Kind::Single, serial: serial.clone(), package: package.clone(), version: app.version_code.clone() };
        let merged = out.join("merged.apk");
        println!("{}", export::run(&r, &merged, &out.join("keys"), &go, &|_| {}).unwrap().note);
        if files.len() > 1 {
            let e = install(&serial, std::slice::from_ref(&merged), &go, &|_| {}).unwrap_err().to_string();
            assert!(e.contains("서명이 다릅니다"), "{e}");
        }
        // Decompile both ways, edit (RAPPS_EDIT is `old=new`) and compile
        let edit = std::env::var("RAPPS_EDIT").ok();
        let mut built = Vec::new();
        for resources in [true, false] {
            let p = project::create(&r, &out.join("projects"), resources, &go, &|_| {}).unwrap();
            assert_eq!(project::list(&out.join("projects"), &package)[0], p);
            assert!(p.whole().unwrap().is_file());
            if let Some((old, new)) = edit.as_ref().and_then(|e| e.split_once('=')) {
                replace_in(&p.src(), old, new);
            }
            built.push(project::build(&p, &out.join("keys"), &go, &|_| {}).unwrap());
            assert!(!p.dir.join("apkeditor.jar").exists() && !p.dir.join("build.part").exists());
        }
        let e = install(&serial, &built[..1], &go, &|_| {}).unwrap_err().to_string();
        assert!(other_signature(&e), "{e}");
        println!("{}", remove(&serial, &app).unwrap());
        assert!(find().is_none());
        // The second one replaces the first: same key
        for apk in &built {
            println!("{} {}", apk.display(), install(&serial, std::slice::from_ref(apk), &go, &|_| {}).unwrap());
            if let Ok(start) = std::env::var("RAPPS_START") {
                adb::shell(&serial, &format!("am start -W -n {start}")).unwrap();
                println!("{}", adb::shell(&serial, "logcat -d -t 2000 -s RAPPSTEST").unwrap().lines().last().unwrap_or(""));
            }
        }
        println!("{}", remove(&serial, &find().unwrap()).unwrap());
        println!("{}", install(&serial, &[merged], &go, &|_| {}).unwrap());
        println!("{}", remove(&serial, &find().expect("the merged APK installs")).unwrap());
        assert!(find().is_none());
    }

    fn replace_in(dir: &Path, old: &str, new: &str) {
        for p in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if p.is_dir() {
                replace_in(&p, old, new);
            } else if let Some(s) = std::fs::read_to_string(&p).ok().filter(|s| s.contains(old)) {
                std::fs::write(&p, s.replace(old, new)).unwrap();
            }
        }
    }
}
