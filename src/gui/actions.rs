//! "Other operations" of the GPUI editor: copy and paste of settings (also
//! by item and onto many photos), exposure offset for many photos, undo of
//! the last batch, merging, settings files and new versions.
use super::develop::spec;
use super::dialogs::Dialog;
use super::tools::{Naming, Tool, icon};
use super::{DIM, LINE, Lumen, Msg, PANEL, TEXT, Want, button, text};
use anyhow::Result;
use gpui::{
    AnyElement, Context, PathPromptOptions, SharedString, Window, div, prelude::*, px, rgb,
};
use serde_json::{Map, Value as V, json};

/// Settings that a plain paste leaves as they are.
const KEEP: [&str; 15] = [
    "crop",
    "turn",
    "angle",
    "flipX",
    "flipY",
    "cropQuad",
    "contentScale",
    "canvas",
    "masks",
    "layers",
    "selections",
    "comps",
    "notes",
    "heal",
    "aiHeal",
];

/// Refuses keys that could only be meant to confuse other tools.
fn has_unsafe_key(v: &V) -> bool {
    match v {
        V::Object(o) => o.iter().any(|(k, x)| {
            matches!(k.as_str(), "__proto__" | "prototype" | "constructor") || has_unsafe_key(x)
        }),
        V::Array(a) => a.iter().any(has_unsafe_key),
        _ => false,
    }
}

fn chip(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2()
        .py(px(3.))
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .bg(super::theme::control_colors(on).0)
        .hover(move |s| s.bg(super::theme::control_colors(on).1))
        .when(super::theme::STYLE_NOW() == super::theme::GLASS, |d| {
            d.rounded_full()
                .text_color(rgb(super::theme::control_colors(on).2))
        })
        .child(name.into())
}

impl Lumen {
    /// Photos an operation applies to, in library order.
    pub(super) fn targets(&self) -> Vec<String> {
        if self.selected.len() > 1 {
            self.items
                .iter()
                .map(|v| text(v, "id"))
                .filter(|id| self.selected.contains(id))
                .collect()
        } else {
            self.photo.iter().map(|p| p.id.clone()).collect()
        }
    }

    pub(super) fn copy_settings(&mut self) {
        if let Some(p) = &self.photo {
            self.clipboard = Some(p.edits.clone());
            self.toast("編集設定をコピーしました");
        }
    }

