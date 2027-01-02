using System.Runtime.CompilerServices;
using System.Text;
using Hoard.Core;
using Hoard.Spike;
using static Bindings.Report;

namespace Bindings;

sealed class Checks(Report report, Server server, string scratch) {
    static readonly AddOptions Plain = new([], [], null);

    readonly Secrets secrets = new();
    HoardCore? opened;
    HoardCore Core => opened ?? throw new Exception("there is no core");

    public async Task Run() {
        await report.Check("core-from-crate", CoreFromCrate);
        await report.Check("grid-listener", GridListens);
        await report.Check("core-from-csharp", CoreFromCSharp);
        await report.Check("listener-throws", ListenerThrows);
        await report.Check("listener-let-go", ListenerLetGo);
        await report.Check("shape-function", Function);
        await report.Check("shape-constructor-fails", ConstructorFails);
        await report.Check("shape-typed-errors", TypedErrors);
        await report.Check("shape-records", Records);
        await report.Check("shape-enums", Enums);
        await report.Check("shape-bytes", Bytes);
        await report.Check("shape-duration", Duration);
        await report.Check("shape-objects", Objects);
        await report.Check("shape-trait-answers", TraitAnswers);
        await report.Check("shape-async-trait", AsyncTrait);
        await report.Check("shape-trait-throws", TraitThrows);
        await report.Check("shape-two-crates", TwoCrates);
        await report.Check("shape-disposed", Disposed);
        await report.Check("cancel", Cancel);
        opened?.Dispose();
    }

    string Store(string name) => Path.Combine(scratch, name);

    /// What `open` makes, tried again while the server does not answer yet.
    async Task<HoardCore> Opened(Func<HoardCore> open) {
        var deadline = DateTime.UtcNow + Hang;
        while (true) {
            try {
                return open();
            } catch (LibraryException.NoAnswer) when (!server.Exited && DateTime.UtcNow < deadline) {
                await Task.Delay(50);
            }
        }
    }

    async Task CoreFromCrate() {
        opened = await Opened(() => HoardWindowsSpikeMethods.OpenBundled(server.Pipe, Store("store"), secrets));
        var state = opened.State();
        Same(1, state.Libraries.Length, "the count of libraries");
        That(state.Libraries[0].Bundled && state.Active == state.Libraries[0].Id, "the bundled library is the active one");
        report.Note($"the library is {state.Libraries[0].Name}, as {state.Libraries[0].UserName}");
    }

    /// The state of `grid` that shows `count` items with the first of them loaded, which a
    /// reload brings where the grid only says that it may have changed.
    static Task<GridState> Showing(GridModel grid, GridHeard heard, ulong count, ulong tiles) => heard.Next(state => {
        if (state.MayHaveChanged) grid.Reload();
        if (state.ItemCount != count) return false;
        var shown = grid.Tiles(0, tiles);
        return (ulong)shown.Length == tiles && shown.All(tile => tile is Tile.Item);
    }, $"{count} items, {tiles} of them loaded");

    void Ordered(GridHeard heard) {
        var calls = heard.Calls.ToArray();
        That(calls.All(call => call.Thread == "hoard-core" && !call.Pool), $"every call came on a core thread: {string.Join(", ", calls.Select(c => c.Thread).Distinct())}");
        That(!heard.Overlapped, "one call at a time");
        for (var i = 1; i < calls.Length; i++) {
            That(calls[i].State.TilesVersion >= calls[i - 1].State.TilesVersion, "no older state after a newer one");
        }
        report.Note($"{calls.Length} calls, on {calls.Select(c => c.ManagedId).Distinct().Count()} managed threads named {calls[0].Thread}");
    }

