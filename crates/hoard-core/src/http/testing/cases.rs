//! The HTTP contract's cases. Each one starts its own scripted server, drives the
//! client it is given, and returns what broke the contract. The contract is in
//! `docs/design/core.md` ("The contract").

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;

use tokio::time::Instant;

use super::ReadProbe;
use super::script::{RecordedRequest, Route};
use super::server::ScriptedServer;
use crate::http::{
    HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, ResponseBody, StreamTimeouts,
};

pub(super) type CaseResult = Result<(), String>;
type CaseFuture = Pin<Box<dyn Future<Output = CaseResult> + Send>>;

pub(super) struct Case {
    pub(super) name: &'static str,
    pub(super) run: fn(Arc<dyn HttpClient>, Option<Arc<ReadProbe>>) -> CaseFuture,
}

/// One case; a `probed` one waits for the client's [`ReadProbe`] where it has one.
macro_rules! case {
    ($name:ident) => {
        Case {
            name: stringify!($name),
            run: |client, _| Box::pin($name(client)),
        }
    };
    ($name:ident probed) => {
        Case {
            name: stringify!($name),
            run: |client, probe| Box::pin($name(client, probe)),
        }
    };
}

macro_rules! cases {
    ($($name:ident $($probed:ident)?),* $(,)?) => {
        pub(super) const CASES: &[Case] = &[$(case!($name $($probed)?),)*];
    };
}

cases![
    status_is_a_response,
    request_arrives_as_given,
    open_request_arrives_as_given,
    every_method_arrives,
    head_response_has_no_body,
    empty_body_is_no_body,
    response_header_names_are_lower_case,
    compressed_response_arrives_decoded,
    unrequested_encoding_is_passed_through,
    large_bodies_arrive_whole,
    redirect_is_not_followed,
    connection_dropped_before_head_is_lost_and_not_retried,
    error_status_is_not_retried,
    send_times_out_waiting_for_head,
    send_limit_includes_the_body,
    open_times_out_waiting_for_head,
    slow_head_within_head_limit_opens,
    slow_body_within_limits_completes,
    quiet_body_times_out_after_idle,
    idle_counts_only_while_reading,
    open_returns_at_the_head,
    chunks_arrive_as_sent,
    chunked_body_ends_cleanly,
    sized_body_ends_cleanly,
    chunked_body_cut_short_is_connection_lost,
    sized_body_cut_short_is_connection_lost,
    send_cut_short_is_connection_lost,
    cancelling_send_waiting_for_head_closes,
    cancelling_send_while_body_arrives_closes probed,
    cancelling_open_waiting_for_head_closes,
    release_closes_an_unread_body,
    release_ends_a_waiting_read probed,
    release_twice_is_harmless,
    dropped_read_then_release_closes probed,
    refused_connection_is_connect,
    unresolvable_name_is_connect,
    malformed_url_is_unexpected,
];

/// A limit generous enough that only a broken client reaches it.
const LONG: Duration = super::HANG;
/// How soon the server must see a cancelled exchange's connection close. Far enough under
/// [`LONG`] to tell a close by the cancel from one by the exchange's own limit, and
/// otherwise generous: a loaded machine is not a broken client.
const CLOSE_WITHIN: Duration = Duration::from_secs(10);
/// How early a timeout may fire, for timer granularity.
const EARLY: Duration = Duration::from_millis(50);
/// How late a timeout may fire: under [`LONG`], as [`CLOSE_WITHIN`] is.
const LATE: Duration = Duration::from_secs(10);
/// How long `release` may take. It never blocks: one that waited for the read it ends
/// would take until that read's idle limit, [`LONG`].
const RELEASE_WITHIN: Duration = Duration::from_secs(10);
/// The path of the sentinel request, which every case's server answers.
const SENTINEL: &str = "/sentinel";

const STREAM: StreamTimeouts = StreamTimeouts {
    head: LONG,
    idle: LONG,
};

const GZIP_IDENTITY: &[u8] = b"Hoard decoded this body.";
/// `GZIP_IDENTITY`, gzip-compressed with no file name and a zero time stamp.
const GZIP_BYTES: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 243, 200, 79, 44, 74, 81, 72, 73, 77, 206, 79, 73, 77, 81,
    40, 201, 200, 44, 86, 72, 202, 79, 169, 212, 3, 0, 157, 182, 3, 94, 24, 0, 0, 0,
];

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

/// Starts the case's server, with a route for [`SENTINEL`] beside the case's own.
async fn server(mut routes: Vec<Route>) -> Result<ScriptedServer, String> {
    routes.push(Route::new(SENTINEL).sized(200, 0).finish());
    ScriptedServer::start(routes)
        .await
        .map_err(|e| format!("the scripted server did not start: {e}"))
}

