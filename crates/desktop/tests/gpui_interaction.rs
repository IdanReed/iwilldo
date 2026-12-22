//! Headless interaction tests of the real `MainView` on gpui's
//! `test-support` platform: real keystrokes (key sequences included), text
//! input, IME composition and mouse drags go through gpui's event dispatch,
//! and the real core (on a real `DeviceStore` replica) decides what they
//! mean. Each test asserts the exact events the view sent and the core
//! state that resulted.
//!
//! The core runs on the test thread (`InlineRuntime`): gpui's test scheduler
//! rejects wakes from other threads.

use std::{cell::RefCell, rc::Rc};

use futures::channel::mpsc;
use gpui::{
    Bounds, Entity, EntityInputHandler, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    event::{
        DropAt, Edge, EditEvent, ListRef, NavEvent, PlatformKind, PointerEvent, RowRef, Source,
    },
    view_model::{OverlayVm, RowKind},
};
use iwilldo_desktop::{CoreLink, GuiShell, LineMode, MainView, Pane, keymap};
use iwilldo_runtime::{InlineRuntime, Options, Profile, SessionStorage, dev::seed_local_space};

/// The core behind the view, recording every event the view sends.
struct Recorder {
    events: RefCell<Vec<String>>,
    core: RefCell<InlineRuntime>,
}

impl CoreLink for Recorder {
    fn send(&self, event: Event) {
        self.events.borrow_mut().push(format!("{event:?}"));
        self.core.borrow_mut().send(event);
    }
}

fn titles_in(rows: &[iwilldo_core::view_model::RowVm]) -> Vec<String> {
    rows.iter()
        .filter(|r| r.kind == RowKind::Task)
        .map(|r| r.title.clone())
        .collect()
}

/// The Inbox source's titles (todo rows).
fn inbox(vm: &ViewModel) -> Vec<String> {
    vm.sources
        .lists
        .iter()
        .flat_map(|l| titles_in(&l.rows))
        .collect()
}

/// Today's plan column (todo rows).
fn today(vm: &ViewModel) -> Vec<String> {
    vm.plan
        .days
        .iter()
        .filter(|d| d.is_today)
        .flat_map(|d| titles_in(&d.list.rows))
        .collect()
}

impl Recorder {
    fn take_events(&self) -> Vec<String> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn vm(&self) -> ViewModel {
        self.core.borrow().view()
    }

    fn focused(&self) -> Option<String> {
        let vm = self.vm();
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list));
        lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .find(|r| r.focused)
            .map(|r| r.title.clone())
    }

    fn done(&self, title: &str) -> bool {
        let vm = self.vm();
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list));
        lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .any(|r| r.title == title && r.done)
    }
}

struct Harness {
    view: Entity<MainView>,
    cx: VisualTestContext,
    core: Rc<Recorder>,
    _dir: tempfile::TempDir,
}

fn options(replica: &std::path::Path) -> Options {
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Desktop);
    options.auth.storage = SessionStorage::memory(None);
    options
}

/// Opens the view on a fresh replica (one space, the Inbox source showing)
/// seeded with `captures`, with `config`'s keymap bound as the app binds it.
fn open(cx: &mut TestAppContext, captures: &[&str], config: Config) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    seed_local_space(&replica, "Personal").unwrap();
    {
        let mut seeding = InlineRuntime::open(&options(&replica), |_| {});
        seeding.start_core();
        seeding.send(Event::Nav(NavEvent::SelectSource {
            source: Source::Inbox,
        }));
        for text in captures {
            seeding.send(Event::Capture {
                text: (*text).to_owned(),
            });
        }
        assert_eq!(inbox(&seeding.view()).len(), captures.len(), "seeded");
    }
    // A new process on the same file: nothing focused.
    let (tx, views) = mpsc::unbounded();
    let mut runtime = InlineRuntime::open(&options(&replica), GuiShell::new(tx));
    runtime.start_core();

    let core = Rc::new(Recorder {
        events: RefCell::default(),
        core: RefCell::new(runtime),
    });
    let keymap = config.keymap.clone();
    cx.update(|cx| {
        gpui_component::init(cx);
        assert_eq!(keymap::bind(&keymap, cx), Vec::<String>::new());
    });
    let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
    let window =
        cx.add_window(move |window, cx| MainView::new(link, views, config, Vec::new(), window, cx));
    let view = window.root(cx).unwrap();
    let mut h = Harness {
        view,
        cx: VisualTestContext::from_window(window.into(), cx),
        core,
        _dir: dir,
    };
    h.settle();
    // The window's activation is the app's Foreground.
    h.core.take_events();
    h
}

