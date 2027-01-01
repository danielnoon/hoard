//! The event stream over HTTP: who may hold one, what it carries and to whom, resuming,
//! and what ends it.

mod support;

use std::time::Duration;

use hoard_api::{ItemId, Place, RefusalReason, Role};
use hoard_server::connections::HEADER_READ_TIMEOUT;
use hoard_server::events::{BUFFER, Events, ItemsChange, KEEP_ALIVE, PageRefusal, Refusal};
use hyper::Method;
use serde_json::{Value, json};
use support::{EventStream, ItemSpec, Paired, TestServer};

fn item_path(id: ItemId) -> String {
    format!("/api/items/{id}")
}

/// A change to items as the stream carries it.
fn changed(id: ItemId, places: &[&str], device: Option<i64>) -> Value {
    json!({"type": "items_changed", "items": [id.to_string()], "places": places, "device": device})
}

/// Publishes a notice straight through the hub, as a later slice's change would.
fn notice(server: &TestServer, id: ItemId, hidden: bool) {
    server.hub().items_changed(ItemsChange {
        items: vec![id],
        many: false,
        places: vec![Place::All],
        device: None,
        hidden,
    });
}

fn the_notice(id: ItemId) -> Value {
    changed(id, &["all"], None)
}

/// Lets `paired` see sensitive items: the grant, then the opt-in on their device.
async fn let_see_sensitive(server: &TestServer, paired: &Paired) {
    let path = format!("/api/users/{}", paired.user.id);
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    show_sensitive(server, paired, true).await;
}

async fn show_sensitive(server: &TestServer, paired: &Paired, shows: bool) {
    let reply = server
        .device(paired)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"shows_sensitive": shows})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

/// Reads `count` account notices from a user's stream.
async fn me_told(stream: &mut EventStream, count: usize) {
    for _ in 0..count {
        assert_eq!(stream.data().await["type"], "me_changed");
    }
}

