//! Live measurements of the GPUI editor, from the same `rust/meters` code as
//! the browser: clipping markers, focus peaking, the
//! vectorscope and the white-balance eyedropper.
use super::tools::Tool;
use super::{Lumen, Want, render::bgra_rgba};
use gpui::{
    AnyElement, Context, MouseDownEvent, ObjectFit, RenderImage, Window, div, img, prelude::*, px,
    rgb,
};
use image::RgbImage;
use serde_json::json;
use std::sync::Arc;

use super::meters;

/// Copies the frame into the meters buffer and returns its width.
fn load(img: &RgbImage) -> usize {
    let n = img.as_raw().len() / 3 * 4;
    let ptr = meters::prepare(n);
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: `prepare` sized the buffer to exactly `n` bytes.
    let dst = unsafe { std::slice::from_raw_parts_mut(ptr, n) };
    for (d, c) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(img.as_raw().as_chunks::<3>().0)
    {
        d.copy_from_slice(&[c[0], c[1], c[2], 255]);
    }
    img.width() as usize
}

fn read_back(w: u32, h: u32) -> Arc<RenderImage> {
    let n = w as usize * h as usize * 4;
    let ptr = meters::prepare(n);
    // SAFETY: same length as the frame that was loaded.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, n) };
    bgra_rgba(w, h, bytes)
}

fn clip_image(img: &RgbImage, shadows: bool, highlights: bool) -> Arc<RenderImage> {
    load(img);
    meters::clipping(u32::from(shadows), u32::from(highlights));
    read_back(img.width(), img.height())
}

fn peak_image(img: &RgbImage) -> Arc<RenderImage> {
    let w = load(img);
    meters::peaking(w, 48);
    read_back(img.width(), img.height())
}

fn vector_image(img: &RgbImage) -> Arc<RenderImage> {
    load(img);
    let ptr = meters::vectorscope();
    // SAFETY: the scope buffer is 512 x 160 RGBA.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, 512 * 160 * 4) };
    bgra_rgba(512, 160, bytes)
}

/// How readily the dust view shows a difference, 0–100.
pub(super) const SPOT_LEVEL: &str = "ui.spots";

/// Dust shows as white dots on black: what differs from its surroundings, on
/// a copy at most 1400 pixels wide or high as in the browser.
fn spot_picture(img: &RgbImage, level: f32) -> Arc<RenderImage> {
    let k = (1400. / img.width().max(img.height()).max(1) as f32).min(1.);
    let side = |v: u32| ((v as f32 * k).round() as u32).max(8);
    let (w, h) = (side(img.width()), side(img.height()));
    let small = image::imageops::thumbnail(img, w, h);
    let (w, h) = (w as usize, h as usize);
    let grey: Vec<f32> = small
        .pixels()
        .map(|p| 0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2]))
        .collect();
    let r = ((w.max(h) as f32 * 0.006).round() as usize).max(3);
    // The mean of 2r + 1 values along `len` of them, `step` apart.
    let mean = |from: &[f32], to: &mut [f32], len: usize, rows: usize, step: usize, row: usize| {
        for j in 0..rows {
            let at = |i: usize| from[j * row + i.min(len - 1) * step];
            let mut sum = at(0) * r as f32 + (0..=r).map(at).sum::<f32>();
            for i in 0..len {
                to[j * row + i * step] = sum / (2 * r + 1) as f32;
                sum += at(i + r + 1) - at(i.saturating_sub(r));
            }
        }
    };
    let (mut a, mut b) = (grey.clone(), vec![0.; w * h]);
    for _ in 0..2 {
        mean(&a, &mut b, w, h, 1, w);
        mean(&b, &mut a, h, w, w, 1);
    }
    let gain = 6. + level * 0.5;
    let bytes: Vec<u8> = grey
        .iter()
        .zip(&a)
        .flat_map(|(g, m)| {
            let v = (((g - m).abs() - 1.) * gain).clamp(0., 255.) as u8;
            [v, v, v, 255]
        })
        .collect();
    bgra_rgba(w as u32, h as u32, &bytes)
}

/// Scope kinds under the histogram: the hue strip, then the browser's colour
/// page scopes (`color_scope` modes).
pub(super) const SCOPES: [(&str, Option<u32>); 5] = [
    ("色相", None),
    ("パレード", Some(0)),
    ("波形", Some(1)),
    ("RGB 波形", Some(3)),
    ("ベクトル", Some(2)),
];

