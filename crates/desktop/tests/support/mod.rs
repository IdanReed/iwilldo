//! The harness of the GUI's interaction suites: the real `MainView` on
//! gpui's `test-support` platform, in front of the real core on a real
//! `DeviceStore` replica (`InlineRuntime`, on the test thread: gpui's test
//! scheduler rejects wakes from other threads).
//!
//! The replica holds the core's standard week (the same world as
//! `fixtures/viewmodels/`): the inbox, a folder with two projects, a nested
//! project; overdue, scheduled, stashed, done and recurring tasks, a
//! checklist, a trashed task; in the shared space, a partner. The clock is
//! noon UTC on Wednesday 16 Dec 2026.
//!
//! Every event the view sends is recorded, so tests assert both what the
//! view reported and what the core then decided.

#![allow(dead_code)]

pub mod fixture;
pub mod seed;

use std::{cell::RefCell, path::Path, rc::Rc};

use futures::channel::mpsc;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    event::{DropAt, PlanMode, PlatformKind, RowRef},
    view_model::{ListVm, RowKind, RowVm},
};
use iwilldo_desktop::{CoreLink, GuiShell, Layout, MainView, Pane, keymap, layout::ListBox};
use iwilldo_runtime::{Clock, InlineRuntime, ManualClock, Options, Profile, SessionStorage};

pub use seed::Week;

/// The core behind the view, recording every event the view sends.
pub struct Recorder {
    pub events: RefCell<Vec<Event>>,
    pub core: RefCell<InlineRuntime>,
}

impl CoreLink for Recorder {
    fn send(&self, event: Event) {
        self.events.borrow_mut().push(clone_event(&event));
        self.core.borrow_mut().send(event);
    }
}

/// `Event` isn't `Clone`; every shell-visible variant round-trips through
/// serde.
fn clone_event(event: &Event) -> Event {
    serde_json::from_value(serde_json::to_value(event).expect("serialisable"))
        .expect("deserialisable")
}

pub fn options(replica: &Path, debug: bool) -> Options {
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Desktop);
    options.auth.storage = SessionStorage::memory(None);
    options.clock = Clock::Manual(ManualClock::new(seed::noon_today(), 0));
    options.debug = debug;
    options
}

pub struct Harness {
    pub view: Entity<MainView>,
    pub cx: VisualTestContext,
    pub core: Rc<Recorder>,
    pub week: Week,
    pub replica: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// How to open the harness.
#[derive(Default)]
pub struct Open {
    pub shared: bool,
    pub config: Config,
    pub debug: bool,
}

impl Harness {
    /// The local space ("Personal"), default keymap.
    pub fn local(cx: &mut TestAppContext) -> Harness {
        Harness::open(cx, Open::default())
    }

    /// The shared space ("Home": the user and a partner).
    pub fn shared(cx: &mut TestAppContext) -> Harness {
        Harness::open(
            cx,
            Open {
                shared: true,
                ..Open::default()
            },
        )
    }

    /// The local space with the plan showing `mode` (`[layout] plan`).
    pub fn plan(cx: &mut TestAppContext, mode: PlanMode) -> Harness {
        Harness::plan_in(cx, mode, false)
    }

    pub fn shared_plan(cx: &mut TestAppContext, mode: PlanMode) -> Harness {
        Harness::plan_in(cx, mode, true)
    }

    fn plan_in(cx: &mut TestAppContext, mode: PlanMode, shared: bool) -> Harness {
        let mut open = Open {
            shared,
            ..Open::default()
        };
        open.config.layout.plan = Some(mode);
        let h = Harness::open(cx, open);
        assert_eq!(h.vm().plan.mode, mode);
        h
    }

    pub fn open(cx: &mut TestAppContext, open: Open) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("replica.db");
        let week = seed::write_replica(&replica, open.shared);
        let (tx, messages) = mpsc::unbounded();
        let mut runtime = InlineRuntime::open(&options(&replica, open.debug), GuiShell::new(tx));
        runtime.start_core();
        let core = Rc::new(Recorder {
            events: RefCell::default(),
            core: RefCell::new(runtime),
        });
        let keymap = open.config.keymap.clone();
        cx.update(|cx| {
            gpui_component::init(cx);
            assert_eq!(keymap::bind(&keymap, cx), Vec::<String>::new());
        });
        let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
        let config = open.config;
        let window = cx.add_window(move |window, cx| {
            MainView::new(link, messages, config, Vec::new(), window, cx)
        });
        let view = window.root(cx).unwrap();
        let mut h = Harness {
            view,
            cx: VisualTestContext::from_window(window.into(), cx),
            core,
            week,
            replica,
            _dir: dir,
        };
        h.settle();
        // Opening sends the window's activation and the system theme.
        h.take_events();
        h
    }

