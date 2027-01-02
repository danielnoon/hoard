using System.Diagnostics;

namespace Bindings;

/// The bundled server on a scratch library, as the app will start it.
sealed class Server : IDisposable {
    readonly Process process;
    public string Pipe { get; }

    public Server(string program, string library) {
        Pipe = $@"\\.\pipe\hoard-spike-{Guid.NewGuid():N}";
        var start = new ProcessStartInfo(program) {
            RedirectStandardInput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in new[] {
            "serve", "--library", library, "--local-only", "--stop-when-stdin-closes", "--socket", Pipe,
        }) start.ArgumentList.Add(argument);
        process = Process.Start(start)!;
        process.ErrorDataReceived += (_, line) => { if (line.Data is { } text) Console.Error.WriteLine($"server: {text}"); };
        process.BeginErrorReadLine();
    }

    public bool Exited => process.HasExited;

    /// Closes its standard input, and waits for it to exit.
    public async Task<int> Stop() {
        process.StandardInput.Close();
        await process.WaitForExitAsync().WaitAsync(Report.Hang);
        return process.ExitCode;
    }

    /// Ends it if it has not ended.
    public void Dispose() {
        if (!process.HasExited) process.Kill();
        process.Dispose();
    }
}
