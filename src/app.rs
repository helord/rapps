//! The window: toolbar on top, phones on the left, the app list in the middle, status bar below.
//! Double-clicking an app puts its workspace in place of the list.

use crate::adb::{self, App, Device, State};
use crate::export::{self, Kind, Request};
use crate::settings;
use crate::theme;
use crate::work::{self, Access};
use egui::{Align, Align2, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

enum Msg {
    Devices(Vec<Device>),
    AdbError(String),
    /// Result of load number `.0` (older loads are ignored)
    Apps(u64, Result<Vec<App>, String>),
    /// What the running export is doing
    Step(String),
    /// The export ended; `None` when no place was chosen or it was cancelled
    Exported(Option<Result<export::Done, String>>),
    /// A task of the workspace ended; `None` when no file was chosen or it was cancelled
    Worked(Task, Option<Result<String, String>>),
    /// How to reach the data of app `.1` on phone `.0`
    Access(String, String, Result<Access, String>),
    /// The file chosen as jadx-gui
    Jadx(PathBuf),
}

/// The open settings window.
struct Setup {
    /// The jadx-gui in use
    jadx: Option<PathBuf>,
    /// What is missing or went wrong
    error: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    Decompile,
    Install,
    Remove,
}

/// The app whose workspace is open, on the selected phone.
struct Work {
    app: App,
    /// `None` while the phone is being asked
    access: Option<Result<Access, String>>,
    /// Folder with the APKs copied for decompiling
    folder: Option<PathBuf>,
    /// Asking whether to remove the app
    confirm: bool,
}

/// What was clicked in the workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Decompile,
    /// Without the resources
    DecompileCode,
    OpenFolder,
    Install,
    Remove,
    DataConsole,
    AppConsole,
}

struct Job {
    text: String,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    User,
    System,
}

pub struct Rapps {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// `None` until adb has answered for the first time
    devices: Option<Vec<Device>>,
    adb_error: Option<String>,
    /// Serial of the phone whose apps are shown
    selected: Option<String>,
    /// The user clicked that phone, so it stays selected for as long as it is connected
    picked: bool,
    apps: Vec<App>,
    apps_error: Option<String>,
    loading: bool,
    load_id: Arc<AtomicU64>,
    filter: Filter,
    search: String,
    row: Option<String>,
    note: String,
    dark: bool,
    /// Column widths set by the user; `None` = automatic
    widths: [Option<f32>; 5],
    /// Width that shows each column's longest text among the listed apps
    fit: Option<[f32; 5]>,
    /// The apps `fit` was measured for
    fit_rows: Vec<usize>,
    /// Screen x where the first column would be if it scrolled along, and the widths, as last drawn
    drawn: (f32, [f32; 5]),
    /// Where the widths are kept; `None` = not saved
    file: Option<PathBuf>,
    /// Export chosen in the menu, started once the window is at hand for the file dialog
    wanted: Option<Request>,
    job: Option<Job>,
    result: Option<Result<export::Done, String>>,
    /// Title for a failed `result`
    failed: &'static str,
    work: Option<Work>,
    /// Phone to install on, once the window is at hand for the file dialog
    install_on: Option<String>,
    /// jadx-gui chosen by the user; `None` = search for it
    jadx: Option<PathBuf>,
    setup: Option<Setup>,
    /// Ask for the jadx-gui file, once the window is at hand
    pick_jadx: bool,
    /// When the user closed the window during an export; it closes once the export has cleaned up
    closing: Option<Instant>,
}

/// Closing again after this long no longer waits for the export
const CLOSE_WAIT: Duration = Duration::from_secs(5);

const COLS: [&str; 5] = ["패키지", "종류", "버전 코드", "설치한 곳", "APK 위치"];
const MIN_COL: f32 = 48.0;
/// Space left and right of the text in a cell
const PAD: f32 = 10.0;
/// Below this window width the search box gets its own line and a lone phone's panel is hidden
const NARROW: f32 = 640.0;

fn mono() -> FontId {
    FontId::monospace(13.0)
}

fn ui_font() -> FontId {
    FontId::proportional(13.0)
}

