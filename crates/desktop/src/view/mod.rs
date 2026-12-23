//! The main window: a top bar (the text line and the view buttons), the
//! sources | plan | detail panes (or an overlay over them), a status bar,
//! and dialogs as modals over everything.
//!
//! It renders the core's [`ViewModel`] and reports what the user did:
//!
//! - a key binding becomes `Event::Command` ([`crate::keymap`]); a button
//!   that runs a command sends the same `Event::Command`;
//! - a click is `Pointer::Click` (Shift: range, Ctrl/Super: toggle), a
//!   double click `Pointer::Activate`, a checkbox `Pointer::ToggleDone`, a
//!   chevron `Pointer::ToggleExpanded`;
//! - a drag is one `Pointer::Drop { rows, at }` per gesture, `at` computed
//!   from where the pointer was released over the rows as painted;
//! - the text line is quick capture (`Event::Capture`), the open one-line
//!   editor (`EditEvent::Submit`/`Cancel`) or the search box
//!   (`NavEvent::SearchQuery`); dialogs and Settings have their own fields,
//!   and answer with `DialogEvent`s and `SettingsEvent`s.
//!
//! What any of it means is the core's decision.
//!
//! **Key contexts.** The keymap is bound in the panes' context
//! ([`crate::keymap::PANES_CONTEXT`]). Every text field lives outside it
//! (the line, dialog forms and Settings are siblings of the panes, not
//! children), so typing never fires a command.

mod chrome;
mod dialogs;
mod overlays;
mod panes;
mod plan;
mod rows;
mod share;
mod split;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
};

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, Styled, Subscription, Task,
    Window, WindowAppearance, canvas, div, point, prelude::FluentBuilder,
};
use gpui_component::{
    ActiveTheme,
    input::{InputEvent, InputState, TextareaState},
};
use iwilldo_config::Config;
use iwilldo_core::{
    CommandId, Event, ViewModel,
    event::{AppEvent, DialogEvent, DropAt, EditEvent, NavEvent, ProjectForm, RowRef, RuleSpec},
    view_model::{DialogVm, EditKind, OverlayVm, Phase, ThemeVm},
};

use crate::{
    keymap::{
        CancelForm, CancelInput, FORM_CONTEXT, LINE_CONTEXT, MODAL_KEYS_CONTEXT, PANES_CONTEXT,
        RunCommand, SubmitForm,
    },
    layout::{Control, Layout},
    theme::{self, Shades},
};

pub use crate::layout::Pane;
pub use rows::{DragKind, DraggedRows};

/// How the view reaches the core: the threaded runtime in the app, a
/// same-thread one in tests, nothing in fixture mode.
pub trait CoreLink {
    fn send(&self, event: Event);
}

impl CoreLink for iwilldo_runtime::Runtime {
    fn send(&self, event: Event) {
        iwilldo_runtime::Runtime::send(self, event);
    }
}

/// What the runtime hands the window (from the core thread, over a
/// channel): new view models, and the `Platform` requests only a window
/// can perform.
#[derive(Clone, Debug)]
pub enum ShellMsg {
    View(Box<ViewModel>),
    /// Put this on the clipboard (gpui's, which keeps serving it).
    CopyText(String),
    /// The quick-add popup captured its task.
    CloseWindow,
}

/// The runtime side of [`ShellMsg`]: an `iwilldo_runtime::Shell` that
/// forwards renders, copies and `CloseWindow` to the window.
pub struct GuiShell {
    tx: futures::channel::mpsc::UnboundedSender<ShellMsg>,
}

impl GuiShell {
    pub fn new(tx: futures::channel::mpsc::UnboundedSender<ShellMsg>) -> GuiShell {
        GuiShell { tx }
    }
}

impl iwilldo_runtime::Shell for GuiShell {
    fn render(&mut self, view: ViewModel) {
        let _ = self.tx.unbounded_send(ShellMsg::View(Box::new(view)));
    }

    fn platform(&mut self, operation: &iwilldo_core::effects::PlatformOperation) -> bool {
        use iwilldo_core::effects::PlatformOperation as Op;
        match operation {
            Op::CopyText { text } => {
                let _ = self.tx.unbounded_send(ShellMsg::CopyText(text.clone()));
                true
            }
            Op::CloseWindow => {
                let _ = self.tx.unbounded_send(ShellMsg::CloseWindow);
                true
            }
            _ => false,
        }
    }
}

/// What the text line is for now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineMode {
    /// Nothing: the bar shows "Add a task".
    Idle,
    /// The open one-line editor.
    Editor(EditKind, RowRef),
    Search,
}