impl Harness {
    /// Lets the view take the newest view model, and paints.
    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn view_vm(&mut self) -> ViewModel {
        self.view.read_with(&self.cx, |v, _| v.view_model().clone())
    }

    fn row(&mut self, pane: Pane, title: &str) -> (RowRef, Bounds<Pixels>) {
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        let row = layout
            .row(pane, title)
            .unwrap_or_else(|| panic!("{title} isn't painted in {pane:?}: {}", layout.describe()));
        (row.row.clone(), row.bounds)
    }

    fn toggle(&mut self, pane: Pane, title: &str) -> Bounds<Pixels> {
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        layout
            .row(pane, title)
            .and_then(|r| r.toggle)
            .expect("a checkbox")
    }

    fn today_list(&mut self) -> (ListRef, Bounds<Pixels>) {
        let date = self
            .core
            .vm()
            .plan
            .days
            .iter()
            .find(|d| d.is_today)
            .unwrap()
            .date
            .clone();
        let list = ListRef::Day { date };
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        let bounds = layout
            .list(Pane::Plan, &list)
            .expect("today's column")
            .bounds;
        (list, bounds)
    }

    fn input_bounds(&mut self) -> Bounds<Pixels> {
        self.view
            .read_with(&self.cx, |v, _| v.layout())
            .input("line")
            .expect("the line is painted")
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    /// A mouse drag: press at `from`, move in steps to `to`, release there.
    /// Returns the drop hint seen just before the release.
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> Option<DropAt> {
        let none = Modifiers::none();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        const STEPS: i32 = 8;
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            self.cx.simulate_mouse_move(p, MouseButton::Left, none);
        }
        self.settle();
        let hint = self.view.read_with(&self.cx, |v, _| v.drop_hint().cloned());
        self.cx.simulate_mouse_up(to, MouseButton::Left, none);
        self.settle();
        hint
    }
}

const SEED: [&str; 4] = ["alpha", "bravo", "charlie", "delta @today"];

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn drop_event(rows: Vec<RowRef>, at: DropAt) -> String {
    format!("{:?}", Event::Pointer(PointerEvent::Drop { rows, at }))
}

#[gpui::test]
fn renders_sources_and_plan_from_the_core(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let vm = h.view_vm();
    assert_eq!(inbox(&vm), ["alpha", "bravo", "charlie", "delta"]);
    assert_eq!(today(&vm), ["delta"]);
    assert_eq!(vm.plan.days.len(), 1, "a new device starts on Today");
    // Sources left of the plan; rows top to bottom; delta in both panes.
    let (_, alpha) = h.row(Pane::Sources, "alpha");
    let (_, bravo) = h.row(Pane::Sources, "bravo");
    let (_, delta) = h.row(Pane::Plan, "delta");
    assert!(alpha.bottom() <= bravo.top());
    assert!(alpha.right() <= delta.left(), "{alpha:?} {delta:?}");
    let layout = h.view.read_with(&h.cx, |v, _| v.layout());
    let plan_columns = layout.lists.iter().filter(|l| l.pane == Pane::Plan).count();
    assert_eq!(plan_columns, 1);
    assert!(layout.describe().contains("row plan delta "));
    assert!(h.core.take_events().is_empty());
}

