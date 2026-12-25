//! Decompiling and compiling the code of an app in parts at the same time. APKEditor does one dex
//! file after another on one processor core, which takes minutes for a large app.
//!
//! The code is the same as from doing it in one go, and so is what the app reads from its resources.
//! Where several resources share one file, though, APKEditor puts it into the folder of whichever it
//! happens to reach first. That follows Java's identity hashes, so it also differs between Java
//! settings for the same APK and options. The compiled table may then point to another copy of an
//! equal string.

use crate::{export, os};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How many at once: more than four gain nothing, and each may take almost 2 GB of memory.
pub fn jobs() -> usize {
    enough(std::thread::available_parallelism().map_or(1, |n| n.get()), os::memory())
}

fn enough(cores: usize, memory: u64) -> usize {
    // A PC with 16 GB reports a little less
    (cores / 2).min((memory / 5_000_000_000) as usize).clamp(1, 4)
}

/// `classes`, `classes2` and so on, as Android names an app's code.
fn is_code(name: &str) -> bool {
    name.strip_prefix("classes").is_some_and(|n| n.is_empty() || (!n.starts_with('0') && n != "1" && n.bytes().all(|b| b.is_ascii_digit())))
}

/// Divides into at most `n` parts of about the same size.
fn divide(mut all: Vec<(String, u64)>, n: usize) -> Vec<Vec<String>> {
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut parts = vec![(0, Vec::new()); n.min(all.len())];
    for (name, size) in all {
        if let Some(p) = parts.iter_mut().min_by_key(|p| p.0) {
            p.0 += size;
            p.1.push(name);
        }
    }
    parts.into_iter().map(|p| p.1).collect()
}

/// Runs APKEditor once for each folder and its arguments, all at the same time. When one fails the others are stopped.
fn run_all(java: &Path, quick: bool, all: &[(PathBuf, Vec<&str>)], cancel: &AtomicBool, fail: &str) -> io::Result<()> {
    let stop = AtomicBool::new(false);
    let mut results: Vec<io::Result<()>> = std::thread::scope(|s| {
        let runs: Vec<_> = all
            .iter()
            .map(|(dir, args)| {
                let stop = &stop;
                s.spawn(move || export::run_apkeditor(java, dir, quick, args, stop, fail).inspect_err(|_| stop.store(true, Ordering::Relaxed)))
            })
            .collect();
        while runs.iter().any(|r| !r.is_finished()) {
            if cancel.load(Ordering::Relaxed) {
                stop.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        runs.into_iter().map(|r| r.join().unwrap_or_else(|_| Err(io::Error::other(fail.to_string())))).collect()
    });
    export::check(cancel)?;
    // Those that were only stopped do not say why
    results.sort_by_key(|r| r.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::Interrupted));
    results.into_iter().collect()
}

const PARTS: &str = ".rapps-parts";

/// A new one in the folder `dir`, without what a run that was ended by force left there. Links in it are removed, not followed.
fn parts_folder(dir: &Path) -> io::Result<export::Folder> {
    match std::fs::remove_dir_all(dir.join(PARTS)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => export::new_folder(dir, PARTS),
    }
}

/// A virus scanner may still be reading what was just written.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..50 {
        match std::fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(200)),
            r => return r,
        }
    }
    std::fs::rename(from, to)
}

/// How many classes the dex file `d` has. From version 041 on, several can follow each other in one file.
fn classes(d: &[u8]) -> Option<u64> {
    let (mut at, mut sum) = (0, 0);
    while at < d.len() {
        let h = d.get(at..at + 112).filter(|h| h.starts_with(b"dex\n"))?;
        let int = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        sum += u64::from(int(96));
        if &h[4..7] < b"041".as_slice() {
            break;
        }
        at += (int(32) as usize).max(112);
    }
    Some(sum)
}

