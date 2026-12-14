//! Colour page: the node list and each corrector's parameters. The stored
//! `gradeGraph` is the same JSON the browser edits, so both UIs open the same
//! grade. Parameter keys, ranges and defaults follow `static/grade-tools.js`.
use super::icons;
use super::widgets::{self, SliderSpec};
use super::Lumen;
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value as V, json};

const MAX_NODES: usize = 32;
const TABS: [&str; 6] = ["プライマリー", "カーブ", "色相カーブ", "RGB ミキサー", "クオリファイアー", "ウィンドウ"];
const WHEELS: [(&str, &str); 4] = [
    ("lift", "リフト"),
    ("gamma", "ガンマ"),
    ("gain", "ゲイン"),
    ("offset", "オフセット"),
];
const CHANNELS: [(&str, &str, Color32); 4] = [
    ("curve", "Y", Color32::from_gray(225)),
    ("redCurve", "R", Color32::from_rgb(252, 116, 108)),
    ("greenCurve", "G", Color32::from_rgb(120, 209, 132)),
    ("blueCurve", "B", Color32::from_rgb(104, 167, 255)),
];
const HUES: [(&str, &str); 3] = [
    ("hueHue", "色相 vs 色相"),
    ("hueSat", "色相 vs 彩度"),
    ("hueLum", "色相 vs 輝度"),
];
const SECTORS: [&str; 6] = ["赤", "黄", "緑", "シアン", "青", "マゼンタ"];

/// Display = stored × mul + offset, within [min, max].
#[derive(Clone, Copy)]
struct Scale {
    min: f64,
    max: f64,
    step: f64,
    mul: f64,
    offset: f64,
}

const fn sc(min: f64, max: f64, step: f64) -> Scale {
    Scale {
        min,
        max,
        step,
        mul: 1.,
        offset: 0.,
    }
}

fn default_graph() -> V {
    json!({"nodes": [{"id": 1, "type": "corrector", "inputs": [0], "enabled": true, "mix": 1, "params": {}}], "output": 1})
}

impl Lumen {
    fn graph(&self) -> V {
        self.photo
            .as_ref()
            .map(|p| p.edits["gradeGraph"].clone())
            .filter(|g| g["nodes"].as_array().is_some_and(|n| !n.is_empty()))
            .unwrap_or_else(default_graph)
    }