/// A dialog's own fields (the shell keeps what is typed until it's
/// submitted, as with the editor).
pub(crate) struct Form {
    key: FormKey,
    pub(crate) kind: FormKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FormKey {
    Filter(String),
    Date(String),
    Rule(String),
    Project(String),
    Description(RowRef),
    Confirm(String),
}

pub(crate) enum FormKind {
    /// A list dialog's filter.
    Filter(Entity<InputState>),
    /// The date dialog: a typed date and the month on show.
    Date {
        input: Entity<InputState>,
        month: (i32, u32),
    },
    /// The repeat-rule editor's fields.
    Rule {
        spec: RuleSpec,
        until: Entity<InputState>,
    },
    /// The project form.
    Project {
        form: ProjectForm,
        title: Entity<InputState>,
        icon: Entity<InputState>,
        color: Entity<InputState>,
    },
    /// The description editor (Markdown).
    Description(Entity<TextareaState>),
    /// A confirmation: Enter confirms, Escape cancels.
    Confirm,
}

/// Settings' text fields, while Settings is open.
pub(crate) struct SettingsForm {
    pub(crate) server: Entity<InputState>,
    pub(crate) issuer: Entity<InputState>,
    pub(crate) space_name: Entity<InputState>,
    pub(crate) new_space: Entity<InputState>,
    pub(crate) invite: Entity<InputState>,
    pub(crate) profile_name: Entity<InputState>,
    /// A custom profile colour (`#rrggbb`); empty when a preset is picked.
    pub(crate) profile_color: Entity<InputState>,
    /// The picked preset swatch (`blue`), when the field is empty.
    pub(crate) profile_preset: Option<String>,
    pub(crate) token_name: Entity<InputState>,
    /// The plan's share of each arrangement, in `SettingsVm`'s order.
    pub(crate) shares: Vec<Entity<InputState>>,
    _shares: Vec<gpui::Subscription>,
}

/// The drag in progress, while it hovers a drop target.
#[derive(Clone, Debug, Default)]
pub(crate) struct DragState {
    pub(crate) kind: Option<DragKind>,
    /// Where a drop would land now.
    pub(crate) hint: Option<DropAt>,
}

pub struct MainView {
    pub(crate) vm: ViewModel,
    pub(crate) config: Config,
    pub(crate) link: Rc<dyn CoreLink>,
    pub(crate) line: Entity<InputState>,
    line_mode: LineMode,
    /// The line's text as the core last heard it (programmatic changes
    /// aren't echoed back).
    line_sent: String,
    pub(crate) panes_focus: FocusHandle,
    pub(crate) modal_focus: FocusHandle,
    pub(crate) layout: Rc<RefCell<Layout>>,
    /// The scroll containers (the sources' tree and lists, each day, the
    /// detail, overlays), by name.
    scrolls: Rc<RefCell<HashMap<String, ScrollHandle>>>,
    /// The core moved the focus: bring it into view after the next paint.
    reveal_focus: bool,
    /// A reveal waits for the next frame.
    revealing: Rc<Cell<bool>>,
    pub(crate) drag: DragState,
    /// The divider while it is dragged.
    pub(crate) divider: Option<split::Divider>,
    /// Another pane's edge while it is dragged.
    pub(crate) pane_drag: Option<split::PaneDrag>,
    /// Where the split was last painted.
    pub(crate) split_bounds: Rc<Cell<gpui::Bounds<gpui::Pixels>>>,
    /// The height of the bars around the panes, as last painted.
    pub(crate) chrome: Rc<Cell<f32>>,
    /// The open editor's row is focused in some pane (its mark goes on
    /// that copy; else on the first copy painted).
    pub(crate) edit_anchor_focused: bool,
    /// This frame painted the open editor's mark already.
    pub(crate) edit_mark_drawn: std::cell::Cell<bool>,
    pub(crate) notices: Vec<String>,
    /// Where to report the painted layout once the loaded panes are on
    /// screen.
    ready_file: Option<PathBuf>,
    layout_written: Rc<RefCell<String>>,
    pub(crate) form: Option<Form>,
    pub(crate) settings: Option<SettingsForm>,
    /// The theme last applied (`None`: not yet).
    applied_theme: Option<ThemeVm>,
    /// The active theme's colours.
    pub(crate) shades: Shades,
    /// Screenshot runs: no caret blink.
    steady: bool,
    /// `config.toml`'s start layout has been asked for.
    started: bool,
    /// The next view model starts from scratch (fixture mode).
    fresh: bool,
    focus_signature: String,
    form_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
    _views: Task<()>,
}

impl MainView {
    /// A view of the core behind `link`, redrawn with every view model
    /// that arrives on `messages`.
    pub fn new(
        link: Rc<dyn CoreLink>,
        messages: UnboundedReceiver<ShellMsg>,
        config: Config,
        notices: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let line = cx.new(|cx| InputState::new(window, cx));
        let on_line = cx.subscribe_in(&line, window, |this, _, event, _, cx| match event {
            InputEvent::PressEnter { .. } => this.submit_line(cx),
            InputEvent::Change => this.line_changed(cx),
            _ => {}
        });
        let on_activation = cx.observe_window_activation(window, |this, window, _| {
            this.link.send(Event::App(if window.is_window_active() {
                AppEvent::Foreground
            } else {
                AppEvent::Background
            }));
        });
        let on_appearance = cx.observe_window_appearance(window, |this, window, _| {
            this.send_system_theme(window);
        });
        let views = cx.spawn_in(window, async move |this, cx| {
            let mut messages = messages;
            while let Some(first) = messages.next().await {
                // Only the newest view model of a burst matters.
                let mut batch = vec![first];
                while let Ok(next) = messages.try_recv() {
                    batch.push(next);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    this.take_messages(batch, window, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let panes_focus = cx.focus_handle();
        let modal_focus = cx.focus_handle();
        window.focus(&panes_focus, cx);
        let vm = crate::loading();
        let shades = Shades::of(&vm.theme, &config.theme);
        let view = MainView {
            vm,
            config,
            link,
            line,
            line_mode: LineMode::Idle,
            line_sent: String::new(),
            panes_focus,
            modal_focus,
            layout: Rc::default(),
            scrolls: Rc::default(),
            reveal_focus: false,
            revealing: Rc::default(),
            drag: DragState::default(),
            divider: None,
            pane_drag: None,
            split_bounds: Rc::default(),
            // The top bar and the status bar, until they are painted.
            chrome: Rc::new(Cell::new(64.)),
            edit_anchor_focused: false,
            edit_mark_drawn: std::cell::Cell::new(false),
            notices,
            ready_file: None,
            layout_written: Rc::default(),
            form: None,
            settings: None,
            applied_theme: None,
            shades,
            steady: false,
            started: false,
            fresh: false,
            focus_signature: String::new(),
            form_subscriptions: Vec::new(),
            _subscriptions: vec![on_line, on_activation, on_appearance],
            _views: views,
        };
        view.send_system_theme(window);
        view
    }

    /// Screenshot runs: the caret doesn't blink.
    pub fn steady(&mut self) {
        self.steady = true;
    }

    /// Fixture mode: the next view model is shown as if it were the first
    /// (no typed text, dialog fields or Settings fields carried over).
    pub fn forget(&mut self) {
        self.form = None;
        self.form_subscriptions.clear();
        self.settings = None;
        self.fresh = true;
        self.focus_signature.clear();
    }

    pub fn view_model(&self) -> &ViewModel {
        &self.vm
    }

    /// The text line.
    pub fn input(&self) -> &Entity<InputState> {
        &self.line
    }

    pub fn line(&self) -> &LineMode {
        &self.line_mode
    }

    /// Where a drop would land now, while a drag hovers a list.
    pub fn drop_hint(&self) -> Option<&DropAt> {
        self.drag.hint.as_ref()
    }

    /// A dialog's text field by name (`filter`, `date`, `until`, `title`,
    /// `icon`, `color`), for tests.
    pub fn form_input(&self, name: &str) -> Option<Entity<InputState>> {
        match (&self.form.as_ref()?.kind, name) {
            (FormKind::Filter(input), "filter") | (FormKind::Date { input, .. }, "date") => {
                Some(input.clone())
            }
            (FormKind::Rule { until, .. }, "until") => Some(until.clone()),
            (FormKind::Project { title, .. }, "title") => Some(title.clone()),
            (FormKind::Project { icon, .. }, "icon") => Some(icon.clone()),
            (FormKind::Project { color, .. }, "color") => Some(color.clone()),
            _ => None,
        }
    }

    /// The keys this window binds to `command` (what help and tooltips
    /// show).
    pub fn config_keys(&self, command: CommandId) -> Vec<String> {
        self.config
            .keymap
            .keys_for(command)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// The description editor, while it's open.
    pub fn description_editor(&self) -> Option<Entity<TextareaState>> {
        match &self.form.as_ref()?.kind {
            FormKind::Description(editor) => Some(editor.clone()),
            _ => None,
        }
    }

    /// A Settings field by name (`server`, `issuer`, `space_name`,
    /// `new_space`, `invite`, `profile_name`, `profile_color`,
    /// `token_name`, `share:<split>:<mode>`), while Settings is open.
    pub fn settings_input(&self, name: &str) -> Option<Entity<InputState>> {
        let s = self.settings.as_ref()?;
        if let Some(key) = name.strip_prefix("share:") {
            let Some(OverlayVm::Settings(settings)) = &self.vm.overlay else {
                return None;
            };
            let mut keys = settings.arrangements.iter().map(overlays::arrangement_key);
            return s.shares.get(keys.position(|k| k == key)?).cloned();
        }
        Some(
            match name {
                "server" => &s.server,
                "issuer" => &s.issuer,
                "space_name" => &s.space_name,
                "new_space" => &s.new_space,
                "invite" => &s.invite,
                "profile_name" => &s.profile_name,
                "profile_color" => &s.profile_color,
                "token_name" => &s.token_name,
                _ => return None,
            }
            .clone(),
        )
    }

    /// Once the loaded panes have been presented, write the painted layout
    /// ([`Layout::describe`]) to `path`, and again whenever it changes
    /// (atomically, by rename). For tools that drive the real binary.
    pub fn report_ready_to(&mut self, path: PathBuf) {
        self.ready_file = Some(path);
    }

    /// Where everything was last painted.
    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    pub(crate) fn send(&self, event: Event) {
        self.link.send(event);
    }

    pub(crate) fn command(&self, command: CommandId) {
        self.link.send(Event::Command { command });
    }

    /// How much larger than the design's the text is (`[theme] font_size`).
    pub(crate) fn scale(&self) -> f32 {
        f32::from(theme::font_size(&self.config.theme)) / f32::from(theme::FONT_SIZE)
    }

    /// `size`, a length at the base text size, at the size in use: what
    /// holds or sits beside text grows with it.
    pub(crate) fn em(&self, size: f32) -> gpui::Pixels {
        gpui::px((size * self.scale()).round())
    }

    /// The density of a column of tasks `width` logical pixels wide.
    pub(crate) fn density(&self, width: f32) -> rows::Density {
        rows::Density::for_width(width / self.scale())
    }

    fn send_system_theme(&self, window: &Window) {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        self.link.send(Event::App(AppEvent::SystemTheme { dark }));
    }

    fn take_messages(&mut self, batch: Vec<ShellMsg>, window: &mut Window, cx: &mut Context<Self>) {
        let mut newest = None;
        for message in batch {
            match message {
                ShellMsg::View(vm) => newest = Some(vm),
                ShellMsg::CopyText(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                ShellMsg::CloseWindow => {
                    window.remove_window();
                    return;
                }
            }
        }
        if let Some(vm) = newest {
            self.set_view(*vm, window, cx);
            cx.notify();
        }
    }

    /// Takes a new view model: the theme, the text line and the dialog's
    /// fields follow it.
    pub fn set_view(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        // The core has the edge's new place.
        self.divider = self.divider.filter(|d| d.held);
        self.pane_drag = self.pane_drag.filter(|d| d.held);
        if self.applied_theme.as_ref() != Some(&vm.theme) {
            self.shades =
                theme::apply(&vm.theme, &self.config.theme, self.steady, Some(window), cx);
            self.applied_theme = Some(vm.theme.clone());
        }
        let line = match (&vm.editing, &vm.overlay) {
            (Some(e), _) if e.kind != EditKind::Description => {
                LineMode::Editor(e.kind, e.row.clone())
            }
            (_, Some(OverlayVm::Search { .. })) => LineMode::Search,
            _ => LineMode::Idle,
        };
        let line_changed = line != self.line_mode || std::mem::take(&mut self.fresh);
        if line_changed {
            let (text, placeholder) = match (&line, &vm.editing, &vm.overlay) {
                // Only the name is asked for; where it goes comes next.
                (LineMode::Editor(EditKind::Capture, _), Some(e), _) => {
                    (e.text.clone(), "Name of the task".to_owned())
                }
                (LineMode::Editor(..), Some(e), _) => (e.text.clone(), e.placeholder.clone()),
                (LineMode::Search, _, Some(OverlayVm::Search { query, .. })) => {
                    (query.clone(), "Search titles and descriptions…".to_owned())
                }
                _ => (String::new(), String::new()),
            };
            self.line_sent.clone_from(&text);
            self.line.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_placeholder(placeholder, window, cx);
            });
            self.line_mode = line;
        }
        let settings_open = matches!(vm.overlay, Some(OverlayVm::Settings(_)));
        if settings_open && self.settings.is_none() {
            self.settings = Some(self.settings_form(&vm, window, cx));
        } else if !settings_open {
            self.settings = None;
        }
        // A share changed elsewhere (− and +, the reset, the divider).
        if let (Some(form), Some(OverlayVm::Settings(new)), Some(OverlayVm::Settings(old))) =
            (&self.settings, &vm.overlay, &self.vm.overlay)
        {
            let changes = new.arrangements.iter().zip(&old.arrangements);
            for ((new, old), input) in changes.zip(&form.shares) {
                if new.plan_share != old.plan_share {
                    input.update(cx, |input, cx| {
                        input.set_value(new.plan_share.to_string(), window, cx);
                    });
                }
            }
        }
        self.sync_form(&vm, window, cx);
        if vm.selection.focus.is_some() && vm.selection.focus != self.vm.selection.focus {
            self.reveal_focus = true;
        }
        if vm.placing.is_some() && placing_target(&vm) != placing_target(&self.vm) {
            self.reveal_focus = true;
        }
        self.vm = vm;
        if !self.started && self.vm.phase == Phase::Ready && self.vm.space.is_some() {
            self.started = true;
            self.start_layout();
        }
        self.edit_anchor_focused = self
            .vm
            .editing
            .as_ref()
            .is_some_and(|e| rows::focused_anywhere(&self.vm, &e.row));
        let signature = self.focus_signature();
        if line_changed || signature != self.focus_signature {
            self.focus_signature = signature;
            self.focus_for_state(window, cx);
        }
    }

    /// `[layout]`'s start panes, plan mode and split, sent to the core as
    /// what a user would do.
    fn start_layout(&self) {
        let start = &self.config.layout;
        let now = &self.vm.layout;
        if start
            .sources
            .is_some_and(|open| open != now.sources_visible)
        {
            self.command(CommandId::ToggleSources);
        }
        if start.detail.is_some_and(|open| open != now.detail_visible) {
            self.command(CommandId::ToggleDetail);
        }
        if let Some(mode) = start.plan.filter(|m| *m != self.vm.plan.mode) {
            self.send(Event::Nav(NavEvent::SetPlanMode { mode }));
        }
        if let Some(split) = start.split.filter(|s| *s != now.split) {
            self.send(Event::Nav(NavEvent::SetSplit { split }));
        }
    }

    /// What decides where keyboard focus belongs; focus moves only when it
    /// changes, so a click into a field stays there.
    fn focus_signature(&self) -> String {
        let dialog = match &self.vm.dialog {
            None => "",
            Some(DialogVm::Date { .. }) => "date",
            Some(DialogVm::Choose { .. }) => "choose",
            Some(DialogVm::Rule { .. }) => "rule",
            Some(DialogVm::Project { .. }) => "project",
            Some(DialogVm::Confirm { .. }) => "confirm",
            Some(DialogVm::Capture { .. }) => "capture",
        };
        let overlay = match &self.vm.overlay {
            None => "",
            Some(OverlayVm::Search { .. }) => "search",
            Some(OverlayVm::Trash { .. }) => "trash",
            Some(OverlayVm::Settings(_)) => "settings",
            Some(OverlayVm::Help { .. }) => "help",
        };
        format!(
            "{:?}|{:?}|{dialog}|{overlay}|{}",
            self.line_mode,
            self.form.as_ref().map(|f| &f.key),
            self.vm.placing.is_some(),
        )
    }

    /// Focus follows what is open: a dialog's field (or the dialog), the
    /// line while it edits or searches, else the panes.
    fn focus_for_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.form.as_ref().map(|f| &f.kind) {
            Some(FormKind::Filter(input) | FormKind::Date { input, .. }) => {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            Some(FormKind::Project { title, .. }) => {
                title.update(cx, |input, cx| input.focus(window, cx));
            }
            Some(FormKind::Description(editor)) => {
                editor.update(cx, |input, cx| input.focus(window, cx));
            }
            Some(FormKind::Rule { .. } | FormKind::Confirm) => window.focus(&self.modal_focus, cx),
            None => {
                if self.line_mode == LineMode::Idle {
                    window.focus(&self.panes_focus, cx);
                } else {
                    self.line.update(cx, |input, cx| input.focus(window, cx));
                }
            }
        }
    }

    /// Builds (or drops) the open dialog's fields.
    fn sync_form(&mut self, vm: &ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = match (&vm.editing, &vm.dialog) {
            (_, Some(DialogVm::Confirm { title, message, .. })) => {
                Some(FormKey::Confirm(format!("{title}|{message}")))
            }
            (Some(e), _) if e.kind == EditKind::Description => {
                Some(FormKey::Description(e.row.clone()))
            }
            (
                _,
                Some(DialogVm::Choose {
                    title,
                    filter: Some(_),
                    ..
                }),
            ) => Some(FormKey::Filter(title.clone())),
            (
                _,
                Some(DialogVm::Date {
                    title, selected, ..
                }),
            ) => Some(FormKey::Date(format!("{title}|{selected:?}"))),
            // The core changes `rule` and `form` only when it answers a submit
            // (with what was submitted), so the fields reset only then.
            (_, Some(DialogVm::Rule { title, rule, .. })) => {
                Some(FormKey::Rule(format!("{title}|{rule:?}")))
            }
            (_, Some(DialogVm::Project { form, .. })) => {
                Some(FormKey::Project(format!("{form:?}")))
            }
            _ => None,
        };
        if self.form.as_ref().map(|f| &f.key) == wanted.as_ref() {
            return;
        }
        self.form_subscriptions.clear();
        self.form = wanted.map(|key| {
            let kind = self.new_form(&key, vm, window, cx);
            Form { key, kind }
        });
    }

    fn new_form(
        &mut self,
        key: &FormKey,
        vm: &ViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FormKind {
        match (key, &vm.dialog, &vm.editing) {
            (FormKey::Filter(_), Some(DialogVm::Choose { filter, .. }), _) => {
                let text = filter.clone().unwrap_or_default();
                let input = self.field(&text, "Filter…", window, cx);
                let sub =
                    cx.subscribe_in(&input, window, |this, input, event, _, cx| match event {
                        InputEvent::Change => {
                            let text = input.read(cx).value().to_string();
                            this.send(Event::Dialog(DialogEvent::Filter { text }));
                        }
                        InputEvent::PressEnter { .. } => this.command(CommandId::Open),
                        _ => {}
                    });
                self.form_subscriptions.push(sub);
                FormKind::Filter(input)
            }
            (
                FormKey::Date(_),
                Some(DialogVm::Date {
                    selected, today, ..
                }),
                _,
            ) => {
                let start = selected
                    .as_deref()
                    .and_then(crate::dates::Ymd::parse)
                    .or_else(|| crate::dates::Ymd::parse(today));
                let month = start.map_or((2026, 1), |d| (d.year, d.month));
                let input = self.field("", "YYYY-MM-DD, then Enter", window, cx);
                let sub = cx.subscribe_in(&input, window, |this, input, event, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        let text = input.read(cx).value().trim().to_owned();
                        if !text.is_empty() {
                            this.send(Event::Dialog(DialogEvent::Date { date: Some(text) }));
                        }
                    }
                });
                self.form_subscriptions.push(sub);
                FormKind::Date { input, month }
            }
            (FormKey::Rule(_), Some(DialogVm::Rule { rule, .. }), _) => {
                let until_text = match &rule.end {
                    iwilldo_core::event::RuleEnd::Until { date } => date.clone(),
                    _ => String::new(),
                };
                let until = self.field(&until_text, "YYYY-MM-DD", window, cx);
                let sub = cx.subscribe_in(&until, window, |this, _, event, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit_form(cx);
                    }
                });
                self.form_subscriptions.push(sub);
                FormKind::Rule {
                    spec: rule.clone(),
                    until,
                }
            }
            (FormKey::Project(_), Some(DialogVm::Project { form, .. }), _) => {
                let title = self.field(&form.title, "Project name", window, cx);
                let icon = self.field(&form.icon, "Emoji", window, cx);
                let color_text = if theme::PRESETS.contains(&form.color.as_str()) {
                    String::new()
                } else {
                    form.color.clone()
                };
                let color = self.field(&color_text, "#rrggbb", window, cx);
                for input in [&title, &icon, &color] {
                    let sub = cx.subscribe_in(input, window, |this, _, event, _, cx| {
                        if let InputEvent::PressEnter { .. } = event {
                            this.submit_form(cx);
                        }
                    });
                    self.form_subscriptions.push(sub);
                }
                FormKind::Project {
                    form: form.clone(),
                    title,
                    icon,
                    color,
                }
            }
            (FormKey::Description(_), _, Some(editing)) => {
                let text = editing.text.clone();
                let placeholder = editing.placeholder.clone();
                let editor = cx.new(|cx| {
                    let mut state = TextareaState::new(window, cx);
                    state.set_placeholder(placeholder, window, cx);
                    state.set_value(text, window, cx);
                    state
                });
                let sub = cx.subscribe_in(&editor, window, |this, _, event, _, cx| {
                    if let InputEvent::PressEnter {
                        secondary: true, ..
                    } = event
                    {
                        this.submit_form(cx);
                    }
                });
                self.form_subscriptions.push(sub);
                FormKind::Description(editor)
            }
            _ => FormKind::Confirm,
        }
    }

    /// A one-line field.
    pub(crate) fn field(
        &self,
        text: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let text = text.to_owned();
        let placeholder = placeholder.to_owned();
        cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_placeholder(placeholder, window, cx);
            state.set_value(text, window, cx);
            state
        })
    }