/// A parade, waveform or vectorscope of the frame, measured on a copy at most
/// 768 pixels wide as in the browser.
fn color_scope_image(img: &RgbImage, mode: u32) -> Option<Arc<RenderImage>> {
    let small;
    let src = if img.width() > 768 {
        let h = (img.height() as u64 * 768 / img.width() as u64).max(1) as u32;
        small = image::imageops::thumbnail(img, 768, h);
        &small
    } else {
        img
    };
    let w = load(src);
    let ptr = meters::color_scope(w, mode);
    if ptr.is_null() {
        return None;
    }
    let out_w = if mode == 2 { 256 } else { 768 };
    // SAFETY: the scope buffer is out_w x 256 RGBA.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, out_w * 256 * 4) };
    Some(bgra_rgba(out_w as u32, 256, bytes))
}

/// Warm/cool and tint offsets, each -100..100, around a point.
fn neutral(img: &RgbImage, at: [f32; 2]) -> (f64, f64) {
    let w = load(img);
    let v = meters::neutral(w, at[0] as i32, at[1] as i32);
    ((v >> 8) as f64 - 100., (v & 255) as f64 - 100.)
}

fn toggle(id: &'static str, name: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    toggle_owned(id, name, on)
}

fn toggle_owned(
    id: impl Into<gpui::SharedString>,
    name: &'static str,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2()
        .py(px(2.))
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .bg(super::theme::control_colors(on).0)
        .hover(move |s| s.bg(super::theme::control_colors(on).1))
        .when(super::theme::STYLE_NOW() == super::theme::GLASS, |d| {
            d.rounded_full()
                .text_color(rgb(super::theme::control_colors(on).2))
        })
        .child(name)
}

impl Lumen {
    /// Redraws the overlay and the scope for the latest exact frame.
    pub(super) fn refresh_overlay(&mut self, cx: &mut Context<Self>) {
        let clip = self.clip_lo || self.clip_hi;
        let take = |o: &mut Option<Arc<RenderImage>>, cx: &mut Context<Self>| {
            if let Some(old) = o.take() {
                cx.drop_image(old, None);
            }
        };
        take(&mut self.overlay, cx);
        take(&mut self.scope_image, cx);
        take(&mut self.page_scope_image, cx);
        let Some(rgb) = self.last_rgb.clone() else {
            return;
        };
        if self.peaking {
            self.overlay = Some(peak_image(&rgb));
        } else if clip {
            self.overlay = Some(clip_image(&rgb, self.clip_lo, self.clip_hi));
        }
        if self.color_page_on() {
            self.page_scope_image = match SCOPES[self.page_scope].1 {
                None => Some(vector_image(&rgb)),
                Some(mode) => color_scope_image(&rgb, mode),
            };
        }
        if self.scope {
            self.scope_image = match SCOPES[self.scope_mode].1 {
                None => Some(vector_image(&rgb)),
                Some(mode) => color_scope_image(&rgb, mode),
            };
        }
    }

    pub(super) fn toggle_peaking(&mut self, cx: &mut Context<Self>) {
        if self.photo.is_none() {
            return;
        }
        self.peaking = !self.peaking;
        if self.peaking {
            self.clip_lo = false;
            self.clip_hi = false;
            self.grid = false;
            self.toast("緑は明暗差の大きい輪郭です。ピントの目安に使えます。");
        }
        self.refresh_overlay(cx);
    }

    /// Whether the overlay belongs on the stage with the current tool.
    pub(super) fn overlay_shown(&self) -> Option<Arc<RenderImage>> {
        let show = if self.peaking {
            matches!(
                self.tool,
                Tool::Edit | Tool::Info | Tool::History | Tool::Presets | Tool::Grade
            )
        } else {
            self.tool == Tool::Edit
        };
        self.overlay.clone().filter(|_| show && !self.show_before)
    }

    /// Draws the picture that makes dust easy to see, while it is asked for.
    pub(super) fn refresh_spots(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.draw.spot_image.take() {
            cx.drop_image(old, None);
        }
        if self.draw.spots && self.tool == Tool::Heal {
            let level = self.value(SPOT_LEVEL, 50.);
            self.draw.spot_image = self.last_rgb.as_ref().map(|i| spot_picture(i, level));
        }
    }

    /// The overlay laid over the picture: the same place as the picture.
    pub(super) fn overlay_layer(&self, zoomed: bool) -> Option<AnyElement> {
        let spots = self.draw.spot_image.clone();
        let o = spots
            .filter(|_| self.tool == Tool::Heal && !self.show_before)
            .or_else(|| self.overlay_shown())?;
        Some(if zoomed {
            let r = self.picture_rect();
            let s = self.stage_bounds.get().origin;
            div()
                .absolute()
                .left(r.origin.x - s.x)
                .top(r.origin.y - s.y)
                .w(r.size.width)
                .h(r.size.height)
                .child(img(o).size_full())
                .into_any_element()
        } else {
            div()
                .absolute()
                .inset_0()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .child(img(o).size_full().object_fit(ObjectFit::Contain))
                .into_any_element()
        })
    }

