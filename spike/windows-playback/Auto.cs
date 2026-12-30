using System.Diagnostics;
using Microsoft.UI.Windowing;
using Windows.Media.Control;
using Windows.Media.Core;
using Windows.Media.Playback;

namespace Playback;

/// <summary>
/// Goes through the list by itself and then through what the player gives the app. Every wait
/// is for an event of the player, and <see cref="Deadline"/> counts as failure.
/// </summary>
sealed class Auto(MainWindow window, RangeServer server, Options options, Report report)
{
    static readonly TimeSpan Deadline = TimeSpan.FromSeconds(30);
    static readonly double[] Seeks = [15, 3, 10.5];
    const string Tracks = "31-h264-two-sounds-two-subtitles.mkv";
    const string Plain = "22-h264-flac.mkv";

    readonly string pictures = Path.ChangeExtension(options.Auto!, ".pictures");

    // What the player has said of the file it has now.
    readonly Stopwatch clock = new();
    readonly List<string> events = [];
    string? failure;
    int failureCode;
    bool ended;
    TimeSpan? landed;
    event Action? Changed;

    // How long the window's thread went without a turn, at most, since the last Reset.
    readonly Microsoft.UI.Xaml.DispatcherTimer pulse = new() { Interval = TimeSpan.FromMilliseconds(50) };
    readonly Stopwatch sincePulse = Stopwatch.StartNew();
    long longestFreezeMs;

    MediaPlayer Player => window.Player;
    MediaPlaybackSession Session => window.Player.PlaybackSession;
    double Position => Session.Position.TotalSeconds;

    public async Task RunAsync()
    {
        await report.HeaderAsync(options.Software ? "ForceFFmpegSoftwareDecoder" : "default");
        Listen();
        pulse.Tick += (_, _) => Pulse();
        pulse.Start();

        var names = Directory.GetFiles(options.Media).Select(f => Path.GetFileName(f)).Where(options.Has).Order(StringComparer.Ordinal).ToList();
        foreach (var name in names) await FileAsync(name);

        await BehaviourAsync("tracks", TracksAsync);
        await BehaviourAsync("speed", SpeedAsync);
        await BehaviourAsync("repeat", RepeatAsync);
        await BehaviourAsync("stall", StallAsync);
        await BehaviourAsync("closeWhileStalled", CloseWhileStalledAsync);
        await BehaviourAsync("cut", CutAsync);
        await BehaviourAsync("damagedStrict", DamagedStrictAsync);
        await BehaviourAsync("minimised", MinimisedAsync);
        await BehaviourAsync("mediaControls", MediaControlsAsync);
        window.Stop();
        report.Line(new { done = true, serverRequests = server.Requests, requestsNotFromTheStream = server.OtherRequests });
    }

    // The player raises these off the window's thread.
    void Listen()
    {
        void Note(string what)
        {
            lock (events) events.Add($"{clock.ElapsedMilliseconds} ms {what}");
            Changed?.Invoke();
        }
        Player.MediaFailed += (_, e) =>
        {
            failure = $"{e.Error}: {e.ErrorMessage}";
            failureCode = e.ExtendedErrorCode?.HResult ?? 0;
            Note("MediaFailed");
        };
        Player.MediaEnded += (_, _) => { ended = true; Note("MediaEnded"); };
        Player.MediaOpened += (_, _) => Note("MediaOpened");
        Session.PlaybackStateChanged += (s, _) => Note($"state {s.PlaybackState}");
        Session.BufferingStarted += (_, _) => Note("BufferingStarted");
        Session.BufferingEnded += (_, _) => Note("BufferingEnded");
        Session.SeekCompleted += (s, _) => { landed = s.Position; Note($"SeekCompleted at {s.Position.TotalSeconds:0.000}"); };
        Session.PositionChanged += (_, _) => Changed?.Invoke();
    }

    long Pulse()
    {
        longestFreezeMs = Math.Max(longestFreezeMs, sincePulse.ElapsedMilliseconds);
        sincePulse.Restart();
        return longestFreezeMs;
    }

    void Reset()
    {
        Pulse();
        longestFreezeMs = 0;
        failure = null;
        failureCode = 0;
        ended = false;
        lock (events) events.Clear();
        clock.Restart();
    }

    string[] Events()
    {
        lock (events) return [.. events];
    }