impl Rapps {
    pub fn new(ctx: &egui::Context) -> Self {
        let app = Self::idle(ctx, settings::path());
        let (t, c) = (app.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let ok = t.send(m).is_ok();
                c.request_repaint();
                ok
            };
            loop {
                let e = adb::track(|d| {
                    send(Msg::Devices(d));
                });
                if !send(Msg::AdbError(e.to_string())) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        app
    }

    /// The window without the thread that watches adb.
    fn idle(ctx: &egui::Context, file: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let dark = ctx.system_theme() != Some(egui::Theme::Light);
        theme::apply(ctx, dark);
        Rapps {
            ctx: ctx.clone(),
            tx,
            rx,
            devices: None,
            adb_error: None,
            selected: None,
            picked: false,
            apps: Vec::new(),
            apps_error: None,
            loading: false,
            load_id: Arc::new(AtomicU64::new(0)),
            filter: Filter::All,
            search: String::new(),
            row: None,
            note: String::new(),
            dark,
            widths: file.as_deref().map(|f| settings::load(f, MIN_COL)).unwrap_or_default(),
            fit: None,
            fit_rows: Vec::new(),
            drawn: (0.0, [0.0; 5]),
            file: file.clone(),
            wanted: None,
            job: None,
            result: None,
            failed: "",
            work: None,
            install_on: None,
            jadx: file.as_deref().and_then(|f| settings::load_jadx(&f.with_file_name("jadx.txt"))),
            setup: None,
            pick_jadx: false,
            closing: None,
        }
    }

    fn device(&self) -> Option<&Device> {
        let s = self.selected.as_ref()?;
        self.devices.as_ref()?.iter().find(|d| &d.serial == s)
    }

    fn ready(&self) -> bool {
        self.device().is_some_and(|d| d.state == State::Ready)
    }

    /// Forgets the shown list and any load still running.
    fn clear(&mut self) {
        self.load_id.fetch_add(1, Ordering::Relaxed);
        self.loading = false;
        self.apps.clear();
        self.apps_error = None;
        self.row = None;
        self.work = None;
        self.note.clear();
    }

    fn select(&mut self, serial: Option<String>) {
        self.clear();
        self.selected = serial;
        if self.ready() {
            self.load();
        }
    }

    fn load(&mut self) {
        let Some(serial) = self.selected.clone() else { return };
        let id = self.load_id.fetch_add(1, Ordering::Relaxed) + 1;
        self.loading = true;
        self.apps_error = None;
        self.note.clear();
        let (tx, ctx, cur) = (self.tx.clone(), self.ctx.clone(), self.load_id.clone());
        std::thread::spawn(move || {
            let mut r = adb::list_apps(&serial);
            // A phone that is still booting shows up in adb before its package service runs
            for _ in 0..30 {
                let booting = r.as_ref().is_err_and(|e| e.to_string().contains("Can't find service"));
                if !booting || cur.load(Ordering::Relaxed) != id {
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
                r = adb::list_apps(&serial);
            }
            let _ = tx.send(Msg::Apps(id, r.map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
    }

    fn on_devices(&mut self, new: Vec<Device>) {
        let was_ready = self.ready();
        self.adb_error = None;
        self.devices = Some(new);
        self.picked &= self.device().is_some();
        let next = choose(self.devices.as_deref().unwrap_or_default(), self.selected.as_deref(), self.picked);
        if next != self.selected {
            self.select(next);
        } else if self.ready() != was_ready {
            // The phone was allowed, or dropped to offline / unauthorized
            self.select(self.selected.clone());
        }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Devices(d) => self.on_devices(d),
                Msg::AdbError(e) => {
                    self.adb_error = Some(e);
                    self.devices = None;
                    self.select(None);
                }
                Msg::Step(s) => {
                    if let Some(j) = &mut self.job {
                        j.text = s;
                    }
                }
                Msg::Exported(r) => {
                    self.job = None;
                    self.failed = "APK를 추출하지 못했습니다";
                    self.result = r;
                }
                Msg::Worked(task, r) => {
                    self.job = None;
                    if task != Task::Decompile && self.ready() {
                        self.load();
                    }
                    if let (Task::Decompile, Some(w), Some(s)) = (task, &mut self.work, &self.selected) {
                        w.folder = work::copied_to(&work::decompile_root(), s, &w.app);
                    }
                    match r {
                        Some(Ok(note)) => self.note = note,
                        Some(Err(e)) => {
                            self.failed = match task {
                                Task::Decompile => "디컴파일하지 못했습니다",
                                Task::Install => "설치하지 못했습니다",
                                Task::Remove => "삭제하지 못했습니다",
                            };
                            self.result = Some(Err(e));
                        }
                        None => {}
                    }
                }
                Msg::Access(serial, package, a) => {
                    if let Some(w) = &mut self.work {
                        if self.selected.as_ref() == Some(&serial) && w.app.package == package {
                            w.access = Some(a);
                        }
                    }
                }
                Msg::Jadx(p) => {
                    if work::is_jadx(&p) {
                        self.set_jadx(Some(p));
                    } else if let Some(s) = &mut self.setup {
                        s.error = "jadx-gui가 아닙니다. 이름이 jadx-gui로 시작하는 .exe나 .bat 파일을 고르세요.".to_string();
                    }
                }
                Msg::Apps(id, r) => {
                    if id != self.load_id.load(Ordering::Relaxed) {
                        continue;
                    }
                    self.loading = false;
                    match r {
                        Ok(a) => {
                            self.apps = a;
                            self.fit = None;
                            // The app may have been replaced or removed
                            if let Some(package) = self.work.as_ref().map(|w| w.app.package.clone()) {
                                match self.apps.iter().find(|a| a.package == package).cloned() {
                                    Some(a) if self.work.as_ref().is_some_and(|w| w.app == a) => {}
                                    Some(a) => self.open(a),
                                    None => self.work = None,
                                }
                            }
                        }
                        Err(e) => {
                            self.apps.clear();
                            self.apps_error = Some(e);
                        }
                    }
                }
            }
        }
    }

    /// Runs before every frame, and also while the window is minimized.
    fn tick(&mut self) {
        self.poll();
        if self.ctx.input(|i| i.viewport().close_requested()) {
            // Exiting now would leave half-copied files and a running Java behind
            if let Some(j) = &self.job {
                if self.closing.is_none_or(|t| t.elapsed() < CLOSE_WAIT) {
                    j.cancel.store(true, Ordering::Relaxed);
                    self.closing.get_or_insert_with(Instant::now);
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
        } else if self.closing.is_some() && self.job.is_none() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Asks where to save, then exports, both away from the UI thread.
    fn export(&mut self, r: Request, dialog: rfd::FileDialog) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { text: "저장할 위치 선택 중".to_string(), cancel: cancel.clone() });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            let dest = match r.kind {
                Kind::Original => dialog.set_title("원본 APK를 저장할 폴더 선택").pick_folder(),
                Kind::Single => dialog.set_title("단일 APK 저장").add_filter("APK", &["apk"]).set_file_name(format!("{}-single.apk", r.stem())).save_file(),
            };
            let Some(dest) = dest else { return send(Msg::Exported(None)) };
            let keys = settings::dir().unwrap_or_else(std::env::temp_dir);
            let out = export::run(&r, &dest, &keys, &cancel, &|s| send(Msg::Step(s)));
            send(Msg::Exported(if cancel.load(Ordering::Relaxed) && out.is_err() { None } else { Some(out.map_err(|e| e.to_string())) }));
        });
    }

    /// Opens an app's workspace.
    fn open(&mut self, app: App) {
        let Some(serial) = self.selected.clone() else { return };
        let (tx, ctx, package) = (self.tx.clone(), self.ctx.clone(), app.package.clone());
        self.row = Some(package.clone());
        let folder = work::copied_to(&work::decompile_root(), &serial, &app);
        self.work = Some(Work { app, access: None, folder, confirm: false });
        std::thread::spawn(move || {
            let a = work::access(&serial, &package).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Access(serial, package, a));
            ctx.request_repaint();
        });
    }

    /// Runs a task away from the UI thread. `f` returns `None` when no file was chosen.
    fn run_task(&mut self, task: Task, text: &str, f: impl FnOnce(&AtomicBool, &dyn Fn(String)) -> std::io::Result<Option<String>> + Send + 'static) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { text: text.to_string(), cancel: cancel.clone() });
        self.note.clear();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            let out = f(&cancel, &|s| send(Msg::Step(s)));
            let stopped = cancel.load(Ordering::Relaxed) && out.is_err();
            send(Msg::Worked(task, if stopped { None } else { out.map_err(|e| e.to_string()).transpose() }));
        });
    }