    fn settings_form(
        &self,
        vm: &ViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SettingsForm {
        let Some(OverlayVm::Settings(settings)) = &vm.overlay else {
            unreachable!("only built while Settings is open");
        };
        let (name, color) = match &settings.account {
            iwilldo_core::view_model::AccountVm::SignedIn { name, color, .. } => {
                (name.clone(), color.clone().unwrap_or_default())
            }
            _ => (String::new(), String::new()),
        };
        // A preset shows as its ringed swatch; the field holds only a
        // custom `#rrggbb` (review D12).
        let (profile_preset, custom) = if theme::PRESETS.contains(&color.as_str()) {
            (Some(color), String::new())
        } else {
            (None, color)
        };
        let space = settings
            .space
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let shares: Vec<_> = settings
            .arrangements
            .iter()
            .map(|a| self.field(&a.plan_share.to_string(), "", window, cx))
            .collect();
        let on_shares = shares
            .iter()
            .enumerate()
            .map(|(i, input)| {
                cx.subscribe_in(input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.submit_share(i, window, cx);
                    }
                })
            })
            .collect();
        SettingsForm {
            shares,
            _shares: on_shares,
            server: self.field(&settings.server_url, "https://…", window, cx),
            issuer: self.field(
                settings.issuer.as_deref().unwrap_or_default(),
                "OIDC issuer",
                window,
                cx,
            ),
            space_name: self.field(&space, "Space name", window, cx),
            new_space: self.field("", "New space name", window, cx),
            invite: self.field("", "Authentik username", window, cx),
            profile_name: self.field(&name, "Your name", window, cx),
            profile_color: self.field(&custom, "#rrggbb", window, cx),
            profile_preset,
            token_name: self.field("", "Token name (e.g. Claude Code)", window, cx),
        }
    }

