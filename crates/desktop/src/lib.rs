//! `iwilldo-desktop`: the gpui shell (PLAN §5, the GUI column).
//!
//! The main view ([`view::MainView`]) renders the core's view model and
//! reports gestures; the quick-add popup ([`quick_add::QuickAddView`]) is a
//! capture-only window; [`keymap`] binds `iwilldo-config`'s keymap to core
//! commands; the runtime (`iwilldo-runtime`) runs the core and performs its
//! effects. `--fixture` renders fixed view models without a core, for the
//! screenshot goldens. The guide is `docs/desktop.md`.

pub mod calendar;
pub mod dates;
pub mod geometry;
pub mod icons;
pub mod keymap;
pub mod layout;
pub mod markdown;
pub mod quick_add;
pub mod startup;
pub mod theme;
pub mod view;

use std::{
    cell::RefCell,
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
    rc::Rc,
    time::Duration,
};

use futures::channel::mpsc;
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Pixels, Point, Render, Size, Task,
    TitlebarOptions, Window, WindowBounds, WindowKind, WindowOptions, px, size,
};
use gpui_component::Root;
use iwilldo_core::{
    ViewModel,
    event::{PaletteName, PlatformKind},
    palette,
    view_model::ThemeVm,
};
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
pub const QUICK_ADD_SIZE: (f32, f32) = (560., 580.);

/// What the system draws around a window's content (its title bar and
/// borders): 16 x 39 on Windows, rounded up. gpui sizes the content and adds
/// this outside it, half on each side.
const FRAME: (f32, f32) = (16., 40.);

/// What to run.
pub enum Mode {
    /// The app on the profile's replica.
    App,
    /// The quick-add popup on the profile's replica. `main_args` start the
    /// main window on the same profile.
    QuickAdd { main_args: Vec<OsString> },
    /// Fixed view models, no core: `--fixture`. Each is shown in turn; with
    /// a ready file, the next one is shown once that file is removed.
    Fixtures { shots: Vec<Shot>, quick_add: bool },
}

/// One fixed view model to render.
pub struct Shot {
    pub name: String,
    pub vm: ViewModel,
    /// What the user typed in the text line (or the popup's field): a view
    /// model has only the editor's starting text (review D18).
    pub typed: Option<String>,
    /// A drag held in flight over the painted rows (review D13).
    pub drag: Option<DragSpec>,
}

impl Shot {
    pub fn new(name: String, vm: ViewModel) -> Shot {
        Shot {
            name,
            vm,
            typed: None,
            drag: None,
        }
    }

    /// The rest of a `--shots` line after `<name> <theme> <file>`: nothing,
    /// `text <typed…>` (`text` alone: an emptied field), or `drag <spec>`
    /// ([`DragSpec::parse`]).
    ///
    /// # Errors
    /// If it is none of those.
    pub fn with_extra(mut self, extra: &str) -> Result<Shot, String> {
        let extra = extra.trim_start();
        if extra.is_empty() {
            return Ok(self);
        }
        if let Some(text) = extra.strip_prefix("text")
            && (text.is_empty() || text.starts_with(' '))
        {
            self.typed = Some(text.strip_prefix(' ').unwrap_or("").to_owned());
            return Ok(self);
        }
        if let Some(spec) = extra.strip_prefix("drag ") {
            self.drag = Some(DragSpec::parse(spec)?);
            return Ok(self);
        }
        Err(format!("not `text …` or `drag …`: {extra:?}"))
    }
}

/// The screenshot set's drags held in flight (review D13), as `(scene,
/// fixture, spec)`: a project's task onto a day (the insertion line between
/// two of its rows), onto the empty part of a week's day and of a month's
/// cell, a task over a tree entry (the whole entry lights up), a tree node
/// between entries, a section header that takes drops, and the Overdue
/// header, which doesn't (no indicator; the core still decides). `desktop-shots` renders each as
/// `<fixture>.<scene>.<theme>.png` (`iwilldo-desktop --drag-scenes` lists
/// them); `tests/fixtures.rs` checks what each one hovers.
pub const DRAG_SCENES: &[(&str, &str, &str)] = &[
    (
        "drag-day",
        "app__plan_week",
        "sources/Paint the fence -> plan/Call the plumber/bottom",
    ),
    (
        "drag-day-empty",
        "app__plan_week",
        "sources/Paint the fence -> plan/Review PR #42/end",
    ),
    (
        "drag-month",
        "app__plan_month",
        "sources/Vacuum -> plan/Review PR #42/end",
    ),
    (
        "drag-entry",
        "app__loaded",
        "plan/Prepare slides -> sources/Work/middle",
    ),
    (
        "drag-tree",
        "app__loaded",
        "sources/Website -> sources/Home/top",
    ),
    (
        "drag-header",
        "app__project",
        "sources/Vacuum -> sources/Paint the fence/header",
    ),
    (
        "drag-refused",
        "app__loaded",
        "plan/Prepare slides -> plan/Fix the sink/header",
    ),
];

