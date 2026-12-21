//! A device's network: a TCP proxy between it and the server that can be
//! switched off (connections refused, open ones cut, the event stream
//! included) and re-pointed when the server restarts on another port.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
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

/// One device's link to the server.
pub struct Proxy {
    pub addr: SocketAddr,
    online: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Proxy {
    /// Listens on a free local port (on `rt`), forwarding to `upstream`.
    ///
    /// # Panics
    /// If no local port can be bound.
    pub fn start(rt: &tokio::runtime::Handle, upstream: Upstream) -> Proxy {
        let listener = rt
            .block_on(TcpListener::bind("127.0.0.1:0"))
            .expect("bind a proxy port");
        let addr = listener.local_addr().expect("proxy address");
        let (online, watch_online) = watch::channel(true);
        let forward_to = upstream;
        let task = rt.spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                if !*watch_online.borrow() {
                    // Offline: the connection is refused (reset at once).
                    drop(client);
                    continue;
                }
                let target = forward_to.get();
                let mut cut = watch_online.clone();
                tokio::spawn(async move {
                    let Ok(mut server) = TcpStream::connect(target).await else {
                        return;
                    };
                    tokio::select! {
                        _ = copy_bidirectional(&mut client, &mut server) => {}
                        _ = async {
                            while cut.changed().await.is_ok() {
                                if !*cut.borrow() {
                                    return;
                                }
                            }
                        } => {}
                    }
                });
            }
        });
        Proxy { addr, online, task }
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
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}
