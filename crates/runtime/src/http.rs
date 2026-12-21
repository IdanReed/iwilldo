//! The core's `Http` effect on reqwest (rustls), on the tokio runtime the
//! desktop runtime owns. Each request runs as its own task and its result
//! goes back to the core thread.
//!
//! Every exchange that completes answers `HttpResult::Ok`, whatever the
//! status (the core reads 4xx/5xx itself); a transport failure answers
//! `HttpResult::Err`.
//!
//! **Single-flight sync** (review M2 #8). A round takes the profile's
//! `sync.lock` before its `Store::SyncRequest` runs (waiting for another
//! process's round to finish) and keeps it through the POST, applying the
//! response and the ack; a POST that fails releases it (the core applies
//! nothing), and so does the core going idle. Two processes on one replica
//! therefore never interleave their rounds, and each builds its request
//! from the file after the other's round acked: current cursors, and only
//! what is still in the outbox. [`perform_sync`] is the per-POST variant
//! (the lock taken for the POST alone).

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crux_http::{
    HttpError,
    protocol::{HttpHeader, HttpRequest, HttpResponse, HttpResult},
};

use crate::lock::SyncLock;

/// A request that gets no complete response in this long fails with
/// `Timeout`.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a sync waits for another process's round before going ahead
/// without the lock.
pub const LOCK_WAIT: Duration = Duration::from_secs(60);

pub const USER_AGENT: &str = concat!("iwilldo/", env!("CARGO_PKG_VERSION"));

/// The client for the core's requests.
///
/// # Errors
/// If the TLS client can't be built.
pub fn client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(USER_AGENT)
        .build()
}

/// Whether `request` is a token refresh (RFC 6749 §6: a form POST with
/// `grant_type=refresh_token`): it goes through [`crate::auth::AuthHandler::refresh`].
pub fn is_refresh_post(request: &HttpRequest) -> bool {
    request.method.eq_ignore_ascii_case("POST")
        && form(&request.body)
            .iter()
            .any(|(k, v)| k == "grant_type" && v == "refresh_token")
}

