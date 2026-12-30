using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace Playback;

/// <summary>What the command line asks for.</summary>
sealed record Options(string Media, string? Auto, string? SelfTest, bool Software, string[] Only)
{
    public static Options Parse(string[] args)
    {
        string? Value(string name) =>
            Text(name) is { } text ? Path.GetFullPath(text) : null;
        string? Text(string name) =>
            Array.IndexOf(args, name) is >= 0 and var i && i + 1 < args.Length ? args[i + 1] : null;
        return new Options(
            Value("--media") ?? Path.Combine(AppContext.BaseDirectory, "media"),
            Value("--auto"), Value("--selftest"), args.Contains("--software"),
            Text("--only")?.Split(',') ?? []);
    }

    /// <summary>Whether --only, a list of beginnings of names, lets this file or behaviour through.</summary>
    public bool Has(string name) => Only.Length == 0 || Only.Any(name.StartsWith);
}

static class Program
{
    [STAThread]
    static int Main(string[] args)
    {
        var options = Options.Parse(args);
        if (options.SelfTest is { } path)
        {
            using var report = new Report(path);
            try
            {
                return Task.Run(async () =>
                {
                    await report.HeaderAsync("no window");
                    return await SelfTest.RunAsync(options.Media, report);
                }).GetAwaiter().GetResult();
            }
            catch (Exception e)
            {
                report.Line(new { crashed = e.ToString() });
                return 2;
            }
        }

        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(_ =>
        {
            SynchronizationContext.SetSynchronizationContext(
                new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            new App(options);
        });
        return Environment.ExitCode;
    }
}