/// Where a held drag hovers, on the painted row titled `title` in `pane`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragOver {
    /// The row's upper part (a drop there lands before it).
    Top,
    /// Its lower part (after it).
    Bottom,
    /// Its middle (a tree entry as a whole).
    Middle,
    /// The header of the list the row is in.
    Header,
    /// The empty part of the list the row is in, below its rows.
    End,
}

/// A drag in flight for a screenshot: press on one painted row, move onto
/// another, hold. `<pane>/<title> -> <pane>/<title>/<top|bottom|middle|
/// header|end>`, e.g. `plan/Review PR #42 -> plan/Vacuum/bottom`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragSpec {
    pub from: (Pane, String),
    pub to: (Pane, String),
    pub over: DragOver,
}

fn pane_named(name: &str) -> Result<Pane, String> {
    Ok(match name {
        "sources" => Pane::Sources,
        "plan" => Pane::Plan,
        "detail" => Pane::Detail,
        "overlay" => Pane::Overlay,
        other => return Err(format!("no pane {other:?}")),
    })
}

impl DragSpec {
    /// # Errors
    /// If `spec` isn't `<pane>/<title> -> <pane>/<title>/<where>`.
    pub fn parse(spec: &str) -> Result<DragSpec, String> {
        let bad = || format!("a drag is `<pane>/<title> -> <pane>/<title>/<where>`: {spec:?}");
        let (from, to) = spec.split_once(" -> ").ok_or_else(bad)?;
        let (from_pane, from_title) = from.trim().split_once('/').ok_or_else(bad)?;
        let (to, over) = to.trim().rsplit_once('/').ok_or_else(bad)?;
        let (to_pane, to_title) = to.split_once('/').ok_or_else(bad)?;
        let over = match over {
            "top" => DragOver::Top,
            "bottom" => DragOver::Bottom,
            "middle" => DragOver::Middle,
            "header" => DragOver::Header,
            "end" => DragOver::End,
            _ => return Err(bad()),
        };
        Ok(DragSpec {
            from: (pane_named(from_pane)?, from_title.to_owned()),
            to: (pane_named(to_pane)?, to_title.to_owned()),
            over,
        })
    }

