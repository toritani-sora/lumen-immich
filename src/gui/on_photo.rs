//! Develop controls that are used on the photo or the histogram instead of a
//! slider: dragging a tone or a colour up and down, dragging the histogram,
//! and the straight lines of the guided Upright correction. As in the browser.
use super::develop::{BAND_HUES, spec};
use super::point_color::rgb_to_hsl;
use super::tools::Tool;
use super::{DIM, Lumen, Msg, Want, button};
use gpui::{
    AnyElement, Bounds, Context, MouseDownEvent, PathBuilder, Pixels, Point, Window, canvas, div,
    point, prelude::*, px, rgb,
};
use serde_json::{Value as V, json};
use std::{cell::Cell, rc::Rc};

/// A drag on the photo or the histogram that moves sliders.
struct Pull {
    from: Point<Pixels>,
    /// Edit keys with their value at the start and how far they follow.
    moves: Vec<(String, f32, f32)>,
    /// How far a value goes, and the smallest change.
    limit: f32,
    step: f32,
    sideways: bool,
    name: &'static str,
}

#[derive(Default)]
pub(super) struct OnPhoto {
    /// What dragging on the photo changes: "tone", "hue", "sat", "lum", "bw",
    /// or nothing.
    pub target: &'static str,
    pull: Option<Pull>,
    /// Lines are drawn on the photo as it was taken.
    pub guides: bool,
    guide: Option<[f32; 4]>,
    pub hist_bounds: Rc<Cell<Bounds<Pixels>>>,
}

/// Settings that move the picture; guides are drawn without them.
pub(super) const FRAMING: [&str; 17] = [
    "upright",
    "crop",
    "cropQuad",
    "contentScale",
    "canvas",
    "angle",
    "turn",
    "flipX",
    "flipY",
    "vertical",
    "horizontal",
    "aspect",
    "scale",
    "offsetX",
    "offsetY",
    "layers",
    "heal",
];

const UPRIGHT: [(&str, &str); 6] = [
    ("", "オフ"),
    ("auto", "自動"),
    ("level", "水平のみ"),
    ("vertical", "垂直"),
    ("full", "フル"),
    ("guided", "ガイド"),
];

/// The two colour bands a hue lies between, with their shares.
fn bands_of(hue: f32) -> [(usize, f32); 2] {
    let i = BAND_HUES.iter().rposition(|&h| h <= hue).unwrap_or(0);
    let next = (i + 1) % 8;
    let to = if next == 0 { 360. } else { BAND_HUES[next] };
    let t = (hue - BAND_HUES[i]) / (to - BAND_HUES[i]);
    [(i, 1. - t), (next, t)]
}

impl Lumen {
    /// The colour under the pointer, averaged over 5 × 5 points of the
    /// preview: red, green and blue, 0–1.
    pub(super) fn sample_photo(&self, pos: Point<Pixels>) -> Option<[f32; 3]> {
        let img = self.last_rgb.as_ref()?;
        let r = self.picture_rect();
        let nx = f32::from(pos.x - r.origin.x) / f32::from(r.size.width).max(1.);
        let ny = f32::from(pos.y - r.origin.y) / f32::from(r.size.height).max(1.);
        if !(0. ..=1.).contains(&nx) || !(0. ..=1.).contains(&ny) {
            return None;
        }
        let (w, h) = (img.width() as i64, img.height() as i64);
        let (x, y) = ((nx * (w - 1) as f32) as i64, (ny * (h - 1) as f32) as i64);
        let span = (w.max(h) / 420).max(1);
        let mut sum = [0f32; 3];
        for j in -2..=2 {
            for i in -2..=2 {
                let p = img.get_pixel(
                    (x + i * span).clamp(0, w - 1) as u32,
                    (y + j * span).clamp(0, h - 1) as u32,
                );
                for c in 0..3 {
                    sum[c] += p[c] as f32 / 255.;
                }
            }
        }
        Some(sum.map(|v| v / 25.))
    }

    pub(super) fn rest_on_photo(&mut self) {
        self.on_photo.target = "";
        self.on_photo.pull = None;
        self.on_photo.guides = false;
        self.on_photo.guide = None;
    }

    /// A button that starts or ends dragging on the photo.
    pub(super) fn target_button(
        &mut self,
        what: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let on = self.on_photo.target == what;
        button(format!("target-{what}"), name, on).on_click(cx.listener(move |v, _, _, cx| {
            v.on_photo.target = if on { "" } else { what };
            v.picker = false;
            v.point_pick = false;
            if !on {
                v.toast("写真の上を上下にドラッグすると、その部分の調整が変わります");
            }
            cx.notify();
        }))
    }

