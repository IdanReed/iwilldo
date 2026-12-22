//! `iwilldo-desktop`: the gpui shell (PLAN §5, the GUI column).
//!
//! The main view ([`view::MainView`]) renders the core's view model and
//! reports gestures; the quick-add popup ([`quick_add::QuickAddView`]) is a
//! capture-only window; [`keymap`] binds `iwilldo-config`'s keymap to core
//! commands; the runtime (`iwilldo-runtime`) runs the core and performs its
//! effects. `--fixture` renders fixed view models without a core, for the
//! screenshot goldens. The guide is `docs/desktop.md`.

pub mod dates;
pub mod icons;
pub mod keymap;
pub mod layout;
pub mod markdown;
pub mod quick_add;
pub mod startup;
pub mod theme;
pub mod view;

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use futures::channel::mpsc;
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Render, Task, TitlebarOptions,
    Window, WindowBounds, WindowKind, WindowOptions, px, size,
};
use gpui_component::Root;
use iwilldo_core::{ViewModel, event::PlatformKind};
use iwilldo_runtime::{Options, Profile, Runtime};

pub use iwilldo_runtime::loading_view as loading;
pub use layout::{Layout, Pane};
pub use quick_add::QuickAddView;
pub use view::{CoreLink, DragKind, DraggedRows, GuiShell, LineMode, MainView, ShellMsg};

/// The Wayland app id / X11 class.
pub const APP_ID: &str = "com.idanreed.iwilldo";
/// The quick-add popup's app id (and its layer-shell namespace).
pub const QUICK_ADD_APP_ID: &str = "com.idanreed.iwilldo.quickadd";

/// The main window's size, and the quick-add popup's.
pub const MAIN_SIZE: (f32, f32) = (1200., 760.);
pub const QUICK_ADD_SIZE: (f32, f32) = (560., 230.);

/// What to run.
pub enum Mode {
    /// The app on the profile's replica.
    App,
    /// The quick-add popup on the profile's replica.
    QuickAdd,
    /// Fixed view models, no core: `--fixture`. Each is shown in turn; with
    /// a ready file, the next one is shown once that file is removed.
    Fixtures { shots: Vec<Shot>, quick_add: bool },
}

/// One fixed view model to render.
pub struct Shot {
    pub name: String,
    pub vm: ViewModel,
}

/// Everything the app needs, resolved from the command line.
pub struct Launch {
    pub profile: Profile,
    pub config: iwilldo_config::Config,
    pub notices: Vec<String>,
    /// Written (with the painted layout) once the loaded panes are on
    /// screen; in fixture mode, once each fixture is.
    pub ready_file: Option<PathBuf>,
    pub mode: Mode,
}

/// Loads a `fixtures/viewmodels` file; `dark` overrides its theme.
///
/// # Errors
/// If the file can't be read or isn't a view model.
pub fn load_fixture(path: &std::path::Path, dark: Option<bool>) -> Result<ViewModel, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut vm: ViewModel =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(dark) = dark {
        vm.theme.dark = dark;
    }
    Ok(vm)
}

/// A link to no core (fixture mode): events are printed, for debugging.
struct NoCore;

impl CoreLink for NoCore {
    fn send(&self, event: iwilldo_core::Event) {
        if std::env::var_os("IWILLDO_FIXTURE_EVENTS").is_some() {
            eprintln!("event: {event:?}");
        }
    }
}

