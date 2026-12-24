//! Layers in the GPUI editor: the list with its groups, each layer's
//! settings, styles and "blend if", and the parts of its mask (edited with the
//! mask tools in masks.rs). Effects, blend modes and styles come from the
//! catalogue the engine and the browser read. The data format and ranges are
//! those of `lumen_engine::validate_layers`.
use super::catalog::{self, CATALOG, DRAW, Entry, Param};
use super::develop::spec;
use super::draw::{self, mask_of, own_photo, walk};
use super::tools::{Naming, icon, tile};
use super::{ACCENT, DIM, Lumen, Msg, TEXT, Thumb, Want, button, text};
use gpui::{
    AnyElement, Context, Entity, ObjectFit, RenderImage, SharedString, StyledImage, Window, div,
    img, prelude::*, px, rgb,
};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const MAX_LAYERS: usize = 60;
pub(super) const MAX_PARTS: usize = 8;

pub(super) const OPS: [(&str, &str); 3] =
    [("add", "追加"), ("subtract", "除外"), ("intersect", "交差")];

/// What the layer panel is doing besides showing the selected layer.
#[derive(Default)]
pub(super) struct LayerUi {
    /// Choosing an effect: for a new layer, or for the selected one.
    pub choose: Option<Choose>,
    search: Option<Entity<InputState>>,
    /// The page of an effect that has several.
    page: &'static str,
    /// The next press on the photo places the effect's centre.
    pub point: bool,
    /// Each effect on this photo's thumbnail; None while it is drawn.
    samples: HashMap<&'static str, Option<Arc<RenderImage>>>,
    sample_key: String,
    /// The polygon being clicked, corner by corner.
    pub poly: Option<Vec<[f32; 2]>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Choose {
    New,
    Change,
}

/// The tile of a layer's kind: its id, icon and name.
fn kind_of(l: &V) -> Option<&'static catalog::Tile> {
    let kind = if own_photo(l) {
        "cut"
    } else {
        l["kind"].as_str()?
    };
    DRAW.kinds.iter().find(|k| k.0 == kind)
}

pub(super) fn effect_of(l: &V) -> Option<&'static Entry> {
    (l["kind"] == "effect")
        .then(|| catalog::effect(l["effect"]["type"].as_str()?))
        .flatten()
}

pub(super) fn layer_name(l: &V, i: usize) -> String {
    l["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .or_else(|| effect_of(l).map(|e| e.name.to_owned()))
        .or_else(|| {
            // A text shows its first words.
            let words = l["text"]["text"].as_str().filter(|_| l["kind"] == "text")?;
            let line = words.trim().lines().next()?;
            Some(line.chars().take(24).collect())
        })
        .unwrap_or_else(|| format!("{} {}", kind_of(l).map_or("レイヤー", |k| k.2), i + 1))
}

pub(super) fn new_id() -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) & 0xfff;
    format!("l{now:x}{n:03x}")
}

/// The group a layer is in, when that group exists.
fn parent_of(layers: &[V], i: usize) -> Option<&str> {
    let parent = layers.get(i)?["parent"].as_str()?;
    (layers[i]["id"] != parent
        && layers
            .iter()
            .any(|g| g["kind"] == "group" && g["id"] == parent))
    .then_some(parent)
}

/// The layers beside layer `i`, in drawing order.
pub(super) fn siblings(layers: &[V], i: usize) -> Vec<usize> {
    let parent = parent_of(layers, i);
    (0..layers.len())
        .filter(|&k| parent_of(layers, k) == parent)
        .collect()
}

/// A layer and, for a group, everything inside it.
fn inside_of(layers: &[V], i: usize) -> Vec<usize> {
    let mut found = vec![i];
    let mut next = 0;
    while next < found.len() {
        let group = &layers[found[next]];
        if group["kind"] == "group" {
            for (k, l) in layers.iter().enumerate() {
                if !found.contains(&k) && l["parent"] == group["id"] {
                    found.push(k);
                }
            }
        }
        next += 1;
    }
    found.sort_unstable();
    found
}

/// Moves a layer over the next one of its own group.
fn shift(layers: &mut [V], i: usize, up: bool, sel: &mut usize) {
    if i >= layers.len() {
        return;
    }
    let row = siblings(layers, i);
    let Some(at) = row.iter().position(|&k| k == i) else {
        return;
    };
    let to = if up {
        row.get(at + 1)
    } else {
        at.checked_sub(1).and_then(|k| row.get(k))
    };
    if let Some(&j) = to {
        layers.swap(i, j);
        if *sel == i {
            *sel = j;
        } else if *sel == j {
            *sel = i;
        }
    }
}

/// Copies a layer with everything inside it, above the original.
fn duplicate(layers: &mut Vec<V>, i: usize, sel: &mut usize) {
    let old = inside_of(layers, i);
    let ids: HashMap<String, String> = old
        .iter()
        .map(|&k| (text(&layers[k], "id"), new_id()))
        .collect();
    let twins: Vec<V> = old
        .iter()
        .map(|&k| {
            let mut d = layers[k].clone();
            d["id"] = json!(ids[&text(&d, "id")]);
            if k == i {
                if let Some(n) = d["name"].as_str().filter(|n| !n.is_empty()) {
                    d["name"] = json!(format!(
                        "{} のコピー",
                        n.chars().take(76).collect::<String>()
                    ));
                }
            } else if let Some(p) = d["parent"].as_str().and_then(|p| ids.get(p)) {
                d["parent"] = json!(p);
            }
            d
        })
        .collect();
    *sel = i + 1 + old.iter().position(|&k| k == i).unwrap_or(0);
    layers.splice(i + 1..i + 1, twins);
}

/// Puts a new layer above the selected one, or into the selected group.
fn place(layers: &mut Vec<V>, sel: &mut usize, mut layer: V) {
    let Some(at) = layers.get(*sel) else {
        layers.push(layer);
        *sel = layers.len() - 1;
        return;
    };
    if at["kind"] == "group" {
        layer["parent"] = at["id"].clone();
        layers.push(layer);
        *sel = layers.len() - 1;
        return;
    }
    if let Some(p) = parent_of(layers, *sel) {
        layer["parent"] = json!(p);
    }
    *sel += 1;
    layers.insert(*sel, layer);
}

