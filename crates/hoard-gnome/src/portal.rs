//! The Background portal, called over gio's D-Bus (docs/design/gnome.md, Background
//! permission).

use std::cell::RefCell;
use std::pin::pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures_util::future::{self, Either};
use gtk::glib::prelude::*;
use gtk::{gio, glib};

use crate::profile::Profile;
use crate::strings;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const BACKGROUND: &str = "org.freedesktop.portal.Background";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// How long the portal is waited for: the bus, the call and its `Response` together.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

/// What the system says about running in the background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// It allows it; `autostart` is whether it set up starting at login as asked.
    Allowed { autostart: bool },
    /// It refuses it, or the user cancelled the request.
    Refused,
    /// There is nothing to answer: no session bus, no portal, or an answer that makes
    /// no sense.
    NoPortal,
}

/// The path of the Request the portal makes for `token`, called from the connection
/// whose unique name is `unique_name`.
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

/// What the portal's `Response` says: `code` and `results`.
pub fn read_response(code: u32, results: &glib::VariantDict) -> System {
    match code {
        0 => {
            let flag = |key: &str| results.lookup::<bool>(key).ok().flatten().unwrap_or(false);
            if flag("background") {
                System::Allowed {
                    autostart: flag("autostart"),
                }
            } else {
                System::Refused
            }
        }
        1 => System::Refused,
        _ => System::NoPortal,
    }
}

/// What `ask` answers, or [`System::NoPortal`] once `limit` has passed without it.
async fn within(limit: Duration, ask: impl Future<Output = System>) -> System {
    match future::select(pin!(ask), glib::timeout_future(limit)).await {
        Either::Left((system, _)) => system,
        Either::Right(_) => System::NoPortal,
    }
}

/// What a `Response` with these `parameters` says, whatever they are.
fn answered(parameters: &glib::Variant) -> System {
    if parameters.type_().as_str() != "(ua{sv})" {
        return System::NoPortal;
    }
    let results = glib::VariantDict::new(Some(&parameters.child_value(1)));
    parameters
        .child_value(0)
        .get::<u32>()
        .map_or(System::NoPortal, |code| read_response(code, &results))
}

/// Asks the portal whether Hoard may run in the background, and to start it at login
/// without a window when `autostart`. A request that fails, or is not answered within
/// 30 seconds, is [`System::NoPortal`].
pub async fn request_background(autostart: bool) -> System {
    if !Profile::current().background() {
        return System::Refused;
    }
    within(ANSWER_LIMIT, async {
        match gio::bus_get_future(gio::BusType::Session).await {
            Ok(connection) => request(&connection, autostart)
                .await
                .unwrap_or(System::NoPortal),
            Err(_) => System::NoPortal,
        }
    })
    .await
}

async fn request(connection: &gio::DBusConnection, autostart: bool) -> Result<System, glib::Error> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let token = format!("hoard{}", COUNTER.fetch_add(1, Ordering::Relaxed));
    let unique = connection.unique_name().unwrap_or_default();
    let path = request_path(&unique, &token);

    let (send, answer) = futures_channel::oneshot::channel::<System>();
    let send = Rc::new(RefCell::new(Some(send)));
    let subscribe = |path: &str| {
        let send = send.clone();
        connection.subscribe_to_signal(
            Some(DESTINATION),
            Some(REQUEST),
            Some("Response"),
            Some(path),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let system = answered(signal.parameters);
                if let Some(send) = send.borrow_mut().take() {
                    let _ = send.send(system);
                }
            },
        )
    };
    // Subscribed before the call, so that a quick answer is not missed.
    let mut subscriptions = vec![subscribe(&path)];

    let options = glib::VariantDict::new(None);
    options.insert("handle_token", token.as_str());
    options.insert("reason", strings::background_reason());
    options.insert("autostart", autostart);
    options.insert("commandline", ["hoard-gnome", "--background"].as_slice());
    options.insert("dn-activatable", false);
    let parameters = glib::Variant::tuple_from_iter(["".to_variant(), options.end()]);
    let handle = connection
        .call_future(
            Some(DESTINATION),
            OBJECT,
            BACKGROUND,
            "RequestBackground",
            Some(&parameters),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await?;
    // An old portal does not use the path the token gives.
    if handle.type_().as_str() == "(o)"
        && let Some(returned) = handle.child_value(0).str()
        && returned != path
    {
        subscriptions.push(subscribe(returned));
    }
    let system = answer.await.unwrap_or(System::NoPortal);
    drop(subscriptions);
    Ok(system)
}

