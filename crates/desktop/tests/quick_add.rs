//! The quick-add popup (`--quick-add`) in front of a capture-only core on a
//! real replica: typing previews (`DialogEvent::Filter`), Enter captures
//! (`EditEvent::Submit`) and the core's `Platform::CloseWindow` closes the
//! window; Escape closes it without a capture. The `capture__` fixtures
//! render in it.

mod support;

use std::{cell::RefCell, rc::Rc};

use futures::channel::mpsc;
use gpui::{Entity, TestAppContext, VisualTestContext};
use iwilldo_config::Config;
use iwilldo_core::{
    Event,
    event::{DialogEvent, EditEvent},
    view_model::DialogVm,
};
use iwilldo_desktop::{CoreLink, GuiShell, QuickAddView, ShellMsg, keymap};
use iwilldo_runtime::InlineRuntime;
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
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    seed::write_replica(&replica, false);
    let (tx, messages) = mpsc::unbounded();
    let mut options = support::options(&replica, false);
    options.capture_only = true;
    let mut runtime = InlineRuntime::open(&options, GuiShell::new(tx));
    runtime.start_core();
    let core = Rc::new(Recorder {
        events: RefCell::default(),
        core: RefCell::new(runtime),
    });
    cx.update(|cx| {
        gpui_component::init(cx);
        keymap::bind(&Config::default().keymap, cx);
    });
    let link: Rc<dyn CoreLink> = Rc::clone(&core) as Rc<dyn CoreLink>;
    let window = cx.add_window(move |window, cx| {
        QuickAddView::new(link, messages, Config::default(), window, cx)
    });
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
