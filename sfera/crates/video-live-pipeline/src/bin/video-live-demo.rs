//! `video-live-demo` — тест-харнесс локального эфира L2
//! (`docs/design/video-streaming.md`): ffmpeg → fMP4-сегменты → шифрование
//! `VAULTLIVE1` → локальная запись → расшифровка и проверка декодирования.
//!
//! Пример: `video-live-demo --out /tmp/live-demo --seconds 10`.
//! Выход — JSON-сводка в stdout; ненулевой код возврата при любой ошибке.

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use video_live::{
    LiveConstraints, LivePolicy, LiveRendition, LiveVisibility, DEFAULT_EPOCH_SEGMENTS,
};
use video_live_pipeline::{
    open_init, run_segmenter, LiveSource, LocalRecorder, LoopbackConfig, LoopbackLive,
    SegmenterConfig, INIT_BLOB_NAME, RECORDING_NAME,
};

const USAGE: &str = "\
video-live-demo — локальный loopback-эфир (L2)

  --out <dir>         каталог результата (обязателен): raw/, live/, recording.mp4
  --seconds <n>       длительность эфира, сек (по умолчанию 10)
  --segment-ms <ms>   длина сегмента (по умолчанию 2000)
  --source <spec>     testsrc | file:<path> | camera:<device> (по умолчанию testsrc)
  --size <WxH>        размер кадра testsrc/камеры/рендишена (по умолчанию 640x360)
  --fps <n>           частота кадров (по умолчанию 30)
  --seed <hex>        seed подписи манифеста (64 hex-символа)
  --ffmpeg <prog>     бинарь ffmpeg (по умолчанию ffmpeg)
  --ffprobe <prog>    бинарь ffprobe (по умолчанию ffprobe)
  --no-recording      не собирать recording.mp4
  --no-decode         не проверять декодирование записи через ffmpeg/ffprobe
  -h, --help          эта справка
";

const DEFAULT_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

struct Options {
    out: PathBuf,
    seconds: u64,
    segment_ms: u32,
    source: String,
    width: u32,
    height: u32,
    fps: u32,
    seed_hex: String,
    ffmpeg: String,
    ffprobe: String,
    recording: bool,
    decode: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            out: PathBuf::new(),
            seconds: 10,
            segment_ms: 2000,
            source: "testsrc".into(),
            width: 640,
            height: 360,
            fps: 30,
            seed_hex: DEFAULT_SEED.into(),
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            recording: true,
            decode: true,
        }
    }
}

fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s
        .split_once('x')
        .ok_or_else(|| format!("--size: ожидается WxH, а не {s:?}"))?;
    let w: u32 = w.parse().map_err(|_| format!("--size: не число {w:?}"))?;
    let h: u32 = h.parse().map_err(|_| format!("--size: не число {h:?}"))?;
    Ok((w, h))
}

fn parse_args(args: &[String]) -> Result<Option<Options>, String> {
    let mut opts = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut next = |name: &str| -> Result<&str, String> {
            i += 1;
            args.get(i)
                .map(String::as_str)
                .ok_or_else(|| format!("{name}: не хватает значения"))
        };
        match arg {
            "-h" | "--help" => return Ok(None),
            "--out" => opts.out = PathBuf::from(next("--out")?),
            "--seconds" => {
                opts.seconds = next("--seconds")?
                    .parse()
                    .map_err(|_| "--seconds: не число".to_string())?
            }
            "--segment-ms" => {
                opts.segment_ms = next("--segment-ms")?
                    .parse()
                    .map_err(|_| "--segment-ms: не число".to_string())?
            }
            "--source" => opts.source = next("--source")?.to_string(),
            "--size" => {
                let (w, h) = parse_size(next("--size")?)?;
                opts.width = w;
                opts.height = h;
            }
            "--fps" => {
                opts.fps = next("--fps")?
                    .parse()
                    .map_err(|_| "--fps: не число".to_string())?
            }
            "--seed" => opts.seed_hex = next("--seed")?.to_string(),
            "--ffmpeg" => opts.ffmpeg = next("--ffmpeg")?.to_string(),
            "--ffprobe" => opts.ffprobe = next("--ffprobe")?.to_string(),
            "--no-recording" => opts.recording = false,
            "--no-decode" => opts.decode = false,
            other => return Err(format!("неизвестный аргумент: {other}")),
        }
        i += 1;
    }
    if opts.out.as_os_str().is_empty() {
        return Err("нужен --out <dir>".into());
    }
    Ok(Some(opts))
}

