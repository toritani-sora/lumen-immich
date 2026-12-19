//! Colour page tools from the browser: all nodes off and the key view (both
//! only change the preview), key output per node, 3D LUTs on a node, and the
//! gallery of stills that keep a node tree to apply to other photos.

use super::develop::spec;
use super::tools::icon;
use super::{DIM, Lumen, TEXT, Want, button};
use gpui::{
    AnyElement, Context, ObjectFit, PathPromptOptions, RenderImage, SharedString, Window, div, img,
    prelude::*, px, rgb,
};
use serde_json::{Value as V, json};
use std::sync::Arc;

const MAX_STILLS: usize = 16;
const MAX_LUT_BYTES: u64 = 8_100_000;

pub(super) struct Still {
    name: String,
    image: Arc<RenderImage>,
    graph: V,
}

/// A standard 0-1 range .cube file as `{name, size, data}`, resampled to at
/// most 17 points a side like the browser does.
pub(super) fn parse_cube(text: &str, file: &str) -> Result<V, String> {
    let bad = || "標準範囲の 3D LUT（.cube）を選んでください。".to_owned();
    let mut n = 0usize;
    let mut title = String::new();
    let mut values: Vec<f64> = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[0] {
            "TITLE" => {
                title = line[5..]
                    .trim()
                    .trim_matches('"')
                    .chars()
                    .take(100)
                    .collect();
                continue;
            }
            "LUT_3D_SIZE" => {
                let size: usize = words.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
                if n != 0 || !(2..=65).contains(&size) {
                    return Err(bad());
                }
                n = size;
                continue;
            }
            "LUT_3D_INPUT_RANGE"
                if words.get(1).and_then(|s| s.parse::<f64>().ok()) == Some(0.)
                    && words.get(2).and_then(|s| s.parse::<f64>().ok()) == Some(1.) =>
            {
                continue;
            }
            k @ ("DOMAIN_MIN" | "DOMAIN_MAX") => {
                let want = if k == "DOMAIN_MIN" { 0. } else { 1. };
                if words.len() != 4
                    || words[1..]
                        .iter()
                        .any(|x| x.parse::<f64>().ok() != Some(want))
                {
                    return Err(bad());
                }
                continue;
            }
            _ => {}
        }
        if words.len() != 3 || n == 0 || values.len() >= n * n * n * 3 {
            return Err(bad());
        }
        for w in words {
            match w.parse::<f64>() {
                Ok(v) if v.is_finite() && v.abs() <= 16. => values.push(v),
                _ => return Err(bad()),
            }
        }
    }
    if n == 0 || values.len() != n * n * n * 3 {
        return Err(bad());
    }
    let size = n.min(17);
    let mut data = Vec::with_capacity(size * size * size * 3);
    // Resample, keeping .cube's red-fastest order.
    for i in 0..size * size * size {
        let pos = |k: u32| ((i / size.pow(k)) % size) as f64 * (n - 1) as f64 / (size - 1) as f64;
        let (r, g, b) = (pos(0), pos(1), pos(2));
        let (ri, gi, bi) = (
            (r as usize).min(n - 2),
            (g as usize).min(n - 2),
            (b as usize).min(n - 2),
        );
        for c in 0..3 {
            let mut val = 0.;
            for z in 0..2 {
                for y in 0..2 {
                    for x in 0..2 {
                        let j = (ri + x + n * (gi + y + n * (bi + z))) * 3 + c;
                        let wx = if x == 1 {
                            r - ri as f64
                        } else {
                            1. - r + ri as f64
                        };
                        let wy = if y == 1 {
                            g - gi as f64
                        } else {
                            1. - g + gi as f64
                        };
                        let wz = if z == 1 {
                            b - bi as f64
                        } else {
                            1. - b + bi as f64
                        };
                        val += values[j] * wx * wy * wz;
                    }
                }
            }
            data.push((val * 1e6).round() / 1e6);
        }
    }
    let name = if title.is_empty() {
        if file.is_empty() {
            "3D LUT".to_owned()
        } else {
            file.to_owned()
        }
    } else {
        title
    };
    Ok(json!({"name": name, "size": size, "data": data}))
}