    /// Lets the view take the newest view model, and paints.
    pub fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
        // The test platform has no frame loop: deliver the after-paint
        // callbacks (bringing the focus into view) and paint again.
        let ran = self.cx.update(|window, cx| window.simulate_next_frame(cx));
        if ran > 0 {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    /// The core's view model now.
    pub fn vm(&self) -> ViewModel {
        self.core.core.borrow().view()
    }

    /// The view model the view last drew.
    pub fn view_vm(&mut self) -> ViewModel {
        self.view.read_with(&self.cx, |v, _| v.view_model().clone())
    }

    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.core.events.borrow_mut())
    }

    /// The events since the last call, as `Debug` strings.
    pub fn events(&self) -> Vec<String> {
        self.take_events()
            .iter()
            .map(|e| format!("{e:?}"))
            .collect()
    }

    pub fn layout(&mut self) -> Layout {
        self.view.read_with(&self.cx, |v, _| v.layout())
    }

    pub fn row(&mut self, pane: Pane, title: &str) -> (RowRef, Bounds<Pixels>) {
        let layout = self.layout();
        let row = layout
            .row(pane, title)
            .unwrap_or_else(|| panic!("{title} isn't painted in {pane:?}:\n{}", layout.describe()));
        (row.row.clone(), row.bounds)
    }

    /// The painted list `list` in `pane`.
    pub fn list(&mut self, pane: Pane, list: &iwilldo_core::event::ListRef) -> ListBox {
        let layout = self.layout();
        layout
            .list(pane, list)
            .cloned()
            .unwrap_or_else(|| panic!("{list:?} isn't painted in {pane:?}:\n{}", layout.describe()))
    }

    /// A plan day's painted column.
    pub fn day_column(&mut self, offset: i32) -> ListBox {
        let date = seed::date(offset);
        self.list(Pane::Plan, &iwilldo_core::event::ListRef::Day { date })
    }

    pub fn has_row(&mut self, pane: Pane, title: &str) -> bool {
        self.layout().row(pane, title).is_some()
    }

    pub fn toggle(&mut self, pane: Pane, title: &str) -> Bounds<Pixels> {
        let layout = self.layout();
        layout
            .row(pane, title)
            .and_then(|r| r.toggle)
            .unwrap_or_else(|| panic!("{title} has no checkbox in {pane:?}"))
    }

    pub fn chevron(&mut self, title: &str) -> Bounds<Pixels> {
        let layout = self.layout();
        layout
            .row(Pane::Sources, title)
            .and_then(|r| r.chevron)
            .unwrap_or_else(|| panic!("{title} has no chevron"))
    }

    pub fn button(&mut self, name: &str) -> Bounds<Pixels> {
        let layout = self.layout();
        layout
            .button(name)
            .unwrap_or_else(|| panic!("no button {name}:\n{}", layout.describe()))
    }

    pub fn has_button(&mut self, name: &str) -> bool {
        self.layout().button(name).is_some()
    }

    pub fn input(&mut self, name: &str) -> Bounds<Pixels> {
        let layout = self.layout();
        layout
            .input(name)
            .unwrap_or_else(|| panic!("no field {name}:\n{}", layout.describe()))
    }

    pub fn click(&mut self, at: Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    pub fn click_with(&mut self, at: Point<Pixels>, modifiers: Modifiers) {
        self.cx.simulate_click(at, modifiers);
        self.settle();
    }

    pub fn double_click(&mut self, at: Point<Pixels>) {
        let none = Modifiers::none();
        self.cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: none,
            click_count: 1,
            first_mouse: false,
        });
        self.cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: none,
            click_count: 1,
        });
        self.cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: none,
            click_count: 2,
            first_mouse: false,
        });
        self.cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: none,
            click_count: 2,
        });
        self.settle();
    }

    /// A right-button press and release at `at`.
    pub fn right_click(&mut self, at: Point<Pixels>) {
        let none = Modifiers::none();
        self.cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Right,
            modifiers: none,
            click_count: 1,
            first_mouse: false,
        });
        self.cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Right,
            modifiers: none,
            click_count: 1,
        });
        self.settle();
    }

    pub fn right_click_row(&mut self, pane: Pane, title: &str) {
        let (_, bounds) = self.row(pane, title);
        self.right_click(bounds.center());
    }

    pub fn click_button(&mut self, name: &str) {
        let at = self.button(name).center();
        self.click(at);
    }

    pub fn click_row(&mut self, pane: Pane, title: &str) {
        let (_, bounds) = self.row(pane, title);
        self.click(bounds.center());
    }

    pub fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.settle();
    }

    /// A mouse drag: press at `from`, move in steps to `to`, release
    /// there. Returns the drop hint seen just before the release.
    pub fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> Option<DropAt> {
        self.drag_with(from, to, |_| {})
    }

    /// A drag that runs `hovering` (with the harness) just before the
    /// release.
    pub fn drag_with(
        &mut self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        hovering: impl FnOnce(&mut Harness),
    ) -> Option<DropAt> {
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
        hovering(self);
        self.cx.simulate_mouse_up(to, MouseButton::Left, none);
        self.settle();
        hint
    }

    /// The text line's text.
    pub fn line_text(&mut self) -> String {
        self.view
            .read_with(&self.cx, |v, cx| v.input().read(cx).value().to_string())
    }

    pub fn clipboard(&mut self) -> Option<String> {
        self.cx
            .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
    }
}

