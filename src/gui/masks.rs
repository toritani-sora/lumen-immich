//! Masks and delete (heal) in the GPUI editor: both panels, and painting,
//! placing gradients and drawing strokes on the photo. The data format and
//! ranges are those of the browser.
use super::catalog::DRAW;
use super::develop::spec;
use super::draw::{first_part, mask_of};
use super::tools::{Tool, icon, tile};
use super::{ACCENT, DIM, Lumen, Want, button};
use gpui::{
    AnyElement, Bounds, Context, MouseDownEvent, PathBuilder, Pixels, Point, SharedString, canvas,
    div, point, prelude::*, px, quad, rgb, rgba, size,
};
use serde_json::{Value as V, json};

const MAX_POINTS: usize = 3000;

const KINDS: [(&str, &str, &str); 7] = [
    ("subject", "scan-face", "被写体"),
    ("background", "image", "背景"),
    ("brush", "brush", "ブラシ"),
    ("linear", "venetian-mask", "線形グラデーション"),
    ("radial", "circle-dashed", "円形グラデーション"),
    ("depth", "layers", "深度範囲"),
    ("luma", "sun-medium", "輝度範囲"),
];

const SCENES: [(&str, &str, &str); 10] = [
    ("sky", "cloud", "空"),
    ("people", "user-round", "人物"),
    ("vegetation", "image", "植物"),
    ("water", "droplet", "水面"),
    ("mountains", "mountain", "山"),
    ("buildings", "library", "建物"),
    ("roads", "split-square-horizontal", "道路"),
    ("ground", "layers", "地面"),
    ("animals", "scan-eye", "動物"),
    ("vehicles", "scan", "乗り物"),
];

/// Selection tools, as in the browser.
const SELECTS: [(&str, &str, &str); 10] = [
    ("rect", "square-dashed", "長方形選択"),
    ("ellipse", "circle-dashed", "楕円形選択"),
    ("lasso", "pen-tool", "なげなわ"),
    ("polygon", "triangle", "多角形選択"),
    ("magnetic", "scan-search", "マグネット選択"),
    ("wand", "wand-2", "自動選択"),
    ("quick", "paintbrush", "クイック選択"),
    ("object", "square-dashed-mouse-pointer", "オブジェクト選択"),
    ("color", "pipette", "色域指定"),
    ("focus", "focus", "焦点領域"),
];

/// What 色域指定 selects, as in the browser.
const COLOR_RANGES: [(&str, &str); 11] = [
    ("sample", "クリックした色"),
    ("reds", "レッド系"),
    ("yellows", "イエロー系"),
    ("greens", "グリーン系"),
    ("cyans", "シアン系"),
    ("blues", "ブルー系"),
    ("magentas", "マゼンタ系"),
    ("highlights", "ハイライト"),
    ("midtones", "中間調"),
    ("shadows", "シャドウ"),
    ("skin", "スキントーン"),
];

fn kind_name(kind: &str) -> &'static str {
    KINDS
        .iter()
        .chain(SCENES.iter())
        .chain(SELECTS.iter())
        .chain(DRAW.parts.iter())
        .find(|k| k.0 == kind)
        .map(|k| k.2)
        .unwrap_or("マスク")
}

/// The slider key of a mask field: `mask<i>.<field>`.
pub(super) fn mask_key(i: usize, field: &str) -> String {
    format!("mask{i}.{field}")
}

/// Splits a mask slider key into the mask and its field.
pub(super) fn parse_mask_key(key: &str) -> Option<(usize, &str)> {
    let rest = key.strip_prefix("mask")?;
    let (i, field) = rest.split_once('.')?;
    Some((i.parse().ok()?, field))
}

fn points(v: &V) -> Vec<[f32; 2]> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some([p[0].as_f64()? as f32, p[1].as_f64()? as f32]))
                .collect()
        })
        .unwrap_or_default()
}

/// A painted stroke: its points, width as a share of the short side, erasing.
type Stroke = (Vec<[f32; 2]>, f32, bool);

