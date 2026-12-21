//! The `GET /api/v1/events` client (`Platform::ListenEvents`): server-sent
//! events, each `data:` a JSON `EventHint` (`{"space", "seq"}`), each
//! reported to the core as `AppEvent::ServerHint`.
//!
//! The stream is kept open: on a dropped connection or a silent one (no
//! bytes, keep-alive comments included, for [`IDLE_TIMEOUT`]) it reconnects
//! with backoff (1 s doubling to 60 s). A 401 or 403 ends it: the token is
//! no longer good (the server ends a stream when its token expires, and the
//! reconnection still carries that token). The runtime then tells the core
//! (`AppEvent::EventsRefused`), which refreshes the token and re-issues
//! `ListenEvents` with the fresh one (replacing this stream).

use std::time::Duration;

use iwilldo_sync::EventHint;
use tokio::task::JoinHandle;

/// Reconnect when nothing (not even a keep-alive) arrives for this long.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(60);

/// A running stream; dropping it (or [`Listener::stop`]) closes it.
pub struct Listener {
    task: JoinHandle<()>,
}

impl Listener {
    pub fn stop(self) {}
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Why a connection ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// Retry with backoff.
    Retry,
    /// The server refused the token: stop.
    Refused,
}

/// Opens `url` with `bearer` on `rt` and calls `on_hint` for each hint, and
/// `on_refused` once if the server refuses the token (the stream then
/// stops).
pub fn listen(
    rt: &tokio::runtime::Handle,
    url: String,
    bearer: String,
    on_hint: impl Fn(EventHint) + Send + Sync + 'static,
    on_refused: impl FnOnce() + Send + 'static,
) -> Listener {
    let task = rt.spawn(async move {
        let client = match reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent(crate::http::USER_AGENT)
            .build()
        {
            Ok(client) => client,
            Err(_) => return,
        };
        let mut retry = FIRST_RETRY;
        loop {
            let (end, delivered) = connect(&client, &url, &bearer, &on_hint).await;
            if end == End::Refused {
                on_refused();
                return;
            }
            if delivered {
                retry = FIRST_RETRY;
            }
            tokio::time::sleep(retry).await;
            retry = (retry * 2).min(MAX_RETRY);
        }
    });
    Listener { task }
}

/// One connection: `(why it ended, whether it delivered anything)`.
async fn connect(
    client: &reqwest::Client,
    url: &str,
    bearer: &str,
    on_hint: &(impl Fn(EventHint) + Send + Sync),
) -> (End, bool) {
    let response = client
        .get(url)
        .bearer_auth(bearer)
        .header("accept", "text/event-stream")
        .header("cache-control", "no-cache")
        .send()
        .await;
    let mut response = match response {
        Ok(r) if r.status().is_success() => r,
        Ok(r) if matches!(r.status().as_u16(), 401 | 403) => return (End::Refused, false),
        _ => return (End::Retry, false),
    };
    let mut parser = Parser::default();
    let mut delivered = false;
    loop {
        match tokio::time::timeout(IDLE_TIMEOUT, response.chunk()).await {
            Ok(Ok(Some(bytes))) => {
                delivered = true;
                for data in parser.feed(&bytes) {
                    if let Ok(hint) = serde_json::from_str::<EventHint>(&data) {
                        on_hint(hint);
                    }
                }
            }
            _ => return (End::Retry, delivered),
        }
    }
}

/// The `text/event-stream` format: lines, `data:` fields joined by `\n`,
/// an event per blank line; comments (`:`) and other fields ignored.
#[derive(Default)]
pub struct Parser {
    buffer: Vec<u8>,
    data: Vec<String>,
}

