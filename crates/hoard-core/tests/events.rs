//! The event stream against a real `hoard-server`: a paired device's stream sees a
//! change another device makes, and ends when the device is revoked.

use std::time::Duration;

use hoard_api::{ErrorCode, ItemStateChange, Place, ServerEvent};
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::events::{Connection, EventSettings, EventStream, Subscription, Update};
use hoard_core::http::testing::HANG;
use hoard_core::pairing;
use hoard_core::runtime::Core;

mod support;
use support::Harness;

const SETTINGS: EventSettings = EventSettings {
    first_wait: Duration::from_millis(50),
    longest_wait: Duration::from_millis(200),
};

async fn next(updates: &mut Subscription) -> Option<Update> {
    tokio::time::timeout(HANG, updates.next())
        .await
        .expect("an update arrives")
}

#[tokio::test]
async fn a_paired_devices_stream_sees_a_change_and_ends_when_the_device_is_revoked() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let me = owner.me().await.unwrap();
    let made = owner.device_code().await.unwrap();
    let link = pairing::parse(&made.link).unwrap();
    let paired = pairing::pair(harness.tcp(), None, &link, "Laptop".into())
        .await
        .unwrap();
    let client = ApiClient::with_token(harness.tcp(), paired.address, paired.token);

    let core = Core::new().unwrap();
    let events = EventStream::start_with(&core, client.clone(), SETTINGS);
    let mut updates = events.subscribe();
    loop {
        match next(&mut updates).await.expect("the stream goes on") {
            Update::Connection(Connection::Connected) => break,
            Update::Connection(Connection::Connecting) => {}
            other => panic!("unexpected {other:?}"),
        }
    }

    // The owner's local device changes an item; the paired device is told.
    let id = harness.add_item().await;
    owner
        .change_item(
            id,
            ItemStateChange {
                inbox: Some(false),
                ..ItemStateChange::default()
            },
        )
        .await
        .unwrap();
    let changed = loop {
        match next(&mut updates).await.expect("the stream goes on") {
            Update::Event(event @ ServerEvent::ItemsChanged { .. }) => break event,
            Update::Event(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    };
    let ServerEvent::ItemsChanged {
        items,
        places,
        device,
        ..
    } = changed
    else {
        unreachable!()
    };
    assert_eq!(items, [id]);
    assert!(places.contains(&Place::Inbox), "{places:?}");
    assert_eq!(device, Some(me.device.id));

    // Revoking the paired device ends its stream: the server closes it, and the
    // reconnect is refused.
    owner
        .revoke_device(paired.user.id, paired.device.id)
        .await
        .unwrap();
    let ended = loop {
        let update = next(&mut updates)
            .await
            .expect("the stream ends with Ended");
        if let Update::Connection(Connection::Ended { error }) = update {
            break error;
        }
    };
    assert!(
        matches!(
            ended,
            ClientError::Refused {
                code: ErrorCode::Unauthenticated,
                ..
            }
        ),
        "{ended:?}"
    );
    assert!(next(&mut updates).await.is_none());
    assert!(matches!(events.connection(), Connection::Ended { .. }));

    drop(events);
    harness.stop().await;
}
