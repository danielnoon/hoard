//! The network listener: the same API as the local socket, over TCP, for paired
//! devices (docs/design/server.md).
//!
//! This is the only module that knows the network listener is a TCP socket. An admin
//! opens and closes it while the server runs, through [`Sharing`]; every connection to
//! it is a network peer, which proves who it is with a device's token.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::auth::Peer;
use crate::connections::{self, Limits};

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
    /// Addresses a test fixed, reported in place of the ones found.
    fixed_addresses: Mutex<Option<Vec<String>>>,
    /// Whether a test fixed the address to loopback on whatever port the listener opens on.
    fixed_loopback: AtomicBool,
}

#[derive(Debug)]
struct Control {
    listener: Listener,
    /// What serves the listener's connections, from [`Sharing::serve`] until
    /// [`Sharing::stop`]. It holds the server's state, and with it this listener, so it is
    /// let go when the server stops.
    router: Option<Router>,
    /// The limits on the listener's connections.
    limits: Limits,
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
    /// How many connections the listener has open, read by tests through
    /// [`Sharing::connections`].
    #[cfg(test)]
    connections: watch::Receiver<usize>,
}

impl Sharing {
    /// A listener on `port`, closed. Port 0 binds any free port.
    pub fn new(port: u16) -> Sharing {
        Sharing {
            inner: Arc::new(Inner {
                control: tokio::sync::Mutex::new(Control {
                    listener: Listener::Closed,
                    router: None,
                    limits: Limits::default(),
                    deadline: crate::DRAIN_DEADLINE,
                    stopped: false,
                    draining: Vec::new(),
                }),
                open_port: Mutex::new(None),
                port: AtomicU16::new(port),
                fixed_addresses: Mutex::new(None),
                fixed_loopback: AtomicBool::new(false),
            }),
        }
    }

    /// The port the listener binds when it opens: the one it was given, or, once it has
    /// been opened on port 0, the one it was given then.
    pub fn port(&self) -> u16 {
        self.inner.port.load(Ordering::Relaxed)
    }

    /// For tests, as `Server::state` is: reports `addresses` while the listener is open,
    /// in place of the ones the machine's routes give, which differ from machine to
    /// machine.
    pub fn fix_addresses(&self, addresses: Vec<String>) {
        *self.inner.fixed_addresses.lock().expect("never poisoned") = Some(addresses);
    }

    /// For tests, as [`Sharing::fix_addresses`] is, for a listener opened on port 0: reports
    /// `http://127.0.0.1:<the port it got>` while the listener is open.
    pub fn fix_loopback(&self) {
        self.inner.fixed_loopback.store(true, Ordering::Relaxed);
    }

