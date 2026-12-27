//! A decompiled app in a folder of its own, to be edited, compiled again and installed.
//!
//! ```text
//! <root>\<package>-<version>\
//!   original\       the APK files as they were on the phone, or as they were given
//!   merged.apk      the parts as one APK (split apps only)
//!   src\            smali, resources and manifest: this is what gets edited and compiled
//!   <folder>-mod.apk  the compiled and signed result
//!   .rapps-dex\     compiled code of the last time, see [`parts`]
//!   project.txt     written last, marks a complete folder
//! ```

use crate::export::{self, Request};
use crate::file::{self, Apks};
use crate::{adb, case, os, parts, settings, sign};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Where an app's APKs come from.
pub enum Source {
    Phone(Request),
    Files(Arc<Apks>),
}

/// Where a project came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// Given as files, not taken from a phone
    pub files: bool,
    /// See [`file::mark_files`]
    pub mark: String,
    /// Signed by rapps already, so it was not the original
    pub ours: bool,
}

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
    /// `None` for those of older versions, which did not note it
    pub origin: Option<Origin>,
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
    fn new(dir: PathBuf, stem: String, resources: bool, origin: Option<Origin>) -> Self {
        let mut p = Project { made: os::changed(&dir.join("project.txt")), dir, stem, resources, built: false, origin };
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
        let origin = match (l.next(), l.next()) {
            (Some(from @ ("file" | "phone")), Some(mark)) if !mark.is_empty() => Some(Origin { files: from == "file", mark: mark.to_string(), ours: l.next() == Some("rapps") }),
            _ => None,
        };
        Some(Project::new(dir, stem, mode == "xml", origin))
    }
}

/// The app's projects in `root`, newest first.
pub fn list(root: &Path, package: &str) -> Vec<Project> {
    let all = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut v: Vec<Project> = all.filter_map(|e| Project::read(e.path(), package)).collect();
    v.sort_by_cached_key(|p| std::cmp::Reverse(std::fs::metadata(p.dir.join("project.txt")).and_then(|m| m.modified()).ok()));
    v
}

/// Copies the app's APKs and decompiles them into a new folder; an existing one is never
/// touched. Nothing is left behind when it fails or is cancelled.
pub fn create(from: &Source, root: &Path, resources: bool, cancel: &AtomicBool, step: &dyn Fn(String)) -> io::Result<Project> {
    let java = java()?;
    let (package, version, remote) = match from {
        Source::Phone(r) => {
            step("APK 위치 확인 중".to_string());
            (&r.package, &r.version, adb::apk_paths(&r.serial, &r.package)?)
        }
        Source::Files(a) => (&a.app.package, &a.app.version_code, Vec::new()),
    };
    let stem = export::stem(package, version.as_deref());
    std::fs::create_dir_all(root)?;
    let folder = export::new_folder(root, &stem)?;
    let dir = folder.path();
    std::fs::create_dir(dir.join("original"))?;
    let original = dir.join("original");
    let (files, origin) = match from {
        Source::Phone(r) => {
            let files = export::pull_all(r, &remote, &original, cancel, step)?;
            let ours = std::fs::File::open(&files[0]).and_then(|mut f| sign::by_rapps(&mut f)).unwrap_or(false);
            let origin = Origin { files: false, mark: file::mark_files(&files, cancel)?, ours };
            (files, origin)
        }
        Source::Files(a) => (a.copy_to(&original, cancel, step)?, Origin { files: true, mark: a.mark.clone(), ours: a.ours }),
    };
    let whole = if files.len() > 1 {
        step(format!("APK {}개 합치는 중", files.len()));
        export::apkeditor(&java, dir, &["m", "-clean-meta", "-i", "original", "-o", "merged.apk"], cancel, "APK를 합치지 못했습니다.")?;
        "merged.apk".to_string()
    } else {
        format!("original/{}", files[0].file_name().unwrap_or_default().to_string_lossy())
    };
    step("디컴파일하는 중".to_string());
    let mode = if resources { "xml" } else { "raw" };
    parts::decompile(&java, dir, &whole, mode, parts::jobs(), cancel)?;
    export::check(cancel)?;
    case::separate(&dir.join(&whole), &dir.join("src"))?;
    std::fs::write(dir.join("project.txt"), format!("{package}\n{stem}\n{mode}\n{}\n{}\n{}\n", if origin.files { "file" } else { "phone" }, origin.mark, if origin.ours { "rapps" } else { "" }))?;
    Ok(Project::new(folder.keep(), stem, resources, Some(origin)))
}

