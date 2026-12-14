//! "Other operations": paste by item, exposure offset for many photos, undo of
//! the last batch, merging, and reading or writing settings files.
use super::dialogs::Dialog;
use super::{ACCENT, Lumen, Msg, Tool, icons, text};
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value as V, json};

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
            names(&["curve", "redCurve", "greenCurve", "blueCurve"]),
        ),
        (
            "プロファイル・白黒",
            names(&["profile", "profileAmount", "bw"]),
        ),
        (
            "カラーミキサー",
            indexed(&["hue", "sat", "lum", "bw"], 8),
        ),
        (
            "カラーグレーディング",
            names(&["blending", "balance"])
                .into_iter()
                .chain(indexed(&["gradeHue", "gradeSat", "gradeLum"], 4))
                .collect(),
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
                "grain",
                "grainSize",
                "grainRoughness",
            ]),
        ),
        ("光彩", names(&["glow", "glowStyle", "radius"])),
        (
            "シャープ",
            names(&["sharpen", "sharpenRadius", "sharpenDetail", "sharpenMasking"]),
        ),
        ("ノイズ軽減", names(&["noise", "colorNoise"])),
        ("AI ノイズ除去", names(&["ai"])),
        (
            "レンズ補正",
            names(&[
                "removeCA",
                "lensProfile",
                "distortion",
                "vignetting",
                "caRed",
                "caBlue",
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
            names(&["crop", "turn", "angle", "flipX", "flipY"]),
        ),
        ("マスク", names(&["masks"])),
        ("修復・削除", names(&["heal", "aiHeal"])),
    ]
}

pub(crate) const MERGE_MODES: [(&str, &str); 3] = [
    ("hdr", "HDR"),
    ("panorama", "パノラマ"),
    ("hdr-panorama", "HDR パノラマ（3 枚組）"),
];
pub(crate) const DEGHOST: [(&str, &str); 4] =
    [("none", "なし"), ("low", "弱"), ("medium", "中"), ("high", "強")];
pub(crate) const PROJECTIONS: [(&str, &str); 3] = [
    ("spherical", "球面法"),
    ("cylindrical", "円筒法"),
    ("perspective", "遠近法"),
];

