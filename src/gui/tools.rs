//! The tool rail and the panels other than develop: presets and info.
use super::develop::PROFILES;
use super::{ACCENT, DIM, LINE, Lumen, Msg, TEXT, button, text};
use gpui::{AnyElement, Context, SharedString, Svg, div, prelude::*, px, rgb, svg};
use serde_json::{Value as V, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Edit,
    Presets,
    Crop,
    Heal,
    Mask,
    Grade,
    History,
    Info,
}

const RAIL: [(Tool, &str, &str); 8] = [
    (Tool::Edit, "sliders-horizontal", "編集"),
    (Tool::Presets, "blend", "プリセット"),
    (Tool::Crop, "crop", "切り抜きと回転"),
    (Tool::Heal, "eraser", "削除"),
    (Tool::Mask, "layers", "レイヤー"),
    (Tool::Grade, "palette", "カラー（ノード）"),
    (Tool::History, "history", "バージョンと履歴"),
    (Tool::Info, "info", "情報"),
];
const LABELS: [u32; 5] = [0xe66061, 0xeac146, 0x4eb752, 0x5083d5, 0xb479d2];

/// A Lucide icon in the current text colour.
pub(super) fn icon(name: &str, size: f32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
}

impl Lumen {
    pub(super) fn rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let glass = super::theme::STYLE_NOW() == super::theme::GLASS;
        let mut col = div()
            .w(px(if glass { 56. } else { 44. }))
            .flex_none()
            .when(!glass, |d| {
                d.h_full().border_l_1().border_color(rgb(LINE()))
            })
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .py_2()
            .when(glass, |d| d.gap(px(6.)).py(px(8.)))
            .bg(super::theme::SURFACE());
        for (i, (tool, glyph, _)) in RAIL.into_iter().enumerate() {
            if i == 6 {
                col = col.child(div().h(px(1.)).w(px(28.)).my_2().bg(rgb(LINE())));
            }
            let on = self.tool == tool;
            if glass {
                let ink = if on {
                    super::theme::GLASS_INK
                } else {
                    0xe9e9ee
                };
                col = col.child(
                    div()
                        .id(SharedString::from(format!("tool-{i}")))
                        .size(px(40.))
                        .rounded(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(on, |d| d.bg(gpui::rgba(0xf5f5f7eb)))
                        .when(!on, |d| d.hover(|s| s.bg(gpui::rgba(0xffffff1f))))
                        .child(icon(glyph, 19.).text_color(rgb(ink)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.set_tool(tool);
                            cx.notify();
                        })),
                );
                continue;
            }
            col = col.child(
                div()
                    .id(SharedString::from(format!("tool-{i}")))
                    .size(px(34.))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(0x233250)))
                    .hover(|s| s.bg(rgb(0x2e2e32)))
                    .child(icon(glyph, 18.).text_color(rgb(if on { ACCENT() } else { 0xc8c8c8 })))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.set_tool(tool);
                        cx.notify();
                    })),
            );
        }
        col.into_any_element()
    }

    /// The right-hand panel for the current tool.
    pub(super) fn tool_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.tool == Tool::Edit {
            return self.editor(cx).into_any_element();
        }
        let title = RAIL
            .iter()
            .find(|r| r.0 == self.tool)
            .map(|r| r.2)
            .unwrap_or("");
        let body: Vec<AnyElement> = match self.tool {
            Tool::Presets => self.presets_tool(cx),
            Tool::Info => self.info_tool(cx),
            Tool::Crop => self.crop_tool(cx),
            Tool::History => self.history_tool(cx),
            Tool::Mask => self.layer_tool(cx),
            Tool::Heal => self.heal_tool(cx),
            Tool::Grade => self.grade_tool(cx),
            Tool::Edit => Vec::new(),
        };
        div()
            .id("tool-panel")
            .w(px(self.prefs.panel_width()))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(super::theme::SURFACE())
            .border_l_1()
            .border_color(super::theme::PANEL_EDGE())
            .overflow_y_scroll()
            .child(
                div()
                    .text_color(rgb(TEXT()))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .pb_2()
                    .child(title),
            )
            .children(body)
            .into_any_element()
    }

    fn presets_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
                        .child("ユーザープリセット"),
                )
                .child(button("preset-new", "作成", false).on_click(cx.listener(
                    |v, _, window, cx| v.start_naming(Naming::Preset, String::new(), window, cx),
                )))
                .into_any_element(),
        ];
        rows.extend(self.name_row(Naming::Preset, cx));
        if self.presets.is_empty() {
            rows.push(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("「作成」で現在の編集設定を保存できます。")
                    .into_any_element(),
            );
        }
        for (i, p) in self.presets.clone().into_iter().enumerate() {
            let name = text(&p, "name");
            let edits = p["edits"].clone();
            let delete = name.clone();
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        button(format!("preset-{i}"), name.clone(), false)
                            .flex_1()
                            .on_click(cx.listener(move |v, _, window, cx| {
                                let edits = edits.clone();
                                v.patch("プリセット", window, cx, |e| {
                                    if let Some(o) = edits.as_object() {
                                        for (k, x) in o {
                                            e.insert(k.clone(), x.clone());
                                        }
                                    }
                                });
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("preset-del-{i}")))
                            .px_2()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .child(icon("trash-2", 15.).text_color(rgb(DIM())))
                            .on_click(cx.listener(move |v, _, _, _| {
                                let (s, name) = (v.s.clone(), delete.clone());
                                v.job(move || {
                                    Msg::Presets(
                                        s.presets(Some(&json!({"name": name, "delete": true}))),
                                    )
                                });
                            })),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .mt_3()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("プロファイル")
                .into_any_element(),
        );
        let current = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["profile"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "color".into());
        let mut grid = div().flex().flex_row().flex_wrap().gap_1();
        for (value, name) in PROFILES {
            grid = grid.child(
                button(format!("profile-{value}"), name, current == value)
                    .w(px((self.prefs.panel_width() - 30.) / 2.))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.patch("プロファイル", window, cx, |e| {
                            e.insert("profile".into(), json!(value));
                            e.insert("bw".into(), json!(false));
                        });
                    })),
            );
        }
        rows.push(grid.into_any_element());
        rows
    }

    /// Ratings, flags and labels are saved at once.
    pub(super) fn mark(&mut self, key: &str, value: Option<V>) {
        let Some(p) = &mut self.photo else { return };
        if !p.v["marks"].is_object() {
            p.v["marks"] = json!({});
        }
        let marks = p.v["marks"].as_object_mut().unwrap();
        match value {
            Some(v) => {
                marks.insert(key.into(), v);
            }
            None => {
                marks.remove(key);
            }
        }
        let marks = p.v["marks"].clone();
        let id = p.id.clone();
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["marks"] = marks.clone();
            item["rating"] = marks["rating"].clone();
            if item["rating"].is_null() {
                item["rating"] = json!(0)
            }
        }
        self.save(id, json!({ "marks": marks }));
    }

    fn info_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = &self.photo else {
            return Vec::new();
        };
        let v = p.v.clone();
        let e = &v["exif"];
        let source = match text(&v, "source").as_str() {
            "cloud" => "Immich",
            "local" => "ローカル",
            _ => "サンプル",
        };
        let pick = |a: &str, b: &str| e[a].as_str().or(e[b].as_str()).unwrap_or("").to_owned();
        let fields = [
            ("ファイル名", text(&v, "name")),
            (
                "撮影日時",
                text(&v, "date")
                    .replace('T', " ")
                    .chars()
                    .take(19)
                    .collect(),
            ),
            (
                "サイズ",
                if v["width"].is_number() {
                    format!("{} × {}", v["width"], v["height"])
                } else {
                    String::new()
                },
            ),
            ("カメラ", pick("camera", "model")),
            ("レンズ", pick("lens", "lensModel")),
            (
                "フォーマット",
                v["format"].as_str().map(str::to_owned).unwrap_or_else(|| {
                    text(&v, "name")
                        .rsplit('.')
                        .next()
                        .unwrap_or("")
                        .to_uppercase()
                }),
            ),
            ("保存先", source.to_owned()),
            ("デコーダー", text(&v, "decoder")),
        ];
        let mut rows = Vec::new();
        for (k, val) in fields {
            if val.is_empty() {
                continue;
            }
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .py(px(3.))
                    .text_sm()
                    .child(div().w(px(92.)).flex_none().text_color(rgb(DIM())).child(k))
                    .child(div().flex_1().child(val))
                    .into_any_element(),
            );
        }
        let marks = v["marks"].clone();
        let rating = marks["rating"].as_i64().unwrap_or(0);
        let mut stars = div().flex().flex_row().gap_1().py_1();
        for n in 1..=5i64 {
            stars = stars.child(
                div()
                    .id(SharedString::from(format!("star-{n}")))
                    .cursor_pointer()
                    .child(icon("star", 18.).text_color(rgb(if n <= rating {
                        0xf2c94c
                    } else {
                        0x55555a
                    })))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.mark("rating", (n != rating).then(|| json!(n)));
                        cx.notify();
                    })),
            );
        }
        rows.push(div().mt_3().text_sm().child("評価").into_any_element());
        rows.push(stars.into_any_element());
        let current = marks["label"].as_i64();
        let mut labels = div().flex().flex_row().gap_1().py_1();
        for (i, c) in LABELS.iter().enumerate() {
            let on = current == Some(i as i64);
            labels = labels.child(
                div()
                    .id(SharedString::from(format!("label-{i}")))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .bg(rgb(*c))
                            .when(on, |d| d.border_2().border_color(rgb(0xffffff))),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.mark("label", (!on).then(|| json!(i)));
                        cx.notify();
                    })),
            );
        }
        rows.push(
            div()
                .mt_2()
                .text_sm()
                .child("カラーラベル")
                .into_any_element(),
        );
        rows.push(labels.into_any_element());
        rows.extend(self.meta_rows());
        rows.push(
            div()
                .mt_2()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("評価、フラグ、ラベル、説明はこの PC に保存します。")
                .into_any_element(),
        );
        rows.extend(self.notes_part(cx));
        rows
    }
}

