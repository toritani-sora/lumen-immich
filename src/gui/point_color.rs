//! ポイントカラー in the develop panel, as in the browser: click a colour on
//! the photo, then shift its hue, saturation and luminance. Each point is
//! stored in `pointColors` and developed by the engine.
use super::develop::spec;
use super::tools::{Tool, icon};
use super::{DIM, Lumen, button};
use gpui::{AnyElement, Context, MouseDownEvent, SharedString, Window, div, prelude::*, px, rgb};
use serde_json::{Value as V, json};

pub(super) const MAX: usize = 8;
/// The engine's inspection index for point i's range: VIEW + i.
pub(super) const VIEW: i64 = 1000;

/// The slider key of a point field: `point<i>.<field>`.
fn key(i: usize, field: &str) -> String {
    format!("point{i}.{field}")
}

pub(super) fn parse_point_key(key: &str) -> Option<(usize, &str)> {
    let rest = key.strip_prefix("point")?;
    let (i, field) = rest.split_once('.')?;
    Some((i.parse().ok()?, field))
}

pub(super) fn rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-6 {
        return [0., 0., l];
    }
    let s = if l > 0.5 {
        d / (2. - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6. } else { 0. }
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [(h * 60.).round() % 360., s, l]
}

/// The sampled colour as a swatch.
fn swatch_color(p: &V) -> gpui::Hsla {
    gpui::hsla(
        (p["hue"].as_f64().unwrap_or(0.) / 360.) as f32,
        p["sat"].as_f64().unwrap_or(0.5) as f32,
        p["lum"].as_f64().unwrap_or(0.5) as f32,
        1.,
    )
}

fn round3(v: f32) -> f64 {
    (v as f64 * 1000.).round() / 1000.
}