    /// <summary>Waits until the condition holds: "ok", or "failed", "ended" or "timeout".</summary>
    async Task<string> WaitAsync(Func<bool> condition, TimeSpan? deadline = null)
    {
        var done = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
        void Look()
        {
            if (failure is not null) done.TrySetResult("failed");
            else if (condition()) done.TrySetResult("ok");
            else if (ended) done.TrySetResult("ended");
        }
        Changed += Look;
        try
        {
            Look();
            return await done.Task.WaitAsync(deadline ?? Deadline);
        }
        catch (TimeoutException)
        {
            return "timeout";
        }
        finally
        {
            Changed -= Look;
        }
    }

    Task<string> AdvanceAsync(double seconds)
    {
        var from = Position;
        return WaitAsync(() => Position >= from + seconds);
    }

    async Task<MainWindow.Opened> PlayAsync(string name, StreamLog log, double seconds = 2)
    {
        window.Stop();
        Reset();
        var opened = await window.OpenAsync(name, log, Deadline);
        Player.Play();
        var result = await WaitAsync(() => Position >= seconds);
        if (result != "ok") throw new InvalidOperationException($"{name} did not play {seconds} s: {result} {failure}");
        return opened;
    }

    async Task FileAsync(string name)
    {
        report.Line(new { starting = name });
        var log = new StreamLog();
        var seeks = new List<object>();
        string stage = "open", result = "failed";
        string? error = null, atEnd = null;
        var code = 0;
        long openMs = 0;
        var sawBlack = false;
        object? streams = null;
        try
        {
            window.Stop();
            Reset();
            var opened = await window.OpenAsync(name, log, Deadline);
            openMs = clock.ElapsedMilliseconds;
            Player.Play();
            stage = "play";
            var played = await WaitAsync(() => Position >= 2);
            if (played != "ok") throw new InvalidOperationException($"the position did not reach 2 s: {played}");

            stage = "seek";
            foreach (var target in Seeks)
            {
                landed = null;
                var before = clock.ElapsedMilliseconds;
                Session.Position = TimeSpan.FromSeconds(target);
                var sought = await WaitAsync(() => landed is not null);
                var ms = clock.ElapsedMilliseconds - before;
                var at = landed?.TotalSeconds;
                var advanced = sought == "ok" ? await WaitAsync(() => Position >= at + 0.5) : sought;
                string? picture = $"{name}-seek{target}.png";
                bool? black = null;
                try { black = await WindowPicture.SaveAsync(WinRT.Interop.WindowNative.GetWindowHandle(window), Path.Combine(pictures, picture)); }
                catch (Exception e) { picture = e.Message; }
                seeks.Add(new { target, landed = at, ms, advanced, picture, black });
                sawBlack |= black == true;
                if (advanced != "ok") throw new InvalidOperationException($"after the seek to {target} s: {advanced}");
            }
            result = sawBlack && opened.Source.CurrentVideoStream is not null ? "no picture" : "played";

            // A file made for trouble is played out, to see how it ends.
            if (name.Contains("damaged")) atEnd = await WaitAsync(() => ended);

            var video = opened.Source.CurrentVideoStream;
            var sound = opened.Source.CurrentAudioStream;
            streams = new
            {
                video = video is null ? null : new
                {
                    codec = video.CodecName,
                    engine = video.DecoderEngine.ToString(),
                    hardware = video.HardwareDecoderStatus.ToString(),
                },
                sound = sound is null ? null : new { codec = sound.CodecName, engine = sound.DecoderEngine.ToString() },
            };
        }
        catch (Exception e)
        {
            error = failure ?? e.Message;
            code = failure is null ? e.HResult : failureCode;
        }
        var messages = Events();
        var freeze = Pulse();
        window.Stop();
        using var process = Process.GetCurrentProcess();
        report.Line(new
        {
            file = name,
            result,
            stage,
            error,
            hresult = error is null ? null : $"0x{code:X8}",
            openMs,
            seeks,
            atEnd,
            streams,
            requests = log.Requests,
            bytes = log.Bytes,
            streamError = log.Error,
            readsOnWindowThread = log.ReadsOnWindowThread,
            longestFreezeMs = freeze,
            privateMemory = process.PrivateMemorySize64,
            events = messages,
        });
    }