/// Sets the line Background Apps shows under Hoard's name. An error is written to
/// standard error and otherwise ignored: the portal refuses it outside a sandbox. Whether
/// the portal took it.
pub async fn set_status(message: &str) -> bool {
    if !Profile::current().background() {
        return false;
    }
    let result = async {
        let connection = gio::bus_get_future(gio::BusType::Session).await?;
        status(&connection, message).await
    }
    .await;
    if let Err(error) = &result {
        eprintln!("hoard-gnome: could not set the status: {}", error.message());
    }
    result.is_ok()
}

async fn status(connection: &gio::DBusConnection, message: &str) -> Result<(), glib::Error> {
    let options = glib::VariantDict::new(None);
    options.insert("message", message);
    connection
        .call_future(
            Some(DESTINATION),
            OBJECT,
            BACKGROUND,
            "SetStatus",
            Some(&glib::Variant::tuple_from_iter([options.end()])),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(background: Option<bool>, autostart: Option<bool>) -> glib::VariantDict {
        let results = glib::VariantDict::new(None);
        if let Some(background) = background {
            results.insert("background", background);
        }
        if let Some(autostart) = autostart {
            results.insert("autostart", autostart);
        }
        results
    }

    #[test]
    fn the_request_path_comes_from_the_unique_name_and_the_token() {
        assert_eq!(
            request_path(":1.42", "hoard0"),
            "/org/freedesktop/portal/desktop/request/1_42/hoard0"
        );
    }

    #[test]
    fn a_granted_response_says_whether_autostart_was_too() {
        assert_eq!(
            read_response(0, &results(Some(true), Some(true))),
            System::Allowed { autostart: true }
        );
        assert_eq!(
            read_response(0, &results(Some(true), Some(false))),
            System::Allowed { autostart: false }
        );
        assert_eq!(
            read_response(0, &results(Some(true), None)),
            System::Allowed { autostart: false }
        );
    }

    #[test]
    fn a_refused_or_cancelled_response_is_refused() {
        assert_eq!(
            read_response(0, &results(Some(false), Some(false))),
            System::Refused
        );
        assert_eq!(read_response(0, &results(None, None)), System::Refused);
        assert_eq!(
            read_response(1, &results(Some(true), None)),
            System::Refused
        );
    }

    #[test]
    fn any_other_response_is_no_portal() {
        assert_eq!(
            read_response(2, &results(Some(true), None)),
            System::NoPortal
        );
        assert_eq!(read_response(9, &results(None, None)), System::NoPortal);
    }
}

/// A fake `org.freedesktop.portal.Desktop` on a private bus of its own.
#[cfg(test)]
mod bus_tests {
    use std::ffi::OsStr;
    use std::time::Instant;

    use gtk::gio::prelude::DataInputStreamExtManual;
    use hoard_core::http::testing::HANG;
    use rustix::process::Signal;

    use super::*;

    const REQUESTED: &str = "/org/freedesktop/portal/desktop/request/other/handle";

    /// A `dbus-daemon` of the test's own, killed when dropped, or with the test's process
    /// if that aborts.
    struct Bus {
        daemon: gio::Subprocess,
        address: String,
    }

    impl Bus {
        async fn start() -> Bus {
            let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_PIPE);
            launcher.set_child_setup(|| {
                let _ = rustix::process::set_parent_process_death_signal(Some(Signal::KILL));
            });
            let argv = ["dbus-daemon", "--session", "--nofork", "--print-address"];
            let daemon = launcher
                .spawn(&argv.map(OsStr::new))
                .expect("dbus-daemon runs");
            let stdout = daemon.stdout_pipe().expect("piped");
            let address = gio::DataInputStream::new(&stdout)
                .read_line_utf8_future(glib::Priority::DEFAULT)
                .await
                .expect("reads its output")
                .expect("the bus says its address")
                .to_string();
            Bus { daemon, address }
        }

        async fn connect(&self) -> gio::DBusConnection {
            gio::DBusConnection::for_address_future(
                &self.address,
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                    | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                None,
            )
            .await
            .expect("connects to the private bus")
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            self.daemon.force_exit();
            let _ = self.daemon.wait(gio::Cancellable::NONE);
        }
    }

    /// A method call the fake portal got.
    struct Call {
        connection: gio::DBusConnection,
        caller: String,
        method: String,
        parameters: glib::Variant,
        invocation: gio::DBusMethodInvocation,
    }

    impl Call {
        /// The options of a `RequestBackground`.
        fn options(&self) -> glib::VariantDict {
            glib::VariantDict::new(Some(&self.parameters.child_value(1)))
        }

        /// The path the caller's token gives.
        fn token_path(&self) -> String {
            let token = self.options().lookup::<String>("handle_token");
            request_path(&self.caller, &token.unwrap().expect("a token"))
        }

        fn respond(&self, path: &str, parameters: &glib::Variant) {
            respond(&self.connection, &self.caller, path, parameters).expect("the fake emits");
        }

        /// Returns `path` as the Request's handle.
        fn return_handle(self, path: &str) {
            let path = glib::variant::ObjectPath::try_from(path).expect("a path");
            self.invocation.return_value(Some(&(path,).to_variant()));
        }
    }

    fn respond(
        connection: &gio::DBusConnection,
        caller: &str,
        path: &str,
        parameters: &glib::Variant,
    ) -> Result<(), glib::Error> {
        connection.emit_signal(Some(caller), path, REQUEST, "Response", Some(parameters))
    }

    /// The parameters of a `Response`.
    fn response(code: u32, background: bool, autostart: bool) -> glib::Variant {
        let results = glib::VariantDict::new(None);
        results.insert("background", background);
        results.insert("autostart", autostart);
        glib::Variant::tuple_from_iter([code.to_variant(), results.end()])
    }

    /// Runs `run`, and fails the test if it takes [`HANG`].
    async fn bounded(run: impl Future<Output = ()>) {
        match future::select(pin!(run), glib::timeout_future(HANG)).await {
            Either::Left(_) => {}
            Either::Right(_) => panic!("the test hung"),
        }
    }

    /// Runs `test` against a portal that answers each call with `portal`, whose
    /// `RequestBackground` returns a value of the type `handle_type`.
    fn with_portal_returning(
        handle_type: &str,
        portal: impl Fn(Call) + 'static,
        test: impl AsyncFnOnce(gio::DBusConnection),
    ) {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(bounded(async {
                    let bus = Bus::start().await;
                    let server = bus.connect().await;
                    let xml = format!(
                        "<node><interface name='{BACKGROUND}'>\
                         <method name='RequestBackground'>\
                         <arg type='s' direction='in'/><arg type='a{{sv}}' direction='in'/>\
                         <arg type='{handle_type}' direction='out'/></method>\
                         <method name='SetStatus'><arg type='a{{sv}}' direction='in'/></method>\
                         </interface></node>"
                    );
                    let interface = gio::DBusNodeInfo::for_xml(&xml)
                        .expect("the XML is right")
                        .lookup_interface(BACKGROUND)
                        .expect("the interface is there");
                    server
                        .register_object(OBJECT, &interface)
                        .method_call(
                            move |connection, caller, _, _, method, parameters, invocation| {
                                portal(Call {
                                    connection,
                                    caller: caller.expect("a caller").to_owned(),
                                    method: method.to_owned(),
                                    parameters,
                                    invocation,
                                });
                            },
                        )
                        .build()
                        .expect("registers");
                    // Owned before the client asks.
                    server
                        .call_future(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&(DESTINATION, 0u32).to_variant()),
                            None,
                            gio::DBusCallFlags::NONE,
                            -1,
                        )
                        .await
                        .expect("takes the portal's name");
                    test(bus.connect().await).await;
                }));
            })
            .expect("a context of the test's own");
    }

    fn with_portal(portal: impl Fn(Call) + 'static, test: impl AsyncFnOnce(gio::DBusConnection)) {
        with_portal_returning("o", portal, test);
    }

    /// Answers with `response` on the token's path, before the call returns.
    fn answering(response: glib::Variant) -> impl Fn(Call) {
        move |call| {
            let path = call.token_path();
            call.respond(&path, &response);
            call.return_handle(&path);
        }
    }

    fn asked(response: glib::Variant, expected: System) {
        with_portal(answering(response), async |client| {
            assert_eq!(request(&client, true).await.expect("asks"), expected);
        });
    }

    #[test]
    fn a_response_before_the_call_returns_is_heard_on_the_tokens_path() {
        asked(response(0, true, true), System::Allowed { autostart: true });
    }

    #[test]
    fn granted_without_autostart_and_refused() {
        asked(
            response(0, true, false),
            System::Allowed { autostart: false },
        );
        asked(response(0, false, false), System::Refused);
        asked(response(1, false, false), System::Refused);
    }

    #[test]
    fn a_response_on_another_path_the_call_returns_is_heard() {
        with_portal(
            |call| {
                let (connection, caller) = (call.connection.clone(), call.caller.clone());
                call.return_handle(REQUESTED);
                // Sent again until the client, which subscribes after the call returns,
                // has heard it.
                glib::source::timeout_source_new(
                    Duration::from_millis(5),
                    None,
                    glib::Priority::DEFAULT,
                    move || {
                        // It fails once the test is over and its bus gone.
                        match respond(&connection, &caller, REQUESTED, &response(0, true, false)) {
                            Ok(()) => glib::ControlFlow::Continue,
                            Err(_) => glib::ControlFlow::Break,
                        }
                    },
                )
                .attach(Some(&glib::MainContext::ref_thread_default()));
            },
            async |client| {
                assert_eq!(
                    request(&client, false).await.expect("asks"),
                    System::Allowed { autostart: false }
                );
            },
        );
    }

    #[test]
    fn a_response_of_another_type_is_no_portal_at_once() {
        for parameters in [
            ("nonsense",).to_variant(),
            (0u32,).to_variant(),
            (0u32, "nonsense").to_variant(),
        ] {
            asked(parameters, System::NoPortal);
        }
    }

    #[test]
    fn a_handle_that_is_no_object_path_is_not_subscribed() {
        with_portal_returning(
            "s",
            |call| {
                let path = call.token_path();
                call.respond(&path, &response(0, true, true));
                call.invocation
                    .return_value(Some(&("nonsense",).to_variant()));
            },
            async |client| {
                assert_eq!(
                    request(&client, true).await.expect("asks"),
                    System::Allowed { autostart: true }
                );
            },
        );
    }

    #[test]
    fn a_portal_that_never_answers_is_no_portal_once_the_limit_has_passed() {
        let (send, received) = futures_channel::oneshot::channel();
        let send = RefCell::new(Some(send));
        with_portal(
            move |call| {
                if let Some(send) = send.borrow_mut().take() {
                    let _ = send.send(());
                }
                let path = call.token_path();
                call.return_handle(&path);
            },
            async |client| {
                let limit = Duration::from_millis(200);
                let started = Instant::now();
                let ask = async { request(&client, false).await.expect("asks") };
                assert_eq!(within(limit, ask).await, System::NoPortal);
                assert!(started.elapsed() >= limit);
                // The request reached the portal, however late on a slow machine.
                received.await.expect("the portal got the request");
            },
        );
    }

    #[test]
    fn the_request_sends_its_options() {
        let sent = Rc::new(RefCell::new(None));
        let kept = sent.clone();
        with_portal(
            move |call| {
                *kept.borrow_mut() = Some(call.parameters.clone());
                answering(response(0, true, true))(call);
            },
            async |client| {
                request(&client, true).await.expect("asks");
            },
        );
        let parameters = sent.borrow_mut().take().expect("asked");
        assert_eq!(parameters.child_value(0).str(), Some(""));
        let options = glib::VariantDict::new(Some(&parameters.child_value(1)));
        let flag = |key: &str| options.lookup::<bool>(key).unwrap();
        assert_eq!(flag("autostart"), Some(true));
        assert_eq!(flag("dn-activatable"), Some(false));
        assert_eq!(
            options.lookup::<Vec<String>>("commandline").unwrap(),
            Some(vec!["hoard-gnome".to_owned(), "--background".to_owned()])
        );
        let text = |key: &str| options.lookup::<String>(key).unwrap().unwrap();
        assert!(text("handle_token").starts_with("hoard"));
        assert_eq!(text("reason"), strings::background_reason());
    }

    #[test]
    fn the_status_is_set_and_a_refusal_of_it_is_an_error() {
        let messages = Rc::new(RefCell::new(Vec::new()));
        let kept = messages.clone();
        with_portal(
            move |call| {
                assert_eq!(call.method, "SetStatus");
                let options = glib::VariantDict::new(Some(&call.parameters.child_value(0)));
                let message = options.lookup::<String>("message").unwrap().unwrap();
                let refuse = message == "refuse me";
                kept.borrow_mut().push(message);
                if refuse {
                    call.invocation.return_dbus_error(
                        "org.freedesktop.portal.Error.NotAllowed",
                        "outside a sandbox",
                    );
                } else {
                    call.invocation.return_value(None);
                }
            },
            async |client| {
                status(&client, "Library running").await.expect("sets");
                let error = status(&client, "refuse me").await.expect_err("refused");
                assert!(error.message().contains("outside a sandbox"));
            },
        );
        assert_eq!(*messages.borrow(), ["Library running", "refuse me"]);
    }
}
