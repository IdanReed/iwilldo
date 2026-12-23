//! The TUI's state: the latest view model, the text being typed, the
//! working copies of open forms, and how keys become core events. No
//! behaviour lives here: keys map to the core's commands through the shared
//! keymap (`iwilldo-config`, sequences included), typed text goes back as
//! `EditEvent::Submit` / `DialogEvent::Filter` / `NavEvent::SearchQuery`,
//! forms go back whole (`DialogEvent::Rule` / `Project`), and the core
//! decides what any of it means.
//!
//! What the shell keeps for itself is what a GUI widget would: the cursor in
//! a text field, the focused field of a form, the highlighted line of the
//! settings screen and the date picker's shortcuts, the panes' scroll, and
//! a divider while it is dragged.

use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};

use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use iwilldo_config::{Config, Resolved, Sequencer};
use iwilldo_core::{
    CommandId, Event,
    event::{
        DialogEvent, EditEvent, ListRef, Modifiers, NavEvent, PaneId, PlanMode, PointerEvent,
        RowRef, Source,
    },
    view_model::{DialogVm, EditKind, OverlayVm, Phase, ViewModel},
};
use ratatui::layout::{Position, Rect};

use crate::{
    edit::{Edited, LineEditor},
    forms::{FormKey, ProjectFormState, RuleForm},
    keys::key_string,
    settings::{self, Act, Answer, Item, Prompt},
    ui::placing::{self, Spot},
};

/// Quit when the keymap doesn't bind them.
pub const QUIT_KEYS: [&str; 2] = ["q", "ctrl-q"];

/// What a key asks the shell to do.
#[derive(Debug)]
pub enum Action {
    Send(Event),
    Quit,
    /// Edit this text in the external editor, then call
    /// [`App::external_done`].
    ExternalEdit {
        text: String,
    },
}

/// Text the user is typing: the open editor, a list dialog's filter, the
/// search box, a date, or a settings prompt. The core only sees it on
/// submit (filters, search and the capture preview: on every keystroke).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub target: Target,
    pub editor: LineEditor,
}

impl Input {
    pub fn text(&self) -> &str {
        self.editor.text()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `ViewModel::editing` (its kind and row: a new editor reseeds).
    Editor(EditKind, RowRef),
    /// The search overlay's query.
    Search,
    /// A list dialog's filter (the project picker): letters filter, the
    /// arrows, Enter and Esc still drive the list.
    Filter,
    /// A date typed into the date picker.
    Date,
    /// A settings (or welcome) prompt.
    Prompt(Prompt),
}

pub struct App {
    pub vm: ViewModel,
    pub config: Config,
    pub keys: Sequencer,
    pub input: Option<Input>,
    /// Enter left the open search overlay's box: keys act on the results
    /// until `/` again (or the overlay closes).
    search_left: bool,
    /// Shell-level problems and messages to show (config issues, a
    /// degraded watcher, "Copied").
    pub notices: Vec<String>,
    /// A debug build (the server override is offered).
    pub debug: bool,
    /// The terminal shows any colour: draw the core's theme (unless
    /// `[theme] terminal_colors`).
    pub truecolor: bool,
    /// Descriptions open in an external editor (else the input line takes
    /// them, Alt-Enter for new lines).
    pub external_editor: bool,
    /// The date picker's highlighted shortcut.
    pub date_highlight: usize,
    pub rule: Option<RuleForm>,
    pub project: Option<ProjectFormState>,
    /// The highlighted line of the settings or welcome screen (among the
    /// lines that do something).
    pub cursor: usize,
    /// The highlighted cell of a table's row there.
    pub cell: usize,
    /// The help overlay's first line.
    pub help_scroll: usize,
    /// The description editor that went to the external editor.
    external: Option<(EditKind, RowRef)>,
    seen_dialog: Option<DialogVm>,
    seen_settings: bool,
    /// The config's start layout was applied.
    started: bool,
    /// The divider being dragged, until the core answers.
    drag: Option<Drag>,
    /// The last press on a divider that didn't move it (for the double
    /// click).
    pressed: Option<(Divider, Instant)>,
    /// Where each pane is scrolled to. Drawing moves it when the focus
    /// leaves the view, and leaves it alone otherwise.
    pub scroll: RefCell<HashMap<Slot, usize>>,
    /// Where a click places the task being added, as last drawn.
    pub hits: RefCell<Vec<(Rect, Spot)>>,
    /// Where the lines of the settings or welcome screen are, as last drawn.
    pub lines: RefCell<Vec<(Rect, Pressed)>>,
}

/// A part of the settings or welcome screen the mouse can press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pressed {
    /// The line, among those that do something.
    pub line: usize,
    /// In a table's row, the cell and which part of it.
    pub cell: Option<(usize, usize)>,
}

