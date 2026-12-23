//! Convert the editor's flat values into a partial LightCraft DevelopSettings.
//! Unknown keys never reach the CLI.

use anyhow::{Result, ensure};
use serde_json::{Value, json};

const BANDS: [&str; 8] = [
    "red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta",
];
const WHEELS: [&str; 4] = ["shadows", "midtones", "highlights", "global"];
const PROFILES: [&str; 22] = [
    "color",
    "neutral",
    "vivid",
    "landscape",
    "portrait",
    "mono",
    "film.warm-print",
    "film.cool-fade",
    "film.golden-hour",
    "film.faded-slide",
    "cine.teal-amber",
    "cine.night-blue",
    "cine.desert-heat",
    "cine.neon-dusk",
    "muted.matte-soft",
    "muted.bleached",
    "muted.pastel-haze",
    "muted.quiet-green",
    "bw.mono-rich",
    "bw.red-filter",
    "bw.soft",
    "bw.sepia",
];

// UI key, LightCraft section and field, minimum, maximum, reset value.
const SLIDERS: &[(&str, &str, &str, f64, f64, f64)] = &[
    ("exposure", "light", "exposure", -5., 5., 0.),
    ("contrast", "light", "contrast", -100., 100., 0.),
    ("highlights", "light", "highlights", -100., 100., 0.),
    ("shadows", "light", "shadows", -100., 100., 0.),
    ("whites", "light", "whites", -100., 100., 0.),
    ("blacks", "light", "blacks", -100., 100., 0.),
    ("vibrance", "color", "vibrance", -100., 100., 0.),
    ("saturation", "color", "saturation", -100., 100., 0.),
    ("texture", "effects", "texture", -100., 100., 0.),
    ("clarity", "effects", "clarity", -100., 100., 0.),
    ("dehaze", "effects", "dehaze", -100., 100., 0.),
    ("vignette", "vignette", "amount", -100., 100., 0.),
    ("vignetteFeather", "vignette", "feather", 0., 100., 50.),
    (
        "vignetteRoundness",
        "vignette",
        "roundness",
        -100.,
        100.,
        0.,
    ),
    ("vignetteMidpoint", "vignette", "midpoint", 0., 100., 50.),
    ("grain", "grain", "amount", 0., 100., 0.),
    ("grainSize", "grain", "size", 0., 100., 25.),
    ("grainRoughness", "grain", "roughness", 0., 100., 50.),
    ("sharpen", "detail", "sharpen_amount", 0., 150., 0.),
    ("sharpenRadius", "detail", "sharpen_radius", 0.5, 3., 1.),
    ("sharpenDetail", "detail", "sharpen_detail", 0., 100., 25.),
    ("sharpenMasking", "detail", "sharpen_masking", 0., 100., 0.),
    ("noise", "detail", "nr_luminance", 0., 100., 0.),
    ("colorNoise", "detail", "nr_color", 0., 100., 0.),
    ("distortion", "optics", "distortion", -100., 100., 0.),
    ("vignetting", "optics", "vignetting", -100., 100., 0.),
    ("caRed", "optics", "ca_red", -100., 100., 0.),
    ("caBlue", "optics", "ca_blue", -100., 100., 0.),
    ("horizontal", "geometry", "horizontal", -100., 100., 0.),
    ("vertical", "geometry", "vertical", -100., 100., 0.),
    ("aspect", "geometry", "aspect", -100., 100., 0.),
    ("scale", "geometry", "scale", 50., 150., 100.),
    ("offsetX", "geometry", "offset_x", -100., 100., 0.),
    ("offsetY", "geometry", "offset_y", -100., 100., 0.),
    ("balance", "grading", "balance", -100., 100., 0.),
    ("blending", "grading", "blending", 0., 100., 50.),
];

pub(crate) fn number(v: &Value, key: &str, lo: f64, hi: f64, default: f64) -> f64 {
    v[key].as_f64().unwrap_or(default).clamp(lo, hi)
}

pub(crate) fn flag(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}

