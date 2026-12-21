//! Runtime tests: real threads, a real SQLite file, a real local HTTP
//! listener. Two runtimes in one process stand in for two processes here
//! (each has its own connection); the multi-process test lives in
//! `iwilldo-tui`, next to the `iwilldo` binary.

use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use iwilldo_spike_core::{Event, ListId, ViewModel};

use crate::Runtime;

fn start(replica: &Path) -> (Runtime, Receiver<ViewModel>) {
    let (tx, rx) = mpsc::channel();
    let runtime = Runtime::start(replica, move |vm| {
        let _ = tx.send(vm);
    })
    .unwrap();
    runtime.start_core();
    runtime.flush();
    (runtime, rx)
}

fn titles(vm: &ViewModel, list: ListId) -> Vec<String> {
    vm.lists
        .iter()
        .find(|l| l.id == list)
        .map(|l| l.tasks.iter().map(|t| t.title.clone()).collect())
        .unwrap_or_default()
}

fn add(runtime: &Runtime, list: ListId, title: &str) {
    runtime.send(Event::Add {
        list,
        title: title.to_owned(),
    });
}

#[test]
fn writes_persist_across_runtimes() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("p/replica.db");
    {
        let (rt, _rx) = start(&replica);
        add(&rt, ListId::Inbox, "first");
        add(&rt, ListId::Today, "second");
        rt.flush();
        assert_eq!(titles(&rt.view(), ListId::Inbox), ["first"]);
    }
    let (rt, _rx) = start(&replica);
    let vm = rt.view();
    assert!(vm.loaded);
    assert_eq!(titles(&vm, ListId::Inbox), ["first"]);
    assert_eq!(titles(&vm, ListId::Today), ["second"]);
    assert_eq!(vm.error, None);
}

#[test]
fn renders_reach_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, rx) = start(&dir.path().join("replica.db"));
    add(&rt, ListId::Inbox, "rendered");
    rt.flush();
    let last = rx.try_iter().last().expect("at least one render");
    assert_eq!(titles(&last, ListId::Inbox), ["rendered"]);
}

#[test]
fn another_runtimes_commit_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    let (watcher, rx) = start(&replica);
    assert_eq!(watcher.watcher_degraded(), None);
    let (writer, _wrx) = start(&replica);
    let t0 = Instant::now();
    add(&writer, ListId::Today, "from elsewhere");
    writer.flush();
    loop {
        let vm = rx
            .recv_timeout(Duration::from_secs(1).saturating_sub(t0.elapsed()))
            .expect("the watcher's runtime re-rendered within 1 s");
        if titles(&vm, ListId::Today) == ["from elsewhere"] {
            break;
        }
    }
}

#[test]
fn a_load_racing_our_own_write_does_not_hide_it() {
    // ReplicaChanged queues a load ahead of the Add's write; the load's rows
    // lack the new task, so without the runtime's reload-after-write guard
    // the task would vanish from the view until the next foreign commit.
    let dir = tempfile::tempdir().unwrap();
    let (rt, _rx) = start(&dir.path().join("replica.db"));
    for i in 0..50 {
        rt.send(Event::ReplicaChanged);
        add(&rt, ListId::Inbox, &format!("t{i}"));
    }
    rt.flush();
    assert_eq!(titles(&rt.view(), ListId::Inbox).len(), 50);
}

#[test]
fn sync_lock_is_single_flight_per_replica_dir() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    let (a, _) = start(&replica);
    let (b, _) = start(&replica);
    let held = a.try_sync_lock().unwrap().expect("free");
    assert!(b.try_sync_lock().unwrap().is_none());
    drop(held);
    assert!(b.try_sync_lock().unwrap().is_some());
}

/// Serves one HTTP request with `body`, returning the request line.
fn serve_once(body: &'static str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        let request = String::from_utf8_lossy(&buf[..n]).into_owned();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        request.lines().next().unwrap_or_default().to_owned()
    });
    (base, handle)
}

#[test]
fn http_effect_reaches_a_local_server() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _rx) = start(&dir.path().join("replica.db"));
    let (base, server) = serve_once("healthy\n");
    rt.send(Event::CheckServer { base_url: base });
    rt.flush();
    assert_eq!(server.join().unwrap(), "GET /api/health HTTP/1.1");
    assert_eq!(rt.view().server, "ok: healthy");
}

#[test]
fn http_transport_failure_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _rx) = start(&dir.path().join("replica.db"));
    // A port nothing listens on: bind, then drop the listener.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    rt.send(Event::CheckServer {
        base_url: format!("http://127.0.0.1:{port}"),
    });
    rt.flush();
    assert!(
        rt.view().server.starts_with("error:"),
        "{}",
        rt.view().server
    );
}
