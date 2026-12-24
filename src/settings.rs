//! Column widths kept between runs: one line in %APPDATA%\rapps\columns.txt, a number per column
//! or `-` for automatic.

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
