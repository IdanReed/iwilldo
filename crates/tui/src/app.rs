//! The TUI's state: the latest view model, the text being typed, and how
//! keys become core events. No behaviour lives here: keys map to the core's
//! commands through the shared keymap (`iwilldo-config`, sequences
//! included), text goes back as `EditEvent::Submit` / `DialogEvent::Filter` /
//! `NavEvent::SearchQuery`, and the core decides what any of it means.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use iwilldo_config::{Config, Resolved, Sequencer};
use iwilldo_core::{
    CommandId, Event, ViewModel,
    event::{DialogEvent, EditEvent, NavEvent, RowRef},
    view_model::{DialogVm, EditKind, OverlayVm, Phase},
};

use crate::keys::key_string;

/// Quits when the keymap doesn't bind it.
pub const QUIT_KEY: &str = "q";

/// What a key asks the shell to do.
#[derive(Debug)]
pub enum Action {
    Send(Event),
    Quit,
}

/// Text the user is typing into: the open editor, a list dialog's filter
/// or the search box. The core only sees it on submit (filters and search:
/// on every keystroke).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub target: Target,
    pub text: String,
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
}

pub struct App {
    pub vm: ViewModel,
    pub config: Config,
    pub keys: Sequencer,
    pub input: Option<Input>,
    /// Enter left the open search overlay's box: keys act on the results
    /// until `/` again (or the overlay closes).
    search_left: bool,
    /// Shell-level problems to show (config issues, a degraded watcher).
    pub notices: Vec<String>,
}

impl App {
    pub fn new(config: Config, notices: Vec<String>) -> App {
        App {
            vm: loading(),
            config,
            keys: Sequencer::default(),
            input: None,
            search_left: false,
            notices,
        }
    }

