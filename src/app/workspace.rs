//! The workspace of one app.

use super::list::{installer, kind};
use super::*;

/// Width from which the workspace shows its groups side by side.
const WIDE: f32 = 600.0;

impl Rapps {
    pub(super) fn work_toolbar(&mut self, ui: &mut Ui) {
        // With a menu open, Esc only closes that
        let mut back = !egui::Popup::is_any_open(ui.ctx()) && self.result.is_none() && self.setup.is_none() && self.work.as_ref().is_some_and(|w| w.ask.is_none()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            back |= ui.add(theme::icon_button(icons::BACK, 16.0).min_size(vec2(32.0, 28.0))).on_hover_text("목록으로 (Esc)").clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.setup_button(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    back |= ui.add(egui::Label::new(RichText::new("앱 목록").color(theme::tokens(self.dark).text_weak)).sense(Sense::click())).clicked();
                });
            });
        });
        if back {
            self.work = None;
        }
    }

    pub(super) fn work_page(&mut self, ui: &mut Ui) {
        let t = theme::tokens(self.dark);
        let Some(w) = &self.work else { return };
        let file = w.files.as_deref();
        let (free, ready) = (self.job.is_none() && (file.is_some() || !self.loading), self.ready());
        // A file can be worked on without a phone
        let can = file.is_some() || ready;
        let a = &w.app;
        let (data, data_ok) = match &w.access {
            _ if w.gone => (GONE.to_string(), false),
            None => ("폰의 권한을 확인하는 중입니다. 폰에 허용 창이 뜨면 허용해 주세요.".to_string(), false),
            Some(Err(e)) => (format!("권한을 확인하지 못했습니다: {e}"), false),
            Some(Ok(Access { how: None, .. })) => ("열 수 없습니다. root 권한이 있는 기기이거나 디버그용 앱이어야 합니다.".to_string(), false),
            Some(Ok(x)) => (work::data_dir(x.user, &a.package), true),
        };
        let here = !w.gone;
        let or_gone = |text| if here { text } else { GONE };
        let remove = if a.system { "현재 사용자에게서만 제거합니다. 시스템 앱이라 APK는 남습니다." } else { "앱과 데이터를 기기에서 삭제합니다." };
        let p = w.projects.get(w.current);
        let first = |text| if p.is_some() { text } else { "먼저 디컴파일하세요." };
        let no_phone = |text| if ready { text } else { "폰을 연결하면 설치할 수 있습니다." };
        // What it does, its icon and name, more about it, and whether it can be done now
        type Action<'a> = (Act, &'a str, &'a str, &'a str, bool);
        let main: [Action; 2] = [
            (Act::Decompile, icons::CODE, "디컴파일", or_gone("모두 풀고 jadx로 엽니다."), can && free && here),
            (Act::BuildInstall, icons::PHONE, "컴파일 후 설치", first(no_phone("묶어서 바로 설치합니다.")), p.is_some() && ready && free),
        ];
        let mut more: Vec<Action> = vec![
            (Act::DecompileCode, icons::FILE, "디컴파일 (-r)", or_gone("코드만 풀고 폴더를 엽니다."), can && free && here),
            (Act::Build, icons::BUILD, "컴파일", first("APK로 묶고 서명합니다."), p.is_some() && free),
        ];
        more.extend::<Vec<Action>>(if file.is_some() { vec![
            (Act::Install, icons::DOWNLOAD, "APK 설치", no_phone("이 APK를 그대로 설치합니다. 앱 데이터는 유지됩니다."), ready && free),
            (Act::Jadx, icons::PACKAGE, "jadx로 보기", "디컴파일하지 않고 바로 엽니다.", true),
        ] } else { vec![
            (Act::Install, icons::DOWNLOAD, "APK 설치", "PC에 있는 APK를 설치합니다. 앱 데이터는 유지됩니다.", ready && free),
            (Act::Export(Kind::Original), icons::EXPORT, "APK 추출", or_gone("원본 또는 합친 APK로 저장합니다."), ready && free && here),
            (Act::DataConsole, icons::CONSOLE, "데이터 폴더 콘솔", data.as_str(), ready && data_ok),
            (Act::AppConsole, icons::CONSOLE, "APK 폴더 콘솔", or_gone(work::app_dir(&a.path)), ready && here),
        ] });
        let installed = file.and_then(|_| self.on_phone(&a.package)).map(|i| i.version_code.clone().unwrap_or("-".to_string()));
        let art = file.map(|f| f.art.clone()).or_else(|| self.gallery.as_ref()?.full(self.selected.as_deref()?, a, self.ctx.cumulative_frame_nr()));
        let short = a.package.rsplit('.').next().unwrap_or(&a.package);
        let label = art.as_ref().and_then(|x| x.label.as_deref()).unwrap_or(short).to_string();
        let art = art.unwrap_or_else(|| self.plain.clone());
        // A task that waits for the user in a file dialog is not at work
        let busy = self.job.as_ref().is_some_and(|j| !j.text.ends_with("선택 중"));
        let pose = Pose { open: [p.is_some(), p.is_some_and(|p| p.resources)], busy };
        let (mut act, mut choose, mut open) = (None, None, None);
        let (depth, dark, root) = (self.depth, self.dark, self.root());
        let stage = &mut self.stage;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let page = ui.available_rect_before_wrap();
            let wide = page.width() >= WIDE;
            let edge = if wide { 36.0 } else { 20.0 };
            let (left, right) = (page.left() + edge, page.right() - edge);
            let top = egui::Rect::from_min_size(page.min, vec2(page.width(), if wide { 372.0 } else { 452.0 }));
            let place = if wide { (egui::pos2(page.left() + page.width() * 0.725, top.top() + 178.0), (page.width() * 0.114).min(100.0)) } else { (egui::pos2(page.center().x + 4.0, top.top() + 122.0), 74.0) };
            let marks = stage.show(ui, top, place, depth, &a.package, &art, t.canvas, pose);
            for ((at, seen), (name, color)) in marks.iter().zip([("코드", t.accent), ("리소스", t.ok), ("설정", t.warn)]).filter(|_| wide) {
                // They come once the layers have almost arrived
                let color = color.gamma_multiply(((seen - 0.6) / 0.4).clamp(0.0, 1.0));
                if color.a() > 0 {
                    let to = *at + vec2(8.0, -34.0);
                    ui.painter().circle_filled(*at, 2.2, color);
                    ui.painter().line_segment([*at, to + vec2(0.0, 9.0)], Stroke::new(1.0, color.gamma_multiply(0.55)));
                    ui.painter().text(to, Align2::CENTER_CENTER, name, theme::medium(12.0), color);
                }
            }
            let column = egui::Rect::from_min_max(egui::pos2(left, top.top() + if wide { 66.0 } else { 248.0 }), egui::pos2(if wide { page.left() + page.width() * 0.5 } else { right }, top.bottom()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                ui.horizontal(|ui| {
                    if let Some(f) = file {
                        let n = f.parts.len();
                        theme::badge(ui, &if n == 1 { "APK 파일".to_string() } else { format!("APK 파일 {n}개") }, t.text);
                        theme::badge(ui, &format!("버전 {}", a.version_code.as_deref().unwrap_or("-")), t.text_weak);
                    } else if here {
                        let (kind, _) = kind(a, t);
                        theme::badge(ui, kind, t.text);
                        theme::badge(ui, &format!("버전 {}", a.version_code.as_deref().unwrap_or("-")), t.text_weak);
                        if a.installer.is_some() {
                            theme::badge(ui, installer(a), t.text_weak);
                        }
                    } else {
                        ui.label(RichText::new(GONE).color(t.warn));
                    }
                    if here && w.ours == Some(true) {
                        theme::badge(ui, "rapps로 서명됨", t.warn);
                    }
                });
                ui.add_space(12.0);
                let size = if label.chars().count() > 14 || !wide { 31.0 } else { 40.0 };
                let strong = if dark { egui::Color32::WHITE } else { t.text };
                let name = theme::cut(ui, &label, theme::medium(size), strong, ui.available_width(), 2);
                ui.label(name);
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&a.package).color(t.text_weak)).truncate()).on_hover_text(if here { &a.path } else { GONE });
                if file.is_some() {
                    ui.add_space(5.0);
                    let quiet = |text: &str| egui::Label::new(RichText::new(text).size(12.5).color(t.text_weak));
                    match installed {
                        Some(version) => {
                            let text = RichText::new(format!("폰에 설치됨 · 버전 {version}")).size(12.5).color(t.accent);
                            // A running job is for the file
                            if ui.add_enabled(free, egui::Label::new(text).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("폰에 있는 앱의 작업창으로 갑니다.").clicked() {
                                act = Some(Act::ToPhone);
                            }
                        }
                        None if !ready => _ = ui.add(quiet("폰을 연결하면 설치할 수 있습니다.")),
                        None if self.loading => _ = ui.add(quiet("폰의 앱을 확인하는 중")),
                        None => _ = ui.add(quiet("폰에 설치되어 있지 않음")),
                    }
                    ui.add_space(9.0);
                } else {
                    ui.add_space(26.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (what, icon, name, about, on) in main {
                        if ui.add_enabled_ui(on, |ui| theme::pill(ui, icon, name, what == Act::Decompile)).inner.on_hover_text(about).on_disabled_hover_text(about).clicked() {
                            act = Some(what);
                        }
                    }
                });
            });
            ui.allocate_rect(top, Sense::hover());
            let below = egui::Rect::from_min_max(egui::pos2(left, top.bottom() - if wide { 26.0 } else { 0.0 }), egui::pos2(right, f32::INFINITY));
            let below = ui.scope_builder(egui::UiBuilder::new().max_rect(below), |ui| {
                const GAP: f32 = 8.0;
                let n = if wide { more.len() } else if file.is_some() { 2 } else { 3 };
                let width = (ui.available_width() - GAP * (n - 1) as f32) / n as f32;
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                for line in more.chunks(n) {
                    ui.horizontal(|ui| {
                        for (what, icon, name, about, on) in line {
                            let r = ui.add_enabled_ui(*on, |ui| theme::quick(ui, width, icon, name)).inner.on_disabled_hover_text(*about);
                            if !matches!(what, Act::Export(_)) {
                                if r.on_hover_text(*about).clicked() {
                                    act = Some(*what);
                                }
                                continue;
                            }
                            egui::Popup::menu(&r).show(|ui| {
                                ui.set_width(280.0);
                                ui.spacing_mut().item_spacing.y = 5.0;
                                for (kind, icon, text, tip) in [
                                    (Kind::Original, icons::COPY, "원본 추출", "그대로 저장합니다. 서명이 유지됩니다."),
                                    (Kind::Single, icons::PACKAGE, "단일 APK 추출", "하나로 합칩니다. 서명이 바뀝니다."),
                                ] {
                                    if theme::tile(ui, icon, text, tip).clicked() {
                                        act = Some(Act::Export(kind));
                                    }
                                }
                            });
                        }
                    });
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("작업 폴더").font(theme::medium(14.5)));
                    if !w.projects.is_empty() {
                        ui.label(RichText::new(w.projects.len().to_string()).color(t.text_weak));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let quiet = |text: &str, color| egui::Button::new(RichText::new(text).color(color)).frame_when_inactive(false).min_size(vec2(56.0, 26.0));
                        // Removing the app from the phone belongs to the phone's own workspace
                        if file.is_none() && ui.add_enabled(ready && free && here, quiet("삭제", t.error)).on_hover_text(remove).on_disabled_hover_text(or_gone(remove)).clicked() {
                            act = Some(Act::Remove);
                        }
                        if p.is_some() && ui.add(quiet("폴더 열기", t.text_weak)).on_hover_text("선택한 폴더를 엽니다.").clicked() {
                            act = Some(Act::OpenFolder);
                        }
                    });
                });
                ui.spacing_mut().item_spacing.y = 2.0;
                if w.projects.is_empty() {
                    ui.label(RichText::new("아직 작업 폴더가 없습니다. 디컴파일하면 여기에 생깁니다.").color(t.text_weak));
                    ui.add(egui::Label::new(RichText::new(format!("위치: {}", root.display())).size(12.0).color(t.text_weak)).wrap());
                }
                for (i, p) in w.projects.iter().enumerate() {
                    let r = folder_row(ui, p, i == w.current, t);
                    if r.double_clicked() {
                        open = Some(p.dir.clone());
                    }
                    // A running task still needs to know which one it is for
                    if r.clicked() && free {
                        choose = Some(i);
                    }
                }
                ui.add_space(12.0);
            });
            ui.expand_to_include_rect(below.response.rect);
        });
        if let (Some(i), Some(w)) = (choose, &mut self.work) {
            w.current = i;
        }
        if let Some(dir) = open {
            show_folder(&dir);
        }
        if let Some(what) = act {
            self.act(what);
        }
    }
}

