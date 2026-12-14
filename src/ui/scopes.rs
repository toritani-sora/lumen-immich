//! Live measurements, shared with the browser UI (the same `rust/meters` code):
//! clipping markers, focus peaking, the vectorscope and the white-balance picker.
use super::{Lumen, Tool, icons, meters};
use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, RichText, Sense, Stroke, TextureOptions, pos2, vec2,
};
use serde_json::json;

/// Copies the frame into the meters buffer and returns its width.
fn load(img: &ColorImage) -> usize {
    let n = img.pixels().len() * 4;
    let ptr = meters::prepare(n);
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: `prepare` sized the buffer to exactly `n` bytes.
    let dst = unsafe { std::slice::from_raw_parts_mut(ptr, n) };
    for (d, c) in dst.chunks_exact_mut(4).zip(img.pixels()) {
        d.copy_from_slice(&[c.r(), c.g(), c.b(), 255]);
    }
    img.resolution()[0]
}

fn read_back(size: [usize; 2]) -> ColorImage {
    let n = size[0] * size[1] * 4;
    let ptr = meters::prepare(n);
    // SAFETY: same length as the frame that was loaded.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, n) };
    ColorImage::from_rgba_unmultiplied(size, bytes)
}

pub(crate) fn clip_image(img: &ColorImage, shadows: bool, highlights: bool) -> ColorImage {
    load(img);
    meters::clipping(u32::from(shadows), u32::from(highlights));
    read_back(img.resolution())
}

pub(crate) fn peak_image(img: &ColorImage) -> ColorImage {
    let w = load(img);
    meters::peaking(w, 48);
    read_back(img.resolution())
}

pub(crate) fn vector_image(img: &ColorImage) -> ColorImage {
    load(img);
    let ptr = meters::vectorscope();
    // SAFETY: the scope buffer is 512 x 160 RGBA.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, 512 * 160 * 4) };
    ColorImage::from_rgba_unmultiplied([512, 160], bytes)
}

/// Warm/cool and tint offsets, each -100..100, around a point or the whole frame.
pub(crate) fn neutral(img: &ColorImage, at: Option<[f32; 2]>) -> (f64, f64) {
    let w = load(img);
    let (x, y) = at.map_or((-1, -1), |p| (p[0] as i32, p[1] as i32));
    let v = meters::neutral(w, x, y);
    ((v >> 8) as f64 - 100., (v & 255) as f64 - 100.)
}

impl Lumen {
    /// Keeps the latest frame while a measurement needs it, and redraws the
    /// overlay and scope textures for it.
    pub(crate) fn keep_frame(&mut self, img: &ColorImage) {
        let clip = self.clip_lo || self.clip_hi;
        if !(clip || self.peaking || self.scope || self.picker) {
            self.frame = None;
            self.overlay = None;
            return;
        }
        self.frame = Some(img.clone());
        let o = if self.peaking {
            Some(peak_image(img))
        } else if clip {
            Some(clip_image(img, self.clip_lo, self.clip_hi))
        } else {
            None
        };
        self.overlay = o.map(|o| self.ctx.load_texture("overlay", o, TextureOptions::NEAREST));
        self.scope_tex = self.scope.then(|| {
            self.ctx
                .load_texture("scope", vector_image(img), TextureOptions::LINEAR)
        });
    }

    /// Redo the overlay textures from the frame already held (after a toggle).
    pub(crate) fn refresh_overlay(&mut self) {
        match self.frame.clone() {
            Some(img) => self.keep_frame(&img),
            None => self.request_render(false),
        }
    }

    pub(crate) fn toggle_peaking(&mut self) {
        if self.photo.is_none() {
            return;
        }
        self.peaking = !self.peaking;
        if self.peaking {
            self.clip_lo = false;
            self.clip_hi = false;
            self.grid = false;
            self.toast("緑は明暗差の大きい輪郭です。ピントの目安に使えます。");
        } else {
            self.overlay = None;
        }
        self.refresh_overlay();
    }

