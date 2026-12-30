# Makes the spike's test files with the ffmpeg on the PATH (the GPL build CI's windows job
# pins), and checks each against the set's rule (docs/design/server.md, The set).
param([Parameter(Mandatory)] [string] $Folder)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $Folder | Out-Null
$Folder = (Resolve-Path $Folder).Path
$env:SVT_LOG = '1'

# 20 seconds, 1280x720 at 30 frames a second, a key frame every 2 seconds; testsrc2 draws
# the time.
$picture = @('-f', 'lavfi', '-i', 'testsrc2=size=1280x720:rate=30:duration=20')
$tone = @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000:duration=20')

$x264 = @('-c:v', 'libx264', '-preset', 'veryfast', '-g', '60', '-keyint_min', '60', '-sc_threshold', '0')
$hevc = @('-c:v', 'libx265', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-x265-params', 'keyint=60:min-keyint=60:scenecut=0:log-level=error')
$vp8 = @('-c:v', 'libvpx', '-b:v', '1M', '-g', '60', '-keyint_min', '60', '-deadline', 'realtime', '-cpu-used', '8', '-pix_fmt', 'yuv420p')
$vp9 = @('-c:v', 'libvpx-vp9', '-b:v', '1M', '-g', '60', '-keyint_min', '60', '-deadline', 'realtime', '-cpu-used', '8', '-row-mt', '1', '-pix_fmt', 'yuv420p')
$av1 = @('-c:v', 'libsvtav1', '-preset', '10', '-crf', '35', '-g', '60', '-svtav1-params', 'lp=3')
$av18 = $av1 + @('-pix_fmt', 'yuv420p')
$av110 = $av1 + @('-pix_fmt', 'yuv420p10le')
$high = $x264 + @('-profile:v', 'high', '-pix_fmt', 'yuv420p')

$aac = @('-c:a', 'aac', '-ac', '2')
$mp3 = @('-c:a', 'libmp3lame', '-ac', '2')
$opus = @('-c:a', 'libopus', '-ac', '2')
$vorbis = @('-c:a', 'libvorbis', '-ac', '2')
$flac = @('-c:a', 'flac', '-ac', '2')

$rules = @{
    h264 = @('Constrained Baseline', 'Main', 'High'); hevc = @('Main'); vp8 = @('0', '1', '2', '3', '')
    vp9 = @('Profile 0'); av1 = @('Main')
}

# Fails unless ffprobe reads the file as what was meant, and that is in the set.
function Test-File($file, $container, $video, $profile, $pixel, $sounds) {
    $json = & ffprobe -v error -of json -show_format -show_streams $file
    if ($LASTEXITCODE -ne 0) { throw "ffprobe cannot read $file" }
    $report = ($json -join "`n") | ConvertFrom-Json
    $pictures = @($report.streams | Where-Object { $_.codec_type -eq 'video' })
    $audio = @($report.streams | Where-Object { $_.codec_type -eq 'audio' })
    $found = "$($report.format.format_name): " +
        (($report.streams | ForEach-Object { "$($_.codec_name) $($_.profile) $($_.pix_fmt)" }) -join ', ')
    $ok = $report.format.format_name -like "*$container*"
    if ($video) {
        $ok = $ok -and $pictures.Count -eq 1 -and $pictures[0].codec_name -eq $video -and
            $pictures[0].pix_fmt -eq $pixel -and
            (@($null, '', 'progressive', 'unknown') -contains $pictures[0].field_order)
        if ($profile) { $ok = $ok -and $pictures[0].profile -eq $profile }
        $ok = $ok -and (($video -eq 'vp8') -or ($rules[$video] -contains $pictures[0].profile))
    } else {
        $ok = $ok -and $pictures.Count -eq 0
    }
    $ok = $ok -and ((@($audio | ForEach-Object { $_.codec_name }) -join ',') -eq ($sounds -join ','))
    if (-not $ok) { throw "$file is not what was meant: $found" }
    Write-Host "$(Split-Path -Leaf $file)  $found"
}

function New-Media($name, $arguments) {
    $file = Join-Path $Folder $name
    & ffmpeg -v error -nostdin -y @arguments $file
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg did not make $name" }
    $file
}

# name, video codec arguments, sound arguments, then what ffprobe is to say
function New-Video($name, $videoArguments, $soundArguments, $container, $video, $profile, $pixel, $sound) {
    $inputs = $picture
    if ($soundArguments) { $inputs = $picture + $tone }
    $file = New-Media $name ($inputs + $videoArguments + $soundArguments)
    Test-File $file $container $video $profile $pixel @($sound | Where-Object { $_ })
}

$mp4 = 'mp4'; $mkv = 'matroska'
New-Video '01-h264-baseline-aac.mp4' ($x264 + @('-profile:v', 'baseline', '-pix_fmt', 'yuv420p')) $aac $mp4 'h264' 'Constrained Baseline' 'yuv420p' 'aac'
New-Video '02-h264-main-mp3.mp4' ($x264 + @('-profile:v', 'main', '-pix_fmt', 'yuv420p')) $mp3 $mp4 'h264' 'Main' 'yuv420p' 'mp3'
New-Video '03-h264-high-aac.mp4' $high $aac $mp4 'h264' 'High' 'yuv420p' 'aac'
New-Video '04-h264-high-yuvj420p-aac.mp4' ($x264 + @('-profile:v', 'high', '-pix_fmt', 'yuvj420p', '-color_range', 'pc')) $aac $mp4 'h264' 'High' 'yuvj420p' 'aac'
New-Video '05-hevc-aac.mp4' ($hevc + @('-tag:v', 'hvc1')) $aac $mp4 'hevc' 'Main' 'yuv420p' 'aac'
New-Video '06-vp9-opus.mp4' $vp9 $opus $mp4 'vp9' 'Profile 0' 'yuv420p' 'opus'
New-Video '07-av1-opus.mp4' $av18 $opus $mp4 'av1' 'Main' 'yuv420p' 'opus'
New-Video '08-av1-10bit-flac.mp4' $av110 $flac $mp4 'av1' 'Main' 'yuv420p10le' 'flac'
New-Video '09-h264-no-sound.mp4' $high @() $mp4 'h264' 'High' 'yuv420p' $null

# For trouble. In the middle of the list, so that a file that is well follows.
$whole = [IO.File]::ReadAllBytes((Join-Path $Folder '03-h264-high-aac.mp4'))
$third = [int][Math]::Floor($whole.Length / 3)
$noise = New-Object byte[] $third
(New-Object Random 1).NextBytes($noise)
[Array]::Copy($noise, 0, $whole, $third, $third)
[IO.File]::WriteAllBytes((Join-Path $Folder '10-damaged.mp4'), $whole)
[IO.File]::WriteAllText((Join-Path $Folder '11-not-a-video.mp4'), "This is a text file named .mp4.`n")

New-Video '12-vp8-vorbis.webm' $vp8 $vorbis $mkv 'vp8' '' 'yuv420p' 'vorbis'
New-Video '13-vp9-opus.webm' $vp9 $opus $mkv 'vp9' 'Profile 0' 'yuv420p' 'opus'
New-Video '14-av1-opus.webm' $av18 $opus $mkv 'av1' 'Main' 'yuv420p' 'opus'

New-Video '22-h264-flac.mkv' $high $flac $mkv 'h264' 'High' 'yuv420p' 'flac'
New-Video '23-hevc-opus.mkv' $hevc $opus $mkv 'hevc' 'Main' 'yuv420p' 'opus'
New-Video '24-vp8-vorbis.mkv' $vp8 $vorbis $mkv 'vp8' '' 'yuv420p' 'vorbis'
New-Video '25-vp9-mp3.mkv' $vp9 $mp3 $mkv 'vp9' 'Profile 0' 'yuv420p' 'mp3'
New-Video '26-av1-10bit-aac.mkv' $av110 $aac $mkv 'av1' 'Main' 'yuv420p10le' 'aac'

# Two sound streams with their languages, and two SubRip subtitles, a cue every 2 seconds.
$subtitles = @{}
foreach ($language in @('eng', 'fra')) {
    $word = @{ eng = 'English line'; fra = "Ligne en fran$([char]0xE7)ais" }[$language]
    $lines = for ($i = 0; $i -lt 10; $i++) {
        "$($i + 1)`n00:00:{0:00},200 --> 00:00:{1:00},800`n$word $($i + 1)`n" -f ($i * 2), ($i * 2 + 1)
    }
    $subtitles[$language] = Join-Path $Folder "$language.srt"
    [IO.File]::WriteAllText($subtitles[$language], ($lines -join "`n"))
}
$low = @('-f', 'lavfi', '-i', 'sine=frequency=220:sample_rate=48000:duration=20')
$file = New-Media '31-h264-two-sounds-two-subtitles.mkv' ($picture + $tone + $low +
    @('-i', $subtitles.eng, '-i', $subtitles.fra,
        '-map', '0:v', '-map', '1:a', '-map', '2:a', '-map', '3:s', '-map', '4:s') + $high +
    @('-c:a', 'aac', '-ac', '2', '-c:s', 'srt',
        '-metadata:s:a:0', 'language=eng', '-metadata:s:a:1', 'language=fra',
        '-metadata:s:s:0', 'language=eng', '-metadata:s:s:1', 'language=fra'))
Test-File $file $mkv 'h264' 'High' 'yuv420p' @('aac', 'aac')
Remove-Item $subtitles.eng, $subtitles.fra

function New-Sound($name, $arguments, $container, $sound) {
    $file = New-Media $name ($tone + $arguments)
    Test-File $file $container $null $null $null @($sound)
}
New-Sound '41-sound.mp3' $mp3 'mp3' 'mp3'
New-Sound '42-sound.m4a' $aac 'mp4' 'aac'
New-Sound '43-sound-opus.ogg' $opus 'ogg' 'opus'
New-Sound '44-sound-vorbis.ogg' $vorbis 'ogg' 'vorbis'
New-Sound '45-sound.flac' $flac 'flac' 'flac'
New-Sound '46-sound-16bit.wav' @('-c:a', 'pcm_s16le', '-ac', '2') 'wav' 'pcm_s16le'
New-Sound '47-sound-24bit.wav' @('-c:a', 'pcm_s24le', '-ac', '2') 'wav' 'pcm_s24le'
New-Sound '48-sound-float.wav' @('-c:a', 'pcm_f32le', '-ac', '2') 'wav' 'pcm_f32le'
