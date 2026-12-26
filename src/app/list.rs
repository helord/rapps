//! The page with the phones and their apps, and the status bar below every page.

use super::*;

pub(super) const COLS: [&str; 5] = ["패키지", "종류", "버전 코드", "설치한 곳", "APK 위치"];
/// Space left and right of the text in a cell
const PAD: f32 = 10.0;
/// Where the names in the first column start, right of the icons
const ICON: f32 = 54.0;

impl Rapps {
    pub(super) fn visible(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let hit = |a: &App| match self.filter {
            Filter::All => true,
            Filter::User => !a.system,
            Filter::System => a.system,
        } && (q.is_empty() || a.package.to_lowercase().contains(&q) || self.gallery.as_ref().zip(self.selected.as_deref()).and_then(|(g, s)| g.label(s, a)).is_some_and(|l| l.to_lowercase().contains(&q)));
        (0..self.apps.len()).filter(|&i| hit(&self.apps[i])).collect()
    }

    fn search_box(&mut self, ui: &mut Ui, width: f32) {
        let r = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(os::SEARCH_HINT).desired_width(width).margin(Margin::symmetric(6, 4)));
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            r.request_focus();
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, shown: &[usize], narrow: bool) {
        let big = |g: &str| theme::icon_button(g, 16.0).min_size(vec2(32.0, 28.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let can = self.ready() && !self.loading;
            let refresh = ui.add_enabled(can, big(icons::REFRESH)).on_hover_text(os::REFRESH_HINT);
            if refresh.clicked() || (can && ui.input(|i| os::refresh_pressed(i))) {
                self.load();
            }
            if ui.add_enabled(!shown.is_empty(), big(icons::COPY)).on_hover_text("보이는 목록을 모두 복사").clicked() {
                let text = shown.iter().map(|&i| self.apps[i].package.as_str()).collect::<Vec<_>>().join(os::NEW_LINE);
                self.copy(text, format!("{}개 복사함", shown.len()));
            }
            self.choose_files |= ui.add_enabled(self.job.is_none(), big(icons::OPEN)).on_hover_text("APK 파일 열기 (창에 끌어다 놓아도 됩니다)").clicked();
            ui.add_space(6.0);
            let sys = self.apps.iter().filter(|a| a.system).count();
            let labels = [format!("전체 {}", self.apps.len()), format!("설치한 앱 {}", self.apps.len() - sys), format!("시스템 {sys}")];
            theme::segmented(ui, &mut self.filter, &[(Filter::All, &labels[0]), (Filter::User, &labels[1]), (Filter::System, &labels[2])]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, tip) = if self.dark { (icons::SUN, "밝은 테마") } else { (icons::MOON, "어두운 테마") };
                if ui.add(big(icon)).on_hover_text(tip).clicked() {
                    self.dark = !self.dark;
                    theme::apply(&self.ctx, self.dark);
                }
                self.setup_button(ui);
                if !narrow {
                    let w = (ui.available_width() - 24.0).clamp(80.0, 320.0);
                    self.search_box(ui, w);
                }
            });
        });
        if narrow {
            self.search_box(ui, f32::INFINITY);
        }
    }

    pub(super) fn device_panel(&mut self, ui: &mut Ui) {
        let t = theme::tokens(self.dark);
        ui.add_space(4.0);
        ui.label(RichText::new("연결된 기기").color(t.text_weak));
        ui.add_space(4.0);
        let list = self.devices.clone().unwrap_or_default();
        if list.is_empty() {
            ui.label(RichText::new("없음").color(t.text_weak));
        }
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for d in &list {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                let on = self.selected.as_ref() == Some(&d.serial);
                if on || resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, if on { t.accent_bg } else { t.control });
                }
                let (color, state) = look(d, t);
                let p = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)));
                p.circle_filled(rect.left_top() + vec2(14.0, 15.0), 4.0, color);
                p.text(rect.left_top() + vec2(26.0, 15.0), Align2::LEFT_CENTER, d.name(), FontId::proportional(13.5), t.text);
                p.text(rect.left_top() + vec2(26.0, 33.0), Align2::LEFT_CENTER, format!("{state} · {}", d.serial), FontId::proportional(11.5), t.text_weak);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {state} {}", d.name(), d.serial)));
                if resp.clicked() {
                    self.picked = true;
                    if !on {
                        pick = Some(d.serial.clone());
                    }
                }
            }
        });
        if pick.is_some() {
            self.select(pick);
        }
    }

    /// What to show instead of the list: (title, explanation, spinner).
    fn placeholder(&self, shown: usize) -> Option<(String, String, bool)> {
        let s = |a: &str, b: &str, spin| Some((a.to_string(), b.to_string(), spin));
        if let Some(e) = &self.adb_error {
            return s("adb에 연결할 수 없습니다", &format!("{e}\n2초마다 다시 시도합니다."), false);
        }
        if self.devices.is_none() {
            return s("adb 시작 중", "", true);
        }
        let Some(d) = self.device() else {
            return s("Android 폰을 연결해 주세요", "USB 케이블로 연결하고, 폰의 개발자 옵션에서 USB 디버깅을 켜 주세요.\n연결되면 자동으로 목록을 불러옵니다.", false);
        };
        match &d.state {
            State::Ready => {}
            State::Unauthorized => return s("폰에서 USB 디버깅을 허용해 주세요", "폰 화면의 \"USB 디버깅을 허용하시겠습니까?\" 창에서 허용을 누르면 바로 이어집니다.", false),
            State::Offline => return s("폰이 응답하지 않습니다", "잠시 기다리거나 케이블을 다시 꽂아 주세요.", false),
            State::Other(o) => return s("이 상태에서는 앱 목록을 볼 수 없습니다", &format!("기기 상태: {o}"), false),
        }
        if let Some(e) = &self.apps_error {
            return s("앱 목록을 가져오지 못했습니다", &format!("{e}\n{}를 눌러 다시 시도하세요.", os::REFRESH_KEY), false);
        }
        if self.apps.is_empty() && self.loading {
            return s("앱 목록을 불러오는 중", "", true);
        }
        if shown == 0 {
            return s("조건에 맞는 앱이 없습니다", "", false);
        }
        None
    }

    /// The user's widths where set, else wide enough for the text. The package column gives way in
    /// a small window, and the last column fills what is left over.
    fn column_widths(&mut self, ui: &Ui, view: f32, shown: &[usize]) -> [f32; 5] {
        if self.fit_rows != shown {
            self.fit = None;
            self.fit_rows = shown.to_vec();
        }
        let fit = *self.fit.get_or_insert_with(|| {
            let width = |s: &str, f: FontId| ui.painter().layout_no_wrap(s.to_string(), f, egui::Color32::WHITE).size().x;
            // Fixed-width font: the longest text is the widest
            let longest = |f: fn(&App) -> &str| width(shown.iter().map(|&i| f(&self.apps[i])).max_by_key(|s| s.len()).unwrap_or(""), mono());
            let widest = |f: fn(&App) -> &str| shown.iter().map(|&i| width(f(&self.apps[i]), ui_font())).fold(0.0, f32::max);
            let text = [widest(|a| &a.package) + ICON - PAD, widest(|a| kind(a, &theme::DARK).0), longest(|a| a.version_code.as_deref().unwrap_or("-")), widest(installer), longest(|a| &a.path)];
            std::array::from_fn(|i| (text[i].max(width(COLS[i], ui_font())) + 2.0 * PAD + 2.0).ceil())
        });
        let mut w: [f32; 5] = std::array::from_fn(|i| self.widths[i].unwrap_or(fit[i]));
        if self.widths[0].is_none() {
            w[0] = w[0].min((view * 0.4).max(160.0));
        }
        // This column does not scroll: always leave room for the others
        w[0] = w[0].min((view * 0.6).max(MIN_COL));
        if self.widths[4].is_none() {
            w[4] = w[4].max(view - w[..4].iter().sum::<f32>());
        }
        w
    }

    fn save_widths(&mut self) {
        if let Some(e) = self.file.as_deref().and_then(|f| settings::save(f, &self.widths).err()) {
            self.note = format!("열 너비를 저장하지 못했습니다: {e}");
        }
    }

    /// Column titles, with a handle on every column's right edge: drag to resize, double-click to
    /// fit the longest text. The first column stays put while the others scroll under it.
    fn header(&mut self, ui: &mut Ui, head: egui::Rect, left: f32, w: &[f32; 5]) {
        let t = theme::tokens(self.dark);
        let clip = head.intersect(ui.clip_rect());
        ui.painter().rect_filled(head, 0.0, t.faint);
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, t.border));
        let fixed = head.left() + w[0];
        ui.scope(|ui| {
            ui.set_clip_rect(clip);
            let row = egui::Rect::from_x_y_ranges(left..=left + w.iter().sum::<f32>(), head.y_range());
            let mut save = false;
            ui.interact(clip, ui.scope_id().with("header"), Sense::click()).context_menu(|ui| {
                if ui.button("열 너비 자동으로 되돌리기").clicked() {
                    self.widths = [None; 5];
                    save = true;
                }
            });
            // The first column last, so its handle wins over one scrolled next to it
            for i in (0..COLS.len()).rev() {
                let (row, x) = if i == 0 {
                    ui.set_clip_rect(clip);
                    (row.translate(vec2(head.left() - left, 0.0)), head.left())
                } else {
                    ui.set_clip_rect(clip.with_min_x(clip.left().max(fixed)));
                    (row, left + w[..i].iter().sum::<f32>())
                };
                cell(ui, row, w, i, COLS[i], FontId::proportional(12.5), t.text_weak);
                let edge = x + w[i];
                let grip = egui::Rect::from_x_y_ranges(edge - 6.0..=edge + 5.0, head.y_range());
                let r = ui.interact(grip, ui.scope_id().with(("column", i)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                let active = r.hovered() || r.dragged();
                let line = Stroke::new(if active { 2.0 } else { 1.0 }, if active { t.accent } else { t.border });
                ui.painter().vline(edge - 1.0, head.y_range().shrink(if active { 0.0 } else { 6.0 }), line);
                if r.double_clicked() {
                    self.widths[i] = self.fit.map(|f| f[i]);
                    save = true;
                } else if let (true, Some(p)) = (r.dragged(), r.interact_pointer_pos()) {
                    self.widths[i] = Some((p.x - x).max(MIN_COL));
                }
                save |= r.drag_stopped();
            }
            if save {
                self.save_widths();
            }
        });
    }

    pub(super) fn list(&mut self, ui: &mut Ui, shown: &[usize]) {
        let t = theme::tokens(self.dark);
        if let Some((title, text, spin)) = self.placeholder(shown.len()) {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.35);
                if spin {
                    ui.spinner();
                    ui.add_space(6.0);
                }
                ui.label(RichText::new(title).size(16.0));
                ui.add_space(4.0);
                ui.label(RichText::new(text).color(t.text_weak));
                if !self.ready() {
                    ui.add_space(22.0);
                    ui.label(RichText::new("폰 없이 APK 파일만 있으면 이 창에 끌어다 놓으세요.").color(t.text_weak));
                    ui.add_space(8.0);
                    self.choose_files |= ui.add_enabled(self.job.is_none(), egui::Button::new("APK 파일 선택...")).clicked();
                }
            });
            return;
        }

        const H: f32 = 46.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        // Solid bars: always visible when there is more to see, and never on top of the text
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // They say enough; the fade would also dim the column that stays put
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let bars = &mut ui.visuals_mut().widgets;
        bars.inactive.bg_fill = t.text_weak.gamma_multiply(0.6);
        bars.hovered.bg_fill = t.text_weak;
        bars.active.bg_fill = t.accent;
        let view = ui.available_width() - ui.spacing().scroll.allocated_width();
        let w = self.column_widths(ui, view, shown);
        let total: f32 = w.iter().sum();
        let row_w = total.max(view);

        // The header stays in place; it is painted after the rows, when the scroll position is known
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let mut copy = None;
        let mut open = None;
        // Taken from the rows themselves: the offset reported afterwards may already be the next frame's
        let mut left = head.left();
        let out = egui::ScrollArea::both().auto_shrink(false).show_rows(ui, H, shown.len(), |ui, range| {
            left = ui.max_rect().left();
            for n in range {
                let a = &self.apps[shown[n]];
                let (rect, resp) = ui.allocate_exact_size(vec2(row_w, H), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &a.package));
                let on = self.row.as_ref() == Some(&a.package);
                let fill = if on {
                    t.accent_bg
                } else if resp.hovered() {
                    t.control
                } else {
                    t.canvas
                };
                ui.painter().rect_filled(rect, 0.0, fill);
                let main = if a.disabled { t.text_weak } else { t.text };
                let (kind, color) = kind(a, t);
                cell(ui, rect, &w, 1, kind, ui_font(), color);
                cell(ui, rect, &w, 2, a.version_code.as_deref().unwrap_or("-"), mono(), main);
                cell(ui, rect, &w, 3, installer(a), ui_font(), t.text_weak);
                cell(ui, rect, &w, 4, &a.path, mono(), t.text_weak);
                // The package name stays in view, on top of what scrolls under it
                let fixed = egui::Rect::from_min_size(egui::pos2(head.left(), rect.top()), vec2(w[0], H));
                ui.painter().rect_filled(fixed, 0.0, fill);
                name_cell(ui, fixed, a, self.art(a).as_deref(), main, t);
                if resp.clicked() || resp.secondary_clicked() {
                    self.row = Some(a.package.clone());
                }
                if resp.double_clicked() {
                    open = Some(a.clone());
                }
                let resp = resp.on_hover_text(format!("{}\n{}", a.package, a.path));
                resp.context_menu(|ui| {
                    if ui.button("작업창 열기").clicked() {
                        open = Some(a.clone());
                    }
                    ui.separator();
                    if ui.button("패키지 이름 복사").clicked() {
                        copy = Some(a.package.clone());
                    }
                    if ui.button("APK 위치 복사").clicked() {
                        copy = Some(a.path.clone());
                    }
                });
            }
        });
        self.drawn = (left, w);
        if left < head.left() {
            ui.painter().vline(head.left() + w[0] - 1.0, out.inner_rect.y_range(), Stroke::new(1.0, t.border));
        }
        self.header(ui, head, left, &w);
        if let Some(c) = copy {
            let note = format!("복사함: {c}");
            self.copy(c, note);
        }
        if let Some(a) = open {
            self.open(a);
        }
    }

    pub(super) fn status_bar(&self, ui: &mut Ui, shown: usize) {
        let t = theme::tokens(self.dark);
        if let Some(j) = &self.job {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let stopping = j.cancel.load(Ordering::Relaxed);
                    if ui.add_enabled(!stopping, egui::Button::new("취소")).clicked() {
                        j.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(if self.closing.is_some() && j.finish { "설치를 마치면 닫습니다" } else if self.closing.is_some() { "정리하고 닫는 중" } else if stopping { "취소하는 중" } else { &j.text }).truncate());
                    });
                });
            });
        }
        ui.horizontal(|ui| {
            let (color, text) = match (self.device(), &self.adb_error) {
                (_, Some(_)) => (t.error, "adb 연결 안 됨".to_string()),
                (Some(d), _) => {
                    let (c, s) = look(d, t);
                    (c, format!("{} {s}", d.name()))
                }
                _ => (t.text_weak, "연결된 폰 없음".to_string()),
            };
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, color);
            // From the right: a long note gets what is left
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.apps.is_empty() {
                    ui.label(format!("{shown} / {}개", self.apps.len()));
                }
                if self.loading {
                    ui.add(egui::Spinner::new().size(14.0));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(text).truncate());
                    ui.add_space(10.0);
                    // Shows all of it when pointed at
                    ui.add(egui::Label::new(RichText::new(&self.note).color(t.text_weak)).truncate());
                });
            });
        });
    }
}