/// A decompiled folder in the workspace: click to choose it, double-click to open it.
fn folder_row(ui: &mut Ui, p: &Project, chosen: bool, t: &theme::Tokens) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let name = p.name();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, ui.is_enabled(), chosen, &name));
    let fill = theme::glass(ui, if chosen { 20.0 } else if resp.hovered() || resp.has_focus() { 11.0 } else { 0.0 });
    let painter = ui.painter();
    painter.rect_filled(r, 10, fill);
    if chosen {
        painter.text(r.left_center() + vec2(14.0, 0.0), Align2::CENTER_CENTER, icons::CHECK, FontId::new(12.0, egui::FontFamily::Name("icons".into())), t.accent);
    }
    let mut right = r.right() - 10.0;
    let mut put = |text: &str, color, width: f32| {
        painter.text(egui::pos2(right, r.center().y), Align2::RIGHT_CENTER, text, FontId::proportional(12.0), color);
        right -= width;
    };
    put(&p.made, t.text_weak, 120.0);
    if r.width() >= 520.0 {
        put(if p.resources { "코드 + 리소스" } else { "코드만 (-r)" }, t.text_weak, 100.0);
        put(if p.built { "컴파일됨" } else { "" }, t.ok, 70.0);
        if let Some(o) = &p.origin {
            let from = if o.files { "파일에서" } else { "폰에서" };
            // Not from the original
            put(&if o.ours { format!("{from} (rapps 서명)") } else { from.to_string() }, if o.ours { t.warn } else { t.text_weak }, if o.ours { 130.0 } else { 66.0 });
        }
    }
    let name = theme::cut(ui, &name, ui_font(), t.text, (right - r.left() - 30.0).max(40.0), 1);
    painter.galley(egui::pos2(r.left() + 28.0, r.center().y - name.size().y / 2.0), name, t.text);
    resp.on_hover_text(format!("{}\n더블클릭하면 폴더를 엽니다.", p.dir.display()))
}
