mod common;

use common::*;
use logic_motion::anim::sample_property;
use logic_motion::json::Json;
use logic_motion::project::{resolve_comp, resolve_layer, validate_project, CreateOptions, Project, PROJECT_FILE};
use logic_motion::scene::{render_frame_svg, Assets, FrameOptions};

fn n(v: f64) -> Json {
    Json::num(v)
}

fn svg_for(small: &Small, t: f64, width: Option<f64>, height: Option<f64>) -> String {
    render_frame_svg(
        &small.project,
        small.comp(),
        t,
        Assets::new(),
        &FrameOptions {
            width,
            height,
            frame_index: (t * 24.0).round() as i64,
            fps: 24.0,
        },
    )
    .expect("svg")
}

#[test]
fn creates_saves_and_reopens_a_project() {
    let mut small = small_project("Test", 640.0, 360.0, 30.0, 2.0);
    {
        let comp = small.comp();
        assert_eq!(comp.get("width").and_then(Json::as_f64), Some(640.0));
        assert_eq!(comp.get("height").and_then(Json::as_f64), Some(360.0));
        assert_eq!(comp.get("fps").and_then(Json::as_f64), Some(30.0));
        assert_eq!(comp.get("duration").and_then(Json::as_f64), Some(2.0));
    }
    assert!(small.project.file.exists());
    let reopened = logic_motion::json::parse(&small.project.data.stringify()).unwrap();
    assert!(validate_project(&reopened).is_ok());
    assert!(resolve_comp(&small.project.data, "main").is_ok());
    let err = Project::create(&small.dir, &CreateOptions::default()).unwrap_err();
    assert_eq!(err.code, "E_CONFLICT");
    assert!(small.project.file.ends_with(PROJECT_FILE));
    small.project.save().unwrap();
}

#[test]
fn layers_default_to_the_remaining_composition_time() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 3.0);
    let a = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(10.0)),
        ("height", n(10.0)),
        ("start", n(1.0)),
    ]));
    assert_eq!(a.get("duration").and_then(Json::as_f64), Some(2.0));
    assert_eq!(a.get("name").and_then(Json::as_str), Some("Rectangle"));

    let b = small.add(&obj(&[
        ("type", s("text")),
        ("text", s("Hi")),
        ("size", n(20.0)),
        ("position", s("10,20")),
        ("font", s("Arvo")),
    ]));
    assert_eq!(
        b.get("text").and_then(|t| t.get("value")).and_then(Json::as_str),
        Some("Hi")
    );
    assert_eq!(
        b.get("transform").and_then(|t| t.get("position")),
        Some(&num_list(&[10.0, 20.0]))
    );
    assert_eq!(b.get("duration").and_then(Json::as_f64), Some(3.0));
    let comp = small.comp().clone();
    assert_eq!(
        resolve_layer(&comp, "Hi").unwrap().get("id"),
        b.get("id")
    );
    assert_eq!(
        resolve_layer(&comp, "2").unwrap().get("id"),
        b.get("id")
    );
    assert_eq!(
        resolve_layer(&comp, b.get("id").and_then(Json::as_str).unwrap())
            .unwrap()
            .get("id"),
        b.get("id")
    );
}

#[test]
fn solid_layers_accept_the_nested_solid_form() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let layer = small.add(&obj(&[
        ("type", s("solid")),
        (
            "solid",
            obj(&[
                ("width", n(120.0)),
                ("height", n(80.0)),
                ("color", s("#123456")),
                ("radius", n(6.0)),
            ]),
        ),
    ]));
    let solid = layer.get("solid").unwrap();
    assert_eq!(solid.get("width").and_then(Json::as_f64), Some(120.0));
    assert_eq!(solid.get("height").and_then(Json::as_f64), Some(80.0));
    assert_eq!(solid.get("color").and_then(Json::as_str), Some("#123456"));
    assert_eq!(solid.get("radius").and_then(Json::as_f64), Some(6.0));
}

