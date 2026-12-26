#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adb;
mod app;
mod art;
mod case;
mod export;
mod file;
mod icons;
mod os;
mod parts;
mod project;
mod res;
mod settings;
mod sign;
mod stage;
mod theme;
mod work;

use std::sync::Arc;

/// For Korean and Latin alike: the same on every PC, and on a Mac in case its own fonts are missing.
static PRETENDARD: &[u8] = include_bytes!("../assets/Pretendard-Regular.otf");
static MEDIUM: &[u8] = include_bytes!("../assets/Pretendard-Medium.otf");

/// Pretendard and the system's fonts, each for what the one before lacks: the system's come first on
/// a Mac. A system font for fixed-width text.
fn setup_fonts(ctx: &egui::Context) {
    use egui::FontFamily::{Monospace, Name, Proportional};
    let mut fonts = egui::FontDefinitions::default();
    let mut load = |name: &str, files: &[&str]| match files.iter().find_map(|f| std::fs::read(os::fonts().join(f)).ok()) {
        Some(data) => {
            fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(data)));
            true
        }
        None => false,
    };
    let latin = load("latin", os::LATIN_FONTS);
    let korean = load("korean", os::KOREAN_FONTS);
    let mono = load("mono", os::MONO_FONTS);
    let icons = icons::font().map(|f| fonts.font_data.insert("symbols".to_owned(), Arc::new(f))).is_some();
    fonts.font_data.insert("pretendard".to_owned(), Arc::new(egui::FontData::from_static(PRETENDARD)));
    let mut add = |fam: egui::FontFamily, name: &str, first: bool| {
        let f = fonts.families.entry(fam).or_default();
        f.insert(if first { 0 } else { f.len() }, name.to_owned());
    };
    if os::SYSTEM_FONTS_FIRST {
        add(Proportional, "pretendard", true);
    }
    // For the Korean text among fixed-width letters
    if !os::SYSTEM_FONTS_FIRST {
        add(Monospace, "pretendard", false);
    }
    if korean {
        add(Proportional, "korean", true);
        add(Monospace, "korean", false);
    }
    if os::SYSTEM_FONTS_FIRST {
        add(Monospace, "pretendard", false);
    }
    if latin {
        add(Proportional, "latin", true);
    }
    if !os::SYSTEM_FONTS_FIRST {
        add(Proportional, "pretendard", true);
    }
    if mono {
        add(Monospace, "mono", true);
    }
    let mut list = fonts.families.get(&Proportional).cloned().unwrap_or_default();
    if icons {
        list.insert(0, "symbols".to_owned());
    }
    fonts.families.insert(Name("icons".into()), list);
    // The same on a Mac, whose own font files have no such cut to pick
    fonts.font_data.insert("pretendard medium".to_owned(), Arc::new(egui::FontData::from_static(MEDIUM)));
    let mut medium = fonts.families.get(&Proportional).cloned().unwrap_or_default();
    medium.insert(0, "pretendard medium".to_owned());
    fonts.families.insert(Name("medium".into()), medium);
    ctx.set_fonts(fonts);
}

/// Window icon: a 3x3 app grid on the accent colour.
fn icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let cell = |p: usize| (12..52).contains(&p) && (p - 12) % 15 < 10;
            let (dx, dy) = (x.min(N - 1 - x), y.min(N - 1 - y));
            let corner = dx < 12 && dy < 12 && (12 - dx).pow(2) + (12 - dy).pow(2) > 144;
            rgba.extend_from_slice(if corner { &[0; 4] } else if cell(x) && cell(y) { &[255; 4] } else { &[0x2F, 0x6F, 0xDB, 255] });
        }
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}

/// Leaves nothing running or lying around. Doing it twice is fine.
fn clean_up() {
    adb::stop_server();
    // Only when empty: another window may be using it
    let _ = std::fs::remove_dir(settings::home().join("temp"));
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    settings::take_over();
    // A Mac app has its icon in the bundle
    let icon = if os::bundle().is_some() { egui::IconData::default() } else { icon() };
    let viewport = egui::ViewportBuilder::default().with_inner_size([1100.0, 700.0]).with_min_inner_size([420.0, 300.0]).with_icon(Arc::new(icon));
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let r = eframe::run_native(
        "rapps",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::Rapps::new(&cc.egui_ctx)))
        }),
    );
    clean_up();
    r
}