    pub(super) fn on_photo_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if self.tool != Tool::Edit || self.photo.is_none() {
            return false;
        }
        if self.on_photo.guides {
            let [x, y] = self.photo_norm(ev.position);
            self.on_photo.guide = Some([x, y, x, y]);
            cx.notify();
            return true;
        }
        let target = self.on_photo.target;
        if target.is_empty() {
            return false;
        }
        let Some([r, g, b]) = self.sample_photo(ev.position) else {
            return true;
        };
        let [hue, sat, lum] = rgb_to_hsl(r, g, b);
        let mut moves = Vec::new();
        if target == "tone" {
            let below = [
                ("paraSplitShadows", 25.),
                ("paraSplitMid", 50.),
                ("paraSplitHighlights", 75.),
            ]
            .iter()
            .filter(|(k, def)| lum * 100. >= self.value(k, *def))
            .count();
            let key = ["paraShadows", "paraDarks", "paraLights", "paraHighlights"][below];
            moves.push((key.to_owned(), self.value(key, 0.), 0.5));
        } else {
            if sat < 0.04 {
                self.toast("色のある部分をドラッグしてください");
                return true;
            }
            let bands = bands_of(hue);
            self.color_band = bands[usize::from(bands[1].1 > 0.5)].0;
            for (i, share) in bands {
                if share > 0.12 {
                    let key = format!("{target}{i}");
                    let v = self.value(&key, 0.);
                    moves.push((key, v, share * 0.5));
                }
            }
        }
        self.begin();
        self.on_photo.pull = Some(Pull {
            from: ev.position,
            moves,
            limit: 100.,
            step: 1.,
            sideways: false,
            name: match target {
                "tone" => "トーンカーブ",
                "hue" => "色相",
                "sat" => "彩度",
                "lum" => "輝度",
                _ => "白黒ミックス",
            },
        });
        true
    }

    /// A press on the histogram: its five parts are the five tone sliders.
    pub(super) fn histogram_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.photo.is_none() {
            return;
        }
        let b = self.on_photo.hist_bounds.get();
        let x = f32::from(ev.position.x - b.origin.x) / f32::from(b.size.width).max(1.);
        let (key, name) = [
            ("blacks", "黒レベル"),
            ("shadows", "シャドウ"),
            ("exposure", "露光量"),
            ("highlights", "ハイライト"),
            ("whites", "白レベル"),
        ][((x * 5.) as usize).min(4)];
        let exposure = key == "exposure";
        self.begin();
        self.on_photo.pull = Some(Pull {
            from: ev.position,
            moves: vec![(
                key.into(),
                self.value(key, 0.),
                if exposure { 0.025 } else { 0.75 },
            )],
            limit: if exposure { 5. } else { 100. },
            step: if exposure { 0.01 } else { 1. },
            sideways: true,
            name,
        });
        cx.notify();
    }

    /// The slider the histogram is moving, for the note on it.
    pub(super) fn histogram_note(&self) -> Option<String> {
        let p = self.on_photo.pull.as_ref().filter(|p| p.sideways)?;
        let v = self.value(&p.moves[0].0, 0.);
        Some(if p.step < 1. {
            format!("{}　{v:+.2}", p.name)
        } else {
            format!("{}　{v:+.0}", p.name)
        })
    }

    pub(super) fn on_photo_busy(&self) -> bool {
        self.on_photo.pull.is_some() || self.on_photo.guide.is_some()
    }

    pub(super) fn on_photo_move(
        &mut self,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on_photo.guide.is_some() {
            let [x, y] = self.photo_norm(pos);
            if let Some(g) = &mut self.on_photo.guide {
                g[2] = x;
                g[3] = y;
            }
            cx.notify();
            return;
        }
        let Some(p) = &self.on_photo.pull else { return };
        let d = f32::from(if p.sideways {
            pos.x - p.from.x
        } else {
            p.from.y - pos.y
        });
        let new: Vec<(String, V)> = p
            .moves
            .iter()
            .map(|(key, from, share)| {
                let v = (from + d * share).clamp(-p.limit, p.limit);
                let v = (v as f64 / p.step as f64).round();
                let v = if p.step < 1. {
                    json!(v / 100.)
                } else {
                    json!(v as i64)
                };
                (key.clone(), v)
            })
            .collect();
        if let Some(e) = self.photo.as_mut().and_then(|p| p.edits.as_object_mut()) {
            for (key, v) in new {
                if v.as_f64() == Some(0.) {
                    e.remove(&key);
                } else {
                    e.insert(key, v);
                }
            }
        }
        self.sync_sliders(window, cx);
        self.send_render(Want::Live);
        cx.notify();
    }

    pub(super) fn on_photo_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.on_photo.guide.take() {
            if (g[2] - g[0]).hypot(g[3] - g[1]) > 0.03 {
                let mut guides = self.guides();
                guides.push(json!(g.map(|v| (v as f64 * 1e5).round() / 1e5)));
                let extra = guides.len().saturating_sub(4);
                guides.drain(..extra);
                self.set_guides(guides, "ガイド", window, cx);
            }
            cx.notify();
            return;
        }
        if let Some(p) = self.on_photo.pull.take() {
            self.commit(p.name);
            cx.notify();
        }
    }

    // ----- Upright ---------------------------------------------------------

    fn guides(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["upright"]["guides"].as_array().cloned())
            .unwrap_or_default()
    }

    fn set_guides(
        &mut self,
        guides: Vec<V>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.patch(name, window, cx, |e| {
            e.insert(
                "upright".into(),
                json!({"mode": "guided", "guides": guides}),
            );
        });
    }

    fn set_upright(&mut self, mode: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.on_photo.guides = mode == "guided";
        match mode {
            "" => self.patch("自動補正（Upright）", window, cx, |e| {
                e.remove("upright");
            }),
            "guided" => {
                let guides = self.guides();
                self.set_guides(guides, "自動補正（Upright）", window, cx);
            }
            _ => {
                let Some(p) = &self.photo else { return };
                let (s, id) = (self.s.clone(), p.id.clone());
                let (photo, edits) = (p.v.clone(), p.edits.clone());
                self.busy = Some("写真の直線を調べています".into());
                self.job(move || Msg::Upright {
                    id,
                    result: s.upright(&photo, &edits, mode),
                });
            }
        }
        cx.notify();
    }

    pub(super) fn on_upright(
        &mut self,
        id: &str,
        result: anyhow::Result<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        let v = match result {
            Ok(v) => v,
            Err(e) => return self.toast(e.to_string()),
        };
        if self.photo.as_ref().is_none_or(|p| p.id != id) {
            return;
        }
        self.patch("自動補正（Upright）", window, cx, |e| {
            e.insert("upright".into(), v["upright"].clone());
        });
        if v["weak"] == true {
            self.toast("直線が少ないため、補正は控えめです。「ガイド」で線を指定できます。");
        }
    }

    pub(super) fn upright_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mode = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["upright"]["mode"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let mut buttons = div().flex().flex_row().flex_wrap().gap_1().py_1();
        for (id, name) in UPRIGHT {
            buttons = buttons.child(
                button(format!("upright-{id}"), name, mode == id)
                    .on_click(cx.listener(move |v, _, window, cx| v.set_upright(id, window, cx))),
            );
        }
        let small = |t: String| {
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child(t)
                .into_any_element()
        };
        let mut rows = vec![
            small("自動補正（Upright）".into()),
            buttons.into_any_element(),
        ];
        if mode != "guided" {
            return rows;
        }
        let n = self.guides().len();
        let on = self.on_photo.guides;
        rows.push(small(
            "まっすぐにしたい線を、写真の上で 2 本以上なぞります（最大 4 本）。".into(),
        ));
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    button("guide-pick", if on { "完了" } else { "ガイドを引く" }, on).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.on_photo.guides = !on;
                            v.send_render(Want::Exact);
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    button("guide-undo", "1 本戻す", false).on_click(cx.listener(
                        |v, _, window, cx| {
                            let mut guides = v.guides();
                            if guides.pop().is_some() {
                                v.set_guides(guides, "ガイドを削除", window, cx);
                            }
                        },
                    )),
                )
                .child(small(format!("{n} / 4")))
                .into_any_element(),
        );
        rows
    }

    /// The guides over the photo while they are drawn.
    pub(super) fn guide_overlay(&self) -> Option<AnyElement> {
        if !self.on_photo.guides || self.tool != Tool::Edit {
            return None;
        }
        let r = self.picture_rect();
        let lines: Vec<[f32; 4]> = self
            .guides()
            .iter()
            .map(|g| std::array::from_fn(|k| g[k].as_f64().unwrap_or(0.) as f32))
            .chain(self.on_photo.guide)
            .collect();
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let at = |x: f32, y: f32| {
                        point(
                            r.origin.x + r.size.width * x,
                            r.origin.y + r.size.height * y,
                        )
                    };
                    for [x0, y0, x1, y1] in &lines {
                        let mut path = PathBuilder::stroke(px(2.));
                        path.move_to(at(*x0, *y0));
                        path.line_to(at(*x1, *y1));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(0xffd34d));
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }

    /// The parametric curve under the point curve.
    pub(super) fn parametric_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![
            self.target_button("tone", "写真上で調整", cx)
                .text_center()
                .into_any_element(),
            div()
                .pt_2()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("パラメトリック")
                .into_any_element(),
        ];
        for (key, name, min, max, def) in [
            ("paraHighlights", "ハイライト", -100., 100., 0.),
            ("paraLights", "ライト", -100., 100., 0.),
            ("paraDarks", "ダーク", -100., 100., 0.),
            ("paraShadows", "シャドウ", -100., 100., 0.),
            ("paraSplitShadows", "境界：シャドウ", 10., 70., 25.),
            ("paraSplitMid", "境界：中間調", 20., 80., 50.),
            ("paraSplitHighlights", "境界：ハイライト", 30., 90., 75.),
            ("curveSaturation", "彩度の変化を残す", 0., 100., 100.),
        ] {
            rows.push(self.slider(spec(key, name, min, max, 1., def), cx));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hue_is_shared_between_its_neighbours() {
        assert_eq!(bands_of(0.), [(0, 1.), (1, 0.)]);
        assert_eq!(bands_of(45.), [(1, 0.5), (2, 0.5)]);
        // Past magenta the next band is red again.
        assert_eq!(bands_of(330.), [(7, 0.5), (0, 0.5)]);
    }
}
