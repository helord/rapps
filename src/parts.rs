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
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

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

/// Removes what a run that was ended by force left in the folder `dir`. Links in it are removed, not followed.
fn clear_parts(dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(dir.join(PARTS)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A new one in the folder `dir`.
fn parts_folder(dir: &Path) -> io::Result<export::Folder> {
    clear_parts(dir)?;
    export::new_folder(dir, PARTS)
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

/// Compiles `src` in the folder `dir` into the file `to` there. Code that is the same as the last
/// time is not compiled again, see [`Code`].
pub fn compile(java: &Path, dir: &Path, to: &str, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    const FAIL: &str = "컴파일하지 못했습니다.";
    let src = dir.join("src");
    // Compiled code that APKEditor would take instead of compiling. It goes by the time of the files,
    // which could hide an edit, so only what is put here is left to it
    let cache = src.join(".cache");
    let clean = || match std::fs::remove_dir_all(&cache) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    clean()?;
    clear_parts(dir)?;
    let run = || {
        let basis = basis(&src);
        let code = read_code(&src, basis.as_deref(), cancel)?;
        let kept = dir.join(KEPT);
        let changed = reuse(&kept, &cache, code.clone())?;
        if let Some(basis) = &basis {
            compile_code(java, dir, &cache, basis, changed.clone(), jobs, cancel)?;
        }
        #[cfg(test)]
        tests::meanwhile();
        export::apkeditor(java, dir, &["b", "-f", "-i", "src", "-o", to], cancel, FAIL)?;
        keep(&kept, &src, &cache, basis.as_deref(), &code, &changed, cancel)
    };
    let r = run();
    let _ = clean();
    r
}

/// Compiled code of the last time, in the project's folder: `classes2.dex` and so on, each with a
/// `.txt` that says what it was made from and what is in it.
const KEPT: &str = ".rapps-dex";

/// One folder of smali files, which becomes one dex file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Code {
    name: String,
    size: u64,
    /// Of the names and the whole content of all files, and of everything else that decides the
    /// result. Never the time of a file: that does not tell every edit. `None` when it is not clear
    /// what the result depends on; then it is always compiled.
    mark: Option<String>,
    /// Before the first file was read
    read: SystemTime,
}

fn hex(d: ring::digest::Digest) -> String {
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Adds everything below `dir` to `sum`, always in the same order. Returns the bytes of the files,
/// and whether there are only plain files and folders. A `.DS_Store`, which the Finder of a Mac leaves
/// in the folders it shows, does not count: APKEditor compiles only the smali files.
fn read_all(dir: &Path, sum: &mut ring::digest::Context, cancel: &AtomicBool) -> io::Result<(u64, bool)> {
    let mut all = std::fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    all.sort_by_key(|e| e.file_name());
    let (mut size, mut plain) = (0, true);
    for e in all {
        export::check(cancel)?;
        let (kind, name) = (e.file_type()?, e.file_name());
        if kind.is_file() && name == ".DS_Store" {
            continue;
        }
        let mut add = |what: u8, len: usize| {
            let name = name.as_encoded_bytes();
            sum.update(&[what]);
            sum.update(&(name.len() as u64).to_le_bytes());
            sum.update(name);
            sum.update(&(len as u64).to_le_bytes());
        };
        if kind.is_dir() {
            add(b'd', 0);
            let (s, p) = read_all(&e.path(), sum, cancel)?;
            sum.update(b"e");
            size += s;
            plain &= p;
        } else if kind.is_file() {
            let d = std::fs::read(e.path())?;
            add(b'f', d.len());
            sum.update(&d);
            size += d.len() as u64;
        } else {
            plain = false;
        }
    }
    Ok((size, plain))
}

fn read_one(src: &Path, name: &str, basis: Option<&[Part]>, cancel: &AtomicBool) -> io::Result<Code> {
    let read = SystemTime::now();
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    // Another version of APKEditor may compile differently
    sum.update(ring::digest::digest(&ring::digest::SHA256, export::APKEDITOR).as_ref());
    for d in std::iter::once(name.as_bytes()).chain(basis.into_iter().flatten().flat_map(|(n, d)| [n.as_bytes(), d])) {
        sum.update(&(d.len() as u64).to_le_bytes());
        sum.update(d);
    }
    let (size, plain) = read_all(&src.join("smali").join(name), &mut sum, cancel)?;
    Ok(Code { name: name.to_string(), size, mark: (plain && basis.is_some()).then(|| hex(sum.finish())), read })
}

/// Reads all code, some folders at the same time.
fn read_code(src: &Path, basis: Option<&[Part]>, cancel: &AtomicBool) -> io::Result<Vec<Code>> {
    let mut names = Vec::new();
    for e in std::fs::read_dir(src.join("smali")).into_iter().flatten() {
        let e = e?;
        // Anything else is left to APKEditor
        if let Some(n) = e.file_name().to_str().filter(|n| is_code(n))
            && e.file_type()?.is_dir()
        {
            names.push(n.to_string());
        }
    }
    names.sort();
    read_these(src, &names, basis, cancel)
}

fn read_these(src: &Path, names: &[String], basis: Option<&[Part]>, cancel: &AtomicBool) -> io::Result<Vec<Code>> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut out = Vec::new();
        while let Some(n) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
            out.push(read_one(src, n, basis, cancel)?);
        }
        Ok(out)
    };
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 4);
    let mut all = Vec::new();
    std::thread::scope(|s| {
        let runs: Vec<_> = (0..at_once).map(|_| s.spawn(work)).collect();
        for r in runs {
            all.extend(r.join().unwrap_or_else(|_| Err(io::Error::other("코드를 읽지 못했습니다.")))?);
        }
        io::Result::Ok(())
    })?;
    all.sort_by(|a: &Code, b| a.name.cmp(&b.name));
    Ok(all)
}