    /// Where to press and where to hold, on the painted `layout`.
    pub fn points(
        &self,
        layout: &Layout,
    ) -> Option<(gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>)> {
        let from = layout.row(self.from.0, &self.from.1)?.bounds.center();
        let row = layout.row(self.to.0, &self.to.1)?;
        let b = row.bounds;
        let list = layout
            .lists
            .iter()
            .find(|l| l.pane == self.to.0 && l.rows.iter().any(|r| r.row == row.row))?
            .bounds;
        let to = match self.over {
            DragOver::Top => gpui::point(b.center().x, b.top() + px(4.)),
            DragOver::Bottom => gpui::point(b.center().x, b.bottom() - px(4.)),
            DragOver::Middle => b.center(),
            DragOver::Header => gpui::point(b.center().x, list.top() + px(12.)),
            DragOver::End => gpui::point(b.center().x, list.bottom() - px(8.)),
        };
        Some((from, to))
    }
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

/// Loads a `fixtures/viewmodels` file; `theme` overrides its theme.
///
/// # Errors
/// If the file can't be read or isn't a view model.
pub fn load_fixture(
    path: &std::path::Path,
    theme: Option<PaletteName>,
) -> Result<ViewModel, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut vm: ViewModel =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(name) = theme {
        vm.theme = ThemeVm {
            choice: vm.theme.choice,
            dark: palette::is_dark(name),
            name,
            palette: palette::palette(name),
        };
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
        Mode::App | Mode::QuickAdd { .. } => {
            let mut options = Options::new(profile, PlatformKind::Desktop);
            options.capture_only = matches!(mode, Mode::QuickAdd { .. });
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
    let mut main_args = None;
    let (quick_add, shots) = match mode {
        Mode::App => (false, None),
        Mode::QuickAdd { main_args: args } => {
            main_args = Some(args);
            (true, None)
        }
        Mode::Fixtures { shots, quick_add } => (quick_add, Some(shots)),
    };
    let steady = shots.is_some();

    gpui_platform::application()
        .with_assets(icons::Icons)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            notices.extend(theme::load_fonts(cx).err());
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
                            if let Some(args) = main_args {
                                view.update(cx, |v, _| {
                                    v.opens_main_with(Box::new(move || start_main(&args)));
                                });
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

/// Where the main window's content opens: [`MAIN_SIZE`], smaller if the
/// window would not fit in `visible` (the display without its taskbar) with
/// its title bar, and centred there. `None` on Wayland, where the compositor
/// places windows.
fn main_bounds(visible: Option<Bounds<Pixels>>) -> Bounds<Pixels> {
    let wanted = size(px(MAIN_SIZE.0), px(MAIN_SIZE.1));
    let Some(visible) = visible else {
        return Bounds::new(Point::default(), wanted);
    };
    let room = size(
        (visible.size.width - px(FRAME.0)).max(px(1.)),
        (visible.size.height - px(FRAME.1)).max(px(1.)),
    );
    Bounds::centered_at(visible.center(), wanted.min(&room))
}

fn open_main(
    link: Rc<dyn CoreLink>,
    rx: mpsc::UnboundedReceiver<ShellMsg>,
    config: iwilldo_config::Config,
    notices: Vec<String>,
    cx: &mut App,
) -> Task<Opened<MainView>> {
    let bounds = main_bounds(cx.primary_display().map(|d| d.visible_bounds()));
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
/// Starts the main window as a process that outlives this one.
fn start_main(args: &[OsString]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("IWillDo didn't start: {e}");
    let mut command = Command::new(std::env::current_exe().map_err(failed)?);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Not in the popup's group: what stops that one leaves the window alone.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop).map_err(failed)
}

fn open_quick_add(
    link: Rc<dyn CoreLink>,
    rx: mpsc::UnboundedReceiver<ShellMsg>,
    config: iwilldo_config::Config,
    cx: &mut App,
) -> Task<Opened<QuickAddView>> {
    let layer = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
    // The compositor puts a layer on the output it likes, which is known
    // only then: the smallest one is safe until the window is there
    // (`QuickAddView::fit`).
    let screen = if layer {
        cx.displays()
            .iter()
            .map(|d| d.bounds().size)
            .min_by_key(|s| s.height)
    } else {
        cx.primary_display().map(|d| d.visible_bounds().size)
    };
    let text = theme::font_size(&config.theme);
    let size = quick_add_size(text, screen);
    let top = quick_add_top(size, screen);
    let bounds = Bounds::centered(None, size, cx);
    let parts = Rc::new(RefCell::new(Some((link, rx, config))));
    let view: Rc<RefCell<Option<Entity<QuickAddView>>>> = Rc::default();
    let open = {
        let parts = Rc::clone(&parts);
        let view = Rc::clone(&view);
        move |kind: WindowKind, cx: &mut App| {
            let on_layer = !matches!(kind, WindowKind::PopUp);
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
                if on_layer {
                    quick.update(cx, |quick, cx| quick.fit(size, window, cx));
                }
                *view.borrow_mut() = Some(quick.clone());
                cx.new(|cx| Root::new(quick, window, cx))
            })
        }
    };
    let layer = layer.then(|| layer_shell_kind(top)).flatten();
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

/// What stays free around the popup on a small screen, and what a bar may
/// take of it (Wayland says nothing about bars).
const QUICK_ADD_EDGE: f32 = 16.;
const BAR: f32 = 48.;
/// The popup's distance from the top where there is room.
const QUICK_ADD_TOP: f32 = 100.;

/// The popup's size: as much larger than [`QUICK_ADD_SIZE`] as the text is,
/// within the screen.
fn quick_add_size(text: Pixels, screen: Option<Size<Pixels>>) -> Size<Pixels> {
    let scale = f32::from(text) / f32::from(theme::FONT_SIZE);
    let wanted = size(px(QUICK_ADD_SIZE.0 * scale), px(QUICK_ADD_SIZE.1 * scale));
    let Some(screen) = screen else {
        return wanted;
    };
    let edges = px(2. * QUICK_ADD_EDGE);
    wanted.min(&size(screen.width - edges, screen.height - edges - px(BAR)))
}

fn quick_add_top(popup: Size<Pixels>, screen: Option<Size<Pixels>>) -> Pixels {
    let top = px(QUICK_ADD_TOP);
    screen.map_or(top, |screen| {
        ((screen.height - px(BAR) - popup.height) / 2.).clamp(px(QUICK_ADD_EDGE), top)
    })
}

/// The size of the output a Wayland window is on. gpui divides the output's
/// pixels by its whole-number scale, the next one up from a fractional one.
fn wayland_screen(reported: Size<Pixels>, window_scale: f32) -> Size<Pixels> {
    reported.map(|length| length * (window_scale.ceil() / window_scale))
}

/// A layer-shell overlay, so far from the top of the output.
fn layer_shell_kind(top: Pixels) -> Option<WindowKind> {
    #[cfg(target_os = "linux")]
    {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        Some(WindowKind::LayerShell(LayerShellOptions {
            namespace: QUICK_ADD_APP_ID.into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP,
            exclusive_zone: None,
            exclusive_edge: None,
            margin: Some((top, px(0.), px(0.), px(0.))),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
        }))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = top;
        None
    }
}

/// A view that renders fixed view models (fixture mode).
pub trait ShowsFixtures: Render {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>);
    /// Puts `text` in the text field, as if the user had typed it.
    fn type_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>);
    /// Where everything was last painted (a held drag finds its rows here).
    fn painted(&self) -> Layout;
}

impl ShowsFixtures for MainView {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        self.forget();
        self.set_view(vm, window, cx);
    }

    fn type_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.input()
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn painted(&self) -> Layout {
        self.layout()
    }
}

impl ShowsFixtures for QuickAddView {
    fn show(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        self.start_over(&vm, window, cx);
        self.set_view(vm, window, cx);
    }

