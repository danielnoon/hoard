# Slice: spike-windows-bindings

- Track: spike-windows-bindings, milestone M3
- Design areas: [windows.md, The parts](../design/windows.md#the-parts) and [Building the core in](../design/windows.md#building-the-core-in); [core.md, Bindings](../design/core.md#bindings) (its parts on async functions, listeners, names to avoid and a listener that throws); decisions [0218](../decisions/0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md), [0219](../decisions/0219-the-windows-apps-rust-is-built-before-its-bindings.md), [0088](../decisions/0088-uniffi-upgrades-wait-for-both-generators.md)
- Issues taken: none
- Model: large; telling a fault of the generator from one of the core or the program, in code that crosses threads and two languages

## Goal

`windows.md` says, from a run on CI's Windows runner, how the core is made from C#,
which of the core's exported shapes generate and run there, and what the app's C# has to
work around.

## Acceptance checks

Each is a line `PASS <name>` or `FAIL <name>: <why>` of the program's report, printed in
the run of the spike's workflow, or a named step of that run. A `FAIL` that the generator
or UniFFI causes is a finding and closes its check; one the spike's own code causes does not.

- [ ] **Generated.** The generator, installed from commit
      `87f91dd4dd1a62768233e34a099bd40a35c39aca`, reads a release build of one library that
      holds two exporting crates, `hoard-core` and the spike's own, and writes C# for both.
- [ ] **Compiled.** All of it compiles for .NET 10 with nothing excluded from generation.
      Each name that had to be renamed or type excluded is listed in the report.
- [ ] **`core-from-crate`.** The program starts `hoard-server.exe`, and the spike's crate
      makes the `HoardCore` for it with the core's client of the pipe and a secret store
      written in C#. `State()` names the bundled library.
- [ ] **`core-from-csharp`.** `new HoardCore(...)` is given an `HttpClient` written in C#,
      which hands each call, and each chunk of a body, to the core's client of the pipe.
      It names the same library, and the grid's listener hears of an item added.
- [ ] **`grid-listener`.** Three pictures are added through the upload list. A grid of All
      tells its listener of them, and `Tiles(0, 3)` gives three items. Every call of the
      listener came on a thread that is not the program's, one at a time, with no older
      state after a newer one.
- [ ] **`listener-throws`.** A listener that throws is called once and never again, and a
      second one on the same model goes on being told.
- [ ] **`listener-let-go`.** After `Unwatch` the C# listener can be collected.
- [ ] **Every kind of shape** in the table of step 4 has its own line.
- [ ] **`cancel`.** The report says what happens to a call in progress when C# gives up on
      it: whether the Rust future is dropped, and how the program can have it dropped.
- [ ] **`ends`.** With everything disposed the program exits with status 0 within 30
      seconds of its last check, and the server, its standard input closed, exits too.
- [ ] The spike's programs and its workflow are gone from the branch's head; the findings
      name the commit that holds them.

## Out of scope

- `hoard-windows` itself, its supervisor and its stores (track `windows-library`), and any
  UniFFI attribute in a crate that stays.
- Any change to `hoard-core`. A shape that C# cannot take is reported; the change to it is
  cut with the app's first slice.
- A change to the generator, and a comment on its pull request: the owner decides what is
  said upstream.
- The HTTP contract suite run over a C# `HttpClient`: only if the app is to ship one.
- WinUI, a `DispatcherQueue`, XAML (the first app slice); the grid's control and the speed
  of anything (`spike-windows-grid`); Native AOT (the first app slice).
- Checking that the pipe is the child's (`PipeServer::Process`): the supervisor's. The
  spike uses `PipeServer::SameUser`.

## Plan

All code is in `spike/windows-bindings/`, outside the cargo workspace, and is deleted
before the pull request is ready, as `spike/windows-playback/` was (475c1cc3). No NuGet
package is used.

1. **`native/`**: crate `hoard-windows-spike`, `crate-type = ["cdylib"]`, with a
   `[workspace]` table of its own and its own `Cargo.lock`, made from the root's so that
   the versions are the same. It depends by path on `hoard-core` (features `reqwest` and
   `local-pipe`) and on `uniffi =0.33.0`. It calls `uniffi::setup_scaffolding!()` and
   `hoard_core`'s re-export macro if the symbols need it, and exports:
   - `open_bundled(pipe: String, store_dir: String, secrets: Arc<dyn SecretStore>) -> Result<Arc<HoardCore>, LibraryError>`:
     an object, a trait and an error that `hoard-core` defines, with `ReqwestHttpClient`
     for other libraries.
   - `pipe_client(pipe: String) -> Arc<dyn HttpClient>`, for the C# client to wrap.
   - What the supervisor will need to export, in miniature: an object `Watched` of its own
     with a listener trait of its own, `watch`, and a record of its own that holds a
     `LibraryEntry`; and an error enum of its own.
   - A probe for `cancel`: an async function that waits until it is released or dropped,
     and a function that says which happened.
2. **`generate.ps1`**: installs the generator with `cargo install --locked --git
   https://github.com/dennisameling/uniffi-bindgen-cs --rev <hash> --root <a folder outside
   the repository>`; builds the crate in release; runs the generator on the `.dll` with
   `--no-format`, `--out-dir` in the program's folder, and `--config` naming a file of
   the spike's with a `[crates.hoard_core.bindings.csharp]` section, so that
   `hoard-core`'s `uniffi.toml` is not touched.
3. **`program/`**: `Bindings.csproj`, a `net10.0` console program for `win-x64` with
   `AllowUnsafeBlocks` and nullable on. `Program.cs` starts `hoard-server.exe serve` on a
   scratch library with `--local-only`, `--stop-when-stdin-closes` and `--socket` a pipe name of its own, opens
   the core (trying again on the error for no answer, to a deadline), makes its PNGs in
   memory, runs the checks in order and prints the report. Every wait is for an event and
   has a deadline of 30 seconds that is a `FAIL`. The server's process is ended if the
   program fails.
4. **The shapes**, one check for each:

   | Shape | Called through |
   |---|---|
   | A function outside any object, answering an optional enum with data | `pairing_link`, with a link and with text that is none |
   | A constructor that fails, with a default argument | `new HoardCore` with an empty store folder |
   | A typed error, from a call that waits and one that does not | `Look` of text that is no link; `Switch` to an unknown id |
   | A record of records, lists, options, whole numbers of each width, `f64` | `LibrariesState`, `GridState`, `Tile` |
   | A plain enum and one with data, each way | `Place`, `GridOrder` |
   | Bytes | `AddImage` of a PNG |
   | Duration | The limits the C# `HttpClient` is given |
   | An object from an object, and one object reached twice | `Shell()`, `Uploads()`, `Grid.Open()` |
   | A trait C# implements that answers a value | `SecretStore` |
   | An async trait C# implements | `HttpClient`, `ResponseBody`, `AddressGate` |
   | An exception thrown in a C# trait method: the typed one, and another | `HttpClient.Send`, seen as the core's error |
   | Two crates in one library: an object, a trait, an error and a record of the other's | `open_bundled`, `Watched` |
   | A call on a disposed object | Any |

   It also prints the generated names that read badly or collide, for core.md's list.
5. **`.github/workflows/spike-windows-bindings.yml`**, its own workflow beside `ci.yml`, as
   the playback spike had: the `windows` job takes 30 of its 45 minutes already. On
   pull requests that change `spike/` or the workflow. `windows-2025`, `contents: read`,
   no secrets, actions, nasm and ffmpeg pinned as in `ci.yml`, 45 minutes at most. It builds
   `hoard-server` from the workspace, runs `generate.ps1`, builds and runs the program from
   PowerShell, and uploads the report and the generated C#.
6. **If the second crate fails** (`core-from-crate`), in this order, each tried only if the
   one before it fails: the same constructor exported by `hoard-core` itself, tried in a
   copy the spike makes; then the HTTP traits in C#, which `core-from-csharp` tries anyway.
7. **Iterating**: the Windows virtual machine, by `cargo xtask windows-vm run`, with the
   .NET 10 SDK unpacked into its user folder by the playback spike's `get-dotnet.ps1`
   (475c1cc3). Runs are short, the machine is stopped after each stretch of work and
   `reset` at the end, and a lock held by another session means CI instead. Nothing is
   generated or built for C# in the Linux container.
8. **Findings**, dated and naming the generator's commit, into windows.md ("The parts",
   "Building the core in", "Open"), core.md ("Bindings", with C#'s names and shapes to
   avoid) and dependencies.md, by the orchestrator, from the implementer's report.

