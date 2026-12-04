mod common;

use common::*;
use logic_motion::anim::sample_property;
use logic_motion::json::Json;
use logic_motion::project::validate_project;
use logic_motion::scene::{render_frame_svg, Assets, FrameOptions};

fn n(v: f64) -> Json {
    Json::num(v)
}

fn scene(small: &Small, t: f64) -> String {
    render_frame_svg(
        &small.project,
        small.comp(),
        t,
        Assets::new(),
        &FrameOptions {
            width: None,
            height: None,
            frame_index: (t * 24.0).round() as i64,
            fps: 24.0,
        },
    )
    .expect("svg")
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn camera_layers_project_depth_sort_layers_and_add_depth_of_field() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    small.add(&obj(&[
        ("type", s("shape")),
        ("name", s("Back")),
        ("shape", s("rect")),
        ("width", n(80.0)),
        ("height", n(40.0)),
        ("fill", s("#ff3366")),
        ("z", n(-150.0)),
    ]));
    small.add(&obj(&[
        ("type", s("shape")),
        ("name", s("Front")),
        ("shape", s("rect")),
        ("width", n(80.0)),
        ("height", n(40.0)),
        ("fill", s("#3366ff")),
        ("z", n(150.0)),
    ]));
    small.add(&obj(&[
        ("type", s("camera")),
        ("name", s("Cam")),
        (
            "camera",
            obj(&[
                ("zoom", n(800.0)),
                ("focus", n(900.0)),
                ("aperture", n(24.0)),
            ]),
        ),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let svg = scene(&small, 0.5);
    assert!(svg.contains("id=\"dof"), "{svg}");
    assert!(svg.contains("<feGaussianBlur stdDeviation=\""));
    let back = svg.find("fill=\"#ff3366\"").expect("back");
    let front = svg.find("fill=\"#3366ff\"").expect("front");
    assert!(back < front);
    assert!(svg.contains("matrix("));
}

#[test]
fn adjustment_layers_grade_the_stack_below_them() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    small.add(&obj(&[
        ("type", s("shape")),
        ("name", s("Card")),
        ("shape", s("rect")),
        ("width", n(100.0)),
        ("height", n(60.0)),
        ("fill", s("#ff3366")),
    ]));
    small.add(&obj(&[
        ("type", s("adjustment")),
        ("name", s("Grade")),
        ("effects", arr(vec![obj(&[("type", s("brightness")), ("amount", n(0.3))])])),
    ]));
    let svg = scene(&small, 0.5);
    let at = svg.find("<g filter=\"url(#fx").expect("adjustment group");
    let card = svg.find("fill=\"#ff3366\"").expect("card");
    assert!(card > at);
}

#[test]
fn particle_layers_are_deterministic_and_animate_over_time() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 3.0);
    small.add(&obj(&[
        ("type", s("particles")),
        ("name", s("Sparks")),
        ("position", num_list(&[160.0, 120.0])),
        (
            "particles",
            obj(&[
                ("count", n(24.0)),
                ("life", n(1.5)),
                ("size", n(3.0)),
                ("spread", n(30.0)),
                ("velocity", num_list(&[0.0, -90.0])),
                ("gravity", num_list(&[0.0, 40.0])),
                ("emitter", num_list(&[0.0, 30.0])),
                ("color", s("#ffcc00")),
                ("seed", n(4.0)),
            ]),
        ),
    ]));
    let a = scene(&small, 0.5);
    let b = scene(&small, 0.5);
    let c = scene(&small, 1.1);
    assert_eq!(count(&a, "<circle "), 24);
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn text_on_path_and_per_character_animators_compile_to_svg_text() {
    let mut small = small_project("Test", 400.0, 200.0, 24.0, 2.0);
    small.add(&obj(&[
        ("type", s("text")),
        ("name", s("Arc")),
        (
            "text",
            obj(&[
                ("value", s("AROUND")),
                ("size", n(24.0)),
                ("path", s("M 20 160 Q 200 40 380 160")),
                ("pathOffset", n(8.0)),
            ]),
        ),
    ]));
    let path_svg = scene(&small, 0.2);
    assert!(
        path_svg.contains("<textPath href=\"#textpath") && path_svg.contains("startOffset=\"8%\">AROUND</textPath>"),
        "{path_svg}"
    );

    small.add(&obj(&[
        ("type", s("text")),
        ("name", s("Wave")),
        (
            "text",
            obj(&[
                ("value", s("WAVE")),
                ("size", n(40.0)),
                (
                    "animators",
                    arr(vec![obj(&[
                        ("basedOn", s("characters")),
                        (
                            "range",
                            obj(&[("start", n(0.0)), ("end", n(50.0)), ("ease", s("easeOut"))]),
                        ),
                        (
                            "properties",
                            obj(&[
                                ("position", num_list(&[0.0, -20.0])),
                                ("rotation", n(15.0)),
                                ("opacity", n(0.2)),
                                ("blur", n(1.0)),
                            ]),
                        ),
                    ])]),
                ),
            ]),
        ),
    ]));
    let svg = scene(&small, 0.6);
    assert_eq!(count(&svg, "<text x="), 4, "{svg}");
    assert!(svg.contains("rotate("), "{svg}");
}

#[test]
fn trim_paths_and_shape_repeaters_build_repeated_draw_on_geometry() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    small.add(&obj(&[
        ("type", s("shape")),
        ("name", s("Ring")),
        (
            "shape",
            obj(&[
                ("kind", s("ellipse")),
                ("width", n(80.0)),
                ("height", n(80.0)),
                ("stroke", s("#ffffff")),
                ("strokeWidth", n(4.0)),
                ("trim", obj(&[("start", n(10.0)), ("end", n(70.0))])),
                (
                    "repeat",
                    obj(&[
                        ("count", n(3.0)),
                        ("offset", num_list(&[30.0, 0.0])),
                        ("opacity", n(0.7)),
                    ]),
                ),
            ]),
        ),
    ]));
    let svg = scene(&small, 0.1);
    assert!(svg.contains("pathLength=\"100\""), "{svg}");
    assert!(svg.contains("stroke-dasharray=\"60 100\""), "{svg}");
    assert_eq!(count(&svg, "<ellipse "), 3, "{svg}");
}