/// Something that scrolls on its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Tree,
    /// The selected source's lists, one under the other.
    Lists(Source),
    /// The row of section columns (in columns).
    Sections(Source),
    /// A row of day columns (in columns).
    Days(PlanMode),
    /// The settings or welcome screen.
    Items,
    /// One list in a column or cell of its own.
    List(ListRef),
    /// The whole plan: today's lists, or the weeks when the days are at
    /// their smallest.
    Plan(PlanMode),
    Detail(RowRef),
}

/// A divider the mouse can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divider {
    /// Between the left side and the plan: the plan's share.
    Plan,
    /// At a pane's edge: its size. Of the section columns, the nth.
    Pane(PaneId, u16),
}

/// The divider being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    divider: Divider,
    /// The size under the pointer: the plan's share in percent, or a pane's
    /// in thousandths of the window. `None`: not moved yet.
    size: Option<u32>,
    /// The button is up; the core has the new share.
    released: bool,
}

/// Two presses within this are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

impl App {
    pub fn new(config: Config, notices: Vec<String>) -> App {
        App {
            vm: loading(),
            config,
            keys: Sequencer::default(),
            input: None,
            search_left: false,
            notices,
            debug: false,
            truecolor: false,
            external_editor: true,
            date_highlight: 0,
            rule: None,
            project: None,
            cursor: 0,
            cell: 0,
            help_scroll: 0,
            external: None,
            seen_dialog: None,
            seen_settings: false,
            started: false,
            drag: None,
            pressed: None,
            scroll: RefCell::default(),
            hits: RefCell::default(),
            lines: RefCell::default(),
        }
    }

    /// Takes a new view model: opens or closes the text input and the form
    /// copies to match. Returns what that asks of the shell: the start
    /// layout from `config.toml` (once, as the commands a user would type)
    /// and a description to edit externally.
    pub fn set_view(&mut self, vm: ViewModel) -> Vec<Action> {
        self.vm = vm;
        placing::show_target(&mut self.vm);
        self.drag = self.drag.filter(|d| !d.released);
        let mut out = Vec::new();
        if !self.started && self.vm.phase == Phase::Ready && self.vm.space.is_some() {
            self.started = true;
            out.extend(self.start_layout());
        }
        self.sync_forms();
        self.sync_input();
        match &self.vm.editing {
            Some(e) if e.kind == EditKind::Description && self.external_editor => {
                let key = (e.kind, e.row.clone());
                if self.external.as_ref() != Some(&key) {
                    self.external = Some(key);
                    out.push(Action::ExternalEdit {
                        text: e.text.clone(),
                    });
                }
            }
            Some(_) => {}
            None => self.external = None,
        }
        out
    }

