//! The tone curve editor of the GPUI develop panel. Click adds a point,
//! dragging moves it and a right click removes it, as in the browser.
use super::{DIM, Lumen, Want};
use gpui::{
    AnyElement, BorderStyle, Bounds, Context, MouseButton, MouseDownEvent, PathBuilder, Pixels,
    Point, SharedString, Window, canvas, div, fill, point, prelude::*, px, quad, rgb, size,
};
use lumen_engine::tone_curve;
use serde_json::json;

pub(super) const CHANNELS: [(&str, &str, u32); 4] = [
    ("curve", "RGB", 0xebebeb),
    ("redCurve", "レッド", 0xff5555),
    ("greenCurve", "グリーン", 0x69dc71),
    ("blueCurve", "ブルー", 0x509aff),
];

fn knots(points: &[[f64; 2]]) -> Vec<tone_curve::Knot> {
    let mut knots: Vec<tone_curve::Knot> = if points.len() >= 2 {
        points.iter().map(|p| [p[0], p[1], 0.]).collect()
    } else {
        vec![[0., 0., 0.], [1., 1., 0.]]
    };
    let n = tone_curve::fit(&mut knots).len();
    knots.truncate(n);
    knots
}

fn at(k: &[tone_curve::Knot], x: f64) -> f64 {
    if k.is_empty() {
        return x;
    }
    if x <= k[0][0] {
        return k[0][1];
    }
    for w in k.windows(2) {
        let ([x0, y0, m0], [x1, y1, m1]) = (w[0], w[1]);
        if x <= x1 {
            let h = x1 - x0;
            let t = (x - x0) / h;
            let (t2, t3) = (t * t, t * t * t);
            return (2. * t3 - 3. * t2 + 1.) * y0
                + (t3 - 2. * t2 + t) * h * m0
                + (-2. * t3 + 3. * t2) * y1
                + (t3 - t2) * h * m1;
        }
    }
    k[k.len() - 1][1]
}

impl Lumen {
    /// The colour page edits the curves of the selected node instead.
    fn on_grade_page(&self) -> bool {
        self.tool == super::tools::Tool::Grade
    }