async fn patch(server: &TestServer, by: &Paired, id: ItemId, body: Value) {
    let reply = server
        .device(by)
        .send(Method::PATCH, &item_path(id), Some(body))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

#[tokio::test]
async fn the_stream_needs_view_and_is_an_event_stream() {
    let server = TestServer::start().await;
    let owner = server.events(None).await;
    assert_eq!(owner.status, 200);
    assert_eq!(
        owner.headers.get("content-type").unwrap(),
        "text/event-stream"
    );
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let stream = server.device(&viewer).events(None).await;
    assert_eq!(stream.status, 200);
    let refused = server.network(None).get("/api/events").await;
    assert_eq!(refused.status, 401, "{refused:?}");
    assert_eq!(refused.json()["code"], "unauthenticated");
}

#[tokio::test]
async fn a_change_reaches_every_stream_with_the_device_that_made_it() {
    let server = TestServer::start().await;
    let editor = server.pair("Editor", Role::Editor).await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut owner = server.events(None).await;
    let mut watching = server.device(&viewer).events(None).await;
    let mut editing = server.device(&editor).events(None).await;

    patch(&server, &editor, id, json!({"inbox": false})).await;
    let expected = changed(id, &["all", "inbox"], Some(editor.device.id));
    for stream in [&mut owner, &mut watching, &mut editing] {
        assert_eq!(stream.data().await, expected);
    }

    // A change that changes nothing sends nothing: the next notice is the trash's.
    patch(
        &server,
        &editor,
        id,
        json!({"inbox": false, "trashed": false}),
    )
    .await;
    let reply = server
        .send(Method::PATCH, &item_path(id), json!({"trashed": true}))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let local = server.get("/api/me").await.json()["device"]["id"].clone();
    let expected = changed(id, &["all", "trash"], local.as_i64());
    for stream in [&mut owner, &mut watching, &mut editing] {
        assert_eq!(stream.data().await, expected);
    }
    // Restored and put back in the Inbox at once: from the Trash to All and the Inbox.
    patch(
        &server,
        &editor,
        id,
        json!({"inbox": true, "trashed": false}),
    )
    .await;
    assert_eq!(
        owner.data().await,
        changed(id, &["all", "inbox", "trash"], Some(editor.device.id))
    );
    owner.quiet(&server).await;
}

#[tokio::test]
async fn a_notice_about_a_sensitive_item_reaches_only_those_who_see_it_unless_it_was_marked() {
    let server = TestServer::start().await;
    let seeing = server.pair("Sees", Role::Editor).await;
    let_see_sensitive(&server, &seeing).await;
    let other = server.pair("Other", Role::Editor).await;
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    let plain = server.add_item(ItemSpec::default()).await;
    let mut sees = server.device(&seeing).events(None).await;
    let mut does_not = server.device(&other).events(None).await;
    let by = Some(seeing.device.id);

    patch(&server, &seeing, hidden, json!({"inbox": false})).await;
    patch(&server, &seeing, plain, json!({"inbox": false})).await;
    assert_eq!(sees.data().await, changed(hidden, &["all", "inbox"], by));
    assert_eq!(sees.data().await, changed(plain, &["all", "inbox"], by));
    assert_eq!(does_not.data().await, changed(plain, &["all", "inbox"], by));

    // Marked sensitive, and un-marked: everyone hears of it.
    patch(&server, &seeing, plain, json!({"sensitive": true})).await;
    patch(&server, &seeing, hidden, json!({"sensitive": false})).await;
    for stream in [&mut sees, &mut does_not] {
        assert_eq!(stream.data().await, changed(plain, &["all"], by));
        assert_eq!(stream.data().await, changed(hidden, &["all"], by));
    }
    does_not.quiet(&server).await;
}

#[tokio::test]
async fn a_resume_gets_what_it_missed_and_may_see_then_live_events() {
    let server = TestServer::start().await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let ids: Vec<ItemId> = vec![
        server.add_item(ItemSpec::titled("a")).await,
        server.add_item(ItemSpec::titled("b")).await,
        server.add_item(ItemSpec::titled("c")).await,
    ];
    let mut first = server.device(&viewer).events(None).await;
    notice(&server, ids[0], false);
    notice(&server, ids[1], true);
    notice(&server, ids[2], false);
    let seen = first.next().await.unwrap();
    assert_eq!(seen.data, the_notice(ids[0]));
    let third = first.next().await.unwrap();
    assert_eq!(third.data, the_notice(ids[2]));
    let (instance, sequence) = seen.id.rsplit_once('-').unwrap();
    assert_eq!(
        third.id,
        format!("{instance}-{}", sequence.parse::<u64>().unwrap() + 2)
    );
    drop(first);

    let mut resumed = server.device(&viewer).events(Some(&seen.id)).await;
    assert_eq!(resumed.next().await.unwrap(), third);
    notice(&server, ids[1], false);
    let live = resumed.next().await.unwrap();
    assert_eq!(live.data, the_notice(ids[1]));
    resumed.quiet(&server).await;

    // Over the socket too.
    let mut owner = server.events(Some(&third.id)).await;
    assert_eq!(owner.next().await.unwrap(), live);
    owner.quiet(&server).await;
}

/// Reads a reset, then a live notice, and returns the reset's ID.
async fn reset_then_live(server: &TestServer, stream: &mut EventStream, id: ItemId) -> String {
    let reset = stream.next().await.unwrap();
    assert_eq!(reset.data, json!({"type": "reset"}));
    notice(server, id, false);
    assert_eq!(stream.data().await, the_notice(id));
    stream.quiet(server).await;
    reset.id
}

#[tokio::test]
async fn a_resume_that_cannot_be_served_gets_a_reset_first() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut first = server.events(None).await;
    notice(&server, id, false);
    let seen = first.next().await.unwrap();
    // Not 1: the start's reconcile job has published its events before.
    let (instance, sequence) = seen.id.rsplit_once('-').unwrap();
    let sequence: usize = sequence.parse().unwrap();

    let mut another_start = server.events(Some("0123456789abcdef-1")).await;
    reset_then_live(&server, &mut another_start, id).await;
    let mut nonsense = server.events(Some("yesterday")).await;
    reset_then_live(&server, &mut nonsense, id).await;

    for _ in 0..BUFFER {
        notice(&server, id, false);
    }
    let mut too_old = server.events(Some(&seen.id)).await;
    let reset = reset_then_live(&server, &mut too_old, id).await;
    // A reset carries the ID of the latest event it covers, so resuming from it misses
    // nothing after.
    // Each of the two earlier resumes published a notice and a sentinel.
    let latest = sequence + 4 + BUFFER;
    assert_eq!(reset, format!("{instance}-{latest}"));
    let mut again = server.events(Some(&reset)).await;
    let replayed = again.next().await.unwrap();
    assert_eq!(replayed.id, format!("{instance}-{}", latest + 1));
    assert_eq!(replayed.data, the_notice(id));
    again.quiet(&server).await;
}

