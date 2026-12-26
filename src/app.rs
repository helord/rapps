//! The window: toolbar on top, phones on the left, the app list in the middle, status bar below.
//! Double-clicking an app puts its workspace in place of the list; so do APK files dropped on the
//! window, which need no phone.

mod dialogs;
mod jobs;
mod list;
#[cfg(test)]
mod tests;
mod workspace;

use crate::adb::{self, App, Device, State};
use crate::art::{self, Art, Gallery};
use crate::export::{self, Kind, Request};
use crate::file::{self, Apks};
use crate::icons;
use crate::os;
use crate::project::{self, Project, Source};
use crate::settings;
use crate::stage::{Level, Pose, Stage};
use crate::theme;
use crate::work::{self, Access};
use egui::{Align, Align2, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::path::{Path, PathBuf};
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
    /// What is known of the APK of app `.1` on phone `.0`, at `.2`: signed by rapps, and its mark
    Seen(String, String, String, Option<bool>, Option<String>),
    /// APK files to open
    Given(Vec<PathBuf>),
    /// They were read; `None` when it was cancelled
    Opened(Option<Result<Apks, String>>),
    /// The bytes in jadx's cache, and whether some of it could not be deleted
    Cache(u64, bool),
    /// The place chosen in the settings
    Picked(Pick, PathBuf),
}

const REPLACING: &str = "설치된 앱 삭제 중";
const GONE: &str = "기기에 설치되어 있지 않습니다.";

/// A place to choose in the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Jadx,
    Projects,
}

/// The open settings window.
struct Setup {
    /// The jadx-gui in use
    jadx: Option<PathBuf>,
    /// The bytes in its cache; `None` while they are counted or deleted
    cache: Option<u64>,
    /// What is missing or went wrong
    error: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    Decompile,
    Build,
    BuildInstall,
    Install,
    Remove,
}

/// The app whose workspace is open: one on the selected phone, or one given as files, for which the
/// phone is only where it gets installed.
struct Work {
    app: App,
    files: Option<Arc<Apks>>,
    /// Signed by rapps, so not the original; `None` = not known (yet)
    ours: Option<bool>,
    /// Tells its APKs from others of the same version
    mark: Option<String>,
    /// `None` while the phone is being asked
    access: Option<Result<Access, String>>,
    /// Not on the phone any more; the workspace stays, to install it again
    gone: bool,
    /// The app's decompiled folders, newest first
    projects: Vec<Project>,
    /// The one to compile
    current: usize,
    /// Asking what to do in the workspace
    ask: Option<Ask>,
}

#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Remove,
    /// This version is decompiled already: use that, or make another? `.1`: certainly the same APK
    Again(Project, bool),
    /// Not the original: decompile it all the same, with or without resources?
    Changed(bool),
    /// Another signature is installed: remove that app and install these APKs?
    Replace(App, Vec<PathBuf>),
    /// The file is installed: go on with this app on the phone?
    Go(App),
}

/// What was clicked in the workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Decompile,
    /// Without the resources
    DecompileCode,
    OpenFolder,
    Build,
    BuildInstall,
    Install,
    Remove,
    Export(Kind),
    DataConsole,
    AppConsole,
    /// Without decompiling
    Jadx,
    /// From a file to the same app on the phone
    ToPhone,
}

/// What a job was started for. The workspace or the phone may be another one when it ends.
#[derive(Clone, PartialEq)]
struct For {
    serial: Option<String>,
    package: String,
    files: bool,
}

struct Job {
    text: String,
    cancel: Arc<AtomicBool>,
    /// Stopping it halfway would leave the phone without the app
    finish: bool,
    of: Option<For>,
}

