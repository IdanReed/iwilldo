//! Spike core tests: a fake shell answers Store from an in-memory replica
//! (shared between "processes" when a test needs two) and parks HTTP.

use std::sync::{Arc, Mutex};

use crux_core::{App, Command};
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};

use crate::{
    CommandId, Effect, Event, IWillDo, ListId, Model, StoreOperation, StoreResult, TaskRow,
    ViewModel,
};

type Replica = Arc<Mutex<Vec<TaskRow>>>;

struct Shell {
    app: IWillDo,
    model: Model,
    replica: Replica,
    commands: Vec<Command<Effect, Event>>,
    http: Vec<crux_core::Request<HttpRequest>>,
    puts: usize,
}

impl Shell {
    fn new(replica: Replica, node: u64) -> Self {
        let mut shell = Shell {
            app: IWillDo,
            model: Model::default(),
            replica,
            commands: Vec::new(),
            http: Vec::new(),
            puts: 0,
        };
        shell.send(Event::Start { node });
        shell
    }

    fn send(&mut self, event: Event) {
        let command = self.app.update(event, &mut self.model);
        self.commands.push(command);
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..1000 {
            let mut effects = Vec::new();
            let mut events = Vec::new();
            for command in &mut self.commands {
                effects.extend(command.effects());
                events.extend(command.events());
            }
            self.commands.retain_mut(|c| !c.is_done());
            if effects.is_empty() && events.is_empty() {
                return;
            }
            for effect in effects {
                self.handle(effect);
            }
            for event in events {
                let command = self.app.update(event, &mut self.model);
                self.commands.push(command);
            }
        }
        panic!("the core did not settle");
    }

    fn handle(&mut self, effect: Effect) {
        match effect {
            Effect::Render(_) => {}
            Effect::Store(mut request) => {
                let output = {
                    let mut replica = self.replica.lock().unwrap();
                    match &request.operation {
                        StoreOperation::Load => StoreResult::Loaded {
                            rows: replica.clone(),
                        },
                        StoreOperation::Put { rows } => {
                            self.puts += 1;
                            for row in rows {
                                match replica.iter_mut().find(|r| r.id == row.id) {
                                    Some(r) => *r = row.clone(),
                                    None => replica.push(row.clone()),
                                }
                            }
                            StoreResult::Written
                        }
                    }
                };
                request.resolve(output).expect("store resolves");
            }
            Effect::Http(request) => self.http.push(request),
        }
    }

    fn view(&self) -> ViewModel {
        self.app.view(&self.model)
    }

    fn titles(&self, list: ListId) -> Vec<String> {
        self.view()
            .lists
            .into_iter()
            .find(|l| l.id == list)
            .unwrap()
            .tasks
            .into_iter()
            .map(|t| t.title)
            .collect()
    }

    fn focused(&self) -> Option<String> {
        self.view()
            .lists
            .into_iter()
            .flat_map(|l| l.tasks)
            .find(|t| t.focused)
            .map(|t| t.title)
    }

    fn add(&mut self, list: ListId, titles: &[&str]) {
        for t in titles {
            self.send(Event::Add {
                list,
                title: (*t).to_owned(),
            });
        }
    }

    fn command(&mut self, command: CommandId) {
        self.send(Event::Command { command });
    }
}

fn fresh() -> Shell {
    Shell::new(Replica::default(), 1)
}

#[test]
fn start_loads_the_replica() {
    let replica = Replica::default();
    replica.lock().unwrap().push(TaskRow {
        id: "x".into(),
        title: "stored".into(),
        done: true,
        list: ListId::Today,
        ord: 0,
    });
    let shell = Shell::new(replica, 1);
    let vm = shell.view();
    assert!(vm.loaded);
    assert_eq!(shell.titles(ListId::Today), ["stored"]);
    assert!(vm.lists[1].tasks[0].done);
}

#[test]
fn edits_before_the_load_are_queued() {
    let mut app_model = Model::default();
    let app = IWillDo;
    // Start's Load is not answered yet when Add arrives.
    let _ = app.update(Event::Start { node: 7 }, &mut app_model);
    let _ = app.update(
        Event::Add {
            list: ListId::Inbox,
            title: "early".into(),
        },
        &mut app_model,
    );
    assert!(app.view(&app_model).lists[0].tasks.is_empty());
    let _ = app.update(
        Event::internal(crate::Internal::Loaded(StoreResult::Loaded {
            rows: vec![],
        })),
        &mut app_model,
    );
    assert_eq!(app.view(&app_model).lists[0].tasks[0].title, "early");
}

#[test]
fn add_appends_persists_and_focuses() {
    let mut shell = fresh();
    shell.add(ListId::Inbox, &["a", "b", "  ", "c"]);
    assert_eq!(shell.titles(ListId::Inbox), ["a", "b", "c"]);
    assert_eq!(shell.replica.lock().unwrap().len(), 3);
    assert_eq!(shell.focused().as_deref(), Some("c"));
}

#[test]
fn ids_from_two_nodes_do_not_collide() {
    let replica = Replica::default();
    let mut one = Shell::new(replica.clone(), 1);
    let mut two = Shell::new(replica.clone(), 2);
    one.add(ListId::Inbox, &["from one"]);
    two.add(ListId::Inbox, &["from two"]);
    assert_eq!(replica.lock().unwrap().len(), 2);
}

