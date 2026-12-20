//! The IWillDo Crux core (`iwilldo-core`).
//!
//! **M0: this is the S2 spike core**, the contract the spike shells build
//! against: two task lists, the `Store` effect (rusqlite, handled in Rust),
//! one `Http` call, a command set for key bindings, and a drag gesture. The
//! real core (M2, track B1) replaces it behind the same rules:
//!
//! - the core owns behaviour; shells render the [`ViewModel`] and perform
//!   effects, and report gestures ([`Event::Drag`]) and commands
//!   ([`Event::Command`]) without deciding what they mean;
//! - every `Command` task awaits one request and then sends one event
//!   (Crux #577; Idid ADR 0005 task discipline).

pub mod effects;
pub mod event;
pub mod view_model;

#[cfg(test)]
mod tests;

use crux_core::{App, Command, render::render};

pub use effects::{Effect, StoreOperation, StoreResult, TaskRow};
pub use event::{CommandId, Event, Internal, ListId};
pub use view_model::{ListVm, TaskVm, ViewModel};

type Cmd = Command<Effect, Event>;
type Http = crux_http::command::Http<Effect, Event>;

#[derive(Default)]
pub struct IWillDo;

#[derive(Default, Debug)]
pub struct Model {
    started: bool,
    loaded: bool,
    node: u64,
    counter: u64,
    rows: Vec<TaskRow>,
    focus: Option<String>,
    server: String,
    error: Option<String>,
    /// Shell events that arrived before the replica was loaded.
    queued: Vec<Event>,
}

impl App for IWillDo {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Cmd {
        dispatch(event, model).and(render())
    }

    fn view(&self, model: &Model) -> ViewModel {
        ViewModel {
            loaded: model.loaded,
            lists: ListId::ALL
                .iter()
                .map(|&id| ListVm {
                    id,
                    title: match id {
                        ListId::Inbox => "Inbox",
                        ListId::Today => "Today",
                    }
                    .to_owned(),
                    tasks: list(model, id)
                        .into_iter()
                        .map(|r| TaskVm {
                            id: r.id.clone(),
                            title: r.title.clone(),
                            done: r.done,
                            focused: model.focus.as_deref() == Some(r.id.as_str()),
                        })
                        .collect(),
                })
                .collect(),
            server: model.server.clone(),
            error: model.error.clone(),
        }
    }
}

fn dispatch(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::Internal(internal) => return on_internal(*internal, model),
        Event::Start { node } => {
            if model.started {
                return Command::done();
            }
            model.started = true;
            model.node = node;
            return load();
        }
        Event::CheckServer { base_url } => return check_server(&base_url, model),
        Event::ReplicaChanged => {
            return if model.loaded {
                load()
            } else {
                Command::done()
            };
        }
        e if !model.loaded => {
            model.queued.push(e);
            return Command::done();
        }
        _ => {}
    }
    match event {
        Event::Add { list, title } => add(list, title, model),
        Event::Toggle { id } => toggle(&id, model),
        Event::Focus { id } => {
            if model.rows.iter().any(|r| r.id == id) {
                model.focus = Some(id);
            }
            Command::done()
        }
        Event::Command { command } => on_command(command, model),
        Event::Drag {
            from,
            from_index,
            to,
            to_index,
        } => drag(from, from_index as usize, to, to_index as usize, model),
        Event::Start { .. }
        | Event::CheckServer { .. }
        | Event::ReplicaChanged
        | Event::Internal(_) => unreachable!("handled above"),
    }
}

fn load() -> Cmd {
    Command::request_from_shell(StoreOperation::Load)
        .then_send(|r| Event::internal(Internal::Loaded(r)))
}

fn put(rows: Vec<TaskRow>) -> Cmd {
    if rows.is_empty() {
        return Command::done();
    }
    Command::request_from_shell(StoreOperation::Put { rows })
        .then_send(|r| Event::internal(Internal::Written(r)))
}

fn on_internal(internal: Internal, model: &mut Model) -> Cmd {
    match internal {
        Internal::Loaded(StoreResult::Loaded { rows }) => {
            model.rows = rows;
            if model
                .focus
                .as_ref()
                .is_some_and(|f| !model.rows.iter().any(|r| &r.id == f))
            {
                model.focus = None;
            }
            model.loaded = true;
            let queued = std::mem::take(&mut model.queued);
            Command::all(queued.into_iter().map(|e| dispatch(e, model)))
        }
        Internal::Loaded(StoreResult::Error { message })
        | Internal::Written(StoreResult::Error { message }) => {
            model.error = Some(message);
            Command::done()
        }
        Internal::Loaded(StoreResult::Written) | Internal::Written(_) => Command::done(),
        Internal::Health(result) => {
            model.server = match result {
                Ok(body) => format!("ok: {}", body.trim()),
                Err(e) => format!("error: {e}"),
            };
            Command::done()
        }
    }
}

fn check_server(base_url: &str, model: &mut Model) -> Cmd {
    let url = format!("{}/api/health", base_url.trim_end_matches('/'));
    if crux_http::Url::parse(&url).is_err() {
        model.server = format!("error: invalid URL {base_url}");
        return Command::done();
    }
    Http::get(&url).expect_string().build().then_send(|r| {
        let outcome = match r {
            Ok(mut response) => Ok(response.take_body().unwrap_or_default()),
            Err(e) => Err(e.to_string()),
        };
        Event::internal(Internal::Health(outcome))
    })
}