    /// Whether the listener is open, and where it can be reached.
    pub fn state(&self) -> hoard_api::Sharing {
        let open_port = *self.inner.open_port.lock().expect("never poisoned");
        match open_port {
            Some(port) => hoard_api::Sharing {
                on: true,
                addresses: if self.inner.fixed_loopback.load(Ordering::Relaxed) {
                    vec![format!("http://127.0.0.1:{port}")]
                } else {
                    self.inner
                        .fixed_addresses
                        .lock()
                        .expect("never poisoned")
                        .clone()
                        .unwrap_or_else(|| addresses(port))
                },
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
        self.open_locked(&mut control).await?;
        Ok(self.state())
    }

    /// Opens or closes the listener, as [`Sharing::open`] and [`Sharing::close`] do, and
    /// calls `changed` when that changed whether it is open: under the listener's lock,
    /// so changes are told in the order they were made, each once. The change and its
    /// telling start when this is called, in a task of their own, and complete whether or
    /// not the future is awaited or dropped, as a handler is when its client goes away.
    /// Must be called inside a tokio runtime.
    pub fn change(
        &self,
        on: bool,
        changed: impl FnOnce() + Send + 'static,
    ) -> impl Future<Output = Result<hoard_api::Sharing, OpenError>> + Send + 'static {
        let sharing = self.clone();
        let changing = tokio::spawn(async move {
            let mut control = sharing.inner.control.lock().await;
            let did = if on {
                sharing.open_locked(&mut control).await?
            } else {
                let was_open = sharing.close_locked(&mut control).await;
                if was_open {
                    tracing::info!("closed the network listener");
                }
                was_open
            };
            if did {
                changed();
            }
            Ok(sharing.state())
        });
        async move {
            match changing.await {
                Ok(result) => result,
                Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                Err(error) => panic!("changing the network listener was cancelled: {error}"),
            }
        }
    }

    /// Opens the listener, holding `control`, if it is closed. Says whether it opened it.
    async fn open_locked(&self, control: &mut Control) -> Result<bool, OpenError> {
        if !matches!(control.listener, Listener::Closed) {
            return Ok(false);
        }
        if control.stopped {
            return Err(OpenError::Stopping);
        }
        let port = self.port();
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
            .await
            .map_err(|error| match error.kind() {
                io::ErrorKind::AddrInUse => OpenError::PortInUse(port),
                _ => OpenError::Io { port, error },
            })?;
        let bound = listener
            .local_addr()
            .map_err(|error| OpenError::Io { port, error })?
            .port();
        self.inner.port.store(bound, Ordering::Relaxed);
        control.listener = match control.router.clone() {
            Some(router) => {
                Listener::Serving(serve(listener, router, control.limits, control.deadline))
            }
            None => Listener::Bound(listener),
        };
        *self.inner.open_port.lock().expect("never poisoned") = Some(bound);
        let state = self.state();
        tracing::info!(
            port = bound,
            addresses = %state.addresses.join(" "),
            "opened the network listener"
        );
        Ok(true)
    }

    /// Closes the listener, if it is open. The returned future ends once the listening
    /// socket is closed, so the port is free. Its event streams end at once; the other
    /// connections it had finish in the background, within the drain deadline, which is
    /// what lets a request that closes the listener get its answer over it.
    ///
    /// The closing starts when this is called, in a task of its own, and completes
    /// whether or not the future is awaited or dropped, as a handler is when its client
    /// goes away. Must be called inside a tokio runtime.
    pub fn close(&self) -> impl Future<Output = hoard_api::Sharing> + Send + 'static {
        let sharing = self.clone();
        let closing = tokio::spawn(async move {
            let mut control = sharing.inner.control.lock().await;
            if sharing.close_locked(&mut control).await {
                tracing::info!("closed the network listener");
            }
            drop(control);
            sharing.state()
        });
        async move {
            match closing.await {
                Ok(state) => state,
                Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                Err(error) => panic!("closing the network listener was cancelled: {error}"),
            }
        }
    }

    /// Serves the listener with `router` from now on, its connections under `limits`:
    /// now, if it is open, and whenever it is opened. The connections of a listener
    /// closed later get `deadline` to finish.
    pub(crate) async fn serve(&self, router: Router, limits: Limits, deadline: Duration) {
        let mut control = self.inner.control.lock().await;
        control.limits = limits;
        control.deadline = deadline;
        if let Listener::Bound(_) = control.listener {
            let Listener::Bound(listener) =
                std::mem::replace(&mut control.listener, Listener::Closed)
            else {
                unreachable!()
            };
            control.listener = Listener::Serving(serve(listener, router.clone(), limits, deadline));
        }
        control.router = Some(router);
    }

    /// How many connections the open listener has, as it changes; `None` while it is not
    /// serving. For tests, which wait for the server to have accepted a connection.
    #[cfg(test)]
    pub(crate) async fn connections(&self) -> Option<watch::Receiver<usize>> {
        match &self.inner.control.lock().await.listener {
            Listener::Serving(serving) => Some(serving.connections.clone()),
            _ => None,
        }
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
            Listener::Serving(Serving {
                stop, closed, task, ..
            }) => {
                stop.send_replace(true);
                // Written down before the wait, so that it holds even if this is dropped.
                control.draining.push(task);
                *self.inner.open_port.lock().expect("never poisoned") = None;
                // Ends with an error when the listener is dropped, which is the point.
                let _ = closed.await;
                true
            }
        };
        *self.inner.open_port.lock().expect("never poisoned") = None;
        was_open
    }
}

