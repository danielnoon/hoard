# Copies out\Playback to out\Playback-btbn and puts BtbN's LGPL FFmpeg 8.1 libraries in the
# place of the package's, where the names match. Run after build.ps1.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$out = Join-Path $PSScriptRoot 'out'

$url = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n8.1.3-1018-g945159fc5b-win64-lgpl-shared-8.1.zip'
# The digest GitHub gives for the release's file, read 2026-12-29.
$sha256 = 'ee25bbe9f737686b2184ff119cada3f3db3371e73d9a5839c63feaee84537d4e'
$zip = Join-Path $out 'ffmpeg-lgpl.zip'
if (-not (Test-Path $zip)) {
    curl.exe --fail --silent --show-error --location --retry 3 --output $zip $url
    if ($LASTEXITCODE -ne 0) { throw 'could not download FFmpeg' }
}
if ((Get-FileHash -Algorithm SHA256 $zip).Hash -ne $sha256) { throw "$zip has another hash" }
$unpacked = Join-Path $out 'ffmpeg-lgpl'
if (Test-Path $unpacked) { Remove-Item -Recurse -Force $unpacked }
Expand-Archive $zip $unpacked
$bin = (Get-ChildItem -Recurse -Filter 'ffmpeg.exe' $unpacked | Select-Object -First 1).DirectoryName

$copy = Join-Path $out 'Playback-btbn'
if (Test-Path $copy) { Remove-Item -Recurse -Force $copy }
Copy-Item -Recurse (Join-Path $out 'Playback') $copy
foreach ($library in Get-ChildItem $bin -Filter '*.dll') {
    $target = Join-Path $copy $library.Name
    $was = if (Test-Path $target) { (Get-Item $target).Length } else { 'absent' }
    if (Test-Path $target) { Copy-Item -Force $library.FullName $target }
    "$($library.Name)  BtbN $($library.Length)  package $was"
}
"ffmpeg.exe of the same build:"
& (Join-Path $bin 'ffmpeg.exe') -version
