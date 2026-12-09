# Users, devices and access

The aim is the least machinery that is still safe for a handful of trusted people.
There are no passwords and, in v1, no sign-in screen.

## Users and roles

A user is a person with one of three roles. Roles are bundles of capabilities;
operations check capabilities, never role names.

| Capability | Viewer | Editor | Admin |
|---|---|---|---|
| Browse, search, view, play slideshows | yes | yes | yes |
| Add items; tag; file into collections; edit fields | | yes | yes |
| Create tags and collections | | yes | yes |
| Mark triaged; mark sensitive; move to Trash; restore | | yes | yes |
| Combine and split items; rotate and crop | | yes | yes |
| Rename, move, merge or delete tags | | | yes |
| Define custom fields | | | yes |
| Empty the Trash | | | yes |
| Export and import | | | yes |
| Manage users, invites and devices; server settings | | | yes |

Every user can list and revoke their own devices and add a device for themselves.

## Devices and tokens

A **device** is one paired client installation. It belongs to a user and holds a random
token, stored hashed on the server and sent as a bearer credential. Tokens do not expire;
they are revoked. The server records when each device was last seen. Admins can list and
revoke any device.

## Pairing

Pairing codes are single-use, short-lived, and consumed atomically.

- **Invite (new user):** an admin creates an invite carrying a name and a role, shown as
  a QR code and a link. Opening it in a client creates the user and pairs that device.
- **Add a device (existing user):** a signed-in device shows a QR code and the same
  code as a link; the new device scans or opens it and is paired to the same user.
- The code payload includes the server's address, so nothing is typed.
- A client shows what a code carries before using it: the library's name, the user and
  the role, which it asks the server for. Reading a code does not consume it, and
  neither does a server that cannot be reached ([interaction.md](interaction.md#pairing)).

## Local trust and bootstrap

- The desktop app on the server's own machine connects over a local socket and is
  trusted as the library's owner (an admin) without pairing.
  The trust rests on the operating system: the socket is created readable and writable
  by the server's own user only, before it accepts a connection
  ([server.md](server.md#listening)), so only that user's processes can connect.
- A standalone server's first admin is created by an invite generated on its command
  line. There is no unauthenticated bootstrap endpoint.
- Recovery when every device is lost is the same: an invite from the command line, or
  from the desktop app on the server's own machine.

## Sensitive items

Two switches, both must be on:

1. An admin grants a user the right to see sensitive items.
2. That user turns them on for a particular device. Off by default.

The filter is applied by the server to every response, including media bytes and
thumbnails.

## Network

- Clients reach the server over Tailscale today. A public domain is a possible later
  deployment.
- The server speaks plain HTTP and relies on the overlay for encryption. Clients accept
  HTTP or HTTPS. Putting HTTPS in front is supported, not required.
- The bundled desktop server accepts only local connections until the user turns on
  sharing in "Share With Other Devices", which opens the listener and reveals pairing
  ([interaction.md](interaction.md#sharing-and-adding-a-device)). Until then
  no TCP listener exists. The host's firewall is not relied on: on the owner's Bazzite
  the default zone admits high ports on every interface, the tailnet's included
  ([gnome.md](gnome.md#observed-on-the-owners-desktop)). Which interfaces the listener
  binds is [open](server.md#listening).
- When a server is reached at an address on the local network, nothing encrypts the
  plain HTTP, and Android asks for the local-network permission before the app can
  reach it; a refusal looks like a timeout
  ([decision 0013](../decisions/0013-local-network-permission-when-needed.md),
  [android.md](android.md#network)).
- A client keeps a list of paired servers with one active. On the desktop, the bundled
  library is the first entry.

## Passkeys, later

Passkeys arrive with the web client, as its sign-in. The ceremony will always run in a
real browser against the server's own HTTPS hostname; native apps keep using paired
device tokens. Reasons and research: [decision 0001](../decisions/0001-pairing-before-passkeys.md).
