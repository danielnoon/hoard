using System.Net.Http.Headers;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Foundation;
using Windows.Storage.Streams;

namespace Playback;

/// <summary>What one file's streams asked of the server, and how that failed.</summary>
sealed class StreamLog
{
    int requests;
    long bytes;
    string? error;
    int readsOnWindowThread;

    public int Requests => requests;
    public long Bytes => Interlocked.Read(ref bytes);
    public string? Error => error;

    /// <summary>Reads FFmpegInteropX made on the window's thread, which it holds until each ends.</summary>
    public int ReadsOnWindowThread => readsOnWindowThread;

    public void Read()
    {
        if (Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread() is not null)
            Interlocked.Increment(ref readsOnWindowThread);
    }

    public void Request(long from, long to) => Interlocked.Increment(ref requests);
    public void Received(int count) => Interlocked.Add(ref bytes, count);
    public void Failed(Exception e) =>
        Interlocked.CompareExchange(ref error, $"{e.GetType().Name}: {e.Message}", null);
}

/// <summary>
/// A random-access stream over HTTP range requests. It follows the reader's seeks, reads one
/// chunk ahead, and keeps at most <see cref="Kept"/> chunks.
/// </summary>
sealed partial class HttpStream : IRandomAccessStream
{
    public const int Chunk = 256 * 1024;
    const int Kept = 16;

    readonly HttpClient client;
    readonly string url;
    readonly StreamLog log;
    readonly CancellationTokenSource closed = new();
    readonly Dictionary<long, Task<byte[]>> chunks = new();
    readonly LinkedList<long> order = new();
    long size = -1;

    HttpStream(HttpClient client, string url, StreamLog log)
    {
        this.client = client;
        this.url = url;
        this.log = log;
    }

    public static HttpClient NewClient()
    {
        var client = new HttpClient(new SocketsHttpHandler { UseProxy = false })
        {
            // A server that says nothing for this long is an error the reader is told.
            Timeout = TimeSpan.FromSeconds(60),
        };
        client.DefaultRequestHeaders.UserAgent.ParseAdd(RangeServer.Agent);
        return client;
    }

    /// <summary>Opens the stream: the first request also says how long the file is.</summary>
    public static async Task<HttpStream> OpenAsync(HttpClient client, string url, StreamLog log)
    {
        var stream = new HttpStream(client, url, log);
        await stream.GetChunk(0);
        return stream;
    }

    public bool CanRead => true;
    public bool CanWrite => false;
    public ulong Position { get; private set; }
    public ulong Size
    {
        get => (ulong)size;
        set => throw new NotSupportedException();
    }

    public void Seek(ulong position) => Position = position;

    Task<byte[]> GetChunk(long index)
    {
        lock (chunks)
        {
            if (chunks.TryGetValue(index, out var task) && !task.IsFaulted && !task.IsCanceled)
                return task;
            order.Remove(index);
            // Never on the caller's thread: FFmpegInteropX blocks it until the read ends, and it
            // can be the window's, which an await would otherwise wait to come back to.
            task = Task.Run(() => FetchAsync(index));
            chunks[index] = task;
            order.AddLast(index);
            while (order.Count > Kept)
            {
                chunks.Remove(order.First!.Value);
                order.RemoveFirst();
            }
            return task;
        }
    }

    async Task<byte[]> FetchAsync(long index)
    {
        var from = index * Chunk;
        try
        {
            using var request = new HttpRequestMessage(HttpMethod.Get, url);
            request.Headers.Range = new RangeHeaderValue(from, from + Chunk - 1);
            log.Request(from, from + Chunk - 1);
            using var response = await client.SendAsync(request, closed.Token);
            response.EnsureSuccessStatusCode();
            var total = response.Content.Headers.ContentRange?.Length
                ?? throw new HttpRequestException("the answer has no Content-Range");
            size = total;
            var data = await response.Content.ReadAsByteArrayAsync(closed.Token);
            log.Received(data.Length);
            var expected = Math.Min(Chunk, total - from);
            if (data.Length != expected)
                throw new HttpRequestException($"{data.Length} bytes of {expected} came");
            return data;
        }
        catch (Exception e) when (!closed.IsCancellationRequested)
        {
            log.Failed(e);
            throw;
        }
    }

    public IAsyncOperationWithProgress<IBuffer, uint> ReadAsync(IBuffer buffer, uint count, InputStreamOptions options)
    {
        log.Read();
        return AsyncInfo.Run<IBuffer, uint>(async (cancelled, progress) =>
        {
            var at = (long)Position;
            var done = 0;
            var wanted = (int)Math.Clamp(size - at, 0, count);
            while (done < wanted)
            {
                var index = (at + done) / Chunk;
                // Cancelling gives up this read; the request goes on for whoever reads next.
                var data = await GetChunk(index).WaitAsync(cancelled).ConfigureAwait(false);
                if ((index + 1) * Chunk < size)
                    _ = GetChunk(index + 1);
                var offset = (int)(at + done - index * Chunk);
                var n = Math.Min(data.Length - offset, wanted - done);
                data.CopyTo(offset, buffer, (uint)done, n);
                done += n;
                progress.Report((uint)done);
            }
            buffer.Length = (uint)done;
            Position = (ulong)(at + done);
            return buffer;
        });
    }

    public IRandomAccessStream CloneStream() => new HttpStream(client, url, log) { size = size };

    public IInputStream GetInputStreamAt(ulong position)
    {
        var clone = CloneStream();
        clone.Seek(position);
        return clone;
    }

    public IOutputStream GetOutputStreamAt(ulong position) => throw new NotSupportedException();
    public IAsyncOperationWithProgress<uint, uint> WriteAsync(IBuffer buffer) => throw new NotSupportedException();
    public IAsyncOperation<bool> FlushAsync() => throw new NotSupportedException();

    public void Dispose() => closed.Cancel();
}