    /// Takes a typed share, within what the core keeps; anything but a number
    /// goes back to the share there is.
    fn submit_share(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(form), Some(OverlayVm::Settings(settings))) = (&self.settings, &self.vm.overlay)
        else {
            return;
        };
        let (Some(input), Some(arrangement)) =
            (form.shares.get(index), settings.arrangements.get(index))
        else {
            return;
        };
        let typed = input.read(cx).value().to_string();
        let typed = typed.trim().trim_end_matches('%').trim_end();
        let share = typed.parse::<u32>().map_or(arrangement.plan_share, |n| {
            n.clamp(overlays::SHARES.0, overlays::SHARES.1)
        });
        input.update(cx, |input, cx| {
            input.set_value(share.to_string(), window, cx);
        });
        if share != arrangement.plan_share {
            let event = overlays::arrange(arrangement, None, None, Some(share));
            self.send(Event::Settings(event));
        }
    }

    // ───────────────────────────── the text line ─────────────────────────────

    fn submit_line(&mut self, cx: &mut Context<Self>) {
        let text = self.line.read(cx).value().to_string();
        match &self.line_mode {
            LineMode::Idle => {}
            // Enter in a checklist item chains to the next one (core.md
            // §Editing); Escape ends the chain.
            LineMode::Editor(EditKind::ChecklistItem | EditKind::NewChecklistItem, _) => {
                self.send(Event::Edit(EditEvent::SubmitAndNext { text }));
            }
            LineMode::Editor(..) => self.send(Event::Edit(EditEvent::Submit { text })),
            // Enter goes to the focused hit.
            LineMode::Search => self.command(CommandId::Open),
        }
    }

    fn line_changed(&mut self, cx: &mut Context<Self>) {
        let text = self.line.read(cx).value().to_string();
        if text == self.line_sent {
            return;
        }
        self.line_sent.clone_from(&text);
        match &self.line_mode {
            LineMode::Search => self.send(Event::Nav(NavEvent::SearchQuery { query: text })),
            LineMode::Editor(EditKind::Capture, _) => {
                self.send(Event::Dialog(DialogEvent::Filter { text }));
            }
            // The editor's mark at its row shows what is typed.
            LineMode::Editor(..) => cx.notify(),
            LineMode::Idle => {}
        }
    }

    fn cancel_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.line_mode {
            LineMode::Editor(..) => self.send(Event::Edit(EditEvent::Cancel)),
            LineMode::Search => self.command(CommandId::Escape),
            LineMode::Idle => window.focus(&self.panes_focus, cx),
        }
    }

    /// Up/Down in the search box move through the results; Tab leaves the
    /// box for the results (keys then act on the focused hit).
    fn line_nav(&mut self, down: bool) -> bool {
        if self.line_mode != LineMode::Search {
            return false;
        }
        self.command(if down {
            CommandId::FocusDown
        } else {
            CommandId::FocusUp
        });
        true
    }

    // ───────────────────────────── dialogs ─────────────────────────────

    /// Up/Down in a list dialog's filter move the highlight.
    fn form_nav(&mut self, down: bool) -> bool {
        if !matches!(
            self.form.as_ref().map(|f| &f.kind),
            Some(FormKind::Filter(_))
        ) {
            return false;
        }
        self.command(if down {
            CommandId::FocusDown
        } else {
            CommandId::FocusUp
        });
        true
    }

    /// Enter in a dialog: the form's answer.
    pub(crate) fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let event = match &form.kind {
            FormKind::Filter(_) => Event::Command {
                command: CommandId::Open,
            },
            FormKind::Date { input, .. } => {
                let text = input.read(cx).value().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                Event::Dialog(DialogEvent::Date { date: Some(text) })
            }
            FormKind::Rule { spec, until } => {
                let mut rule = spec.clone();
                if let iwilldo_core::event::RuleEnd::Until { date } = &mut rule.end {
                    *date = until.read(cx).value().trim().to_owned();
                }
                Event::Dialog(DialogEvent::Rule { rule })
            }
            FormKind::Project {
                form,
                title,
                icon,
                color,
            } => {
                let mut form = form.clone();
                form.title = title.read(cx).value().to_string();
                form.icon = icon.read(cx).value().trim().to_owned();
                let typed = color.read(cx).value().trim().to_owned();
                if !typed.is_empty() {
                    form.color = typed;
                }
                Event::Dialog(DialogEvent::Project { form })
            }
            FormKind::Description(editor) => {
                let text = editor.read(cx).value().to_string();
                Event::Edit(EditEvent::Submit { text })
            }
            FormKind::Confirm => Event::Dialog(DialogEvent::Confirm),
        };
        self.send(event);
    }

    /// Escape in a dialog or Settings.
    fn cancel_form(&mut self) {
        match self.form.as_ref().map(|f| &f.kind) {
            Some(FormKind::Description(_)) => self.send(Event::Edit(EditEvent::Cancel)),
            Some(FormKind::Confirm) => self.send(Event::Dialog(DialogEvent::Cancel)),
            // The core's Escape closes the dialog or Settings.
            _ => self.command(CommandId::Escape),
        }
    }

    /// What holds the text line: Escape leaves it.
    fn line_keys(&self, cx: &mut Context<Self>) -> gpui::Div {
        div().key_context(LINE_CONTEXT).on_action(cx.listener(
            |this, _: &CancelInput, window, cx| {
                this.cancel_line(window, cx);
            },
        ))
    }

    /// Records a painted control's bounds under `name` (for tests and the
    /// headless tools).
    pub(crate) fn tracked(
        &self,
        input: bool,
        name: impl Into<String>,
        child: impl IntoElement,
    ) -> gpui::Div {
        let slot = {
            let mut layout = self.layout.borrow_mut();
            let list = if input {
                &mut layout.inputs
            } else {
                &mut layout.buttons
            };
            list.push(Control {
                name: name.into(),
                bounds: gpui::Bounds::default(),
            });
            list.len() - 1
        };
        let layout = Rc::clone(&self.layout);
        div().relative().child(child).child(
            canvas(
                move |bounds, _, _| {
                    let mut layout = layout.borrow_mut();
                    let list = if input {
                        &mut layout.inputs
                    } else {
                        &mut layout.buttons
                    };
                    if let Some(c) = list.get_mut(slot) {
                        c.bounds = bounds;
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    /// The scroll handle of the container `name` (made on first use).
    pub(crate) fn scroll(&self, name: &str) -> ScrollHandle {
        self.scrolls
            .borrow_mut()
            .entry(name.to_owned())
            .or_default()
            .clone()
    }

    /// The visible bounds of the scroll container `name`, as last painted.
    pub fn scroll_bounds(&self, name: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.scrolls.borrow().get(name).map(ScrollHandle::bounds)
    }

    /// Marks the lists painted since `start` (a `layout.lists` length) as
    /// inside the scroll container `name`: inner containers first.
    pub(crate) fn mark_scroll(&self, start: usize, name: &str) {
        let mut layout = self.layout.borrow_mut();
        for list in layout.lists.iter_mut().skip(start) {
            list.scrolls.push(name.to_owned());
        }
    }

    pub(crate) fn lists_painted(&self) -> usize {
        self.layout.borrow().lists.len()
    }

    /// After this frame is painted, scrolls the focused row's container so
    /// the row is visible (once per focus change, so it never fights the
    /// user's own scrolling).
    fn reveal_focused(&mut self, window: &mut Window) {
        if !std::mem::take(&mut self.reveal_focus) {
            return;
        }
        let placing = self.vm.placing.is_some();
        // Two in one frame would both scroll by the same painted distance.
        if self.revealing.replace(true) {
            return;
        }
        let revealing = Rc::clone(&self.revealing);
        let layout = Rc::clone(&self.layout);
        let scrolls = Rc::clone(&self.scrolls);
        window.on_next_frame(move |window, _| {
            revealing.set(false);
            // The focused row; while a task is placed, its ghost and the tree
            // entry the cursor is on, which scroll apart.
            let targets: Vec<_> = {
                let layout = layout.borrow();
                let found = layout.lists.iter().filter_map(|list| {
                    let row = if placing {
                        let entry = list.rows.iter().find(|r| r.target);
                        list.ghost.or(entry.map(|r| r.bounds))?
                    } else {
                        list.rows.iter().find(|r| r.focused)?.bounds
                    };
                    Some((list.scrolls.clone(), row, list.bounds))
                });
                found.take(if placing { 2 } else { 1 }).collect()
            };
            let mut moved = false;
            for (names, mut row, mut list) in targets {
                for (i, name) in names.iter().enumerate() {
                    let Some(handle) = scrolls.borrow().get(name).cloned() else {
                        continue;
                    };
                    let view = handle.bounds();
                    let offset = handle.offset();
                    let max = handle.max_offset();
                    // An outer container brings the row's whole list into
                    // view where it fits (its header, its column's width).
                    let goal = if i > 0 { list } else { row };
                    let y = reveal(
                        (row.top(), row.bottom()),
                        (goal.top(), goal.bottom()),
                        (view.top(), view.bottom()),
                    );
                    let x = reveal(
                        (row.left(), row.right()),
                        (goal.left(), goal.right()),
                        (view.left(), view.right()),
                    );
                    let zero = gpui::px(0.);
                    let to = point(
                        (offset.x + x).min(zero).max(-max.x),
                        (offset.y + y).min(zero).max(-max.y),
                    );
                    if to != offset {
                        let by = to - offset;
                        row.origin += by;
                        if i > 0 {
                            list.origin += by;
                        }
                        handle.set_offset(to);
                        moved = true;
                    }
                }
            }
            if moved {
                window.refresh();
            }
        });
    }

    fn report_layout(&self, window: &mut Window) {
        let Some(path) = self.ready_file.clone() else {
            return;
        };
        if self.vm.phase != Phase::Ready {
            return;
        }
        let layout = Rc::clone(&self.layout);
        let written = Rc::clone(&self.layout_written);
        // Next-frame callbacks run before that frame is presented: two hops
        // mean this frame is on screen.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, _| {
                let text = layout.borrow().describe();
                if *written.borrow() != text {
                    let tmp = path.with_extension("tmp");
                    if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
                        *written.borrow_mut() = text;
                    }
                }
            });
        });
    }
}

