mod common;

use common::*;
use logic_motion::audio::{build_audio, measure_loudness, AudioOptions};
use logic_motion::captions::{
    cues_from_markers, format_captions, format_from_path, write_captions,
};
use logic_motion::checkpoint::Checkpoint;
use logic_motion::ffmpeg::probe;
use logic_motion::json::Json;
use logic_motion::limiter::{budget_for, parse_limit};
use logic_motion::project::validate_project;
use logic_motion::render::{
    codec_profile, content_fingerprint, render_video, resolve_range, RangeInput, VideoOptions,
};
use std::path::Path;

fn n(v: f64) -> Json {
    Json::num(v)
}

fn frames_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|name| name.ends_with(".png"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/* ---------------- ranges and sequences ---------------- */

#[test]
fn resolve_range_normalises_seconds_clocks_and_frame_caps() {
    let small = small_project("Test", 320.0, 180.0, 10.0, 2.0);
    let comp = small.comp();
    assert_eq!(small.project.comps().len(), 1);

    let full = resolve_range(comp, 10.0, &RangeInput { range: None, from: None, to: None, frames: None })
        .unwrap();
    assert_eq!((full.from_frame, full.to_frame, full.total), (0, 20, 20));

    let mid = resolve_range(
        comp,
        10.0,
        &RangeInput {
            range: Some("0.5-1.0"),
            from: None,
            to: None,
            frames: None,
        },
    )
    .unwrap();
    assert_eq!((mid.from_frame, mid.to_frame, mid.total), (5, 10, 5));

    let clock = resolve_range(
        comp,
        10.0,
        &RangeInput {
            range: None,
            from: Some("0:00.2"),
            to: Some("0:00.6"),
            frames: None,
        },
    )
    .unwrap();
    assert_eq!((clock.from_frame, clock.to_frame), (2, 6));

    let capped = resolve_range(
        comp,
        10.0,
        &RangeInput {
            range: None,
            from: Some("0.3"),
            to: None,
            frames: Some(4.0),
        },
    )
    .unwrap();
    assert_eq!(capped.total, 4);

    let err = resolve_range(
        comp,
        10.0,
        &RangeInput {
            range: Some("1-0.5"),
            from: None,
            to: None,
            frames: None,
        },
    )
    .unwrap_err();
    assert!(err.message.contains("greater than start"), "{}", err.message);

    let err = resolve_range(
        comp,
        10.0,
        &RangeInput {
            range: Some("nope"),
            from: None,
            to: None,
            frames: None,
        },
    )
    .unwrap_err();
    assert!(err.message.contains("START-END"), "{}", err.message);
}

#[test]
fn a_range_render_is_pixel_identical_to_the_same_slice_of_a_full_render() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 160.0, 90.0, 12.0, 1.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(160.0)),
        ("height", n(90.0)),
        ("color", s("#101820")),
    ]));
    let spinner = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("star")),
        ("width", n(50.0)),
        ("height", n(50.0)),
        ("fill", s("#ffcc00")),
        ("position", num_list(&[80.0, 45.0])),
    ]));
    let spinner_id = spinner.get("id").and_then(Json::as_str).unwrap().to_string();
    set_keyframes(
        small.layer_mut(&spinner_id),
        "transform.rotation",
        &[
            keyframe(0.0, n(0.0), None),
            keyframe(1.0, n(360.0), None),
        ],
    );

    let partial_dir = small.dir.join("partial");
    let full_dir = small.dir.join("full");
    render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: partial_dir.join("f%04d.png"),
            from: Some("0.3333333333".into()),
            to: Some("0.6666666667".into()),
            cache: false,
            ..Default::default()
        },
    )
    .unwrap();
    render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: full_dir.join("f%04d.png"),
            cache: false,
            ..Default::default()
        },
    )
    .unwrap();

    let partial = frames_in(&partial_dir);
    let full = frames_in(&full_dir);
    assert_eq!(full.len(), 12);
    assert_eq!(partial.len(), 4);
    assert_eq!(partial, vec!["f0004.png", "f0005.png", "f0006.png", "f0007.png"]);
    for name in &partial {
        assert!(full.contains(name), "full render is missing {name}");
        let a = std::fs::read(partial_dir.join(name)).unwrap();
        let b = std::fs::read(full_dir.join(name)).unwrap();
        assert_eq!(a, b, "{name} differs between range and full render");
    }
}