/// Slider keys of the selected layer, such as `layer.opacity`,
/// `text.warp.bend` or `style.shadow.size`, of the selected mask part
/// (`part.feather`), the selected pin and face, the tools (`tool.size`) and
/// the canvas. `Lumen::spot` finds the object that the part before the last
/// dot names.
pub(super) fn parse_layer_key(key: &str) -> Option<(&str, &str)> {
    let (section, field) = key.rsplit_once('.')?;
    let root = section.split('.').next()?;
    matches!(
        root,
        "layer"
            | "adjust"
            | "effect"
            | "image"
            | "fill"
            | "lmask"
            | "blendIf"
            | "style"
            | "text"
            | "shape"
            | "reshape"
            | "part"
            | "pin"
            | "face"
            | "tool"
            | "toolInk"
            | "liquify"
            | "scale"
            | "canvas"
    )
    .then_some((section, field))
}

/// The mask of a layer, or the outline of a piece of the photo, created when
/// missing.
pub(super) fn mask_mut(l: &mut V) -> &mut V {
    let home = if own_photo(l) { "image.cut" } else { "mask" };
    walk(l, home)
}

/// The parts of layer `l`'s mask, created when missing.
pub(super) fn parts_mut(edits: &mut V, l: usize) -> Option<&mut Vec<V>> {
    let mask = mask_mut(edits.get_mut("layers")?.get_mut(l)?);
    Some(draw::list_of(mask, "parts"))
}

pub(super) fn note(s: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(rgb(DIM()))
        .child(s.into())
        .into_any_element()
}

pub(super) fn heading(name: impl Into<SharedString>) -> AnyElement {
    div()
        .mt_2()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(name.into())
        .into_any_element()
}

/// A panel title with one button at its right.
pub(super) fn title(name: &'static str, side: Option<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .child(
            div()
                .flex_1()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(name),
        )
        .children(side)
        .into_any_element()
}

pub(super) fn small(id: String, glyph: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px_1()
        .cursor_pointer()
        .child(icon(glyph, 15.).text_color(rgb(DIM())))
}

impl Lumen {
    pub(super) fn layers(&self) -> Vec<V> {
        self.photo
            .as_ref()
            .and_then(|p| p.edits["layers"].as_array().cloned())
            .unwrap_or_default()
    }

    /// A value of the selected layer, by the same names as the sliders.
    pub(super) fn layer_value(&self, section: &str, field: &str) -> V {
        let at = self.spot(section);
        // A pin is a list of numbers.
        match field.parse::<usize>() {
            Ok(i) if at.is_array() => at[i].clone(),
            _ => at[field].clone(),
        }
    }

    pub(super) fn layer_num(&self, section: &str, field: &str, def: f32) -> f32 {
        self.layer_value(section, field)
            .as_f64()
            .map(|v| v as f32)
            .unwrap_or(def)
    }

    pub(super) fn layer_put(&mut self, section: &str, field: &str, v: V) {
        let Some(at) = self.spot_mut(section) else {
            return;
        };
        if let (Some(list), Ok(i)) = (at.as_array_mut(), field.parse::<usize>()) {
            // The turn of a pin, which it has only once it is set.
            list.truncate(if v.is_null() { i } else { i + 1 });
            if !v.is_null() {
                list.resize(i + 1, json!(0));
                list[i] = v;
            }
        } else if let Some(o) = at.as_object_mut() {
            if v.is_null() {
                o.remove(field);
            } else {
                o.insert(field.into(), v);
            }
        }
        if Self::is_ui_only(section) {
            self.spot_changed(section, field);
        }
    }

    /// The engine's inspection index for the selected layer's mask.
    pub(super) fn layer_inspect(&self) -> Option<i64> {
        (self.inspect && self.layer_sel < self.layers().len())
            .then(|| lumen_engine::LAYER_VIEW as i64 + self.layer_sel as i64)
    }

    /// The effect of the selected layer when its centre can be placed.
    pub(super) fn point_effect(&self) -> Option<V> {
        let l = self.layers().get(self.layer_sel)?.clone();
        (l["hidden"] != true && effect_of(&l)?.point).then(|| l["effect"].clone())
    }

    fn full(&mut self, more: usize) -> bool {
        let full = self.layers().len() + more > MAX_LAYERS;
        if full {
            self.toast(format!("レイヤーは最大 {MAX_LAYERS} 枚までです"));
        }
        full
    }

    fn add_layer(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.full(1) {
            cx.notify();
            return;
        }
        if kind == "effect" {
            self.choose_effect(Choose::New, window, cx);
            return;
        }
        let blend = if kind == "group" { "pass" } else { "normal" };
        let mut layer =
            json!({"id": new_id(), "kind": kind, "opacity": 100, "blend": blend, "mask": null});
        match kind {
            "adjust" => layer["adjust"] = json!({}),
            "fill" => layer["fill"] = json!({"color": "#203060"}),
            "image" => layer["image"] = json!({}),
            _ => {
                let below = self.layers().get(self.layer_sel).cloned();
                let color = self.draw.value("color");
                let color = if color.is_string() {
                    color
                } else {
                    json!("#e03a2f")
                };
                draw::first_settings(kind, &mut layer, below.as_ref(), color);
            }
        }
        self.insert_layer("レイヤーの追加", layer, window, cx);
        self.inspect = false;
        self.draw.edit_mask = Some(false);
        self.draw.shape_draw = kind == "shape";
        self.layer_pick = kind == "image";
        if kind == "text" {
            self.focus_words("text", window, cx);
        }
        self.send_render(Want::Exact);
    }

    fn insert_layer(&mut self, name: &str, layer: V, window: &mut Window, cx: &mut Context<Self>) {
        self.rest_layer_tool();
        let mut sel = self.layer_sel;
        self.patch(name, window, cx, |e| {
            let a = e.entry("layers").or_insert_with(|| json!([]));
            if let Some(a) = a.as_array_mut() {
                place(a, &mut sel, layer);
            }
        });
        self.layer_sel = sel;
        self.sync_sliders(window, cx);
        self.send_render(Want::Exact);
    }