#[test]
fn markers_and_composition_layer_expressions_are_available() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    let layer = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(20.0)),
        ("height", n(20.0)),
        ("fill", s("#fff")),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();

    add_marker(&mut small.project, None, &obj(&[("time", n(0.5)), ("name", s("Intro"))]));
    add_marker(
        &mut small.project,
        None,
        &obj(&[
            ("time", n(1.5)),
            ("name", s("Outro")),
            ("duration", n(0.4)),
        ]),
    );
    add_marker(
        &mut small.project,
        Some(&id),
        &obj(&[("time", n(0.25)), ("name", s("Layer beat"))]),
    );

    assert_eq!(
        small.comp().get("markers").and_then(Json::as_arr).unwrap().len(),
        2
    );
    assert_eq!(
        small.layer(&id).get("markers").and_then(Json::as_arr).unwrap().len(),
        1
    );
    let removed = remove_marker(&mut small.project, None, &s("Intro"));
    assert_eq!(
        removed.get("removed").and_then(|m| m.get("name")).and_then(Json::as_str),
        Some("Intro")
    );
    let missing = logic_motion::ops::execute(
        &mut small.project,
        "marker.remove",
        &obj(&[("which", s("missing"))]),
    );
    assert!(missing.is_err());

    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::set_expression(
            layer,
            "transform.rotation",
            "marker.nearest(0).time * 90",
        )
        .unwrap();
    }
    {
        let comp = small.comp().clone();
        let layer = small.layer(&id);
        assert_eq!(
            sample_property(layer, "transform.rotation", 0.0, &comp).unwrap(),
            Some(n(22.5))
        );
    }
    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::set_expression(
            layer,
            "transform.scale",
            "compLayer('1').id === layer.id ? [2, 2] : [1, 1]",
        )
        .unwrap();
    }
    {
        let comp = small.comp().clone();
        let layer = small.layer(&id);
        assert_eq!(
            sample_property(layer, "transform.scale", 0.0, &comp).unwrap(),
            Some(num_list(&[2.0, 2.0]))
        );
    }
}