    async Task GridListens() {
        using var grid = Core.Grid(new Place.All(), 0, TextUnits.Utf16);
        var heard = new GridHeard();
        var id = grid.Watch(heard);
        await heard.Next(state => state.Status is GridStatus.Empty, "an empty library");
        grid.Show(0, 3);
        using var uploads = Core.Uploads();
        uploads.AddImage("red.png", Png.Of(200, 30, 30), Plain);
        uploads.AddImage("green.png", Png.Of(30, 200, 30), Plain);
        uploads.AddImage("blue.png", Png.Of(30, 30, 200), Plain);
        await Showing(grid, heard, 3, 3);
        var titles = grid.Tiles(0, 3).Cast<Tile.Item>().Select(tile => tile.ItemValue.Title).Order();
        Same("blue.png, green.png, red.png", string.Join(", ", titles), "the three items");
        grid.Unwatch(id);
        Ordered(heard);
    }

    async Task CoreFromCSharp() {
        var pipe = HoardWindowsSpikeMethods.PipeClient(server.Pipe);
        var http = new WrappedHttp(pipe);
        using (var core = await Opened(() => new HoardCore(http, secrets, Store("store-csharp"), http))) {
            Same(Core.State().Libraries[0], core.State().Libraries[0] with { Addresses = Core.State().Libraries[0].Addresses }, "the library");
            using var grid = core.Grid(new Place.All(), 0, TextUnits.Utf16);
            var heard = new GridHeard();
            var id = grid.Watch(heard);
            grid.Show(0, 4);
            await Showing(grid, heard, 3, 3);
            // Added by the other core, so that only the event stream can tell this one.
            var chunks = http.Chunks;
            using var uploads = Core.Uploads();
            uploads.AddImage("grey.png", Png.Of(90, 90, 90), Plain);
            await Showing(grid, heard, 4, 4);
            grid.Unwatch(id);
            Ordered(heard);
            That(http.Sends > 0 && http.Opens > 0 && http.Chunks > chunks, "every call and chunk went through C#");
            report.Note($"through C#: {http.Sends} sends, {http.Opens} opens, {http.Chunks} chunks");
            limits = (http.SendLimits.ToArray(), http.OpenLimits.ToArray());
        }
        // The interface has no Dispose: only the class behind it does.
        That(pipe is not IDisposable || pipe.GetType().Name == "HttpClientImpl", "what came back is the generated class");
        ((IDisposable)pipe).Dispose();
    }

    (TimeSpan[] Sends, StreamTimeouts[] Opens) limits = ([], []);

    async Task ListenerThrows() {
        using var grid = Core.Grid(new Place.All(), 0, TextUnits.Utf16);
        var any = new Throwing(() => new InvalidOperationException("thrown by the listener"));
        var typed = new Throwing(() => new ListenerException.Failed("thrown by the listener"));
        var good = new GridHeard();
        grid.Watch(any);
        grid.Watch(typed);
        var id = grid.Watch(good);
        await good.Next(state => state.Status is GridStatus.Ready, "the place read");
        // The listeners are called in the order they were added, so once the last is told a
        // state the others were passed over for it.
        foreach (var seed in new uint[] { 1, 2, 3 }) {
            grid.SetOrder(new GridOrder.Random(seed));
            await good.Next(state => state.Order is GridOrder.Random order && order.Seed == seed, $"order {seed}");
        }
        grid.Unwatch(id);
        Same(1, any.Calls, "the calls of the one that throws an InvalidOperationException");
        Same(1, typed.Calls, "the calls of the one that throws a ListenerException");
    }

    sealed class LetGo(TaskCompletionSource told) : GridListener {
        public void OnChange(GridState state) => told.TrySetResult();
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static (WeakReference, ulong) WatchLetGo(GridModel grid, TaskCompletionSource told) {
        var listener = new LetGo(told);
        return (new WeakReference(listener), grid.Watch(listener));
    }

    static void Collect() {
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
    }

    async Task ListenerLetGo() {
        using var grid = Core.Grid(new Place.All(), 0, TextUnits.Utf16);
        var told = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var (listener, id) = WatchLetGo(grid, told);
        await told.Task.WaitAsync(Hang);
        Collect();
        That(listener.IsAlive, "the bindings hold the listener while it watches");
        grid.Unwatch(id);
        await Until(() => { Collect(); return !listener.IsAlive; }, "the listener was not collected");
    }

