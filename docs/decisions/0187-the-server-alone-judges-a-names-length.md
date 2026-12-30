# 0187: The server alone judges the length of a tag's or a collection's name

- Date: 2026-12-28
- Status: Accepted

## Context

The core checked the names of tags and collections by the server's rules before sending anything, so that a wrong name was answered at once. It counted the characters as typed. The server counts them after normalising to NFC and dropping invisible characters, so the core refused some names the library would have kept (#282).

Counting alike means the server's normalisation in the core: `icu_normalizer` as a new dependency of `hoard-core`, or a crate of name rules shared by both.

## Decision

Neither (owner, 2026-12-28). The core drops its own check of the length, sends the name and shows the server's refusal. It keeps the checks that need no normalisation: empty, control characters and, for a collection, `/`. Suggestions ask for a long text too, and a refusal means no suggestion.

## Consequences

- The rules for a name's length live in one place, and the server may change them without the core.
- A name too long costs a request before it is refused, and cannot be refused without a connection.
- The server answers the same 400 for a collection's refused name and for its refused parent. The core tells them apart by the name's length as sent, which is wrong for a few names (#413).
- A web address's length is still checked in the core: it is counted as sent.
