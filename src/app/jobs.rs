//! What the window starts away from the UI thread: reading, exporting, decompiling, compiling, installing.

use super::*;

impl Rapps {
    /// Asks where to save, then exports, both away from the UI thread.
    pub(super) fn export(&mut self, r: Request, dialog: rfd::FileDialog) {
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
    pub(super) fn open(&mut self, app: App) {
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
    pub(super) fn now(&self) -> Option<For> {
        self.work.as_ref().map(|w| For { serial: self.selected.clone(), package: w.app.package.clone(), files: w.files.is_some() })
    }

    /// Reads APK files away from the UI thread, then opens their workspace.
    pub(super) fn open_files(&mut self, given: Vec<PathBuf>) {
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

    /// The question to ask when a task could not install over an app with another signature.
    pub(super) fn replacing(&self, task: Task, built: Option<PathBuf>) -> Option<Ask> {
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

    pub(super) fn on_phone(&self, package: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.package == package)
    }

    /// Runs a task away from the UI thread. `f` returns `None` when no file was chosen.
    pub(super) fn run_task(&mut self, task: Task, text: &str, f: impl FnOnce(&AtomicBool, &dyn Fn(String)) -> std::io::Result<Option<String>> + Send + 'static) {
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

    pub(super) fn install(&mut self, serial: String, dialog: rfd::FileDialog) {
        self.run_task(Task::Install, "설치할 APK 선택 중", move |cancel, step| {
            let Some(files) = dialog.set_title("설치할 APK 선택 (split APK는 모두 함께 선택)").add_filter("APK", &["apk"]).pick_files() else { return Ok(None) };
            export::check(cancel)?;
            work::install(&serial, &files, cancel, step).map(Some)
        });
    }

    pub(super) fn root(&self) -> PathBuf {
        self.projects.clone().unwrap_or_else(project::default_root)
    }

    /// Reads the app's projects again, keeping the chosen one unless `newest` is wanted.
    pub(super) fn refresh_projects(&mut self, newest: bool) {
        let root = self.root();
        let Some(w) = &mut self.work else { return };
        let old = w.projects.get(w.current).map(|p| p.dir.clone()).filter(|_| !newest);
        w.projects = project::list(&root, &w.app.package);
        w.current = w.projects.iter().position(|p| Some(&p.dir) == old.as_ref()).unwrap_or(0);
    }

    /// The program that shows the code, or the settings to choose it.
    pub(super) fn need_jadx(&mut self) -> Option<PathBuf> {
        let jadx = work::find_jadx(self.jadx.as_deref());
        if jadx.is_none() {
            self.open_setup(os::NO_JADX);
        }
        jadx
    }

    /// Decompiles into a new folder, then opens jadx, or that folder when made without resources.
    pub(super) fn decompile(&mut self, resources: bool) {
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

    pub(super) fn act(&mut self, act: Act) {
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
}

/// Opens the code in jadx, or else the project's folder.
pub(super) fn show_project(p: &Project, jadx: Option<&std::path::Path>) -> std::io::Result<()> {
    match jadx {
        Some(j) => work::open_jadx(j, &[p.whole()?]),
        None => {
            show_folder(&p.dir);
            Ok(())
        }
    }
}