#[test]
fn layer_order_duplication_moves_and_removal() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let a = small.add(&obj(&[
        ("type", s("solid")),
        ("name", s("a")),
        ("color", s("#111111")),
    ]));
    let b = small.add(&obj(&[
        ("type", s("solid")),
        ("name", s("b")),
        ("color", s("#222222")),
    ]));
    let names = |small: &Small| -> Vec<String> {
        small
            .comp()
            .get("layers")
            .and_then(Json::as_arr)
            .unwrap()
            .iter()
            .map(|l| l.get("name").and_then(Json::as_str).unwrap_or("").to_string())
            .collect()
    };
    assert_eq!(names(&small), vec!["a", "b"]);
    logic_motion::layers::move_layer(small.comp_mut(), 0, 1).unwrap();
    assert_eq!(names(&small), vec!["b", "a"]);
    let copy = logic_motion::layers::duplicate_layer(
        small.comp_mut(),
        a.get("id").and_then(Json::as_str).unwrap(),
    )
    .unwrap();
    assert_ne!(copy.get("id"), a.get("id"));
    assert_eq!(copy.get("name").and_then(Json::as_str), Some("a copy"));
    logic_motion::layers::remove_layer(
        small.comp_mut(),
        copy.get("id").and_then(Json::as_str).unwrap(),
    )
    .unwrap();
    assert_eq!(small.comp().get("layers").and_then(Json::as_arr).unwrap().len(), 2);
    let _ = b;
}

#[test]
fn properties_keyframes_and_expressions() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    let layer = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(100.0)),
        ("height", n(50.0)),
        ("fill", s("#ff0000")),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();

    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::set_keyframe(layer, "rotation", 0.0, n(-8.0), Some(&s("easeOut")))
            .unwrap();
        logic_motion::ops::set_keyframe(layer, "rotation", 2.0, n(12.0), None).unwrap();
        assert_eq!(
            layer
                .get("keyframes")
                .and_then(|k| k.get("transform.rotation"))
                .and_then(Json::as_arr)
                .map(|a| a.len()),
            Some(2)
        );
    }
    {
        let comp = small.comp().clone();
        let layer = small.layer(&id);
        assert_eq!(
            sample_property(layer, "transform.rotation", 0.0, &comp).unwrap(),
            Some(n(-8.0))
        );
        assert_eq!(
            sample_property(layer, "transform.rotation", 2.0, &comp).unwrap(),
            Some(n(12.0))
        );
    }

    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::set_keyframe(
            layer,
            "transform.position",
            0.0,
            s("10,20"),
            None,
        )
        .unwrap();
    }
    {
        let comp = small.comp().clone();
        let layer = small.layer(&id);
        assert_eq!(
            sample_property(layer, "transform.position", 0.0, &comp).unwrap(),
            Some(num_list(&[10.0, 20.0]))
        );
    }
    {
        let layer = small.layer_mut(&id);
        assert_eq!(
            logic_motion::ops::remove_keyframe(layer, "rotation", Some(0.0)).unwrap(),
            1
        );
        assert_eq!(
            layer
                .get("keyframes")
                .and_then(|k| k.get("transform.rotation"))
                .and_then(Json::as_arr)
                .map(|a| a.len()),
            Some(1)
        );
        logic_motion::ops::remove_keyframe(layer, "transform.position", None).unwrap();
        assert!(layer
            .get("keyframes")
            .and_then(|k| k.get("transform.position"))
            .is_none());

        logic_motion::ops::set_expression(layer, "transform.opacity", "clamp(t, 0, 1)").unwrap();
        assert_eq!(
            layer
                .get("expressions")
                .and_then(|e| e.get("transform.opacity"))
                .and_then(Json::as_str),
            Some("clamp(t, 0, 1)")
        );
    }
    {
        let comp = small.comp().clone();
        let layer = small.layer(&id);
        assert_eq!(
            sample_property(layer, "transform.opacity", 0.5, &comp).unwrap(),
            Some(n(0.5))
        );
    }
    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::remove_expression(layer, "transform.opacity").unwrap();
        assert!(layer
            .get("expressions")
            .and_then(|e| e.get("transform.opacity"))
            .is_none());
        assert!(logic_motion::ops::set_expression(layer, "no.such.prop", "1").is_err());

        assert_eq!(
            logic_motion::ops::set_layer_property(layer, "shape.fill", &s("#00ff00")).unwrap(),
            s("#00ff00")
        );
        assert_eq!(
            logic_motion::ops::set_layer_property(layer, "opacity", &s("0.5")).unwrap(),
            n(0.5)
        );
        assert!(logic_motion::ops::set_layer_property(layer, "blend", &s("wobble")).is_err());
        assert!(logic_motion::ops::set_layer_property(layer, "position", &s("10")).is_err());
    }
}

