//! A device's network: a TCP proxy between it and the server that can be
//! switched off (connections refused, open ones cut, the event stream
//! included), made flaky ([`Faults`]: refused connections, delayed
//! requests, responses cut after the server handled the request), and
//! re-pointed when the server restarts on another port. It reads the
//! HTTP/1.1 requests going through, so tests can count them ([`Stats`]).

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::watch,
    task::JoinHandle,
};

/// Where every device's proxy forwards: the running server.
#[derive(Clone, Debug)]
pub struct Upstream(Arc<Mutex<SocketAddr>>);

impl Upstream {
    pub fn new(addr: SocketAddr) -> Upstream {
        Upstream(Arc::new(Mutex::new(addr)))
    }

    pub fn set(&self, addr: SocketAddr) {
        *self.0.lock().expect("upstream lock") = addr;
    }

    pub fn get(&self) -> SocketAddr {
        *self.0.lock().expect("upstream lock")
    }
}

/// How a flaky link misbehaves (while online). Probabilities are 0..=1,
/// drawn from a seeded generator, so a run is repeatable up to timing.
#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// A new connection is accepted and dropped at once (reset).
    pub refuse: f64,
    /// Every request waits this long before it is forwarded.
    pub delay: Duration,
    /// After the request reached the server (so it was handled), the
    /// response is cut: part of its first bytes reach the device, then
    /// both connections close.
    pub cut_response: f64,
}

impl Faults {
    /// A clean link.
    pub fn none() -> Faults {
        Faults::default()
    }
}

/// What went through a proxy.
#[derive(Debug, Default)]
pub struct Stats {
    connections: AtomicUsize,
    refused: AtomicUsize,
    cut: AtomicUsize,
    /// `"METHOD /path"` (no query) → count.
    requests: Mutex<BTreeMap<String, usize>>,
    /// Sync requests forwarded whose response hasn't started.
    syncs_in_flight: AtomicUsize,
    /// The most there ever were at once.
    max_syncs_in_flight: AtomicUsize,
}

impl Stats {
    /// The most `POST /api/v1/sync` requests that were at the server at
    /// once (forwarded, their response not started): 1 when the processes
    /// of a device sync one at a time.
    pub fn max_syncs_in_flight(&self) -> usize {
        self.max_syncs_in_flight.load(Ordering::SeqCst)
    }

    fn sync_sent(&self) {
        let now = self.syncs_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_syncs_in_flight.fetch_max(now, Ordering::SeqCst);
    }

    fn sync_answered(&self) {
        self.syncs_in_flight.fetch_sub(1, Ordering::SeqCst);
    }

    /// Connections the device opened (refused ones included).
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// Connections refused (offline, or [`Faults::refuse`]).
    pub fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }

    /// Responses cut ([`Faults::cut_response`]).
    pub fn cut(&self) -> usize {
        self.cut.load(Ordering::SeqCst)
    }

    /// Requests that reached the server, by `"METHOD /path"`.
    pub fn requests(&self) -> BTreeMap<String, usize> {
        self.requests.lock().expect("stats lock").clone()
    }

    /// Requests to `method path` that reached the server.
    pub fn count(&self, method_path: &str) -> usize {
        self.requests().get(method_path).copied().unwrap_or(0)
    }

    /// `POST /api/v1/sync` requests that reached the server.
    pub fn syncs(&self) -> usize {
        self.count("POST /api/v1/sync")
    }

    /// `GET /api/v1/events` requests that reached the server.
    pub fn streams(&self) -> usize {
        self.count("GET /api/v1/events")
    }

    fn record(&self, key: String) {
        *self
            .requests
            .lock()
            .expect("stats lock")
            .entry(key)
            .or_default() += 1;
    }
}

/// One device's link to the server.
pub struct Proxy {
    pub addr: SocketAddr,
    online: watch::Sender<bool>,
    faults: Arc<Mutex<Faults>>,
    stats: Arc<Stats>,
    task: JoinHandle<()>,
}

impl Proxy {
    /// Listens on a free local port (on `rt`), forwarding to `upstream`.
    ///
    /// # Panics
    /// If no local port can be bound.
    pub fn start(rt: &tokio::runtime::Handle, upstream: Upstream) -> Proxy {
        Proxy::start_on(rt, upstream, "127.0.0.1:0")
    }