fn source_from(opts: &Options, duration_ms: u64) -> Result<LiveSource, String> {
    let source = if opts.source == "testsrc" {
        LiveSource::TestPattern {
            width: opts.width,
            height: opts.height,
            fps: opts.fps,
            duration_ms,
        }
    } else if let Some(path) = opts.source.strip_prefix("file:") {
        LiveSource::File(PathBuf::from(path))
    } else if let Some(device) = opts.source.strip_prefix("camera:") {
        LiveSource::Camera {
            device: device.to_string(),
            width: opts.width,
            height: opts.height,
            fps: opts.fps,
            duration_ms,
        }
    } else {
        return Err(format!(
            "--source: ожидается testsrc | file:<path> | camera:<device>, а не {:?}",
            opts.source
        ));
    };
    Ok(source)
}

fn run(opts: &Options) -> Result<(), String> {
    let duration_ms = opts
        .seconds
        .checked_mul(1000)
        .ok_or("--seconds: переполнение")?;
    let source = source_from(opts, duration_ms)?;
    let cfg = SegmenterConfig {
        segment_ms: opts.segment_ms,
        video_bitrate_bps: 600_000,
        audio_bitrate_bps: 64_000,
    };
    let raw_dir = opts.out.join("raw");
    let live_dir = opts.out.join("live");

    let raw = run_segmenter(&opts.ffmpeg, &source, &cfg, &raw_dir).map_err(|e| e.to_string())?;

    let expected = if matches!(source, LiveSource::TestPattern { .. }) {
        let seg = opts.segment_ms as u64;
        let expected = (duration_ms + seg - 1) / seg;
        if raw.segment_count() as u64 != expected {
            return Err(format!(
                "ffmpeg выдал {} сегментов вместо ожидаемых {expected}",
                raw.segment_count()
            ));
        }
        Some(expected)
    } else {
        None
    };

    let policy = LivePolicy {
        visibility: LiveVisibility::Public,
        constraints: LiveConstraints::default(),
        dvr_seconds: 120,
        selected: Vec::new(),
        subscribers_channel: None,
    };
    let rendition = LiveRendition {
        name: "src".into(),
        codec: "avc1.42E01F+mp4a.40.2".into(),
        width: opts.width,
        height: opts.height,
        bitrate_bps: cfg.video_bitrate_bps + cfg.audio_bitrate_bps,
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis() as u64;
    let root_key = video_live::generate_root_key();
    let mut live = LoopbackLive::start(LoopbackConfig {
        seed_hex: &opts.seed_hex,
        root_key,
        title: "video-live-demo",
        ts: (now_ms / 1000).max(1),
        segment_ms: opts.segment_ms,
        epoch_segments: DEFAULT_EPOCH_SEGMENTS,
        policy,
        rendition,
        recording: opts.recording,
        relay_store_id: "relay",
        out_dir: &live_dir,
    })
    .map_err(|e| e.to_string())?;

    let init_bytes = raw.init_bytes().map_err(|e| e.to_string())?;
    let init_blob = live.seal_init(&init_bytes).map_err(|e| e.to_string())?;
    let mut recorder = if opts.recording {
        Some(
            LocalRecorder::begin(&opts.out.join(RECORDING_NAME), &init_bytes)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };

    let mut plaintexts: Vec<Vec<u8>> = Vec::with_capacity(raw.segment_count());
    for seq in 0..raw.segment_count() {
        let plain = raw.read_segment(seq as u64).map_err(|e| e.to_string())?;
        let now = now_ms + seq as u64 * opts.segment_ms as u64;
        let entry = live.publish(&plain, now).map_err(|e| e.to_string())?;
        if entry.seq != seq as u64 {
            return Err(format!("seq {seq} записан как {}", entry.seq));
        }
        if let Some(rec) = recorder.as_mut() {
            rec.append(seq as u64, &plain).map_err(|e| e.to_string())?;
        }
        plaintexts.push(plain);
    }
    let end_now = now_ms + raw.segment_count() as u64 * opts.segment_ms as u64;
    let index = live.end(end_now).map_err(|e| e.to_string())?;
    let rec_stats = match recorder {
        Some(rec) => Some(rec.finish().map_err(|e| e.to_string())?),
        None => None,
    };

    // Проверка кругового обмена: каждый блоб расшифровывается тем же ключом
    // эпохи и совпадает с исходным сегментом; адрес = SHA-256 контейнера.
    let live_id = live.live_id().to_string();
    let init_container = std::fs::read(live_dir.join(INIT_BLOB_NAME))
        .map_err(|e| format!("{INIT_BLOB_NAME}: {e}"))?;
    if video_live::segment_blob_id(&init_container) != init_blob.blob_id {
        return Err("init blob_id mismatch".into());
    }
    if open_init(&root_key, &live_id, &init_container).map_err(|e| e.to_string())? != init_bytes {
        return Err("init round-trip mismatch".into());
    }
    for (i, entry) in index.segments.iter().enumerate() {
        let container = std::fs::read(live_dir.join(&entry.blob.file))
            .map_err(|e| format!("{}: {e}", entry.blob.file))?;
        if video_live::segment_blob_id(&container) != entry.blob.blob_id {
            return Err(format!("blob_id mismatch at seq {}", entry.seq));
        }
        let (header, plain) = video_live::open_segment_at(
            &root_key,
            &live_id,
            index.epoch_segments,
            entry.seq,
            &container,
        )
        .map_err(|e| format!("seq {}: {e}", entry.seq))?;
        if header.seq != entry.seq || header.epoch != entry.epoch || plain != plaintexts[i] {
            return Err(format!("round-trip mismatch at seq {}", entry.seq));
        }
    }

    let mut decoded = false;
    let mut decoded_duration_s: Option<f64> = None;
    if let Some(rec) = &rec_stats {
        if opts.decode {
            let probe = Command::new(&opts.ffprobe)
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "format=duration",
                    "-of",
                    "default=nw=1:nk=1",
                ])
                .arg(&rec.path)
                .output()
                .map_err(|e| format!("{}: {e}", opts.ffprobe))?;
            if !probe.status.success() {
                return Err(format!(
                    "ffprobe failed: {}",
                    String::from_utf8_lossy(&probe.stderr).trim()
                ));
            }
            let dur: f64 = String::from_utf8_lossy(&probe.stdout)
                .trim()
                .parse()
                .map_err(|_| "ffprobe: длительность не число".to_string())?;
            let expected_s = duration_ms as f64 / 1000.0;
            let tol_s = opts.segment_ms as f64 / 1000.0 + 0.5;
            if (dur - expected_s).abs() > tol_s {
                return Err(format!(
                    "запись длится {dur:.3} с вместо ~{expected_s:.3} с"
                ));
            }
            let dec = Command::new(&opts.ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
                .arg(&rec.path)
                .args(["-f", "null", "-"])
                .output()
                .map_err(|e| format!("{}: {e}", opts.ffmpeg))?;
            if !dec.status.success() {
                return Err(format!(
                    "decode failed: {}",
                    String::from_utf8_lossy(&dec.stderr).trim()
                ));
            }
            decoded = true;
            decoded_duration_s = Some(dur);
        }
    }

    let encrypted_bytes: u64 = index.segments.iter().map(|s| s.blob.size).sum();
    let epochs = index
        .segments
        .iter()
        .map(|s| s.epoch)
        .max()
        .map(|e| e + 1)
        .unwrap_or(0);
    let summary = serde_json::json!({
        "ok": true,
        "live_id": live_id,
        "segments": index.segments.len(),
        "segments_expected": expected,
        "segment_ms": opts.segment_ms,
        "epoch_segments": index.epoch_segments,
        "epochs": epochs,
        "encrypted_bytes": encrypted_bytes,
        "init_bytes": init_blob.size,
        "recording": rec_stats.as_ref().map(|s| s.path.to_string_lossy().to_string()),
        "recording_bytes": rec_stats.as_ref().map(|s| s.bytes),
        "decoded": decoded,
        "decoded_duration_s": decoded_duration_s,
    });
    println!("{summary}");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match parse_args(&args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return;
        }
        Err(e) => {
            eprintln!("video-live-demo: {e}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(&opts) {
        eprintln!("video-live-demo: {e}");
        std::process::exit(1);
    }
}
