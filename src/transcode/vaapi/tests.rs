use super::super::gpu::testing::ffmpeg_with_chip;
use super::*;

const CHIP: Chip = Chip {
    node: Some(129),
    hevc: true,
    hevc_ten_bit: true,
    av1: false,
};

fn args(plan: &Plan, abilities: Abilities) -> Vec<String> {
    ffmpeg_args_for(plan, Hardware::Vaapi(CHIP), abilities, 0, Path::new("/t"))
        .into_iter()
        .map(|a| a.into_string().unwrap())
        .collect()
}

fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    &args[args.iter().position(|a| a == name).unwrap() + 1]
}

fn hdr(codec: VideoCodec, ten_bit: bool) -> Plan {
    Plan {
        gpu_decode: true,
        height: Some(1080),
        tonemap: !ten_bit,
        deinterlace: false,
        high_bit_depth: true,
        codec,
        ten_bit,
        fmp4: codec != VideoCodec::H264,
        ..check_plan()
    }
}

#[test]
fn video_stays_on_the_chip_from_decoding_to_encoding() {
    let plan = Plan {
        gpu_decode: true,
        height: Some(720),
        ..check_plan()
    };
    let a = args(&plan, Abilities::default());
    assert_eq!(after(&a, "-init_hw_device"), "vaapi=va:/dev/dri/renderD129");
    assert_eq!(after(&a, "-hwaccel"), "vaapi");
    assert!(
        a.iter().position(|x| x == "-hwaccel") < a.iter().position(|x| x == "-i"),
        "options of the input"
    );
    assert_eq!(
        after(&a, "-vf"),
        "format=nv12|vaapi,hwupload,scale_vaapi=w=-2:h=720:format=nv12"
    );
    assert_eq!(after(&a, "-c:v"), "h264_vaapi");
    assert_eq!(after(&a, "-rc_mode"), "VBR", "no padding");
    assert_eq!(after(&a, "-b:v"), "500000");

    // Decoded on the processor, the frames go up to the chip by the same filters.
    let on_cpu = Plan {
        gpu_decode: false,
        ..plan
    };
    let b = args(&on_cpu, Abilities::default());
    assert!(!b.contains(&"-hwaccel".to_owned()));
    assert_eq!(after(&b, "-vf"), after(&a, "-vf"));
}

#[test]
fn hdr_is_kept_on_the_chip_or_tone_mapped_beside_it() {
    let kept = args(&hdr(VideoCodec::Hevc, true), Abilities::default());
    assert_eq!(
        after(&kept, "-vf"),
        "format=p010le|vaapi,hwupload,scale_vaapi=w=-2:h=1080:format=p010"
    );
    assert_eq!(after(&kept, "-c:v"), "hevc_vaapi");
    assert_eq!(after(&kept, "-profile:v"), "main10");

    let mapped = hdr(VideoCodec::H264, false);
    let vf = |abilities| after(&args(&mapped, abilities), "-vf").to_owned();
    let quick = vf(Abilities { tonemapx: true });
    assert!(
        quick.starts_with(
            "format=p010le|vaapi,hwupload,scale_vaapi=w=-2:h=1080:format=p010,hwdownload,format=p010le,tonemapx="
        ) && quick.ends_with(":r=tv:format=nv12,format=nv12,hwupload"),
        "{quick}"
    );
    assert!(vf(Abilities::default()).contains("format=p010le,zscale="));

    // Dolby Vision with no other picture is tone mapped whole, before anything else.
    let five = Plan {
        dolby_vision_only: true,
        gpu_decode: false,
        ..mapped
    };
    let a = args(&five, Abilities { tonemapx: true });
    assert!(after(&a, "-vf").starts_with("scale=-2:1080,tonemapx="));
    assert!(after(&a, "-vf").ends_with("r=tv,format=nv12,hwupload"));
}

#[test]
fn subtitles_are_drawn_in_memory_between_the_chips_steps() {
    let mut plan = Plan {
        gpu_decode: true,
        burn: Some(Burn::text("/c/subtitles/k.ass".into()).unwrap()),
        ..check_plan()
    };
    let a = args(&plan, Abilities::default());
    assert_eq!(
        after(&a, "-filter_complex"),
        "[0:0]format=nv12|vaapi,hwupload,scale_vaapi=format=nv12,hwdownload,format=nv12,subtitles=filename=/c/subtitles/k.ass,format=nv12,hwupload[out]"
    );
    plan.burn = Some(Burn::Picture {
        index: 3,
        width: 1920,
        height: 1080,
    });
    let a = args(&plan, Abilities::default());
    let graph = after(&a, "-filter_complex");
    assert!(
        graph.contains("hwdownload,format=nv12[main];[main][sub]overlay=")
            && graph.ends_with("format=nv12,hwupload[out]"),
        "{graph}"
    );
}