#[gpui::test]
fn keymap_bindings_drive_core_commands(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    assert_eq!(h.core.focused(), None);
    // The first move focuses today's plan column.
    h.cx.simulate_keystrokes("j");
    assert_eq!(h.core.focused().as_deref(), Some("delta"));
    h.cx.simulate_keystrokes("space");
    assert!(h.core.done("delta"));
    h.cx.simulate_keystrokes("u");
    assert!(!h.core.done("delta"), "undone");
    assert_eq!(
        h.core.take_events(),
        strings(&[
            "Command { command: FocusDown }",
            "Command { command: ToggleDone }",
            "Command { command: Undo }",
        ])
    );
    // A move: ctrl-l schedules delta on the same day of next week (the
    // next column of the 2 weeks).
    h.cx.simulate_keystrokes("g 2");
    h.core.take_events();
    h.cx.simulate_keystrokes("ctrl-l");
    assert_eq!(today(&h.core.vm()), Vec::<String>::new());
    assert_eq!(
        h.core.take_events(),
        strings(&["Command { command: MoveRight }"])
    );
    // And the view shows what the core decided.
    h.settle();
    assert_eq!(today(&h.view_vm()), Vec::<String>::new());
}

#[gpui::test]
fn key_sequences_open_overlays(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    h.cx.simulate_keystrokes("g t");
    h.settle();
    assert!(matches!(h.view_vm().overlay, Some(OverlayVm::Trash { .. })));
    h.cx.simulate_keystrokes("escape");
    h.cx.simulate_keystrokes("g s");
    h.settle();
    assert!(matches!(h.view_vm().overlay, Some(OverlayVm::Settings(_))));
    assert_eq!(
        h.core.take_events(),
        strings(&[
            "Command { command: OpenTrash }",
            "Command { command: Escape }",
            "Command { command: OpenSettings }",
        ])
    );
}

#[gpui::test]
fn the_config_keymap_is_what_gets_bound(cx: &mut TestAppContext) {
    let loaded = iwilldo_config::parse("[keymap]\nq = \"toggle_done\"\nspace = \"none\"\n");
    assert_eq!(loaded.issues, []);
    let mut h = open(cx, &SEED, loaded.config);
    h.cx.simulate_keystrokes("j space");
    assert!(!h.core.done("delta"), "space was unbound");
    h.cx.simulate_keystrokes("q");
    assert!(h.core.done("delta"));
    assert_eq!(
        h.core.take_events(),
        strings(&[
            "Command { command: FocusDown }",
            "Command { command: ToggleDone }",
        ])
    );
}

#[gpui::test]
fn typing_in_the_popup_names_a_task_to_place(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    h.cx.simulate_keystrokes("ctrl-a");
    h.settle();
    let input = h.input_bounds();
    h.click(input.center());
    // "milk" contains l and k: in the line they are text, not commands.
    h.cx.simulate_input("Buy milk @today");
    let events = h.core.take_events();
    assert!(!events.iter().any(|e| e.contains("Focus")), "{events:?}");
    h.cx.simulate_keystrokes("enter");
    assert_eq!(
        h.core.take_events(),
        [format!(
            "{:?}",
            Event::Edit(EditEvent::Submit {
                text: "Buy milk @today".into()
            })
        )]
    );
    // Named, not added: Enter on the highlighted list adds it.
    assert_eq!(today(&h.core.vm()), ["delta"]);
    h.settle();
    h.cx.simulate_keystrokes("enter");
    assert_eq!(h.core.take_events(), ["Command { command: Open }"]);
    assert_eq!(today(&h.core.vm()), ["delta", "Buy milk"]);
    h.settle();
    let cleared = h
        .view
        .read_with(&h.cx, |v, cx| v.input().read(cx).value().to_string());
    assert_eq!(cleared, "");
}

