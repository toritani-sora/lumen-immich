//! Layers that bring their own picture (text, shapes, painting), bend what
//! lies below, or hold a piece of the photo; the layer comps; and what the
//! crop tool and the info panel can do beyond a box and a list. As in the
//! browser's draw.js. What exists, with every range and default, comes from
//! `static/draw.json`. The photo side is in handles.rs.
use super::catalog::{self, Brush, DRAW, Param, Tile};
use super::develop::spec;
use super::handles::Drag;
use super::layers::{self, heading, new_id, note};
use super::tools::{Naming, Tool, icon};
use super::{ACCENT, DIM, LINE, Lumen, Msg, Want, button, text, theme};
use gpui::{
    AnyElement, Context, Entity, RenderImage, SharedString, Window, div, prelude::*, px, rgb,
};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use serde_json::{Value as V, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const FILE: &str = "native-draw.json";
/// Kinds of layers that are worked on directly on the photo.
const DRAWN: [&str; 5] = ["text", "shape", "paint", "reshape", "image"];
const NULL: V = V::Null;

/// The field for the words of a text layer or of a text in a mask.
struct Words {
    /// The photo, layer and part it belongs to.
    of: String,
    input: Entity<TextareaState>,
}

/// Choosing a typeface for the text under `section`.
struct FontList {
    section: String,
    search: Entity<InputState>,
    /// Only those with Japanese letters.
    ja: bool,
}

pub(super) struct DrawUi {
    /// The settings of the tools. They are this computer's, not the photo's:
    /// `tool`, `group`, `last`, `set`, `ink`, `push`, `liquify`, `loose`.
    kept: V,
    /// Whether the photo works on the mask: None follows the layer's kind.
    pub edit_mask: Option<bool>,
    /// What is dragged on the photo: "" the whole, "corners", "net", "pins",
    /// "face".
    pub grip: &'static str,
    pub pin: Option<usize>,
    pub face: usize,
    /// Choosing where to copy from; the place, and its distance while painting.
    pub src_pick: bool,
    pub source: Option<[f64; 2]>,
    pub src_offset: Option<[f64; 2]>,
    /// An outline drawn for a patch or an area, in points of the screen from
    /// the photo's corner, and how far it was dragged.
    pub area: Vec<[f64; 2]>,
    pub area_by: Option<[f64; 2]>,
    pub line: Option<[[f64; 2]; 2]>,
    /// The chosen point of the pen: its line and its place on it.
    pub knot: Option<(usize, usize)>,
    pub shape_draw: bool,
    pub pen_whole: bool,
    pub quad: usize,
    pub quad_from: bool,
    pub quad_draw: bool,
    /// The stroke being drawn that the photo does not show yet.
    pub trail: Option<V>,
    pub trail_until: u64,
    pub last_point: Option<[f64; 2]>,
    /// The crop tool: "" the box, "result", or "keep" for painting.
    pub crop_view: &'static str,
    pub ruler: bool,
    pub note_tool: &'static str,
    pub measure: Option<V>,
    pub spots: bool,
    pub spot_image: Option<Arc<RenderImage>>,
    /// Kept or frozen places, drawn over the photo.
    pub film: Option<Arc<RenderImage>>,
    pub snap: [bool; 2],
    pub drag: Option<Drag>,
    /// Counts presses, so that a held brush stops when it is let go.
    pub held: u64,
    /// Boxes of text and placed photos, which only the engine knows.
    pub boxes: RefCell<HashMap<String, Option<Option<[f64; 5]>>>>,
    words: HashMap<&'static str, Words>,
    typed: Option<Instant>,
    fonts: Option<FontList>,
}

fn known(list: &'static [Tile], id: &str) -> &'static str {
    list.iter().find(|t| t.0 == id).unwrap_or(&list[0]).0
}

impl DrawUi {
    pub fn load(home: &std::path::Path) -> Self {
        let mut kept: V = std::fs::read(home.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .filter(V::is_object)
            .unwrap_or_else(|| json!({}));
        for k in ["set", "ink", "liquify", "last"] {
            if !kept[k].is_object() {
                kept[k] = json!({});
            }
        }
        Self {
            kept,
            edit_mask: None,
            grip: "",
            pin: None,
            face: 0,
            src_pick: false,
            source: None,
            src_offset: None,
            area: Vec::new(),
            area_by: None,
            line: None,
            knot: None,
            shape_draw: false,
            pen_whole: false,
            quad: 0,
            quad_from: false,
            quad_draw: false,
            trail: None,
            trail_until: u64::MAX,
            last_point: None,
            crop_view: "",
            ruler: false,
            note_tool: "",
            measure: None,
            spots: false,
            spot_image: None,
            film: None,
            snap: [false; 2],
            drag: None,
            held: 0,
            boxes: RefCell::default(),
            words: HashMap::new(),
            typed: None,
            fonts: None,
        }
    }

    pub fn tool(&self) -> &'static Brush {
        catalog::brush(self.kept["tool"].as_str().unwrap_or("brush"))
    }
    pub fn push(&self) -> &'static str {
        known(&DRAW.push, self.kept["push"].as_str().unwrap_or_default())
    }
    pub fn loose(&self) -> bool {
        self.kept["loose"] == true
    }
    pub fn values(&self) -> &V {
        &self.kept["set"][self.tool().id]
    }
    pub fn ink(&self) -> &V {
        &self.kept["ink"][self.tool().id]
    }
    /// The value of a tool's setting, or its default.
    pub fn value(&self, key: &str) -> V {
        let t = self.tool();
        match &self.values()[key] {
            V::Null => t
                .params
                .iter()
                .chain(&t.more)
                .find(|p| p.key() == key)
                .map(Param::default)
                .unwrap_or_default(),
            v => v.clone(),
        }
    }
    pub fn push_value(&self, key: &str) -> f64 {
        self.kept["liquify"][key].as_f64().unwrap_or_else(|| {
            let p = DRAW.push_params.iter().find(|p| p.key() == key);
            p.and_then(|p| p.default().as_f64()).unwrap_or(0.)
        })
    }
    /// Leaves whatever belongs to one layer.
    pub fn rest(&mut self) {
        self.edit_mask = None;
        self.grip = "";
        self.pin = None;
        self.face = 0;
        self.src_pick = false;
        self.area.clear();
        self.area_by = None;
        self.line = None;
        self.knot = None;
        self.shape_draw = false;
        self.quad_from = false;
        self.trail = None;
        self.drag = None;
        self.fonts = None;
    }
    /// Leaves what belongs to one photo.
    pub fn leave_photo(&mut self) {
        self.rest();
        self.crop_view = "";
        self.ruler = false;
        self.note_tool = "";
        self.measure = None;
        self.quad_draw = false;
        self.pen_whole = false;
        self.source = None;
        self.src_offset = None;
        self.last_point = None;
    }
    pub fn focused(&self, window: &Window, cx: &gpui::App) -> bool {
        use gpui::Focusable;
        self.words
            .values()
            .any(|w| w.input.read(cx).focus_handle(cx).is_focused(window))
            || self
                .fonts
                .as_ref()
                .is_some_and(|f| f.search.read(cx).focus_handle(cx).is_focused(window))
    }
}

/// Whether a layer is a piece cut out of this photo; its outline is kept
/// with the piece instead of in a mask.
pub(super) fn own_photo(l: &V) -> bool {
    l["kind"] == "image" && l["image"]["asset"] == lumen_engine::OWN_PHOTO
}
pub(super) fn mask_of(l: &V) -> &V {
    if own_photo(l) {
        &l["image"]["cut"]
    } else {
        &l["mask"]
    }
}
fn parts_of(l: &V) -> &[V] {
    mask_of(l)["parts"].as_array().map_or(&[], Vec::as_slice)
}

/// What carries a layer's bend: "text", "shape", "image" or "reshape".
fn warp_home(l: &V) -> Option<&'static str> {
    match l["kind"].as_str()? {
        "text" => Some("text"),
        "shape" => Some("shape"),
        "image" => Some("image"),
        "reshape" if l["reshape"]["type"] == "free" => Some("reshape"),
        _ => None,
    }
}
/// Where the pins of a layer are kept.
pub(super) fn pin_home(l: &V) -> Option<String> {
    if l["kind"] == "reshape" && l["reshape"]["type"] == "puppet" {
        return Some("reshape".into());
    }
    warp_home(l).map(|h| format!("{h}.warp"))
}

/// Settings of the tools rather than of the photo.
fn ui_only(section: &str) -> bool {
    matches!(section, "tool" | "toolInk" | "liquify")
}

/// The object a dotted path names inside `at`, created when missing.
pub(super) fn walk<'a>(mut at: &'a mut V, path: &str) -> &'a mut V {
    for name in path.split('.').filter(|n| !n.is_empty()) {
        if !at.is_object() {
            *at = json!({});
        }
        at = &mut at[name];
    }
    if at.is_null() {
        *at = json!({});
    }
    at
}

pub(super) fn list_of<'a>(at: &'a mut V, key: &str) -> &'a mut Vec<V> {
    if !at.is_object() {
        *at = json!({});
    }
    if !at[key].is_array() {
        at[key] = json!([]);
    }
    at[key].as_array_mut().expect("just made")
}