/// Serves `listener` with `router` until told to stop, then as
/// [`connections::serve`] does: its event streams end at once, the rest of its
/// connections get up to `deadline` to finish.
fn serve(listener: TcpListener, router: Router, limits: Limits, deadline: Duration) -> Serving {
    let (stop, mut stopping) = watch::channel(false);
    let (closed_tx, closed) = oneshot::channel();
    let (open, _) = watch::channel(0);
    #[cfg(test)]
    let count = open.subscribe();
    let listener = NetworkListener {
        listener,
        _closed: closed_tx,
    };
    let told = async move {
        // A sender dropped without a word is told too.
        let _ = stopping.wait_for(|stopping| *stopping).await;
    };
    let task = tokio::spawn(connections::serve(
        listener,
        router,
        // Every connection to it is a network peer, from whatever address, loopback
        // included (docs/design/auth.md).
        Peer::Network,
        limits,
        told,
        deadline,
        open,
    ));
    Serving {
        stop,
        closed,
        task,
        #[cfg(test)]
        connections: count,
    }
}

/// The TCP listener as it is served. Dropping it closes the listening socket and tells
/// whoever holds the other end of `_closed`.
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
    /// The server is stopping, and opens nothing more.
    Stopping,
    /// The operating system refused to listen on `port`.
    Io { port: u16, error: io::Error },
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::PortInUse(port) => write!(
                f,
                "port {port} is in use by another program; choose another with --port, or \
                 serve on the local socket only with --local-only"
            ),
            OpenError::Stopping => write!(f, "the server is stopping"),
            OpenError::Io { port, error } => {
                write!(f, "could not listen on the network on port {port}: {error}")
            }
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::PortInUse(_) | OpenError::Stopping => None,
            OpenError::Io { error, .. } => Some(error),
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
    async fn a_fixed_loopback_address_names_the_port_the_listener_got() {
        let sharing = Sharing::new(0);
        sharing.fix_loopback();
        let on = sharing.open().await.unwrap();
        assert_eq!(
            on.addresses,
            [format!("http://127.0.0.1:{}", sharing.port())]
        );
        sharing.stop().await;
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

    /// A listener on a free port, served by an empty router whose closed connections get
    /// `deadline`. A half request is not ended before that: the head timeout is [`HANG`].
    async fn serving(deadline: Duration) -> Sharing {
        let sharing = Sharing::new(0);
        sharing.open().await.unwrap();
        let limits = Limits {
            header_read: HANG,
            ..Limits::default()
        };
        sharing.serve(Router::new(), limits, deadline).await;
        sharing
    }

    /// Far past every limit here: a bound that turns a hang into a failure.
    const HANG: Duration = Duration::from_secs(600);

    const DEADLINE: Duration = Duration::from_secs(10);

    /// A connection that has sent part of a request head, accepted by the server.
    async fn half_a_request(sharing: &Sharing) -> TcpStream {
        use tokio::io::AsyncWriteExt;
        let mut connections = sharing.connections().await.expect("the listener serves");
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, sharing.port()))
            .await
            .unwrap();
        stream
            .write_all(b"GET /api/server-info HTTP/1.1\r\nHost: localhost\r\n")
            .await
            .unwrap();
        // Until the server has taken the connection.
        tokio::time::timeout(HANG, connections.wait_for(|open| *open >= 1))
            .await
            .expect("the server accepted the connection")
            .unwrap();
        stream
    }

    /// Waits for the server to end `stream`. For the real clock: the paused one would
    /// jump to [`HANG`] if the kernel delivered the close a moment late.
    async fn ended(stream: &mut TcpStream) {
        use tokio::io::AsyncReadExt;
        let mut buffer = [0; 256];
        let ended = async {
            // A response would be the server answering; it has nothing to answer.
            while let Ok(1..) = stream.read(&mut buffer).await {}
        };
        tokio::time::timeout(HANG, ended)
            .await
            .expect("the server ended the connection");
    }

    #[tokio::test]
    async fn a_close_whose_caller_is_dropped_still_closes() {
        let sharing = serving(DEADLINE).await;
        let port = sharing.port();
        let mut stream = half_a_request(&sharing).await;
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        // Polled once, then dropped, as a handler is when its client goes away.
        tokio::select! {
            biased;
            _ = sharing.close() => panic!("closing finished in one poll"),
            () = std::future::ready(()) => {}
        }
        while sharing.state().on {
            assert!(started.elapsed() < HANG, "the state stayed on");
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that sharing turned off; HANG bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap_err();
        // A test of the drain deadline, on the paused clock: stopping waits for the
        // closed listener's connections, cut at the deadline.
        sharing.stop().await;
        let elapsed = started.elapsed();
        assert!(
            elapsed >= DEADLINE && elapsed < DEADLINE + Duration::from_secs(1),
            "stopping did not wait for the closed listener ({elapsed:?})"
        );
        // Ended already, since stopping waited for it: a hang bound, not a wait.
        tokio::time::resume();
        ended(&mut stream).await;
    }

    #[tokio::test]
    async fn the_deadline_ends_the_connections_of_a_closed_listener() {
        let sharing = serving(DEADLINE).await;
        let mut stream = half_a_request(&sharing).await;
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        sharing.close().await;
        // Waits for the closed listener's connections.
        sharing.stop().await;
        // A test of the drain deadline, on the paused clock.
        let elapsed = started.elapsed();
        assert!(
            elapsed >= DEADLINE && elapsed < DEADLINE + Duration::from_secs(1),
            "{elapsed:?}"
        );
        tokio::time::resume();
        ended(&mut stream).await;
    }

    #[tokio::test]
    async fn a_change_is_told_once_and_asking_for_the_state_it_is_in_tells_nothing() {
        let sharing = Sharing::new(0);
        let (told, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let tell = |what: &'static str| {
            let told = told.clone();
            move || told.send(what).unwrap()
        };
        assert!(sharing.change(true, tell("on")).await.unwrap().on);
        assert!(sharing.change(true, tell("on again")).await.unwrap().on);
        assert!(!sharing.change(false, tell("off")).await.unwrap().on);
        assert!(!sharing.change(false, tell("off again")).await.unwrap().on);
        drop(told);
        let mut all = Vec::new();
        while let Some(what) = changes.recv().await {
            all.push(what);
        }
        assert_eq!(all, ["on", "off"]);
        sharing.stop().await;
    }

    #[tokio::test]
    async fn a_change_whose_caller_is_dropped_is_still_made_and_told() {
        let sharing = Sharing::new(0);
        let (told, changed) = tokio::sync::oneshot::channel();
        // Dropped before it is polled, as a handler is when its client goes away.
        drop(sharing.change(true, move || told.send(()).unwrap()));
        tokio::time::timeout(HANG, changed)
            .await
            .expect("the change was told")
            .unwrap();
        assert!(sharing.state().on);
        sharing.stop().await;
    }

    #[tokio::test]
    async fn a_refused_open_tells_nothing() {
        let taken = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let sharing = Sharing::new(taken.local_addr().unwrap().port());
        let error = sharing.change(true, || panic!("told")).await.unwrap_err();
        assert!(matches!(error, OpenError::PortInUse(_)), "{error:?}");
        sharing.stop().await;
    }

    #[tokio::test]
    async fn opening_while_stopping_is_refused_as_stopping() {
        let sharing = Sharing::new(0);
        sharing.stop().await;
        let error = sharing.open().await.unwrap_err();
        assert!(matches!(error, OpenError::Stopping), "{error:?}");
        assert!(!sharing.state().on);
    }

    #[test]
    fn every_refusal_but_stopping_names_the_port() {
        for error in [
            OpenError::PortInUse(4673),
            OpenError::Io {
                port: 4673,
                error: io::Error::from(io::ErrorKind::PermissionDenied),
            },
            OpenError::Io {
                port: 4673,
                error: io::Error::from(io::ErrorKind::AddrNotAvailable),
            },
        ] {
            assert!(error.to_string().contains("4673"), "{error}");
        }
        assert_eq!(OpenError::Stopping.to_string(), "the server is stopping");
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
