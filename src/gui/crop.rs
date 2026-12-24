//! Crop and rotate in the GPUI editor: the panel, and the box drawn over the
//! whole uncropped frame while the tool is open.
use super::develop::spec;
use super::tools::{Tool, icon};
use super::{ACCENT, DIM, Lumen, Want, button};
use gpui::{
    AnyElement, Bounds, Context, MouseDownEvent, Pixels, Point, Window, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size,
};
use serde_json::json;

const RATIOS: [(f32, &str); 9] = [
    (0., "自由形式"),
    (-1., "元の比率"),
    (1., "1 × 1"),
    (1.5, "3 × 2"),
    (4. / 3., "4 × 3"),
    (16. / 9., "16 × 9"),
    (0.8, "4 × 5"),
    (2. / 3., "2 × 3"),
    (9. / 16., "9 × 16"),
];

/// What a drag on the photo does to the box.
#[derive(Clone, Copy)]
pub(super) enum CropDrag {
    Move(Point<Pixels>),
    Draw,
    /// The corner being dragged: indices of its x and y in the box.
    Corner(usize, usize),
}

fn ordered(c: [f32; 4]) -> [f32; 4] {
    [
        c[0].min(c[2]),
        c[1].min(c[3]),
        c[0].max(c[2]),
        c[1].max(c[3]),
    ]
}