#[tokio::test]
async fn revoking_the_device_or_removing_its_user_ends_the_stream() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    let laptop = server.pair_another(&sam.user, "Laptop").await;
    let mut phone = server.device(&sam).events(None).await;
    let mut on_tablet = server.device(&tablet).events(None).await;
    let mut on_laptop = server.device(&laptop).events(None).await;
    // Each stream is running, past its first look at who holds it.
    let id = server.add_item(ItemSpec::default()).await;
    notice(&server, id, false);
    for stream in [&mut phone, &mut on_tablet, &mut on_laptop] {
        assert_eq!(stream.data().await, the_notice(id));
    }

    let path = format!("/api/users/{}/devices/{}", sam.user.id, sam.device.id);
    assert_eq!(server.request(Method::DELETE, &path).await.status, 204);
    phone.ends().await;

    let own = format!("/api/devices/{}", tablet.device.id);
    let reply = server
        .device(&tablet)
        .send(Method::DELETE, &own, None)
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    on_tablet.ends().await;

    // The laptop's stream was told of both, and goes on.
    notice(&server, id, false);
    assert_eq!(on_laptop.data().await, the_notice(id));

    let user = format!("/api/users/{}", sam.user.id);
    assert_eq!(server.request(Method::DELETE, &user).await.status, 204);
    on_laptop.ends().await;
}

#[tokio::test]
async fn the_sensitive_switches_apply_to_the_next_notice() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    let plain = server.add_item(ItemSpec::default()).await;
    let mut stream = server.device(&sam).events(None).await;

    notice(&server, hidden, true);
    notice(&server, plain, false);
    assert_eq!(stream.data().await, the_notice(plain));

    let_see_sensitive(&server, &sam).await;
    // The grant and the opt-in each told the user's streams.
    me_told(&mut stream, 2).await;
    notice(&server, hidden, true);
    assert_eq!(stream.data().await, the_notice(hidden));

    // The admin withdraws the grant.
    let path = format!("/api/users/{}", sam.user.id);
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": false}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    me_told(&mut stream, 1).await;
    notice(&server, hidden, true);
    notice(&server, plain, false);
    assert_eq!(stream.data().await, the_notice(plain));

    // Granted again, and turned off on the device.
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    me_told(&mut stream, 1).await;
    notice(&server, hidden, true);
    assert_eq!(stream.data().await, the_notice(hidden));
    show_sensitive(&server, &sam, false).await;
    me_told(&mut stream, 1).await;
    notice(&server, hidden, true);
    notice(&server, plain, false);
    assert_eq!(stream.data().await, the_notice(plain));
}

#[tokio::test]
async fn a_sensitive_items_refusal_reaches_only_the_streams_that_see_sensitive_items() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let kim = server.pair("Kim", Role::Viewer).await;
    let_see_sensitive(&server, &sam).await;
    let mut seeing = server.device(&sam).events(None).await;
    let mut not_seeing = server.device(&kim).events(None).await;
    let refusal = |item: ItemId, hidden: bool| Refusal {
        item,
        reason: RefusalReason::NotConvertible,
        device: Some(2),
        hidden,
    };
    let refused = |item: ItemId| json!({"type": "item_refused", "item": item.to_string(), "reason": "not_convertible", "device": 2});
    let (hidden, plain) = (ItemId::new_v7(1, [1; 10]), ItemId::new_v7(1, [2; 10]));
    server.hub().item_refused(refusal(hidden, true));
    server.hub().item_refused(refusal(plain, false));
    assert_eq!(seeing.data().await, refused(hidden));
    assert_eq!(seeing.data().await, refused(plain));
    assert_eq!(not_seeing.data().await, refused(plain));

    // A page's refusal as its item's.
    for (item, hidden) in [(hidden, true), (plain, false)] {
        server.hub().page_refused(PageRefusal {
            item,
            page: 7,
            reason: RefusalReason::NotMedia,
            device: Some(2),
            hidden,
        });
    }
    let refused = |item: ItemId| json!({"type": "page_refused", "item": item.to_string(), "page": 7, "reason": "not_media", "device": 2});
    assert_eq!(seeing.data().await, refused(hidden));
    assert_eq!(seeing.data().await, refused(plain));
    assert_eq!(not_seeing.data().await, refused(plain));
}

