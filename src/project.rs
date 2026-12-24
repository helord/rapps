//! A decompiled app in a folder of its own, to be edited, compiled again and installed.
//!
//! ```text
//! <root>\<package>-<version>\
//!   original\       the APK files as they were on the phone
//!   merged.apk      the parts as one APK (split apps only)
//!   src\            smali, resources and manifest: this is what gets edited and compiled
//!   <folder>-mod.apk  the compiled and signed result
//!   project.txt     written last, marks a complete folder
//! ```

use crate::export::{self, Request};
use crate::{adb, case, os, settings, sign};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub dir: PathBuf,
    /// Package and version it was made from
    pub stem: String,
    /// Resources were decoded too (made without `-r`)
    pub resources: bool,
    /// When it was made, in the PC's time zone
    pub made: String,
    /// Compiled at least once
    pub built: bool,
}

pub fn default_root() -> PathBuf {
    settings::home().join("work")
}

fn java() -> io::Result<PathBuf> {
    export::find_java().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Java를 찾지 못했습니다. Java를 설치하거나, 이 프로그램 옆의 jre 폴더에 넣어 주세요."))
}

fn apks(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("apk"))).collect()
}

impl Project {
    fn new(dir: PathBuf, stem: String, resources: bool) -> Self {
        let mut p = Project { made: os::changed(&dir.join("project.txt")), dir, stem, resources, built: false };
        p.built = p.output().is_file();
        p
    }

    pub fn name(&self) -> String {
        self.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn src(&self) -> PathBuf {
        self.dir.join("src")
    }

    /// The compiled APK.
    pub fn output(&self) -> PathBuf {
        self.dir.join(format!("{}-mod.apk", self.name()))
    }

    /// One APK with everything the app had on the phone.
    pub fn whole(&self) -> io::Result<PathBuf> {
        let merged = self.dir.join("merged.apk");
        if merged.is_file() {
            return Ok(merged);
        }
        apks(&self.dir.join("original")).pop().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "작업 폴더에 원본 APK가 없습니다."))
    }

    /// Why the compiled app would lack resources, if it would.
    pub fn incomplete(&self) -> Option<String> {
        let lost = case::lost(&self.whole().ok()?, &self.src()).ok()?;
        let first = lost.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        (!lost.is_empty()).then(|| format!("이름의 대소문자만 다른 리소스가 있는 앱이라 이 폴더로는 온전히 컴파일할 수 없습니다. '디컴파일 (-r)'로 만든 폴더를 쓰세요.\n{first}{}", if lost.len() > 4 { " ..." } else { "" }))
    }

    fn read(dir: PathBuf, package: &str) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join("project.txt")).ok()?;
        let mut l = text.lines();
        if l.next()? != package {
            return None;
        }
        let (stem, mode) = (l.next()?.to_string(), l.next()?);
        Some(Project::new(dir, stem, mode == "xml"))
    }
}

/// The app's projects in `root`, newest first.
pub fn list(root: &Path, package: &str) -> Vec<Project> {
    let all = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut v: Vec<Project> = all.filter_map(|e| Project::read(e.path(), package)).collect();
    v.sort_by_cached_key(|p| std::cmp::Reverse(std::fs::metadata(p.dir.join("project.txt")).and_then(|m| m.modified()).ok()));
    v
}