    /// Edits the graph in place. The graph is stored only when it differs from
    /// the empty single node, so an untouched photo stays untouched.
    fn graph_edit(&mut self, f: impl FnOnce(&mut V)) {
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

    fn node_index(&self, g: &V) -> usize {
        self.grade_node
            .min(g["nodes"].as_array().map_or(0, |n| n.len()).saturating_sub(1))
    }

    fn param(&self, key: &str) -> V {
        let g = self.graph();
        g["nodes"][self.node_index(&g)]["params"][key].clone()
    }

    fn param_set(&mut self, key: &str, value: Option<V>) {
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

    /// One slider on a scalar or on one element of an array parameter.
    fn gslider(&mut self, ui: &mut egui::Ui, key: &str, at: Option<(usize, &[f64])>, name: &str, s: Scale, def: f64) {
        let stored = {
            let p = self.param(key);
            match at {
                Some((i, _)) => p[i].as_f64(),
                None => p.as_f64(),
            }
        };
        let current = stored.unwrap_or(def);
        let mut shown = (current * s.mul + s.offset).clamp(s.min, s.max);
        let before = shown;
        let spec = SliderSpec {
            name,
            min: s.min,
            max: s.max,
            step: s.step,
            def: def * s.mul + s.offset,
            gradient: &[],
        };
        let ch = widgets::slider(ui, &spec, &mut shown);
        if ch.started {
            self.begin();
        }
        if shown != before {
            let v = ((shown - s.offset) / s.mul * 1e6).round() / 1e6;
            match at {
                Some((i, base)) => {
                    let mut a: Vec<f64> = self
                        .param(key)
                        .as_array()
                        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.)).collect())
                        .filter(|a: &Vec<f64>| a.len() == base.len())
                        .unwrap_or_else(|| base.to_vec());
                    a[i] = v;
                    self.param_set(key, (a != base).then(|| json!(a)));
                }
                None => self.param_set(key, (v != def).then(|| json!(v))),
            }
        }
        if ch.moving || (shown != before && !ch.done) {
            self.request_render(true);
        }
        if ch.done {
            self.commit("カラー調整");
        }
    }

    fn reset_keys(&mut self, keys: &[&str], name: &str) {
        self.begin();
        for k in keys {
            self.param_set(k, None);
        }
        self.commit(name);
    }

    fn node_param_count(g: &V, i: usize) -> usize {
        g["nodes"][i]["params"].as_object().map_or(0, |m| m.len())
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

    pub(crate) fn grade_tool(&mut self, ui: &mut egui::Ui) {
        let g = self.graph();
        let nodes = g["nodes"].as_array().cloned().unwrap_or_default();
        let sel = self.node_index(&g);
        let serial_only = nodes.iter().all(|n| n["type"] == "corrector");
        // ----- node list -----
        ui.horizontal(|ui| {
            ui.label(RichText::new("ノード").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(nodes.len() < MAX_NODES, egui::Button::new(icons::PLUS))
                    .on_hover_text("シリアルノードを追加")
                    .clicked()
                {
                    let id = Self::next_node_id(&g);
                    let head = nodes[sel]["id"].clone();
                    let output = g["output"].clone();
                    self.begin();
                    self.graph_edit(|g| {
                        let was_output = output == g["nodes"][sel]["id"];
                        g["nodes"].as_array_mut().unwrap().push(json!({"id": id,
                            "type": "corrector", "inputs": [head], "enabled": true,
                            "mix": 1, "name": "", "params": {}}));
                        // The new node continues the chain when the selection was the output.
                        if was_output {
                            g["output"] = json!(id);
                        }
                    });
                    self.grade_node = nodes.len();
                    self.commit("ノードを追加");
                }
            });
        });
        let mut pick = None;
        let mut toggle = None;
        for (i, n) in nodes.iter().enumerate() {
            ui.horizontal(|ui| {
                let on = n["enabled"] != false;
                let marked = Self::node_param_count(&g, i) > 0;
                let name = n["name"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                let label = format!(
                    "{:02}  {}{}",
                    i + 1,
                    name.unwrap_or_else(|| match n["type"].as_str() {
                        Some("parallel") => "パラレルミキサー".into(),
                        Some("layer") => "レイヤーミキサー".into(),
                        _ => "カラー補正".into(),
                    }),
                    if marked { "  ●" } else { "" }
                );
                let text = if on {
                    RichText::new(label)
                } else {
                    RichText::new(label).color(Color32::from_gray(110))
                };
                if ui
                    .add_sized(
                        [ui.available_width() - 34., 24.],
                        egui::Button::new(text).selected(i == sel),
                    )
                    .clicked()
                {
                    pick = Some(i);
                }
                if ui
                    .small_button(if on { icons::EYE } else { icons::EYE_OFF })
                    .on_hover_text(if on { "ノードを無効化" } else { "ノードを有効化" })
                    .clicked()
                {
                    toggle = Some(i);
                }
            });
        }
        if let Some(i) = pick {
            self.grade_node = i;
        }
        if let Some(i) = toggle {
            self.begin();
            self.graph_edit(|g| {
                let on = g["nodes"][i]["enabled"] != false;
                g["nodes"][i]["enabled"] = json!(!on);
            });
            self.commit("ノードの有効化");
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(nodes.len() < MAX_NODES, egui::Button::new(icons::COPY))
                .on_hover_text("選択したノードを複製")
                .clicked()
            {
                let id = Self::next_node_id(&g);
                self.begin();
                self.graph_edit(|g| {
                    let mut n = g["nodes"][sel].clone();
                    n["id"] = json!(id);
                    n["inputs"] = json!([g["nodes"][sel]["id"].clone()]);
                    g["nodes"].as_array_mut().unwrap().push(n);
                });
                self.grade_node = nodes.len();
                self.commit("ノードの複製");
            }
            if ui
                .button(icons::ROTATE_CCW)
                .on_hover_text("選択したノードを初期化")
                .clicked()
            {
                self.begin();
                self.graph_edit(|g| {
                    g["nodes"][sel]["params"] = json!({});
                    g["nodes"][sel]["enabled"] = json!(true);
                });
                self.commit("ノードの初期化");
            }
            if ui
                .add_enabled(nodes.len() > 1, egui::Button::new(icons::TRASH_2))
                .on_hover_text("ノードを削除")
                .clicked()
            {
                self.begin();
                self.graph_edit(|g| delete_node(g, sel));
                self.grade_node = sel.saturating_sub(1);
                self.commit("ノードの削除");
            }
        });
        if !serial_only {
            ui.label(
                RichText::new("パラレル/レイヤーミキサーはブラウザ版で編集できます。")
                    .small()
                    .color(Color32::from_gray(150)),
            );
        }
        ui.separator();
        if nodes[sel]["type"] != "corrector" {
            ui.label("ミキサーノードに補正はありません。");
            return;
        }
        // ----- corrector -----
        ui.horizontal_wrapped(|ui| {
            for (i, t) in TABS.iter().enumerate() {
                if ui.selectable_label(self.grade_tab == i, *t).clicked() {
                    self.grade_tab = i;
                }
            }
        });
        ui.add_space(4.);
        match self.grade_tab {
            0 => self.grade_primaries(ui),
            1 => self.grade_curves(ui),
            2 => self.grade_hues(ui),
            3 => self.grade_mixer(ui),
            4 => self.grade_qualifier(ui),
            _ => self.grade_window(ui),
        }
    }

    fn grade_primaries(&mut self, ui: &mut egui::Ui) {
        const ZERO: [f64; 4] = [0.; 4];
        let general: [(&str, &str, Scale, f64); 5] = [
            ("temp", "色温度", sc(-100., 100., 0.1), 0.),
            ("tint", "ティント", sc(-100., 100., 0.1), 0.),
            (
                "contrast",
                "コントラスト",
                Scale { min: 0., max: 2., step: 0.001, mul: 0.01, offset: 1. },
                0.,
            ),
            ("pivot", "ピボット", sc(0., 1., 0.001), 0.435),
            ("exposure", "露光量", sc(-5., 5., 0.01), 0.),
        ];
        for (k, n, s, d) in general {
            self.gslider(ui, k, None, n, s, d);
        }
        for (k, name) in WHEELS {
            let s = match k {
                "gain" => Scale { min: 0., max: 2., step: 0.01, mul: 1., offset: 1. },
                "offset" => Scale { min: -75., max: 125., step: 0.01, mul: 100., offset: 25. },
                _ => sc(-1., 1., 0.01),
            };
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(icons::ROTATE_CCW).on_hover_text("リセット").clicked() {
                        self.reset_keys(&[k], name);
                    }
                });
            });
            for (i, label) in [(3usize, "マスター"), (0, "R"), (1, "G"), (2, "B")] {
                self.gslider(ui, k, Some((i, &ZERO)), label, s, 0.);
            }
        }
        ui.add_space(4.);
        let more: [(&str, &str, Scale); 5] = [
            ("vibrance", "カラーブースト", sc(-100., 100., 0.1)),
            ("shadows", "シャドウ", sc(-100., 100., 0.1)),
            ("highlights", "ハイライト", sc(-100., 100., 0.1)),
            (
                "saturation",
                "彩度",
                Scale { min: 0., max: 100., step: 0.1, mul: 0.5, offset: 50. },
            ),
            ("hue", "色相", sc(-180., 180., 0.1)),
        ];
        for (k, n, s) in more {
            self.gslider(ui, k, None, n, s, 0.);
        }
    }

    fn grade_curves(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (i, (_, n, c)) in CHANNELS.iter().enumerate() {
                if ui
                    .selectable_label(self.grade_channel == i, RichText::new(*n).color(*c))
                    .clicked()
                {
                    self.grade_channel = i;
                }
            }
        });
        let (key, _, color) = CHANNELS[self.grade_channel.min(3)];
        let mut pts: Vec<[f64; 2]> = self
            .param(key)
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?]))
                    .collect()
            })
            .filter(|a: &Vec<[f64; 2]>| a.len() >= 2)
            .unwrap_or_else(|| vec![[0., 0.], [1., 1.]]);
        let before = pts.clone();
        let ch = widgets::curve(ui, &mut pts, color);
        if ch.started {
            self.begin();
        }
        if pts != before {
            let identity = pts == [[0., 0.], [1., 1.]];
            self.param_set(key, (!identity).then(|| json!(pts)));
            self.request_render(true);
        }
        if ch.done {
            self.commit("カーブ");
        }
        if ui.button("カーブをリセット").clicked() {
            self.reset_keys(&[key], "カーブ");
        }
    }

    fn grade_hues(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, (_, n)) in HUES.iter().enumerate() {
                if ui.selectable_label(self.grade_hue == i, *n).clicked() {
                    self.grade_hue = i;
                }
            }
        });
        let (key, _) = HUES[self.grade_hue.min(2)];
        const ZERO: [f64; 6] = [0.; 6];
        for (i, n) in SECTORS.iter().enumerate() {
            self.gslider(ui, key, Some((i, &ZERO)), n, sc(-100., 100., 0.1), 0.);
        }
        if ui.button("リセット").clicked() {
            self.reset_keys(&[key], "色相カーブ");
        }
    }

    fn grade_mixer(&mut self, ui: &mut egui::Ui) {
        const BASE: [f64; 9] = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
        for (row, out) in ["レッド出力", "グリーン出力", "ブルー出力"].iter().enumerate() {
            ui.label(RichText::new(*out).strong());
            for (col, src) in ["R", "G", "B"].iter().enumerate() {
                let def = BASE[row * 3 + col];
                self.gslider(ui, "rgbMix", Some((row * 3 + col, &BASE)), src, sc(-2., 2., 0.01), def);
            }
        }
        if ui.button("リセット").clicked() {
            self.reset_keys(&["rgbMix"], "RGB ミキサー");
        }
    }

    fn grade_flag(&mut self, ui: &mut egui::Ui, key: &str, sub: &str, name: &str, def: V) {
        let mut on = self.param(key)[sub] == true;
        if ui.checkbox(&mut on, name).changed() {
            self.begin();
            self.group_put(key, sub, json!(on), &def);
            self.commit(name);
        }
    }

    /// Writes one field of an object parameter, dropping it when every field is default.
    fn group_put(&mut self, key: &str, sub: &str, v: V, def: &V) {
        let mut o = self.param(key);
        if !o.is_object() {
            o = def.clone();
        }
        o[sub] = v;
        self.param_set(key, (o != *def).then_some(o));
    }

    fn group_slider(&mut self, ui: &mut egui::Ui, key: &str, sub: &str, name: &str, s: Scale, def: &V) {
        let cur = {
            let p = self.param(key);
            p[sub].as_f64().or(def[sub].as_f64()).unwrap_or(0.)
        };
        let mut shown = (cur * s.mul + s.offset).clamp(s.min, s.max);
        let before = shown;
        let spec = SliderSpec {
            name,
            min: s.min,
            max: s.max,
            step: s.step,
            def: def[sub].as_f64().unwrap_or(0.) * s.mul + s.offset,
            gradient: &[],
        };
        let ch = widgets::slider(ui, &spec, &mut shown);
        if ch.started {
            self.begin();
        }
        if shown != before {
            let v = ((shown - s.offset) / s.mul * 1e6).round() / 1e6;
            self.group_put(key, sub, json!(v), def);
        }
        if ch.moving || (shown != before && !ch.done) {
            self.request_render(true);
        }
        if ch.done {
            self.commit(name);
        }
    }

    fn grade_qualifier(&mut self, ui: &mut egui::Ui) {
        let def = json!({"enabled": false, "hue": 0, "width": 30, "sMin": 0, "sMax": 1,
            "lMin": 0, "lMax": 1, "soft": 0.15, "invert": false});
        ui.horizontal(|ui| {
            self.grade_flag(ui, "qualifier", "enabled", "有効", def.clone());
            self.grade_flag(ui, "qualifier", "invert", "反転", def.clone());
        });
        let pct = Scale { min: 0., max: 100., step: 0.1, mul: 100., offset: 0. };
        self.group_slider(ui, "qualifier", "hue", "色相", sc(0., 360., 0.1), &def);
        self.group_slider(ui, "qualifier", "width", "幅 ±°", sc(0., 180., 0.1), &def);
        self.group_slider(ui, "qualifier", "sMin", "彩度 下限", pct, &def);
        self.group_slider(ui, "qualifier", "sMax", "彩度 上限", pct, &def);
        self.group_slider(ui, "qualifier", "lMin", "輝度 下限", pct, &def);
        self.group_slider(ui, "qualifier", "lMax", "輝度 上限", pct, &def);
        self.group_slider(ui, "qualifier", "soft", "ソフトネス", pct, &def);
        if ui.button("リセット").clicked() {
            self.reset_keys(&["qualifier"], "クオリファイアー");
        }
    }

    fn grade_window(&mut self, ui: &mut egui::Ui) {
        let def = json!({"enabled": false, "shape": "circle", "x": 0.5, "y": 0.5, "rx": 0.3,
            "ry": 0.3, "angle": 0, "soft": 0.15, "invert": false});
        ui.horizontal(|ui| {
            self.grade_flag(ui, "window", "enabled", "有効", def.clone());
            self.grade_flag(ui, "window", "invert", "反転", def.clone());
        });
        let shape = self.param("window")["shape"].as_str().unwrap_or("circle").to_owned();
        ui.horizontal(|ui| {
            for (k, n) in [("circle", "円"), ("rect", "長方形")] {
                if ui.selectable_label(shape == k, n).clicked() && shape != k {
                    self.begin();
                    self.group_put("window", "shape", json!(k), &def);
                    self.commit("ウィンドウの形");
                }
            }
        });
        let pct = Scale { min: 0., max: 100., step: 0.1, mul: 100., offset: 0. };
        self.group_slider(ui, "window", "x", "中心 X", pct, &def);
        self.group_slider(ui, "window", "y", "中心 Y", pct, &def);
        let rad = Scale { min: 1., max: 150., step: 0.1, mul: 100., offset: 0. };
        self.group_slider(ui, "window", "rx", "半径 X", rad, &def);
        self.group_slider(ui, "window", "ry", "半径 Y", rad, &def);
        self.group_slider(ui, "window", "angle", "回転 °", sc(-180., 180., 0.1), &def);
        self.group_slider(ui, "window", "soft", "ソフトネス", pct, &def);
        if ui.button("リセット").clicked() {
            self.reset_keys(&["window"], "ウィンドウ");
        }
    }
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
            g["nodes"].as_array().and_then(|a| a.last()).map_or(json!(0), |n| n["id"].clone())
        } else {
            head
        };
    }
}
