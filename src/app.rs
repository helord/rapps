//! The window: toolbar on top, phones on the left, the app list in the middle, status bar below.
//! Double-clicking an app puts its workspace in place of the list; so do APK files dropped on the
//! window, which need no phone.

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

const COLS: [&str; 5] = ["패키지", "종류", "버전 코드", "설치한 곳", "APK 위치"];
/// Kept next to the column widths when the user turned the 3D view off
const FLAT: &str = "flat.txt";
const MIN_COL: f32 = 48.0;
/// Space left and right of the text in a cell
const PAD: f32 = 10.0;
/// Where the names in the first column start, right of the icons
const ICON: f32 = 54.0;
/// Below this window width the search box gets its own line and a lone phone's panel is hidden
const NARROW: f32 = 640.0;

/// Width from which the workspace shows its groups side by side.
const WIDE: f32 = 600.0;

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

    /// Asks where to save, then exports, both away from the UI thread.
    fn export(&mut self, r: Request, dialog: rfd::FileDialog) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { text: "저장할 위치 선택 중".to_string(), cancel: cancel.clone(), finish: false, of: None });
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
            let keys = settings::dir();
            let out = export::run(&r, &dest, &keys, &cancel, &|s| send(Msg::Step(s)));
            send(Msg::Exported(if cancel.load(Ordering::Relaxed) && out.is_err() { None } else { Some(out.map_err(|e| e.to_string())) }));
        });
    }

    /// Opens an app's workspace.
    fn open(&mut self, app: App) {
        let Some(serial) = self.selected.clone() else { return };
        let (tx, ctx, package) = (self.tx.clone(), self.ctx.clone(), app.package.clone());
        self.row = Some(package.clone());
        // The same app opened again after an install keeps its chosen folder
        let (projects, current) = self.work.take().filter(|w| w.app.package == package).map(|w| (w.projects, w.current)).unwrap_or_default();
        let (path, stem) = (app.path.clone(), export::stem(&package, app.version_code.as_deref()));
        self.work = Some(Work { app, files: None, ours: None, mark: None, access: None, gone: false, projects, current, ask: None });
        self.refresh_projects(false);
        // Reading all of its APKs takes the phone a while: only when there is something to compare with
        let compare = self.work.as_ref().is_some_and(|w| w.projects.iter().any(|p| p.stem == stem && p.origin.is_some()));
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            send(Msg::Access(serial.clone(), package.clone(), work::access(&serial, &package).map_err(|e| e.to_string())));
            let seen = |ours, mark| send(Msg::Seen(serial.clone(), package.clone(), path.clone(), ours, mark));
            seen(art::signed_by_rapps(&serial, &path).ok(), None);
            if compare {
                seen(None, file::mark_on_phone(&serial, &package).ok());
            }
        });
    }

    /// What a job started now would be for.
    fn now(&self) -> Option<For> {
        self.work.as_ref().map(|w| For { serial: self.selected.clone(), package: w.app.package.clone(), files: w.files.is_some() })
    }

    /// Reads APK files away from the UI thread, then opens their workspace.
    fn open_files(&mut self, given: Vec<PathBuf>) {
        if self.job.is_some() || self.asking() {
            self.note = "하던 작업을 마친 뒤 다시 놓아 주세요.".to_string();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { text: "APK 확인하는 중".to_string(), cancel: cancel.clone(), finish: false, of: None });
        self.note.clear();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            // A damaged file must not leave the window waiting
            let read = std::panic::AssertUnwindSafe(|| file::open(given, &ctx, &cancel, &|s| send(Msg::Step(s))));
            let r = std::panic::catch_unwind(read).unwrap_or_else(|_| Err(std::io::Error::other("APK가 손상되어 읽을 수 없습니다.")));
            send(Msg::Opened(if cancel.load(Ordering::Relaxed) { None } else { Some(r.map_err(|e| e.to_string())) }));
        });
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

    /// The question to ask when a task could not install over an app with another signature.
    fn replacing(&self, task: Task, built: Option<PathBuf>) -> Option<Ask> {
        let w = self.work.as_ref()?;
        // The one on the phone gets removed: what a file says about its app does not count
        let app = if w.files.is_some() { self.on_phone(&w.app.package)?.clone() } else { w.app.clone() };
        let apks = match (task, &w.files) {
            (Task::BuildInstall, _) => vec![built?],
            (Task::Install, Some(f)) => f.parts.clone(),
            _ => return None,
        };
        (!app.system).then_some(Ask::Replace(app, apks))
    }

    fn on_phone(&self, package: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.package == package)
    }

    /// Runs a task away from the UI thread. `f` returns `None` when no file was chosen.
    fn run_task(&mut self, task: Task, text: &str, f: impl FnOnce(&AtomicBool, &dyn Fn(String)) -> std::io::Result<Option<String>> + Send + 'static) {
        let cancel = Arc::new(AtomicBool::new(false));
        let finish = text == REPLACING;
        self.job = Some(Job { text: text.to_string(), cancel: cancel.clone(), finish, of: self.now() });
        self.note.clear();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            let out = f(&cancel, &|s| send(Msg::Step(s)));
            // One that has to finish can fail after it was cancelled, which the user has to know
            let stopped = cancel.load(Ordering::Relaxed) && out.as_ref().is_err_and(|e| !finish || e.kind() == std::io::ErrorKind::Interrupted);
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

    fn set_place(&mut self, what: Pick, place: Option<PathBuf>) {
        let (name, field) = match what {
            Pick::Jadx => ("jadx.txt", &mut self.jadx),
            Pick::Projects => ("projects.txt", &mut self.projects),
        };
        let saved = self.file.as_deref().map_or(Ok(()), |f| settings::save_path(&f.with_file_name(name), place.as_deref()));
        *field = place;
        self.refresh_projects(false);
        self.open_setup(&saved.err().map(|e| format!("설정을 저장하지 못했습니다: {e}")).unwrap_or_default());
    }

    fn root(&self) -> PathBuf {
        self.projects.clone().unwrap_or_else(project::default_root)
    }

    /// Reads the app's projects again, keeping the chosen one unless `newest` is wanted.
    fn refresh_projects(&mut self, newest: bool) {
        let root = self.root();
        let Some(w) = &mut self.work else { return };
        let old = w.projects.get(w.current).map(|p| p.dir.clone()).filter(|_| !newest);
        w.projects = project::list(&root, &w.app.package);
        w.current = w.projects.iter().position(|p| Some(&p.dir) == old.as_ref()).unwrap_or(0);
    }

    /// The program that shows the code, or the settings to choose it.
    fn need_jadx(&mut self) -> Option<PathBuf> {
        let jadx = work::find_jadx(self.jadx.as_deref());
        if jadx.is_none() {
            self.open_setup(os::NO_JADX);
        }
        jadx
    }

    /// Decompiles into a new folder, then opens jadx, or that folder when made without resources.
    fn decompile(&mut self, resources: bool) {
        let jadx = if resources { self.need_jadx() } else { None };
        let Some(w) = &self.work else { return };
        if resources && jadx.is_none() {
            return;
        }
        let from = match (&w.files, self.selected.clone()) {
            (Some(f), _) => Source::Files(f.clone()),
            (None, Some(serial)) => Source::Phone(Request { kind: Kind::Original, serial, package: w.app.package.clone(), version: w.app.version_code.clone() }),
            _ => return,
        };
        let root = self.root();
        self.run_task(Task::Decompile, "디컴파일 준비 중", move |cancel, step| {
            let p = project::create(&from, &root, resources, cancel, step)?;
            show_project(&p, jadx.as_deref())?;
            // It can still be read, and jadx shows the whole app
            if p.incomplete().is_some() {
                return Ok(Some("디컴파일했습니다. 이 앱은 '디컴파일 (-r)'로 만든 폴더로만 다시 컴파일할 수 있습니다.".to_string()));
            }
            let from = if p.origin.as_ref().is_some_and(|o| o.ours) { "rapps로 서명된(원본이 아닌) 앱을 디컴파일했습니다" } else { "디컴파일했습니다" };
            Ok(Some(format!("{from}: {}", p.dir.display())))
        });
    }

    fn build(&mut self, install: bool) {
        let Some(p) = self.work.as_ref().and_then(|w| w.projects.get(w.current)).cloned() else { return };
        let serial = self.selected.clone().filter(|_| install);
        if install && serial.is_none() {
            return;
        }
        let keys = settings::dir();
        self.run_task(if install { Task::BuildInstall } else { Task::Build }, "컴파일 준비 중", move |cancel, step| {
            let apk = project::build(&p, &keys, cancel, step)?;
            if let Some(serial) = serial { work::install(&serial, &[apk], cancel, step).map(|_| Some("컴파일해서 설치했습니다.".to_string())) } else { Ok(Some("수정한 폴더를 APK로 묶고 서명했습니다.".to_string())) }
        });
    }

    fn act(&mut self, act: Act) {
        let Some(w) = &mut self.work else { return };
        let app = w.app.clone();
        // What needs no phone
        match act {
            Act::Decompile | Act::DecompileCode => {
                let resources = act == Act::Decompile;
                let stem = export::stem(&app.package, app.version_code.as_deref());
                let known = |p: &Project| Some(p.origin.as_ref()?.mark == *w.mark.as_ref()?);
                let mut same = w.projects.iter().filter(|p| p.resources == resources && p.stem == stem);
                let found = same.clone().find(|p| known(p) == Some(true)).map(|p| (p, true)).or_else(|| same.find(|p| known(p).is_none()).map(|p| (p, false)));
                match found {
                    Some((p, sure)) => w.ask = Some(Ask::Again(p.clone(), sure)),
                    None if w.files.is_none() && w.ours == Some(true) => w.ask = Some(Ask::Changed(resources)),
                    None => self.decompile(resources),
                }
                return;
            }
            Act::Jadx => {
                let Some(files) = w.files.clone() else { return };
                let Some(jadx) = self.need_jadx() else { return };
                if let Err(e) = work::open_jadx(&jadx, &files.given) {
                    self.title = "열지 못했습니다";
                    self.result = Some(Err(e.to_string()));
                }
                return;
            }
            Act::OpenFolder => {
                if let Some(p) = w.projects.get(w.current) {
                    show_folder(&p.dir);
                }
                return;
            }
            Act::Build | Act::BuildInstall => return self.build(act == Act::BuildInstall),
            Act::ToPhone => {
                if let Some(a) = self.on_phone(&app.package).cloned() {
                    self.open(a);
                }
                return;
            }
            _ => {}
        }
        let Some(serial) = self.selected.clone() else { return };
        let command = match act {
            Act::Install => {
                match w.files.clone() {
                    Some(f) => self.run_task(Task::Install, "설치 준비 중", move |cancel, step| work::install(&serial, &f.parts, cancel, step).map(Some)),
                    None => self.install_on = Some(serial),
                }
                return;
            }
            Act::Export(kind) => {
                self.wanted = Some(Request { kind, serial, package: app.package, version: app.version_code });
                return;
            }
            Act::Remove => {
                w.ask = Some(Ask::Remove);
                return;
            }
            Act::DataConsole => match &w.access {
                Some(Ok(a)) => work::data_command(a, &app.package),
                _ => return,
            },
            Act::AppConsole => work::app_command(&app.path),
            _ => return,
        };
        if let Err(e) = command.and_then(|c| work::open_console(&serial, &format!("rapps - {}", app.package), &c)) {
            self.title = "콘솔을 열지 못했습니다";
            self.result = Some(Err(e.to_string()));
        }
    }

    /// The app's name and icon, once they have been read.
    fn art(&self, a: &App) -> Option<Arc<Art>> {
        self.gallery.as_ref()?.get(self.selected.as_deref()?, a, self.ctx.cumulative_frame_nr())
    }

    fn work_toolbar(&mut self, ui: &mut Ui) {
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

    fn work_page(&mut self, ui: &mut Ui) {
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

    fn setup_button(&mut self, ui: &mut Ui) {
        if ui.add(theme::icon_button(icons::SETTINGS, 16.0).min_size(vec2(32.0, 28.0))).on_hover_text("설정").clicked() {
            self.open_setup("");
        }
    }

    fn setup_dialog(&mut self) {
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
    fn ask_dialog(&mut self) {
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

    fn result_dialog(&mut self) {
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
        } && (q.is_empty() || a.package.to_lowercase().contains(&q) || self.gallery.as_ref().zip(self.selected.as_deref()).and_then(|(g, s)| g.label(s, a)).is_some_and(|l| l.to_lowercase().contains(&q)));
        (0..self.apps.len()).filter(|&i| hit(&self.apps[i])).collect()
    }

    fn search_box(&mut self, ui: &mut Ui, width: f32) {
        let r = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(os::SEARCH_HINT).desired_width(width).margin(Margin::symmetric(6, 4)));
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            r.request_focus();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, shown: &[usize], narrow: bool) {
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

/// Opens the code in jadx, or else the project's folder.
fn show_project(p: &Project, jadx: Option<&std::path::Path>) -> std::io::Result<()> {
    match jadx {
        Some(j) => work::open_jadx(j, &[p.whole()?]),
        None => {
            show_folder(&p.dir);
            Ok(())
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

/// Opens the folder a file is in, or the folder itself.
fn show_folder(p: &std::path::Path) {
    if let Some(d) = if p.is_dir() { Some(p) } else { p.parent() } {
        os::open_folder(d);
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
        copied: Vec<String>,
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
            let mut w = Win { ctx, app, size, time: 0.0, shapes: Vec::new(), commands: Vec::new(), copied: Vec::new() };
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
            let mut input = egui::RawInput { events, ..Default::default() };
            if close {
                input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
            }
            self.feed(input);
        }

        fn feed(&mut self, mut input: egui::RawInput) {
            self.time += 0.05;
            (input.screen_rect, input.time) = (Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)), Some(self.time));
            let app = &mut self.app;
            // No renderer here: the drawing output is dropped
            let mut out = self.ctx.run_ui(input, |ui| {
                app.tick();
                app.draw(ui);
            });
            out.textures_delta.clear();
            self.commands = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
            self.shapes = std::mem::take(&mut out.shapes);
            self.copied.extend(out.platform_output.commands.into_iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t) } else { None }));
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
    fn copy_from_the_menu_of_an_app() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        let app = w.app.apps[3].clone();
        for (item, text) in [("패키지 이름 복사", &app.package), ("APK 위치 복사", &app.path)] {
            w.frame(vec![]);
            let at = find(&w.shapes, &app.package).unwrap();
            w.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                w.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
            }
            w.click(item);
            assert_eq!(std::mem::take(&mut w.copied), [text.as_str()]);
            assert!(w.app.note.contains(text.as_str()));
        }
        // Without this egui keeps copied text to itself, and nothing above would notice
        let manifest = include_str!("../Cargo.toml");
        assert!(manifest.lines().any(|l| l.starts_with("eframe = ") && l.contains("\"clipboard\"")));
    }

    #[test]
    fn export_menu() {
        for (item, kind) in [("원본 추출", Kind::Original), ("단일 APK 추출", Kind::Single)] {
            let mut w = Win::with_work(None);
            w.click("APK 추출");
            assert!(w.app.wanted.is_none(), "asks which kind first");
            w.click(item);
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
        w.app.job = Some(Job { text: String::new(), cancel: cancel.clone(), finish: false, of: None });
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
        w.app.job = Some(Job { text: String::new(), cancel, finish: false, of: None });
        w.app.closing = Instant::now().checked_sub(CLOSE_WAIT);
        w.close();
        assert!(!w.commands.contains(&CancelClose));
    }

    #[test]
    fn closing_waits_until_an_app_is_replaced() {
        use egui::ViewportCommand::{CancelClose, Close};
        let mut w = Win::new(vec2(1100.0, 700.0));
        let job = || Some(Job { text: REPLACING.to_string(), cancel: Arc::default(), finish: true, of: None });
        // Long after the first try: the app is gone from the phone, and its new APK not there yet
        w.app.job = job();
        w.app.closing = Instant::now().checked_sub(CLOSE_WAIT * 3);
        w.close();
        assert!(w.commands.contains(&CancelClose));
        w.app.tx.send(Msg::Worked(Task::Install, Some(Ok(String::new())))).unwrap();
        w.frame(vec![]);
        assert!(w.commands.contains(&Close));
        // It failed: the window stays to say so
        w.app.job = job();
        w.app.closing = Some(Instant::now());
        w.app.tx.send(Msg::Worked(Task::Install, Some(Err("no".into())))).unwrap();
        w.frame(vec![]);
        assert!(!w.commands.contains(&Close) && w.app.closing.is_none() && matches!(w.app.result, Some(Err(_))));
    }

    #[test]
    fn a_failure_after_cancelling_is_told_when_the_app_is_gone() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        let mut run = |text: &str, kind| {
            w.app.run_task(Task::Install, text, move |cancel, _| {
                cancel.store(true, Ordering::Relaxed);
                Err(std::io::Error::new(kind, "no"))
            });
            loop {
                if let Msg::Worked(_, r) = w.app.rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    return r.is_some();
                }
            }
        };
        assert!(run(REPLACING, std::io::ErrorKind::Other));
        assert!(!run(REPLACING, std::io::ErrorKind::Interrupted), "stopped before anything was removed");
        assert!(!run("설치 준비 중", std::io::ErrorKind::Other));
    }

    #[test]
    fn the_settings_fit_a_small_window() {
        let mut w = Win::new(vec2(420.0, 300.0));
        w.app.setup = Some(Setup { jadx: None, cache: Some(0), error: String::new() });
        w.click("닫기");
        assert!(w.app.setup.is_none());
    }

    #[test]
    fn the_settings_show_the_cache() {
        let mut w = Win::new(vec2(1100.0, 700.0));
        w.app.setup = Some(Setup { jadx: None, cache: None, error: String::new() });
        w.frame(vec![]);
        w.frame(vec![]);
        assert!(find(&w.shapes, "확인하는 중").is_some());
        for (n, text) in [(0, "비어 있음"), (5, "1MB 미만"), (178 << 20, "178MB"), (3 << 29, "1.5GB")] {
            w.app.tx.send(Msg::Cache(n, false)).unwrap();
            w.frame(vec![]);
            w.frame(vec![]);
            assert!(find(&w.shapes, text).is_some(), "{text}");
        }
        w.app.tx.send(Msg::Cache(9, true)).unwrap();
        w.frame(vec![]);
        assert!(w.app.setup.unwrap().error.contains("jadx를 닫고"));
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
            w.app.work = Some(Work { app, files: None, ours: None, mark: None, access: Some(Ok(Access { user: 10, how: access })), gone: false, projects: Vec::new(), current: 0, ask: None });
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
        let ask = |w: &Win| w.app.work.as_ref().unwrap().ask.clone();
        w.click("삭제");
        assert!(ask(&w) == Some(Ask::Remove) && w.app.job.is_none());
        w.click("취소");
        assert!(ask(&w).is_none() && w.app.job.is_none());
        w.click("삭제");
        w.key(egui::Key::Escape);
        assert!(ask(&w).is_none(), "Esc closes the question, not the workspace");
        assert!(w.app.job.is_none());
        // While something runs, nothing else can start
        w.app.job = Some(Job { text: String::new(), cancel: Arc::default(), finish: false, of: None });
        w.click("삭제");
        w.click("APK 설치");
        assert!(ask(&w).is_none() && w.app.install_on.is_none());
        w.app.job = None;
        w.click("APK 설치");
        assert_eq!(w.app.install_on.as_deref(), Some("S"));
    }

    #[test]
    fn esc_closes_only_the_open_menu() {
        let mut w = Win::with_work(None);
        w.click("APK 추출");
        assert!(find(&w.shapes, "단일 APK 추출").is_some());
        w.key(egui::Key::Escape);
        assert!(w.app.work.is_some(), "still in the workspace");
        assert!(find(&w.shapes, "단일 APK 추출").is_none(), "the menu is closed");
        w.key(egui::Key::Escape);
        assert!(w.app.work.is_none());
    }

    #[test]
    fn a_long_note_leaves_room_for_the_count() {
        for width in [1100.0, 420.0] {
            let mut w = Win::new(vec2(width, 700.0));
            w.app.note = format!("디컴파일했습니다: /Users/{}", "long/".repeat(80));
            w.frame(vec![]);
            let edges = |start: &str| {
                w.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text.starts_with(start) => Some((t.pos.x + t.galley.rect.left(), t.pos.x + t.galley.rect.right())),
                    _ => None,
                })
            };
            let (note, count) = (edges("디컴파일했습니다").unwrap(), edges("300 / 300개").unwrap());
            assert!(note.1 <= count.0, "{width}: {note:?} {count:?}");
            assert!(count.1 <= width);
        }
    }

    #[test]
    fn projects_in_the_workspace() {
        let root = std::env::temp_dir().join(format!("rapps-projects-{}", std::process::id()));
        let make = |name: &str, mode: &str| {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("project.txt"), format!("com.example.app003\ncom.example.app003-1\n{mode}\n")).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut w = Win::with_work(None);
        w.app.projects = Some(root.clone());
        w.click("컴파일");
        assert!(w.app.job.is_none(), "nothing to compile yet");
        make("one", "xml");
        make("two", "raw");
        w.app.refresh_projects(true);
        let work = |w: &Win| w.app.work.as_ref().map(|w| (w.projects[w.current].name(), w.ask.clone())).unwrap();
        assert_eq!(work(&w).0, "two", "newest first");
        w.click("디컴파일");
        assert!(matches!(work(&w).1, Some(Ask::Again(p, false)) if p.name() == "one"), "the one made the same way");
        w.key(egui::Key::Escape);
        w.click("디컴파일 (-r)");
        assert!(matches!(work(&w).1, Some(Ask::Again(p, false)) if p.name() == "two"));
        w.key(egui::Key::Escape);
        assert!(w.app.job.is_none() && w.app.work.is_some());
        // A click chooses, but not under a running task, whose result belongs to the chosen one
        w.app.job = Some(Job { text: String::new(), cancel: Arc::default(), finish: false, of: None });
        w.click("one");
        assert_eq!(work(&w).0, "two");
        w.app.job = None;
        w.click("one");
        assert_eq!(work(&w).0, "one");
        // The chosen folder stays chosen; an older signature asks before anything is removed
        w.app.refresh_projects(false);
        assert_eq!(work(&w).0, "one");
        let fail = || Some(Err("INSTALL_FAILED_UPDATE_INCOMPATIBLE".to_string()));
        w.app.devices.as_mut().unwrap()[0].state = State::Offline;
        w.app.tx.send(Msg::Worked(Task::BuildInstall, fail())).unwrap();
        w.frame(vec![]);
        assert!(matches!(work(&w).1, Some(Ask::Replace(a, f)) if a.package == "com.example.app003" && f == [root.join("one").join("one-mod.apk")]));
        assert!(w.app.job.is_none() && w.app.result.is_none());
        w.app.work.as_mut().unwrap().ask = None;
        w.app.work.as_mut().unwrap().app.system = true;
        w.app.tx.send(Msg::Worked(Task::BuildInstall, fail())).unwrap();
        w.frame(vec![]);
        assert!(work(&w).1.is_none() && w.app.result.is_some(), "removing a system app would not help");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn workspace_fits_the_window() {
        let across = |width: f32| {
            let mut w = Win::with_work(None);
            w.size = vec2(width, 700.0);
            w.frame(vec![]);
            w.frame(vec![]);
            let at = |label| find(&w.shapes, label).unwrap_or_else(|| panic!("{label} at {width}"));
            assert!(at("삭제").x < width && at("삭제").y < 700.0, "always in reach");
            assert!(at("컴파일 후 설치").x < width);
            (at("디컴파일 (-r)").y - at("APK 폴더 콘솔").y).abs() < 1.0
        };
        assert!(across(1100.0));
        assert!(!across(420.0));
    }

    #[derive(Debug)]
    struct Drop(PathBuf);

    impl egui::DroppedFile for Drop {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            unreachable!("only the path is used")
        }
    }

    impl Win {
        /// Drops files one by one, as they arrive from the system, and waits until they are read.
        fn drop_files(&mut self, files: &[PathBuf]) {
            for f in files {
                let input = egui::RawInput { dropped_files: vec![Arc::new(Drop(f.clone()))], ..Default::default() };
                self.feed(input);
            }
            self.frame(vec![]);
            let start = Instant::now();
            while self.app.job.is_some() {
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(5));
                self.frame(vec![]);
            }
            self.frame(vec![]);
        }

        fn asked(&self) -> Option<Ask> {
            self.app.work.as_ref().unwrap().ask.clone()
        }
    }

    const ICON: &[u8] = include_bytes!("../testdata/icon.apk");

    #[test]
    fn a_dropped_apk_needs_no_phone() {
        let dir = export::work_folder().unwrap();
        let apk = dir.path().join("a.apk");
        std::fs::write(&apk, ICON).unwrap();
        for size in [vec2(1100.0, 700.0), vec2(420.0, 900.0)] {
            let mut w = Win::new(size);
            w.app.projects = Some(dir.path().join("work"));
            w.app.tx.send(Msg::Devices(vec![])).unwrap();
            w.frame(vec![]);
            assert!(find(&w.shapes, "APK 파일 선택...").is_some());
            w.drop_files(std::slice::from_ref(&apk));
            assert!(w.app.result.is_none() && find(&w.shapes, "아이콘 시험").is_some() && find(&w.shapes, "APK 파일").is_some());
            assert!(find(&w.shapes, "폰을 연결하면 설치할 수 있습니다.").is_some());
            for gone in ["삭제", "APK 추출", "데이터 폴더 콘솔", "APK 폴더 콘솔"] {
                assert!(find(&w.shapes, gone).is_none(), "{gone}");
            }
            for off in ["APK 설치", "컴파일", "컴파일 후 설치"] {
                w.click(off);
                assert!(w.app.job.is_none() && w.app.install_on.is_none(), "{off}");
            }
            // Plugging a phone in and out changes nothing about the file
            let ready = Device { serial: "T".into(), state: State::Ready, model: None };
            for list in [vec![ready], vec![]] {
                w.app.tx.send(Msg::Devices(list)).unwrap();
                w.frame(vec![]);
                assert!(w.app.work.as_ref().is_some_and(|w| w.files.is_some() && !w.gone));
            }
            // Something else dropped: said why, and the open one stays
            let text = dir.path().join("a.txt");
            std::fs::write(&text, "no").unwrap();
            w.drop_files(&[text]);
            assert!(w.app.result.take().unwrap().is_err() && w.app.work.is_some());
            w.drop_files(&[apk.clone(), apk.clone()]);
            assert!(w.app.result.take().unwrap().unwrap_err().contains("두 개"), "both arrived");
            // Not while something runs
            w.app.job = Some(Job { text: String::new(), cancel: Arc::default(), finish: false, of: None });
            w.feed(egui::RawInput { dropped_files: vec![Arc::new(Drop(apk.clone()))], ..Default::default() });
            w.frame(vec![]);
            assert!(w.app.note.contains("마친 뒤") && w.app.job.as_ref().unwrap().text.is_empty());
        }
    }

    #[test]
    fn a_file_and_the_same_app_on_the_phone() {
        let dir = export::work_folder().unwrap();
        let apk = dir.path().join("a.apk");
        std::fs::write(&apk, ICON).unwrap();
        let mut w = Win::new(vec2(1100.0, 700.0));
        w.app.projects = Some(dir.path().join("work"));
        w.drop_files(std::slice::from_ref(&apk));
        let app = w.app.work.as_ref().unwrap().app.clone();
        assert!(find(&w.shapes, "폰에 설치되어 있지 않음").is_some());
        let id = w.app.load_id.load(Ordering::Relaxed);
        let on_phone = App { version_code: Some("77".into()), path: "/data/app/x/base.apk".into(), ..app.clone() };
        let install = |w: &mut Win, system: bool| {
            w.app.tx.send(Msg::Apps(id, Ok(vec![App { system, ..on_phone.clone() }]))).unwrap();
            w.frame(vec![]);
            // No list may be asked for: there is no such phone
            w.app.loading = false;
            w.app.devices.as_mut().unwrap()[0].state = State::Offline;
            w.app.tx.send(Msg::Worked(Task::Install, Some(Err("INSTALL_FAILED_UPDATE_INCOMPATIBLE".into())))).unwrap();
            w.frame(vec![]);
            w.app.devices.as_mut().unwrap()[0].state = State::Ready;
        };
        install(&mut w, true);
        assert!(w.asked().is_none() && w.app.result.take().is_some(), "a system app cannot make room");
        install(&mut w, false);
        let work = w.app.work.as_ref().unwrap();
        assert!(work.files.is_some() && work.app == app, "still the file, whatever the phone lists");
        assert_eq!(w.asked(), Some(Ask::Replace(on_phone.clone(), vec![apk])), "removes the one on the phone");
        w.frame(vec![]);
        assert!(find(&w.shapes, "삭제하고 설치").is_some());
        w.key(egui::Key::Escape);
        assert!(w.asked().is_none());
        // A job started for the phone's app has no say here
        let of = For { serial: Some("S".into()), package: app.package.clone(), files: false };
        w.app.job = Some(Job { text: String::new(), cancel: Arc::default(), finish: false, of: Some(of) });
        w.app.devices.as_mut().unwrap()[0].state = State::Offline;
        w.app.tx.send(Msg::Worked(Task::BuildInstall, Some(Err("INSTALL_FAILED_UPDATE_INCOMPATIBLE".into())))).unwrap();
        w.frame(vec![]);
        assert!(w.asked().is_none() && w.app.result.take().is_some());
        w.app.devices.as_mut().unwrap()[0].state = State::Ready;
        w.click("폰에 설치됨 · 버전 77");
        let work = w.app.work.as_ref().unwrap();
        assert!(work.files.is_none() && work.app == on_phone);
    }

    #[test]
    fn after_installing_a_file_it_offers_the_app_on_the_phone() {
        let dir = export::work_folder().unwrap();
        let apk = dir.path().join("a.apk");
        std::fs::write(&apk, ICON).unwrap();
        let mut w = Win::new(vec2(1100.0, 700.0));
        w.app.projects = Some(dir.path().join("work"));
        w.drop_files(&[apk]);
        let app = App { path: "/data/app/x/base.apk".into(), ..w.app.work.as_ref().unwrap().app.clone() };
        let install = |w: &mut Win, task, result, list: Vec<App>| {
            w.app.job = Some(Job { text: String::new(), cancel: Arc::default(), finish: false, of: w.app.now() });
            // No list may be asked for: there is no such phone
            w.app.devices.as_mut().unwrap()[0].state = State::Offline;
            w.app.tx.send(Msg::Worked(task, Some(result))).unwrap();
            w.frame(vec![]);
            w.app.devices.as_mut().unwrap()[0].state = State::Ready;
            assert!(w.asked().is_none(), "not before the phone lists it");
            w.app.tx.send(Msg::Apps(w.app.load_id.load(Ordering::Relaxed), Ok(list))).unwrap();
            w.frame(vec![]);
            w.app.result = None;
            w.asked()
        };
        let ok = || Ok("설치했습니다.".to_string());
        assert_eq!(install(&mut w, Task::Install, Err("no".into()), vec![app.clone()]), None, "failed");
        assert_eq!(install(&mut w, Task::BuildInstall, ok(), vec![app.clone()]), None, "done again and again while editing");
        assert_eq!(install(&mut w, Task::Install, ok(), vec![]), None, "not there");
        assert_eq!(install(&mut w, Task::Install, ok(), vec![app.clone()]), Some(Ask::Go(app.clone())));
        w.click("아니요");
        assert!(w.asked().is_none() && w.app.work.as_ref().unwrap().files.is_some());
        // Asked once for each install
        w.app.tx.send(Msg::Apps(w.app.load_id.load(Ordering::Relaxed), Ok(vec![app.clone()]))).unwrap();
        w.frame(vec![]);
        assert!(w.asked().is_none());
        assert!(install(&mut w, Task::Install, ok(), vec![app.clone()]).is_some());
        w.click("예");
        let work = w.app.work.as_ref().unwrap();
        assert!(work.files.is_none() && work.app == app);
    }

    #[test]
    fn the_original_and_a_changed_app_are_told_apart() {
        let dir = export::work_folder().unwrap();
        let make = |name: &str, more: &str| {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join("project.txt"), format!("com.example.app003\ncom.example.app003-1\nraw\n{more}")).unwrap();
        };
        let mut w = Win::with_work(None);
        w.app.projects = Some(dir.path().to_path_buf());
        // Decompiling must not start here
        let seen = |w: &mut Win, ours, mark: &str| {
            let a = w.app.work.as_ref().unwrap().app.clone();
            w.app.tx.send(Msg::Seen("S".into(), a.package, a.path, Some(ours), Some(mark.to_string()))).unwrap();
            w.app.refresh_projects(false);
            w.click("디컴파일 (-r)");
            let ask = w.asked();
            w.key(egui::Key::Escape);
            ask
        };
        make("original", "file\naaa\n\n");
        assert_eq!(seen(&mut w, true, "bbb"), Some(Ask::Changed(false)), "the same version, but not the same file");
        assert!(find(&w.shapes, "rapps로 서명됨").is_some() && find(&w.shapes, "파일에서").is_some());
        make("changed", "phone\nbbb\nrapps\n");
        assert!(matches!(seen(&mut w, true, "bbb"), Some(Ask::Again(p, true)) if p.name() == "changed"));
        assert!(find(&w.shapes, "폰에서 (rapps 서명)").is_some());
        assert!(matches!(seen(&mut w, false, "aaa"), Some(Ask::Again(p, true)) if p.name() == "original"));
        make("old", "");
        assert!(matches!(seen(&mut w, true, "ccc"), Some(Ask::Again(p, false)) if p.name() == "old"), "an older version did not note it");
        assert!(w.app.job.is_none());
    }

    #[test]
    fn choosing_jadx() {
        let dir = std::env::temp_dir().join(format!("rapps-jadx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, jadx) = (dir.join("columns.txt"), dir.join(if cfg!(windows) { "jadx-gui-1.0.0.exe" } else { "jadx-gui" }));
        std::fs::write(&jadx, "").unwrap();
        let mut w = Win::with_file(vec2(1100.0, 700.0), Some(file.clone()));
        w.click(icons::SETTINGS);
        w.click("찾아보기...");
        assert!(w.app.pick == Some(Pick::Jadx));
        w.app.tx.send(Msg::Picked(Pick::Jadx, dir.join("jadx.bat"))).unwrap();
        w.frame(vec![]);
        assert!(w.app.jadx.is_none() && !w.app.setup.as_ref().unwrap().error.is_empty(), "the command line jadx is refused");
        w.app.tx.send(Msg::Picked(Pick::Jadx, jadx.clone())).unwrap();
        w.frame(vec![]);
        let s = w.app.setup.as_ref().unwrap();
        assert!(s.error.is_empty() && s.jadx.as_ref() == Some(&jadx));
        let mut w = Win::with_file(vec2(1100.0, 700.0), Some(file.clone()));
        assert_eq!(w.app.jadx.as_ref(), Some(&jadx), "kept after a restart");
        w.click(icons::SETTINGS);
        w.click("자동으로 찾기");
        w.key(egui::Key::Escape);
        assert!(w.app.setup.is_none() && w.app.jadx.is_none());
        assert!(Win::with_file(vec2(1100.0, 700.0), Some(file)).app.jadx.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_3d_view_can_be_turned_off() {
        let dir = std::env::temp_dir().join(format!("rapps-flat-{}", std::process::id()));
        let start = || Win::with_file(vec2(1100.0, 700.0), Some(dir.join("columns.txt")));
        let mut w = start();
        assert!(w.app.depth);
        w.click(icons::SETTINGS);
        w.click("앱을 입체로 보여주기");
        assert!(!w.app.depth && w.app.setup.as_ref().unwrap().error.is_empty());
        let mut w = start();
        assert!(!w.app.depth, "kept after a restart");
        w.click(icons::SETTINGS);
        w.click("앱을 입체로 보여주기");
        assert!(start().app.depth);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn workspace_follows_the_phone() {
        let mut w = Win::with_work(Some(work::How::Su));
        let at = find(&w.shapes, "데이터 폴더 콘솔").unwrap();
        w.frame(vec![Event::PointerMoved(at)]);
        for _ in 0..15 {
            w.frame(vec![]);
        }
        assert!(find(&w.shapes, "/data/user/10/com.example.app003").is_some(), "the folder it opens in");
        let id = w.app.load_id.load(Ordering::Relaxed);
        let mut left = w.app.apps.clone();
        let all = left.clone();
        w.app.tx.send(Msg::Apps(id, Ok(left.clone()))).unwrap();
        w.frame(vec![]);
        assert!(w.app.work.as_ref().unwrap().access.is_some(), "unchanged");
        left.remove(3);
        w.app.tx.send(Msg::Apps(id, Ok(left))).unwrap();
        w.frame(vec![]);
        assert!(w.app.work.as_ref().unwrap().gone, "removed, but the workspace stays");
        // Only what works without the app is left
        for name in ["디컴파일", "디컴파일 (-r)", "삭제", "APK 추출", "APK 폴더 콘솔"] {
            w.click(name);
            let work = w.app.work.as_ref().unwrap();
            assert!(work.ask.is_none() && w.app.job.is_none() && w.app.result.is_none(), "{name}");
        }
        assert!(find(&w.shapes, "원본 추출").is_none());
        w.click("APK 설치");
        assert!(w.app.install_on.take().is_some());
        // Installed again, even as exactly the same app
        w.app.tx.send(Msg::Apps(id, Ok(all))).unwrap();
        w.frame(vec![]);
        assert!(!w.app.work.as_ref().unwrap().gone);
        w.app.job = None;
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