#[test]
fn new_layer_properties_normalise_and_validate() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);

    let camera = small.add(&obj(&[
        ("type", s("camera")),
        (
            "camera",
            obj(&[
                ("zoom", n(500.0)),
                ("focus", n(600.0)),
                ("aperture", n(8.0)),
            ]),
        ),
        ("z", n(900.0)),
    ]));
    assert_eq!(
        camera.get("camera").and_then(|c| c.get("zoom")).and_then(Json::as_f64),
        Some(500.0)
    );
    assert_eq!(
        camera.get("transform").and_then(|t| t.get("z")).and_then(Json::as_f64),
        Some(900.0)
    );

    let null_layer = small.add(&obj(&[
        ("type", s("null")),
        ("guide", Json::Bool(true)),
        ("solo", Json::Bool(true)),
    ]));
    assert_eq!(null_layer.get("guide").and_then(Json::as_bool), Some(true));
    assert_eq!(null_layer.get("solo").and_then(Json::as_bool), Some(true));

    let particles = small.add(&obj(&[
        ("type", s("particles")),
        (
            "particles",
            obj(&[
                ("count", n(10.0)),
                ("shape", s("star")),
                ("colors", arr(vec![s("#fff"), s("#000")])),
            ]),
        ),
    ]));
    assert_eq!(
        particles.get("particles").and_then(|p| p.get("count")).and_then(Json::as_f64),
        Some(10.0)
    );
    assert_eq!(
        particles
            .get("particles")
            .and_then(|p| p.get("colors"))
            .and_then(Json::as_arr)
            .map(|a| a.len()),
        Some(2)
    );

    let text = small.add(&obj(&[
        ("type", s("text")),
        (
            "text",
            obj(&[
                ("value", s("x")),
                (
                    "animators",
                    arr(vec![obj(&[
                        ("basedOn", s("words")),
                        ("range", obj(&[("start", n(0.0)), ("end", n(100.0))])),
                    ])]),
                ),
            ]),
        ),
    ]));
    assert_eq!(
        text.get("text")
            .and_then(|t| t.get("animators"))
            .and_then(Json::as_arr)
            .and_then(|a| a.first())
            .and_then(|a| a.get("basedOn"))
            .and_then(Json::as_str),
        Some("words")
    );

    let shape = small.add(&obj(&[
        ("type", s("shape")),
        (
            "shape",
            obj(&[
                ("kind", s("rect")),
                ("width", n(10.0)),
                ("height", n(10.0)),
                ("trim", obj(&[("end", n(50.0))])),
                ("repeat", obj(&[("count", n(4.0))])),
            ]),
        ),
    ]));
    assert_eq!(
        shape.get("shape").and_then(|r| r.get("trim")).and_then(|t| t.get("end")).and_then(Json::as_f64),
        Some(50.0)
    );
    assert_eq!(
        shape
            .get("shape")
            .and_then(|r| r.get("repeat"))
            .and_then(|t| t.get("count"))
            .and_then(Json::as_f64),
        Some(4.0)
    );

    let blurred = small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(10.0)),
        ("height", n(10.0)),
        (
            "motionBlur",
            obj(&[("shutter", n(0.4)), ("samples", n(3.0))]),
        ),
        ("posterizeTime", n(12.0)),
    ]));
    assert_eq!(
        blurred
            .get("motionBlur")
            .and_then(|m| m.get("samples"))
            .and_then(Json::as_f64),
        Some(3.0)
    );
    assert_eq!(blurred.get("posterizeTime").and_then(Json::as_f64), Some(12.0));

    assert!(logic_motion::layers::make_layer(
        &small.dir,
        &small.project.data,
        small.comp(),
        &obj(&[("type", s("camera")), ("camera", obj(&[("zoom", n(0.0))]))]),
    )
    .is_err());
    assert!(logic_motion::layers::make_layer(
        &small.dir,
        &small.project.data,
        small.comp(),
        &obj(&[("type", s("particles")), ("particles", obj(&[("count", n(0.0))]))]),
    )
    .is_err());
    assert!(logic_motion::layers::make_layer(
        &small.dir,
        &small.project.data,
        small.comp(),
        &obj(&[
            ("type", s("solid")),
            ("motionBlur", obj(&[("samples", n(1.0))])),
        ]),
    )
    .is_err());
    assert!(logic_motion::layers::make_layer(
        &small.dir,
        &small.project.data,
        small.comp(),
        &obj(&[
            ("type", s("shape")),
            ("shape", s("rect")),
            ("trim", obj(&[("end", s("x"))])),
        ]),
    )
    .is_err());
    assert!(logic_motion::layers::make_layer(
        &small.dir,
        &small.project.data,
        small.comp(),
        &obj(&[
            ("type", s("text")),
            ("textPath", s("M0 0")),
            (
                "animators",
                arr(vec![obj(&[("properties", obj(&[("opacity", n(0.5))]))])]),
            ),
        ]),
    )
    .is_err());

    let project_copy = small.project.data.clone();
    assert!(validate_project(&project_copy).is_ok());
}

