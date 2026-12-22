//! The develop panel of the GPUI editor: histogram, profile and the
//! adjustment groups, each bound to the same edit keys as the browser
//! and the browser.
use super::{ACCENT, DIM, LINE, Lumen, TEXT, Want, button, text};
use gpui::{
    AnyElement, ClickEvent, Context, PathBuilder, SharedString, Window, canvas, div, point,
    prelude::*, px, rgb, rgba,
};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use serde_json::{Map, Value as V, json};

pub(super) const PROFILES: [(&str, &str); 22] = [
    ("color", "カラー"),
    ("neutral", "ニュートラル"),
    ("vivid", "ビビッド"),
    ("landscape", "風景"),
    ("portrait", "ポートレート"),
    ("mono", "モノクロ"),
    ("film.warm-print", "ウォームプリント"),
    ("film.cool-fade", "クールフェード"),
    ("film.golden-hour", "ゴールデンアワー"),
    ("film.faded-slide", "褪色スライド"),
    ("cine.teal-amber", "ティール＆アンバー"),
    ("cine.night-blue", "ナイトブルー"),
    ("cine.desert-heat", "砂漠の熱気"),
    ("cine.neon-dusk", "ネオンの夕暮れ"),
    ("muted.matte-soft", "ソフトマット"),
    ("muted.bleached", "ブリーチ"),
    ("muted.pastel-haze", "パステル"),
    ("muted.quiet-green", "静かな緑"),
    ("bw.mono-rich", "リッチモノクロ"),
    ("bw.red-filter", "赤フィルター"),
    ("bw.soft", "ソフトモノクロ"),
    ("bw.sepia", "セピア"),
];
const BANDS: [u32; 8] = [
    0xff4b46, 0xff9337, 0xf8d939, 0x76c449, 0x41d4ca, 0x4394ff, 0x9c6eff, 0xed5abd,
];
#[allow(dead_code)] // for the band tooltips
const BAND_NAMES: [&str; 8] = ["赤", "オレンジ", "黄", "緑", "水色", "青", "紫", "マゼンタ"];
const GROUPS: [(&str, &str); 11] = [
    ("light", "ライト"),
    ("color", "カラー"),
    ("mixer", "カラーミキサー"),
    ("point", "ポイントカラー"),
    ("grading", "カラーグレーディング"),
    ("effects", "効果"),
    ("glow", "光彩"),
    ("detail", "ディテール"),
    ("optics", "レンズ"),
    ("blur", "レンズぼかし"),
    ("geometry", "ジオメトリ"),
];
const WB: [(&str, &str); 8] = [
    ("as", "撮影時"),
    ("manual", "カスタム"),
    ("auto", "自動"),
    ("day", "昼光"),
    ("cloud", "曇天"),
    ("shadow", "日陰"),
    ("tungsten", "白熱灯"),
    ("fluor", "蛍光灯"),
];

/// Keys a group's reset clears.
fn group_keys(id: &str) -> Vec<String> {
    let list: &[&str] = match id {
        "light" => &[
            "exposure",
            "contrast",
            "highlights",
            "shadows",
            "whites",
            "blacks",
            "curve",
            "redCurve",
            "greenCurve",
            "blueCurve",
        ],
        "color" => &["temp", "tempKelvin", "tint", "vibrance", "saturation"],
        "point" => &["pointColors"],
        "grading" => &["blending", "balance"],
        "effects" => &[
            "texture",
            "clarity",
            "dehaze",
            "vignette",
            "vignetteMidpoint",
            "vignetteFeather",
            "vignetteRoundness",
            "grain",
            "grainSize",
            "grainRoughness",
        ],
        "glow" => &["glow", "radius", "glowStyle"],
        "detail" => &[
            "denoise",
            "ai",
            "sharpen",
            "sharpenRadius",
            "sharpenDetail",
            "sharpenMasking",
            "noise",
            "colorNoise",
        ],
        "optics" => &[
            "removeCA",
            "lensProfile",
            "distortion",
            "vignetting",
            "caRed",
            "caBlue",
        ],
        "blur" => &[
            "blur",
            "focus",
            "lensBlur",
            "bokeh",
            "blurTransition",
            "focusShape",
        ],
        "geometry" => &[
            "vertical",
            "horizontal",
            "aspect",
            "scale",
            "offsetX",
            "offsetY",
        ],
        _ => &[],
    };
    let mut keys: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    if id == "mixer" {
        for i in 0..8 {
            for k in ["hue", "sat", "lum", "bw"] {
                keys.push(format!("{k}{i}"));
            }
        }
    }
    if id == "grading" {
        for i in 0..4 {
            for k in ["gradeHue", "gradeSat", "gradeLum"] {
                keys.push(format!("{k}{i}"));
            }
        }
    }
    keys
}