/// Copies the app from the phone and decompiles it into a new folder; an existing one is never
/// touched. Nothing is left behind when it fails or is cancelled.
pub fn create(r: &Request, root: &Path, resources: bool, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Project> {
    let java = java()?;
    step("APK 위치 확인 중".to_string());
    let remote = adb::apk_paths(&r.serial, &r.package)?;
    std::fs::create_dir_all(root)?;
    let folder = export::new_folder(root, &r.stem())?;
    let dir = folder.path();
    std::fs::create_dir(dir.join("original"))?;
    let files = export::pull_all(r, &remote, &dir.join("original"), cancel, step)?;
    let whole = if files.len() > 1 {
        step(format!("APK {}개 합치는 중", files.len()));
        export::apkeditor(&java, dir, &["m", "-clean-meta", "-i", "original", "-o", "merged.apk"], cancel, "APK를 합치지 못했습니다.")?;
        "merged.apk".to_string()
    } else {
        format!("original/{}", files[0].file_name().unwrap_or_default().to_string_lossy())
    };
    step("디컴파일하는 중".to_string());
    let mode = if resources { "xml" } else { "raw" };
    export::apkeditor(&java, dir, &["d", "-t", mode, "-i", &whole, "-o", "src"], cancel, "디컴파일하지 못했습니다.")?;
    export::check(cancel)?;
    case::separate(&dir.join(&whole), &dir.join("src"))?;
    std::fs::write(dir.join("project.txt"), format!("{}\n{}\n{mode}\n", r.package, r.stem()))?;
    Ok(Project::new(folder.keep(), r.stem(), resources))
}

/// Compiles `src` and signs the result with the key in `keys`.
pub fn build(p: &Project, keys: &Path, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<PathBuf> {
    let java = java()?;
    if !p.src().is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("작업 폴더가 없습니다: {}", p.src().display())));
    }
    let signer = sign::Signer::load(keys)?;
    step("컴파일하는 중".to_string());
    const PART: &str = "build.part";
    let part = p.dir.join(PART);
    let run = || {
        // The original may be deleted: it is only needed for this
        if let Ok(whole) = p.whole() {
            // For folders made before this was done when decompiling
            case::separate(&whole, &p.src())?;
            if let Some(why) = p.incomplete() {
                return Err(io::Error::other(why));
            }
        }
        // The cache could hide an edit made within the clock's precision
        export::apkeditor(&java, &p.dir, &["b", "-no-cache", "-f", "-i", "src", "-o", PART], cancel, "컴파일하지 못했습니다.")?;
        export::check(cancel)?;
        step("서명하는 중".to_string());
        sign::sign(&part, &signer)?;
        std::fs::rename(&part, p.output())
    };
    let r = run();
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map(|_| p.output())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the real APKEditor, on the real disk. testdata/case.apk has res/raw/zqa.txt and
    /// res/raw/zQa.txt, resources whose names differ only in case.
    #[test]
    fn nothing_is_lost_to_names_that_differ_only_in_case() {
        let Some(java) = export::find_java() else {
            assert!(std::env::var_os("CI").is_none(), "no Java");
            return;
        };
        let (w, go) = (export::work_folder().unwrap(), AtomicBool::new(false));
        let make = |mode: &str| {
            let dir = w.path().join(mode);
            std::fs::create_dir_all(dir.join("original")).unwrap();
            std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/case.apk"), dir.join("original/base.apk")).unwrap();
            export::apkeditor(&java, &dir, &["d", "-t", mode, "-i", "original/base.apk", "-o", "src"], &go, "").unwrap();
            Project::new(dir, "x".into(), mode == "xml")
        };
        let keys = w.path().join("keys");
        // As left by a version that did not separate the files
        let raw = make("raw");
        let apk = build(&raw, &keys, &go, &|_| {}).unwrap();
        let has_both = |apk: &Path| {
            let mut z = zip::ZipArchive::new(std::fs::File::open(apk).unwrap()).unwrap();
            for (name, text) in [("res/raw/zqa.txt", "first"), ("res/raw/zQa.txt", "second")] {
                assert_eq!(io::read_to_string(z.by_name(name).unwrap()).unwrap().trim(), text);
            }
        };
        has_both(&apk);
        assert!(raw.incomplete().is_none());
        let xml = make("xml");
        let built = build(&xml, &keys, &go, &|_| {});
        if cfg!(windows) {
            // APKEditor separates them itself there
            assert!(xml.incomplete().is_none());
            has_both(&built.unwrap());
        } else {
            assert!(built.unwrap_err().to_string().contains("zQa"), "says so instead of leaving one out");
        }
        // Without the original there is nothing to compare with
        std::fs::remove_file(raw.dir.join("original/base.apk")).unwrap();
        build(&raw, &keys, &go, &|_| {}).unwrap();
    }

    #[test]
    fn lists_only_complete_projects_of_the_app() {
        let w = export::work_folder().unwrap();
        for (name, text) in [("a", Some("com.x\ncom.x-1\nxml\n")), ("b", Some("com.x\ncom.x-1\nraw\n")), ("c", Some("com.y\ncom.y-1\nraw\n")), ("d", None), ("e", Some("com.x\n"))] {
            let d = w.path().join(name);
            std::fs::create_dir(&d).unwrap();
            if let Some(t) = text {
                std::fs::write(d.join("project.txt"), t).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        let v = list(w.path(), "com.x");
        assert_eq!(v.iter().map(|p| (p.name(), p.resources)).collect::<Vec<_>>(), [("b".to_string(), false), ("a".to_string(), true)]);
        assert!(v[0].output().ends_with("b/b-mod.apk"));
        assert!(v[0].made.len() == 16 && v[0].made.starts_with("20"), "{}", v[0].made);
        assert!(!v[0].built);
        std::fs::write(v[0].output(), "").unwrap();
        assert!(list(w.path(), "com.x")[0].built);
        assert!(list(&w.path().join("missing"), "com.x").is_empty());
    }
}
