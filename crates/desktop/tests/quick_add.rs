//! The quick-add window (`--quick-add`) in front of a capture-only core on a
//! real replica: the capture sheet by keyboard and by mouse. Every keystroke
//! of the name is `DialogEvent::Filter`, Enter is `EditEvent::Submit` and the
//! core's `Platform::CloseWindow` closes the window; Escape closes the date
//! picker, then the window. The `capture__` fixtures render in it.

mod support;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use futures::channel::mpsc;
use gpui::{Entity, TestAppContext, VisualTestContext};
use iwilldo_config::Config;
use iwilldo_core::{
    Event,
    effects::AuthSession,
    event::{CaptureWhen, DialogEvent, EditEvent},
    view_model::{CaptureSheetVm, DialogVm},
};
use iwilldo_desktop::{CoreLink, GuiShell, QuickAddView, ShellMsg, keymap};
use iwilldo_runtime::{InlineRuntime, SessionStorage};
use support::{Recorder, fixture, seed};

struct Popup {
    view: Entity<QuickAddView>,
    cx: VisualTestContext,
    app: TestAppContext,
    core: Rc<Recorder>,
    replica: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn open(cx: &mut TestAppContext) -> Popup {
    open_with(cx, Config::default())
}

fn open_with(cx: &mut TestAppContext, config: Config) -> Popup {
    open_as(cx, config, true, None)
}

/// On a replica with or without data, signed in or not.
fn open_as(
    cx: &mut TestAppContext,
    config: Config,
    data: bool,
    session: Option<AuthSession>,
) -> Popup {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    if data {
        seed::write_replica(&replica, false);
    }
    let (tx, messages) = mpsc::unbounded();
    let mut options = support::options(&replica, false);
    options.auth.storage = SessionStorage::memory(session);
    options.capture_only = true;
    let mut runtime = InlineRuntime::open(&options, GuiShell::new(tx));
    runtime.start_core();
    let core = Rc::new(Recorder {
        events: RefCell::default(),
        core: RefCell::new(runtime),
    });
    cx.update(|cx| {
        gpui_component::init(cx);
        keymap::bind(&config.keymap, cx);
    });
    let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
    let window =
        cx.add_window(move |window, cx| QuickAddView::new(link, messages, config, window, cx));
    let view = window.root(cx).unwrap();
    let mut p = Popup {
        view,
        cx: VisualTestContext::from_window(window.into(), cx),
        app: cx.clone(),
        core,
        replica,
        _dir: dir,
    };
    p.settle();
    p.core.events.borrow_mut().clear();
    p
}

impl Popup {
    fn settle(&mut self) {
        self.cx.run_until_parked();
    }

    fn windows(&self) -> usize {
        self.app.windows().len()
    }

    fn events(&self) -> Vec<String> {
        std::mem::take(&mut *self.core.events.borrow_mut())
            .iter()
            .map(|e| format!("{e:?}"))
            .collect()
    }