#[test]
fn effects_and_masks_can_be_added_and_removed() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let layer = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("star")),
        ("width", n(100.0)),
        ("height", n(100.0)),
        ("fill", s("#ffcc00")),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();

    let fx = add_effect(&mut small.project, &id, "glow", &obj(&[("radius", n(12.0))]));
    assert_eq!(fx.get("type").and_then(Json::as_str), Some("glow"));
    assert_eq!(fx.get("radius").and_then(Json::as_f64), Some(12.0));
    add_effect(&mut small.project, &id, "brightness", &obj(&[("amount", n(0.2))]));
    assert_eq!(small.layer(&id).get("effects").and_then(Json::as_arr).unwrap().len(), 2);
    small
        .op("effect.remove", &obj(&[("layer", s(&id)), ("type", s("glow"))]))
        .unwrap();
    let types: Vec<String> = small
        .layer(&id)
        .get("effects")
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .map(|e| e.get("type").and_then(Json::as_str).unwrap_or("").to_string())
        .collect();
    assert_eq!(types, vec!["brightness"]);
    assert!(add_effect_err(&mut small.project, &id, "nonexistent", &Json::obj()).is_err());

    let mask = add_mask(
        &mut small.project,
        &id,
        &obj(&[
            ("kind", s("ellipse")),
            ("width", n(80.0)),
            ("height", n(40.0)),
            ("feather", n(4.0)),
            ("mode", s("intersect")),
        ]),
    );
    assert_eq!(mask.get("kind").and_then(Json::as_str), Some("ellipse"));
    assert_eq!(mask.get("mode").and_then(Json::as_str), Some("intersect"));
    assert_eq!(small.layer(&id).get("masks").and_then(Json::as_arr).unwrap().len(), 1);
    small
        .op("mask.remove", &obj(&[("layer", s(&id)), ("which", n(1.0))]))
        .unwrap();
    assert_eq!(small.layer(&id).get("masks").and_then(Json::as_arr).unwrap().len(), 0);
}

fn add_effect_err(
    project: &mut Project,
    layer: &str,
    effect_type: &str,
    params: &Json,
) -> logic_motion::util::Result<Json> {
    let mut args = params.clone();
    args.set("layer", Json::str(layer));
    args.set("type", Json::str(effect_type));
    logic_motion::ops::execute(project, "effect.add", &args)
}

#[test]
fn precomp_layers_anchor_at_the_nested_composition_centre() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    small
        .op(
            "comp.add",
            &obj(&[
                ("id", s("sub")),
                ("name", s("Sub")),
                ("width", n(200.0)),
                ("height", n(100.0)),
                ("duration", n(1.0)),
            ]),
        )
        .unwrap();
    let layer = small.add(&obj(&[("type", s("precomp")), ("precomp", s("sub"))]));
    assert_eq!(
        layer.get("transform").and_then(|t| t.get("anchor")),
        Some(&num_list(&[100.0, 50.0]))
    );
    assert!(validate_project(&small.project.data).is_ok());
}

