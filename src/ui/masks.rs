//! Masks and delete (heal): the tool rail, both panels and the pointer
//! interaction on the photo. Data format and ranges are shared with the web UI.
use super::icons;
use super::widgets::{self, SliderSpec};
use super::{ACCENT, Lumen, Tool};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, pos2, vec2};
use serde_json::{Value as V, json};

const MAX_MASKS: usize = 30;
const MAX_POINTS: usize = 3000;

const KINDS: [(&str, &str, &str); 7] = [
    ("subject", icons::SCAN_FACE, "被写体"),
    ("background", icons::IMAGE, "背景"),
    ("brush", icons::BRUSH, "ブラシ"),
    ("linear", icons::VENETIAN_MASK, "線形グラデーション"),
    ("radial", icons::CIRCLE_DASHED, "円形グラデーション"),
    ("depth", icons::LAYERS, "深度範囲"),
    ("luma", icons::SUN_MEDIUM, "輝度範囲"),
];

const SCENES: [(&str, &str, &str); 10] = [
    ("sky", icons::CLOUD, "空"),
    ("people", icons::USER_ROUND, "人物"),
    ("vegetation", icons::IMAGE, "植物"),
    ("water", icons::DROPLET, "水面"),
    ("mountains", icons::MOUNTAIN, "山"),
    ("buildings", icons::LIBRARY, "建物"),
    ("roads", icons::SPLIT_SQUARE_HORIZONTAL, "道路"),
    ("ground", icons::LAYERS, "地面"),
    ("animals", icons::SCAN_EYE, "動物"),
    ("vehicles", icons::SCAN, "乗り物"),
];

fn kind_name(kind: &str) -> &'static str {
    KINDS
        .iter()
        .chain(SCENES.iter())
        .find(|k| k.0 == kind)
        .map(|k| k.2)
        .unwrap_or("マスク")
}

impl Lumen {
    // ----- tool rail ------------------------------------------------------

    pub(crate) fn tool_rail(&mut self, ui: &mut egui::Ui) {
        let tools = [
            (Tool::Edit, icons::SLIDERS_HORIZONTAL, "編集（E）"),
            (Tool::Presets, icons::BLEND, "プリセット"),
            (Tool::Crop, icons::CROP, "切り抜きと回転（C）"),
            (Tool::Heal, icons::ERASER, "削除（H）"),
            (Tool::Mask, icons::CIRCLE_DASHED, "マスク（M）"),
            (Tool::Grade, icons::PALETTE, "カラー（ノード）"),
        ];
        ui.vertical_centered(|ui| {
            for (tool, icon, tip) in tools {
                self.rail_button(ui, tool, icon, tip);
            }
            ui.add_space(8.);
            ui.separator();
            ui.add_space(8.);
            self.rail_button(ui, Tool::History, icons::HISTORY, "バージョンと履歴");
            self.rail_button(ui, Tool::Info, icons::INFO, "情報（I）");
        });
    }

    fn rail_button(&mut self, ui: &mut egui::Ui, tool: Tool, icon: &str, tip: &str) {
        let on = self.tool == tool;
        let (rect, res) = ui.allocate_exact_size(vec2(34., 34.), Sense::click());
        let fill = if on {
            ACCENT.linear_multiply(0.30)
        } else if res.hovered() {
            Color32::from_rgb(46, 46, 50)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 6, fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(17.),
            if on { ACCENT } else { Color32::from_gray(200) },
        );
        if res.on_hover_text(tip).clicked() {
            self.set_tool(tool);
        }
        ui.add_space(2.);
    }

    // ----- mask data ------------------------------------------------------