    async Task BehaviourAsync(string name, Func<Task<object>> behaviour)
    {
        if (!options.Has(name)) return;
        report.Line(new { starting = name });
        try
        {
            report.Line(new { behaviour = name, found = await behaviour() });
        }
        catch (Exception e)
        {
            report.Line(new { behaviour = name, error = e.Message, hresult = $"0x{e.HResult:X8}", events = Events() });
        }
        finally
        {
            server.Release();
            server.CutAt = null;
            Player.IsLoopingEnabled = false;
            Session.PlaybackRate = 1;
        }
    }

    async Task<object> TracksAsync()
    {
        var opened = await PlayAsync(Tracks, new StreamLog());
        var item = opened.Item;
        var sounds = item.AudioTracks.Select(t => $"{t.Language} {t.Label}").ToArray();
        var subtitles = item.TimedMetadataTracks.Select(t => $"{t.Language} {t.Label}").ToArray();

        var soundSwitches = new List<object>();
        for (var i = item.AudioTracks.Count - 1; i >= 0; i--)
        {
            item.AudioTracks.SelectedIndex = i;
            var advanced = await AdvanceAsync(1);
            soundSwitches.Add(new { to = i, advanced, selected = item.AudioTracks.SelectedIndex, language = opened.Source.CurrentAudioStream?.Language });
        }

        var cues = new List<object>();
        for (var i = 0; i < item.TimedMetadataTracks.Count; i++)
        {
            var track = item.TimedMetadataTracks[i];
            string? text = null;
            void Entered(TimedMetadataTrack _, MediaCueEventArgs e)
            {
                if (e.Cue is TimedTextCue cue) text = string.Join(" / ", cue.Lines.Select(l => l.Text));
                Changed?.Invoke();
            }
            // From the start, so that a cue of this track is still to come.
            Session.Position = TimeSpan.Zero;
            track.CueEntered += Entered;
            item.TimedMetadataTracks.SetPresentationMode((uint)i, TimedMetadataTrackPresentationMode.PlatformPresented);
            var shown = await WaitAsync(() => text is not null);
            // A second into it, for the picture to have it if anything draws it.
            await AdvanceAsync(1);
            var picture = $"subtitle-{i}.png";
            try { await WindowPicture.SaveAsync(WinRT.Interop.WindowNative.GetWindowHandle(window), Path.Combine(pictures, picture)); }
            catch (Exception e) { picture = e.Message; }
            item.TimedMetadataTracks.SetPresentationMode((uint)i, TimedMetadataTrackPresentationMode.Disabled);
            track.CueEntered -= Entered;
            cues.Add(new { track = i, shown, text, picture });
        }
        var subtitlesAfter = item.TimedMetadataTracks.Select(t => $"{t.Language} {t.Label}").ToArray();
        return new { sounds, subtitles, soundSwitches, cues, subtitlesAfter };
    }

    async Task<object> SpeedAsync()
    {
        await PlayAsync(Plain, new StreamLog(), 1);
        var found = new List<object>();
        foreach (var rate in new[] { 0.5, 2.0 })
        {
            Session.Position = TimeSpan.FromSeconds(2);
            Session.PlaybackRate = rate;
            // Timed from a position the player has reached at the new rate.
            await WaitAsync(() => Position is >= 3 and < 8);
            var from = Position;
            var watch = Stopwatch.StartNew();
            var result = await WaitAsync(() => Position >= from + 3);
            found.Add(new { asked = rate, reported = Session.PlaybackRate, measured = (Position - from) / watch.Elapsed.TotalSeconds, result });
        }
        return found;
    }

    async Task<object> RepeatAsync()
    {
        await PlayAsync(Plain, new StreamLog(), 1);
        Player.IsLoopingEnabled = true;
        Session.Position = TimeSpan.FromSeconds(18);
        var reached = await WaitAsync(() => Position >= 18.5);
        var wrapped = await WaitAsync(() => Position < 5);
        var goesOn = wrapped == "ok" ? await AdvanceAsync(1) : wrapped;
        return new { reached, wrapped, goesOn, ended };
    }

    async Task<object> StallAsync()
    {
        // What the player says while the server answers nothing, first as playback runs out
        // of what was read, then after a seek to what was not.
        var found = new Dictionary<string, object>();
        foreach (var seek in new[] { false, true })
        {
            var log = new StreamLog();
            await PlayAsync(Plain, log, 1);
            Reset();
            server.Stall();
            // From another thread: the window's may be the one held.
            var release = Task.Run(async () => { await Task.Delay(10_000); server.Release(); });
            if (seek) Session.Position = TimeSpan.FromSeconds(15);
            var waiting = await WaitAsync(
                () => Session.PlaybackState is MediaPlaybackState.Buffering or MediaPlaybackState.Opening,
                TimeSpan.FromSeconds(8));
            var state = Session.PlaybackState.ToString();
            var at = Position;
            await release;
            var goesOn = await WaitAsync(() => Position >= (seek ? 15 : at) + 1);
            found[seek ? "onSeek" : "playing"] = new { waiting, state, at, goesOn, readsOnWindowThread = log.ReadsOnWindowThread, longestFreezeMs = Pulse(), events = Events() };
        }
        return found;
    }

