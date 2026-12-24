//! Talks to the adb server (127.0.0.1:5037) over its socket protocol. adb.exe itself is only
//! needed to start that server.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Unauthorized,
    Offline,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: State,
    pub model: Option<String>,
}

impl Device {
    pub fn name(&self) -> &str {
        self.model.as_deref().unwrap_or(&self.serial)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub package: String,
    pub system: bool,
    pub disabled: bool,
    pub version_code: Option<String>,
    pub installer: Option<String>,
    pub path: String,
}

fn port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5037)
}

/// adb.exe on PATH, in the Android SDK, or next to this program. The PC's own adb comes first:
/// two adb versions in use at once keep stopping each other's server.
pub fn find_adb() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    for k in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(d) = std::env::var_os(k) {
            dirs.push(PathBuf::from(d).join("platform-tools"));
        }
    }
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(d).join(r"Android\Sdk\platform-tools"));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        dirs.push(d.join("platform-tools"));
        dirs.push(d);
    }
    dirs.into_iter().map(|d| d.join("adb.exe")).find(|p| p.is_file())
}

struct Server {
    /// The server this program started
    started: Option<u32>,
    /// This program is closing: do not start another
    closing: bool,
}

static SERVER: Mutex<Server> = Mutex::new(Server { started: None, closing: false });

fn start_server() -> io::Result<()> {
    let mut server = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    if server.closing {
        return Err(io::Error::other("프로그램을 닫는 중입니다."));
    }
    let adb = find_adb().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "adb.exe를 찾지 못했습니다. Android Platform Tools를 설치하거나 adb.exe를 이 프로그램과 같은 폴더에 넣어 주세요."))?;
    // Null handles: the server stays running and would keep a pipe open forever
    let mut c = Command::new(&adb);
    // Working in our folder, it would keep that from being deleted
    if let Some(d) = adb.parent().filter(|d| d.is_absolute()) {
        c.current_dir(d);
    }
    // The server writes adb.log there
    let data = crate::settings::dir();
    if std::fs::create_dir_all(&data).is_ok() {
        c.env("TMP", &data).env("TEMP", &data);
    }
    let st = c.arg("start-server").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).status()?;
    if !st.success() {
        return Err(io::Error::other("adb 서버를 시작하지 못했습니다."));
    }
    server.started = listener(port());
    Ok(())
}

/// Id of the process listening on a local TCP port.
fn listener(port: u16) -> Option<u32> {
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

/// Stops the adb server when this program started it or it runs from this program's folder, so
/// that nothing stays running and the folder can be deleted. Another program's server is left alone.
pub fn stop_server() {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject};
    let mut server = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    server.closing = true;
    let Some(pid) = listener(port()) else { return };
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
        let is_adb = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("adb.exe"));
        if is_adb && (server.started == Some(pid) || in_our_folder(&path)) {
            let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port()));
            if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = request(&mut s, "host:kill");
            }
            if WaitForSingleObject(h, 3000) != WAIT_OBJECT_0 {
                TerminateProcess(h, 1);
                WaitForSingleObject(h, 1000);
            }
        }
        CloseHandle(h);
    }
}

fn in_our_folder(path: &std::path::Path) -> bool {
    let ours = std::env::current_exe().ok().and_then(|p| p.parent()?.canonicalize().ok());
    ours.zip(path.canonicalize().ok()).is_some_and(|(d, p)| p.starts_with(d))
}

fn connect() -> io::Result<TcpStream> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port()));
    let s = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).or_else(|_| {
        start_server()?;
        TcpStream::connect_timeout(&addr, Duration::from_secs(3))
    })?;
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    Ok(s)
}

fn read_block(s: &mut impl Read) -> io::Result<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let n = std::str::from_utf8(&len).ok().and_then(|t| usize::from_str_radix(t, 16).ok()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "adb 서버의 응답을 이해할 수 없습니다."))?;
    let mut buf = vec![0; n];
    s.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn request(s: &mut TcpStream, what: &str) -> io::Result<()> {
    s.write_all(format!("{:04x}{what}", what.len()).as_bytes())?;
    let mut st = [0u8; 4];
    s.read_exact(&mut st)?;
    match &st {
        b"OKAY" => Ok(()),
        b"FAIL" => Err(io::Error::other(read_block(s)?)),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "adb 서버의 응답을 이해할 수 없습니다.")),
    }
}