impl Lumen {
    /// Photos the operation applies to, in library order.
    pub(crate) fn targets(&self) -> Vec<String> {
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

    pub(crate) fn ops_menu(&mut self, ui: &mut egui::Ui) {
        let has = self.photo.is_some();
        let cloud = self
            .photo
            .as_ref()
            .is_some_and(|p| p.v["source"] == "cloud");
        let mut close = false;
        let mut item = |ui: &mut egui::Ui, enabled: bool, icon: &str, label: &str| {
            let hit = ui
                .add_enabled(enabled, egui::Button::new(format!("{icon}  {label}")).frame(false))
                .clicked();
            close |= hit;
            hit
        };
        if item(
            ui,
            has,
            icons::LIST_CHECKS,
            if self.cull {
                "選別を終了（Q）"
            } else {
                "プレビューで選別（Q）"
            },
        ) {
            self.toggle_cull();
        }
        if item(ui, has, icons::SPLIT_SQUARE_HORIZONTAL, "別の写真と比較（N）") {
            self.toggle_pair();
        }
        if item(
            ui,
            has,
            icons::FOCUS,
            if self.peaking {
                "輪郭を非表示（J）"
            } else {
                "ピントの輪郭を表示（J）"
            },
        ) {
            self.toggle_peaking();
        }
        ui.separator();
        if item(ui, has, icons::COPY, "編集設定をコピー（Ctrl+Shift+C）") {
            self.copy_settings();
        }
        if item(
            ui,
            self.clipboard.is_some(),
            icons::CLIPBOARD_PASTE,
            "編集設定を貼り付け（Ctrl+Shift+V）",
        ) {
            self.paste_settings();
        }
        if item(
            ui,
            self.clipboard.is_some(),
            icons::LIST_CHECKS,
            "項目を選んで貼り付け",
        ) {
            self.open_paste_options();
        }
        if self.selected.len() > 1
            && item(ui, true, icons::SUN, "露光量をまとめて加減")
        {
            self.dialog = Some(Dialog::Offset { ev: 0.3 });
        }
        if self.batch_undo.is_some()
            && item(ui, true, icons::UNDO_2, "直前の一括編集を取り消す")
        {
            self.dialog = Some(Dialog::UndoBatch);
        }
        ui.separator();
        if item(ui, true, icons::LAYERS, "写真を結合") {
            if self.selected.len() < 2 {
                self.toast("グリッドで Ctrl または Shift を押しながら 2 枚以上の写真を選択してください。");
            } else {
                self.dialog = Some(Dialog::Merge {
                    mode: 0,
                    deghost: 0,
                    projection: 0,
                });
            }
        }
        if item(ui, has, icons::FILE_JSON, "編集設定を書き出す") {
            self.save_recipe();
        }
        if item(ui, has, icons::FILE_UP, "編集設定を読み込む") {
            self.load_recipe();
        }
        if item(ui, has, icons::HISTORY, "バージョンを作成") {
            let n = self
                .photo
                .as_ref()
                .and_then(|p| p.v["versions"].as_array().map(Vec::len))
                .unwrap_or(0);
            self.dialog = Some(Dialog::Name {
                title: "バージョンの作成".into(),
                value: format!("バージョン {}", n + 1),
                kind: super::dialogs::NameKind::Version,
            });
        }
        if cloud {
            ui.separator();
            if item(ui, true, icons::CLOUD_UPLOAD, "Immich に設定を保存") {
                self.set_tool(Tool::History);
                self.toast("バージョンパネルの「Immich に設定を保存」から保存できます");
            }
        }
        ui.separator();
        if item(ui, has, icons::ROTATE_CCW, "編集をリセット") {
            self.patch("リセット", |e| e.clear());
        }
        if close {
            ui.close();
        }
    }

    // ----- paste by item ----------------------------------------------------

    pub(crate) fn open_paste_options(&mut self) {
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

    pub(crate) fn paste_options_ui(&mut self, ui: &mut egui::Ui, checked: &mut [bool], close: &mut bool) {
        let groups = edit_groups();
        let source = self.clipboard.clone().unwrap_or_default();
        let ids = self.targets();
        let changed = |keys: &[String]| keys.iter().any(|k| source.get(k).is_some());
        ui.heading("項目を選んで貼り付け");
        ui.label(
            RichText::new(format!("{} 枚に適用", ids.len()))
                .small()
                .color(Color32::from_gray(160)),
        );
        ui.horizontal(|ui| {
            if ui.button("変更済み").clicked() {
                for (c, g) in checked.iter_mut().zip(&groups) {
                    *c = changed(&g.1);
                }
            }
            if ui.button("すべて").clicked() {
                checked.fill(true);
            }
            if ui.button("なし").clicked() {
                checked.fill(false);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| {
            for (c, (name, keys)) in checked.iter_mut().zip(&groups) {
                let mark = if changed(keys) { "  ●" } else { "" };
                ui.checkbox(c, format!("{name}{mark}"));
            }
        });
        ui.label(
            RichText::new("● はコピー元で設定された項目です。選んだ項目の値を初期値も含めて置き換えます。選択外の項目はそのまま残します。")
                .small()
                .color(Color32::from_gray(150)),
        );
        let n = checked.iter().filter(|c| **c).count();
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label(if n == groups.len() {
                "すべての編集設定を置き換えます。".to_owned()
            } else {
                format!("{n} / {} 項目を選択", groups.len())
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(n > 0, egui::Button::new("貼り付け").fill(ACCENT))
                    .clicked()
                {
                    let keys: Option<Vec<String>> = (n != groups.len()).then(|| {
                        checked
                            .iter()
                            .zip(&groups)
                            .filter(|(c, _)| **c)
                            .flat_map(|(_, g)| g.1.clone())
                            .collect()
                    });
                    self.apply_paste(ids.clone(), source.clone(), keys);
                    *close = true;
                }
                if ui.button("キャンセル").clicked() {
                    *close = true;
                }
            });
        });
    }

    fn apply_paste(&mut self, ids: Vec<String>, source: V, keys: Option<Vec<String>>) {
        if ids.len() > 1 {
            let body = json!({"ids": ids, "edits": source, "keys": keys,
                "active": self.photo.as_ref().map(|p| p.id.clone())});
            self.batch(false, body);
            return;
        }
        let Some(src) = source.as_object().cloned() else {
            return;
        };
        self.patch("貼り付け", |e| match &keys {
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
        });
        self.toast("編集設定を貼り付けました");
    }

    // ----- batch -------------------------------------------------------------

    pub(crate) fn batch(&mut self, undo: bool, mut body: V) {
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

    pub(crate) fn on_batch(&mut self, undo: bool, result: anyhow::Result<V>) {
        self.busy = None;
        let res = match result {
            Ok(r) => r,
            Err(e) => return self.failed(&e),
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
        let active = self.photo.as_ref().map(|p| p.id.clone());
        if let Some(a) = active
            && res["edits"].is_object()
            && let Some(p) = &mut self.photo
            && p.id == a
        {
            p.edits = res["edits"].clone();
            p.saved = p.edits.clone();
            self.undo.clear();
            self.redo.clear();
            self.gesture = None;
            self.mask_sel = 0;
            self.mask_new = false;
            self.request_render(false);
        }
        self.toast(if undo {
            format!("{n} 枚を元に戻しました")
        } else {
            format!("{n} 枚に適用しました。メニューの「一括編集の取り消し」で戻せます。")
        });
    }

    pub(crate) fn offset_ui(&mut self, ui: &mut egui::Ui, ev: &mut f64, close: &mut bool) {
        let ids = self.targets();
        ui.heading("露光量をまとめて加減");
        ui.label(format!(
            "選択中の {} 枚それぞれの露光量に、同じ EV 値を加えます。",
            ids.len()
        ));
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label("補正量");
            ui.add(egui::DragValue::new(ev).range(-5.0..=5.0).speed(0.01).fixed_decimals(2));
            ui.label("EV");
        });
        ui.add(egui::Slider::new(ev, -5.0..=5.0).show_value(false));
        ui.horizontal(|ui| {
            for n in [-1., -0.5, -0.3, 0.3, 0.5, 1.] {
                if ui.button(format!("{n:+}")).clicked() {
                    *ev = n;
                }
            }
        });
        let was = self.value("exposure", 0.);
        ui.label(
            RichText::new(format!(
                "現在の写真　{was:.2} → {:.2} EV　各写真の結果は ±5 EV までです。",
                (was + *ev).clamp(-5., 5.)
            ))
            .small()
            .color(Color32::from_gray(150)),
        );
        ui.add_space(4.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(*ev != 0., egui::Button::new("適用").fill(ACCENT))
                .clicked()
            {
                self.batch(false, json!({"ids": ids, "exposureDelta": *ev}));
                *close = true;
            }
            if ui.button("キャンセル").clicked() {
                *close = true;
            }
        });
    }

    pub(crate) fn undo_batch_ui(&mut self, ui: &mut egui::Ui, close: &mut bool) {
        let Some((token, count)) = self.batch_undo.clone() else {
            *close = true;
            return;
        };
        ui.heading("一括編集を取り消す");
        ui.label(format!(
            "直前の一括編集で変更した {count} 枚を元に戻します。その後に編集した写真が含まれる場合はすべての復元を中止します。"
        ));
        ui.add_space(6.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("元に戻す").fill(ACCENT)).clicked() {
                self.batch(true, json!({"token": token}));
                *close = true;
            }
            if ui.button("キャンセル").clicked() {
                *close = true;
            }
        });
    }

    // ----- merge -------------------------------------------------------------

    pub(crate) fn merge_ui(
        &mut self,
        ui: &mut egui::Ui,
        (mode, deghost, projection): (&mut usize, &mut usize, &mut usize),
        close: &mut bool,
    ) {
        let ids = self.targets();
        ui.heading("写真を結合");
        ui.label(format!(
            "選択中の {} 枚の原本を結合し、この PC に新しい DNG を追加します。",
            ids.len()
        ));
        egui::Grid::new("merge").num_columns(2).spacing([12., 8.]).show(ui, |ui| {
            ui.label("方法");
            egui::ComboBox::from_id_salt("mm")
                .selected_text(MERGE_MODES[*mode].1)
                .show_ui(ui, |ui| {
                    for (i, (_, n)) in MERGE_MODES.iter().enumerate() {
                        ui.selectable_value(mode, i, *n);
                    }
                });
            ui.end_row();
            ui.label("ゴースト除去");
            egui::ComboBox::from_id_salt("md")
                .selected_text(DEGHOST[*deghost].1)
                .show_ui(ui, |ui| {
                    for (i, (_, n)) in DEGHOST.iter().enumerate() {
                        ui.selectable_value(deghost, i, *n);
                    }
                });
            ui.end_row();
            ui.label("パノラマ投影");
            egui::ComboBox::from_id_salt("mp")
                .selected_text(PROJECTIONS[*projection].1)
                .show_ui(ui, |ui| {
                    for (i, (_, n)) in PROJECTIONS.iter().enumerate() {
                        ui.selectable_value(projection, i, *n);
                    }
                });
            ui.end_row();
        });
        ui.add_space(6.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("結合").fill(ACCENT)).clicked() {
                let s = self.s.clone();
                let body = json!({"ids": ids, "mode": MERGE_MODES[*mode].0,
                    "deghost": DEGHOST[*deghost].0, "projection": PROJECTIONS[*projection].0});
                self.busy = Some("写真を結合しています".into());
                self.job(move || Msg::Merged(s.merge(&body)));
                *close = true;
            }
            if ui.button("キャンセル").clicked() {
                *close = true;
            }
        });
    }

    pub(crate) fn on_merged(&mut self, result: anyhow::Result<V>) {
        self.busy = None;
        match result {
            Ok(p) => {
                let id = text(&p, "id");
                let s = self.s.clone();
                self.job(move || Msg::Status(s.status()));
                self.set_source("local", "");
                if !id.is_empty() {
                    self.open(&id, true);
                }
                self.toast("結合した写真を追加しました");
            }
            Err(e) => self.failed(&e),
        }
    }

    // ----- settings files ------------------------------------------------------

    pub(crate) fn save_recipe(&mut self) {
        let Some(p) = &self.photo else { return };
        let name = format!("{}.lumen.json", text(&p.v, "name"));
        let body = json!({"app": "Lumen", "edits": p.edits});
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&name)
            .add_filter("Lumen の編集設定", &["json"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, serde_json::to_vec_pretty(&body).unwrap_or_default()) {
            Ok(()) => self.toast("編集設定を書き出しました"),
            Err(e) => self.toast(format!("書き出せませんでした: {e}")),
        }
    }

    pub(crate) fn load_recipe(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Lumen の編集設定", &["json"])
            .pick_file()
        else {
            return;
        };
        let parsed = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| serde_json::from_slice::<V>(&b).map_err(|e| e.to_string()));
        match parsed {
            Ok(v) if v["edits"].is_object() && !has_unsafe_key(&v["edits"]) => {
                let edits = v["edits"].as_object().cloned().unwrap_or_default();
                if edits.get("masks").is_some_and(|m| !m.is_array()) {
                    self.toast("設定データが無効です。");
                    return;
                }
                self.patch("設定の読み込み", |e| {
                    e.clear();
                    e.extend(edits);
                });
                self.toast("編集設定を読み込みました");
            }
            Ok(_) => self.toast("設定データが無効です。"),
            Err(e) => self.toast(format!("読み込めませんでした: {e}")),
        }
    }
}

/// Refuses keys that could only be meant to confuse other tools.
fn has_unsafe_key(v: &V) -> bool {
    match v {
        V::Object(o) => o
            .iter()
            .any(|(k, x)| matches!(k.as_str(), "__proto__" | "prototype" | "constructor") || has_unsafe_key(x)),
        V::Array(a) => a.iter().any(has_unsafe_key),
        _ => false,
    }
}