/// The settings of a new layer of this kind; "cut" is a piece of the photo.
pub(super) fn first_settings(kind: &str, layer: &mut V, below: Option<&V>, color: V) {
    match kind {
        "text" => {
            layer["text"] = json!({"text": "テキスト", "size": 12, "weight": 700,
                "align": "center", "x": 0.5, "y": 0.45, "fill": {"color": "#ffffff"}});
        }
        "shape" => {
            layer["shape"] = json!({"type": "rect", "x": 0.5, "y": 0.5, "w": 0.4, "h": 0.3,
                "fill": {"color": color}});
        }
        "paint" => layer["paint"] = json!({"strokes": []}),
        "reshape" => layer["reshape"] = json!({"type": "liquify"}),
        "cut" => {
            let from = below
                .map(mask_of)
                .filter(|m| m["parts"].as_array().is_some_and(|p| !p.is_empty()));
            layer["kind"] = json!("image");
            layer["image"] = json!({"asset": lumen_engine::OWN_PHOTO,
                "cut": from.cloned().unwrap_or_else(|| json!({}))});
        }
        _ => {}
    }
}

/// The settings of a new mask part of this file's kinds.
pub(super) fn first_part(kind: &str) -> Option<V> {
    Some(match kind {
        "text" => json!({"kind": kind, "text": {"text": "テキスト", "size": 18, "weight": 800,
            "align": "center", "x": 0.5, "y": 0.4}}),
        "path" => json!({"kind": kind,
            "shape": {"type": "path", "x": 0.5, "y": 0.5, "w": 1, "h": 1, "paths": []}}),
        "channel" => json!({"kind": kind, "channel": "luma"}),
        _ => return None,
    })
}

fn row() -> gpui::Div {
    div().flex().flex_row().items_center().gap_1()
}

/// A small tile of a grid to choose from.
fn choice(
    id: String,
    glyph: &'static str,
    name: &'static str,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let glass = theme::STYLE_NOW() == theme::GLASS;
    let (fill, hover, ink) = theme::control_colors(on);
    div()
        .id(SharedString::from(id))
        .flex_none()
        .h(px(54.))
        .px(px(2.))
        .rounded(px(match theme::STYLE_NOW() {
            theme::GLASS | theme::DIAL => 14.,
            _ => 7.,
        }))
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .when(glass && on, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
        .child(icon(glyph, 17.).flex_none().text_color(rgb(ink)))
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(13.))
                .text_center()
                .text_color(rgb(ink))
                .child(name),
        )
}

/// A button with only an icon.
pub(super) fn square(
    id: impl Into<SharedString>,
    glyph: &'static str,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let (fill, hover, ink) = theme::control_colors(on);
    div()
        .id(id.into())
        .flex_none()
        .w(px(32.))
        .h(px(28.))
        .rounded_md()
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(glyph, 15.).text_color(rgb(ink)))
}

impl Lumen {
    // ----- where values live ------------------------------------------------

    pub(super) fn current_layer(&self) -> &V {
        self.photo
            .as_ref()
            .map_or(&NULL, |p| &p.edits["layers"][self.layer_sel])
    }

    /// The object that a section of a slider key names.
    pub(super) fn spot(&self, section: &str) -> &V {
        let Some(p) = &self.photo else { return &NULL };
        let (root, rest) = section.split_once('.').unwrap_or((section, ""));
        let l = &p.edits["layers"][self.layer_sel];
        let mut at = match root {
            "tool" => self.draw.values(),
            "toolInk" => self.draw.ink(),
            "liquify" => &self.draw.kept["liquify"],
            "scale" => &p.edits["contentScale"],
            "canvas" => &p.edits["canvas"],
            "layer" => l,
            "lmask" => mask_of(l),
            "part" => &mask_of(l)["parts"][self.mask_sel],
            "face" => &l["reshape"]["faces"][self.draw.face],
            "pin" => {
                let mut at = l;
                for name in pin_home(l).unwrap_or_default().split('.') {
                    at = &at[name];
                }
                &at["pins"][self.draw.pin.unwrap_or(usize::MAX)]
            }
            name => &l[name],
        };
        for name in rest.split('.').filter(|n| !n.is_empty()) {
            at = &at[name];
        }
        at
    }

    /// The same, to be changed; made when missing.
    pub(super) fn spot_mut(&mut self, section: &str) -> Option<&mut V> {
        let (root, rest) = section.split_once('.').unwrap_or((section, ""));
        let tool = self.draw.tool().id;
        let (pin, face, part, layer) =
            (self.draw.pin, self.draw.face, self.mask_sel, self.layer_sel);
        let at = match root {
            "tool" => walk(&mut self.draw.kept["set"], tool),
            "toolInk" => walk(&mut self.draw.kept["ink"], tool),
            "liquify" => &mut self.draw.kept["liquify"],
            _ => {
                let edits = &mut self.photo.as_mut()?.edits;
                match root {
                    "scale" => walk(edits, "contentScale"),
                    "canvas" => walk(edits, "canvas"),
                    _ => {
                        let l = edits.get_mut("layers")?.get_mut(layer)?;
                        match root {
                            "layer" => l,
                            "lmask" => layers::mask_mut(l),
                            "part" => layers::mask_mut(l).get_mut("parts")?.get_mut(part)?,
                            "face" => l.get_mut("reshape")?.get_mut("faces")?.get_mut(face)?,
                            "pin" => {
                                let home = pin_home(l)?;
                                walk(l, &home).get_mut("pins")?.get_mut(pin?)?
                            }
                            name => walk(l, name),
                        }
                    }
                }
            }
        };
        Some(if rest.is_empty() { at } else { walk(at, rest) })
    }

    /// After a change under `section`: false when it is only a tool's setting,
    /// which is kept at once and needs no new picture.
    pub(super) fn spot_changed(&mut self, section: &str, field: &str) -> bool {
        if matches!(section, "scale" | "canvas") {
            self.draw.crop_view = "result";
        }
        if !ui_only(section) {
            return true;
        }
        // The painting colour is one for all tools.
        if section == "tool" && field == "color" {
            let color = self.draw.value("color");
            for t in DRAW
                .tools
                .iter()
                .filter(|t| t.params.iter().any(|p| p.key() == "color"))
            {
                walk(&mut self.draw.kept["set"], t.id)["color"] = color.clone();
            }
        }
        self.keep_tools();
        false
    }

    pub(super) fn is_ui_only(section: &str) -> bool {
        ui_only(section)
    }

    fn keep_tools(&self) {
        let _ = std::fs::write(self.s.home.join(FILE), self.draw.kept.to_string());
    }

    /// Whether the photo works on the layer itself and not on its mask.
    pub(super) fn on_content(&self) -> bool {
        let l = self.current_layer();
        let kind = l["kind"].as_str().unwrap_or_default();
        if self.tool != Tool::Mask
            || self.layer_new
            || self.mask_new
            || self.layer_pick
            || self.fx.choose.is_some()
            || !DRAWN.contains(&kind)
        {
            return false;
        }
        !self.edits_mask() || parts_of(l).get(self.mask_sel).is_none()
    }

    fn edits_mask(&self) -> bool {
        let l = self.current_layer();
        self.draw.edit_mask.unwrap_or_else(|| {
            !DRAWN.contains(&l["kind"].as_str().unwrap_or_default())
                || l["kind"] == "image" && !parts_of(l).is_empty() && !own_photo(l)
        })
    }

