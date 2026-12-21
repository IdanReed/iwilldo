//! Drives the FFI surface exactly as a shell would — bincode bytes in,
//! `process_effects` callbacks out, `resolve` for the shell-bound requests —
//! against real SQLite files.

use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use crux_core::bridge::{BincodeFfiFormat, EffectId, FfiFormat, Request};
use crux_http::{
    HttpError,
    protocol::{HttpRequest, HttpResponse, HttpResult},
};
use iwilldo_ffi::{CoreFfi, CruxShell, EffectFfi};
use iwilldo_spike_core::{CommandId, Event, ListId, ViewModel};

/// A shell that forwards every `process_effects` call.
struct RecordingShell(Sender<Vec<u8>>);

impl CruxShell for RecordingShell {
    fn process_effects(&self, bytes: Vec<u8>) {
        let _ = self.0.send(bytes);
    }
}

struct Shell {
    core: CoreFfi,
    effects: Receiver<Vec<u8>>,
    renders: usize,
    /// Http requests the core made, not yet answered.
    http: Vec<(EffectId, HttpRequest)>,
}

fn encode<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut bytes = Vec::new();
    BincodeFfiFormat::serialize(&mut bytes, value).unwrap();
    bytes
}

impl Shell {
    fn open(db: &Path) -> Self {
        let (tx, effects) = channel();
        let core = CoreFfi::new(
            Arc::new(RecordingShell(tx)),
            db.to_str().unwrap().to_owned(),
        );
        Shell {
            core,
            effects,
            renders: 0,
            http: Vec::new(),
        }
    }

    /// What a shell does on launch: `Start`, then wait for the replica.
    fn start(db: &Path, node: u64) -> Self {
        let mut shell = Shell::open(db);
        assert!(!shell.view().loaded);
        shell.send(&Event::Start { node });
        shell.wait("the replica loads", |vm| vm.loaded);
        shell
    }

    fn send(&mut self, event: &Event) {
        self.core.update(&encode(event));
    }

    /// Performs the effects that have arrived so far, waiting up to `wait`
    /// for the first.
    fn pump(&mut self, wait: Duration) {
        let mut timeout = wait;
        loop {
            let bytes = match self.effects.recv_timeout(timeout) {
                Ok(bytes) => bytes,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => panic!("core dropped"),
            };
            let batch: Vec<Request<EffectFfi>> =
                BincodeFfiFormat::deserialize(&bytes).expect("shell-visible effects decode");
            for Request { id, effect } in batch {
                match effect {
                    EffectFfi::Render(_) => self.renders += 1,
                    EffectFfi::Http(request) => self.http.push((id, request)),
                }
            }
            timeout = Duration::ZERO;
        }
    }

    /// Pumps effects until `done` holds for the view (or fails the test).
    fn wait(&mut self, what: &str, done: impl Fn(&ViewModel) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.pump(Duration::from_millis(20));
            if done(&self.view()) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting: {what}");
        }
    }

    /// Sends `event` and waits for its effects to settle.
    fn settle(&mut self, event: &Event) {
        self.send(event);
        // Every event renders; Store round trips render again.
        self.pump(Duration::from_millis(200));
    }

    fn view(&self) -> ViewModel {
        BincodeFfiFormat::deserialize(&self.core.view()).unwrap()
    }

    /// (title, done) of `list`, in display order.
    fn tasks(&self, list: ListId) -> Vec<(String, bool)> {
        self.view()
            .lists
            .into_iter()
            .find(|l| l.id == list)
            .unwrap()
            .tasks
            .into_iter()
            .map(|t| (t.title, t.done))
            .collect()
    }

    fn id_of(&self, title: &str) -> String {
        self.view()
            .lists
            .into_iter()
            .flat_map(|l| l.tasks)
            .find(|t| t.title == title)
            .unwrap_or_else(|| panic!("no task {title}"))
            .id
    }

    fn add(&mut self, list: ListId, title: &str) {
        self.send(&Event::Add {
            list,
            title: title.to_owned(),
        });
        self.wait(&format!("{title} is listed"), |vm| {
            vm.lists
                .iter()
                .any(|l| l.tasks.iter().any(|t| t.title == title))
        });
    }
}

fn owned(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
    rows.iter().map(|(t, d)| ((*t).to_owned(), *d)).collect()
}

#[test]
fn tasks_persist_across_cores_through_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("files/databases/iwilldo.db");
    let mut shell = Shell::start(&db, 1);
    assert!(shell.tasks(ListId::Inbox).is_empty());
    shell.add(ListId::Inbox, "Buy milk");
    shell.add(ListId::Inbox, "Call mum");
    let id = shell.id_of("Call mum");
    shell.send(&Event::Toggle { id });
    shell.wait("Call mum is done", |vm| {
        vm.lists[0]
            .tasks
            .iter()
            .any(|t| t.title == "Call mum" && t.done)
    });
    assert!(shell.renders > 0);
    // Drop right away: closing must flush the queued writes.
    drop(shell);

    // A new core: the rows can only come from the file.
    let shell = Shell::start(&db, 2);
    assert_eq!(
        shell.tasks(ListId::Inbox),
        owned(&[("Buy milk", false), ("Call mum", true)])
    );
    assert!(shell.view().error.is_none());
}

