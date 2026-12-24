# Slice: android-addresses, reopened for decision 0094

- Track: pairing-addresses, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md#the-local-network) (The local network, A grid's states), [android.md](../design/android.md) ("The app's structure": the frame's rules, the places), [decision 0094](../decisions/0094-the-local-networks-page-covers-every-place.md)
- Issues taken: none more (#298 is closed by the slice's first close-out)
- Model: medium. The rules are pure functions, approved; the hardest part is the bar sliding under a banner that stays.

## Goal

With the local network held back by Android, every place offers the permission, and the person can put the page aside and go on looking at what is loaded.

## Acceptance checks

Host tests:

- [ ] `Retrying` with an address held back on Wi-Fi or Ethernet is the local network's page in a place that has shown something and in one that has not; only the first can be dismissed. On mobile data, or with nothing held back, nothing changes from before.
- [ ] Dismissed, a place that has shown something gets the local network's banner, every such place alike; one that has shown nothing keeps the page, not dismissible.
- [ ] The dismissal is one library's. It is forgotten when that library is `Connected`, and kept through `Connecting`, a new `Retrying`, a change of network and a switch to another library and back.
- [ ] A place over a viewer: the local network's banner by the same rule, dismissed or not; never the page; the plain banner otherwise.
- [ ] A tab switch retries while either banner is the page, and not while the local network's page is.
- [ ] With the banner that stays, the bar slides by its own height at most (`BarScrollTest`). That `PlacePage` uses it so, and that the grid's first row starts under both, is checked on the emulator.

On the emulator (the orchestrator's): the page over a loaded grid; Not now puts the grid back at its scroll position; the banner stays while scrolling and its Allow shows Android's prompt; another tab already seen shows the banner; one not seen shows the page with Try again; after Allow neither is left; Open settings on both once Android no longer asks; the banner over the viewer's place.

## Out of scope

The core. The pairing screens' own page. The plain banner's look and behaviour.

## Plan

1. **Rules** (`ui/library/Frame.kt`): `FramePage.LocalNetwork(dismissible: Boolean)` and `FramePage.LocalNetworkBanner`. `framePage`, `pageForGrid` and `pageOverViewer` take what they need (`dismissed`, `onLocalNetwork`). `retryOnActivity` is decided by the page shown: a banner of either kind.
2. **State** (`LibraryViewModel.kt`): `LibraryFrameLogic` keeps the dismissed libraries' ids in a flow, combined into `FrameState.dismissed` (whether the shown library's is), with `dismissLocalNetwork()`; a library's is removed when its connection is `Connected`. `LibraryViewModel` passes the call on.
3. **One action** for the page and the banner: Allow or Open settings, and carrying on when the app is resumed with the permission held. Taken out of `LocalNetworkPage` so that both use it.
4. **The banner** (`Banner.kt`): the plain banner's row with a text button at its end, in `onErrorContainer`, at least 48 dp to touch, below the status bar; the text takes the rest of the width and wraps.
5. **The place page** (`Places.kt`): the grid is drawn under either banner. The one that stays is drawn over the bar at the top and does not move; `BarScroll`'s maximum is then the bar's height alone, the grid's top padding is still both, and what rides with the bar (the pull indicator, the pill) stops under the banner.
6. **Where it is used**: `LibraryFrame.kt` (both `PlacePage`s, `ConnectionPage`), `PlaceOver.kt` and its entry in `HoardNavigation.kt`.
7. **Strings** (`strings/catalog.toml`): `not_now` "Not now"; the banner uses `local_network_title` and the page's button texts, whose notes say so. Regenerate what the catalog generates.
8. **Tests**: `FrameTest`, `LibraryFrameLogicTest`, and the bar's arithmetic where `BarScroll` is tested.

The design files are already changed; correct them only where the code must differ, and say so.

## Decisions made here

The owner's, 2026-12-24: decision 0094, and that documents and code land together in the track's pull request.

## State

Built, 2026-12-24: steps 1 to 8. `FrameTest`, `LibraryFrameLogicTest` and `BarScrollTest` pass
on this machine; the composables are compiled and not yet seen on a screen.

## Next step

The emulator check (the orchestrator's), then the owner's phone.
