# Slice: spike-windows-playback

- Track: spike-windows-playback, milestone M3
- Design areas: [windows.md, Video and audio](../design/windows.md#video-and-audio), [windows-screens.md, What the spikes may change](../design/windows-screens.md#what-the-spikes-may-change), [server.md, The set](../design/server.md#the-set), [dependencies.md, Windows](../design/dependencies.md#windows), [tooling.md, The Windows virtual machine](../design/tooling.md#the-windows-virtual-machine)
- Issues taken: none
- Model: medium; a throwaway program over documented calls. Its hardest part is a random-access stream in C# that native code reads

## Goal

`windows.md` says, from runs dated and named by machine, whether FFmpegInteropX plays every
video and audio format of the set through a stream of ours, and what the player gives the
app's own controls.

## Acceptance checks

- [x] A run in the Windows virtual machine, signed in to its desktop, reports for every
      file of the list (step 1) opened or failed, played or not, and where three seeks
      landed. Every failure has its error in the findings.
- [x] Every byte the player got came through the spike's `IRandomAccessStream`: the
      report counts range requests per file, and no address reaches the player.
- [x] The report answers each line of the player's table in windows-screens.md:
      subtitle and audio tracks listed and switched, speed, repeat, what is reported
      while the stream stalls, the system's media controls, playing on while minimised.
- [x] A damaged file and a stream that breaks midway end in an error the app can show,
      with the program still running and the next file playing.
- [x] The findings say whether the player's FFmpeg and the server's can be one copy,
      with the versions, the build flags and the sizes read or tried.
- [x] The findings say what LGPL-2.1 and LGPL-3.0 ask of an FFmpeg loaded into an app
      the Store signs, with sources, as a reading and not legal advice.
- [x] A zip built by CI from the branch plays the same list on the owner's Windows 11
      machine and the report is read. If the owner cannot run it, this is "Not verified".
- [x] The spike's program and its workflow are gone from the branch's head; the findings
      name the commit that holds them.

## Out of scope

- Any part of the real app: its control bar, full screen, solution in `windows/`, a
  `nuget` entry for Dependabot, a kept CI job (the first app slice, `spike-windows-package`).
- Packaging and the Store (`spike-windows-package`).
- Reading over the pipe or from a Hoard server (the app's player slice).
- Formats outside the set; pictures and animations (`spike-windows-grid`).
- LibVLCSharp, unless FFmpegInteropX fails a format or seeking and no setting of its
  own mends it. Then LibVLCSharp.WinUI 3.10.2 and VideoLAN.LibVLC.Windows 3.0.24 are
  tried on the same list, without asking again.
- .NET and Windows App SDK in the machine's provisioning: what the spike puts there goes
  with `reset`.

## Plan

All code is in `spike/windows-playback/`, outside the cargo workspace, and is deleted
before the pull request is ready, as `spike/grid-100k` was (319f7b88).

1. **`make-media.ps1 <folder>`** makes the files with the `ffmpeg` on the PATH (the GPL
   build the job and the machine pin), 20 seconds each, 1280x720 at 30 frames a second
   from `testsrc2` (it draws the time) with a tone, a key frame every 2 seconds, and
   checks each with `ffprobe` against the set's rule. The list:
   - MP4: H.264 Constrained Baseline + AAC; H.264 Main + MP3; H.264 High + AAC; H.264
     High `yuvj420p` + AAC; HEVC Main + AAC; VP9 + Opus; AV1 8-bit + Opus; AV1 10-bit +
     FLAC; H.264 High with no sound.
   - WebM: VP8 + Vorbis; VP9 + Opus; AV1 + Opus.
   - Matroska: H.264 High + FLAC; HEVC + Opus; VP8 + Vorbis; VP9 + MP3; AV1 10-bit +
     AAC; one H.264 with two sound streams (languages set) and two SubRip subtitles.
   - Audio: MP3; M4A; Ogg Opus; Ogg Vorbis; FLAC; WAV of 16-bit, 24-bit and 32-bit
     float PCM.
   - For trouble: an MP4 whose middle third is overwritten with noise; a text file named
     `.mp4`.
2. **`Playback.csproj`**: `net10.0-windows10.0.26100.0`, WinUI, `WindowsPackageType`
   `None`, `WindowsAppSDKSelfContained`, `SelfContained`, `win-x64`,
   `EnableMsixTooling`. Packages, pinned: Microsoft.WindowsAppSDK 2.7.2, FFmpegInteropX
   2.1.0.81200, and the Microsoft packages those two need. Built with `dotnet publish`.
3. **`RangeServer.cs`**: a loopback HTTP server in the process that serves one folder with
   `Range` answers, and can delay, stall or cut an answer on demand. Bound to 127.0.0.1.
4. **`HttpStream.cs`**: `IRandomAccessStream` over `HttpClient` range requests, following
   seeks, reading ahead in a bounded buffer, with a read that can be cancelled and an
   error that reaches the player. It logs each request. `CloneStream` gives an
   independent position.
5. **`MainWindow`**: the list, a `MediaPlayerElement` with the stock controls off, and
   buttons for play, pause, seek, speed, repeat, sound track, subtitle and "make it stall".
   It plays `FFmpegMediaSource.CreateFromStreamAsync(stream, config)` through
   `CreateMediaPlaybackItem()`, and keeps the source alive while it plays.
6. **`--auto <report>`** goes through the list by itself: opens, waits for the position to
   advance 2 seconds, seeks to 15 s, 3 s and 10.5 s and waits for `SeekCompleted` and for
   the position to advance again, saves a picture of the window after each seek, and
   writes one JSON line per file: result, error with its HRESULT, milliseconds to open and
   to seek, codec, decoder engine and hardware status from the stream info, requests and
   bytes, private memory. Every wait is for an event with a deadline of 30 seconds that
   counts as failure. Then the behaviours: tracks switched; `PlaybackRate` 0.5 and 2;
   `IsLoopingEnabled`; the session's states during a stall; a cut answer; position
   advancing while minimised; the system media controls' session read back with
   `GlobalSystemMediaTransportControlsSessionManager`.
   The report begins with Windows' build, the graphics card, the audio devices, and which
   codec extensions are installed.
7. **A second pass** with `VideoDecoderMode.ForceFFmpegSoftwareDecoder`, since the default
   may use a system decoder a PC can lack.
8. **One copy**: the pass once more with BtbN's `win64-lgpl-shared-8.1` libraries, the
   series FFmpegInteropX was built for, in place of the package's, where the names match.
9. **`.github/workflows/spike-windows-playback.yml`**, on pull requests that change
   `spike/`: builds the zip (program and media, everything inside, a one-page `READ ME.txt`),
   tries `--auto` on the runner for what it shows, and uploads both. Actions pinned as in
   `ci.yml`, no secrets, `contents: read`.
10. **The machine first** (owner). The orchestrator runs it: the .NET 10 SDK is unpacked
    into the machine's user folder; the build runs through `cargo xtask windows-vm run`.
    A program with a window needs the desktop, which SSH does not have: the machine is
    started with `--window`, the owner signs in there, and the program is started in that
    session by a scheduled task. Sound: the machine has no sound card; a USB one that plays
    to nowhere is plugged in over QEMU's monitor socket, and one pass is made without it.
    Afterwards `stop`, then `reset`.
11. **The owner's machine second**: the zip, `--auto`, the report sent back, and the
    owner's eyes and ears on the list.
12. **Findings**, dated, into windows.md, the player's table in windows-screens.md,
    dependencies.md, and the open questions of README.md, by the orchestrator.

## Decisions made here

- FFmpegInteropX 2.1.0 with FFmpeg 8.1.2, over the 9.0.2 prerelease and over LibVLCSharp
  first (owner, 2026-12-29; dependencies.md).
- LibVLCSharp only when FFmpegInteropX fails, without asking again (owner, 2026-12-29;
  windows.md).
- LibVLCSharp is tried on one question after all, whether it reports a damaged file, since
  FFmpegInteropX ends one with no error (owner, 2026-12-30). `spike/windows-vlc` asks it
  without a window; the rest of the list is not run through it.
- Windows App SDK 2.7.2 on .NET 10, both inside the test program's folder (owner,
  2026-12-29; dependencies.md).
- The virtual machine is tried before the owner's machine (owner, 2026-12-29; windows.md).

## State

Approved by the owner, 2026-12-29, with: the machine's window opened only after telling
them, for them to sign in once; the .NET 10 SDK zip from Microsoft's download server
unpacked inside the machine, never on Bazzite.

Steps 1 to 9 are built (2026-12-29) in `spike/windows-playback/` and
`.github/workflows/spike-windows-playback.yml`. Seen in the virtual machine over SSH, with no
desktop and no sound card:

- `build.ps1` makes and checks the 28 files and publishes the program (zip 229 MB, mostly the
  Windows App SDK's own libraries).
- `run.ps1 selftest`: the stream read every file byte for byte, a stalled read was cancelled,
  a cut answer was an error, and FFmpegInteropX opened every file through it but the text file
  named `.mp4` (`0x80004005`, no message).
- The package's FFmpeg is n8.1.2, LGPL 2.1 or later, 46.7 MB of libraries, built with
  `--disable-encoders --disable-programs`: it has none of `libsvtav1`, `libopus`,
  `libwebp_anim` or `flac` to encode with.
- `one-copy.ps1`, then the self-test: BtbN's `win64-lgpl-shared` n8.1.3 (2026-11-30, LGPL 3 or
  later, the same seven names, 167.7 MB) loaded in their place, has the four encoders, and
  opened the same files. The server's planned build is n9.1.
- With no window, `MediaPlayer` played videos and sought to 15 s, and refused every
  audio-only file with `0xC00D36FA` (no audio device). Now and then a file stayed `Paused`
  after `Play()`; not looked into further, and not seen with a window yet.
- `Playback.exe` with a window stops over SSH (`0xc000027b` in `Microsoft.UI.Xaml.dll`), so
  the window and `--auto` have never run.

Seen in the virtual machine signed in to its desktop, 2026-12-30 (Windows 11 build 26300.10251,
"Microsoft Basic Display Adapter", no graphics card), the program at 5756f81e:

- With a USB sound card that plays to nowhere, all 27 files that can play opened, ran and landed
  within 0.02 s of 15, 3 and 10.5 s, each seek in 5 to 150 ms. The text file named `.mp4` is
  refused at opening. Only the spike's stream asked the server for anything.
- **AV1 is black in the default mode** and the player reports it as playing: sound, clock, no
  error. `Automatic` swaps libdav1d for FFmpeg's own `av1` decoder, which only a graphics card
  can run, and never goes back (`CreateVideoStream` in FFmpegMediaSource.cpp, read 2026-12-30).
  With `ForceFFmpegSoftwareDecoder` all four AV1 files show a picture. The app has to choose.
- **The source must not be asked anything from the window's thread while it plays.** Its getters
  wait for a lock it holds while a read waits; the spike's status line froze the window that way
  until its stream timed out. With the names read once at opening, a server that answered
  nothing for 10 s froze nothing (94 ms at most), and closing the file then took 19 ms, the stream closed
  before the source.
- The stream must finish its reads without the window's thread: FFmpegInteropX blocks on each.
- **A stall is not reported**: the state stays `Playing`, with no `BufferingStarted`. A seek
  into a stall gives `SeekCompleted` only when the bytes come.
- **A cut answer and the damaged file both end as `MediaEnded`** at the full length, with no
  error, also with `SkipErrors` 0. FFmpegInteropX takes a read's error for the end of the file.
  The app's stream knows of the cut; nothing says the file is damaged, but the end comes early
  against the clock. The next file played after each.
- Two sound streams and two SubRip subtitles are listed with language and name, and switch;
  Windows draws the subtitle. After playing, two nameless subtitle tracks are listed as well.
- Speed 0.5 and 2 measured 0.50 and 2.00; `IsLoopingEnabled` wraps without `MediaEnded`; it
  plays on minimised; the system's media controls pause and play it.
- Without a sound card (first pass, program at f7d3edb5) all 8 sound files failed with
  `0xC00D36FA`, and videos with sound played.
- One copy: with BtbN's n8.1.3 `lgpl-shared` libraries the same files played, AV1 black by
  default and shown in software there too.
- CI's runner (`windows-2025`) has a desktop: the program at f7d3edb5 ran there with its window.
- **LibVLC reports no damage either** (3.0.24 through LibVLCSharp 3.10.2, `spike/windows-vlc`,
  no window, 2026-12-30). It plays the damaged file for its full 20 s, showing 462 pictures
  where the good file showed 587, and ends with `EndReached`; its statistics count no
  corruption. A stream that breaks midway is `EndReached` too, at 9.7 s of 20, and so is the text
  file named `.mp4`, which FFmpegInteropX refuses.

Seen on the owner's laptop, 2026-12-30, with the zip CI built at 5756f81e (run 52821142576;
Windows 11 build 28120.3571, Iris Xe and RTX 3050 Ti, Surface speakers): the same 26 good files played, AV1 with a
picture from the graphics card; every behaviour as in the machine. The owner saw the
pictures and heard the tones. The owner chose, for AV1, the card when it can and software when not.

The fourth check holds for the stream through the app's stream alone: no player reports it.
A damaged file ends early with no error in either player; the owner chose (2026-12-30) that
the app tells it by the time that really played. The spike has not built that.

CI: run on 0f6dc5f2, the head with main merged in, all jobs passed. The spike and its
workflow are deleted after it; 475c1cc3 holds them.

Not verified: a PC whose graphics card lacks AV1; asking Windows for it; the early-end check;
the software-only and BtbN passes on the laptop; a packaged app; the LGPL reading by a lawyer.

## Next step

Independent review, its fixes, close-out.