#[test]
fn validation_rejects_broken_projects() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("rect")),
        ("width", n(10.0)),
        ("height", n(10.0)),
    ]));
    let base = small.project.data.clone();

    let mut bad_type = base.clone();
    bad_type
        .get_mut("comps")
        .unwrap()
        .as_arr_mut()
        .unwrap()[0]
        .get_mut("layers")
        .unwrap()
        .as_arr_mut()
        .unwrap()[0]
        .set("type", s("wormhole"));
    let err = validate_project(&bad_type).unwrap_err();
    assert!(err.message.contains("unknown type"), "{}", err.message);

    let mut dup_id = base.clone();
    {
        let layers = dup_id.get_mut("comps").unwrap().as_arr_mut().unwrap()[0]
            .get_mut("layers")
            .unwrap()
            .as_arr_mut()
            .unwrap();
        let copy = layers[0].clone();
        layers.push(copy);
    }
    let err = validate_project(&dup_id).unwrap_err();
    assert!(err.message.contains("duplicate layer id"), "{}", err.message);

    let mut bad_parent = base.clone();
    bad_parent.get_mut("comps").unwrap().as_arr_mut().unwrap()[0]
        .get_mut("layers")
        .unwrap()
        .as_arr_mut()
        .unwrap()[0]
        .set("parent", s("missing"));
    let err = validate_project(&bad_parent).unwrap_err();
    assert!(err.message.contains("parent"), "{}", err.message);

    let mut bad_effect = base.clone();
    bad_effect.get_mut("comps").unwrap().as_arr_mut().unwrap()[0].set(
        "effects",
        arr(vec![obj(&[("type", s("warp"))])]),
    );
    let err = validate_project(&bad_effect).unwrap_err();
    assert!(err.message.contains("unknown effect"), "{}", err.message);

    let mut bad_size = base.clone();
    bad_size.get_mut("comps").unwrap().as_arr_mut().unwrap()[0].set("width", n(1.0));
    let err = validate_project(&bad_size).unwrap_err();
    assert!(err.message.contains("at least 2x2"), "{}", err.message);
}

#[test]
fn undo_restores_the_previous_project_state() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    small.add(&obj(&[
        ("type", s("solid")),
        ("name", s("bg")),
        ("color", s("#000000")),
    ]));
    small.project.save().unwrap();
    small.project.snapshot("edit").unwrap();
    small.project.data.set("name", s("Changed"));
    small.project.save().unwrap();
    assert_eq!(small.project.data.get("name").and_then(Json::as_str), Some("Changed"));
    small.project.undo().unwrap();
    assert_eq!(small.project.data.get("name").and_then(Json::as_str), Some("Test"));
    assert_eq!(
        small.project.data.get("comps").and_then(Json::as_arr).unwrap()[0]
            .get("layers")
            .and_then(Json::as_arr)
            .unwrap()
            .len(),
        1
    );
}

/* ---------------- scene ---------------- */