/// Places after the decimal point that a step shows.
/// The Dial style's gauge: a 270° ring filled to `turn` (0..1), as the
/// browser's conic gauge in `static/ui-styles.css`.
fn dial_gauge(turn: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let c = b.center();
            let r = f32::from(b.size.width.min(b.size.height)) / 2. - 2.5;
            let at = |deg: f32| {
                let a = deg.to_radians();
                point(c.x + px(r * a.sin()), c.y - px(r * a.cos()))
            };
            let arc = |from: f32, to: f32, color: u32, window: &mut Window| {
                if to - from < 0.5 {
                    return;
                }
                let mut path = PathBuilder::stroke(px(3.));
                let steps = ((to - from) / 6.).ceil().max(1.) as usize;
                path.move_to(at(from));
                for k in 1..=steps {
                    path.line_to(at(from + (to - from) * k as f32 / steps as f32));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
            };
            arc(225., 495., 0x2c2c2c, window);
            arc(225., 225. + 270. * turn, super::theme::HIGHLIGHT(), window);
        },
    )
    .size(px(20.))
    .mr_2()
    .flex_none()
}

/// A slider in the current style: Glass has a white bar and knob.
fn styled_slider(state: &gpui::Entity<SliderState>) -> Slider {
    let s = Slider::new(state);
    if super::theme::STYLE_NOW() == super::theme::GLASS {
        s.bg(gpui::rgba(0xf5f5f7e6)).text_color(gpui::rgb(0xffffff))
    } else {
        s
    }
}

pub(super) fn decimals(step: f32) -> usize {
    if step >= 1. {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    }
}

/// A develop slider: the edit key it writes and its range.
#[derive(Clone)]
pub(super) struct Spec {
    key: String,
    name: &'static str,
    min: f32,
    max: f32,
    step: f32,
    def: f32,
}

pub(super) fn spec(
    key: impl Into<String>,
    name: &'static str,
    min: f32,
    max: f32,
    step: f32,
    def: f32,
) -> Spec {
    Spec {
        key: key.into(),
        name,
        min,
        max,
        step,
        def,
    }
}
fn plain(key: impl Into<String>, name: &'static str) -> Spec {
    spec(key, name, -100., 100., 1., 0.)
}
fn positive(key: impl Into<String>, name: &'static str, def: f32) -> Spec {
    spec(key, name, 0., 100., 1., def)
}

impl Lumen {
    pub(super) fn value(&self, key: &str, def: f32) -> f32 {
        if key == "ui.brush" {
            return self.brush;
        }
        if key.starts_with("ui.") {
            return self.ui_values.get(key).copied().unwrap_or(def);
        }
        if let Some((i, field)) = super::masks::parse_mask_key(key) {
            return self.mask_num(i, field, def);
        }
        if let Some((section, field)) = super::layers::parse_layer_key(key) {
            return self.layer_num(section, field, def);
        }
        if let Some((i, field)) = super::point_color::parse_point_key(key) {
            return self.point_num(i, field, def);
        }
        if super::grade::parse_grade_key(key).is_some() {
            return self.grade_value(key);
        }
        self.photo
            .as_ref()
            .and_then(|p| p.edits[key].as_f64())
            .map(|v| v as f32)
            .unwrap_or(def)
    }

    fn flag(&self, key: &str) -> bool {
        self.photo.as_ref().is_some_and(|p| p.edits[key] == true)
    }