    /// One change of the selected layer: one undo step.
    fn change(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut V),
    ) {
        let l = self.layer_sel;
        self.patch(name, window, cx, |e| {
            if let Some(l) = e.get_mut("layers").and_then(|a| a.get_mut(l)) {
                f(l);
            }
        });
        cx.notify();
    }

    // ----- panels -----------------------------------------------------------

    /// The controls of a list whose values stand under `section`.
    pub(super) fn params(
        &mut self,
        list: &'static [Param],
        section: &str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let at = self.spot(section).clone();
        list.iter()
            .filter(|p| p.shown(&at))
            .map(|p| self.catalog_control(p, section, "", 0, cx))
            .collect()
    }

    fn tiles_of(
        &mut self,
        id: &'static str,
        list: &'static [Tile],
        on: &str,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Lumen, &'static str, &mut Window, &mut Context<Lumen>) + Clone + 'static,
    ) -> AnyElement {
        let long = list.iter().any(|t| t.2.chars().count() > 5);
        let mut grid = div()
            .grid()
            .grid_cols(if long { 3 } else { 4 })
            .gap(px(6.))
            .py_1();
        for &(key, glyph, name) in list {
            let pick = pick.clone();
            grid = grid.child(
                choice(format!("{id}-{key}"), glyph, name, on == key).on_click(cx.listener(
                    move |v, _, window, cx| {
                        pick(v, key, window, cx);
                        cx.notify();
                    },
                )),
            );
        }
        grid.into_any_element()
    }

    /// Two or more choices side by side.
    fn segments(
        &mut self,
        id: &'static str,
        list: &[(&'static str, &'static str)],
        on: &str,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Lumen, &'static str, &mut Window, &mut Context<Lumen>) + Clone + 'static,
    ) -> AnyElement {
        let mut bar = div().flex().flex_row().gap(px(4.)).py_1();
        for &(key, name) in list {
            let pick = pick.clone();
            bar = bar.child(
                button(format!("{id}-{key}"), name, on == key)
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .text_center()
                    .on_click(cx.listener(move |v, _, window, cx| {
                        pick(v, key, window, cx);
                        cx.notify();
                    })),
            );
        }
        bar.into_any_element()
    }

    /// What the photo works on, where a layer has a mask as well.
    pub(super) fn target_row(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let l = self.current_layer().clone();
        let kind = l["kind"].as_str().unwrap_or_default();
        if !DRAWN.contains(&kind) || parts_of(&l).is_empty() {
            return Vec::new();
        }
        let own = own_photo(&l);
        let on = if self.edits_mask() { "1" } else { "0" };
        vec![
            note("写真の上で操作するもの"),
            self.segments(
                "edit-mask",
                &[
                    (
                        "0",
                        if own {
                            "位置と大きさ"
                        } else {
                            "レイヤー"
                        },
                    ),
                    (
                        "1",
                        if own {
                            "切り抜く範囲"
                        } else {
                            "マスク"
                        },
                    ),
                ],
                on,
                cx,
                |v, k, _, _| {
                    v.draw.edit_mask = Some(k == "1");
                    v.inspect = v.inspect && k == "1";
                    v.send_render(Want::Exact);
                },
            ),
        ]
    }

    /// The settings of one of these layers, or None for the other kinds.
    pub(super) fn draw_body(&mut self, l: &V, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        Some(match l["kind"].as_str()? {
            "fill" => {
                let mut rows = vec![heading("塗りつぶし")];
                rows.extend(self.params(&DRAW.ink, "fill", cx));
                rows
            }
            "text" => {
                let mut rows = vec![heading("文字")];
                rows.extend(self.text_body("text", cx));
                rows.push(note(
                    "写真の上でドラッグすると動きます。四角の点で大きさ、上の丸で回転します。",
                ));
                rows
            }
            "shape" => self.shape_body(l, cx),
            "image" => self.image_body(l, cx),
            "paint" => self.paint_body(cx),
            "reshape" => self.reshape_body(l, cx),
            _ => return None,
        })
    }

    pub(super) fn layer_folds(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match l["kind"].as_str().unwrap_or_default() {
            "text" => {
                let mut rows = self.ink_folds(&l["text"], "text", cx);
                rows.push(self.warp_fold(&l["text"], "text", cx));
                rows
            }
            "shape" => {
                let s = &l["shape"];
                let mut rows = self.ink_folds(s, "shape", cx);
                if s["type"].as_str().unwrap_or("rect") == "rect" {
                    let all = s["radius"].as_f64().unwrap_or(0.) as f32;
                    rows.push(self.fold(
                        "shape-radii",
                        "角ごとの丸み",
                        String::new(),
                        cx,
                        |v, cx| {
                            DRAW.radii
                                .iter()
                                .filter_map(|p| match p {
                                    Param::Slider {
                                        key,
                                        name,
                                        range: (a, b, c),
                                        ..
                                    } => Some(v.slider(
                                        spec(format!("shape.{key}"), name, *a, *b, *c, all),
                                        cx,
                                    )),
                                    _ => None,
                                })
                                .collect()
                        },
                    ));
                }
                rows.push(self.warp_fold(s, "shape", cx));
                rows
            }
            "image" => vec![self.warp_fold(&l["image"], "image", cx)],
            "paint" => self.paint_folds(l, cx),
            "reshape" => self.reshape_folds(l, cx),
            _ => Vec::new(),
        }
    }

    fn text_body(&mut self, section: &'static str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if let Some(w) = self.draw.words.get(section) {
            rows.push(Textarea::new(&w.input).into_any_element());
        }
        let font = self.spot(section)["font"].as_str().unwrap_or("").to_owned();
        let name = if font.is_empty() {
            "標準の書体".to_owned()
        } else {
            fonts()
                .iter()
                .find(|f| f["id"] == font.as_str())
                .map_or(font, |f| text(f, "name"))
        };
        let (fill, hover, ink) = theme::control_colors(false);
        rows.push(
            row()
                .id(SharedString::from(format!("font-{section}")))
                .my_1()
                .px_2()
                .h(px(32.))
                .rounded_md()
                .bg(fill)
                .hover(move |s| s.bg(hover))
                .cursor_pointer()
                .child(icon("type", 15.).text_color(rgb(ink)))
                .child(div().flex_1().min_w_0().truncate().text_sm().child(name))
                .child(icon("chevron-right", 14.).text_color(rgb(DIM())))
                .on_click(cx.listener(move |v, _, window, cx| v.open_fonts(section, window, cx)))
                .into_any_element(),
        );
        rows.extend(self.params(&DRAW.text, section, cx));
        rows
    }

    /// Fill and outline of text and shapes, each of which can be left out.
    fn ink_folds(&mut self, v: &V, at: &'static str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (id, key, name, label, first, list) in [
            (
                "ink-fill",
                "fill",
                "塗り",
                "塗る",
                json!({"color": "#ffffff"}),
                &DRAW.ink,
            ),
            (
                "ink-line",
                "line",
                "線",
                "線を付ける",
                json!({"color": "#000000", "width": 3}),
                &DRAW.line,
            ),
        ] {
            let on = v[key].is_object();
            let mark = match (key, on) {
                ("fill", false) => "なし",
                ("line", true) => "使用中",
                _ => "",
            };
            rows.push(self.fold(id, name, mark.into(), cx, move |v, cx| {
                let mut rows = vec![v.tick(
                    format!("{at}-{key}"),
                    label,
                    on,
                    cx,
                    move |v, window, cx| {
                        v.color = None;
                        let value = if on { V::Null } else { first.clone() };
                        v.change(name, window, cx, |l| walk(l, at)[key] = value);
                    },
                )];
                if on {
                    rows.extend(v.params(list, &format!("{at}.{key}"), cx));
                }
                rows
            }));
        }
        rows
    }

    fn warp_fold(&mut self, v: &V, at: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let w = &v["warp"];
        let n = |k: &str| w[k].as_f64().unwrap_or(0.);
        let styled = w["style"].as_str().is_some_and(|s| s != "none") && n("bend") != 0.;
        let used = styled
            || n("side") != 0.
            || n("tall") != 0.
            || w["net"].is_array()
            || w["corners"].is_array()
            || w["pins"].as_array().is_some_and(|p| !p.is_empty());
        let w = w.clone();
        self.fold(
            "layer-warp",
            "ワープ",
            if used { "使用中" } else { "" }.into(),
            cx,
            move |v, cx| {
                let section = format!("{at}.warp");
                let mut rows = v.params(&DRAW.warp, &section, cx);
                rows.push(note("写真の上で動かすもの"));
                let grip = v.draw.grip;
                rows.push(v.segments(
                    "grip",
                    &[
                        ("", "全体"),
                        ("corners", "4 隅"),
                        ("net", "網"),
                        ("pins", "ピン"),
                    ],
                    grip,
                    cx,
                    |v, k, _, _| {
                        v.draw.grip = k;
                        v.draw.pin = None;
                    },
                ));
                match grip {
                    "corners" => rows.push(note("写真の上で、4 隅の点を動かします。")),
                    "net" => rows.push(note("写真の上で、16 個の点を動かして曲げます。")),
                    "pins" => {
                        rows.push(note("写真の上でクリックしてピンを刺し、ドラッグして引っぱります。動かしたくない所にもピンを刺します。"));
                        rows.extend(v.pin_rows(&w, section.clone(), cx));
                    }
                    _ => {}
                }
                if used {
                    rows.push(
                        button("warp-reset", "曲げ方を戻す", false)
                            .text_center()
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.draw.pin = None;
                                v.change("曲げ方を戻す", window, cx, |l| {
                                    if let Some(o) = walk(l, at).as_object_mut() {
                                        o.remove("warp");
                                    }
                                });
                            }))
                            .into_any_element(),
                    );
                }
                rows
            },
        )
    }

    /// The pins of `home` ("image.warp", or "reshape" for the puppet).
    fn pin_rows(&mut self, v: &V, home: String, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = v["pins"].as_array().map_or(0, Vec::len);
        let mode = v["mode"].as_str().unwrap_or("rigid").to_owned();
        let to = home.clone();
        let mut rows = vec![self.list(
            "pin-mode",
            "動き方",
            &mode,
            &[("rigid", "形を保つ"), ("similar", "伸び縮みする")],
            cx,
            move |v, k, window, cx| v.put_choice(&to, "mode", json!(k), "動き方", window, cx),
        )];
        let chosen = self.draw.pin.filter(|p| *p < count);
        if chosen.is_some() {
            rows.push(self.slider(spec("pin.4", "選んだピンの回転", -180., 180., 1., 0.), cx));
        }
        let mut line = row().child(
            div()
                .flex_1()
                .text_xs()
                .text_color(rgb(DIM()))
                .child(format!("ピン {count} 本")),
        );
        if chosen.is_some() {
            line = line.child(
                button("pin-remove", "ピンを抜く", false)
                    .on_click(cx.listener(|v, _, window, cx| v.remove_pin(window, cx))),
            );
        }
        if count > 0 {
            line = line.child(
                button("pin-clear", "すべて抜く", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.draw.pin = None;
                        v.change("ピン", window, cx, |l| {
                            if let Some(o) = walk(l, &home).as_object_mut() {
                                o.remove("pins");
                            }
                        });
                    },
                )),
            );
        }
        rows.push(line.into_any_element());
        rows
    }

    pub(super) fn remove_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(i), Some(home)) = (self.draw.pin.take(), pin_home(self.current_layer())) else {
            return;
        };
        self.change("ピンを抜く", window, cx, |l| {
            let pins = list_of(walk(l, &home), "pins");
            if i < pins.len() {
                pins.remove(i);
            }
        });
    }

    fn shape_body(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &l["shape"];
        let kind = s["type"].as_str().unwrap_or("rect").to_owned();
        let mut rows = vec![
            heading("図形"),
            self.tiles_of("shape", &DRAW.shapes, &kind, cx, |v, k, window, cx| {
                v.draw.shape_draw = false;
                v.draw.grip = "";
                v.draw.pen_whole = false;
                v.change("図形", window, cx, |l| {
                    let s = walk(l, "shape");
                    s["type"] = json!(k);
                    if k == "path" && s["paths"].as_array().is_none_or(Vec::is_empty) {
                        for (k, n) in [("x", 0.5), ("y", 0.5), ("w", 1.), ("h", 1.), ("angle", 0.)]
                        {
                            s[k] = json!(n);
                        }
                        s["paths"] = json!([]);
                    }
                    // A line has no inside to fill.
                    if matches!(k, "line" | "path") && !s["line"].is_object() {
                        let c = s["fill"]["color"].as_str().unwrap_or("#e03a2f").to_owned();
                        s["line"] = json!({"color": c, "width": if k == "line" { 6 } else { 3 }});
                    }
                });
            }),
        ];
        if kind == "path" {
            rows.extend(self.pen_rows(s, cx));
        } else {
            let on = self.draw.shape_draw;
            rows.push(
                button("shape-draw", "ドラッグして描く", on)
                    .text_center()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.draw.shape_draw = !on;
                        if !on {
                            v.toast(
                                "写真の上をドラッグして描いてください（Shift で縦横を同じ長さに）",
                            );
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        rows.extend(self.params(&DRAW.shape, "shape", cx));
        rows
    }

    fn pen_rows(&mut self, s: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let paths = s["paths"].as_array().cloned().unwrap_or_default();
        let open = paths.last().is_some_and(|p| {
            p["closed"] != true && p["points"].as_array().is_some_and(|a| !a.is_empty())
        });
        let whole = self.draw.pen_whole;
        let mut rows = vec![
            note("写真の上で動かすもの"),
            self.segments(
                "pen-mode",
                &[("pen", "点と曲線"), ("", "全体")],
                if whole { "" } else { "pen" },
                cx,
                |v, k, window, cx| {
                    v.draw.pen_whole = k.is_empty();
                    if v.draw.pen_whole {
                        v.fit_pen(window, cx);
                    }
                },
            ),
            note(
                "クリックで角、ドラッグで曲線の点を置きます。最初の点をクリックすると閉じます。点をダブルクリックすると、角と曲線が入れ替わります。",
            ),
        ];
        let mut buttons = vec![("remove", "点を削除"), ("undo", "1 点戻す")];
        if open {
            buttons.extend([("close", "閉じる"), ("next", "次の線")]);
        }
        if !paths.is_empty() {
            buttons.push(("clear", "描き直す"));
        }
        rows.push(
            row()
                .flex_wrap()
                .children(buttons.into_iter().map(|(id, name)| {
                    button(format!("pen-{id}"), name, false)
                        .on_click(cx.listener(move |v, _, window, cx| v.pen_action(id, window, cx)))
                }))
                .into_any_element(),
        );
        rows
    }

    fn image_body(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = own_photo(l);
        let g = &l["image"];
        let mut rows = Vec::new();
        if own {
            rows.push(heading("切り抜きのコピー"));
            rows.push(note("この写真の一部を写し取ったものです。写真の上で動かしたり、大きさを変えたり、曲げたりできます。"));
        } else {
            rows.push(heading("画像"));
            let name = match g["name"].as_str() {
                Some(n) if !n.is_empty() => n.to_owned(),
                _ if g["asset"].is_string() => "選択した写真".into(),
                _ => "写真が選ばれていません".into(),
            };
            rows.push(self.photo_row(name, cx));
        }
        rows.extend(self.params(&DRAW.image, "image", cx));
        if !own {
            if g["asset"].is_string() {
                rows.push(
                    button("auto-align", "位置を自動で合わせる", false)
                        .text_center()
                        .on_click(cx.listener(|v, _, _, cx| v.auto_align(cx)))
                        .into_any_element(),
                );
            }
            rows.push(note("選んだ写真に保存してある編集を反映して重ねます。"));
        }
        rows
    }

    fn paint_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.draw.tool();
        let group = t.group;
        let list: Vec<&'static Brush> = DRAW.tools.iter().filter(|b| b.group == group).collect();
        let mut rows = vec![
            heading("描画と修復"),
            self.segments(
                "paint-group",
                &DRAW.groups,
                group,
                cx,
                |v, k, window, cx| {
                    let last = v.draw.kept["last"][k].as_str().map(str::to_owned);
                    let first = DRAW
                        .tools
                        .iter()
                        .find(|t| t.group == k)
                        .map_or("brush", |t| t.id);
                    v.choose_tool(&last.unwrap_or_else(|| first.into()), window, cx);
                },
            ),
        ];
        let mut grid = div().grid().grid_cols(3).gap(px(6.)).py_1();
        for b in list {
            grid = grid.child(
                choice(format!("paint-{}", b.id), b.icon, b.name, b.id == t.id).on_click(
                    cx.listener(move |v, _, window, cx| {
                        v.choose_tool(b.id, window, cx);
                        cx.notify();
                    }),
                ),
            );
        }
        rows.push(grid.into_any_element());
        rows.push(note(format!("{}　{}", t.name, t.note)));
        if t.way == "source" {
            let on = self.draw.src_pick;
            rows.push(
                row()
                    .child(
                        button("src-pick", "コピー元を指定", on).on_click(cx.listener(
                            move |v, _, _, cx| {
                                v.draw.src_pick = !on;
                                cx.notify();
                            },
                        )),
                    )
                    .child(note(if on {
                        "写真をクリック"
                    } else if self.draw.source.is_some() {
                        "指定済み"
                    } else {
                        "まだありません"
                    }))
                    .into_any_element(),
            );
            let loose = self.draw.loose();
            rows.push(self.tick(
                "src-loose".into(),
                "線ごとに同じ場所から写す",
                loose,
                cx,
                move |v, _, cx| {
                    v.draw.kept["loose"] = json!(!loose);
                    v.draw.src_offset = None;
                    v.keep_tools();
                    cx.notify();
                },
            ));
        }
        if t.way == "patch" && !self.draw.area.is_empty() {
            rows.push(
                row()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(rgb(DIM()))
                            .child("囲んだ範囲をドラッグしてください"),
                    )
                    .child(
                        button("area-clear", "囲み直す", false).on_click(cx.listener(
                            |v, _, _, cx| {
                                v.draw.area.clear();
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
            );
        }
        rows.extend(self.params(&t.params, "tool", cx));
        rows.extend(self.params(&t.ink, "toolInk", cx));
        rows
    }

    fn choose_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = catalog::brush(id);
        self.draw.kept["tool"] = json!(t.id);
        self.draw.kept["last"][t.group] = json!(t.id);
        self.draw.area.clear();
        self.draw.src_pick = false;
        self.draw.src_offset = None;
        self.draw.edit_mask = Some(false);
        self.color = None;
        self.keep_tools();
        // Its sliders may be the same as the last tool's, with other values.
        self.sync_sliders(window, cx);
    }

    fn paint_folds(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.draw.tool();
        let mut rows = Vec::new();
        if !t.more.is_empty() {
            rows.push(self.fold(
                "paint-more",
                "ブラシの詳細",
                String::new(),
                cx,
                |v, cx| v.params(&t.more, "tool", cx),
            ));
        }
        let strokes = l["paint"]["strokes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let n = strokes.len();
        let mark = if n > 0 {
            format!("{n} 個")
        } else {
            String::new()
        };
        rows.push(
            self.fold("paint-list", "描いたもの", mark, cx, move |_, cx| {
                if n == 0 {
                    return vec![note("まだ何も描いていません。")];
                }
                let mut rows =
                    vec![
                        row()
                            .child(
                                button("stroke-undo", "1 つ戻す", false).on_click(cx.listener(
                                    |v, _, window, cx| {
                                        v.change("1 つ戻す", window, cx, |l| {
                                            list_of(walk(l, "paint"), "strokes").pop();
                                        })
                                    },
                                )),
                            )
                            .child(button("stroke-clear", "すべて消す", false).on_click(
                                cx.listener(|v, _, window, cx| {
                                    v.change("すべて消す", window, cx, |l| {
                                        l["paint"]["strokes"] = json!([]);
                                    })
                                }),
                            ))
                            .into_any_element(),
                    ];
                let from = n.saturating_sub(60);
                for (i, s) in strokes.iter().enumerate().skip(from).rev() {
                    let b = catalog::brush(s["tool"].as_str().unwrap_or_default());
                    let hidden = s["hidden"] == true;
                    let color = s["color"]
                        .as_str()
                        .and_then(|c| theme::parse_hex(&c.to_lowercase()));
                    rows.push(
                        row()
                            .py(px(1.))
                            .child(icon(b.icon, 14.).text_color(rgb(DIM())))
                            .child(div().flex_1().min_w_0().truncate().text_xs().child(format!(
                                "{} {}",
                                b.name,
                                i + 1
                            )))
                            .children(color.map(dot))
                            .child(
                                layers::small(
                                    format!("stroke-eye-{i}"),
                                    if hidden { "eye-off" } else { "eye" },
                                )
                                .on_click(cx.listener(
                                    move |v, _, window, cx| {
                                        v.change("描いたものの表示", window, cx, |l| {
                                            let s = &mut l["paint"]["strokes"][i];
                                            if let Some(o) = s.as_object_mut() {
                                                if hidden {
                                                    o.remove("hidden");
                                                } else {
                                                    o.insert("hidden".into(), json!(true));
                                                }
                                            }
                                        })
                                    },
                                )),
                            )
                            .child(
                                layers::small(format!("stroke-del-{i}"), "trash-2").on_click(
                                    cx.listener(move |v, _, window, cx| {
                                        v.change("描いたものを削除", window, cx, |l| {
                                            let a = list_of(walk(l, "paint"), "strokes");
                                            if i < a.len() {
                                                a.remove(i);
                                            }
                                        })
                                    }),
                                ),
                            )
                            .into_any_element(),
                    );
                }
                if from > 0 {
                    rows.push(note(format!("ほかに {from} 個あります。")));
                }
                rows
            }),
        );
        rows
    }

    fn reshape_body(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let r = &l["reshape"];
        let kind = r["type"].as_str().unwrap_or("liquify").to_owned();
        let mut rows = vec![
            heading("ゆがみと変形"),
            self.tiles_of("reshape", &DRAW.reshapes, &kind, cx, |v, k, window, cx| {
                let quads = !v.current_layer()["reshape"]["quads"][0].is_null();
                v.draw.grip = "";
                v.draw.pin = None;
                v.draw.quad = 0;
                v.draw.quad_from = false;
                v.draw.quad_draw = k == "perspective" && !quads;
                v.change("変形の種類", window, cx, |l| {
                    walk(l, "reshape")["type"] = json!(k);
                });
            }),
        ];
        // Where the photo no longer reaches.
        let edge = |v: &mut Self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>| {
            for p in DRAW.free.iter().filter(|p| p.key() == "edge") {
                rows.push(v.catalog_control(p, "reshape", "", 0, cx));
            }
        };
        let reset = |id: &'static str, name: &'static str, what: &'static str, last: bool| {
            button(id, name, false).on_click(cx.listener(move |v, _, window, cx| {
                v.change(what, window, cx, |l| {
                    if last {
                        list_of(walk(l, "reshape"), "strokes").pop();
                    } else if let Some(o) = l["reshape"].as_object_mut() {
                        o.remove("strokes");
                    }
                })
            }))
        };
        match kind.as_str() {
            "puppet" => {
                rows.push(note("写真の上をクリックしてピンを刺し、ドラッグして引っぱります。動かしたくない所にもピンを刺します。"));
                rows.extend(self.pin_rows(r, "reshape".into(), cx));
                edge(self, &mut rows, cx);
            }
            "perspective" => {
                let n = r["quads"].as_array().map_or(0, Vec::len);
                let from = self.draw.quad_from;
                rows.push(note(if n == 0 {
                    "建物の壁など、平らな面をドラッグで囲みます。"
                } else if from {
                    "建物の壁など、平らな面の角に 4 点を合わせます。"
                } else {
                    "4 点を動かすと、その面の向きが変わります。"
                }));
                if n > 0 {
                    rows.push(self.segments(
                        "quad-from",
                        &[("1", "面に合わせる"), ("", "向きを変える")],
                        if from { "1" } else { "" },
                        cx,
                        |v, k, _, _| v.draw.quad_from = !k.is_empty(),
                    ));
                }
                let mut line = row().flex_wrap().child(
                    button("quad-add", "面を追加", self.draw.quad_draw).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.draw.quad_draw = true;
                            v.toast("平らな面をドラッグで囲んでください");
                            cx.notify();
                        },
                    )),
                );
                if n > 0 {
                    line = line
                        .child(button("quad-straight", "正面向きにする", false).on_click(
                            cx.listener(|v, _, window, cx| {
                                v.draw.quad_from = false;
                                let i = v.draw.quad;
                                v.change("面を正面向きに", window, cx, |l| {
                                    let q = &mut l["reshape"]["quads"][i];
                                    if q.is_object() {
                                        q["to"] = super::handles::straight_quad(&q["from"]);
                                    }
                                })
                            }),
                        ))
                        .child(button("quad-remove", "削除", false).on_click(cx.listener(
                            |v, _, window, cx| {
                                let i = std::mem::take(&mut v.draw.quad);
                                v.change("面を削除", window, cx, |l| {
                                    let a = list_of(walk(l, "reshape"), "quads");
                                    if i < a.len() {
                                        a.remove(i);
                                    }
                                })
                            },
                        )));
                }
                rows.push(line.into_any_element());
                edge(self, &mut rows, cx);
            }
            "free" => {
                rows.push(note("写真の上の四角で、大きさ、位置、回転を変えます。"));
                rows.extend(self.params(&DRAW.free, "reshape", cx));
                rows.push(
                    button("free-reset", "元に戻す", false)
                        .text_center()
                        .on_click(cx.listener(|v, _, window, cx| {
                            v.change("変形を戻す", window, cx, |l| {
                                l["reshape"] = json!({"type": "free"});
                            })
                        }))
                        .into_any_element(),
                );
            }
            _ => {
                let push = if self.draw.grip == "face" {
                    ""
                } else {
                    self.draw.push()
                };
                let strokes = r["strokes"].as_array().is_some_and(|a| !a.is_empty());
                let undo = strokes.then(|| {
                    row()
                        .child(reset("push-undo", "1 つ戻す", "1 つ戻す", true))
                        .child(reset("push-clear", "すべて消す", "ゆがみを消す", false))
                        .into_any_element()
                });
                rows.push(self.tiles_of("push", &DRAW.push, push, cx, |v, k, _, _| {
                    v.draw.kept["push"] = json!(k);
                    v.draw.grip = "";
                    v.draw.edit_mask = Some(false);
                    v.keep_tools();
                }));
                rows.push(note("写真の上をなぞります。渦巻き、縮小、膨張は、押し続けるほど強くかかります。「固定」でなぞった所は動きません。"));
                rows.extend(self.params(&DRAW.push_params, "liquify", cx));
                rows.extend(undo);
            }
        }
        rows
    }

    fn reshape_folds(&mut self, l: &V, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let r = &l["reshape"];
        match r["type"].as_str().unwrap_or("liquify") {
            "free" => return vec![self.warp_fold(r, "reshape", cx)],
            "liquify" => {}
            _ => return Vec::new(),
        }
        let n = r["faces"].as_array().map_or(0, Vec::len);
        let mark = if n > 0 {
            format!("{n} 人")
        } else {
            String::new()
        };
        vec![self.fold("faces", "顔のパーツ", mark, cx, move |v, cx| {
            let (at, gripped) = (v.draw.face, v.draw.grip == "face");
            let mut line = row().flex_wrap();
            for i in 0..n {
                line = line.child(
                    button(format!("face-{i}"), format!("顔 {}", i + 1), gripped && i == at)
                        .on_click(cx.listener(move |v, _, window, cx| {
                            let on = v.draw.grip == "face" && v.draw.face == i;
                            v.draw.grip = if on { "" } else { "face" };
                            v.draw.face = i;
                            v.sync_sliders(window, cx);
                            cx.notify();
                        })),
                );
            }
            let mut rows = vec![
                line.child(button("face-add", "顔を追加", false).on_click(cx.listener(
                    |v, _, window, cx| {
                        let r = v.picture_rect().size;
                        let ratio = f32::from(r.width) / f32::from(r.height).max(1.);
                        let h = (f64::from(0.324 * ratio) * 1e3).round() / 1e3;
                        v.draw.face = v.current_layer()["reshape"]["faces"]
                            .as_array()
                            .map_or(0, Vec::len);
                        v.draw.grip = "face";
                        v.change("顔を追加", window, cx, |l| {
                            list_of(walk(l, "reshape"), "faces")
                                .push(json!({"x": 0.5, "y": 0.45, "w": 0.24, "h": h}));
                        });
                    },
                )))
                .into_any_element(),
            ];
            if at >= n {
                rows.push(note("「顔を追加」を押し、写真の上で顔の位置を合わせると、目や口、輪郭を調整できます。"));
                return rows;
            }
            rows.push(note("写真の上の枠を顔に合わせ、5 つの点を目、鼻、口の両端に合わせます。"));
            for (name, list) in &DRAW.face {
                rows.push(heading(*name));
                for (k, n) in list {
                    rows.push(v.slider(spec(format!("face.{k}"), n, -100., 100., 1., 0.), cx));
                }
            }
            rows.push(
                button("face-remove", "この顔を削除", false)
                    .text_center()
                    .on_click(cx.listener(|v, _, window, cx| {
                        let i = std::mem::take(&mut v.draw.face);
                        v.draw.grip = "";
                        v.change("顔の調整を削除", window, cx, |l| {
                            let a = list_of(walk(l, "reshape"), "faces");
                            if i < a.len() {
                                a.remove(i);
                            }
                        })
                    }))
                    .into_any_element(),
            );
            rows
        })]
    }

    /// Lines up a layer, and marks it with a colour.
    pub(super) fn place_fold(&mut self, l: &V, cx: &mut Context<Self>) -> AnyElement {
        let boxed = |l: &V| matches!(l["kind"].as_str(), Some("text" | "shape" | "image"));
        let all = self.layers();
        let near = layers::siblings(&all, self.layer_sel)
            .into_iter()
            .filter(|i| boxed(&all[*i]))
            .count();
        let here = boxed(l);
        let label = l["label"].as_u64().unwrap_or(0) as usize;
        let mark = label
            .checked_sub(1)
            .and_then(|i| DRAW.labels.get(i))
            .map_or("", |v| v.1);
        self.fold(
            "layer-place",
            if here {
                "整列と目印"
            } else {
                "色の目印"
            },
            mark.into(),
            cx,
            move |_, cx| {
                let mut rows = Vec::new();
                if here {
                    let mut line = row().flex_wrap().pb_2();
                    for (k, glyph) in [
                        ("left", "align-start-vertical"),
                        ("center", "align-center-vertical"),
                        ("right", "align-end-vertical"),
                        ("top", "align-start-horizontal"),
                        ("middle", "align-center-horizontal"),
                        ("bottom", "align-end-horizontal"),
                    ] {
                        line = line.child(square(format!("align-{k}"), glyph, false).on_click(
                            cx.listener(move |v, _, window, cx| v.align_layer(k, window, cx)),
                        ));
                    }
                    if near > 2 {
                        for (k, glyph) in [("x", "columns-3"), ("y", "rows-3")] {
                            line = line.child(
                                square(format!("spread-{k}"), glyph, false).on_click(cx.listener(
                                    move |v, _, window, cx| v.spread_layers(k == "y", window, cx),
                                )),
                            );
                        }
                    }
                    rows.push(line.into_any_element());
                    rows.push(note(
                        "写真の端や中央にそろえます。3 枚以上あるときは、等間隔にも並べられます。",
                    ));
                }
                let mut line = row().flex_wrap().py_1();
                for i in 0..=DRAW.labels.len() {
                    let color = i
                        .checked_sub(1)
                        .and_then(|i| theme::parse_hex(DRAW.labels[i].0));
                    line = line.child(
                        div()
                            .id(SharedString::from(format!("label-{i}")))
                            .size(px(22.))
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(if i == label { ACCENT() } else { LINE() }))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(color, |d, c| d.bg(rgb(c)))
                            .when(color.is_none(), |d| {
                                d.child(icon("x", 12.).text_color(rgb(DIM())))
                            })
                            .on_click(cx.listener(move |v, _, window, cx| {
                                let value = if i == 0 { V::Null } else { json!(i) };
                                v.put_choice("layer", "label", value, "色の目印", window, cx);
                            })),
                    );
                }
                rows.push(line.into_any_element());
                rows
            },
        )
    }

    /// The settings of the mask parts of this file, or None for the others.
    pub(super) fn draw_part(&mut self, m: &V, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let mut rows = match m["kind"].as_str()? {
            "text" => self.text_body("part.text", cx),
            "path" => {
                let mut rows = self.pen_rows(&m["shape"], cx);
                let holes = m["shape"]["holes"] == true;
                rows.push(self.lay_check(
                    "part.shape.holes".into(),
                    "重なりをくり抜く",
                    holes,
                    false,
                    cx,
                ));
                rows
            }
            "channel" => {
                let current = m["channel"].as_str().unwrap_or("luma").to_owned();
                let mut rows = vec![self.list(
                    "part-channel",
                    "チャンネル",
                    &current,
                    &DRAW.channels,
                    cx,
                    |v, k, window, cx| {
                        v.put_choice("part", "channel", json!(k), "チャンネル", window, cx)
                    },
                )];
                rows.extend(self.params(&DRAW.channel, "part", cx));
                rows
            }
            "saved" => {
                let id = text(m, "id");
                let gone = id.clone();
                let name = self.saved_name(m);
                let mut rows = vec![
                    note(
                        "保存した範囲をそのまま使います。元の範囲を保存し直すと、ここにも反映されます。",
                    ),
                    row()
                        .child(
                            button("saved-rename", "名前を変更", false).on_click(cx.listener(
                                move |v, _, window, cx| {
                                    v.start_naming(Naming::SavedMask, name.clone(), window, cx)
                                },
                            )),
                        )
                        .child(
                            button("saved-remove", "保存から削除", false).on_click(cx.listener(
                                move |v, _, window, cx| {
                                    let gone = gone.clone();
                                    v.mask_sel = 0;
                                    v.patch("保存した範囲を削除", window, cx, |e| {
                                        forget_selection(e, &gone);
                                    });
                                },
                            )),
                        )
                        .into_any_element(),
                ];
                rows.extend(self.name_row(Naming::SavedMask, cx));
                rows
            }
            _ => return None,
        };
        for (k, n) in [("feather", "ぼかし"), ("refine", "境界を調整")] {
            rows.push(self.slider(spec(format!("part.{k}"), n, 0., 100., 1., 0.), cx));
        }
        Some(rows)
    }

    pub(super) fn saved_name(&self, part: &V) -> String {
        self.photo
            .as_ref()
            .and_then(|p| {
                p.edits["selections"]
                    .as_array()?
                    .iter()
                    .find(|s| s["id"] == part["id"])
                    .and_then(|s| s["name"].as_str().map(str::to_owned))
            })
            .unwrap_or_else(|| "保存した範囲".into())
    }

    /// Names given to a new comp, a kept selection, or a note.
    pub(super) fn finish_draw_name(
        &mut self,
        kind: Naming,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name: String = name.chars().take(80).collect();
        let l = self.current_layer().clone();
        let count = |v: &Self, k: &str| {
            v.photo
                .as_ref()
                .and_then(|p| p.edits[k].as_array().map(Vec::len))
                .unwrap_or(0)
        };
        match kind {
            Naming::Mask => {
                let mask = mask_of(&l).clone();
                if parts_of(&l).iter().any(|p| p["kind"] == "saved") {
                    self.toast("保存した範囲を使っているマスクは、保存できません。");
                    return;
                }
                let old = self.photo.as_ref().is_some_and(|p| {
                    let a = p.edits["selections"].as_array();
                    a.is_some_and(|a| a.iter().any(|s| s["name"] == name.as_str()))
                });
                if !old && count(self, "selections") >= 24 {
                    self.toast("保存できるのは 24 個までです。");
                    return;
                }
                self.patch("選択範囲を保存", window, cx, |e| {
                    let a = e.entry("selections").or_insert_with(|| json!([]));
                    let Some(a) = a.as_array_mut() else { return };
                    match a.iter_mut().find(|s| s["name"] == name.as_str()) {
                        Some(s) => s["mask"] = mask,
                        None => a.push(json!({"id": new_id(), "name": name, "mask": mask})),
                    }
                });
                self.toast("保存しました。「部品を追加」から、どのレイヤーでも使えます。");
            }
            Naming::SavedMask => {
                let id = parts_of(&l).get(self.mask_sel).map(|p| p["id"].clone());
                self.patch("名前を変更", window, cx, |e| {
                    let a = e.get_mut("selections").and_then(V::as_array_mut);
                    for s in a.into_iter().flatten() {
                        if Some(&s["id"]) == id.as_ref() {
                            s["name"] = json!(name);
                        }
                    }
                });
            }
            Naming::Comp => {
                if count(self, "comps") >= 24 {
                    self.toast("残せるのは 24 件までです。");
                    return;
                }
                self.patch("レイヤーカンプ", window, cx, |e| {
                    let layers = e.get("layers").cloned().unwrap_or_else(|| json!([]));
                    let a = e.entry("comps").or_insert_with(|| json!([]));
                    if let Some(a) = a.as_array_mut() {
                        a.push(json!({"name": name, "layers": layers}));
                    }
                });
            }
            Naming::Note(i) => {
                self.patch("メモ", window, cx, |e| {
                    if let Some(n) = e.get_mut("notes").and_then(|a| a.get_mut(i)) {
                        n["text"] = json!(name);
                    }
                });
            }
            _ => {}
        }
    }

    /// Puts a kept selection into the mask of the selected layer.
    pub(super) fn use_selection(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = self.masks().len();
        if n >= layers::MAX_PARTS {
            self.toast(format!(
                "マスクの部品は最大 {} 個までです",
                layers::MAX_PARTS
            ));
            return;
        }
        self.change("保存した範囲", window, cx, |l| {
            list_of(layers::mask_mut(l), "parts").push(json!({"kind": "saved", "id": id}));
        });
        self.mask_new = false;
        self.mask_sel = n;
        self.inspect = true;
        self.draw.rest();
        self.draw.edit_mask = Some(true);
        self.send_render(Want::Exact);
    }

    /// Whole stacks of layers kept side by side.
    pub(super) fn comps_part(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let list = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["comps"].as_array().cloned())
            .unwrap_or_default();
        let n = list.len();
        let mark = if n > 0 {
            format!("{n} 件")
        } else {
            String::new()
        };
        self.fold(
            "layer-comps",
            "レイヤーカンプ",
            mark,
            cx,
            move |v, cx| {
                let mut rows = vec![note(
                    "今のレイヤーの並び、表示、設定をまとめて残し、いつでも切り替えられます。",
                )];
                for (i, c) in list.iter().enumerate() {
                    let name = text(c, "name");
                    rows.push(
                        row()
                            .child(
                                button(format!("comp-{i}"), name.clone(), false)
                                    .flex_1()
                                    .min_w_0()
                                    .on_click(cx.listener(move |v, _, window, cx| {
                                        v.rest_layer_tool();
                                        v.patch(
                                            &format!("レイヤーカンプ：{name}"),
                                            window,
                                            cx,
                                            |e| {
                                                let layers = e["comps"][i]["layers"].clone();
                                                e.insert("layers".into(), layers);
                                            },
                                        );
                                        v.layer_sel =
                                            v.layer_sel.min(v.layers().len().saturating_sub(1));
                                        v.sync_sliders(window, cx);
                                    })),
                            )
                            .child(
                                layers::small(format!("comp-save-{i}"), "refresh-cw").on_click(
                                    cx.listener(move |v, _, window, cx| {
                                        v.patch(
                                            "レイヤーカンプを上書き",
                                            window,
                                            cx,
                                            |e| {
                                                let layers = e
                                                    .get("layers")
                                                    .cloned()
                                                    .unwrap_or_else(|| json!([]));
                                                e["comps"][i]["layers"] = layers;
                                            },
                                        );
                                        v.toast("今の状態で上書きしました");
                                    }),
                                ),
                            )
                            .child(layers::small(format!("comp-del-{i}"), "trash-2").on_click(
                                cx.listener(move |v, _, window, cx| {
                                    v.patch("レイヤーカンプを削除", window, cx, |e| {
                                        remove_from(e, "comps", i)
                                    })
                                }),
                            ))
                            .into_any_element(),
                    );
                }
                rows.push(
                    button("comp-add", "今の状態を残す", false)
                        .text_center()
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.start_naming(Naming::Comp, format!("カンプ {}", n + 1), window, cx)
                        }))
                        .into_any_element(),
                );
                rows.extend(v.name_row(Naming::Comp, cx));
                rows
            },
        )
    }

    // ----- the crop tool -----------------------------------------------------

    /// What the crop tool can do beyond a box.
    pub(super) fn crop_extras(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = &self.photo else {
            return Vec::new();
        };
        let quad = p.edits["cropQuad"].is_array();
        let (scale, canvas) = (p.edits["contentScale"].clone(), p.edits["canvas"].clone());
        let view = self.draw.crop_view;
        let mut rows = Vec::new();
        if view.is_empty() {
            let ruler = self.draw.ruler;
            rows.push(
                row()
                    .flex_wrap()
                    .my_2()
                    .child(
                        button("ruler", "線で傾きを直す", ruler).on_click(cx.listener(
                            move |v, _, _, cx| {
                                v.draw.ruler = !ruler;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button("crop-quad", "遠近法の切り抜き", quad).on_click(cx.listener(
                            move |v, _, window, cx| {
                                v.draw.ruler = false;
                                v.patch("遠近法の切り抜き", window, cx, |e| {
                                    if quad {
                                        e.remove("cropQuad");
                                    } else {
                                        e.insert(
                                            "cropQuad".into(),
                                            json!([[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]]),
                                        );
                                    }
                                });
                            },
                        )),
                    )
                    .into_any_element(),
            );
            if ruler {
                rows.push(note(
                    "水平または垂直にしたい線を、写真の上でドラッグします。",
                ));
            } else if quad {
                rows.push(note("4 つの点を、まっすぐにしたい面の角に合わせます。"));
            }
        } else {
            rows.push(note(if view == "keep" {
                "残したい所をなぞります。"
            } else {
                "仕上がりを表示しています。"
            }));
            rows.push(
                button("crop-view", "切り抜きの枠に戻る", false)
                    .text_center()
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.draw.crop_view = "";
                        v.send_render(Want::Exact);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let size = |k: &str| scale[k].as_f64().unwrap_or(100.);
        let mark = if size("w") != 100. || size("h") != 100. {
            format!("{} × {} %", size("w"), size("h"))
        } else {
            String::new()
        };
        let (scaled, kept) = (
            scale.is_object(),
            scale["keep"].as_array().is_some_and(|a| !a.is_empty()),
        );
        rows.push(self.fold(
            "crop-scale",
            "内容に応じた拡大・縮小",
            mark,
            cx,
            move |v, cx| {
                let mut rows = v.params(&DRAW.scale, "scale", cx);
                let painting = v.draw.crop_view == "keep";
                let mut line = row().flex_wrap().child(
                    button("keep-brush", "残す所を塗る", painting).on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.draw.crop_view = if painting { "result" } else { "keep" };
                            v.send_render(Want::Exact);
                            cx.notify();
                        },
                    )),
                );
                if kept {
                    line = line.child(button("keep-clear", "塗りを消す", false).on_click(
                        cx.listener(|v, _, window, cx| {
                            v.patch("残す所を消す", window, cx, |e| {
                                if let Some(o) =
                                    e.get_mut("contentScale").and_then(V::as_object_mut)
                                {
                                    o.remove("keep");
                                }
                            })
                        }),
                    ));
                }
                if scaled {
                    line = line.child(v.crop_reset("contentScale", "元に戻す", "大きさを戻す", cx));
                }
                rows.push(line.into_any_element());
                if painting {
                    rows.extend(v.brush_controls(cx));
                }
                rows.push(note(
                    "人や建物の形をなるべく保ったまま、幅や高さを変えます。",
                ));
                rows
            },
        ));
        let used = ["left", "top", "right", "bottom"]
            .iter()
            .any(|k| canvas[*k].as_f64().unwrap_or(0.) > 0.);
        rows.push(self.fold(
            "crop-canvas",
            "キャンバスサイズ",
            if used { "使用中" } else { "" }.into(),
            cx,
            move |v, cx| {
                let mut rows = v.params(&DRAW.canvas, "canvas", cx);
                if canvas.is_object() {
                    rows.push(v.crop_reset("canvas", "余白をなくす", "余白をなくす", cx));
                }
                rows.push(note("写真のまわりに余白を足します。「写真の続きを描く」を選ぶと、余白を写真の模様で埋めます。"));
                rows
            },
        ));
        rows
    }

    fn crop_reset(
        &mut self,
        key: &'static str,
        label: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(format!("reset-{key}"), label, false)
            .text_center()
            .on_click(cx.listener(move |v, _, window, cx| {
                v.draw.crop_view = "result";
                v.color = None;
                v.patch(name, window, cx, |e| {
                    e.remove(key);
                })
            }))
            .into_any_element()
    }

    // ----- notes -------------------------------------------------------------

    /// Notes, counts, colour readings and measures, shown while editing only.
    pub(super) fn notes_part(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let list = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["notes"].as_array().cloned())
            .unwrap_or_default();
        let n = list.len();
        let mark = if n > 0 {
            format!("{n} 件")
        } else {
            String::new()
        };
        vec![self.fold("notes", "注釈と計測", mark, cx, move |v, cx| {
            let on = v.draw.note_tool;
            let mut rows = vec![
                v.tiles_of("note", &DRAW.notes, on, cx, |v, k, _, _| {
                    v.draw.note_tool = if v.draw.note_tool == k { "" } else { k };
                }),
                note(match on {
                    "ruler" => "写真の上をドラッグして、長さと角度を測ります。",
                    "" => {
                        "種類を選んでから、写真の上をクリックします。書き出した写真には入りません。"
                    }
                    _ => "写真の上をクリックします。",
                }),
            ];
            let mut count = 0;
            for (i, m) in list.iter().enumerate() {
                let kind = m["kind"].as_str().unwrap_or_default();
                let tile = DRAW.notes.iter().find(|t| t.0 == kind);
                let mut line = row()
                    .py(px(1.))
                    .child(icon(tile.map_or("info", |t| t.1), 15.).text_color(rgb(DIM())));
                line = match kind {
                    "note" => {
                        let words = text(m, "text");
                        let shown = if words.is_empty() {
                            "メモを入力".to_owned()
                        } else {
                            words.clone()
                        };
                        line.child(
                            button(format!("note-text-{i}"), shown, false)
                                .flex_1()
                                .min_w_0()
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    v.start_naming(Naming::Note(i), words.clone(), window, cx)
                                })),
                        )
                    }
                    "sample" => {
                        let c = v.color_at(m);
                        line.children(c.map(dot)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .children(c.map(|c| {
                                    let [r, g, b] = [c >> 16, c >> 8, c].map(|x| x & 255);
                                    format!("{}　R{r} G{g} B{b}", theme::hex(c))
                                })),
                        )
                    }
                    "ruler" => {
                        let (length, angle) = v.measured(m);
                        line.child(
                            div()
                                .flex_1()
                                .text_xs()
                                .child(format!("{length} px　{angle:.1}°")),
                        )
                    }
                    _ => {
                        count += 1;
                        line.child(div().flex_1().text_xs().child(format!("カウント {count}")))
                    }
                };
                rows.push(
                    line.child(layers::small(format!("note-del-{i}"), "trash-2").on_click(
                        cx.listener(move |v, _, window, cx| {
                            v.patch("注釈を削除", window, cx, |e| {
                                remove_from(e, "notes", i)
                            })
                        }),
                    ))
                    .into_any_element(),
                );
                rows.extend(v.name_row(Naming::Note(i), cx));
            }
            if n > 0 {
                rows.push(
                    button("note-clear", "すべて削除", false)
                        .text_center()
                        .on_click(cx.listener(|v, _, window, cx| {
                            v.patch("注釈をすべて削除", window, cx, |e| {
                                e.remove("notes");
                            })
                        }))
                        .into_any_element(),
                );
            }
            rows
        })]
    }

    // ----- words and typefaces ------------------------------------------------

    /// Makes sure that the text being edited has a field with its words.
    pub(super) fn sync_words(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.current_layer().clone();
        let photo = self
            .photo
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_default();
        for section in ["text", "part.text"] {
            let has = self.spot(section).is_object() && (section != "text" || l["kind"] == "text");
            if !has {
                self.draw.words.remove(section);
                continue;
            }
            let part = if section == "text" { 0 } else { self.mask_sel };
            let of = format!("{photo}/{}/{part}", text(&l, "id"));
            let stored = text(self.spot(section), "text");
            if let Some(w) = self.draw.words.get(section).filter(|w| w.of == of) {
                let shown = w.input.read(cx).value().to_string();
                // An emptied text is kept as one space.
                if shown != stored && !(shown.is_empty() && stored == " ") {
                    let input = w.input.clone();
                    input.update(cx, |s, cx| s.set_value(stored, window, cx));
                }
                continue;
            }
            let input = cx.new(|cx| {
                let mut s = TextareaState::new(window, cx).auto_grow(2, 6);
                s.set_value(stored, window, cx);
                s
            });
            cx.subscribe_in(
                &input,
                window,
                move |v, input, ev: &InputEvent, _, cx| match ev {
                    InputEvent::Change => {
                        let words = input.read(cx).value().to_string();
                        v.type_words(section, input.entity_id(), words, cx);
                    }
                    InputEvent::Blur => v.words_done(cx),
                    _ => {}
                },
            )
            .detach();
            self.draw.words.insert(section, Words { of, input });
        }
    }

    fn type_words(
        &mut self,
        section: &'static str,
        from: gpui::EntityId,
        words: String,
        cx: &mut Context<Self>,
    ) {
        // A field that was replaced may still have something to say.
        let current = self.draw.words.get(section).map(|w| w.input.entity_id());
        let words = if words.is_empty() {
            " ".to_owned()
        } else {
            words
        };
        if current != Some(from) || self.spot(section)["text"] == words.as_str() {
            return;
        }
        self.begin();
        let words: String = words.chars().take(4000).collect();
        self.layer_put(section, "text", json!(words));
        self.send_render(Want::Live);
        // One undo step for what is typed without a rest.
        self.draw.typed = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.draw
                    .typed
                    .is_some_and(|t| t.elapsed() >= Duration::from_millis(650))
                {
                    v.words_done(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn words_done(&mut self, cx: &mut Context<Self>) {
        if self.draw.typed.take().is_some() {
            self.commit("文字");
            cx.notify();
        }
    }

    /// Puts the cursor into the words of a new text.
    pub(super) fn focus_words(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(w) = self.draw.words.get(section) {
            let input = w.input.clone();
            input.update(cx, |s, cx| {
                s.select_all(window, cx);
                s.focus(window, cx);
            });
        }
    }

    fn open_fonts(&mut self, section: &str, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("名前で探す"));
        cx.subscribe_in(&search, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.draw.fonts = Some(FontList {
            section: section.to_owned(),
            search,
            ja: true,
        });
        cx.notify();
    }

    /// The typefaces of this computer, in place of the layer's settings.
    pub(super) fn font_page(&mut self, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let f = self.draw.fonts.as_ref()?;
        let (section, search, ja) = (f.section.clone(), f.search.clone(), f.ja);
        let current = self.spot(&section)["font"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let query = search.read(cx).value().trim().to_lowercase();
        let back = button("font-back", "戻る", false)
            .on_click(cx.listener(|v, _, _, cx| {
                v.draw.fonts = None;
                cx.notify();
            }))
            .into_any_element();
        let mut rows = vec![
            layers::title("書体を選択", Some(back)),
            Input::new(&search).small().into_any_element(),
            self.tick(
                "font-ja".into(),
                "日本語が使える書体だけ",
                ja,
                cx,
                move |v, _, cx| {
                    if let Some(f) = &mut v.draw.fonts {
                        f.ja = !ja;
                    }
                    cx.notify();
                },
            ),
        ];
        let standard = json!({"id": "", "name": "標準の書体", "ja": true});
        let found: Vec<&V> = std::iter::once(&standard)
            .chain(fonts())
            .filter(|f| {
                let hay = format!("{} {}", text(f, "name"), text(f, "id")).to_lowercase();
                (query.is_empty() || hay.contains(&query))
                    && (!ja || f["ja"] == true || f["id"] == current.as_str())
            })
            .collect();
        let more = found.len().saturating_sub(120);
        for f in found.into_iter().take(120) {
            let (id, name) = (text(f, "id"), text(f, "name"));
            let on = id == current;
            let section = section.clone();
            let weights = f["weights"].as_array().map_or(0, Vec::len);
            let (_, hover, _) = theme::control_colors(false);
            rows.push(
                row()
                    .id(SharedString::from(format!("font-pick-{id}")))
                    .px_2()
                    .py(px(5.))
                    .rounded_md()
                    .border_1()
                    .border_color(if on {
                        rgb(ACCENT()).into()
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(move |s| s.bg(hover))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(17.))
                            .when(!id.is_empty(), |d| d.font_family(id.clone()))
                            .child(name),
                    )
                    .when(weights > 1, |d| d.child(note(format!("太さ {weights} 種"))))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        let value = if id.is_empty() { V::Null } else { json!(id) };
                        v.put_choice(&section, "font", value, "書体", window, cx);
                    }))
                    .into_any_element(),
            );
        }
        if more > 0 {
            rows.push(note(format!(
                "ほかに {more} 種あります。名前で絞り込んでください。"
            )));
        }
        Some(rows)
    }

    // ----- places that depend on more than one layer ---------------------------

    fn auto_align(&mut self, cx: &mut Context<Self>) {
        let l = self.current_layer();
        let (Some(asset), layer) = (
            l["image"]["asset"].as_str().map(str::to_owned),
            text(l, "id"),
        ) else {
            return;
        };
        let Some(p) = &self.photo else { return };
        let (s, id, photo, edits) = (self.s.clone(), p.id.clone(), p.v.clone(), p.edits.clone());
        self.busy = Some("位置を合わせています".into());
        self.job(move || Msg::Aligned {
            result: s.align(&photo, &edits, &asset),
            id,
            layer,
        });
        cx.notify();
    }

    pub(super) fn on_aligned(
        &mut self,
        id: &str,
        layer: &str,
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
        self.patch("自動整列", window, cx, |e| {
            let a = e.get_mut("layers").and_then(V::as_array_mut);
            let Some(l) = a.into_iter().flatten().find(|l| l["id"] == layer) else {
                return;
            };
            let g = walk(l, "image");
            if let Some(o) = g.as_object_mut() {
                for k in ["x", "y", "angle", "flip"] {
                    o.remove(k);
                }
            }
            g["scale"] = json!(1);
            g["warp"] = json!({"corners": v["corners"]});
        });
        self.toast("位置を合わせました。「重ね方」で、ピントの合った所だけを使えます。");
    }
}