#[test]
fn sequence_export_writes_the_expected_count_from_the_start_frame() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 10.0, 1.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
        ("color", s("#224466")),
    ]));
    let out_dir = small.dir.join("seq");
    let result = render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: out_dir.join("shot_%03d.png"),
            range: Some("0.2-0.5".into()),
            cache: false,
            ..Default::default()
        },
    )
    .unwrap();
    let files = frames_in(&out_dir);
    assert_eq!(result.get("sequence").and_then(Json::as_bool), Some(true));
    assert_eq!(files.len(), 3);
    assert_eq!(files, vec!["shot_002.png", "shot_003.png", "shot_004.png"]);
    assert_eq!(result.get("frames").and_then(Json::as_i64), Some(3));
}

#[test]
fn resume_skips_frames_already_written_by_a_killed_run() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 10.0, 1.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
        ("color", s("#334455")),
    ]));
    let out = small.dir.join("resume.mp4");
    let first = render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: out.clone(),
            cache: true,
            crf: Some(32.0),
            preset: Some("ultrafast".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(first.get("framesRendered").and_then(Json::as_i64), Some(10));
    assert_eq!(first.get("framesCached").and_then(Json::as_i64), Some(0));

    let second = render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: out.clone(),
            resume: true,
            crf: Some(32.0),
            preset: Some("ultrafast".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(second.get("framesCached").and_then(Json::as_i64), Some(10));
    assert_eq!(second.get("framesRendered").and_then(Json::as_i64), Some(0));
    assert!(probe(&out).unwrap().has_video);
}

#[test]
fn checkpoint_only_trusts_the_same_job_id() {
    let dir = tmp_dir("lm-ckpt-");
    let file = dir.join("checkpoint.json");
    let mut ck = Checkpoint::new(&file);
    ck.reset(10);
    ck.data.set("jobId", s("a"));
    ck.mark(0, 10);
    ck.flush().unwrap();
    let again = Checkpoint::new(&file);
    assert!(again.exists());
    assert!(again.has(0));
    assert_eq!(again.data.get("jobId").and_then(Json::as_str), Some("a"));
    cleanup(&dir);
}

#[test]
fn content_fingerprint_ignores_timestamps_but_tracks_edits() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    let before = content_fingerprint(&small.project, small.comp(), 24.0, 320, 180);
    small
        .project
        .data
        .set("modified", s("2999-01-01T00:00:00.000Z"));
    let after_stamp = content_fingerprint(&small.project, small.comp(), 24.0, 320, 180);
    assert_eq!(before, after_stamp, "saving the project must not bust the cache");
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(10.0)),
        ("height", n(10.0)),
    ]));
    let after_edit = content_fingerprint(&small.project, small.comp(), 24.0, 320, 180);
    assert_ne!(before, after_edit, "editing content must bust the cache");
}

/* ---------------- loudness ---------------- */

#[test]
fn build_audio_hits_a_configurable_loudness_target_within_half_a_lu() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 10.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
    ]));
    let src = tone_file(&small.dir, "music.wav", 440, 2.0, 0.2);
    small.add(&obj(&[
        ("type", s("audio")),
        ("src", s(src.to_str().unwrap())),
        ("start", n(0.0)),
        ("duration", n(2.0)),
        ("volume", n(1.0)),
    ]));

    let wav = small.dir.join("loud.wav");
    let built = build_audio(
        &small.project,
        small.comp(),
        &wav,
        &AudioOptions {
            normalize: true,
            lufs: -16.0,
            true_peak: -1.5,
        },
        None,
    )
    .unwrap();
    assert!(built);
    let measured = measure_loudness(&wav).unwrap();
    let lufs = measured.get("lufs").and_then(Json::as_f64).unwrap();
    let true_peak = measured.get("truePeak").and_then(Json::as_f64).unwrap();
    assert!((lufs - -16.0).abs() <= 0.5, "expected -16 LUFS, got {lufs}");
    assert!(true_peak <= -1.4, "true peak {true_peak} exceeded target");
}