#[test]
fn a_whole_file_is_decoded_on_the_chip_too_but_not_a_copy() {
    let whole = |plan: &Plan| -> Vec<String> {
        let hw = Hardware::Vaapi(CHIP);
        whole_file_args(plan, hw, Abilities::default(), Path::new("/o.mp4"))
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect()
    };
    let a = whole(&hdr(VideoCodec::Hevc, true));
    assert_eq!(after(&a, "-hwaccel"), "vaapi");
    assert_eq!(after(&a, "-c:v"), "hevc_vaapi");
    let copy = Plan {
        codec: VideoCodec::Copy,
        ..check_plan()
    };
    assert!(!whole(&copy).contains(&"-init_hw_device".to_owned()));
}

#[test]
fn the_first_intel_or_amd_device_is_the_one() {
    let dir = tempfile::tempdir().unwrap();
    let (devices, about) = (dir.path().join("dri"), dir.path().join("drm"));
    std::fs::create_dir(&devices).unwrap();
    assert_eq!(find_node(&devices, &about), None);
    for (name, vendor) in [
        ("card0", "0x8086"),
        ("renderD128", "0x10de"),
        ("renderD130", "0x8086"),
        ("renderD129", "0x1002"),
    ] {
        std::fs::write(devices.join(name), "").unwrap();
        let device = about.join(name).join("device");
        std::fs::create_dir_all(&device).unwrap();
        std::fs::write(device.join("vendor"), format!("{vendor}\n")).unwrap();
    }
    assert_eq!(find_node(&devices, &about), Some(129));
}

fn transcoder(ffmpeg: PathBuf, dir: &Path) -> Arc<Transcoder> {
    let looked_up = Chip {
        node: Some(129),
        ..Chip::default()
    };
    Transcoder::new(ffmpeg, Hardware::Vaapi(looked_up), dir.join("t"), 4)
}

#[tokio::test]
async fn a_check_finds_what_the_chip_encodes_and_the_rest_is_the_processors() {
    let dir = tempfile::tempdir().unwrap();
    let (_bin, ffmpeg) = ffmpeg_with_chip("h264_vaapi hevc_vaapi", "testsrc2");
    let t = transcoder(ffmpeg, dir.path());
    assert_eq!(t.hardware(), Hardware::Software, "not looked for yet");
    t.check_gpu().await;
    assert_eq!(t.gpu_problem(), None);
    assert_eq!(t.hardware(), Hardware::Vaapi(CHIP));
    let on = |codec, ten_bit| t.hardware_for(&hdr(codec, ten_bit));
    assert_eq!(on(VideoCodec::H264, false), Hardware::Vaapi(CHIP));
    assert_eq!(on(VideoCodec::Hevc, true), Hardware::Vaapi(CHIP));
    assert_eq!(on(VideoCodec::Av1, true), Hardware::Software);
}

#[tokio::test]
async fn a_chip_whose_picture_comes_out_blank_isnt_used() {
    let dir = tempfile::tempdir().unwrap();
    let (_bin, ffmpeg) = ffmpeg_with_chip("h264_vaapi", "color=c=green");
    let t = transcoder(ffmpeg, dir.path());
    t.check_gpu().await;
    assert_eq!(
        t.gpu_problem().as_deref(),
        Some("the test encode came out blank")
    );
    assert_eq!(t.hardware(), Hardware::Software);
}

#[tokio::test]
async fn a_run_that_fails_on_the_chip_plays_on_the_processor() {
    let dir = tempfile::tempdir().unwrap();
    let clip = crate::probe::testing::make_long_clip(dir.path(), 20);
    // Its test encodes work, and nothing else does.
    let (_bin, ffmpeg) = ffmpeg_with_chip("h264_vaapi", "testsrc2");
    let t = transcoder(ffmpeg, dir.path());
    t.check_gpu().await;
    let plan = Plan {
        input: clip,
        duration: 20.0,
        gpu_decode: true,
        audio: Some(1),
        ..check_plan()
    };
    t.segment(b"one", &plan, 0).await.unwrap();
    let running = t.running.lock().unwrap();
    let run = &running[b"one".as_slice()];
    assert_eq!((run.hw, run.on_cpu), (Hardware::Software, true));
    assert!(t.gpu.lock().unwrap().asked, "the chip is to be checked");
}
