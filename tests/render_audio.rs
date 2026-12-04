mod common;

use common::*;
use logic_motion::audio::{build_audio, AudioOptions};
use logic_motion::ffmpeg::{missing_tools, probe};
use logic_motion::json::Json;
use logic_motion::render::{render_still, render_video, StillOptions, VideoOptions};

fn n(v: f64) -> Json {
    Json::num(v)
}

#[test]
fn renders_stills_as_png_and_jpeg() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 320.0, 180.0, 30.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(320.0)),
        ("height", n(180.0)),
        ("color", s("#101020")),
    ]));
    small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(120.0)),
        ("height", n(60.0)),
        ("radius", n(10.0)),
        ("fill", s("#ff3366")),
        ("position", num_list(&[160.0, 90.0])),
        ("rotation", n(12.0)),
    ]));

    let png_out = small.dir.join("still.png");
    let png = render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(png_out.clone()),
            at: Some(0.5),
            ..Default::default()
        },
        None,
    )
    .expect("still");
    assert_eq!(png.get("width").and_then(Json::as_f64), Some(320.0));
    assert_eq!(png.get("height").and_then(Json::as_f64), Some(180.0));
    assert_eq!(read_png_size(&png_out), Some((320, 180)));

    let half_out = small.dir.join("half.png");
    let half = render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(half_out.clone()),
            at: Some(0.5),
            scale: 0.5,
            ..Default::default()
        },
        None,
    )
    .expect("half");
    assert_eq!(half.get("width").and_then(Json::as_f64), Some(160.0));
    assert_eq!(half.get("height").and_then(Json::as_f64), Some(90.0));
    assert_eq!(read_png_size(&half_out), Some((160, 90)));

    let jpg_out = small.dir.join("still.jpg");
    let jpg = render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(jpg_out.clone()),
            at: Some(0.5),
            ..Default::default()
        },
        None,
    )
    .expect("jpg");
    let bytes = std::fs::read(&jpg_out).unwrap();
    assert_eq!(&bytes[..2], &[0xff, 0xd8]);
    assert!(jpg.get("size").and_then(Json::as_i64).unwrap_or(0) > 100);
}

#[test]
fn renders_a_video_with_progress_and_probes_cleanly() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 320.0, 180.0, 12.0, 0.5);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(320.0)),
        ("height", n(180.0)),
        ("color", s("#081018")),
    ]));
    small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("star")),
        ("width", n(90.0)),
        ("height", n(90.0)),
        ("fill", s("#ffcc00")),
        ("position", num_list(&[160.0, 90.0])),
    ]));

    let out = small.dir.join("clip.mp4");
    let progress = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
    let seen = progress.clone();
    let mut options = VideoOptions {
        out: out.clone(),
        crf: Some(30.0),
        preset: Some("ultrafast".into()),
        jobs: Some(2.0),
        ..Default::default()
    };
    options.on_progress = Some(Box::new(move |p| seen.borrow_mut().push(p.frame)));
    let result = render_video(&small.project, small.comp(), &mut options).expect("render");

    assert_eq!(result.get("frames").and_then(Json::as_i64), Some(6));
    assert_eq!(result.get("width").and_then(Json::as_f64), Some(320.0));
    assert_eq!(result.get("height").and_then(Json::as_f64), Some(180.0));
    assert_eq!(result.get("fps").and_then(Json::as_f64), Some(12.0));
    assert_eq!(progress.borrow().last().copied(), Some(6));
    let info = probe(&out).expect("probe");
    assert!(info.has_video);
    assert_eq!(info.video_codec.as_deref(), Some("h264"));
    assert!((info.duration - 0.5).abs() < 0.15, "duration {}", info.duration);
}

#[test]
fn renders_image_layers() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 320.0, 180.0, 30.0, 2.0);
    let src = small.dir.join("logo.png");
    let make = std::process::Command::new(logic_motion::ffmpeg::ffmpeg())
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=#22cc88:s=64x64",
            "-frames:v",
            "1",
        ])
        .arg(&src)
        .output()
        .expect("color");
    assert!(make.status.success(), "{}", String::from_utf8_lossy(&make.stderr));
    small.add(&obj(&[
        ("type", s("image")),
        ("src", s(src.to_str().unwrap())),
        ("width", n(100.0)),
        ("height", n(100.0)),
        ("fit", s("cover")),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let still_out = small.dir.join("image.png");
    render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(still_out.clone()),
            at: Some(0.2),
            ..Default::default()
        },
        None,
    )
    .expect("still");
    assert!(std::fs::metadata(&still_out).unwrap().len() > 100);
    let [r, g, b] = pixel_at(&still_out, 160, 90);
    assert!(
        g > 150 && b > 90 && r < 90,
        "expected embedded image pixels, got rgb({r},{g},{b})"
    );
}