#[tokio::test]
async fn a_hidden_notice_is_decided_on_who_holds_the_stream_when_it_is_sent() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    let_see_sensitive(&server, &sam).await;
    show_sensitive(&server, &tablet, true).await;
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    let plain = server.add_item(ItemSpec::default()).await;
    let mut phone = server.device(&sam).events(None).await;
    let mut on_tablet = server.device(&tablet).events(None).await;
    notice(&server, hidden, true);
    for stream in [&mut phone, &mut on_tablet] {
        assert_eq!(stream.data().await, the_notice(hidden));
    }

    // Committed, and not yet announced to the streams.
    server
        .shows_sensitive_unannounced(sam.device.id, false)
        .await;
    notice(&server, hidden, true);
    notice(&server, plain, false);
    assert_eq!(phone.data().await, the_notice(plain));

    server.revoke_unannounced(&tablet).await;
    notice(&server, hidden, true);
    on_tablet.ends().await;
}

#[tokio::test(start_paused = true)]
async fn a_quiet_stream_carries_a_keep_alive_comment() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    // In process, so that the test's own reads are what drive the stream: the interval
    // starts as the test takes a block, and with no socket on the way neither the
    // machine's load nor the paused clock can come between the two.
    let mut stream = server.device(&sam).events(None).await;
    let opening = stream.next_block().await.unwrap();
    assert!(
        opening.starts_with("id:"),
        "not the opening ID: {opening:?}"
    );
    // A test of the keep-alive interval itself, on the paused clock.
    for _ in 0..2 {
        let quiet_since = tokio::time::Instant::now();
        let block = stream.next_block().await.unwrap();
        let quiet = quiet_since.elapsed();
        assert!(
            block.lines().all(|line| line.starts_with(':')),
            "not a comment: {block:?}"
        );
        assert!(
            quiet >= KEEP_ALIVE && quiet < KEEP_ALIVE + Duration::from_secs(1),
            "a comment after {quiet:?}"
        );
    }
    assert_eq!(KEEP_ALIVE, Duration::from_secs(15));
}

#[tokio::test]
async fn stopping_ends_open_streams_at_once() {
    let server = TestServer::start().await;
    let mut stream = server.events(None).await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let mut network = server.device(&viewer).events(None).await;
    server.stop().await;
    stream.ends().await;
    network.ends().await;
}

async fn make_code(server: &TestServer, by: Option<&Paired>) -> Value {
    let reply = match by {
        None => {
            server
                .send(Method::POST, "/api/me/codes", json!(null))
                .await
        }
        Some(paired) => {
            server
                .tcp(Some(&paired.token))
                .send(Method::POST, "/api/me/codes", None)
                .await
        }
    };
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

async fn use_code(server: &TestServer, code: &Value, device: &str) -> support::Reply {
    server
        .tcp(None)
        .send(
            Method::POST,
            "/api/codes/use",
            Some(json!({"code": code["code"], "device_name": device})),
        )
        .await
}

#[tokio::test]
async fn a_used_code_is_told_to_its_makers_streams_only() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let other = server.pair("Other", Role::Admin).await;
    let mut owner = server.events(None).await;
    let mut sams = server.device(&sam).events(None).await;
    let mut others = server.device(&other).events(None).await;

    let code = make_code(&server, None).await;
    assert_eq!(use_code(&server, &code, "Phone").await.status, 200);
    let expected = json!({"type": "code_used", "code": code["id"], "used_by": "Phone"});
    assert_eq!(owner.data().await, expected);
    sams.quiet(&server).await;
    others.quiet(&server).await;

    // The maker's own code, made by a device of theirs, reaches only them too.
    let code = make_code(&server, Some(&sam)).await;
    assert_eq!(use_code(&server, &code, "Tablet").await.status, 200);
    assert_eq!(
        sams.data().await,
        json!({"type": "code_used", "code": code["id"], "used_by": "Tablet"})
    );
    owner.quiet(&server).await;
    others.quiet(&server).await;
}