    fn preview(&mut self) -> Vec<String> {
        match self
            .view
            .read_with(&self.cx, |v, _| v.view_model().dialog.clone())
        {
            Some(DialogVm::Capture { preview, .. }) => preview,
            other => panic!("no preview: {other:?}"),
        }
    }
}

#[gpui::test]
fn typing_previews_and_enter_captures_and_closes(cx: &mut TestAppContext) {
    let mut p = open(cx);
    assert_eq!(p.windows(), 1);
    // The field has the focus at once: typing goes straight in.
    p.cx.simulate_input("Call mum @tomorrow !r");
    p.settle();
    // One preview per keystroke.
    let events = p.events();
    assert_eq!(events.len(), "Call mum @tomorrow !r".chars().count());
    assert!(events.iter().all(|e| e.starts_with("Dialog(Filter")));
    assert_eq!(
        events.last(),
        Some(&format!(
            "{:?}",
            Event::Dialog(DialogEvent::Filter {
                text: "Call mum @tomorrow !r".into()
            })
        ))
    );
    let preview = p.preview();
    assert_eq!(preview[0], "Task: Call mum");
    assert!(preview.iter().any(|l| l == "On: Tomorrow"), "{preview:?}");
    // The painted field.
    let layout = p.view.read_with(&p.cx, |v, _| v.layout());
    assert!(layout.input("line").is_some());
    p.cx.simulate_keystrokes("enter");
    p.settle();
    assert_eq!(
        p.events(),
        [format!(
            "{:?}",
            Event::Edit(EditEvent::Submit {
                text: "Call mum @tomorrow !r".into()
            })
        )]
    );
    assert_eq!(p.windows(), 0, "CloseWindow closed the popup");
    let tasks = iwilldo_runtime::dev::tasks(&p.replica).unwrap();
    let mum = tasks
        .iter()
        .find(|t| t.title == "Call mum")
        .expect("captured");
    assert_eq!(mum.day, seed::date(1));
}

#[gpui::test]
fn escape_closes_without_a_capture(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.cx.simulate_input("Never mind");
    p.settle();
    p.cx.simulate_keystrokes("escape");
    p.settle();
    assert_eq!(p.windows(), 0);
    let tasks = iwilldo_runtime::dev::tasks(&p.replica).unwrap();
    assert!(tasks.iter().all(|t| t.title != "Never mind"));
}

#[gpui::test]
fn an_empty_capture_shows_the_error_and_stays_open(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.cx.simulate_keystrokes("enter");
    p.settle();
    assert_eq!(p.windows(), 1);
    let error = p
        .view
        .read_with(&p.cx, |v, _| v.view_model().editing.clone())
        .and_then(|e| e.error);
    assert!(error.is_some() || p.preview().iter().any(|l| !l.is_empty()));
}

#[gpui::test]
fn the_capture_fixtures_render_in_the_popup(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    for (name, vm) in fixture::all() {
        if !name.starts_with("capture__") && name != "dialog__capture" {
            continue;
        }
        let (tx, rx) = mpsc::unbounded::<ShellMsg>();
        let sink: Rc<dyn CoreLink> = Rc::new(fixture::Sink::default());
        let window = cx.add_window(move |window, cx| {
            QuickAddView::new(sink, rx, Config::default(), window, cx)
        });
        let view = window.root(cx).unwrap();
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        tx.unbounded_send(ShellMsg::View(Box::new(vm.clone())))
            .unwrap();
        vcx.run_until_parked();
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        let (shown, layout) = view.read_with(&vcx, |v, _| (v.view_model().clone(), v.layout()));
        assert_eq!(shown, vm, "{name}");
        assert!(layout.input("line").is_some(), "{name}");
    }
}

impl Popup {
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.settle();
        }
    }

    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.settle();
    }

    fn sheet(&self) -> CaptureSheetVm {
        match self
            .view
            .read_with(&self.cx, |v, _| v.view_model().dialog.clone())
        {
            Some(DialogVm::Capture {
                sheet: Some(sheet), ..
            }) => sheet,
            other => panic!("no sheet: {other:?}"),
        }
    }

    /// The checked "when".
    fn when(&self) -> String {
        let checked: Vec<String> = self
            .sheet()
            .when
            .into_iter()
            .filter(|w| w.checked)
            .map(|w| w.label)
            .collect();
        assert_eq!(checked.len(), 1, "{checked:?}");
        checked.into_iter().next().unwrap()
    }

    fn click(&mut self, button: &str) {
        self.cx.update(|window, _| window.refresh());
        self.settle();
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        let at = layout
            .button(button)
            .unwrap_or_else(|| panic!("no {button}"))
            .center();
        self.cx.simulate_click(at, gpui::Modifiers::default());
        self.settle();
    }

    /// The section the task `title` is in.
    fn section(&self, title: &str) -> String {
        let store = iwilldo_store::DeviceStore::open(&self.replica).unwrap();
        let snapshot = store.load().unwrap();
        snapshot
            .spaces
            .values()
            .flat_map(|space| space.replica.materialize().tasks.into_values())
            .find(|t| t.title == title)
            .map(|t| t.home.section.to_string())
            .unwrap_or_else(|| panic!("{title:?} was not added"))
    }

    fn task(&self, title: &str) -> iwilldo_runtime::dev::TaskLine {
        iwilldo_runtime::dev::tasks(&self.replica)
            .unwrap()
            .into_iter()
            .find(|t| t.title == title)
            .unwrap_or_else(|| panic!("{title:?} was not added"))
    }
}

#[gpui::test]
fn a_name_and_enter_is_enough(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    assert_eq!(
        (p.when().as_str(), p.sheet().place.as_str()),
        ("No day", "Inbox")
    );
    p.keys("enter");
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, "");
}

#[gpui::test]
fn the_arrows_choose_when(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    p.keys("tab right right");
    assert_eq!(p.when(), "Tomorrow");
    p.keys("left");
    assert_eq!(p.when(), "Today");
    p.keys("enter");
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, seed::date(0));
}