    /// `[layout]`'s start panes, plan mode and split.
    fn start_layout(&self) -> Vec<Action> {
        let layout = &self.config.layout;
        let mut out = Vec::new();
        if layout
            .sources
            .is_some_and(|open| open != self.vm.layout.sources_visible)
        {
            out.push(command(CommandId::ToggleSources));
        }
        if layout
            .detail
            .is_some_and(|open| open != self.vm.layout.detail_visible)
        {
            out.push(command(CommandId::ToggleDetail));
        }
        if let Some(mode) = layout.plan.filter(|m| *m != self.vm.plan.mode) {
            out.push(Action::Send(Event::Nav(NavEvent::SetPlanMode { mode })));
        }
        if let Some(split) = layout.split.filter(|s| *s != self.vm.layout.split) {
            out.push(Action::Send(Event::Nav(NavEvent::SetSplit { split })));
        }
        out
    }

    fn sync_forms(&mut self) {
        let dialog = self.vm.dialog.clone();
        if dialog != self.seen_dialog {
            match &dialog {
                Some(DialogVm::Rule { rule, .. }) => {
                    let mut form = RuleForm::new(rule);
                    if let Some(old) = &self.rule {
                        // The core kept the dialog (an error): stay put.
                        form.field = old.field;
                        form.weekday = old.weekday;
                        if !form.fields().contains(&form.field) {
                            form.field = first_field(&form);
                        }
                    }
                    self.rule = Some(form);
                }
                Some(DialogVm::Project {
                    form,
                    colors,
                    members,
                }) => {
                    let mut state = ProjectFormState::new(form, colors, members);
                    if let Some(old) = &self.project
                        && state.fields().contains(&old.field)
                    {
                        state.field = old.field;
                    }
                    self.project = Some(state);
                }
                Some(DialogVm::Date { .. })
                    if !matches!(self.seen_dialog, Some(DialogVm::Date { .. })) =>
                {
                    self.date_highlight = 0;
                }
                _ => {}
            }
        }
        if !matches!(dialog, Some(DialogVm::Rule { .. })) {
            self.rule = None;
        }
        if !matches!(dialog, Some(DialogVm::Project { .. })) {
            self.project = None;
        }
        self.seen_dialog = dialog;
        let settings = matches!(self.vm.overlay, Some(OverlayVm::Settings(_)));
        if settings != self.seen_settings {
            self.cursor = 0;
            self.cell = 0;
            self.scroll.borrow_mut().remove(&Slot::Items);
            self.seen_settings = settings;
        }
        if !matches!(self.vm.overlay, Some(OverlayVm::Help { .. })) {
            self.help_scroll = 0;
        }
    }

    fn sync_input(&mut self) {
        let current = self.input.as_ref().map(|i| i.target.clone());
        let wanted = match (&self.vm.editing, &self.vm.dialog, &self.vm.overlay) {
            (Some(editing), _, _) => Some((
                Target::Editor(editing.kind, editing.row.clone()),
                editing.text.clone(),
            )),
            (
                None,
                Some(DialogVm::Choose {
                    filter: Some(filter),
                    ..
                }),
                _,
            ) => Some((Target::Filter, filter.clone())),
            (None, Some(DialogVm::Date { .. }), _) => match current {
                Some(Target::Date) => return,
                _ => None,
            },
            (None, None, Some(OverlayVm::Search { query, .. })) => {
                // The search box stays open until Enter leaves it.
                match current {
                    Some(Target::Search) => return,
                    _ if self.search_left => None,
                    _ => Some((Target::Search, query.clone())),
                }
            }
            (None, None, Some(OverlayVm::Settings(_))) => match current {
                Some(Target::Prompt(_)) => return,
                _ => None,
            },
            (None, None, None) if self.vm.phase == Phase::Welcome => match current {
                Some(Target::Prompt(_)) => return,
                _ => None,
            },
            _ => None,
        };
        if !matches!(self.vm.overlay, Some(OverlayVm::Search { .. })) {
            self.search_left = false;
        }
        match wanted {
            Some((target, text)) => {
                if current.as_ref() != Some(&target) {
                    self.input = Some(Input {
                        target,
                        editor: LineEditor::new(&text),
                    });
                }
            }
            None => self.input = None,
        }
    }

