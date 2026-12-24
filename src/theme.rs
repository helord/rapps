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
    chrome: hex(0x0E0F11),
    canvas: hex(0x0B0C0E),
    faint: hex(0x131417),
    border: hex(0x1F2125),
    control: hex(0x1A1B1F),
    control_hover: hex(0x24262B),
    control_active: hex(0x2E3036),
    text: hex(0xECEDEF),
    text_weak: hex(0x8E939B),
    accent: hex(0x7FB0FF),
    accent_bg: hex(0x1F2937),
    ok: hex(0x59D499),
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
    w.inactive.bg_stroke = Stroke::new(1.0, if dark { hex(0x2F3238) } else { hex(0xC3C7CE) });
    w.inactive.fg_stroke = Stroke::new(1.0, t.text);
    w.inactive.corner_radius = r4;
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = t.control_hover;
    w.hovered.weak_bg_fill = t.control_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, if dark { hex(0x454952) } else { hex(0xB4B9C1) });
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

/// Installs both themes and picks one from the setting, so the app does not follow the system theme
/// (egui's `set_visuals` only changes whichever theme happens to be active at that moment).
pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_visuals_of(egui::Theme::Dark, visuals(true));
    ctx.set_visuals_of(egui::Theme::Light, visuals(false));
    ctx.all_styles_mut(apply_style);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    // Title bar in the same theme
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
}

/// Icon buttons in panel headers and tabs: glyphs of `crate::icons`, frame only on hover.
pub fn icon_button(glyph: &str, size: f32) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(glyph.to_string()).size(size).family(FontFamily::Name("icons".into()))).frame_when_inactive(false).min_size(Vec2::new(22.0, 20.0))
}

/// One line of text, or a few, cut with an ellipsis where it does not fit.
pub fn cut(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = rows;
    ui.painter().layout_job(job)
}

/// The bold cut of the text font.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// A thin layer over whatever is behind: light on dark, dark on light.
pub fn glass(ui: &egui::Ui, alpha: f32) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_white_alpha(alpha as u8) } else { Color32::from_black_alpha((alpha * 0.8) as u8) }
}

/// A fact in a few words.
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let g = cut(ui, text, FontId::proportional(12.0), color, 180.0, 1);
    let fill = glass(ui, 20.0);
    egui::Frame::new().fill(fill).corner_radius(10).inner_margin(Margin::symmetric(9, 2)).show(ui, |ui| ui.label(g));
}

/// One of the main actions; `main` is the one to press first.
pub fn pill(ui: &mut egui::Ui, icon: &str, name: &str, main: bool) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let (strong, back) = if dark { (Color32::WHITE, hex(0x0B0C0F)) } else { (hex(0x16181D), Color32::WHITE) };
    let text = if main { back } else { strong };
    let g = ui.painter().layout_no_wrap(name.to_owned(), medium(15.0), text);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 62.0, 48.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let up = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let press = if resp.is_pointer_button_down_on() { 0.82 } else { 0.92 + 0.08 * up };
    let p = ui.painter();
    if main {
        p.rect_filled(r, 24, strong.lerp_to_gamma(back, 1.0 - press));
    } else {
        p.rect(r, 24, glass(ui, 18.0 + 16.0 * up), Stroke::new(1.0, glass(ui, 34.0 + 30.0 * up)), egui::StrokeKind::Inside);
    }
    if resp.has_focus() {
        p.rect_stroke(r.expand(3.0), 27, Stroke::new(1.5, tokens(dark).accent), egui::StrokeKind::Inside);
    }
    p.text(egui::pos2(r.left() + 27.0, r.center().y), egui::Align2::CENTER_CENTER, icon, icon_font(16.0), text);
    p.galley(egui::pos2(r.left() + 43.0, r.center().y - g.size().y / 2.0), g, text);
    resp
}

/// One of the other actions: an icon with its name below. What it does belongs in the tooltip.
pub fn quick(ui: &mut egui::Ui, width: f32, icon: &str, name: &str) -> egui::Response {
    let t = tokens(ui.visuals().dark_mode);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 70.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let up = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12) + resp.is_pointer_button_down_on() as u8 as f32 * 0.6;
    let edge = if resp.has_focus() { Stroke::new(1.5, t.accent) } else { Stroke::new(1.0, glass(ui, 14.0 + 24.0 * up)) };
    let p = ui.painter();
    p.rect(r, 14, glass(ui, 8.0 + 14.0 * up), edge, egui::StrokeKind::Inside);
    p.text(egui::pos2(r.center().x, r.top() + 25.0), egui::Align2::CENTER_CENTER, icon, icon_font(18.0), t.text);
    let name = cut(ui, name, FontId::proportional(12.5), t.text, width - 10.0, 1);
    p.galley(egui::pos2(r.center().x - name.size().x / 2.0, r.top() + 43.0), name, t.text);
    resp
}

/// Height of [`tile`].
pub const TILE: f32 = 58.0;

/// A wide button with an icon, a name and what it does.
pub fn tile(ui: &mut egui::Ui, icon: &str, name: &str, about: &str) -> egui::Response {
    let t = tokens(ui.visuals().dark_mode);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TILE), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let look = *ui.style().interact(&resp);
    let (fill, text, weak) = (look.weak_bg_fill, t.text, t.text_weak);
    let edge = if resp.has_focus() { Stroke::new(1.5, t.text) } else { look.bg_stroke };
    let p = ui.painter();
    p.rect(r, 8, fill, edge, egui::StrokeKind::Inside);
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
