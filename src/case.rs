//! Files of an APK whose names differ only in upper and lower case, such as res/x6.xml and
//! res/X6.xml in apps with shortened resource names. The disks of Windows and Macs take them for
//! one file. APKEditor gives them other names on Windows, but does not notice on a Mac (it compares
//! two `java.io.File`), writes one over the other, and the compiled app lacks resources. Here each
//! gets a file of its own, and path-map.json tells APKEditor the real names when it compiles.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read};
use std::path::Path;

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Paths of all files below `dir`, relative to it and with `/`.
fn files(dir: &Path, below: &str, out: &mut Vec<String>) -> io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        // Not one an APK can have
        let Some(name) = e.file_name().to_str().map(|n| format!("{below}{n}")) else { continue };
        let kind = e.file_type()?;
        if kind.is_dir() {
            files(&e.path(), &format!("{name}/"), out)?;
        } else if kind.is_file() {
            out.push(name);
        }
    }
    Ok(())
}

/// `res/a.9.png` as `res/a-case1.9.png`: what follows the first dot says how to compile it. Not
/// `a~1`, which Windows may already use as the short name of another file.
fn numbered(name: &str, n: usize) -> String {
    let at = name.rfind('/').map_or(0, |i| i + 1);
    let dot = name[at..].find('.').map_or(name.len(), |i| at + i);
    format!("{}-case{n}{}", &name[..dot], &name[dot..])
}

type Zip = zip::ZipArchive<io::BufReader<std::fs::File>>;

/// `None` when the APK cannot be read here. Some are damaged on purpose, and APKEditor puts up with
/// more than this does.
fn open(apk: &Path) -> io::Result<Option<Zip>> {
    Ok(zip::ZipArchive::new(io::BufReader::new(std::fs::File::open(apk)?)).ok())
}

fn read_map(src: &Path) -> io::Result<Vec<Value>> {
    match std::fs::read(src.join("path-map.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Resources of `apk` that `src` has only one file for, because their names in the app differ only
/// in case. They cannot be separated here: the file name is the name of the resource.
pub fn lost(apk: &Path, src: &Path) -> io::Result<Vec<String>> {
    let Some(zip) = open(apk)? else { return Ok(Vec::new()) };
    let map = read_map(src)?;
    let alias: HashMap<&str, &str> = map.iter().filter_map(|m| Some((m["name"].as_str()?, m["alias"].as_str()?))).collect();
    let packages: Vec<_> = std::fs::read_dir(src.join("resources")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for n in zip.file_names().filter(|n| !n.ends_with('/')) {
        groups.entry(alias.get(n).unwrap_or(&n).to_lowercase()).or_default().push(n);
    }
    // One that is not there at all was deleted by the user
    Ok(groups.into_iter().filter(|(file, names)| names.len() > 1 && packages.iter().any(|p| p.join(file).is_file())).flat_map(|(_, names)| names).map(str::to_string).collect())
}

/// Separates such files in `src`, decompiled from `apk`. Does nothing the second time.
pub fn separate(apk: &Path, src: &Path) -> io::Result<()> {
    let root = src.join("root");
    if !root.is_dir() {
        return Ok(());
    }
    let mut there = Vec::new();
    files(&root, "", &mut there)?;
    let exact: HashSet<String> = there.iter().cloned().collect();
    // As the disk sees it: any spelling, and the one it has
    let mut disk: HashMap<String, String> = there.into_iter().map(|n| (n.to_lowercase(), n)).collect();

    let mut map = read_map(src)?;
    let known: HashSet<String> = map.iter().filter_map(|m| m["name"].as_str()).map(str::to_string).collect();

    let Some(mut zip) = open(apk)? else { return Ok(()) };
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for n in zip.file_names().filter(|n| !n.ends_with('/')) {
        groups.entry(n.to_lowercase()).or_default().push(n.to_string());
    }
    let before = map.len();
    for (key, mut names) in groups {
        names.sort();
        // What is not there was put elsewhere by APKEditor, or deleted by the user
        let Some(have) = disk.get(&key).cloned() else { continue };
        if names.iter().all(|n| exact.contains(n)) || names.iter().any(|n| known.contains(n)) {
            continue;
        }
        let mut all = Vec::new();
        for n in &names {
            let mut data = Vec::new();
            zip.by_name(n).map_err(other)?.read_to_end(&mut data)?;
            all.push(data);
        }
        let now = std::fs::read(root.join(&have))?;
        let edited = !all.contains(&now);
        // The file that is there stays for the name it has
        let first = names.iter().position(|n| *n == have).unwrap_or(0);
        for (i, (name, data)) in names.iter().zip(&all).enumerate() {
            let alias = if i == first {
                have.clone()
            } else {
                let free = (1..).map(|n| numbered(&have, n)).find(|a| !disk.contains_key(&a.to_lowercase())).unwrap();
                disk.insert(free.to_lowercase(), free.clone());
                free
            };
            if !(i == first && edited) {
                std::fs::write(root.join(&alias), data)?;
            }
            if alias != *name {
                map.push(json!({ "name": name, "alias": alias }));
            }
        }
    }
    if map.len() > before {
        std::fs::write(src.join("path-map.json"), serde_json::to_vec_pretty(&map).map_err(other)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn names_that_differ_only_in_case_get_their_own_files() {
        let w = crate::export::work_folder().unwrap();
        let (apk, src) = (w.path().join("a.apk"), w.path().join("src"));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&apk).unwrap());
        let all = [("res/X6.9.png", "upper"), ("res/x6.9.png", "lower"), ("res/one.xml", "one"), ("A/f", "f"), ("a/g", "g"), ("res/Gone", "1"), ("res/gone", "2"), ("res/E", "1"), ("res/e", "2")];
        for (n, t) in all {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        // Written one over the other, as APKEditor does
        for (n, t) in all.iter().filter(|(n, _)| !n.eq_ignore_ascii_case("res/gone")) {
            let p = src.join("root").join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        std::fs::write(src.join("root/res/E"), "edited").unwrap();
        std::fs::write(src.join("path-map.json"), "[]").unwrap();
        separate(&apk, &src).unwrap();

        let map = || -> Vec<Value> { serde_json::from_slice(&std::fs::read(src.join("path-map.json")).unwrap()).unwrap() };
        // What APKEditor would put into the APK
        let packed = || {
            let mut v = Vec::new();
            files(&src.join("root"), "", &mut v).unwrap();
            let names = map();
            let real = |a: &str| names.iter().find(|m| m["alias"] == a).map_or(a, |m| m["name"].as_str().unwrap()).to_string();
            v.iter().map(|a| (real(a), std::fs::read_to_string(src.join("root").join(a)).unwrap())).collect::<BTreeMap<_, _>>()
        };
        let p = packed();
        let get = |n: &str| p.get(n).map(String::as_str);
        for (n, t) in all.iter().filter(|(n, _)| !n.to_lowercase().starts_with("res/gone") && *n != "res/E") {
            assert_eq!(get(n), Some(*t), "{n}: {p:?}");
        }
        assert_eq!(get("res/E"), Some("edited"));
        assert_eq!(p.len(), 7, "what was deleted stays deleted");
        let once = map();
        separate(&apk, &src).unwrap();
        assert_eq!((map(), packed()), (once, p), "nothing to do again");
    }

    #[test]
    fn numbers_go_before_the_first_dot() {
        assert_eq!(numbered("res/a.9.png", 1), "res/a-case1.9.png");
        assert_eq!(numbered("r.x/a", 2), "r.x/a-case2");
    }
}