impl Lumen {
    fn crop_saved(&self) -> [f32; 4] {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["crop"].as_array().filter(|a| a.len() == 4).cloned())
            .map(|a| {
                [
                    a[0].as_f64().unwrap_or(0.) as f32,
                    a[1].as_f64().unwrap_or(0.) as f32,
                    a[2].as_f64().unwrap_or(1.) as f32,
                    a[3].as_f64().unwrap_or(1.) as f32,
                ]
            })
            .unwrap_or([0., 0., 1., 1.])
    }

    /// The box shown now: the one being drawn, or the one that counts.
    pub(super) fn crop_now(&self) -> [f32; 4] {
        ordered(self.crop_draft.unwrap_or(self.crop_saved()))
    }

    /// Where the developed frame sits on screen (object-fit: contain).
    pub(super) fn picture_rect(&self) -> Bounds<Pixels> {
        let b = self.stage_bounds.get();
        let pad = px(12.);
        let (w, h) = (b.size.width - pad * 2., b.size.height - pad * 2.);
        let [fw, fh] = self.frame_size;
        if fw == 0 || fh == 0 {
            return b;
        }
        let mut scale = (f32::from(w) / fw as f32).min(f32::from(h) / fh as f32);
        if self.zoom {
            // 100%: one pixel of the developed original per device pixel.
            let p = self.photo.as_ref();
            let ow = p.and_then(|p| p.v["width"].as_f64()).unwrap_or(0.) as f32;
            let oh = p.and_then(|p| p.v["height"].as_f64()).unwrap_or(0.) as f32;
            let long = fw.max(fh) as f32;
            let full = ow.max(oh).max(long) / long / self.scale_factor.max(0.5);
            scale = full.max(scale);
            let (iw, ih) = (px(fw as f32 * scale), px(fh as f32 * scale));
            return Bounds::new(
                point(
                    b.origin.x + b.size.width / 2. + px(self.pan[0]) - iw / 2.,
                    b.origin.y + b.size.height / 2. + px(self.pan[1]) - ih / 2.,
                ),
                size(iw, ih),
            );
        }
        let (iw, ih) = (px(fw as f32 * scale), px(fh as f32 * scale));
        Bounds::new(
            point(
                b.origin.x + pad + (w - iw) / 2.,
                b.origin.y + pad + (h - ih) / 2.,
            ),
            size(iw, ih),
        )
    }

    fn crop_norm(&self, pos: Point<Pixels>) -> (f32, f32) {
        let r = self.picture_rect();
        (
            (f32::from(pos.x - r.origin.x) / f32::from(r.size.width).max(1.)).clamp(0., 1.),
            (f32::from(pos.y - r.origin.y) / f32::from(r.size.height).max(1.)).clamp(0., 1.),
        )
    }

    /// The box's width over height on screen, for a fixed ratio.
    fn crop_aspect(&self) -> f32 {
        let r = self.picture_rect();
        if self.crop_ratio < 0. {
            f32::from(r.size.width) / f32::from(r.size.height).max(1.)
        } else {
            self.crop_ratio
        }
    }

    pub(super) fn set_tool(&mut self, tool: Tool) {
        if self.tool == tool {
            return;
        }
        if tool != Tool::Edit {
            self.pair = None;
        }
        let redraw = [Tool::Crop, Tool::Mask].contains(&self.tool)
            || [Tool::Crop, Tool::Mask].contains(&tool);
        if self.tool == Tool::Crop {
            self.crop_draft = None;
            self.crop_drag = None;
        }
        let grade_view = self.grade_bypass || self.grade_matte;
        self.grade_bypass = false;
        self.grade_matte = false;
        let redraw = redraw || self.on_photo.guides;
        self.rest_on_photo();
        self.color = None;
        self.number = None;
        self.fx.choose = None;
        self.fx.point = false;
        self.fx.poly = None;
        self.draw.leave_photo();
        self.tool = tool;
        if tool == Tool::Mask {
            // Reading the typefaces of the computer takes a moment.
            static FONTS: std::sync::Once = std::sync::Once::new();
            FONTS.call_once(|| drop(std::thread::spawn(lumen_engine::fonts)));
        }
        if self.draw.spots {
            self.draw.spots = false;
        }
        if redraw || grade_view {
            self.send_render(Want::Exact);
        }
    }

    pub(super) fn crop_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.tool != Tool::Crop || self.photo.is_none() {
            return;
        }
        let (x, y) = self.crop_norm(ev.position);
        let c = self.crop_draft.unwrap_or(self.crop_saved());
        let r = self.picture_rect();
        let reach = 14. / f32::from(r.size.width.max(r.size.height)).max(1.);
        let near = |a: f32, b: f32| (a - b).abs() < reach;
        let inside = x > c[0] && x < c[2] && y > c[1] && y < c[3];
        let drag = if near(x, c[0]) || near(x, c[2]) || near(y, c[1]) || near(y, c[3]) {
            // Resize from the nearest corner.
            let cx = if (x - c[0]).abs() < (x - c[2]).abs() {
                0
            } else {
                2
            };
            let cy = if (y - c[1]).abs() < (y - c[3]).abs() {
                1
            } else {
                3
            };
            CropDrag::Corner(cx, cy)
        } else if inside {
            CropDrag::Move(ev.position)
        } else {
            self.crop_draft = Some([x, y, x, y]);
            CropDrag::Draw
        };
        if self.crop_draft.is_none() {
            self.crop_draft = Some(c);
        }
        self.crop_drag = Some(drag);
        cx.notify();
    }

    pub(super) fn crop_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(drag), Some(mut c)) = (self.crop_drag, self.crop_draft) else {
            return;
        };
        let (x, y) = self.crop_norm(pos);
        match drag {
            CropDrag::Move(last) => {
                let r = self.picture_rect();
                let dx = f32::from(pos.x - last.x) / f32::from(r.size.width).max(1.);
                let dy = f32::from(pos.y - last.y) / f32::from(r.size.height).max(1.);
                let dx = dx.clamp(-c[0], 1. - c[2]);
                let dy = dy.clamp(-c[1], 1. - c[3]);
                c = [c[0] + dx, c[1] + dy, c[2] + dx, c[3] + dy];
                self.crop_drag = Some(CropDrag::Move(pos));
            }
            CropDrag::Draw => {
                c[2] = x;
                c[3] = y;
            }
            CropDrag::Corner(cx_, cy) => {
                c[cx_] = x;
                c[cy] = y;
            }
        }
        // Keep the ratio while drawing or resizing.
        if self.crop_ratio != 0. && !matches!(drag, CropDrag::Move(_)) {
            let r = self.picture_rect();
            let w = (c[2] - c[0]).abs();
            let h =
                w * f32::from(r.size.width) / f32::from(r.size.height).max(1.) / self.crop_aspect();
            c[3] = c[1] + h * if c[3] >= c[1] { 1. } else { -1. };
        }
        self.crop_draft = Some(c);
        cx.notify();
    }

    pub(super) fn crop_up(&mut self, cx: &mut Context<Self>) {
        if self.crop_drag.take().is_none() {
            return;
        }
        let n = ordered(self.crop_draft.unwrap_or(self.crop_saved()));
        self.crop_draft = (n[2] - n[0] > 0.01 && n[3] - n[1] > 0.01).then_some(n);
        cx.notify();
    }

    pub(super) fn apply_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.crop_draft.take() {
            let full = c == [0., 0., 1., 1.];
            self.patch("切り抜き", window, cx, |e| {
                if full {
                    e.remove("crop");
                } else {
                    e.insert(
                        "crop".into(),
                        json!(c.map(|v| (v as f64 * 10000.).round() / 10000.)),
                    );
                }
            });
        }
        self.set_tool(Tool::Edit);
        cx.notify();
    }

    /// The box over the photo: the rest shaded, rule-of-thirds lines inside.
    pub(super) fn crop_overlay(&self) -> AnyElement {
        let r = self.picture_rect();
        let c = self.crop_now();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let at = |x: f32, y: f32| {
                    point(
                        r.origin.x + r.size.width * x,
                        r.origin.y + r.size.height * y,
                    )
                };
                let (tl, br) = (at(c[0], c[1]), at(c[2], c[3]));
                let shade = rgba(0x00000096);
                let full_br = at(1., 1.);
                for b in [
                    Bounds::from_corners(r.origin, point(full_br.x, tl.y)),
                    Bounds::from_corners(point(r.origin.x, br.y), full_br),
                    Bounds::from_corners(point(r.origin.x, tl.y), point(tl.x, br.y)),
                    Bounds::from_corners(point(br.x, tl.y), point(full_br.x, br.y)),
                ] {
                    window.paint_quad(fill(b, shade));
                }
                let (w, h) = (br.x - tl.x, br.y - tl.y);
                for i in 1..3 {
                    let t = i as f32 / 3.;
                    window.paint_quad(fill(
                        Bounds::new(point(tl.x + w * t, tl.y), size(px(1.), h)),
                        rgba(0xffffff59),
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(tl.x, tl.y + h * t), size(w, px(1.))),
                        rgba(0xffffff59),
                    ));
                }
                window.paint_quad(gpui::outline(
                    Bounds::from_corners(tl, br),
                    rgb(0xffffff),
                    gpui::BorderStyle::default(),
                ));
                for (x, y) in [(tl.x, tl.y), (br.x, tl.y), (tl.x, br.y), (br.x, br.y)] {
                    window.paint_quad(fill(
                        Bounds::new(point(x - px(4.), y - px(4.)), size(px(8.), px(8.))),
                        rgb(0xffffff),
                    ));
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(super) fn crop_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let turn = self.value("turn", 0.) as i64;
        let mut rows = Vec::new();
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(button("turn-left", "左に回転", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.crop_draft = None;
                        v.patch("回転", window, cx, |e| {
                            e.insert("turn".into(), json!((turn + 3) % 4));
                            e.remove("crop");
                        });
                    },
                )))
                .child(
                    button("turn-right", "右に回転", false).on_click(cx.listener(
                        move |v, _, window, cx| {
                            v.crop_draft = None;
                            v.patch("回転", window, cx, |e| {
                                e.insert("turn".into(), json!((turn + 1) % 4));
                                e.remove("crop");
                            });
                        },
                    )),
                )
                .into_any_element(),
        );
        let mut flips = div().flex().flex_row().gap_1();
        for (k, n) in [("flipX", "左右反転"), ("flipY", "上下反転")] {
            let on = self.photo.as_ref().is_some_and(|p| p.edits[k] == true);
            flips = flips.child(button(format!("flip-{k}"), n, on).on_click(cx.listener(
                move |v, _, window, cx| {
                    v.patch("反転", window, cx, |e| {
                        e.insert(k.into(), json!(!on));
                    });
                },
            )));
        }
        rows.push(flips.into_any_element());
        rows.push(
            div()
                .mt_2()
                .text_sm()
                .text_color(rgb(DIM()))
                .child("縦横比")
                .into_any_element(),
        );
        let mut ratios = div().flex().flex_row().flex_wrap().gap_1();
        for (i, (ratio, name)) in RATIOS.into_iter().enumerate() {
            let on = (ratio - self.crop_ratio).abs() < 1e-3;
            ratios = ratios.child(button(format!("ratio-{i}"), name, on).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.crop_ratio = ratio;
                    if ratio != 0. {
                        // Centre the largest box of that ratio, like the browser version.
                        let [w, h] = v.frame_size.map(|x| x as f32);
                        let r = if ratio < 0. {
                            1.
                        } else {
                            ratio * h / w.max(1.)
                        };
                        v.crop_draft = Some(if r > 1. {
                            [0., 0.5 - 0.5 / r, 1., 0.5 + 0.5 / r]
                        } else {
                            [0.5 - 0.5 * r, 0., 0.5 + 0.5 * r, 1.]
                        });
                    }
                    cx.notify();
                },
            )));
        }
        rows.push(ratios.into_any_element());
        rows.push(self.slider(spec("angle", "角度", -45., 45., 0.1, 0.), cx));
        rows.extend(self.crop_extras(cx));
        let boxed = self.draw.crop_view.is_empty()
            && !self
                .photo
                .as_ref()
                .is_some_and(|p| p.edits["cropQuad"].is_array());
        if boxed {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("写真をドラッグして範囲を指定します。範囲の内側をドラッグすると移動、角をドラッグすると大きさを変えます。")
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .mt_2()
                .child(
                    button("crop-reset", "リセット", false).on_click(cx.listener(
                        |v, _, window, cx| {
                            v.crop_draft = None;
                            v.crop_ratio = 0.;
                            v.patch("切り抜きリセット", window, cx, |e| {
                                for k in [
                                    "crop",
                                    "angle",
                                    "turn",
                                    "flipX",
                                    "flipY",
                                    "cropQuad",
                                    "contentScale",
                                    "canvas",
                                ] {
                                    e.remove(k);
                                }
                            });
                        },
                    )),
                )
                .child(
                    button("crop-clear", "範囲を解除", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.crop_draft = Some([0., 0., 1., 1.]);
                            v.crop_ratio = 0.;
                            cx.notify();
                        },
                    )),
                )
                .child(div().flex_1())
                .child(
                    button("crop-done", "完了", true)
                        .flex()
                        .flex_row()
                        .gap_1()
                        .items_center()
                        .child(icon("check", 14.).text_color(rgb(0xffffff)))
                        .bg(rgb(ACCENT()))
                        .on_click(cx.listener(|v, _, window, cx| v.apply_crop(window, cx))),
                )
                .into_any_element(),
        );
        rows
    }
}
