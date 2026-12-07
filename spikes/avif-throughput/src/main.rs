//! Throwaway benchmark for the spike-avif-throughput slice. Deleted before the PR.
//!
//! matrix <images-dir> <out.csv>
//!     Per source: decode, resize to each long edge, encode with each codec setting.
//!     One thread per encode. Medians of several runs. Scores with SSIMULACRA2.
//! throughput <images-dir> <workers> <rounds> <ladder e.g. 256,512> <codec e.g. avif:6:60 | webp:80>
//!     Each item: decode from memory, resize to each ladder size, encode each.
//!     Prints items/s and peak resident memory.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fast_image_resize as fr;
use image::{DynamicImage, ImageEncoder, ImageFormat};

#[derive(Clone, Copy, Debug)]
enum Codec {
    Avif { speed: u8, quality: u8 },
    Webp { quality: f32, method: i32 },
}

impl Codec {
    fn parse(s: &str) -> Codec {
        let p: Vec<&str> = s.split(':').collect();
        match p[0] {
            "avif" => Codec::Avif { speed: p[1].parse().unwrap(), quality: p[2].parse().unwrap() },
            "webp" => Codec::Webp {
                quality: p[1].parse().unwrap(),
                method: p.get(2).map(|m| m.parse().unwrap()).unwrap_or(4),
            },
            _ => panic!("codec {s}"),
        }
    }
    fn label(&self) -> (String, String, String) {
        match *self {
            Codec::Avif { speed, quality } => ("avif".into(), speed.to_string(), quality.to_string()),
            Codec::Webp { quality, method } => ("webp".into(), method.to_string(), quality.to_string()),
        }
    }
}

fn decode(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory(bytes).expect("decode")
}

/// Downscale so the long edge is `long_edge`. Never upscales.
fn resize(src: &DynamicImage, long_edge: u32) -> DynamicImage {
    let (w, h) = (src.width(), src.height());
    let (dw, dh) = if w >= h {
        (long_edge, ((h as f64 * long_edge as f64 / w as f64).round() as u32).max(1))
    } else {
        (((w as f64 * long_edge as f64 / h as f64).round() as u32).max(1), long_edge)
    };
    let mut dst = DynamicImage::new(dw, dh, src.color());
    let opts = fr::ResizeOptions::new()
        .resize_alg(fr::ResizeAlg::Convolution(fr::FilterType::Lanczos3));
    fr::Resizer::new().resize(src, &mut dst, &opts).expect("resize");
    dst
}

fn encode(img: &DynamicImage, codec: Codec) -> Vec<u8> {
    match codec {
        Codec::Avif { speed, quality } => {
            let mut out = Vec::new();
            let enc = image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut out, speed, quality)
                .with_num_threads(Some(1));
            enc.write_image(img.as_bytes(), img.width(), img.height(), img.color().into())
                .expect("avif encode");
            out
        }
        Codec::Webp { quality, method } => webp_encode(img, quality, method),
    }
}

fn webp_encode(img: &DynamicImage, quality: f32, method: i32) -> Vec<u8> {
    use libwebp_sys as w;
    unsafe {
        let mut config = w::WebPConfig::new_with_preset(w::WebPPreset::WEBP_PRESET_DEFAULT, quality)
            .expect("webp config");
        config.method = method;
        let mut pic = w::WebPPicture::new().expect("webp picture");
        pic.use_argb = 0;
        pic.width = img.width() as i32;
        pic.height = img.height() as i32;
        let ok = match img {
            DynamicImage::ImageRgb8(b) => w::WebPPictureImportRGB(&mut pic, b.as_ptr(), 3 * b.width() as i32),
            DynamicImage::ImageRgba8(b) => w::WebPPictureImportRGBA(&mut pic, b.as_ptr(), 4 * b.width() as i32),
            other => {
                let b = other.to_rgba8();
                w::WebPPictureImportRGBA(&mut pic, b.as_ptr(), 4 * b.width() as i32)
            }
        };
        assert!(ok != 0, "webp import");
        let mut writer = std::mem::MaybeUninit::<w::WebPMemoryWriter>::uninit();
        w::WebPMemoryWriterInit(writer.as_mut_ptr());
        let mut writer = writer.assume_init();
        pic.writer = Some(w::WebPMemoryWrite);
        pic.custom_ptr = &mut writer as *mut _ as *mut std::ffi::c_void;
        let ok = w::WebPEncode(&config, &mut pic);
        assert!(ok != 0, "webp encode error {:?}", pic.error_code);
        let out = std::slice::from_raw_parts(writer.mem, writer.size).to_vec();
        w::WebPMemoryWriterClear(&mut writer);
        w::WebPPictureFree(&mut pic);
        out
    }
}