## Decisions made here

- If the second crate fails, `hoard-core` exports the constructor itself; HTTP in C# is the
  last resort (owner, 2027-01-02; windows.md).
- The spike's CI is a workflow of its own (owner, 2027-01-02; windows.md).
- The Windows virtual machine is used between pushes, with the .NET 10 SDK and the
  generator downloaded into it (owner, 2027-01-02). The owner is away until the morning of
  2027-01-02 and allows their browser, Zen, to be closed if the machine needs its memory:
  ask the orchestrator, who decides.

## State

Approved by the owner, 2027-01-02.

Built in `spike/windows-bindings/`: the crate (`native/`), `generate.ps1`, the program
(`program/`), `build.ps1`, `run.ps1`, and for the virtual machine `get-dotnet.ps1`,
`iterate.ps1` (everything in one go) and `check.ps1` (the crate's format and lints). The
workflow is written and has not run.

Seen in the virtual machine, 2027-01-02, with the generator at 87f91dd4, .NET SDK 10.0.405:
every check passes, 12 runs of 12, and `cargo fmt --check` and clippy pass on the crate.

- The generator installed from its commit and wrote C# for both crates from the one
  release library, with nothing excluded or renamed, and without
  `hoard_core::uniffi_reexport_scaffolding!()`.
- It did not compile as it was with `ImplicitUsings`: `HttpClient` in the second crate's C#
  is ambiguous with `System.Net.Http.HttpClient` (CS0104). The program takes
  `System.Net.Http` from its implicit usings.
- A generated async method takes no `CancellationToken`. `WaitAsync` gives up the `Task`
  alone and disposing the object does not end its call: the Rust future lives until it
  finishes. Kept by hand, with the generated file's internals, its handle can be cancelled
  and freed, and the future is dropped (`program/Cancelling.cs`).
- An async trait method that C# implements is given no token either: when the core gives up
  on a `Send`, the C# is not told.
- A record with a list is not equal to another with the same content: the list is an array,
  compared by reference.
- An object reached twice is two C# objects that are not equal.
- An error's fields are in lower case, and its `Message` is `@detail=...`.
- A trait made in Rust comes back as the interface, which has no `Dispose`; the class behind
  it, `HttpClientImpl`, has.
- A client of the core's handed to C# needs a wrapper that polls it on a tokio runtime.

Reviewed on the extra-large model, 2027-01-02: its findings on the documents are fixed
(`Record` commits); what it found weak in the program (an `i32` and a `TimeSpan` only passed
in, the order of listeners judged by one number, a check past its limit left running) is
dropped, since the program is deleted and the documents claim no more than it shows. Issues
#475 and #476 filed.

## Next step

Read the workflow's run 53270742572 on 858d758c, remove `spike/` and the workflow, reset the
Windows virtual machine, and close the slice.
