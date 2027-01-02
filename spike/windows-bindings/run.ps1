# Runs the program against target\debug\hoard-server.exe.
# Fails when a check does. Its report is out\report.txt.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$out = Join-Path $here 'out'
New-Item -ItemType Directory -Force -Path $out | Out-Null

$sdk = Join-Path $env:USERPROFILE 'dotnet'
if (Test-Path (Join-Path $sdk 'dotnet.exe')) { $env:DOTNET_ROOT = $sdk }

$server = (Resolve-Path (Join-Path $here '..\..\target\debug\hoard-server.exe')).Path
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = Join-Path $out 'program\Bindings.exe'
$start.Arguments = "`"$server`""
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$process = [System.Diagnostics.Process]::Start($start)

$report = New-Object System.Collections.Generic.List[string]
$clock = New-Object System.Diagnostics.Stopwatch
while ($null -ne ($line = $process.StandardOutput.ReadLine())) {
    if ($line -eq 'LAST CHECK DONE') { $clock.Start(); break }
    Write-Output $line
    $report.Add($line)
}
if (-not $process.WaitForExit(30000)) {
    $process.Kill()
    $ends = 'FAIL ends: it was still running 30 seconds after its last check'
} elseif (-not $clock.IsRunning) {
    $ends = "FAIL ends: it ended before its last check, with status $($process.ExitCode)"
} elseif ($process.ExitCode -ne 0) {
    $ends = "FAIL ends: status $($process.ExitCode)"
} else {
    $ends = "PASS ends`n     status 0, $($clock.ElapsedMilliseconds) ms after the last check"
}
Write-Output $ends
$report.Add($ends)
Set-Content -Encoding UTF8 -Path (Join-Path $out 'report.txt') -Value $report
if ($report | Where-Object { $_ -like 'FAIL *' }) { exit 1 }
exit 0
