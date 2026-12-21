//! The core's `Http` effect on reqwest (rustls), on a small tokio runtime
//! the desktop runtime owns. Each request runs as its own task and its
//! result goes back to the core thread.

use std::time::Duration;

use crux_http::{
    HttpError,
    protocol::{HttpHeader, HttpRequest, HttpResponse, HttpResult},
};

/// A request that gets no response in this long fails with `Timeout`.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub struct HttpWorker {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
}

impl HttpWorker {
    /// # Errors
    /// If the tokio runtime or the TLS client can't be built.
    pub fn new() -> Result<HttpWorker, std::io::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("iwilldo-http")
            .enable_all()
            .build()?;
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("iwilldo/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(std::io::Error::other)?;
        Ok(HttpWorker { runtime, client })
    }

    /// Runs `request` and hands its result to `done` (on a runtime thread).
    pub fn spawn(&self, request: HttpRequest, done: impl FnOnce(HttpResult) + Send + 'static) {
        let client = self.client.clone();
        self.runtime
            .spawn(async move { done(perform(&client, &request).await) });
    }

    /// Stops the runtime without waiting for requests still in flight.
    pub fn shutdown(self) {
        self.runtime.shutdown_background();
    }
}

async fn perform(client: &reqwest::Client, request: &HttpRequest) -> HttpResult {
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

fn transport_error(e: &reqwest::Error) -> HttpError {
    if e.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::Io(e.to_string())
    }
}
