//! Headless interaction tests of the real `TasksView` on gpui's
//! `test-support` platform: real keystrokes, text input, IME composition and
//! mouse drags go through gpui's event dispatch, and the core (on a real
//! rusqlite replica) decides what they mean. Each test asserts the exact
//! events the view sent and the core state that resulted.
//!
//! The core runs on the test thread (`InlineRuntime`): gpui's test scheduler
//! rejects wakes from other threads.

use std::{cell::RefCell, rc::Rc};

use futures::channel::mpsc;
use gpui::{
    Bounds, Entity, EntityInputHandler, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use iwilldo_config::Keymap;
use iwilldo_desktop::{CoreLink, TasksView, keymap};
use iwilldo_runtime::InlineRuntime;
use iwilldo_spike_core::{Event, ListId, ViewModel};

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

impl Recorder {
    fn take_events(&self) -> Vec<String> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn titles(&self, list: ListId) -> Vec<String> {
        titles(&self.core.borrow().view(), list)
    }

    fn focused(&self) -> Option<String> {
        self.core
            .borrow()
            .view()
            .lists
            .iter()
            .flat_map(|l| &l.tasks)
            .find(|t| t.focused)
            .map(|t| t.title.clone())
    }

    fn done(&self, title: &str) -> bool {
        self.core
            .borrow()
            .view()
            .lists
            .iter()
            .flat_map(|l| &l.tasks)
            .find(|t| t.title == title)
            .is_some_and(|t| t.done)
    }
}

fn titles(vm: &ViewModel, list: ListId) -> Vec<String> {
    vm.lists
        .iter()
        .find(|l| l.id == list)
        .map(|l| l.tasks.iter().map(|t| t.title.clone()).collect())
        .unwrap_or_default()
}

struct Harness {
    view: Entity<TasksView>,
    cx: VisualTestContext,
    core: Rc<Recorder>,
    _dir: tempfile::TempDir,
}

/// Opens the view on a fresh replica seeded with `seed`, with `keymap`
/// bound as the app binds it.
fn open(cx: &mut TestAppContext, seed: &[(ListId, &str)], keymap: &Keymap) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::unbounded();
    let mut runtime = InlineRuntime::open(&dir.path().join("replica.db"), move |vm| {
        let _ = tx.unbounded_send(vm);
    })
    .unwrap();
    runtime.send(Event::Start { node: 1 });
    for (list, title) in seed {
        runtime.send(Event::Add {
            list: *list,
            title: (*title).to_owned(),
        });
    }
    // Seeding focuses the last added task; start with no focus instead by
    // reopening on the same file.
    drop(runtime);
    let (tx, views) = mpsc::unbounded();
    let mut runtime = InlineRuntime::open(&dir.path().join("replica.db"), move |vm| {
        let _ = tx.unbounded_send(vm);
    })
    .unwrap();
    runtime.send(Event::Start { node: 2 });
    drop(rx);

    let core = Rc::new(Recorder {
        events: RefCell::default(),
        core: RefCell::new(runtime),
    });
    cx.update(|cx| {
        gpui_component::init(cx);
        assert_eq!(keymap::bind(keymap, cx), Vec::<String>::new());
    });
    let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
    let window =
        cx.add_window(move |window, cx| TasksView::new(link, views, Vec::new(), window, cx));
    let view = window.root(cx).unwrap();
    let mut h = Harness {
        view,
        cx: VisualTestContext::from_window(window.into(), cx),
        core,
        _dir: dir,
    };
    h.settle();
    h
}

impl Harness {
    /// Lets the view take the newest view model, and paints.
    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn view_titles(&mut self, list: ListId) -> Vec<String> {
        self.view
            .read_with(&self.cx, |v, _| titles(v.view_model(), list))
    }

    fn row(&mut self, list: ListId, index: usize) -> Bounds<Pixels> {
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        layout.rows[&list][index]
    }

    fn list_body(&mut self, list: ListId) -> Bounds<Pixels> {
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        layout.lists[&list]
    }

    fn toggle(&mut self, list: ListId, index: usize) -> Bounds<Pixels> {
        let layout = self.view.read_with(&self.cx, |v, _| v.layout());
        layout.toggles[&list][index]
    }

    fn input_bounds(&mut self) -> Bounds<Pixels> {
        self.view.read_with(&self.cx, |v, _| v.layout()).input
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    /// A mouse drag: press at `from`, move in steps to `to`, release there.
    /// Returns the drop hint seen just before the release.
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> Option<(ListId, usize)> {
        let none = Modifiers::none();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        const STEPS: i32 = 8;
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            self.cx.simulate_mouse_move(p, MouseButton::Left, none);
        }
        self.settle();
        let hint = self.view.read_with(&self.cx, |v, _| v.drop_hint());
        self.cx.simulate_mouse_up(to, MouseButton::Left, none);
        self.settle();
        hint
    }
}

