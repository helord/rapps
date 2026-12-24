//! Look taken from rhex: one small set of color tokens per theme, text sizes and spacing.
//! Everything that draws UI chrome should take its colors from here (or from `ui.visuals()`,
//! which is built from these), not from egui's stock theme or literal RGB values.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals};

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The color tokens of one theme.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Window frame, menus, toolbars, tool panels
    pub chrome: Color32,
    /// Editor area, text fields, list backgrounds (the "page")
    pub canvas: Color32,
    /// Slight tint: stripes, header rows, inactive tabs
    pub faint: Color32,
    /// Hairline borders and separators
    pub border: Color32,
    /// Control fills: resting, hovered, pressed
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub accent: Color32,
    /// Selection / highlight wash
    pub accent_bg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
}

pub const DARK: Tokens = Tokens {
    chrome: hex(0x1F2023),
    canvas: hex(0x18191B),
    faint: hex(0x25272A),
    border: hex(0x313337),
    control: hex(0x2B2D31),
    control_hover: hex(0x35383D),
    control_active: hex(0x404349),
    text: hex(0xDDDFE2),
    text_weak: hex(0x8E939A),
    accent: hex(0x5B9BFF),
    accent_bg: hex(0x23395B),
    ok: hex(0x5FC28A),
    warn: hex(0xE3A64B),
    error: hex(0xF0706A),
};

pub const LIGHT: Tokens = Tokens {
    chrome: hex(0xF4F5F7),
    canvas: hex(0xFFFFFF),
    faint: hex(0xEDEEF1),
    border: hex(0xDCDEE2),
    control: hex(0xE7E8EC),
    control_hover: hex(0xDDDFE4),
    control_active: hex(0xD0D3D9),
    text: hex(0x1E2228),
    text_weak: hex(0x5F6670),
    accent: hex(0x1F63E0),
    accent_bg: hex(0xD5E3FB),
    ok: hex(0x17804A),
    warn: hex(0xA35A00),
    error: hex(0xC4281F),
};

pub fn tokens(dark: bool) -> &'static Tokens {
    if dark { &DARK } else { &LIGHT }
}

/// egui visuals built from the tokens.
pub fn visuals(dark: bool) -> Visuals {
    let t = tokens(dark);
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let r4 = CornerRadius::same(4);
    let hair = Stroke::new(1.0, t.border);

    v.override_text_color = None;
    v.weak_text_alpha = 1.0;
    v.weak_text_color = Some(t.text_weak);
    v.disabled_alpha = 0.5;
    v.hyperlink_color = t.accent;
    v.faint_bg_color = t.faint;
    v.extreme_bg_color = t.canvas;
    v.text_edit_bg_color = Some(t.canvas);
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.panel_fill = t.chrome;
    v.window_fill = t.chrome;
    v.window_stroke = hair;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    let shadow_alpha = if dark { 110 } else { 38 };
    v.window_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(shadow_alpha) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(shadow_alpha) };
    v.window_highlight_topmost = false;
    v.selection.bg_fill = t.accent_bg;
    // also the text colour of selected list items, so it stays the body text colour
    v.selection.stroke = Stroke::new(1.0, t.text);
    v.text_cursor.stroke = Stroke::new(1.5, t.accent);
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;

    let w = &mut v.widgets;
    // Labels, separators, frames of groups
    w.noninteractive.bg_fill = t.chrome;
    w.noninteractive.weak_bg_fill = t.chrome;
    w.noninteractive.bg_stroke = hair;
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    w.noninteractive.corner_radius = r4;
    // Buttons, combo boxes, checkboxes at rest: a quiet fill, no outline
    w.inactive.bg_fill = t.control;
    w.inactive.weak_bg_fill = t.control;
    // a hairline so unchecked checkboxes, empty text fields and text-less controls stay visible on the chrome
    w.inactive.bg_stroke = Stroke::new(1.0, if dark { hex(0x44474D) } else { hex(0xC3C7CE) });
    w.inactive.fg_stroke = Stroke::new(1.0, t.text);
    w.inactive.corner_radius = r4;
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = t.control_hover;
    w.hovered.weak_bg_fill = t.control_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, if dark { hex(0x575B62) } else { hex(0xB4B9C1) });
    w.hovered.fg_stroke = Stroke::new(1.5, t.text);
    w.hovered.corner_radius = r4;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = t.control_active;
    w.active.weak_bg_fill = t.control_active;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.5, t.text);
    w.active.corner_radius = r4;
    w.active.expansion = 0.0;
    w.open.bg_fill = t.control_hover;
    w.open.weak_bg_fill = t.control_hover;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0, t.text);
    w.open.corner_radius = r4;
    v
}

/// Text sizes and spacing (the same in both themes).
pub fn apply_style(style: &mut egui::Style) {
    use FontFamily::{Monospace, Proportional};
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, Proportional)),
        (TextStyle::Body, FontId::new(13.5, Proportional)),
        (TextStyle::Button, FontId::new(13.5, Proportional)),
        (TextStyle::Heading, FontId::new(18.0, Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 5.0);
    s.button_padding = Vec2::new(8.0, 3.0);
    s.interact_size = Vec2::new(36.0, 22.0);
    s.window_margin = Margin::same(12);
    s.menu_margin = Margin::same(5);
    s.menu_spacing = 2.0;
    s.indent = 16.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    s.icon_spacing = 6.0;
    s.combo_height = 320.0;
    s.tooltip_width = 420.0;
    s.scroll = egui::style::ScrollStyle::thin();
    style.interaction.tooltip_delay = 0.4;
}