    fn type_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.input()
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn painted(&self) -> Layout {
        self.layout()
    }
}

/// Refreshes `window` and sends on `done` once the frame is on screen
/// (next-frame callbacks run before that frame is presented: two hops mean
/// this one is).
fn when_presented(window: &mut Window, done: futures::channel::oneshot::Sender<()>) {
    window.refresh();
    window.on_next_frame(move |window, _| {
        window.refresh();
        window.on_next_frame(move |_, _| {
            let _ = done.send(());
        });
    });
}

/// A left-button press at `from` and a move in steps to `to` (past gpui's
/// drag threshold), dispatched as the platform would: a drag in flight.
fn hold_drag(
    window: &mut Window,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
    cx: &mut App,
) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput};
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    const STEPS: u8 = 8;
    for step in 1..=STEPS {
        let t = f32::from(step) / f32::from(STEPS);
        let position = gpui::point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    }
}

/// Ends a held drag: the release (in fixture mode the drop goes nowhere).
fn release_drag(window: &mut Window, at: gpui::Point<gpui::Pixels>, cx: &mut App) {
    use gpui::{Modifiers, MouseButton, MouseUpEvent, PlatformInput};
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
        cx,
    );
}

/// Shows each fixture in turn. With a ready file: once a fixture is on
/// screen, writes `<index> <name>` there and waits for the file to be
/// removed (the screenshot tool took its capture), then shows the next;
/// quits after the last. Without one, the first fixture stays up. A shot's
/// typed text goes in the field before it is shown; its drag is pressed and
/// moved once it is painted, held for the capture, then released.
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
            let Shot {
                name,
                vm,
                typed,
                drag,
            } = shot;
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.show(vm, window, cx);
                    if let Some(text) = &typed {
                        view.type_in(text, window, cx);
                    }
                    cx.notify();
                });
                when_presented(window, done_tx);
            });
            let _ = done_rx.await;
            let mut held = None;
            if let Some(drag) = &drag {
                let layout = window.update(cx, |_, _, cx| view.read(cx).painted()).ok();
                match layout.and_then(|l| drag.points(&l)) {
                    Some((from, to)) => {
                        let (done_tx, done_rx) = futures::channel::oneshot::channel::<()>();
                        let _ = window.update(cx, |_, window, cx| {
                            hold_drag(window, from, to, cx);
                            when_presented(window, done_tx);
                        });
                        let _ = done_rx.await;
                        held = Some(to);
                    }
                    None => eprintln!("iwilldo-desktop: {name}: the drag's rows aren't painted"),
                }
            }
            let Some(ready) = &ready else {
                return;
            };
            let tmp = ready.with_extension("tmp");
            if std::fs::write(&tmp, format!("{index} {name}\n")).is_ok() {
                let _ = std::fs::rename(&tmp, ready);
            }
            while ready.exists() {
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
            }
            if let Some(at) = held {
                let _ = window.update(cx, |_, window, cx| release_drag(window, at, cx));
            }
            if index + 1 == count {
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::*;

    #[test]
    fn the_main_window_fits_the_display_with_its_title_bar() {
        let display = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let wanted = size(px(MAIN_SIZE.0), px(MAIN_SIZE.1));
        for (visible, full_size) in [
            // 1024x768 and 1920x1080 at 150%, both above a taskbar.
            (display(0., 0., 1024., 720.), false),
            (display(0., 0., 1280., 672.), false),
            // The width fits, the height doesn't.
            (display(0., 0., 1920., 700.), false),
            // Beside another display, below a menu bar.
            (display(-1280., 25., 1280., 700.), false),
            // The smallest usual screen with room for all of it, and the one
            // the Linux screenshots are taken on.
            (display(0., 0., 1280., 800.), true),
            (display(0., 0., 1920., 1032.), true),
        ] {
            let content = main_bounds(Some(visible));
            let window = Bounds::centered_at(
                content.center(),
                size(
                    content.size.width + px(FRAME.0),
                    content.size.height + px(FRAME.1),
                ),
            );
            assert!(
                window.left() >= visible.left()
                    && window.top() >= visible.top()
                    && window.right() <= visible.right()
                    && window.bottom() <= visible.bottom(),
                "{window:?} is not inside {visible:?}"
            );
            assert_eq!(content.center(), visible.center());
            assert_eq!(content.size == wanted, full_size, "{visible:?}");
        }
        assert_eq!(main_bounds(None).size, wanted);
    }

    fn shot() -> Shot {
        Shot::new("x".into(), crate::loading())
    }

    #[test]
    fn the_popup_stays_on_the_screen() {
        let on = |text: f32, w: f32, h: f32| {
            let screen = Some(size(px(w), px(h)));
            let popup = quick_add_size(px(text), screen);
            let top = quick_add_top(popup, screen);
            assert!(top + popup.height + px(BAR) <= px(h), "{text} on {w}x{h}");
            (popup, top)
        };
        assert_eq!(on(14., 1280., 800.), (size(px(560.), px(580.)), px(86.)));
        assert_eq!(on(14., 2560., 1440.), (size(px(560.), px(580.)), px(100.)));
        assert_eq!(on(20., 1280., 800.).0, size(px(800.), px(720.)));
        assert_eq!(on(20., 1024., 700.).0, size(px(800.), px(620.)));
        assert_eq!(on(20., 700., 700.).0.width, px(668.));
        // 2560x1440 at a scale of 1.25: gpui says 1280x720.
        assert_eq!(
            wayland_screen(size(px(1280.), px(720.)), 1.25),
            size(px(2048.), px(1152.))
        );
        assert_eq!(
            wayland_screen(size(px(1280.), px(720.)), 2.).height,
            px(720.)
        );
    }

    #[test]
    fn shot_lines_take_typed_text_and_drags() {
        let plain = shot().with_extra("").unwrap();
        assert_eq!((plain.typed, plain.drag), (None, None));
        assert_eq!(
            shot().with_extra("text").unwrap().typed.as_deref(),
            Some("")
        );
        assert_eq!(
            shot()
                .with_extra("text Call mum @tomorrow")
                .unwrap()
                .typed
                .as_deref(),
            Some("Call mum @tomorrow")
        );
        let drag = shot()
            .with_extra("drag plan/Review PR #42 -> sources/Paint the fence/header")
            .unwrap()
            .drag
            .unwrap();
        assert_eq!(drag.from, (Pane::Plan, "Review PR #42".to_owned()));
        assert_eq!(drag.to, (Pane::Sources, "Paint the fence".to_owned()));
        assert_eq!(drag.over, DragOver::Header);
        assert!(shot().with_extra("textual").is_err());
        assert!(shot().with_extra("drag plan/a -> plan/b/sideways").is_err());
        assert!(shot().with_extra("drag nowhere/a -> plan/b/top").is_err());
        for (scene, _, spec) in DRAG_SCENES {
            assert!(DragSpec::parse(spec).is_ok(), "{scene}");
        }
    }
}
