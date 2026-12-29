# Slice: core-tests

- Track: `backlog-core`, milestone M3
- Design areas: [core.md](../design/core.md) ("The contract suite", the local endpoint's client), [android.md](../design/android.md) ("The contract suite from Kotlin"), [tooling.md](../design/tooling.md#tests-and-time) (read only)
- Issues taken: #200, #202, #203, #281, #294, #363, #386, #387
- Model: medium. The hardest decision left is where to put the hooks that show a follower's or a grid's task is done with a change.

## Goal

What the core's open issues say is untested has a test, and each of its tests waits for what it checks.

## Acceptance checks

- [ ] #200: a row waiting on its item when another paired library becomes active stays `Processing`, and becomes `Added` when its own library's item is ready. (test in `tests/upload_queue.rs`, two servers)
- [ ] #202: the two shell checks of an end that stays as it is wait until the follower has handled the toggle, and fail when `follow` starts the state over at one. The two grid checks of no further request wait until the grid's task can send none.
- [ ] #202: `tests/libraries.rs` has no `Gated` client of its own.
- [ ] #203: `release_ends_a_waiting_read`, `dropped_read_then_release_closes` and `cancelling_send_while_body_arrives_closes` wait, for the OkHttp client, until it says it is reading. With `released -> Cancelled` taken out of `Exchange.classify`, the first fails.
- [ ] #281: a row whose item is refused ends with its reason by the read a `reset` causes, on a stream that never dropped. (test in `tests/upload_queue.rs`)
- [ ] #294: for each entry of `OPERATIONS`, the call listed sends the method and the path of that operation in `openapi.json`; an entry without a call fails the test. (`tests/operations_cover_the_api.rs`)
- [ ] #363: each `allow` of `disallowed_methods` in `addresses.rs` and `route/tests.rs` is on a statement; the 10-second bound in `events/tests.rs` is `HANG`; `a_choice_under_way_when_the_network_changes_is_made_again` changes the network once the first address has been asked, and passes 200 times in a row.
- [ ] #386: over a pipe, a request made at once after an early answer to a large `PATCH` is answered. (test in `tests/local_pipe.rs`, CI's `windows` job)
- [ ] #387: 30 notices that come while the Inbox's count is being read cost exactly one more read. (test in `shell/mod.rs`); `the_inbox_count_follows_the_server_without_a_reload` keeps its final count and "no reload", without a bound on reads.
- [ ] The tests of the files touched, `cargo clippy -p hoard-core --all-targets --all-features` and `cargo fmt --all --check` pass; CI passes on the pushed head.

## Out of scope

- Any change to what the core does, but for #386 should its test show a request lost.
- #384 (GNOME's flaky test): `gnome-viewer-points`.
- The other limits of the contract suite that core.md names.

## Plan

A commit for each issue, the small ones first.

1. **#363**, as its check says.
2. **#387.** The cause is the test's bound: the session takes every update that is ready before it reads, so how many reads a burst costs is how the notices fall between them. In `shell/mod.rs`'s tests a scripted server holds the count's read, the stream carries 30 notices, and the test waits until the core asks the body for the chunk after the last; then the read is let go, and exactly one more follows.
3. **#202.** `follow` counts, under `#[cfg(test)]`, the wakes it has handled; the two checks move to `shell/mod.rs`'s tests and wait for that count. The dropped grid's check waits until the grid's `Inner` is gone, so no task of it is left to send; the search's waits for a `#[cfg(test)]` count of the grid's finished `pump`s. Both move beside the code in `grid/`. `Gated` becomes `GatedClient::hold(Delete, .., At::Send)`.
4. **#200, #281.** The harness of `tests/upload_queue.rs` starts a second server and pairs it. `Cuttable` gets a queue of chunks to give before the body's next; it keeps the body's read under way across a chunk given so, since a dropped read may lose bytes.
5. **#294.** A client that records each request and answers with an error; a table of every operation's id and a call with fixed ids. The request's path is matched against the document's template, segment by segment.
6. **#203.** `run_http_contract_case` takes `probe: Option<Arc<ReadProbe>>`, an exported object of the testing module whose `reading()` a client's test build calls as it begins to block in a read. The three cases wait for it when it is there; without it they poll once, as now. `OkHttpHttpClient` takes `onRead: () -> Unit = {}`, called on the reading thread right after `reading = true`, and in `send` before the body is read; only the contract test passes it. A Kotlin contract test is then the test of the blocked branch.
7. **#386.** The test holds a server that answers 409 after the head and closes with the body unread, then sends a `HEAD` on the same client. If the request is lost in CI, return with what was seen: the mending is a question for the orchestrator.
8. **Documents.** core.md's contract suite: the function's new parameter, the limit of #203 gone; android.md where it shows the call; what #386 showed.

## Decisions made here

- 2026-12-28: this slice takes #386 and #387. (ROADMAP.md)

- 2026-12-28, #386: CI's `windows` job showed the request after an early answer lost. hyper copies a body of one frame whole into its own buffer and holds it as sent, whatever the connection takes. The clients give it a request's body in frames of 64 KiB instead, so that it knows a large body is unfinished and does not use the connection again: both desktop clients, the second once a test has shown the same loss there. Over pieces at the pipe, which change nothing, over repeating a GET or HEAD once, and over leaving it to the uploader's retries. (core.md, "Implementations" of the HTTP trait)

## State

Approved by the owner, 2026-12-28, from the draft shown before the slice began.

Steps 1 to 8 are built. The Linux tests and clippy of `hoard-core` and the Kotlin contract
suite on the host's JVM pass. #386's test compiles for `x86_64-pc-windows-gnu` and has not
run: what it shows is read from CI's `windows` job, and then written where it belongs.

Reviewed once (large model), 2026-12-28. CI on 567e97e6 failed on #386's test alone: `ConnectionLost` for the `HEAD` after the 409.

Dropped from the review: `quiet` in `grid/tests.rs` counts three holders of the grid's `Inner`, and would fail with a misleading message if a later task held one; its comment names them. The mutation for #203 is no permanent test: the case itself is.

Returned with a question, 2026-12-28: step 1 of "Next step" would not mend #386, and nothing of it is built. A `Full` body is one frame. hyper copies it whole into its own buffer and counts the request as written there, so the early answer leaves the connection idle and wanting the next request, however little the pipe has taken. Seen in a temporary test over a stand-in pipe that took 64 KiB of an 8 MiB `PATCH` and no more: the connection was ready again. With the body given to hyper as 64 KiB frames it was not, over the capped stand-in and over one that takes a write whole. Below about 500 KiB with the cap, and somewhere under 1 MiB without it, frames change nothing. Proposed: frames in `http/local_client.rs`, no change to `http/pipe.rs`, and a test over TCP beside the pipe's. Steps 2 and 3 wait.

## Next step

1. **#386, the body** (`http/body.rs` or beside it). One small `http_body::Body` over the request's bytes that hands out frames of at most 64 KiB, without copying, with an exact size hint, so that `content-length` stays, and the end known at the last frame. An empty body goes out as it does now.
2. **`LocalHttpClient`** sends it. Test over TCP beside the other tests of the client, seen failing first: a server that answers a `PATCH` of 8 MiB with a 409 after the head, reads nothing more and keeps the first socket open sees the next request on a second connection. The pipe's test in `tests/local_pipe.rs` stays as it is, but for its comment. `http/pipe.rs` is unchanged.
3. **`ReqwestHttpClient`**: the same test first, with the client as it is. If the request is lost, it sends the same body, with no new feature of reqwest and no new dependency; if one is needed, return with that. If the request is not lost, leave the client and say what the test showed.
4. The contract suite passes for every Rust client (`tests/http_contract.rs`).
5. core.md, "Implementations" of the HTTP trait: how a body is given to hyper and why (found 2026-12-28), and what stays: a body under about 1 MiB that nobody read still counts as sent, and the request after it may be lost; the uploader tries again.
6. **#294** (`tests/operations_cover_the_api.rs`): compare the segments of the path that fill a template's parameters with the ids the call was given, so that two ids in each other's place fail the test.