/// sRGB image, alpha composited over mid grey, as SSIMULACRA2 input.
fn to_ssim_rgb(img: &DynamicImage) -> ssimulacra2::Rgb {
    let rgba = img.to_rgba8();
    let data: Vec<[f32; 3]> = rgba
        .pixels()
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            let c = |v: u8| (v as f32 / 255.0) * a + 0.5 * (1.0 - a);
            [c(p[0]), c(p[1]), c(p[2])]
        })
        .collect();
    ssimulacra2::Rgb::new(
        data,
        rgba.width() as usize,
        rgba.height() as usize,
        ssimulacra2::TransferCharacteristic::SRGB,
        ssimulacra2::ColorPrimaries::BT709,
    )
    .expect("rgb")
}

fn score(reference: &DynamicImage, encoded: &[u8], codec: Codec) -> f64 {
    let fmt = match codec {
        Codec::Avif { .. } => ImageFormat::Avif,
        Codec::Webp { .. } => ImageFormat::WebP,
    };
    let decoded = image::load_from_memory_with_format(encoded, fmt).expect("decode thumbnail");
    assert_eq!((decoded.width(), decoded.height()), (reference.width(), reference.height()));
    ssimulacra2::compute_frame_ssimulacra2(to_ssim_rgb(reference), to_ssim_rgb(&decoded)).expect("ssimulacra2")
}

