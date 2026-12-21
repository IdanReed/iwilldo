//! A view in front of no core: it draws a fixed view model (a
//! `fixtures/viewmodels` file), as `--fixture` does, and records what the
//! user's gestures would have sent.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use futures::channel::mpsc::{self, UnboundedSender};
use gpui::{Entity, TestAppContext, VisualTestContext};
use iwilldo_config::Config;
use iwilldo_core::{Event, ViewModel};
use iwilldo_desktop::{CoreLink, Layout, MainView, ShellMsg, keymap};

#[derive(Default)]
pub struct Sink {
    pub events: RefCell<Vec<Event>>,
}

impl CoreLink for Sink {
    fn send(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }
}

pub struct FixtureView {
    pub view: Entity<MainView>,
    pub cx: VisualTestContext,
    pub sink: Rc<Sink>,
    pub tx: UnboundedSender<ShellMsg>,
}

/// `fixtures/viewmodels`.
pub fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/viewmodels")
}

/// Every fixture: `(name, view model)`, sorted by name.
pub fn all() -> Vec<(String, ViewModel)> {
    let mut out: Vec<(String, ViewModel)> = std::fs::read_dir(dir())
        .expect("fixtures/viewmodels")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let vm = iwilldo_desktop::load_fixture(&p, None).expect("a view model");
            (name, vm)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn load(name: &str) -> ViewModel {
    iwilldo_desktop::load_fixture(&dir().join(format!("{name}.json")), None).expect("a fixture")
}

impl FixtureView {
    pub fn open(cx: &mut TestAppContext, vm: ViewModel) -> FixtureView {
        let (tx, rx) = mpsc::unbounded();
        let sink = Rc::new(Sink::default());
        let link: Rc<dyn CoreLink> = Rc::clone(&sink) as Rc<dyn CoreLink>;
        cx.update(|cx| {
            gpui_component::init(cx);
            keymap::bind(&Config::default().keymap, cx);
        });
        let window = cx.add_window(move |window, cx| {
            MainView::new(link, rx, Config::default(), Vec::new(), window, cx)
        });
        let view = window.root(cx).unwrap();
        let mut f = FixtureView {
            view,
            cx: VisualTestContext::from_window(window.into(), cx),
            sink,
            tx,
        };
        f.show(vm);
        f
    }

    /// Shows `vm` as fixture mode does (nothing carried over).
    pub fn show(&mut self, vm: ViewModel) {
        self.view.update_in(&mut self.cx, |v, window, cx| {
            v.forget();
            v.set_view(vm, window, cx);
            cx.notify();
        });
        self.settle();
        self.sink.events.borrow_mut().clear();
    }

    pub fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    pub fn layout(&mut self) -> Layout {
        self.view.read_with(&self.cx, |v, _| v.layout())
    }

    pub fn events(&self) -> Vec<String> {
        std::mem::take(&mut *self.sink.events.borrow_mut())
            .iter()
            .map(|e| format!("{e:?}"))
            .collect()
    }

    pub fn click_button(&mut self, name: &str) {
        let layout = self.layout();
        let at = layout
            .button(name)
            .unwrap_or_else(|| panic!("no button {name}:\n{}", layout.describe()))
            .center();
        self.cx.simulate_click(at, gpui::Modifiers::none());
        self.settle();
    }

    pub fn clipboard(&mut self) -> Option<String> {
        self.cx
            .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
    }
}