fn get(url: String) -> HttpRequest {
    HttpRequest::new(HttpMethod::Get, url)
}

fn names(error: &HttpError) -> &'static str {
    match error {
        HttpError::Connect { .. } => "Connect",
        HttpError::Timeout { .. } => "Timeout",
        HttpError::Cancelled => "Cancelled",
        HttpError::ConnectionLost { .. } => "ConnectionLost",
        HttpError::Protocol { .. } => "Protocol",
        HttpError::Unexpected { .. } => "Unexpected",
    }
}

/// Fails unless `result` is the error `expected` names.
fn expect_error<T: std::fmt::Debug>(
    what: &str,
    result: Result<T, HttpError>,
    expected: &str,
) -> CaseResult {
    match result {
        Err(error) if names(&error) == expected => Ok(()),
        Err(error) => Err(format!("{what}: expected {expected}, got {error:?}")),
        Ok(value) => Err(format!("{what}: expected {expected}, got {value:?}")),
    }
}

/// Reads a body to its end. Returns what arrived and the error that ended it, if any.
/// An empty chunk breaks the contract.
async fn read_all(body: &Arc<dyn ResponseBody>) -> Result<(Vec<u8>, Option<HttpError>), String> {
    let mut bytes = Vec::new();
    loop {
        match body.next_chunk().await {
            Ok(Some(chunk)) => {
                ensure!(!chunk.is_empty(), "next_chunk returned an empty chunk");
                bytes.extend(chunk);
            }
            Ok(None) => return Ok((bytes, None)),
            Err(error) => return Ok((bytes, Some(error))),
        }
    }
}

/// Reads a body that must end cleanly with exactly `expected`.
async fn expect_body(what: &str, body: &Arc<dyn ResponseBody>, expected: &[u8]) -> CaseResult {
    let (bytes, error) = read_all(body).await?;
    ensure!(error.is_none(), "{what}: the body failed: {error:?}");
    ensure!(
        bytes == expected,
        "{what}: the body was {:?}, expected {:?}",
        String::from_utf8_lossy(&bytes),
        String::from_utf8_lossy(expected)
    );
    Ok(())
}

/// Waits for `count` requests, then shows that no further request came: it sends a
/// sentinel request through the same client and fails unless exactly `count` requests
/// came before it and it came last. That catches a client that retries before it
/// answers the call the case made, as a retry inside the call does; a request a client
/// sends after the call returned is not caught. Returns the requests before the
/// sentinel.
async fn expect_exactly(
    client: &dyn HttpClient,
    server: &ScriptedServer,
    count: usize,
) -> Result<Vec<RecordedRequest>, String> {
    server.wait_for_requests(count, LONG).await?;
    client
        .send(get(server.url(SENTINEL)), LONG)
        .await
        .map_err(|e| format!("the sentinel request failed: {e:?}"))?;
    // The server records a request before it answers it.
    let mut requests = server.requests();
    let targets = || requests.iter().map(|r| &r.target).collect::<Vec<_>>();
    let sentinel = requests.iter().position(|r| r.path() == SENTINEL);
    ensure!(
        sentinel == Some(count),
        "the server received {} requests, expected {count}, before the sentinel: {:?}",
        sentinel.unwrap_or(requests.len()),
        targets()
    );
    ensure!(
        requests.len() == count + 1,
        "the server received requests after the sentinel: {:?}",
        targets()
    );
    requests.truncate(count);
    Ok(requests)
}

/// Fails unless the elapsed time is the limit, within timer slack.
fn expect_elapsed(what: &str, elapsed: Duration, limit: Duration) -> CaseResult {
    ensure!(
        elapsed + EARLY >= limit,
        "{what}: timed out after {elapsed:?}, before its limit of {limit:?}"
    );
    ensure!(
        elapsed <= limit + LATE,
        "{what}: timed out after {elapsed:?}, long after its limit of {limit:?}"
    );
    Ok(())
}

/// Waits until a client that has a probe says it is reading.
async fn wait_until_reading(probe: &Option<Arc<ReadProbe>>) -> CaseResult {
    let Some(probe) = probe else {
        return Ok(());
    };
    tokio::time::timeout(LONG, probe.wait())
        .await
        .map_err(|_| "the client did not say it was reading".to_owned())
}

/// Fails unless the connection that carried the server's first request closes within
/// [`CLOSE_WITHIN`] of `since`.
async fn expect_closed(server: &ScriptedServer, since: Instant) -> CaseResult {
    let requests = server.wait_for_requests(1, LONG).await?;
    let connection = requests[0].connection;
    let closed = server
        .wait_for_close(connection, since.elapsed() + CLOSE_WITHIN)
        .await?;
    let after = closed.saturating_duration_since(since);
    ensure!(
        after <= CLOSE_WITHIN,
        "the connection closed {after:?} after the cancel, later than {CLOSE_WITHIN:?}"
    );
    Ok(())
}