    const string Link = "hoard://pair?to=http://127.0.0.1:1&code=0123456789abcdef0123456789abcdef";

    Task Function() {
        var link = HoardCoreMethods.PairingLink(Link);
        That(link is LinkRead.Addresses { AddressesValue: ["http://127.0.0.1:1"] }, $"the link's address: {link}");
        That(HoardCoreMethods.PairingLink(Link.Replace("to=", "at=")) is LinkRead.OlderLibrary, "an older link");
        That(HoardCoreMethods.PairingLink("no link") is null, "text that is none");
        return Task.CompletedTask;
    }

    Task ConstructorFails() {
        var http = new ScriptedHttp(_ => throw new NotSupportedException());
        var error = Throws<LibraryException.Failed>(() => new HoardCore(http, secrets, "", null));
        Same("no store directory was given", error.detail, "the detail");
        report.Note($"its Message is {error.Message}");
        return Task.CompletedTask;
    }

    async Task TypedErrors() {
        await Throws<PairingException.NotAHoardCode>(() => Core.Look("no link"));
        var error = Throws<LibraryException.NotFound>(() => Core.Switch("nobody"));
        report.Note($"a variant without fields has the Message {error.Message}");
    }

    static async Task<HttpResponse> Json(Hoard.Core.HttpClient pipe, Hoard.Core.HttpMethod method, string path, string body) =>
        await pipe.Send(
            new HttpRequest(method, "http://localhost" + path, [new("content-type", "application/json")], Encoding.UTF8.GetBytes(body)),
            TimeSpan.FromSeconds(20));

    sealed class ViewerHeard : Heard<ViewerState>, ViewerListener { public void OnChange(ViewerState state) => Take(state); }

    async Task Records() {
        var state = Core.State();
        var entry = state.Libraries[0];
        That(entry is { Role: LibraryRole.Admin, Addresses: [], NeedsPairing: false }, $"the library's entry: {entry}");

        // u16, as the answer's status, and a custom field for a tile's f64.
        var pipe = HoardWindowsSpikeMethods.PipeClient(server.Pipe);
        var made = await Json(pipe, Hoard.Core.HttpMethod.Post, "/api/fields", """{"key":"score","name":"Score","type":"number"}""");
        Same<ushort>(201, made.Head.Status, "the field's status");
        ((IDisposable)pipe).Dispose();

        // i32, below zero.
        using var grid = Core.Grid(new Place.All(), -330, TextUnits.Utf16);
        var heard = new GridHeard();
        var id = grid.Watch(heard);
        grid.Show(0, 4);
        await Showing(grid, heard, 4, 4);
        var item = ((Tile.Item)grid.Tiles(0, 1)[0]).ItemValue;
        Same(1u, item.PageCount, "u32, the pages");
        Same(null, item.DurationMs, "an option of a u64");
        That(item.Thumbnail is { Small: { Method: Hoard.Core.HttpMethod.Get, Body: [] } small } && small.Url.Contains(item.Id), "a record in a record in an option");

        // u8 and f64, into the core and back.
        using (var viewer = Core.Viewer(item.Id)) {
            var seen = new ViewerHeard();
            var watching = viewer.Watch(seen);
            await seen.Next(s => s.Details?.Fields.Any(f => f.Key == "score") == true, "the details");
            await viewer.SetField(item.Id, "score", new DetailsValue.Number(-2.5));
            await viewer.SetField(item.Id, "rating", new DetailsValue.Rating(4));
            var details = (await seen.Next(
                s => s.Details?.Fields.Any(f => f.Value is DetailsValue.Number) == true && s.Details.Fields.Any(f => f.Value is DetailsValue.Rating),
                "the values set")).Details!;
            Same(new DetailsValue.Number(-2.5), details.Fields.Single(f => f.Key == "score").Value, "f64");
            Same(new DetailsValue.Rating(4), details.Fields.Single(f => f.Key == "rating").Value, "u8");
            That(details.Fields.Single(f => f.Key == "added").Value is DetailsValue.Moment { Ms: > 1_700_000_000_000 }, "i64");
            viewer.Unwatch(watching);
        }
        grid.SetOrder(new GridOrder.Field("score", true));
        await heard.Next(
            s => s.Order is GridOrder.Field { Key: "score" }
                && grid.Tiles(0, 1) is [Tile.Item { ItemValue.SortValue: SortValue.Number { Value: -2.5 } }],
            "the tile's sort value");
        grid.Unwatch(id);

        report.Note($"two reads of the same state are equal: {Core.State().Equals(Core.State())}; of a record with no list: {new PathStep(1, "a").Equals(new PathStep(1, "a"))}");
    }