    fn masks(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["masks"].as_array().cloned())
            .unwrap_or_default()
    }

    fn mask_num(&self, i: usize, key: &str, def: f64) -> f64 {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["masks"][i][key].as_f64())
            .unwrap_or(def)
    }

    fn mask_put(&mut self, i: usize, key: &str, v: V) {
        if let Some(m) = self
            .photo
            .as_mut()
            .and_then(|p| p.edits.get_mut("masks"))
            .and_then(|a| a.get_mut(i))
            && let Some(o) = m.as_object_mut()
        {
            if v.is_null() {
                o.remove(key);
            } else {
                o.insert(key.into(), v);
            }
        }
    }

    fn add_mask(&mut self, kind: &str) {
        if self.masks().len() >= MAX_MASKS {
            self.toast(format!("マスクは最大 {MAX_MASKS} 個までです"));
            return;
        }
        if self.status["ai"]["available"] == false
            && !matches!(kind, "brush" | "linear" | "radial" | "depth" | "luma")
        {
            self.toast("AI による自動選択は使用できません");
            return;
        }
        let mut m = json!({"kind": kind, "x": 0.5, "y": 0.5, "r": 0.28, "feather": 50,
            "amount": 100});
        if matches!(kind, "depth" | "luma") {
            m["center"] = json!(55);
        }
        if kind == "brush" {
            m["strokes"] = json!([]);
        }
        let n = self.masks().len();
        self.patch("マスクを追加", |e| {
            let a = e.entry("masks").or_insert_with(|| json!([]));
            if let Some(a) = a.as_array_mut() {
                a.push(m);
            }
        });
        self.mask_sel = n;
        self.mask_new = false;
    }

    fn mask_slider(
        &mut self,
        ui: &mut egui::Ui,
        i: usize,
        key: &str,
        name: &str,
        (min, max, step, def): (f64, f64, f64, f64),
    ) {
        let mut v = self.mask_num(i, key, def);
        let before = v;
        let spec = SliderSpec {
            name,
            min,
            max,
            step,
            def,
            gradient: &[],
        };
        let ch = widgets::slider(ui, &spec, &mut v);
        if ch.started {
            self.begin();
        }
        if v != before {
            self.mask_put(i, key, json!(v));
        }
        if ch.moving || (v != before && !ch.done) {
            self.request_render(true);
        }
        if ch.done {
            self.commit(name);
        }
    }

    fn brush_controls(&mut self, ui: &mut egui::Ui) {
        let mut size = self.brush as f64;
        let spec = SliderSpec {
            name: "ブラシサイズ",
            min: 0.005,
            max: 0.25,
            step: 0.005,
            def: 0.04,
            gradient: &[],
        };
        widgets::slider(ui, &spec, &mut size);
        self.brush = size as f32;
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.brush_erase, format!("{} 描画", icons::BRUSH))
                .clicked()
            {
                self.brush_erase = false;
            }
            if ui
                .selectable_label(self.brush_erase, format!("{} 消去", icons::ERASER))
                .clicked()
            {
                self.brush_erase = true;
            }
        });
    }

    // ----- panels ---------------------------------------------------------

    pub(crate) fn mask_tool(&mut self, ui: &mut egui::Ui) {
        let masks = self.masks();
        if self.mask_sel >= masks.len() {
            self.mask_sel = masks.len().saturating_sub(1);
        }
        let picking = masks.is_empty() || self.mask_new;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if picking {
                    "新規マスク"
                } else {
                    "マスク"
                })
                .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if picking && !masks.is_empty() {
                    if ui.button(icons::X).on_hover_text("戻る").clicked() {
                        self.mask_new = false;
                    }
                } else if !picking && ui.button(format!("{} 新規", icons::PLUS)).clicked() {
                    self.mask_new = true;
                }
            });
        });
        ui.add_space(4.);
        // The list of existing masks.
        let mut remove = None;
        let mut toggle = None;
        for (i, m) in masks.iter().enumerate() {
            let hidden = m["hidden"] == true;
            ui.horizontal(|ui| {
                let label = format!(
                    "{}  マスク {}　{}",
                    if hidden {
                        icons::EYE_OFF
                    } else {
                        icons::CIRCLE_DASHED
                    },
                    i + 1,
                    kind_name(m["kind"].as_str().unwrap_or(""))
                );
                if ui
                    .selectable_label(i == self.mask_sel && !picking, label)
                    .clicked()
                {
                    self.mask_sel = i;
                    self.mask_new = false;
                    self.stroke.clear();
                    self.request_render(false);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(icons::TRASH_2).on_hover_text("削除").clicked() {
                        remove = Some(i);
                    }
                    let eye = if hidden { icons::EYE_OFF } else { icons::EYE };
                    if ui.button(eye).on_hover_text("表示切り替え").clicked() {
                        toggle = Some(i);
                    }
                });
            });
        }
        if let Some(i) = toggle {
            let hidden = masks[i]["hidden"] == true;
            self.begin();
            self.mask_put(i, "hidden", if hidden { V::Null } else { json!(true) });
            self.commit("マスクの表示");
        }
        if let Some(i) = remove {
            self.patch("マスクを削除", |e| {
                if let Some(a) = e.get_mut("masks").and_then(V::as_array_mut) {
                    a.remove(i);
                }
                if e["masks"].as_array().is_some_and(Vec::is_empty) {
                    e.remove("masks");
                }
            });
            self.mask_sel = self
                .mask_sel
                .saturating_sub(usize::from(i <= self.mask_sel));
            return;
        }
        ui.separator();
        if picking {
            self.mask_picker(ui);
            return;
        }
        let i = self.mask_sel;
        let kind = masks[i]["kind"].as_str().unwrap_or("").to_owned();
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.inspect, format!("{} マスク範囲を表示", icons::EYE))
                .clicked()
            {
                self.inspect = !self.inspect;
                self.request_render(false);
            }
            let inv = masks[i]["invert"] == true;
            if ui
                .selectable_label(inv, format!("{} 反転", icons::CONTRAST))
                .clicked()
            {
                self.begin();
                self.mask_put(i, "invert", if inv { V::Null } else { json!(true) });
                self.commit("マスクの反転");
            }
        });
        let range = matches!(kind.as_str(), "depth" | "luma");
        if kind == "brush" {
            self.brush_controls(ui);
        }
        if range {
            let name = if kind == "depth" {
                "距離（遠 → 近）"
            } else {
                "輝度"
            };
            self.mask_slider(ui, i, "center", name, (0., 100., 1., 55.));
        }
        if kind == "linear" {
            self.mask_slider(ui, i, "angle", "角度", (-180., 180., 1., 0.));
        }
        if matches!(kind.as_str(), "radial" | "linear") {
            ui.label(
                RichText::new("写真上でドラッグして位置と大きさを指定します。")
                    .small()
                    .color(Color32::from_gray(150)),
            );
        }
        if matches!(kind.as_str(), "radial" | "linear" | "depth" | "luma") {
            let name = if range { "範囲" } else { "サイズ" };
            self.mask_slider(ui, i, "r", name, (0.01, 1., 0.01, 0.28));
        }
        if !matches!(kind.as_str(), "subject" | "background" | "linear") {
            self.mask_slider(ui, i, "feather", "ぼかし", (1., 100., 1., 50.));
        }
        ui.separator();
        self.mask_slider(ui, i, "amount", "適用量", (0., 100., 1., 100.));
        self.mask_slider(ui, i, "exposure", "露光量", (-5., 5., 0.01, 0.));
        self.mask_slider(ui, i, "contrast", "コントラスト", (-100., 100., 1., 0.));
        self.mask_slider(ui, i, "temp", "色温度", (-100., 100., 1., 0.));
        self.mask_slider(ui, i, "saturation", "彩度", (-100., 100., 1., 0.));
        self.mask_slider(ui, i, "glow", "光彩", (0., 100., 1., 0.));
        ui.label(
            RichText::new("オーバーレイをオフにすると調整結果を確認できます。")
                .small()
                .color(Color32::from_gray(150)),
        );
    }

    fn mask_picker(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let tiles = |ui: &mut egui::Ui, list: &[(&'static str, &str, &str)]| {
            let mut hit = None;
            let w = ((ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.).floor();
            ui.horizontal_wrapped(|ui| {
                for (k, icon, name) in list {
                    let b = egui::Button::new(RichText::new(format!("{icon}\n{name}")).size(11.5))
                        .wrap()
                        .min_size(vec2(w, 54.));
                    if ui.add(b).clicked() {
                        hit = Some(*k);
                    }
                }
            });
            hit
        };
        if let Some(k) = tiles(ui, &KINDS) {
            chosen = Some(k);
        }
        ui.separator();
        ui.label(RichText::new("AI 自動選択").strong());
        if let Some(k) = tiles(ui, &SCENES) {
            chosen = Some(k);
        }
        if let Some(k) = chosen {
            self.add_mask(k);
        }
    }

    pub(crate) fn heal_tool(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("削除").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(format!("{} すべて消去", icons::TRASH_2))
                    .clicked()
                {
                    self.patch("削除を消去", |e| {
                        e.remove("heal");
                    });
                }
            });
        });
        ui.label(RichText::new("修復ブラシ").strong());
        let ai = self
            .photo
            .as_ref()
            .is_some_and(|p| p.edits["aiHeal"] == true);
        let mut on = ai;
        if ui.checkbox(&mut on, "AI で削除（LaMa）").changed() {
            if on && self.status["ai"]["available"] == false {
                self.toast("AI による削除は使用できません");
            } else {
                self.patch("AI で削除", |e| {
                    e.insert("aiHeal".into(), json!(on));
                });
            }
        }
        ui.label(
            RichText::new(if ai {
                "不要なものの輪郭より少し広く塗ると、周囲に合わせて補完します。"
            } else {
                "ゴミや小さな傷をなぞると周辺の画素で補います。"
            })
            .small()
            .color(Color32::from_gray(150)),
        );
        self.brush_controls(ui);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(format!("{} 取り消し", icons::UNDO_2)).clicked() {
                self.undo(false);
            }
            if ui
                .add(egui::Button::new(format!("{} 完了", icons::CHECK)).fill(ACCENT))
                .clicked()
            {
                self.set_tool(Tool::Edit);
            }
        });
    }

    // ----- canvas ---------------------------------------------------------

    /// Strokes, gradient handles and the brush ring on the photo. `rect` is the
    /// image rectangle; coordinates are 0..1 of the frame, as in the web UI.
    pub(crate) fn mask_overlay(&mut self, ui: &egui::Ui, res: &egui::Response, rect: Rect) -> bool {
        let heal = self.tool == Tool::Heal;
        let masks = self.masks();
        let sel = masks.get(self.mask_sel).cloned();
        let kind = sel
            .as_ref()
            .and_then(|m| m["kind"].as_str())
            .unwrap_or("")
            .to_owned();
        let painting = heal || (!self.mask_new && kind == "brush");
        let gradient = !heal && !self.mask_new && matches!(kind.as_str(), "radial" | "linear");
        let norm = |p: Pos2| {
            [
                ((p.x - rect.left()) / rect.width()).clamp(0., 1.),
                ((p.y - rect.top()) / rect.height()).clamp(0., 1.),
            ]
        };
        let screen = |x: f32, y: f32| {
            pos2(
                rect.left() + x * rect.width(),
                rect.top() + y * rect.height(),
            )
        };
        let short = rect.width().min(rect.height());

        if painting {
            if res.drag_started()
                && let Some(pos) = ui
                    .input(|i| i.pointer.press_origin())
                    .or(res.interact_pointer_pos())
            {
                self.stroke = vec![norm(pos)];
                self.begin();
            }
            if res.dragged()
                && !self.stroke.is_empty()
                && let Some(pos) = res.interact_pointer_pos()
                && self.stroke.len() < MAX_POINTS
            {
                self.stroke.push(norm(pos));
            }
            if res.drag_stopped() && !self.stroke.is_empty() {
                let s = json!({
                    "size": self.brush,
                    "erase": self.brush_erase,
                    "p": self.stroke.iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
                });
                self.stroke.clear();
                if heal {
                    self.patch("削除", |e| {
                        let a = e.entry("heal").or_insert_with(|| json!([]));
                        if let Some(a) = a.as_array_mut() {
                            a.push(s);
                        }
                    });
                } else {
                    let i = self.mask_sel;
                    self.patch("ブラシ", |e| {
                        if let Some(m) = e
                            .get_mut("masks")
                            .and_then(|a| a.get_mut(i))
                            .and_then(V::as_object_mut)
                        {
                            let a = m.entry("strokes").or_insert_with(|| json!([]));
                            if let Some(a) = a.as_array_mut() {
                                a.push(s);
                            }
                        }
                    });
                }
            }
            // Strokes already committed (for the mask) and the one in progress.
            let painter = ui.painter_at(rect);
            let draw = |pts: &[[f32; 2]], size: f32, erase: bool| {
                let col = if erase {
                    Color32::from_rgba_unmultiplied(255, 90, 90, 150)
                } else {
                    Color32::from_rgba_unmultiplied(90, 200, 255, 150)
                };
                let w = (size * short).max(2.);
                let mut last: Option<Pos2> = None;
                for p in pts {
                    let q = screen(p[0], p[1]);
                    painter.circle_filled(q, w / 2., col);
                    if let Some(l) = last {
                        painter.line_segment([l, q], Stroke::new(w, col));
                    }
                    last = Some(q);
                }
            };
            let list = if heal {
                self.photo.as_ref().map(|p| p.edits["heal"].clone())
            } else {
                sel.as_ref().map(|m| m["strokes"].clone())
            };
            if self.inspect || heal {
                for s in list.and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                    let pts: Vec<[f32; 2]> = s["p"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| {
                                    Some([p[0].as_f64()? as f32, p[1].as_f64()? as f32])
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    draw(
                        &pts,
                        s["size"].as_f64().unwrap_or(0.04) as f32,
                        s["erase"] == true,
                    );
                }
            }
            if !self.stroke.is_empty() {
                draw(&self.stroke.clone(), self.brush, self.brush_erase);
            }
            if let Some(h) = res.hover_pos().filter(|p| rect.contains(*p)) {
                ui.painter().circle_stroke(
                    h,
                    (self.brush * short / 2.).max(2.),
                    Stroke::new(1.2, Color32::WHITE),
                );
            }
            return true;
        }

        if !gradient {
            return false;
        }
        let i = self.mask_sel;
        // Drag to place a radial/linear mask: the press is its centre, the drag its size.
        if res.drag_started()
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or(res.interact_pointer_pos())
        {
            let n = norm(pos);
            self.begin();
            self.mask_put(i, "x", json!(n[0]));
            self.mask_put(i, "y", json!(n[1]));
        }
        if res.dragged()
            && let Some(pos) = res.interact_pointer_pos()
        {
            let (cx, cy) = (
                self.mask_num(i, "x", 0.5) as f32,
                self.mask_num(i, "y", 0.5) as f32,
            );
            let n = norm(pos);
            let (dx, dy) = (n[0] - cx, n[1] - cy);
            if kind == "linear" {
                let angle = (dx.atan2(dy) * 180. / std::f32::consts::PI).round();
                self.mask_put(i, "angle", json!(angle));
                self.mask_put(i, "r", json!(dx.hypot(dy).clamp(0.01, 1.)));
            } else {
                let r = ((dx * rect.width()).hypot(dy * rect.height()) / short).clamp(0.01, 1.);
                self.mask_put(i, "r", json!(r));
            }
            self.request_render(true);
        }
        if res.drag_stopped() {
            self.commit("マスクの位置");
        }
        let (cx, cy) = (
            self.mask_num(i, "x", 0.5) as f32,
            self.mask_num(i, "y", 0.5) as f32,
        );
        let r = self.mask_num(i, "r", 0.28) as f32;
        let c = screen(cx, cy);
        let st = Stroke::new(1.5, Color32::WHITE);
        let painter = ui.painter_at(rect);
        painter.circle_filled(c, 4., Color32::WHITE);
        if kind == "radial" {
            painter.circle_stroke(c, r * short, st);
        } else {
            let a = (self.mask_num(i, "angle", 0.) as f32).to_radians();
            let (sx, cy_) = (a.sin(), a.cos());
            // The gradient runs along (sin a, cos a); draw its line and its perpendicular edge.
            let end = pos2(c.x + sx * r * rect.width(), c.y + cy_ * r * rect.height());
            painter.line_segment([c, end], st);
            let perp = vec2(cy_, -sx) * short;
            painter.line_segment([end - perp, end + perp], st);
            painter.line_segment(
                [c - perp, c + perp],
                Stroke::new(1., Color32::from_white_alpha(120)),
            );
        }
        true
    }
}
