//! `iwilldo-desktop`: the gpui shell (M2 minimal; M3 C2 builds the full
//! GUI).
//!
//! The view ([`view::MainView`]) renders the core's view model and reports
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
use iwilldo_core::{ViewModel, event::PlatformKind};
use iwilldo_runtime::{Options, Profile, Runtime};

pub use iwilldo_runtime::loading_view as loading;
pub use view::{CoreLink, DraggedRows, Layout, LineMode, MainView, Pane};

/// The Wayland app id / X11 class.
pub const APP_ID: &str = "com.idanreed.iwilldo";

/// Everything the app needs, resolved from the command line.
pub struct Launch {
    pub profile: Profile,
    pub config: iwilldo_config::Config,
    pub notices: Vec<String>,
    /// Written (with the painted layout) once the loaded panes are on
    /// screen.
    pub ready_file: Option<PathBuf>,
}

/// Runs the app until its window closes.
///
/// # Errors
/// If the runtime can't start.
pub fn run(launch: Launch) -> Result<(), String> {
    let (tx, rx) = mpsc::unbounded::<ViewModel>();
    let runtime = Runtime::start(
        Options::new(launch.profile, PlatformKind::Desktop),
        move |vm| {
            let _ = tx.unbounded_send(vm);
        },
    )
    .map_err(|e| e.to_string())?;
    let mut notices = launch.notices;
    if let Some(e) = runtime.replica_error() {
        notices.push(format!("replica: {e}"));
    }
    if let Some(degraded) = runtime.watcher_degraded() {
        notices.push(degraded.to_owned());
    }
    runtime.start_core();
    let runtime = Rc::new(runtime);
    let link: Rc<dyn CoreLink> = Rc::clone(&runtime) as Rc<dyn CoreLink>;
    let config = launch.config;
    let ready_file = launch.ready_file;

    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            notices.extend(keymap::bind(&config.keymap, cx));
            let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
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
                let view = cx.new(|cx| {
                    let mut view = MainView::new(link, rx, config, notices, window, cx);
                    if let Some(path) = ready_file {
                        view.report_ready_to(path);
                    }
                    view
                });
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    // The window is gone; let the runtime finish its writes.
    runtime.flush_store();
    Ok(())
}
