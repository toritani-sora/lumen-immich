use anyhow::Result;
use image::Rgb;
use lumen_engine::{Rgb16Image, apply, apply_with_node_thumbs};
use serde_json::json;

#[test]
fn sheet_includes_detached_and_disabled_nodes_in_source_order() -> Result<()> {
    let img = Rgb16Image::from_pixel(320, 200, Rgb([16384; 3]));
    let mut edits = json!({
        "curve":[[0,0],[1,0.5]],
        "gradeGraph":{
            "output":4,
            "nodes":[
                {"id":4,"inputs":[9,2],"type":"parallel"},
                {"id":9,"inputs":[0],"params":{"exposure":1}},
                {"id":7,"inputs":[0],"params":{"exposure":-1}},
                {"id":2,"inputs":[9],"enabled":false,"params":{"exposure":3}},
                {"id":3,"inputs":[7,9],"type":"layer","mix":0.5}
            ]
        }
    });
    let (main, sheet) = apply_with_node_thumbs(img.clone(), &edits, -1, true)?;
    assert_eq!(main, apply(img.clone(), &edits, -1)?);
    let sheet = sheet.expect("nonempty graph");
    assert_eq!(sheet.dimensions(), (128, 80 * 5));
    for (i, level) in [64, 64, 16, 64, 40].into_iter().enumerate() {
        for y in i as u32 * 80..(i as u32 + 1) * 80 {
            for x in 0..128 {
                assert_eq!(sheet[(x, y)].0, [level; 3]);
            }
        }
    }
    edits["gradeGraph"]["inspect"] = json!(7);
    let (matte, tiles) = apply_with_node_thumbs(img.clone(), &edits, -1, true)?;
    assert_eq!(matte[(0, 0)].0, [65535; 3]);
    assert_eq!(tiles.as_ref(), Some(&sheet));
    edits["gradeGraph"]["bypass"] = json!(true);
    let (bypass, tiles) = apply_with_node_thumbs(img.clone(), &edits, -1, true)?;
    assert_eq!(bypass[(0, 0)].0, [8192; 3]);
    assert_eq!(tiles.as_ref(), Some(&sheet));
    assert!(
        apply_with_node_thumbs(img.clone(), &edits, -1, false)?
            .1
            .is_none()
    );
    assert!(
        apply_with_node_thumbs(img.clone(), &json!({}), -1, true)?
            .1
            .is_none()
    );
    assert!(
        apply_with_node_thumbs(
            img,
            &json!({"gradeGraph":{"nodes":[],"output":0}}),
            -1,
            true
        )?
        .1
        .is_none()
    );
    Ok(())
}
