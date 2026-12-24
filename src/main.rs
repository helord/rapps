#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adb;
mod app;
mod export;
mod project;
mod settings;
mod sign;
mod theme;
mod work;

use std::path::PathBuf;
use std::sync::Arc;

/// The same on every PC, for Korean and Latin alike.
static PRETENDARD: &[u8] = include_bytes!("../assets/Pretendard-Regular.otf");

/// Pretendard, then Windows fonts for what it lacks; Cascadia Mono / Consolas and Segoe icons.
fn setup_fonts(ctx: &egui::Context) {
    use egui::FontFamily::{Monospace, Name, Proportional};
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut load = |name: &str, file: &str| match std::fs::read(dir.join(file)) {
        Ok(data) => {
            fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(data)));
            true
        }
        Err(_) => false,
    };
    let segoe = load("segoe-ui", "segoeui.ttf");
    let malgun = load("malgun", "malgun.ttf");
    let mono = load("mono", "CascadiaMono.ttf") || load("mono", "consola.ttf");
    let icons = load("segoe-icons", "SegoeIcons.ttf") || load("segoe-icons", "segmdl2.ttf");
    fonts.font_data.insert("pretendard".to_owned(), Arc::new(egui::FontData::from_static(PRETENDARD)));
    let mut add = |fam: egui::FontFamily, name: &str, first: bool| {
        let f = fonts.families.entry(fam).or_default();
        f.insert(if first { 0 } else { f.len() }, name.to_owned());
    };
    // Before Malgun Gothic, for the Korean text among fixed-width letters
    add(Monospace, "pretendard", false);
    if malgun {
        add(Proportional, "malgun", true);
        add(Monospace, "malgun", false);
    }
    if segoe {
        add(Proportional, "segoe-ui", true);
    }
    add(Proportional, "pretendard", true);
    if mono {
        add(Monospace, "mono", true);
    }
    let mut list = fonts.families.get(&Proportional).cloned().unwrap_or_default();
    if icons {
        list.insert(0, "segoe-icons".to_owned());
    }
    fonts.families.insert(Name("icons".into()), list);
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

fn main() -> eframe::Result {
    settings::take_over();
    let viewport = egui::ViewportBuilder::default().with_inner_size([1100.0, 700.0]).with_min_inner_size([420.0, 300.0]).with_icon(Arc::new(icon()));
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let r = eframe::run_native(
        "rapps",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::Rapps::new(&cc.egui_ctx)))
        }),
    );
    adb::stop_server();
    // Only when empty: another window may be using it
    let _ = std::fs::remove_dir(settings::home().join("temp"));
    r
}