    /// The eyedropper: makes the clicked point neutral.
    pub(super) fn picker_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.picker {
            return false;
        }
        self.picker = false;
        let Some(img) = self.last_rgb.clone() else {
            return true;
        };
        let r = self.picture_rect();
        let nx = f32::from(ev.position.x - r.origin.x) / f32::from(r.size.width).max(1.);
        let ny = f32::from(ev.position.y - r.origin.y) / f32::from(r.size.height).max(1.);
        if !(0. ..=1.).contains(&nx) || !(0. ..=1.).contains(&ny) {
            return true;
        }
        let (t, q) = neutral(&img, [nx * img.width() as f32, ny * img.height() as f32]);
        let p = self.photo.as_ref().map(|p| p.v.clone()).unwrap_or_default();
        let kelvin = self.value("tempKelvin", 0.) as f64;
        let temp = self.value("temp", 0.) as f64;
        let use_kelvin =
            kelvin != 0. || (p["raw"] == true && p["wb"]["scale"] == "kelvin" && temp == 0.);
        let shot = p["wb"]["temp"].as_f64().unwrap_or(6500.);
        self.patch("ホワイトバランス", window, cx, |e| {
            if use_kelvin {
                let k0 = if kelvin > 0. { kelvin } else { shot };
                e.insert(
                    "tempKelvin".into(),
                    json!((k0 + t * 38.).clamp(2000., 15000.).round()),
                );
            } else {
                e.insert("temp".into(), json!((temp + t).clamp(-100., 100.)));
            }
            e.insert("tint".into(), json!(q));
        });
        self.toast("ホワイトバランスを設定しました");
        true
    }

    /// The vectorscope in place of the histogram, and the toggles under it.
    pub(super) fn meter_controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_row().flex_wrap().gap_1().py_1();
        if !self.scope {
            row = row
                .child(
                    toggle("clip-lo", "▲ 暗部", self.clip_lo).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.clip_lo = !v.clip_lo;
                            v.peaking = false;
                            v.refresh_overlay(cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    toggle("clip-hi", "▲ 明部", self.clip_hi).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.clip_hi = !v.clip_hi;
                            v.peaking = false;
                            v.refresh_overlay(cx);
                            cx.notify();
                        },
                    )),
                );
        }
        row.child(
            toggle("scope", "スコープ", self.scope).on_click(cx.listener(|v, _, _, cx| {
                v.scope = !v.scope;
                v.refresh_overlay(cx);
                cx.notify();
            })),
        )
        .child(
            toggle("peaking", "ピントの輪郭", self.peaking).on_click(cx.listener(|v, _, _, cx| {
                v.toggle_peaking(cx);
                cx.notify();
            })),
        )
        .when(self.scope, |d| {
            d.children(SCOPES.iter().enumerate().map(|(i, (name, _))| {
                toggle_owned(format!("scope-{i}"), name, self.scope_mode == i).on_click(
                    cx.listener(move |v, _, _, cx| {
                        v.scope_mode = i;
                        v.refresh_overlay(cx);
                        cx.notify();
                    }),
                )
            }))
        })
        .into_any_element()
    }

    pub(super) fn scope_view(&self) -> Option<AnyElement> {
        if !self.scope {
            return None;
        }
        let hue = SCOPES[self.scope_mode].1.is_none();
        let vector = SCOPES[self.scope_mode].1 == Some(2);
        let fit = if vector {
            ObjectFit::Contain
        } else {
            ObjectFit::Fill
        };
        Some(
            div()
                .h(px(if hue { 72. } else { 150. }))
                .flex_none()
                .w_full()
                .relative()
                .rounded_md()
                .bg(rgb(0x141416))
                .overflow_hidden()
                .children(self.scope_image.clone().map(|i| {
                    // An image keeps its own aspect ratio over `size_full`,
                    // so the square vectorscope gets an exact size.
                    let pic = if vector {
                        img(i).size(px(150.))
                    } else {
                        img(i).size_full().object_fit(fit)
                    };
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .child(pic)
                }))
                // Quarter lines on the waveforms, as the browser draws them.
                .when(!hue && !vector, |d| {
                    d.children((1..4).map(|k| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(gpui::relative(k as f32 / 4.))
                            .h(px(1.))
                            .bg(gpui::rgba(0xc5c9ce30))
                    }))
                })
                .into_any_element(),
        )
    }

    pub(super) fn picker_button(&self, cx: &mut Context<Self>) -> AnyElement {
        toggle("wb-picker", "スポイト", self.picker)
            .on_click(cx.listener(|v, _, _, cx| {
                v.picker = !v.picker;
                if v.picker {
                    v.toast("写真の白またはグレーの部分をクリックします");
                    if v.last_rgb.is_none() {
                        v.send_render(Want::Exact);
                    }
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
