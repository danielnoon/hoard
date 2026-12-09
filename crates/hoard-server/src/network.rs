//! The network listener: the same API as the local socket, over TCP, for paired
//! devices (docs/design/server.md).
//!
//! This is the only module that knows the network listener is a TCP socket. An admin
//! opens and closes it while the server runs, through [`Sharing`]; every connection to
//! it is a network peer, which proves who it is with a device's token.

use std::fmt;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::auth::Peer;

/// The port the network listener binds unless told another.
pub const DEFAULT_PORT: u16 = 4673;

/// Tailscale's own address. The route to it leaves from this machine's Tailscale
/// address, when Tailscale is running.
const TAILSCALE_PROBE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(100, 100, 100, 100), 53);
/// An address on the internet (TEST-NET-1, which nothing answers). The route to it leaves
/// from the address this machine has on its local network.
const INTERNET_PROBE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9);

/// The server's network listener, open or closed. Cheap to clone; every clone is the
/// same listener.
#[derive(Clone, Debug)]
pub struct Sharing {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// Opening, closing, serving and stopping, one at a time.
    control: tokio::sync::Mutex<Control>,
    /// The port bound while the listener is open, for [`Sharing::state`] to read without
    /// waiting on `control`.
    open_port: Mutex<Option<u16>>,
    /// The port to bind: the one given, or the one bound once port 0 has been opened.
    port: AtomicU16,
}

#[derive(Debug)]
struct Control {
    listener: Listener,
    /// What serves the listener's connections, from [`Sharing::serve`] until
    /// [`Sharing::stop`]. It holds the server's state, and with it this listener, so it is
    /// let go when the server stops.
    router: Option<Router>,
    /// How long the connections of a closed listener may take to finish.
    deadline: Duration,
    stopped: bool,
    /// Closed listeners whose connections are finishing.
    draining: Vec<JoinHandle<()>>,
}

#[derive(Debug)]
enum Listener {
    Closed,
    /// Open, before the server answers: connections wait, as they do on the socket.
    Bound(TcpListener),
    Serving(Serving),
}

#[derive(Debug)]
struct Serving {
    /// Told to stop accepting and to finish the connections it has.
    stop: watch::Sender<bool>,
    /// Ends when the listening socket is closed.
    closed: oneshot::Receiver<()>,
    task: JoinHandle<()>,
}

impl Sharing {
    /// A listener on `port`, closed. Port 0 binds any free port.
    pub fn new(port: u16) -> Sharing {
        Sharing {
            inner: Arc::new(Inner {
                control: tokio::sync::Mutex::new(Control {
                    listener: Listener::Closed,
                    router: None,
                    deadline: crate::DRAIN_DEADLINE,
                    stopped: false,
                    draining: Vec::new(),
                }),
                open_port: Mutex::new(None),
                port: AtomicU16::new(port),
            }),
        }
    }

    /// The port the listener binds when it opens: the one it was given, or, once it has
    /// been opened on port 0, the one it was given then.
    pub fn port(&self) -> u16 {
        self.inner.port.load(Ordering::Relaxed)
    }

    /// Whether the listener is open, and where it can be reached.
    pub fn state(&self) -> hoard_api::Sharing {
        let open_port = *self.inner.open_port.lock().expect("never poisoned");
        match open_port {
            Some(port) => hoard_api::Sharing {
                on: true,
                addresses: addresses(port),
            },
            None => hoard_api::Sharing {
                on: false,
                addresses: Vec::new(),
            },
        }
    }

    /// Opens the listener on every IPv4 interface, if it is not open already. Must be
    /// called inside a tokio runtime.
    pub async fn open(&self) -> Result<hoard_api::Sharing, OpenError> {
        let mut control = self.inner.control.lock().await;
        if !matches!(control.listener, Listener::Closed) {
            return Ok(self.state());
        }
        if control.stopped {
            return Err(OpenError::Io(io::Error::other("the server is stopping")));
        }
        let port = self.port();
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
            .await
            .map_err(|error| match error.kind() {
                io::ErrorKind::AddrInUse => OpenError::PortInUse(port),
                _ => OpenError::Io(error),
            })?;
        let bound = listener.local_addr().map_err(OpenError::Io)?.port();
        self.inner.port.store(bound, Ordering::Relaxed);
        control.listener = match control.router.clone() {
            Some(router) => Listener::Serving(serve(listener, router, control.deadline)),
            None => Listener::Bound(listener),
        };
        *self.inner.open_port.lock().expect("never poisoned") = Some(bound);
        let state = self.state();
        tracing::info!(
            port = bound,
            addresses = %state.addresses.join(" "),
            "opened the network listener"
        );
        Ok(state)
    }

