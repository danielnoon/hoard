// Plays a good file, the damaged one, one whose stream breaks midway and one that is no
// video through LibVLC and a stream of ours, with no window and no sound card, and prints
// one JSON line for each: Vlc.exe <media folder>.
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text.Json;
using LibVLCSharp.Shared;

const string Good = "22-h264-flac.mkv", Damaged = "10-damaged.mp4", Text = "11-not-a-video.mp4";

Core.Initialize();
using var vlc = new LibVLC("--vout=dummy", "--aout=adummy", "--verbose=1");
var said = new ConcurrentQueue<string>();
vlc.Log += (_, e) => { if (e.Level >= LogLevel.Warning) said.Enqueue($"{e.Level} {e.Module}: {e.Message}"); };
Console.WriteLine(JsonSerializer.Serialize(new { libvlc = vlc.Version }));

foreach (var (what, name, cut) in new[] { ("good", Good, false), ("damaged", Damaged, false), ("cut", Good, true), ("not a video", Text, false) })
{
    said.Clear();
    var events = new ConcurrentQueue<string>();
    var clock = Stopwatch.StartNew();
    var over = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
    using var file = File.OpenRead(Path.Combine(args[0], name));
    using var stream = new Breaking(file, cut ? file.Length / 2 : long.MaxValue);
    using var input = new StreamMediaInput(stream);
    using var media = new Media(vlc, input);
    using var player = new MediaPlayer(media);
    long last = 0;
    void Note(string text) => events.Enqueue($"{clock.ElapsedMilliseconds} ms {text}");
    player.TimeChanged += (_, e) => last = e.Time;
    player.Playing += (_, _) => Note("Playing");
    player.EncounteredError += (_, _) => { Note("EncounteredError"); over.TrySetResult("error"); };
    player.EndReached += (_, _) => { Note("EndReached"); over.TrySetResult("end"); };
    player.Play();
    string result;
    try { result = await over.Task.WaitAsync(TimeSpan.FromSeconds(35)); }
    catch (TimeoutException) { result = "timeout"; }
    var ran = clock.ElapsedMilliseconds;
    var s = media.Statistics;
    Console.WriteLine(JsonSerializer.Serialize(new
    {
        what, name, result, ranMs = ran, lastTimeMs = last, lengthMs = player.Length, streamError = stream.Error,
        shown = s.DisplayedPictures, lost = s.LostPictures, decoded = s.DecodedVideo,
        demuxCorrupted = s.DemuxCorrupted, demuxDiscontinuity = s.DemuxDiscontinuity,
        events, saidCount = said.Count, said = said.Distinct().Take(12),
    }));
    player.Stop();
}

/// <summary>A file's stream that fails for good at an offset.</summary>
sealed class Breaking(Stream inner, long at) : Stream
{
    public string? Error { get; private set; }
    public override int Read(byte[] buffer, int offset, int count)
    {
        if (inner.Position >= at)
        {
            Error = "broken";
            throw new IOException(Error);
        }
        return inner.Read(buffer, offset, (int)Math.Min(count, at - inner.Position));
    }
    public override long Seek(long offset, SeekOrigin origin) => inner.Seek(offset, origin);
    public override bool CanRead => true;
    public override bool CanSeek => true;
    public override bool CanWrite => false;
    public override long Length => inner.Length;
    public override long Position { get => inner.Position; set => inner.Position = value; }
    public override void Flush() { }
    public override void SetLength(long value) => throw new NotSupportedException();
    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
}