#[tokio::test]
async fn a_resume_from_before_a_use_gets_it_only_if_it_is_the_makers() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut marker = server.device(&sam).events(None).await;
    notice(&server, id, false);
    let before = marker.next().await.unwrap().id;
    drop(marker);

    let code = make_code(&server, None).await;
    assert_eq!(use_code(&server, &code, "Phone").await.status, 200);
    let expected = json!({"type": "code_used", "code": code["id"], "used_by": "Phone"});
    let mut owner = server.events(Some(&before)).await;
    assert_eq!(owner.data().await, expected);
    let mut sams = server.device(&sam).events(Some(&before)).await;
    sams.quiet(&server).await;
}

#[tokio::test]
async fn a_refused_use_tells_nobody() {
    let server = TestServer::sharing().await;
    let mut owner = server.events(None).await;
    let code = make_code(&server, None).await;
    let bad = json!({"code": "0".repeat(32), "id": 0});
    assert_eq!(use_code(&server, &bad, "Phone").await.status, 404);
    assert_eq!(use_code(&server, &code, "  ").await.status, 400);
    owner.quiet(&server).await;
    assert_eq!(use_code(&server, &code, "Phone").await.status, 200);
    assert_eq!(owner.data().await["type"], "code_used");
    assert_eq!(use_code(&server, &code, "Again").await.status, 410);
    owner.quiet(&server).await;
}

#[tokio::test]
async fn a_new_stream_opens_with_the_latest_id() {
    let server = TestServer::start().await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut marker = server.events(None).await;
    notice(&server, id, false);
    let latest = marker.next().await.unwrap().id;
    let opening = format!("id: {latest}");
    let mut owner = server.events(None).await;
    assert_eq!(owner.next_block().await.unwrap(), opening);
    let mut device = server.device(&viewer).events(None).await;
    assert_eq!(device.next_block().await.unwrap(), opening);
    // A stream that resumes has its replay or its reset to go by instead.
    let mut resumed = server.events(Some(&latest)).await;
    resumed.quiet(&server).await;
    assert_eq!(resumed.opening, None);
}

#[tokio::test]
async fn resuming_from_the_opening_id_misses_nothing() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut first = server.events(None).await;
    let block = first.next_block().await.unwrap();
    let opening = block
        .strip_prefix("id: ")
        .expect("the opening ID")
        .to_owned();
    drop(first);
    // Published while no stream is open; a reset would come before it.
    notice(&server, id, false);
    let mut resumed = server.events(Some(&opening)).await;
    assert_eq!(resumed.data().await, the_notice(id));
    resumed.quiet(&server).await;
}

#[tokio::test]
async fn a_lagging_stream_gets_a_reset_then_goes_on() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut stream = server.events(None).await;
    stream.quiet(&server).await;
    // All at once, in this test's one thread: the stream's task cannot read any before
    // the hub's buffer has overflowed for it.
    for _ in 0..=BUFFER {
        notice(&server, id, false);
    }
    let latest = server.hub().subscribe(None).latest_id().to_owned();
    let reset = reset_then_live(&server, &mut stream, id).await;
    assert_eq!(reset, latest, "the reset covers what it missed");
}

#[tokio::test]
async fn an_id_ahead_of_the_server_gets_a_reset() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut marker = server.events(None).await;
    notice(&server, id, false);
    let seen = marker.next().await.unwrap().id;
    let (instance, sequence) = seen.rsplit_once('-').unwrap();
    let ahead = format!("{instance}-{}", sequence.parse::<u64>().unwrap() + 100);
    let mut stream = server.events(Some(&ahead)).await;
    let reset = reset_then_live(&server, &mut stream, id).await;
    assert_eq!(reset, seen);
}

