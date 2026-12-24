//! Everything this program writes stays in its own folder, so that deleting the folder leaves
//! nothing behind: `data` (settings, signing key, jadx's cache), `work` (decompiled apps) and
//! `temp`. In `data`: column widths in columns.txt (one line, a number per
//! column or `-` for automatic) and the places of jadx-gui (jadx.txt)
//! and of the project folders (projects.txt), if the user chose one.

use crate::os;
use std::path::{Path, PathBuf};

pub type Widths = [Option<f32>; 5];

/// The folder this program is in.
fn beside() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

/// The folder everything is written to: the one this program is in, except for a Mac app, which
/// must not change its own bundle.
pub fn home() -> PathBuf {
    os::bundle().and_then(|_| os::app_data()).unwrap_or_else(beside)
}

/// The folder with what comes along with this program (jre, platform-tools).
pub fn program() -> PathBuf {
    os::bundle().map(|b| b.join("Contents/Resources")).unwrap_or_else(beside)
}

pub fn dir() -> PathBuf {
    home().join("data")
}

pub fn path() -> PathBuf {
    dir().join("columns.txt")
}

/// Takes over what earlier versions kept elsewhere on the PC. Only for the packaged program: a
/// development build's folder is emptied by `cargo clean`.
#[cfg(windows)]
pub fn take_over() {
    if !home().join("jre").is_dir() {
        return;
    }
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    if let Some(d) = var("APPDATA") {
        take_settings(&d.join("rapps"), &dir());
    }
    if let Some(d) = var("USERPROFILE") {
        take_projects(&d.join("rapps"), &home().join("work"));
    }
    drop_copies(&std::env::temp_dir().join("rapps-decompile"));
}

#[cfg(any(windows, test))]
fn take_settings(old: &Path, new: &Path) {
    // The key and its certificate only work together, and an existing pair is never replaced
    for group in [&["signing-key.der", "signing-cert.der"][..], &["columns.txt"], &["jadx.txt"], &["projects.txt"]] {
        if group.iter().any(|n| !old.join(n).is_file() || new.join(n).exists()) {
            continue;
        }
        let copied = std::fs::create_dir_all(new).and_then(|_| group.iter().try_for_each(|n| std::fs::copy(old.join(n), new.join(n)).map(|_| ())));
        let same = || group.iter().all(|n| std::fs::read(old.join(n)).ok().is_some_and(|a| std::fs::read(new.join(n)).is_ok_and(|b| a == b)));
        // Removed in the old place only once it is safe in the new one
        let from = if copied.is_ok() && same() { old } else { new };
        for n in group {
            let _ = std::fs::remove_file(from.join(n));
        }
    }
    let _ = std::fs::remove_file(old.join("jadx-no-res.json"));
    // Only when empty
    let _ = std::fs::remove_dir(old);
}

#[cfg(any(windows, test))]
fn take_projects(old: &Path, new: &Path) {
    for d in std::fs::read_dir(old).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d.join("project.txt").is_file()) {
        let to = new.join(d.file_name().unwrap_or_default());
        if !to.exists() && std::fs::create_dir_all(new).is_ok() {
            // Fails on another drive: then it stays where it is
            let _ = std::fs::rename(&d, to);
        }
    }
    let _ = std::fs::remove_dir(old);
}

/// Removes the APK copies the first versions made; anything else in there is kept.
#[cfg(any(windows, test))]
fn drop_copies(old: &Path) {
    for d in std::fs::read_dir(old).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d.join("source.txt").is_file()) {
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|x| x == "apk") || f.ends_with("source.txt") {
                let _ = std::fs::remove_file(f);
            }
        }
        let _ = std::fs::remove_dir(d);
    }
    let _ = std::fs::remove_dir(old);
}

/// Automatic widths when the file is missing or damaged.
pub fn load(path: &Path, min: f32) -> Widths {
    std::fs::read_to_string(path).ok().and_then(|s| parse(&s, min)).unwrap_or_default()
}