    /// The external editor finished: `Some(text)` saves it, `None` (it
    /// failed or the file was left unchanged) cancels.
    pub fn external_done(&mut self, text: Option<String>) -> Vec<Action> {
        if !matches!(&self.vm.editing, Some(e) if e.kind == EditKind::Description) {
            return Vec::new();
        }
        let event = match text {
            Some(text) => EditEvent::Submit { text },
            None => EditEvent::Cancel,
        };
        vec![Action::Send(Event::Edit(event))]
    }

    /// The external editor couldn't start: edit in the input line instead.
    pub fn external_failed(&mut self, why: String) {
        self.external_editor = false;
        self.notices
            .push(format!("{why}; editing here instead (Alt-Enter: new line)"));
    }

    /// The size a drag gives `pane` (`None`: the plan).
    fn dragged(&self, pane: Option<PaneId>) -> Option<u32> {
        let drag = self.drag?;
        let dragged = match drag.divider {
            Divider::Plan => None,
            Divider::Pane(pane, _) => Some(pane),
        };
        drag.size.filter(|_| dragged == pane)
    }

    /// The plan's share of the split, in percent: the divider's place under
    /// a drag, else the core's.
    pub fn plan_share(&self) -> u32 {
        self.dragged(None).unwrap_or(self.vm.layout.plan_share)
    }

    /// A pane's size in thousandths of the window's width: its divider's
    /// place under a drag, else the core's (`None`: never dragged).
    pub fn pane_size(&self, pane: PaneId) -> Option<u32> {
        let sizes = &self.vm.layout.sizes;
        self.dragged(Some(pane)).or(match pane {
            PaneId::Tree => sizes.tree,
            PaneId::Section => sizes.section,
            PaneId::Stash => sizes.stash,
            PaneId::Detail => sizes.detail,
        })
    }

    /// The divider being dragged.
    pub fn dragging(&self) -> Option<Divider> {
        self.drag.filter(|d| !d.released).map(|d| d.divider)
    }

