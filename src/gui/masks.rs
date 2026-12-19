//! Masks and delete (heal) in the GPUI editor: both panels, and painting,
//! placing gradients and drawing strokes on the photo. The data format and
//! ranges are those of the browser.
use super::develop::spec;
use super::tools::{Tool, icon};
use super::{ACCENT, DIM, Lumen, TEXT, Want, button};
use gpui::{
    AnyElement, Bounds, Context, MouseDownEvent, PathBuilder, Pixels, Point, SharedString, canvas,
    div, point, prelude::*, px, quad, rgb, rgba, size,
};
use serde_json::{Value as V, json};

const MAX_MASKS: usize = 30;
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
const SELECTS: [(&str, &str, &str); 5] = [
    ("rect", "square-dashed", "長方形選択"),
    ("lasso", "pen-tool", "なげなわ"),
    ("wand", "wand-2", "自動選択"),
    ("quick", "paintbrush", "クイック選択"),
    ("object", "square-dashed-mouse-pointer", "オブジェクト選択"),
];

fn kind_name(kind: &str) -> &'static str {
    KINDS
        .iter()
        .chain(SCENES.iter())
        .chain(SELECTS.iter())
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
    pub(super) fn masks(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["masks"].as_array().cloned())
            .unwrap_or_default()
    }

    pub(super) fn mask_num(&self, i: usize, key: &str, def: f32) -> f32 {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["masks"][i][key].as_f64())
            .map(|v| v as f32)
            .unwrap_or(def)
    }

    pub(super) fn mask_put(&mut self, i: usize, key: &str, v: V) {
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

    pub(super) fn begin(&mut self) {
        if let Some(p) = &self.photo {
            self.gesture.get_or_insert_with(|| p.edits.clone());
        }
    }

    fn add_mask(&mut self, kind: &'static str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.masks().len() >= MAX_MASKS {
            self.toast(format!("マスクは最大 {MAX_MASKS} 個までです"));
            return;
        }
        if self.status["ai"]["available"] == false
            && !matches!(
                kind,
                "brush"
                    | "linear"
                    | "radial"
                    | "depth"
                    | "luma"
                    | "rect"
                    | "lasso"
                    | "wand"
                    | "quick"
            )
        {
            self.toast("AI による自動選択は使用できません");
            return;
        }
        let mut m = json!({"kind": kind, "x": 0.5, "y": 0.5, "r": 0.28, "feather": 50,
            "amount": 100});
        if matches!(kind, "depth" | "luma") {
            m["center"] = json!(55);
        }
        if kind == "brush" || kind == "quick" {
            m["strokes"] = json!([]);
        }
        if matches!(kind, "rect" | "lasso") {
            m["feather"] = json!(10);
        }
        if SELECTS.iter().any(|s| s.0 == kind) {
            // Show what is selected while it is being drawn.
            self.inspect = true;
        }
        let n = self.masks().len();
        self.mask_sel = n;
        self.mask_new = false;
        self.patch("マスクを追加", window, cx, |e| {
            let a = e.entry("masks").or_insert_with(|| json!([]));
            if let Some(a) = a.as_array_mut() {
                a.push(m);
            }
        });
    }

    /// Whether a press on the photo paints, and the mask it paints into.
    fn painting(&self) -> bool {
        self.tool == Tool::Heal
            || (self.tool == Tool::Mask
                && !self.mask_new
                && self
                    .masks()
                    .get(self.mask_sel)
                    .is_some_and(|m| m["kind"] == "brush" || m["kind"] == "quick"))
    }

    /// The selected mask's kind when it is drawn as a box, an outline or a click.
    fn select_kind(&self) -> Option<String> {
        if self.tool != Tool::Mask || self.mask_new {
            return None;
        }
        self.masks()
            .get(self.mask_sel)
            .and_then(|m| m["kind"].as_str().map(str::to_owned))
            .filter(|k| matches!(k.as_str(), "rect" | "object" | "lasso" | "wand"))
    }

    fn gradient_kind(&self) -> Option<String> {
        if self.tool != Tool::Mask || self.mask_new {
            return None;
        }
        self.masks()
            .get(self.mask_sel)
            .and_then(|m| m["kind"].as_str().map(str::to_owned))
            .filter(|k| k == "radial" || k == "linear")
    }

    fn photo_norm(&self, pos: Point<Pixels>) -> [f32; 2] {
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
        if let Some(kind) = self.select_kind() {
            self.begin();
            match kind.as_str() {
                "wand" => {
                    let i = self.mask_sel;
                    let r4 = |v: f32| (v as f64 * 1e4).round() / 1e4;
                    self.mask_put(i, "seed", json!([r4(n[0]), r4(n[1])]));
                    self.commit("自動選択");
                }
                "lasso" => self.lasso = vec![n],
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
                let object = self.masks().get(i).is_some_and(|m| m["kind"] == "object");
                self.mask_put(i, "box", json!(b.map(r4)));
                self.commit(if object {
                    "オブジェクト選択"
                } else {
                    "長方形選択"
                });
            }
            cx.notify();
            return;
        }
        if !self.lasso.is_empty() {
            let pts = std::mem::take(&mut self.lasso);
            if pts.len() > 2 {
                let i = self.mask_sel;
                let list: Vec<V> = pts.iter().map(|p| json!([r4(p[0]), r4(p[1])])).collect();
                self.mask_put(i, "points", V::Array(list));
                self.commit("なげなわ");
            }
            cx.notify();
            return;
        }
        if self.mask_drag {
            self.mask_drag = false;
            self.sync_sliders(window, cx);
            self.commit("マスクの位置");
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
            (shown && select.is_some() && b.len() == 4)
                .then(|| std::array::from_fn(|k| b[k].as_f64().unwrap_or(0.) as f32))
        });
        let outline = if self.lasso.is_empty() {
            if shown && select.as_deref() == Some("lasso") {
                points(&current["points"])
            } else {
                vec![]
            }
        } else {
            self.lasso.clone()
        };
        let seed = (shown && select.as_deref() == Some("wand"))
            .then(|| points(&json!([current["seed"]])).first().copied())
            .flatten();
        if !painting && gradient.is_none() && select.is_none() {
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
                        window.paint_quad(quad(
                            Bounds::new(a, size(b.x - a.x, b.y - a.y)),
                            px(0.),
                            rgba(0),
                            px(1.5),
                            rgb(0xffffff),
                            gpui::BorderStyle::Dashed,
                        ));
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
                    if let Some([x, y]) = seed {
                        let c = at(x, y);
                        window.paint_quad(quad(
                            Bounds::new(point(c.x - px(6.), c.y - px(6.)), size(px(12.), px(12.))),
                            px(6.),
                            rgba(0),
                            px(1.5),
                            rgb(0xffffff),
                            gpui::BorderStyle::default(),
                        ));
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

    fn brush_controls(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
                div()
                    .id(SharedString::from(format!("mask-kind-{kind}")))
                    .w(px(92.))
                    .h(px(58.))
                    .rounded_md()
                    .bg(rgb(super::BTN()))
                    .hover(|s| s.bg(rgb(super::BTN_HOVER())))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(icon(glyph, 18.).text_color(rgb(TEXT())))
                    .child(div().text_xs().text_center().child(name))
                    .on_click(cx.listener(move |v, _, window, cx| v.add_mask(kind, window, cx))),
            );
        }
        grid.into_any_element()
    }

    pub(super) fn mask_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let masks = self.masks();
        if self.mask_sel >= masks.len() {
            self.mask_sel = masks.len().saturating_sub(1);
        }
        let picking = masks.is_empty() || self.mask_new;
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
                        .child(if picking {
                            "新規マスク"
                        } else {
                            "マスク"
                        }),
                )
                .when(!picking, |d| {
                    d.child(button("mask-new", "新規", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.mask_new = true;
                            cx.notify();
                        },
                    )))
                })
                .when(picking && !masks.is_empty(), |d| {
                    d.child(button("mask-back", "戻る", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.mask_new = false;
                            cx.notify();
                        },
                    )))
                })
                .into_any_element(),
        ];
        for (i, m) in masks.iter().enumerate() {
            let hidden = m["hidden"] == true;
            let on = i == self.mask_sel && !picking;
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        button(
                            format!("mask-{i}"),
                            format!(
                                "マスク {}　{}",
                                i + 1,
                                kind_name(m["kind"].as_str().unwrap_or(""))
                            ),
                            on,
                        )
                        .flex_1()
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.mask_sel = i;
                            v.mask_new = false;
                            v.stroke.clear();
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
                                v.patch("マスクを削除", window, cx, |e| {
                                    if let Some(a) = e.get_mut("masks").and_then(V::as_array_mut) {
                                        a.remove(i);
                                    }
                                    if e["masks"].as_array().is_some_and(Vec::is_empty) {
                                        e.remove("masks");
                                    }
                                });
                            })),
                    )
                    .into_any_element(),
            );
        }
        if picking {
            rows.push(self.tiles(&KINDS, cx));
            rows.push(
                div()
                    .mt_2()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("選択ツール")
                    .into_any_element(),
            );
            rows.push(self.tiles(&SELECTS, cx));
            rows.push(
                div()
                    .mt_2()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("AI 自動選択")
                    .into_any_element(),
            );
            rows.push(self.tiles(&SCENES, cx));
            return rows;
        }
        let i = self.mask_sel;
        let kind = masks[i]["kind"].as_str().unwrap_or("").to_owned();
        let inv = masks[i]["invert"] == true;
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .mt_2()
                .child(
                    button("mask-inspect", "マスク範囲を表示", self.inspect).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.inspect = !v.inspect;
                            v.send_render(Want::Exact);
                            cx.notify();
                        },
                    )),
                )
                .child(button("mask-invert", "反転", inv).on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.begin();
                        v.mask_put(i, "invert", if inv { V::Null } else { json!(true) });
                        v.commit("マスクの反転");
                        cx.notify();
                    },
                )))
                .into_any_element(),
        );
        let range = matches!(kind.as_str(), "depth" | "luma");
        if kind == "brush" || kind == "quick" {
            rows.extend(self.brush_controls(cx));
        }
        let note = match kind.as_str() {
            "rect" => "写真上でドラッグして範囲を囲みます。",
            "lasso" => "写真上でドラッグして範囲をなぞります。",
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
        if matches!(kind.as_str(), "wand" | "quick") {
            rows.push(self.slider(field("tolerance", "許容値", (0., 100., 1., 25.)), cx));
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
        if matches!(kind.as_str(), "rect" | "lasso") {
            rows.push(self.slider(field("feather", "ぼかし", (0., 100., 1., 10.)), cx));
        } else if !matches!(
            kind.as_str(),
            "subject" | "background" | "linear" | "wand" | "quick" | "object"
        ) {
            rows.push(self.slider(field("feather", "ぼかし", (1., 100., 1., 50.)), cx));
        }
        rows.push(self.slider(field("refine", "境界を調整", (0., 100., 1., 0.)), cx));
        for (f, name, range) in [
            ("amount", "適用量", (0., 100., 1., 100.)),
            ("exposure", "露光量", (-5., 5., 0.01, 0.)),
            ("contrast", "コントラスト", (-100., 100., 1., 0.)),
            ("temp", "色温度", (-100., 100., 1., 0.)),
            ("saturation", "彩度", (-100., 100., 1., 0.)),
            ("glow", "光彩", (0., 100., 1., 0.)),
        ] {
            rows.push(self.slider(field(f, name, range), cx));
        }
        rows.push(
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("「マスク範囲を表示」をオフにすると調整結果を確認できます。")
                .into_any_element(),
        );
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
