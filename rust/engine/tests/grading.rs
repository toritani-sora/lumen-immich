//! Exercise the same post-processing route used for previews and exports.
use anyhow::Result;
use image::Rgb;
use lumen_engine::{Rgb16Image, apply, validate_grade_graph};
use serde_json::{Value, json};

fn graph(params: Value) -> Value {
    json!({"output":1,"nodes":[{"id":1,"type":"corrector","inputs":[0],"params":params}]})
}

fn grade(image: Rgb16Image, graph: &Value) -> Result<Rgb16Image> {
    apply(image, &json!({"gradeGraph":graph}), -1)
}

fn pixel(rgb: [u16; 3], graph: &Value) -> Result<[u16; 3]> {
    Ok(grade(Rgb16Image::from_pixel(1, 1, Rgb(rgb)), graph)?[(0, 0)].0)
}

#[test]
fn warp_distinguishes_rings_and_wraps_red() -> Result<()> {
    let mut warp = [[0.; 2]; 12];
    warp[0] = [60., 0.];
    warp[6] = [0., -0.5];
    let g = graph(json!({"warp":warp}));
    assert_eq!(pixel([40000, 20000, 20000], &g)?, [40000, 40000, 20000]);
    assert_eq!(pixel([40000, 0, 0], &g)?, [40000, 20000, 20000]);
    assert_eq!(pixel([40000; 3], &g)?, [40000; 3]);
    assert_eq!(pixel([0, 40000, 0], &g)?, [0, 40000, 0]);
    // Just below red, the interpolated shift is also 0.003 degrees below 60.
    assert_eq!(pixel([40000, 20000, 20001], &g)?, [40000, 39998, 20000]);
    assert_eq!(pixel([40000, 20001, 20000], &g)?, [40000, 40000, 20000]);
    Ok(())
}

#[test]
fn float_graph_holds_all_levels_between_nodes() -> Result<()> {
    let ramp = Rgb16Image::from_fn(256, 256, |x, y| Rgb([(x + y * 256) as u16; 3]));
    let g = json!({"output":42,"nodes":[
        {"id":42,"inputs":[19],"params":{"curve":[[0,0],[0.125,1]]}},
        {"id":19,"inputs":[0],"params":{"curve":[[0,0],[1,0.125]]}}
    ]});
    assert_eq!(grade(ramp.clone(), &g)?, ramp);
    let over = json!({"output":2,"nodes":[
        {"id":1,"inputs":[0],"params":{"exposure":4}},
        {"id":2,"inputs":[1],"params":{"exposure":-4}}
    ]});
    assert_eq!(grade(ramp.clone(), &over)?, ramp);
    Ok(())
}

#[test]
fn branched_graph_respects_wiring_bypass_and_layer_blends() -> Result<()> {
    let mut g = json!({"output":7,"nodes":[
        {"id":7,"type":"layer","inputs":[2,3],"mix":0.25},
        {"id":2,"inputs":[0],"params":{"exposure":-1}},
        {"id":3,"inputs":[0],"params":{"exposure":1}},
        {"id":4,"inputs":[0],"params":{"exposure":5}}
    ]});
    let src = [20000; 3];
    assert_eq!(pixel(src, &g)?, [17500; 3]);
    g["nodes"][0]["mix"] = json!(1);
    for (mode, expected) in [
        ("normal", 40000),
        ("multiply", 6104),
        ("screen", 43896),
        ("softlight", 13402),
    ] {
        g["nodes"][0]["blend"] = json!(mode);
        let result = pixel(src, &g)?[0];
        assert!(result.abs_diff(expected) <= 1, "{mode} got {result}");
    }
    g["nodes"][0]["type"] = json!("parallel");
    assert_eq!(pixel(src, &g)?, [25000; 3]);
    g["nodes"][0]["enabled"] = json!(false);
    assert_eq!(pixel(src, &g)?, [10000; 3]);
    g["bypass"] = json!(true);
    assert_eq!(pixel(src, &g)?, src);
    g["bypass"] = json!(false);
    g["output"] = json!(0);
    assert_eq!(pixel(src, &g)?, src);
    Ok(())
}

#[test]
fn qualifier_intersects_window_and_inspects_before_downstream_nodes() -> Result<()> {
    let mut g = graph(json!({
        "window":{"enabled":true,"shape":"linear","soft":0},
        "qualifier":{"enabled":true,"hue":355,"width":10,"sMin":0.5,"soft":0},
        "offset":[0.,0.,0.,0.25]
    }));
    let red = [32000, 0, 0];
    let image = Rgb16Image::from_fn(4, 1, |x, _| {
        Rgb(match x {
            2 => [0, 32000, 0],
            _ => red,
        })
    });
    let out = grade(image.clone(), &g)?;
    assert_eq!(out[(0, 0)].0, red);
    assert_eq!(out[(2, 0)].0, [0, 32000, 0]);
    assert_eq!(out[(3, 0)].0, [48384, 16384, 16384]);
    g["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":2,"inputs":[1],"params":{"exposure":-1}}));
    g["output"] = json!(2);
    g["inspect"] = json!(1);
    let mask = grade(image.clone(), &g)?;
    assert_eq!(mask[(1, 0)].0, [0; 3]);
    assert_eq!(mask[(2, 0)].0, [0; 3]);
    assert_eq!(mask[(3, 0)].0, [65535; 3]);
    g["nodes"][0]["params"]["qualifier"]["invert"] = json!(true);
    let mask = grade(image, &g)?;
    assert_eq!(mask[(2, 0)].0, [65535; 3]);
    assert_eq!(mask[(3, 0)].0, [0; 3]);
    Ok(())
}