fn dot(c: u32) -> gpui::Div {
    div()
        .flex_none()
        .size(px(14.))
        .rounded_full()
        .border_1()
        .border_color(rgb(LINE()))
        .bg(rgb(c))
}

/// Every typeface of this computer, read once.
fn fonts() -> &'static [V] {
    static ALL: OnceLock<Vec<V>> = OnceLock::new();
    ALL.get_or_init(lumen_engine::fonts)
}

/// Takes entry `i` out of a list of the settings, and the list when empty.
fn remove_from(e: &mut serde_json::Map<String, V>, key: &str, i: usize) {
    let Some(a) = e.get_mut(key).and_then(V::as_array_mut) else {
        return;
    };
    if i < a.len() {
        a.remove(i);
    }
    if a.is_empty() {
        e.remove(key);
    }
}

/// Removes a kept selection together with the mask parts that use it.
fn forget_selection(e: &mut serde_json::Map<String, V>, id: &str) {
    let at = e
        .get("selections")
        .and_then(V::as_array)
        .and_then(|a| a.iter().position(|s| s["id"] == id));
    if let Some(i) = at {
        remove_from(e, "selections", i);
    }
    let a = e.get_mut("layers").and_then(V::as_array_mut);
    for l in a.into_iter().flatten() {
        if mask_of(l)["parts"].is_array() {
            list_of(layers::mask_mut(l), "parts").retain(|p| p["id"] != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_layers_are_accepted_by_the_engine() {
        let below = json!({"kind": "adjust",
            "mask": {"parts": [{"kind": "rect", "box": [0, 0, 1, 1]}]}});
        for (kind, ..) in &DRAW.kinds {
            let mut l = json!({"id": new_id(), "kind": kind, "opacity": 100,
                "blend": if *kind == "group" { "pass" } else { "normal" }, "mask": null});
            first_settings(kind, &mut l, Some(&below), json!("#e03a2f"));
            if *kind == "effect" {
                l["effect"] = json!({"type": "invert"});
            }
            lumen_engine::validate_layers(&json!([l])).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_eq!(own_photo(&l), *kind == "cut");
            if *kind == "cut" {
                assert_eq!(mask_of(&l)["parts"][0]["kind"], "rect");
            }
        }
        for (kind, ..) in &DRAW.parts {
            if let Some(p) = first_part(kind) {
                let l = json!([{"kind": "adjust", "mask": {"parts": [p]}}]);
                lumen_engine::validate_layers(&l).unwrap_or_else(|e| panic!("{kind}: {e}"));
            }
        }
    }

    #[test]
    fn a_forgotten_selection_leaves_no_trace() {
        let mut e = json!({"selections": [{"id": "s", "name": "A", "mask": {}}],
            "layers": [{"kind": "adjust", "mask": {"parts": [
                {"kind": "saved", "id": "s"}, {"kind": "luma"}]}},
                {"kind": "fill"}]});
        forget_selection(e.as_object_mut().unwrap(), "s");
        assert!(e["selections"].is_null());
        assert_eq!(e["layers"][0]["mask"]["parts"], json!([{"kind": "luma"}]));
        assert!(e["layers"][1]["mask"].is_null());
    }

    #[test]
    fn paths_are_made_on_the_way() {
        let mut l = json!({"kind": "text"});
        walk(&mut l, "text.warp")["bend"] = json!(3);
        assert_eq!(l["text"]["warp"]["bend"], 3);
        list_of(walk(&mut l, "text.warp"), "pins").push(json!([0, 0, 0, 0]));
        assert_eq!(l["text"]["warp"]["pins"][0][0], 0);
    }
}
