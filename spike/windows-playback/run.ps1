# Runs one pass of the built program and waits for it, then prints its report:
# run.ps1 selftest | auto | software, with -Program another build (out\Playback-btbn)
# and -Only the beginnings of the files' and behaviours' names to run (07,stall).
param([ValidateSet('selftest', 'auto', 'software')] [string] $Pass, [string] $Program = 'out\Playback', [string] $Only)

$ErrorActionPreference = 'Stop'
$folder = Join-Path $PSScriptRoot $Program
$report = Join-Path $PSScriptRoot "out\report\$(Split-Path -Leaf $folder)-$Pass.jsonl"
$arguments = switch ($Pass) {
    'selftest' { "--selftest `"$report`"" }
    'auto' { "--auto `"$report`"" }
    'software' { "--auto `"$report`" --software" }
}
if ($Only) { $arguments += " --only $Only" }
$process = Start-Process -FilePath (Join-Path $folder 'Playback.exe') -ArgumentList $arguments -PassThru
# Without the handle read here, Windows PowerShell has no exit code to give.
$null = $process.Handle
if (-not $process.WaitForExit(900000)) { $process.Kill(); 'it did not end in 15 minutes' }
"exited with $($process.ExitCode)"
if (Test-Path $report) { Get-Content $report -Encoding UTF8 }