const SEED: [(ListId, &str); 4] = [
    (ListId::Inbox, "alpha"),
    (ListId::Inbox, "bravo"),
    (ListId::Inbox, "charlie"),
    (ListId::Today, "delta"),
];

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[gpui::test]
fn renders_both_lists_from_the_core(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    assert_eq!(h.view_titles(ListId::Inbox), ["alpha", "bravo", "charlie"]);
    assert_eq!(h.view_titles(ListId::Today), ["delta"]);
    // Side by side, rows top to bottom.
    let (inbox, today) = (h.list_body(ListId::Inbox), h.list_body(ListId::Today));
    assert!(inbox.right() <= today.left(), "{inbox:?} {today:?}");
    assert!(h.row(ListId::Inbox, 0).bottom() <= h.row(ListId::Inbox, 1).top());
    assert!(h.core.take_events().is_empty());
}

#[gpui::test]
fn keymap_bindings_drive_core_commands(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    assert_eq!(h.core.focused(), None);

    h.cx.simulate_keystrokes("j");
    assert_eq!(h.core.focused().as_deref(), Some("alpha"));
    h.cx.simulate_keystrokes("ctrl-j");
    assert_eq!(h.core.titles(ListId::Inbox), ["bravo", "alpha", "charlie"]);
    h.cx.simulate_keystrokes("space");
    assert!(h.core.done("alpha"));
    h.cx.simulate_keystrokes("l");
    assert_eq!(h.core.focused().as_deref(), Some("delta"));
    h.cx.simulate_keystrokes("ctrl-h");
    assert_eq!(
        h.core.titles(ListId::Inbox),
        ["bravo", "alpha", "charlie", "delta"]
    );
    assert!(h.core.titles(ListId::Today).is_empty());
    // k focuses charlie (above delta); ctrl-k moves it above alpha.
    h.cx.simulate_keystrokes("k ctrl-k");
    assert_eq!(h.core.focused().as_deref(), Some("charlie"));
    assert_eq!(
        h.core.titles(ListId::Inbox),
        ["bravo", "charlie", "alpha", "delta"]
    );

    assert_eq!(
        h.core.take_events(),
        strings(&[
            "Command { command: FocusNext }",
            "Command { command: MoveDown }",
            "Command { command: ToggleDone }",
            "Command { command: FocusOtherList }",
            "Command { command: MoveToOtherList }",
            "Command { command: FocusPrev }",
            "Command { command: MoveUp }",
        ])
    );
    // And the view shows what the core decided.
    h.settle();
    assert_eq!(
        h.view_titles(ListId::Inbox),
        ["bravo", "charlie", "alpha", "delta"]
    );
}

#[gpui::test]
fn the_config_keymap_is_what_gets_bound(cx: &mut TestAppContext) {
    let loaded = iwilldo_config::parse("[keymap]\nx = \"toggle_done\"\nspace = \"none\"\n");
    assert_eq!(loaded.issues, []);
    let mut h = open(cx, &SEED, &loaded.config.keymap);
    h.cx.simulate_keystrokes("j space");
    assert!(!h.core.done("alpha"), "space was unbound");
    h.cx.simulate_keystrokes("x");
    assert!(h.core.done("alpha"));
    assert_eq!(
        h.core.take_events(),
        strings(&[
            "Command { command: FocusNext }",
            "Command { command: ToggleDone }",
        ])
    );
}

#[gpui::test]
fn typing_in_the_input_adds_to_inbox(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let input = h.input_bounds();
    h.click(input.center());
    // "milk" contains l and k: in the input they are text, not commands.
    h.cx.simulate_input("Buy milk");
    let events = h.core.take_events();
    assert!(events.is_empty(), "{events:?}");
    let typed = h
        .view
        .read_with(&h.cx, |v, cx| v.input().read(cx).value().to_string());
    assert_eq!(typed, "Buy milk");

    h.cx.simulate_keystrokes("enter");
    assert_eq!(
        h.core.take_events(),
        strings(&["Add { list: Inbox, title: \"Buy milk\" }"])
    );
    assert_eq!(
        h.core.titles(ListId::Inbox),
        ["alpha", "bravo", "charlie", "Buy milk"]
    );
    h.settle();
    assert_eq!(h.view_titles(ListId::Inbox).last().unwrap(), "Buy milk");
    let cleared = h
        .view
        .read_with(&h.cx, |v, cx| v.input().read(cx).value().to_string());
    assert_eq!(cleared, "");
}

#[gpui::test]
fn ime_composition_commits_before_adding(cx: &mut TestAppContext) {
    // The platform IME path (text-input-v3 / XIM → PlatformInputHandler)
    // ends in these EntityInputHandler calls on the focused input.
    let mut h = open(cx, &[], &Keymap::default());
    let input_bounds = h.input_bounds();
    h.click(input_bounds.center());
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
    assert!(h.core.take_events().is_empty());

    h.cx.simulate_keystrokes("enter");
    assert_eq!(
        h.core.take_events(),
        strings(&["Add { list: Inbox, title: \"日本\" }"])
    );
    assert_eq!(h.core.titles(ListId::Inbox), ["日本"]);
}