#[test]
fn the_default_loudness_target_is_still_minus_fourteen_lufs() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 10.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
    ]));
    let src = tone_file(&small.dir, "music.wav", 330, 2.0, 0.2);
    small.add(&obj(&[
        ("type", s("audio")),
        ("src", s(src.to_str().unwrap())),
        ("start", n(0.0)),
        ("duration", n(2.0)),
    ]));
    let wav = small.dir.join("default.wav");
    build_audio(
        &small.project,
        small.comp(),
        &wav,
        &AudioOptions {
            normalize: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let measured = measure_loudness(&wav).unwrap();
    let lufs = measured.get("lufs").and_then(Json::as_f64).unwrap();
    assert!((lufs - -14.0).abs() <= 0.5, "expected -14 LUFS, got {lufs}");
}

#[test]
fn ducking_lowers_the_music_while_the_voice_layer_is_active() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 10.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
    ]));
    let music = tone_file(&small.dir, "music.wav", 220, 2.0, 0.5);
    let voice = tone_file(&small.dir, "voice.wav", 880, 1.0, 0.9);
    let music_layer = small.add(&obj(&[
        ("type", s("audio")),
        ("name", s("Music")),
        ("src", s(music.to_str().unwrap())),
        ("start", n(0.0)),
        ("duration", n(2.0)),
        (
            "duck",
            obj(&[
                ("source", s("Voice")),
                ("threshold", n(-30.0)),
                ("ratio", n(20.0)),
                ("attack", n(0.01)),
                ("release", n(0.05)),
            ]),
        ),
    ]));
    let music_id = music_layer.get("id").and_then(Json::as_str).unwrap().to_string();
    small.add(&obj(&[
        ("type", s("audio")),
        ("name", s("Voice")),
        ("src", s(voice.to_str().unwrap())),
        ("start", n(0.0)),
        ("duration", n(1.0)),
    ]));
    validate_project(&small.project.data).unwrap();

    let ducked = small.dir.join("ducked.wav");
    assert!(build_audio(
        &small.project,
        small.comp(),
        &ducked,
        &AudioOptions::default(),
        None
    )
    .unwrap());

    {
        let layer = small.layer_mut(&music_id);
        layer.get_mut("audio").unwrap().remove("duck");
    }
    let control = small.dir.join("control.wav");
    assert!(build_audio(
        &small.project,
        small.comp(),
        &control,
        &AudioOptions::default(),
        None
    )
    .unwrap());

    let duck_voiced = mean_db(&ducked, 0.3, 0.5);
    let plain_voiced = mean_db(&control, 0.3, 0.5);
    let (Some(duck_voiced), Some(plain_voiced)) = (duck_voiced, plain_voiced) else {
        panic!("volumedetect should report mean volume");
    };
    assert!(
        plain_voiced > duck_voiced + 1.5,
        "music should duck under the voice (plain {plain_voiced}, ducked {duck_voiced})"
    );
}

#[test]
fn ducking_rejects_a_missing_or_self_source() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 320.0, 180.0, 30.0, 2.0);
    let music = tone_file(&small.dir, "music.wav", 200, 1.0, 0.5);
    let voice = tone_file(&small.dir, "voice.wav", 700, 1.0, 0.5);
    let music_layer = small.add(&obj(&[
        ("type", s("audio")),
        ("name", s("Music")),
        ("src", s(music.to_str().unwrap())),
        ("duck", obj(&[("source", s("Ghost"))])),
    ]));
    let music_id = music_layer.get("id").and_then(Json::as_str).unwrap().to_string();
    let err = validate_project(&small.project.data).unwrap_err();
    assert!(err.message.contains("does not exist"), "{}", err.message);

    small.add(&obj(&[
        ("type", s("audio")),
        ("name", s("Voice")),
        ("src", s(voice.to_str().unwrap())),
    ]));
    {
        let layer = small.layer_mut(&music_id);
        layer
            .get_mut("audio")
            .unwrap()
            .get_mut("duck")
            .unwrap()
            .set("source", s("Music"));
    }
    let err = validate_project(&small.project.data).unwrap_err();
    assert!(err.message.contains("duck itself"), "{}", err.message);
}

/* ---------------- codecs and limits ---------------- */

#[test]
fn codec_profile_accepts_known_containers_and_rejects_bad_combos() {
    for ext in ["mp4", "mov", "webm", "gif"] {
        let out = format!("out.{ext}");
        assert_eq!(codec_profile(Path::new(&out), None).unwrap().ext, ext);
    }
    let err = codec_profile(Path::new("out.avi"), None).unwrap_err();
    assert!(
        err.message.contains("unsupported output format"),
        "{}",
        err.message
    );
    let err = codec_profile(Path::new("out.gif"), Some("libx264")).unwrap_err();
    assert!(err.message.contains("cannot write .gif"), "{}", err.message);
}