    fn install(&mut self, serial: String, dialog: rfd::FileDialog) {
        self.run_task(Task::Install, "설치할 APK 선택 중", move |cancel, step| {
            let Some(files) = dialog.set_title("설치할 APK 선택 (split APK는 모두 함께 선택)").add_filter("APK", &["apk"]).pick_files() else { return Ok(None) };
            export::check(cancel)?;
            work::install(&serial, &files, cancel, step).map(Some)
        });
    }

    fn open_setup(&mut self, error: &str) {
        self.setup = Some(Setup { jadx: work::find_jadx(self.jadx.as_deref()), error: error.to_string() });
    }

    fn set_jadx(&mut self, jadx: Option<PathBuf>) {
        let saved = self.file.as_deref().map_or(Ok(()), |f| settings::save_jadx(&f.with_file_name("jadx.txt"), jadx.as_deref()));
        self.jadx = jadx;
        self.open_setup(&saved.err().map(|e| format!("설정을 저장하지 못했습니다: {e}")).unwrap_or_default());
    }

    fn decompile(&mut self, r: Request, resources: bool) {
        let Some(jadx) = work::find_jadx(self.jadx.as_deref()) else {
            return self.open_setup("디컴파일하려면 jadx-gui가 필요합니다. 아래에서 jadx-gui 파일을 지정해 주세요.");
        };
        let keep = settings::dir().unwrap_or_else(std::env::temp_dir);
        self.run_task(Task::Decompile, "디컴파일 준비 중", move |cancel, step| work::decompile(&r, &jadx, resources, &keep, cancel, step).map(Some));
    }

    fn act(&mut self, act: Act) {
        let (Some(w), Some(serial)) = (&mut self.work, self.selected.clone()) else { return };
        let app = w.app.clone();
        let command = match act {
            Act::Decompile | Act::DecompileCode => {
                let r = Request { kind: Kind::Original, serial, package: app.package, version: app.version_code };
                return self.decompile(r, act == Act::Decompile);
            }
            Act::OpenFolder => {
                if let Some(d) = &w.folder {
                    show_in_explorer(d);
                }
                return;
            }
            Act::Install => {
                self.install_on = Some(serial);
                return;
            }
            Act::Remove => {
                w.confirm = true;
                return;
            }
            Act::DataConsole => match &w.access {
                Some(Ok(a)) => work::data_command(a, &app.package),
                _ => return,
            },
            Act::AppConsole => work::app_command(&app.path),
        };
        if let Err(e) = command.and_then(|c| work::open_console(&serial, &format!("rapps - {}", app.package), &c)) {
            self.failed = "콘솔을 열지 못했습니다";
            self.result = Some(Err(e.to_string()));
        }
    }