    fn choice_value(&self, key: &str) -> Option<String> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits[key].as_str().map(str::to_owned))
    }

    /// Puts every slider at the value of the photo on screen.
    pub(super) fn sync_sliders(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (key, def, state) in self
            .sliders
            .values()
            .map(|(state, def, key)| (key.clone(), *def, state.clone()))
            .collect::<Vec<_>>()
        {
            let v = self.value(&key, def);
            state.update(cx, |s, cx| s.set_value(v, window, cx));
        }
    }

    /// One complete change, such as a button press: one undo step.
    pub(super) fn patch(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Map<String, V>),
    ) {
        let Some(p) = &mut self.photo else { return };
        self.gesture.get_or_insert_with(|| p.edits.clone());
        if !p.edits.is_object() {
            p.edits = json!({});
        }
        f(p.edits.as_object_mut().unwrap());
        self.sync_sliders(window, cx);
        self.commit(name);
        cx.notify();
    }

    fn on_slider(&mut self, s: &Spec, ev: &SliderEvent, cx: &mut Context<Self>) {
        let (v, done) = match ev {
            SliderEvent::Change(v) => (v.start(), false),
            SliderEvent::Release(v) => (v.start(), true),
        };
        let rounded = (v / s.step).round() * s.step;
        if s.key == "ui.brush" {
            self.brush = rounded;
            cx.notify();
            return;
        }
        if s.key.starts_with("ui.") {
            self.ui_values.insert(s.key.clone(), rounded);
            cx.notify();
            return;
        }
        let Some(p) = &mut self.photo else { return };
        self.gesture.get_or_insert_with(|| p.edits.clone());
        if !p.edits.is_object() {
            p.edits = json!({});
        }
        if super::grade::parse_grade_key(&s.key).is_some() {
            // In f64 with the step's own decimals, so 69.7 is stored as 69.7
            // and not 69.700001 (0.1 as f32 is 0.100000001).
            let step = (s.step as f64 * 1e6).round() / 1e6;
            self.grade_put(&s.key, (v as f64 / step).round() * step);
            if done {
                self.commit(s.name);
            } else {
                self.send_render(Want::Live);
            }
            cx.notify();
            return;
        }
        if let Some((i, field)) = super::point_color::parse_point_key(&s.key) {
            self.point_put(i, field, rounded.round() as f64, s.def as f64);
            if done {
                self.commit(s.name);
            } else {
                self.send_render(Want::Live);
            }
            cx.notify();
            return;
        }
        if let Some((section, field)) = super::layers::parse_layer_key(&s.key) {
            let scale = 10f64.powi(decimals(s.step) as i32);
            let (section, field) = (section.to_owned(), field.to_owned());
            self.layer_put(
                &section,
                &field,
                json!((rounded as f64 * scale).round() / scale),
            );
            if done {
                self.commit(s.name);
            } else {
                self.send_render(Want::Live);
            }
            cx.notify();
            return;
        }
        if let Some((i, field)) = super::masks::parse_mask_key(&s.key) {
            // Mask fields are always stored, as the browser does.
            let scale = 10f64.powi(decimals(s.step) as i32);
            self.mask_put(i, field, json!((rounded as f64 * scale).round() / scale));
            if done {
                self.commit(s.name);
            } else {
                self.send_render(Want::Live);
            }
            cx.notify();
            return;
        }
        let Some(p) = &mut self.photo else { return };
        let e = p.edits.as_object_mut().unwrap();
        if (rounded - s.def).abs() < s.step / 2. {
            // The default leaves the renderer's own (e.g. RAW white balance).
            e.remove(&s.key);
            if s.key == "temp" || s.key == "tempKelvin" {
                e.remove("temp");
                e.remove("tempKelvin");
            }
        } else if s.step >= 1. {
            e.insert(s.key.clone(), json!(rounded.round() as i64));
        } else {
            let scale = 10f64.powi(decimals(s.step) as i32);
            e.insert(
                s.key.clone(),
                json!((rounded as f64 * scale).round() / scale),
            );
        }
        // One noise reduction at a time.
        let other = match s.key.as_str() {
            "ai" => "denoise",
            "denoise" => "ai",
            _ => "",
        };
        if rounded > 0. && e.contains_key(other) {
            e.remove(other);
        }
        if done {
            self.commit(s.name);
        } else {
            self.send_render(Want::Live);
        }
        cx.notify();
    }

    /// The slider alone, with no name or value above it.
    pub(super) fn bare_slider(&mut self, s: Spec, cx: &mut Context<Self>) -> AnyElement {
        let state = self.slider_state(&s, cx);
        styled_slider(&state).into_any_element()
    }

    fn slider_state(&mut self, s: &Spec, cx: &mut Context<Self>) -> gpui::Entity<SliderState> {
        let id = format!("{}|{}", s.key, s.def);
        match self.sliders.get(&id) {
            Some((state, _, _)) => state.clone(),
            None => {
                let v = self.value(&s.key, s.def);
                let state = cx.new(|_| {
                    SliderState::new()
                        .min(s.min)
                        .max(s.max)
                        .step(s.step)
                        .default_value(v)
                });
                let sub = s.clone();
                cx.subscribe(&state, move |view: &mut Lumen, _, ev: &SliderEvent, cx| {
                    view.on_slider(&sub, ev, cx)
                })
                .detach();
                self.sliders
                    .insert(id.clone(), (state.clone(), s.def, s.key.clone()));
                state
            }
        }
    }

    pub(super) fn slider(&mut self, s: Spec, cx: &mut Context<Self>) -> AnyElement {
        let id = format!("{}|{}", s.key, s.def);
        let state = self.slider_state(&s, cx);
        let v = self.value(&s.key, s.def);
        let shown = match decimals(s.step) {
            0 if s.min < 0. => format!("{:+}", v.round() as i64),
            0 => format!("{}", v.round() as i64),
            d if s.min < 0. => format!("{v:+.d$}"),
            d => format!("{v:.d$}"),
        };
        let reset = s.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .py(px(self.prefs.row_pad()))
            .child(
                div()
                    .id(SharedString::from(format!("label-{id}")))
                    .flex()
                    .flex_row()
                    .text_sm()
                    .text_color(rgb(TEXT()))
                    .child(div().flex_1().child(s.name))
                    .when(super::theme::STYLE_NOW() == super::theme::DIAL, |d| {
                        let turn = if s.max > s.min {
                            ((v - s.min) / (s.max - s.min)).clamp(0., 1.)
                        } else {
                            0.
                        };
                        d.child(dial_gauge(turn)).text_color(rgb(TEXT()))
                    })
                    .child(
                        div()
                            .text_color(rgb(if super::theme::STYLE_NOW() == super::theme::DIAL {
                                super::theme::HIGHLIGHT()
                            } else {
                                DIM()
                            }))
                            .child(shown),
                    )
                    // Double-click the name to reset, as in the browser.
                    .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                        if ev.click_count() < 2 {
                            return;
                        }
                        if super::grade::parse_grade_key(&reset.key).is_some() {
                            v.begin();
                            v.grade_put(&reset.key, reset.def as f64);
                            v.sync_sliders(window, cx);
                            v.commit(reset.name);
                            cx.notify();
                            return;
                        }
                        if v.photo
                            .as_ref()
                            .is_none_or(|p| p.edits.get(&reset.key).is_none())
                        {
                            return;
                        }
                        let key = reset.key.clone();
                        v.patch(reset.name, window, cx, |e| {
                            e.remove(&key);
                            if key == "temp" || key == "tempKelvin" {
                                e.remove("temp");
                                e.remove("tempKelvin");
                            }
                        });
                    })),
            )
            .child(styled_slider(&state))
            .into_any_element()
    }

    fn check(
        &mut self,
        key: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.flag(key);
        div()
            .id(SharedString::from(format!("check-{key}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .child(
                div()
                    .size(px(14.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(if on { ACCENT() } else { DIM() }))
                    .when(on, |d| d.bg(rgb(ACCENT())))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .when(on, |d| d.child("✓")),
            )
            .child(label)
            .on_click(cx.listener(move |v, _, window, cx| {
                v.patch(label, window, cx, |e| {
                    e.insert(key.into(), json!(!on));
                });
            }))
            .into_any_element()
    }

    /// A drop-down list: the current choice, and the list below it when open.
    pub(super) fn list(
        &mut self,
        id: &'static str,
        label: &'static str,
        current: &str,
        items: &[(&'static str, &'static str)],
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Lumen, &'static str, &mut Window, &mut Context<Lumen>) + Clone + 'static,
    ) -> AnyElement {
        let open = self.open_list == Some(id);
        let shown = items
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, n)| *n)
            .unwrap_or("");
        let mut col = div().flex().flex_col().py_1().child(
            div()
                .id(SharedString::from(format!("list-{id}")))
                .flex()
                .flex_row()
                .items_center()
                .text_sm()
                .child(div().flex_1().text_color(rgb(DIM())).child(label))
                .child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_md()
                        .bg(rgb(super::BTN()))
                        .cursor_pointer()
                        .child(format!("{shown}  {}", if open { "▴" } else { "▾" })),
                )
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.open_list = if v.open_list == Some(id) {
                        None
                    } else {
                        Some(id)
                    };
                    cx.notify();
                })),
        );
        if open {
            let mut list = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .mt_1()
                .p_1()
                .rounded_md()
                .bg(rgb(0x18181b));
            for &(value, name) in items {
                let pick = pick.clone();
                list = list.child(
                    button(format!("pick-{id}-{value}"), name, value == current).on_click(
                        cx.listener(move |v, _, window, cx| {
                            v.open_list = None;
                            pick(v, value, window, cx);
                            cx.notify();
                        }),
                    ),
                );
            }
            col = col.child(list);
        }
        col.into_any_element()
    }

    fn choice(
        &mut self,
        key: &'static str,
        name: &'static str,
        items: &[(&'static str, &'static str)],
        def: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.choice_value(key).unwrap_or_else(|| def.to_owned());
        self.list(
            key,
            name,
            &current,
            items,
            cx,
            move |v, value, window, cx| {
                v.patch(name, window, cx, |e| {
                    e.insert(key.into(), json!(value));
                    if key == "profile" {
                        // Profiles replace the black-and-white switch, as in the browser.
                        e.remove("bw");
                    }
                });
            },
        )
    }

    fn white_balance(
        &mut self,
        v: &str,
        use_kelvin: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kelvin: f32 = match v {
            "day" => 5500.,
            "cloud" => 6500.,
            "shadow" => 7500.,
            "tungsten" => 2850.,
            "fluor" => 4000.,
            _ => 0.,
        };
        match v {
            "manual" => {}
            "auto" => {
                let Some([r, g, b]) = self.mean else { return };
                let t = ((b - r) * 0.85).round().clamp(-100., 100.);
                let q = ((g - (r + b) * 0.5) * 1.2).round().clamp(-100., 100.);
                let shot = self
                    .photo
                    .as_ref()
                    .and_then(|p| p.v["wb"]["temp"].as_f64())
                    .unwrap_or(6500.) as f32;
                let k0 = self.value("tempKelvin", shot);
                let t0 = self.value("temp", 0.);
                self.patch("ホワイトバランス", window, cx, |e| {
                    if use_kelvin {
                        e.insert(
                            "tempKelvin".into(),
                            json!((k0 + t * 38.).clamp(2000., 15000.).round()),
                        );
                    } else {
                        e.insert("temp".into(), json!((t0 + t).clamp(-100., 100.)));
                    }
                    e.insert("tint".into(), json!(q));
                });
            }
            _ => self.patch("ホワイトバランス", window, cx, |e| {
                e.remove("temp");
                e.remove("tempKelvin");
                e.remove("tint");
                if kelvin > 0. {
                    if use_kelvin {
                        e.insert("tempKelvin".into(), json!(kelvin));
                    } else {
                        e.insert(
                            "temp".into(),
                            json!(((kelvin - 5500.) / 40.).round().clamp(-100., 100.)),
                        );
                    }
                }
            }),
        }
    }

    fn group(
        &mut self,
        id: &'static str,
        title: &'static str,
        cx: &mut Context<Self>,
        body: impl FnOnce(&mut Self, &mut Context<Self>) -> Vec<AnyElement>,
    ) -> AnyElement {
        let open = self.sections.contains(id);
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .py_2()
            .child(
                div()
                    .id(SharedString::from(format!("group-{id}")))
                    .flex_1()
                    .cursor_pointer()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("{}  {title}", if open { "▾" } else { "▸" }))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if !v.sections.remove(id) {
                            // One panel at a time, when the preference asks for it.
                            if v.prefs.solo {
                                v.sections.clear();
                            }
                            v.sections.insert(id);
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("reset-{id}")))
                    .px_1()
                    .cursor_pointer()
                    .text_color(rgb(DIM()))
                    .hover(|s| s.text_color(rgb(TEXT())))
                    .child("↺")
                    .on_click(cx.listener(move |v, _, window, cx| {
                        let keys = group_keys(id);
                        v.patch("パネルのリセット", window, cx, |e| {
                            for k in keys {
                                e.remove(&k);
                            }
                        });
                    })),
            );
        let spatial = super::theme::STYLE_NOW() == super::theme::SPATIAL;
        let mut col = div()
            .flex_none()
            .flex()
            .flex_col()
            .when(!spatial, |d| d.border_b_1().border_color(rgb(LINE())))
            // Spatial: each panel is a card of its own.
            .when(spatial, |d| {
                d.my_1()
                    .px_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(gpui::rgba(0xffffff17))
                    .bg(rgb(super::theme::BTN()))
                    .shadow_md()
            })
            .child(header);
        if open {
            col = col.child(div().flex().flex_col().pb_2().children(body(self, cx)));
        }
        col.into_any_element()
    }

    fn histogram_view(&self) -> AnyElement {
        let bins = self.histogram;
        div()
            .h(px(72.))
            .flex_none()
            .w_full()
            .rounded_md()
            .bg(rgb(0x141416))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let Some(b) = bins else { return };
                        // Ignore the end bins: clipped pixels would flatten the rest.
                        let max = (0..3)
                            .flat_map(|c| b[c][2..254].iter().copied())
                            .max()
                            .unwrap_or(1)
                            .max(1) as f32;
                        let (o, w, h) = (bounds.origin, bounds.size.width, bounds.size.height);
                        for (c, color) in [(0, 0xff4b4680u32), (1, 0x5fd05a80), (2, 0x4a8cff80)] {
                            let mut path = PathBuilder::fill();
                            path.move_to(point(o.x, o.y + h));
                            for (i, &n) in b[c].iter().enumerate() {
                                let x = o.x + w * (i as f32 / 255.);
                                let y = o.y + h - h * (n as f32 / max).min(1.);
                                path.line_to(point(x, y));
                            }
                            path.line_to(point(o.x + w, o.y + h));
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgba(color));
                            }
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    pub(super) fn editor(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("editor")
            .w(px(self.prefs.panel_width()))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .p_3()
            .bg(super::theme::SURFACE())
            .border_l_1()
            .border_color(super::theme::PANEL_EDGE())
            .overflow_y_scroll()
            .when(self.prefs.hist, |d| {
                d.child(match self.scope_view() {
                    Some(s) => s,
                    None => self.histogram_view(),
                })
                .child(self.meter_controls(cx))
            });
        let Some(p) = &self.photo else {
            return col;
        };
        let v = p.v.clone();
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .mt_2()
                .child(div().flex_1().text_sm().child(text(&v, "name")))
                .child(
                    button("reset-all", "リセット", false)
                        .on_click(cx.listener(|v, _, window, cx| v.reset_all(window, cx))),
                ),
        );
        col = col.child(self.shot_info(&v));
        col = col.child(self.quick_actions(cx));
        col = col.child(self.choice("profile", "プロファイル", &PROFILES, "color", cx));
        let profile = self.choice_value("profile").unwrap_or_default();
        if !profile.is_empty() && profile != "color" {
            col = col.child(self.slider(spec("profileAmount", "適用量", 0., 200., 1., 100.), cx));
        }
        for (id, title) in GROUPS {
            let title = if id == "mixer" && self.flag("bw") {
                "白黒ミックス"
            } else {
                title
            };
            let g = match id {
                "light" => self.group(id, title, cx, |me, cx| {
                    let mut rows =
                        vec![me.slider(spec("exposure", "露光量", -5., 5., 0.01, 0.), cx)];
                    for (k, n) in [
                        ("contrast", "コントラスト"),
                        ("highlights", "ハイライト"),
                        ("shadows", "シャドウ"),
                        ("whites", "白レベル"),
                        ("blacks", "黒レベル"),
                    ] {
                        rows.push(me.slider(plain(k, n), cx));
                    }
                    rows.extend(me.curve_view(cx));
                    rows
                }),
                "color" => self.group(id, title, cx, |me, cx| me.color(&v, cx)),
                "mixer" => self.group(id, title, cx, |me, cx| me.mixer(cx)),
                "point" => self.group(id, title, cx, |me, cx| me.point_panel(cx)),
                "grading" => self.group(id, title, cx, |me, cx| me.grading(cx)),
                "effects" => self.group(id, title, cx, |me, cx| {
                    [
                        plain("texture", "テクスチャ"),
                        plain("clarity", "明瞭度"),
                        plain("dehaze", "かすみの除去"),
                        plain("vignette", "周辺光量補正"),
                        positive("vignetteMidpoint", "中心点", 50.),
                        positive("vignetteFeather", "ぼかし", 50.),
                        plain("vignetteRoundness", "丸み"),
                        positive("grain", "粒子", 0.),
                        positive("grainSize", "サイズ", 25.),
                        positive("grainRoughness", "粗さ", 50.),
                    ]
                    .into_iter()
                    .map(|s| me.slider(s, cx))
                    .collect()
                }),
                "glow" => self.group(id, title, cx, |me, cx| {
                    vec![
                        me.choice(
                            "glowStyle",
                            "スタイル",
                            &[
                                ("bloom", "ブルーム"),
                                ("halation", "ハレーション"),
                                ("diffuse", "拡散"),
                            ],
                            "bloom",
                            cx,
                        ),
                        me.slider(positive("glow", "適用量", 0.), cx),
                        me.slider(spec("radius", "半径", 1., 100., 1., 35.), cx),
                    ]
                }),
                "detail" => self.group(id, title, cx, |me, cx| {
                    let ai = &me.status["ai"];
                    let note = if me.raw_ai() {
                        "RAW 専用モデル · 色を組み立てる前にノイズを除去".to_owned()
                    } else {
                        format!(
                            "AI と Lumen 方式の組み合わせ · {} · {}",
                            text(ai, "model"),
                            ai["device"].as_str().unwrap_or("使用不可")
                        )
                    };
                    let small = |t: String| {
                        div()
                            .text_xs()
                            .text_color(rgb(DIM()))
                            .child(t)
                            .into_any_element()
                    };
                    let mut rows = vec![
                        small("Lumen 方式 · 写真ごとにノイズを測定 · モデル不要".into()),
                        me.slider(positive("denoise", "ノイズ除去", 0.), cx),
                        small(note),
                    ];
                    for s in [
                        positive("ai", "AI ノイズ除去", 0.),
                        spec("sharpen", "シャープ", 0., 150., 1., 0.),
                        spec("sharpenRadius", "半径", 0.5, 3., 0.1, 1.),
                        positive("sharpenDetail", "ディテール", 25.),
                        positive("sharpenMasking", "マスク", 0.),
                        positive("noise", "輝度ノイズ軽減", 0.),
                        positive("colorNoise", "カラーノイズ軽減", 0.),
                    ] {
                        rows.push(me.slider(s, cx));
                    }
                    rows
                }),
                "optics" => self.group(id, title, cx, |me, cx| {
                    let has = v["hasLensProfile"] == true;
                    let mut rows = vec![
                        me.check("removeCA", "色収差を除去", cx),
                        me.check("lensProfile", "レンズ補正を使用", cx),
                        div()
                            .text_xs()
                            .text_color(rgb(DIM()))
                            .child(if has {
                                "対応プロファイルあり"
                            } else {
                                "Lensfun に一致するレンズ情報がある場合に適用します。"
                            })
                            .into_any_element(),
                    ];
                    for (k, n) in [
                        ("distortion", "ゆがみ"),
                        ("vignetting", "周辺減光"),
                        ("caRed", "赤の色収差"),
                        ("caBlue", "青の色収差"),
                    ] {
                        rows.push(me.slider(plain(k, n), cx));
                    }
                    rows
                }),
                "blur" => self.group(id, title, cx, |me, cx| {
                    vec![
                        me.slider(positive("blur", "AI 深度ぼかし", 0.), cx),
                        me.slider(positive("focus", "焦点距離（遠 → 近）", 65.), cx),
                        me.slider(positive("lensBlur", "光学ぼかし", 0.), cx),
                        me.slider(positive("bokeh", "玉ボケの強さ", 0.), cx),
                        me.slider(positive("blurTransition", "遷移", 50.), cx),
                        me.choice(
                            "focusShape",
                            "焦点の形",
                            &[
                                ("auto", "自動"),
                                ("round", "円形"),
                                ("wide", "横長"),
                                ("tall", "縦長"),
                            ],
                            "auto",
                            cx,
                        ),
                    ]
                }),
                _ => self.group(id, title, cx, |me, cx| {
                    [
                        plain("vertical", "垂直"),
                        plain("horizontal", "水平"),
                        plain("aspect", "縦横比"),
                        spec("scale", "拡大・縮小", 50., 150., 1., 100.),
                        plain("offsetX", "X オフセット"),
                        plain("offsetY", "Y オフセット"),
                    ]
                    .into_iter()
                    .map(|s| me.slider(s, cx))
                    .collect()
                }),
            };
            col = col.child(g);
        }
        col
    }

    /// ISO, focal length, aperture and shutter, and where live frames develop.
    fn shot_info(&self, v: &V) -> AnyElement {
        let e = &v["exif"];
        let mut parts = Vec::new();
        if let Some(iso) = e["iso"].as_f64() {
            parts.push(format!("ISO {iso}"));
        }
        if let Some(f) = e["focal_mm"].as_f64().or_else(|| e["focalLength"].as_f64()) {
            parts.push(format!("{} mm", f.round()));
        }
        if let Some(a) = e["aperture"].as_f64().or_else(|| e["fNumber"].as_f64()) {
            parts.push(format!("ƒ/{a:.1}"));
        }
        if let Some(s) = e["shutter"].as_str().or_else(|| e["exposureTime"].as_str()) {
            parts.push(s.to_owned());
        }
        let engine = match lumen_engine::gpu_name() {
            Some(gpu) => format!("ライブ現像: GPU（{gpu}）"),
            None => "ライブ現像: CPU".to_owned(),
        };
        div()
            .flex()
            .flex_col()
            .py_1()
            .text_xs()
            .text_color(rgb(DIM()))
            .when(!parts.is_empty(), |d| d.child(parts.join("   ")))
            .child(engine)
            .into_any_element()
    }

    /// Whether AI noise reduction uses the network for RAW photos, which needs
    /// no ONNX Runtime.
    fn raw_ai(&self) -> bool {
        self.status["ai"]["raw"] == true && self.photo.as_ref().is_some_and(|p| p.v["raw"] == true)
    }

    /// Auto tone, black and white, and noise reduction.
    fn quick_actions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let bw = self.flag("bw");
        let ai = self.value("ai", 0.) > 0.;
        let denoise = self.value("denoise", 0.) > 0.;
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .py_1()
            .child(
                button("auto", "自動補正", false).on_click(cx.listener(|v, _, _, cx| {
                    let Some(p) = &v.photo else { return };
                    let (s, photo, id) = (v.s.clone(), p.v.clone(), p.id.clone());
                    v.busy = Some("自動補正中".into());
                    v.job(move || super::Msg::Apply {
                        id,
                        name: "自動補正",
                        replace: false,
                        result: s
                            .original(&photo)
                            .and_then(|path| lumen_engine::auto(&path)),
                    });
                    cx.notify();
                })),
            )
            .child(
                button("bw", "白黒", bw).on_click(cx.listener(move |v, _, window, cx| {
                    v.patch("白黒", window, cx, |e| {
                        e.insert("bw".into(), json!(!bw));
                    });
                })),
            )
            .child(
                button("denoise", "ノイズ除去", denoise).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.sections.insert("detail");
                        v.patch("ノイズ除去", window, cx, |e| {
                            e.insert("denoise".into(), json!(if denoise { 0 } else { 100 }));
                            if !denoise {
                                e.insert("ai".into(), json!(0));
                            }
                        });
                    },
                )),
            )
            .child(button("ai", "AI ノイズ除去", ai).on_click(cx.listener(
                move |v, _, window, cx| {
                    if v.status["ai"]["available"] == false && !v.raw_ai() {
                        let err = text(&v.status["ai"], "error");
                        v.toast(if err.is_empty() {
                            "AI ノイズ除去は使用できません".into()
                        } else {
                            err
                        });
                        cx.notify();
                        return;
                    }
                    v.sections.insert("detail");
                    v.patch("AI ノイズ除去", window, cx, |e| {
                        e.insert("ai".into(), json!(if ai { 0 } else { 100 }));
                        if !ai {
                            e.insert("denoise".into(), json!(0));
                        }
                    });
                },
            )))
            .into_any_element()
    }

    fn color(&mut self, p: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (temp, tint, kelvin) = (
            self.value("temp", 0.),
            self.value("tint", 0.),
            self.value("tempKelvin", 0.),
        );
        let wb = if temp == 0. && tint == 0. && kelvin == 0. {
            "as"
        } else {
            "manual"
        };
        let use_kelvin = kelvin != 0.
            || (p["raw"] == true
                && p["wb"]["scale"] == "kelvin"
                && self.value("ai", 0.) <= 0.
                && temp == 0.);
        let mut rows = vec![self.list(
            "wb",
            "ホワイトバランス",
            wb,
            &WB,
            cx,
            move |v, value, window, cx| v.white_balance(value, use_kelvin, window, cx),
        )];
        rows.push(self.picker_button(cx));
        if use_kelvin {
            let shot = p["wb"]["temp"].as_f64().unwrap_or(6500.).round() as f32;
            rows.push(self.slider(
                spec("tempKelvin", "色温度 (K)", 2000., 15000., 10., shot),
                cx,
            ));
        } else {
            rows.push(self.slider(plain("temp", "色温度"), cx));
        }
        for (k, n) in [
            ("tint", "色かぶり補正"),
            ("vibrance", "自然な彩度"),
            ("saturation", "彩度"),
        ] {
            rows.push(self.slider(plain(k, n), cx));
        }
        rows
    }

    fn mixer(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut dots = div().flex().flex_row().gap_1().py_1();
        for (i, c) in BANDS.iter().enumerate() {
            let on = self.color_band == i;
            dots = dots.child(
                div()
                    .id(SharedString::from(format!("band-{i}")))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(if on { 20. } else { 16. }))
                            .rounded_full()
                            .bg(rgb(*c))
                            .when(on, |d| d.border_2().border_color(rgb(0xffffff))),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.color_band = i;
                        cx.notify();
                    })),
            );
        }
        let n = self.color_band;
        let mut rows = vec![dots.into_any_element()];
        if self.flag("bw") {
            rows.push(self.slider(plain(format!("bw{n}"), "輝度"), cx));
        } else {
            rows.push(self.slider(plain(format!("hue{n}"), "色相"), cx));
            rows.push(self.slider(plain(format!("sat{n}"), "彩度"), cx));
            rows.push(self.slider(plain(format!("lum{n}"), "輝度"), cx));
        }
        rows
    }

    fn grading(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tabs = div().flex().flex_row().gap_1().py_1();
        for (i, name) in ["シャドウ", "中間調", "ハイライト", "全体"]
            .iter()
            .enumerate()
        {
            tabs = tabs.child(
                button(format!("range-{i}"), *name, self.grade_range == i).on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.grade_range = i;
                        cx.notify();
                    },
                )),
            );
        }
        let n = self.grade_range;
        vec![
            tabs.into_any_element(),
            self.slider(spec(format!("gradeHue{n}"), "色相", 0., 360., 1., 0.), cx),
            self.slider(positive(format!("gradeSat{n}"), "彩度", 0.), cx),
            self.slider(plain(format!("gradeLum{n}"), "輝度"), cx),
            self.slider(positive("blending", "ブレンド", 50.), cx),
            self.slider(plain("balance", "バランス"), cx),
        ]
    }
}