    /// [`Proxy::start`] on a given local address (e.g. a fixed port an
    /// emulator's `adb reverse` points at).
    ///
    /// # Panics
    /// If the address can't be bound.
    pub fn start_on(rt: &tokio::runtime::Handle, upstream: Upstream, bind: &str) -> Proxy {
        let listener = rt
            .block_on(TcpListener::bind(bind))
            .expect("bind a proxy port");
        let addr = listener.local_addr().expect("proxy address");
        let (online, watch_online) = watch::channel(true);
        let faults = Arc::new(Mutex::new(Faults::default()));
        let stats = Arc::new(Stats::default());
        let rng = Arc::new(Rng::new(u64::from(addr.port())));
        let task = {
            let faults = Arc::clone(&faults);
            let stats = Arc::clone(&stats);
            rt.spawn(async move {
                while let Ok((client, _)) = listener.accept().await {
                    stats.connections.fetch_add(1, Ordering::SeqCst);
                    let now = faults.lock().expect("faults lock").clone();
                    if !*watch_online.borrow() || rng.chance(now.refuse) {
                        // Offline or flaky: the connection is reset at once.
                        stats.refused.fetch_add(1, Ordering::SeqCst);
                        drop(client);
                        continue;
                    }
                    let link = Link {
                        target: upstream.get(),
                        faults: Arc::clone(&faults),
                        stats: Arc::clone(&stats),
                        rng: Arc::clone(&rng),
                    };
                    let mut cut = watch_online.clone();
                    tokio::spawn(async move {
                        tokio::select! {
                            () = link.serve(client) => {}
                            () = async {
                                while cut.changed().await.is_ok() {
                                    if !*cut.borrow() {
                                        return;
                                    }
                                }
                            } => {}
                        }
                    });
                }
            })
        };
        Proxy {
            addr,
            online,
            faults,
            stats,
            task,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Off: new connections are refused and open ones are cut.
    pub fn set_online(&self, online: bool) {
        self.online.send_replace(online);
    }

    pub fn is_online(&self) -> bool {
        *self.online.borrow()
    }

    /// How the link misbehaves from now on (open connections included).
    pub fn set_faults(&self, faults: Faults) {
        *self.faults.lock().expect("faults lock") = faults;
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A small seeded generator (xorshift64*), shared by a proxy's
/// connections.
#[derive(Debug)]
struct Rng(AtomicU64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(AtomicU64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1))
    }

    fn next(&self) -> u64 {
        let mut x = self.0.load(Ordering::SeqCst);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0.store(x, Ordering::SeqCst);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn chance(&self, p: f64) -> bool {
        if p <= 0.0 {
            return false;
        }
        if p >= 1.0 {
            return true;
        }
        // 53 random bits as a fraction in [0, 1).
        #[allow(clippy::cast_precision_loss)]
        let x = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        x < p
    }
}

/// One proxied connection.
struct Link {
    target: SocketAddr,
    faults: Arc<Mutex<Faults>>,
    stats: Arc<Stats>,
    rng: Arc<Rng>,
}

impl Link {
    async fn serve(self, client: TcpStream) {
        let Ok(server) = TcpStream::connect(self.target).await else {
            return;
        };
        let (client_read, client_write) = client.into_split();
        let (server_read, server_write) = server.into_split();
        // Set by the request side before a request whose response is to be
        // cut is forwarded; the response side cuts the next bytes it sees.
        let cut_next = Arc::new(AtomicBool::new(false));
        // A sync request is at the server and its response hasn't started.
        let awaiting_sync = Arc::new(AtomicBool::new(false));
        let up = requests(
            client_read,
            server_write,
            Arc::clone(&self.faults),
            Arc::clone(&self.stats),
            Arc::clone(&self.rng),
            Arc::clone(&cut_next),
            Arc::clone(&awaiting_sync),
        );
        let down = responses(
            server_read,
            client_write,
            cut_next,
            Arc::clone(&awaiting_sync),
            Arc::clone(&self.stats),
        );
        // Either side ending (or a cut) ends the connection.
        tokio::select! {
            () = up => {}
            () = down => {}
        }
        if awaiting_sync.swap(false, Ordering::SeqCst) {
            self.stats.sync_answered();
        }
    }
}

/// Device → server: forwards each HTTP/1.1 request (head and
/// `Content-Length` body), counting it, after the configured delay, and
/// decides whether its response is cut. A body it can't frame (chunked) is
/// forwarded as raw bytes from then on.
async fn requests(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    faults: Arc<Mutex<Faults>>,
    stats: Arc<Stats>,
    rng: Arc<Rng>,
    cut_next: Arc<AtomicBool>,
    awaiting_sync: Arc<AtomicBool>,
) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        // A whole request head.
        let head_end = loop {
            if let Some(end) = find(&buf, b"\r\n\r\n") {
                break end + 4;
            }
            match from.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let request_line = lines.next().unwrap_or_default();
        let mut parts = request_line.split(' ');
        let method = parts.next().unwrap_or_default().to_owned();
        let target = parts.next().unwrap_or_default();
        let path = target.split('?').next().unwrap_or_default().to_owned();
        let mut length: Option<usize> = Some(0);
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok();
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                length = None;
            }
        }
        let now = faults.lock().expect("faults lock").clone();
        if !now.delay.is_zero() {
            tokio::time::sleep(now.delay).await;
        }
        if rng.chance(now.cut_response) {
            cut_next.store(true, Ordering::SeqCst);
        }
        if method == "POST" && path == "/api/v1/sync" {
            awaiting_sync.store(true, Ordering::SeqCst);
            stats.sync_sent();
        }
        stats.record(format!("{method} {path}"));
        let Some(length) = length else {
            // Unframed body: plain forwarding from here on.
            if to.write_all(&buf).await.is_err() {
                return;
            }
            let _ = tokio::io::copy(&mut from, &mut to).await;
            return;
        };
        // The head and as much of the body as is buffered, then the rest.
        let wanted = head_end + length;
        while buf.len() < wanted {
            match from.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        if to.write_all(&buf[..wanted]).await.is_err() {
            return;
        }
        buf.drain(..wanted);
    }
}

/// Server → device: forwards everything, except that when a cut is due,
/// only part of the first bytes go through before the connection closes.
async fn responses(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    cut_next: Arc<AtomicBool>,
    awaiting_sync: Arc<AtomicBool>,
    stats: Arc<Stats>,
) {
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = match from.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if awaiting_sync.swap(false, Ordering::SeqCst) {
            stats.sync_answered();
        }
        if cut_next.swap(false, Ordering::SeqCst) {
            stats.cut.fetch_add(1, Ordering::SeqCst);
            // Never the whole of what arrived: the device sees a response
            // that stops short.
            let part = (n / 2).max(1).min(n.saturating_sub(1));
            let _ = to.write_all(&chunk[..part]).await;
            let _ = to.shutdown().await;
            return;
        }
        if to.write_all(&chunk[..n]).await.is_err() {
            return;
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