#[test]
fn window_rotation_and_feather_are_normalized() -> Result<()> {
    let mut g = graph(
        json!({"window":{"enabled":true,"shape":"rectangle","rx":0.2,"ry":0.5,"soft":0.4,"angle":90}}),
    );
    g["inspect"] = json!(1);
    let mask = grade(Rgb16Image::new(5, 5), &g)?;
    assert_eq!(mask[(2, 2)].0, [65535; 3]);
    assert_eq!(mask[(2, 0)].0, [0; 3]);
    assert!(mask[(0, 2)].0[0].abs_diff(32768) <= 1);
    g["nodes"][0]["params"]["window"]["shape"] = json!("circle");
    g["nodes"][0]["params"]["window"]["invert"] = json!(true);
    let mask = grade(Rgb16Image::new(5, 5), &g)?;
    assert_eq!(mask[(2, 2)].0, [0; 3]);
    assert_eq!(mask[(0, 0)].0, [65535; 3]);
    Ok(())
}

#[test]
fn hue_bands_mixer_and_primary_wheels() -> Result<()> {
    let red = [40000, 0, 0];
    assert_eq!(pixel(red, &graph(json!({"hue":120})))?, [0, 40000, 0]);
    assert_eq!(
        pixel(red, &graph(json!({"hueHue":[100,0,0,0,0,0]})))?,
        [40000, 40000, 0]
    );
    assert_eq!(
        pixel(red, &graph(json!({"hueSat":[-100,0,0,0,0,0]})))?,
        [8504; 3]
    );
    assert_eq!(
        pixel(red, &graph(json!({"hueLum":[50,0,0,0,0,0]})))?,
        [50000, 10000, 10000]
    );
    assert_eq!(
        pixel(red, &graph(json!({"rgbMix":[0,1,0,0,0,1,1,0,0]})))?,
        [0, 0, 40000]
    );
    assert_eq!(
        pixel([0; 3], &graph(json!({"lift":[0.25,0,0,0]})))?,
        [16384, 0, 0]
    );
    assert_eq!(
        pixel([16000; 3], &graph(json!({"gain":[0,0,0,0.25]})))?,
        [20000; 3]
    );
    assert_eq!(
        pixel([16384; 3], &graph(json!({"gamma":[0,0,0,1]})))?,
        [32768; 3]
    );
    Ok(())
}

#[test]
fn lut_trilinear_red_axis_fastest_and_curve_shape_preserved() -> Result<()> {
    let mut data = vec![];
    for b in [0, 1] {
        for g in [0, 1] {
            for r in [0, 1] {
                data.extend([g, b, r]);
            }
        }
    }
    let cube = graph(json!({"lut":{"size":2,"data":data}}));
    assert_eq!(pixel([10000, 22222, 65535], &cube)?, [22222, 65535, 10000]);
    let arc = graph(json!({"curve":[[0,0],[0.5,1],[1,0]],"greenCurve":[[0,1],[1,0]]}));
    assert_eq!(pixel([16384, 32768, 65535], &arc)?, [49152, 0, 0]);
    Ok(())
}

#[test]
fn rejects_cycles_dangling_refs_malformed_luts_and_overflow() {
    let too_many = (1..=33)
        .map(|i| json!({"id":i,"inputs":[0]}))
        .collect::<Vec<_>>();
    for bad in [
        json!({"output":0,"nodes":[{"id":1,"inputs":[2],"enabled":false},{"id":2,"inputs":[1]}]}),
        json!({"output":1,"nodes":[{"id":1,"inputs":[2]}]}),
        json!({"output":1,"nodes":[{"id":1,"inputs":[0]},{"id":1,"inputs":[0]}]}),
        json!({"output":1,"nodes":[{"id":1,"type":"layer","inputs":[0]}]}),
        json!({"output":1,"nodes":[{"id":1,"inputs":[]}]}),
        json!({"output":1,"nodes":too_many}),
        graph(json!({"lut":{"size":17,"data":[0,1]}})),
        graph(json!({"curve":[[0,0],["?",1]]})),
    ] {
        assert!(validate_grade_graph(&bad).is_err(), "accepted {bad}");
        assert!(pixel([0; 3], &bad).is_err());
    }
}