/// Paints one cell of `row`, ending in "…" when the column is too narrow.
fn cell(ui: &Ui, row: egui::Rect, w: &[f32; 5], col: usize, text: &str, font: FontId, color: egui::Color32) {
    let x = row.left() + w[..col].iter().sum::<f32>() + PAD;
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((w[col] - 2.0 * PAD).max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(x, row.center().y - g.size().y / 2.0), g, color);
}

/// The first column: the icon, and the app's name over its package.
fn name_cell(ui: &Ui, r: egui::Rect, a: &App, art: Option<&Art>, color: egui::Color32, t: &theme::Tokens) {
    let icon = egui::Rect::from_center_size(egui::pos2(r.left() + 28.0, r.center().y), vec2(32.0, 32.0));
    let (x, width) = (r.left() + ICON, (r.width() - ICON - PAD).max(0.0));
    let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    match art.and_then(|a| a.small.as_ref()) {
        Some(tex) => {
            let mut m = egui::Image::new((tex.id(), icon.size())).corner_radius(8);
            if a.disabled {
                m = m.tint(egui::Color32::from_white_alpha(110));
            }
            m.paint_at(ui, icon);
        }
        None => {
            painter.rect_filled(icon, 8, theme::glass(ui, 12.0));
        }
    }
    let line = |text: &str, font, color, y: f32| {
        let g = theme::cut(ui, text, font, color, width, 1);
        painter.galley(egui::pos2(x, y - g.size().y / 2.0), g, color);
    };
    match art.and_then(|a| a.label.as_deref()) {
        Some(label) => {
            line(label, theme::medium(13.5), color, r.center().y - 8.5);
            line(&a.package, FontId::proportional(11.5), t.text_weak, r.center().y + 9.0);
        }
        None => line(&a.package, ui_font(), color, r.center().y),
    }
}

pub(super) fn kind(a: &App, t: &theme::Tokens) -> (&'static str, egui::Color32) {
    match (a.disabled, a.system) {
        (true, _) => ("사용 중지", t.warn),
        (_, true) => ("시스템", t.text_weak),
        _ => ("설치", t.accent),
    }
}

/// Dot colour and word for a phone's state.
fn look<'a>(d: &'a Device, t: &theme::Tokens) -> (egui::Color32, &'a str) {
    match &d.state {
        State::Ready => (t.ok, "연결됨"),
        State::Unauthorized => (t.warn, "허용 대기 중"),
        State::Offline => (t.error, "응답 없음"),
        State::Other(o) => (t.warn, o),
    }
}

pub(super) fn installer(a: &App) -> &str {
    match a.installer.as_deref() {
        Some("com.android.vending") => "Play 스토어",
        Some("com.sec.android.app.samsungapps") => "Galaxy Store",
        Some("com.skt.skaf.A000Z00040") => "원스토어",
        Some(o) => o,
        None => "-",
    }
}
