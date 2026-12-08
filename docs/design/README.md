# Hoard design

These documents describe what Hoard is intended to be **now**. They carry no history:
when a decision changes, the affected document is edited to the new state and the change
is recorded in [`../decisions/`](../decisions/README.md).

Read only the area you are working on.

| Read this | When the work touches |
|---|---|
| [overview.md](overview.md) | Scope, what is in or out of v1, the glossary of domain words |
| [data-model.md](data-model.md) | Items, files, tags, collections, fields, Inbox, Trash, sensitivity |
| [search-and-viewing.md](search-and-viewing.md) | The query language, browse views, selection, viewers, slideshows |
| [server.md](server.md) | Storage, database, jobs, the HTTP API, uploads, ingest, export, import |
| [auth.md](auth.md) | Users, devices, pairing, roles, network exposure |
| [core.md](core.md) | The shared Rust core, bindings, platform seams, the strings catalog |
| [gnome.md](gnome.md) | The GNOME app, Flatpak packaging, the bundled server's lifetime |
| [android.md](android.md) | The Android app |
| [dependencies.md](dependencies.md) | Which library fills which slot, why, and what was ruled out |
| [tooling.md](tooling.md) | The build environment, `cargo xtask check`, CI, branch protection, how pull requests merge |

## Level of detail

Each document fixes the decisions and the shape. Detailed design (exact schemas, endpoint
lists, grammar productions) is written by the slice that builds the thing and lands in
the same document. Sections marked **Proposed** are a starting point the owner has not
confirmed; sections marked **Open** have no answer yet.

**Screens and interaction are the exception.** Navigation, screens and flows are
designed in design slices, whose output is a written interaction model with rendered
mockups of the key screens, approved by the owner
([decision 0016](../decisions/0016-app-design-before-app-code.md)). The design slices
are on the [roadmap](../ROADMAP.md#m1-server-and-core). A slice that would write a
view-model or app code with no approved design behind it stops and says so.

## Open questions

Resolve each in the slice named, by asking the owner. The first row is resolved by the
design slices and by no other slice.

| Question | Where it blocks |
|---|---|
| The interaction model both apps share; each app's screens and flows; the format of mockups and where they are kept | The core's view-models, and every M2 slice of each app ([decision 0016](../decisions/0016-app-design-before-app-code.md)) |
| Strings catalog file format | First slice that shows UI text ([core.md](core.md#strings)) |
| Short video preview format | Ingest pipeline ([server.md](server.md#derivatives)) |
| Exact built-in field list and custom field types | Data model slice ([data-model.md](data-model.md#fields)) |
| Query language keys and sort syntax | Query slice ([search-and-viewing.md](search-and-viewing.md#query-language)) |
| Add-by-URL fetch limits (size, private addresses) | URL ingest slice ([server.md](server.md#ingest)) |
| How a re-added file that matches a trashed item behaves | Ingest pipeline ([data-model.md](data-model.md#duplicates)) |
| Keeping the Flatpak SDK's Rust compatible with the pinned toolchain | GNOME packaging slice ([tooling.md](tooling.md#build-environment)) |
| R8 keep rules for JNA and the generated bindings; a run on a 16 KB system; which ABIs ship; release signing; MagicDNS names | First Android release build ([android.md](android.md#open)) |
| The HTTP trait's timeouts, redirects and retries; how a streamed response ends | Core HTTP trait slice ([core.md](core.md#not-settled-by-the-spike)) |
| Who owns a grid's selection; how a large selection is named for a bulk operation; how the grid and selection follow a result that changes | Selection and bulk operations ([gnome.md](gnome.md#grid)) |