    /// Leaves whatever the layer panel was in the middle of.
    pub(super) fn rest_layer_tool(&mut self) {
        self.layer_new = false;
        self.layer_pick = false;
        self.mask_new = false;
        self.mask_sel = 0;
        self.stroke.clear();
        self.color = None;
        self.fx.choose = None;
        self.fx.page = "";
        self.fx.point = false;
        self.fx.poly = None;
        self.draw.rest();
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
            if e.get("layers")
                .and_then(V::as_array)
                .is_some_and(Vec::is_empty)
            {
                e.remove("layers");
            }
        });
        self.layer_sel = sel;
        self.sync_sliders(window, cx);
        self.send_render(Want::Exact);
    }

    pub(super) fn rename_layer(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name: String = name.chars().take(80).collect();
        let value = if name.is_empty() {
            V::Null
        } else {
            json!(name)
        };
        self.put_choice("layer", "name", value, "レイヤー名", window, cx);
    }

    // ----- the list --------------------------------------------------------

    fn layer_tree(
        &mut self,
        layers: &[V],
        parent: Option<&str>,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for i in (0..layers.len()).rev() {
            if parent_of(layers, i) != parent {
                continue;
            }
            rows.push(self.layer_row(i, &layers[i], depth, cx));
            if layers[i]["kind"] == "group" && layers[i]["closed"] != true && depth < 8 {
                self.layer_tree(layers, layers[i]["id"].as_str(), depth + 1, rows, cx);
            }
        }
    }

    fn layer_row(&mut self, i: usize, l: &V, depth: usize, cx: &mut Context<Self>) -> AnyElement {
        let hidden = l["hidden"] == true;
        let group = l["kind"] == "group";
        let closed = group && l["closed"] == true;
        let on = i == self.layer_sel && !self.layer_new;
        let kind = l["kind"].as_str().unwrap_or("");
        let glyph = match kind {
            "group" if !closed => "folder-open",
            _ if l["locked"] == true => "lock",
            _ => kind_of(l).map_or("layers", |k| k.1),
        };
        let mark = l["label"]
            .as_u64()
            .and_then(|n| DRAW.labels.get(n.checked_sub(1)? as usize))
            .and_then(|c| super::theme::parse_hex(c.0));
        let flag = |key: &'static str, name: &'static str, set: bool| {
            move |v: &mut Lumen, window: &mut Window, cx: &mut Context<Lumen>| {
                v.edit_layers(name, window, cx, |a, _| {
                    if let Some(o) = a.get_mut(i).and_then(V::as_object_mut) {
                        if set {
                            o.insert(key.into(), json!(true));
                        } else {
                            o.remove(key);
                        }
                    }
                })
            }
        };
        let show = flag("hidden", "レイヤーの表示", !hidden);
        let fold = flag("closed", "グループ", !closed);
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
                .on_click(cx.listener(move |v, _, window, cx| show(v, window, cx))),
            )
            .child(div().flex_none().w(px(depth.min(6) as f32 * 12.)))
            .when_some(mark, |d, c| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(4.))
                        .h(px(20.))
                        .rounded_full()
                        .bg(rgb(c)),
                )
            })
            .when(group, |d| {
                d.child(
                    small(
                        format!("layer-fold-{i}"),
                        if closed {
                            "chevron-right"
                        } else {
                            "chevron-down"
                        },
                    )
                    .on_click(cx.listener(move |v, _, window, cx| fold(v, window, cx))),
                )
            })
            // Clipped to the layer below it.
            .when(l["clip"] == true, |d| {
                d.child(icon("arrow-down", 13.).text_color(rgb(ACCENT())))
            })
            .child(
                button(format!("layer-{i}"), "", on)
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(icon(glyph, 13.).flex_none().text_color(rgb(if on {
                        super::theme::control_colors(true).2
                    } else {
                        TEXT()
                    })))
                    .child(div().min_w_0().truncate().child(layer_name(l, i)))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.rest_layer_tool();
                        v.layer_sel = i;
                        v.sync_sliders(window, cx);
                        v.send_render(Want::Exact);
                        cx.notify();
                    })),
            )
            .child(
                small(format!("layer-up-{i}"), "arrow-up").on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.edit_layers("レイヤーの順番", window, cx, |a, sel| {
                            shift(a, i, true, sel)
                        })
                    },
                )),
            )
            .child(
                small(format!("layer-down-{i}"), "arrow-down").on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.edit_layers("レイヤーの順番", window, cx, |a, sel| {
                            shift(a, i, false, sel)
                        })
                    },
                )),
            )
            .into_any_element()
    }

    // ----- choosing a photo or an effect ------------------------------------

    /// The photos an image layer can place: thumbnails of the library list.
    fn image_picker(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // An effect such as "match colour" refers to a photo as well.
        let (slot, name_key) = if self.layers()[self.layer_sel]["kind"] == "effect" {
            ("effect", "assetName")
        } else {
            ("image", "name")
        };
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
                        .child(if slot == "effect" {
                            "参照する写真を選択"
                        } else {
                            "重ねる写真を選択"
                        }),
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
            note(
                "今のライブラリ表示にある写真から選びます。選んだ写真に保存してある編集を反映して重ねます。",
            ),
        ];
        if ids.is_empty() {
            rows.push(note(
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
                        v.edit_layers("写真を選択", window, cx, |a, sel| {
                            let Some(l) = a.get_mut(*sel) else { return };
                            l[slot]["asset"] = json!(pid);
                            l[slot][name_key] = json!(pname.chars().take(200).collect::<String>());
                        });
                    })),
            );
        }
        rows.push(grid.into_any_element());
        rows
    }

    fn choose_effect(&mut self, what: Choose, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("名前で探す"));
        cx.subscribe_in(&input, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.fx.search = Some(input);
        self.fx.choose = Some(what);
        // The thumbnails show the photo as it is now.
        let key = self
            .photo
            .as_ref()
            .map(|p| format!("{}{}", p.id, p.edits))
            .unwrap_or_default();
        if key != self.fx.sample_key {
            self.fx.samples.clear();
            self.fx.sample_key = key;
        }
        cx.notify();
    }

    /// Draws the missing thumbnails, one after another on their own thread.
    fn want_samples(&mut self, list: &[&'static Entry]) {
        let missing: Vec<&'static str> = list
            .iter()
            .map(|e| e.id)
            .filter(|id| !self.fx.samples.contains_key(id))
            .collect();
        let Some(p) = self.photo.as_ref().filter(|_| !missing.is_empty()) else {
            return;
        };
        let mut photo = p.v.clone();
        photo["edits"] = p.edits.clone();
        let (s, tx, key) = (self.s.clone(), self.tx.clone(), self.fx.sample_key.clone());
        for id in &missing {
            self.fx.samples.insert(id, None);
        }
        std::thread::spawn(move || {
            for id in missing {
                let image = s.effect_sample(&photo, id).and_then(|b| super::decode(&b));
                let Ok(image) = image else { continue };
                let _ = tx.unbounded_send(Msg::Sample {
                    key: key.clone(),
                    id,
                    image,
                });
            }
        });
    }

    pub(super) fn on_sample(&mut self, key: &str, id: &'static str, image: Arc<RenderImage>) {
        if key == self.fx.sample_key {
            self.fx.samples.insert(id, Some(image));
        }
    }

    fn effect_grid(&mut self, list: &[&'static Entry], cx: &mut Context<Self>) -> AnyElement {
        self.want_samples(list);
        let current = self.layer_value("effect", "type");
        let (fill, hover, _) = super::theme::control_colors(false);
        let mut grid = div().flex().flex_row().flex_wrap().gap_1().pb_1();
        for &e in list {
            let on = self.fx.choose == Some(Choose::Change) && current == e.id;
            let picture = self.fx.samples.get(e.id).cloned().flatten();
            grid =
                grid.child(
                    div()
                        .id(SharedString::from(format!("fx-choose-{}", e.id)))
                        .w(px(91.))
                        .rounded_md()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(if on { ACCENT() } else { super::LINE() }))
                        .bg(fill)
                        .hover(move |s| s.bg(hover))
                        .cursor_pointer()
                        .child(div().w_full().h(px(62.)).children(
                            picture.map(|i| img(i).size_full().object_fit(ObjectFit::Cover)),
                        ))
                        // Two lines, so that long names can be read.
                        .child(
                            div()
                                .px_1()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .child(e.name),
                        )
                        .on_click(cx.listener(move |v, _, window, cx| v.use_effect(e, window, cx))),
                );
        }
        grid.into_any_element()
    }

    fn use_effect(&mut self, e: &'static Entry, window: &mut Window, cx: &mut Context<Self>) {
        let change = self.fx.choose == Some(Choose::Change);
        if change {
            self.rest_layer_tool();
            self.edit_layers(e.name, window, cx, |a, sel| {
                if let Some(l) = a.get_mut(*sel) {
                    l["effect"] = json!({"type": e.id});
                }
            });
        } else {
            if self.full(1) {
                cx.notify();
                return;
            }
            let layer = json!({"id": new_id(), "kind": "effect", "effect": {"type": e.id},
                "opacity": 100, "blend": "normal", "mask": null});
            self.insert_layer(e.name, layer, window, cx);
        }
        self.inspect = false;
        self.layer_pick = e.wants_photo();
        cx.notify();
    }

    fn effect_picker(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let back = button("fx-back", "戻る", false)
            .on_click(cx.listener(|v, _, _, cx| {
                v.fx.choose = None;
                cx.notify();
            }))
            .into_any_element();
        let mut rows = vec![title("フィルターを選択", Some(back))];
        let mut query = String::new();
        if let Some(input) = &self.fx.search {
            query = input.read(cx).value().trim().to_lowercase();
            rows.push(Input::new(input).small().into_any_element());
        }
        let mut any = false;
        for g in &CATALOG.groups {
            let list: Vec<&'static Entry> = CATALOG
                .effects
                .iter()
                .filter(|e| e.group == g.id)
                .filter(|e| {
                    query.is_empty()
                        || e.name.to_lowercase().contains(&query)
                        || e.id.contains(&query)
                })
                .collect();
            if list.is_empty() {
                continue;
            }
            any = true;
            if query.is_empty() {
                let mark = format!("{} 種", list.len());
                rows.push(self.fold(g.fold, g.name, mark, cx, |v, cx| {
                    vec![v.effect_grid(&list, cx)]
                }));
            } else {
                rows.push(heading(g.name));
                rows.push(self.effect_grid(&list, cx));
            }
        }
        if !any {
            rows.push(note("見つかりません。"));
        }
        rows
    }

    /// A part of the panel that opens and closes, with a note at its right.
    pub(super) fn fold(
        &mut self,
        id: &'static str,
        name: &'static str,
        mark: String,
        cx: &mut Context<Self>,
        body: impl FnOnce(&mut Self, &mut Context<Self>) -> Vec<AnyElement>,
    ) -> AnyElement {
        let open = self.sections.contains(id);
        let head = div()
            .id(SharedString::from(format!("fold-{id}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .py_2()
            .cursor_pointer()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(if open { "▾" } else { "▸" })
            .child(name)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_xs()
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(rgb(DIM()))
                    .child(mark),
            )
            .on_click(cx.listener(move |v, _, _, cx| {
                if !v.sections.remove(id) {
                    v.sections.insert(id);
                }
                cx.notify();
            }));
        let mut col = div()
            .flex_none()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(super::LINE()))
            .child(head);
        if open {
            col = col.children(body(self, cx));
        }
        col.into_any_element()
    }

    // ----- controls --------------------------------------------------------

    pub(super) fn put_choice(
        &mut self,
        section: &str,
        field: &str,
        value: V,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !Self::is_ui_only(section) {
            self.begin();
        }
        self.layer_put(section, field, value);
        self.sync_sliders(window, cx);
        if self.spot_changed(section, field) {
            self.commit(name);
        }
        cx.notify();
    }

    /// An on/off value of the selected layer. `keep_off` stores "off" too, for
    /// values that are on unless something else is stored.
    pub(super) fn lay_check(
        &mut self,
        path: String,
        name: &'static str,
        on: bool,
        keep_off: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.tick(path.clone(), name, on, cx, move |v, window, cx| {
            let Some((section, field)) = parse_layer_key(&path) else {
                return;
            };
            let value = match (on, keep_off) {
                (false, _) => json!(true),
                (true, true) => json!(false),
                (true, false) => V::Null,
            };
            v.put_choice(section, field, value, name, window, cx);
        })
    }

    /// The controls of one catalogue entry, whose values stand in `section`.
    fn catalog_controls(
        &mut self,
        e: &'static Entry,
        section: &str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let at = e
            .pages
            .iter()
            .position(|p| p.0 == self.fx.page)
            .unwrap_or(0);
        let mut prefix = String::new();
        if let Some(page) = e.pages.get(at) {
            if !page.0.is_empty() {
                prefix = format!("{}_", page.0);
            }
            let mut tabs = div().flex().flex_row().flex_wrap().gap_1().py_1();
            for (i, &(id, name)) in e.pages.iter().enumerate() {
                tabs = tabs.child(
                    button(format!("fx-page-{i}"), name, i == at)
                        .px_2()
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.fx.page = id;
                            v.color = None;
                            v.sync_sliders(window, cx);
                            cx.notify();
                        })),
                );
            }
            rows.push(tabs.into_any_element());
        }
        let values = self.spot(section).clone();
        for (list, prefix) in [(&e.params, prefix.as_str()), (&e.common, "")] {
            for p in list.iter().filter(|p| p.shown(&values)) {
                rows.push(self.catalog_control(p, section, prefix, at, cx));
            }
        }
        rows
    }

    pub(super) fn catalog_control(
        &mut self,
        p: &'static Param,
        section: &str,
        prefix: &str,
        page: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = |key: &str| format!("{section}.{prefix}{key}");
        match p.inner() {
            Param::When { .. } => div().into_any_element(),
            Param::Slider {
                key,
                name,
                range: (min, max, step),
                def,
            } => {
                let def = def.get(page).or(def.first()).copied().unwrap_or(0.);
                self.slider(spec(path(key), name, *min, *max, *step, def), cx)
            }
            Param::Choice {
                key,
                name,
                items,
                def,
            } => {
                let field = format!("{prefix}{key}");
                let current = self.layer_value(section, &field);
                let current = current.as_str().unwrap_or(def).to_owned();
                let section = section.to_owned();
                self.list_any(
                    path(key).into(),
                    (*name).into(),
                    &current,
                    items.iter().map(|&(k, n)| (k.into(), n.into())).collect(),
                    cx,
                    move |v, value, window, cx| {
                        v.put_choice(&section, &field, json!(value), name, window, cx)
                    },
                )
            }
            Param::Color { key, name, def } => {
                let current = self.layer_value(section, &format!("{prefix}{key}"));
                let current = current.as_str().unwrap_or(def).to_owned();
                self.color_field(path(key), name, &current, cx)
            }
            Param::Flag { key, name, def } => {
                let on = self
                    .layer_value(section, &format!("{prefix}{key}"))
                    .as_bool()
                    .unwrap_or(*def);
                self.lay_check(path(key), name, on, *def, cx)
            }
            Param::Photo { name } => {
                let chosen = self.layer_value(section, "assetName");
                let label = match chosen.as_str() {
                    Some(n) if !n.is_empty() => n.to_owned(),
                    _ if self.layer_value(section, "asset").is_string() => "選択した写真".into(),
                    _ => (*name).to_owned(),
                };
                self.photo_row(label, cx)
            }
        }
    }

    pub(super) fn photo_row(&mut self, label: String, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().truncate().text_xs().child(label))
            .child(
                button("layer-image", "写真を選択", false).on_click(cx.listener(|v, _, _, cx| {
                    v.layer_pick = true;
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    // ----- the selected layer ----------------------------------------------

    fn layer_body(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(rows) = self.draw_body(l, cx) {
            return rows;
        }
        let mut rows = Vec::new();
        match l["kind"].as_str().unwrap_or("") {
            "group" => {
                let n = inside_of(&self.layers(), self.layer_sel).len() - 1;
                rows.push(heading("グループ"));
                rows.push(note(format!(
                    "{}描画モードが「通過」なら中のレイヤーを順に重ね、それ以外なら全体を 1 枚として重ねます。",
                    if n > 0 {
                        format!("{n} 枚のレイヤーが入っています。")
                    } else {
                        "まだ空です。レイヤーを選び、「グループ」でここに入れます。".into()
                    }
                )));
            }
            "effect" => {
                let entry = effect_of(l);
                rows.push(
                    div()
                        .mt_2()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(entry.map_or("フィルター", |e| e.name)),
                        )
                        .child(button("fx-change", "変更", false).on_click(cx.listener(
                            |v, _, window, cx| v.choose_effect(Choose::Change, window, cx),
                        )))
                        .into_any_element(),
                );
                let Some(e) = entry else { return rows };
                if e.point {
                    let on = self.fx.point;
                    rows.push(
                        button("fx-point", "写真上で位置を指定", on)
                            .text_center()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.fx.point = !on;
                                if !on {
                                    v.toast("写真をクリックまたはドラッグして位置を決めてください");
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                rows.extend(self.catalog_controls(e, "effect", cx));
                rows.push(if e.params.is_empty() {
                    note("設定はありません。強さは不透明度で変えられます。")
                } else {
                    button("fx-reset", "初期値に戻す", false)
                        .text_center()
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.color = None;
                            v.edit_layers("フィルターを初期化", window, cx, |a, sel| {
                                let Some(l) = a.get_mut(*sel) else { return };
                                // The photo it refers to stays.
                                if let Some(o) = l["effect"].as_object_mut() {
                                    o.retain(|k, _| {
                                        matches!(k.as_str(), "type" | "asset" | "assetName")
                                    });
                                }
                            })
                        }))
                        .into_any_element()
                });
            }
            _ => {
                rows.push(heading("調整"));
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

    fn layer_buttons(&mut self, i: usize, group: bool, cx: &mut Context<Self>) -> AnyElement {
        let locked = self.current_layer()["locked"] == true;
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .mt_2()
            .child(button("layer-rename", "名前", false).on_click(cx.listener(
                move |v, _, window, cx| {
                    let name = v
                        .layers()
                        .get(i)
                        .map(|l| layer_name(l, i))
                        .unwrap_or_default();
                    v.start_naming(Naming::Layer, name, window, cx)
                },
            )))
            .child(button("layer-dup", "複製", false).on_click(cx.listener(
                move |v, _, window, cx| {
                    let n = inside_of(&v.layers(), i).len();
                    if v.full(n) {
                        cx.notify();
                        return;
                    }
                    v.rest_layer_tool();
                    v.edit_layers("レイヤーの複製", window, cx, |a, sel| {
                        duplicate(a, i, sel)
                    })
                },
            )))
            .child(
                button("layer-group", "グループ化", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        if v.full(1) {
                            cx.notify();
                            return;
                        }
                        v.rest_layer_tool();
                        v.edit_layers("グループ化", window, cx, |a, sel| {
                            if i >= a.len() {
                                return;
                            }
                            let mut g = json!({"id": new_id(), "kind": "group", "opacity": 100,
                            "blend": "pass", "mask": null});
                            if let Some(p) = parent_of(a, i) {
                                g["parent"] = json!(p);
                            }
                            a[i]["parent"] = g["id"].clone();
                            a.insert(i + 1, g);
                            *sel = i + 1;
                        })
                    },
                )),
            )
            .when(group, |d| {
                d.child(button("layer-ungroup", "解除", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.rest_layer_tool();
                        v.edit_layers("グループを解除", window, cx, |a, sel| {
                            if i >= a.len() {
                                return;
                            }
                            let g = a.remove(i);
                            for l in a.iter_mut().filter(|l| l["parent"] == g["id"]) {
                                if g["parent"].is_string() {
                                    l["parent"] = g["parent"].clone();
                                } else if let Some(o) = l.as_object_mut() {
                                    o.remove("parent");
                                }
                            }
                            *sel = i.min(a.len()).saturating_sub(1);
                        })
                    },
                )))
            })
            .child(
                draw::square(
                    "layer-lock",
                    if locked { "lock" } else { "lock-open" },
                    locked,
                )
                .on_click(cx.listener(move |v, _, window, cx| {
                    let value = if locked { V::Null } else { json!(true) };
                    v.put_choice("layer", "locked", value, "ロック", window, cx)
                })),
            )
            .child(
                draw::square("layer-del", "trash-2", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        if locked {
                            v.toast("ロックされています。先にロックを解除してください。");
                            cx.notify();
                            return;
                        }
                        v.rest_layer_tool();
                        v.edit_layers("レイヤーの削除", window, cx, |a, sel| {
                            if i >= a.len() {
                                return;
                            }
                            let gone: HashSet<usize> = inside_of(a, i).into_iter().collect();
                            let mut k = 0;
                            a.retain(|_| {
                                k += 1;
                                !gone.contains(&(k - 1))
                            });
                            *sel = (*sel).min(a.len().saturating_sub(1));
                        })
                    },
                )),
            )
            .into_any_element()
    }

    /// The layer tool: the list (top layer first), then the selected layer.
    pub(super) fn layer_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(rows) = self.font_page(cx) {
            return rows;
        }
        let layers = self.layers();
        if self.layer_sel >= layers.len() {
            self.layer_sel = layers.len().saturating_sub(1);
        }
        if self.fx.choose.is_some() {
            return self.effect_picker(cx);
        }
        if self.layer_pick && self.layer_sel < layers.len() {
            return self.image_picker(cx);
        }
        let picking = layers.is_empty() || self.layer_new;
        let side = if !picking {
            Some(
                button("layer-new", "新規", false).on_click(cx.listener(|v, _, _, cx| {
                    v.layer_new = true;
                    cx.notify();
                })),
            )
        } else if !layers.is_empty() {
            Some(
                button("layer-back", "戻る", false).on_click(cx.listener(|v, _, _, cx| {
                    v.layer_new = false;
                    cx.notify();
                })),
            )
        } else {
            None
        };
        let mut rows = vec![title(
            if picking {
                "新規レイヤー"
            } else {
                "レイヤー"
            },
            side.map(|b| b.into_any_element()),
        )];
        self.layer_tree(&layers, None, 0, &mut rows, cx);
        if picking {
            let mut grid = div().flex().flex_row().flex_wrap().gap_1().mt_2();
            for &(kind, glyph, name) in &DRAW.kinds {
                grid =
                    grid.child(tile(format!("layer-kind-{kind}"), glyph, name).on_click(
                        cx.listener(move |v, _, window, cx| v.add_layer(kind, window, cx)),
                    ));
            }
            rows.push(grid.into_any_element());
            rows.push(note(
                "調整レイヤーで部分的な補正、フィルターでぼかしや絵画調などの加工、塗りつぶしで色やグラデーション、画像レイヤーで別の写真を重ねます。「描画と修復」にはコピースタンプや赤目修正、「ゆがみと変形」には顔の調整もあります。文字、図形、ブラシで描いたものも、すべて後から変えられます。",
            ));
            rows.push(self.comps_part(cx));
            return rows;
        }
        let i = self.layer_sel;
        let l = layers[i].clone();
        let group = l["kind"] == "group";
        rows.push(self.layer_buttons(i, group, cx));
        rows.extend(self.name_row(Naming::Layer, cx));
        let blend = l["blend"]
            .as_str()
            .unwrap_or(if group { "pass" } else { "normal" })
            .to_owned();
        let blends: Vec<(&'static str, &'static str)> = group
            .then_some(("pass", "通過"))
            .into_iter()
            .chain(CATALOG.blends.iter().copied())
            .collect();
        rows.push(self.list(
            "layer-blend",
            "描画モード",
            &blend,
            &blends,
            cx,
            |v, value, window, cx| {
                v.put_choice("layer", "blend", json!(value), "描画モード", window, cx)
            },
        ));
        rows.push(self.slider(spec("layer.opacity", "不透明度", 0., 100., 1., 100.), cx));
        if !group {
            rows.push(self.slider(
                spec("layer.fillOpacity", "塗りの不透明度", 0., 100., 1., 100.),
                cx,
            ));
        }
        if siblings(&layers, i).first() != Some(&i) {
            rows.push(self.lay_check(
                "layer.clip".into(),
                "下のレイヤーでクリッピング",
                l["clip"] == true,
                false,
                cx,
            ));
        }
        let own = inside_of(&layers, i);
        let mut groups: Vec<(SharedString, SharedString)> = vec![("".into(), "なし".into())];
        for (k, g) in layers.iter().enumerate() {
            if g["kind"] == "group" && !own.contains(&k) {
                groups.push((text(g, "id").into(), layer_name(g, k).into()));
            }
        }
        if groups.len() > 1 {
            let current = parent_of(&layers, i).unwrap_or("").to_owned();
            rows.push(self.list_any(
                "layer-parent".into(),
                "グループ".into(),
                &current,
                groups,
                cx,
                |v, value, window, cx| {
                    let value = if value.is_empty() {
                        V::Null
                    } else {
                        json!(value)
                    };
                    v.put_choice("layer", "parent", value, "グループ", window, cx)
                },
            ));
        }
        rows.extend(self.target_row(cx));
        rows.extend(self.layer_body(&l, cx));
        rows.extend(self.layer_folds(&l, cx));
        rows.push(self.place_fold(&l, cx));
        rows.push(self.style_part(&l, cx));
        rows.push(self.blend_if_part(&l, cx));
        rows.extend(self.mask_section(&l, cx));
        rows.push(self.comps_part(cx));
        rows
    }

    fn style_part(&mut self, l: &V, cx: &mut Context<Self>) -> AnyElement {
        let on = |s: &Entry| l["style"][s.id].is_object() && l["style"][s.id]["off"] != true;
        let used: Vec<&str> = CATALOG
            .styles
            .iter()
            .filter(|s| on(s))
            .map(|s| s.name)
            .collect();
        let shown: Vec<bool> = CATALOG.styles.iter().map(on).collect();
        self.fold(
            "layer-style",
            "レイヤー効果",
            used.join("、"),
            cx,
            |v, cx| {
                let mut rows = Vec::new();
                for (s, shown) in CATALOG.styles.iter().zip(shown) {
                    rows.push(v.tick(
                        format!("style-{}", s.id),
                        s.name,
                        shown,
                        cx,
                        move |v, window, cx| {
                            v.color = None;
                            let value = if shown { json!(true) } else { V::Null };
                            // Switched off, a style keeps its settings.
                            v.put_choice(
                                &format!("style.{}", s.id),
                                "off",
                                value,
                                "レイヤー効果",
                                window,
                                cx,
                            );
                        },
                    ));
                    if shown {
                        rows.push(
                            div()
                                .pl_2()
                                .ml_1()
                                .mb_2()
                                .border_l_2()
                                .border_color(rgb(super::LINE()))
                                .flex()
                                .flex_col()
                                .children(v.catalog_controls(s, &format!("style.{}", s.id), cx))
                                .into_any_element(),
                        );
                    }
                }
                rows.push(note("マスクや画像の輪郭に沿って、影や縁取りを付けます。"));
                rows
            },
        )
    }

    fn blend_if_part(&mut self, l: &V, cx: &mut Context<Self>) -> AnyElement {
        let on = l["blendIf"].is_object();
        let channel = l["blendIf"]["channel"]
            .as_str()
            .unwrap_or("gray")
            .to_owned();
        let mark = if on { "使用中" } else { "" };
        self.fold(
            "layer-if",
            "ブレンド条件",
            mark.into(),
            cx,
            |v, cx| {
                let mut rows = vec![v.tick(
                    "blend-if".into(),
                    "明るさで表示する範囲を限定",
                    on,
                    cx,
                    move |v, window, cx| {
                        let value = if on { V::Null } else { json!({}) };
                        v.put_choice("layer", "blendIf", value, "ブレンド条件", window, cx)
                    },
                )];
                if !on {
                    return rows;
                }
                rows.push(v.list(
                    "blend-if-channel",
                    "チャンネル",
                    &channel,
                    &[
                        ("gray", "グレー"),
                        ("red", "レッド"),
                        ("green", "グリーン"),
                        ("blue", "ブルー"),
                    ],
                    cx,
                    |v, value, window, cx| {
                        v.put_choice(
                            "blendIf",
                            "channel",
                            json!(value),
                            "ブレンド条件",
                            window,
                            cx,
                        )
                    },
                ));
                for (k, n, def) in [
                    ("thisLow", "このレイヤー：暗い側", 0.),
                    ("thisHigh", "このレイヤー：明るい側", 255.),
                    ("underLow", "下のレイヤー：暗い側", 0.),
                    ("underHigh", "下のレイヤー：明るい側", 255.),
                    ("soft", "なじませ", 20.),
                ] {
                    rows.push(v.slider(spec(format!("blendIf.{k}"), n, 0., 255., 1., def), cx));
                }
                rows
            },
        )
    }

    fn mask_section(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mask = mask_of(l);
        let parts = mask["parts"].as_array().map_or(0, Vec::len);
        let invert = mask["invert"] == true;
        let own = own_photo(l);
        let add = button("part-new", "部品を追加", self.mask_new)
            .on_click(cx.listener(|v, _, _, cx| {
                v.mask_new = !v.mask_new;
                v.fx.point = false;
                v.fx.poly = None;
                cx.notify();
            }))
            .into_any_element();
        let mut rows = vec![
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgb(super::LINE()))
                .child(title(
                    if own {
                        "切り抜く範囲"
                    } else {
                        "マスク"
                    },
                    Some(add),
                ))
                .into_any_element(),
        ];
        if parts == 0 && !self.mask_new {
            rows.push(note(if own {
                "写真全体を写しています。"
            } else {
                "マスクがないため、写真全体にかかります。"
            }));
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
                        let value = if invert { V::Null } else { json!(true) };
                        v.put_choice("lmask", "invert", value, "マスクの反転", window, cx)
                    },
                )))
                .when(parts > 0, |d| {
                    d.child(button("mask-store", "保存", false).on_click(cx.listener(
                        |v, _, window, cx| {
                            let n = v
                                .photo
                                .as_ref()
                                .and_then(|p| p.edits["selections"].as_array().map(Vec::len))
                                .unwrap_or(0);
                            let name = format!("選択範囲 {}", n + 1);
                            v.start_naming(Naming::Mask, name, window, cx)
                        },
                    )))
                })
                .into_any_element(),
        );
        rows.extend(self.name_row(Naming::Mask, cx));
        if parts > 0 {
            for (k, n, min, def) in [
                ("density", "マスクの濃度", 0., 100.),
                ("grow", "縮小 − 拡張", -100., 0.),
                ("smooth", "輪郭を滑らかに", 0., 0.),
                ("feather", "境界をぼかす", 0., 0.),
                ("border", "境界線だけにする（幅）", 0., 0.),
            ] {
                rows.push(self.slider(spec(format!("lmask.{k}"), n, min, 100., 1., def), cx));
            }
            if l["kind"] == "image" {
                let name = "縁に残った背景の色を消す";
                rows.push(self.slider(spec("lmask.clean", name, 0., 100., 1., 0.), cx));
            }
        }
        rows.extend(self.part_rows(cx));
        rows
    }
}