    fn work_toolbar(&mut self, ui: &mut Ui) {
        let mut back = self.result.is_none() && self.setup.is_none() && self.work.as_ref().is_some_and(|w| !w.confirm) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            back |= ui.add(theme::icon_button("\u{E72B}", 16.0).min_size(vec2(32.0, 28.0))).on_hover_text("목록으로 (Esc)").clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.setup_button(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if let Some(w) = &self.work {
                        ui.add(egui::Label::new(RichText::new(&w.app.package).size(15.0).strong()).truncate());
                    }
                });
            });
        });
        if back {
            self.work = None;
        }
    }

    fn work_page(&mut self, ui: &mut Ui) {
        let t = theme::tokens(self.dark);
        let (free, ready) = (self.job.is_none() && !self.loading, self.ready());
        let Some(w) = &self.work else { return };
        let a = &w.app;
        let (data, data_ok) = match &w.access {
            None => ("폰의 권한을 확인하는 중입니다. 폰에 허용 창이 뜨면 허용해 주세요.".to_string(), false),
            Some(Err(e)) => (format!("권한을 확인하지 못했습니다: {e}"), false),
            Some(Ok(Access { how: None, .. })) => ("열 수 없습니다. root 권한이 있는 기기이거나 디버그용 앱이어야 합니다.".to_string(), false),
            Some(Ok(x)) => (work::data_dir(x.user, &a.package), true),
        };
        let remove = if a.system { "현재 사용자에게서만 제거합니다. 시스템 앱이라 APK는 남습니다." } else { "앱과 데이터를 기기에서 삭제합니다." };
        let (folder, has_folder) = match &w.folder {
            Some(d) => (d.display().to_string(), true),
            None => (format!("아직 없습니다. 디컴파일하면 APK가 {} 안에 복사됩니다.", work::decompile_root().display()), false),
        };
        let rows = [
            (Act::Decompile, "디컴파일", "APK를 PC로 복사해 jadx로 엽니다.", ready && free),
            (Act::DecompileCode, "디컴파일 (-r)", "리소스는 풀지 않고 코드만 엽니다. 더 빠릅니다.", ready && free),
            (Act::OpenFolder, "디컴파일 폴더 열기", folder.as_str(), has_folder),
            (Act::Install, "설치", "PC의 APK를 설치하거나 덮어씁니다. 앱 데이터는 유지됩니다.", ready && free),
            (Act::Remove, "삭제", remove, ready && free),
            (Act::DataConsole, "데이터 폴더 콘솔", data.as_str(), ready && data_ok),
            (Act::AppConsole, "APK 폴더 콘솔", work::app_dir(&a.path), ready),
        ];
        let mut act = None;
        Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (name, value) in [("종류", kind(a, t).0), ("버전 코드", a.version_code.as_deref().unwrap_or("-")), ("설치한 곳", installer(a)), ("APK 위치", a.path.as_str())] {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(vec2(80.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(80.0);
                            ui.label(RichText::new(name).color(t.text_weak));
                        });
                        ui.add(egui::Label::new(value).wrap());
                    });
                }
                ui.add_space(14.0);
                for (what, name, text, on) in rows {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(on, egui::Button::new(name).min_size(vec2(150.0, 34.0))).clicked() {
                            act = Some(what);
                        }
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(text).color(t.text_weak)).wrap());
                    });
                    ui.add_space(4.0);
                }
            });
        });
        if let Some(what) = act {
            self.act(what);
        }
    }

    fn setup_button(&mut self, ui: &mut Ui) {
        if ui.add(theme::icon_button("\u{E713}", 16.0).min_size(vec2(32.0, 28.0))).on_hover_text("설정").clicked() {
            self.open_setup("");
        }
    }

    fn setup_dialog(&mut self) {
        let Some(s) = &self.setup else { return };
        let t = theme::tokens(self.dark);
        let (mut pick, mut auto, mut close) = (false, false, false);
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("settings")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 520.0));
            ui.label(RichText::new("설정").size(16.0).strong());
            if !s.error.is_empty() {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&s.error).color(t.error)).wrap());
            }
            ui.add_space(12.0);
            ui.label(RichText::new("jadx-gui 위치").strong());
            let text = match &s.jadx {
                Some(p) => p.display().to_string(),
                None => "찾지 못했습니다. jadx-gui로 시작하는 .exe나 .bat 파일을 지정해 주세요.".to_string(),
            };
            ui.add(egui::Label::new(RichText::new(text).color(if s.jadx.is_some() { t.text_weak } else { t.warn })).wrap());
            if self.jadx.is_some() && self.jadx != s.jadx {
                ui.add(egui::Label::new(RichText::new("지정한 파일이 없어져서 자동으로 찾았습니다.").color(t.warn)).wrap());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                pick = ui.button("찾아보기...").clicked();
                auto = ui.add_enabled(self.jadx.is_some(), egui::Button::new("자동으로 찾기")).clicked();
            });
            ui.add_space(14.0);
            ui.label(RichText::new("디컴파일 폴더").strong());
            let root = work::decompile_root();
            ui.add(egui::Label::new(RichText::new(root.display().to_string()).color(t.text_weak)).wrap());
            ui.add_space(4.0);
            if ui.add_enabled(root.is_dir(), egui::Button::new("폴더 열기")).clicked() {
                show_in_explorer(&root);
            }
            ui.add_space(14.0);
            close = ui.button("닫기").clicked();
        });
        if close || modal.should_close() {
            self.setup = None;
        } else if pick {
            self.pick_jadx = true;
        } else if auto {
            self.set_jadx(None);
        }
    }

    /// Asks before removing the app.
    fn remove_dialog(&mut self) {
        let Some(w) = self.work.as_mut().filter(|w| w.confirm) else { return };
        let t = theme::tokens(self.dark);
        let phone = self.devices.iter().flatten().find(|d| Some(&d.serial) == self.selected.as_ref()).map(|d| format!("{} ({})", d.name(), d.serial)).unwrap_or_default();
        let (mut yes, mut no) = (false, false);
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("remove app")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 460.0));
            ui.label(RichText::new("이 앱을 삭제할까요?").size(16.0).strong());
            ui.add_space(8.0);
            ui.add(egui::Label::new(&w.app.package).wrap());
            ui.add(egui::Label::new(RichText::new(phone).color(t.text_weak)).wrap());
            ui.add_space(4.0);
            let text = if w.app.system { "시스템 앱을 현재 사용자에게서 제거합니다. 기기가 제대로 동작하지 않을 수 있습니다." } else { "모든 사용자에게서 앱과 데이터가 삭제되며 되돌릴 수 없습니다." };
            ui.add(egui::Label::new(RichText::new(text).color(t.warn)).wrap());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                yes = ui.button("앱 삭제").clicked();
                no = ui.button("취소").clicked();
            });
        });
        if yes || no || modal.should_close() {
            w.confirm = false;
        }
        let app = w.app.clone();
        if let (true, Some(serial)) = (yes && self.job.is_none(), self.selected.clone()) {
            self.run_task(Task::Remove, "삭제하는 중", move |cancel, _| {
                export::check(cancel)?;
                work::remove(&serial, &app).map(Some)
            });
        }
    }

    fn result_dialog(&mut self) {
        let Some(r) = &self.result else { return };
        let t = theme::tokens(self.dark);
        let mut close = false;
        let frame = Frame::window(&self.ctx.global_style()).inner_margin(Margin::symmetric(22, 18));
        let modal = egui::Modal::new(egui::Id::unique("export result")).frame(frame).show(&self.ctx, |ui| {
            ui.set_width((self.ctx.content_rect().width() - 80.0).clamp(240.0, 460.0));
            let title = if r.is_ok() { "APK 추출 완료" } else { self.failed };
            ui.label(RichText::new(title).size(16.0).strong());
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
                        show_in_explorer(&d.path);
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

    fn copy(&mut self, text: String, note: String) {
        self.ctx.copy_text(text);
        self.note = note;
    }

    fn visible(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let hit = |a: &App| match self.filter {
            Filter::All => true,
            Filter::User => !a.system,
            Filter::System => a.system,
        } && (q.is_empty() || a.package.to_lowercase().contains(&q));
        (0..self.apps.len()).filter(|&i| hit(&self.apps[i])).collect()
    }

    fn search_box(&mut self, ui: &mut Ui, width: f32) {
        let r = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("패키지 이름 검색 (Ctrl+F)").desired_width(width).margin(Margin::symmetric(6, 4)));
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            r.request_focus();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, shown: &[usize], narrow: bool) {
        let big = |g: &str| theme::icon_button(g, 16.0).min_size(vec2(32.0, 28.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let can = self.ready() && !self.loading;
            let refresh = ui.add_enabled(can, big("\u{E72C}")).on_hover_text("새로 고침 (F5)");
            if refresh.clicked() || (can && ui.input(|i| i.key_pressed(egui::Key::F5))) {
                self.load();
            }
            if ui.add_enabled(!shown.is_empty(), big("\u{E8C8}")).on_hover_text("보이는 목록을 모두 복사").clicked() {
                let text = shown.iter().map(|&i| self.apps[i].package.as_str()).collect::<Vec<_>>().join("\r\n");
                self.copy(text, format!("{}개 복사함", shown.len()));
            }
            ui.add_space(6.0);
            let sys = self.apps.iter().filter(|a| a.system).count();
            let labels = [format!("전체 {}", self.apps.len()), format!("설치한 앱 {}", self.apps.len() - sys), format!("시스템 {sys}")];
            theme::segmented(ui, &mut self.filter, &[(Filter::All, &labels[0]), (Filter::User, &labels[1]), (Filter::System, &labels[2])]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, tip) = if self.dark { ("\u{E706}", "밝은 테마") } else { ("\u{E708}", "어두운 테마") };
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

    fn device_panel(&mut self, ui: &mut Ui) {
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
            return s("앱 목록을 가져오지 못했습니다", &format!("{e}\nF5를 눌러 다시 시도하세요."), false);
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
            let text = [longest(|a| &a.package), widest(|a| kind(a, &theme::DARK).0), longest(|a| a.version_code.as_deref().unwrap_or("-")), widest(installer), longest(|a| &a.path)];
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

    fn list(&mut self, ui: &mut Ui, shown: &[usize]) {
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
            });
            return;
        }

        const H: f32 = 24.0;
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
        let mut wanted = None;
        let (busy, ready) = (self.job.is_some(), self.ready());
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
                } else if n % 2 == 1 {
                    t.faint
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
                cell(ui, fixed, &w, 0, &a.package, mono(), main);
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
                    ui.separator();
                    ui.add_enabled_ui(ready && !busy, |ui| {
                        ui.menu_button("APK 추출", |ui| {
                            for (kind, text, tip) in [
                                (Kind::Original, "원본 추출", "폰에 있는 APK 파일을 그대로 저장합니다. 서명이 유지됩니다."),
                                (Kind::Single, "단일 APK 추출", "나뉜 APK를 하나로 합칩니다. 서명이 바뀌므로 분석용입니다."),
                            ] {
                                if ui.button(text).on_hover_text(tip).clicked() {
                                    if let Some(serial) = self.selected.clone() {
                                        wanted = Some(Request { kind, serial, package: a.package.clone(), version: a.version_code.clone() });
                                    }
                                }
                            }
                        });
                    });
                });
            }
        });
        if wanted.is_some() {
            self.wanted = wanted;
        }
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

    fn status_bar(&self, ui: &mut Ui, shown: usize) {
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
                        ui.add(egui::Label::new(if self.closing.is_some() { "정리하고 닫는 중" } else if stopping { "취소하는 중" } else { &j.text }).truncate());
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
            ui.label(text);
            ui.add_space(10.0);
            ui.label(RichText::new(&self.note).color(t.text_weak));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.apps.is_empty() {
                    ui.label(format!("{shown} / {}개", self.apps.len()));
                }
                if self.loading {
                    ui.add(egui::Spinner::new().size(14.0));
                }
            });
        });
    }
}

