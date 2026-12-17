# 0076: An item's source is any text, a link when it is a web address

- Date: 2026-12-16
- Status: Accepted

## Context

The built-in fields, chosen on 2026-12-09, had a "source URL", and the server takes for
it only an absolute URL: a scheme, a colon and more, with no whitespace
([data-model.md](../design/data-model.md#fields)). Nothing edited it until the design
of the GNOME details pane while it is edited
([decision 0075](0075-the-gnome-details-pane-while-it-is-edited.md)), whose first
version marked "example.org/red-panda" as not valid for want of its scheme.

Approving that design on 2026-12-16, the owner asked for less rigid input: "maybe for
urls, we can do some things to try to make what's input work. some people might not
use a url as the source, such as scanned artwork".

## Decision

The owner decided on 2026-12-16.

- **A source was an absolute URL; it is any text now**, because where an item came
  from is not always on the web: a scan, a sketchbook, a book. It is saved as it is
  typed.
- **A source that is a web address is a link** in both apps, also when its scheme was
  left off: "example.org/red-panda" opens as `https://example.org/red-panda`. The core
  says which values are links, so both apps agree
  ([core.md](../design/core.md#editing-an-item)).
- **A custom field of the URL type stays a web address,** and is forgiving: typed with
  its scheme left off, it is saved with `https://` before it. The owner chose this over
  forgiving addresses alone, with the source still a URL, and over leaving a web
  address to be typed whole.

## Consequences

- The server changes, where [decision 0066](0066-gnome-details-are-edited-in-m2.md)
  had the editing built on it unchanged: `source` is set by a string, as `artist` is,
  and the item's `source_url`, in the API and the database, becomes `source`. The
  slice `source-text` does it, in a track of its own that `gnome-editing` waits for.
- Searching a source is unchanged: `source:` already compares text
  ([search-and-viewing.md](../design/search-and-viewing.md)).
- A source that only looks like an address, "j.smith" for one, gets a link button that
  leads nowhere. Nothing is rewritten, so the text stays as it was typed.
- A source no longer says by its type that it can be opened: a client that wants to
  open one asks the core, or applies the same rule.
