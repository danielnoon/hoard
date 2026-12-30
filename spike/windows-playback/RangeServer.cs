using System.Net;
using System.Net.Sockets;
using System.Text;

namespace Playback;

/// <summary>
/// Serves one folder over HTTP with range answers on 127.0.0.1, one request a connection,
/// and delays, stalls or cuts an answer on demand.
/// </summary>
sealed class RangeServer : IDisposable
{
    public const string Agent = "hoard-spike";

    readonly TcpListener listener = new(IPAddress.Loopback, 0);
    readonly string folder;
    readonly CancellationTokenSource stopped = new();
    volatile TaskCompletionSource? stall;
    int requests;
    int others;

    public RangeServer(string folder)
    {
        this.folder = folder;
        listener.Start();
        // Not on the window's thread, which the player can hold while it waits for an answer.
        _ = Task.Run(AcceptAsync);
    }

    /// <summary>Waited before each answer.</summary>
    public int DelayMs { get; set; }

    /// <summary>No answer gives a byte at or after this offset: its connection ends there.</summary>
    public long? CutAt { get; set; }

    public int Requests => requests;

    /// <summary>Requests of anything but the spike's own stream.</summary>
    public int OtherRequests => others;

    /// <summary>Completed when a request is being held by a stall.</summary>
    public TaskCompletionSource Held { get; private set; } = New();

    static TaskCompletionSource New() => new(TaskCreationOptions.RunContinuationsAsynchronously);

    public string Url(string name) =>
        $"http://127.0.0.1:{((IPEndPoint)listener.LocalEndpoint).Port}/{Uri.EscapeDataString(name)}";

    public void Stall()
    {
        Held = New();
        stall = New();
    }

    public void Release()
    {
        stall?.TrySetResult();
        stall = null;
    }

    async Task AcceptAsync()
    {
        try
        {
            while (true)
            {
                var client = await listener.AcceptTcpClientAsync(stopped.Token);
                _ = AnswerAsync(client);
            }
        }
        catch (Exception e) when (e is OperationCanceledException or SocketException or ObjectDisposedException)
        {
        }
    }

    async Task AnswerAsync(TcpClient client)
    {
        using (client)
        {
            try
            {
                var socket = client.GetStream();
                var reader = new StreamReader(socket, Encoding.ASCII);
                var first = await reader.ReadLineAsync(stopped.Token);
                if (first is null) return;
                long from = 0;
                long? to = null;
                var ours = false;
                while (await reader.ReadLineAsync(stopped.Token) is { Length: > 0 } line)
                {
                    if (line.StartsWith("Range: bytes=", StringComparison.OrdinalIgnoreCase))
                    {
                        var parts = line["Range: bytes=".Length..].Split('-');
                        from = long.Parse(parts[0]);
                        if (parts[1].Length > 0) to = long.Parse(parts[1]);
                    }
                    if (line.StartsWith("User-Agent:", StringComparison.OrdinalIgnoreCase))
                        ours = line.EndsWith(Agent);
                }
                Interlocked.Increment(ref requests);
                if (!ours) Interlocked.Increment(ref others);

                if (stall is { } gate)
                {
                    Held.TrySetResult();
                    await gate.Task.WaitAsync(stopped.Token);
                }
                if (DelayMs > 0) await Task.Delay(DelayMs, stopped.Token);

                var path = Path.Combine(folder, Path.GetFileName(Uri.UnescapeDataString(first.Split(' ')[1])));
                await using var file = File.OpenRead(path);
                var last = Math.Min(to ?? file.Length - 1, file.Length - 1);
                if (from > last)
                {
                    await socket.WriteAsync(Encoding.ASCII.GetBytes(
                        $"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{file.Length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
                    return;
                }
                var length = last - from + 1;
                await socket.WriteAsync(Encoding.ASCII.GetBytes(
                    $"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{last}/{file.Length}\r\n" +
                    $"Content-Length: {length}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"));
                if (CutAt is { } cut) length = Math.Clamp(cut - from, 0, length);
                file.Position = from;
                var buffer = new byte[64 * 1024];
                while (length > 0)
                {
                    var read = await file.ReadAsync(buffer.AsMemory(0, (int)Math.Min(buffer.Length, length)), stopped.Token);
                    if (read == 0) break;
                    await socket.WriteAsync(buffer.AsMemory(0, read), stopped.Token);
                    length -= read;
                }
            }
            catch (Exception e) when (e is IOException or OperationCanceledException or SocketException)
            {
                // The other end went away, or the server stopped.
            }
        }
    }

    public void Dispose()
    {
        stopped.Cancel();
        listener.Stop();
    }
}