    async Task Enums() {
        using var shell = Core.Shell();
        var made = await shell.MakeCollection("Spike", null).WaitAsync(Hang);
        var place = new Place.Collection(made.Id);
        using var grid = Core.Grid(place, 0, TextUnits.Utf8);
        var heard = new GridHeard();
        grid.Watch(heard);
        var state = await heard.Next(s => s.Name != null && s.Status is GridStatus.Empty, "the collection read");
        Same<Place>(place, state.Place, "the place, an enum with data");
        Same("Spike", state.Name, "the collection's name");
        Same(ShellCollectionKind.Regular, state.CollectionKind, "a plain enum in an option");
        Same<GridStatus>(new GridStatus.Empty(EmptyKindOf("Place")), state.Status, "an enum with data in an enum with data");
        grid.SetOrder(new GridOrder.Field("title", true));
        await heard.Next(s => s.Order == new GridOrder.Field("title", true), "the order, given and told back");
        static EmptyKind EmptyKindOf(string _) => new EmptyKind.Place();
    }

    async Task Bytes() {
        var png = Png.Of(1, 2, 3);
        using var grid = Core.Grid(new Place.All(), 0, TextUnits.Utf16);
        var heard = new GridHeard();
        grid.Watch(heard);
        grid.Show(0, 5);
        await Showing(grid, heard, 4, 4);
        using var uploads = Core.Uploads();
        uploads.AddImage("bytes.png", png, Plain);
        await Showing(grid, heard, 5, 5);
        var item = grid.Tiles(0, 5).Cast<Tile.Item>().Select(t => t.ItemValue).Single(i => i.Title == "bytes.png");
        using var viewer = Core.Viewer(item.Id);
        var seen = new ViewerHeard();
        viewer.Watch(seen);
        var file = (await seen.Next(s => s.Item?.File != null, "the item's file")).Item!.File!;
        var pipe = HoardWindowsSpikeMethods.PipeClient(server.Pipe);
        var answer = await pipe.Send(file.Request, TimeSpan.FromSeconds(20));
        That(answer.Body.SequenceEqual(png), "the bytes came back as they went");
        ((IDisposable)pipe).Dispose();
    }

    Task Duration() {
        That(limits.Sends.Length > 0 && limits.Sends.All(t => t > TimeSpan.Zero && t < TimeSpan.FromHours(1)), $"the limits of the sends: {string.Join(", ", limits.Sends.Distinct())}");
        // core.md's limits of the event stream.
        That(limits.Opens.Contains(new StreamTimeouts(TimeSpan.FromSeconds(10), TimeSpan.FromSeconds(45))), $"the event stream's limits: {string.Join(", ", limits.Opens.Distinct())}");
        return Task.CompletedTask;
    }