#[test]
fn layer_set_accepts_the_new_ae_style_properties() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let layer = small.add(&obj(&[("type", s("solid")), ("width", n(20.0)), ("height", n(20.0))]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();
    let layer = small.layer_mut(&id);

    assert_eq!(
        logic_motion::ops::set_layer_property(layer, "posterizeTime", &n(10.0)).unwrap(),
        n(10.0)
    );
    assert_eq!(
        logic_motion::ops::set_layer_property(layer, "transform.z", &n(120.0)).unwrap(),
        n(120.0)
    );
    assert_eq!(
        logic_motion::ops::set_layer_property(layer, "guide", &Json::Bool(true)).unwrap(),
        Json::Bool(true)
    );
    assert_eq!(
        logic_motion::ops::set_layer_property(layer, "solo", &Json::Bool(true)).unwrap(),
        Json::Bool(true)
    );
    let blur = logic_motion::ops::set_layer_property(
        layer,
        "motionBlur",
        &obj(&[("shutter", n(0.5)), ("samples", n(4.0))]),
    )
    .unwrap();
    assert_eq!(blur.get("enabled").and_then(Json::as_bool), Some(true));
    assert_eq!(blur.get("shutter").and_then(Json::as_f64), Some(0.5));
    assert_eq!(blur.get("samples").and_then(Json::as_f64), Some(4.0));
    assert_eq!(
        logic_motion::ops::set_layer_property(layer, "camera.focus", &n(800.0)).unwrap(),
        n(800.0)
    );
    assert!(logic_motion::ops::set_layer_property(layer, "transform.z", &s("x")).is_err());
}

#[test]
fn schema_advertises_the_new_layers_effects_and_expression_api() {
    let schema = logic_motion::json::parse(&logic_motion::schema::schema_json()).unwrap();
    let layer = schema.get("layer").unwrap();
    let types = layer.get("types").and_then(Json::as_arr).unwrap();
    for ty in ["null", "adjustment", "camera", "particles"] {
        assert!(
            types.iter().any(|t| t.as_str() == Some(ty)),
            "missing layer type {ty}"
        );
    }
    assert!(layer.get("camera").is_some());
    assert!(layer.get("particles").is_some());
    let effects = schema.get("effects").unwrap();
    assert!(effects.get("outline").is_some());
    assert!(effects.get("innerShadow").is_some());
    assert!(effects.get("posterize").is_some());
    let anim = schema.get("animatable_properties").unwrap();
    assert!(anim
        .get("camera")
        .and_then(Json::as_arr)
        .map(|a| a.iter().any(|p| p.as_str() == Some("camera.zoom")))
        .unwrap_or(false));
    assert!(anim
        .get("shape")
        .and_then(Json::as_arr)
        .map(|a| a.iter().any(|p| p.as_str().map(|s| s.starts_with("shape.trim")).unwrap_or(false)))
        .unwrap_or(false));
    assert!(schema
        .get("expressions")
        .and_then(|e| e.get("variables"))
        .and_then(|v| v.get("marker"))
        .is_some());
}