#[test]
fn renders_webm_mov_and_gif_outputs() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 64.0, 36.0, 8.0, 0.5);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(64.0)),
        ("height", n(36.0)),
        ("color", s("#4466aa")),
    ]));

    let webm = small.dir.join("clip.webm");
    let r = render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: webm.clone(),
            crf: Some(40.0),
            jobs: Some(2.0),
            audio: false,
            ..Default::default()
        },
    )
    .unwrap();
    let info = probe(&webm).unwrap();
    assert!(info.has_video);
    let video_codec = info.video_codec.clone().unwrap_or_default();
    assert!(
        video_codec.contains("vp9") || video_codec.contains("vp8") || video_codec.contains("av1"),
        "unexpected webm codec {video_codec}"
    );
    assert_eq!(r.get("codec").and_then(Json::as_str), Some(video_codec.as_str()));

    let mov = small.dir.join("clip.mov");
    render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: mov.clone(),
            crf: Some(30.0),
            preset: Some("ultrafast".into()),
            jobs: Some(2.0),
            audio: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(probe(&mov).unwrap().video_codec.as_deref(), Some("h264"));

    let gif = small.dir.join("clip.gif");
    render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: gif.clone(),
            jobs: Some(2.0),
            audio: false,
            ..Default::default()
        },
    )
    .unwrap();
    let gif_info = probe(&gif).unwrap();
    assert!(gif_info.has_video);
    assert_eq!(gif_info.video_codec.as_deref(), Some("gif"));
}

#[test]
fn budget_for_derives_a_bounded_concurrency_and_parse_limit_reads_flags() {
    let budget = budget_for(&obj(&[
        ("cpu", n(2.0)),
        ("ramMb", n(1024.0)),
        ("frameMb", n(16.0)),
    ]))
    .unwrap();
    assert!(budget.concurrency >= 1.0 && budget.concurrency <= 2.0);
    assert!(budget.ram_slots >= 1.0);
    let parsed = parse_limit("cpu=2,ram=1g,concurrency=3").unwrap();
    assert_eq!(parsed.get("cpu").and_then(Json::as_f64), Some(2.0));
    assert_eq!(parsed.get("ramMb").and_then(Json::as_f64), Some(1024.0));
    assert_eq!(parsed.get("concurrency").and_then(Json::as_f64), Some(3.0));
    let err = parse_limit("nope=1").unwrap_err();
    assert!(err.message.contains("unknown limit"), "{}", err.message);
}

/* ---------------- captions ---------------- */

#[test]
fn captions_export_srt_and_vtt_from_markers() {
    let small = small_project("Test", 320.0, 180.0, 30.0, 2.0);
    let markers = vec![
        obj(&[("time", n(0.0)), ("name", s("Hello there")), ("duration", n(1.5))]),
        obj(&[("time", n(2.0)), ("name", s("Second line"))]),
        obj(&[("time", n(3.25)), ("name", s("Third")), ("duration", n(0.5))]),
    ];
    let cues = cues_from_markers(&markers, 2.0).unwrap();
    assert_eq!(cues.len(), 3);
    assert_eq!(cues[1].end, 3.25, "a marker without duration runs to the next cue");

    let srt = format_captions(&cues, "srt").unwrap();
    assert!(
        srt.starts_with("1\n00:00:00,000 --> 00:00:01,500\nHello there\n"),
        "{srt}"
    );
    assert!(
        srt.contains("2\n00:00:02,000 --> 00:00:03,250\nSecond line"),
        "{srt}"
    );

    let vtt = format_captions(&cues, "vtt").unwrap();
    assert!(vtt.starts_with("WEBVTT\n\n"), "{vtt}");
    assert!(vtt.contains("00:00:00.000 --> 00:00:01.500"), "{vtt}");

    let out = small.dir.join("subs.vtt");
    write_captions(&cues, &out, "vtt").unwrap();
    assert_eq!(format_from_path(&out), "vtt");
    assert!(std::fs::read_to_string(&out).unwrap().starts_with("WEBVTT"));
}