    async Task Objects() {
        using var shell = Core.Shell();
        var again = Core.Shell();
        report.Note($"the same model reached twice: the same C# object {ReferenceEquals(shell, again)}, equal {shell.Equals(again)}");
        var heard = new ShellHeard();
        var id = again.Watch(heard);
        again.Dispose();
        // The model lives on behind the other, which stops the listener the first added.
        var state = await heard.Next(s => s.InboxCount != null, "the shell read");
        Same("bundled", state.Library, "the shell's library");
        shell.Unwatch(id);

        using var uploads = Core.Uploads();
        That(uploads.State().Rows.Length == 5, "the upload list's rows, by another object than added them");

        using var grid = Core.Grid(new Place.All(), 0, TextUnits.Utf16);
        var told = new GridHeard();
        grid.Watch(told);
        grid.Show(0, 5);
        await Showing(grid, told, 5, 5);
        using var viewer = grid.Open(1);
        Same(((Tile.Item)grid.Tiles(1, 1)[0]).ItemValue.Id, viewer.State().Item?.Id, "the viewer's item");
    }

    /// A store directory that lists two paired libraries.
    string TwoPaired(string name) {
        var folder = Directory.CreateDirectory(Store(name)).FullName;
        static string Library(char id) => $$"""{"library_id":"{{new string(id, 32)}}","addresses":["http://127.0.0.1:1"],"name":"{{id}}","user_name":"u","device_name":"d","device_id":1,"role":"viewer"}""";
        File.WriteAllText(Path.Combine(folder, "libraries.json"), $$"""{"version":2,"active":null,"libraries":[{{Library('a')}},{{Library('b')}}]}""");
        return folder;
    }

    Task TraitAnswers() {
        var store = new Secrets();
        store.Set($"device-token {new string('a', 32)}", new string('0', 64));
        using var core = new HoardCore(new ScriptedHttp(_ => throw new HttpException.Connect("none")), store, TwoPaired("store-paired"), null);
        var libraries = core.State().Libraries;
        That(libraries is [{ NeedsPairing: false }, { NeedsPairing: true }], "a secret answered for the one, and nothing for the other");
        That(store.Asked.Contains($"device-token {new string('b', 32)}"), "the store was asked");
        return Task.CompletedTask;
    }

    async Task AsyncTrait() {
        // HttpClient and ResponseBody ran in core-from-csharp; the gate is asked here.
        That(limits.Opens.Length > 0, "the core ran on the client written in C#");
        string? asked = null;
        var open = true;
        var gate = new Gate(async address => {
            await Task.Yield();
            asked = address;
            return open;
        });
        using var core = new HoardCore(new ScriptedHttp(_ => throw new HttpException.Connect("none")), secrets, Store("store-gate"), null, gate);
        var let = await Throws<PairingException.NoAnswer>(() => core.Look(Link));
        Same("http://127.0.0.1:1", asked, "the address the gate was asked of");
        That(let.heldBack is [] && let.asked is ["http://127.0.0.1:1"], "an address let through");
        open = false;
        var held = await Throws<PairingException.NoAnswer>(() => core.Look(Link));
        That(held.heldBack is ["http://127.0.0.1:1"], "an address held back");
    }

    Task TraitThrows() {
        HoardCore Over(Func<Exception> error) {
            var http = new ScriptedHttp(_ => throw error());
            return new HoardCore(http, secrets, Store("store-throws"), http);
        }
        var typed = Throws<LibraryException.NoAnswer>(() => Over(() => new HttpException.Connect("from C#")));
        That(typed.detail.Contains("no connection: from C#"), $"the typed exception: {typed.detail}");
        var other = Throws<LibraryException.Failed>(() => Over(() => new InvalidOperationException("broken in C#")));
        That(other.detail.Contains("unexpected: broken in C#"), $"another exception: {other.detail}");

        // A trait method that does not wait: a store that fails is not one with nothing.
        using var core = new HoardCore(new ScriptedHttp(_ => throw new HttpException.Connect("none")), new Failing(), TwoPaired("store-failing"), null);
        That(core.State().Libraries.All(library => !library.NeedsPairing), "a store that fails says nothing of pairing");
        return Task.CompletedTask;
    }

