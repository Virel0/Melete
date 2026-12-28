//! AV1 conversions: av1_nvenc on the GPU, SVT-AV1 on the CPU, in fragmented MP4 with HDR kept.

use super::*;

fn av1(max_height: Option<i64>) -> Settings {
    Settings {
        video_codec: Some(VideoCodec::Av1),
        max_height,
        ..Settings::default()
    }
}

#[test]
fn av1_is_asked_for_by_name() {
    let asked: Settings = serde_json::from_value(serde_json::json!({ "video_codec": "av1" }))
        .expect("av1 is a video codec");
    assert_eq!(asked.video_codec, Some(VideoCodec::Av1));
    assert_eq!(asked.validate(), Ok(()));
}

#[test]
fn sdr_av1_on_the_gpu_and_the_cpu() {
    let sdr = info("h264", 1080, "yuv420p", None);
    let p = plan_for(&sdr, av1(None), Hardware::Nvenc);
    assert!(p.fmp4 && !p.ten_bit && !p.tonemap && p.gpu_decode);
    let a = args(&p, Hardware::Nvenc, 0);
    assert_eq!(value_after(&a, "-c:v"), Some("av1_nvenc"));
    assert_eq!(value_after(&a, "-preset"), Some("p4"));
    assert_eq!(value_after(&a, "-forced-idr"), Some("1"));
    assert_eq!(value_after(&a, "-b:v"), Some("10000000"));
    assert_eq!(value_after(&a, "-maxrate"), Some("10000000"));
    assert_eq!(value_after(&a, "-bufsize"), Some("20000000"));
    // AV1's sample entry is av01, the muxer's own, and its Main profile the encoder's.
    assert_eq!(value_after(&a, "-tag:v"), None);
    assert_eq!(value_after(&a, "-profile:v"), None);
    assert_eq!(value_after(&a, "-hls_segment_type"), Some("fmp4"));
    assert_eq!(value_after(&a, "-hls_fmp4_init_filename"), Some("init.mp4"));
    assert!(
        value_after(&a, "-hls_segment_filename")
            .unwrap()
            .ends_with("seg%d.m4s")
    );

    let software = plan_for(&sdr, av1(None), Hardware::Software);
    let a = args(&software, Hardware::Software, 0);
    assert_eq!(value_after(&a, "-c:v"), Some("libsvtav1"));
    assert_eq!(value_after(&a, "-preset"), Some("10"));
    assert_eq!(value_after(&a, "-dolbyvision"), Some("0"));
    assert_eq!(value_after(&a, "-b:v"), Some("10000000"));
    // SVT-AV1 refuses a peak rate beside a bit rate.
    assert_eq!(value_after(&a, "-maxrate"), None);
    assert_eq!(value_after(&a, "-bufsize"), None);
    assert_eq!(value_after(&a, "-profile:v"), None);
    assert_eq!(value_after(&a, "-vf"), Some("format=yuv420p"));
    assert_eq!(
        value_after(&a, "-force_key_frames"),
        Some("expr:gte(t,n_forced*6)")
    );
}

/// Check both choices everywhere. Exercise the fallback even on newer x86 processors.
/// On ARM, forcing plain C can leave SVT-AV1 without working picture operations.
#[test]
fn av1_encodes_with_the_fallback_on_x86_and_native_code_elsewhere() {
    let encoder = |avx| crate::transcode::software::software_encoder(VideoCodec::Av1, avx);
    assert!(!encoder(true).contains(&"-svtav1-params"));
    let plain = encoder(false);
    assert!(plain.ends_with(&["-svtav1-params", "asm=c"]), "{plain:?}");
    let options = if cfg!(target_arch = "x86_64") {
        plain
    } else {
        assert!(crate::transcode::software::has_avx());
        encoder(true)
    };
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("encoded.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=320x240:rate=24:duration=1")
        .args(options)
        .args(["-pix_fmt", "yuv420p", "-b:v", "300000"])
        .arg(&made)
        .status()
        .expect("ffmpeg is installed");
    assert!(status.success());
    assert!(std::fs::metadata(&made).unwrap().len() > 5_000);
}