/// Installs both themes and picks one from the setting, so the app does not follow the Windows theme
/// (egui's `set_visuals` only changes whichever theme happens to be active at that moment).
pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_visuals_of(egui::Theme::Dark, visuals(true));
    ctx.set_visuals_of(egui::Theme::Light, visuals(false));
    ctx.all_styles_mut(apply_style);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    // Windows title bar in the same theme
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
}

/// Icon buttons in panel headers and tabs: Segoe Fluent Icons glyphs, frame only on hover.
pub fn icon_button(glyph: &str, size: f32) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(glyph.to_string()).size(size).family(FontFamily::Name("icons".into()))).frame_when_inactive(false).min_size(Vec2::new(22.0, 20.0))
}

/// One line of text, or a few, cut with an ellipsis where it does not fit.
pub fn cut(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = rows;
    ui.painter().layout_job(job)
}

/// Height of [`tile`].
pub const TILE: f32 = 58.0;

/// A wide button with an icon, a name and what it does; `main` is the one to press first.
pub fn tile(ui: &mut egui::Ui, icon: &str, name: &str, about: &str, main: bool) -> egui::Response {
    let t = tokens(ui.visuals().dark_mode);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TILE), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let look = *ui.style().interact(&resp);
    let (fill, text, weak) = if main {
        let on = if ui.visuals().dark_mode { hex(0x0B1626) } else { Color32::WHITE };
        let fill = if resp.is_pointer_button_down_on() { t.accent.gamma_multiply(0.8) } else if resp.hovered() { t.accent.gamma_multiply(0.9) } else { t.accent };
        (fill, on, on)
    } else {
        (look.weak_bg_fill, t.text, t.text_weak)
    };
    let edge = if resp.has_focus() { Stroke::new(1.5, t.text) } else if main { Stroke::NONE } else { look.bg_stroke };
    let p = ui.painter();
    p.rect(r, 6, fill, edge, egui::StrokeKind::Inside);
    p.text(egui::pos2(r.left() + 22.0, r.center().y), egui::Align2::CENTER_CENTER, icon, FontId::new(16.0, FontFamily::Name("icons".into())), text);
    let width = r.width() - 52.0;
    let name = cut(ui, name, FontId::proportional(14.0), text, width, 1);
    let about_text = cut(ui, about, FontId::proportional(11.5), weak, width, 2);
    let mut at = egui::pos2(r.left() + 42.0, r.center().y - (name.size().y + 1.0 + about_text.size().y) / 2.0);
    let (gap, elided) = (name.size().y + 1.0, about_text.elided);
    p.galley(at, name, text);
    at.y += gap;
    p.galley(at, about_text, weak);
    if elided { resp.on_hover_text(about).on_disabled_hover_text(about) } else { resp }
}

/// A row of joined toggle buttons for a few choices (instead of radio buttons). Returns true if changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, cur: &mut T, items: &[(T, &str)]) -> bool {
    let t = tokens(ui.visuals().dark_mode);
    let mut changed = false;
    egui::Frame::new().fill(t.faint).corner_radius(6).inner_margin(egui::Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (v, text) in items {
                let on = *cur == *v;
                let rt = egui::RichText::new(text.to_string()).color(if on { t.text } else { t.text_weak });
                let b = egui::Button::new(rt).fill(if on { t.canvas } else { Color32::TRANSPARENT }).frame_when_inactive(on).corner_radius(5).min_size(Vec2::new(0.0, 24.0));
                if ui.add(b).clicked() && !on {
                    *cur = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Windows title bar in the app's theme. winit's own theme command did not always repaint the
/// caption, so set the DWM attribute on the app's top-level windows directly and redraw the frame.
/// Cheap when nothing changed: call it every frame.
pub fn sync_titlebar(ctx: &egui::Context, dark: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    static LAST: AtomicU8 = AtomicU8::new(2);
    // winit may set its own theme while the window is first shown, so apply again a few times early on
    // (by time, not by frames: an idle window hardly draws any)
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static STEP: AtomicU8 = AtomicU8::new(0);
    let step = (START.get_or_init(std::time::Instant::now).elapsed().as_millis() / 250).min(12) as u8;
    let early = STEP.swap(step, Ordering::Relaxed) != step;
    if step < 12 {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let want = dark as u8;
    if LAST.load(Ordering::Relaxed) == want && !early {
        return;
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                let v: i32 = lp as i32;
                DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &v as *const i32 as *const _, 4);
                // Windows 11: paint the caption in the app's own chrome colour (ignored on Windows 10)
                let t = tokens(v != 0);
                let bgr = |c: Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
                let (cap, txt) = (bgr(t.chrome), bgr(t.text));
                DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR as u32, &cap as *const u32 as *const _, 4);
                DwmSetWindowAttribute(h, DWMWA_TEXT_COLOR as u32, &txt as *const u32 as *const _, 4);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                use windows_sys::Win32::Graphics::Gdi::{RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow};
                RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
            }
            1
        }
    }
    let mut found = 0u32;
    unsafe extern "system" fn count(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                *(lp as *mut u32) += 1;
            }
            1
        }
    }
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(count), &mut found as *mut u32 as LPARAM);
        if found == 0 {
            return; // window not shown yet: try again next frame
        }
        EnumThreadWindows(GetCurrentThreadId(), Some(each), want as LPARAM);
    }
    LAST.store(want, Ordering::Relaxed);
}
