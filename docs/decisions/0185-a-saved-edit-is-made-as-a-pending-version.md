# 0185: A saved edit is made as a pending version

- Date: 2026-12-28
- Status: Accepted

## Context

The design first had the library make an edited version within the request that asked
for it. The independent review held that against the measurements in server.md: the
AVIF of a 12 megapixel photograph takes about 12 seconds to write, of 24 megapixels
20, of 45 megapixels 63, and the core gives every request 30.

## Decision

The owner chose the recommended option on 2026-12-28: Save is answered at once, the
edit is a pending version that a job makes, as a version added from a file is
([0177](0177-adding-a-version-asks-whether-it-becomes-the-default.md)), and it joins as
the default when ready. The editor closes on the picture as it was, which says the
edit is being saved; the message with Undo comes when the edit has joined.

Over waiting in the editor under a limit of three minutes for that one request.

## Consequences

- An edit survives a closed window and has no limit of time.
- Between Save and the new default there is a state the viewer shows, and the page
  takes no other edit meanwhile.
- The request carries a key, so that a Save sent again after no answer makes the edit
  once.
- The server gains a kind of job.