/// Deletes the `.DS_Store` files that the Finder of a Mac leaves in every folder it shows. APKEditor
/// takes them for resources and fails, or puts them into the app. One that the app `whole` has itself
/// stays. Among the code they do no harm.
fn drop_finder_files(src: &Path, whole: Option<&Path>) -> io::Result<()> {
    fn find(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let kind = e.file_type()?;
            if kind.is_dir() {
                find(&e.path(), out)?;
            } else if kind.is_file() && e.file_name() == ".DS_Store" {
                out.push(e.path());
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    for d in ["root", "resources"].map(|d| src.join(d)).iter().filter(|d| d.is_dir()) {
        find(d, &mut found)?;
    }
    if found.is_empty() {
        return Ok(());
    }
    let app = whole.and_then(|p| zip::ZipArchive::new(io::BufReader::new(std::fs::File::open(p).ok()?)).ok());
    for f in found {
        let name = f.strip_prefix(src.join("root")).ok().map(|n| n.iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join("/"));
        if !name.zip(app.as_ref()).is_some_and(|(n, app)| app.index_for_name(&n).is_some()) {
            std::fs::remove_file(f)?;
        }
    }
    Ok(())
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
        drop_finder_files(&p.src(), p.whole().ok().as_deref())?;
        parts::compile(&java, &p.dir, PART, parts::jobs(), cancel)?;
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
            Project::new(dir, "x".into(), mode == "xml", None)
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
    fn what_the_finder_left_is_told_from_what_the_app_has() {
        use std::io::Write;
        let w = export::work_folder().unwrap();
        let (apk, src) = (w.path().join("a.apk"), w.path().join("src"));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&apk).unwrap());
        z.start_file("assets/a/.DS_Store", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"theirs").unwrap();
        z.finish().unwrap();
        let all = ["root/assets/a/.DS_Store", "root/assets/.DS_Store", "root/assets/a/x.DS_Store", "resources/package_1/res/raw/.DS_Store"];
        let left = |whole: Option<&Path>| {
            for f in all.map(|f| src.join(f)) {
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, "x").unwrap();
            }
            drop_finder_files(&src, whole).unwrap();
            all.map(|f| src.join(f).is_file())
        };
        assert_eq!(left(Some(&apk)), [true, false, true, false]);
        assert_eq!(left(None), [false, false, true, false], "the original was deleted");
        assert!(drop_finder_files(&w.path().join("none"), None).is_ok());
    }

    /// The whole way of an app given as a file, with the real APKEditor.
    #[test]
    fn from_a_file_to_a_new_apk() {
        if export::find_java().is_none() {
            assert!(std::env::var_os("CI").is_none(), "no Java");
            return;
        }
        let (w, go) = (export::work_folder().unwrap(), AtomicBool::new(false));
        let given = w.path().join("given.apk");
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/icon.apk"), &given).unwrap();
        let before = std::fs::read(&given).unwrap();
        let open = |p: &Path| Arc::new(file::tests::sample(vec![p.to_path_buf()]).unwrap());
        let root = w.path().join("work");
        let first = open(&given);
        let p = create(&Source::Files(first.clone()), &root, true, &go, &|_| {}).unwrap();
        assert_eq!(list(&root, &first.app.package), [p.clone()]);
        assert_eq!(p.origin, Some(Origin { files: true, mark: first.mark.clone(), ours: false }));
        assert_eq!(std::fs::read(p.whole().unwrap()).unwrap(), before);
        // The Finder was here
        let res = std::fs::read_dir(p.src().join("resources")).unwrap().flatten().map(|e| e.path().join("res")).find(|d| d.is_dir()).unwrap();
        let shown = std::fs::read_dir(res).unwrap().flatten().map(|e| e.path()).find(|d| d.is_dir() && !d.ends_with("values")).unwrap();
        for d in [shown, p.src().join("root"), p.src()] {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(".DS_Store"), "Bud1").unwrap();
        }
        let built = build(&p, &w.path().join("keys"), &go, &|_| {}).unwrap();
        let z = zip::ZipArchive::new(std::fs::File::open(&built).unwrap()).unwrap();
        assert!(z.file_names().all(|n| !n.ends_with(".DS_Store")));
        assert_eq!(std::fs::read(&given).unwrap(), before, "the user's file is not touched");
        // The result can be given in turn, and is known as changed
        let second = open(&built);
        assert!(second.ours && second.app.package == first.app.package && second.app.version_code == first.app.version_code);
        assert_eq!(second.art.label, first.art.label);
        // Nothing is left of one that failed
        let count = || std::fs::read_dir(&root).unwrap().count();
        std::fs::write(&given, b"changed").unwrap();
        assert!(create(&Source::Files(first), &root, true, &go, &|_| {}).is_err());
        assert_eq!(count(), 1);
    }

    /// Every file below `dir`, with its content.
    fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let (mut all, mut open) = (std::collections::BTreeMap::new(), vec![dir.to_path_buf()]);
        while let Some(d) = open.pop() {
            for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if p.is_dir() { open.push(p) } else { drop(all.insert(p.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&p).unwrap())) }
            }
        }
        all
    }

    /// An installed app gives the same when its APKs are given as files, which is only read here:
    /// RAPPS_SERIAL and RAPPS_PACKAGE (several with commas)
    #[test]
    #[ignore = "needs a phone"]
    fn the_same_from_the_phone_and_from_files() {
        let v = |k: &str| std::env::var(k).expect(k);
        let (serial, go) = (v("RAPPS_SERIAL"), AtomicBool::new(false));
        let apps = adb::list_apps(&serial).unwrap();
        for package in v("RAPPS_PACKAGE").split(',') {
            let w = export::work_folder().unwrap();
            let app = apps.iter().find(|a| a.package == package).unwrap();
            let r = Request { kind: export::Kind::Original, serial: serial.clone(), package: package.to_string(), version: app.version_code.clone() };
            for resources in [true, false] {
                let a = create(&Source::Phone(r.clone()), &w.path().join("phone"), resources, &go, &|_| {}).unwrap();
                let given: Vec<PathBuf> = apks(&a.dir.join("original"));
                let files = file::tests::sample(given).unwrap();
                assert_eq!((&files.app.package, &files.app.version_code), (&app.package, &app.version_code));
                assert_eq!(files.mark, file::mark_on_phone(&serial, package).unwrap());
                assert_eq!(files.ours, crate::art::signed_by_rapps(&serial, &app.path).unwrap());
                let (n, name) = (files.parts.len(), files.art.label.clone());
                let b = create(&Source::Files(Arc::new(files)), &w.path().join("file"), resources, &go, &|_| {}).unwrap();
                assert_eq!((&a.stem, a.origin.as_ref().map(|o| (&o.mark, o.ours))), (&b.stem, b.origin.as_ref().map(|o| (&o.mark, o.ours))));
                let (x, y) = (tree(&a.src()), tree(&b.src()));
                assert_eq!(x.keys().collect::<Vec<_>>(), y.keys().collect::<Vec<_>>());
                let other: Vec<_> = x.keys().filter(|k| x[*k] != y[*k]).collect();
                println!("{package} {name:?}, {n} APKs, resources {resources}: {} files, {} different {:?}", x.len(), other.len(), other.iter().take(5).collect::<Vec<_>>());
                assert!(other.is_empty());
            }
        }
    }

    #[test]
    fn lists_only_complete_projects_of_the_app() {
        let w = export::work_folder().unwrap();
        for (name, text) in [("a", Some("com.x\ncom.x-1\nxml\n")), ("b", Some("com.x\ncom.x-1\nraw\n")), ("c", Some("com.y\ncom.y-1\nraw\n")), ("d", None), ("e", Some("com.x\n")), ("f", Some("com.z\ncom.z-1\nxml\nfile\nabc\nrapps\n"))] {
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
        assert_eq!(v[0].origin, None, "made by an older version");
        assert_eq!(list(w.path(), "com.z")[0].origin, Some(Origin { files: true, mark: "abc".into(), ours: true }));
        std::fs::write(v[0].output(), "").unwrap();
        assert!(list(w.path(), "com.x")[0].built);
        assert!(list(&w.path().join("missing"), "com.x").is_empty());
    }
}