/// The phone to show after the device list changed: the current one while it is connected, unless
/// it was chosen automatically, is not usable, and another one is.
fn choose(list: &[Device], current: Option<&str>, picked: bool) -> Option<String> {
    let cur = list.iter().find(|d| Some(d.serial.as_str()) == current);
    let ready = list.iter().find(|d| d.state == State::Ready);
    let d = match cur {
        Some(c) if picked || c.state == State::Ready => Some(c),
        _ => ready.or(cur).or(list.first()),
    };
    d.map(|d| d.serial.clone())
}

/// Paints one cell of `row`, ending in "…" when the column is too narrow.
fn cell(ui: &Ui, row: egui::Rect, w: &[f32; 5], col: usize, text: &str, font: FontId, color: egui::Color32) {
    let x = row.left() + w[..col].iter().sum::<f32>() + PAD;
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((w[col] - 2.0 * PAD).max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(x, row.center().y - g.size().y / 2.0), g, color);
}

fn kind(a: &App, t: &theme::Tokens) -> (&'static str, egui::Color32) {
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

fn installer(a: &App) -> &str {
    match a.installer.as_deref() {
        Some("com.android.vending") => "Play 스토어",
        Some("com.sec.android.app.samsungapps") => "Galaxy Store",
        Some("com.skt.skaf.A000Z00040") => "원스토어",
        Some(o) => o,
        None => "-",
    }
}

impl Rapps {
    fn draw(&mut self, ui: &mut Ui) {
        let shown = self.visible();
        let canvas = theme::tokens(self.dark).canvas;
        let narrow = ui.available_width() < NARROW;
        egui::Panel::top("toolbar").frame(Frame::new().fill(canvas).inner_margin(Margin::symmetric(6, 5))).show(ui, |ui| if self.work.is_some() { self.work_toolbar(ui) } else { self.toolbar(ui, &shown, narrow) });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, shown.len()));
        // The status bar names the phone too, so a small window only needs the panel to choose one
        if !narrow || self.devices.as_ref().is_some_and(|d| d.len() > 1) {
            egui::Panel::left("devices").resizable(true).default_size(210.0).min_size(130.0).show(ui, |ui| self.device_panel(ui));
        }
        // The toolbar, or a phone picked in the panel, may have changed what is listed
        let shown = self.visible();
        egui::CentralPanel::default().frame(Frame::NONE.fill(canvas)).show(ui, |ui| if self.work.is_some() { self.work_page(ui) } else { self.list(ui, &shown) });
        self.remove_dialog();
        self.setup_dialog();
        self.result_dialog();
    }
}

