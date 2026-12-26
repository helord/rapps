//! An app handed over as files: one APK, the parts of a split one, or a bundle of them (.apks,
//! .xapk, .apkm). What the workspace needs to know about it is read here, once.

use crate::adb::{self, App};
use crate::art::{self, Art};
use crate::export::{self, Folder};
use crate::res::{self, Value};
use crate::{sign, work};
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use zip::ZipArchive;

const MANIFEST: &str = "AndroidManifest.xml";
const MAX_MANIFEST: u64 = 16 << 20;

pub struct Apks {
    /// As the phone would list it; `path` is the file that was given
    pub app: App,
    /// The files as they were given
    pub given: Vec<PathBuf>,
    /// The APKs, the base first
    pub parts: Vec<PathBuf>,
    /// What each part is called on a phone
    names: Vec<String>,
    /// See [`mark`]
    pub mark: String,
    /// Signed by rapps, on this PC or another
    pub ours: bool,
    /// What the user should know about it
    pub note: String,
    pub art: Arc<Art>,
    /// What a bundle was unpacked into; deleted with this
    _folder: Option<Folder>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

type Zip = ZipArchive<BufReader<File>>;

fn unzip(p: &Path) -> io::Result<Zip> {
    let bad = |e: &dyn std::fmt::Display| other(format!("APK 파일이 아니거나 읽을 수 없습니다: {}\n\n{e}", name(p)));
    if p.is_dir() {
        return Err(bad(&"폴더입니다."));
    }
    ZipArchive::new(BufReader::new(File::open(p).map_err(|e| bad(&e))?)).map_err(|e| bad(&e))
}

/// What the manifest says.
struct Info {
    package: String,
    version: Option<String>,
    /// `None` for the base
    split: Option<String>,
    /// Does not run without its other parts
    needs_splits: bool,
}

fn info(p: &Path) -> io::Result<Info> {
    let bad = || other(format!("APK의 {MANIFEST}을 읽을 수 없습니다: {}", name(p)));
    let mut data = Vec::new();
    unzip(p)?.by_name(MANIFEST).map_err(|_| bad())?.take(MAX_MANIFEST).read_to_end(&mut data).map_err(|_| bad())?;
    let m = res::xml(&data).ok_or_else(bad)?;
    let text = |name: &str| match m.get(name) {
        Some(Value::Text(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let number = |name: &str| text(name).and_then(|s| s.parse::<u32>().ok());
    let version = number("versionCode").map(|v| ((number("versionCodeMajor").unwrap_or(0) as u64) << 32 | v as u64).to_string());
    Ok(Info { package: text("package").ok_or_else(bad)?, version, split: text("split"), needs_splits: m.number("isSplitRequired") == Some(1.0) || text("requiredSplitTypes").is_some() })
}

/// Copies all of `from`, or only reads it; returns its SHA-256.
fn copy(mut from: impl Read, mut to: Option<File>, cancel: &AtomicBool) -> io::Result<String> {
    let mut c = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0; 1 << 20];
    loop {
        export::check(cancel)?;
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(c.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect());
        }
        c.update(&buf[..n]);
        if let Some(f) = &mut to {
            f.write_all(&buf[..n])?;
        }
    }
}

/// Tells an app's APKs from others with the same package and version, wherever they were found:
/// made from the SHA-256 of each, whatever their names and order.
fn mark(mut all: Vec<String>) -> String {
    if all.len() == 1 {
        return all.remove(0);
    }
    all.sort();
    copy(all.join("\n").as_bytes(), None, &AtomicBool::new(false)).unwrap_or_default()
}

pub fn mark_files(files: &[PathBuf], cancel: &AtomicBool) -> io::Result<String> {
    Ok(mark(files.iter().map(|p| copy(File::open(p)?, None, cancel)).collect::<io::Result<_>>()?))
}

/// The same for an app on the phone, without copying it.
pub fn mark_on_phone(serial: &str, package: &str) -> io::Result<String> {
    let paths = adb::apk_paths(serial, package)?;
    if !paths.iter().all(|p| work::valid_path(p)) {
        return Err(work::bad_name());
    }
    let out = adb::shell(serial, &format!("sha256sum {}", paths.join(" ")))?;
    let all = sums(&out);
    if all.len() == paths.len() { Ok(mark(all)) } else { Err(other(out.trim())) }
}

fn sums(out: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.split_whitespace().next()).filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_ascii_lowercase).collect()
}