#[tokio::test]
async fn a_jobs_events_reach_the_stream() {
    let server = TestServer::start().await;
    let mut stream = server.events(None).await;
    let reply = server.request(Method::POST, "/api/trash/empty").await;
    assert_eq!(reply.status, 202, "{reply:?}");
    let job = reply.json()["job"].clone();
    let mut states = Vec::new();
    while states.last().is_none_or(|state| state != "succeeded") {
        let event = stream.data().await;
        if event["type"] == "job" && event["job"] == job {
            assert_eq!(event["kind"], "purge", "{event}");
            states.push(event["happened"]["state"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(
        states.first().map(String::as_str),
        Some("started"),
        "{states:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_event_stream_outlives_the_head_timeout() {
    // A keep-alive every second carries the paused clock past the limit while the test
    // reads the stream.
    let server = TestServer::with_events(Events::with_keep_alive(Duration::from_secs(1))).await;
    let mut stream = server.events(None).await;
    let opened = tokio::time::Instant::now();
    // A test of the time limit, on the paused clock.
    while opened.elapsed() <= HEADER_READ_TIMEOUT + Duration::from_secs(2) {
        stream.next_block().await.expect("the stream is open");
    }
    let id = server.add_item(ItemSpec::default()).await;
    notice(&server, id, false);
    assert_eq!(stream.data().await, the_notice(id));
}

#[tokio::test]
async fn a_change_to_an_account_reaches_that_users_streams_only() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    let other = server.pair("Other", Role::Admin).await;
    let mut owner = server.events(None).await;
    let mut sams = server.device(&sam).events(None).await;
    let mut on_tablet = server.device(&tablet).events(None).await;
    let mut others = server.device(&other).events(None).await;

    // An admin's change of Sam's account: the owner made it on the local device.
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/users/{}", sam.user.id),
            json!({"role": "viewer"}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let local = server.get("/api/me").await.json()["device"]["id"].clone();
    for stream in [&mut sams, &mut on_tablet] {
        assert_eq!(
            stream.data().await,
            json!({"type": "me_changed", "device": local})
        );
    }
    owner.quiet(&server).await;
    others.quiet(&server).await;

    // A device's own change tells its user's other devices too, with its own ID.
    let reply = server
        .device(&sam)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"name": "Phone 2"})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let told = json!({"type": "me_changed", "device": sam.device.id});
    for stream in [&mut sams, &mut on_tablet] {
        assert_eq!(stream.data().await, told);
    }
    owner.quiet(&server).await;
    others.quiet(&server).await;
}

#[tokio::test]
async fn a_resume_from_before_an_account_change_gets_it_only_if_it_is_the_users() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let other = server.pair("Other", Role::Admin).await;
    let id = server.add_item(ItemSpec::default()).await;
    let mut marker = server.device(&sam).events(None).await;
    notice(&server, id, false);
    let before = marker.next().await.unwrap().id;
    drop(marker);

    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/users/{}", sam.user.id),
            json!({"role": "viewer"}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let mut sams = server.device(&sam).events(Some(&before)).await;
    assert_eq!(sams.data().await["type"], "me_changed");
    let mut others = server.device(&other).events(Some(&before)).await;
    others.quiet(&server).await;
}

#[tokio::test]
async fn an_event_for_one_user_is_sent_only_after_the_stream_reads_who_holds_it_again() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    let mut phone = server.device(&sam).events(None).await;
    let mut on_tablet = server.device(&tablet).events(None).await;
    // Each stream is running, past its first look at who holds it.
    let id = server.add_item(ItemSpec::default()).await;
    notice(&server, id, false);
    for stream in [&mut phone, &mut on_tablet] {
        assert_eq!(stream.data().await, the_notice(id));
    }

    // Revoked, and the hub not yet told: the stream ends at the event, without it.
    server.revoke_unannounced(&sam).await;
    server.hub().code_used(sam.user.id, 1, "Laptop".into());
    phone.ends().await;
    // The user's device still paired gets it.
    assert_eq!(
        on_tablet.data().await,
        json!({"type": "code_used", "code": 1, "used_by": "Laptop"})
    );
    server.revoke_unannounced(&tablet).await;
    server.hub().me_changed(sam.user.id, None);
    on_tablet.ends().await;
}