// ───────────────────────────── view-model queries ─────────────────────────────

pub fn titles(rows: &[RowVm]) -> Vec<String> {
    rows.iter()
        .filter(|r| matches!(r.kind, RowKind::Task | RowKind::Template))
        .map(|r| r.title.clone())
        .collect()
}

/// A plan day's todo titles.
pub fn day(vm: &ViewModel, date: &str) -> Vec<String> {
    vm.plan
        .days
        .iter()
        .filter(|d| d.date == date)
        .flat_map(|d| titles(&d.list.rows))
        .collect()
}

/// The left side's list titled `title` (a section, "Stash").
pub fn source_list<'a>(vm: &'a ViewModel, title: &str) -> Option<&'a ListVm> {
    vm.sources
        .lists
        .iter()
        .chain(&vm.sources.stash)
        .find(|l| l.title == title)
}

pub fn source_titles(vm: &ViewModel, title: &str) -> Vec<String> {
    source_list(vm, title)
        .map(|l| titles(&l.rows))
        .unwrap_or_default()
}

/// Every row the view model shows, in every list.
pub fn all_rows(vm: &ViewModel) -> Vec<&RowVm> {
    let mut rows: Vec<&RowVm> = Vec::new();
    for l in vm
        .sources
        .lists
        .iter()
        .chain(&vm.sources.stash)
        .chain(&vm.plan.overdue)
        .chain(vm.plan.days.iter().map(|d| &d.list))
        .chain(vm.detail.iter().map(|d| &d.checklist))
    {
        rows.extend(l.rows.iter().chain(&l.done));
    }
    rows
}

pub fn focused(vm: &ViewModel) -> Option<String> {
    all_rows(vm)
        .into_iter()
        .find(|r| r.focused)
        .map(|r| r.title.clone())
}

pub fn selected(vm: &ViewModel) -> Vec<String> {
    let mut out: Vec<String> = all_rows(vm)
        .into_iter()
        .filter(|r| r.selected)
        .map(|r| r.title.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn is_done(vm: &ViewModel, title: &str) -> bool {
    all_rows(vm).iter().any(|r| r.title == title && r.done)
}

pub fn debug(event: Event) -> String {
    format!("{event:?}")
}

/// Bounds `a` lies wholly left of `b`.
pub fn left_of(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.right() <= b.left()
}

pub fn above(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.bottom() <= b.top()
}

/// The lower part of a row: a drop there lands after it.
pub fn lower(b: Bounds<Pixels>) -> Point<Pixels> {
    point(b.center().x, b.bottom() - px(4.))
}

/// The upper part of a row: a drop there lands before it.
pub fn upper(b: Bounds<Pixels>) -> Point<Pixels> {
    point(b.center().x, b.top() + px(4.))
}
