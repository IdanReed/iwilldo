//! [`InlineRuntime`]: the core on the calling thread, for deterministic shell
//! tests.
//!
//! gpui's test scheduler treats a wake from another thread as
//! non-determinism, so its `test-support` tests can't use [`crate::Runtime`]'s
//! threads. This runs the same core against the same rusqlite [`Store`], but
//! performs each `Store` request synchronously inside [`InlineRuntime::send`]
//! and calls the render callback before returning. HTTP requests are kept
//! pending (no test here needs a network answer).

use std::path::Path;

use crux_core::{Core, Request};
use crux_http::protocol::HttpRequest;
use iwilldo_spike_core::{Effect, Event, IWillDo, ViewModel};

use crate::{OnRender, RuntimeError, store::Store};

pub struct InlineRuntime {
    core: Core<IWillDo>,
    store: Store,
    on_render: OnRender,
    pending_http: Vec<Request<HttpRequest>>,
}

impl InlineRuntime {
    /// Opens the replica at `replica`. Send [`Event::Start`] next.
    ///
    /// # Errors
    /// If the replica can't be opened.
    pub fn open(
        replica: &Path,
        on_render: impl FnMut(ViewModel) + Send + 'static,
    ) -> Result<InlineRuntime, RuntimeError> {
        let store = Store::open(replica).map_err(|source| RuntimeError::Replica {
            path: replica.to_path_buf(),
            source,
        })?;
        Ok(InlineRuntime {
            core: Core::new(),
            store,
            on_render: Box::new(on_render),
            pending_http: Vec::new(),
        })
    }

    /// Processes `event` and everything it leads to, then renders (if the
    /// core asked to) before returning.
    ///
    /// # Panics
    /// If the core resolves a store request twice (a core bug).
    pub fn send(&mut self, event: Event) {
        let mut queue = self.core.process_event(event);
        let mut render = false;
        while let Some(effect) = queue.pop() {
            match effect {
                Effect::Render(_) => render = true,
                Effect::Store(mut request) => {
                    let result = self.store.execute(&request.operation);
                    queue.extend(
                        self.core
                            .resolve(&mut request, result)
                            .expect("store requests resolve once"),
                    );
                }
                Effect::Http(request) => self.pending_http.push(request),
            }
        }
        if render {
            (self.on_render)(self.core.view());
        }
    }

    /// If another connection committed, reloads (as the threaded runtime's
    /// watcher would).
    pub fn check_replica(&mut self) {
        if self.store.foreign_commit().unwrap_or(false) {
            self.send(Event::ReplicaChanged);
        }
    }

    pub fn view(&self) -> ViewModel {
        self.core.view()
    }

    /// HTTP requests the core made, unanswered.
    pub fn pending_http(&self) -> usize {
        self.pending_http.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iwilldo_spike_core::ListId;

    use super::*;

    #[test]
    fn renders_synchronously_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("replica.db");
        let renders = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&renders);
        let mut rt =
            InlineRuntime::open(&replica, move |vm| sink.lock().unwrap().push(vm)).unwrap();
        rt.send(Event::Start { node: 7 });
        rt.send(Event::Add {
            list: ListId::Today,
            title: "inline".into(),
        });
        let last = renders.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.lists[1].tasks[0].title, "inline");

        let mut other = InlineRuntime::open(&replica, |_| {}).unwrap();
        other.send(Event::Start { node: 8 });
        assert_eq!(other.view().lists[1].tasks[0].title, "inline");

        other.send(Event::Add {
            list: ListId::Inbox,
            title: "other".into(),
        });
        rt.check_replica();
        assert_eq!(rt.view().lists[0].tasks[0].title, "other");
    }

    #[test]
    fn http_stays_pending() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = InlineRuntime::open(&dir.path().join("r.db"), |_| {}).unwrap();
        rt.send(Event::Start { node: 1 });
        rt.send(Event::CheckServer {
            base_url: "http://127.0.0.1:9".into(),
        });
        assert_eq!(rt.pending_http(), 1);
    }
}
