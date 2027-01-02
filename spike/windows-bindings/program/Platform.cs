using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using System.Threading.Channels;
using Hoard.Core;
using Hoard.Spike;

namespace Bindings;

/// The secret store the app would keep in the Credential Manager, in memory.
sealed class Secrets : SecretStore {
    public readonly ConcurrentDictionary<string, string> Kept = new();
    public readonly ConcurrentQueue<string> Asked = new();

    public string? Get(string key) {
        Asked.Enqueue(key);
        return Kept.GetValueOrDefault(key);
    }
    public void Set(string key, string secret) => Kept[key] = secret;
    public void Remove(string key) => Kept.TryRemove(key, out _);
}

/// An HTTP client written in C#, which hands every call to the core's client of the pipe.
sealed class WrappedHttp(Hoard.Core.HttpClient inner) : Hoard.Core.HttpClient {
    public int Sends, Opens, Chunks;
    public readonly ConcurrentQueue<TimeSpan> SendLimits = new();
    public readonly ConcurrentQueue<StreamTimeouts> OpenLimits = new();

    public async Task<HttpResponse> Send(HttpRequest request, TimeSpan timeout) {
        Interlocked.Increment(ref Sends);
        SendLimits.Enqueue(timeout);
        return await inner.Send(request, timeout);
    }

    public async Task<OpenResponse> Open(HttpRequest request, StreamTimeouts timeouts) {
        Interlocked.Increment(ref Opens);
        OpenLimits.Enqueue(timeouts);
        var response = await inner.Open(request, timeouts);
        return new OpenResponse(response.Head, new Body(this, response.Body));
    }

    sealed class Body(WrappedHttp client, ResponseBody inner) : ResponseBody {
        public async Task<byte[]?> NextChunk() {
            var chunk = await inner.NextChunk();
            if (chunk != null) Interlocked.Increment(ref client.Chunks);
            return chunk;
        }
        public void Release() => inner.Release();
    }
}

/// An HTTP client whose every call is what the check gives.
sealed class ScriptedHttp(Func<HttpRequest, Task<HttpResponse>> send) : Hoard.Core.HttpClient {
    public Task<HttpResponse> Send(HttpRequest request, TimeSpan timeout) => send(request);
    public Task<OpenResponse> Open(HttpRequest request, StreamTimeouts timeouts) =>
        throw new NotSupportedException("nothing is opened here");
}

sealed class Gate(Func<string, Task<bool>> mayAsk) : AddressGate {
    public Task<bool> MayAsk(string address) => mayAsk(address);
}

/// A call a listener was given: on which thread, and what.
record Call<S>(string Thread, int ManagedId, bool Pool, S State);

/// What the listeners share: every call, in order, and a way to wait for a state.
abstract class Heard<S> {
    readonly Channel<S> states = Channel.CreateUnbounded<S>();
    int inside;
    public readonly ConcurrentQueue<Call<S>> Calls = new();
    public volatile bool Overlapped;

    protected void Take(S state) {
        if (Interlocked.Increment(ref inside) != 1) Overlapped = true;
        var thread = Thread.CurrentThread;
        Calls.Enqueue(new Call<S>(NativeThread.Name(), thread.ManagedThreadId, thread.IsThreadPoolThread, state));
        // Gives a second call, if one is made meanwhile, the time to be seen.
        Thread.Yield();
        states.Writer.TryWrite(state);
        Interlocked.Decrement(ref inside);
    }

    /// The next state told that `holds`.
    public async Task<S> Next(Func<S, bool> holds, string what) {
        using var deadline = new CancellationTokenSource(Report.Hang);
        S? last = default;
        try {
            while (true) {
                last = await states.Reader.ReadAsync(deadline.Token);
                if (holds(last)) return last;
            }
        } catch (OperationCanceledException) {
            throw new TimeoutException($"{what}; last told {last}");
        }
    }
}

sealed class GridHeard : Heard<GridState>, GridListener { public void OnChange(GridState state) => Take(state); }
sealed class WatchedHeard : Heard<WatchedState>, WatchedListener { public void OnChange(WatchedState state) => Take(state); }
sealed class LibrariesHeard : Heard<LibrariesState>, LibrariesListener { public void OnChange(LibrariesState state) => Take(state); }
sealed class ShellHeard : Heard<ShellState>, ShellListener { public void OnChange(ShellState state) => Take(state); }

sealed class UploadsHeard : Heard<UploadListState>, UploadListener {
    public void OnChange(UploadListState state) => Take(state);
    public void OnBatchFinished(BatchSummary batch) { }
}

/// A grid's listener that throws what it is given at every call.
sealed class Throwing(Func<Exception> error) : GridListener {
    public int Calls;
    public void OnChange(GridState state) {
        Interlocked.Increment(ref Calls);
        throw error();
    }
}

static partial class NativeThread {
    [LibraryImport("kernel32")] private static partial nint GetCurrentThread();
    [LibraryImport("kernel32")] private static partial int GetThreadDescription(nint thread, out nint name);
    [LibraryImport("kernel32")] private static partial nint LocalFree(nint memory);

    /// The name the operating system has for this thread: the core's are `hoard-core`.
    public static string Name() {
        if (GetThreadDescription(GetCurrentThread(), out var name) < 0) return "";
        try {
            return Marshal.PtrToStringUni(name) ?? "";
        } finally {
            LocalFree(name);
        }
    }
}