/// What the `.txt` next to a kept dex file says.
fn note(mark: &str, dex: &[u8]) -> String {
    format!("{mark}\n{}\n", hex(ring::digest::digest(&ring::digest::SHA256, dex)))
}

/// Puts the dex files that are still right into `cache`, and returns the code that has to be compiled.
fn reuse(kept: &Path, cache: &Path, code: Vec<Code>) -> io::Result<Vec<Code>> {
    let mut changed = Vec::new();
    for c in code {
        let read = |x: &str| std::fs::read(kept.join(format!("{}.{x}", c.name))).ok();
        let same = c.mark.as_ref().and_then(|m| read("dex").filter(|d| read("txt").is_some_and(|t| t == note(m, d).as_bytes())));
        let Some(dex) = same else {
            changed.push(c);
            continue;
        };
        std::fs::create_dir_all(cache)?;
        let mut f = std::fs::File::create(cache.join(format!("{}.dex", c.name)))?;
        f.write_all(&dex)?;
        // APKEditor compiles again what is newer than this: an edit made since the files were read
        // still counts. The clock of the files may be a little behind.
        f.set_modified(c.read - Duration::from_secs(2))?;
    }
    Ok(changed)
}

/// Keeps what was compiled for the next time, unless the code was edited meanwhile: then it is not
/// clear which of the two went into it. Nothing depends on this, so not being able to is no failure.
fn keep(kept: &Path, src: &Path, cache: &Path, basis: Option<&[Part]>, all: &[Code], changed: &[Code], cancel: &AtomicBool) -> io::Result<()> {
    // Of code that is gone
    for e in std::fs::read_dir(kept).into_iter().flatten().flatten() {
        let stem = e.path().file_stem().map(|n| n.to_string_lossy().into_owned());
        if !stem.is_some_and(|n| all.iter().any(|c| c.name == n)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let names: Vec<String> = changed.iter().filter(|c| c.mark.is_some()).map(|c| c.name.clone()).collect();
    let after = match read_these(src, &names, basis, cancel) {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(e),
        r => r.unwrap_or_default(),
    };
    for c in changed {
        let (dex, txt) = (kept.join(format!("{}.dex", c.name)), kept.join(format!("{}.txt", c.name)));
        // Without it the dex file counts for nothing
        let _ = std::fs::remove_file(&txt);
        let same = after.iter().find(|a| a.name == c.name && a.mark == c.mark).and_then(|a| a.mark.as_ref());
        let made = std::fs::read(cache.join(format!("{}.dex", c.name)));
        let stored = match (same, made) {
            (Some(mark), Ok(d)) => std::fs::create_dir_all(kept).and_then(|()| std::fs::write(&dex, &d)).and_then(|()| std::fs::write(&txt, note(mark, &d))),
            _ => Err(io::ErrorKind::NotFound.into()),
        };
        if stored.is_err() {
            let _ = std::fs::remove_file(&txt);
            let _ = std::fs::remove_file(&dex);
        }
    }
    Ok(())
}

/// A file of a part, and what is in it.
type Part = (&'static str, Vec<u8>);

/// What a part needs besides its code: the oldest Android version of the app decides the format of
/// the dex files. `None` when that is not clear.
fn basis(src: &Path) -> Option<Vec<Part>> {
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

/// Compiles `code` in parts into `cache`. What is too little to divide is left to APKEditor.
fn compile_code(java: &Path, dir: &Path, cache: &Path, basis: &[Part], code: Vec<Code>, jobs: usize, cancel: &AtomicBool) -> io::Result<()> {
    if jobs < 2 || code.len() < 2 {
        return Ok(());
    }
    let code = code.into_iter().map(|c| (c.name, c.size)).collect();
    let mode = if basis.len() == 1 { "raw" } else { "xml" };
    let parts = parts_folder(dir)?;
    let mut links = Links(Vec::new());
    let mut all = Vec::new();
    for (i, names) in divide(code, jobs).into_iter().enumerate() {
        let p = parts.path().join(i.to_string());
        let smali = p.join("src/smali");
        std::fs::create_dir_all(&smali)?;
        for (name, data) in basis {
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
        /// What the user does while `compile` runs, after the code was read
        static MEANWHILE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    pub fn meanwhile() {
        if let Some(f) = MEANWHILE.take() {
            f();
        }
    }

    /// With the real APKEditor: whatever happens to the code or to what was kept, the APK is the same
    /// as when everything is compiled, and only what changed is compiled.
    #[test]
    fn unchanged_code_is_not_compiled_again() {
        let Some(java) = export::find_java() else {
            assert!(std::env::var_os("CI").is_none(), "no Java");
            return;
        };
        let (w, go) = (export::work_folder().unwrap(), AtomicBool::new(false));
        let dir = w.path().join("a & b");
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/case.apk"), dir.join("in.apk")).unwrap();
        decompile(&java, &dir, "in.apk", "xml", 1, &go).unwrap();
        let (smali, kept, manifest) = (dir.join("src/smali"), dir.join(KEPT), dir.join("src/AndroidManifest.xml"));
        let class = |name: &str, n: u32| format!(".class public Lt/{name};\n.super Ljava/lang/Object;\n\n.method public static a()I\n    .registers 1\n    const v0, {n:#010x}\n    return v0\n.end method\n");
        let put = |dex: &str, name: &str, n: u32| {
            std::fs::create_dir_all(smali.join(dex).join("t")).unwrap();
            std::fs::write(smali.join(dex).join(format!("t/{name}.smali")), class(name, n)).unwrap();
        };
        for (i, d) in ["classes", "classes2", "classes3", "classes4"].iter().enumerate() {
            put(d, &format!("A{i}"), 0x10000 + i as u32);
            put(d, &format!("B{i}"), 0x20000 + i as u32);
        }
        // When each kept file was made
        let times = || std::fs::read_dir(&kept).into_iter().flatten().flatten().filter(|e| e.path().extension() == Some(OsStr::new("dex"))).map(|e| (e.path().file_stem().unwrap().to_str().unwrap().to_string(), e.metadata().unwrap().modified().unwrap())).collect::<BTreeMap<_, _>>();
        // Compiles with what is kept and then without; returns what the first compiled
        let check = |what: &str, jobs: usize| {
            let before = times();
            let own = files(&dir.join("src"));
            compile(&java, &dir, "now.apk", jobs, &go).unwrap();
            let after = times();
            assert!(own == files(&dir.join("src")) && !dir.join("src/.cache").exists(), "{what}");
            let aside = dir.join("aside");
            if kept.exists() {
                std::fs::rename(&kept, &aside).unwrap();
            }
            compile(&java, &dir, "all.apk", 1, &go).unwrap();
            let _ = std::fs::remove_dir_all(&kept);
            if aside.exists() {
                std::fs::rename(&aside, &kept).unwrap();
            }
            assert!(std::fs::read(dir.join("now.apk")).unwrap() == std::fs::read(dir.join("all.apk")).unwrap(), "{what}");
            after.into_iter().filter(|(n, t)| before.get(n) != Some(t)).map(|(n, _)| n).collect::<Vec<_>>()
        };
        const ALL: [&str; 4] = ["classes", "classes2", "classes3", "classes4"];
        assert_eq!(check("first", 4), ALL);
        assert!(check("nothing changed", 4).is_empty());
        assert!(check("nothing changed, one at a time", 1).is_empty());

        // What the Finder leaves does not count, and an edit next to it still does
        let finder = [smali.join("classes/.DS_Store"), smali.join("classes3/t/.DS_Store")];
        finder.iter().for_each(|f| std::fs::write(f, "Bud1").unwrap());
        assert!(check("Finder files", 4).is_empty());
        std::fs::write(&finder[1], "Bud1 again").unwrap();
        assert!(check("Finder files changed", 1).is_empty());
        put("classes3", "A2", 0x70002);
        assert_eq!(check("edited next to a Finder file", 4), ["classes3"]);
        put("classes3", "A2", 0x10002);
        assert_eq!(check("edited back next to a Finder file", 4), ["classes3"]);
        finder.iter().for_each(|f| std::fs::remove_file(f).unwrap());
        assert!(check("Finder files removed", 4).is_empty());
        // Any other name does
        let other = smali.join("classes2/t/x.DS_Store");
        std::fs::write(&other, "Bud1").unwrap();
        assert_eq!(check("almost a Finder file", 4), ["classes2"]);
        std::fs::remove_file(&other).unwrap();
        assert_eq!(check("almost a Finder file removed", 4), ["classes2"]);

        // Same length, and the time of the file put back
        let f = smali.join("classes3/t/A2.smali");
        let time = std::fs::metadata(&f).unwrap().modified().unwrap();
        put("classes3", "A2", 0x30002);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        assert_eq!(check("edited", 4), ["classes3"]);
        put("classes3", "A2", 0x10002);
        assert_eq!(check("edited back", 4), ["classes3"]);
        // A file that looks newer than anything
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(SystemTime::now() + Duration::from_secs(86400)).unwrap();
        check("from the future", 4);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();

        put("classes2", "New", 7);
        assert_eq!(check("added", 4), ["classes2"]);
        std::fs::remove_file(smali.join("classes2/t/New.smali")).unwrap();
        assert_eq!(check("removed", 4), ["classes2"]);
        std::fs::rename(smali.join("classes/t/B0.smali"), smali.join("classes4/t/B0.smali")).unwrap();
        assert_eq!(check("moved to another dex", 4), ["classes", "classes4"]);
        put("classes5", "C", 9);
        assert_eq!(check("a new dex", 4), ["classes5"]);
        std::fs::remove_dir_all(smali.join("classes5")).unwrap();
        assert!(check("a dex removed", 4).is_empty() && !kept.join("classes5.dex").exists() && !kept.join("classes5.txt").exists());
        // Two folders change places
        let of = |n: &str| smali.join(n);
        std::fs::rename(of("classes2"), of("x")).unwrap();
        std::fs::rename(of("classes3"), of("classes2")).unwrap();
        std::fs::rename(of("x"), of("classes3")).unwrap();
        assert_eq!(check("swapped", 4), ["classes2", "classes3"]);

        // The oldest Android version decides the format of all code; other settings do not
        let text = std::fs::read_to_string(&manifest).unwrap();
        let at = text.find("minSdkVersion=\"").unwrap() + 15;
        let end = at + text[at..].find('"').unwrap();
        std::fs::write(&manifest, format!("{}35{}", &text[..at], &text[end..])).unwrap();
        assert_eq!(check("minSdkVersion", 4), ALL);
        std::fs::write(&manifest, &text).unwrap();
        assert_eq!(check("minSdkVersion back", 1), ALL);
        std::fs::write(&manifest, text.replacen("<application", "<uses-permission android:name=\"a.b.C\" />\n  <application", 1)).unwrap();
        assert!(check("a permission", 4).is_empty());
        std::fs::write(&manifest, &text).unwrap();

        // What is kept is damaged, or not what it claims to be
        std::fs::write(kept.join("classes.dex"), b"dex\n035\0").unwrap();
        std::fs::copy(kept.join("classes3.dex"), kept.join("classes2.dex")).unwrap();
        std::fs::write(kept.join("classes3.txt"), "").unwrap();
        std::fs::remove_file(kept.join("classes4.txt")).unwrap();
        assert_eq!(check("damaged", 4), ALL);
        std::fs::remove_dir_all(&kept).unwrap();
        std::fs::write(&kept, "in the way").unwrap();
        compile(&java, &dir, "now.apk", 4, &go).unwrap();
        assert!(std::fs::read(dir.join("now.apk")).unwrap() == std::fs::read(dir.join("all.apk")).unwrap(), "nothing can be kept");
        std::fs::remove_file(&kept).unwrap();
        check("kept again", 4);

        // An edit while it runs goes into this APK, and is not mixed up with the code before it
        let (g, first) = (of("classes3/t/A1.smali"), class("A1", 0x50001));
        assert!(g.is_file());
        MEANWHILE.set(Some(Box::new(move || std::fs::write(&g, first).unwrap())));
        compile(&java, &dir, "during.apk", 4, &go).unwrap();
        assert!(MEANWHILE.take().is_none());
        compile(&java, &dir, "now.apk", 4, &go).unwrap();
        assert!(std::fs::read(dir.join("during.apk")).unwrap() == std::fs::read(dir.join("now.apk")).unwrap());
        check("after an edit while it ran", 4);
        put("classes3", "A1", 0x10001);
        check("and back", 4);
        // Also when that folder was compiled in the same run
        put("classes3", "B1", 0x60001);
        let (g, second) = (of("classes3/t/A1.smali"), class("A1", 0x40001));
        MEANWHILE.set(Some(Box::new(move || std::fs::write(&g, second).unwrap())));
        compile(&java, &dir, "during.apk", 4, &go).unwrap();
        assert!(!kept.join("classes3.txt").exists() && !kept.join("classes3.dex").exists(), "not clear what is in it");
        check("after two edits", 4);

        // A mistake is still found, and what was kept before stays right
        put("classes", "A0", 1);
        let bad = of("classes2/t/A2.smali");
        let good = std::fs::read(&bad).unwrap();
        std::fs::write(&bad, "nonsense").unwrap();
        assert!(compile(&java, &dir, "bad.apk", 4, &go).unwrap_err().to_string().contains("A2.smali") && !dir.join("bad.apk").exists());
        std::fs::write(&bad, good).unwrap();
        assert_eq!(check("mended", 4), ["classes"]);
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