impl Lumen {
    /// The parts of the selected layer's mask.
    pub(super) fn masks(&self) -> Vec<V> {
        mask_of(self.current_layer())["parts"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    /// The selected part while the photo works on it, not on the layer.
    fn mask_part(&self) -> Option<V> {
        if self.tool != Tool::Mask || self.mask_new || self.on_content() {
            return None;
        }
        mask_of(self.current_layer())["parts"]
            .get(self.mask_sel)
            .cloned()
    }

    pub(super) fn mask_num(&self, i: usize, key: &str, def: f32) -> f32 {
        mask_of(self.current_layer())["parts"][i][key]
            .as_f64()
            .map(|v| v as f32)
            .unwrap_or(def)
    }

    pub(super) fn mask_put(&mut self, i: usize, key: &str, v: V) {
        let l = self.layer_sel;
        if let Some(m) = self
            .photo
            .as_mut()
            .and_then(|p| super::layers::parts_mut(&mut p.edits, l))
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

    pub(super) fn begin(&mut self) {
        if let Some(p) = &self.photo {
            self.gesture.get_or_insert_with(|| p.edits.clone());
        }
    }

    fn add_mask(&mut self, kind: &'static str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.layer_sel >= self.layers().len() {
            return;
        }
        if self.masks().len() >= super::layers::MAX_PARTS {
            self.toast(format!(
                "マスクの部品は最大 {} 個までです",
                super::layers::MAX_PARTS
            ));
            return;
        }
        if self.status["ai"]["available"] == false
            && (kind == "object"
                || !(kind == "brush"
                    || KINDS[3..]
                        .iter()
                        .chain(&SELECTS)
                        .chain(&DRAW.parts)
                        .any(|k| k.0 == kind)))
        {
            self.toast("AI による自動選択は使用できません");
            return;
        }
        let mut m = json!({"kind": kind, "x": 0.5, "y": 0.5, "r": 0.28, "feather": 50});
        if matches!(kind, "depth" | "luma") {
            m["center"] = json!(55);
        }
        if kind == "brush" || kind == "quick" {
            m["strokes"] = json!([]);
        }
        if matches!(kind, "rect" | "lasso") {
            m["feather"] = json!(10);
        }
        if matches!(kind, "ellipse" | "polygon" | "magnetic") {
            m["feather"] = json!(0);
        }
        if let Some(own) = first_part(kind) {
            m = own;
        }
        self.fx.point = false;
        self.fx.poly = None;
        self.draw.rest();
        self.draw.edit_mask = Some(true);
        if SELECTS.iter().chain(&DRAW.parts).any(|s| s.0 == kind) {
            // Show what is selected while it is being drawn.
            self.inspect = true;
        }
        let n = self.masks().len();
        self.mask_sel = n;
        self.mask_new = false;
        let l = self.layer_sel;
        self.patch("マスクを追加", window, cx, |e| {
            let mut edits = V::Object(std::mem::take(e));
            if let Some(a) = super::layers::parts_mut(&mut edits, l) {
                a.push(m);
            }
            if let V::Object(o) = edits {
                *e = o;
            }
        });
    }

    /// Whether a press on the photo paints, and the mask it paints into.
    fn painting(&self) -> bool {
        self.tool == Tool::Heal
            || self
                .mask_part()
                .is_some_and(|m| m["kind"] == "brush" || m["kind"] == "quick")
    }

    /// The selected mask's kind when it is drawn as a box, an outline or a click.
    fn select_kind(&self) -> Option<String> {
        self.mask_part()
            .and_then(|m| m["kind"].as_str().map(str::to_owned))
            .filter(|k| {
                matches!(
                    k.as_str(),
                    "rect" | "ellipse" | "object" | "lasso" | "polygon" | "magnetic" | "wand"
                ) || k == "color" && self.samples_color()
            })
    }

    /// Whether the selected 色域指定 follows a clicked colour.
    fn samples_color(&self) -> bool {
        self.masks()
            .get(self.mask_sel)
            .is_some_and(|m| m["range"].as_str().unwrap_or("sample") == "sample")
    }

    /// Puts the selected effect's centre under the pointer.
    fn place_effect(&mut self, n: [f32; 2]) {
        let r3 = |v: f32| (v as f64 * 1e3).round() / 1e3;
        self.layer_put("effect", "x", json!(r3(n[0])));
        self.layer_put("effect", "y", json!(r3(n[1])));
        self.send_render(Want::Live);
    }

    /// One corner of a polygon; a click on the first one closes it.
    fn polygon_click(&mut self, n: [f32; 2]) {
        let r4 = |v: f32| (v as f64 * 1e4).round() / 1e4;
        let r = self.picture_rect();
        let poly = self.fx.poly.get_or_insert_default();
        let near = poly.len() > 2
            && ((n[0] - poly[0][0]) * f32::from(r.size.width))
                .hypot((n[1] - poly[0][1]) * f32::from(r.size.height))
                < 14.;
        if !near {
            if poly.len() < 200 {
                poly.push(n);
            }
            return;
        }
        let list: Vec<V> = self
            .fx
            .poly
            .take()
            .unwrap_or_default()
            .iter()
            .map(|p| json!([r4(p[0]), r4(p[1])]))
            .collect();
        self.begin();
        self.mask_put(self.mask_sel, "points", V::Array(list));
        self.commit("多角形選択");
    }

    /// Takes back the last corner, or all of them to start again.
    fn polygon_back(&mut self, all: bool) {
        let i = self.mask_sel;
        let stored = self.masks().get(i).map(|m| points(&m["points"]));
        let mut poly = self.fx.poly.take().or(stored).unwrap_or_default();
        if all {
            poly.clear();
        } else {
            poly.pop();
        }
        if poly.len() < 3 && self.masks().get(i).is_some_and(|m| m["points"].is_array()) {
            self.begin();
            self.mask_put(i, "points", V::Null);
            self.commit("多角形選択");
        }
        self.fx.poly = Some(poly);
    }

    fn gradient_kind(&self) -> Option<String> {
        self.mask_part()
            .and_then(|m| m["kind"].as_str().map(str::to_owned))
            .filter(|k| k == "radial" || k == "linear")
    }

    pub(super) fn photo_norm(&self, pos: Point<Pixels>) -> [f32; 2] {
        let r = self.picture_rect();
        [
            (f32::from(pos.x - r.origin.x) / f32::from(r.size.width).max(1.)).clamp(0., 1.),
            (f32::from(pos.y - r.origin.y) / f32::from(r.size.height).max(1.)).clamp(0., 1.),
        ]
    }

    pub(super) fn mask_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.photo.is_none() {
            return;
        }
        let n = self.photo_norm(ev.position);
        if self.tool == Tool::Mask && self.fx.point && self.point_effect().is_some() {
            self.begin();
            self.mask_drag = true;
            self.place_effect(n);
            cx.notify();
            return;
        }
        if let Some(kind) = self.select_kind() {
            if kind == "polygon" {
                self.polygon_click(n);
                cx.notify();
                return;
            }
            self.begin();
            match kind.as_str() {
                "wand" | "color" => {
                    let i = self.mask_sel;
                    let r4 = |v: f32| (v as f64 * 1e4).round() / 1e4;
                    self.mask_put(i, "seed", json!([r4(n[0]), r4(n[1])]));
                    self.commit(kind_name(&kind));
                }
                "lasso" | "magnetic" => self.lasso = vec![n],
                _ => self.sel_box = Some([n[0], n[1], n[0], n[1]]),
            }
            cx.notify();
            return;
        }
        if self.painting() {
            self.begin();
            self.stroke = vec![n];
            cx.notify();
        } else if self.gradient_kind().is_some() {
            // The press is the centre, the drag the size (and the angle).
            self.begin();
            let i = self.mask_sel;
            self.mask_put(i, "x", json!(n[0]));
            self.mask_put(i, "y", json!(n[1]));
            self.mask_drag = true;
            self.send_render(Want::Live);
            cx.notify();
        }
    }

    pub(super) fn mask_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.sel_box.is_some() {
            let n = self.photo_norm(pos);
            if let Some(b) = &mut self.sel_box {
                b[2] = n[0];
                b[3] = n[1];
            }
            cx.notify();
            return;
        }
        if !self.lasso.is_empty() {
            let n = self.photo_norm(pos);
            let last = self.lasso[self.lasso.len() - 1];
            if self.lasso.len() < 2000 && (n[0] - last[0]).hypot(n[1] - last[1]) > 0.003 {
                self.lasso.push(n);
            }
            cx.notify();
            return;
        }
        if !self.stroke.is_empty() {
            if self.stroke.len() < MAX_POINTS {
                let n = self.photo_norm(pos);
                self.stroke.push(n);
            }
            cx.notify();
            return;
        }
        if !self.mask_drag {
            return;
        }
        if self.fx.point {
            let n = self.photo_norm(pos);
            self.place_effect(n);
            cx.notify();
            return;
        }
        let Some(kind) = self.gradient_kind() else {
            return;
        };
        let i = self.mask_sel;
        let (cx_, cy) = (self.mask_num(i, "x", 0.5), self.mask_num(i, "y", 0.5));
        let n = self.photo_norm(pos);
        let (dx, dy) = (n[0] - cx_, n[1] - cy);
        if kind == "linear" {
            let angle = (dx.atan2(dy) * 180. / std::f32::consts::PI).round();
            self.mask_put(i, "angle", json!(angle));
            self.mask_put(i, "r", json!(dx.hypot(dy).clamp(0.01, 1.)));
        } else {
            let r = self.picture_rect();
            let (w, h) = (f32::from(r.size.width), f32::from(r.size.height));
            let short = w.min(h).max(1.);
            let radius = ((dx * w).hypot(dy * h) / short).clamp(0.01, 1.);
            self.mask_put(i, "r", json!(radius));
        }
        self.send_render(Want::Live);
        cx.notify();
    }