fn parse(s: &str, min: f32) -> Option<Widths> {
    let v: Option<Vec<Option<f32>>> = s
        .split_whitespace()
        .map(|t| match t {
            "-" => Some(None),
            _ => t.parse::<f32>().ok().filter(|w| w.is_finite()).map(|w| Some(w.clamp(min, 10_000.0))),
        })
        .collect();
    v?.try_into().ok()
}

pub fn save(path: &Path, w: &Widths) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let line: Vec<String> = w.iter().map(|w| w.map_or("-".to_string(), |w| format!("{w:.1}"))).collect();
    std::fs::write(path, line.join(" ") + "\n")
}

pub fn load_path(path: &Path) -> Option<PathBuf> {
    let s = std::fs::read_to_string(path).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// `None` goes back to the default.
pub fn save_path(path: &Path, value: Option<&Path>) -> std::io::Result<()> {
    let Some(value) = value else {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let text = value.to_str().ok_or_else(|| std::io::Error::other("경로에 저장할 수 없는 문자가 있습니다."))?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_places_are_taken_over() {
        let w = crate::export::work_folder().unwrap();
        let put = |p: &str, text: &str| {
            let p = w.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let get = |p: &str| std::fs::read_to_string(w.path().join(p)).ok();
        for (p, t) in [("s/signing-key.der", "k"), ("s/signing-cert.der", "c"), ("s/columns.txt", "old"), ("s/jadx-no-res.json", "{}"), ("d/columns.txt", "new")] {
            put(p, t);
        }
        take_settings(&w.path().join("s"), &w.path().join("d"));
        assert_eq!((get("d/signing-key.der").as_deref(), get("d/signing-cert.der").as_deref()), (Some("k"), Some("c")));
        assert_eq!((get("d/columns.txt").as_deref(), get("s/columns.txt").as_deref()), (Some("new"), Some("old")), "never replaced, never lost");
        assert!(get("s/signing-key.der").is_none() && get("s/jadx-no-res.json").is_none());
        // Another key stays where it is
        put("s/signing-key.der", "k2");
        put("s/signing-cert.der", "c2");
        take_settings(&w.path().join("s"), &w.path().join("d"));
        assert_eq!((get("d/signing-key.der").as_deref(), get("s/signing-key.der").as_deref()), (Some("k"), Some("k2")));

        for (p, t) in [("p/a/project.txt", "x"), ("p/a/src/f", "edited"), ("p/b/project.txt", "old"), ("p/mine/note", "n"), ("w/b/project.txt", "new")] {
            put(p, t);
        }
        take_projects(&w.path().join("p"), &w.path().join("w"));
        assert_eq!(get("w/a/src/f").as_deref(), Some("edited"));
        assert_eq!((get("w/b/project.txt").as_deref(), get("p/b/project.txt").as_deref()), (Some("new"), Some("old")));
        assert!(get("p/mine/note").is_some() && get("p/a/project.txt").is_none());

        for (p, t) in [("t/a/base.apk", "x"), ("t/a/source.txt", "x"), ("t/b/base.apk", "x"), ("t/b/source.txt", "x"), ("t/b/note", "n"), ("t/c/base.apk", "x")] {
            put(p, t);
        }
        drop_copies(&w.path().join("t"));
        assert!(!w.path().join("t/a").exists() && get("t/b/note").is_some() && get("t/c/base.apk").is_some());
    }

    #[test]
    fn damaged_files_are_ignored() {
        assert_eq!(parse("120.5 - 3 - 700\n", 48.0), Some([Some(120.5), None, Some(48.0), None, Some(700.0)]));
        for bad in ["", "1 2 3", "1 2 3 4 5 6", "a - - - -", "NaN - - - -", "inf - - - -"] {
            assert_eq!(parse(bad, 48.0), None, "{bad}");
        }
    }
}
