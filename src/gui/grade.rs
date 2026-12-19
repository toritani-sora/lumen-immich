//! The colour page (node grading) of the GPUI editor. The stored `gradeGraph`
//! is the same JSON the browser edits; parameter keys,
//! ranges and defaults follow `static/grade-tools.js`.
//!
//! Sliders here use keys of the form `grade.<param>` (a number),
//! `grade.<param>.<index>` (one element of an array) and
//! `grade.<param>.<field>` (one field of an object), on the selected node.
use super::develop::spec;
use super::tools::icon;
use super::{ACCENT, DIM, Lumen, TEXT, button};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px, rgb};
use serde_json::{Value as V, json};

const MAX_NODES: usize = 32;
const TABS: [&str; 6] = [
    "プライマリー",
    "カーブ",
    "色相カーブ",
    "RGB ミキサー",
    "クオリファイアー",
    "ウィンドウ",
];
const WHEELS: [(&str, &str); 4] = [
    ("lift", "リフト"),
    ("gamma", "ガンマ"),
    ("gain", "ゲイン"),
    ("offset", "オフセット"),
];
const HUES: [(&str, &str); 3] = [
    ("hueHue", "色相 vs 色相"),
    ("hueSat", "色相 vs 彩度"),
    ("hueLum", "色相 vs 輝度"),
];
const SECTORS: [&str; 6] = ["赤", "黄", "緑", "シアン", "青", "マゼンタ"];
const ZERO4: [f64; 4] = [0.; 4];
const ZERO6: [f64; 6] = [0.; 6];
const MIX: [f64; 9] = [1., 0., 0., 0., 1., 0., 0., 0., 1.];

fn default_graph() -> V {
    json!({"nodes": [{"id": 1, "type": "corrector", "inputs": [0], "enabled": true, "mix": 1, "params": {}}], "output": 1})
}

fn qualifier_def() -> V {
    json!({"enabled": false, "hue": 0, "width": 30, "sMin": 0, "sMax": 1,
        "lMin": 0, "lMax": 1, "soft": 0.15, "invert": false})
}

fn window_def() -> V {
    json!({"enabled": false, "shape": "circle", "x": 0.5, "y": 0.5, "rx": 0.3,
        "ry": 0.3, "angle": 0, "soft": 0.15, "invert": false})
}

fn object_def(param: &str) -> Option<V> {
    match param {
        "qualifier" => Some(qualifier_def()),
        "window" => Some(window_def()),
        _ => None,
    }
}

fn array_base(param: &str) -> Option<&'static [f64]> {
    match param {
        "lift" | "gamma" | "gain" | "offset" => Some(&ZERO4),
        "hueHue" | "hueSat" | "hueLum" => Some(&ZERO6),
        "rgbMix" => Some(&MIX),
        _ => None,
    }
}

/// Shown value = stored × mul + offset.
fn scale(param: &str, sub: Option<&str>) -> (f64, f64) {
    match (param, sub) {
        ("contrast", _) => (0.01, 1.),
        ("gain", Some(_)) => (1., 1.),
        ("offset", Some(_)) => (100., 25.),
        ("saturation", _) => (0.5, 50.),
        ("qualifier", Some("sMin" | "sMax" | "lMin" | "lMax" | "soft")) => (100., 0.),
        ("window", Some("x" | "y" | "rx" | "ry" | "soft")) => (100., 0.),
        _ => (1., 0.),
    }
}

/// `grade.<param>[.<sub>]` → (param, sub).
pub(super) fn parse_grade_key(key: &str) -> Option<(&str, Option<&str>)> {
    let rest = key.strip_prefix("grade.")?;
    Some(match rest.split_once('.') {
        Some((p, s)) => (p, Some(s)),
        None => (rest, None),
    })
}

/// Removes a node, joins the next one to its inputs and keeps the output valid.
fn delete_node(g: &mut V, at: usize) {
    let removed = g["nodes"][at].clone();
    let id = removed["id"].clone();
    let inputs = removed["inputs"].as_array().cloned().unwrap_or_default();
    let head = inputs.first().cloned().unwrap_or(json!(0));
    g["nodes"].as_array_mut().unwrap().remove(at);
    for n in g["nodes"].as_array_mut().unwrap() {
        if let Some(list) = n["inputs"].as_array_mut() {
            for x in list.iter_mut() {
                if *x == id {
                    *x = head.clone();
                }
            }
        }
    }
    if g["output"] == id {
        g["output"] = if head == json!(0) {
            g["nodes"]
                .as_array()
                .and_then(|a| a.last())
                .map_or(json!(0), |n| n["id"].clone())
        } else {
            head
        };
    }
}

