# Slice: android-addresses

- Track: pairing-addresses, milestone M2
- Design areas: [android.md](../design/android.md#network) (Network; the frame, images and playback under "The app's structure"), [android-screens.md](../design/android-screens.md#the-local-network) (The local network, Confirming, When pairing does not work, the library's states), [auth.md](../design/auth.md#choosing-an-address)
- Issues taken: #298, #14 (what is left to observe, where the owner's devices allow)
- Model: medium. The core decides every address; the app follows an approved design and its own patterns. The hardest decision is that no player or image request keeps an old address with the token.

## Goal

The Android app pairs and opens a library at whichever address it can reach, asking for the local network only when nothing else answered.

## Acceptance checks

Host tests (`testHttpTestingUnitTest`, CI's `android` job):

- [ ] The gate given to the core holds back a local address without the permission, and no other; it is asked off the main thread.
- [ ] `look` and `pair`: a code with an address that needs no permission and answers never calls `ask`. `NoAnswer` with some held back calls `ask` once, then the call is made again; a refusal is `Problem.LocalNetwork`. A code whose every address is local calls `ask` before any request. With the permission held `ask` is never called.
- [ ] No answer names every address of the code: hosts joined by "or" with the port once when they share it, host and port each when not.
- [ ] An older library's link is the page "The library needs updating", with no request; the text field and the scanner take it as a pairing code.
- [ ] The confirmation says the device is already paired when `CodeLook.replaces` names an entry, whichever address the link has.
- [ ] A connection that is `Retrying` with nothing shown is the local network's page when `held_back` is not empty and the phone is on Wi-Fi or Ethernet, else Can't reach. The gate is not asked for a page.
- [ ] A change of the default network, or of whether it is a VPN, calls `networkChanged()` once; the first report after registering does not.
- [ ] Two requests for one file at two addresses have one cache key; two libraries' files have two.
- [ ] After the core gives a playing file a new address, the player's next request for that file goes to the new address with its headers, with the item left as it is; the old address is asked nothing more, and a URL that was not set is still refused.
- [ ] While a library is `Retrying` and the app is on screen, every address of it that is not held back is checked, not one.

On a device (the owner's phone, "Not verified" until they try it):

- [ ] At home with Tailscale off: scanning the Share dialog's code asks for the local network and pairs. Away with it on: the library opens. Back home with it off: it opens again, with no pairing.

## Out of scope

- Which address is used and when a token is sent: the core's, `core-address-choice`.
- HTTPS (#302), other addresses in the code (#51), a restored phone's Open settings (#305), clearing a forgotten library's thumbnails (#213).

## Plan

1. **The gate.** `LocalNetworkGate` (`ui/pairing/Pairing.kt`) moves to `net/LocalNetwork.kt` and implements the core's `AddressGate`: `mayAsk(address) = holds() || !isLocal(address)`. `HoardApplication` gives one to `HoardCore`; pairing and the frame no longer hold one of their own. `mustAskFirst`, `problemAfterFailure` and `refine` go.
2. **Pairing** (`Pairing.kt`). `look` and `pair` share one helper: when every address of the link is held back (asked of the gate), `ask` first; call the core; on `NoAnswer` with `heldBack` not empty, `ask` once and call again; refused, or a second `NoAnswer` with some held back, is `Problem.LocalNetwork`. `pair` never repeats a call that failed otherwise. `LookedCode` gains `replaces: String?`; `alreadyPaired` finds the entry by that id. `Problem.NoAnswer(addresses: List<String>)`, all of the link's. `Problem.UpdateServer(library: String?)`: null for an older link, whose title is a new string; `linkAddress`, `olderLinkAddress` go.
3. **Words.** `addressesInWords(List<String>)` gives hosts and whether the port is shared; strings in `strings/catalog.toml`: `no_answer_body` takes the place in words, with the design's text ("…or has Tailscale on."), and small strings for "{host}, port {port}" and "{first} or {last}". Regenerate what the catalog generates.
4. **The frame** (`Frame.kt`, `LibraryViewModel.kt`): the local network's page from `Retrying.heldBack` and a `onLocalNetwork: () -> Boolean` (the active network has `TRANSPORT_WIFI` or `TRANSPORT_ETHERNET`); `localWithoutPermission` and its gate go. The page's Allow, and a resume with the permission held, call `retryNow`. `checkWhileRetrying` checks each of the entry's `addresses` without those held back, at once each round.
5. **The network** (`net/NetworkChanges.kt`, new): `NetworkChanges(changed: () -> Unit)`, plain Kotlin fed with the default network's handle and whether it is a VPN, calling `changed` when either differs from the last; `HoardApplication` registers `registerDefaultNetworkCallback` once the core is made, for the process's life, and calls `core.networkChanged()`. Losing the network counts as a change; the next network is another. Declares `ACCESS_NETWORK_STATE` in the manifest (a normal permission: no prompt).
6. **Pictures** (`Grid.kt`'s `imageRequest`, `ViewerScreen.kt`'s `requestOf`, `Artwork.kt`, `Controls.kt`'s cover): one function makes Coil's request, with `memoryCacheKey` and `diskCacheKey` of the library's id and the URL's path from `/api/items/`. `MissingThumbnails` is keyed the same way. A request with no `authorization` header while the library is not reached fails as now and is made again when the core gives it again; its failure does not count as a missing thumbnail. Since slice 3's review the core gives every held request twice when an address is chosen again: without the token as the choice begins, with it once an address passes.
   The address may be the same one with a new header, so what is `remember`ed, and what a
   failure is kept under (`Thumbnail`'s flags, `ThumbnailFailures`, `Picture`,
   `EnlargedThumbnail`, the cover), follows the whole request and not its URL alone. A
   picture already shown is not loaded again for it: its zoom and an animation keep their place.
7. **Playback.** `PlaybackFiles` is keyed by the same path; `ResolvingDataSource` in `PlaybackService` turns the item's URL into the address and headers set last for that path. `PlaybackFiles` is given each new `PlayRequest` of the item it was set for by `ViewerViewModel`, as the core's state comes, and not from the composition: a sound plays on while the activity is stopped, when nothing is composed, and the old address and token must not stay with the player then. A `PlayRequest` with another `id` is ignored there; the item is set, and the files with it, only when `PlayRequest.id` differs, as now. While an address is being chosen the core's request has no `authorization` header: the old one is not kept (its token must not go to that address again), and the player's next read waits, on its loader thread, for 10 seconds at most and ending at once when the thread is interrupted (Media3 cancels a load so), for the file to be set with one, then fails as now.
8. **Tests**: `LocalNetworkTest`, `PairingTest`, `FrameTest`, `LibraryFrameLogicTest`, `PlaybackTest`, a `NetworkChangesTest`, one for the cache keys; `CannedHttp` answers by host where a test needs several.
9. **Documents**: android.md (Network, The app's structure), android-screens.md where the code differs, and #14's cases under "Observed" stay as open until the owner has tried them.

The implementer runs no Gradle task without the orchestrator's word in the brief: CI's `android` job builds and tests.

## Decisions made here

None beyond the design's (decision 0080).

## State

Approved by the owner, 2026-12-23. Read against the code the same day; steps 6 and 7 were
made exact where the code showed two ways to keep an old token (the player out of sight;
what is remembered by URL alone). No goal or check changed.

Steps 1 to 9 done (2026-12-23), and the nine findings of the review of that day fixed; the
host tests of the changed classes pass, as do hoard-core's pairing, libraries and addresses
tests. The device check is the owner's. android-screens.md needed no change.

**To fix, found on the emulator (2026-12-23):** the app is opened with no address in
reach but one held back; the local network page's Allow is pressed; the library connects
within a second and the Inbox's badge comes, but the grid stays at "Couldn't load this
place / The library did not answer" until Try again. Its first read had failed before, and
the core's grid does not follow the connection (`grid/mod.rs`, `follow_events`), as the
shell does ("What failed is read again with the reconnection"). The same holds for a start
while the library is out of reach for any reason. The fix is the core's: when the stream
says `Connected`, a grid whose first read failed with `NoAnswer`, and so has shown nothing,
reads its place again; a search whose first answer failed so, likewise. A grid that shows
items, or failed for another reason, is left as it is. No reload while a first read is out.

## Next step

The orchestrator's: push, read CI, and close the slice.

Not in this slice (issues): a VPN that stays up while the network under it changes; Open in
another app pressed while an address is being chosen.