impl Parser {
    /// Feeds bytes; returns the data of every event they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(bytes);
        let mut events = Vec::new();
        while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(std::mem::take(&mut self.data).join("\n"));
                }
            } else if let Some(value) = line.strip_prefix("data:") {
                self.data
                    .push(value.strip_prefix(' ').unwrap_or(value).to_owned());
            } else if line == "data" {
                self.data.push(String::new());
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex, mpsc},
        thread,
    };

    use super::*;

    #[test]
    fn the_parser_splits_events_across_chunks() {
        let mut p = Parser::default();
        assert!(p.feed(b": keep-alive\n\nda").is_empty());
        assert!(p.feed(b"ta: {\"a\":1}\r").is_empty());
        assert_eq!(p.feed(b"\n\r\n"), ["{\"a\":1}"]);
        assert_eq!(
            p.feed(b"event: hint\nid: 3\ndata: one\ndata:two\n\ndata: three\n\n"),
            ["one\ntwo", "three"]
        );
        assert!(p.feed(b"retry: 100\n\n").is_empty());
    }

    /// A server answering each connection with `script(n)`: (status, body
    /// chunks), recording each request head.
    fn server(
        script: impl Fn(usize) -> (u16, Vec<String>) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api/v1/events", listener.local_addr().unwrap());
        let heads = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&heads);
        thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let len = stream.read(&mut buf).unwrap();
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..len]).into_owned());
                let (status, chunks) = script(n);
                if status != 200 {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    );
                    continue;
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n"
                );
                for chunk in chunks {
                    let _ = write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len());
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(20));
                }
                let _ = write!(stream, "0\r\n\r\n");
            }
        });
        (url, heads)
    }

    fn hint(space: &str, seq: u64) -> String {
        format!("data: {{\"space\":\"{space}\",\"seq\":{seq}}}\n\n")
    }

    const SPACE: &str = "0190c5a2-0000-7000-8000-000000000001";

    #[test]
    fn hints_arrive_and_a_dropped_stream_reconnects() {
        let (url, heads) = server(|n| {
            let mut chunks = vec![": hello\n\n".to_owned(), hint(SPACE, 1 + n as u64 * 10)];
            chunks.push("data: not json\n\n".to_owned());
            chunks.push(hint(SPACE, 2 + n as u64 * 10));
            (200, chunks)
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = mpsc::channel();
        let listener = listen(
            rt.handle(),
            url,
            "tok".into(),
            move |h| {
                let _ = tx.send(h.seq);
            },
            || panic!("not refused"),
        );
        let seqs: Vec<u64> = (0..4)
            .map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        assert_eq!(
            seqs,
            [1, 2, 11, 12],
            "a second connection after the first ended"
        );
        let head = heads.lock().unwrap()[0].clone();
        assert!(head.starts_with("GET /api/v1/events HTTP/1.1"), "{head}");
        assert!(head.contains("authorization: Bearer tok"), "{head}");
        assert!(head.contains("accept: text/event-stream"), "{head}");
        drop(listener);
    }

    #[test]
    fn a_refused_token_stops_the_stream_and_says_so() {
        let (url, heads) = server(|_| (401, Vec::new()));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = mpsc::channel();
        let listener = listen(
            rt.handle(),
            url,
            "expired".into(),
            |_| {},
            move || {
                let _ = tx.send(());
            },
        );
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the refusal is reported");
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(heads.lock().unwrap().len(), 1, "no retries after a 401");
        assert!(listener.task.is_finished());
        assert!(rx.try_recv().is_err(), "reported once");
    }

    /// The server ends a stream when its token expires; the reconnection
    /// with the same token is refused, and that is reported (review M2 #2).
    #[test]
    fn a_stream_ended_by_expiry_reports_the_refused_reconnection() {
        let (url, heads) = server(|n| match n {
            0 => (200, vec![hint(SPACE, 1)]),
            _ => (401, Vec::new()),
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = mpsc::channel();
        let hints = tx.clone();
        let _listener = listen(
            rt.handle(),
            url,
            "short-lived".into(),
            move |h| {
                let _ = hints.send(Some(h.seq));
            },
            move || {
                let _ = tx.send(None);
            },
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Some(1));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), None);
        assert_eq!(heads.lock().unwrap().len(), 2);
    }
}