#[gpui::test]
fn the_calendar_is_reached_and_used_by_keyboard(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    // Onto "Another day…": two days from now, and the picker opens.
    p.keys("tab right right right");
    assert!(p.sheet().picker.is_some());
    // Into its calendar: a week on, a day back.
    p.keys("tab down left");
    assert!(p.sheet().picker.is_some(), "an arrow only marks the day");
    p.events();
    p.keys("enter");
    assert_eq!(
        p.events(),
        [
            format!(
                "{:?}",
                Event::Dialog(DialogEvent::CaptureWhen {
                    when: CaptureWhen::Day {
                        date: seed::date(8)
                    }
                })
            ),
            format!(
                "{:?}",
                Event::Edit(EditEvent::Submit {
                    text: "Call mum".into()
                })
            ),
        ]
    );
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, seed::date(8));
}

#[gpui::test]
fn a_typed_date_is_taken_or_refused(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    p.click("when:3");
    assert!(p.sheet().picker.is_some());
    // The click put the keyboard in the calendar; its date field is next.
    p.keys("tab");
    p.type_text("soon");
    p.keys("enter");
    assert_eq!(p.windows(), 1, "nothing is added on another day");
    let error = p.sheet().picker.unwrap().error;
    assert!(error.unwrap().contains("soon"));
    // Leaving with it is refused as well: the keyboard stays in the field.
    p.keys("tab ctrl-a");
    p.type_text(&seed::date(20));
    p.keys("tab");
    assert!(p.sheet().picker.is_none(), "leaving takes the date");
    // The keyboard went on to "where".
    p.type_text("home ideas");
    assert_eq!(p.sheet().filter, "home ideas");
    p.keys("enter");
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, seed::date(20));
}

#[gpui::test]
fn typing_in_where_filters_and_the_arrows_choose(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Paint the fence again");
    p.keys("tab tab");
    p.type_text("home");
    let places: Vec<String> = p.sheet().places.into_iter().map(|x| x.label).collect();
    assert!(places.len() > 1 && places.iter().all(|l| l.starts_with("Home")));
    assert_eq!(p.sheet().place, places[0]);
    p.keys("down");
    assert_eq!(p.sheet().place, places[1]);
    p.keys("up down enter");
    assert_eq!(p.windows(), 0);
    assert_eq!(places[1], "Home › Month");
    assert_eq!(
        p.section("Paint the fence again"),
        p.section("Paint the fence")
    );
    assert_ne!(p.section("Paint the fence again"), p.section("Vacuum"));
}

#[gpui::test]
fn shift_tab_goes_back(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.keys("shift-tab");
    p.type_text("work");
    assert_eq!(p.sheet().filter, "work");
    p.keys("shift-tab right");
    assert_eq!(p.when(), "Today");
    p.keys("shift-tab");
    p.type_text("Call mum");
    assert!(p.sheet().can_add);
}

#[gpui::test]
fn clicks_choose_and_add(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    p.click("when:4");
    assert_eq!(p.when(), "Stash");
    p.click("when:3");
    p.click(&format!("day:{}", p.sheet().picker.unwrap().today));
    assert_eq!(p.when(), "Today");
    p.click("place:Home › Week");
    assert_eq!(p.sheet().place, "Home › Week");
    p.click("add");
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, seed::date(0));
}

#[gpui::test]
fn escape_closes_the_picker_first(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.keys("tab right right right tab escape");
    assert_eq!(p.windows(), 1);
    assert!(p.sheet().picker.is_none());
    // The keyboard is back in "when".
    p.keys("right");
    assert_eq!(p.when(), "Stash");
    p.keys("escape");
    assert_eq!(p.windows(), 0);
}

#[gpui::test]
fn adding_without_a_name_says_so_until_one_is_typed(cx: &mut TestAppContext) {
    let mut p = open(cx);
    let error = |p: &Popup| {
        p.view
            .read_with(&p.cx, |v, _| v.view_model().editing.clone())
            .and_then(|e| e.error)
    };
    p.keys("tab enter");
    assert_eq!(p.windows(), 1);
    assert!(error(&p).is_some());
    p.keys("shift-tab");
    p.type_text("C");
    assert_eq!(error(&p), None);
}

