mod common;

use common::*;
use logic_motion::anim::{normalize_keyframes, sample_keyframes_json, sample_property};
use logic_motion::color::{norm_color, norm_fill};
use logic_motion::easing::easing_for;
use logic_motion::json::Json;
use logic_motion::util::{
    clamp, even, fmt_time, format_duration, human_bytes, parse_dims, parse_size, parse_time,
    parse_value, round_n,
};

fn n(v: f64) -> Json {
    Json::num(v)
}

#[test]
fn parse_time_understands_numbers_units_and_clocks() {
    assert_eq!(parse_time("1.5").unwrap(), 1.5);
    assert_eq!(parse_time("2").unwrap(), 2.0);
    assert_eq!(parse_time("90s").unwrap(), 90.0);
    assert_eq!(parse_time("1m30s").unwrap(), 90.0);
    assert_eq!(parse_time("250ms").unwrap(), 0.25);
    assert_eq!(parse_time("2:10").unwrap(), 130.0);
    assert_eq!(parse_time("00:02:10.5").unwrap(), 130.5);
    assert_eq!(parse_time("-2s").unwrap(), -2.0);
    assert!(parse_time("soon").is_err());
    assert!(parse_time("").is_err());
}

#[test]
fn durations_format_compactly() {
    assert_eq!(format_duration(0.0), "0:00");
    assert_eq!(format_duration(65.0), "1:05");
    assert_eq!(format_duration(3725.0), "1:02:05");
    assert_eq!(fmt_time(65.5), "00:01:05.500");
}

#[test]
fn colours_normalise_hex_short_hex_and_names() {
    assert_eq!(norm_color(Some(&s("#F06")), "#000000").unwrap(), "#ff0066");
    assert_eq!(norm_color(Some(&s("#FF0066")), "#000000").unwrap(), "#ff0066");
    assert_eq!(norm_color(Some(&s("white")), "#000000").unwrap(), "#ffffff");
    assert!(norm_color(Some(&s("not-a-colour!")), "#000000").is_err());
}

#[test]
fn fills_accept_solids_gradients_none_and_shorthand() {
    assert_eq!(norm_fill(Some(&s("#123456")), "#000000").unwrap().as_str(), Some("#123456"));
    assert_eq!(norm_fill(Some(&s("none")), "#000000").unwrap().as_str(), Some("none"));
    let g = norm_fill(
        Some(&obj(&[
            ("type", s("linear")),
            ("angle", n(45.0)),
            (
                "stops",
                arr(vec![
                    obj(&[("at", n(0.0)), ("color", s("#f00"))]),
                    obj(&[("at", n(1.0)), ("color", s("#00f")), ("opacity", n(0.5))]),
                ]),
            ),
        ])),
        "#000000",
    )
    .unwrap();
    assert_eq!(g.get("type").and_then(Json::as_str), Some("linear"));
    assert_eq!(g.get("stops").and_then(Json::as_arr).map(|a| a.len()), Some(2));
    assert_eq!(
        g.get("stops")
            .and_then(Json::as_arr)
            .and_then(|a| a.first())
            .and_then(|v| v.get("color"))
            .and_then(Json::as_str),
        Some("#ff0000")
    );
    assert!(norm_fill(
        Some(&obj(&[("type", s("linear")), ("stops", arr(vec![obj(&[("color", s("#fff"))])]))])),
        "#000000"
    )
    .is_err());
}

#[test]
fn sizes_and_small_maths() {
    assert_eq!(parse_dims("1920x1080").unwrap(), (1920.0, 1080.0));
    assert_eq!(parse_dims("640×360").unwrap(), (640.0, 360.0));
    assert!(parse_dims("big").is_err());
    assert_eq!(even(319.0), 320);
    assert_eq!(even(320.0), 320);
    assert_eq!(clamp(12.0, 0.0, 10.0), 10.0);
    assert_eq!(round_n(1.23456, 2), 1.23);
    assert_eq!(round_n(2.34567, 2), 2.35);
    assert_eq!(parse_size("2k").unwrap(), 2048);
}

#[test]
fn easing_endpoints_are_stable() {
    for name in [
        "linear", "ease", "easeIn", "easeOut", "easeInOut", "expoOut", "backOut",
    ] {
        let f = easing_for(Some(&s(name))).unwrap();
        assert!(f.eval(0.0).abs() < 1e-6, "{name}(0)");
        assert!((f.eval(1.0) - 1.0).abs() < 1e-6, "{name}(1)");
        assert!(f.eval(0.5).is_finite(), "{name}(0.5)");
    }
    assert_eq!(easing_for(Some(&s("hold"))).unwrap().eval(0.9), 0.0);
    assert!(easing_for(Some(&s("bogus-ease"))).is_err());
}

#[test]
fn cli_values_coerce_sensibly() {
    assert_eq!(parse_value(&s("42")), n(42.0));
    assert_eq!(parse_value(&s("true")), Json::Bool(true));
    assert_eq!(parse_value(&s("null")), Json::Null);
    assert_eq!(parse_value(&s("[1,2]")), num_list(&[1.0, 2.0]));
    assert_eq!(parse_value(&s("10,20")), num_list(&[10.0, 20.0]));
    assert_eq!(parse_value(&s("hello")), s("hello"));
}

#[test]
fn bytes_are_human_readable() {
    assert!(human_bytes(512).contains('B'));
    assert!(human_bytes(2048).contains("KB"));
}

