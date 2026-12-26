//! The window without a screen: what is drawn, clicked and asked.

use super::list::COLS;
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
    let manifest = include_str!("../../Cargo.toml");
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

const ICON: &[u8] = include_bytes!("../../testdata/icon.apk");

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