/// A tile with an icon above its name, for choosing a kind of layer or mask.
pub(super) fn tile(
    id: String,
    glyph: &'static str,
    name: &'static str,
) -> gpui::Stateful<gpui::Div> {
    let glass = super::theme::STYLE_NOW() == super::theme::GLASS;
    let (fill, hover, ink) = super::theme::control_colors(false);
    div()
        .id(SharedString::from(id))
        .w(px(92.))
        .h(px(62.))
        .rounded(px(if glass { 14. } else { 6. }))
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .child(icon(glyph, 18.).text_color(rgb(ink)))
        .child(
            div()
                .text_xs()
                .line_height(px(14.))
                .text_center()
                .child(name),
        )
}

/// What the name being typed in the panel is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Naming {
    Preset,
    Version,
    Node,
    Layer,
    /// The mask of the selected layer, kept for other layers.
    Mask,
    /// The kept selection that the selected mask part uses.
    SavedMask,
    Comp,
    /// The words of a note.
    Note(usize),
}

impl Lumen {
    pub(super) fn start_naming(
        &mut self,
        kind: Naming,
        value: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.naming = Some(kind);
        self.name_input.update(cx, |s, cx| {
            s.set_value(value.as_str(), window, cx);
            s.select_all(window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// Saves the preset or version under the typed name, or cancels.
    pub(super) fn finish_naming(
        &mut self,
        save: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.naming.take() else {
            return;
        };
        window.focus(&self.focus, cx);
        cx.notify();
        let name = self.name_input.read(cx).value().trim().to_owned();
        // A layer without a name shows what it is.
        if !save || (name.is_empty() && !matches!(kind, Naming::Layer | Naming::Note(_))) {
            return;
        }
        let edits = self
            .photo
            .as_ref()
            .map(|p| p.edits.clone())
            .unwrap_or_default();
        match kind {
            Naming::Preset => {
                if self.presets.iter().any(|p| text(p, "name") == name) {
                    self.toast("同じ名前が使われています。");
                    return;
                }
                let mut edits = edits;
                if let Some(e) = edits.as_object_mut() {
                    // A preset carries the look, not this photo's framing.
                    for k in [
                        "crop",
                        "cropQuad",
                        "contentScale",
                        "canvas",
                        "masks",
                        "heal",
                        "turn",
                        "angle",
                        "flipX",
                        "flipY",
                        "upright",
                        "comps",
                        "notes",
                    ] {
                        e.remove(k);
                    }
                    // Image layers place another photo of this library.
                    if let Some(a) = e.get_mut("layers").and_then(V::as_array_mut) {
                        a.retain(|l| l["kind"] != "image");
                    }
                    if e.get("layers")
                        .and_then(V::as_array)
                        .is_some_and(Vec::is_empty)
                    {
                        e.remove("layers");
                    }
                }
                let s = self.s.clone();
                self.job(move || {
                    Msg::Presets(s.presets(Some(&json!({"name": name, "edits": edits}))))
                });
            }
            Naming::Node => self.rename_node(name),
            Naming::Layer => self.rename_layer(name, window, cx),
            Naming::Mask | Naming::SavedMask | Naming::Comp | Naming::Note(_) => {
                self.finish_draw_name(kind, name, window, cx)
            }
            Naming::Version => {
                let date = chrono::Local::now().format("%Y/%m/%d %H:%M:%S").to_string();
                self.set_versions(|v| {
                    v.insert(0, json!({"name": name, "date": date, "edits": edits}))
                });
            }
        }
    }

    /// The name field with save and cancel, shown while naming.
    pub(super) fn name_row(&mut self, kind: Naming, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.naming == Some(kind)).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .py_1()
                .child(gpui_component::input::Input::new(&self.name_input))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .child(div().flex_1())
                        .child(button("name-cancel", "キャンセル", false).on_click(
                            cx.listener(|v, _, window, cx| v.finish_naming(false, window, cx)),
                        ))
                        .child(button("name-save", "保存", true).on_click(
                            cx.listener(|v, _, window, cx| v.finish_naming(true, window, cx)),
                        )),
                )
                .into_any_element()
        })
    }

