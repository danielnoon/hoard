using System.Runtime.InteropServices;
using System.Text.Json;
using Microsoft.Win32;
using Windows.Devices.Enumeration;
using Windows.Management.Deployment;

namespace Playback;

/// <summary>One JSON value a line, written as it comes, so that a crash leaves what was known.</summary>
sealed class Report : IDisposable
{
    readonly StreamWriter writer;

    public Report(string path)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(path))!);
        writer = new StreamWriter(path) { AutoFlush = true };
    }

    public void Line(object value)
    {
        lock (writer) writer.WriteLine(JsonSerializer.Serialize(value));
    }

    public void Dispose() => writer.Dispose();

    /// <summary>The machine and the FFmpeg that is loaded.</summary>
    public async Task HeaderAsync(string decoderMode)
    {
        using var current = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        // The registry still says Windows 10 on Windows 11: the build number tells them apart.
        var windows = $"{(Environment.OSVersion.Version.Build >= 22000 ? "Windows 11 or Server" : current?.GetValue("ProductName"))} {current?.GetValue("EditionID")} {current?.GetValue("DisplayVersion")} " +
            $"build {current?.GetValue("CurrentBuildNumber")}.{current?.GetValue("UBR")}";

        var graphics = new List<string>();
        using (var adapters = Registry.LocalMachine.OpenSubKey(
            @"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
        {
            foreach (var name in adapters?.GetSubKeyNames().Where(n => n.All(char.IsDigit)) ?? [])
            {
                using var adapter = adapters!.OpenSubKey(name);
                graphics.Add($"{adapter?.GetValue("DriverDesc")} {adapter?.GetValue("DriverVersion")}");
            }
        }

        var audio = new List<string>();
        var codecs = new List<string>();
        var errors = new List<string>();
        try
        {
            var devices = await DeviceInformation.FindAllAsync(DeviceClass.AudioRender);
            audio.AddRange(devices.Select(d => d.Name));
        }
        catch (Exception e) { errors.Add($"audio: {e.Message}"); }
        try
        {
            foreach (var package in new PackageManager().FindPackagesForUser(""))
            {
                var name = package.Id.Name;
                if (name.Contains("Extension") && (name.Contains("Video") || name.Contains("Media") || name.Contains("Image")))
                {
                    var v = package.Id.Version;
                    codecs.Add($"{name} {v.Major}.{v.Minor}.{v.Build}.{v.Revision}");
                }
            }
        }
        catch (Exception e) { errors.Add($"packages: {e.Message}"); }

        object? ffmpeg = null;
        try { ffmpeg = Ffmpeg(); }
        catch (Exception e) { errors.Add($"ffmpeg: {e.Message}"); }

        Line(new { windows, graphics, audio, codecExtensions = codecs, decoderMode, ffmpeg, errors });
    }

    static object Ffmpeg()
    {
        var encoders = new[] { "libsvtav1", "libopus", "libwebp_anim", "flac", "libx264" }
            .ToDictionary(n => n, n => avcodec_find_encoder_by_name(n) != 0);
        var dlls = Directory.GetFiles(AppContext.BaseDirectory, "*.dll")
            .Where(f => Path.GetFileName(f) is var n && (n.StartsWith("av") || n.StartsWith("sw")) && n.Contains('-'))
            .ToDictionary(f => Path.GetFileName(f), f => new FileInfo(f).Length);
        return new
        {
            version = Marshal.PtrToStringAnsi(av_version_info()),
            license = Marshal.PtrToStringAnsi(avutil_license()),
            configuration = Marshal.PtrToStringAnsi(avutil_configuration()),
            encoders,
            dlls,
        };
    }

    [DllImport("avutil-60")] static extern nint av_version_info();
    [DllImport("avutil-60")] static extern nint avutil_license();
    [DllImport("avutil-60")] static extern nint avutil_configuration();
    [DllImport("avcodec-62")] static extern nint avcodec_find_encoder_by_name([MarshalAs(UnmanagedType.LPStr)] string name);
}