    /// Develop settings onto the open photo, or onto every selected photo.
    /// Crop, rotation, masks and retouching stay.
    pub(super) fn paste_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clip) = self.clipboard.clone() else {
            self.toast("先に編集設定をコピーしてください。");
            return;
        };
        let ids = self.targets();
        if ids.len() > 1 {
            let keys: Vec<String> = edit_groups()
                .into_iter()
                .flat_map(|g| g.1)
                .filter(|k| !KEEP.contains(&k.as_str()))
                .collect();
            self.batch(false, json!({"ids": ids, "edits": clip, "keys": keys}));
            return;
        }
        self.patch("貼り付け", window, cx, |e| {
            let kept: Vec<(String, V)> = KEEP
                .iter()
                .filter_map(|k| e.get(*k).map(|v| (k.to_string(), v.clone())))
                .collect();
            e.clear();
            if let Some(o) = clip.as_object() {
                for (k, v) in o {
                    if !KEEP.contains(&k.as_str()) {
                        e.insert(k.clone(), v.clone());
                    }
                }
            }
            e.extend(kept);
        });
        self.toast("編集設定を貼り付けました");
    }

    fn open_paste_options(&mut self) {
        let Some(clip) = &self.clipboard else {
            self.toast("先に編集設定をコピーしてください。");
            return;
        };
        let groups = edit_groups();
        let n = groups.len();
        let checked = groups
            .iter()
            .enumerate()
            .map(|(i, (_, keys))| i < n - 3 && keys.iter().any(|k| clip.get(k).is_some()))
            .collect();
        self.dialog = Some(Dialog::PasteOptions { checked });
    }

    fn apply_paste(
        &mut self,
        ids: Vec<String>,
        source: V,
        keys: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.len() > 1 {
            self.batch(false, json!({"ids": ids, "edits": source, "keys": keys}));
            return;
        }
        let Some(src) = source.as_object().cloned() else {
            return;
        };
        self.patch(
            "貼り付け",
            window,
            cx,
            |e: &mut Map<String, V>| match &keys {
                None => {
                    e.clear();
                    e.extend(src);
                }
                Some(keys) => {
                    for k in keys {
                        match src.get(k) {
                            Some(v) => {
                                e.insert(k.clone(), v.clone());
                            }
                            None => {
                                e.remove(k);
                            }
                        }
                    }
                }
            },
        );
        self.toast("編集設定を貼り付けました");
    }

    fn batch(&mut self, undo: bool, mut body: V) {
        self.flush_save();
        if body["active"].is_null() {
            body["active"] = json!(self.photo.as_ref().map(|p| p.id.clone()));
        }
        let s = self.s.clone();
        self.busy = Some("一括で適用しています".into());
        self.job(move || Msg::Batch {
            undo,
            result: s.paste(&body, undo),
        });
    }

    pub(super) fn on_batch(
        &mut self,
        undo: bool,
        result: Result<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        let res = match result {
            Ok(r) => r,
            Err(e) => return self.toast(e.to_string()),
        };
        let n = res["changed"].as_u64().unwrap_or(0);
        if n == 0 {
            self.toast("変更はありません");
            return;
        }
        self.batch_undo = (!undo).then(|| (text(&res, "token"), n as usize));
        for it in res["items"].as_array().into_iter().flatten() {
            let id = text(it, "id");
            if let Some(v) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
                v["edited"] = it["edited"].clone();
            }
            self.thumbs.remove(&id);
        }
        if res["edits"].is_object()
            && let Some(p) = &mut self.photo
        {
            p.edits = res["edits"].clone();
            p.saved = p.edits.clone();
            self.undo.clear();
            self.redo.clear();
            self.gesture = None;
            self.rest_layer_tool();
            self.layer_sel = 0;
            self.sync_sliders(window, cx);
            self.send_render(Want::Exact);
        }
        self.toast(if undo {
            format!("{n} 枚を元に戻しました")
        } else {
            format!("{n} 枚に適用しました。「その他」の「直前の一括編集を取り消す」で戻せます。")
        });
    }

    pub(super) fn on_merged(&mut self, result: Result<V>) {
        self.busy = None;
        match result {
            Ok(p) => {
                let id = text(&p, "id");
                let s = self.s.clone();
                self.job(move || Msg::Status(s.status()));
                self.source.clear();
                self.set_source("local", "");
                if !id.is_empty() {
                    self.grid = false;
                    self.open(&id);
                }
                self.toast("結合した写真を追加しました");
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    fn save_recipe(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.photo else { return };
        let name = format!("{}.lumen.json", text(&p.v, "name"));
        let body = json!({"app": "Lumen", "edits": p.edits});
        let dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| self.s.home.clone());
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let done =
                    std::fs::write(&path, serde_json::to_vec_pretty(&body).unwrap_or_default());
                let _ = this.update(cx, |v, cx| {
                    match done {
                        Ok(()) => v.toast("編集設定を書き出しました"),
                        Err(e) => v.toast(format!("書き出せませんでした: {e}")),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_recipe(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("編集設定を読み込む".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let parsed = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<V>(&b).map_err(|e| e.to_string()));
            let _ = this.update_in(cx, |v, window, cx| {
                match parsed {
                    Ok(r)
                        if r["edits"].is_object()
                            && !has_unsafe_key(&r["edits"])
                            && r["edits"].get("masks").is_none_or(V::is_array) =>
                    {
                        let edits = r["edits"].as_object().cloned().unwrap_or_default();
                        v.patch("設定の読み込み", window, cx, |e| {
                            e.clear();
                            e.extend(edits);
                        });
                        v.toast("編集設定を読み込みました");
                    }
                    Ok(_) => v.toast("設定データが無効です。"),
                    Err(e) => v.toast(format!("読み込めませんでした: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn menu_item(
        &self,
        id: &'static str,
        glyph: &'static str,
        name: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        f: fn(&mut Lumen, &mut Window, &mut Context<Lumen>),
    ) -> AnyElement {
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(5.))
            .rounded_md()
            .text_sm()
            .text_color(rgb(if enabled { TEXT() } else { 0x6e6e72 }))
            .child(icon(glyph, 15.).text_color(rgb(if enabled { TEXT() } else { 0x6e6e72 })))
            .child(name)
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x2f2f34)))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.menu_open = false;
                        f(v, window, cx);
                        cx.notify();
                    }))
            })
            .into_any_element()
    }

    /// The "other operations" menu under the top bar.
    pub(super) fn ops_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.menu_open {
            return None;
        }
        let has = self.photo.is_some();
        let clip = self.clipboard.is_some();
        let many = self.selected.len() > 1;
        let line = || div().h(px(1.)).my_1().bg(rgb(LINE())).into_any_element();
        let mut items = vec![
            self.menu_item(
                "op-cull",
                "list-checks",
                if self.cull {
                    "選別を終了（Q）"
                } else {
                    "プレビューで選別（Q）"
                },
                has,
                cx,
                |v, _, _| v.toggle_cull(),
            ),
            self.menu_item(
                "op-pair",
                "columns-2",
                "別の写真と比較（N）",
                has,
                cx,
                |v, _, _| v.toggle_pair(),
            ),
            self.menu_item(
                "op-peaking",
                "focus",
                if self.peaking {
                    "輪郭を非表示（J）"
                } else {
                    "ピントの輪郭を表示（J）"
                },
                has,
                cx,
                |v, _, cx| v.toggle_peaking(cx),
            ),
            line(),
            self.menu_item(
                "op-copy",
                "copy",
                "編集設定をコピー",
                has,
                cx,
                |v, _, _| v.copy_settings(),
            ),
            self.menu_item(
                "op-paste",
                "clipboard-paste",
                "編集設定を貼り付け",
                clip,
                cx,
                |v, w, cx| v.paste_settings(w, cx),
            ),
            self.menu_item(
                "op-paste-items",
                "list-checks",
                "項目を選んで貼り付け",
                clip,
                cx,
                |v, _, _| v.open_paste_options(),
            ),
            self.menu_item(
                "op-offset",
                "sun",
                "露光量をまとめて加減",
                many,
                cx,
                |v, w, cx| {
                    v.ui_values.insert("ui.offset".into(), 0.3);
                    v.sync_sliders(w, cx);
                    v.dialog = Some(Dialog::Offset);
                },
            ),
        ];
        if self.batch_undo.is_some() {
            items.push(self.menu_item(
                "op-undo-batch",
                "undo-2",
                "直前の一括編集を取り消す",
                true,
                cx,
                |v, _, _| v.dialog = Some(Dialog::UndoBatch),
            ));
        }
        items.push(line());
        items.push(self.menu_item("op-merge", "layers", "写真を結合（HDR・パノラマ）", true, cx, |v, _, _| {
            if v.selected.len() < 2 {
                v.toast("グリッドで Ctrl（Mac は ⌘）または Shift を押しながら 2 枚以上の写真を選択してください。");
            } else {
                v.dialog = Some(Dialog::Merge {
                    mode: 0,
                    deghost: 0,
                    projection: 0,
                });
            }
        }));
        items.push(self.menu_item(
            "op-save-recipe",
            "file-json",
            "編集設定を書き出す",
            has,
            cx,
            |v, _, cx| v.save_recipe(cx),
        ));
        items.push(self.menu_item(
            "op-load-recipe",
            "file-up",
            "編集設定を読み込む",
            has,
            cx,
            |v, _, cx| v.load_recipe(cx),
        ));
        items.push(self.menu_item(
            "op-version",
            "history",
            "バージョンを作成",
            has,
            cx,
            |v, w, cx| {
                v.grid = false;
                v.set_tool(Tool::History);
                let n = v
                    .photo
                    .as_ref()
                    .and_then(|p| p.v["versions"].as_array().map(Vec::len))
                    .unwrap_or(0);
                v.start_naming(Naming::Version, format!("バージョン {}", n + 1), w, cx);
            },
        ));
        items.push(line());
        items.push(self.menu_item(
            "op-reset",
            "rotate-ccw",
            "編集をリセット",
            has,
            cx,
            |v, w, cx| v.patch("リセット", w, cx, |e| e.clear()),
        ));
        Some(
            div()
                .absolute()
                .top(px(44.))
                .right(px(12.))
                .w(px(260.))
                .p_1()
                .rounded_lg()
                .bg(rgb(PANEL()))
                .border_1()
                .border_color(rgb(LINE()))
                .shadow_lg()
                .occlude()
                .flex()
                .flex_col()
                .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                    v.menu_open = false;
                    cx.notify();
                }))
                .children(items)
                .into_any_element(),
        )
    }

    // ----- dialogs ------------------------------------------------------------

    fn dialog_buttons(
        &self,
        go: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        f: fn(&mut Lumen, &mut Window, &mut Context<Lumen>),
    ) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .gap_2()
            .mt_3()
            .child(div().flex_1())
            .child(
                button("dialog-cancel", "キャンセル", false).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.dialog = None;
                        cx.notify();
                    },
                )),
            )
            .child(button("dialog-go", go, enabled).when(enabled, |d| {
                d.on_click(cx.listener(move |v, _, window, cx| {
                    f(v, window, cx);
                    cx.notify();
                }))
            }))
            .into_any_element()
    }

    pub(super) fn paste_options_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::PasteOptions { checked }) = &self.dialog else {
            return Vec::new();
        };
        let checked = checked.clone();
        let groups = edit_groups();
        let source = self.clipboard.clone().unwrap_or_default();
        let ids = self.targets();
        let changed: Vec<bool> = groups
            .iter()
            .map(|g| g.1.iter().any(|k| source.get(k).is_some()))
            .collect();
        let n = checked.iter().filter(|c| **c).count();
        let set = |v: &mut Lumen, f: &dyn Fn(usize, bool) -> bool| {
            if let Some(Dialog::PasteOptions { checked }) = &mut v.dialog {
                for (i, c) in checked.iter_mut().enumerate() {
                    *c = f(i, *c);
                }
            }
        };
        let changed2 = changed.clone();
        let mut rows = vec![
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child(format!("{} 枚に適用", ids.len()))
                .into_any_element(),
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(
                    chip("paste-changed", "変更済み", false).on_click(cx.listener(
                        move |v, _, _, cx| {
                            let c = changed2.clone();
                            set(v, &|i, _| c[i]);
                            cx.notify();
                        },
                    )),
                )
                .child(chip("paste-all", "すべて", false).on_click(cx.listener(
                    move |v, _, _, cx| {
                        set(v, &|_, _| true);
                        cx.notify();
                    },
                )))
                .child(chip("paste-none", "なし", false).on_click(cx.listener(
                    move |v, _, _, cx| {
                        set(v, &|_, _| false);
                        cx.notify();
                    },
                )))
                .into_any_element(),
        ];
        let mut list = div().flex().flex_row().flex_wrap().gap_1().py_1();
        for (i, (name, _)) in groups.iter().enumerate() {
            let mark = if changed[i] { " ●" } else { "" };
            list = list.child(
                chip(format!("paste-g-{i}"), format!("{name}{mark}"), checked[i]).on_click(
                    cx.listener(move |v, _, _, cx| {
                        set(v, &|j, c| if j == i { !c } else { c });
                        cx.notify();
                    }),
                ),
            );
        }
        rows.push(list.into_any_element());
        rows.push(
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("● はコピー元で設定された項目です。選んだ項目の値を初期値も含めて置き換えます。選択外の項目はそのまま残します。")
                .into_any_element(),
        );
        rows.push(
            div()
                .text_sm()
                .mt_1()
                .child(if n == groups.len() {
                    "すべての編集設定を置き換えます。".to_owned()
                } else {
                    format!("{n} / {} 項目を選択", groups.len())
                })
                .into_any_element(),
        );
        rows.push(self.dialog_buttons("貼り付け", n > 0, cx, |v, window, cx| {
            let Some(Dialog::PasteOptions { checked }) = v.dialog.take() else {
                return;
            };
            let groups = edit_groups();
            let all = checked.iter().all(|c| *c);
            let keys: Option<Vec<String>> = (!all).then(|| {
                checked
                    .iter()
                    .zip(&groups)
                    .filter(|(c, _)| **c)
                    .flat_map(|(_, g)| g.1.clone())
                    .collect()
            });
            let source = v.clipboard.clone().unwrap_or_default();
            let ids = v.targets();
            v.apply_paste(ids, source, keys, window, cx);
        }));
        rows
    }

    pub(super) fn offset_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ids = self.targets();
        let ev = self.ui_values.get("ui.offset").copied().unwrap_or(0.3);
        let was = self.value("exposure", 0.);
        let mut quick = div().flex().flex_row().gap_1();
        for n in [-1., -0.5, -0.3, 0.3, 0.5, 1.] {
            quick = quick.child(chip(format!("ev-{n}"), format!("{n:+}"), ev == n).on_click(
                cx.listener(move |v, _, window, cx| {
                    v.ui_values.insert("ui.offset".into(), n);
                    v.sync_sliders(window, cx);
                    cx.notify();
                }),
            ));
        }
        vec![
            div()
                .text_sm()
                .child(format!(
                    "選択中の {} 枚それぞれの露光量に、同じ EV 値を加えます。",
                    ids.len()
                ))
                .into_any_element(),
            self.slider(spec("ui.offset", "補正量（EV）", -5., 5., 0.01, 0.3), cx),
            quick.into_any_element(),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .mt_1()
                .child(format!(
                    "現在の写真　{was:.2} → {:.2} EV　各写真の結果は ±5 EV までです。",
                    (was + ev).clamp(-5., 5.)
                ))
                .into_any_element(),
            self.dialog_buttons("適用", ev != 0., cx, |v, _, _| {
                let ev = v.ui_values.get("ui.offset").copied().unwrap_or(0.) as f64;
                let ids = v.targets();
                v.dialog = None;
                v.batch(false, json!({"ids": ids, "exposureDelta": ev}));
            }),
        ]
    }

    pub(super) fn undo_batch_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = self.batch_undo.as_ref().map_or(0, |b| b.1);
        vec![
            div()
                .text_sm()
                .child(format!(
                    "直前の一括編集で変更した {count} 枚を元に戻します。その後に編集した写真が含まれる場合はすべての復元を中止します。"
                ))
                .into_any_element(),
            self.dialog_buttons("元に戻す", true, cx, |v, _, _| {
                v.dialog = None;
                if let Some((token, _)) = v.batch_undo.clone() {
                    v.batch(true, json!({"token": token}));
                }
            }),
        ]
    }

    pub(super) fn merge_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Merge {
            mode,
            deghost,
            projection,
        }) = &self.dialog
        else {
            return Vec::new();
        };
        let (mode, deghost, projection) = (*mode, *deghost, *projection);
        let ids = self.targets();
        let row = |name: &'static str,
                   list: &[(&str, &'static str)],
                   current: usize,
                   which: u8,
                   cx: &mut Context<Self>| {
            let mut r = div().flex().flex_row().flex_wrap().gap_1();
            for (i, (_, n)) in list.iter().enumerate() {
                r = r.child(
                    chip(format!("merge-{which}-{i}"), *n, i == current).on_click(cx.listener(
                        move |v, _, _, cx| {
                            if let Some(Dialog::Merge {
                                mode,
                                deghost,
                                projection,
                            }) = &mut v.dialog
                            {
                                match which {
                                    0 => *mode = i,
                                    1 => *deghost = i,
                                    _ => *projection = i,
                                }
                            }
                            cx.notify();
                        },
                    )),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap_1()
                .py_1()
                .child(div().text_xs().text_color(rgb(DIM())).child(name))
                .child(r)
                .into_any_element()
        };
        vec![
            div()
                .text_sm()
                .child(format!(
                    "選択中の {} 枚の原本を結合し、この PC に新しい DNG を追加します。",
                    ids.len()
                ))
                .into_any_element(),
            row("方法", &MERGE_MODES, mode, 0, cx),
            row("ゴースト除去", &DEGHOST, deghost, 1, cx),
            row("パノラマ投影", &PROJECTIONS, projection, 2, cx),
            self.dialog_buttons("結合", true, cx, |v, _, _| {
                let Some(Dialog::Merge {
                    mode,
                    deghost,
                    projection,
                }) = v.dialog.take()
                else {
                    return;
                };
                let s = v.s.clone();
                let body = json!({"ids": v.targets(), "mode": MERGE_MODES[mode].0,
                    "deghost": DEGHOST[deghost].0, "projection": PROJECTIONS[projection].0});
                v.busy = Some("写真を結合しています".into());
                v.job(move || Msg::Merged(s.merge(&body)));
            }),
        ]
    }
}

type Group = (&'static str, Vec<String>);

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn indexed(prefix: &[&str], n: usize) -> Vec<String> {
    (0..n)
        .flat_map(|i| prefix.iter().map(move |k| format!("{k}{i}")))
        .collect()
}

/// The same item groups as the browser's "paste by item" chooser.
pub(crate) fn edit_groups() -> Vec<Group> {
    vec![
        ("露光量", names(&["exposure"])),
        (
            "ライト（露光量以外）",
            names(&["contrast", "highlights", "shadows", "whites", "blacks"]),
        ),
        ("ホワイトバランス", names(&["tempKelvin", "temp", "tint"])),
        ("彩度", names(&["saturation", "vibrance"])),
        (
            "カーブ",
            names(&[
                "curve",
                "redCurve",
                "greenCurve",
                "blueCurve",
                "paraShadows",
                "paraDarks",
                "paraLights",
                "paraHighlights",
                "paraSplitShadows",
                "paraSplitMid",
                "paraSplitHighlights",
                "curveSaturation",
            ]),
        ),
        (
            "プロファイル・白黒",
            names(&["profile", "profileAmount", "bw"]),
        ),
        ("カラーミキサー", indexed(&["hue", "sat", "lum", "bw"], 8)),
        ("ポイントカラー", names(&["pointColors"])),
        (
            "カラーグレーディング",
            names(&["blending", "balance"])
                .into_iter()
                .chain(indexed(&["gradeHue", "gradeSat", "gradeLum"], 4))
                .collect(),
        ),
        (
            "キャリブレーション",
            names(&[
                "calShadowsTint",
                "calRedHue",
                "calRedSat",
                "calGreenHue",
                "calGreenSat",
                "calBlueHue",
                "calBlueSat",
            ]),
        ),
        ("カラーノード", names(&["gradeGraph"])),
        (
            "効果",
            names(&[
                "texture",
                "clarity",
                "dehaze",
                "vignette",
                "vignetteMidpoint",
                "vignetteFeather",
                "vignetteRoundness",
                "vignetteHighlights",
                "vignetteStyle",
                "grain",
                "grainSize",
                "grainRoughness",
            ]),
        ),
        ("光彩", names(&["glow", "glowStyle", "radius"])),
        (
            "シャープ",
            names(&[
                "sharpen",
                "sharpenRadius",
                "sharpenDetail",
                "sharpenMasking",
            ]),
        ),
        (
            "ノイズ軽減",
            names(&[
                "noise",
                "noiseDetail",
                "noiseContrast",
                "colorNoise",
                "colorNoiseDetail",
                "colorNoiseSmooth",
            ]),
        ),
        ("ノイズ除去", names(&["denoise"])),
        ("AI ノイズ除去", names(&["ai"])),
        (
            "レンズ補正",
            names(&[
                "removeCA",
                "lensProfile",
                "distortion",
                "vignetting",
                "vignettingMidpoint",
                "caRed",
                "caBlue",
                "profileDistortion",
                "profileVignetting",
                "defringePurple",
                "defringePurpleLow",
                "defringePurpleHigh",
                "defringeGreen",
                "defringeGreenLow",
                "defringeGreenHigh",
            ]),
        ),
        (
            "レンズぼかし",
            names(&[
                "blur",
                "focus",
                "lensBlur",
                "bokeh",
                "blurTransition",
                "focusShape",
            ]),
        ),
        (
            "ジオメトリ",
            names(&[
                "upright",
                "constrainCrop",
                "vertical",
                "horizontal",
                "aspect",
                "scale",
                "offsetX",
                "offsetY",
            ]),
        ),
        (
            "切り抜き・回転",
            names(&[
                "crop",
                "turn",
                "angle",
                "flipX",
                "flipY",
                "cropQuad",
                "contentScale",
                "canvas",
            ]),
        ),
        (
            "マスク・レイヤー",
            names(&["masks", "layers", "selections", "comps"]),
        ),
        ("修復・削除", names(&["heal", "aiHeal"])),
    ]
}

pub(crate) const MERGE_MODES: [(&str, &str); 3] = [
    ("hdr", "HDR"),
    ("panorama", "パノラマ"),
    ("hdr-panorama", "HDR パノラマ（3 枚組）"),
];
pub(crate) const DEGHOST: [(&str, &str); 4] = [
    ("none", "なし"),
    ("low", "弱"),
    ("medium", "中"),
    ("high", "強"),
];
pub(crate) const PROJECTIONS: [(&str, &str); 3] = [
    ("spherical", "球面法"),
    ("cylindrical", "円筒法"),
    ("perspective", "遠近法"),
];

#[cfg(test)]
mod tests {
    /// Settings that no group names are left behind when edits are pasted.
    #[test]
    fn every_develop_setting_can_be_pasted() {
        let listed: Vec<String> = super::edit_groups().into_iter().flat_map(|g| g.1).collect();
        let browser = include_str!("../../static/workflows.js");
        for group in [
            "light",
            "calibration",
            "color",
            "point",
            "mixer",
            "grading",
            "effects",
            "glow",
            "detail",
            "optics",
            "blur",
            "geometry",
        ] {
            let keys = super::super::develop::group_keys(group);
            assert!(!keys.is_empty(), "{group}");
            for key in keys {
                assert!(listed.contains(&key), "{group}: {key}");
                // The browser makes these from its list of sliders or by number.
                let made = matches!(
                    key.as_str(),
                    "contrast" | "highlights" | "shadows" | "whites" | "blacks"
                ) || key.ends_with(|c: char| c.is_ascii_digit());
                assert!(
                    made || browser.contains(&format!("'{key}'")),
                    "{group}: {key} in the browser"
                );
            }
        }
    }
}
