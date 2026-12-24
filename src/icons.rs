//! Icons drawn as text: Segoe Fluent Icons on Windows, Phosphor (built in) on a Mac.

#[cfg(windows)]
mod set {
    pub const BACK: &str = "\u{E72B}";
    pub const CODE: &str = "\u{E943}";
    pub const FILE: &str = "\u{E8A5}";
    pub const FOLDER: &str = "\u{E838}";
    pub const BUILD: &str = "\u{E90F}";
    pub const PHONE: &str = "\u{E8EA}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const EXPORT: &str = "\u{EDE1}";
    pub const CONSOLE: &str = "\u{E756}";
    pub const COPY: &str = "\u{E8C8}";
    pub const PACKAGE: &str = "\u{E7B8}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const SUN: &str = "\u{E706}";
    pub const MOON: &str = "\u{E708}";
    pub const CHECK: &str = "\u{E73E}";

    /// From Windows 11, else from Windows 10.
    pub fn font() -> Option<egui::FontData> {
        ["SegoeIcons.ttf", "segmdl2.ttf"].iter().find_map(|f| std::fs::read(crate::os::fonts().join(f)).ok()).map(egui::FontData::from_owned)
    }
}

#[cfg(target_os = "macos")]
mod set {
    pub use egui_phosphor::regular::{
        ARROW_CLOCKWISE as REFRESH, ARROW_LEFT as BACK, CHECK, CODE, COPY, DEVICE_MOBILE as PHONE, DOWNLOAD_SIMPLE as DOWNLOAD, EXPORT, FILE_TEXT as FILE, FOLDER_OPEN as FOLDER, GEAR as SETTINGS, MOON, PACKAGE, SUN, TERMINAL_WINDOW as CONSOLE,
        WRENCH as BUILD,
    };

    pub fn font() -> Option<egui::FontData> {
        Some(egui_phosphor::Variant::Regular.font_data())
    }
}

pub use set::*;