impl eframe::App for Rapps {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        theme::sync_titlebar(&self.ctx, self.dark);
        self.draw(ui);
        if let Some(r) = self.wanted.take() {
            self.export(r, rfd::FileDialog::new().set_parent(frame));
        }
        if let Some(serial) = self.install_on.take() {
            self.install(serial, rfd::FileDialog::new().set_parent(frame));
        }
        if std::mem::take(&mut self.pick_jadx) {
            let mut dialog = rfd::FileDialog::new().set_parent(frame).set_title("jadx-gui 파일 선택").add_filter("jadx-gui", &["exe", "bat"]);
            if let Some(d) = self.setup.as_ref().and_then(|s| s.jadx.as_ref()).and_then(|p| p.parent()) {
                dialog = dialog.set_directory(d);
            }
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                if let Some(p) = dialog.pick_file() {
                    let _ = tx.send(Msg::Jadx(p));
                    ctx.request_repaint();
                }
            });
        }
    }
}

/// Opens the folder a file is in, or the folder itself.
fn show_in_explorer(p: &std::path::Path) {
    let dir = if p.is_dir() { Some(p) } else { p.parent() };
    if let Some(d) = dir {
        let _ = std::process::Command::new("explorer.exe").arg(d).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, pos2};

    struct Win {
        ctx: egui::Context,
        app: Rapps,
        size: egui::Vec2,
        time: f64,
        shapes: Vec<egui::epaint::ClippedShape>,
        commands: Vec<egui::ViewportCommand>,
    }

    impl Win {
        fn new(size: egui::Vec2) -> Self {
            Self::with_file(size, None)
        }

        fn with_file(size: egui::Vec2, file: Option<PathBuf>) -> Self {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = Rapps::idle(&ctx, file);
            app.devices = Some(vec![Device { serial: "S".into(), state: State::Ready, model: None }]);
            app.selected = Some("S".into());
            app.apps = (0..300)
                .map(|i| App { package: format!("com.example.app{i:03}"), system: false, disabled: false, version_code: Some("1".into()), installer: None, path: format!("/data/app/{}/base.apk", "x".repeat(100)) })
                .collect();
            let mut w = Win { ctx, app, size, time: 0.0, shapes: Vec::new(), commands: Vec::new() };
            w.frame(vec![]);
            w.frame(vec![]);
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.run(events, false);
        }

        /// A frame in which the user closes the window.
        fn close(&mut self) {
            self.run(vec![], true);
        }

        fn run(&mut self, events: Vec<Event>, close: bool) {
            self.time += 0.05;
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), events, ..Default::default() };
            if close {
                input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
            }
            let app = &mut self.app;
            // No renderer here: the drawing output is dropped
            let mut out = self.ctx.run_ui(input, |ui| {
                app.tick();
                app.draw(ui);
            });
            out.textures_delta.clear();
            self.commands = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
            self.shapes = std::mem::take(&mut out.shapes);
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        /// Middle of the handle on the right edge of column `i`.
        fn grip(&self, i: usize) -> Pos2 {
            let (left, w) = self.app.drawn;
            pos2(left + w[..=i].iter().sum::<f32>(), 55.0)
        }
    }

    #[test]
    fn choosing_among_several_phones() {
        let dev = |s: &str, state| Device { serial: s.into(), state, model: None };
        let (wait, ok) = (State::Unauthorized, State::Ready);
        let list = [dev("A", wait.clone()), dev("B", ok.clone()), dev("emulator-5554", ok)];
        let pick = |list: &[Device], cur, picked| choose(list, cur, picked);
        assert_eq!(pick(&list, None, false).as_deref(), Some("B"), "first usable phone");
        assert_eq!(pick(&list, Some("A"), false).as_deref(), Some("B"), "not chosen by the user: move on");
        assert_eq!(pick(&list, Some("A"), true).as_deref(), Some("A"), "chosen by the user: stay");
        assert_eq!(pick(&list, Some("emulator-5554"), false).as_deref(), Some("emulator-5554"), "a usable phone stays");
        assert_eq!(pick(&list, Some("gone"), true).as_deref(), Some("B"), "unplugged");
        assert_eq!(pick(&list[..1], None, false).as_deref(), Some("A"));
        assert_eq!(pick(&[], Some("A"), true), None);
    }

    #[test]
    fn drag_and_fit_columns() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        for i in 0..4 {
            let (from, before) = (w.grip(i), w.app.drawn.1);
            w.frame(vec![Event::PointerMoved(from)]);
            w.button(from, true);
            w.frame(vec![Event::PointerMoved(from + vec2(20.0, 0.0))]);
            w.frame(vec![Event::PointerMoved(from + vec2(60.0, 0.0))]);
            w.button(from + vec2(60.0, 0.0), false);
            w.frame(vec![]);
            let after = w.app.drawn.1;
            assert!((after[i] - before[i] - 60.0).abs() < 1.0, "column {i}: {before:?} -> {after:?}");
            assert!((0..4).all(|k| k == i || after[k] == before[k]), "only column {i} changes");
        }
        w.time += 2.0;
        let g = w.grip(0);
        w.frame(vec![Event::PointerMoved(g)]);
        for down in [true, false, true, false] {
            w.button(g, down);
        }
        w.frame(vec![]);
        assert_eq!(w.app.drawn.1[0], w.app.fit.unwrap()[0]);
    }

    #[test]
    fn widths_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("rapps-test-{}", std::process::id()));
        let file = dir.join("columns.txt");
        let size = vec2(1100.0, 700.0);
        let mut w = Win::with_file(size, Some(file.clone()));
        let from = w.grip(0);
        w.frame(vec![Event::PointerMoved(from)]);
        w.button(from, true);
        w.frame(vec![Event::PointerMoved(from + vec2(70.0, 0.0))]);
        assert!(!file.exists(), "written once, when the drag ends");
        w.button(from + vec2(70.0, 0.0), false);
        let again = Win::with_file(size, Some(file));
        assert!(w.app.widths[0].is_some());
        assert!((again.app.drawn.1[0] - w.app.widths[0].unwrap()).abs() < 0.1);
        assert_eq!(again.app.widths[1..], [None; 4], "untouched columns stay automatic");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Centre of the text `label` in what was last drawn.
    fn find(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
        shapes.iter().rev().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }

    #[test]
    fn export_menu() {
        for (item, kind) in [("원본 추출", Kind::Original), ("단일 APK 추출", Kind::Single)] {
            let mut w = Win::new(vec2(1100.0, 700.0));
            let row = find(&w.shapes, "com.example.app003").unwrap();
            w.frame(vec![Event::PointerMoved(row)]);
            for pressed in [true, false] {
                w.frame(vec![Event::PointerButton { pos: row, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
            }
            for label in ["APK 추출", item] {
                for _ in 0..5 {
                    w.frame(vec![]);
                }
                let at = find(&w.shapes, label).unwrap_or_else(|| panic!("{label} is not in the menu"));
                w.frame(vec![Event::PointerMoved(at)]);
                w.button(at, true);
                w.button(at, false);
            }
            let r = w.app.wanted.expect("an export was asked for");
            assert_eq!((r.kind, r.serial.as_str(), r.package.as_str()), (kind, "S", "com.example.app003"));
            assert_eq!(r.stem(), "com.example.app003-1");
        }
    }

    #[test]
    fn closing_waits_for_the_export() {
        use egui::ViewportCommand::{CancelClose, Close};
        let mut w = Win::new(vec2(1100.0, 700.0));
        w.close();
        assert!(!w.commands.contains(&CancelClose), "nothing to wait for");

        let cancel = Arc::new(AtomicBool::new(false));
        w.app.job = Some(Job { text: String::new(), cancel: cancel.clone() });
        for _ in 0..2 {
            w.close();
            assert!(w.commands.contains(&CancelClose), "an impatient second click waits too");
        }
        assert!(cancel.load(Ordering::Relaxed));
        w.frame(vec![]);
        assert!(!w.commands.contains(&Close), "still cleaning up");
        w.app.tx.send(Msg::Exported(None)).unwrap();
        w.frame(vec![]);
        assert!(w.commands.contains(&Close));
        w.close();
        assert!(!w.commands.contains(&CancelClose), "now it really closes");

        // An export that does not stop cannot hold the window forever
        w.app.job = Some(Job { text: String::new(), cancel });
        w.app.closing = Instant::now().checked_sub(CLOSE_WAIT);
        w.close();
        assert!(!w.commands.contains(&CancelClose));
    }

    impl Win {
        fn click(&mut self, label: &str) {
            for _ in 0..3 {
                self.frame(vec![]);
            }
            let at = find(&self.shapes, label).unwrap_or_else(|| panic!("{label} is not shown"));
            self.frame(vec![Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
            self.time += 1.0;
            self.frame(vec![]);
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
            self.frame(vec![]);
        }

        /// Opens the workspace without asking a phone.
        fn with_work(access: Option<work::How>) -> Self {
            let mut w = Win::new(vec2(1100.0, 700.0));
            let app = w.app.apps[3].clone();
            w.app.work = Some(Work { app, access: Some(Ok(Access { user: 10, how: access })), folder: None, confirm: false });
            w.frame(vec![]);
            w
        }
    }

    #[test]
    fn double_click_opens_the_workspace() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        // No such phone: the question about access fails, wherever this runs
        w.app.selected = Some("rapps-test-no-such-phone".into());
        w.app.devices = Some(vec![Device { serial: "rapps-test-no-such-phone".into(), state: State::Offline, model: None }]);
        w.app.devices.as_mut().unwrap()[0].state = State::Ready;
        w.frame(vec![]);
        let row = find(&w.shapes, "com.example.app003").unwrap();
        w.frame(vec![Event::PointerMoved(row)]);
        for down in [true, false, true, false] {
            w.button(row, down);
        }
        assert_eq!(w.app.work.as_ref().unwrap().app.package, "com.example.app003");
        w.frame(vec![]);
        assert!(find(&w.shapes, "디컴파일").is_some());
        w.key(egui::Key::Escape);
        assert!(w.app.work.is_none());
        assert!(find(&w.shapes, "com.example.app003").is_some(), "back at the list");
    }

    #[test]
    fn removing_asks_first() {
        let mut w = Win::with_work(None);
        w.click("삭제");
        assert!(w.app.work.as_ref().unwrap().confirm && w.app.job.is_none());
        w.click("취소");
        assert!(!w.app.work.as_ref().unwrap().confirm && w.app.job.is_none());
        w.click("삭제");
        w.key(egui::Key::Escape);
        assert!(w.app.work.as_ref().is_some_and(|w| !w.confirm), "Esc closes the question, not the workspace");
        assert!(w.app.job.is_none());
        // While something runs, nothing else can start
        w.app.job = Some(Job { text: String::new(), cancel: Arc::default() });
        w.click("삭제");
        w.click("설치");
        assert!(!w.app.work.as_ref().unwrap().confirm && w.app.install_on.is_none());
        w.app.job = None;
        w.click("설치");
        assert_eq!(w.app.install_on.as_deref(), Some("S"));
    }

    #[test]
    fn choosing_jadx() {
        let dir = std::env::temp_dir().join(format!("rapps-jadx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, jadx) = (dir.join("columns.txt"), dir.join("jadx-gui-1.0.0.exe"));
        std::fs::write(&jadx, "").unwrap();
        let mut w = Win::with_file(vec2(1100.0, 700.0), Some(file.clone()));
        w.click("\u{E713}");
        w.click("찾아보기...");
        assert!(w.app.pick_jadx);
        w.app.tx.send(Msg::Jadx(dir.join("jadx.bat"))).unwrap();
        w.frame(vec![]);
        assert!(w.app.jadx.is_none() && !w.app.setup.as_ref().unwrap().error.is_empty(), "the command line jadx is refused");
        w.app.tx.send(Msg::Jadx(jadx.clone())).unwrap();
        w.frame(vec![]);
        let s = w.app.setup.as_ref().unwrap();
        assert!(s.error.is_empty() && s.jadx.as_ref() == Some(&jadx));
        let mut w = Win::with_file(vec2(1100.0, 700.0), Some(file.clone()));
        assert_eq!(w.app.jadx.as_ref(), Some(&jadx), "kept after a restart");
        w.click("\u{E713}");
        w.click("자동으로 찾기");
        w.key(egui::Key::Escape);
        assert!(w.app.setup.is_none() && w.app.jadx.is_none());
        assert!(Win::with_file(vec2(1100.0, 700.0), Some(file)).app.jadx.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn workspace_follows_the_phone() {
        let mut w = Win::with_work(Some(work::How::Su));
        assert!(find(&w.shapes, "/data/user/10/com.example.app003").is_some());
        let id = w.app.load_id.load(Ordering::Relaxed);
        let mut left = w.app.apps.clone();
        w.app.tx.send(Msg::Apps(id, Ok(left.clone()))).unwrap();
        w.frame(vec![]);
        assert!(w.app.work.as_ref().unwrap().access.is_some(), "unchanged");
        left.remove(3);
        w.app.tx.send(Msg::Apps(id, Ok(left))).unwrap();
        w.frame(vec![]);
        assert!(w.app.work.is_none(), "removed");
        let mut w = Win::with_work(None);
        w.app.tx.send(Msg::Devices(vec![])).unwrap();
        w.frame(vec![]);
        assert!(w.app.work.is_none(), "unplugged");
    }

    #[test]
    fn scrolls_sideways() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        let start = w.app.drawn.0;
        assert!(w.app.drawn.1.iter().sum::<f32>() > 1100.0, "the long path is not cut to the window");
        w.frame(vec![Event::PointerMoved(pos2(600.0, 300.0))]);
        w.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(-150.0, 0.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE }]);
        for _ in 0..20 {
            w.frame(vec![]);
        }
        assert!((start - w.app.drawn.0 - 150.0).abs() < 2.0, "header follows the rows: {start} -> {}", w.app.drawn.0);
        for text in ["com.example.app003", COLS[0]] {
            assert!(find(&w.shapes, text).unwrap().x > start, "{text} stays in view");
        }
        // Its handle still sits on its edge and starts from its real width
        let before = w.app.drawn.1[0];
        let g = pos2(start + before, 55.0);
        w.frame(vec![Event::PointerMoved(g)]);
        w.button(g, true);
        w.frame(vec![Event::PointerMoved(g + vec2(40.0, 0.0))]);
        w.button(g + vec2(40.0, 0.0), false);
        w.frame(vec![]);
        assert!((w.app.drawn.1[0] - before - 40.0).abs() < 1.0);
    }

    #[test]
    fn columns_fit_the_listed_apps() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        w.app.apps[7].path = "/short.apk".into();
        w.app.search = "app007".into();
        w.frame(vec![]);
        let fits = w.app.drawn.0 + w.app.drawn.1.iter().sum::<f32>();
        assert!(fits <= 1100.0, "long paths that are not listed do not matter: {fits}");
        w.app.search.clear();
        w.frame(vec![]);
        assert!(w.app.drawn.1.iter().sum::<f32>() > 1100.0);
    }

    #[test]
    fn the_fixed_column_leaves_room() {
        let mut w = Win::new(vec2(480.0, 400.0));
        w.app.widths[0] = Some(2000.0);
        w.frame(vec![]);
        assert!(w.app.drawn.1[0] < 480.0 * 0.61);
    }

    #[test]
    fn follows_window_size() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        let wide = w.app.drawn;
        w.size = vec2(480.0, 400.0);
        w.frame(vec![]);
        w.frame(vec![]);
        assert!(w.app.drawn.1[0] < wide.1[0] || wide.1[0] <= 192.0);
        assert_eq!(w.app.drawn.0, 0.0, "the phone panel makes room");
        w.size = vec2(2600.0, 700.0);
        w.frame(vec![]);
        w.frame(vec![]);
        let right = w.app.drawn.0 + w.app.drawn.1.iter().sum::<f32>();
        assert!((2560.0..=2600.0).contains(&right), "the last column fills a large window: {right}");
    }
}
