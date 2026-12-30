using System.Runtime.InteropServices.WindowsRuntime;
using FFmpegInteropX;
using Windows.Storage.Streams;

namespace Playback;

/// <summary>
/// What can be checked without a desktop: the stream against the files, its cancel and its
/// errors, and whether FFmpegInteropX opens each file through it.
/// </summary>
static class SelfTest
{
    static readonly TimeSpan Deadline = TimeSpan.FromSeconds(30);

    public static async Task<int> RunAsync(string media, Report report)
    {
        var failures = 0;
        using var server = new RangeServer(media);
        using var client = HttpStream.NewClient();

        void Check(string name, bool ok, string? detail = null)
        {
            if (!ok) failures++;
            report.Line(new { check = name, ok, detail });
        }

        var files = Directory.GetFiles(media).Order(StringComparer.Ordinal).ToArray();
        foreach (var path in files)
        {
            var name = Path.GetFileName(path);
            var bytes = File.ReadAllBytes(path);
            var log = new StreamLog();
            using var stream = await HttpStream.OpenAsync(client, server.Url(name), log).WaitAsync(Deadline);

            var whole = new List<byte>();
            while (await Read(stream, 100_000) is { Length: > 0 } part) whole.AddRange(part);
            var same = whole.SequenceEqual(bytes);

            var random = new Random(1);
            for (var i = 0; i < 5; i++)
            {
                var at = random.Next(bytes.Length);
                stream.Seek((ulong)at);
                var part = await Read(stream, 300_000);
                same &= part.SequenceEqual(bytes.Skip(at).Take(300_000));
            }

            stream.Seek(10);
            using var clone = stream.CloneStream();
            clone.Seek(0);
            await Read(clone, 4);
            same &= stream.Position == 10 && clone.Position == (ulong)Math.Min(4, bytes.Length);
            Check($"stream {name}", same && stream.Size == (ulong)bytes.Length && log.Error is null,
                $"{log.Requests} requests, {log.Error}");

            string? opened = null, failed = null;
            var hresult = 0;
            try
            {
                stream.Seek(0);
                using var source = await FFmpegMediaSource.CreateFromStreamAsync(stream, new MediaSourceConfig())
                    .AsTask().WaitAsync(Deadline);
                opened = $"{source.CurrentVideoStream?.CodecName} {source.CurrentAudioStream?.CodecName} " +
                    $"{source.Duration.TotalSeconds:0.0}s, {source.AudioStreams.Count} sound, {source.SubtitleStreams.Count} subtitle";
                source.CreateMediaPlaybackItem();
            }
            catch (Exception e)
            {
                failed = e.Message;
                hresult = e.HResult;
            }
            report.Line(new { open = name, opened, error = failed, hresult = $"0x{hresult:X8}", streamError = log.Error });
        }

        var big = files.MaxBy(f => new FileInfo(f).Length)!;
        var bigName = Path.GetFileName(big);
        var half = new FileInfo(big).Length / 2;
        {
            // A read that waits for the server can be cancelled.
            var log = new StreamLog();
            using var stream = await HttpStream.OpenAsync(client, server.Url(bigName), log).WaitAsync(Deadline);
            server.Stall();
            stream.Seek((ulong)half);
            using var cancel = new CancellationTokenSource();
            var buffer = new Windows.Storage.Streams.Buffer(1000);
            var read = stream.ReadAsync(buffer, 1000, InputStreamOptions.None).AsTask(cancel.Token);
            await server.Held.Task.WaitAsync(Deadline);
            var pending = !read.IsCompleted;
            cancel.Cancel();
            var cancelled = false;
            try { await read.WaitAsync(Deadline); }
            catch (OperationCanceledException) { cancelled = true; }
            Check("a stalled read is cancelled", pending && cancelled);
            server.Release();
            var after = await Read(stream, 1000);
            Check("and reads once released", after.Length == 1000);
        }
        {
            // A connection that breaks ends the read in an error.
            var log = new StreamLog();
            server.CutAt = half;
            using var stream = await HttpStream.OpenAsync(client, server.Url(bigName), log).WaitAsync(Deadline);
            stream.Seek((ulong)half);
            var hresult = 0;
            try { await Read(stream, 1000); }
            catch (Exception e) { hresult = e.HResult == 0 ? -1 : e.HResult; }
            Check("a cut answer is an error", hresult != 0 && log.Error is not null, $"0x{hresult:X8} {log.Error}");
            server.CutAt = null;
        }
        Check("only the stream asked the server", server.OtherRequests == 0, $"{server.Requests} requests");
        report.Line(new { done = true, failures });
        return failures == 0 ? 0 : 1;
    }

    static async Task<byte[]> Read(IRandomAccessStream stream, uint count)
    {
        var buffer = new Windows.Storage.Streams.Buffer(count);
        var result = await stream.ReadAsync(buffer, count, InputStreamOptions.None).AsTask().WaitAsync(Deadline);
        return result.ToArray();
    }
}