/// The sizes the window gets with `font_size = 20` on 1280x800 and on
/// 1024x700 (`quick_add_size`), and smaller: the places give up their height
/// first, and the name, "when" and Add always show.
#[gpui::test]
fn on_a_small_screen_the_places_give_way(cx: &mut TestAppContext) {
    for (width, height) in [(800., 720.), (800., 620.), (668., 520.)] {
        let config = iwilldo_config::parse("[theme]\nfont_size = 20\n").config;
        let mut p = open_with(cx, config);
        p.cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        p.type_text("Call mum !r #nowhere");
        for calendar in [false, true] {
            if calendar {
                p.click("when:3");
                assert!(p.sheet().picker.is_some());
            }
            p.settle();
            let bounds = |p: &mut Popup, name: &str| {
                p.cx.update(|window, _| window.refresh());
                p.settle();
                let layout = p.view.read_with(&p.cx, |v, _| v.layout());
                let found = layout.input(name).or_else(|| layout.button(name));
                found.unwrap_or_else(|| panic!("no {name}"))
            };
            let add = bounds(&mut p, "add");
            let at = format!("{width}x{height}, calendar: {calendar}");
            assert!(
                add.bottom() < gpui::px(height) && add.right() < gpui::px(width),
                "{at}"
            );
            let when = bounds(&mut p, "when:0");
            assert!(bounds(&mut p, "line").bottom() < when.top(), "{at}");
            assert!(when.bottom() < add.top(), "{at}");
            // Tab brings the "where" field between "when" and Add.
            let view = p.view.clone();
            let mut tabs = 0;
            while !p
                .cx
                .update(|window, cx| view.read(cx).choosing_where(window, cx))
            {
                p.keys("tab");
                tabs += 1;
                assert!(tabs < 5, "{at}: Tab never got to it");
            }
            let field = bounds(&mut p, "where");
            assert!(field.top() > when.bottom(), "{at}");
            assert!(field.bottom() < add.top(), "{at}");
        }
    }
}

/// A session whose server doesn't answer.
fn offline() -> AuthSession {
    AuthSession {
        issuer: "http://127.0.0.1:9/application/o/iwilldo/".into(),
        client_id: "iwilldo".into(),
        token_endpoint: "http://127.0.0.1:9/application/o/token/".into(),
        access_token: "access".into(),
        refresh_token: "refresh".into(),
        expires_at: i64::MAX / 2,
        subject: "me".into(),
        username: "me".into(),
        email: "me@example.com".into(),
    }
}

/// The popup of a profile without data; how often it opened the main window.
fn open_without_data(
    cx: &mut TestAppContext,
    session: Option<AuthSession>,
    result: Result<(), String>,
) -> (Popup, Rc<Cell<usize>>) {
    let mut p = open_as(cx, Config::default(), false, session);
    let opened = Rc::new(Cell::new(0));
    let count = Rc::clone(&opened);
    p.view.update(&mut p.cx, |v, _| {
        v.opens_main_with(Box::new(move || {
            count.set(count.get() + 1);
            result.clone()
        }));
    });
    (p, opened)
}

/// Nobody signed in, or nothing synced yet: there is no field to type in and
/// nothing is sent. Enter and the button open the main window; Escape and
/// Close only close.
#[gpui::test]
fn without_a_space_it_offers_the_main_window(cx: &mut TestAppContext) {
    for session in [None, Some(offline())] {
        for (how, opens) in [("enter", 1), ("open-main", 1), ("escape", 0), ("close", 0)] {
            let (mut p, opened) = open_without_data(cx, session.clone(), Ok(()));
            let welcome = p
                .view
                .read_with(&p.cx, |v, _| v.view_model().welcome.clone());
            assert_eq!(welcome.is_some(), session.is_none());
            p.cx.update(|window, _| window.refresh());
            p.settle();
            let layout = p.view.read_with(&p.cx, |v, _| v.layout());
            assert!(layout.input("line").is_none(), "a name it can't save");
            assert!(layout.button("add").is_none());
            p.type_text("Call mum");
            p.keys("tab");
            assert_eq!(p.windows(), 1);
            if how.contains('-') || how == "close" {
                p.click(how);
            } else {
                p.keys(how);
            }
            assert_eq!(p.windows(), 0, "{how}");
            assert_eq!(opened.get(), opens, "{how}");
            assert_eq!(p.events(), Vec::<String>::new(), "{how}");
        }
    }
}

#[gpui::test]
fn a_main_window_that_does_not_start_keeps_the_notice(cx: &mut TestAppContext) {
    let (mut p, opened) = open_without_data(cx, None, Err("no such file".into()));
    p.keys("enter");
    assert_eq!((p.windows(), opened.get()), (1, 1));
    p.keys("escape");
    assert_eq!(p.windows(), 0);
}

