//! For each clip: cut 20 s (a shorter clip whole) from its middle into a lossless FFV1
//! intermediate, encode it with SVT-AV1 (`ffmpeg -c:v libsvtav1`, 8-bit `yuv420p`, the
//! encoder's default threads) at each preset and CRF, timing the encode by wall clock,
//! then decode 20 frames sampled evenly from the encode and from the intermediate and
//! score them with SSIMULACRA2.
//! Usage: convert-av1 <clips dir> <work dir>; PRESETS="4,6" and CRFS="20,30" override.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const PRESETS: [u32; 5] = [4, 6, 8, 10, 12];
const CRFS: [u32; 7] = [20, 24, 28, 32, 36, 40, 44];
const SAMPLES: u64 = 20;
const LENGTH: f64 = 20.0;

fn list(name: &str, default: &[u32]) -> Vec<u32> {
    match std::env::var(name) {
        Ok(list) => list.split(',').map(|v| v.parse().unwrap()).collect(),
        Err(_) => default.to_vec(),
    }
}

fn probe(path: &Path, entries: &str, count: bool) -> String {
    let mut command = Command::new("ffprobe");
    command.args(["-v", "error", "-select_streams", "v:0"]);
    if count {
        command.arg("-count_packets");
    }
    let out = command
        .args(["-show_entries", entries, "-of", "default=nw=1:nk=1"])
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn ffmpeg(args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// The frames at `step`, `step * 2`, ... (20 of them) of `path`, as sRGB-ready RGB.
fn frames(path: &Path, step: u64, width: usize, height: usize) -> Vec<ssimulacra2::Rgb> {
    let filter = format!(
        "select='not(mod(n\\,{step}))*lt(n\\,{})',scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=rgb24",
        step * SAMPLES
    );
    let raw = ffmpeg(&[
        "-v", "error", "-i", path.to_str().unwrap(), "-vf", &filter, "-fps_mode",
        "passthrough", "-f", "rawvideo", "-",
    ]);
    let size = width * height * 3;
    assert_eq!(raw.len(), size * SAMPLES as usize, "{}", path.display());
    raw.chunks(size)
        .map(|frame| {
            let data = frame
                .chunks(3)
                .map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0])
                .collect();
            ssimulacra2::Rgb::new(
                data,
                width,
                height,
                ssimulacra2::TransferCharacteristic::SRGB,
                ssimulacra2::ColorPrimaries::BT709,
            )
            .unwrap()
        })
        .collect()
}

fn scores(reference: &[ssimulacra2::Rgb], encoded: Vec<ssimulacra2::Rgb>) -> Vec<f64> {
    let pairs: Vec<_> = reference.iter().cloned().zip(encoded).collect();
    let mut scores = Vec::new();
    for chunk in pairs.chunks(5) {
        let done: Vec<f64> = std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .cloned()
                .map(|(a, b)| {
                    scope.spawn(move || ssimulacra2::compute_frame_ssimulacra2(a, b).unwrap())
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        scores.extend(done);
    }
    scores
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let clips = Path::new(&args[1]);
    let work = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&work).unwrap();
    let (presets, crfs) = (list("PRESETS", &PRESETS), list("CRFS", &CRFS));
    let mut names: Vec<_> = std::fs::read_dir(clips)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    println!("# threads available: {}; encoder threads: default", std::thread::available_parallelism().unwrap());
    println!("clip,width,height,fps,start_s,frames,preset,crf,bytes,kbit_s,encode_s,encode_fps,real_time,ssim2_mean,ssim2_min");
    for name in names {
        let clip = clips.join(&name);
        let duration: f64 = probe(&clip, "format=duration", false).trim().parse().unwrap();
        let start = if duration > LENGTH + 5.0 { duration / 2.0 - LENGTH / 2.0 } else { 0.0 };
        let intermediate = work.join(format!("{name}.ffv1.mkv"));
        if !intermediate.exists() {
            ffmpeg(&[
                "-v", "error", "-ss", &format!("{start:.3}"), "-i", clip.to_str().unwrap(),
                "-t", &LENGTH.to_string(), "-map", "0:v:0", "-an", "-c:v", "ffv1",
                "-pix_fmt", "yuv420p", "-y", intermediate.to_str().unwrap(),
            ]);
        }
        let info = probe(&intermediate, "stream=width,height,r_frame_rate,nb_read_packets", true);
        let mut lines = info.lines();
        let width: usize = lines.next().unwrap().parse().unwrap();
        let height: usize = lines.next().unwrap().parse().unwrap();
        let (num, den) = lines.next().unwrap().split_once('/').unwrap();
        let fps = num.parse::<f64>().unwrap() / den.parse::<f64>().unwrap();
        let count: u64 = lines.next().unwrap().parse().unwrap();
        let step = count / SAMPLES;
        let reference = frames(&intermediate, step, width, height);
        let seconds = count as f64 / fps;
        for &preset in &presets {
            for &crf in &crfs {
                let out = work.join("out.mkv");
                let began = Instant::now();
                ffmpeg(&[
                    "-v", "error", "-i", intermediate.to_str().unwrap(), "-c:v", "libsvtav1",
                    "-preset", &preset.to_string(), "-crf", &crf.to_string(), "-pix_fmt",
                    "yuv420p", "-an", "-y", out.to_str().unwrap(),
                ]);
                let encode = began.elapsed().as_secs_f64();
                let bytes = std::fs::metadata(&out).unwrap().len();
                let scored = scores(&reference, frames(&out, step, width, height));
                let mean = scored.iter().sum::<f64>() / scored.len() as f64;
                let min = scored.iter().cloned().fold(f64::INFINITY, f64::min);
                let encode_fps = count as f64 / encode;
                println!(
                    "{name},{width},{height},{fps:.3},{start:.1},{count},{preset},{crf},{bytes},{:.0},{encode:.2},{encode_fps:.2},{:.2},{mean:.2},{min:.2}",
                    bytes as f64 * 8.0 / seconds / 1000.0,
                    encode_fps / fps,
                );
                std::io::stdout().flush().unwrap();
            }
        }
    }
}