    /// Closes the listener, if it is open. Returns once the listening socket is closed,
    /// so the port is free; the connections it had finish in the background, within the
    /// drain deadline, which is what lets a request that closes the listener get its
    /// answer over it.
    pub async fn close(&self) -> hoard_api::Sharing {
        let mut control = self.inner.control.lock().await;
        if self.close_locked(&mut control).await {
            tracing::info!("closed the network listener");
        }
        self.state()
    }

    /// Serves the listener with `router` from now on: now, if it is open, and whenever it
    /// is opened. The connections of a listener closed later get `deadline` to finish.
    pub(crate) async fn serve(&self, router: Router, deadline: Duration) {
        let mut control = self.inner.control.lock().await;
        control.deadline = deadline;
        if let Listener::Bound(_) = control.listener {
            let Listener::Bound(listener) =
                std::mem::replace(&mut control.listener, Listener::Closed)
            else {
                unreachable!()
            };
            control.listener = Listener::Serving(serve(listener, router.clone(), deadline));
        }
        control.router = Some(router);
    }

    /// Closes the listener for good, as the server stops, and returns once every
    /// connection it had has finished or been given up on at the deadline.
    pub(crate) async fn stop(&self) {
        let draining = {
            let mut control = self.inner.control.lock().await;
            control.stopped = true;
            if self.close_locked(&mut control).await {
                tracing::info!("closed the network listener");
            }
            control.router = None;
            std::mem::take(&mut control.draining)
        };
        for task in draining {
            if let Err(error) = task.await
                && error.is_panic()
            {
                std::panic::resume_unwind(error.into_panic());
            }
        }
    }

    /// Closes the listener, holding `control`. Says whether it was open.
    async fn close_locked(&self, control: &mut Control) -> bool {
        control.draining.retain(|task| !task.is_finished());
        let was_open = match std::mem::replace(&mut control.listener, Listener::Closed) {
            Listener::Closed => false,
            Listener::Bound(listener) => {
                drop(listener);
                true
            }
            Listener::Serving(serving) => {
                serving.stop.send_replace(true);
                // Ends with an error when the listener is dropped, which is the point.
                let _ = serving.closed.await;
                control.draining.push(serving.task);
                true
            }
        };
        *self.inner.open_port.lock().expect("never poisoned") = None;
        was_open
    }
}

/// Serves `listener` with `router` until told to stop, then gives its connections up to
/// `deadline` to finish.
fn serve(listener: TcpListener, router: Router, deadline: Duration) -> Serving {
    let (stop, stopping) = watch::channel(false);
    let (closed_tx, closed) = oneshot::channel();
    let listener = NetworkListener {
        listener,
        _closed: closed_tx,
    };
    let task = tokio::spawn(async move {
        let told = |mut stopping: watch::Receiver<bool>| async move {
            // A sender dropped without a word is told too.
            let _ = stopping.wait_for(|stopping| *stopping).await;
        };
        let served = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<Peer>(),
        )
        .with_graceful_shutdown(told(stopping.clone()));
        let gave_up = async {
            told(stopping).await;
            tokio::time::sleep(deadline).await;
        };
        tokio::select! {
            served = served => {
                if let Err(error) = served {
                    tracing::error!("the network listener failed: {error}");
                }
            }
            () = gave_up => tracing::warn!(
                "network requests still in progress {}s after closing were dropped",
                deadline.as_secs_f32()
            ),
        }
    });
    Serving { stop, closed, task }
}

/// The TCP listener as axum serves it. Dropping it closes the listening socket and
/// tells whoever holds the other end of `_closed`.
struct NetworkListener {
    listener: TcpListener,
    _closed: oneshot::Sender<()>,
}

impl axum::serve::Listener for NetworkListener {
    type Io = TcpStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        // axum's own implementation logs and retries a failed accept.
        axum::serve::Listener::accept(&mut self.listener).await
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

/// Every connection to the network listener is a network peer, from whatever address,
/// loopback included (docs/design/auth.md).
impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, NetworkListener>>
    for Peer
{
    fn connect_info(_: axum::serve::IncomingStream<'_, NetworkListener>) -> Self {
        Peer::Network
    }
}

/// The base URLs a listener on `port` can be reached at: this machine's Tailscale
/// address first, when Tailscale runs, then its address on the local network. Found from
/// the routes the operating system would take; no packet is sent. An address with no
/// route is left out.
pub fn addresses(port: u16) -> Vec<String> {
    pick(
        route_from(TAILSCALE_PROBE),
        route_from(INTERNET_PROBE),
        port,
    )
}

/// The local address the route to `to` leaves from.
fn route_from(to: SocketAddrV4) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(to).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) => Some(*address.ip()),
        SocketAddr::V6(_) => None,
    }
}

