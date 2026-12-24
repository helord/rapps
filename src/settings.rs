//! Kept between runs in %APPDATA%\rapps: column widths in columns.txt (one line, a number per
//! column or `-` for automatic) and the places of jadx-gui (jadx.txt)
//! and of the project folders (projects.txt), if the user chose one.

use std::path::{Path, PathBuf};

pub type Widths = [Option<f32>; 5];

/// This program's folder for things it keeps.
pub fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("rapps"))
}

pub fn path() -> Option<PathBuf> {
    Some(dir()?.join("columns.txt"))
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
    fn damaged_files_are_ignored() {
        assert_eq!(parse("120.5 - 3 - 700\n", 48.0), Some([Some(120.5), None, Some(48.0), None, Some(700.0)]));
        for bad in ["", "1 2 3", "1 2 3 4 5 6", "a - - - -", "NaN - - - -", "inf - - - -"] {
            assert_eq!(parse(bad, 48.0), None, "{bad}");
        }
    }
}