/// The rows of `id`, in display order.
fn list(model: &Model, id: ListId) -> Vec<&TaskRow> {
    let mut rows: Vec<&TaskRow> = model.rows.iter().filter(|r| r.list == id).collect();
    rows.sort_by(|a, b| a.ord.cmp(&b.ord).then_with(|| a.id.cmp(&b.id)));
    rows
}

fn ids(model: &Model, id: ListId) -> Vec<String> {
    list(model, id).into_iter().map(|r| r.id.clone()).collect()
}

fn row_mut<'a>(model: &'a mut Model, id: &str) -> Option<&'a mut TaskRow> {
    model.rows.iter_mut().find(|r| r.id == id)
}

fn add(list_id: ListId, title: String, model: &mut Model) -> Cmd {
    let title = title.trim();
    if title.is_empty() {
        return Command::done();
    }
    model.counter += 1;
    let id = format!("{:016x}-{:x}", model.node, model.counter);
    let ord = list(model, list_id).last().map_or(0, |r| r.ord + 1);
    let row = TaskRow {
        id: id.clone(),
        title: title.to_owned(),
        done: false,
        list: list_id,
        ord,
    };
    model.rows.push(row.clone());
    model.focus = Some(id);
    put(vec![row])
}

fn toggle(id: &str, model: &mut Model) -> Cmd {
    match row_mut(model, id) {
        Some(row) => {
            row.done = !row.done;
            let row = row.clone();
            put(vec![row])
        }
        None => Command::done(),
    }
}

/// Lays `order` out as list `list_id`, positions 0.., and returns the rows
/// whose list or position changed.
fn relayout(model: &mut Model, list_id: ListId, order: &[String]) -> Vec<TaskRow> {
    let mut changed = Vec::new();
    for (i, id) in order.iter().enumerate() {
        if let Some(row) = row_mut(model, id)
            && (row.list != list_id || row.ord != i as i64)
        {
            row.list = list_id;
            row.ord = i as i64;
            changed.push(row.clone());
        }
    }
    changed
}

/// Moves `id` to `to_index` of `to` (an index into `to` after `id` left its
/// own list), and writes what changed.
fn move_task(id: &str, to: ListId, to_index: usize, model: &mut Model) -> Cmd {
    let Some(from) = model.rows.iter().find(|r| r.id == id).map(|r| r.list) else {
        return Command::done();
    };
    let mut source = ids(model, from);
    source.retain(|x| x != id);
    let mut target = if from == to {
        source.clone()
    } else {
        ids(model, to)
    };
    target.insert(to_index.min(target.len()), id.to_owned());
    let mut changed = Vec::new();
    if from != to {
        changed.extend(relayout(model, from, &source));
    }
    changed.extend(relayout(model, to, &target));
    model.focus = Some(id.to_owned());
    put(changed)
}

fn drag(from: ListId, from_index: usize, to: ListId, to_index: usize, model: &mut Model) -> Cmd {
    let Some(id) = ids(model, from).get(from_index).cloned() else {
        return Command::done();
    };
    // `to_index` counts the list as displayed before the drag: in the same
    // list, the dragged row itself sits above a target below it.
    let index = if from == to && to_index > from_index {
        to_index - 1
    } else {
        to_index
    };
    move_task(&id, to, index, model)
}

fn on_command(command: CommandId, model: &mut Model) -> Cmd {
    let focused = model
        .focus
        .as_ref()
        .and_then(|f| model.rows.iter().find(|r| &r.id == f))
        .map(|r| (r.id.clone(), r.list));
    let Some((id, list_id)) = focused else {
        // Nothing focused: any focus command lands on the first task.
        if matches!(
            command,
            CommandId::FocusNext | CommandId::FocusPrev | CommandId::FocusOtherList
        ) {
            model.focus = ListId::ALL
                .iter()
                .find_map(|&l| ids(model, l).into_iter().next());
        }
        return Command::done();
    };
    let order = ids(model, list_id);
    let pos = order.iter().position(|x| *x == id).unwrap_or(0);
    match command {
        CommandId::FocusNext => {
            if let Some(next) = order.get(pos + 1) {
                model.focus = Some(next.clone());
            }
            Command::done()
        }
        CommandId::FocusPrev => {
            if pos > 0 {
                model.focus = Some(order[pos - 1].clone());
            }
            Command::done()
        }
        CommandId::FocusOtherList => {
            if let Some(first) = ids(model, list_id.other()).into_iter().next() {
                model.focus = Some(first);
            }
            Command::done()
        }
        CommandId::ToggleDone => toggle(&id, model),
        CommandId::MoveUp if pos > 0 => move_task(&id, list_id, pos - 1, model),
        CommandId::MoveDown if pos + 1 < order.len() => move_task(&id, list_id, pos + 1, model),
        CommandId::MoveUp | CommandId::MoveDown => Command::done(),
        CommandId::MoveToOtherList => {
            let end = ids(model, list_id.other()).len();
            move_task(&id, list_id.other(), end, model)
        }
    }
}
