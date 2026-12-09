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
| [interaction.md](interaction.md) | Any screen of either app: the areas and the ways between them, M2's flows in detail, what each screen needs from the core. Its pictures and how to draw more: [mockups/](mockups/README.md) |
| [server.md](server.md) | Storage, database, jobs, the HTTP API, uploads, ingest, export, import |
| [auth.md](auth.md) | Users, devices, pairing, roles, network exposure |
| [core.md](core.md) | The shared Rust core, bindings, platform seams |
| [strings.md](strings.md) | The strings catalog, the files generated from it, editing copy |
| [gnome-screens.md](gnome-screens.md) | Any screen of the GNOME app: the widget of each part, the layout from 360 px to an ultrawide monitor, keys, states, icons and starting copy, for everything M2 builds |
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
([decision 0016](../decisions/0016-app-design-before-app-code.md)). The model both apps
share is [interaction.md](interaction.md), approved on 2026-12-08; the GNOME app's
screens are [gnome-screens.md](gnome-screens.md), approved on APPROVAL-DATE; the mockups' format
is [decision 0023](../decisions/0023-mockups-are-html-rendered-to-png.md). A platform adapter
that draws no screen is not held by that gate
([decision 0019](../decisions/0019-adapters-without-a-screen-are-not-gated.md)). The
design slices
are on the [roadmap](../ROADMAP.md#m1-server-and-core). A slice that would write a
view-model or app code with no approved design behind it stops and says so.

## Open questions

Resolve each in the slice named, by asking the owner. Slices of M1 are named as the
[roadmap](../ROADMAP.md#m1-server-and-core) names them. The first row is resolved by the
design slices and by no other slice.

| Question | Where it blocks |
|---|---|
| The Android app's M2 screens and flows at the level a slice builds from: widgets, exact layout, wide windows | `design-android`, and through it every M2 slice of the Android app ([interaction.md](interaction.md), [decision 0016](../decisions/0016-app-design-before-app-code.md)) |
| What the GNOME screens leave to be found with the real widgets, and the grid measurements of issue #18 | The M2 slice that builds each screen ([gnome-screens.md](gnome-screens.md#left-to-the-slices-that-build-it)) |
| The form of a pairing link that Android can hand to the app, and how a code is read before it is used | `pairing` ([interaction.md](interaction.md#what-this-asks-of-other-slices), [auth.md](auth.md#pairing)) |
| How folder tiles sit among a grid's positions and its total count; how a grid that is reloaded, or read after the library changed, keeps what is on screen in place | `items-api`, which sets the shape of a grid's response ([search-and-viewing.md](search-and-viewing.md#browsing), [interaction.md](interaction.md#what-this-asks-of-other-slices)) |
| The page-and-version structure, to be confirmed; the exact built-in field list | `item-model` ([data-model.md](data-model.md#items-and-their-files), [fields](data-model.md#fields)) |
| Custom field types | `custom-fields` ([data-model.md](data-model.md#fields)) |
| What merging two tags does; whether tag operations are kept once applied | `tags` ([data-model.md](data-model.md#tags)) |
| How a re-added file that matches a trashed item behaves; whether a match on an attachment counts; what the uploader sees when the match is a sensitive item | `ingest-commit` ([data-model.md](data-model.md#duplicates)) |
| Short video preview format | `derivatives` ([server.md](server.md#derivatives)) |
| Query keys, named to agree with the fields `item-model` fixes; how a value reads for its key's type, ranges and lists included; whether an empty quoted value matches an empty field; how a sort is written beside a query | `search-execution` ([search-and-viewing.md](search-and-viewing.md#the-line-with-validation)) |
| Which interfaces the listener binds when sharing; how a standalone server is told to listen | `pairing` ([server.md](server.md#listening), issue #7) |
| What a core task that panics becomes for its caller; what a listener method that throws does to the core's task | `core-api-client`, the first to export an async function, and `core-events`, the first with a listener; a throwing listener is seen from Kotlin in M2 ([core.md](core.md#not-settled-by-the-spike), issue #15) |
| Add-by-URL fetch limits (size, private addresses) | URL ingest, M3 ([server.md](server.md#ingest)) |
| Keeping the Flatpak SDK's Rust compatible with the pinned toolchain; whether the CI image is pinned by digest | GNOME packaging, M2 ([tooling.md](tooling.md#flatpak), [dependencies.md](dependencies.md#tooling)) |
| R8 keep rules for JNA and the generated bindings; a run on a 16 KB system; which ABIs ship; release signing; MagicDNS names | First Android release build, M2 ([android.md](android.md#open), issues #12 and #13) |
| The rule for "is this address local", and the network cases the spike did not observe | Android pairing, M2 ([android.md](android.md#network), [not observed](android.md#observed-on-the-owners-phone), issue #14) |
| Starting windowless at login through the Background portal, not yet observed | GNOME packaging, M2 ([gnome.md](gnome.md#background-permission), issue #8) |
| Who owns a grid's selection; how a large selection is named for a bulk operation; how a selection follows a result that changes | Selection and bulk operations, M3 ([gnome.md](gnome.md#grid)) |
| Other languages: a file per locale, plural rules, how a translator works | Not scheduled ([strings.md](strings.md#open), issue #22) |