#[gpui::test]
fn clicks_focus_rows_and_toggles_toggle(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let bravo = h.row(ListId::Inbox, 1);
    h.click(bravo.center());
    assert_eq!(h.core.focused().as_deref(), Some("bravo"));
    let toggle = h.toggle(ListId::Today, 0);
    h.click(toggle.center());
    assert!(h.core.done("delta"));
    // The toggle doesn't also focus its row.
    assert_eq!(h.core.focused().as_deref(), Some("bravo"));
    let events = h.core.take_events();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events[0].starts_with("Focus { id: "), "{events:?}");
    assert!(events[1].starts_with("Toggle { id: "), "{events:?}");
    // Keys work after a click focused the lists.
    h.cx.simulate_keystrokes("j");
    assert_eq!(h.core.focused().as_deref(), Some("charlie"));
}

#[gpui::test]
fn a_drag_between_lists_is_one_gesture_event(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let from = h.row(ListId::Inbox, 0).center();
    // The lower half of Today's first row: drop below it.
    let delta = h.row(ListId::Today, 0);
    let to = point(delta.center().x, delta.bottom() - px(4.));

    let hint = h.drag(from, to);
    assert_eq!(
        hint,
        Some((ListId::Today, 1)),
        "drop indicator while hovering"
    );
    assert_eq!(
        h.core.take_events(),
        strings(&["Drag { from: Inbox, from_index: 0, to: Today, to_index: 1 }"])
    );
    assert_eq!(h.core.titles(ListId::Inbox), ["bravo", "charlie"]);
    assert_eq!(h.core.titles(ListId::Today), ["delta", "alpha"]);
    assert_eq!(h.view_titles(ListId::Today), ["delta", "alpha"]);
    assert_eq!(h.view.read_with(&h.cx, |v, _| v.drop_hint()), None);
}

#[gpui::test]
fn a_drag_onto_the_top_half_inserts_above(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let from = h.row(ListId::Inbox, 2).center();
    let delta = h.row(ListId::Today, 0);
    let to = point(delta.center().x, delta.top() + px(4.));
    h.drag(from, to);
    assert_eq!(
        h.core.take_events(),
        strings(&["Drag { from: Inbox, from_index: 2, to: Today, to_index: 0 }"])
    );
    assert_eq!(h.core.titles(ListId::Today), ["charlie", "delta"]);
}

#[gpui::test]
fn a_drag_within_a_list_reorders(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let from = h.row(ListId::Inbox, 0).center();
    let bravo = h.row(ListId::Inbox, 1);
    let to = point(bravo.center().x, bravo.bottom() - px(4.));
    let hint = h.drag(from, to);
    assert_eq!(hint, Some((ListId::Inbox, 2)));
    // The index counts the list as displayed before the drag; the core
    // accounts for the dragged row itself.
    assert_eq!(
        h.core.take_events(),
        strings(&["Drag { from: Inbox, from_index: 0, to: Inbox, to_index: 2 }"])
    );
    assert_eq!(h.core.titles(ListId::Inbox), ["bravo", "alpha", "charlie"]);
}

#[gpui::test]
fn a_drop_below_the_rows_appends(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let from = h.row(ListId::Inbox, 1).center();
    let body = h.list_body(ListId::Today);
    let to = point(body.center().x, body.bottom() - px(10.));
    h.drag(from, to);
    assert_eq!(
        h.core.take_events(),
        strings(&["Drag { from: Inbox, from_index: 1, to: Today, to_index: 1 }"])
    );
    assert_eq!(h.core.titles(ListId::Today), ["delta", "bravo"]);
}

#[gpui::test]
fn a_drop_outside_the_lists_or_a_plain_click_is_no_drag(cx: &mut TestAppContext) {
    let mut h = open(cx, &SEED, &Keymap::default());
    let from = h.row(ListId::Inbox, 0).center();
    let input = h.input_bounds().center();
    h.drag(from, input);
    assert!(h.core.take_events().is_empty());
    assert_eq!(h.core.titles(ListId::Inbox), ["alpha", "bravo", "charlie"]);

    // Press and release without moving past the drag threshold: a click.
    let none = Modifiers::none();
    h.cx.simulate_mouse_down(from, MouseButton::Left, none);
    h.cx.simulate_mouse_move(from + point(px(1.), px(0.)), MouseButton::Left, none);
    h.cx.simulate_mouse_up(from + point(px(1.), px(0.)), MouseButton::Left, none);
    h.settle();
    let events = h.core.take_events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].starts_with("Focus { id: "), "{events:?}");
}