/* ---------------- animation ---------------- */

#[test]
fn keyframes_normalise_sort_and_sample() {
    let list = normalize_keyframes(
        &[
            keyframe(2.0, n(100.0), None),
            keyframe(0.0, n(0.0), Some("easeInOut")),
        ],
        "test",
    )
    .unwrap();
    let times: Vec<f64> = list.iter().map(|k| k.get("t").and_then(Json::as_f64).unwrap()).collect();
    assert_eq!(times, vec![0.0, 2.0]);
    assert_eq!(sample_keyframes_json(&list, -1.0).unwrap(), n(0.0));
    assert_eq!(sample_keyframes_json(&list, 0.0).unwrap(), n(0.0));
    assert_eq!(sample_keyframes_json(&list, 1.0).unwrap(), n(50.0));
    assert_eq!(sample_keyframes_json(&list, 3.0).unwrap(), n(100.0));

    let vecs = normalize_keyframes(
        &[
            keyframe(0.0, num_list(&[0.0, 0.0]), None),
            keyframe(1.0, num_list(&[10.0, 20.0]), None),
        ],
        "test",
    )
    .unwrap();
    assert_eq!(sample_keyframes_json(&vecs, 0.5).unwrap(), num_list(&[5.0, 10.0]));

    assert!(normalize_keyframes(
        &[keyframe(0.0, n(0.0), None), keyframe(0.0, n(1.0), None)],
        "test"
    )
    .is_err());
    assert!(normalize_keyframes(&[keyframe(0.0, s("x"), None)], "test").is_err());
}

#[test]
fn hold_easing_keeps_the_previous_value() {
    let list = normalize_keyframes(
        &[keyframe(0.0, n(0.0), Some("hold")), keyframe(1.0, n(100.0), None)],
        "test",
    )
    .unwrap();
    assert_eq!(sample_keyframes_json(&list, 0.2).unwrap(), n(0.0));
    assert_eq!(sample_keyframes_json(&list, 0.9).unwrap(), n(0.0));
    assert_eq!(sample_keyframes_json(&list, 1.0).unwrap(), n(100.0));
}

#[test]
fn expressions_use_time_value_and_helpers() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let mut layer = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(100.0)),
        ("height", n(50.0)),
        ("fill", s("#fff")),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();

    let list = normalize_keyframes(
        &[
            keyframe(0.0, num_list(&[0.0, 0.0]), None),
            keyframe(1.0, num_list(&[100.0, 50.0]), None),
        ],
        "position",
    )
    .unwrap();
    layer.get_mut("keyframes").unwrap().set("transform.position", Json::Arr(list));

    logic_motion::ops::set_expression(&mut layer, "transform.opacity", "clamp(t / 2, 0, 1)").unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.opacity", 0.5, &comp).unwrap(),
            Some(n(0.25))
        );
        assert_eq!(
            sample_property(&layer, "transform.opacity", 4.0, &comp).unwrap(),
            Some(n(1.0))
        );
    }

    logic_motion::ops::set_expression(&mut layer, "transform.rotation", "t * 90").unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.rotation", 2.0, &comp).unwrap(),
            Some(n(180.0))
        );
    }

    logic_motion::ops::set_expression(&mut layer, "transform.rotation", "value + 10").unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.rotation", 2.0, &comp).unwrap(),
            Some(n(10.0))
        );
    }

    logic_motion::ops::set_expression(
        &mut layer,
        "transform.scale",
        "valueAt('transform.position')[1] / 50 + 1",
    )
    .unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.scale", 1.0, &comp).unwrap(),
            Some(n(2.0))
        );
    }

    logic_motion::ops::set_expression(&mut layer, "transform.anchor", "wiggle(2, 5, 7)").unwrap();
    {
        let comp = small.comp().clone();
        let a = sample_property(&layer, "transform.anchor", 0.4, &comp).unwrap();
        let b = sample_property(&layer, "transform.anchor", 0.4, &comp).unwrap();
        assert_eq!(a, b);
        assert!(a.is_some());
    }

    logic_motion::ops::set_expression(&mut layer, "transform.anchor", "loop(t, 2)").unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.anchor", 3.0, &comp).unwrap(),
            Some(n(1.0))
        );
    }
    logic_motion::ops::set_expression(&mut layer, "transform.anchor", "pingpong(t, 2)").unwrap();
    {
        let comp = small.comp().clone();
        assert_eq!(
            sample_property(&layer, "transform.anchor", 3.0, &comp).unwrap(),
            Some(n(0.5))
        );
    }

    // keep the layer alive until the end of the test
    let _ = id;
}

#[test]
fn bad_expressions_fail_with_readable_errors() {
    let err = logic_motion::expr::check("1 +").unwrap_err();
    assert!(err.message.contains("syntax error"), "{}", err.message);
    assert!(logic_motion::expr::check("").is_err());

    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let mut layer = small.add(&obj(&[("type", s("solid")), ("width", n(10.0)), ("height", n(10.0))]));
    layer
        .get_mut("expressions")
        .unwrap()
        .set("transform.opacity", s("missingFunction(t)"));
    let comp = small.comp().clone();
    let err = sample_property(&layer, "transform.opacity", 0.0, &comp).unwrap_err();
    assert!(err.message.contains("missingFunction"), "{}", err.message);
}