impl Job {
    /// How long closing the window waits for it
    fn wait(&self) -> Duration {
        if self.finish { FINISH_WAIT } else { CLOSE_WAIT }
    }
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
    /// Title for `result`
    title: &'static str,
    work: Option<Work>,
    /// Phone to install on, once the window is at hand for the file dialog
    install_on: Option<String>,
    /// Ask for APK files to open, once the window is at hand
    choose_files: bool,
    /// A file was installed for this; asks whether to go to the app once the phone lists it
    go: Option<For>,
    /// Files dropped so far: they arrive one by one
    dropped: Vec<PathBuf>,
    /// jadx-gui chosen by the user; `None` = search for it
    jadx: Option<PathBuf>,
    setup: Option<Setup>,
    /// Folder for the projects chosen by the user
    projects: Option<PathBuf>,
    /// Ask for a file or folder, once the window is at hand
    pick: Option<Pick>,
    /// When the user closed the window during an export; it closes once the export has cleaned up
    closing: Option<Instant>,
    /// Names and icons; `None` in tests, which have no phone to ask
    gallery: Option<Gallery>,
    /// For apps without an icon
    plain: Arc<Art>,
    stage: Stage,
    /// The app on the stage as an object; otherwise its flat icon
    depth: bool,
}

/// Closing again after this long no longer waits for the job
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// Longest wait for a job that has to finish
const FINISH_WAIT: Duration = Duration::from_secs(120);

