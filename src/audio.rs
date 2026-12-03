//! Audio mixing, ducking and loudness (counterpart of `src/audio.js`).

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::ffmpeg;
use crate::json::{parse, Json};
use crate::project::Project;
use crate::util::{round_n, LogicError, Result};

fn jget<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key).unwrap_or(&Json::Null)
}

fn jnum(v: &Json, default: f64) -> f64 {
    v.as_f64().unwrap_or(default)
}

fn jstr(v: &Json, default: &str) -> String {
    v.as_str().unwrap_or(default).to_string()
}

fn truthy(v: &Json) -> bool {
    match v {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(n) => *n != 0.0,
        Json::Int(i) => *i != 0,
        Json::Str(s) => !s.is_empty(),
        Json::Arr(a) => !a.is_empty(),
        Json::Obj(_) => true,
    }
}

fn num(n: f64) -> String {
    let v = round_n(n, 6);
    if v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

/// Chained atempo that stays inside ffmpeg's 0.5–2.0 per-stage range.
pub fn atempo_chain(speed: f64) -> Vec<String> {
    let mut out = Vec::new();
    let mut s = if speed.is_finite() && speed != 0.0 { speed } else { 1.0 };
    while s < 0.5 - 1e-9 {
        out.push("atempo=0.5".into());
        s /= 0.5;
    }
    while s > 2.0 + 1e-9 {
        out.push("atempo=2".into());
        s /= 2.0;
    }
    if (s - 1.0).abs() > 1e-6 {
        out.push(format!("atempo={:.6}", s));
    }
    out
}

/// True if this composition contributes any audible track.
pub fn has_audio(comp: &Json) -> bool {
    let Some(layers) = comp.get("layers").and_then(Json::as_arr) else {
        return false;
    };
    layers.iter().any(|layer| {
        if jget(layer, "enabled").as_bool() == Some(false) {
            return false;
        }
        match jstr(jget(layer, "type"), "").as_str() {
            "audio" => jget(jget(layer, "audio"), "enabled").as_bool() != Some(false),
            "video" => {
                jget(jget(layer, "media"), "hasAudio").as_bool() == Some(true)
                    && jget(jget(layer, "audio"), "enabled").as_bool() != Some(false)
            }
            _ => false,
        }
    })
}

fn safe_value(v: &Json) -> f64 {
    v.as_f64()
        .or_else(|| v.as_arr().and_then(|a| a.first()).and_then(Json::as_f64))
        .unwrap_or(0.0)
}

fn piecewise(kfs: &[Json], time: &str) -> String {
    if kfs.is_empty() {
        return "1".into();
    }
    let mut list: Vec<Json> = kfs.to_vec();
    list.sort_by(|a, b| {
        jnum(jget(a, "t"), 0.0)
            .partial_cmp(&jnum(jget(b, "t"), 0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut expr = num(safe_value(jget(list.last().unwrap(), "v")));
    for i in (0..list.len().saturating_sub(1)).rev() {
        let a = &list[i];
        let b = &list[i + 1];
        let span = jnum(jget(b, "t"), 0.0) - jnum(jget(a, "t"), 0.0);
        let inner = if span > 0.0 {
            format!(
                "{}+({}-{})*({}-{})/{}",
                num(safe_value(jget(a, "v"))),
                num(safe_value(jget(b, "v"))),
                num(safe_value(jget(a, "v"))),
                time,
                num(jnum(jget(a, "t"), 0.0)),
                num(span)
            )
        } else {
            num(safe_value(jget(a, "v")))
        };
        expr = format!("if(lt({time},{}),{inner},{expr})", num(jnum(jget(b, "t"), 0.0)));
    }
    expr
}

fn volume_expression(layer: &Json, _comp_duration: f64, offset: f64) -> String {
    let audio = jget(layer, "audio");
    let base = jnum(jget(audio, "volume"), 1.0);
    let time = if offset > 0.0 {
        format!("(t+{})", num(offset))
    } else {
        "t".into()
    };
    let kfs = layer
        .get("keyframes")
        .and_then(|k| k.get("audio.volume"))
        .and_then(Json::as_arr);
    let mut expr = match kfs {
        Some(kfs) if !kfs.is_empty() => piecewise(kfs, &time),
        _ => num(base),
    };
    let start = jnum(jget(layer, "start"), 0.0);
    let end = start + jnum(jget(layer, "duration"), 0.0);
    let fade_in = jnum(jget(audio, "fadeIn"), 0.0);
    let fade_out = jnum(jget(audio, "fadeOut"), 0.0);
    let mut parts = vec![format!("({expr})")];
    if fade_in > 0.0 {
        parts.push(format!(
            "if(lt({time},{}),max(0,min(1,({time}-{})/{} )),1)",
            num(start + fade_in),
            num(start),
            num(fade_in)
        ));
    }
    if fade_out > 0.0 {
        parts.push(format!(
            "if(gt({time},{}),max(0,min(1,({}-{time})/{} )),1)",
            num(end - fade_out),
            num(end),
            num(fade_out)
        ));
    }
    expr = parts.join("*");
    escape_filter_expr(&expr)
}

fn escape_filter_expr(expr: &str) -> String {
    expr.replace(',', "\\,")
}

fn db_to_linear(db: f64) -> f64 {
    round_n(10f64.powf(db / 20.0), 8)
}

fn track_filters(audio: &Json) -> Vec<String> {
    let mut parts = Vec::new();
    let eq = jget(audio, "eq");
    if truthy(eq) {
        let low = jnum(jget(eq, "low"), 0.0);
        if low != 0.0 {
            parts.push(format!("equalizer=f=120:width_type=o:width=1:g={}", num(low)));
        }
        let mid = jnum(jget(eq, "mid"), 0.0);
        if mid != 0.0 {
            parts.push(format!("equalizer=f=1000:width_type=o:width=1:g={}", num(mid)));
        }
        let high = jnum(jget(eq, "high"), 0.0);
        if high != 0.0 {
            parts.push(format!("equalizer=f=8000:width_type=o:width=1:g={}", num(high)));
        }
    }
    if let Some(c) = audio.get("compressor").filter(|v| truthy(v)) {
        parts.push(format!(
            "acompressor=threshold={}:ratio={}:attack={}:release={}:makeup={}:knee={}",
            db_to_linear(jnum(jget(c, "threshold"), 0.0)),
            num(jnum(jget(c, "ratio"), 1.0)),
            num(jnum(jget(c, "attack"), 0.0) * 1000.0),
            num(jnum(jget(c, "release"), 0.0) * 1000.0),
            db_to_linear(jnum(jget(c, "makeup"), 0.0)),
            num(jnum(jget(c, "knee"), 0.0))
        ));
    }
    if let Some(l) = audio.get("limiter").filter(|v| truthy(v)) {
        parts.push(format!(
            "alimiter=limit={}:attack={}:release={}",
            num(jnum(jget(l, "limit"), 1.0)),
            num(jnum(jget(l, "attack"), 0.0) * 1000.0),
            num(jnum(jget(l, "release"), 0.0) * 1000.0)
        ));
    }
    parts
}

#[derive(Clone)]
struct Track {
    layer: Json,
    src: std::path::PathBuf,
    kind: String,
    label: String,
    mix_label: String,
    duck_source: Option<usize>,
    duck_count: usize,
    duck_used: usize,
}

fn find_track(tracks: &[Track], reference: &str) -> Option<usize> {
    if reference.is_empty() {
        return None;
    }
    let by_id: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| jstr(jget(&t.layer, "id"), "") == reference)
        .map(|(i, _)| i)
        .collect();
    if by_id.len() == 1 {
        return Some(by_id[0]);
    }
    let by_name: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| jstr(jget(&t.layer, "name"), "") == reference)
        .map(|(i, _)| i)
        .collect();
    if by_name.len() == 1 {
        return Some(by_name[0]);
    }
    None
}

pub struct AudioOptions {
    pub normalize: bool,
    pub lufs: f64,
    pub true_peak: f64,
}

impl Default for AudioOptions {
    fn default() -> Self {
        AudioOptions {
            normalize: false,
            lufs: -14.0,
            true_peak: -1.5,
        }
    }
}

/// Mix every audio-producing layer into a WAV at composition duration.
pub fn build_audio(
    project: &Project,
    comp: &Json,
    out_file: &Path,
    options: &AudioOptions,
    mut on_log: Option<&mut (dyn FnMut(&str) + 'static)>,
) -> Result<bool> {
    let lufs = options.lufs;
    let true_peak = options.true_peak;
    if !lufs.is_finite() || !(-70.0..=-5.0).contains(&lufs) {
        return Err(LogicError::invalid(
            "loudness target must be between -70 and -5 LUFS",
        ));
    }
    if !true_peak.is_finite() || !(-9.0..=0.0).contains(&true_peak) {
        return Err(LogicError::invalid(
            "true-peak target must be between -9 and 0 dBTP",
        ));
    }

    let mut tracks: Vec<Track> = Vec::new();
    let layers = comp
        .get("layers")
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    for layer in &layers {
        if jget(layer, "enabled").as_bool() == Some(false) {
            continue;
        }
        let ty = jstr(jget(layer, "type"), "");
        let audio_enabled = jget(jget(layer, "audio"), "enabled").as_bool() != Some(false);
        if ty == "audio" && audio_enabled {
            let src = jstr(jget(jget(layer, "audio"), "src"), "");
            tracks.push(Track {
                layer: layer.clone(),
                src: project.resolve(&src),
                kind: "audio".into(),
                label: String::new(),
                mix_label: String::new(),
                duck_source: None,
                duck_count: 0,
                duck_used: 0,
            });
        } else if ty == "video"
            && jget(jget(layer, "media"), "hasAudio").as_bool() == Some(true)
            && audio_enabled
        {
            let src = jstr(jget(jget(layer, "media"), "src"), "");
            tracks.push(Track {
                layer: layer.clone(),
                src: project.resolve(&src),
                kind: "video".into(),
                label: String::new(),
                mix_label: String::new(),
                duck_source: None,
                duck_count: 0,
                duck_used: 0,
            });
        }
    }
    if tracks.is_empty() {
        return Ok(false);
    }

    if let Some(parent) = out_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }
    let comp_dur = jnum(jget(comp, "duration"), 0.0);
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-f".into(),
        "lavfi".into(),
        "-t".into(),
        format!("{comp_dur}"),
        "-i".into(),
        "anullsrc=r=48000:cl=stereo".into(),
    ];

    let mut chains: Vec<String> = Vec::new();
    let mut mixed: Vec<Track> = Vec::new();
    let mut input_index = 1;
    let mut track_index = 0;

    for track in &tracks {
        let layer = &track.layer;
        if !track.src.exists() {
            return Err(LogicError::not_found(format!(
                "audio file not found: {} (layer \"{}\")",
                track.src.display(),
                jstr(jget(layer, "name"), "")
            )));
        }
        let mut start = jnum(jget(layer, "start"), 0.0);
        let mut in_point = jnum(jget(layer, "in"), 0.0);
        let mut duration = jnum(jget(layer, "duration"), 0.0);
        let speed = {
            let s = jnum(jget(layer, "speed"), 1.0);
            if s == 0.0 {
                1.0
            } else {
                s
            }
        };
        if start < 0.0 {
            let skip = -start;
            if skip >= duration {
                continue;
            }
            in_point += skip * speed;
            duration -= skip;
            start = 0.0;
        }
        let consumed = duration * speed;
        if consumed <= 0.0 {
            continue;
        }
        if let Some(log) = on_log.as_mut() {
            log(&format!("mixing audio: {}", jstr(jget(layer, "name"), "")));
        }
        args.extend([
            "-ss".into(),
            format!("{}", round_n(in_point, 6)),
            "-t".into(),
            format!("{}", round_n(consumed + 0.05, 6)),
            "-i".into(),
            track.src.to_string_lossy().to_string(),
        ]);
        let idx = input_index;
        input_index += 1;
        let label = format!("a{track_index}");
        track_index += 1;
        let mut chain: Vec<String> = vec![
            format!("[{idx}:a]atrim=start=0:duration={}", round_n(consumed, 6)),
            "asetpts=PTS-STARTPTS".into(),
        ];
        chain.extend(atempo_chain(speed));
        chain.extend(track_filters(jget(layer, "audio")));
        let vol = volume_expression(layer, comp_dur, start);
        chain.push(format!("volume=volume='{vol}':eval=frame"));
        if start > 0.0 {
            chain.push(format!("adelay={}:all=1", (start * 1000.0).round() as i64));
        }
        chain.push("apad".into());
        chain.push(format!(
            "atrim=start=0:duration={}",
            round_n(comp_dur, 6)
        ));
        chain.push("aformat=sample_fmts=fltp:channel_layouts=stereo:sample_rates=48000".into());
        chains.push(format!("{}[{label}]", chain.join(",")));
        let mut mixed_track = track.clone();
        mixed_track.label = label.clone();
        mixed_track.mix_label = label;
        mixed_track.duck_count = 0;
        mixed_track.duck_used = 0;
        mixed.push(mixed_track);
    }

    if mixed.is_empty() {
        return Ok(false);
    }

    // Route sidechain inputs. Each speech source is split once per ducking track.
    for i in 0..mixed.len() {
        let duck = jget(jget(&mixed[i].layer, "audio"), "duck").clone();
        if !truthy(&duck) {
            continue;
        }
        let reference = jstr(jget(&duck, "source"), "");
        let Some(source_index) = find_track(&mixed, &reference) else {
            return Err(LogicError::invalid(format!(
                "ducking source \"{reference}\" is not an audible audio layer (layer \"{}\")",
                jstr(jget(&mixed[i].layer, "name"), "")
            )));
        };
        if source_index == i {
            return Err(LogicError::invalid(format!(
                "layer \"{}\" cannot duck itself",
                jstr(jget(&mixed[i].layer, "name"), "")
            )));
        }
        mixed[i].duck_source = Some(source_index);
        mixed[source_index].duck_count += 1;
    }

    for track in &mixed {
        if track.duck_count == 0 {
            continue;
        }
        let mut outs = vec![format!("[{}mix]", track.label)];
        for k in 0..track.duck_count {
            outs.push(format!("[{}sc{k}]", track.label));
        }
        chains.push(format!(
            "[{}]asplit={}{}",
            track.label,
            outs.len(),
            outs.join("")
        ));
    }
    for i in 0..mixed.len() {
        if mixed[i].duck_count > 0 {
            mixed[i].mix_label = format!("{}mix", mixed[i].label);
        }
    }

    for i in 0..mixed.len() {
        let Some(source_index) = mixed[i].duck_source else {
            continue;
        };
        let duck = jget(jget(&mixed[i].layer, "audio"), "duck").clone();
        let sc = format!(
            "[{}sc{}]",
            mixed[source_index].label, mixed[source_index].duck_used
        );
        mixed[source_index].duck_used += 1;
        let out = format!("{}duck", mixed[i].label);
        chains.push(format!(
            "[{}]{sc}sidechaincompress=threshold={}:ratio={}:attack={}:release={}:makeup=1[{out}]",
            mixed[i].mix_label,
            db_to_linear(jnum(jget(&duck, "threshold"), 0.0)),
            num(jnum(jget(&duck, "ratio"), 1.0)),
            num(jnum(jget(&duck, "attack"), 0.0) * 1000.0),
            num(jnum(jget(&duck, "release"), 0.0) * 1000.0)
        ));
        mixed[i].mix_label = out;
    }

    let mut mix_labels: Vec<String> = vec!["[0:a]".into()];
    for track in &mixed {
        mix_labels.push(format!("[{}]", track.mix_label));
    }
    let mix = format!(
        "{}amix=inputs={}:normalize=0:dropout_transition=0",
        mix_labels.join(""),
        mix_labels.len()
    );
    chains.push(format!("{mix}[mixed]"));
    chains.push(format!(
        "[mixed]{},atrim=start=0:duration={}[aout]",
        if options.normalize {
            "anull"
        } else {
            "alimiter=limit=0.95"
        },
        round_n(comp_dur, 6)
    ));

    args.push("-filter_complex".into());
    args.push(chains.join(";"));
    let work_file = if options.normalize {
        out_file.with_extension("pre.wav")
    } else {
        out_file.to_path_buf()
    };
    args.extend([
        "-map".into(),
        "[aout]".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        work_file.to_string_lossy().to_string(),
    ]);
    ffmpeg::run_ffmpeg_sync(&args)?;

    if options.normalize {
        let result = normalize_mix(&work_file, out_file, lufs, true_peak);
        let _ = fs::remove_file(&work_file);
        result?;
    }
    Ok(true)
}

/// Measure integrated loudness (LUFS) and true peak (dBTP).
pub fn measure_loudness(file: &Path) -> Result<Json> {
    if !file.exists() {
        return Err(LogicError::not_found(format!(
            "audio file not found: {}",
            file.display()
        )));
    }
    let out = Command::new(ffmpeg::ffmpeg())
        .args([
            "-hide_banner",
            "-nostdin",
            "-i",
            &file.to_string_lossy(),
            "-af",
            "loudnorm=print_format=json",
            "-f",
            "null",
            "-",
        ])
        .output()
        .map_err(|e| LogicError::new("E_TOOLS", format!("could not run ffmpeg: {e}")))?;
    let text = String::from_utf8_lossy(&out.stderr);
    let open = text.rfind('{');
    let close = text.rfind('}');
    let Some((open, close)) = open.zip(close) else {
        return Err(LogicError::invalid("could not parse loudness measurement"));
    };
    if close <= open {
        return Err(LogicError::invalid("could not parse loudness measurement"));
    }
    let raw = parse(&text[open..=close])
        .map_err(|_| LogicError::invalid("could not parse loudness measurement"))?;
    let finite = |key: &str| -> Json {
        let n = raw
            .get(key)
            .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
        match n {
            Some(n) if n.is_finite() => Json::num(round_n(n, 2)),
            _ => Json::Null,
        }
    };
    let mut result = Json::obj();
    result
        .set("lufs", finite("input_i"))
        .set("truePeak", finite("input_tp"))
        .set("lra", finite("input_lra"))
        .set("threshold", finite("input_thresh"))
        .set("offset", finite("target_offset"));
    Ok(result)
}

fn normalize_mix(src: &Path, dest: &Path, target_lufs: f64, target_true_peak: f64) -> Result<()> {
    let measured = measure_loudness(src)?;
    let base: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        src.to_string_lossy().to_string(),
    ];
    let tail: Vec<String> = vec![
        "-c:a".into(),
        "pcm_s16le".into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        dest.to_string_lossy().to_string(),
    ];
    if measured.get("lufs").map(|v| v.is_null()).unwrap_or(true) {
        let mut args = base;
        args.extend(tail);
        return ffmpeg::run_ffmpeg_sync(&args);
    }
    let filter = if measured.get("truePeak").map(|v| v.is_null()).unwrap_or(true)
        || measured.get("threshold").map(|v| v.is_null()).unwrap_or(true)
        || measured.get("lra").map(|v| v.is_null()).unwrap_or(true)
    {
        format!("loudnorm=I={target_lufs}:TP={target_true_peak}:LRA=11")
    } else {
        format!(
            "loudnorm=I={target_lufs}:TP={target_true_peak}:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
            measured.get("lufs").and_then(Json::as_f64).unwrap_or(-14.0),
            measured.get("truePeak").and_then(Json::as_f64).unwrap_or(-1.5),
            measured.get("lra").and_then(Json::as_f64).unwrap_or(11.0),
            measured.get("threshold").and_then(Json::as_f64).unwrap_or(-70.0),
            measured.get("offset").and_then(Json::as_f64).unwrap_or(0.0)
        )
    };
    let mut args = base;
    args.extend(["-af".into(), filter]);
    args.extend(tail);
    ffmpeg::run_ffmpeg_sync(&args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_chain_handles_extremes() {
        assert_eq!(atempo_chain(1.0).len(), 0);
        assert_eq!(
            atempo_chain(0.25),
            vec!["atempo=0.5".to_string(), "atempo=0.500000".to_string()]
        );
        assert_eq!(
            atempo_chain(4.0),
            vec!["atempo=2".to_string(), "atempo=2.000000".to_string()]
        );
    }
}
