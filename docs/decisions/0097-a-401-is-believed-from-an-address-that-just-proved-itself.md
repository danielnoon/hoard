# 0097: A 401 is believed only from an address that has just proved itself

- Date: 2026-12-23
- Status: Accepted

## Context

[Decision 0080](0080-a-pairing-code-carries-every-address.md) has a library prove itself
with the hash of the device's token, so that another machine at an address the device
keeps gets no token. The design drawn from it also said that a 401 at a plain-HTTP
address means the device was removed once the address proves itself again.

That cannot happen. A library that removed a device has deleted its token's hash with it,
so it can no longer give that device a proof. Read as written, a removed device would
never be told.

## Decision

A 401 at a plain-HTTP address is not believed by itself (owner, 2026-12-23). The device
chooses an address again:

- One passes: the request is sent once more there, and a 401 to that is believed.
- None passes, none was held back, and one gives the library's own ID with a proof that
  does not match: the device was removed.
- Anything else is no answer, and is tried again.

A 401 at an `https://` address is believed at once, since the certificate says who
answers. Over believing any 401, which would let whatever answers at an old address on
another network end the pairing on screen.

## Consequences

- A removed device learns it one round of asking later than before, up to 3 seconds.
- The library's ID is not a secret, so a machine that repeats it can still make a device
  say "No longer paired" while it is on that machine's network. It gets no token, and the
  next change of network or start chooses afresh.