/// Where quick add's cursor is: a list, a tree entry or both.
fn placing_target(
    vm: &ViewModel,
) -> (
    Option<iwilldo_core::event::ListRef>,
    Option<iwilldo_core::event::RowRef>,
) {
    let lists = vm.sources.lists.iter().chain(&vm.sources.stash);
    (
        lists.filter(|l| l.target).map(|l| l.list.clone()).next(),
        vm.sources
            .entries
            .iter()
            .find(|e| e.target)
            .map(|e| e.row.clone()),
    )
}

/// How far to scroll (along one axis) to show `goal` in `view`; just `row`
/// where the whole goal doesn't fit.
fn reveal(
    row: (gpui::Pixels, gpui::Pixels),
    goal: (gpui::Pixels, gpui::Pixels),
    view: (gpui::Pixels, gpui::Pixels),
) -> gpui::Pixels {
    let (start, end) = if goal.1 - goal.0 <= view.1 - view.0 {
        goal
    } else {
        row
    };
    if start < view.0 {
        view.0 - start
    } else if end > view.1 {
        // A row wider or higher than the view shows its start.
        (view.1 - end).max(view.0 - start)
    } else {
        gpui::px(0.)
    }
}

impl Focusable for MainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.panes_focus.clone()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.report_layout(window);
        self.reveal_focused(window);
        // Rebuilt by this render's elements.
        *self.layout.borrow_mut() = Layout::default();
        self.edit_mark_drawn.set(false);
        let theme = cx.theme().clone();
        let body = self.render_body(window, cx);
        let top = self.render_top_bar(cx);
        let bottom = self.render_bottom(cx);
        let modal = self.render_modal(window, cx);
        let name = self.render_name(cx);
        let settings = self.render_settings(window, cx);
        div()
            .id("root")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(theme.font_size)
            .font_family(theme.font_family.clone())
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    // A drag released outside every list drops nowhere.
                    if this.drag.kind.is_some() && !cx.has_active_drag() {
                        this.drag = DragState::default();
                        cx.notify();
                    }
                }),
            )
            .child(
                self.line_keys(cx)
                    .capture_action(cx.listener(
                        |this, _: &gpui_component::input::MoveDown, _, cx| {
                            if this.line_nav(true) {
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_component::input::MoveUp, _, cx| {
                            if this.line_nav(false) {
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_component::input::IndentInline, window, cx| {
                            // Tab leaves the search box for its results.
                            if this.line_mode == LineMode::Search {
                                window.focus(&this.panes_focus, cx);
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .child(top),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("panes")
                            .key_context(PANES_CONTEXT)
                            .track_focus(&self.panes_focus)
                            .on_action(cx.listener(|this, action: &RunCommand, _, _| {
                                this.command(action.command);
                            }))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.focus(&this.panes_focus, cx);
                                }),
                            )
                            .size_full()
                            .flex()
                            .child(body),
                    )
                    .when_some(settings, |d, settings| {
                        d.child(
                            div()
                                .key_context(FORM_CONTEXT)
                                .on_action(cx.listener(|this, _: &CancelForm, _, _| {
                                    this.command(CommandId::Escape);
                                }))
                                .absolute()
                                .inset_0()
                                .child(settings),
                        )
                    }),
            )
            .child(bottom)
            // Quick add's name, over everything.
            .when_some(name, |d, name| {
                d.child(
                    self.line_keys(cx)
                        .absolute()
                        .inset_0()
                        .occlude()
                        .child(name),
                )
            })
            .when_some(modal, |d, modal| {
                d.child(
                    div()
                        .id("modal")
                        .key_context(FORM_CONTEXT)
                        .on_action(cx.listener(|this, _: &CancelForm, _, _| this.cancel_form()))
                        .on_action(cx.listener(|this, _: &SubmitForm, _, cx| this.submit_form(cx)))
                        .capture_action(cx.listener(
                            |this, _: &gpui_component::input::MoveDown, _, cx| {
                                if this.form_nav(true) {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .capture_action(cx.listener(
                            |this, _: &gpui_component::input::MoveUp, _, cx| {
                                if this.form_nav(false) {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .absolute()
                        .inset_0()
                        .occlude()
                        // Enter and Escape for a dialog without a field in
                        // focus (a confirmation, the rule editor): a leaf,
                        // so a field's own Enter never submits twice.
                        .child(
                            div()
                                .key_context(MODAL_KEYS_CONTEXT)
                                .track_focus(&self.modal_focus)
                                .absolute()
                                .size_0(),
                        )
                        .child(modal),
                )
            })
            .into_any_element()
    }
}

/// The view's id for a list of strings, so elements keep their state.
pub(crate) fn sid(parts: &[&str]) -> SharedString {
    SharedString::from(parts.join("-"))
}