#[test]
fn hdr10_av1_stays_hdr10_in_ten_bits() {
    let hdr = info("hevc", 2160, "yuv420p10le", Some("HDR10"));
    let p = plan_for(&hdr, av1(Some(1080)), Hardware::Nvenc);
    assert!(p.fmp4 && p.ten_bit && !p.tonemap && p.gpu_decode);
    let a = args(&p, Hardware::Nvenc, 0);
    assert_eq!(value_after(&a, "-c:v"), Some("av1_nvenc"));
    assert_eq!(
        value_after(&a, "-vf"),
        Some("scale_cuda=w=-2:h=1080:format=p010le")
    );
    // CPU-decoded 10-bit frames go up to the GPU as p010.
    let mut cpu_decoded = p.clone();
    cpu_decoded.gpu_decode = false;
    assert_eq!(
        value_after(&args(&cpu_decoded, Hardware::Nvenc, 0), "-vf"),
        Some("format=p010le,hwupload_cuda,scale_cuda=w=-2:h=1080:format=p010le")
    );

    let software = plan_for(&hdr, av1(Some(1080)), Hardware::Software);
    assert!(software.ten_bit && !software.tonemap);
    let a = args(&software, Hardware::Software, 0);
    assert_eq!(value_after(&a, "-c:v"), Some("libsvtav1"));
    assert_eq!(
        value_after(&a, "-vf"),
        Some("scale=-2:1080,format=yuv420p10le")
    );
    let hlg = info("hevc", 2160, "yuv420p10le", Some("HLG"));
    assert!(plan_for(&hlg, av1(None), Hardware::Software).ten_bit);

    // As for HEVC: Dolby Vision with no HDR10 picture, and burned-in subtitles, are SDR.
    let dv = info("hevc", 2160, "yuv420p10le", Some("Dolby Vision"));
    let p = plan_for(&dv, av1(None), Hardware::Software);
    assert!(p.tonemap && !p.ten_bit && p.fmp4);
    let burned = Settings {
        burn_subtitle: Some("s3".into()),
        ..av1(None)
    };
    let p = plan_for(&with_subtitles(hdr.clone()), burned, Hardware::Software);
    assert!(p.tonemap && !p.ten_bit && p.fmp4);
}

#[test]
fn av1_held_to_a_high_bitrate_keeps_the_source_size() {
    let hdr = info("hevc", 2160, "yuv420p10le", Some("HDR10"));
    let held = |codec| Settings {
        video_codec: Some(codec),
        max_bitrate: Some(30_000_000),
        ..Settings::default()
    };
    assert_eq!(
        plan_for(&hdr, held(VideoCodec::Av1), Hardware::Nvenc).height,
        None
    );
    assert_eq!(
        plan_for(&hdr, held(VideoCodec::H264), Hardware::Nvenc).height,
        Some(1440)
    );
}

