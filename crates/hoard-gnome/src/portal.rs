//! The Background portal, called over gio's D-Bus (docs/design/gnome.md, Background
//! permission).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use gtk::glib::prelude::*;
use gtk::{gio, glib};

use crate::profile::Profile;
use crate::strings;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const BACKGROUND: &str = "org.freedesktop.portal.Background";
const REQUEST: &str = "org.freedesktop.portal.Request";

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

/// Asks the portal whether Hoard may run in the background, and to start it at login
/// without a window when `autostart`. A request that fails is [`System::NoPortal`].
pub async fn request_background(autostart: bool) -> System {
    if !Profile::current().background() {
        return System::Refused;
    }
    request(autostart).await.unwrap_or(System::NoPortal)
}

async fn request(autostart: bool) -> Result<System, glib::Error> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let connection = gio::bus_get_future(gio::BusType::Session).await?;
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
                let code = signal.parameters.child_value(0).get::<u32>();
                let results = glib::VariantDict::new(Some(&signal.parameters.child_value(1)));
                let system = code.map_or(System::NoPortal, |code| read_response(code, &results));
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
    if let Some(returned) = handle.child_value(0).str()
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
            .await
    }
    .await;
    if let Err(error) = &result {
        eprintln!("hoard-gnome: could not set the status: {}", error.message());
    }
    result.is_ok()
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
