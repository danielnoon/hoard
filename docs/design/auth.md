# Users, devices and access

The aim is the least machinery that is still safe for a handful of trusted people.
There are no passwords and, in v1, no sign-in screen.

## Users and roles

A user is a person with one of three roles: viewer, editor or admin. Roles are bundles
of capabilities; operations check capabilities, never role names. A capability is
`hoard_api::Capability`; the bundles are `hoard_server::auth::capabilities`.

| Capability | Covers | Viewer | Editor | Admin |
|---|---|---|---|---|
| `view` | Browse, search, view, play slideshows | yes | yes | yes |
| `edit_items` | Add items; tag; file into collections; edit fields; attach files to an item, rename and remove them | | yes | yes |
| `create_tags_and_collections` | Create tags and collections | | yes | yes |
| `triage` | Mark triaged; mark sensitive; move to Trash; restore, and so see the Trash | | yes | yes |
| `reshape` | Combine and split items; put an item's pages in order, add pages to it (with `edit_items`, as adding any file) and move a page to the Trash; add a version to a page (with `edit_items`), change its default and move a version to the Trash; edit a picture (turn, flip, straighten, crop) | | yes | yes |
| `arrange_collections` | Rename, move, reorder and delete collections; change a smart collection's query (owner's choice, 2026-12-09) | | yes | yes |
| `manage_slideshows` | Save, change, rename and delete slideshows (designed by `design-gnome-saved-slideshows`, not built) | | yes | yes |
| `manage_tags` | Rename, move, merge or delete tags | | | yes |
| `define_fields` | Define custom fields | | | yes |
| `empty_trash` | Empty the Trash; delete trashed items for good | | | yes |
| `export_import` | Export and import | | | yes |
| `administer` | Manage users, invites and devices; server settings: the library's name, sharing, and the jobs that failed | | | yes |
| `own_account` | See who they are; list and revoke their own devices; add a device for themselves; name this device and turn sensitive items on or off for it | yes | yes | yes |