/// Kept next to the column widths when the user turned the 3D view off
const FLAT: &str = "flat.txt";
const MIN_COL: f32 = 48.0;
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
        let mut app = Self::idle(ctx, Some(settings::path()));
        app.gallery = Some(Gallery::new(ctx, settings::dir().join("icons")));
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
            title: "",
            work: None,
            install_on: None,
            choose_files: false,
            go: None,
            dropped: Vec::new(),
            jadx: file.as_deref().and_then(|f| settings::load_path(&f.with_file_name("jadx.txt"))),
            projects: file.as_deref().and_then(|f| settings::load_path(&f.with_file_name("projects.txt"))),
            setup: None,
            pick: None,
            closing: None,
            gallery: None,
            plain: Arc::new(art::plain(ctx)),
            stage: Stage::default(),
            depth: file.as_deref().is_none_or(|f| settings::load_path(&f.with_file_name(FLAT)).is_none()),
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
        self.go = None;
        // An app given as files stays, whatever happens to the phone
        self.work = self.work.take().filter(|w| w.files.is_some());
        if let Some(w) = &mut self.work {
            w.ask = w.ask.take().filter(|a| !matches!(a, Ask::Replace(..) | Ask::Go(_)));
        }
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
                    self.title = if matches!(r, Some(Ok(_))) { "APK 추출 완료" } else { "APK를 추출하지 못했습니다" };
                    self.result = r;
                }
                Msg::Worked(task, r) => {
                    let job = self.job.take();
                    if job.as_ref().is_some_and(|j| j.finish) && matches!(r, Some(Err(_))) {
                        // The app may be gone from the phone: say so instead of closing
                        self.closing = None;
                    }
                    let of = job.and_then(|j| j.of);
                    let now = self.now();
                    let here = of.as_ref().is_none_or(|o| now.as_ref().is_some_and(|n| (&n.package, n.files) == (&o.package, o.files)));
                    if !matches!(task, Task::Decompile | Task::Build) && self.ready() {
                        self.load();
                    }
                    self.go = now.clone().filter(|n| n.files && of.as_ref() == Some(n) && task == Task::Install && matches!(r, Some(Ok(_))));
                    let new = here && task == Task::Decompile && matches!(r, Some(Ok(_)));
                    self.refresh_projects(new);
                    if let Some(w) = self.work.as_mut().filter(|w| new && w.files.is_none()) {
                        w.mark = w.projects.first().and_then(|p| p.origin.as_ref()).map(|o| o.mark.clone());
                    }
                    let project = self.work.as_ref().filter(|_| here).and_then(|w| w.projects.get(w.current)).map(|p| p.output());
                    let replace = match &r {
                        Some(Err(e)) if (of.is_none() || of == now) && work::other_signature(e) => self.replacing(task, project.clone()),
                        _ => None,
                    };
                    match (r, project) {
                        (Some(Ok(note)), Some(path)) if task == Task::Build => {
                            self.title = "컴파일 완료";
                            self.result = Some(Ok(export::Done { path, note }));
                        }
                        (Some(Ok(note)), _) => self.note = note,
                        (Some(Err(_)), _) if replace.is_some() => {
                            if let Some(w) = &mut self.work {
                                w.ask = replace;
                            }
                        }
                        (Some(Err(e)), _) => {
                            self.title = match task {
                                Task::Decompile => "디컴파일하지 못했습니다",
                                Task::Build => "컴파일하지 못했습니다",
                                Task::BuildInstall | Task::Install => "설치하지 못했습니다",
                                Task::Remove => "삭제하지 못했습니다",
                            };
                            self.result = Some(Err(e));
                        }
                        (None, _) => {}
                    }
                }
                Msg::Access(serial, package, a) => {
                    if let Some(w) = &mut self.work {
                        if self.selected.as_ref() == Some(&serial) && w.app.package == package && w.files.is_none() {
                            w.access = Some(a);
                        }
                    }
                }
                Msg::Seen(serial, package, path, ours, mark) => {
                    if let Some(w) = self.work.as_mut().filter(|w| w.files.is_none() && w.app.package == package && w.app.path == path) {
                        if self.selected.as_ref() == Some(&serial) {
                            w.ours = ours.or(w.ours);
                            w.mark = mark.or(w.mark.take());
                        }
                    }
                }
                Msg::Given(files) => self.open_files(files),
                Msg::Opened(r) => {
                    self.job = None;
                    match r {
                        Some(Ok(a)) => {
                            self.note = a.note.clone();
                            let a = Arc::new(a);
                            self.work = Some(Work { app: a.app.clone(), ours: Some(a.ours), mark: Some(a.mark.clone()), files: Some(a), access: None, gone: false, projects: Vec::new(), current: 0, ask: None });
                            self.refresh_projects(false);
                        }
                        Some(Err(e)) => {
                            self.title = "APK를 열지 못했습니다";
                            self.result = Some(Err(e));
                        }
                        None => {}
                    }
                }
                Msg::Cache(size, left) => {
                    if let Some(s) = &mut self.setup {
                        s.cache = Some(size);
                        if left {
                            s.error = "jadx 캐시의 일부를 지우지 못했습니다. jadx를 닫고 다시 비워 주세요.".to_string();
                        }
                    }
                }
                Msg::Picked(Pick::Projects, p) => self.set_place(Pick::Projects, Some(p)),
                Msg::Picked(Pick::Jadx, p) => {
                    if work::is_jadx(&p) {
                        self.set_place(Pick::Jadx, Some(p));
                    } else if let Some(s) = &mut self.setup {
                        s.error = format!("jadx-gui가 아닙니다. {} 파일을 고르세요.", os::JADX_FILE);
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
                            if self.go.take().is_some_and(|g| Some(g) == self.now()) && self.job.is_none() && !self.asking() {
                                let app = self.work.as_ref().and_then(|w| self.on_phone(&w.app.package)).cloned();
                                if let Some(w) = &mut self.work {
                                    w.ask = app.map(Ask::Go);
                                }
                            }
                            if let (Some(g), Some(serial)) = (&self.gallery, &self.selected) {
                                // Those are what people look for; the others follow as they are seen
                                g.expect(serial, self.apps.iter().filter(|a| !a.system));
                            }
                            // The app may have been replaced or removed
                            if let Some(package) = self.work.as_ref().filter(|w| w.files.is_none()).map(|w| w.app.package.clone()) {
                                match self.apps.iter().find(|a| a.package == package).cloned() {
                                    Some(a) if self.work.as_ref().is_some_and(|w| w.app == a && !w.gone) => {}
                                    Some(a) => self.open(a),
                                    None => {
                                        if let Some(w) = &mut self.work {
                                            w.gone = true;
                                            w.ask = None;
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            self.apps.clear();
                            self.apps_error = Some(e);
                            self.go = None;
                        }
                    }
                }
            }
        }
    }

    /// Runs before every frame, and also while the window is minimized.
    fn tick(&mut self) {
        self.poll();
        if let Some(g) = &self.gallery {
            g.pause(self.job.is_some());
        }
        if self.ctx.input(|i| i.viewport().close_requested()) {
            // Exiting now would leave half-copied files and a running Java behind
            if let Some(j) = &self.job {
                if self.closing.is_none_or(|t| t.elapsed() < j.wait()) {
                    j.cancel.store(true, Ordering::Relaxed);
                    self.closing.get_or_insert_with(Instant::now);
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
        } else if self.closing.is_some() && self.job.is_none() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// A window that waits for an answer is open.
    fn asking(&self) -> bool {
        self.result.is_some() || self.setup.is_some() || self.work.as_ref().is_some_and(|w| w.ask.is_some())
    }

    /// Takes files dropped on the window, and says so while they are held over it.
    fn drops(&mut self, ui: &Ui) {
        let (new, over) = self.ctx.input(|i| (i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>(), !i.raw.hovered_files.is_empty()));
        if !new.is_empty() {
            self.dropped.extend(new);
            // More of them may follow
            self.ctx.request_repaint();
        } else if !self.dropped.is_empty() {
            let files = std::mem::take(&mut self.dropped);
            self.open_files(files);
        }
        if over {
            let t = theme::tokens(self.dark);
            let (r, p) = (ui.ctx().content_rect(), self.ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop"))));
            p.rect_filled(r, 0.0, t.canvas.gamma_multiply(0.88));
            p.rect_stroke(r.shrink(14.0), 14, Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
            let text = if self.job.is_some() || self.asking() { "하던 작업을 마친 뒤 놓아 주세요" } else { "놓으면 작업창에서 엽니다" };
            p.text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, text, theme::medium(20.0), t.text);
            p.text(r.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "APK, 나뉜 APK 여러 개, .apks, .xapk, .apkm", ui_font(), t.text_weak);
        }
    }

    /// The app's name and icon, once they have been read.
    fn art(&self, a: &App) -> Option<Arc<Art>> {
        self.gallery.as_ref()?.get(self.selected.as_deref()?, a, self.ctx.cumulative_frame_nr())
    }

    fn copy(&mut self, text: String, note: String) {
        self.ctx.copy_text(text);
        self.note = note;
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
        self.ask_dialog();
        self.setup_dialog();
        self.result_dialog();
        self.drops(ui);
    }
}

impl eframe::App for Rapps {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
    }

    /// Quitting a Mac app (Cmd+Q, the Dock, logging out) ends it here: no close request comes
    /// before, and `main` does not go on.
    fn on_exit(&mut self) {
        if let Some(j) = self.job.as_ref().filter(|_| self.closing.is_none()) {
            j.cancel.store(true, Ordering::Relaxed);
            let (start, wait) = (Instant::now(), j.wait());
            while self.job.is_some() && start.elapsed() < wait {
                self.poll();
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // What a bundle was unpacked into goes with it
        self.work = None;
        crate::clean_up();
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        os::sync_titlebar(&self.ctx, self.dark);
        self.stage.set_renderer(frame.wgpu_render_state());
        self.draw(ui);
        if let Some(r) = self.wanted.take() {
            self.export(r, rfd::FileDialog::new().set_parent(frame));
        }
        if let Some(serial) = self.install_on.take() {
            self.install(serial, rfd::FileDialog::new().set_parent(frame));
        }
        if std::mem::take(&mut self.choose_files) {
            let dialog = rfd::FileDialog::new().set_parent(frame).set_title("APK 파일 선택 (나뉜 APK는 모두 함께 선택)").add_filter("APK", &["apk", "apks", "xapk", "apkm", "zip"]);
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                if let Some(files) = dialog.pick_files() {
                    let _ = tx.send(Msg::Given(files));
                    ctx.request_repaint();
                }
            });
        }
        if let Some(what) = self.pick.take() {
            let dialog = rfd::FileDialog::new().set_parent(frame);
            let (dialog, start) = match what {
                Pick::Jadx => (os::jadx_filter(dialog.set_title("jadx-gui 파일 선택")), self.setup.as_ref().and_then(|s| s.jadx.as_ref()).and_then(|p| p.parent()).map(|p| p.to_path_buf())),
                Pick::Projects => (dialog.set_title("작업 폴더를 만들 위치 선택"), Some(self.root()).filter(|p| p.is_dir())),
            };
            let dialog = if let Some(d) = start { dialog.set_directory(d) } else { dialog };
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let p = if what == Pick::Jadx { dialog.pick_file() } else { dialog.pick_folder() };
                if let Some(p) = p {
                    let _ = tx.send(Msg::Picked(what, p));
                    ctx.request_repaint();
                }
            });
        }
    }
}

/// Opens the folder a file is in, or the folder itself.
fn show_folder(p: &std::path::Path) {
    if let Some(d) = if p.is_dir() { Some(p) } else { p.parent() } {
        os::open_folder(d);
    }
}