    fn curve_points(&self) -> Vec<[f64; 2]> {
        let stored = if self.on_grade_page() {
            self.grade_param(self.curve_channel).as_array().cloned()
        } else {
            self.photo
                .as_ref()
                .and_then(|p| p.edits[self.curve_channel].as_array().cloned())
        };
        let mut points: Vec<[f64; 2]> = stored
            .unwrap_or_default()
            .iter()
            .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?]))
            .collect();
        if points.len() < 2 {
            points = vec![[0., 0.], [1., 1.]];
        }
        points
    }

    fn set_curve_points(&mut self, points: &[[f64; 2]]) {
        let key = self.curve_channel;
        if self.on_grade_page() {
            let straight = points == [[0., 0.], [1., 1.]];
            self.grade_param_set(key, (!straight).then(|| json!(points)));
            return;
        }
        let Some(p) = &mut self.photo else { return };
        if !p.edits.is_object() {
            p.edits = json!({});
        }
        let e = p.edits.as_object_mut().unwrap();
        // A straight line is no edit, and must not mark the photo as edited.
        if points == [[0., 0.], [1., 1.]] {
            e.remove(key);
        } else {
            e.insert(key.into(), json!(points));
        }
    }

    fn curve_norm(&self, pos: Point<Pixels>) -> (f64, f64) {
        let b = self.curve_bounds.get();
        let (w, h) = (
            f32::from(b.size.width).max(1.),
            f32::from(b.size.height).max(1.),
        );
        (
            (f32::from(pos.x - b.origin.x) / w).clamp(0., 1.) as f64,
            (1. - f32::from(pos.y - b.origin.y) / h).clamp(0., 1.) as f64,
        )
    }

    fn curve_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(p) = &self.photo else { return };
        let (x, y) = self.curve_norm(ev.position);
        let mut points = self.curve_points();
        let near = points
            .iter()
            .enumerate()
            .map(|(i, p)| (i, ((p[0] - x).powi(2) + (p[1] - y).powi(2)).sqrt()))
            .filter(|(_, d)| *d < 0.05)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        self.gesture.get_or_insert_with(|| p.edits.clone());
        if ev.button == MouseButton::Right {
            if let Some(i) = near
                && points.len() > 2
            {
                points.remove(i);
                self.set_curve_points(&points);
                self.commit("カーブ");
            }
            self.gesture = None;
            cx.notify();
            return;
        }
        let index = match near {
            Some(i) => i,
            None if points.len() < tone_curve::MAX_KNOTS => {
                points.push([x, y]);
                points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                points.iter().position(|p| p[0] == x).unwrap_or(0)
            }
            None => return,
        };
        self.set_curve_points(&points);
        self.curve_drag = Some(index);
        self.send_render(Want::Live);
        cx.notify();
    }

    /// Moves the dragged point; listens on the whole window, so the drag
    /// goes on outside the box.
    pub(super) fn curve_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(index) = self.curve_drag else { return };
        let mut points = self.curve_points();
        if index >= points.len() {
            return;
        }
        let (x, y) = self.curve_norm(pos);
        let lo = if index > 0 {
            points[index - 1][0] + 0.01
        } else {
            0.
        };
        let hi = if index + 1 < points.len() {
            points[index + 1][0] - 0.01
        } else {
            1.
        };
        points[index] = [x.clamp(lo, hi.max(lo)), y];
        self.set_curve_points(&points);
        self.send_render(Want::Live);
        cx.notify();
    }

    pub(super) fn curve_up(&mut self, cx: &mut Context<Self>) {
        if self.curve_drag.take().is_some() {
            self.commit("カーブ");
            cx.notify();
        }
    }

    pub(super) fn curve_view(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tabs = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .py_1()
            .child(div().text_sm().text_color(rgb(DIM())).child("カーブ"));
        let tight = super::theme::STYLE_NOW() == super::theme::SPATIAL;
        for (key, name, color) in CHANNELS {
            let on = self.curve_channel == key;
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("curve-{key}")))
                    // The cards of the Spatial style are narrower.
                    .px(px(if tight { 5. } else { 8. }))
                    .py(px(2.))
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(rgb(color))
                    .when(on, |d| d.bg(rgb(0x34343a)))
                    .child(name)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.curve_channel = key;
                        cx.notify();
                    })),
            );
        }
        tabs = tabs.child(div().flex_1()).child(
            div()
                .id("curve-reset")
                .px_1()
                .cursor_pointer()
                .text_color(rgb(DIM()))
                .hover(|s| s.text_color(rgb(super::TEXT())))
                .child("↺")
                .on_click(cx.listener(|v, _, window: &mut Window, cx| {
                    let key = v.curve_channel;
                    if v.on_grade_page() {
                        v.begin();
                        v.grade_param_set(key, None);
                        v.commit("カーブの初期化");
                        cx.notify();
                        return;
                    }
                    v.patch("カーブの初期化", window, cx, |e| {
                        e.remove(key);
                    });
                })),
        );
        let color = CHANNELS
            .iter()
            .find(|c| c.0 == self.curve_channel)
            .map(|c| c.2)
            .unwrap_or(0xebebeb);
        let points = self.curve_points();
        let cell = self.curve_bounds.clone();
        // A Spatial-style card is padded on both sides.
        let inset = if super::theme::STYLE_NOW() == super::theme::SPATIAL {
            52.
        } else {
            26.
        };
        let edge = px(self.curve_edge.unwrap_or(self.prefs.panel_width() - inset));
        let area = div()
            .id("curve")
            .w(edge)
            .h(edge)
            .flex_none()
            .rounded_md()
            .bg(rgb(0x161618))
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, ev, _, cx| v.curve_down(ev, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, ev, _, cx| v.curve_down(ev, cx)),
            )
            .child(
                canvas(
                    move |bounds, _, _| cell.set(bounds),
                    move |b, _, window, _| {
                        let (o, w, h) = (b.origin, b.size.width, b.size.height);
                        for i in 1..4 {
                            let t = i as f32 / 4.;
                            window.paint_quad(fill(
                                Bounds::new(point(o.x + w * t, o.y), size(px(1.), h)),
                                rgb(0x37373b),
                            ));
                            window.paint_quad(fill(
                                Bounds::new(point(o.x, o.y + h * t), size(w, px(1.))),
                                rgb(0x37373b),
                            ));
                        }
                        let to = |x: f64, y: f64| point(o.x + w * x as f32, o.y + h - h * y as f32);
                        let mut diagonal = PathBuilder::stroke(px(1.));
                        diagonal.move_to(to(0., 0.));
                        diagonal.line_to(to(1., 1.));
                        if let Ok(path) = diagonal.build() {
                            window.paint_path(path, rgb(0x2d2d31));
                        }
                        let k = knots(&points);
                        let mut line = PathBuilder::stroke(px(2.));
                        line.move_to(to(0., at(&k, 0.).clamp(0., 1.)));
                        for i in 1..=128 {
                            let x = i as f64 / 128.;
                            line.line_to(to(x, at(&k, x).clamp(0., 1.)));
                        }
                        if let Ok(path) = line.build() {
                            window.paint_path(path, rgb(color));
                        }
                        for p in &points {
                            let c = to(p[0], p[1]);
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(c.x - px(5.), c.y - px(5.)),
                                    size(px(10.), px(10.)),
                                ),
                                px(5.),
                                rgb(0x28282c),
                                px(2.),
                                rgb(color),
                                BorderStyle::default(),
                            ));
                        }
                    },
                )
                .size_full(),
            );
        vec![
            tabs.into_any_element(),
            area.into_any_element(),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .py_1()
                .child("クリックで追加・右クリックで削除・ドラッグで移動")
                .into_any_element(),
        ]
    }
}