#[gpui::test]
fn ime_composition_commits_before_capturing(cx: &mut TestAppContext) {
    // The platform IME path (text-input-v3 / XIM → PlatformInputHandler)
    // ends in these EntityInputHandler calls on the focused input.
    let mut h = open(cx, &[], Config::default());
    h.cx.simulate_keystrokes("ctrl-a");
    h.settle();
    let input_bounds = h.input_bounds();
    h.click(input_bounds.center());
    h.core.take_events();
    let input = h.view.read_with(&h.cx, |v, _| v.input().clone());

    input.update_in(&mut h.cx, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
    });
    input.update_in(&mut h.cx, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx);
    });
    let (value, marked, composing) = input.update_in(&mut h.cx, |state, window, cx| {
        (
            state.value().to_string(),
            state.marked_text_range(window, cx),
            state.is_composing(),
        )
    });
    assert_eq!(value, "にほん");
    assert_eq!(marked, Some(0..3));
    assert!(composing);

    // Commit the candidate: it replaces the preedit.
    input.update_in(&mut h.cx, |state, window, cx| {
        state.replace_text_in_range(None, "日本", window, cx);
    });
    let (value, marked) = input.update_in(&mut h.cx, |state, window, cx| {
        (
            state.value().to_string(),
            state.marked_text_range(window, cx),
        )
    });
    assert_eq!(value, "日本");
    assert_eq!(marked, None);
    let sent = h.core.take_events();
    assert!(!sent.iter().any(|e| e.contains("Submit")), "{sent:?}");

    h.cx.simulate_keystrokes("enter");
    assert_eq!(
        h.core.take_events(),
        [format!(
            "{:?}",
            Event::Edit(EditEvent::Submit {
                text: "日本".into()
            })
        )]
    );
    h.settle();
    h.cx.simulate_keystrokes("enter");
    assert_eq!(inbox(&h.core.vm()), ["日本"]);
}

#[gpui::test]
fn the_line_is_the_open_editor(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    h.cx.simulate_keystrokes("j i");
    h.settle();
    let line = h.view.read_with(&h.cx, |v, _| v.line().clone());
    assert!(matches!(line, LineMode::Editor(..)), "{line:?}");
    let seeded = h
        .view
        .read_with(&h.cx, |v, cx| v.input().read(cx).value().to_string());
    assert_eq!(seeded, "delta");
    // Typing goes into the editor (j and k are text), Enter submits.
    h.cx.simulate_input(" junk");
    h.cx.simulate_keystrokes("enter");
    assert_eq!(today(&h.core.vm()), ["delta junk"]);
    h.settle();
    assert_eq!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Idle
    );
    // Escape cancels an editor.
    h.cx.simulate_keystrokes("i");
    h.settle();
    h.cx.simulate_input("!");
    h.cx.simulate_keystrokes("escape");
    h.settle();
    assert_eq!(today(&h.core.vm()), ["delta junk"]);
    let events = h.core.take_events();
    assert_eq!(
        events,
        [
            "Command { command: FocusDown }".to_owned(),
            "Command { command: EditTitle }".to_owned(),
            format!(
                "{:?}",
                Event::Edit(EditEvent::Submit {
                    text: "delta junk".into()
                })
            ),
            "Command { command: EditTitle }".to_owned(),
            format!("{:?}", Event::Edit(EditEvent::Cancel)),
        ]
    );
}

#[gpui::test]
fn clicks_focus_rows_and_checkboxes_toggle(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (bravo, bounds) = h.row(Pane::Sources, "bravo");
    h.click(bounds.center());
    assert_eq!(h.core.focused().as_deref(), Some("bravo"));
    let toggle = h.toggle(Pane::Plan, "delta");
    h.click(toggle.center());
    assert!(h.core.done("delta"));
    // The checkbox doesn't also focus its row.
    assert_eq!(h.core.focused().as_deref(), Some("bravo"));
    let (delta, _) = h.row(Pane::Plan, "delta");
    assert_eq!(
        h.core.take_events(),
        [
            format!(
                "{:?}",
                Event::Pointer(PointerEvent::Click {
                    row: bravo,
                    modifiers: Default::default()
                })
            ),
            format!(
                "{:?}",
                Event::Pointer(PointerEvent::ToggleDone { row: delta })
            ),
        ]
    );
    // Keys work after a click focused the panes.
    h.cx.simulate_keystrokes("j");
    assert_eq!(h.core.focused().as_deref(), Some("charlie"));
}