/// Data is all it takes: signed out, or signed in with no server in reach.
#[gpui::test]
fn with_data_it_adds_signed_out_and_offline(cx: &mut TestAppContext) {
    for session in [None, Some(offline())] {
        let mut p = open_as(cx, Config::default(), true, session);
        p.type_text("Call mum");
        p.keys("enter");
        assert_eq!(p.windows(), 0);
        assert_eq!(p.task("Call mum").title, "Call mum");
    }
}

/// The core judges the date: one it can't keep adds nothing, whether Enter
/// or Tab leaves the field.
#[gpui::test]
fn a_date_out_of_range_adds_nothing(cx: &mut TestAppContext) {
    for date in ["2206-12-24", "20226-12-24", "0-1-1"] {
        let mut p = open(cx);
        p.type_text("Call mum");
        p.click("when:3");
        p.keys("tab");
        p.type_text(date);
        p.keys("enter");
        assert_eq!(p.windows(), 1, "{date}");
        let error = p.sheet().picker.expect("still open").error;
        assert!(error.is_some_and(|e| e.starts_with("Not a date")), "{date}");
        p.keys("tab enter");
        assert_eq!(p.windows(), 1, "{date}");
        let tasks = iwilldo_runtime::dev::tasks(&p.replica).unwrap();
        assert!(!tasks.iter().any(|t| t.title == "Call mum"));
        p.keys("escape escape");
        assert_eq!(p.windows(), 0);
    }
}

/// Emptying the field takes its error back.
#[gpui::test]
fn an_emptied_date_field_is_no_error(cx: &mut TestAppContext) {
    let mut p = open(cx);
    p.type_text("Call mum");
    p.click("when:3");
    p.keys("tab");
    p.type_text("soon");
    p.keys("enter ctrl-a backspace enter");
    assert_eq!(p.windows(), 0);
    assert_eq!(p.task("Call mum").day, "");
}

/// A core that only listens: the test sends its views.
#[derive(Default)]
struct Listener(RefCell<Vec<Event>>);

impl CoreLink for Listener {
    fn send(&self, event: Event) {
        self.0.borrow_mut().push(event);
    }
}

/// Escape and the window's own close button after Enter: the core decides,
/// since the task may still be on its way to the disk. Before Enter they
/// close at once.
#[gpui::test]
fn closing_after_enter_waits_for_the_core(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        keymap::bind(&Config::default().keymap, cx);
    });
    for (submits, by_button) in [(true, false), (true, true), (false, false), (false, true)] {
        let core = Rc::new(Listener::default());
        let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
        let (tx, rx) = mpsc::unbounded();
        let window = cx.add_window(move |window, cx| {
            QuickAddView::new(link, rx, Config::default(), window, cx)
        });
        let mut wcx = VisualTestContext::from_window(window.into(), cx);
        let vm = Box::new(fixture::load("capture__preview"));
        tx.unbounded_send(ShellMsg::View(vm)).unwrap();
        wcx.run_until_parked();
        if submits {
            wcx.simulate_keystrokes("enter");
        }
        core.0.borrow_mut().clear();
        if by_button {
            assert_eq!(wcx.simulate_close(), !submits);
        } else {
            wcx.simulate_keystrokes("escape");
            wcx.run_until_parked();
            assert_eq!(cx.windows().len(), usize::from(submits));
        }
        let events = format!("{:?}", core.0.take());
        if submits {
            assert_eq!(events, "[Edit(Cancel)]");
            tx.unbounded_send(ShellMsg::CloseWindow).unwrap();
            wcx.run_until_parked();
            assert_eq!(cx.windows().len(), 0);
        } else {
            assert_eq!(events, "[]");
            if by_button {
                wcx.update(|window, _| window.remove_window());
            }
        }
    }
}

/// Every "when" is in the window, whatever the text size.
#[gpui::test]
fn every_when_fits_at_a_large_text_size(cx: &mut TestAppContext) {
    let config = iwilldo_config::parse("[theme]\nfont_size = 32\n").config;
    let mut p = open_with(cx, config);
    p.cx.simulate_resize(gpui::size(gpui::px(668.), gpui::px(520.)));
    p.cx.update(|window, _| window.refresh());
    p.settle();
    let layout = p.view.read_with(&p.cx, |v, _| v.layout());
    let add = layout.button("add").unwrap();
    for i in 0..5 {
        let when = layout.button(&format!("when:{i}")).unwrap();
        assert!(when.right() < gpui::px(668.), "when:{i} at {when:?}");
        assert!(when.bottom() < add.top());
    }
    assert!(add.bottom() < gpui::px(520.));
}