/// Calls `on_change` with the device list now and on every change; returns when the server goes away.
pub fn track(mut on_change: impl FnMut(Vec<Device>)) -> io::Error {
    let mut run = || -> io::Result<()> {
        let mut s = connect()?;
        request(&mut s, "host:track-devices-l")?;
        s.set_read_timeout(None)?;
        loop {
            on_change(parse_devices(&read_block(&mut s)?));
        }
    };
    run().err().unwrap_or_else(|| io::Error::other("adb 연결이 끝났습니다."))
}

pub fn shell(serial: &str, cmd: &str) -> io::Result<String> {
    let mut s = connect()?;
    request(&mut s, &format!("host:transport:{serial}"))?;
    request(&mut s, &format!("shell:{cmd}"))?;
    let mut out = Vec::new();
    s.read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

pub fn current_user(serial: &str) -> io::Result<u32> {
    Ok(shell(serial, "am get-current-user")?.trim().parse().unwrap_or(0))
}

/// Where the phone keeps an app's APK files (more than one for a split app).
pub fn apk_paths(serial: &str, package: &str) -> io::Result<Vec<String>> {
    if !package.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
        return Err(io::Error::other("패키지 이름이 올바르지 않습니다."));
    }
    let out = shell(serial, &format!("pm path --user {} {package}", current_user(serial)?))?;
    let v: Vec<String> = out.lines().filter_map(|l| l.trim().strip_prefix("package:")).map(str::to_string).collect();
    if v.is_empty() {
        let m = out.trim();
        return Err(io::Error::other(if m.is_empty() { "APK 위치를 찾지 못했습니다. 앱이 지워졌을 수 있습니다." } else { m }.to_string()));
    }
    Ok(v)
}

fn sync_send(s: &mut impl Write, id: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let mut m = id.to_vec();
    m.extend_from_slice(&(data.len() as u32).to_le_bytes());
    m.extend_from_slice(data);
    s.write_all(&m)
}

fn read_u32(s: &mut impl Read) -> io::Result<u32> {
    let mut b = [0; 4];
    s.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

/// Copies a file from the phone. `progress` gets the bytes done and the total, and may stop the
/// copy by returning an error.
pub fn pull(serial: &str, path: &str, out: &mut impl Write, mut progress: impl FnMut(u64, u64) -> io::Result<()>) -> io::Result<()> {
    let mut s = connect()?;
    request(&mut s, &format!("host:transport:{serial}"))?;
    request(&mut s, "sync:")?;
    sync_send(&mut s, b"STAT", path.as_bytes())?;
    let mut id = [0; 4];
    s.read_exact(&mut id)?;
    let (mode, total, _time) = (read_u32(&mut s)?, read_u32(&mut s)? as u64, read_u32(&mut s)?);
    if &id != b"STAT" || mode == 0 {
        return Err(io::Error::other(format!("폰에서 파일을 읽을 수 없습니다: {path}")));
    }
    sync_send(&mut s, b"RECV", path.as_bytes())?;
    receive(&mut s, out, total, &mut progress)
}

fn receive(s: &mut impl Read, out: &mut impl Write, total: u64, progress: &mut impl FnMut(u64, u64) -> io::Result<()>) -> io::Result<()> {
    let mut done = 0;
    loop {
        let mut id = [0; 4];
        s.read_exact(&mut id)?;
        let n = read_u32(s)?;
        match &id {
            // The protocol sends at most 64 KB at a time
            b"DATA" | b"FAIL" if n <= 64 * 1024 => {
                let mut buf = vec![0; n as usize];
                s.read_exact(&mut buf)?;
                if &id == b"FAIL" {
                    return Err(io::Error::other(String::from_utf8_lossy(&buf).into_owned()));
                }
                out.write_all(&buf)?;
                done += n as u64;
                progress(done, total)?;
            }
            b"DONE" if done == total => return Ok(()),
            b"DONE" => return Err(io::Error::other("파일이 도중에 끊겼습니다. 다시 시도해 주세요.")),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "adb 서버의 응답을 이해할 수 없습니다.")),
        }
    }
}

/// All packages of the phone's current user, sorted by name.
pub fn list_apps(serial: &str) -> io::Result<Vec<App>> {
    // Naming the user keeps `pm` from failing on profiles the shell may not read (Secure Folder)
    let user = current_user(serial)?;
    let u = format!("--user {user}");
    let mut all = shell(serial, &format!("pm list packages -f -i --show-versioncode {u}"))?;
    if !has_packages(&all) {
        // Android 7 and older do not know --show-versioncode
        all = shell(serial, &format!("pm list packages -f -i {u}"))?;
    }
    if !has_packages(&all) {
        let m = all.trim();
        return Err(io::Error::other(if m.is_empty() { "폰이 앱 목록을 보내지 않았습니다." } else { m }.to_string()));
    }
    let system = shell(serial, &format!("pm list packages -s {u}"))?;
    let disabled = shell(serial, &format!("pm list packages -d {u}"))?;
    Ok(parse_apps(&all, &system, &disabled))
}