/// Whether `src` has a file for every class of the APK.
fn complete(apk: &Path, src: &Path) -> io::Result<bool> {
    fn count(dir: &Path) -> io::Result<u64> {
        let mut n = 0;
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            n += if e.file_type()?.is_dir() { count(&e.path())? } else { u64::from(Path::new(&e.file_name()).extension() == Some(OsStr::new("smali"))) };
        }
        Ok(n)
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(apk)?).map_err(io::Error::other)?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(io::Error::other)?;
        let Some(name) = f.name().strip_suffix(".dex").filter(|n| is_code(n)).map(str::to_string) else { continue };
        let mut d = Vec::new();
        io::copy(&mut f, &mut d)?;
        let there = match count(&src.join("smali").join(&name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            n => n?,
        };
        if classes(&d) != Some(there) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Decompiles the APK `whole` in the folder `dir` into `src` there, which must not exist.
pub fn decompile(java: &Path, dir: &Path, whole: &str, mode: &str, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    if cfg!(windows) {
        let r = decompile_with(java, true, dir, whole, mode, jobs, cancel);
        #[cfg(test)]
        tests::lose_one(&dir.join("src"));
        let r = r.and_then(|()| complete(&dir.join(whole), &dir.join("src")));
        export::check(cancel)?;
        if matches!(r, Ok(true)) {
            return Ok(());
        }
        // Not a single class may be lost: then all again, exactly as APKEditor does it
        match std::fs::remove_dir_all(dir.join("src")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    decompile_with(java, false, dir, whole, mode, jobs, cancel)
}

fn decompile_with(java: &Path, quick: bool, dir: &Path, whole: &str, mode: &str, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    const FAIL: &str = "디컴파일하지 못했습니다.";
    let one = || export::run_apkeditor(java, dir, quick, &["d", "-t", mode, "-i", whole, "-o", "src"], cancel, FAIL);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(dir.join(whole))?).map_err(io::Error::other)?;
    let mut code = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(io::Error::other)?;
        if let Some(n) = f.name().strip_suffix(".dex").filter(|n| !n.contains('/')) {
            if !is_code(n) {
                return one();
            }
            code.push((n.to_string(), f.size()));
        }
    }
    // Up to three are read together, and what is noted about a method comes from all of them
    if jobs < 2 || code.len() < 4 {
        return one();
    }
    let parts = parts_folder(dir)?;
    let mut all = vec![(dir.to_path_buf(), vec!["d", "-t", mode, "-dex", "-i", whole, "-o", "src"])];
    for (i, names) in divide(code.clone(), jobs).into_iter().enumerate() {
        let p = parts.path().join(i.to_string());
        std::fs::create_dir(&p)?;
        let mut out = zip::ZipWriter::new(std::fs::File::create(p.join("in.apk"))?);
        // The names of resources are noted in the code
        for f in ["AndroidManifest.xml".to_string(), "resources.arsc".to_string()].into_iter().chain(names.into_iter().map(|n| n + ".dex")) {
            match zip.by_name(&f) {
                Ok(f) => out.raw_copy_file(f).map_err(io::Error::other)?,
                Err(zip::result::ZipError::FileNotFound) => {}
                Err(e) => return Err(io::Error::other(e)),
            }
        }
        out.finish().map_err(io::Error::other)?;
        all.push((p, vec!["d", "-t", "raw", "-load-dex", "1", "-i", "in.apk", "-o", "out"]));
    }
    drop(zip);
    run_all(java, quick, &all, cancel, FAIL)?;
    let (src, mut found) = (dir.join("src"), 0);
    std::fs::create_dir_all(src.join("smali"))?;
    for (p, _) in &all[1..] {
        for e in std::fs::read_dir(p.join("out/smali")).into_iter().flatten().flatten() {
            rename(&e.path(), &src.join("smali").join(e.file_name()))?;
            found += 1;
        }
    }
    if found != code.len() {
        std::fs::remove_dir_all(&src)?;
        return one();
    }
    std::fs::remove_dir_all(src.join("dex"))
}

/// Links into the folder that is being compiled; gone before anything around them is deleted.
struct Links(Vec<PathBuf>);

impl Drop for Links {
    fn drop(&mut self) {
        self.0.iter().for_each(|l| drop(os::unlink_dir(l)));
    }
}

/// Compiles `src` in the folder `dir` into the file `to` there.
pub fn compile(java: &Path, dir: &Path, to: &str, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    const FAIL: &str = "컴파일하지 못했습니다.";
    let src = dir.join("src");
    // Compiled code that APKEditor would take instead of compiling. An old one could hide an edit
    // made within the clock's precision, so only what is made here is left to it
    let cache = src.join(".cache");
    let clean = || match std::fs::remove_dir_all(&cache) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    clean()?;
    let r = compile_code(java, dir, &src, &cache, jobs, cancel).and_then(|()| export::apkeditor(java, dir, &["b", "-f", "-i", "src", "-o", to], cancel, FAIL));
    let _ = clean();
    r
}

/// What a part needs besides its code: the oldest Android version of the app decides the format of
/// the dex files. `None` when that is not clear.
fn basis(src: &Path) -> Option<Vec<(&'static str, Vec<u8>)>> {
    const BINARY: &str = "AndroidManifest.xml.bin";
    const TEXT: &str = "AndroidManifest.xml";
    match (std::fs::read(src.join(BINARY)), std::fs::read_to_string(src.join(TEXT))) {
        (Ok(b), Err(e)) if e.kind() == io::ErrorKind::NotFound => Some(vec![(BINARY, b)]),
        (Err(e), Ok(text)) if e.kind() == io::ErrorKind::NotFound => {
            const ANDROID: &str = "http://schemas.android.com/apk/res/android";
            let doc = resvg::usvg::roxmltree::Document::parse(&text).ok()?;
            let mut all = doc.descendants().filter(|n| n.has_tag_name("uses-sdk"));
            let sdk = match (all.next().map(|n| n.attribute((ANDROID, "minSdkVersion"))), all.next()) {
                (None | Some(None), None) => String::new(),
                (Some(Some(v)), None) => format!("<uses-sdk android:minSdkVersion=\"{}\"/>", v.parse::<u32>().ok()?),
                _ => return None,
            };
            // The rest would need the app's resources
            let head = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";
            Some(vec![
                (TEXT, format!("{head}<manifest xmlns:android=\"{ANDROID}\" package=\"a.b\">{sdk}</manifest>\n").into_bytes()),
                ("resources/package_1/package.json", br#"{"package_id":127,"package_name":"a.b"}"#.to_vec()),
                ("resources/package_1/res/values/public.xml", format!("{head}<resources></resources>\n").into_bytes()),
            ])
        }
        _ => None,
    }
}

fn compile_code(java: &Path, dir: &Path, src: &Path, cache: &Path, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    let mut code = Vec::new();
    for e in std::fs::read_dir(src.join("smali")).into_iter().flatten().flatten() {
        // Anything else is left to APKEditor
        if let Some(n) = e.file_name().to_str().filter(|n| is_code(n))
            && e.file_type()?.is_dir()
        {
            code.push((n.to_string(), size(&e.path())?));
        }
    }
    if jobs < 2 || code.len() < 2 {
        return Ok(());
    }
    let Some(basis) = basis(src) else { return Ok(()) };
    let mode = if basis.len() == 1 { "raw" } else { "xml" };
    let parts = parts_folder(dir)?;
    let mut links = Links(Vec::new());
    let mut all = Vec::new();
    for (i, names) in divide(code, jobs).into_iter().enumerate() {
        let p = parts.path().join(i.to_string());
        let smali = p.join("src/smali");
        std::fs::create_dir_all(&smali)?;
        for (name, data) in &basis {
            let f = p.join("src").join(name);
            std::fs::create_dir_all(f.parent().unwrap())?;
            std::fs::write(f, data)?;
        }
        for n in names {
            if os::link_dir(&smali, &n, &["..", "..", "..", "..", "src", "smali", &n].join(std::path::MAIN_SEPARATOR_STR)).is_err() {
                // Not every disk can do this; then all is compiled in one go
                return Ok(());
            }
            links.0.push(smali.join(n));
        }
        all.push((p, vec!["b", "-t", mode, "-no-cache", "-f", "-i", "src", "-o", "code.apk"]));
    }
    run_all(java, false, &all, cancel, "컴파일하지 못했습니다.")?;
    std::fs::create_dir_all(cache)?;
    for (p, _) in &all {
        for e in std::fs::read_dir(p.join("src/.cache")).into_iter().flatten().flatten() {
            if Path::new(&e.file_name()).extension() == Some(OsStr::new("dex")) {
                rename(&e.path(), &cache.join(e.file_name()))?;
            }
        }
    }
    Ok(())
}

/// Of all files in a folder.
fn size(dir: &Path) -> io::Result<u64> {
    let mut sum = 0;
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        sum += if e.file_type()?.is_dir() { size(&e.path())? } else { e.metadata()?.len() };
    }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn small_computers_do_less_at_once() {
        const GB: u64 = 1 << 30;
        for (cores, memory, n) in [(16, 32 * GB, 4), (16, 16 * GB - (GB / 2), 3), (4, 16 * GB, 2), (16, 8 * GB - (GB / 4), 1), (2, 16 * GB, 1), (8, 4 * GB, 1), (1, 0, 1)] {
            assert_eq!(enough(cores, memory), n, "{cores} {memory}");
        }
        assert!(os::memory() > GB);
    }

    #[test]
    fn divides_evenly() {
        for n in ["classes", "classes2", "classes37"] {
            assert!(is_code(n));
        }
        for n in ["classes1", "classes02", "classesX", "assets", "classes2x"] {
            assert!(!is_code(n), "{n}");
        }
        let all = |v: &[u64]| v.iter().enumerate().map(|(i, s)| (i.to_string(), *s)).collect::<Vec<_>>();
        assert_eq!(divide(all(&[9, 1, 8, 2]), 2), [["0", "1"], ["2", "3"]]);
        assert_eq!(divide(all(&[5, 5]), 4).len(), 2);
    }

    /// Every file under `dir` but what APKEditor compiled on the way.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if e.file_name() == ".cache" {
                } else if p.is_dir() {
                    walk(root, &p, out);
                } else {
                    out.insert(p.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&p).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    fn entries(apk: &Path) -> Vec<(String, Vec<u8>)> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(apk).unwrap()).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut b = Vec::new();
                io::copy(&mut f, &mut b).unwrap();
                (f.name().to_string(), b)
            })
            .collect()
    }

    #[test]
    fn an_unclear_version_is_not_guessed() {
        let w = export::work_folder().unwrap();
        let of = |inner: &str| {
            std::fs::write(w.path().join("AndroidManifest.xml"), format!("<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"><!-- <uses-sdk/> -->{inner}</manifest>")).unwrap();
            basis(w.path()).map(|b| String::from_utf8(b[0].1.clone()).unwrap())
        };
        assert!(of("<uses-sdk android:targetSdkVersion=\"36\" android:minSdkVersion=\"26\"/>").unwrap().contains("\"26\""));
        assert!(!of("").unwrap().contains("uses-sdk"));
        assert!(of("<uses-sdk android:minSdkVersion=\"@integer/min\"/>").is_none());
        assert!(of("<uses-sdk/><uses-sdk/>").is_none() && of("<broken").is_none());
        std::fs::remove_file(w.path().join("AndroidManifest.xml")).unwrap();
        assert!(basis(w.path()).is_none());
    }

    /// With the real APKEditor: an app with five dex files, done in one go and in parts.
    #[test]
    fn parts_make_the_same() {
        let Some(java) = export::find_java() else {
            assert!(std::env::var_os("CI").is_none(), "no Java");
            return;
        };
        let (w, go) = (export::work_folder().unwrap(), AtomicBool::new(false));
        // The name must not matter to the program that makes the links
        let dir = w.path().join("a & b%TEMP% (1)");
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/case.apk"), dir.join("in.apk")).unwrap();
        decompile(&java, &dir, "in.apk", "raw", 1, &go).unwrap();
        let src = dir.join("src");
        for (n, d) in ["classes", "classes2", "classes3", "classes4", "classes5"].iter().enumerate() {
            let d = src.join("smali").join(d).join("t");
            std::fs::create_dir_all(&d).unwrap();
            for i in 0..=n {
                let (this, next) = (format!("Lt/C{n}x{i};"), format!("Lt/C{}x0;", (n + 1) % 5));
                let s = format!(".class public {this}\n.super Ljava/lang/Object;\n\n.method public static a()V\n    .registers 1\n    const v0, 0x7f010000\n    invoke-static {{}}, {next}->a()V\n    return-void\n.end method\n");
                std::fs::write(d.join(format!("C{n}x{i}.smali")), s).unwrap();
            }
        }
        let before = files(&src);
        compile(&java, &dir, "one.apk", 1, &go).unwrap();
        // As left by a program that was ended while it compiled
        let left = dir.join(PARTS).join("0");
        std::fs::create_dir_all(&left).unwrap();
        os::link_dir(&left, "classes", &["..", "..", "src", "smali", "classes"].join(std::path::MAIN_SEPARATOR_STR)).unwrap();
        assert!(left.join("classes/t").is_dir());
        compile(&java, &dir, "parts.apk", 4, &go).unwrap();
        assert!(before == files(&src), "what the user edits is only read");
        assert!(!src.join(".cache").exists() && !dir.join(PARTS).exists());
        let one = entries(&dir.join("one.apk"));
        assert!(one == entries(&dir.join("parts.apk")));
        assert_eq!(one.iter().filter(|e| e.0.starts_with("classes")).count(), 5);

        // An edit counts even when it is as old as what was compiled before
        let edited = src.join("smali/classes3/t/C2x1.smali");
        let text = std::fs::read_to_string(&edited).unwrap();
        std::fs::write(&edited, text.replace("0x7f010000", "0x7f010001")).unwrap();
        compile(&java, &dir, "edited.apk", 4, &go).unwrap();
        let changed: Vec<_> = entries(&dir.join("edited.apk")).into_iter().zip(&one).filter(|(a, b)| a != *b).map(|(a, _)| a.0).collect();
        assert_eq!(changed, ["classes3.dex"]);

        // A mistake is found, told as without parts, and leaves nothing behind
        std::fs::write(&edited, text.replace("return-void", "return-vojd")).unwrap();
        let (a, b) = (compile(&java, &dir, "bad.apk", 1, &go).unwrap_err().to_string(), compile(&java, &dir, "bad.apk", 4, &go).unwrap_err().to_string());
        assert!(a == b && a.contains("C2x1.smali"), "{a}\n{b}");
        assert!(!src.join(".cache").exists() && !dir.join(PARTS).exists() && !dir.join("bad.apk").exists() && edited.is_file());
        let e = compile(&java, &dir, "bad.apk", 4, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);

        for mode in ["raw", "xml"] {
            let mut made = Vec::new();
            for jobs in [1, 4] {
                std::fs::remove_dir_all(&src).unwrap();
                decompile(&java, &dir, "one.apk", mode, jobs, &go).unwrap();
                assert!(!dir.join(PARTS).exists() && !src.join("dex").exists());
                made.push(files(&src));
            }
            // The oldest Android version decides the format of the code
            let manifest = src.join("AndroidManifest.xml");
            let text = std::fs::read_to_string(&manifest).unwrap_or_default();
            let at = text.find("minSdkVersion=\"").map(|i| i + 15);
            for min in if mode == "raw" { vec![""] } else { vec!["21", "28", "30", "35", "36"] } {
                if !min.is_empty() {
                    let at = at.unwrap();
                    let end = at + text[at..].find('"').unwrap();
                    std::fs::write(&manifest, format!("{}{min}{}", &text[..at], &text[end..])).unwrap();
                }
                compile(&java, &dir, "a.apk", 1, &go).unwrap();
                compile(&java, &dir, "b.apk", 4, &go).unwrap();
                assert!(entries(&dir.join("a.apk")) == entries(&dir.join("b.apk")), "{mode} {min}");
            }
            assert!(made[0] == made[1], "{mode}");
            assert_eq!(made[0].keys().filter(|p| p.extension() == Some(OsStr::new("smali"))).count(), 15);
        }
    }

    thread_local! {
        /// Makes `decompile` lose a file of the faster way, as if two classes had got the same one; then how often it did
        static LOSE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    }

    pub fn lose_one(src: &Path) {
        if let Some(n) = LOSE.get() {
            LOSE.set(Some(n + 1));
            let one = files(&src.join("smali")).into_keys().find(|p| p.extension() == Some(OsStr::new("smali"))).unwrap();
            std::fs::remove_file(src.join("smali").join(one)).unwrap();
        }
    }

    #[test]
    fn classes_are_counted() {
        let dex = |version: &str, size: u32, n: u32| {
            let mut d = vec![0u8; 120];
            d[..8].copy_from_slice(format!("dex\n{version}\0").as_bytes());
            d[32..36].copy_from_slice(&size.to_le_bytes());
            d[96..100].copy_from_slice(&n.to_le_bytes());
            d
        };
        assert_eq!(classes(&dex("039", 120, 7)), Some(7));
        assert_eq!(classes(&[dex("041", 120, 7), dex("041", 120, 5)].concat()), Some(12));
        assert_eq!(classes(&dex("041", 0, 7)[..100]), None);
        assert_eq!(classes(&[dex("041", 120, 7), vec![1; 200]].concat()), None);
    }

    /// Names that Windows takes for the same or does not allow, in every folder: the faster way of
    /// naming files gives the same as APKEditor's own, and a class that got lost would be noticed.
    #[test]
    #[cfg(windows)]
    fn no_class_is_lost_to_its_name() {
        let Some(java) = export::find_java() else {
            assert!(std::env::var_os("CI").is_none(), "no Java");
            return;
        };
        let (w, go) = (export::work_folder().unwrap(), AtomicBool::new(false));
        let dir = w.path().join("a & b");
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/case.apk"), dir.join("in.apk")).unwrap();
        decompile(&java, &dir, "in.apk", "raw", 1, &go).unwrap();
        let mut names: Vec<String> = ["aux", "AUX", "Con", "nul", "COM1", "a_1", "A_1", "a-1", "A-1", "a$b", "A$B", "σ", "ς", "Σ", "é", "É", "e\u{301}", "K", "k", "\u{212a}", "ı", "i", "I", "İ", "ß", "ẞ", "가", "ſ", "s", "S", "ǆ", "ǅ"].map(String::from).into();
        let letters = ["a", "A", "b", "B"];
        names.extend(letters.map(String::from));
        names.extend(letters.iter().flat_map(|a| letters.map(|b| format!("{a}{b}"))));
        names.extend(["x".repeat(240), "X".repeat(240), "x".repeat(300), "X".repeat(300), "x".repeat(299) + "y"]);
        let mut n = 0;
        for dex in ["classes", "classes2", "classes3", "classes4"] {
            let to = dir.join("src/smali").join(dex);
            std::fs::create_dir_all(&to).unwrap();
            for folder in ["", "a/", "A/", "aux/", "AUX/", "a/b/", "A/B/", "σ/", "ς/"] {
                for name in &names {
                    std::fs::write(to.join(format!("f{n}.smali")), format!(".class public L{folder}{name};\n.super Ljava/lang/Object;\n\n.field public static final id:I = {n:#x}\n")).unwrap();
                    n += 1;
                }
            }
        }
        compile(&java, &dir, "all.apk", 4, &go).unwrap();
        let src = dir.join("src");
        for jobs in [1, 4] {
            std::fs::remove_dir_all(&src).unwrap();
            decompile_with(&java, false, &dir, "all.apk", "raw", jobs, &go).unwrap();
            let own = files(&src);
            assert_eq!(own.keys().filter(|p| p.extension() == Some(OsStr::new("smali"))).count(), n);
            assert!(complete(&dir.join("all.apk"), &src).unwrap());

            std::fs::remove_dir_all(&src).unwrap();
            decompile_with(&java, true, &dir, "all.apk", "raw", jobs, &go).unwrap();
            assert!(own == files(&src), "{jobs}");

            std::fs::remove_dir_all(&src).unwrap();
            LOSE.set(Some(0));
            decompile(&java, &dir, "all.apk", "raw", jobs, &go).unwrap();
            assert_eq!(LOSE.replace(None), Some(1));
            assert!(own == files(&src), "done again by APKEditor alone");
            assert!(!dir.join("names.jar").exists() && !dir.join(PARTS).exists());
        }
        let one = files(&src.join("smali")).into_keys().next().unwrap();
        std::fs::remove_file(src.join("smali").join(one)).unwrap();
        assert!(!complete(&dir.join("all.apk"), &src).unwrap());
    }

    /// Takes minutes. RAPPS_BIG is a folder with `in.apk`, which gets the results; RAPPS_JOBS how many at once.
    /// With RAPPS_ORIGINAL only APKEditor itself names the files.
    /// To compare two results: `src/smali` must be the same file by file, and so must every entry of
    /// `out.apk` but resources.arsc. For that one compare `aapt2 dump resources out.apk`, see above.
    #[test]
    #[ignore]
    fn large_app() {
        let (dir, java, go) = (PathBuf::from(std::env::var("RAPPS_BIG").unwrap()), export::find_java().unwrap(), AtomicBool::new(false));
        let jobs = std::env::var("RAPPS_JOBS").map_or_else(|_| jobs(), |n| n.parse().unwrap());
        let t = std::time::Instant::now();
        if std::env::var_os("RAPPS_ORIGINAL").is_some() {
            decompile_with(&java, false, &dir, "in.apk", "xml", jobs, &go).unwrap();
        } else {
            decompile_with(&java, cfg!(windows), &dir, "in.apk", "xml", jobs, &go).unwrap();
            println!("every class is there: {} after {:.0?}", complete(&dir.join("in.apk"), &dir.join("src")).unwrap(), t.elapsed());
        }
        println!("{jobs} at once: decompiled in {:.0?}", t.elapsed());
        let t = std::time::Instant::now();
        compile(&java, &dir, "out.apk", jobs, &go).unwrap();
        println!("{jobs} at once: compiled in {:.0?}", t.elapsed());
    }
}
