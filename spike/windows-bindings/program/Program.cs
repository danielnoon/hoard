// The throwaway program of the slice spike-windows-bindings: Bindings <hoard-server.exe>.
// Its report is its test: a line for each check, PASS or FAIL.
using Bindings;
using Hoard.Core;
using Hoard.Spike;

var scratch = Path.Combine(Path.GetTempPath(), $"hoard-spike-{Guid.NewGuid():N}");
Directory.CreateDirectory(scratch);
var report = new Report();

using (var server = new Server(args[0], Path.Combine(scratch, "library"))) {
    await new Checks(report, server, scratch).Run();
    await report.Check("server-ends", async () => {
        Report.Same(0, await server.Stop(), "the server's status");
    });
}
Console.WriteLine("NAMES");
Names.Print(report);
report.PrintNotes();
Console.WriteLine($"{report.Passed} passed, {report.Failed} failed");
// run.ps1 times the exit from this line.
Console.WriteLine("LAST CHECK DONE");