fn has_packages(s: &str) -> bool {
    s.lines().any(|l| l.starts_with("package:"))
}

fn parse_devices(s: &str) -> Vec<Device> {
    s.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let serial = it.next()?.to_string();
            let state = match it.next()? {
                "device" => State::Ready,
                "unauthorized" | "authorizing" => State::Unauthorized,
                "offline" | "connecting" => State::Offline,
                o => State::Other(o.to_string()),
            };
            let model = it.find_map(|t| t.strip_prefix("model:")).map(|m| m.replace('_', " "));
            Some(Device { serial, state, model })
        })
        .collect()
}

fn parse_apps(all: &str, system: &str, disabled: &str) -> Vec<App> {
    let names = |s: &str| -> std::collections::HashSet<String> { s.lines().filter_map(|l| l.trim().strip_prefix("package:")).map(str::to_string).collect() };
    let (system, disabled) = (names(system), names(disabled));
    let mut v: Vec<App> = all
        .lines()
        .filter_map(|l| {
            let mut it = l.trim().strip_prefix("package:")?.split_whitespace();
            // The path may contain '=' itself (/data/app/~~x==/name-y==/base.apk=name)
            let (path, package) = it.next()?.rsplit_once('=')?;
            let mut a = App { package: package.to_string(), system: system.contains(package), disabled: disabled.contains(package), version_code: None, installer: None, path: path.to_string() };
            for t in it {
                if let Some(x) = t.strip_prefix("versionCode:") {
                    a.version_code = Some(x.to_string());
                } else if let Some(x) = t.strip_prefix("installer=") {
                    a.installer = (x != "null").then(|| x.to_string());
                }
            }
            Some(a)
        })
        .collect();
    v.sort_by(|a, b| a.package.cmp(&b.package));
    v.dedup_by(|a, b| a.package == b.package);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_who_listens() {
        let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(listener(port), Some(std::process::id()));
        drop(l);
        assert_eq!(listener(port), None);
        assert!(in_our_folder(&std::env::current_exe().unwrap()));
        assert!(!in_our_folder(&PathBuf::from(r"C:\Windows\explorer.exe")));
    }

    #[test]
    fn devices() {
        let d = parse_devices("R3CN30 device product:o1s model:SM_G991N device:o1s transport_id:1\nABC unauthorized transport_id:2\nX offline transport_id:3\n");
        assert_eq!(d.len(), 3);
        assert_eq!((d[0].name(), &d[0].state), ("SM G991N", &State::Ready));
        assert_eq!((d[1].name(), &d[1].state), ("ABC", &State::Unauthorized));
        assert_eq!(d[2].state, State::Offline);
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn apps() {
        let all = "package:/system/app/Z/Z.apk=com.z versionCode:33 installer=null\r\npackage:/data/app/~~a==/com.kakao.talk-b==/base.apk=com.kakao.talk versionCode:2610 installer=com.android.vending\r\n";
        let v = parse_apps(all, "package:com.z\r\n", "package:com.z\r\n");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].package, "com.kakao.talk");
        assert_eq!(v[0].path, "/data/app/~~a==/com.kakao.talk-b==/base.apk");
        assert_eq!(v[0].version_code.as_deref(), Some("2610"));
        assert_eq!(v[0].installer.as_deref(), Some("com.android.vending"));
        assert!(!v[0].system && !v[0].disabled);
        assert!(v[1].system && v[1].disabled && v[1].installer.is_none());
    }

    #[test]
    fn receives_files() {
        let mut out = Vec::new();
        receive(&mut &b"DATA\x03\0\0\0abcDATA\x02\0\0\0deDONE\0\0\0\0"[..], &mut out, 5, &mut |_, _| Ok(())).unwrap();
        assert_eq!(out, b"abcde");
        let run = |b: &[u8], total| receive(&mut &b[..], &mut Vec::new(), total, &mut |_, _| Ok(())).unwrap_err().to_string();
        assert_eq!(run(b"FAIL\x02\0\0\0no", 5), "no");
        assert!(run(b"DATA\x01\0\0\0aDONE\0\0\0\0", 5).contains("끊겼"));
    }

    #[test]
    fn blocks() {
        assert_eq!(read_block(&mut &b"0005hello"[..]).unwrap(), "hello");
        assert!(read_block(&mut &b"zzzz"[..]).is_err());
    }
}
