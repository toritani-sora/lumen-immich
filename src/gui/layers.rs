//! Layers in the GPUI editor: the list, each layer's settings, and the parts
//! of its mask (edited with the mask tools in masks.rs). The data format and
//! ranges are those of the browser and of `lumen_engine::validate_layers`.
use super::develop::spec;
use super::tools::icon;
use super::{DIM, Lumen, TEXT, Thumb, Want, button, text};
use gpui::{
    AnyElement, Context, ObjectFit, SharedString, StyledImage, Window, div, img, prelude::*, px,
    rgb,
};
use serde_json::{Map, Value as V, json};

pub(super) const MAX_LAYERS: usize = 30;
pub(super) const MAX_PARTS: usize = 8;

const KINDS: [(&str, &str, &str); 3] = [
    ("adjust", "sliders-horizontal", "調整レイヤー"),
    ("fill", "palette", "塗りつぶし"),
    ("image", "image", "画像レイヤー"),
];

const BLENDS: [(&str, &str); 13] = [
    ("normal", "通常"),
    ("multiply", "乗算"),
    ("screen", "スクリーン"),
    ("overlay", "オーバーレイ"),
    ("soft-light", "ソフトライト"),
    ("hard-light", "ハードライト"),
    ("darken", "比較（暗）"),
    ("lighten", "比較（明）"),
    ("difference", "差の絶対値"),
    ("hue", "色相"),
    ("saturation", "彩度"),
    ("color", "カラー"),
    ("luminosity", "輝度"),
];

/// Fill colours to choose from; any "#rrggbb" can be typed in the browser.
const SWATCHES: [&str; 12] = [
    "#000000", "#ffffff", "#808080", "#203060", "#2f6fd6", "#1f8a70", "#7fbf3f", "#f2c14e",
    "#f08a24", "#e04b3a", "#b03a7a", "#6b4bd6",
];

pub(super) const OPS: [(&str, &str); 3] =
    [("add", "追加"), ("subtract", "除外"), ("intersect", "交差")];

fn kind_name(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|k| k.0 == kind)
        .map(|k| k.2)
        .unwrap_or("レイヤー")
}

fn kind_icon(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|k| k.0 == kind)
        .map(|k| k.1)
        .unwrap_or("layers")
}

pub(super) fn layer_name(l: &V, i: usize) -> String {
    l["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} {}", kind_name(l["kind"].as_str().unwrap_or("")), i + 1))
}

/// Slider keys of the selected layer: `layer.opacity`, `adjust.<field>`,
/// `image.<field>`, `fill.angle` and `lmask.density`.
pub(super) fn parse_layer_key(key: &str) -> Option<(&str, &str)> {
    let (section, field) = key.split_once('.')?;
    matches!(section, "layer" | "adjust" | "image" | "fill" | "lmask").then_some((section, field))
}

/// The object a section names inside layer `l`, created when missing.
fn section_mut<'a>(edits: &'a mut V, l: usize, section: &str) -> Option<&'a mut Map<String, V>> {
    let layer = edits.get_mut("layers")?.get_mut(l)?.as_object_mut()?;
    if section == "layer" {
        return Some(layer);
    }
    let name = if section == "lmask" { "mask" } else { section };
    let slot = layer.entry(name).or_insert_with(|| json!({}));
    if !slot.is_object() {
        *slot = json!({});
    }
    slot.as_object_mut()
}

/// The parts of layer `l`'s mask, created when missing.
pub(super) fn parts_mut(edits: &mut V, l: usize) -> Option<&mut Vec<V>> {
    let mask = section_mut(edits, l, "lmask")?;
    let parts = mask.entry("parts").or_insert_with(|| json!([]));
    if !parts.is_array() {
        *parts = json!([]);
    }
    parts.as_array_mut()
}