    sealed class Failing : SecretStore {
        public string? Get(string key) =>
            key.Contains('a') ? throw new SecretStoreException.Failed("locked") : throw new InvalidOperationException("broken");
        public void Set(string key, string secret) { }
        public void Remove(string key) { }
    }

    sealed class WatchedThrowing : WatchedListener {
        public int Calls;
        public void OnChange(WatchedState state) {
            Interlocked.Increment(ref Calls);
            throw new ListenerException.Failed("no");
        }
    }

    async Task TwoCrates() {
        var error = Throws<LibraryException.Failed>(() => HoardWindowsSpikeMethods.OpenBundled(server.Pipe, "", secrets));
        Same("no store directory was given", error.detail, "hoard-core's error, from the other crate");
        using var watched = new Watched(Core);
        var bad = new WatchedThrowing();
        watched.Watch(bad);
        var heard = new WatchedHeard();
        var id = watched.Watch(heard);
        var state = await heard.Next(s => s.Phase == Phase.Starting, "the first state");
        Same("bundled", state.Library?.Id, "hoard-core's record in the other crate's");
        watched.Enter(Phase.Running);
        await heard.Next(s => s.Phase == Phase.Running, "the next state");
        Same(Phase.Running, Throws<WatchedException.Already>(() => watched.Enter(Phase.Running)).phase, "the other crate's own error");
        Same(1, bad.Calls, "the calls of the listener that throws hoard-core's error");
        watched.Unwatch(id);
    }

    async Task Disposed() {
        var shell = Core.Shell();
        shell.Dispose();
        shell.Dispose();
        report.Note(Throws<ObjectDisposedException>(() => shell.State()).Message);
        await Throws<ObjectDisposedException>(() => shell.MakeCollection("none", null));
        // As an argument, too.
        var core = new HoardCore(new ScriptedHttp(_ => throw new HttpException.Connect("none")), secrets, Store("store-disposed"), null);
        core.Dispose();
        Throws<ObjectDisposedException>(() => new Watched(core));
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static async Task GiveUp(Probe probe) {
        using var source = new CancellationTokenSource();
        var call = probe.Hold();
        source.Cancel();
        await Throws<OperationCanceledException>(() => call.WaitAsync(source.Token));
    }

    async Task Cancel() {
        using (var probe = new Probe()) {
            await GiveUp(probe);
            Collect();
            Same(null, probe.End(), "what became of a call nobody waits for");
            probe.Release();
            Same(ProbeEnd.Released, await probe.Ended().WaitAsync(Hang), "its end");
            report.Note("WaitAsync gives up the Task alone: the Rust future was held until it finished");
        }

        using (var probe = new Probe()) {
            var twin = Cancelling.Twin(probe);
            var call = twin.Hold();
            twin.Dispose();
            Same(null, probe.End(), "what became of a call whose object was disposed");
            probe.Release();
            await call.WaitAsync(Hang);
            report.Note("disposing the object does not end its call either");
        }

        using (var probe = new Probe()) {
            using var source = new CancellationTokenSource();
            var call = Cancelling.Hold(probe, source.Token);
            Same(null, probe.End(), "a call in progress");
            source.Cancel();
            await Throws<OperationCanceledException>(() => call);
            Same(ProbeEnd.Dropped, await probe.Ended().WaitAsync(Hang), "its end");
            report.Note("a call made by hand, whose future is cancelled and freed, is dropped");
        }

        // The other way: the core gives up on a call of a trait C# implements.
        var never = new TaskCompletionSource<HttpResponse>();
        using var core = new HoardCore(new ScriptedHttp(_ => never.Task), secrets, Store("store-cancel"), null);
        var gone = await Throws<PairingException.NoAnswer>(() => core.Look(Link));
        report.Note($"the core gave up on a C# Send ({gone.detail}), which was given nothing to learn it by");
    }
}