    /// <summary>How long leaving a file takes while the server answers nothing.</summary>
    async Task<object> CloseWhileStalledAsync()
    {
        await PlayAsync(Plain, new StreamLog(), 1);
        server.Stall();
        Session.Position = TimeSpan.FromSeconds(15);
        await server.Held.Task.WaitAsync(Deadline);
        var watch = Stopwatch.StartNew();
        window.Stop();
        var ms = watch.ElapsedMilliseconds;
        server.Release();
        await PlayAsync(Plain, new StreamLog());
        return new { closeMs = ms, nextPlays = true };
    }

    async Task<object> CutAsync()
    {
        var log = new StreamLog();
        server.CutAt = new FileInfo(Path.Combine(options.Media, Plain)).Length / 2;
        var result = "opened";
        string? error = null;
        try
        {
            window.Stop();
            Reset();
            await window.OpenAsync(Plain, log, Deadline);
            Player.Play();
            result = await WaitAsync(() => ended);
        }
        catch (Exception e)
        {
            result = "did not open";
            error = $"0x{e.HResult:X8} {e.Message}";
        }
        var found = new
        {
            result,
            position = Position,
            duration = Session.NaturalDuration.TotalSeconds,
            playerError = failure,
            hresult = failure is null ? null : $"0x{failureCode:X8}",
            error,
            streamError = log.Error,
            events = Events(),
        };
        server.CutAt = null;
        await PlayAsync(Plain, new StreamLog());
        return new { found, nextPlays = true };
    }

    /// <summary>The damaged file played through from its start with no broken packet passed over.</summary>
    async Task<object> DamagedStrictAsync()
    {
        var log = new StreamLog();
        window.Stop();
        Reset();
        await window.OpenAsync("10-damaged.mp4", log, Deadline, skipErrors: 0);
        Player.Play();
        var result = await WaitAsync(() => ended);
        return new
        {
            result,
            position = Position,
            duration = Session.NaturalDuration.TotalSeconds,
            playerError = failure,
            streamError = log.Error,
            events = Events(),
        };
    }

    async Task<object> MinimisedAsync()
    {
        await PlayAsync(Plain, new StreamLog(), 1);
        var presenter = (OverlappedPresenter)window.AppWindow.Presenter;
        presenter.Minimize();
        try
        {
            var state = presenter.State.ToString();
            var advanced = await AdvanceAsync(4);
            return new { state, advanced, playback = Session.PlaybackState.ToString() };
        }
        finally
        {
            presenter.Restore();
        }
    }

    async Task<object> MediaControlsAsync()
    {
        await PlayAsync(Plain, new StreamLog(), 1);
        var manager = await GlobalSystemMediaTransportControlsSessionManager.RequestAsync();
        // Nothing announces that this program's session is filled in: look until it is.
        var watch = Stopwatch.StartNew();
        GlobalSystemMediaTransportControlsSession? ours = null;
        while (ours is null && watch.Elapsed < Deadline)
        {
            foreach (var session in manager.GetSessions())
            {
                var media = await session.TryGetMediaPropertiesAsync();
                if (media?.Title == Plain) ours = session;
            }
            if (ours is null) await Task.Delay(50);
        }
        if (ours is null) return new { session = (string?)null, sessions = manager.GetSessions().Count };
        var info = ours.GetPlaybackInfo();
        var pause = await ours.TryPauseAsync();
        var paused = await WaitAsync(() => Session.PlaybackState == MediaPlaybackState.Paused);
        var play = await ours.TryPlayAsync();
        var playing = await WaitAsync(() => Session.PlaybackState == MediaPlaybackState.Playing);
        return new
        {
            session = ours.SourceAppUserModelId,
            status = info.PlaybackStatus.ToString(),
            canPlay = info.Controls.IsPlayEnabled,
            canPause = info.Controls.IsPauseEnabled,
            pause,
            paused,
            play,
            playing,
        };
    }
}