fn next_node_id(g: &V) -> u64 {
    g["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["id"].as_u64())
        .max()
        .unwrap_or(0)
        + 1
}

impl Lumen {
    pub(super) fn graph(&self) -> V {
        self.photo
            .as_ref()
            .map(|p| p.edits["gradeGraph"].clone())
            .filter(|g| g["nodes"].as_array().is_some_and(|n| !n.is_empty()))
            .unwrap_or_else(default_graph)
    }

    /// Edits the graph in place. It is stored only when it differs from the
    /// empty single node, so an untouched photo stays untouched.
    pub(super) fn graph_edit(&mut self, f: impl FnOnce(&mut V)) {
        let mut g = self.graph();
        f(&mut g);
        let blank = g == default_graph();
        if let Some(p) = &mut self.photo {
            if !p.edits.is_object() {
                p.edits = json!({});
            }
            let e = p.edits.as_object_mut().unwrap();
            if blank {
                e.remove("gradeGraph");
            } else {
                e.insert("gradeGraph".into(), g);
            }
        }
    }

    pub(super) fn node_index(&self, g: &V) -> usize {
        self.grade_node.min(
            g["nodes"]
                .as_array()
                .map_or(0, |n| n.len())
                .saturating_sub(1),
        )
    }

    pub(super) fn grade_param(&self, key: &str) -> V {
        let g = self.graph();
        g["nodes"][self.node_index(&g)]["params"][key].clone()
    }

    pub(super) fn grade_param_set(&mut self, key: &str, value: Option<V>) {
        let key = key.to_owned();
        let i = self.node_index(&self.graph());
        self.graph_edit(|g| {
            let params = &mut g["nodes"][i]["params"];
            if !params.is_object() {
                *params = json!({});
            }
            let m = params.as_object_mut().unwrap();
            match value {
                Some(v) => {
                    m.insert(key, v);
                }
                None => {
                    m.remove(&key);
                }
            }
        });
    }

    /// The value a grade slider shows.
    pub(super) fn grade_value(&self, key: &str) -> f32 {
        let Some((param, sub)) = parse_grade_key(key) else {
            return 0.;
        };
        if param == "@mix" {
            return self.node_mix();
        }
        let p = self.grade_param(param);
        let stored = if let Some(base) = array_base(param) {
            let i: usize = sub.and_then(|s| s.parse().ok()).unwrap_or(0);
            p[i].as_f64().unwrap_or(base.get(i).copied().unwrap_or(0.))
        } else if let Some(def) = object_def(param) {
            let sub = sub.unwrap_or("");
            p[sub].as_f64().or(def[sub].as_f64()).unwrap_or(0.)
        } else {
            p.as_f64()
                .unwrap_or(if param == "pivot" { 0.435 } else { 0. })
        };
        let (mul, offset) = scale(param, sub);
        (stored * mul + offset) as f32
    }

    /// Stores a value shown on a grade slider; defaults are left out.
    pub(super) fn grade_put(&mut self, key: &str, shown: f64) {
        let Some((param, sub)) = parse_grade_key(key) else {
            return;
        };
        if param == "@mix" {
            self.set_node_mix(shown);
            return;
        }
        let (mul, offset) = scale(param, sub);
        let v = ((shown - offset) / mul * 1e6).round() / 1e6;
        if let Some(base) = array_base(param) {
            let i: usize = sub.and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut a: Vec<f64> = self
                .grade_param(param)
                .as_array()
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.)).collect())
                .filter(|a: &Vec<f64>| a.len() == base.len())
                .unwrap_or_else(|| base.to_vec());
            if i < a.len() {
                a[i] = v;
            }
            self.grade_param_set(param, (a != base).then(|| json!(a)));
        } else if let Some(def) = object_def(param) {
            self.group_put(param, sub.unwrap_or(""), json!(v), &def);
        } else {
            let def = if param == "pivot" { 0.435 } else { 0. };
            self.grade_param_set(param, ((v - def).abs() > 1e-9).then(|| json!(v)));
        }
    }

    /// Writes one field of an object parameter, dropping it when every field is default.
    fn group_put(&mut self, key: &str, sub: &str, v: V, def: &V) {
        let mut o = self.grade_param(key);
        if !o.is_object() {
            o = def.clone();
        }
        o[sub] = v;
        self.grade_param_set(key, (o != *def).then_some(o));
    }

    pub(super) fn grade_change(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self),
    ) {
        self.begin();
        f(self);
        self.sync_sliders(window, cx);
        self.commit(name);
        cx.notify();
    }

    fn reset_keys(
        &mut self,
        keys: &'static [&'static str],
        name: &'static str,
        id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(format!("grade-reset-{id}"), "リセット", false)
            .on_click(cx.listener(move |v, _, window, cx| {
                v.grade_change(name, window, cx, |v| {
                    for k in keys {
                        v.grade_param_set(k, None);
                    }
                });
            }))
            .into_any_element()
    }

    fn heading(&self, text: &'static str) -> AnyElement {
        div()
            .mt_2()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(TEXT))
            .child(text)
            .into_any_element()
    }

    fn tabs(
        &self,
        id: &'static str,
        names: &[&'static str],
        current: usize,
        cx: &mut Context<Self>,
        set: fn(&mut Lumen, usize),
    ) -> AnyElement {
        let mut row = div().flex().flex_row().flex_wrap().gap_1().py_1();
        for (i, n) in names.iter().enumerate() {
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-{i}")))
                    .px_2()
                    .py(px(3.))
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(rgb(if i == current { TEXT } else { DIM }))
                    .when(i == current, |d| d.bg(rgb(0x34343a)))
                    .hover(|s| s.text_color(rgb(TEXT)))
                    .child(*n)
                    .on_click(cx.listener(move |v, _, window, cx| {
                        set(v, i);
                        v.sync_sliders(window, cx);
                        cx.notify();
                    })),
            );
        }
        row.into_any_element()
    }

    fn grade_flag(
        &mut self,
        key: &'static str,
        sub: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.grade_param(key)[sub] == true;
        div()
            .id(SharedString::from(format!("grade-flag-{key}-{sub}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .child(
                div()
                    .size(px(14.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(if on { ACCENT } else { DIM }))
                    .when(on, |d| d.bg(rgb(ACCENT)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .when(on, |d| d.child("✓")),
            )
            .child(name)
            .on_click(cx.listener(move |v, _, window, cx| {
                let def = object_def(key).unwrap_or_default();
                v.grade_change(name, window, cx, |v| {
                    v.group_put(key, sub, json!(!on), &def)
                });
            }))
            .into_any_element()
    }

    fn icon_button(
        &self,
        id: &'static str,
        glyph: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        f: fn(&mut Lumen, &mut Window, &mut Context<Lumen>),
    ) -> AnyElement {
        div()
            .id(id)
            .size(px(28.))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x2a2a2e))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x36363b)))
                    .on_click(cx.listener(move |v, _, window, cx| f(v, window, cx)))
            })
            .child(icon(glyph, 15.).text_color(rgb(if enabled { TEXT } else { 0x5a5a5e })))
            .into_any_element()
    }

    fn add_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let g = self.graph();
        let nodes = g["nodes"].as_array().cloned().unwrap_or_default();
        let sel = self.node_index(&g);
        let id = next_node_id(&g);
        let head = nodes[sel]["id"].clone();
        self.grade_change("ノードを追加", window, cx, |v| {
            v.graph_edit(|g| {
                let was_output = g["output"] == g["nodes"][sel]["id"];
                g["nodes"].as_array_mut().unwrap().push(json!({"id": id,
                    "type": "corrector", "inputs": [head], "enabled": true,
                    "mix": 1, "name": "", "params": {}}));
                // The new node continues the chain when the selection was the output.
                if was_output {
                    g["output"] = json!(id);
                }
            });
            v.grade_node = nodes.len();
        });
    }

    fn copy_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let g = self.graph();
        let len = g["nodes"].as_array().map_or(0, Vec::len);
        let sel = self.node_index(&g);
        let id = next_node_id(&g);
        self.grade_change("ノードの複製", window, cx, |v| {
            v.graph_edit(|g| {
                let mut n = g["nodes"][sel].clone();
                n["id"] = json!(id);
                n["inputs"] = json!([g["nodes"][sel]["id"].clone()]);
                g["nodes"].as_array_mut().unwrap().push(n);
            });
            v.grade_node = len;
        });
    }

    fn clear_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.node_index(&self.graph());
        self.grade_change("ノードの初期化", window, cx, |v| {
            v.graph_edit(|g| {
                g["nodes"][sel]["params"] = json!({});
                g["nodes"][sel]["enabled"] = json!(true);
            });
        });
    }

    fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.node_index(&self.graph());
        self.grade_change("ノードの削除", window, cx, |v| {
            v.graph_edit(|g| delete_node(g, sel));
            v.grade_node = sel.saturating_sub(1);
        });
    }

    pub(super) fn grade_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let g = self.graph();
        let nodes = g["nodes"].as_array().cloned().unwrap_or_default();
        let sel = self.node_index(&g);
        let serial_only = nodes.iter().all(|n| n["type"] == "corrector");
        let mut rows = vec![
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("ノード"),
                )
                .child(self.icon_button(
                    "node-add",
                    "plus",
                    nodes.len() < MAX_NODES,
                    cx,
                    Self::add_node,
                ))
                .child(self.icon_button(
                    "node-copy",
                    "copy",
                    nodes.len() < MAX_NODES,
                    cx,
                    Self::copy_node,
                ))
                .child(self.icon_button("node-clear", "rotate-ccw", true, cx, Self::clear_node))
                .child(self.icon_button(
                    "node-del",
                    "trash-2",
                    nodes.len() > 1,
                    cx,
                    Self::delete_selected,
                ))
                .into_any_element(),
        ];
        for (i, n) in nodes.iter().enumerate() {
            let on = n["enabled"] != false;
            let marked = n["params"].as_object().is_some_and(|m| !m.is_empty());
            let name = n["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    match n["type"].as_str() {
                        Some("parallel") => "パラレルミキサー",
                        Some("layer") => "レイヤーミキサー",
                        _ => "カラー補正",
                    }
                    .into()
                });
            let label = format!("{:02}  {name}{}", i + 1, if marked { "  ●" } else { "" });
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        button(format!("node-{i}"), label, i == sel)
                            .flex_1()
                            .when(!on, |d| d.text_color(rgb(0x6e6e6e)))
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.grade_node = i;
                                v.sync_sliders(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("node-eye-{i}")))
                            .px_1()
                            .cursor_pointer()
                            .child(
                                icon(if on { "eye" } else { "eye-off" }, 15.).text_color(rgb(DIM)),
                            )
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.grade_change("ノードの有効化", window, cx, |v| {
                                    v.graph_edit(|g| g["nodes"][i]["enabled"] = json!(!on));
                                });
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !serial_only {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child("パラレル/レイヤーミキサーはブラウザ版で編集できます。")
                    .into_any_element(),
            );
        }
        rows.extend(self.grade_view_rows(cx));
        rows.push(
            div()
                .h(px(1.))
                .my_2()
                .bg(rgb(super::LINE))
                .into_any_element(),
        );
        if nodes[sel]["type"] != "corrector" {
            rows.push(
                div()
                    .text_sm()
                    .text_color(rgb(DIM))
                    .child("ミキサーノードに補正はありません。")
                    .into_any_element(),
            );
            return rows;
        }
        rows.push(self.tabs("grade-tab", &TABS, self.grade_tab, cx, |v, i| {
            v.grade_tab = i
        }));
        match self.grade_tab {
            0 => self.primaries(&mut rows, cx),
            1 => self.grade_curves(&mut rows, cx),
            2 => self.hue_curves(&mut rows, cx),
            3 => self.rgb_mixer(&mut rows, cx),
            4 => self.qualifier(&mut rows, cx),
            _ => self.window_tab(&mut rows, cx),
        }
        rows.extend(self.grade_library_rows(cx));
        rows
    }

    fn primaries(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let general = [
            spec("grade.temp", "色温度", -100., 100., 0.1, 0.),
            spec("grade.tint", "ティント", -100., 100., 0.1, 0.),
            spec("grade.contrast", "コントラスト", 0., 2., 0.01, 1.),
            spec("grade.pivot", "ピボット", 0., 1., 0.001, 0.435),
            spec("grade.exposure", "露光量", -5., 5., 0.01, 0.),
        ];
        for s in general {
            rows.push(self.slider(s, cx));
        }
        for (k, name) in WHEELS {
            let (min, max, def) = match k {
                "gain" => (0., 2., 1.),
                "offset" => (-75., 125., 25.),
                _ => (-1., 1., 0.),
            };
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().child(self.heading(name)))
                    .child(
                        div()
                            .id(SharedString::from(format!("wheel-reset-{k}")))
                            .mt_2()
                            .px_1()
                            .cursor_pointer()
                            .text_color(rgb(DIM))
                            .hover(|s| s.text_color(rgb(TEXT)))
                            .child("↺")
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.grade_change(name, window, cx, |v| v.grade_param_set(k, None));
                            })),
                    )
                    .into_any_element(),
            );
            for (i, label) in [(3usize, "マスター"), (0, "R"), (1, "G"), (2, "B")] {
                let step = if k == "offset" { 0.1 } else { 0.01 };
                rows.push(self.slider(
                    spec(format!("grade.{k}.{i}"), label, min, max, step, def),
                    cx,
                ));
            }
        }
        rows.push(self.heading("その他"));
        let more = [
            spec("grade.vibrance", "カラーブースト", -100., 100., 0.1, 0.),
            spec("grade.shadows", "シャドウ", -100., 100., 0.1, 0.),
            spec("grade.highlights", "ハイライト", -100., 100., 0.1, 0.),
            spec("grade.saturation", "彩度", 0., 100., 0.1, 50.),
            spec("grade.hue", "色相", -180., 180., 0.1, 0.),
        ];
        for s in more {
            rows.push(self.slider(s, cx));
        }
    }

    fn grade_curves(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        rows.extend(self.curve_view(cx));
    }

    fn hue_curves(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let names: Vec<&'static str> = HUES.iter().map(|h| h.1).collect();
        rows.push(self.tabs("grade-hue", &names, self.grade_hue, cx, |v, i| {
            v.grade_hue = i
        }));
        let (key, _) = HUES[self.grade_hue.min(2)];
        for (i, n) in SECTORS.iter().enumerate() {
            rows.push(self.slider(
                spec(format!("grade.{key}.{i}"), n, -100., 100., 0.1, 0.),
                cx,
            ));
        }
        const KEYS: [&[&str]; 3] = [&["hueHue"], &["hueSat"], &["hueLum"]];
        rows.push(self.reset_keys(KEYS[self.grade_hue.min(2)], "色相カーブ", "hue", cx));
    }

    fn rgb_mixer(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        for (row, out) in ["レッド出力", "グリーン出力", "ブルー出力"]
            .iter()
            .enumerate()
        {
            rows.push(self.heading(out));
            for (col, src) in ["R", "G", "B"].iter().enumerate() {
                let i = row * 3 + col;
                rows.push(self.slider(
                    spec(
                        format!("grade.rgbMix.{i}"),
                        src,
                        -2.,
                        2.,
                        0.01,
                        MIX[i] as f32,
                    ),
                    cx,
                ));
            }
        }
        rows.push(self.reset_keys(&["rgbMix"], "RGB ミキサー", "mix", cx));
    }

    fn qualifier(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_4()
                .child(self.grade_flag("qualifier", "enabled", "有効", cx))
                .child(self.grade_flag("qualifier", "invert", "反転", cx))
                .into_any_element(),
        );
        let list = [
            spec("grade.qualifier.hue", "色相", 0., 360., 0.1, 0.),
            spec("grade.qualifier.width", "幅 ±°", 0., 180., 0.1, 30.),
            spec("grade.qualifier.sMin", "彩度 下限", 0., 100., 0.1, 0.),
            spec("grade.qualifier.sMax", "彩度 上限", 0., 100., 0.1, 100.),
            spec("grade.qualifier.lMin", "輝度 下限", 0., 100., 0.1, 0.),
            spec("grade.qualifier.lMax", "輝度 上限", 0., 100., 0.1, 100.),
            spec("grade.qualifier.soft", "ソフトネス", 0., 100., 0.1, 15.),
        ];
        for s in list {
            rows.push(self.slider(s, cx));
        }
        rows.push(self.reset_keys(&["qualifier"], "クオリファイアー", "qual", cx));
    }

    fn window_tab(&mut self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_4()
                .child(self.grade_flag("window", "enabled", "有効", cx))
                .child(self.grade_flag("window", "invert", "反転", cx))
                .into_any_element(),
        );
        let shape = self.grade_param("window")["shape"]
            .as_str()
            .unwrap_or("circle")
            .to_owned();
        let mut shapes = div().flex().flex_row().gap_1().py_1();
        for (k, n) in [("circle", "円"), ("rect", "長方形")] {
            let on = shape == k;
            shapes = shapes.child(
                button(format!("win-shape-{k}"), n, on).on_click(cx.listener(
                    move |v, _, window, cx| {
                        if !on {
                            v.grade_change("ウィンドウの形", window, cx, |v| {
                                v.group_put("window", "shape", json!(k), &window_def())
                            });
                        }
                    },
                )),
            );
        }
        rows.push(shapes.into_any_element());
        let list = [
            spec("grade.window.x", "中心 X", 0., 100., 0.1, 50.),
            spec("grade.window.y", "中心 Y", 0., 100., 0.1, 50.),
            spec("grade.window.rx", "半径 X", 1., 150., 0.1, 30.),
            spec("grade.window.ry", "半径 Y", 1., 150., 0.1, 30.),
            spec("grade.window.angle", "回転 °", -180., 180., 0.1, 0.),
            spec("grade.window.soft", "ソフトネス", 0., 100., 0.1, 15.),
        ];
        for s in list {
            rows.push(self.slider(s, cx));
        }
        rows.push(self.reset_keys(&["window"], "ウィンドウ", "win", cx));
    }
}