/// Runs the app until its window closes.
///
/// # Errors
/// If the runtime can't start or the window can't open.
pub fn run(launch: Launch) -> Result<(), String> {
    let Launch {
        profile,
        config,
        mut notices,
        ready_file,
        mode,
    } = launch;
    let (tx, rx) = mpsc::unbounded::<ShellMsg>();
    let runtime = match &mode {
        Mode::App | Mode::QuickAdd => {
            let mut options = Options::new(profile, PlatformKind::Desktop);
            options.capture_only = matches!(mode, Mode::QuickAdd);
            let runtime =
                Runtime::start(options, GuiShell::new(tx.clone())).map_err(|e| e.to_string())?;
            if let Some(e) = runtime.replica_error() {
                notices.push(format!("replica: {e}"));
            }
            if let Some(degraded) = runtime.watcher_degraded() {
                notices.push(degraded.to_owned());
            }
            runtime.start_core();
            Some(Rc::new(runtime))
        }
        Mode::Fixtures { .. } => None,
    };
    let link: Rc<dyn CoreLink> = match &runtime {
        Some(runtime) => Rc::clone(runtime) as Rc<dyn CoreLink>,
        None => Rc::new(NoCore),
    };
    let (quick_add, shots) = match mode {
        Mode::App => (false, None),
        Mode::QuickAdd => (true, None),
        Mode::Fixtures { shots, quick_add } => (quick_add, Some(shots)),
    };
    let steady = shots.is_some();

    gpui_platform::application()
        .with_assets(icons::Icons)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            notices.extend(keymap::bind(&config.keymap, cx));
            if quick_add {
                let opening = open_quick_add(link, rx, config, cx);
                cx.spawn(async move |cx| {
                    let opened = opening.await;
                    cx.update(|cx| match opened {
                        Ok((window, view)) => {
                            if steady {
                                view.update(cx, |v, _| v.steady());
                            }
                            match shots {
                                Some(shots) => {
                                    drive_shots((window, view), tx, shots, ready_file, cx);
                                }
                                None => {
                                    if let Some(path) = ready_file {
                                        view.update(cx, |v, cx| {
                                            v.report_ready_to(path);
                                            cx.notify();
                                        });
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            startup::report(&e.to_string());
                            cx.quit();
                        }
                    });
                })
                .detach();
            } else {
                let opening = open_main(link, rx, config, notices, cx);
                cx.spawn(async move |cx| {
                    let opened = opening.await;
                    cx.update(|cx| match opened {
                        Ok((window, view)) => {
                            if steady {
                                view.update(cx, |v, _| v.steady());
                            }
                            match shots {
                                Some(shots) => {
                                    drive_shots((window, view), tx, shots, ready_file, cx);
                                }
                                None => {
                                    if let Some(path) = ready_file {
                                        view.update(cx, |v, cx| {
                                            v.report_ready_to(path);
                                            cx.notify();
                                        });
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            startup::report(&e.to_string());
                            cx.quit();
                        }
                    });
                })
                .detach();
            }
            cx.activate(true);
        });
    // The window is gone; let the runtime finish its writes.
    if let Some(runtime) = runtime {
        runtime.flush_store();
    }
    Ok(())
}

type Opened<V> = Result<(AnyWindowHandle, Entity<V>), String>;

fn open_main(
    link: Rc<dyn CoreLink>,
    rx: mpsc::UnboundedReceiver<ShellMsg>,
    config: iwilldo_config::Config,
    notices: Vec<String>,
    cx: &mut App,
) -> Task<Opened<MainView>> {
    let bounds = Bounds::centered(None, size(px(MAIN_SIZE.0), px(MAIN_SIZE.1)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("IWillDo".into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let main: Rc<RefCell<Option<Entity<MainView>>>> = Rc::default();
    let slot = Rc::clone(&main);
    let opening = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| MainView::new(link, rx, config, notices, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |_| {
        let window = opening.await.map_err(|e| e.to_string())?;
        let view = main
            .borrow_mut()
            .take()
            .ok_or_else(|| "the window didn't open".to_owned())?;
        Ok((window.into(), view))
    })
}

/// The popup: a layer-shell overlay on Wayland compositors that have it
/// (niri, sway: always on top, takes the keyboard), else a pop-up window.
fn open_quick_add(
    link: Rc<dyn CoreLink>,
    rx: mpsc::UnboundedReceiver<ShellMsg>,
    config: iwilldo_config::Config,
    cx: &mut App,
) -> Task<Opened<QuickAddView>> {
    let size = size(px(QUICK_ADD_SIZE.0), px(QUICK_ADD_SIZE.1));
    let bounds = Bounds::centered(None, size, cx);
    let parts = Rc::new(RefCell::new(Some((link, rx, config))));
    let view: Rc<RefCell<Option<Entity<QuickAddView>>>> = Rc::default();
    let open = {
        let parts = Rc::clone(&parts);
        let view = Rc::clone(&view);
        move |kind: WindowKind, cx: &mut App| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("IWillDo · Quick add".into()),
                    ..Default::default()
                }),
                app_id: Some(QUICK_ADD_APP_ID.into()),
                kind,
                is_resizable: false,
                focus: true,
                ..Default::default()
            };
            let parts = Rc::clone(&parts);
            let view = Rc::clone(&view);
            cx.open_window(options, move |window, cx| {
                let (link, rx, config) = parts.borrow_mut().take().expect("opened once");
                let quick = cx.new(|cx| QuickAddView::new(link, rx, config, window, cx));
                *view.borrow_mut() = Some(quick.clone());
                cx.new(|cx| Root::new(quick, window, cx))
            })
        }
    };
    let layer = layer_shell_kind();
    cx.spawn(async move |cx| {
        let mut opened = None;
        if let Some(layer) = layer {
            let opening = cx.update(|cx| open(layer, cx));
            if let Ok(window) = opening.await {
                opened = Some(AnyWindowHandle::from(window));
            }
        }
        if opened.is_none() {
            if parts.borrow().is_none() {
                return Err("the popup didn't open".to_owned());
            }
            let opening = cx.update(|cx| open(WindowKind::PopUp, cx));
            opened = Some(opening.await.map_err(|e| e.to_string())?.into());
        }
        let window = opened.ok_or_else(|| "the popup didn't open".to_owned())?;
        let view = view
            .borrow_mut()
            .take()
            .ok_or_else(|| "the popup didn't open".to_owned())?;
        Ok((window, view))
    })
}

/// On Wayland: a layer-shell overlay, anchored to the top of the output.
fn layer_shell_kind() -> Option<WindowKind> {
    #[cfg(target_os = "linux")]
    {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return Some(WindowKind::LayerShell(LayerShellOptions {
                namespace: QUICK_ADD_APP_ID.into(),
                layer: Layer::Overlay,
                anchor: Anchor::TOP,
                exclusive_zone: None,
                exclusive_edge: None,
                margin: Some((px(160.), px(0.), px(0.), px(0.))),
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
            }));
        }
    }
    None
}

/// A view that renders fixed view models (fixture mode).
pub trait ShowsFixtures: Render {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>);
}

impl ShowsFixtures for MainView {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        self.forget();
        self.set_view(vm, window, cx);
    }
}

