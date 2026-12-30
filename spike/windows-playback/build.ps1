# Builds the program into out\Playback with its test media, and zips it. Run by the
# workflow, and in the Windows virtual machine.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$out = Join-Path $here 'out\Playback'

$dotnet = Join-Path $env:USERPROFILE 'dotnet\dotnet.exe'
if (-not (Test-Path $dotnet)) { $dotnet = 'dotnet' }

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
& $dotnet publish (Join-Path $here 'Playback.csproj') -c Release -o $out --nologo
if ($LASTEXITCODE -ne 0) { throw 'dotnet publish failed' }
& (Join-Path $here 'make-media.ps1') (Join-Path $out 'media')
Copy-Item (Join-Path $here 'READ ME.txt') $out

$zip = Join-Path $here 'out\playback-windows-x64.zip'
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $out -DestinationPath $zip
Get-Item $zip | ForEach-Object { "$($_.FullName)  $($_.Length) bytes" }