#[test]
fn scene_renders_a_background_and_a_gradient_shape_with_keyframes() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    small.comp_mut().set("background", s("#101020"));
    let layer = small.add(&obj(&[
        ("type", s("shape")),
        ("name", s("Card")),
        ("shape", s("rect")),
        ("width", n(120.0)),
        ("height", n(60.0)),
        ("radius", n(12.0)),
        (
            "fill",
            obj(&[
                ("type", s("linear")),
                ("angle", n(30.0)),
                (
                    "stops",
                    arr(vec![
                        obj(&[("at", n(0.0)), ("color", s("#ff0066"))]),
                        obj(&[("at", n(1.0)), ("color", s("#00ccff"))]),
                    ]),
                ),
            ]),
        ),
        ("position", num_list(&[160.0, 90.0])),
        ("rotation", n(-8.0)),
        ("blend", s("multiply")),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();
    {
        let layer = small.layer_mut(&id);
        logic_motion::ops::set_keyframe(layer, "transform.rotation", 0.0, n(-8.0), Some(&s("easeOut")))
            .unwrap();
        logic_motion::ops::set_keyframe(layer, "transform.rotation", 2.0, n(12.0), None).unwrap();
    }
    let mid = svg_for(&small, 1.0, None, None);
    assert!(mid.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(mid.contains("width=\"320\" height=\"180\" viewBox=\"0 0 320 180\""));
    assert!(mid.contains("fill=\"#101020\""));
    assert!(mid.contains("<linearGradient "));
    assert!(mid.contains("<rect "));
    assert!(mid.contains("mix-blend-mode:multiply"));
    assert!(mid.contains("matrix("));

    let early = svg_for(&small, 0.0, None, None);
    let late = svg_for(&small, 2.0, None, None);
    assert_ne!(early, late);
}

#[test]
fn scene_output_scales_through_the_viewbox() {
    let small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let svg = svg_for(&small, 0.2, Some(160.0), Some(90.0));
    assert!(svg.contains("width=\"160\" height=\"90\" viewBox=\"0 0 320 180\""));
}

#[test]
fn text_layers_escape_markup_and_support_alignment() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    small.add(&obj(&[
        ("type", s("text")),
        ("text", s("A & B <C>")),
        ("size", n(24.0)),
        ("font", s("Arvo")),
        ("color", s("#ffffff")),
        ("align", s("center")),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let svg = svg_for(&small, 0.1, None, None);
    assert!(svg.contains("<text "));
    assert!(svg.contains("A &amp; B &lt;C&gt;"));
    assert!(!svg.contains("<C>"));
}

#[test]
fn effects_compile_into_svg_filters() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let layer = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("star")),
        ("width", n(80.0)),
        ("height", n(80.0)),
        ("fill", s("#ffcc00")),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();
    add_effect(
        &mut small.project,
        &id,
        "glow",
        &obj(&[
            ("radius", n(6.0)),
            ("color", s("#ffcc00")),
            ("opacity", n(0.8)),
        ]),
    );
    add_effect(&mut small.project, &id, "brightness", &obj(&[("amount", n(1.2))]));
    add_effect(
        &mut small.project,
        &id,
        "shadow",
        &obj(&[
            ("dx", n(2.0)),
            ("dy", n(3.0)),
            ("blur", n(4.0)),
            ("color", s("#000000")),
            ("opacity", n(0.5)),
        ]),
    );
    let svg = svg_for(&small, 0.1, None, None);
    assert!(svg.contains("<filter id=\"fx"));
    assert!(svg.contains("feGaussianBlur"));
    assert!(svg.contains("feFlood"));
    assert!(svg.contains("feDropShadow"));
    assert!(svg.contains("feColorMatrix"));
}

#[test]
fn masks_and_track_mattes_become_svg_masks() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    let shape = small.add(&obj(&[
        ("type", s("shape")),
        ("shape", s("ellipse")),
        ("width", n(120.0)),
        ("height", n(60.0)),
        ("fill", s("#66ccff")),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let shape_id = shape.get("id").and_then(Json::as_str).unwrap().to_string();
    add_mask(
        &mut small.project,
        &shape_id,
        &obj(&[
            ("kind", s("rect")),
            ("width", n(100.0)),
            ("height", n(40.0)),
            ("feather", n(2.0)),
            ("mode", s("subtract")),
        ]),
    );
    add_mask(
        &mut small.project,
        &shape_id,
        &obj(&[
            ("kind", s("ellipse")),
            ("width", n(80.0)),
            ("height", n(80.0)),
            ("mode", s("intersect")),
        ]),
    );

    let matte = small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(320.0)),
        ("height", n(180.0)),
        ("color", s("#ffffff")),
        ("position", num_list(&[160.0, 90.0])),
    ]));
    let matte_id = matte.get("id").and_then(Json::as_str).unwrap().to_string();
    let mut target_spec = obj(&[
        ("type", s("solid")),
        ("width", n(200.0)),
        ("height", n(100.0)),
        ("color", s("#ff0066")),
        ("position", num_list(&[160.0, 90.0])),
    ]);
    target_spec.set("matte", obj(&[("source", s(&matte_id)), ("mode", s("alpha"))]));
    small.add(&target_spec);

    let svg = svg_for(&small, 0.1, None, None);
    assert!(svg.contains("<mask id=\"mask"));
    assert!(svg.contains("mask=\"url(#mask"));
    assert!(svg.contains("feColorMatrix type=\"matrix\""));
}

#[test]
fn precompositions_render_nested_content() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 2.0);
    small
        .op(
            "comp.add",
            &obj(&[
                ("id", s("intro")),
                ("name", s("Intro")),
                ("width", n(100.0)),
                ("height", n(50.0)),
                ("duration", n(1.0)),
                ("background", s("#003344")),
            ]),
        )
        .unwrap();
    // add an inner solid to the intro comp
    {
        let intro = small
            .project
            .data
            .get("comps")
            .and_then(Json::as_arr)
            .unwrap()
            .iter()
            .find(|c| c.get("id").and_then(Json::as_str) == Some("intro"))
            .unwrap()
            .clone();
        let root = small.project.data.clone();
        let inner = logic_motion::layers::make_layer(
            &small.dir,
            &root,
            &intro,
            &obj(&[
                ("type", s("solid")),
                ("width", n(100.0)),
                ("height", n(50.0)),
                ("color", s("#00ff88")),
            ]),
        )
        .unwrap();
        let comps = small
            .project
            .data
            .get_mut("comps")
            .and_then(Json::as_arr_mut)
            .unwrap();
        let intro = comps
            .iter_mut()
            .find(|c| c.get("id").and_then(Json::as_str) == Some("intro"))
            .unwrap();
        logic_motion::layers::add_layer(intro, inner, None).unwrap();
    }
    let pre = small.add(&obj(&[
        ("type", s("precomp")),
        ("precomp", s("intro")),
        ("position", num_list(&[160.0, 90.0])),
        ("duration", n(1.5)),
    ]));
    assert_eq!(
        pre.get("transform").and_then(|t| t.get("anchor")),
        Some(&num_list(&[50.0, 25.0]))
    );
    let svg = svg_for(&small, 0.5, None, None);
    assert!(svg.contains("fill=\"#003344\""));
    assert!(svg.contains("fill=\"#00ff88\""));
}

