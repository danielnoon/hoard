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
| [interaction.md](interaction.md) | Any screen of any app: the areas and the ways between them, M2's flows in detail, what each screen needs from the core. Its pictures and how to draw more: [mockups/](mockups/README.md) |
| [server.md](server.md) | Storage, database, jobs, the set of formats and converting into it, the HTTP API, uploads, ingest, export, import |
| [auth.md](auth.md) | Users, devices, pairing, roles, network exposure |
| [core.md](core.md) | The shared Rust core, bindings, platform seams |
| [strings.md](strings.md) | The strings catalog, the files generated from it, editing copy |
| [gnome-screens.md](gnome-screens.md) | Any screen of the GNOME app: the widget of each part, the layout from 360 px to an ultrawide monitor, keys, states, icons and starting copy, for everything M2 builds |
| [gnome.md](gnome.md) | The GNOME app: Flatpak packaging, installing and updating from the remote, the bundled server's lifetime, the grid, images and playback, what was measured on the owner's desktop, the development copy |
| [android-screens.md](android-screens.md) | Any screen of the Android app: the component of each part, the layout from a phone held upright to a wide window, touch, back and keys, states, icons and starting copy, for everything M2 builds |
| [android.md](android.md) | The Android app: building the core into it, 16 KB pages, the HTTP trait in Kotlin, network permissions, what was observed on the owner's phone |
| [windows-screens.md](windows-screens.md) | Any screen of the Windows app, designed and not yet built: the control of each part, keys, states and starting copy for the basic app, written by reference to gnome-screens.md, with what waits on the grid's and the player's spikes marked |
| [windows.md](windows.md) | The Windows app, designed and not yet built: its parts in C# and Rust, the Store package, the bundled server's lifetime, ffmpeg, tokens, pictures and playback, the spikes that must confirm each |
| [dependencies.md](dependencies.md) | Which library fills which slot, why, and what was ruled out |
| [tooling.md](tooling.md) | The build environment, what a development session runs into, `cargo xtask check`, how a test waits, CI, the Flatpak remote CI publishes, branch protection, how pull requests merge |

## Level of detail

Each document fixes the decisions and the shape. Detailed design (exact schemas, endpoint
lists, grammar productions) is written by the slice that builds the thing and lands in
the same document. Sections marked **Proposed** are a starting point the owner has not
confirmed; sections marked **Open** have no answer yet.

**Screens and interaction are the exception.** Navigation, screens and flows are
designed in design slices, whose output is a written interaction model with rendered
mockups of the key screens, approved by the owner
([decision 0016](../decisions/0016-app-design-before-app-code.md)). The model the apps
share is [interaction.md](interaction.md), approved on 2026-12-08; the GNOME app's
screens are [gnome-screens.md](gnome-screens.md), approved on 2026-12-08, and the
Android app's are [android-screens.md](android-screens.md), approved on 2026-12-09, and the
Windows app's are [windows-screens.md](windows-screens.md), approved on 2026-12-24; the mockups' format
is [decision 0023](../decisions/0023-mockups-are-html-rendered-to-png.md). A platform adapter
that draws no screen is not held by that gate
([decision 0019](../decisions/0019-adapters-without-a-screen-are-not-gated.md)). The
design slices
were M1's ([roadmap](../ROADMAP.md#done)), and the slices that build each
app to its design are [M2's](../ROADMAP.md#m2-basic-clients). A slice that would write a
view-model or app code with no approved design behind it stops and says so.

The Windows app's screens are [windows-screens.md](windows-screens.md), written on
Linux by reference to the GNOME app's, with drawn mockups nobody has seen on Windows.
Its grid and its player stay open there until `spike-windows-grid` and
`spike-windows-playback` report. Where gnome-screens.md and android-screens.md say
"both apps" they mean GNOME and Android.

## Open questions

Resolve each in the slice named, by asking the owner. Slices are named as the
[roadmap](../ROADMAP.md) names them.

| Question | Where it blocks |
|---|---|
| What the Android screens leave to be found with the real components | The M2 slice that builds each screen ([android-screens.md](android-screens.md#left-to-the-slices-that-build-it)) |
| What the GNOME screens leave to be found with the real widgets, and the grid measurements of issue #18 | The M2 slice that builds each screen ([gnome-screens.md](gnome-screens.md#left-to-the-slices-that-build-it)) |
| Which library plays animations on GNOME: the glycin crate, or GStreamer if it plays an animated WebP at all | `gnome-animations` ([gnome.md](gnome.md#images), issue #227) |
| What an item shows while a page or version added to it later is converted, and what a refusal of that file does | The M3 slice that adds pages and versions ([data-model.md](data-model.md#state)) |
| What merging two tags does, and whether it is built (issue #67) | The M3 tag manager's design slice ([data-model.md](data-model.md#tags)) |
| Add-by-URL fetch limits (size, private addresses) | URL ingest, M3 ([server.md](server.md#ingest)) |
| R8 keep rules for JNA and the generated bindings; a run on a 16 KB system; which ABIs ship; release signing | `android-release-build` ([android.md](android.md#open), issues #12 and #13) |
| A tailnet subnet router in front of a LAN address, and Android 16, observed on a phone | Not scheduled ([not observed](android.md#observed-on-the-owners-phone), issue #14) |
| Whether the Trash can be searched, and by which query key | M3's design slices ([interaction.md](interaction.md#search)) |
| Who owns a grid's selection; how a large selection is named for a bulk operation; how a selection follows a result that changes | Selection and bulk operations, M3 ([gnome.md](gnome.md#grid)) |
| Whether the C# bindings, a grid of 100k items, playback of the whole set and the Store's certification hold on Windows | The four Windows spikes, M3 ([windows.md](windows.md#open)) |
| How the server on Windows is told to stop, and its pipe; which networks the Windows firewall rules cover | `server-on-windows` and `spike-windows-package`, M3 ([windows.md](windows.md#open)) |
| What happens when an app and a library are of different versions, now that the Store updates a friend's app by itself and the Flatpak remote updates a desktop's library ahead of the phone's app | Not scheduled; before the first release to friends ([windows.md](windows.md#open), [tooling.md](tooling.md#the-flatpak-remote)) |
| Whether a library should outlive the desktop app that hosts it | Not scheduled (issue #322) |
| How a session checks Windows code before it pushes | The owner, with `server-on-windows` ([windows.md](windows.md#building-and-checking)) |
| What the Windows app's grid and player look like, beyond the intended look that is drawn | `spike-windows-grid` and `spike-windows-playback`, M3 ([windows-screens.md](windows-screens.md#what-the-spikes-may-change)) |
| Other languages: a file per locale, plural rules, how a translator works | Not scheduled ([strings.md](strings.md#open), issue #22) |