#[test]
fn drag_within_a_list_counts_indices_before_the_drag() {
    let mut shell = fresh();
    shell.add(ListId::Inbox, &["a", "b", "c", "d"]);
    // Drop "a" between "c" and "d": index 3 in the list as displayed.
    shell.send(Event::Drag {
        from: ListId::Inbox,
        from_index: 0,
        to: ListId::Inbox,
        to_index: 3,
    });
    assert_eq!(shell.titles(ListId::Inbox), ["b", "c", "a", "d"]);
    // Drop "d" at the top.
    shell.send(Event::Drag {
        from: ListId::Inbox,
        from_index: 3,
        to: ListId::Inbox,
        to_index: 0,
    });
    assert_eq!(shell.titles(ListId::Inbox), ["d", "b", "c", "a"]);
}

#[test]
fn drag_across_lists_is_one_gesture() {
    let mut shell = fresh();
    shell.add(ListId::Inbox, &["a", "b"]);
    shell.add(ListId::Today, &["x", "y"]);
    let puts = shell.puts;
    shell.send(Event::Drag {
        from: ListId::Inbox,
        from_index: 1,
        to: ListId::Today,
        to_index: 1,
    });
    assert_eq!(shell.titles(ListId::Inbox), ["a"]);
    assert_eq!(shell.titles(ListId::Today), ["x", "b", "y"]);
    assert_eq!(shell.puts, puts + 1, "one write per gesture");
    assert_eq!(shell.focused().as_deref(), Some("b"));
    // Persisted: a second process sees the same layout.
    let other = Shell::new(shell.replica.clone(), 9);
    assert_eq!(other.titles(ListId::Today), ["x", "b", "y"]);
}

#[test]
fn drag_out_of_range_is_ignored_and_clamped() {
    let mut shell = fresh();
    shell.add(ListId::Inbox, &["a"]);
    shell.send(Event::Drag {
        from: ListId::Inbox,
        from_index: 5,
        to: ListId::Today,
        to_index: 0,
    });
    assert_eq!(shell.titles(ListId::Inbox), ["a"]);
    shell.send(Event::Drag {
        from: ListId::Inbox,
        from_index: 0,
        to: ListId::Today,
        to_index: 99,
    });
    assert_eq!(shell.titles(ListId::Today), ["a"]);
}

#[test]
fn commands_move_focus_and_tasks() {
    let mut shell = fresh();
    shell.add(ListId::Inbox, &["a", "b", "c"]);
    shell.add(ListId::Today, &["x"]);
    shell.send(Event::Focus { id: String::new() });
    assert_eq!(shell.focused().as_deref(), Some("x"), "unknown id ignored");

    shell.command(CommandId::FocusOtherList);
    assert_eq!(shell.focused().as_deref(), Some("a"));
    shell.command(CommandId::FocusNext);
    assert_eq!(shell.focused().as_deref(), Some("b"));
    shell.command(CommandId::MoveUp);
    assert_eq!(shell.titles(ListId::Inbox), ["b", "a", "c"]);
    shell.command(CommandId::MoveUp);
    assert_eq!(shell.titles(ListId::Inbox), ["b", "a", "c"], "top stays");
    shell.command(CommandId::MoveDown);
    shell.command(CommandId::MoveDown);
    assert_eq!(shell.titles(ListId::Inbox), ["a", "c", "b"]);
    shell.command(CommandId::FocusPrev);
    assert_eq!(shell.focused().as_deref(), Some("c"));
    shell.command(CommandId::ToggleDone);
    assert!(shell.view().lists[0].tasks[1].done);
    shell.command(CommandId::MoveToOtherList);
    assert_eq!(shell.titles(ListId::Today), ["x", "c"]);
    assert_eq!(shell.titles(ListId::Inbox), ["a", "b"]);
}

#[test]
fn replica_changed_reloads_another_process_write() {
    let replica = Replica::default();
    let mut tui = Shell::new(replica.clone(), 1);
    let mut cli = Shell::new(replica.clone(), 2);
    cli.add(ListId::Inbox, &["captured"]);
    assert!(tui.titles(ListId::Inbox).is_empty());
    tui.send(Event::ReplicaChanged);
    assert_eq!(tui.titles(ListId::Inbox), ["captured"]);
}

#[test]
fn check_server_is_one_get() {
    let mut shell = fresh();
    shell.send(Event::CheckServer {
        base_url: "http://127.0.0.1:9/".into(),
    });
    assert_eq!(shell.http.len(), 1);
    let mut request = shell.http.pop().unwrap();
    assert_eq!(request.operation.method, "GET");
    assert_eq!(request.operation.url, "http://127.0.0.1:9/api/health");
    request
        .resolve(HttpResult::Ok(HttpResponse::ok().body("ok\n").build()))
        .expect("http resolves");
    // The resolved task now has an event to deliver.
    shell.settle();
    assert_eq!(shell.view().server, "ok: ok");

    shell.send(Event::CheckServer {
        base_url: "not a url".into(),
    });
    assert!(shell.http.is_empty());
    assert!(shell.view().server.starts_with("error: invalid URL"));
}

#[test]
fn command_ids_have_stable_config_names() {
    let names: Vec<String> = [
        CommandId::FocusNext,
        CommandId::MoveToOtherList,
        CommandId::ToggleDone,
    ]
    .iter()
    .map(|c| serde_json::to_string(c).unwrap())
    .collect();
    assert_eq!(
        names,
        [
            "\"focus_next\"",
            "\"move_to_other_list\"",
            "\"toggle_done\""
        ]
    );
}