    /// Takes a new view model, opening or closing the text input to match.
    pub fn set_view(&mut self, vm: ViewModel) {
        self.vm = vm;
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
            (None, _, Some(OverlayVm::Search { query, .. })) => {
                // The search box stays open until Enter leaves it.
                match &self.input {
                    Some(Input {
                        target: Target::Search,
                        ..
                    }) => return,
                    _ if self.search_left => None,
                    _ => Some((Target::Search, query.clone())),
                }
            }
            _ => None,
        };
        if !matches!(self.vm.overlay, Some(OverlayVm::Search { .. })) {
            self.search_left = false;
        }
        match wanted {
            Some((target, text)) => {
                if self.input.as_ref().is_none_or(|i| i.target != target) {
                    self.input = Some(Input { target, text });
                }
            }
            None => self.input = None,
        }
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
        match self.keys.feed(&self.config.keymap, &name) {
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
                    text: query,
                });
                Vec::new()
            }
            Resolved::Command(c) => vec![command(c)],
            Resolved::Pending => Vec::new(),
            Resolved::Unbound if name == QUIT_KEY => vec![Action::Quit],
            Resolved::Unbound => Vec::new(),
        }
    }

    /// Dialogs answered with their own events rather than commands: a
    /// confirmation (Enter/y, Esc/n), the date picker (its shortcuts by
    /// number, `x` clears), and the forms this minimal shell can't edit yet
    /// (Esc). List dialogs take commands (`j`/`k`, Enter, Esc).
    fn on_dialog_key(&mut self, key: KeyEvent) -> Option<Vec<Action>> {
        let dialog = |event| Some(vec![Action::Send(Event::Dialog(event))]);
        match (&self.vm.dialog, key.code) {
            (Some(DialogVm::Confirm { .. }), KeyCode::Enter | KeyCode::Char('y')) => {
                dialog(DialogEvent::Confirm)
            }
            (Some(DialogVm::Confirm { .. }), KeyCode::Esc | KeyCode::Char('n')) => {
                dialog(DialogEvent::Cancel)
            }
            (Some(DialogVm::Date { quick, .. }), KeyCode::Char(c @ '1'..='9')) => {
                let i = (c as usize) - ('1' as usize);
                quick.get(i).and_then(|q| {
                    dialog(DialogEvent::Date {
                        date: Some(q.date.clone()),
                    })
                })
            }
            (Some(DialogVm::Date { .. }), KeyCode::Char('x')) => {
                dialog(DialogEvent::Date { date: None })
            }
            (
                Some(DialogVm::Date { .. } | DialogVm::Rule { .. } | DialogVm::Project { .. }),
                KeyCode::Esc,
            ) => dialog(DialogEvent::Cancel),
            (Some(DialogVm::Confirm { .. } | DialogVm::Date { .. }), _) => Some(Vec::new()),
            _ => None,
        }
    }

    fn on_text_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(input) = &mut self.input else {
            return Vec::new();
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let mut changed = false;
        let mut out = Vec::new();
        match (&input.target, key.code) {
            (Target::Editor(..), KeyCode::Esc) => {
                out.push(Action::Send(Event::Edit(EditEvent::Cancel)));
            }
            (Target::Editor(..), KeyCode::Enter) if alt => {
                input.text.push('\n');
                changed = true;
            }
            (Target::Editor(..), KeyCode::Enter) => {
                let text = input.text.clone();
                out.push(Action::Send(Event::Edit(EditEvent::Submit { text })));
            }
            (Target::Search, KeyCode::Esc) => {
                self.input = None;
                return vec![command(CommandId::Escape)];
            }
            (Target::Filter, KeyCode::Esc) => return vec![command(CommandId::Escape)],
            (Target::Filter, KeyCode::Enter) => return vec![command(CommandId::Open)],
            (Target::Filter, KeyCode::Down) => return vec![command(CommandId::FocusDown)],
            (Target::Filter, KeyCode::Up) => return vec![command(CommandId::FocusUp)],
            // Enter leaves the box: keys then act on the results.
            (Target::Search, KeyCode::Enter | KeyCode::Down) => {
                self.input = None;
                self.search_left = true;
                return Vec::new();
            }
            (_, KeyCode::Backspace) => {
                changed = input.text.pop().is_some();
            }
            (_, KeyCode::Char('u')) if ctrl => {
                changed = !input.text.is_empty();
                input.text.clear();
            }
            (_, KeyCode::Char(c)) if !ctrl && !alt => {
                input.text.push(c);
                changed = true;
            }
            _ => {}
        }
        if changed {
            let text = input.text.clone();
            match &input.target {
                Target::Search => {
                    out.push(Action::Send(Event::Nav(NavEvent::SearchQuery {
                        query: text,
                    })));
                }
                // The capture preview and list filters follow every keystroke.
                Target::Editor(EditKind::Capture, _) | Target::Filter => {
                    out.push(Action::Send(Event::Dialog(DialogEvent::Filter { text })));
                }
                Target::Editor(..) => {}
            }
        }
        out
    }

    /// Whether the core has loaded.
    pub fn loaded(&self) -> bool {
        self.vm.phase != Phase::Loading
    }
}

fn command(command: CommandId) -> Action {
    Action::Send(Event::Command { command })
}

/// The view before the core's first render.
pub fn loading() -> ViewModel {
    use iwilldo_core::{
        event::{MobileTab, PlanMode, Source, ThemeChoice},
        view_model::{
            LayoutVm, PlanVm, SelectionVm, SourcesVm, SyncState, SyncVm, ThemeVm, TodayWidgetVm,
        },
    };
    ViewModel {
        phase: Phase::Loading,
        theme: ThemeVm {
            choice: ThemeChoice::System,
            dark: false,
        },
        space: None,
        sources: SourcesVm {
            entries: Vec::new(),
            selected: Source::Today,
            lists: Vec::new(),
        },
        plan: PlanVm {
            mode: PlanMode::TwoWeeks,
            title: String::new(),
            days: Vec::new(),
        },
        detail: None,
        editing: None,
        dialog: None,
        overlay: None,
        layout: LayoutVm {
            sources_visible: true,
            detail_visible: false,
            zen: false,
            mobile_tab: MobileTab::Plan,
            select_mode: false,
        },
        selection: SelectionVm {
            focus: None,
            label: String::new(),
            count: 0,
            actions: Vec::new(),
            clipboard: None,
        },
        sync: SyncVm {
            state: SyncState::SignedOut,
            label: String::new(),
            pending: 0,
        },
        toast: None,
        widget: TodayWidgetVm {
            title: String::new(),
            rows: Vec::new(),
            overdue: String::new(),
            empty: String::new(),
        },
    }
}

#[cfg(test)]
mod tests;