#[test]
fn vignette_and_grain_add_overlay_defs() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 1.0);
    small.comp_mut().set(
        "vignette",
        obj(&[
            ("amount", n(0.7)),
            ("color", s("#000000")),
            ("start", n(0.4)),
        ]),
    );
    small
        .comp_mut()
        .set("grain", obj(&[("amount", n(0.2)), ("seed", n(3.0))]));
    let svg = svg_for(&small, 0.1, None, None);
    assert!(svg.contains("<radialGradient id=\"vig"));
    assert!(svg.contains("<filter id=\"grain"));
    assert!(svg.contains("feTurbulence"));
}

#[test]
fn time_gating_hides_layers_outside_their_range() {
    let mut small = small_project("Test", 320.0, 180.0, 24.0, 3.0);
    let layer = small.add(&obj(&[
        ("type", s("solid")),
        ("width", n(100.0)),
        ("height", n(100.0)),
        ("color", s("#ff0000")),
        ("start", n(1.0)),
        ("duration", n(1.0)),
    ]));
    let id = layer.get("id").and_then(Json::as_str).unwrap().to_string();
    assert!(!svg_for(&small, 0.5, None, None).contains("#ff0000"));
    assert!(svg_for(&small, 1.5, None, None).contains("#ff0000"));
    assert!(!svg_for(&small, 2.5, None, None).contains("#ff0000"));

    small
        .layer_mut(&id)
        .get_mut("transform")
        .unwrap()
        .set("opacity", n(0.0));
    assert!(!svg_for(&small, 1.5, None, None).contains("#ff0000"));
}