impl Lumen {
    /// Preview-only changes of the colour page, applied to a render request.
    pub(super) fn grade_preview(&self, edits: &mut V) -> bool {
        if self.tool != super::tools::Tool::Grade || !(self.grade_bypass || self.grade_matte) {
            return false;
        }
        let mut g = self.graph();
        if self.grade_bypass {
            g["bypass"] = json!(true);
        } else {
            let i = self.node_index(&g);
            g["inspect"] = g["nodes"][i]["id"].clone();
        }
        edits["gradeGraph"] = g;
        true
    }

    pub(super) fn toggle_grade_view(&mut self, matte: bool) {
        if matte {
            self.grade_matte = !self.grade_matte;
            self.grade_bypass = false;
        } else {
            self.grade_bypass = !self.grade_bypass;
            self.grade_matte = false;
        }
        self.send_render(Want::Exact);
    }

    /// The view toggles and the key output of the selected node.
    pub(super) fn grade_view_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chip = |id: &'static str, name: &'static str, on: bool| {
            button(id, name, on).text_xs().py(px(2.)).px_2()
        };
        let mode = if self.grade_matte {
            "キー表示"
        } else if self.grade_bypass {
            "全ノード オフ"
        } else {
            ""
        };
        vec![
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(
                    chip(
                        "grade-bypass",
                        "全ノード オフ（Shift+D）",
                        self.grade_bypass,
                    )
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.toggle_grade_view(false);
                        cx.notify();
                    })),
                )
                .child(
                    chip("grade-matte", "キー表示（Shift+H）", self.grade_matte).on_click(
                        cx.listener(|v, _, _, cx| {
                            v.toggle_grade_view(true);
                            cx.notify();
                        }),
                    ),
                )
                .child(div().text_xs().text_color(rgb(DIM())).child(mode))
                .into_any_element(),
            self.slider(spec("grade.@mix", "キー出力", 0., 100., 1., 100.), cx),
        ]
    }

    pub(super) fn node_mix(&self) -> f32 {
        let g = self.graph();
        (g["nodes"][self.node_index(&g)]["mix"]
            .as_f64()
            .unwrap_or(1.)
            * 100.) as f32
    }

    pub(super) fn set_node_mix(&mut self, shown: f64) {
        let i = self.node_index(&self.graph());
        let v = (shown / 100. * 1e4).round() / 1e4;
        self.graph_edit(|g| g["nodes"][i]["mix"] = json!(v));
    }

    // ----- 3D LUT --------------------------------------------------------

    fn load_lut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("3D LUT を読み込む".into()),
        });
        let node = self.node_index(&self.graph());
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |v, window, cx| v.apply_lut(node, path, window, cx));
            }
        })
        .detach();
    }

    pub(super) fn apply_lut(
        &mut self,
        node: usize,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| {
            let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
            if size > MAX_LUT_BYTES {
                return Err("8.1 MB 以下の .cube ファイルを選んでください。".to_owned());
            }
            let text = std::fs::read_to_string(&path)
                .map_err(|_| "標準範囲の 3D LUT（.cube）を選んでください。".to_owned())?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned();
            parse_cube(&text, &name)
        })();
        match result {
            Ok(lut) => self.grade_change("3D LUT を適用", window, cx, |v| {
                v.graph_edit(|g| {
                    let params = &mut g["nodes"][node]["params"];
                    if !params.is_object() {
                        *params = json!({});
                    }
                    params["lut"] = lut;
                });
            }),
            Err(e) => self.toast(e),
        }
        cx.notify();
    }

    // ----- stills --------------------------------------------------------

    fn grab_still(&mut self) {
        let exact = self.shown_exact && self.shown_seq == self.render_seq;
        let (Some(rgb), Some(p)) = (self.last_rgb.clone(), self.photo.as_ref()) else {
            self.toast("現像結果が表示された状態で保存してください。");
            return;
        };
        if !exact || self.grade_bypass || self.grade_matte || self.show_before {
            self.toast("現像結果が表示された状態で保存してください。");
            return;
        }
        let h = (rgb.height() as u64 * 240 / rgb.width().max(1) as u64).max(1) as u32;
        let small = image::imageops::thumbnail(rgb.as_ref(), 240, h);
        let still = Still {
            name: super::text(&p.v, "name"),
            image: super::render::bgra(&small),
            graph: self.graph(),
        };
        self.stills.insert(0, still);
        self.stills.truncate(MAX_STILLS);
    }

    fn apply_still(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(graph) = self.stills.get(i).map(|s| s.graph.clone()) else {
            return;
        };
        self.grade_bypass = false;
        self.grade_matte = false;
        self.grade_node = 0;
        self.grade_change("スチルからノードを適用", window, cx, |v| {
            v.graph_edit(|g| *g = graph);
        });
    }

    /// LUT and gallery sections at the end of the colour panel.
    pub(super) fn grade_library_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let g = self.graph();
        let lut = g["nodes"][self.node_index(&g)]["params"]["lut"].clone();
        let heading = |t: &'static str| {
            div()
                .mt_3()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t)
        };
        let mut rows = vec![
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(heading("3D LUT").flex_1())
                .child(
                    button("lut-load", "読み込む", false)
                        .text_xs()
                        .on_click(cx.listener(|v, _, window, cx| v.load_lut(window, cx))),
                )
                .into_any_element(),
        ];
        if lut.is_object() {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(format!(
                        "{} · {}³",
                        lut["name"].as_str().unwrap_or("LUT"),
                        lut["size"]
                    )))
                    .child(button("lut-clear", "LUT を解除", false).text_xs().on_click(
                        cx.listener(|v, _, window, cx| {
                            let i = v.node_index(&v.graph());
                            v.grade_change("LUT を解除", window, cx, |v| {
                                v.graph_edit(|g| {
                                    if let Some(p) = g["nodes"][i]["params"].as_object_mut() {
                                        p.remove("lut");
                                    }
                                });
                            });
                        }),
                    ))
                    .into_any_element(),
            );
        } else {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("選択したノードに .cube ファイルを適用します。標準の 0 ～ 1 範囲、2 ～ 65 格子に対応し、18 格子以上は 17 格子に補間します。強さはキー出力で調整できます。")
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(heading("ギャラリー").flex_1())
                .child(
                    button("still-save", "スチルを保存", false)
                        .text_xs()
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.grab_still();
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        if self.stills.is_empty() {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("スチルは現在のノードを保存し、ほかの写真に適用できます。アプリを閉じると消えます。")
                    .into_any_element(),
            );
        }
        let mut grid = div().flex().flex_row().flex_wrap().gap_2();
        for (i, s) in self.stills.iter().enumerate() {
            grid = grid.child(
                div()
                    .w(px(132.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("still-{i}")))
                            .h(px(80.))
                            .rounded_md()
                            .bg(rgb(0x141416))
                            .cursor_pointer()
                            .child(
                                img(s.image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            )
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.apply_still(i, window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(TEXT()))
                                    .child(s.name.clone()),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("still-del-{i}")))
                                    .cursor_pointer()
                                    .child(icon("x", 13.).text_color(rgb(DIM())))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if i < v.stills.len() {
                                            let s = v.stills.remove(i);
                                            cx.drop_image(s.image, None);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        rows.push(grid.into_any_element());
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::parse_cube;

    #[test]
    fn cube_files_parse_and_resample() {
        // A 2-point identity LUT, red fastest.
        let mut text = String::from("TITLE \"Ident\"\nLUT_3D_SIZE 2\n# comment\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    text += &format!("{r} {g} {b}\n");
                }
            }
        }
        let v = parse_cube(&text, "x.cube").unwrap();
        assert_eq!(v["name"], "Ident");
        assert_eq!(v["size"], 2);
        let d: Vec<f64> = v["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect();
        assert_eq!(&d[..6], &[0., 0., 0., 1., 0., 0.]);
        assert_eq!(&d[21..], &[1., 1., 1.]);
        // Too few rows, or a value out of range, is refused.
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n", "").is_err());
        assert!(parse_cube(&text.replace("1 1 1", "99 1 1"), "").is_err());
        // Large grids come down to 17 points.
        let mut big = String::from("LUT_3D_SIZE 33\n");
        for i in 0..33usize.pow(3) {
            let r = (i % 33) as f64 / 32.;
            big += &format!("{r} 0 0\n");
        }
        let v = parse_cube(&big, "").unwrap();
        assert_eq!(v["size"], 17);
        assert_eq!(v["data"].as_array().unwrap().len(), 17 * 17 * 17 * 3);
        assert!((v["data"][3].as_f64().unwrap() - 1. / 16.).abs() < 1e-6);
    }
}
