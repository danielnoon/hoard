# 0080: A pairing code carries every address, and a library proves itself before it gets a token

- Date: 2026-12-22
- Status: Accepted

## Context

A pairing code carried one address, Tailscale's when the server had one
([decision 0034](0034-the-listener-binds-every-interface.md)), and a device kept that
one address. On 2026-12-22 the owner's phone, on the server's own network with
Tailscale off, could not pair: the look waited out the 10-second connect limit and
ended as no answer (issue #298). The server answered the phone at both addresses; only
the code's single address stood in the way. By the same design, not tried, a library
paired at a Tailscale address stops answering whenever Tailscale is off.

A device that keeps a local address such as `192.168.1.20` tries it on whatever network
it is on. Another Hoard at the same address, at a friend's house, would be sent this
device's token and refuse it, and the app would say its own library had unpaired it.

## Decision

The owner chose, on 2026-12-22, over keeping one address and explaining it on the No
answer page:

- **A code carries every address the server reports**, in the server's order,
  Tailscale's first. A device keeps them all, and each time it connects adds the
  library's current ones ahead of those it had.
- **All at once, the first listed preferred.** A client asks every address the same
  small request at once, with a 3-second limit. The earliest-listed address that
  answered within 1 second of the first answer is used. Over trying them one by one.
- **The library proves itself before it gets the token.** At a plain-HTTP address,
  Tailscale's included, that request is a challenge: the library answers a random
  number with a BLAKE3 hash keyed by the hash of the device's token, which only the
  two can compute. The token is sent only to an address that passed. Over comparing the
  library's ID, which was recommended as enough for the friend's Hoard and costs
  nothing; over no check; and over HTTPS with a certificate pinned by the code, the
  usual practice, which is a far larger change.
- **Android's prompt only when nothing else answers.** The addresses that need no
  permission are asked first; the prompt for the local network comes when none of
  them answered. Over prompting for any code that holds a local address. This sets
  when the prompt of [decision 0013](0013-local-network-permission-when-needed.md)
  comes; a local address is not tried without the permission, where 0013 tried it and
  checked after.
- **A new link, and pairing again.** The link names its addresses with `to`, and has
  no `at`, so an older app refuses it. A device paired before keeps its one address
  until it is paired again. Over a link older apps could read and devices that learn
  the other addresses by themselves, which was recommended.

Decision 0034 stands for what the listener binds, and for what it accepts on the local
network. Its one address per code is replaced by this record.

## Consequences

- A phone at home without Tailscale pairs, and a paired library opens at home and away.
  A client knows nothing of Tailscale: it prefers addresses in the order given.
- The proof says who answers and encrypts nothing. Someone on the home network can
  still read the token off the wire, or pass the challenge along and read it after;
  0034 accepted that. Pairing itself is not proved: a code works once, for a short time.
- A device the library removed cannot be given a proof, since its token's hash is gone.
  The answer carries the library's ID, so a client tells "no longer paired" from
  "another machine at this address"; the ID is not proved, and the token is not sent
  either way.
- The core needs BLAKE3, which the server already has, and a way for the platform to
  say the network changed, so that an address is chosen again promptly. Until it is,
  a request can carry the token to another machine at the old address; that machine
  can use it only if it can also reach the library.
- A new app refuses an older library's link, and cannot use a library that does not
  prove. An older app paired already works with a new server as before.
- The server still reports only its Tailscale address and its main one. Another
  tunnel's address, or an `https://` name, reaches a code only with issue #51.
