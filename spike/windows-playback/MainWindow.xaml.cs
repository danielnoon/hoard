using FFmpegInteropX;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Media;
using Windows.Media.Playback;

namespace Playback;

public sealed partial class MainWindow : Window
{
    readonly Options options;
    readonly RangeServer server;
    readonly HttpClient client = HttpStream.NewClient();
    readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromMilliseconds(250) };
    string lastError = "";
    Opened? current;

    internal MainWindow(Options options)
    {
        this.options = options;
        server = new RangeServer(options.Media);
        InitializeComponent();
        Title = "Playback spike";
        Files.ItemsSource = Directory.GetFiles(options.Media).Select(Path.GetFileName)
            .Order(StringComparer.Ordinal).ToList();

        Player = new MediaPlayer();
        Element.SetMediaPlayer(Player);
        Player.MediaFailed += (_, e) => DispatcherQueue.TryEnqueue(() =>
            lastError = $"failed: {e.Error} 0x{e.ExtendedErrorCode?.HResult:X8} {e.ErrorMessage}");

        timer.Tick += (_, _) => ShowStatus();
        timer.Start();
        Closed += (_, _) =>
        {
            timer.Stop();
            Stop();
            Player.Dispose();
            server.Dispose();
            client.Dispose();
        };
        if (options.Auto is { } report) Element.Loaded += async (_, _) => await AutoAsync(report);
    }

    internal MediaPlayer Player { get; }

    async Task AutoAsync(string path)
    {
        using var report = new Report(path);
        try
        {
            await new Auto(this, server, options, report).RunAsync();
        }
        catch (Exception e)
        {
            report.Line(new { crashed = e.ToString() });
            Environment.ExitCode = 1;
        }
        Close();
    }

    internal void Failed(Exception e)
    {
        lastError = $"unhandled: {e.Message}";
        ShowStatus();
    }

    internal sealed record Opened(string Name, FFmpegMediaSource Source, MediaPlaybackItem Item, HttpStream Stream, StreamLog Log)
    {
        // Read once: asking the source again waits for its lock, which it holds while it reads.
        public string Streams { get; } = $"{Source.CurrentVideoStream?.CodecName} {Source.CurrentAudioStream?.CodecName}";
    }

    /// <summary>
    /// Opens a file of the list through the spike's stream and hands it to the player. The
    /// source is kept in <see cref="current"/> for as long as it plays.
    /// </summary>
    internal async Task<Opened> OpenAsync(string name, StreamLog log, TimeSpan deadline, int? skipErrors = null)
    {
        Stop();
        var stream = await HttpStream.OpenAsync(client, server.Url(name), log).WaitAsync(deadline);
        var config = new MediaSourceConfig();
        if (options.Software) config.Video.VideoDecoderMode = VideoDecoderMode.ForceFFmpegSoftwareDecoder;
        if (skipErrors is { } most) config.General.SkipErrors = (uint)most;
        var source = await FFmpegMediaSource.CreateFromStreamAsync(stream, config, AppWindow.Id.Value)
            .AsTask().WaitAsync(deadline);
        var item = source.CreateMediaPlaybackItem();
        var shown = item.GetDisplayProperties();
        shown.Type = source.CurrentVideoStream is null ? MediaPlaybackType.Music : MediaPlaybackType.Video;
        if (source.CurrentVideoStream is null) shown.MusicProperties.Title = name;
        else shown.VideoProperties.Title = name;
        item.ApplyDisplayProperties(shown);
        current = new Opened(name, source, item, stream, log);
        Player.Source = item;
        return current;
    }

    internal void Stop()
    {
        Player.Source = null;
        // The stream first: a read it is waiting for ends, and the source's lock is let go.
        current?.Stream.Dispose();
        current?.Source.Dispose();
        current = null;
    }

    void ShowStatus()
    {
        var session = Player.PlaybackSession;
        Status.Text = current is null
            ? lastError
            : $"{current.Name}  {session.PlaybackState}  {session.Position:mm\\:ss\\.f} / {session.NaturalDuration:mm\\:ss\\.f}  " +
              $"x{session.PlaybackRate}  {current.Streams}  " +
              $"{current.Log.Requests} requests  {current.Log.Error}  {lastError}";
    }

    async void Files_ItemClick(object sender, ItemClickEventArgs e)
    {
        lastError = "";
        try
        {
            await OpenAsync((string)e.ClickedItem, new StreamLog(), TimeSpan.FromSeconds(30));
            Player.Play();
        }
        catch (Exception error)
        {
            lastError = $"{e.ClickedItem} did not open: 0x{error.HResult:X8} {error.Message}";
        }
        ShowStatus();
    }

    void Play_Click(object sender, RoutedEventArgs e) => Player.Play();
    void Pause_Click(object sender, RoutedEventArgs e) => Player.Pause();
    void Back_Click(object sender, RoutedEventArgs e) => SeekBy(-10);
    void Forward_Click(object sender, RoutedEventArgs e) => SeekBy(10);
    void Fifteen_Click(object sender, RoutedEventArgs e) => Player.PlaybackSession.Position = TimeSpan.FromSeconds(15);

    void SeekBy(int seconds)
    {
        var to = Player.PlaybackSession.Position + TimeSpan.FromSeconds(seconds);
        Player.PlaybackSession.Position = to < TimeSpan.Zero ? TimeSpan.Zero : to;
    }

    void Speed_Click(object sender, RoutedEventArgs e)
    {
        var session = Player.PlaybackSession;
        session.PlaybackRate = session.PlaybackRate switch { 1 => 2, 2 => 0.5, _ => 1 };
    }

    void Repeat_Click(object sender, RoutedEventArgs e) => Player.IsLoopingEnabled = Repeat.IsChecked == true;

    void Track_Click(object sender, RoutedEventArgs e)
    {
        if (current?.Item.AudioTracks is { Count: > 0 } tracks)
            tracks.SelectedIndex = (tracks.SelectedIndex + 1) % tracks.Count;
    }

    // Each click shows the next subtitle track, and after the last none.
    void Subtitle_Click(object sender, RoutedEventArgs e)
    {
        if (current?.Item.TimedMetadataTracks is not { Count: > 0 } tracks) return;
        var shown = -1;
        for (var i = 0; i < tracks.Count; i++)
        {
            if (tracks.GetPresentationMode((uint)i) == TimedMetadataTrackPresentationMode.PlatformPresented) shown = i;
            tracks.SetPresentationMode((uint)i, TimedMetadataTrackPresentationMode.Disabled);
        }
        if (shown + 1 < tracks.Count)
            tracks.SetPresentationMode((uint)(shown + 1), TimedMetadataTrackPresentationMode.PlatformPresented);
    }

    void Stall_Click(object sender, RoutedEventArgs e)
    {
        if (Stall.IsChecked == true) server.Stall();
        else server.Release();
    }
}