#[test]
fn a_drag_is_one_gesture_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("iwilldo.db");
    let mut shell = Shell::start(&db, 1);
    for title in ["a", "b"] {
        shell.add(ListId::Inbox, title);
    }
    for title in ["x", "y"] {
        shell.add(ListId::Today, title);
    }
    shell.send(&Event::Drag {
        from: ListId::Inbox,
        from_index: 1,
        to: ListId::Today,
        to_index: 1,
    });
    shell.wait("b moved to Today", |vm| vm.lists[1].tasks.len() == 3);
    shell.settle(&Event::Command {
        command: CommandId::ToggleDone,
    });
    let expected = owned(&[("x", false), ("b", true), ("y", false)]);
    assert_eq!(shell.tasks(ListId::Today), expected);
    drop(shell);

    let shell = Shell::start(&db, 2);
    assert_eq!(shell.tasks(ListId::Inbox), owned(&[("a", false)]));
    assert_eq!(shell.tasks(ListId::Today), expected);
}

#[test]
fn many_cores_can_come_and_go() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("iwilldo.db");
    for n in 0..10 {
        let mut shell = Shell::start(&db, n);
        assert_eq!(shell.tasks(ListId::Inbox).len(), n as usize);
        shell.add(ListId::Inbox, &format!("Task {n}"));
    }
}

#[test]
fn check_server_is_an_http_request_the_shell_resolves() {
    let dir = tempfile::tempdir().unwrap();
    let mut shell = Shell::start(&dir.path().join("iwilldo.db"), 1);
    shell.send(&Event::CheckServer {
        base_url: "http://127.0.0.1:10312/".to_owned(),
    });
    shell.pump(Duration::from_millis(200));
    let (id, request) = shell.http.pop().expect("one Http request");
    assert!(shell.http.is_empty());
    assert_eq!(request.method, "GET");
    assert_eq!(request.url, "http://127.0.0.1:10312/api/health");
    let response = HttpResult::Ok(HttpResponse::ok().body("ok\n").build());
    shell.core.resolve(id.0, &encode(&response));
    shell.wait("the server answered", |vm| vm.server == "ok: ok");

    // A transport failure is shown too.
    shell.send(&Event::CheckServer {
        base_url: "http://127.0.0.1:9".to_owned(),
    });
    shell.pump(Duration::from_millis(200));
    let (id, _) = shell.http.pop().expect("one Http request");
    let failure = HttpResult::Err(HttpError::Io("connection refused".to_owned()));
    shell.core.resolve(id.0, &encode(&failure));
    shell.wait("the failure is shown", |vm| {
        vm.server.starts_with("error:") && vm.server.contains("connection refused")
    });
}

#[test]
fn unusable_database_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    // The database path is a directory: every Store op answers Error.
    let mut shell = Shell::open(dir.path());
    shell.send(&Event::Start { node: 1 });
    shell.wait("the error is shown", |vm| vm.error.is_some());
    assert!(!shell.view().loaded);
}

/// The same byte fixtures as the Kotlin shell's `WireFormatTest`
/// (shells/android/app/src/test/.../WireFormatTest.kt) and the Swift shell's
/// `WireFormatTests` (shells/ios/Tests/IWillDoKitTests). Change all three
/// together.
#[test]
fn wire_format_fixtures() {
    // Event::Start = 0, node u64
    assert_eq!(
        encode(&Event::Start { node: 1 }),
        [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]
    );
    // Event::Add = 1, ListId::Today = 1, title "a" (u64 length + UTF-8)
    assert_eq!(
        encode(&Event::Add {
            list: ListId::Today,
            title: "a".to_owned()
        }),
        [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97]
    );
    // Event::Command = 3, CommandId::ToggleDone = 3
    assert_eq!(
        encode(&Event::Command {
            command: CommandId::ToggleDone
        }),
        [3, 0, 0, 0, 3, 0, 0, 0]
    );
    // Event::Drag = 5, Inbox = 0, from_index u32 1, Today = 1, to_index u32 2
    assert_eq!(
        encode(&Event::Drag {
            from: ListId::Inbox,
            from_index: 1,
            to: ListId::Today,
            to_index: 2
        }),
        [5, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]
    );
    // HttpResult::Ok = 0, status u16 200, no headers (u64 0), body "ok"
    assert_eq!(
        encode(&HttpResult::Ok(
            HttpResponse::status(200).body("ok").build()
        )),
        [
            0, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 111, 107
        ]
    );

    // What `process_effects` receives for one Http GET of "u" with id 3:
    // Vec len 1 (u64), id 3 (u32), Effect::Http = 1, method "GET", url "u",
    // no headers, empty body.
    let batch: Vec<Request<EffectFfi>> = BincodeFfiFormat::deserialize(&[
        1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 71, 69, 84, 1, 0,
        0, 0, 0, 0, 0, 0, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ])
    .unwrap();
    assert!(matches!(
        batch.as_slice(),
        [Request {
            id: EffectId(3),
            effect: EffectFfi::Http(HttpRequest { method, url, headers, body }),
        }] if method == "GET" && url == "u" && headers.is_empty() && body.is_empty()
    ));
}