#[gpui::test]
fn a_drag_between_panes_is_one_drop(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (alpha, from) = h.row(Pane::Sources, "alpha");
    // The lower half of today's delta: drop after it.
    let (delta, bounds) = h.row(Pane::Plan, "delta");
    let to = point(bounds.center().x, bounds.bottom() - px(4.));
    let at = DropAt::Row {
        row: delta,
        edge: Edge::Bottom,
    };
    let hint = h.drag(from.center(), to);
    assert_eq!(
        hint.as_ref(),
        Some(&at),
        "the drop indicator while hovering"
    );
    assert_eq!(h.core.take_events(), [drop_event(vec![alpha], at)]);
    assert_eq!(today(&h.core.vm()), ["delta", "alpha"]);
    assert_eq!(today(&h.view_vm()), ["delta", "alpha"]);
    assert_eq!(h.view.read_with(&h.cx, |v, _| v.drop_hint().cloned()), None);
}

#[gpui::test]
fn a_drag_onto_the_top_half_inserts_above(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (charlie, from) = h.row(Pane::Sources, "charlie");
    let (delta, bounds) = h.row(Pane::Plan, "delta");
    h.drag(
        from.center(),
        point(bounds.center().x, bounds.top() + px(4.)),
    );
    assert_eq!(
        h.core.take_events(),
        [drop_event(
            vec![charlie],
            DropAt::Row {
                row: delta,
                edge: Edge::Top
            }
        )]
    );
    assert_eq!(today(&h.core.vm()), ["charlie", "delta"]);
}

#[gpui::test]
fn a_drag_within_a_list_reorders(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (alpha, from) = h.row(Pane::Sources, "alpha");
    let (bravo, bounds) = h.row(Pane::Sources, "bravo");
    let at = DropAt::Row {
        row: bravo,
        edge: Edge::Bottom,
    };
    let hint = h.drag(
        from.center(),
        point(bounds.center().x, bounds.bottom() - px(4.)),
    );
    assert_eq!(hint.as_ref(), Some(&at));
    assert_eq!(h.core.take_events(), [drop_event(vec![alpha], at)]);
    assert_eq!(inbox(&h.core.vm()), ["bravo", "alpha", "charlie", "delta"]);
}

#[gpui::test]
fn a_drop_below_the_rows_appends(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (bravo, from) = h.row(Pane::Sources, "bravo");
    let (list, body) = h.today_list();
    let (_, delta) = h.row(Pane::Plan, "delta");
    // Below delta, inside the column's body.
    let to = point(body.center().x, delta.bottom() + px(6.));
    assert!(body.contains(&to), "{body:?} {to:?}");
    h.drag(from.center(), to);
    assert_eq!(
        h.core.take_events(),
        [drop_event(
            vec![bravo],
            DropAt::List {
                list,
                edge: Edge::Bottom
            }
        )]
    );
    assert_eq!(today(&h.core.vm()), ["delta", "bravo"]);
}

#[gpui::test]
fn a_drop_outside_the_lists_or_a_plain_click_is_no_drag(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, Config::default());
    let (alpha, from) = h.row(Pane::Sources, "alpha");
    let bar = h.view.read_with(&h.cx, |v, _| v.layout());
    let bar = bar.button("quick-add").expect("the bar's button").center();
    h.drag(from.center(), bar);
    assert!(h.core.take_events().is_empty());
    assert_eq!(inbox(&h.core.vm()), ["alpha", "bravo", "charlie", "delta"]);

    // Press and release without moving past the drag threshold: a click.
    let none = Modifiers::none();
    let at = from.center();
    h.cx.simulate_mouse_down(at, MouseButton::Left, none);
    h.cx.simulate_mouse_move(at + point(px(1.), px(0.)), MouseButton::Left, none);
    h.cx.simulate_mouse_up(at + point(px(1.), px(0.)), MouseButton::Left, none);
    h.settle();
    assert_eq!(
        h.core.take_events(),
        [format!(
            "{:?}",
            Event::Pointer(PointerEvent::Click {
                row: alpha,
                modifiers: Default::default()
            })
        )]
    );
}