pub(crate) fn translate(s: &Value, raw_wb: Option<&Value>) -> Result<Value> {
    ensure!(s.is_object() || s.is_null(), "現像設定の形式が無効です。");
    let mut out = json!({});
    if raw_wb.is_some() {
        // LightCraft normally turns these on at import. Honour the controls'
        // reset values, even for a RAW with a matching Lensfun profile.
        out["detail"] = json!({"sharpen_amount":0, "nr_color":0});
        out["optics"]["lens_profile"] = json!(flag(s, "lensProfile"));
    }
    for &(key, section, field, low, high, default) in SLIDERS {
        if !s[key].is_null() {
            ensure!(s[key].is_number(), "調整値が無効です ({key})");
            let value = number(s, key, low, high, default);
            if value != default {
                out[section][field] = json!(value);
            }
        }
    }
    for (key, field) in [("removeCA", "remove_ca"), ("lensProfile", "lens_profile")] {
        if flag(s, key) {
            out["optics"][field] = json!(true);
        }
    }
    // Set by Lumen itself, once the RAW has been cleaned.
    let clean = number(s, "rawDenoise", 0., 100., 0.);
    if clean > 0. {
        out["enhance"]["denoise"] = json!(clean);
    }
    let signed = |key: &str| number(s, key, -100., 100., 0.);
    let percent = |key: &str| number(s, key, 0., 100., 0.);
    let profile = s["profile"].as_str().unwrap_or("color");
    let profile = profile.strip_prefix("lc.").unwrap_or(profile);
    if profile != "color" && PROFILES.contains(&profile) {
        out["profile"] = json!({"id": format!("lc.{profile}"), "amount": number(s,"profileAmount",0.,200.,100.)});
    }
    let bw = flag(s, "bw") || profile == "mono" || profile.starts_with("bw.");
    if bw {
        out["treatment"] = json!("bw");
    }
    for (i, band) in BANDS.into_iter().enumerate() {
        for name in ["hue", "sat", "lum"] {
            let amount = signed(&format!("{name}{i}"));
            if amount != 0. {
                out["mixer"][band][name] = json!(amount);
            }
        }
        let mix = signed(&format!("bw{i}"));
        if bw && mix != 0. {
            out["bw_mix"][band] = json!(mix);
        }
    }
    for (i, wheel) in WHEELS.into_iter().enumerate() {
        let hue = number(s, &format!("gradeHue{i}"), 0., 360., 0.);
        let sat = percent(&format!("gradeSat{i}"));
        let lum = signed(&format!("gradeLum{i}"));
        if sat != 0. || lum != 0. {
            out["grading"][wheel] = json!({"hue":hue,"sat":sat,"lum":lum});
        }
    }
    let temp = signed("temp");
    let tint = signed("tint");
    if temp != 0. || tint != 0. || s["tempKelvin"].as_f64().unwrap_or_default() > 0. {
        let wb = raw_wb.unwrap_or(&Value::Null);
        let base = number(wb, "temp", 2000., 50000., 6500.);
        // LightCraft sliders.rs uses 0.8 mired per unit. Anchor relative
        // adjustments to the camera's recorded temperature.
        let relative = 1e6 / (1e6 / base - temp * 0.8).max(20.);
        let k = s["tempKelvin"]
            .as_f64()
            .filter(|k| *k > 0.)
            .unwrap_or(relative)
            .clamp(2000., 50000.);
        let t = (wb["tint"].as_f64().unwrap_or_default() + tint).clamp(-150., 150.);
        out["wb"] = json!({"mode":"custom","temp":k,"tint":t});
        if wb["scale"] == "kelvin" {
            out["wb"]["scale"] = json!("kelvin");
        }
    }
    let amount = percent("lensBlur");
    if amount > 0. {
        let shape = s["focusShape"].as_str().unwrap_or("auto");
        ensure!(
            matches!(shape, "auto" | "round" | "wide" | "tall"),
            "フォーカスの形が無効です。"
        );
        out["lens_blur"] = json!({
            "enabled":true, "amount":amount, "shape":shape, "boost":percent("bokeh"),
            "transition":number(s,"blurTransition",0.,100.,50.)
        });
    }
    Ok(out)
}