impl ShowsFixtures for QuickAddView {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(vm, window, cx);
    }
}

/// Shows each fixture in turn. With a ready file: once a fixture is on
/// screen, writes `<index> <name>` there and waits for the file to be
/// removed (the screenshot tool took its capture), then shows the next;
/// quits after the last. Without one, the first fixture stays up.
fn drive_shots<V: ShowsFixtures>(
    view: (AnyWindowHandle, Entity<V>),
    tx: mpsc::UnboundedSender<ShellMsg>,
    shots: Vec<Shot>,
    ready: Option<PathBuf>,
    cx: &mut App,
) {
    // The channel stays open (no core sends on it).
    std::mem::forget(tx);
    let (window, view) = view;
    cx.spawn(async move |cx| {
        let count = shots.len();
        for (index, shot) in shots.into_iter().enumerate() {
            let (done_tx, done_rx) = futures::channel::oneshot::channel::<()>();
            let vm = shot.vm;
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.show(vm, window, cx);
                    cx.notify();
                });
                window.refresh();
                // Next-frame callbacks run before that frame is presented:
                // two hops mean this one is on screen.
                window.on_next_frame(move |window, _| {
                    window.refresh();
                    window.on_next_frame(move |_, _| {
                        let _ = done_tx.send(());
                    });
                });
            });
            let _ = done_rx.await;
            let Some(ready) = &ready else {
                return;
            };
            let tmp = ready.with_extension("tmp");
            if std::fs::write(&tmp, format!("{index} {}\n", shot.name)).is_ok() {
                let _ = std::fs::rename(&tmp, ready);
            }
            while ready.exists() {
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
            }
            if index + 1 == count {
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
}
