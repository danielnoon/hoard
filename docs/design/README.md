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
| [core.md](core.md) | The shared Rust core, bindings, platform seams |
| [strings.md](strings.md) | The strings catalog, the files generated from it, editing copy |
| [gnome.md](gnome.md) | The GNOME app: Flatpak packaging, the bundled server's lifetime, the grid, images and playback, what was measured on the owner's desktop |
| [android.md](android.md) | The Android app: building the core into it, 16 KB pages, the HTTP trait in Kotlin, network permissions, what was observed on the owner's phone |
| [dependencies.md](dependencies.md) | Which library fills which slot, why, and what was ruled out |
| [tooling.md](tooling.md) | The build environment, what a development session runs into, `cargo xtask check`, CI, branch protection, how pull requests merge |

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

Resolve each in the slice named, by asking the owner. Slices of M1 are named as the
[roadmap](../ROADMAP.md#m1-server-and-core) names them. The first row is resolved by the
design slices and by no other slice.

| Question | Where it blocks |
|---|---|
| The interaction model both apps share; each app's screens and flows; the format of mockups and where they are kept | The core's view-models, and every M2 slice of each app ([decision 0016](../decisions/0016-app-design-before-app-code.md)) |
| Whether the Inbox and the Trash are flat views; how folder tiles sit among a grid's positions and its total count | `design-interaction-model`, then `items-api` ([search-and-viewing.md](search-and-viewing.md#browsing)) |
| The page-and-version structure, to be confirmed; the exact built-in field list | `item-model` ([data-model.md](data-model.md#items-and-their-files), [fields](data-model.md#fields)) |
| Custom field types | `custom-fields` ([data-model.md](data-model.md#fields)) |
| What merging two tags does; whether tag operations are kept once applied | `tags` ([data-model.md](data-model.md#tags)) |
| How a re-added file that matches a trashed item behaves; whether a match on an attachment counts; what the uploader sees when the match is a sensitive item | `ingest-commit` ([data-model.md](data-model.md#duplicates)) |
| Short video preview format | `derivatives` ([server.md](server.md#derivatives)) |
| Query language syntax and how sorting is given | `query-parser` ([search-and-viewing.md](search-and-viewing.md#query-language)) |
| Query keys, named consistently with the fields | `search-execution` ([search-and-viewing.md](search-and-viewing.md#query-language)) |
| Which interfaces the listener binds when sharing; how a standalone server is told to listen | `pairing` ([server.md](server.md#listening), issue #7) |
| The HTTP trait's timeouts, redirects and retries; how a streamed response ends; a listener method that throws; a core task that panics | `core-http-trait` ([core.md](core.md#not-settled-by-the-spike), issue #15) |
| Add-by-URL fetch limits (size, private addresses) | URL ingest, M3 ([server.md](server.md#ingest)) |
| Keeping the Flatpak SDK's Rust compatible with the pinned toolchain; whether the CI image is pinned by digest | GNOME packaging, M2 ([tooling.md](tooling.md#flatpak), [dependencies.md](dependencies.md#tooling)) |
| R8 keep rules for JNA and the generated bindings; a run on a 16 KB system; which ABIs ship; release signing; MagicDNS names | First Android release build, M2 ([android.md](android.md#open), issues #12 and #13) |
| The rule for "is this address local", and the network cases the spike did not observe | Android pairing, M2 ([android.md](android.md#network), issue #14) |
| Who owns a grid's selection; how a large selection is named for a bulk operation; how the grid and selection follow a result that changes | Selection and bulk operations, M3 ([gnome.md](gnome.md#grid)) |
| Other languages: a file per locale, plural rules, how a translator works | Not scheduled ([strings.md](strings.md#open), issue #22) |