impl Lumen {
    pub(super) fn point_list(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["pointColors"].as_array().cloned())
            .unwrap_or_default()
    }

    pub(super) fn point_num(&self, i: usize, field: &str, def: f32) -> f32 {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["pointColors"][i][field].as_f64())
            .map(|v| v as f32)
            .unwrap_or(def)
    }

    /// Writes one field; the default value is left out.
    pub(super) fn point_put(&mut self, i: usize, field: &str, v: f64, def: f64) {
        if let Some(o) = self
            .photo
            .as_mut()
            .and_then(|p| p.edits.get_mut("pointColors"))
            .and_then(|a| a.get_mut(i))
            .and_then(V::as_object_mut)
        {
            if (v - def).abs() < 1e-9 {
                o.remove(field);
            } else {
                o.insert(field.into(), json!(v));
            }
        }
    }

    /// The render's inspection index while 範囲を表示 is on.
    pub(super) fn point_inspect(&self) -> Option<i64> {
        (self.tool == Tool::Edit && self.point_view && self.point_sel < self.point_list().len())
            .then(|| VIEW + self.point_sel as i64)
    }

    /// A click on the photo while choosing a colour.
    pub(super) fn point_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.point_pick {
            return false;
        }
        self.point_pick = false;
        let add = std::mem::take(&mut self.point_add);
        let Some(img) = self.last_rgb.clone() else {
            return true;
        };
        let r = self.picture_rect();
        let nx = f32::from(ev.position.x - r.origin.x) / f32::from(r.size.width).max(1.);
        let ny = f32::from(ev.position.y - r.origin.y) / f32::from(r.size.height).max(1.);
        if !(0. ..=1.).contains(&nx) || !(0. ..=1.).contains(&ny) {
            return true;
        }
        // A 5 × 5 average at the preview's own size, like the browser.
        let (w, h) = (img.width() as i64, img.height() as i64);
        let (cx0, cy0) = ((nx * (w - 1) as f32) as i64, (ny * (h - 1) as f32) as i64);
        let mut sum = [0f32; 3];
        let span = (w.max(h) / 420).max(1) * 2;
        let mut n = 0.;
        for j in [-span, -span / 2, 0, span / 2, span] {
            for i in [-span, -span / 2, 0, span / 2, span] {
                let p = img.get_pixel(
                    (cx0 + i).clamp(0, w - 1) as u32,
                    (cy0 + j).clamp(0, h - 1) as u32,
                );
                for c in 0..3 {
                    sum[c] += p[c] as f32 / 255.;
                }
                n += 1.;
            }
        }
        let [hue, sat, lum] = rgb_to_hsl(sum[0] / n, sum[1] / n, sum[2] / n);
        let sample = json!({"hue": hue, "sat": round3(sat), "lum": round3(lum)});
        let mut list = self.point_list();
        if add || list.is_empty() {
            if list.len() >= MAX {
                return true;
            }
            list.push(sample);
            self.point_sel = list.len() - 1;
        } else {
            let i = self.point_sel.min(list.len() - 1);
            if let (Some(o), Some(s)) = (list[i].as_object_mut(), sample.as_object()) {
                for (k, v) in s {
                    o.insert(k.clone(), v.clone());
                }
            }
        }
        self.sections.insert("point");
        self.patch("ポイントカラー", window, cx, |e| {
            e.insert("pointColors".into(), V::Array(list));
        });
        true
    }

    pub(super) fn point_panel(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let list = self.point_list();
        let n = self.point_sel.min(list.len().saturating_sub(1));
        let picking = self.point_pick && !self.point_add;
        let pick = button(
            "point-pick",
            if list.is_empty() {
                "色を選択"
            } else {
                "選び直す"
            },
            picking,
        )
        .on_click(cx.listener(|v, _, _, cx| {
            v.point_pick = !v.point_pick || v.point_add;
            v.point_add = false;
            v.picker = false;
            if v.point_pick {
                v.toast("調整したい色をクリックしてください");
            }
            cx.notify();
        }));
        if list.is_empty() {
            return vec![
                pick.into_any_element(),
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("写真の中の色をクリックすると、その色だけの色相・彩度・輝度を調整できます。")
                    .into_any_element(),
            ];
        }
        let mut dots = div().flex().flex_row().items_center().gap_1().py_1();
        for (i, p) in list.iter().enumerate() {
            let on = i == n;
            dots = dots.child(
                div()
                    .id(SharedString::from(format!("point-{i}")))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(if on { 20. } else { 16. }))
                            .rounded_full()
                            .bg(swatch_color(p))
                            .border_1()
                            .border_color(rgb(if on { 0xffffff } else { 0x777777 })),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.point_sel = i;
                        if v.point_view {
                            v.send_render(super::Want::Exact);
                        }
                        cx.notify();
                    })),
            );
        }
        if list.len() < MAX {
            dots = dots.child(
                div()
                    .id("point-add")
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .when(self.point_add, |d| d.bg(rgb(super::ACCENT())))
                    .child(icon("plus", 14.).text_color(rgb(super::TEXT())))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.point_add = !v.point_add;
                        v.point_pick = v.point_add;
                        v.picker = false;
                        if v.point_add {
                            v.toast("追加する色をクリックしてください");
                        }
                        cx.notify();
                    })),
            );
        }
        dots = dots
            .child(div().flex_1())
            .child(
                button("point-view", "範囲を表示", self.point_view).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.point_view = !v.point_view;
                        v.send_render(super::Want::Exact);
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .id("point-remove")
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(super::BTN_HOVER())))
                    .child(icon("trash-2", 14.).text_color(rgb(super::TEXT())))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        let mut list = v.point_list();
                        if n < list.len() {
                            list.remove(n);
                        }
                        v.point_sel = n.saturating_sub(1);
                        if list.is_empty() {
                            v.point_view = false;
                        }
                        v.patch("ポイントカラーを削除", window, cx, |e| {
                            if list.is_empty() {
                                e.remove("pointColors");
                            } else {
                                e.insert("pointColors".into(), V::Array(list));
                            }
                        });
                    })),
            );
        let mut rows = vec![dots.into_any_element(), pick.into_any_element()];
        for (field, name, def) in [
            ("hueShift", "色相", 0.),
            ("satShift", "彩度", 0.),
            ("lumShift", "輝度", 0.),
        ] {
            rows.push(self.slider(spec(key(n, field), name, -100., 100., 1., def), cx));
        }
        rows.push(
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .pt_1()
                .child("範囲")
                .into_any_element(),
        );
        for (field, name, def) in [
            ("hueRange", "色相の範囲", 30.),
            ("satRange", "彩度の範囲", 50.),
            ("lumRange", "輝度の範囲", 50.),
        ] {
            rows.push(self.slider(spec(key(n, field), name, 0., 100., 1., def), cx));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_hsl() {
        assert_eq!(parse_point_key(&key(3, "satShift")), Some((3, "satShift")));
        assert_eq!(parse_point_key("pointless"), None);
        let [h, s, l] = rgb_to_hsl(0.2, 0.4, 0.9);
        assert!((h - 223.).abs() < 1. && s > 0.7 && (l - 0.55).abs() < 0.01);
        assert_eq!(rgb_to_hsl(0.5, 0.5, 0.5), [0., 0., 0.5]);
    }
}