    /// The mouse, on a terminal of this `area`. Dragging a divider resizes
    /// its pane (the core hears of it on release), double-clicking one puts
    /// it back. In the settings a click works the table and the themes. The wheel is the arrow keys, as terminals make it for
    /// programs that don't take the mouse.
    pub fn on_mouse(&mut self, event: MouseEvent, area: Rect, now: Instant) -> Vec<Action> {
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let grabbed = crate::ui::live_panes(self, area).and_then(|p| p.divider(at));
                let Some(divider) = grabbed else {
                    self.pressed = None;
                    return match self.items() {
                        Some(items) => self.press_item(at, &items),
                        None => self.place_at(at),
                    };
                };
                let double = self.pressed.take().is_some_and(|(before, t)| {
                    before == divider && now.duration_since(t) <= DOUBLE_CLICK
                });
                if double {
                    self.drag = None;
                    return vec![match divider {
                        Divider::Plan => command(CommandId::ResetSplit),
                        Divider::Pane(pane, _) => set_pane_size(pane, None),
                    }];
                }
                self.pressed = Some((divider, now));
                self.drag = Some(Drag {
                    divider,
                    size: None,
                    released: false,
                });
                Vec::new()
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(divider) = self.dragging() {
                    let size = crate::ui::live_panes(self, area)
                        .and_then(|p| p.size_at(divider, Some(at)));
                    if let (Some(size), Some(drag)) = (size, &mut self.drag) {
                        drag.size = Some(size);
                        self.pressed = None;
                    }
                }
                Vec::new()
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(divider) = self.dragging() else {
                    return Vec::new();
                };
                // The size of the pane as drawn: past its minimum the
                // pointer goes on, the divider doesn't.
                let size = crate::ui::live_panes(self, area)
                    .and_then(|p| p.size_at(divider, None))
                    .filter(|_| self.drag.is_some_and(|d| d.size.is_some()));
                self.drag = size.map(|size| Drag {
                    divider,
                    size: Some(size),
                    released: true,
                });
                size.map(|size| match divider {
                    Divider::Plan => {
                        Action::Send(Event::Nav(NavEvent::SetPlanShare { percent: size }))
                    }
                    Divider::Pane(pane, _) => set_pane_size(pane, Some(size)),
                })
                .into_iter()
                .collect()
            }
            MouseEventKind::ScrollDown => self.on_key(KeyCode::Down.into()),
            MouseEventKind::ScrollUp => self.on_key(KeyCode::Up.into()),
            _ => Vec::new(),
        }
    }

    /// A click on the settings (or welcome) screen: the line under it gets
    /// the highlight, and a part of the table or a theme does its thing.
    fn press_item(&mut self, at: Position, items: &[Item]) -> Vec<Action> {
        if self.vm.dialog.is_some() || self.input.is_some() {
            return Vec::new();
        }
        let hit = {
            let lines = self.lines.borrow();
            // A cell's part lies over its line.
            let hit = lines.iter().rev().find(|(area, _)| area.contains(at));
            hit.map(|(_, pressed)| *pressed)
        };
        let Some(Pressed { line, cell }) = hit else {
            return Vec::new();
        };
        let Some(&i) = settings::actionable(items).get(line) else {
            return Vec::new();
        };
        self.cursor = line;
        let act = match cell {
            Some((cell, part)) => {
                self.cell = cell;
                let cell = items[i].cells.get(cell);
                cell.and_then(|c| c.clicks.get(part)).cloned()
            }
            None => items[i].click().cloned(),
        };
        act.map_or_else(Vec::new, |act| self.activate(act))
    }

    /// A click while a task is being placed: on a list, a day or a tree
    /// entry, that is where it goes.
    fn place_at(&self, at: Position) -> Vec<Action> {
        if self.vm.placing.is_none() {
            return Vec::new();
        }
        let event = match placing::spot_at(self, at) {
            Some(Spot::List(list)) => Event::Nav(NavEvent::PlaceIn { list }),
            Some(Spot::Entry(row)) => Event::Pointer(PointerEvent::Click {
                row,
                modifiers: Modifiers::default(),
            }),
            None => return Vec::new(),
        };
        vec![Action::Send(event)]
    }

    /// Text pasted into the terminal (bracketed paste).
    pub fn on_paste(&mut self, text: &str) -> Vec<Action> {
        if let Some(input) = &mut self.input {
            let multiline = matches!(&self.vm.editing, Some(e) if e.multiline);
            for c in text.chars() {
                match c {
                    '\n' if multiline => input.editor.insert('\n'),
                    '\r' => {}
                    '\n' | '\t' => input.editor.insert(' '),
                    c => input.editor.insert(c),
                }
            }
            return self.after_typing();
        }
        let form = match (&mut self.project, &mut self.rule) {
            (Some(p), _) => match p.field {
                crate::forms::ProjectField::Title => Some(&mut p.title),
                crate::forms::ProjectField::Icon => Some(&mut p.icon),
                crate::forms::ProjectField::Custom => Some(&mut p.custom),
                _ => None,
            },
            (None, Some(r)) if r.field == crate::forms::RuleField::Until => Some(&mut r.until),
            _ => None,
        };
        if let Some(editor) = form {
            for c in text.chars().filter(|c| !c.is_control()) {
                editor.insert(c);
            }
        }
        Vec::new()
    }

    /// Handles one key press.
    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        if self.input.is_some() {
            return self.on_text_key(key);
        }
        if let Some(actions) = self.on_dialog_key(key) {
            return actions;
        }
        let Some(name) = key_string(&key) else {
            return Vec::new();
        };
        let resolved = self.keys.feed(&self.config.keymap, &name);
        match &self.vm.overlay {
            Some(OverlayVm::Settings(s)) => {
                let items = settings::items(&self.vm, s);
                return self.on_items_key(resolved, &name, &items);
            }
            Some(OverlayVm::Help { .. }) => match (resolved, key.code) {
                (Resolved::Command(CommandId::FocusDown), _) | (_, KeyCode::Down) => {
                    self.help_scroll += 1;
                    return Vec::new();
                }
                (Resolved::Command(CommandId::FocusUp), _) | (_, KeyCode::Up) => {
                    self.help_scroll = self.help_scroll.saturating_sub(1);
                    return Vec::new();
                }
                (_, KeyCode::PageDown) => {
                    self.help_scroll += 10;
                    return Vec::new();
                }
                (_, KeyCode::PageUp) => {
                    self.help_scroll = self.help_scroll.saturating_sub(10);
                    return Vec::new();
                }
                _ => {}
            },
            None if self.vm.phase == Phase::Welcome => {
                let items = settings::welcome(self.debug);
                return self.on_items_key(resolved, &name, &items);
            }
            _ => {}
        }
        match resolved {
            Resolved::Command(CommandId::Search)
                if matches!(self.vm.overlay, Some(OverlayVm::Search { .. })) =>
            {
                // Back into the open search's box.
                self.search_left = false;
                let query = match &self.vm.overlay {
                    Some(OverlayVm::Search { query, .. }) => query.clone(),
                    _ => String::new(),
                };
                self.input = Some(Input {
                    target: Target::Search,
                    editor: LineEditor::new(&query),
                });
                Vec::new()
            }
            other => self.resolved(other, &name),
        }
    }

    fn resolved(&self, resolved: Resolved, name: &str) -> Vec<Action> {
        match resolved {
            Resolved::Command(c) => vec![command(c)],
            Resolved::Pending => Vec::new(),
            Resolved::Unbound if QUIT_KEYS.contains(&name) => vec![Action::Quit],
            Resolved::Unbound => Vec::new(),
        }
    }

    /// The settings overlay or the welcome screen: the cursor moves over
    /// the lines that do something, Enter does it, other commands go to the
    /// core (Esc closes the overlay there).
    fn on_items_key(&mut self, resolved: Resolved, name: &str, items: &[Item]) -> Vec<Action> {
        let acts = settings::actionable(items);
        let at = self.cursor.min(acts.len().saturating_sub(1));
        let item = acts.get(at).map(|&i| &items[i]);
        let cell = item.and_then(|i| settings::cell(i, self.cell));
        if let Some((less, more)) = cell.and_then(|c| c.steps.clone()) {
            let step = match name {
                "-" => Some(less),
                "+" => Some(more),
                _ => None,
            };
            if let Some(event) = step {
                self.keys.clear();
                return vec![Action::Send(Event::Settings(event))];
            }
        }
        match resolved {
            Resolved::Command(CommandId::FocusDown) => {
                self.cursor = (self.cursor + 1).min(acts.len().saturating_sub(1));
                Vec::new()
            }
            Resolved::Command(CommandId::FocusUp) => {
                self.cursor = self.cursor.saturating_sub(1);
                Vec::new()
            }
            Resolved::Command(c @ (CommandId::FocusLeft | CommandId::FocusRight))
                if cell.is_some() =>
            {
                let last = item.map_or(0, |i| i.cells.len() - 1);
                let now = self.cell.min(last);
                self.cell = if c == CommandId::FocusLeft {
                    now.saturating_sub(1)
                } else {
                    (now + 1).min(last)
                };
                Vec::new()
            }
            Resolved::Command(CommandId::Open) => {
                let act = cell.map(|c| &c.act).or(item.and_then(|i| i.act.as_ref()));
                match act.cloned() {
                    Some(act) => self.activate(act),
                    None => Vec::new(),
                }
            }
            other => self.resolved(other, name),
        }
    }

    fn activate(&mut self, act: Act) -> Vec<Action> {
        match act {
            Act::Send(e) => vec![Action::Send(Event::Settings(e))],
            Act::Prompt(prompt, seed) => {
                self.input = Some(Input {
                    target: Target::Prompt(prompt),
                    editor: LineEditor::new(&seed),
                });
                Vec::new()
            }
        }
    }

    /// Dialogs answered with their own events rather than commands: a
    /// confirmation (Enter/y, Esc/n), the date picker (its shortcuts by
    /// number, the arrows and Enter, Tab to type a date, `x` clears) and the
    /// two forms. List dialogs take commands (`j`/`k`, Enter, Esc; the
    /// action menu forwards any other command to its rows).
    fn on_dialog_key(&mut self, key: KeyEvent) -> Option<Vec<Action>> {
        let dialog = |event| Some(vec![Action::Send(Event::Dialog(event))]);
        let form_answer = |answer: FormKey, event: DialogEvent| match answer {
            FormKey::Submit => Some(vec![Action::Send(Event::Dialog(event))]),
            FormKey::Cancel => Some(vec![Action::Send(Event::Dialog(DialogEvent::Cancel))]),
            FormKey::Changed | FormKey::Ignored => Some(Vec::new()),
        };
        match &self.vm.dialog {
            Some(DialogVm::Confirm { .. }) => match key.code {
                KeyCode::Enter | KeyCode::Char('y') => dialog(DialogEvent::Confirm),
                KeyCode::Esc | KeyCode::Char('n') => dialog(DialogEvent::Cancel),
                _ => Some(Vec::new()),
            },
            Some(DialogVm::Date { quick, .. }) => {
                let quick = quick.clone();
                let pick = |i: usize| {
                    quick.get(i).and_then(|q| {
                        dialog(DialogEvent::Date {
                            date: Some(q.date.clone()),
                        })
                    })
                };
                let name = key_string(&key).unwrap_or_default();
                let command = self.config.keymap.command_for(&name);
                match (key.code, command) {
                    (KeyCode::Char(c @ '1'..='9'), _) => {
                        Some(pick(c as usize - '1' as usize).unwrap_or_default())
                    }
                    (KeyCode::Enter, _) | (_, Some(CommandId::Open)) => {
                        Some(pick(self.date_highlight).unwrap_or_default())
                    }
                    (KeyCode::Down, _) | (_, Some(CommandId::FocusDown)) => {
                        self.date_highlight =
                            (self.date_highlight + 1).min(quick.len().saturating_sub(1));
                        Some(Vec::new())
                    }
                    (KeyCode::Up, _) | (_, Some(CommandId::FocusUp)) => {
                        self.date_highlight = self.date_highlight.saturating_sub(1);
                        Some(Vec::new())
                    }
                    (KeyCode::Tab | KeyCode::Char('/' | ':'), _) => {
                        self.input = Some(Input {
                            target: Target::Date,
                            editor: LineEditor::default(),
                        });
                        Some(Vec::new())
                    }
                    (KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace, _) => {
                        dialog(DialogEvent::Date { date: None })
                    }
                    (KeyCode::Esc, _) => dialog(DialogEvent::Cancel),
                    _ => Some(Vec::new()),
                }
            }
            Some(DialogVm::Rule { .. }) => {
                let form = self.rule.as_mut()?;
                let answer = form.handle(&key);
                form_answer(answer, DialogEvent::Rule { rule: form.spec() })
            }
            Some(DialogVm::Project { .. }) => {
                let form = self.project.as_mut()?;
                let answer = form.handle(&key);
                form_answer(answer, DialogEvent::Project { form: form.form() })
            }
            _ => None,
        }
    }

    fn on_text_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(input) = &mut self.input else {
            return Vec::new();
        };
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let send = |e| vec![Action::Send(e)];
        match (&input.target, key.code) {
            (Target::Editor(..), KeyCode::Esc) => return send(Event::Edit(EditEvent::Cancel)),
            (Target::Editor(kind, _), KeyCode::Enter) if !alt => {
                let text = input.editor.text().to_owned();
                // Enter in a checklist item saves it and opens the next.
                let event = if matches!(kind, EditKind::ChecklistItem | EditKind::NewChecklistItem)
                {
                    EditEvent::SubmitAndNext { text }
                } else {
                    EditEvent::Submit { text }
                };
                return send(Event::Edit(event));
            }
            (Target::Search, KeyCode::Esc) => {
                self.input = None;
                return vec![command(CommandId::Escape)];
            }
            // Enter leaves the box: keys then act on the results.
            (Target::Search, KeyCode::Enter | KeyCode::Down) => {
                self.input = None;
                self.search_left = true;
                return Vec::new();
            }
            (Target::Filter, KeyCode::Esc) => return vec![command(CommandId::Escape)],
            (Target::Filter, KeyCode::Enter) => return vec![command(CommandId::Open)],
            (Target::Filter, KeyCode::Down) => return vec![command(CommandId::FocusDown)],
            (Target::Filter, KeyCode::Up) => return vec![command(CommandId::FocusUp)],
            (Target::Date, KeyCode::Esc) => {
                self.input = None;
                return Vec::new();
            }
            (Target::Date, KeyCode::Enter) => {
                let date = input.editor.text().trim().to_owned();
                return send(Event::Dialog(DialogEvent::Date { date: Some(date) }));
            }
            (Target::Prompt(_), KeyCode::Esc) => {
                self.input = None;
                return Vec::new();
            }
            (Target::Prompt(prompt), KeyCode::Enter) => {
                let prompt = prompt.clone();
                let text = input.editor.text().to_owned();
                self.input = None;
                return match prompt.submit(&text, &self.vm) {
                    Answer::Send(event) => send(event),
                    Answer::Next(next, seed) => {
                        self.input = Some(Input {
                            target: Target::Prompt(next),
                            editor: LineEditor::new(&seed),
                        });
                        Vec::new()
                    }
                };
            }
            _ => {}
        }
        let multiline = matches!(input.target, Target::Editor(..))
            && matches!(&self.vm.editing, Some(e) if e.multiline);
        match input.editor.handle(&key, multiline) {
            Edited::Changed => self.after_typing(),
            Edited::Moved | Edited::Ignored => Vec::new(),
        }
    }

    /// What the core hears about typed text: the search query, list
    /// filters and the capture preview follow every keystroke.
    fn after_typing(&self) -> Vec<Action> {
        let Some(input) = &self.input else {
            return Vec::new();
        };
        let text = input.editor.text().to_owned();
        match &input.target {
            Target::Search => vec![Action::Send(Event::Nav(NavEvent::SearchQuery {
                query: text,
            }))],
            Target::Editor(EditKind::Capture, _) | Target::Filter => {
                vec![Action::Send(Event::Dialog(DialogEvent::Filter { text }))]
            }
            _ => Vec::new(),
        }
    }

    /// Whether the core has loaded.
    pub fn loaded(&self) -> bool {
        self.vm.phase != Phase::Loading
    }

    /// The settings or welcome lines on screen now, if any.
    pub fn items(&self) -> Option<Vec<Item>> {
        match &self.vm.overlay {
            Some(OverlayVm::Settings(s)) => Some(settings::items(&self.vm, s)),
            None if self.vm.phase == Phase::Welcome => Some(settings::welcome(self.debug)),
            _ => None,
        }
    }
}

/// The first field of a rule form (after its frequency changed under a
/// kept cursor).
fn first_field(form: &RuleForm) -> crate::forms::RuleField {
    form.fields()[0]
}

fn command(command: CommandId) -> Action {
    Action::Send(Event::Command { command })
}

fn set_pane_size(pane: PaneId, permille: Option<u32>) -> Action {
    Action::Send(Event::Nav(NavEvent::SetPaneSize { pane, permille }))
}

/// The view before the core's first render.
pub fn loading() -> ViewModel {
    iwilldo_runtime::loading_view()
}

#[cfg(test)]
mod tests;