/// Median time of `f`: at least `min_reps` runs, more while under `budget`, at most `max_reps`.
fn time_median<T>(min_reps: usize, max_reps: usize, budget: Duration, mut f: impl FnMut() -> T) -> (Duration, T) {
    let mut times = Vec::new();
    let mut last;
    let start = Instant::now();
    loop {
        let t = Instant::now();
        last = f();
        times.push(t.elapsed());
        if times.len() >= max_reps || (times.len() >= min_reps && start.elapsed() > budget) {
            break;
        }
        if times.len() == 1 && times[0] > budget {
            break;
        }
    }
    times.sort();
    (times[times.len() / 2], last)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn list_csv<T: std::str::FromStr>(s: &str) -> Vec<T>
where
    T::Err: std::fmt::Debug,
{
    s.split(',').filter(|x| !x.trim().is_empty()).map(|x| x.trim().parse().unwrap()).collect()
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

fn sources(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let filter = std::env::var("ONLY").ok();
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| filter.as_ref().is_none_or(|f| p.file_name().unwrap().to_string_lossy().contains(f.as_str())))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn matrix(dir: &Path, out: &Path) {
    use std::io::Write;
    let sizes: Vec<u32> = list_csv(&env_or("SIZES", "256,384,512,768,1024,1600"));
    let speeds: Vec<u8> = list_csv(&env_or("SPEEDS", "4,6,8,10"));
    let quals: Vec<u8> = list_csv(&env_or("QUALS", "50,60,70,80"));
    let wquals: Vec<f32> = list_csv(&env_or("WQUALS", "60,70,75,80,85,90"));
    let mut codecs = Vec::new();
    for &s in &speeds {
        for &q in &quals {
            codecs.push(Codec::Avif { speed: s, quality: q });
        }
    }
    for &q in &wquals {
        codecs.push(Codec::Webp { quality: q, method: 4 });
    }
    let mut f = std::fs::File::create(out).unwrap();
    writeln!(f, "image,src_w,src_h,src_bytes,decode_ms,long_edge,w,h,resize_ms,codec,speed_or_method,quality,encode_ms,bytes,ssimulacra2").unwrap();
    for (name, bytes) in sources(dir) {
        let (dec_t, src) = time_median(3, 5, Duration::from_secs(2), || decode(&bytes));
        eprintln!("{name}: {}x{} decode {:.1} ms", src.width(), src.height(), ms(dec_t));
        for &le in &sizes {
            if le >= src.width().max(src.height()) {
                continue;
            }
            let (rs_t, thumb) = time_median(3, 7, Duration::from_secs(1), || resize(&src, le));
            for &c in &codecs {
                let (enc_t, enc) = time_median(3, 5, Duration::from_millis(1500), || encode(&thumb, c));
                let s2 = score(&thumb, &enc, c);
                let (codec, sp, q) = c.label();
                writeln!(
                    f,
                    "{name},{},{},{},{:.2},{le},{},{},{:.2},{codec},{sp},{q},{:.2},{},{:.2}",
                    src.width(), src.height(), bytes.len(), ms(dec_t), thumb.width(), thumb.height(), ms(rs_t), ms(enc_t), enc.len(), s2
                )
                .unwrap();
                f.flush().unwrap();
                eprintln!("  {le} {codec} {sp} {q}: {:.1} ms {} B s2={s2:.1}", ms(enc_t), enc.len());
            }
        }
    }
}

fn vm_hwm_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap()
        .parse()
        .unwrap()
}

fn vm_rss_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap()
        .parse()
        .unwrap()
}

fn throughput(dir: &Path, workers: usize, rounds: usize, ladder: Vec<u32>, codec: Codec) {
    let srcs = sources(dir);
    let n = srcs.len() * rounds;
    let base = vm_rss_kib();
    let next = AtomicUsize::new(0);
    let thumbs = AtomicUsize::new(0);
    let out_bytes = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let src = decode(&srcs[i % srcs.len()].1);
                    let long = src.width().max(src.height());
                    for &le in &ladder {
                        let t = if le < long { resize(&src, le) } else { src.clone() };
                        let enc = encode(&t, codec);
                        thumbs.fetch_add(1, Ordering::Relaxed);
                        out_bytes.fetch_add(enc.len(), Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let el = start.elapsed().as_secs_f64();
    let (c, sp, q) = codec.label();
    let ladder_s: Vec<String> = ladder.iter().map(|x| x.to_string()).collect();
    println!(
        "codec={c} speed_or_method={sp} quality={q} ladder={} workers={workers} items={n} thumbs={} secs={el:.2} items_per_s={:.3} ms_per_item_per_worker={:.1} out_bytes={} base_rss_mib={:.0} peak_rss_mib={:.0}",
        ladder_s.join("/"),
        thumbs.load(Ordering::Relaxed),
        n as f64 / el,
        el * 1000.0 * workers as f64 / n as f64,
        out_bytes.load(Ordering::Relaxed),
        base as f64 / 1024.0,
        vm_hwm_kib() as f64 / 1024.0
    );
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("matrix") => matrix(Path::new(&a[2]), Path::new(&a[3])),
        Some("throughput") => throughput(
            Path::new(&a[2]),
            a[3].parse().unwrap(),
            a[4].parse().unwrap(),
            list_csv(&a[5]),
            Codec::parse(&a[6]),
        ),
        _ => {
            eprintln!("usage: matrix <dir> <out.csv> | throughput <dir> <workers> <rounds> <ladder> <codec>");
            std::process::exit(2);
        }
    }
}
