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

- 2026-12-29, #386: CI's `windows` job showed the request after a refused chunk lost, over the pipe and, for `ReqwestHttpClient`, over Windows's TCP. Both desktop clients send an upload's bytes over connections kept apart from those of every other request, so no other request can follow a refused chunk on its connection. The owner asked for no slowdown on any system. Over frames of 64 KiB, with which hyper keeps a cancelled upload's connection open while nobody reads (seen in CI on 844fdb20) and which miss bodies under about 1 MiB; over `connection: close` on each chunk, which costs a remote library a third to a half more time for each chunk (simulated); and over leaving it to the uploader's retries. (core.md, "Implementations" of the HTTP trait)

## State

Approved by the owner, 2026-12-28, from the draft shown before the slice began.

Steps 1 to 8 are built, and #386's mending and #294's ids after them. The tests of the files
touched pass on Linux, as does clippy of `hoard-core` for Linux and `x86_64-pc-windows-gnu`;
the Kotlin contract suite passed on the host's JVM before the mending, which does not touch
it. Nothing has run on Windows since: CI's `windows` job shows the pipe's test, and runs
`tests/reqwest_release.rs` over Windows's TCP, which may take a large write whole.

Reviewed once (large model), 2026-12-28. CI on 567e97e6 failed on #386's test alone: `ConnectionLost` for the `HEAD` after the 409.

Dropped from the review: `quiet` in `grid/tests.rs` counts three holders of the grid's `Inner`, and would fail with a misleading message if a later task held one; its comment names them. The mutation for #203 is no permanent test: the case itself is.

CI on 844fdb20, 2026-12-29: every job passed but `windows`, where #386's own test passed and two others failed: `a_request_given_up_on_while_it_is_written_ends_its_connection_though_nobody_reads_it` (the frames' doing: hyper closes a connection only once its buffer is written) and `the_request_after_an_early_answer_to_a_large_patch_goes_on_a_new_connection` (reqwest over Windows's TCP).

## Next step

1. **Take the frames out** of `http/local_client.rs`: the body is `Full<Bytes>` again, and the frames' unit test goes.
2. **Connections of their own for an upload's bytes**, in `LocalHttpClient` and `ReqwestHttpClient`: each holds a second client, built the same way, with its own pool, and sends through it each request whose `content-type` is `application/offset+octet-stream` (one shared function in `http/`, matching the header's name without regard to case). Every other request goes through the first. No change to the HTTP trait, to Android or to the uploader.
3. **Tests.** The early-answer tests in `tests/reqwest_release.rs` and `tests/local_pipe.rs` send that `content-type`, as the core does. Add to `reqwest_release.rs`: two chunks answered in turn go on one connection, so uploads keep theirs, and a request between them goes on another. Keep `local_over_tcp_as_over_a_pipe()`: it shows the loss on Linux. See its test fail with the second client taken out.
4. core.md, "Implementations": what the frames' text said goes; say how an upload's bytes are sent and why, with the findings of 2026-12-28 and 2026-12-29 (a pipe, and Windows's TCP, take a large write whole, so hyper holds a chunk nobody read as sent). What stays: a chunk sent at once after a refused one may be lost; the uploader waits first, and tries again.
5. Push is the orchestrator's: CI's `windows` job shows all three tests.