/// A form-encoded body's fields (empty if it isn't one).
pub fn form(body: &[u8]) -> Vec<(String, String)> {
    let Ok(text) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    reqwest::Url::parse(&format!("http://form.invalid/?{text}"))
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

/// `fields` form-encoded.
pub fn encode_form(fields: &[(String, String)]) -> Vec<u8> {
    let mut url = reqwest::Url::parse("http://form.invalid/").expect("a valid URL");
    url.query_pairs_mut().extend_pairs(fields);
    url.query().unwrap_or_default().as_bytes().to_vec()
}

/// Whether `request` is a sync round's POST.
pub fn is_sync_post(request: &HttpRequest) -> bool {
    request.method.eq_ignore_ascii_case("POST")
        && reqwest::Url::parse(&request.url)
            .is_ok_and(|u| u.path().trim_end_matches('/').ends_with("/api/v1/sync"))
}

/// Performs `request`.
pub async fn perform(client: &reqwest::Client, request: &HttpRequest) -> HttpResult {
    let method = match reqwest::Method::from_bytes(request.method.as_bytes()) {
        Ok(method) => method,
        Err(e) => return HttpResult::Err(HttpError::Io(format!("bad method: {e}"))),
    };
    let url = match reqwest::Url::parse(&request.url) {
        Ok(url) => url,
        Err(e) => return HttpResult::Err(HttpError::Url(e.to_string())),
    };
    let mut builder = client.request(method, url);
    for header in &request.headers {
        builder = builder.header(&header.name, &header.value);
    }
    if !request.body.is_empty() {
        builder = builder.body(request.body.clone());
    }
    let response = match builder.send().await {
        Ok(response) => response,
        Err(e) => return HttpResult::Err(transport_error(&e)),
    };
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| HttpHeader {
            name: name.as_str().to_owned(),
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
        .collect();
    match response.bytes().await {
        Ok(body) => HttpResult::Ok(HttpResponse {
            status,
            headers,
            body: body.to_vec(),
        }),
        Err(e) => HttpResult::Err(transport_error(&e)),
    }
}

/// Performs a sync POST holding the profile's sync lock in `lock_dir`. The
/// lock is returned (still held) with a 2xx answer, for the caller to
/// release once the response is applied; otherwise it is released here.
pub async fn perform_sync(
    client: &reqwest::Client,
    request: &HttpRequest,
    lock_dir: PathBuf,
) -> (HttpResult, Option<SyncLock>) {
    let lock = acquire(lock_dir).await;
    let result = perform(client, request).await;
    let ok = matches!(&result, HttpResult::Ok(r) if (200..300).contains(&r.status));
    (result, lock.filter(|_| ok))
}

/// Takes the lock on a blocking thread, giving up after [`LOCK_WAIT`] (a
/// wedged process must not stop this one from syncing; the protocol is
/// safe without the lock, just wasteful).
async fn acquire(dir: PathBuf) -> Option<SyncLock> {
    acquire_file(dir, crate::lock::LOCK_FILE).await
}

/// Takes the lock file `name` in `dir` on a blocking thread, giving up
/// after [`LOCK_WAIT`].
pub async fn acquire_file(dir: PathBuf, name: &'static str) -> Option<SyncLock> {
    let waiting = tokio::task::spawn_blocking(move || SyncLock::acquire_file(&dir, name));
    match tokio::time::timeout(LOCK_WAIT, waiting).await {
        Ok(Ok(Ok(lock))) => Some(lock),
        _ => None,
    }
}

fn transport_error(e: &reqwest::Error) -> HttpError {
    if e.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::Io(e.to_string())
    }
}

/// The directory whose `sync.lock` guards `replica`.
pub fn lock_dir(replica: &Path) -> PathBuf {
    replica
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };

    use super::*;

    fn request(method: &str, url: &str) -> HttpRequest {
        HttpRequest {
            method: method.into(),
            url: url.into(),
            headers: vec![HttpHeader {
                name: "authorization".into(),
                value: "Bearer t0k".into(),
            }],
            body: b"{}".to_vec(),
        }
    }

    /// Serves `n` requests with `status` and `body`, returning each request's
    /// head and when it arrived.
    fn serve(
        n: usize,
        status: u16,
        body: &'static str,
        delay: Duration,
    ) -> (String, thread::JoinHandle<Vec<(String, Instant)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            (0..n)
                .map(|_| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let arrived = Instant::now();
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap();
                    thread::sleep(delay);
                    write!(
                        stream,
                        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nx-test: yes\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                    (String::from_utf8_lossy(&buf[..n]).into_owned(), arrived)
                })
                .collect()
        });
        (base, handle)
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn statuses_are_answers_and_headers_go_both_ways() {
        let (base, server) = serve(1, 503, "down", Duration::ZERO);
        let result = rt().block_on(perform(
            &client().unwrap(),
            &request("PUT", &format!("{base}/api/v1/me/profile")),
        ));
        let HttpResult::Ok(response) = result else {
            panic!("{result:?}");
        };
        assert_eq!(response.status, 503);
        assert_eq!(response.body, b"down");
        assert!(
            response
                .headers
                .iter()
                .any(|h| h.name == "x-test" && h.value == "yes")
        );
        let (head, _) = &server.join().unwrap()[0];
        assert!(
            head.starts_with("PUT /api/v1/me/profile HTTP/1.1"),
            "{head}"
        );
        assert!(head.contains("authorization: Bearer t0k"), "{head}");
        assert!(head.ends_with("{}"), "{head}");
    }

    #[test]
    fn transport_failures_are_errors() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let result = rt().block_on(perform(
            &client().unwrap(),
            &request("GET", &format!("http://127.0.0.1:{port}/api/health")),
        ));
        assert!(
            matches!(result, HttpResult::Err(HttpError::Io(_))),
            "{result:?}"
        );
        let result = rt().block_on(perform(&client().unwrap(), &request("GET", "not a url")));
        assert!(
            matches!(result, HttpResult::Err(HttpError::Url(_))),
            "{result:?}"
        );
    }

    #[test]
    fn only_sync_posts_take_the_lock() {
        assert!(is_sync_post(&request("POST", "https://h/api/v1/sync")));
        assert!(is_sync_post(&request(
            "post",
            "http://127.0.0.1:9/x/api/v1/sync/"
        )));
        assert!(!is_sync_post(&request("GET", "https://h/api/v1/sync")));
        assert!(!is_sync_post(&request("POST", "https://h/api/v1/spaces")));
        assert!(!is_sync_post(&request(
            "POST",
            "https://auth/application/o/token/"
        )));
    }

    #[test]
    fn a_sync_waits_for_another_processs_round_and_keeps_the_lock_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(2, 200, "{}", Duration::ZERO);
        let held = SyncLock::acquire(dir.path()).unwrap();
        let released_at = std::sync::Arc::new(std::sync::Mutex::new(None));
        let releaser = {
            let released_at = std::sync::Arc::clone(&released_at);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(150));
                *released_at.lock().unwrap() = Some(Instant::now());
                drop(held);
            })
        };
        let rt = rt();
        let client = client().unwrap();
        let sync = request("POST", &format!("{base}/api/v1/sync"));
        let (result, lock) = rt.block_on(perform_sync(&client, &sync, dir.path().to_path_buf()));
        releaser.join().unwrap();
        assert!(matches!(result, HttpResult::Ok(ref r) if r.status == 200));
        let lock = lock.expect("held until the response is applied");
        assert!(SyncLock::try_acquire(dir.path()).unwrap().is_none());
        drop(lock);
        let (result, lock) = rt.block_on(perform_sync(&client, &sync, dir.path().to_path_buf()));
        assert!(matches!(result, HttpResult::Ok(_)) && lock.is_some());
        let arrivals = server.join().unwrap();
        let released = released_at.lock().unwrap().expect("released");
        assert!(
            arrivals[0].1 >= released,
            "the POST went out before the other round let go"
        );
    }

    #[test]
    fn a_failed_sync_releases_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(1, 401, "{}", Duration::ZERO);
        let (result, lock) = rt().block_on(perform_sync(
            &client().unwrap(),
            &request("POST", &format!("{base}/api/v1/sync")),
            dir.path().to_path_buf(),
        ));
        assert!(matches!(result, HttpResult::Ok(ref r) if r.status == 401));
        assert!(lock.is_none());
        assert!(SyncLock::try_acquire(dir.path()).unwrap().is_some());
        server.join().unwrap();
    }
}