/// Calls `release` and fails if it blocked.
fn release_quickly(body: &Arc<dyn ResponseBody>) -> CaseResult {
    // Measures the release limit, RELEASE_WITHIN.
    let start = Instant::now();
    body.release();
    let took = start.elapsed();
    ensure!(took <= RELEASE_WITHIN, "release blocked for {took:?}");
    Ok(())
}

// Requests and responses.

async fn status_is_a_response(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![
        Route::new("/missing")
            .sized(404, 7)
            .chunk("missing")
            .finish(),
    ])
    .await?;
    let url = server.url("/missing");

    let response = client
        .send(get(url.clone()), LONG)
        .await
        .map_err(|e| format!("send: a 404 is a response, got {e:?}"))?;
    ensure!(
        response.head.status == 404,
        "send: status {}",
        response.head.status
    );
    ensure!(
        response.body == b"missing",
        "send: body {:?}",
        response.body
    );

    let opened = client
        .open(get(url), STREAM)
        .await
        .map_err(|e| format!("open: a 404 is a response, got {e:?}"))?;
    ensure!(
        opened.head.status == 404,
        "open: status {}",
        opened.head.status
    );
    expect_body("open", &opened.body, b"missing").await
}

/// A POST with a query, repeated and mixed-case headers and every byte value as body.
fn full_request(server: &ScriptedServer) -> HttpRequest {
    HttpRequest {
        method: HttpMethod::Post,
        url: server.url("/echo?q=1&r=two"),
        headers: vec![
            HttpHeader::new("x-hoard-repeat", "first"),
            HttpHeader::new("X-Hoard-Words", "two words"),
            HttpHeader::new("x-hoard-repeat", "second"),
        ],
        body: (0..=255u8).collect(),
    }
}