/// An 8-second 10-bit HDR10 HEVC clip with mastering display and light level metadata.
fn hdr10_clip(dir: &Path) -> PathBuf {
    let clip = dir.join("hdr10.mkv");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=320x240:rate=24:duration=8")
        .args(["-c:v", "libx265", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p10le", "-color_primaries", "bt2020"])
        .args(["-color_trc", "smpte2084", "-colorspace", "bt2020nc"])
        .args([
            "-x265-params",
            "log-level=error:hdr10=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc\
             :master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)\
             :max-cll=1000,400",
        ])
        .arg(&clip)
        .status()
        .expect("ffmpeg is installed");
    assert!(status.success());
    clip
}

/// ffprobe's JSON for the first video stream and its first frame, from `init` and `segment`
/// joined.
fn probe_joined(init: &Path, segment: &Path) -> serde_json::Value {
    let joined = segment.with_extension("whole.mp4");
    let mut bytes = std::fs::read(init).unwrap();
    bytes.extend(std::fs::read(segment).unwrap());
    std::fs::write(&joined, bytes).unwrap();
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-read_intervals"])
        .args(["%+#1", "-show_streams", "-show_frames", "-of", "json"])
        .arg(&joined)
        .output()
        .unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

#[tokio::test]
async fn hdr10_converts_to_ten_bit_av1_with_its_colours_and_mastering_data() {
    let dir = tempfile::tempdir().unwrap();
    let clip = hdr10_clip(dir.path());
    let source = crate::probe::probe(Path::new("ffprobe"), &clip)
        .await
        .unwrap();
    let p = plan(clip, &source, &av1(None), Hardware::Software).unwrap();
    assert!(p.ten_bit && !p.tonemap && p.fmp4);
    let t = Transcoder::new("ffmpeg".into(), Hardware::Software, dir.path().join("t"), 4);
    let init = t.init(b"av1", &p).await.unwrap();
    let segment = t.segment(b"av1", &p, 0).await.unwrap();
    assert!(segment.ends_with("seg0.m4s"), "{}", segment.display());

    let probed = probe_joined(&init, &segment);
    let stream = &probed["streams"][0];
    assert_eq!(stream["codec_name"], "av1", "{stream}");
    assert_eq!(stream["pix_fmt"], "yuv420p10le", "{stream}");
    assert_eq!(stream["color_primaries"], "bt2020", "{stream}");
    assert_eq!(stream["color_transfer"], "smpte2084", "{stream}");
    assert_eq!(stream["color_space"], "bt2020nc", "{stream}");
    let frame = &probed["frames"][0];
    let side_data = frame["side_data_list"].as_array().expect("side data");
    let of_type = |name: &str| side_data.iter().find(|d| d["side_data_type"] == name);
    let mastering = of_type("Mastering display metadata").expect("mastering display data");
    let peak = mastering["max_luminance"].as_str().unwrap();
    let (n, d) = peak.split_once('/').unwrap();
    let nits = n.parse::<f64>().unwrap() / d.parse::<f64>().unwrap();
    assert!((nits - 1000.0).abs() < 1.0, "{mastering}");
    let light = of_type("Content light level metadata").expect("content light level");
    assert_eq!(light["max_content"], 1000, "{light}");
    assert_eq!(light["max_average"], 400, "{light}");
}

#[tokio::test]
async fn av1_runs_of_a_session_share_one_init_section() {
    let dir = tempfile::tempdir().unwrap();
    let clip = crate::probe::testing::make_long_clip(dir.path(), 20);
    let t = Transcoder::new("ffmpeg".into(), Hardware::Software, dir.path().join("t"), 4);
    let p = Plan {
        duration: 20.0,
        codec: VideoCodec::Av1,
        fmp4: true,
        ..real_plan(&clip)
    };
    let through_init = t.init(b"through", &p).await.unwrap();
    for n in 0..2 {
        t.segment(b"through", &p, n).await.unwrap();
    }
    let a = t.segment(b"through", &p, 2).await.unwrap();
    let b = t.segment(b"seeked", &p, 2).await.unwrap();
    assert_eq!(t.running_start(b"seeked"), Some(2));
    let seeked_init = t.init(b"seeked", &p).await.unwrap();
    assert_eq!(
        std::fs::read(&through_init).unwrap(),
        std::fs::read(&seeked_init).unwrap(),
        "one init"
    );
    let through = video_packets(&a, Some(&through_init));
    let seeked = video_packets(&b, Some(&seeked_init));
    assert!(through[0].1.contains('K') && seeked[0].1.contains('K'));
    let times = |packets: Vec<(f64, String)>| -> Vec<f64> {
        let mut times: Vec<f64> = packets.into_iter().map(|(pts, _)| pts).collect();
        times.sort_by(f64::total_cmp);
        times
    };
    assert_eq!(
        times(through),
        times(seeked),
        "segment 2 after a seek has frames at the same times"
    );
}