/// The APKs in a bundle. One made for all devices has them in `splits`, next to whole APKs for old ones.
fn wanted(all: Vec<String>) -> Vec<String> {
    let all: Vec<String> = all.into_iter().filter(|n| n.to_ascii_lowercase().ends_with(".apk")).collect();
    let splits: Vec<String> = all.iter().filter(|n| n.starts_with("splits/")).cloned().collect();
    if splits.is_empty() { all } else { splits }
}

/// Reads the files the user gave. Those of a bundle are unpacked into a folder of ours.
pub fn open(given: Vec<PathBuf>, ctx: &egui::Context, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Apks> {
    step("APK 확인하는 중".to_string());
    let (mut found, mut folder, mut extra) = (Vec::new(), None, false);
    for p in &given {
        let mut zip = unzip(p)?;
        if zip.index_for_name(MANIFEST).is_some() {
            found.push(p.clone());
            continue;
        }
        let names: Vec<String> = zip.file_names().map(str::to_string).collect();
        extra |= names.iter().any(|n| n.to_ascii_lowercase().ends_with(".obb"));
        let inside = wanted(names);
        if inside.is_empty() {
            return Err(other(format!("APK 파일이 아닙니다: {}", name(p))));
        }
        if given.len() > 1 {
            return Err(other(format!("여러 APK를 묶은 파일은 하나만 열 수 있습니다: {}", name(p))));
        }
        let dir = export::work_folder()?;
        for (i, n) in inside.iter().enumerate() {
            step(format!("묶음 푸는 중 {}/{}", i + 1, inside.len()));
            // Under a name of our own: theirs could lead out of the folder
            let to = dir.path().join(format!("{i}.apk"));
            copy(zip.by_name(n).map_err(other)?, Some(File::create(&to)?), cancel)?;
            found.push(to);
        }
        folder = Some(dir);
    }

    let mut all = found.into_iter().map(|p| Ok((info(&p)?, p))).collect::<io::Result<Vec<_>>>()?;
    all.sort_by(|a, b| a.0.split.cmp(&b.0.split));
    let Some((base, _)) = all.first() else { return Err(other("APK 파일이 없습니다.")) };
    let (package, version, needs_splits) = (base.package.clone(), base.version.clone(), base.needs_splits);
    if let Some((i, _)) = all.iter().find(|(i, _)| i.package != package) {
        return Err(other(format!("서로 다른 앱의 APK입니다. 한 번에 한 앱만 열 수 있습니다.\n\n{package}\n{}", i.package)));
    }
    if all.iter().any(|(i, _)| i.version != version) {
        return Err(other("버전이 서로 다른 APK가 섞여 있습니다."));
    }
    if base.split.is_some() {
        return Err(other("나뉜 앱의 일부입니다. base.apk도 함께 끌어다 놓아 주세요."));
    }
    if all.windows(2).any(|w| w[0].0.split == w[1].0.split) {
        return Err(other("같은 부분이 두 개 있습니다. 한 기기에 설치되는 APK만 골라 주세요."));
    }
    let names: Vec<String> = all.iter().map(|(i, _)| i.split.as_ref().map_or("base.apk".to_string(), |s| format!("split_{}.apk", export::safe_name(s)))).collect();
    let parts: Vec<PathBuf> = all.into_iter().map(|(_, p)| p).collect();
    let mark = mark_files(&parts, cancel)?;
    let ours = sign::by_rapps(&mut File::open(&parts[0])?).unwrap_or(false);
    let art = art::of_files(ctx, &package, parts.iter().zip(&names).map(|(p, n)| (p.as_path(), n.as_str())));
    let note = if extra {
        "추가 데이터(OBB)가 들어 있습니다. rapps는 APK만 설치합니다."
    } else if parts.len() == 1 && needs_splits {
        "나뉜 앱의 base.apk만 있습니다. 나머지 없이 설치하면 실행되지 않을 수 있습니다."
    } else {
        ""
    };
    let app = App { package, system: false, disabled: false, version_code: version, installer: None, path: given[0].display().to_string() };
    Ok(Apks { app, given, parts, names, mark, ours, note: note.to_string(), art: Arc::new(art), _folder: folder })
}

impl Apks {
    /// Copies the APKs into `dir`, named as on a phone.
    pub fn copy_to(&self, dir: &Path, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Vec<PathBuf>> {
        let (mut out, mut sums) = (Vec::new(), Vec::new());
        for (i, (from, name)) in self.parts.iter().zip(&self.names).enumerate() {
            step(format!("복사 중 {}/{} · {name}", i + 1, self.parts.len()));
            let f = File::open(from).map_err(|e| other(format!("APK 파일을 읽을 수 없습니다: {}\n\n{e}", from.display())))?;
            let to = dir.join(name);
            sums.push(copy(f, Some(File::create_new(&to)?), cancel)?);
            out.push(to);
        }
        if mark(sums) != self.mark {
            return Err(other("연 뒤에 APK 파일의 내용이 바뀌었습니다. 다시 끌어다 놓아 주세요."));
        }
        Ok(out)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ICON: &[u8] = include_bytes!("../testdata/icon.apk");

    pub fn sample(given: Vec<PathBuf>) -> io::Result<Apks> {
        open(given, &egui::Context::default(), &AtomicBool::new(false), &|_| {})
    }

    fn bundle(to: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(File::create(to).unwrap());
        for (n, d) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn one_apk() {
        let w = export::work_folder().unwrap();
        let p = w.path().join("받은 앱.apk");
        std::fs::write(&p, ICON).unwrap();
        let a = sample(vec![p.clone()]).unwrap();
        assert_eq!((a.app.package.as_str(), &a.app.version_code), ("com.example.rappsicon", &None), "it does not say its version");
        assert_eq!(a.art.label.as_deref(), Some("아이콘 시험"));
        assert!(!a.ours && a.note.is_empty() && a.names == ["base.apk"]);
        assert_eq!(a.mark, mark_files(&a.parts, &AtomicBool::new(false)).unwrap());
        // Signed here: known as ours, and no longer the same file
        let keys = w.path().join("keys");
        sign::sign(&p, &sign::Signer::load(&keys).unwrap()).unwrap();
        let b = sample(vec![p.clone()]).unwrap();
        assert!(b.ours && b.mark != a.mark);
        // Changed since it was opened
        let dir = w.path().join("original");
        std::fs::create_dir(&dir).unwrap();
        let go = AtomicBool::new(false);
        assert!(a.copy_to(&dir, &go, &|_| {}).unwrap_err().to_string().contains("바뀌었습니다"));
        std::fs::remove_file(dir.join("base.apk")).unwrap();
        assert_eq!(b.copy_to(&dir, &go, &|_| {}).unwrap(), [dir.join("base.apk")]);
        assert_eq!(std::fs::read(dir.join("base.apk")).unwrap(), std::fs::read(&p).unwrap());
    }

    #[test]
    fn the_parts_of_a_split_app() {
        let w = export::work_folder().unwrap();
        let (base, ko) = (w.path().join("x.apk"), w.path().join("a.apk"));
        std::fs::write(&base, include_bytes!("../testdata/parts-base.apk")).unwrap();
        std::fs::write(&ko, include_bytes!("../testdata/parts-ko.apk")).unwrap();
        let a = sample(vec![ko.clone(), base.clone()]).unwrap();
        assert_eq!(a.parts, [base.clone(), ko.clone()], "the base first");
        assert_eq!(a.names, ["base.apk", "split_config.ko.apk"]);
        // Too large for a float
        assert_eq!(a.app.version_code, Some(((1u64 << 32) + 2_000_000_011).to_string()));
        assert_eq!(a.art.label.as_deref(), Some("나뉜 앱"), "from the part for the language");
        assert!(a.note.is_empty());
        let alone = sample(vec![base.clone()]).unwrap();
        assert!(alone.note.contains("base.apk만") && alone.mark != a.mark);
        assert!(sample(vec![ko]).err().unwrap().to_string().contains("base.apk도"));
        // The same from a bundle
        let all = w.path().join("a.apks");
        bundle(&all, &[("splits/base-ko.apk", include_bytes!("../testdata/parts-ko.apk")), ("splits/base-master.apk", include_bytes!("../testdata/parts-base.apk")), ("standalones/x.apk", ICON)]);
        assert_eq!(sample(vec![all]).unwrap().mark, a.mark);
    }

    #[test]
    fn a_bundle_is_unpacked_and_cleared_away() {
        let w = export::work_folder().unwrap();
        let p = w.path().join("a.xapk");
        bundle(&p, &[("manifest.json", b"{}"), ("../../out.apk", ICON), ("Android/obb/main.obb", b"x")]);
        let a = sample(vec![p.clone()]).unwrap();
        let inside = a.parts[0].clone();
        assert!(inside.is_file() && a.given == [p.clone()] && a.note.contains("OBB"));
        assert_eq!(std::fs::read(&inside).unwrap(), ICON);
        drop(a);
        assert!(!inside.parent().unwrap().exists());
        // Twice the same part, and several at once
        bundle(&p, &[("a.apk", ICON), ("b.apk", ICON)]);
        assert!(sample(vec![p.clone()]).err().unwrap().to_string().contains("두 개"));
        assert!(sample(vec![p.clone(), p.clone()]).err().unwrap().to_string().contains("하나만"));
    }

    #[test]
    fn what_cannot_be_opened_is_explained() {
        let w = export::work_folder().unwrap();
        let (text, empty, a, b) = (w.path().join("a.txt"), w.path().join("b.zip"), w.path().join("a.apk"), w.path().join("b.apk"));
        std::fs::write(&text, "no").unwrap();
        bundle(&empty, &[("x", b"")]);
        std::fs::write(&a, ICON).unwrap();
        std::fs::write(&b, include_bytes!("../testdata/case.apk")).unwrap();
        for (given, why) in [(vec![text], "APK 파일이 아니"), (vec![empty], "APK 파일이 아닙니다"), (vec![w.path().to_path_buf()], "폴더"), (vec![w.path().join("gone")], "읽을 수 없"), (vec![a, b], "서로 다른 앱")] {
            let e = sample(given.clone()).err().unwrap().to_string();
            assert!(e.contains(why), "{given:?}: {e}");
        }
    }

    #[test]
    fn marks() {
        let (a, b) = ("a".repeat(64), "B".repeat(64));
        let out = format!("{a}  /data/app/x/base.apk\n{b}  /data/app/x/split.apk\nsha256sum: no\n");
        assert_eq!(sums(&out), [a.clone(), b.to_ascii_lowercase()]);
        assert_eq!(mark(vec![a.clone()]), a);
        assert_eq!(mark(vec!["1".into(), "2".into()]), mark(vec!["2".into(), "1".into()]));
        let all = |n: &[&str]| wanted(n.iter().map(|s| s.to_string()).collect());
        assert_eq!(all(&["toc.pb", "splits/base-master.apk", "standalones/x.apk"]), ["splits/base-master.apk"]);
        assert_eq!(all(&["base.APK", "icon.png"]), ["base.APK"]);
    }
}