impl Lumen {
    pub(super) fn layers(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["layers"].as_array().cloned())
            .unwrap_or_default()
    }

    pub(super) fn layer_num(&self, section: &str, field: &str, def: f32) -> f32 {
        let Some(p) = &self.photo else { return def };
        let l = &p.edits["layers"][self.layer_sel];
        let v = match section {
            "layer" => &l[field],
            "lmask" => &l["mask"][field],
            s => &l[s][field],
        };
        v.as_f64().map(|v| v as f32).unwrap_or(def)
    }

    pub(super) fn layer_put(&mut self, section: &str, field: &str, v: V) {
        let l = self.layer_sel;
        if let Some(o) = self
            .photo
            .as_mut()
            .and_then(|p| section_mut(&mut p.edits, l, section))
        {
            if v.is_null() {
                o.remove(field);
            } else {
                o.insert(field.into(), v);
            }
        }
    }

    /// The engine's inspection index for the selected layer's mask.
    pub(super) fn layer_inspect(&self) -> Option<i64> {
        (self.inspect && self.layer_sel < self.layers().len())
            .then(|| lumen_engine::LAYER_VIEW as i64 + self.layer_sel as i64)
    }

    fn add_layer(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.layers().len();
        if n >= MAX_LAYERS {
            self.toast(format!("レイヤーは最大 {MAX_LAYERS} 枚までです"));
            return;
        }
        let id = format!(
            "l{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis())
        );
        let mut layer =
            json!({"id": id, "kind": kind, "opacity": 100, "blend": "normal", "mask": null});
        match kind {
            "adjust" => layer["adjust"] = json!({}),
            "fill" => layer["fill"] = json!({"color": "#203060"}),
            _ => layer["image"] = json!({}),
        }
        self.layer_sel = n;
        self.layer_new = false;
        self.mask_new = false;
        self.mask_sel = 0;
        self.layer_pick = kind == "image";
        self.patch("レイヤーの追加", window, cx, |e| {
            let a = e.entry("layers").or_insert_with(|| json!([]));
            if let Some(a) = a.as_array_mut() {
                a.push(layer);
            }
        });
    }

    fn edit_layers(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Vec<V>, &mut usize),
    ) {
        let mut sel = self.layer_sel;
        self.patch(name, window, cx, |e| {
            if let Some(a) = e.get_mut("layers").and_then(V::as_array_mut) {
                f(a, &mut sel);
            }
            if e["layers"].as_array().is_some_and(Vec::is_empty) {
                e.remove("layers");
            }
        });
        self.layer_sel = sel;
        self.sync_sliders(window, cx);
        self.send_render(Want::Exact);
    }

    fn layer_row(&mut self, i: usize, l: &V, cx: &mut Context<Self>) -> AnyElement {
        let hidden = l["hidden"] == true;
        let on = i == self.layer_sel && !self.layer_new;
        let small = |id: String, glyph: &'static str| {
            div()
                .id(SharedString::from(id))
                .px_1()
                .cursor_pointer()
                .child(icon(glyph, 15.).text_color(rgb(DIM())))
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                small(
                    format!("layer-eye-{i}"),
                    if hidden { "eye-off" } else { "eye" },
                )
                .on_click(cx.listener(move |v, _, window, cx| {
                    v.edit_layers("レイヤーの表示", window, cx, |a, _| {
                        if let Some(o) = a.get_mut(i).and_then(V::as_object_mut) {
                            if hidden {
                                o.remove("hidden");
                            } else {
                                o.insert("hidden".into(), json!(true));
                            }
                        }
                    })
                })),
            )
            .child(
                button(format!("layer-{i}"), layer_name(l, i), on)
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        icon(kind_icon(l["kind"].as_str().unwrap_or("")), 13.)
                            .text_color(rgb(TEXT())),
                    )
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.layer_sel = i;
                        v.layer_new = false;
                        v.layer_pick = false;
                        v.mask_new = false;
                        v.mask_sel = 0;
                        v.stroke.clear();
                        v.sync_sliders(window, cx);
                        v.send_render(Want::Exact);
                        cx.notify();
                    })),
            )
            .child(
                small(format!("layer-up-{i}"), "arrow-up").on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.edit_layers("レイヤーの順番", window, cx, |a, sel| {
                            if i + 1 < a.len() {
                                a.swap(i, i + 1);
                                if *sel == i {
                                    *sel = i + 1;
                                } else if *sel == i + 1 {
                                    *sel = i;
                                }
                            }
                        })
                    },
                )),
            )
            .child(
                small(format!("layer-down-{i}"), "arrow-down").on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.edit_layers("レイヤーの順番", window, cx, |a, sel| {
                            if i > 0 && i < a.len() {
                                a.swap(i, i - 1);
                                if *sel == i {
                                    *sel = i - 1;
                                } else if *sel == i - 1 {
                                    *sel = i;
                                }
                            }
                        })
                    },
                )),
            )
            .into_any_element()
    }

    fn layer_heading(name: &'static str) -> AnyElement {
        div()
            .mt_2()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(name)
            .into_any_element()
    }

    fn layer_note(s: impl Into<SharedString>) -> AnyElement {
        div()
            .text_xs()
            .text_color(rgb(DIM()))
            .child(s.into())
            .into_any_element()
    }

    /// The photos an image layer can place: thumbnails of the library list.
    fn image_picker(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let here = self
            .photo
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_default();
        let ids: Vec<(String, String)> = self
            .shown
            .iter()
            .filter_map(|&i| self.items.get(i))
            .map(|it| (text(it, "id").to_owned(), text(it, "name").to_owned()))
            .filter(|(id, _)| *id != here)
            .take(120)
            .collect();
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
                        .child("重ねる写真を選択"),
                )
                .child(
                    button("layer-pick-back", "戻る", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.layer_pick = false;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
            Self::layer_note(
                "今のライブラリ表示にある写真から選びます。選んだ写真に保存してある編集を反映して重ねます。",
            ),
        ];
        if ids.is_empty() {
            rows.push(Self::layer_note(
                "重ねられる写真がありません。ライブラリに写真を追加してください。",
            ));
            return rows;
        }
        let mut grid = div().flex().flex_row().flex_wrap().gap_1();
        for (id, name) in ids {
            self.want_thumb(&id);
            let picture: AnyElement = match self.thumbs.get(&id) {
                Some(Thumb::Ready(t)) => img(t.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                _ => div().into_any_element(),
            };
            let (pid, pname) = (id.clone(), name.clone());
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("layer-pick-{id}")))
                    .w(px(90.))
                    .h(px(68.))
                    .rounded_md()
                    .overflow_hidden()
                    .bg(rgb(super::BTN()))
                    .hover(|s| s.bg(rgb(super::BTN_HOVER())))
                    .cursor_pointer()
                    .child(picture)
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.layer_pick = false;
                        let (pid, pname) = (pid.clone(), pname.clone());
                        let l = v.layer_sel;
                        v.patch("画像レイヤー", window, cx, |e| {
                            if let Some(img) = e
                                .get_mut("layers")
                                .and_then(|a| a.get_mut(l))
                                .and_then(V::as_object_mut)
                                .map(|o| o.entry("image").or_insert_with(|| json!({})))
                                .and_then(V::as_object_mut)
                            {
                                img.insert("asset".into(), json!(pid));
                                img.insert(
                                    "name".into(),
                                    json!(pname.chars().take(200).collect::<String>()),
                                );
                            }
                        });
                        v.send_render(Want::Exact);
                    })),
            );
        }
        rows.push(grid.into_any_element());
        rows
    }

    fn put_choice(
        &mut self,
        section: &'static str,
        field: &'static str,
        value: V,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = self.layer_sel;
        self.patch(name, window, cx, |e| {
            let mut edits = V::Object(std::mem::take(e));
            if let Some(o) = section_mut(&mut edits, l, section) {
                if value.is_null() {
                    o.remove(field);
                } else {
                    o.insert(field.into(), value);
                }
            }
            if let V::Object(m) = edits {
                *e = m;
            }
        });
    }

    fn layer_body(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        match l["kind"].as_str().unwrap_or("") {
            "fill" => {
                rows.push(Self::layer_heading("塗りつぶし"));
                let gradient = l["fill"]["color2"].is_string();
                for (field, name) in [("color", "色"), ("color2", "終わりの色")] {
                    if field == "color2" && !gradient {
                        continue;
                    }
                    let current = l["fill"][field].as_str().unwrap_or("#808080").to_owned();
                    let mut chips = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .items_center()
                        .child(div().w(px(70.)).text_xs().child(name));
                    for &c in &SWATCHES {
                        let hex = u32::from_str_radix(&c[1..], 16).unwrap_or(0);
                        chips = chips.child(
                            div()
                                .id(SharedString::from(format!("fill-{field}-{c}")))
                                .size(px(20.))
                                .rounded_sm()
                                .border_2()
                                .border_color(rgb(if current.eq_ignore_ascii_case(c) {
                                    super::ACCENT()
                                } else {
                                    super::LINE()
                                }))
                                .bg(rgb(hex))
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    v.put_choice("fill", field, json!(c), "塗りつぶし", window, cx)
                                })),
                        );
                    }
                    rows.push(chips.into_any_element());
                }
                rows.push(
                    button("fill-gradient", "グラデーション", gradient)
                        .on_click(cx.listener(move |v, _, window, cx| {
                            let value = if gradient { V::Null } else { json!("#000000") };
                            v.put_choice("fill", "color2", value, "塗りつぶし", window, cx)
                        }))
                        .into_any_element(),
                );
                if gradient {
                    rows.push(self.slider(
                        spec("fill.angle", "グラデーションの角度", -180., 180., 1., 90.),
                        cx,
                    ));
                }
                rows.push(Self::layer_note(
                    "ほかの色はブラウザ版のカラーピッカーでも選べます。",
                ));
            }
            "image" => {
                rows.push(Self::layer_heading("画像"));
                let name = l["image"]["name"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        if l["image"]["asset"].is_string() {
                            "選択した写真".into()
                        } else {
                            "写真が選ばれていません".into()
                        }
                    });
                rows.push(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().text_xs().child(name))
                        .child(
                            button("layer-image", "写真を選択", false).on_click(cx.listener(
                                |v, _, _, cx| {
                                    v.layer_pick = true;
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element(),
                );
                for (f, n, (min, max, step, def)) in [
                    ("scale", "拡大", (0.05, 4., 0.01, 1.)),
                    ("x", "横の位置", (-1., 1., 0.01, 0.)),
                    ("y", "縦の位置", (-1., 1., 0.01, 0.)),
                    ("angle", "回転", (-180., 180., 0.1, 0.)),
                ] {
                    rows.push(self.slider(spec(format!("image.{f}"), n, min, max, step, def), cx));
                }
                let flip = l["image"]["flip"] == true;
                rows.push(
                    button("image-flip", "左右反転", flip)
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.put_choice(
                                "image",
                                "flip",
                                if flip { V::Null } else { json!(true) },
                                "左右反転",
                                window,
                                cx,
                            )
                        }))
                        .into_any_element(),
                );
                rows.push(Self::layer_note(
                    "選んだ写真に保存してある編集を反映して重ねます。",
                ));
            }
            _ => {
                rows.push(Self::layer_heading("調整"));
                for (f, n, (min, max, step)) in [
                    ("exposure", "露光量", (-5., 5., 0.01)),
                    ("contrast", "コントラスト", (-100., 100., 1.)),
                    ("highlights", "ハイライト", (-100., 100., 1.)),
                    ("shadows", "シャドウ", (-100., 100., 1.)),
                    ("whites", "白レベル", (-100., 100., 1.)),
                    ("blacks", "黒レベル", (-100., 100., 1.)),
                    ("temp", "色温度", (-100., 100., 1.)),
                    ("tint", "色かぶり補正", (-100., 100., 1.)),
                    ("vibrance", "自然な彩度", (-100., 100., 1.)),
                    ("saturation", "彩度", (-100., 100., 1.)),
                    ("glow", "光彩", (0., 100., 1.)),
                ] {
                    rows.push(self.slider(spec(format!("adjust.{f}"), n, min, max, step, 0.), cx));
                }
            }
        }
        rows
    }

    /// The layer tool: the list (top layer first), then the selected layer.
    pub(super) fn layer_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let layers = self.layers();
        if self.layer_sel >= layers.len() {
            self.layer_sel = layers.len().saturating_sub(1);
        }
        if self.layer_pick && self.layer_sel < layers.len() {
            return self.image_picker(cx);
        }
        let picking = layers.is_empty() || self.layer_new;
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
                            "新規レイヤー"
                        } else {
                            "レイヤー"
                        }),
                )
                .when(!picking, |d| {
                    d.child(button("layer-new", "新規", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.layer_new = true;
                            cx.notify();
                        },
                    )))
                })
                .when(picking && !layers.is_empty(), |d| {
                    d.child(button("layer-back", "戻る", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.layer_new = false;
                            cx.notify();
                        },
                    )))
                })
                .into_any_element(),
        ];
        for i in (0..layers.len()).rev() {
            rows.push(self.layer_row(i, &layers[i], cx));
        }
        if picking {
            let mut grid = div().flex().flex_row().flex_wrap().gap_1().mt_2();
            for &(kind, glyph, name) in &KINDS {
                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("layer-kind-{kind}")))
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
                        .on_click(
                            cx.listener(move |v, _, window, cx| v.add_layer(kind, window, cx)),
                        ),
                );
            }
            rows.push(grid.into_any_element());
            rows.push(Self::layer_note(
                "調整レイヤーで部分的な補正、塗りつぶしで色やグラデーションを重ね、画像レイヤーで別の写真を重ねます。マスクを付けると範囲を限定できます。",
            ));
            return rows;
        }
        let i = self.layer_sel;
        let l = layers[i].clone();
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .mt_2()
                .child(button("layer-dup", "複製", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        if v.layers().len() >= MAX_LAYERS {
                            v.toast(format!("レイヤーは最大 {MAX_LAYERS} 枚までです"));
                            cx.notify();
                            return;
                        }
                        v.edit_layers("レイヤーの複製", window, cx, |a, sel| {
                            if let Some(mut d) = a.get(i).cloned() {
                                d["id"] = json!(format!("{}c", text(&d, "id")));
                                if let Some(n) = d["name"].as_str() {
                                    d["name"] = json!(format!(
                                        "{} のコピー",
                                        n.chars().take(76).collect::<String>()
                                    ));
                                }
                                a.insert(i + 1, d);
                                *sel = i + 1;
                            }
                        })
                    },
                )))
                .child(button("layer-del", "削除", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.mask_sel = 0;
                        v.edit_layers("レイヤーの削除", window, cx, |a, sel| {
                            if i < a.len() {
                                a.remove(i);
                            }
                            *sel = (*sel).min(a.len().saturating_sub(1));
                        })
                    },
                )))
                .into_any_element(),
        );
        let blend = l["blend"].as_str().unwrap_or("normal").to_owned();
        rows.push(self.list(
            "layer-blend",
            "描画モード",
            &blend,
            &BLENDS,
            cx,
            |v, value, window, cx| {
                v.put_choice("layer", "blend", json!(value), "描画モード", window, cx)
            },
        ));
        rows.push(self.slider(spec("layer.opacity", "不透明度", 0., 100., 1., 100.), cx));
        rows.extend(self.layer_body(&l, cx));
        rows.extend(self.mask_section(&l, cx));
        rows
    }

    fn mask_section(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let parts = l["mask"]["parts"].as_array().cloned().unwrap_or_default();
        let invert = l["mask"]["invert"] == true;
        let mut rows = vec![
            div()
                .mt_3()
                .flex()
                .flex_row()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("マスク"),
                )
                .child(
                    button("part-new", "部品を追加", self.mask_new).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.mask_new = !v.mask_new;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        ];
        if parts.is_empty() && !self.mask_new {
            rows.push(Self::layer_note("マスクがないため、写真全体にかかります。"));
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(
                    button("mask-inspect", "範囲を表示", self.inspect).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.inspect = !v.inspect;
                            v.send_render(Want::Exact);
                            cx.notify();
                        },
                    )),
                )
                .child(button("mask-invert", "反転", invert).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.put_choice(
                            "lmask",
                            "invert",
                            if invert { V::Null } else { json!(true) },
                            "マスクの反転",
                            window,
                            cx,
                        )
                    },
                )))
                .into_any_element(),
        );
        if !parts.is_empty() {
            rows.push(self.slider(
                spec("lmask.density", "マスクの濃度", 0., 100., 1., 100.),
                cx,
            ));
        }
        rows.extend(self.part_rows(cx));
        rows
    }
}