    pub(super) fn mask_up(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let r4 = |v: f32| (v as f64 * 1e4).round() / 1e4;
        if let Some(b) = self.sel_box.take() {
            let i = self.mask_sel;
            if (b[2] - b[0]).abs() > 0.01 && (b[3] - b[1]).abs() > 0.01 {
                let kind = self.select_kind().unwrap_or_default();
                self.mask_put(i, "box", json!(b.map(r4)));
                self.commit(kind_name(&kind));
            }
            cx.notify();
            return;
        }
        if !self.lasso.is_empty() {
            let pts = std::mem::take(&mut self.lasso);
            if pts.len() > 2 {
                let i = self.mask_sel;
                let list: Vec<V> = pts.iter().map(|p| json!([r4(p[0]), r4(p[1])])).collect();
                let kind = self.select_kind().unwrap_or_default();
                self.mask_put(i, "points", V::Array(list));
                self.commit(kind_name(&kind));
            }
            cx.notify();
            return;
        }
        if self.mask_drag {
            self.mask_drag = false;
            self.sync_sliders(window, cx);
            self.commit(if self.fx.point {
                "フィルターの位置"
            } else {
                "マスクの位置"
            });
            cx.notify();
            return;
        }
        if self.stroke.is_empty() {
            return;
        }
        let s = json!({
            "size": self.brush,
            "erase": self.brush_erase,
            "p": self.stroke.iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
        });
        self.stroke.clear();
        if self.tool == Tool::Heal {
            self.patch("削除", window, cx, |e| {
                let a = e.entry("heal").or_insert_with(|| json!([]));
                if let Some(a) = a.as_array_mut() {
                    a.push(s);
                }
            });
        } else {
            let i = self.mask_sel;
            let l = self.layer_sel;
            let quick = self.masks().get(i).is_some_and(|m| m["kind"] == "quick");
            self.patch(
                if quick {
                    "クイック選択"
                } else {
                    "ブラシ"
                },
                window,
                cx,
                |e| {
                    let mut edits = V::Object(std::mem::take(e));
                    if let Some(m) = super::layers::parts_mut(&mut edits, l)
                        .and_then(|a| a.get_mut(i))
                        .and_then(V::as_object_mut)
                    {
                        let a = m.entry("strokes").or_insert_with(|| json!([]));
                        if let Some(a) = a.as_array_mut() {
                            a.push(s);
                        }
                    }
                    if let V::Object(o) = edits {
                        *e = o;
                    }
                },
            );
        }
    }