Tagging an item needs `edit_items`; a name that makes a new tag needs
`create_tags_and_collections` as well, and a request that has one without it is refused
(403) with nothing applied ([server.md](server.md#tags)). Today every role with
`edit_items` also has the other.

Filing items into a collection, taking them out and reordering them need `edit_items`;
making a collection needs `create_tags_and_collections`; renaming, moving, reordering and
deleting collections, and changing a smart collection's query, need `arrange_collections`,
which editors and admins have ([server.md](server.md#collections)). Reading slideshows and playing one need `view`; saving a selection as a slideshow
also makes a collection and files into it, and needs what those need
([data-model.md](data-model.md#slideshows)). Reading collections
and a collection's items needs `view`, and the sensitive filter applies to a collection's
items and counts as it does everywhere ([sensitive items](#sensitive-items)).

Only someone who may `administer` renames a user, themselves included; nobody else
changes their own name (owner's choice, 2026-12-30). A user's name is unique in the library, ignoring ASCII case (SQLite's `NOCASE`; "Élan"
and "élan" are two names); a name of a user or a device
is trimmed, not empty, at most 64 characters and without control characters. A user's
id is never given to another, even after they are removed. A role change applies from
the next request. Removing a user removes their devices and the codes they made with
them.

### The owner

The library's **owner** is the user the local socket is trusted as. Migration 0003
creates them, named "Owner" until renamed, with one device of theirs, the **local
device** ("This computer"), which holds no token (owner's choice, 2026-12-08, over a
principal with no user row: attribution and the sensitive switches then need no special
case; [decision 0030](../decisions/0030-capabilities-declared-as-security-requirements.md)).
The owner is always an admin and cannot be removed or demoted, and the local device
cannot be revoked; the API answers `permanent`, and the schema refuses it too. The
owner can be renamed like anyone, and their grant of sensitive items given and withdrawn
like anyone's ([below](#sensitive-items)). Any admin manages every
user this way, the owner and other admins included: an admin may rename the owner,
withdraw the owner's grant, and demote or remove another admin; only the owner's role
and the owner's existence are fixed.

## Devices and tokens

A **device** is one paired client installation. It belongs to a user and holds a random
token, stored hashed on the server and sent as a bearer credential. Tokens do not expire;
they are revoked. The server records when each device was last seen. Admins can list and
revoke any device.

- A token is 32 bytes from the operating system's random-number generator (getrandom),
  written as 64 lowercase hex characters (read in either case), and sent as
  `Authorization: Bearer <token>`.
  The server keeps only its BLAKE3 hash, in a unique column, and looks the device up by
  it; a token is as long as its hash and random, so a fast hash is enough. A token is
  shown once, to the device it is issued to (`accounts::codes::use_code` issues them,
  through `accounts::devices::create`). Its `Debug` form never shows it.
- Revoking a device deletes its row (owner's choice, 2026-12-08), so its token matches
  nothing and is refused like any wrong one.
  An event stream the device holds open ends then too: an open stream reads who holds it
  again, by its device's ID (`accounts::devices::principal`), when it starts and whenever
  a user or device changes, before it sends its next event. The endpoints that change or
  remove a user, revoke a device or change the asking device say so
  (`Events::accounts_changed`) once their write commits, even if the request is dropped
  meanwhile. A change to a user, or to the asking device, also publishes `me_changed` to that user's
  streams only, so the app reads its role and abilities again without a reconnect
  ([server.md](server.md#events)). A revoked device's stream and a removed user's streams end, and a change to
  the grant or the device's switch applies to the next notice (owner's choice,
  2026-12-09). A stream that sees sensitive items also reads its principal again before
  each notice for sensitive items, so one that reaches it before the hub is told of a
  change is decided on the database as it is ([server.md](server.md#events)).
- `last_seen_at` is set by any request that authenticates as the device, a refused one
  included, when it is a minute old or more, so a request does not cost a write each
  time; "last seen" is to the minute. The write happens beside the request, not before
  it: the request does not wait for the writer, and a write that fails is logged.

## The boundary

Every request becomes a **principal** at the boundary, the middleware in
`hoard_server::api::boundary`: the user and the device asking, as the database has them
at that moment.

As designed and not built, an operation may also be declared **local only**: the
boundary then refuses it as `forbidden` unless the connection came over the local
socket, before the capability is looked at. Export and import are the first
([server.md](server.md#export-and-import-from-the-app)).

- A connection to the local socket is the owner on the local device. The listener says
  so (`auth::Peer::Local`); a header changes nothing.
- A connection to the network listener is a network peer (`auth::Peer::Network`), from
  whatever address, loopback included. It and any other connection need a device's
  token. With none, one that does not read as a
  token, or one no device holds (a revoked device's included), the answer is 401
  `unauthenticated` with `WWW-Authenticate: Bearer`. A connection no listener vouched
  for is treated as one from the network: it fails closed.
- Each operation declares what it requires in one place, its `#[utoipa::path]`
  annotation, as its OpenAPI security requirement (owner's choice, 2026-12-08,
  [decision 0030](../decisions/0030-capabilities-declared-as-security-requirements.md)):
  `security(("device" = ["<capability>"]))`, exactly one capability; several of those,
  `security(("device" = ["triage"]), ("device" = ["edit_items"]))`, which are alternatives:
  whoever asks needs one of them, and the handler checks the one that what is asked needs
  (`PATCH /api/items` alone); or `security(())` for an operation anyone may call with no
  credential, such as `server-info`. The
  boundary reads the requirements from the same route list that builds the router and
  the document, so what is enforced is what is documented. An operation that declares
  none of these, or names a capability this build does not know, is refused for everyone with
  `internal` and logged, and a unit test fails naming any such operation registered in
  `api::routes()`.
- A principal whose role lacks the capability gets 403 `forbidden`. Credentials are
  checked before the request's body is read.
- A handler that needs to know who asks takes `auth::Principal` as an argument. A public
  operation has none.

How a slice adds an endpoint: [server.md](server.md#adding-an-endpoint).

## Pairing

Pairing codes are single-use, short-lived, and consumed atomically.

- **Invite (new user):** an admin creates an invite carrying a name and a role, shown as
  a QR code and a link. Opening it in a client creates the user and pairs that device.
- **Add a device (existing user):** a signed-in device shows a QR code and the same
  code as a link; the new device scans or opens it and is paired to the same user.
- The code payload includes every address the server reports, so nothing is typed and
  a device can pair over whichever of them it can reach.
- A client shows what a code carries before using it: the library's name, the user and
  the role, which it asks the server for. Reading a code does not consume it, and
  neither does a server that cannot be reached ([interaction.md](interaction.md#pairing)).
- A code is 128 random bits written as 32 lowercase hex characters (read in either
  case); the server keeps only its BLAKE3 hash, as for tokens. Its link, which the QR
  code holds too, is
  `hoard://pair?to=<base URL, percent-encoded>&to=<another>&code=<code>`, with one `to`
  for each address the [network listener](server.md#listening) reports, in its order,
  Tailscale's first; a full URL leaves room for an `https://` address later. It has no
  `at`, the one address a link carried before, so an app from before refuses it as not
  a Hoard code, and a link with `at` and no `to` is an older library's, which a client
  says needs updating (owner's choice, 2026-12-22, over a link older apps could read;
  [decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md)). A client
  asks every address at once, the link's first eight if it names more, and pairs over the
  one it would [choose](#choosing-an-address).
  Pairing is not [proved](#proving-the-library): the new device has no token yet, and
  a code works once, for a short time. Android opens an app from a link to a self-hosted server
  only through a scheme of the app's own, and any installed app can claim such a
  scheme; that is accepted because a code works once, for a short time, and its maker
  learns which device used it (owner's choice, 2026-12-09;
  [decision 0036](../decisions/0036-pairing-links-use-the-apps-own-scheme.md)).
- An add-a-device code lasts 10 minutes and an invite 24 hours (owner's choice,
  2026-12-09).
- The command-line invite asks the running server over its local socket, as the owner,
  and prints the link (owner's choice, 2026-12-09).
- A code is made only while the network listener is open, since its link carries an
  address: with it closed, or open but with no address to reach it at, the answer is
  409 `not_sharing`.
- **Using a code is one write.** It finds the row by the code's hash, refuses one used
  (410 `code_used`), past its time (410 `code_expired`, from the moment `expires_at` is
  reached) or unknown or withdrawn (404 `not_found`), makes the user (for an invite) and
  the device, and marks the code used with an `UPDATE` that changes the row only while it
  is unused and must change exactly one. Any refusal rolls the whole write back, the
  code included: an invite whose name another user took meanwhile is 409 `name_taken`
  and stays unused, as does a use with an invalid device name (400). Of any number of
  uses at once, one succeeds and the rest are `code_used`. A code that is not 32 hex
  characters is 400 `invalid_request`. The code is looked up by its hash and sent in a
  request body, never in a path.
- An invite works only while its maker can still `administer`: read and use answer 404
  `not_found` for one whose maker has lost the right, and leave it unused, so it works
  again if the maker is made an admin again (owner's choice, 2026-12-09).
- The device that used a code is recorded as text, so its maker still learns its name
  after the device is revoked. The maker learns of a use from the event stream, which
  carries `code_used` (the code's ID and the device's name) to the maker's streams only,
  each reading who holds it again before it is sent, so a device of the maker revoked
  before the hub is told does not get it ([server.md](server.md#events),
  [decision 0038](../decisions/0038-a-used-code-is-announced-on-the-event-stream.md)).
  They ask for a code's state (`waiting`, `used` or `expired`) for its expiry or after
  a `reset` or reconnect, when an event may have been missed; only the maker can, and
  can withdraw an unused code. Designed and not built: every admin sees the invites
  that are waiting and may withdraw one, by `GET /api/invites` and `DELETE
  /api/invites/{id}`, which show no code (owner's choice, 2026-12-30,
  [decision 0208](../decisions/0208-every-admin-sees-the-invites-that-are-waiting.md),
  [server.md](server.md#library-settings)). Rows whose `expires_at` is at least 24 hours in the past
  (`codes::PRUNE_AFTER_MS`, guaranteeing at least 24 hours after both use and expiry)
  are pruned at `Server::open` and on the hourly sweep in `Server::run` (owner's choice,
  2026-12-14, issue #57).
- The two public endpoints, and [`prove`](#proving-the-library), are not rate-limited:
  a code is 128 random bits and a token 256, so guessing is not the risk, and each listener's cap on open connections bounds what a peer can
  hold open (owner's choice, 2026-12-13, with `server-connections`;
  [server.md](server.md#listening)).

## Proving the library

A device keeps addresses that exist on other networks too: `192.168.1.20` is someone
else's machine in another house, perhaps another Hoard. So a device sends its token
over plain HTTP only to an address that proved it is the device's library when it was
last chosen (owner's choice, 2026-12-22, over comparing the library's ID, over no check and over
HTTPS with a pinned certificate;
[decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md)).

- `POST /api/prove` takes no credential: `{"device": <the device's ID>, "challenge":
  "<64 hex>"}`, 32 random bytes the device makes for this one request. The answer is
  `{"library_id", "proof"}`: `proof` is the BLAKE3 keyed hash, as 64 lowercase hex
  characters, of a fixed label followed by the challenge's 32 bytes, keyed by the hash of
  the device's token, which the server keeps and the device can compute from its token.
  The token itself is not sent. The label is the 22 ASCII bytes `hoard library proof v1`
  (`hoard_api::PROOF_LABEL`), and the key is the BLAKE3 hash of the token's 32 bytes, not
  of their written form. For a token of 32 bytes `00` and a challenge of 32 bytes `11`
  the proof is `68bed45737dd0b447e9a3d7ace895eabd45e8e539839c72b6d58203645948f79`. A
  challenge that is not 64 hex characters, in either case, is 400 `invalid_request`.
- The device computes the same and compares in constant time. A match means the
  machine answering holds the hash of this device's token: the address is the
  library's, and the token may be sent there.
- A device the library does not know gets an answer of the same shape, keyed by a
  hash of the device's ID and a secret the server makes when it starts and tells no
  one (`auth::StrangerKeys`), so it matches for no one. The local device, which has no
  token, is answered as an unknown one. The answer for an unknown device is the same
  until the server restarts. Which device IDs exist is not worth more than that.
- **No match, with the device's own `library_id`** says the library no longer knows
  this device: it was removed, and its token's hash with it. The client concludes so
  ("No longer paired") only once every address has answered, refused the connection or run out of time, none was
  held back by the platform, none passed and one said this; no token is sent. The ID is not proved, so a machine that
  lies can make a client say this while it is on that machine's network: the next
  choice, when the network changes or the app starts, begins afresh.
- **No match, with any other answer** (another ID, something that is not Hoard, a
  Hoard too old to have the operation, an error) means the address is not this
  library's here. It is no answer from that address, and never ends anything.
- **A 401 at a plain-HTTP address** is not believed by itself: another machine may have
  answered. An address is chosen again, and if one passes the request is sent once more
  there; a 401 to that is believed. The event stream does the same with any
  other refusal that would end it. A library that removed the device cannot prove
  itself to it any more, which is the case above: no match, with the device's own
  `library_id` (owner's choice, 2026-12-23;
  [decision 0097](../decisions/0097-a-401-is-believed-from-an-address-that-just-proved-itself.md)). A 401 at an `https://` address is believed at
  once.
- An `https://` address needs no proof: the certificate says who answers. It is asked
  `server-info`, and passes when that gives the library's ID (any answer, for a library kept from before
  there were IDs).
- The operation takes no credential and costs one read and one hash; the
  [cap on connections](server.md#listening) bounds it, as it does the code operations.
- What bounds the token's exposure: a request made after the device moved to another
  network and before an address is chosen again, by the core or by a player that was
  given the address ([core.md](core.md#addresses)), carries the token to whatever
  answers at the old address there. A machine that gets it so can use it only if it
  can also reach the library.
- What a proof does not do: it encrypts nothing. Someone on the same network can read
  the token from the requests that follow, or pass the challenge on to the library and
  read the token after. That is the local network
  [decision 0034](../decisions/0034-the-listener-binds-every-interface.md) accepted.

### Choosing an address

A client asks every address it has for a library the same small request at once: the
proof for a paired library, `server-info` when looking at a code. Each has a 3-second
limit. From the first that passes, the client waits up to 1 second for any listed
before it, then uses the earliest-listed that passed, so the Tailscale address is used
whenever it answers about as fast as the local one. When none passes there is no
answer (owner's choice, 2026-12-22, over trying one after another). A client chooses
again when it starts, when a request cannot connect or runs out of time, and when the
platform says the network changed. It reads the library's current addresses
(`addresses`, in `GET /api/me`) each time it connects, and keeps them, in the library's
order, followed by those it had that the library did not name, eight at most, the
longest unnamed dropped first, but never the one in use, which then takes the last place: a library whose Tailscale is down for a moment does not
make its devices forget that address, and an address that is no longer the library's
costs nothing, since all are asked at once and none gets the token unproved
([core.md](core.md#addresses)).

## Local trust and bootstrap

- A desktop app on the server's own machine connects over a local socket and is
  trusted as the library's [owner](#the-owner) (an admin) on the local device, without
  pairing.
  The trust rests on the operating system: the socket is created readable and writable
  by the server's own user only, before it accepts a connection
  ([server.md](server.md#listening)), so only that user's processes can connect. On
  Windows the endpoint is a named pipe, whose access list names that user alone and which
  refuses other machines, and a client checks whose pipe it reached
  ([windows.md](windows.md#the-local-pipe)).
- A standalone server's first admin is created by an invite generated on its command
  line, which needs the network listener open, so a server started with `--local-only`
  has an admin open it first. There is no unauthenticated bootstrap endpoint.
- Recovery when every device is lost is the same: an invite from the command line, or
  from a desktop app on the server's own machine.

## Sensitive items

Two switches, both must be on:

1. An admin grants a user the right to see sensitive items (`sensitive_granted`, through
   `PATCH /api/users/{id}`). The library's owner holds it from the start: migration
   `0022-owner-sees-sensitive` grants it once, to the owner of a new library and of one
   that already existed. It is a grant like any other after that, and an admin may
   withdraw it (owner's choice, 2026-12-28,
   [decision 0118](../decisions/0118-the-librarys-owner-is-granted-sensitive-items-from-the-start.md)).
2. That user turns them on for a particular device (`shows_sensitive`, through
   `PATCH /api/me/device`, from that device). Off by default, the owner's local device
   included.

`Principal::sees_sensitive` is both together, and `GET /api/me` reports it. The filter
is applied by the server to every response, including media bytes and thumbnails: a
sensitive item's files and thumbnails are `not_found` for a request that does not
see sensitive items, as is a trashed item's for one without `triage`.

Sensitive is a viewing preference, not a security boundary: it keeps out of sight what
someone may not want to see, such as NSFW items (owner's choice, 2026-12-11, issues #78
and #83, [decision 0062](../decisions/0062-sensitive-is-a-viewing-preference.md)). The filter never shows a hidden item, its count or its fields, but small
channels that only say some hidden item exists are accepted:

- In a regular collection's own order, `sort_value` is the item's position, so the
  numbers of two visible neighbours can differ by more than the usual gap where a hidden
  item sits between them. The grid itself shows no gap.
- Moving the last item a caller sees to the end writes, and is announced, only when a
  hidden item sits after it.
- `PATCH /api/fields/{id}` answers `in_use` for values held by hidden or trashed items:
  changing a field is an admin's operation.
- Adding a file that only a hidden item holds answers `hidden`, naming no item and
  applying nothing ([server.md](server.md#the-commit),
  [decision 0044](../decisions/0044-a-file-held-by-a-hidden-item-is-reported-held.md)).
- `GET /api/items/processing`, an admin's, counts the hidden items being processed.
- Tag suggestions break ties by how many items carry each tag, unfiltered, so a hidden
  item can move their order ([server.md](server.md#tags)).
- `GET /api/tags/{id}` answers `in_use`, which counts trashed, processing and hidden items
  for whoever may view (owner's choice, 2026-12-31), and the `tags_in_use` refusal of
  `POST /api/tags/delete`, an admin's operation, answers `more` for the same items
  ([server.md](server.md#managing-tags)).
- A range of the Trash tells an admin who does not see sensitive items that it holds
  one, as `unseen` ([server.md](server.md#grids),
  [decision 0117](../decisions/0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md)).

## The API

Lists of users and devices are returned whole, not paginated: they are bounded by the
number of people (owner's choice, 2026-12-08). Times are integer milliseconds since the
epoch ([server.md](server.md#http-api)). The table lists the operations whose rules
matter here; [server.md](server.md#http-api) has the rest.

| Operation | Requires | Does |
|---|---|---|
| `GET /api/me` | `own_account` | The user, this device, the role's capabilities and `sees_sensitive`, so that a client leaves out what the user may not do; and `addresses`, where the network listener can be reached now, as `GET /api/sharing` gives them, empty over the local socket while it is closed, so that a device [keeps them current](#choosing-an-address) |
| `PATCH /api/me/device` | `own_account` | Renames this device; turns sensitive items on or off for it |
| `GET /api/devices` | `own_account` | The user's own devices, the local one first |
| `DELETE /api/devices/{id}` | `own_account` | Revokes one of the user's own devices, this one included; another user's is `not_found` |
| `GET /api/users` | `administer` | Every user, the owner first |
| `PATCH /api/users/{id}` | `administer` | Renames a user, changes their role, grants or withdraws sensitive items; all or nothing |
| `DELETE /api/users/{id}` | `administer` | Removes a user and their devices |
| `GET /api/users/{id}/devices` | `administer` | A user's devices |
| `DELETE /api/users/{id}/devices/{device}` | `administer` | Revokes any user's device |
| `PATCH /api/library`, `GET /api/invites`, `DELETE /api/invites/{id}`, `/api/problems` | `administer` | Designed, not built: renaming the library, the invites that are waiting, and the jobs that failed ([server.md](server.md#library-settings)) |
| `GET /api/sharing` | `administer` | Whether the [network listener](#network) is open, and the addresses it can be reached at, Tailscale's first |
| `PUT /api/sharing` | `administer` | Opens or closes the network listener (`{"on": true}`); `port_in_use` when another program has its port. Answered over the listener it closes too |
| `POST /api/invites` | `administer` | `{"name", "role"}`: makes an invite for a new user and answers `{id, code, link, expires_at}`, the only time the code is shown. `name_taken`, `not_sharing` |
| `POST /api/me/codes` | `own_account` | Makes an add-a-device code for the asking user, in the same shape. `not_sharing` |
| `POST /api/prove` | none | `{"device", "challenge"}`: answers `{library_id, proof}`, by which a device knows [the library](#proving-the-library) before it sends its token. An unknown device gets an answer that matches for no one |
| `POST /api/codes/read` | none | `{"code"}`: what the code carries (`kind`, `library_name`, `user_name`, `role`, `expires_at`), without using it. `not_found`, `code_used`, `code_expired` |
| `POST /api/codes/use` | none | `{"code", "device_name"}`: uses the code once and answers `{token, user, device, library_name}`; the same refusals, and `name_taken` for an invite |
| `GET /api/codes/{id}` | `own_account` | The state of a code the user made: kind, `expires_at`, `state`, and when it was used and by which device's name. Another user's code is `not_found` |
| `DELETE /api/codes/{id}` | `own_account` | Withdraws an unused code the user made; a used one is `code_used` |
| `OPTIONS /api/uploads` | none | The tus version and extensions the server speaks: 204 with `Tus-Resumable`, `Tus-Version`, `Tus-Extension` |
| `POST /api/uploads` | `edit_items` | tus creation: `Upload-Length`, optional `Upload-Metadata`; 201 with `Location` and `Upload-Expires`. `upload_too_large` |
| `HEAD /api/uploads/{id}` | `edit_items` | The upload's `Upload-Offset`, `Upload-Length`, `Upload-Metadata`, `Upload-Expires`. Another user's is `not_found`; `upload_expired` |
| `PATCH /api/uploads/{id}` | `edit_items` | Appends the body at `Upload-Offset`; 204. `offset_mismatch`, `unsupported_media_type`, `upload_expired` |
| `DELETE /api/uploads/{id}` | `edit_items` | tus termination: removes the upload and its bytes; 204 |
| `GET /api/items/{id}/files/{blob}` | `view` | One of the item's files, byte for byte, with single-range requests; `HEAD` too ([server.md](server.md#media)) |
| `GET /api/items/{id}/files/{blob}/thumbnails/{size}` | `view` | The thumbnail made from the file, `image/avif`, `size` 256 or 512; `not_found` for an item that has none, and for a processing item until it is made |
| `GET /api/items/{id}/pages/{page}` | `view` | What became of a page: `{"state"}`, `pending` or `joined`; 410 with `not_media` or `not_convertible` for one refused in the last 30 days; `not_found` for an item the caller may not see ([server.md](server.md#pages)) |
| `POST /api/items/{id}/pages` | `edit_items` | Adds finished uploads of the caller's to an item as pages, each pending until it is ready; 201 with `{pages}`, their IDs. Needs `reshape` as well. `invalid_request` for an item in the Trash, `too_many_pages`, `upload_expired`, `upload_incomplete` ([server.md](server.md#pages)) |
| `GET /api/tags?text=` | `view` | The tags anywhere in the tree with a name or alias that matches the text ([server.md](server.md#managing-tags)) |
| `PATCH /api/tags` | `manage_tags` | Moves several tags under a parent, or puts them back where they were |
| `POST /api/tags/merge` | `manage_tags` | Merges tags into another, over every item that carries one, those the caller does not see included ([server.md](server.md#managing-tags)) |
| `POST /api/tags/delete` | `manage_tags` | Deletes several tags, with `if_unused` only when none is in use (`tags_in_use`) |
| `PATCH /api/collections` | `arrange_collections` | Moves several collections into a parent, or puts them back where they were ([server.md](server.md#several-collections-at-once)). Every collection is seen by whoever may view them |
| `POST /api/collections/delete` | `arrange_collections` | Deletes several collections with everything beneath them; their items stay |
| `POST /api/items` | `edit_items` | Commits finished uploads of the caller's, with tags and collections, into an item in the Inbox (201 `added`), or onto the item that holds the file already (200 `existing`, `restored`, or `hidden` naming none) ([server.md](server.md#the-commit)). A tag name no tag has needs `create_tags_and_collections` as well. `upload_expired`, `upload_incomplete` |
| `POST`, `GET /api/fetches`, `DELETE /api/fetches/{id}` | `edit_items` | Designed, not built: has the library fetch one file from an address, lists the caller's fetches, stops or forgets one. A private address is fetched only for someone who may `administer`, loopback for nobody ([server.md](server.md#fetching-from-an-address)) |
| `/api/export`, `/api/export/estimate`, `/api/import`, `/api/import/look` | `administer`, over the local socket alone | Designed, not built: export the library to a folder and import an export into an empty library ([server.md](server.md#export-and-import-from-the-app)) |
| `PATCH /api/items` | `triage` or `edit_items` | Changes one thing for every item of a selection in one write; 200 with `{count, changed}`. `inbox`, `sensitive` and `trashed` need `triage`; `add_tag`, `remove_tag`, `field`, `restore`, `file`, `unfile` and `refile` need `edit_items`, and a tag name no tag has `create_tags_and_collections` as well. Everything in the Trash needs `triage` whatever is changed. An item the caller does not see, a trashed one without `triage` included, is passed over, and nothing in the answer says so. `result_changed` ([server.md](server.md#many-items-at-once)) |
| `POST /api/items/summary` | `view` | What the items of a selection the caller sees have in common: their count, the tags all of them carry, and each field's value where they agree. The Trash needs `triage`, as above. `result_changed` ([server.md](server.md#many-items-at-once)) |
| `GET /api/items/processing` | `empty_trash` | The number of items still processing, in every place and whoever may see them: `{count}`, nothing else ([server.md](server.md#items)) |
| `DELETE /api/items/{id}` | `empty_trash` | Deletes for good one item that is in the Trash, and the files nothing else refers to; 204. `not_trashed` for an item that is not in it ([server.md](server.md#trash)) |
| `POST /api/trash/delete` | `empty_trash` | Enqueues the `purge` job that deletes for good a selection of the Trash, as far as the caller sees it, and the files nothing else refers to; 202 with `{job}` ([server.md](server.md#trash)) |
| `POST /api/trash/empty` | `empty_trash` | Enqueues the `purge` job that deletes for good every item trashed up to now, and the files nothing else refers to; 202 with `{job}` ([server.md](server.md#trash)) |

`read` and `use` take no credential, since the new device has none; nor do `prove`,
which comes before the token, and `OPTIONS /api/uploads`. Every request under `/api/uploads` but OPTIONS carries `Tus-Resumable:
1.0.0` ([server.md](server.md#uploads)).

## Network

- Clients reach the server over Tailscale or on its local network. A client knows
  nothing of Tailscale: it has a list of addresses and prefers them in the order the
  server gave. Any tunnel, or HTTPS in front, works the same once its address is in the
  list, which today only Tailscale's and the main network's are (issue #51). A public
  domain is a possible later deployment.
- The server speaks plain HTTP and relies on the overlay for encryption. Clients accept
  HTTP or HTTPS. Putting HTTPS in front is supported, not required.
- The bundled desktop server accepts only local connections until the user turns on
  sharing in "Share With Other Devices", which opens the listener and reveals pairing
  ([interaction.md](interaction.md#sharing-and-adding-a-device)). Until then
  no TCP listener exists. The host's firewall is not relied on: on the owner's Bazzite
  the default zone admits high ports on every interface, the tailnet's included
  ([gnome.md](gnome.md#observed-on-the-owners-desktop)). The listener binds every
  IPv4 interface, and a code carries every address it reports, the Tailscale one before
  a local-network one ([server.md](server.md#listening)). A standalone server listens from the start.
- When a server is reached at an address on the local network, nothing encrypts the
  plain HTTP: the token crosses that network in the clear, only when no address listed
  before it passed in time
  ([choosing an address](#choosing-an-address)), and only after the library [proved
  itself](#proving-the-library)
  there. Android asks for the local-network permission before the app can
  reach such an address; a refusal looks like a timeout
  ([decision 0013](../decisions/0013-local-network-permission-when-needed.md),
  [android.md](android.md#network)).
- A client keeps a list of paired servers with one active. On the desktop, the bundled
  library is the first entry.

## Passkeys, later

Passkeys arrive with the web client, as its sign-in. The ceremony will always run in a
real browser against the server's own HTTPS hostname; native apps keep using paired
device tokens. Reasons and research: [decision 0001](../decisions/0001-pairing-before-passkeys.md).