    pub(crate) fn draw_overlay(&self, ui: &egui::Ui, rect: Rect) {
        let Some(o) = &self.overlay else { return };
        let show = if self.peaking {
            matches!(
                self.tool,
                Tool::Edit | Tool::Info | Tool::History | Tool::Presets
            )
        } else {
            self.tool == Tool::Edit
        };
        if show {
            ui.painter().image(
                o.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }

    /// The eyedropper: make the clicked point neutral.
    pub(crate) fn pick_neutral(&mut self, point: [f32; 2]) {
        self.picker = false;
        let Some(img) = self.frame.clone() else {
            return;
        };
        let at = [point[0] * img.resolution()[0] as f32, point[1] * img.resolution()[1] as f32];
        let (t, q) = neutral(&img, Some(at));
        let p = self.photo.as_ref().map(|p| p.v.clone()).unwrap_or_default();
        let kelvin = self.value("tempKelvin", 0.);
        let temp = self.value("temp", 0.);
        let use_kelvin = kelvin != 0.
            || (p["raw"] == true
                && p["wb"]["scale"] == "kelvin"
                && self.value("ai", 0.) <= 0.
                && temp == 0.);
        let shot = p["wb"]["temp"].as_f64().unwrap_or(6500.);
        self.patch("ホワイトバランス", |e| {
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
        self.refresh_overlay();
    }

    /// Histogram (or vectorscope) with clipping toggles. Dragging across the
    /// histogram changes the tone region under the pointer, as in the browser UI.
    pub(crate) fn hist_panel(&mut self, ui: &mut egui::Ui) {
        const REGIONS: [(&str, &str, f64); 5] = [
            ("blacks", "黒レベル", 0.75),
            ("shadows", "シャドウ", 0.75),
            ("exposure", "露光量", 0.025),
            ("highlights", "ハイライト", 0.75),
            ("whites", "白レベル", 0.75),
        ];
        let width = ui.available_width();
        let (rect, res) = ui.allocate_exact_size(vec2(width, 90.), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        if self.scope {
            painter.rect_filled(rect, 6, Color32::from_rgb(20, 20, 22));
            if let Some(t) = &self.scope_tex {
                painter.image(
                    t.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            let c = rect.center();
            let st = Stroke::new(1., Color32::from_white_alpha(70));
            painter.circle_stroke(c, rect.height() * 0.47, st);
            painter.line_segment([pos2(c.x, rect.top()), pos2(c.x, rect.bottom())], st);
            painter.line_segment([pos2(c.x - 50., c.y), pos2(c.x + 50., c.y)], st);
        } else if let Some(h) = &self.histogram {
            super::widgets::histogram_paint(&painter, rect, h);
            if res.hovered() || res.dragged() {
                let f = res
                    .interact_pointer_pos()
                    .or(res.hover_pos())
                    .map_or(0., |p| (p.x - rect.left()) / rect.width());
                let (_, name, _) = REGIONS[((f * 5.) as usize).min(4)];
                painter.text(
                    rect.left_top() + vec2(6., 4.),
                    egui::Align2::LEFT_TOP,
                    name,
                    egui::FontId::proportional(11.),
                    Color32::from_gray(190),
                );
            }
            if res.drag_started()
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                let f = ((p.x - rect.left()) / rect.width()).clamp(0., 1.);
                let (key, name, _) = REGIONS[((f * 5.) as usize).min(4)];
                self.begin();
                self.hist_drag = Some((key, name, self.value(key, 0.), p.x));
            }
            if res.dragged()
                && let Some((key, _, base, x0)) = self.hist_drag
                && let Some(p) = res.interact_pointer_pos()
            {
                let speed = REGIONS.iter().find(|r| r.0 == key).map_or(0.75, |r| r.2);
                let step = if key == "exposure" { 0.01 } else { 1. };
                let (lo, hi) = if key == "exposure" {
                    (-5., 5.)
                } else {
                    (-100., 100.)
                };
                let v = (((base + (p.x - x0) as f64 * speed) / step).round() * step).clamp(lo, hi);
                if let Some(ph) = &mut self.photo {
                    if !ph.edits.is_object() {
                        ph.edits = json!({});
                    }
                    ph.edits[key] = json!(v);
                }
                self.request_render(true);
            }
            if res.drag_stopped()
                && let Some((_, name, _, _)) = self.hist_drag.take()
            {
                self.commit(name);
            }
        }
        ui.horizontal(|ui| {
            let was = (self.clip_lo, self.clip_hi, self.scope);
            if !self.scope {
                if ui
                    .selectable_label(
                        self.clip_lo,
                        RichText::new(format!("{} 暗部", icons::TRIANGLE)),
                    )
                    .on_hover_text("シャドウのクリッピング")
                    .clicked()
                {
                    self.clip_lo = !self.clip_lo;
                    self.peaking = false;
                }
                if ui
                    .selectable_label(
                        self.clip_hi,
                        RichText::new(format!("{} 明部", icons::TRIANGLE)),
                    )
                    .on_hover_text("ハイライトのクリッピング")
                    .clicked()
                {
                    self.clip_hi = !self.clip_hi;
                    self.peaking = false;
                }
            }
            if ui
                .selectable_label(self.scope, format!("{} スコープ", icons::GAUGE))
                .on_hover_text(if self.scope {
                    "ヒストグラムに戻す"
                } else {
                    "ベクトルスコープ"
                })
                .clicked()
            {
                self.scope = !self.scope;
            }
            if (self.clip_lo, self.clip_hi, self.scope) != was {
                self.refresh_overlay();
            }
        });
    }
}