/// The addresses to report, from the routes to Tailscale and to the internet.
fn pick(tailscale: Option<Ipv4Addr>, internet: Option<Ipv4Addr>, port: u16) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(ip) = tailscale.filter(|ip| is_tailscale(*ip)) {
        found.push(ip);
    }
    if let Some(ip) =
        internet.filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && !found.contains(ip))
    {
        found.push(ip);
    }
    found
        .iter()
        .map(|ip| format!("http://{ip}:{port}"))
        .collect()
}

/// Whether `ip` is in Tailscale's range, 100.64.0.0/10.
fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Why the network listener could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Another program is listening on the port.
    PortInUse(u16),
    /// The operating system refused.
    Io(io::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::PortInUse(port) => write!(
                f,
                "port {port} is in use by another program; choose another with --port, or \
                 serve on the local socket only with --local-only"
            ),
            OpenError::Io(error) => write!(f, "could not listen on the network: {error}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::PortInUse(_) => None,
            OpenError::Io(error) => Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Ipv4Addr {
        text.parse().unwrap()
    }

    #[test]
    fn tailscale_is_100_64_to_100_127() {
        assert!(is_tailscale(ip("100.64.0.0")));
        assert!(is_tailscale(ip("100.101.102.103")));
        assert!(is_tailscale(ip("100.127.255.255")));
        assert!(!is_tailscale(ip("100.63.255.255")));
        assert!(!is_tailscale(ip("100.128.0.0")));
        assert!(!is_tailscale(ip("192.168.1.20")));
    }

    #[test]
    fn tailscale_comes_first() {
        assert_eq!(
            pick(Some(ip("100.101.102.103")), Some(ip("192.168.1.20")), 4673),
            ["http://100.101.102.103:4673", "http://192.168.1.20:4673"]
        );
    }

    #[test]
    fn the_route_to_tailscale_counts_only_from_a_tailscale_address() {
        // Without Tailscale the route to it is the default route.
        assert_eq!(
            pick(Some(ip("192.168.1.20")), Some(ip("192.168.1.20")), 80),
            ["http://192.168.1.20:80"]
        );
    }

    #[test]
    fn an_address_is_reported_once() {
        assert_eq!(
            pick(Some(ip("100.101.102.103")), Some(ip("100.101.102.103")), 80),
            ["http://100.101.102.103:80"]
        );
    }

    #[test]
    fn loopback_and_unspecified_are_never_reported() {
        assert!(pick(Some(ip("127.0.0.1")), Some(ip("127.0.0.1")), 80).is_empty());
        assert!(pick(Some(ip("0.0.0.0")), Some(ip("0.0.0.0")), 80).is_empty());
        assert!(pick(None, None, 80).is_empty());
    }

    #[test]
    fn a_route_missing_leaves_its_address_out() {
        assert_eq!(
            pick(None, Some(ip("192.168.1.20")), 80),
            ["http://192.168.1.20:80"]
        );
        assert_eq!(
            pick(Some(ip("100.64.0.1")), None, 80),
            ["http://100.64.0.1:80"]
        );
    }

    #[tokio::test]
    async fn port_zero_binds_a_free_port_and_opens_on_it_again() {
        let sharing = Sharing::new(0);
        let on = sharing.open().await.unwrap();
        assert!(on.on);
        let port = sharing.port();
        assert_ne!(port, 0);
        for address in &on.addresses {
            assert!(address.ends_with(&format!(":{port}")), "{address}");
        }
        let off = sharing.close().await;
        assert_eq!(
            off,
            hoard_api::Sharing {
                on: false,
                addresses: vec![]
            }
        );
        std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap_err();
        sharing.open().await.unwrap();
        assert_eq!(sharing.port(), port);
        std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        sharing.stop().await;
    }

    #[tokio::test]
    async fn a_port_in_use_is_named() {
        let taken = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let sharing = Sharing::new(port);
        let error = sharing.open().await.unwrap_err();
        assert!(
            matches!(error, OpenError::PortInUse(p) if p == port),
            "{error:?}"
        );
        assert!(error.to_string().contains(&port.to_string()), "{error}");
        assert!(!sharing.state().on);
    }
}