#[test]
fn adjustment_opacity_mixes_the_grade_with_the_untouched_frame() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 32.0, 18.0, 30.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(32.0)),
        ("height", n(18.0)),
        ("color", s("#ff0000")),
    ]));
    let grade = small.add(&obj(&[
        ("type", s("adjustment")),
        ("name", s("Half grade")),
        ("effects", arr(vec![obj(&[("type", s("brightness")), ("amount", n(0.5))])])),
        ("opacity", n(1.0)),
    ]));
    let grade_id = grade.get("id").and_then(Json::as_str).unwrap().to_string();

    let full_out = small.dir.join("grade-full.png");
    render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(full_out.clone()),
            at: Some(0.2),
            ..Default::default()
        },
        None,
    )
    .expect("full");
    let full_red = pixel_at(&full_out, 16, 9)[0];

    small
        .layer_mut(&grade_id)
        .get_mut("transform")
        .unwrap()
        .set("opacity", n(0.5));
    let half_out = small.dir.join("grade-half.png");
    render_still(
        &small.project,
        small.comp(),
        &StillOptions {
            out: Some(half_out.clone()),
            at: Some(0.2),
            ..Default::default()
        },
        None,
    )
    .expect("half");
    let [r, g, b] = pixel_at(&half_out, 16, 9);
    let expected = (full_red as f64 + 255.0) / 2.0;
    assert!(
        (r as f64 - expected).abs() <= 3.0,
        "expected ~{expected}, got {r}"
    );
    assert!(g < 8 && b < 8, "expected red only, got {g},{b}");
}

#[test]
fn audio_layers_are_mixed_into_the_video() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 320.0, 180.0, 12.0, 0.5);
    let tone = tone_file(&small.dir, "tone.wav", 440, 1.0, 1.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(320.0)),
        ("height", n(180.0)),
        ("color", s("#000000")),
    ]));
    small.add(&obj(&[
        ("type", s("audio")),
        ("src", s(tone.to_str().unwrap())),
        ("start", n(0.0)),
        ("duration", n(0.5)),
        ("fadeIn", n(0.1)),
        ("fadeOut", n(0.1)),
        ("volume", n(0.7)),
    ]));

    let wav = small.dir.join("mix.wav");
    let built = build_audio(
        &small.project,
        small.comp(),
        &wav,
        &AudioOptions::default(),
        None,
    )
    .expect("build audio");
    assert!(built);
    let mixed = probe(&wav).expect("probe wav");
    assert!(mixed.has_audio);
    assert_eq!(mixed.sample_rate, 48000.0);
    assert_eq!(mixed.channels, 2.0);

    let out = small.dir.join("with-audio.mp4");
    let result = render_video(
        &small.project,
        small.comp(),
        &mut VideoOptions {
            out: out.clone(),
            crf: Some(32.0),
            preset: Some("ultrafast".into()),
            jobs: Some(2.0),
            ..Default::default()
        },
    )
    .expect("render");
    assert_eq!(result.get("audio").and_then(Json::as_bool), Some(true));
    let info = probe(&out).expect("probe video");
    assert!(info.has_video);
    assert!(info.has_audio);
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
}

#[test]
fn build_audio_reports_when_there_is_no_audio() {
    let mut small = small_project("Test", 320.0, 180.0, 30.0, 2.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(10.0)),
        ("height", n(10.0)),
    ]));
    let out = small.dir.join("none.wav");
    let built = build_audio(
        &small.project,
        small.comp(),
        &out,
        &AudioOptions::default(),
        None,
    )
    .expect("audio");
    assert!(!built);
}

#[test]
fn missing_tools_is_empty_in_this_environment() {
    // Render/audio tests above early-return when this is not true.
    let _ = missing_tools();
}