impl LayerUi {
    /// Whether the search field has the keyboard.
    pub fn focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.choose.is_some()
            && self
                .search
                .as_ref()
                .is_some_and(|i| gpui::Focusable::focus_handle(i.read(cx), cx).is_focused(window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(layers: &[V]) -> Vec<String> {
        layers.iter().map(|l| text(l, "id")).collect()
    }
    fn stack() -> Vec<V> {
        [
            json!({"id": "a", "kind": "adjust"}),
            json!({"id": "g", "kind": "group"}),
            json!({"id": "b", "kind": "fill", "parent": "g", "name": "B"}),
            json!({"id": "h", "kind": "group", "parent": "g"}),
            json!({"id": "c", "kind": "adjust", "parent": "h"}),
            json!({"id": "d", "kind": "adjust"}),
        ]
        .into()
    }

    #[test]
    fn groups_hold_their_layers() {
        let l = stack();
        assert_eq!(inside_of(&l, 1), [1, 2, 3, 4]);
        assert_eq!(inside_of(&l, 0), [0]);
        assert_eq!(siblings(&l, 0), [0, 1, 5]);
        assert_eq!(siblings(&l, 2), [2, 3]);
        assert_eq!(parent_of(&l, 4), Some("h"));
        // A group that is gone leaves its layers at the top.
        assert_eq!(
            parent_of(&[json!({"id": "x", "parent": "nowhere"})], 0),
            None
        );
    }

    #[test]
    fn a_layer_moves_past_a_whole_group() {
        let (mut l, mut sel) = (stack(), 0);
        shift(&mut l, 0, true, &mut sel);
        assert_eq!(ids(&l), ["g", "a", "b", "h", "c", "d"]);
        assert_eq!(sel, 1);
        shift(&mut l, 1, false, &mut sel);
        assert_eq!((ids(&l), sel), (ids(&stack()), 0));
        // Nothing below the first one.
        shift(&mut l, 0, false, &mut sel);
        assert_eq!(ids(&l), ids(&stack()));
    }

    #[test]
    fn a_copied_group_has_its_own_layers() {
        let (mut l, mut sel) = (stack(), 1);
        duplicate(&mut l, 1, &mut sel);
        assert_eq!(l.len(), 10);
        assert_eq!(l[sel]["kind"], "group");
        let twins = inside_of(&l, sel);
        assert_eq!(twins.len(), 4);
        let mut all = ids(&l);
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 10, "every id is its own");
        assert_eq!(
            inside_of(&l, l.iter().position(|x| x["id"] == "g").unwrap()).len(),
            4
        );
        lumen_engine::validate_layers(&V::Array(vec![l[sel].clone()])).unwrap();
    }

    #[test]
    fn a_new_layer_goes_where_the_selection_is() {
        let (mut l, mut sel) = (stack(), 2);
        place(&mut l, &mut sel, json!({"id": "n"}));
        assert_eq!((sel, &l[3]["parent"]), (3, &json!("g")));
        let (mut l, mut sel) = (stack(), 1);
        place(&mut l, &mut sel, json!({"id": "n"}));
        assert_eq!((sel, &l[6]["parent"]), (6, &json!("g")));
        let (mut l, mut sel) = (Vec::new(), 0);
        place(&mut l, &mut sel, json!({"id": "n"}));
        assert_eq!((l.len(), sel), (1, 0));
    }

    #[test]
    fn slider_keys_reach_into_styles() {
        assert_eq!(
            parse_layer_key("style.shadow.size"),
            Some(("style.shadow", "size"))
        );
        assert_eq!(
            parse_layer_key("effect.r_black"),
            Some(("effect", "r_black"))
        );
        assert_eq!(parse_layer_key("mask0.r"), None);
        assert_eq!(
            parse_layer_key("part.text.size"),
            Some(("part.text", "size"))
        );
        assert_eq!(parse_layer_key("gradeSat.x"), None);
        // A piece of the photo keeps its outline with itself.
        let mut e = json!({"layers": [{"kind": "image", "image": {"asset": "@base"}}]});
        parts_mut(&mut e, 0).unwrap().push(json!({"kind": "luma"}));
        assert_eq!(e["layers"][0]["image"]["cut"]["parts"][0]["kind"], "luma");
    }
}