async fn request_arrives_as_given(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/echo").sized(200, 0).finish()]).await?;
    client
        .send(full_request(&server), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    expect_full_request(client.as_ref(), &server).await
}

async fn open_request_arrives_as_given(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/echo").sized(200, 2).chunk("ok").finish()]).await?;
    let opened = client
        .open(full_request(&server), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, b"ok").await?;
    expect_full_request(client.as_ref(), &server).await
}

/// Fails unless the server received exactly one request, [`full_request`] as given.
async fn expect_full_request(client: &dyn HttpClient, server: &ScriptedServer) -> CaseResult {
    let body: Vec<u8> = (0..=255u8).collect();
    let requests = expect_exactly(client, server, 1).await?;
    let seen = &requests[0];
    ensure!(
        seen.method == "POST",
        "the method arrived as {}",
        seen.method
    );
    ensure!(
        seen.target == "/echo?q=1&r=two",
        "the target arrived as {}",
        seen.target
    );
    let repeats: Vec<_> = seen.header_values("x-hoard-repeat").collect();
    ensure!(
        repeats == ["first", "second"],
        "a repeated header arrived as {repeats:?}"
    );
    let words: Vec<_> = seen.header_values("x-hoard-words").collect();
    ensure!(words == ["two words"], "a header arrived as {words:?}");
    ensure!(seen.body == body, "the body arrived as {:?}", seen.body);
    Ok(())
}

async fn every_method_arrives(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/m").sized(200, 0).finish()]).await?;
    let methods = [
        (HttpMethod::Get, false),
        (HttpMethod::Post, true),
        (HttpMethod::Put, true),
        (HttpMethod::Patch, true),
        (HttpMethod::Delete, false),
        (HttpMethod::Options, false),
    ];
    for (method, with_body) in methods {
        let request = HttpRequest {
            body: if with_body { b"b".to_vec() } else { Vec::new() },
            ..HttpRequest::new(method, server.url("/m"))
        };
        client
            .send(request, LONG)
            .await
            .map_err(|e| format!("send {}: {e:?}", method.as_str()))?;
    }
    let requests = expect_exactly(client.as_ref(), &server, methods.len()).await?;
    for ((method, with_body), seen) in methods.iter().zip(&requests) {
        ensure!(
            seen.method == method.as_str(),
            "{} arrived as {}",
            method.as_str(),
            seen.method
        );
        let expected: &[u8] = if *with_body { b"b" } else { b"" };
        ensure!(
            seen.body == expected,
            "{}'s body arrived as {:?}",
            method.as_str(),
            seen.body
        );
    }
    Ok(())
}

async fn head_response_has_no_body(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/h").sized(200, 5).chunk("never").finish()]).await?;
    let response = client
        .send(HttpRequest::new(HttpMethod::Head, server.url("/h")), LONG)
        .await
        .map_err(|e| format!("send HEAD: {e:?}"))?;
    ensure!(
        response.head.status == 200,
        "status {}",
        response.head.status
    );
    ensure!(
        response.body.is_empty(),
        "a HEAD response had a body: {:?}",
        response.body
    );
    let length: Vec<_> = response.head.header_values("content-length").collect();
    ensure!(length == ["5"], "content-length arrived as {length:?}");
    let requests = expect_exactly(client.as_ref(), &server, 1).await?;
    ensure!(
        requests[0].method == "HEAD",
        "HEAD arrived as {}",
        requests[0].method
    );
    Ok(())
}

async fn empty_body_is_no_body(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/e").sized(200, 0).finish()]).await?;
    client
        .send(HttpRequest::new(HttpMethod::Post, server.url("/e")), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    let requests = expect_exactly(client.as_ref(), &server, 1).await?;
    let seen = &requests[0];
    ensure!(
        seen.body.is_empty(),
        "an empty body arrived as {:?}",
        seen.body
    );
    let chunked = seen
        .header_values("transfer-encoding")
        .any(|v| v.contains("chunked"));
    ensure!(!chunked, "an empty body was sent chunked");
    Ok(())
}

async fn response_header_names_are_lower_case(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/h")
        .head(
            200,
            &[
                ("X-Hoard-Multi", "a"),
                ("X-Other", "c"),
                ("x-hoard-multi", "b"),
                ("Content-Length", "0"),
            ],
        )
        .finish();
    let server = server(vec![route]).await?;

    let sent = client
        .send(get(server.url("/h")), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    let opened = client
        .open(get(server.url("/h")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    opened.body.release();

    for (what, head) in [("send", &sent.head), ("open", &opened.head)] {
        let upper: Vec<_> = head
            .headers
            .iter()
            .filter(|h| h.name.bytes().any(|b| b.is_ascii_uppercase()))
            .map(|h| &h.name)
            .collect();
        ensure!(
            upper.is_empty(),
            "{what}: header names not in lower case: {upper:?}"
        );
        let multi: Vec<_> = head.header_values("x-hoard-multi").collect();
        ensure!(
            multi == ["a", "b"],
            "{what}: a repeated header arrived as {multi:?}"
        );
        let other: Vec<_> = head.header_values("x-other").collect();
        ensure!(other == ["c"], "{what}: a header arrived as {other:?}");
    }
    Ok(())
}

async fn compressed_response_arrives_decoded(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/z").encoded(GZIP_IDENTITY, GZIP_BYTES)]).await?;
    let response = client
        .send(get(server.url("/z")), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    ensure!(
        response.body == GZIP_IDENTITY,
        "send: the body arrived as {:?}",
        response.body
    );
    let opened = client
        .open(get(server.url("/z")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, GZIP_IDENTITY).await
}

async fn unrequested_encoding_is_passed_through(client: Arc<dyn HttpClient>) -> CaseResult {
    // The core says it takes no encoding, and the server sends gzip regardless.
    let length = GZIP_BYTES.len().to_string();
    let route = Route::new("/gz")
        .head(
            200,
            &[("content-encoding", "gzip"), ("content-length", &length)],
        )
        .chunk(GZIP_BYTES)
        .finish();
    let server = server(vec![route]).await?;
    let identity_only = || HttpRequest {
        headers: vec![HttpHeader::new("accept-encoding", "identity")],
        ..get(server.url("/gz"))
    };
    let response = client
        .send(identity_only(), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    ensure!(
        response.body == GZIP_BYTES,
        "send: an encoding the client did not ask for was not passed through: {:?}",
        response.body
    );
    let encoding: Vec<_> = response.head.header_values("content-encoding").collect();
    ensure!(
        encoding == ["gzip"],
        "send: content-encoding arrived as {encoding:?}"
    );
    let opened = client
        .open(identity_only(), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, GZIP_BYTES).await
}

async fn large_bodies_arrive_whole(client: Arc<dyn HttpClient>) -> CaseResult {
    const SIZE: usize = 1 << 20;
    let pattern: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();
    let server = server(vec![
        Route::new("/big").sized(200, SIZE).chunk(&pattern).finish(),
    ])
    .await?;
    let request = HttpRequest {
        body: pattern.iter().rev().copied().collect(),
        ..HttpRequest::new(HttpMethod::Put, server.url("/big"))
    };
    let response = client
        .send(request.clone(), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    ensure!(
        response.body == pattern,
        "send: a 1 MiB response arrived changed"
    );
    let opened = client
        .open(get(server.url("/big")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    let (bytes, error) = read_all(&opened.body).await?;
    ensure!(error.is_none(), "open: the body failed: {error:?}");
    ensure!(bytes == pattern, "open: a 1 MiB body arrived changed");
    let requests = expect_exactly(client.as_ref(), &server, 2).await?;
    ensure!(
        requests[0].body == request.body,
        "a 1 MiB request body arrived changed"
    );
    Ok(())
}

// Redirects and retries.

async fn redirect_is_not_followed(client: Arc<dyn HttpClient>) -> CaseResult {
    let statuses = [301u16, 302, 303, 307, 308];
    let mut routes: Vec<Route> = statuses
        .iter()
        .map(|status| {
            Route::new(format!("/from{status}"))
                .head(*status, &[("location", "/to"), ("content-length", "0")])
                .finish()
        })
        .collect();
    routes.push(Route::new("/to").sized(200, 0).finish());
    let server = server(routes).await?;

    for status in statuses {
        let request = HttpRequest {
            body: b"once".to_vec(),
            ..HttpRequest::new(HttpMethod::Post, server.url(&format!("/from{status}")))
        };
        let response = client
            .send(request, LONG)
            .await
            .map_err(|e| format!("send to a {status}: {e:?}"))?;
        ensure!(
            response.head.status == status,
            "a {status} came back as {}",
            response.head.status
        );
        let location: Vec<_> = response.head.header_values("location").collect();
        ensure!(
            location == ["/to"],
            "a {status}'s location arrived as {location:?}"
        );
    }
    let requests = expect_exactly(client.as_ref(), &server, statuses.len()).await?;
    ensure!(
        requests.iter().all(|r| r.path() != "/to"),
        "a redirect was followed"
    );
    Ok(())
}

async fn connection_dropped_before_head_is_lost_and_not_retried(
    client: Arc<dyn HttpClient>,
) -> CaseResult {
    let server = server(vec![Route::new("/drop").drop_connection()]).await?;
    let url = server.url("/drop");
    expect_error(
        "send GET",
        client.send(get(url.clone()), LONG).await,
        "ConnectionLost",
    )?;
    let post = HttpRequest {
        body: b"once".to_vec(),
        ..HttpRequest::new(HttpMethod::Post, url.clone())
    };
    expect_error("send POST", client.send(post, LONG).await, "ConnectionLost")?;
    expect_error(
        "open GET",
        client.open(get(url), STREAM).await,
        "ConnectionLost",
    )?;
    expect_exactly(client.as_ref(), &server, 3).await?;
    Ok(())
}

async fn error_status_is_not_retried(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/busy")
        .head(503, &[("retry-after", "0"), ("content-length", "0")])
        .finish();
    let server = server(vec![route]).await?;
    let response = client
        .send(get(server.url("/busy")), LONG)
        .await
        .map_err(|e| format!("send: {e:?}"))?;
    ensure!(
        response.head.status == 503,
        "status {}",
        response.head.status
    );
    expect_exactly(client.as_ref(), &server, 1).await?;
    Ok(())
}

// Time limits.

async fn send_times_out_waiting_for_head(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/quiet").hang()]).await?;
    let limit = Duration::from_millis(500);
    // Measures the exchange limit, `send`'s timeout, while the head never comes.
    let start = Instant::now();
    let result = client.send(get(server.url("/quiet")), limit).await;
    let elapsed = start.elapsed();
    expect_error("send", result, "Timeout")?;
    expect_elapsed("send", elapsed, limit)?;
    expect_closed(&server, start + elapsed).await?;
    expect_exactly(client.as_ref(), &server, 1).await.map(drop)
}

async fn send_limit_includes_the_body(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![
        Route::new("/slow").sized(200, 10).chunk("part").hang(),
    ])
    .await?;
    let limit = Duration::from_millis(500);
    // Measures the exchange limit, `send`'s timeout, while the body never ends.
    let start = Instant::now();
    let result = client.send(get(server.url("/slow")), limit).await;
    let elapsed = start.elapsed();
    expect_error("send", result, "Timeout")?;
    expect_elapsed("send", elapsed, limit)?;
    expect_closed(&server, start + elapsed).await?;
    expect_exactly(client.as_ref(), &server, 1).await.map(drop)
}

async fn open_times_out_waiting_for_head(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/quiet").hang()]).await?;
    let limit = Duration::from_millis(500);
    let timeouts = StreamTimeouts {
        head: limit,
        idle: LONG,
    };
    // Measures the head limit.
    let start = Instant::now();
    let result = client.open(get(server.url("/quiet")), timeouts).await;
    let elapsed = start.elapsed();
    expect_error("open", result, "Timeout")?;
    expect_elapsed("open", elapsed, limit)?;
    // No body exists to release: the timeout itself must close the connection.
    expect_closed(&server, start + elapsed).await?;
    expect_exactly(client.as_ref(), &server, 1).await.map(drop)
}

async fn slow_head_within_head_limit_opens(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/late")
        .wait(Duration::from_secs(4))
        .sized(200, 2)
        .chunk("ok")
        .finish();
    let server = server(vec![route]).await?;
    // The head takes longer than the idle limit, which applies only to reading the body.
    let timeouts = StreamTimeouts {
        head: LONG,
        idle: Duration::from_secs(3),
    };
    let opened = client
        .open(get(server.url("/late")), timeouts)
        .await
        .map_err(|e| format!("open: the idle limit cut the wait for the head: {e:?}"))?;
    expect_body("open", &opened.body, b"ok").await
}

async fn slow_body_within_limits_completes(client: Arc<dyn HttpClient>) -> CaseResult {
    let mut route = Route::new("/drip").head(200, &[]);
    for _ in 0..5 {
        route = route.wait(Duration::from_secs(1)).chunk("x");
    }
    let server = server(vec![route.finish()]).await?;
    // The body takes 5 s: longer than the head limit and the idle limit, though no single
    // wait is, with 3 s to spare for a machine that stalls.
    let timeouts = StreamTimeouts {
        head: Duration::from_secs(4),
        idle: Duration::from_secs(4),
    };
    let opened = client
        .open(get(server.url("/drip")), timeouts)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, b"xxxxx").await
}

async fn quiet_body_times_out_after_idle(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/quiet").head(200, &[]).chunk("a").hang()]).await?;
    let idle = Duration::from_secs(3);
    let timeouts = StreamTimeouts { head: LONG, idle };
    let opened = client
        .open(get(server.url("/quiet")), timeouts)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    let first = opened
        .body
        .next_chunk()
        .await
        .map_err(|e| format!("the first read: {e:?}"))?;
    ensure!(
        first.as_deref() == Some(&b"a"[..]),
        "the first read returned {first:?}"
    );
    // Measures the idle limit.
    let start = Instant::now();
    let result = opened.body.next_chunk().await;
    let elapsed = start.elapsed();
    expect_error("the quiet read", result, "Timeout")?;
    expect_elapsed("the quiet read", elapsed, idle)?;
    // The timeout ends the body and closes the connection before any release.
    let closed = expect_closed(&server, start + elapsed).await;
    opened.body.release();
    closed
}

async fn idle_counts_only_while_reading(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![
        Route::new("/early").head(200, &[]).chunk("early").hang(),
    ])
    .await?;
    let idle = Duration::from_secs(1);
    let timeouts = StreamTimeouts { head: LONG, idle };
    let opened = client
        .open(get(server.url("/early")), timeouts)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // The bytes arrive while the core is not reading, for longer than the idle limit:
    // this sleep is the case's measure of the idle limit, which must not run while no
    // read waits.
    #[allow(
        clippy::disallowed_methods,
        reason = "the idle-limit case's measure: the test checks the connection against a time limit"
    )]
    tokio::time::sleep(idle * 3).await;
    // An idle limit that had run meanwhile would end this read with a timeout.
    let read = opened.body.next_chunk().await;
    opened.body.release();
    let chunk = read.map_err(|e| {
        format!("bytes that arrived while the core was not reading were not returned: {e:?}")
    })?;
    ensure!(
        chunk.as_deref() == Some(&b"early"[..]),
        "the read returned {chunk:?}"
    );
    Ok(())
}

// How a response ends.

async fn open_returns_at_the_head(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/held")
        .head(200, &[])
        .gate(1)
        .chunk("late")
        .finish();
    let server = server(vec![route]).await?;
    let timeouts = StreamTimeouts {
        head: LONG,
        idle: LONG,
    };
    // The body is held back until open returns, so an open that waits for it times out.
    let opened = client
        .open(get(server.url("/held")), timeouts)
        .await
        .map_err(|e| format!("open did not return at the head: {e:?}"))?;
    server.open_gate(1);
    expect_body("open", &opened.body, b"late").await
}

async fn chunks_arrive_as_sent(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/two")
        .head(200, &[])
        .chunk("first")
        .gate(1)
        .chunk("second")
        .finish();
    let server = server(vec![route]).await?;
    let opened = client
        .open(get(server.url("/two")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // "second" is held back until "first" has been read, so a client that waits to
    // fill a buffer never returns.
    let mut bytes = Vec::new();
    while bytes.len() < b"first".len() {
        let chunk = opened
            .body
            .next_chunk()
            .await
            .map_err(|e| format!("reading the first chunk: {e:?}"))?
            .ok_or("the body ended before the first chunk")?;
        ensure!(!chunk.is_empty(), "next_chunk returned an empty chunk");
        bytes.extend(chunk);
    }
    ensure!(bytes == b"first", "the first chunk arrived as {bytes:?}");
    server.open_gate(1);
    expect_body("the rest", &opened.body, b"second").await
}

async fn chunked_body_ends_cleanly(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/c")
        .head(200, &[])
        .chunk("one")
        .chunk("two")
        .finish();
    let server = server(vec![route]).await?;
    let opened = client
        .open(get(server.url("/c")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, b"onetwo").await
}

async fn sized_body_ends_cleanly(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/s")
        .sized(200, 6)
        .chunk("one")
        .chunk("two")
        .finish();
    let server = server(vec![route]).await?;
    let opened = client
        .open(get(server.url("/s")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &opened.body, b"onetwo").await
}

/// Opens `path` and expects "part" followed by `ConnectionLost`.
async fn expect_cut_short(client: Arc<dyn HttpClient>, route: Route) -> CaseResult {
    let path = route.path.clone();
    let server = server(vec![route]).await?;
    let opened = client
        .open(get(server.url(&path)), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    let (bytes, error) = read_all(&opened.body).await?;
    opened.body.release();
    ensure!(
        bytes == b"part",
        "the chunks that arrived were not returned first: got {bytes:?}"
    );
    match error {
        Some(HttpError::ConnectionLost { .. }) => Ok(()),
        None => Err("a body cut short ended as if complete".into()),
        Some(other) => Err(format!(
            "a body cut short failed with {other:?}, not ConnectionLost"
        )),
    }
}

async fn chunked_body_cut_short_is_connection_lost(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/cut")
        .head(200, &[])
        .chunk("part")
        .drop_connection();
    expect_cut_short(client, route).await
}

async fn sized_body_cut_short_is_connection_lost(client: Arc<dyn HttpClient>) -> CaseResult {
    let route = Route::new("/cut")
        .sized(200, 10)
        .chunk("part")
        .drop_connection();
    expect_cut_short(client, route).await
}

async fn send_cut_short_is_connection_lost(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![
        Route::new("/chunked")
            .head(200, &[])
            .chunk("part")
            .drop_connection(),
        Route::new("/sized")
            .sized(200, 10)
            .chunk("part")
            .drop_connection(),
    ])
    .await?;
    for path in ["/chunked", "/sized"] {
        let result = client.send(get(server.url(path)), LONG).await;
        expect_error(&format!("send {path}"), result, "ConnectionLost")?;
    }
    expect_exactly(client.as_ref(), &server, 2).await.map(drop)
}

// Cancelling.

async fn cancelling_send_waiting_for_head_closes(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/quiet").hang()]).await?;
    let url = server.url("/quiet");
    let call = tokio::spawn(async move { client.send(get(url), LONG).await });
    // The server has the whole request, so the client has sent it and waits for the
    // head, or is about to: the check holds in either state.
    server.wait_for_requests(1, LONG).await?;
    // Measures the close limit, CLOSE_WITHIN, from the cancel.
    let cancelled = Instant::now();
    call.abort();
    let _ = call.await;
    expect_closed(&server, cancelled).await
}

async fn cancelling_send_while_body_arrives_closes(
    client: Arc<dyn HttpClient>,
    probe: Option<Arc<ReadProbe>>,
) -> CaseResult {
    let route = Route::new("/half").sized(200, 10).chunk("part").gate(1);
    let server = server(vec![route]).await?;
    let url = server.url("/half");
    let call = tokio::spawn(async move { client.send(get(url), LONG).await });
    // The server has sent the head and part of the body. A client with a probe says
    // when it begins to read them. A Rust client's call is a future on this runtime,
    // reading or about to read when cancelled. The check holds in either state.
    server.wait_for_gate(1, LONG).await?;
    wait_until_reading(&probe).await?;
    // Measures the close limit, CLOSE_WITHIN, from the cancel.
    let cancelled = Instant::now();
    call.abort();
    let _ = call.await;
    expect_closed(&server, cancelled).await
}

async fn cancelling_open_waiting_for_head_closes(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/quiet").hang()]).await?;
    let url = server.url("/quiet");
    let call = tokio::spawn(async move { client.open(get(url), STREAM).await.map(|o| o.head) });
    // As in `cancelling_send_waiting_for_head_closes`: the client waits for the head,
    // or is about to, and the check holds in either state.
    server.wait_for_requests(1, LONG).await?;
    // Measures the close limit, CLOSE_WITHIN, from the cancel.
    let cancelled = Instant::now();
    call.abort();
    let _ = call.await;
    expect_closed(&server, cancelled).await
}

async fn release_closes_an_unread_body(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![Route::new("/s").head(200, &[]).chunk("a").hang()]).await?;
    let opened = client
        .open(get(server.url("/s")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // Measures the close limit, CLOSE_WITHIN, from the release.
    let released = Instant::now();
    release_quickly(&opened.body)?;
    // The body is kept: dropping it must not be what closes the connection.
    let result = expect_closed(&server, released).await;
    drop(opened);
    result
}

async fn release_ends_a_waiting_read(
    client: Arc<dyn HttpClient>,
    probe: Option<Arc<ReadProbe>>,
) -> CaseResult {
    let server = server(vec![Route::new("/s").head(200, &[]).hang()]).await?;
    let opened = client
        .open(get(server.url("/s")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // The read is started and polled once. A Rust client's first poll takes the read to
    // its wait for bytes; OkHttp's launches a coroutine, and its probe says when that
    // one reads. So the release finds the read waiting.
    let mut read = opened.body.next_chunk();
    ensure!(
        read.as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending(),
        "a read of a silent body returned at once"
    );
    wait_until_reading(&probe).await?;
    // Measures the close limit, CLOSE_WITHIN, from the release.
    let released = Instant::now();
    release_quickly(&opened.body)?;
    let result = tokio::time::timeout(CLOSE_WITHIN, read)
        .await
        .map_err(|_| format!("the waiting read did not end within {CLOSE_WITHIN:?} of release"))?;
    expect_error("the waiting read", result, "Cancelled")?;
    let closed = expect_closed(&server, released).await;
    drop(opened);
    closed
}

async fn release_twice_is_harmless(client: Arc<dyn HttpClient>) -> CaseResult {
    let server = server(vec![
        Route::new("/open").head(200, &[]).chunk("a").hang(),
        Route::new("/done").sized(200, 4).chunk("done").finish(),
    ])
    .await?;

    let unfinished = client
        .open(get(server.url("/open")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // Measures the close limit, CLOSE_WITHIN, from the release.
    let released = Instant::now();
    release_quickly(&unfinished.body)?;
    release_quickly(&unfinished.body)?;
    expect_closed(&server, released).await?;

    let finished = client
        .open(get(server.url("/done")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    expect_body("open", &finished.body, b"done").await?;
    release_quickly(&finished.body)?;
    release_quickly(&finished.body)?;
    drop(unfinished);
    Ok(())
}

async fn dropped_read_then_release_closes(
    client: Arc<dyn HttpClient>,
    probe: Option<Arc<ReadProbe>>,
) -> CaseResult {
    let server = server(vec![Route::new("/s").head(200, &[]).hang()]).await?;
    let opened = client
        .open(get(server.url("/s")), STREAM)
        .await
        .map_err(|e| format!("open: {e:?}"))?;
    // The read is started, polled once and dropped. A Rust client's first poll takes the
    // read to its wait for bytes; OkHttp's launches a coroutine, and its probe says when
    // that one reads. So the read is dropped while it waits.
    let mut read = opened.body.next_chunk();
    ensure!(
        read.as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending(),
        "a read of a silent body returned at once"
    );
    wait_until_reading(&probe).await?;
    drop(read);
    // Measures the close limit, CLOSE_WITHIN, from the release.
    let released = Instant::now();
    release_quickly(&opened.body)?;
    let result = expect_closed(&server, released).await;
    drop(opened);
    result
}

// Errors.

async fn refused_connection_is_connect(client: Arc<dyn HttpClient>) -> CaseResult {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("binding a port to free: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("reading the freed port: {e}"))?
        .port();
    drop(listener);
    let url = format!("http://127.0.0.1:{port}/");
    expect_error("send", client.send(get(url.clone()), LONG).await, "Connect")?;
    expect_error("open", client.open(get(url), STREAM).await, "Connect")
}

async fn unresolvable_name_is_connect(client: Arc<dyn HttpClient>) -> CaseResult {
    // `.invalid` never resolves (RFC 6761).
    // Both at once, so a slow resolver cannot take the case past its limit.
    let url = "http://hoard-contract-case.invalid/".to_owned();
    let (sent, opened) = tokio::join!(
        client.send(get(url.clone()), LONG),
        client.open(get(url), STREAM)
    );
    expect_error("send", sent, "Connect")?;
    expect_error("open", opened, "Connect")
}

async fn malformed_url_is_unexpected(client: Arc<dyn HttpClient>) -> CaseResult {
    for url in ["not a url", "http://[::1"] {
        let sent = client.send(get(url.into()), LONG).await;
        expect_error(&format!("send {url:?}"), sent, "Unexpected")?;
        let opened = client.open(get(url.into()), STREAM).await;
        expect_error(&format!("open {url:?}"), opened, "Unexpected")?;
    }
    Ok(())
}
