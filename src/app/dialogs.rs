//! The windows over the page: settings, questions, and how an export or task ended.

use super::jobs::show_project;
use super::*;

impl Rapps {
    pub(super) fn open_setup(&mut self, error: &str) {
        self.setup = Some(Setup { jadx: work::find_jadx(self.jadx.as_deref()), cache: None, error: error.to_string() });
        self.look_at_cache(false);
    }

    /// Counts what jadx has in its cache, after deleting it if `empty`.
    fn look_at_cache(&self, empty: bool) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let dir = work::jadx_cache();
            let left = empty && !work::empty(&dir);
            let _ = tx.send(Msg::Cache(work::size(&dir), left));
            ctx.request_repaint();
        });
    }

    pub(super) fn set_place(&mut self, what: Pick, place: Option<PathBuf>) {
        let (name, field) = match what {
            Pick::Jadx => ("jadx.txt", &mut self.jadx),
            Pick::Projects => ("projects.txt", &mut self.projects),
        };
        let saved = self.file.as_deref().map_or(Ok(()), |f| settings::save_path(&f.with_file_name(name), place.as_deref()));
        *field = place;
        self.refresh_projects(false);
        self.open_setup(&saved.err().map(|e| format!("설정을 저장하지 못했습니다: {e}")).unwrap_or_default());
    }

    pub(super) fn setup_button(&mut self, ui: &mut Ui) {
        if ui.add(theme::icon_button(icons::SETTINGS, 16.0).min_size(vec2(32.0, 28.0))).on_hover_text("설정").clicked() {
            self.open_setup("");
        }
    }

    pub(super) fn setup_dialog(&mut self) {
        let Some(s) = &self.setup else { return };
        let t = theme::tokens(self.dark);
        let root = self.root();
        let (mut pick, mut reset, mut close) = (None, None, false);
        let (mut depth, mut flip, mut empty) = (self.depth, false, false);
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("settings")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 520.0));
            // All of it can be reached in a small window too
            egui::ScrollArea::vertical().max_height((self.ctx.content_rect().height() - 110.0).max(80.0)).show(ui, |ui| {
                ui.label(RichText::new("설정").size(16.0).strong());
                if !s.error.is_empty() {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(&s.error).color(t.error)).wrap());
                }
                ui.add_space(12.0);
                ui.label(RichText::new("jadx-gui 위치").strong());
                let text = match &s.jadx {
                    Some(p) => p.display().to_string(),
                    None => format!("찾지 못했습니다. {} 파일을 지정해 주세요.", os::JADX_FILE),
                };
                ui.add(egui::Label::new(RichText::new(text).color(if s.jadx.is_some() { t.text_weak } else { t.warn })).wrap());
                if let (None, Some(command)) = (&s.jadx, os::JADX_INSTALL) {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("설치 명령:");
                        ui.label(RichText::new(command).monospace());
                        if ui.button("복사").clicked() {
                            self.ctx.copy_text(command.to_string());
                        }
                    });
                }
                if self.jadx.is_some() && self.jadx != s.jadx {
                    ui.add(egui::Label::new(RichText::new("지정한 파일이 없어져서 자동으로 찾았습니다.").color(t.warn)).wrap());
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("찾아보기...").clicked() {
                        pick = Some(Pick::Jadx);
                    }
                    if ui.add_enabled(self.jadx.is_some(), egui::Button::new("자동으로 찾기")).clicked() {
                        reset = Some(Pick::Jadx);
                    }
                });
                ui.add_space(14.0);
                ui.label(RichText::new("jadx 캐시").strong());
                ui.add(egui::Label::new(RichText::new("jadx가 본 앱을 다시 빨리 열려고 둔 것입니다. 비워도 작업 폴더와 APK는 그대로입니다. jadx를 닫고 비우세요.").color(t.text_weak)).wrap());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    empty = ui.add_enabled(s.cache.is_some_and(|n| n > 0), egui::Button::new("비우기")).clicked();
                    ui.label(s.cache.map_or("확인하는 중".to_string(), amount));
                });
                ui.add_space(14.0);
                ui.label(RichText::new("작업 폴더 위치").strong());
                ui.add(egui::Label::new(RichText::new(root.display().to_string()).color(t.text_weak)).wrap());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("위치 바꾸기...").clicked() {
                        pick = Some(Pick::Projects);
                    }
                    if ui.add_enabled(self.projects.is_some(), egui::Button::new("기본 위치로")).clicked() {
                        reset = Some(Pick::Projects);
                    }
                    if ui.add_enabled(root.is_dir(), egui::Button::new("폴더 열기")).clicked() {
                        show_folder(&root);
                    }
                });
                ui.add_space(14.0);
                ui.label(RichText::new("화면").strong());
                flip = ui.checkbox(&mut depth, "앱을 입체로 보여주기").changed();
                let text = match self.stage.level {
                    Level::Flat => "이 PC에는 그래픽 드라이버가 없어 아이콘만 보여줍니다.",
                    Level::Still => "이 PC에서 느려서 움직이지 않게 했습니다.",
                    _ => "끄면 아이콘만 보여줍니다. PC가 느리거나 배터리를 아낄 때 끄세요.",
                };
                ui.add(egui::Label::new(RichText::new(text).color(t.text_weak)).wrap());
            });
            ui.add_space(14.0);
            close = ui.button("닫기").clicked();
        });
        if empty {
            if let Some(s) = &mut self.setup {
                (s.cache, s.error) = (None, String::new());
            }
            self.look_at_cache(true);
        }
        if flip {
            self.depth = depth;
            let saved = self.file.as_deref().map_or(Ok(()), |f| settings::save_path(&f.with_file_name(FLAT), (!depth).then_some(Path::new("flat"))));
            if let (Err(e), Some(s)) = (saved, &mut self.setup) {
                s.error = format!("설정을 저장하지 못했습니다: {e}");
            }
        }
        if close || modal.should_close() {
            self.setup = None;
        } else if pick.is_some() {
            self.pick = pick;
        } else if let Some(what) = reset {
            self.set_place(what, None);
        }
    }

    /// The question the workspace is asking.
    pub(super) fn ask_dialog(&mut self) {
        let Some((w, ask)) = self.work.as_ref().and_then(|w| Some((w, w.ask.clone()?))) else { return };
        let t = theme::tokens(self.dark);
        let (app, files, phone) = (w.app.clone(), w.files.clone(), self.device().map(|d| format!("{} ({})", d.name(), d.serial)).unwrap_or_default());
        let (title, detail, text, choices): (_, _, _, &[&str]) = match &ask {
            Ask::Remove if app.system => ("이 앱을 삭제할까요?", phone, "시스템 앱을 현재 사용자에게서 제거합니다. 기기가 제대로 동작하지 않을 수 있습니다.", &["앱 삭제"]),
            Ask::Remove => ("이 앱을 삭제할까요?", phone, "모든 사용자에게서 앱과 데이터가 삭제되며 되돌릴 수 없습니다.", &["앱 삭제"]),
            Ask::Again(p, true) => ("이미 디컴파일한 폴더가 있습니다", p.dir.display().to_string(), "새로 디컴파일해도 기존 폴더와 수정한 내용은 그대로 남습니다.", &["기존 폴더 사용", "새로 디컴파일"]),
            Ask::Again(p, false) => ("같은 버전을 디컴파일한 폴더가 있습니다", p.dir.display().to_string(), "내용까지 같은 APK인지는 확인하지 못했습니다. 새로 디컴파일해도 기존 폴더와 수정한 내용은 그대로 남습니다.", &["기존 폴더 사용", "새로 디컴파일"]),
            Ask::Changed(_) => ("원본이 아닌 앱입니다", phone, "rapps로 서명된 앱입니다. 수정하거나 합쳐서 설치한 것이라 원본과 다릅니다. 원본이 필요하면 받은 APK 파일이나 전에 원본으로 만든 작업 폴더를 쓰세요.", &["그대로 디컴파일"]),
            Ask::Go(_) => ("설치했습니다", phone, "폰에 설치된 앱의 작업창으로 이동할까요?", &["예"]),
            Ask::Replace(..) if files.is_some() => ("설치된 앱을 삭제하고 설치할까요?", phone, "설치된 앱과 서명이 달라 덮어쓸 수 없습니다. 삭제하면 모든 사용자의 앱 데이터와 지금 설치된 APK가 사라지며 되돌릴 수 없습니다. 그 APK가 필요하면 먼저 추출해 두세요.", &["삭제하고 설치"]),
            Ask::Replace(..) => ("설치된 앱을 삭제하고 설치할까요?", phone, "설치된 앱과 서명이 달라 덮어쓸 수 없습니다. 삭제하면 모든 사용자의 앱 데이터가 사라지며 되돌릴 수 없습니다.", &["삭제하고 설치"]),
        };
        let (mut chosen, mut no) = (None, false);
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("workspace question")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 460.0));
            ui.label(RichText::new(title).size(16.0).strong());
            ui.add_space(8.0);
            ui.add(egui::Label::new(&app.package).wrap());
            ui.add(egui::Label::new(RichText::new(detail).color(t.text_weak)).wrap());
            ui.add_space(4.0);
            let color = if matches!(ask, Ask::Again(..) | Ask::Go(_)) { t.text_weak } else { t.warn };
            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                for (i, c) in choices.iter().enumerate() {
                    if ui.button(*c).clicked() {
                        chosen = Some(i);
                    }
                }
                no = ui.button(if matches!(ask, Ask::Go(_)) { "아니요" } else { "취소" }).clicked();
            });
        });
        if chosen.is_some() || no || modal.should_close() {
            if let Some(w) = &mut self.work {
                w.ask = None;
            }
        }
        let (Some(i), None) = (chosen, &self.job) else { return };
        let serial = self.selected.clone().unwrap_or_default();
        match ask {
            Ask::Remove | Ask::Replace(..) if serial.is_empty() => {}
            Ask::Remove => self.run_task(Task::Remove, "삭제하는 중", move |cancel, _| {
                export::check(cancel)?;
                work::remove(&serial, &app).map(Some)
            }),
            Ask::Again(p, _) if i == 0 => {
                if let Some(w) = &mut self.work {
                    w.current = w.projects.iter().position(|x| x.dir == p.dir).unwrap_or(w.current);
                }
                let jadx = if p.resources { self.need_jadx() } else { None };
                if p.resources && jadx.is_none() {
                    return;
                }
                if let Err(e) = show_project(&p, jadx.as_deref()) {
                    self.title = "열지 못했습니다";
                    self.result = Some(Err(e.to_string()));
                }
            }
            Ask::Again(p, _) => self.decompile(p.resources),
            Ask::Changed(resources) => self.decompile(resources),
            Ask::Go(app) => self.open(app),
            Ask::Replace(app, apks) => self.run_task(if files.as_ref().is_some_and(|f| f.parts == apks) { Task::Install } else { Task::BuildInstall }, REPLACING, move |cancel, step| {
                export::check(cancel)?;
                work::remove(&serial, &app)?;
                // From here on the app is gone: finish even when cancelled
                work::install(&serial, &apks, &AtomicBool::new(false), step).map(|_| Some("삭제하고 설치했습니다.".to_string())).map_err(|e| std::io::Error::other(format!("기존 앱은 삭제됐지만 새 APK를 설치하지 못했습니다.{}\n\n{e}", if files.is_some() { "" } else { " 원본은 작업 폴더의 original에 있습니다." })))
            }),
        }
    }

    pub(super) fn result_dialog(&mut self) {
        let Some(r) = &self.result else { return };
        let t = theme::tokens(self.dark);
        let mut close = false;
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("export result")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 460.0));
            ui.label(RichText::new(self.title).size(16.0).strong());
            ui.add_space(8.0);
            match r {
                Ok(d) => {
                    ui.add(egui::Label::new(&d.note).wrap());
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(d.path.display().to_string()).color(t.text_weak)).wrap());
                }
                Err(e) => {
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(e).color(t.error)).wrap()));
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if let Ok(d) = r {
                    if ui.button("폴더 열기").clicked() {
                        show_folder(&d.path);
                        close = true;
                    }
                }
                close |= ui.button("닫기").clicked();
            });
        });
        if close || modal.should_close() {
            self.result = None;
        }
    }
}

/// A number of bytes in words.
fn amount(n: u64) -> String {
    match n {
        0 => "비어 있음".to_string(),
        n if n < 1 << 20 => "1MB 미만".to_string(),
        n if n < 1 << 30 => format!("{}MB", n >> 20),
        n => format!("{:.1}GB", n as f64 / (1u64 << 30) as f64),
    }
}