    /// Strokes, the brush ring and gradient handles over the photo.
    pub(super) fn mask_overlay(&self) -> Option<AnyElement> {
        let heal = self.tool == Tool::Heal;
        let painting = self.painting();
        let gradient = self.gradient_kind();
        // A selection's outline: the box, the lasso or the wand's point.
        let select = self.select_kind();
        let current = self.masks().get(self.mask_sel).cloned().unwrap_or_default();
        let shown = current["hidden"] != true;
        let sel_box = self.sel_box.or_else(|| {
            let b = current["box"].as_array()?;
            let drawn = matches!(select.as_deref(), Some("rect" | "ellipse" | "object"));
            (shown && drawn && b.len() == 4)
                .then(|| std::array::from_fn(|k| b[k].as_f64().unwrap_or(0.) as f32))
        });
        let ellipse = select.as_deref() == Some("ellipse");
        // Corners clicked so far, before the polygon is closed.
        let poly = (select.as_deref() == Some("polygon"))
            .then(|| self.fx.poly.clone())
            .flatten();
        let outline = if !self.lasso.is_empty() {
            self.lasso.clone()
        } else if poly.is_none()
            && shown
            && matches!(select.as_deref(), Some("lasso" | "polygon" | "magnetic"))
        {
            points(&current["points"])
        } else {
            vec![]
        };
        let centre = (self.tool == Tool::Mask)
            .then(|| self.point_effect())
            .flatten()
            .map(|e| {
                let at = |k: &str| e[k].as_f64().unwrap_or(0.5) as f32;
                [at("x"), at("y")]
            });
        let seed = (shown && matches!(select.as_deref(), Some("wand" | "color")))
            .then(|| points(&json!([current["seed"]])).first().copied())
            .flatten();
        if !painting && gradient.is_none() && select.is_none() && centre.is_none() {
            return None;
        }
        let r = self.picture_rect();
        let mut strokes: Vec<Stroke> = Vec::new();
        if painting && (heal || self.inspect) {
            let list = if heal {
                self.photo.as_ref().map(|p| p.edits["heal"].clone())
            } else {
                self.masks()
                    .get(self.mask_sel)
                    .map(|m| m["strokes"].clone())
            };
            for s in list.and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                strokes.push((
                    points(&s["p"]),
                    s["size"].as_f64().unwrap_or(0.04) as f32,
                    s["erase"] == true,
                ));
            }
        }
        if !self.stroke.is_empty() {
            strokes.push((self.stroke.clone(), self.brush, self.brush_erase));
        }
        let ring = painting
            .then_some(self.pointer)
            .flatten()
            .filter(|p| r.contains(p))
            .map(|p| (p, self.brush));
        let handle = gradient.map(|kind| {
            let i = self.mask_sel;
            (
                kind,
                self.mask_num(i, "x", 0.5),
                self.mask_num(i, "y", 0.5),
                self.mask_num(i, "r", 0.28),
                self.mask_num(i, "angle", 0.),
            )
        });
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let (w, h) = (r.size.width, r.size.height);
                    let short = w.min(h);
                    let at = |x: f32, y: f32| point(r.origin.x + w * x, r.origin.y + h * y);
                    for (pts, size_, erase) in &strokes {
                        let colour = if *erase {
                            rgba(0xff5a5a96)
                        } else {
                            rgba(0x5ac8ff96)
                        };
                        let width = (short * *size_).max(px(2.));
                        if pts.len() == 1 {
                            let c = at(pts[0][0], pts[0][1]);
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(c.x - width / 2., c.y - width / 2.),
                                    size(width, width),
                                ),
                                width / 2.,
                                colour,
                                px(0.),
                                rgba(0),
                                gpui::BorderStyle::default(),
                            ));
                            continue;
                        }
                        let mut path = PathBuilder::stroke(width);
                        path.move_to(at(pts[0][0], pts[0][1]));
                        for p in &pts[1..] {
                            path.line_to(at(p[0], p[1]));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, colour);
                        }
                    }
                    if let Some([x0, y0, x1, y1]) = sel_box {
                        let (a, b) = (at(x0.min(x1), y0.min(y1)), at(x0.max(x1), y0.max(y1)));
                        if ellipse {
                            let mut path = PathBuilder::stroke(px(1.5));
                            for k in 0..=72 {
                                let t = k as f32 * std::f32::consts::TAU / 72.;
                                let p = point(
                                    a.x + (b.x - a.x) * (0.5 + 0.5 * t.cos()),
                                    a.y + (b.y - a.y) * (0.5 + 0.5 * t.sin()),
                                );
                                if k == 0 {
                                    path.move_to(p);
                                } else {
                                    path.line_to(p);
                                }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(0xffffff));
                            }
                        } else {
                            window.paint_quad(quad(
                                Bounds::new(a, size(b.x - a.x, b.y - a.y)),
                                px(0.),
                                rgba(0),
                                px(1.5),
                                rgb(0xffffff),
                                gpui::BorderStyle::Dashed,
                            ));
                        }
                    }
                    let dot = |window: &mut gpui::Window, p: [f32; 2], radius: f32| {
                        let c = at(p[0], p[1]);
                        let r = px(radius);
                        window.paint_quad(quad(
                            Bounds::new(point(c.x - r, c.y - r), size(r * 2., r * 2.)),
                            r,
                            rgba(0),
                            px(1.5),
                            rgb(0xffffff),
                            gpui::BorderStyle::default(),
                        ));
                    };
                    let line = |window: &mut gpui::Window, a: Point<Pixels>, b: Point<Pixels>| {
                        let mut path = PathBuilder::stroke(px(1.5));
                        path.move_to(a);
                        path.line_to(b);
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(0xffffff));
                        }
                    };
                    if let Some(poly) = &poly {
                        for (k, p) in poly.iter().enumerate() {
                            dot(window, *p, if k == 0 { 6. } else { 3. });
                            if k > 0 {
                                let q = poly[k - 1];
                                line(window, at(q[0], q[1]), at(p[0], p[1]));
                            }
                        }
                    }
                    if let Some(c) = centre {
                        dot(window, c, 9.);
                        let (c, d) = (at(c[0], c[1]), px(15.));
                        line(window, point(c.x - d, c.y), point(c.x + d, c.y));
                        line(window, point(c.x, c.y - d), point(c.x, c.y + d));
                    }
                    if outline.len() > 1 {
                        let mut path = PathBuilder::stroke(px(1.5));
                        path.move_to(at(outline[0][0], outline[0][1]));
                        for p in &outline[1..] {
                            path.line_to(at(p[0], p[1]));
                        }
                        path.line_to(at(outline[0][0], outline[0][1]));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(0xffffff));
                        }
                    }
                    if let Some(p) = seed {
                        dot(window, p, 6.);
                    }
                    if let Some((p, brush)) = ring {
                        let radius = (short * brush / 2.).max(px(2.));
                        window.paint_quad(quad(
                            Bounds::new(
                                point(p.x - radius, p.y - radius),
                                size(radius * 2., radius * 2.),
                            ),
                            radius,
                            rgba(0),
                            px(1.2),
                            rgb(0xffffff),
                            gpui::BorderStyle::default(),
                        ));
                    }
                    if let Some((kind, x, y, radius, angle)) = &handle {
                        let c = at(*x, *y);
                        window.paint_quad(quad(
                            Bounds::new(point(c.x - px(4.), c.y - px(4.)), size(px(8.), px(8.))),
                            px(4.),
                            rgb(0xffffff),
                            px(0.),
                            rgba(0),
                            gpui::BorderStyle::default(),
                        ));
                        if kind == "radial" {
                            let rr = short * *radius;
                            window.paint_quad(quad(
                                Bounds::new(point(c.x - rr, c.y - rr), size(rr * 2., rr * 2.)),
                                rr,
                                rgba(0),
                                px(1.5),
                                rgb(0xffffff),
                                gpui::BorderStyle::default(),
                            ));
                        } else {
                            // The gradient runs along (sin a, cos a): its line and its edge.
                            let a = angle.to_radians();
                            let (sx, cy) = (a.sin(), a.cos());
                            let end = point(c.x + w * (sx * radius), c.y + h * (cy * radius));
                            let perp = point(short * cy, -(short * sx));
                            for (from, to, colour) in [
                                (c, end, rgba(0xffffffff)),
                                (
                                    point(end.x - perp.x, end.y - perp.y),
                                    point(end.x + perp.x, end.y + perp.y),
                                    rgba(0xffffffff),
                                ),
                                (
                                    point(c.x - perp.x, c.y - perp.y),
                                    point(c.x + perp.x, c.y + perp.y),
                                    rgba(0xffffff78),
                                ),
                            ] {
                                let mut path = PathBuilder::stroke(px(1.5));
                                path.move_to(from);
                                path.line_to(to);
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, colour);
                                }
                            }
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }

    pub(super) fn brush_controls(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.slider(
                spec("ui.brush", "ブラシサイズ", 0.005, 0.25, 0.005, 0.04),
                cx,
            ),
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(
                    button("brush-paint", "描画", !self.brush_erase).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.brush_erase = false;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button("brush-erase", "消去", self.brush_erase).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.brush_erase = true;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        ]
    }

    fn tiles(
        &mut self,
        list: &[(&'static str, &'static str, &'static str)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut grid = div().flex().flex_row().flex_wrap().gap_1();
        for &(kind, glyph, name) in list {
            grid = grid.child(
                tile(format!("mask-kind-{kind}"), glyph, name)
                    .on_click(cx.listener(move |v, _, window, cx| v.add_mask(kind, window, cx))),
            );
        }
        grid.into_any_element()
    }

    /// The parts of the selected layer's mask, and the selected part's settings.
    pub(super) fn part_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let masks = self.masks();
        if self.mask_sel >= masks.len() {
            self.mask_sel = masks.len().saturating_sub(1);
        }
        let picking = self.mask_new;
        let mut rows = Vec::new();
        for (i, m) in masks.iter().enumerate() {
            let hidden = m["hidden"] == true;
            let on = i == self.mask_sel && !picking;
            let op = m["op"].as_str().unwrap_or("add");
            let k = super::layers::OPS
                .iter()
                .position(|o| o.0 == op)
                .unwrap_or(0);
            let op_name = super::layers::OPS[k].1;
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        button(format!("part-op-{i}"), op_name, false).on_click(cx.listener(
                            move |v, _, _, cx| {
                                let ops = super::layers::OPS;
                                v.begin();
                                v.mask_put(i, "op", json!(ops[(k + 1) % ops.len()].0));
                                v.commit("マスクの組み合わせ");
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button(
                            format!("mask-{i}"),
                            if m["kind"] == "saved" {
                                self.saved_name(m)
                            } else {
                                kind_name(m["kind"].as_str().unwrap_or("")).to_owned()
                            },
                            on,
                        )
                        .flex_1()
                        .min_w_0()
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.mask_sel = i;
                            v.mask_new = false;
                            v.stroke.clear();
                            v.fx.point = false;
                            v.fx.poly = None;
                            v.draw.rest();
                            v.draw.edit_mask = Some(true);
                            v.sync_sliders(window, cx);
                            v.send_render(Want::Exact);
                            cx.notify();
                        })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("mask-eye-{i}")))
                            .px_1()
                            .cursor_pointer()
                            .child(
                                icon(if hidden { "eye-off" } else { "eye" }, 15.)
                                    .text_color(rgb(DIM())),
                            )
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.begin();
                                v.mask_put(i, "hidden", if hidden { V::Null } else { json!(true) });
                                v.commit("マスクの表示");
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("mask-del-{i}")))
                            .px_1()
                            .cursor_pointer()
                            .child(icon("trash-2", 15.).text_color(rgb(DIM())))
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.mask_sel =
                                    v.mask_sel.saturating_sub(usize::from(i <= v.mask_sel));
                                let l = v.layer_sel;
                                v.patch("マスクを削除", window, cx, |e| {
                                    let mut edits = V::Object(std::mem::take(e));
                                    if let Some(a) = super::layers::parts_mut(&mut edits, l) {
                                        a.remove(i);
                                    }
                                    if let V::Object(o) = edits {
                                        *e = o;
                                    }
                                });
                            })),
                    )
                    .into_any_element(),
            );
        }
        if picking {
            rows.push(self.tiles(&KINDS, cx));
            rows.push(super::layers::heading("形とチャンネル"));
            let own: Vec<_> = DRAW
                .parts
                .iter()
                .copied()
                .filter(|p| p.0 != "saved")
                .collect();
            rows.push(self.tiles(&own, cx));
            let kept = self
                .photo
                .as_ref()
                .and_then(|p| p.edits["selections"].as_array().cloned())
                .unwrap_or_default();
            if !kept.is_empty() {
                rows.push(super::layers::heading("保存した選択範囲"));
                let mut list = div().flex().flex_col().gap_1();
                for (i, s) in kept.iter().enumerate() {
                    let (id, name) = (super::text(s, "id"), super::text(s, "name"));
                    list = list.child(button(format!("saved-{i}"), name, false).on_click(
                        cx.listener(move |v, _, window, cx| {
                            v.use_selection(id.clone(), window, cx)
                        }),
                    ));
                }
                rows.push(list.into_any_element());
            }
            rows.push(super::layers::heading("選択ツール"));
            rows.push(self.tiles(&SELECTS, cx));
            rows.push(super::layers::heading("AI 自動選択"));
            rows.push(self.tiles(&SCENES, cx));
            return rows;
        }
        if masks.is_empty() {
            return rows;
        }
        let i = self.mask_sel;
        if let Some(own) = self.draw_part(&masks[i], cx) {
            rows.extend(own);
            return rows;
        }
        let kind = masks[i]["kind"].as_str().unwrap_or("").to_owned();
        let range = matches!(kind.as_str(), "depth" | "luma");
        if kind == "brush" || kind == "quick" {
            rows.extend(self.brush_controls(cx));
        }
        let note = match kind.as_str() {
            "rect" => "写真上でドラッグして範囲を囲みます。",
            "ellipse" => "写真上でドラッグして、楕円で範囲を囲みます。",
            "lasso" => "写真上でドラッグして範囲をなぞります。",
            "polygon" => {
                "写真を順にクリックして多角形で囲みます。最初の点をもう一度クリックすると閉じます。"
            }
            "magnetic" => "輪郭をおおまかになぞると、近くの境目に吸い付きます。",
            "color" if self.samples_color() => {
                "写真をクリックした色に近い範囲を、写真全体から選びます。"
            }
            "focus" => "ピントが合っている範囲を選びます。",
            "wand" => "選びたい色をクリックします。",
            "quick" => "選びたい部分をなぞると、似た色の範囲に広がります。",
            "object" => "選びたい物をドラッグで囲むと、AI がその中の物を選びます。",
            _ => "",
        };
        if !note.is_empty() {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child(note)
                    .into_any_element(),
            );
        }
        let field = |f: &str, name: &'static str, (min, max, step, def): (f32, f32, f32, f32)| {
            spec(mask_key(i, f), name, min, max, step, def)
        };
        if kind == "color" {
            let current = masks[i]["range"].as_str().unwrap_or("sample").to_owned();
            rows.push(self.list(
                "part-range",
                "色域",
                &current,
                &COLOR_RANGES,
                cx,
                move |v, value, _, _| {
                    v.begin();
                    v.mask_put(i, "range", json!(value));
                    v.commit("色域");
                },
            ));
        }
        if kind == "rect" {
            let current = masks[i]["line"].as_str().unwrap_or("").to_owned();
            rows.push(self.list(
                "part-line",
                "形",
                &current,
                &[
                    ("", "長方形"),
                    ("row", "1 行（横一線）"),
                    ("column", "1 列（縦一線）"),
                ],
                cx,
                move |v, value, _, _| {
                    let value = if value.is_empty() {
                        V::Null
                    } else {
                        json!(value)
                    };
                    v.begin();
                    v.mask_put(i, "line", value);
                    v.commit("形");
                },
            ));
        }
        if kind == "polygon" {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(button("poly-back", "1 点戻す", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.polygon_back(false);
                            cx.notify();
                        },
                    )))
                    .child(button("poly-new", "描き直す", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.polygon_back(true);
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            );
        }
        if range {
            let name = if kind == "depth" {
                "距離（遠 → 近）"
            } else {
                "輝度"
            };
            rows.push(self.slider(field("center", name, (0., 100., 1., 55.)), cx));
        }
        if kind == "linear" {
            rows.push(self.slider(field("angle", "角度", (-180., 180., 1., 0.)), cx));
        }
        if matches!(kind.as_str(), "radial" | "linear") {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("写真上でドラッグして位置と大きさを指定します。")
                    .into_any_element(),
            );
        }
        if matches!(kind.as_str(), "radial" | "linear" | "depth" | "luma") {
            let name = if range { "範囲" } else { "サイズ" };
            rows.push(self.slider(field("r", name, (0.01, 1., 0.01, 0.28)), cx));
        }
        let tolerance = match kind.as_str() {
            "wand" | "quick" => "許容値",
            "color" => "許容量",
            "focus" => "焦点の範囲",
            "magnetic" => "吸着の強さ",
            _ => "",
        };
        if !tolerance.is_empty() {
            rows.push(self.slider(field("tolerance", tolerance, (0., 100., 1., 25.)), cx));
        }
        if kind == "wand" {
            let contiguous = masks[i]["contiguous"] != false;
            rows.push(
                button("mask-contiguous", "隣接する範囲のみ", contiguous)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.begin();
                        v.mask_put(
                            i,
                            "contiguous",
                            if contiguous { json!(false) } else { V::Null },
                        );
                        v.commit("自動選択");
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if matches!(
            kind.as_str(),
            "rect" | "ellipse" | "lasso" | "polygon" | "magnetic"
        ) {
            rows.push(self.slider(field("feather", "ぼかし", (0., 100., 1., 10.)), cx));
        } else if !matches!(
            kind.as_str(),
            "subject" | "background" | "linear" | "wand" | "quick" | "object" | "color" | "focus"
        ) {
            rows.push(self.slider(field("feather", "ぼかし", (1., 100., 1., 50.)), cx));
        }
        rows.push(self.slider(field("refine", "境界を調整", (0., 100., 1., 0.)), cx));
        rows
    }

    pub(super) fn heal_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ai = self
            .photo
            .as_ref()
            .is_some_and(|p| p.edits["aiHeal"] == true);
        let mut rows = vec![
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("修復ブラシ"),
                )
                .child(
                    button("heal-clear", "すべて消去", false).on_click(cx.listener(
                        |v, _, window, cx| {
                            v.patch("削除を消去", window, cx, |e| {
                                e.remove("heal");
                            });
                        },
                    )),
                )
                .into_any_element(),
            button("heal-ai", "AI で削除（LaMa）", ai)
                .on_click(cx.listener(move |v, _, window, cx| {
                    if !ai && v.status["ai"]["available"] == false {
                        v.toast("AI による削除は使用できません");
                        cx.notify();
                        return;
                    }
                    v.patch("AI で削除", window, cx, |e| {
                        e.insert("aiHeal".into(), json!(!ai));
                    });
                }))
                .into_any_element(),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child(if ai {
                    "不要なものの輪郭より少し広く塗ると、周囲に合わせて補完します。"
                } else {
                    "ゴミや小さな傷をなぞると周辺の画素で補います。"
                })
                .into_any_element(),
        ];
        rows.extend(self.brush_controls(cx));
        let spots = self.draw.spots;
        rows.push(
            button("heal-spots", "ゴミを見つけやすく表示", spots)
                .mt_2()
                .text_center()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.draw.spots = !spots;
                    v.refresh_spots(cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        if spots {
            let name = "見つけやすさ";
            rows.push(self.slider(spec(super::scopes::SPOT_LEVEL, name, 0., 100., 1., 50.), cx));
        }
        rows.push(super::layers::note(
            "コピースタンプ、パッチ、赤目修正などは、「レイヤー」の「描画と修復」にあります。",
        ));
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .mt_2()
                .child(
                    button("heal-undo", "取り消し", false)
                        .on_click(cx.listener(|v, _, window, cx| v.undo(false, window, cx))),
                )
                .child(div().flex_1())
                .child(
                    button("heal-done", "完了", true)
                        .bg(rgb(ACCENT()))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.set_tool(Tool::Edit);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        rows
    }
}
