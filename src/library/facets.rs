//! A small, uniform summary of a photo's metadata for the library filter.
//!
//! Immich and LightCraft name the same Exif fields differently. The list view
//! sends this summary instead of the full Exif block so the client can filter
//! every loaded photo by camera, lens, exposure, place, people and keywords.
use serde_json::{Map, Value as V, json};

const MAX_TEXT: usize = 200;

fn clean(v: &V) -> Option<String> {
    let s = v.as_str()?.trim();
    (!s.is_empty()).then(|| s.chars().take(MAX_TEXT).collect())
}

fn number(v: &V) -> Option<f64> {
    let n = match v {
        V::Number(n) => n.as_f64()?,
        V::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    (n.is_finite() && n > 0.0).then_some(n)
}

/// Seconds from "1/250", "0.5", "2.5\"" or a number.
pub fn seconds(v: &V) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return (n.is_finite() && n > 0.0).then_some(n);
    }
    let s = v.as_str()?.trim().trim_end_matches(['s', '"']).trim();
    let n = match s.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => s.parse().ok()?,
    };
    (n.is_finite() && n > 0.0).then_some(n)
}

fn round(n: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (n * k).round() / k
}

/// Model without the maker repeated in front ("NIKON CORPORATION NIKON Z 8" is "NIKON Z 8").
fn model(camera: &str, make: &str) -> String {
    let (camera, make) = (camera.trim(), make.trim());
    if make.is_empty() {
        return camera.to_owned();
    }
    let rest = camera
        .get(..make.len())
        .filter(|p| p.eq_ignore_ascii_case(make))
        .and_then(|_| camera.get(make.len()..))
        .map(str::trim)
        .unwrap_or(camera);
    if rest.is_empty() { camera } else { rest }.to_owned()
}

fn words(v: &V, out: &mut Vec<String>) {
    match v {
        V::Array(a) => a.iter().for_each(|x| words(x, out)),
        V::String(s) => {
            for w in s.split([',', ';', '\n']) {
                let w = w.trim();
                if !w.is_empty() && out.len() < 64 && !out.iter().any(|x| x == w) {
                    out.push(w.chars().take(MAX_TEXT).collect())
                }
            }
        }
        _ => {}
    }
}

/// `info` is a stored photo; `marks` holds Lumen's own title and tags.
pub fn facets(info: &V, marks: &V) -> V {
    let e = &info["exif"];
    let mut f = Map::new();
    let mut put = |k: &str, v: Option<V>| {
        if let Some(v) = v {
            f.insert(k.into(), v);
        }
    };
    let make = clean(&e["make"]).unwrap_or_default();
    let camera = clean(&e["model"]).or_else(|| clean(&e["camera"]).map(|c| model(&c, &make)));
    put("make", (!make.is_empty()).then(|| json!(make)));
    put("cam", camera.map(V::from));
    put(
        "lens",
        clean(&e["lensModel"])
            .or_else(|| clean(&e["lens"]))
            .map(V::from),
    );
    put("iso", number(&e["iso"]).map(|n| json!(n.round() as u64)));
    put(
        "ap",
        number(&e["fNumber"])
            .or_else(|| number(&e["aperture"]))
            .map(|n| json!(round(n, 1))),
    );
    put(
        "fl",
        number(&e["focalLength"])
            .or_else(|| number(&e["focal_mm"]))
            .map(|n| json!(round(n, 1))),
    );
    put(
        "ss",
        seconds(&e["exposureTime"])
            .or_else(|| seconds(&e["exposure_time"]))
            .or_else(|| seconds(&e["shutter"]))
            .map(|n| json!(n)),
    );
    let bias = e["exposure_bias"]
        .as_f64()
        .or_else(|| e["exposureBias"].as_f64());
    put(
        "ev",
        bias.filter(|n| n.is_finite()).map(|n| json!(round(n, 2))),
    );
    put("flash", e["flash"].as_bool().map(V::from));
    for (k, key) in [("country", "country"), ("state", "state"), ("city", "city")] {
        put(k, clean(&e[key]).map(V::from));
    }
    let gps = e["latitude"]
        .as_f64()
        .zip(e["longitude"].as_f64())
        .is_some()
        || e["gps"].as_array().is_some_and(|a| a.len() == 2);
    put("gps", gps.then_some(V::Bool(true)));
    put(
        "size",
        e["fileSizeInByte"].as_u64().filter(|n| *n > 0).map(V::from),
    );
    let mut kw = Vec::new();
    words(&e["keywords"], &mut kw);
    words(&marks["tags"], &mut kw);
    put("kw", (!kw.is_empty()).then(|| json!(kw)));
    let people: Vec<String> = info["people"]
        .as_array()
        .map(|a| a.iter().filter_map(clean).take(64).collect())
        .unwrap_or_default();
    put("people", (!people.is_empty()).then(|| json!(people)));
    let text: Vec<String> = [
        &e["description"],
        &e["caption"],
        &e["title"],
        &e["location"],
        &e["creator"],
        &marks["title"],
    ]
    .into_iter()
    .filter_map(clean)
    .collect();
    put("text", (!text.is_empty()).then(|| json!(text.join(" "))));
    V::Object(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immich_and_lightcraft_agree() {
        let immich = json!({"exif":{"make":"NIKON CORPORATION","model":"NIKON Z 8","lensModel":"NIKKOR Z 24-70mm f/4 S",
            "fNumber":4,"focalLength":35.0,"iso":400,"exposureTime":"1/250","city":"Kyoto","country":"Japan",
            "latitude":35.0,"longitude":135.7,"fileSizeInByte":1000},"people":["Aoi"]});
        let lc = json!({"exif":{"make":"NIKON CORPORATION","camera":"NIKON CORPORATION NIKON Z 8","lens":"NIKKOR Z 24-70mm f/4 S",
            "aperture":4.0,"focal_mm":35.0,"iso":400,"shutter":"1/250","exposure_time":0.004,"city":"Kyoto","country":"Japan",
            "gps":[35.0,135.7],"keywords":["temple","autumn"],"flash":false,"exposure_bias":-0.33}});
        let a = facets(&immich, &json!({}));
        let b = facets(&lc, &json!({"tags":"autumn, trip"}));
        for k in [
            "make", "cam", "lens", "iso", "ap", "fl", "ss", "city", "country", "gps",
        ] {
            assert_eq!(a[k], b[k], "{k}");
        }
        assert_eq!(a["cam"], "NIKON Z 8");
        assert_eq!(a["ss"], 0.004);
        assert_eq!(a["people"], json!(["Aoi"]));
        assert_eq!(b["kw"], json!(["temple", "autumn", "trip"]));
        assert_eq!(b["ev"], -0.33);
        assert_eq!(b["flash"], false);
    }

    #[test]
    fn empty_and_odd_values_are_left_out() {
        let f = facets(
            &json!({"exif":{"iso":0,"fNumber":"x","model":"  ","exposureTime":"1/0"}}),
            &json!({}),
        );
        assert_eq!(f, json!({}));
        assert_eq!(seconds(&json!("2.5\"")), Some(2.5));
        assert_eq!(seconds(&json!("1/8")), Some(0.125));
    }
}
