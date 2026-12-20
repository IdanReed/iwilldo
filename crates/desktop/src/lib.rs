//! `iwilldo-desktop`: the gpui shell.
//!
//! The view ([`view::TasksView`]) renders the core's view model and reports
//! gestures; [`keymap`] binds `iwilldo-config`'s keymap to core commands;
//! the runtime (`iwilldo-runtime`) runs the core and performs its effects.

pub mod keymap;
pub mod view;

use std::{path::PathBuf, rc::Rc};

use futures::channel::mpsc;
use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;
use iwilldo_runtime::Runtime;

pub use view::{CoreLink, DraggedTask, TasksView};

/// The Wayland app id / X11 class.
pub const APP_ID: &str = "com.idanreed.iwilldo";

/// Everything the app needs, resolved from the command line.
pub struct Launch {
    pub replica: PathBuf,
    pub keymap: iwilldo_config::Keymap,
    pub notices: Vec<String>,
    /// Written once the window has presented its second frame.
    pub ready_file: Option<PathBuf>,
}

/// Runs the app until its window closes.
///
/// # Errors
/// If the runtime can't start (the replica can't be opened).
pub fn run(launch: Launch) -> Result<(), String> {
    let (tx, rx) = mpsc::unbounded();
    let runtime = Runtime::start(&launch.replica, move |vm| {
        let _ = tx.unbounded_send(vm);
    })
    .map_err(|e| e.to_string())?;
    let mut notices = launch.notices;
    if let Some(degraded) = runtime.watcher_degraded() {
        notices.push(degraded.to_owned());
    }
    runtime.start_core();
    let runtime = Rc::new(runtime);
    let link: Rc<dyn CoreLink> = Rc::clone(&runtime) as Rc<dyn CoreLink>;
    let keymap = launch.keymap;
    let ready_file = launch.ready_file;

    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            notices.extend(keymap::bind(&keymap, cx));
            let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("IWillDo".into()),
                    ..Default::default()
                }),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                if let Some(path) = ready_file {
                    // Callbacks run before presentation: the second frame
                    // means the first one is on screen.
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |_, _| {
                            let _ = std::fs::write(&path, b"ready\n");
                        });
                    });
                }
                let view = cx.new(|cx| TasksView::new(link, rx, notices, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    // The window is gone; let the runtime finish its writes.
    runtime.flush();
    Ok(())
}