    fn set_versions(&mut self, f: impl FnOnce(&mut Vec<V>)) {
        let Some(p) = &mut self.photo else { return };
        let mut list = p.v["versions"].as_array().cloned().unwrap_or_default();
        f(&mut list);
        p.v["versions"] = json!(list);
        let id = p.id.clone();
        self.save(id, json!({ "versions": list }));
    }

    fn sync_cloud(&mut self, push: bool) {
        self.flush_save();
        let Some(p) = &self.photo else { return };
        let (s, id) = (self.s.clone(), p.id.clone());
        self.busy = Some("Immich と同期しています".into());
        if push {
            self.job(move || {
                Msg::Done(
                    s.photo(&id)
                        .and_then(|p| s.sync(&p, &json!({"direction": "push"})))
                        .map(|_| "Immich に設定を保存しました".into()),
                )
            });
        } else {
            self.job(move || Msg::Apply {
                result: s
                    .photo(&id)
                    .and_then(|p| s.sync(&p, &json!({"direction": "pull"})))
                    .map(|v| v["edits"].clone()),
                id,
                name: "Immich から復元",
                replace: true,
            });
        }
    }

    pub(super) fn history_tool(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = &self.photo else {
            return Vec::new();
        };
        let versions = p.v["versions"].as_array().cloned().unwrap_or_default();
        let cloud = p.v["source"] == "cloud";
        let count = versions.len();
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
                        .child("バージョン"),
                )
                .child(button("version-new", "作成", false).on_click(cx.listener(
                    move |v, _, window, cx| {
                        v.start_naming(
                            Naming::Version,
                            format!("バージョン {}", count + 1),
                            window,
                            cx,
                        )
                    },
                )))
                .into_any_element(),
        ];
        rows.extend(self.name_row(Naming::Version, cx));
        for (i, version) in versions.into_iter().enumerate() {
            let edits = version["edits"].clone();
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        button(
                            format!("version-{i}"),
                            format!("{}　{}", text(&version, "name"), text(&version, "date")),
                            false,
                        )
                        .flex_1()
                        .on_click(cx.listener(move |v, _, window, cx| {
                            let edits = edits.clone();
                            v.patch("バージョン復元", window, cx, |e| {
                                e.clear();
                                if let Some(o) = edits.as_object() {
                                    e.extend(o.clone());
                                }
                            });
                        })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("version-del-{i}")))
                            .px_2()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .child(icon("trash-2", 15.).text_color(rgb(DIM())))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.set_versions(|list| {
                                    list.remove(i);
                                });
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if cloud {
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .mt_3()
                    .child(button("cloud-push", "Immich に設定を保存", false).on_click(
                        cx.listener(|v, _, _, cx| {
                            v.sync_cloud(true);
                            cx.notify();
                        }),
                    ))
                    .child(
                        button("cloud-pull", "Immich から設定を復元", false).on_click(cx.listener(
                            |v, _, _, cx| {
                                v.sync_cloud(false);
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .mt_3()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("編集履歴")
                .into_any_element(),
        );
        rows.push(
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("この写真を開いてからの変更")
                .into_any_element(),
        );
        let names: Vec<String> = self.undo.iter().rev().map(|(n, _)| n.clone()).collect();
        for (i, n) in names.into_iter().enumerate() {
            rows.push(
                button(format!("rewind-{i}"), format!("{n} の前"), false)
                    .on_click(cx.listener(move |v, _, window, cx| {
                        for _ in 0..=i {
                            v.undo(false, window, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        rows
    }
}
