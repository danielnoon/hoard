# Slice: android-local-network

- Track: android-pairing, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md#the-local-network)
  (The local network, When pairing does not work),
  [android.md](../design/android.md#network) (Network, Observed on the owner's phone),
  [decision 0013](../decisions/0013-local-network-permission-when-needed.md), issue #14
- Model: medium (Sonnet). The rule is decided below; what is left is the permission's
  request and result handling in Compose, on the established pairing flow. Reviewer:
  large (Opus).

## Goal

Before the first request to a server at a local address, the app asks Android for
`ACCESS_LOCAL_NETWORK`; a refusal shows its page, with Allow or Open settings; and a
local address that times out without the permission shows that page in place of "No
answer"; with the owner's phone showing how the rule meets real networks.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Host JVM, `LocalNetworkTest`: each range of [the rule](../design/android.md#network)
  is local at its edges and just outside them (10.0.0.0, 10.255.255.255, 11.0.0.0;
  172.15.255.255, 172.16.0.0, 172.31.255.255, 172.32.0.0; 192.168.x; 169.254.x;
  fc00::/7; fe80::/10); 127.0.0.1, ::1, 100.64.0.1, 100.127.255.255 and a public
  address are not; a name is local when any of its resolved addresses is (a fake
  resolver), not when none is, and not when it fails to resolve.
- [ ] Host JVM: the pairing flow's decision as a plain function: a local address
  without the permission asks before any request; with it, or at a non-local address,
  goes straight on; a no-answer failure at a local address without the permission
  becomes the local-network page, with it stays "No answer".
- [ ] The merged manifest declares `ACCESS_LOCAL_NETWORK`.
- [ ] On the emulator (`emulator-5554`), a server in the container reached at
  `http://10.0.2.2:<port>` (the host, a private address), from Pair with a link and
  from a link from another app: Android's prompt appears while the code is checked,
  with no screen of Hoard's before it; Allow carries on to the confirmation; Don't
  allow shows the page ("Hoard can’t reach your network", the address in words in
  place of the name); Allow there asks again; after the second refusal the button
  reads "Open settings" and opens Hoard's page in Android's settings; returning with
  the permission granted carries on with the same code. A link at `127.0.0.1` (through
  `adb reverse`) is never asked about. The permission is reset between runs with
  `adb shell pm revoke` / `pm reset-permissions` as needed. Screenshots of the prompt,
  the page and the Open settings form.
- [ ] On the owner's phone (Android 17), with the owner, after the rest passes: the
  orchestrator installs the debug build over adb and opens links with `am start`;
  observed and written into android.md's "Observed on the owner's phone": a LAN
  address (prompt, refusal page, allowing); the Tailscale `100.x` address (no prompt);
  a MagicDNS name for the same server; mobile data with Wi-Fi off, over Tailscale; a
  tailnet subnet router in front of a LAN address if the owner has one. Android 16
  cannot be observed on this phone, and stays open on issue #14.

## Out of scope

- The page outside pairing, with "Try again" in place of the second button, in place
  of "Can’t reach Home library" or "No answer from the library": no request outside
  pairing exists yet (`android-library-frame` uses this slice's rule and check).
- Google Play's declaration for the permission (`android-release-build`).
- Android 16's opt-in restriction (issue #14).

## Plan

1. `android/app/src/main/kotlin/dev/beaw/hoard/net/LocalNetwork.kt`:
   - `fun isLocalAddress(address: InetAddress): Boolean`, the rule's ranges by bytes
     (no reliance on `InetAddress.isSiteLocalAddress`, which differs for IPv6).
   - `suspend fun isLocal(baseUrl: String, resolve: suspend (String) -> List<InetAddress> = ::resolveOnIo): Boolean`:
     the URL's host (as `addressInWords` reads it, brackets removed for IPv6); a literal
     address is tested directly with no lookup; a name is resolved on
     `Dispatchers.IO` (`InetAddress.getAllByName`) and is local when any address is; a
     failure to resolve is `false`.
   - `fun holdsLocalNetwork(context: Context): Boolean`: `true` below API 37 (the
     permission is enforced from Android 17); else `checkSelfPermission`.
2. Manifest: `<uses-permission android:name="android.permission.ACCESS_LOCAL_NETWORK" />`.
3. The flow, in `ui/pairing/`, following the existing `Pairing`, ViewModels and
   `PairingStack`:
   - Before a look (Pair with a link's Continue, a link from another app, Try again on
     a look) and before a pairing (Pair, Try again on a pairing): if the link's
     address (`pairingLinkAddress`) is local and the permission is not held, the
     screen asks with `rememberLauncherForActivityResult(RequestPermission())`, while
     its "checking" state shows (the ring on Continue, the scrim, the ring on Pair or
     Try again). Granted: the request goes on. Refused: push `PairingProblem` with a
     new `Problem.LocalNetwork(library: String?, address: String)` (`library` from the
     look when known), origin and back as for any page.
   - A `NoAnswer` failure at a local address while the permission is not held is
     `Problem.LocalNetwork` instead.
   - The page: `cloud_off`, "Hoard can’t reach your network", "{library} is on the
     local network, and Android lets Hoard reach it only with your permission" (the
     address in words when the library's name is not known), a filled "Allow" and a
     text "Scan another code" / "Try another link" as on the other pages. Allow asks
     again; a refusal after which `shouldShowRequestPermissionRationale` is false
     turns the button into "Open settings", which opens
     `Settings.ACTION_APPLICATION_DETAILS_SETTINGS` for the app. On returning
     (`ON_RESUME`) with the permission held, or on Allow granted, the page repeats the
     request it stood for (a look, or a pairing with its device name and look),
     exactly as Try again does.
   - The decision (ask, go on, or which page a failure becomes) is a plain function
     tested on the host; the permission check and the launcher are passed in.
4. Strings for the page (sentence case, `label` on the title and buttons, placeholders
   for the library and the address), reusing the existing "Scan another code" and
   "Try another link".
5. Documents: android-screens.md's "The local network" if anything differs from what
   was built; android.md's Network: how the app asks, and the decision function. The
   phone's observations are the orchestrator's, written into android.md with the
   owner, after the rest.

## Decisions made here

- **The rule for a local address** (owner, 2026-12-10): private IPv4 and link-local,
  IPv6 unique-local and link-local, and names resolving to one; not loopback, not
  100.64.0.0/10, not public. Written into android.md (Network); the design README's
  open question narrowed to the phone's observations.
- **The phone's observations** (owner, 2026-12-10): done in this slice, with the owner,
  on their phone.
- The orchestrator's, accepting a departure: the permission's launcher is registered by
  `MainActivity` and reached through an application-held `LocalNetworkAsker`, not
  `rememberLauncherForActivityResult` in each screen, because a link from another app is
  checked outside composition and a prompt must survive rotation. In android.md.

## State

Built and committed; `cargo xtask check` passes. Emulator checks done (API 37): prompt
over a link from another app and over Pair with a link, Don't allow shows the page with
the address in words, Allow asks again, the second refusal gives "Open settings", which
opens Hoard's page in settings, returning with the permission granted carries on with the
same code; `127.0.0.1` is never asked about. Screenshots in
`/tmp/claude-1000/s/843517606481/scratchpad/shots/local-network/`. The owner's phone
(last acceptance check) is the orchestrator's.

Finish-slice (orchestrator, 2026-12-10): acceptance checks shown on the emulator
(screenshots match the design); `cargo xtask check` passed on 2ae8d2c; scope matches
the plan; android.md matches. Review on Opus: defects R1–R6 below fixed now; filed at
close: an ask made while the activity is stopped may never return; dropped: the
NoAnswer substitution rarely fires inside pairing (true, and it is for outside pairing,
`android-library-frame`). Observed on the emulator: Android's prompt reads "Allow Hoard
to find, connect to, and determine the relative position of nearby devices?" (R7).

## Next step

The implementer fixes R1–R7, test-first where there is logic, reruns `cargo xtask
check`, rechecks on `emulator-5554` (refusing twice still gives Open settings; a page
reached with no prompt, and a prompt dismissed by back on a fresh install, give Allow;
after `pm clear` and relaunch with the permission refused twice earlier... see R2),
keeps State current and reports. The phone stays the orchestrator's.

- **R1. The pairing ViewModels keep the activity** (`HoardNavigation.kt`, the three
  `pairingOver(core, context)` calls): pass `context.applicationContext`, as
  `LinkViewModel` already does.
- **R2. "Open settings" too early** (`HoardNavigation.kt`, the page's ON_RESUME):
  `shouldShowRequestPermissionRationale` is also false before any refusal and after a
  prompt dismissed with back, so the page shows "Open settings" when Android would
  still prompt, including on a page reached with no prompt. Rule: the button reads
  "Open settings" only when the latest request was refused, the rationale is false
  after it, and the rationale has been true at some point before on this install
  (kept as one boolean in the app's `SharedPreferences`, set whenever the rationale is
  seen true); otherwise "Allow". Write it as a plain function with host tests (first
  refusal; second refusal; a dismissal on a fresh install; a page with no prompt; a
  relaunch after two refusals). Say it in android.md.
- **R3. A host that looks literal is looked up on the main thread**
  (`net/LocalNetwork.kt` `isLocal`): run all of `isLocal` on `Dispatchers.IO`, and
  treat any exception from parsing or resolving, not only `IOException`, as not
  local. Test: a host `192.168.1.20.` and a non-ASCII digit host do not throw.
- **R4. A text that is not a pairing link is checked against the rule**
  (`ui/pairing/Pairing.kt`): when `pairingLinkAddress(link)` is null, skip the gate
  entirely (no lookup, no ask). Test.
- **R5. `detach()` clears another activity's launcher** (`LocalNetwork.kt`): detach
  only if the launcher held is the one this activity attached.
- **R6. Two asks at once** (`LocalNetwork.kt` `ask`): a second ask while one is
  pending awaits the same answer instead of completing the first with false and
  launching again. Test with a fake launcher.
- **R7. The prompt's wording** (android.md, Observed; android-screens.md "Left to the
  slices", the item on the prompt's wording): Android 17's prompt for
  `ACCESS_LOCAL_NETWORK`, seen on the emulator (API 37) on 2026-12-10, reads "Allow
  Hoard to find, connect to, and determine the relative position of nearby devices?"
  with Allow and Don't allow, the Nearby devices wording. Write it in; the
  left-to-the-slices item becomes settled.
