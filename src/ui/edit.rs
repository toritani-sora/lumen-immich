//! The right-hand panel: develop controls, presets, crop, info and versions.
use super::icons;
use super::widgets::{self, Change, SliderSpec, hex};
use super::{ACCENT, Lumen, Msg, Tool, text};
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value as V, json};

const PROFILES: [(&str, &str); 22] = [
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
const BANDS: [&str; 8] = [
    "#ff4b46", "#ff9337", "#f8d939", "#76c449", "#41d4ca", "#4394ff", "#9c6eff", "#ed5abd",
];
const BAND_NAMES: [&str; 8] = ["赤", "オレンジ", "黄", "緑", "水色", "青", "紫", "マゼンタ"];
const GROUPS: [(&str, &str); 10] = [
    ("light", "ライト"),
    ("color", "カラー"),
    ("mixer", "カラーミキサー"),
    ("grading", "カラーグレーディング"),
    ("effects", "効果"),
    ("glow", "光彩"),
    ("detail", "ディテール"),
    ("optics", "レンズ"),
    ("blur", "レンズぼかし"),
    ("geometry", "ジオメトリ"),
];

fn colors(list: &str) -> Vec<Color32> {
    list.split(',').map(hex).collect()
}

/// Keys each group's reset button clears (besides its sliders).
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

impl Lumen {
    pub(crate) fn value(&self, key: &str, def: f64) -> f64 {
        self.photo
            .as_ref()
            .and_then(|p| p.edits[key].as_f64())
            .unwrap_or(def)
    }
    pub(crate) fn flag(&self, key: &str) -> bool {
        self.photo.as_ref().is_some_and(|p| p.edits[key] == true)
    }

    fn set(&mut self, key: &str, v: f64, step: f64, def: f64, ch: &Change) {
        let Some(p) = &mut self.photo else { return };
        if !p.edits.is_object() {
            p.edits = json!({});
        }
        let e = p.edits.as_object_mut().unwrap();
        if ch.done && v == def && ch.started && !ch.moving {
            // A reset leaves the renderer's own default (e.g. RAW white balance).
            e.remove(key);
            if key == "temp" || key == "tempKelvin" {
                e.remove("temp");
                e.remove("tempKelvin");
            }
        } else {
            e.insert(
                key.into(),
                if step >= 1. {
                    json!(v.round() as i64)
                } else {
                    json!((v / step).round() * step)
                },
            );
        }
    }

    /// One develop slider bound to an edit key.
    #[allow(clippy::too_many_arguments)]
    fn control(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        name: &str,
        min: f64,
        max: f64,
        step: f64,
        def: f64,
        gradient: &[Color32],
    ) {
        let mut v = self.value(key, def);
        let before = v;
        let spec = SliderSpec {
            name,
            min,
            max,
            step,
            def,
            gradient,
        };
        let ch = widgets::slider(ui, &spec, &mut v);
        if ch.started {
            self.begin();
        }
        if v != before || (ch.done && ch.started && v == def) {
            self.set(key, v, step, def, &ch);
        }
        if ch.moving {
            self.request_render(true);
        }
        if ch.done {
            self.commit(name);
        }
    }
    fn plain(&mut self, ui: &mut egui::Ui, key: &str, name: &str) {
        self.control(ui, key, name, -100., 100., 1., 0., &[]);
    }
    fn positive(&mut self, ui: &mut egui::Ui, key: &str, name: &str, def: f64) {
        self.control(ui, key, name, 0., 100., 1., def, &[]);
    }

    fn check(&mut self, ui: &mut egui::Ui, key: &str, label: &str) {
        let mut on = self.flag(key);
        if ui.checkbox(&mut on, label).changed() {
            let k = key.to_owned();
            self.patch(label, |e| {
                e.insert(k, json!(on));
            });
        }
    }

    fn choice(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        list: &[(&str, &str)],
        def: &str,
        name: &str,
    ) {
        let current = self
            .photo
            .as_ref()
            .and_then(|p| p.edits[key].as_str().map(str::to_owned))
            .unwrap_or_else(|| def.to_owned());
        let label = list
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, n)| *n)
            .unwrap_or(def);
        let mut picked = None;
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (v, n) in list {
                    if ui.selectable_label(current == *v, *n).clicked() {
                        picked = Some(v.to_string());
                    }
                }
            });
        if let Some(v) = picked {
            let k = key.to_owned();
            let bw_off = key == "profile";
            self.patch(name, |e| {
                e.insert(k, json!(v));
                if bw_off {
                    e.insert("bw".into(), json!(false));
                }
            });
        }
    }

    pub(crate) fn editor_panel(&mut self, ui: &mut egui::Ui) {
        let title = match self.tool {
            Tool::Edit => "編集",
            Tool::Presets => "プリセット",
            Tool::Crop => "切り抜きと回転",
            Tool::Heal => "削除",
            Tool::Mask => "マスク",
            Tool::Info => "情報",
            Tool::History => "バージョン",
        };
        ui.label(RichText::new(title).heading());
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 6.);
                match self.tool {
                    Tool::Edit => self.edit_tool(ui),
                    Tool::Presets => self.presets_tool(ui),
                    Tool::Crop => self.crop_tool(ui),
                    Tool::Heal => self.heal_tool(ui),
                    Tool::Mask => self.mask_tool(ui),
                    Tool::Info => self.info_tool(ui),
                    Tool::History => self.history_tool(ui),
                }
                ui.add_space(24.);
            });
    }

    fn group(
        &mut self,
        ui: &mut egui::Ui,
        id: &'static str,
        title: &str,
        body: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let open = self.sections.contains(id);
        let header = ui.horizontal(|ui| {
            let arrow = if open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            let r = ui.add(
                egui::Button::new(
                    RichText::new(format!("{arrow}  {title}"))
                        .strong()
                        .color(Color32::from_gray(235)),
                )
                .frame(false),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(icons::ROTATE_CCW).color(Color32::from_gray(150)),
                        )
                        .frame(false),
                    )
                    .on_hover_text(format!("{title}を初期化"))
                    .clicked()
                {
                    let keys = group_keys(id);
                    self.patch("パネルのリセット", |e| {
                        for k in keys {
                            e.remove(&k);
                        }
                    });
                }
            });
            r.clicked()
        });
        if header.inner {
            if open {
                self.sections.remove(id);
            } else {
                if self.prefs.solo {
                    self.sections.clear();
                }
                self.sections.insert(id);
            }
        }
        if open {
            ui.indent(id, |ui| body(self, ui));
            ui.add_space(4.);
        }
        ui.separator();
    }

    fn edit_tool(&mut self, ui: &mut egui::Ui) {
        if self.prefs.hist {
            self.hist_panel(ui);
        }
        if let Some(p) = &self.photo {
            let e = &p.v["exif"];
            let mut parts = Vec::new();
            if let Some(iso) = e["iso"].as_f64() {
                parts.push(format!("ISO {iso}"));
            }
            if let Some(f) = e["focal_mm"].as_f64().or_else(|| e["focalLength"].as_f64()) {
                parts.push(format!("{} mm", f.round()));
            }
            if let Some(a) = e["aperture"].as_f64().or_else(|| e["fNumber"].as_f64()) {
                parts.push(format!("ƒ/{:.1}", a));
            }
            if let Some(s) = e["shutter"].as_str().or_else(|| e["exposureTime"].as_str()) {
                parts.push(s.to_owned());
            }
            if !parts.is_empty() {
                ui.label(
                    RichText::new(parts.join("   "))
                        .small()
                        .color(Color32::from_gray(160)),
                );
            }
        }
        let engine = match lumen_engine::gpu_name() {
            Some(gpu) => format!("ライブ現像: GPU（{gpu}）"),
            None => "ライブ現像: CPU".to_owned(),
        };
        ui.label(RichText::new(engine).small().color(Color32::from_gray(130)));
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("{} 自動補正", icons::WAND_SPARKLES))
                .clicked()
                && let Some(p) = &self.photo
            {
                let (s, v, id) = (self.s.clone(), p.v.clone(), p.id.clone());
                self.busy = Some("自動補正中".into());
                self.job(move || Msg::Apply {
                    id,
                    name: "自動補正",
                    replace: false,
                    result: s.original(&v).and_then(|path| lumen_engine::auto(&path)),
                });
            }
            let bw = self.flag("bw");
            if ui
                .selectable_label(bw, "白黒")
                .on_hover_text("白黒（V）")
                .clicked()
            {
                self.patch("白黒", |e| {
                    e.insert("bw".into(), json!(!bw));
                });
            }
            let ai = self.value("ai", 0.) > 0.;
            if ui
                .selectable_label(ai, "AI ノイズ除去")
                .on_hover_text("原寸で処理します。初回は時間がかかります。")
                .clicked()
            {
                if self.status["ai"]["available"] == false {
                    let err = text(&self.status["ai"], "error");
                    self.toast(if err.is_empty() {
                        "AI ノイズ除去は使用できません".into()
                    } else {
                        err
                    });
                } else {
                    self.patch("AI ノイズ除去", |e| {
                        e.insert("ai".into(), json!(if ai { 0 } else { 50 }));
                    });
                    self.sections.insert("detail");
                }
            }
            ui.menu_button(icons::MENU, |ui| {
                if ui.button("編集設定をコピー（Ctrl+Shift+C）").clicked() {
                    self.copy_settings();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        self.clipboard.is_some(),
                        egui::Button::new("編集設定を貼り付け（Ctrl+Shift+V）"),
                    )
                    .clicked()
                {
                    self.paste_settings();
                    ui.close();
                }
            });
            if ui
                .button(icons::ROTATE_CCW)
                .on_hover_text("すべての編集を初期化")
                .clicked()
            {
                self.patch("リセット", |e| e.clear());
            }
        });
        ui.horizontal(|ui| {
            ui.label("プロファイル");
            self.choice(ui, "profile", &PROFILES, "color", "プロファイル");
        });
        let profile = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["profile"].as_str().map(str::to_owned))
            .unwrap_or_default();
        if !profile.is_empty() && profile != "color" {
            self.control(ui, "profileAmount", "適用量", 0., 200., 1., 100., &[]);
        }
        ui.separator();
        for (id, title) in GROUPS {
            let title = if id == "mixer" && self.flag("bw") {
                "白黒ミックス"
            } else {
                title
            };
            match id {
                "light" => self.group(ui, id, title, |me, ui| me.light(ui)),
                "color" => self.group(ui, id, title, |me, ui| me.color(ui)),
                "mixer" => self.group(ui, id, title, |me, ui| me.mixer(ui)),
                "grading" => self.group(ui, id, title, |me, ui| me.grading(ui)),
                "effects" => self.group(ui, id, title, |me, ui| {
                    me.plain(ui, "texture", "テクスチャ");
                    me.plain(ui, "clarity", "明瞭度");
                    me.plain(ui, "dehaze", "かすみの除去");
                    me.plain(ui, "vignette", "周辺光量補正");
                    me.positive(ui, "vignetteMidpoint", "中心点", 50.);
                    me.positive(ui, "vignetteFeather", "ぼかし", 50.);
                    me.plain(ui, "vignetteRoundness", "丸み");
                    me.positive(ui, "grain", "粒子", 0.);
                    me.positive(ui, "grainSize", "サイズ", 25.);
                    me.positive(ui, "grainRoughness", "粗さ", 50.);
                }),
                "glow" => self.group(ui, id, title, |me, ui| {
                    me.choice(
                        ui,
                        "glowStyle",
                        &[
                            ("bloom", "ブルーム"),
                            ("halation", "ハレーション"),
                            ("diffuse", "拡散"),
                        ],
                        "bloom",
                        "スタイル",
                    );
                    me.positive(ui, "glow", "適用量", 0.);
                    me.control(ui, "radius", "半径", 1., 100., 1., 35., &[]);
                }),
                "detail" => self.group(ui, id, title, |me, ui| {
                    let ai = &me.status["ai"];
                    ui.label(
                        RichText::new(format!(
                            "AI ノイズ除去　{} · {}",
                            text(ai, "model"),
                            ai["device"].as_str().unwrap_or("使用不可")
                        ))
                        .small()
                        .color(Color32::from_gray(160)),
                    );
                    me.positive(ui, "ai", "AI ノイズ除去", 0.);
                    me.control(ui, "sharpen", "シャープ", 0., 150., 1., 0., &[]);
                    me.control(ui, "sharpenRadius", "半径", 0.5, 3., 0.1, 1., &[]);
                    me.positive(ui, "sharpenDetail", "ディテール", 25.);
                    me.positive(ui, "sharpenMasking", "マスク", 0.);
                    me.positive(ui, "noise", "輝度ノイズ軽減", 0.);
                    me.positive(ui, "colorNoise", "カラーノイズ軽減", 0.);
                }),
                "optics" => self.group(ui, id, title, |me, ui| {
                    me.check(ui, "removeCA", "色収差を除去");
                    me.check(ui, "lensProfile", "レンズ補正を使用");
                    let has = me
                        .photo
                        .as_ref()
                        .is_some_and(|p| p.v["hasLensProfile"] == true);
                    ui.label(
                        RichText::new(if has {
                            "対応プロファイルあり"
                        } else {
                            "Lensfun に一致するレンズ情報がある場合に適用します。"
                        })
                        .small()
                        .color(Color32::from_gray(150)),
                    );
                    me.plain(ui, "distortion", "ゆがみ");
                    me.plain(ui, "vignetting", "周辺減光");
                    me.plain(ui, "caRed", "赤の色収差");
                    me.plain(ui, "caBlue", "青の色収差");
                }),
                "blur" => self.group(ui, id, title, |me, ui| {
                    me.positive(ui, "blur", "AI 深度ぼかし", 0.);
                    me.positive(ui, "focus", "焦点距離（遠 → 近）", 65.);
                    ui.separator();
                    me.positive(ui, "lensBlur", "光学ぼかし", 0.);
                    me.positive(ui, "bokeh", "玉ボケの強さ", 0.);
                    me.positive(ui, "blurTransition", "遷移", 50.);
                    me.choice(
                        ui,
                        "focusShape",
                        &[
                            ("auto", "自動"),
                            ("round", "円形"),
                            ("wide", "横長"),
                            ("tall", "縦長"),
                        ],
                        "auto",
                        "焦点の形",
                    );
                }),
                _ => self.group(ui, id, title, |me, ui| {
                    me.plain(ui, "vertical", "垂直");
                    me.plain(ui, "horizontal", "水平");
                    me.plain(ui, "aspect", "縦横比");
                    me.control(ui, "scale", "拡大・縮小", 50., 150., 1., 100., &[]);
                    me.plain(ui, "offsetX", "X オフセット");
                    me.plain(ui, "offsetY", "Y オフセット");
                }),
            }
        }
    }

    fn light(&mut self, ui: &mut egui::Ui) {
        self.control(ui, "exposure", "露光量", -5., 5., 0.01, 0., &[]);
        for (k, n) in [
            ("contrast", "コントラスト"),
            ("highlights", "ハイライト"),
            ("shadows", "シャドウ"),
            ("whites", "白レベル"),
            ("blacks", "黒レベル"),
        ] {
            self.plain(ui, k, n);
        }
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label("カーブ");
            for (key, name, c) in [
                ("curve", "RGB", "#dddddd"),
                ("redCurve", "レッド", "#ef5555"),
                ("greenCurve", "グリーン", "#59bb68"),
                ("blueCurve", "ブルー", "#4f8ef6"),
            ] {
                let on = self.curve_channel == key;
                if ui
                    .add(egui::Button::selectable(
                        on,
                        RichText::new("●").color(hex(c)),
                    ))
                    .on_hover_text(name)
                    .clicked()
                {
                    self.curve_channel = key;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(icons::ROTATE_CCW)
                    .on_hover_text("カーブを初期化")
                    .clicked()
                {
                    let k = self.curve_channel;
                    self.patch("カーブの初期化", |e| {
                        e.remove(k);
                    });
                }
            });
        });
        let key = self.curve_channel;
        let mut points: Vec<[f64; 2]> = self
            .photo
            .as_ref()
            .and_then(|p| p.edits[key].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?]))
            .collect();
        let before = points.clone();
        let color = match key {
            "redCurve" => hex("#ff5555"),
            "greenCurve" => hex("#69dc71"),
            "blueCurve" => hex("#509aff"),
            _ => Color32::from_gray(235),
        };
        let ch = widgets::curve(ui, &mut points, color);
        ui.label(
            RichText::new("クリックで追加・右クリックで削除・ドラッグで移動")
                .small()
                .color(Color32::from_gray(140)),
        );
        if ch.started {
            self.begin();
        }
        if points != before
            && let Some(p) = &mut self.photo
            && let Some(e) = p.edits.as_object_mut()
        {
            e.insert(key.into(), json!(points));
        }
        if ch.moving {
            self.request_render(true);
        }
        if ch.done {
            self.commit("カーブ");
        }
    }

    fn color(&mut self, ui: &mut egui::Ui) {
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
        let list = [
            ("as", "撮影時"),
            ("manual", "カスタム"),
            ("auto", "自動"),
            ("day", "昼光"),
            ("cloud", "曇天"),
            ("shadow", "日陰"),
            ("tungsten", "白熱灯"),
            ("fluor", "蛍光灯"),
        ];
        let p = self.photo.as_ref().map(|p| p.v.clone()).unwrap_or_default();
        let use_kelvin = kelvin != 0.
            || (p["raw"] == true
                && p["wb"]["scale"] == "kelvin"
                && self.value("ai", 0.) <= 0.
                && temp == 0.);
        ui.horizontal(|ui| {
            ui.label("ホワイトバランス");
            let mut picked = None;
            egui::ComboBox::from_id_salt("wb")
                .width(ui.available_width())
                .selected_text(
                    list.iter()
                        .find(|(v, _)| *v == wb)
                        .map(|x| x.1)
                        .unwrap_or(""),
                )
                .show_ui(ui, |ui| {
                    for (v, n) in list {
                        if ui.selectable_label(wb == v, n).clicked() {
                            picked = Some(v);
                        }
                    }
                });
            if let Some(v) = picked {
                self.white_balance(v, use_kelvin);
            }
        });
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.picker, format!("{} スポイト", icons::PIPETTE))
                .on_hover_text("写真をクリックして、その場所を無彩色にします（Esc で中止）")
                .clicked()
            {
                self.picker = !self.picker;
                self.refresh_overlay();
            }
        });
        let warm = colors("#4889ff,#b1bdc1,#f4cc48");
        if use_kelvin {
            let shot = p["wb"]["temp"].as_f64().unwrap_or(6500.).round();
            self.control(
                ui,
                "tempKelvin",
                "色温度 (K)",
                2000.,
                15000.,
                10.,
                shot,
                &warm,
            );
        } else {
            self.control(ui, "temp", "色温度", -100., 100., 1., 0., &warm);
        }
        self.control(
            ui,
            "tint",
            "色かぶり補正",
            -100.,
            100.,
            1.,
            0.,
            &colors("#5abc54,#aaabb4,#ed64df"),
        );
        self.control(
            ui,
            "vibrance",
            "自然な彩度",
            -100.,
            100.,
            1.,
            0.,
            &colors("#777,#a6aaa9,#f2959d,#f3e48c,#90dee9"),
        );
        self.control(
            ui,
            "saturation",
            "彩度",
            -100.,
            100.,
            1.,
            0.,
            &colors("#777,#aaa,#d77f86,#d6bd78,#72b37f,#5495ed"),
        );
    }

    fn white_balance(&mut self, v: &str, use_kelvin: bool) {
        let kelvin: f64 = match v {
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
                    .unwrap_or(6500.);
                let k0 = self.value("tempKelvin", shot);
                let t0 = self.value("temp", 0.);
                self.patch("ホワイトバランス", |e| {
                    if use_kelvin {
                        e.insert(
                            "tempKelvin".into(),
                            json!(((k0 + t * 38.).clamp(2000., 15000.)).round()),
                        );
                    } else {
                        e.insert("temp".into(), json!((t0 + t).clamp(-100., 100.)));
                    }
                    e.insert("tint".into(), json!(q));
                });
            }
            _ => self.patch("ホワイトバランス", |e| {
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

    fn mixer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, c) in BANDS.iter().enumerate() {
                let on = self.color_band == i;
                let (rect, res) =
                    ui.allocate_exact_size(egui::vec2(24., 24.), egui::Sense::click());
                ui.painter()
                    .circle_filled(rect.center(), if on { 10. } else { 8. }, hex(c));
                if on {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.5,
                        egui::Stroke::new(2., Color32::WHITE),
                    );
                }
                if res.on_hover_text(BAND_NAMES[i]).clicked() {
                    self.color_band = i;
                }
            }
        });
        let n = self.color_band;
        let c = |i: usize| hex(BANDS[i % 8]);
        if self.flag("bw") {
            self.plain(ui, &format!("bw{n}"), "輝度");
        } else {
            self.control(
                ui,
                &format!("hue{n}"),
                "色相",
                -100.,
                100.,
                1.,
                0.,
                &[c(n + 7), c(n), c(n + 1)],
            );
            self.control(
                ui,
                &format!("sat{n}"),
                "彩度",
                -100.,
                100.,
                1.,
                0.,
                &[hex("#888"), c(n)],
            );
            self.control(
                ui,
                &format!("lum{n}"),
                "輝度",
                -100.,
                100.,
                1.,
                0.,
                &[hex("#383838"), c(n), Color32::WHITE],
            );
        }
    }

    fn grading(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (i, n) in ["シャドウ", "中間調", "ハイライト", "全体"]
                .iter()
                .enumerate()
            {
                if ui.selectable_label(self.grade_range == i, *n).clicked() {
                    self.grade_range = i;
                }
            }
        });
        let n = self.grade_range;
        let (hk, sk) = (format!("gradeHue{n}"), format!("gradeSat{n}"));
        let (mut h, mut s) = (self.value(&hk, 0.), self.value(&sk, 0.));
        let ch = widgets::wheel(ui, &mut h, &mut s);
        if ch.started {
            self.begin();
        }
        if (ch.moving || ch.done)
            && let Some(p) = &mut self.photo
            && let Some(e) = p.edits.as_object_mut()
        {
            if h == 0. && s == 0. {
                e.remove(&hk);
                e.remove(&sk);
            } else {
                e.insert(hk.clone(), json!(h));
                e.insert(sk.clone(), json!(s));
            }
        }
        if ch.moving {
            self.request_render(true);
        }
        if ch.done {
            self.commit("カラーグレーディング");
        }
        self.control(
            ui,
            &hk,
            "色相",
            0.,
            360.,
            1.,
            0.,
            &colors("#f54,#ff3,#5d5,#5dd,#45f,#e3d,#f54"),
        );
        self.positive(ui, &sk, "彩度", 0.);
        self.plain(ui, &format!("gradeLum{n}"), "輝度");
        self.positive(ui, "blending", "ブレンド", 50.);
        self.plain(ui, "balance", "バランス");
    }

    fn presets_tool(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("ユーザープリセット").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(format!("{} 作成", icons::PLUS))
                    .on_hover_text("現在の設定をプリセットとして保存")
                    .clicked()
                {
                    self.dialog = Some(super::dialogs::Dialog::Name {
                        title: "プリセットの作成".into(),
                        value: String::new(),
                        kind: super::dialogs::NameKind::Preset,
                    });
                }
            });
        });
        let presets = self.presets.clone();
        if presets.is_empty() {
            ui.label(
                RichText::new("＋ で現在の編集設定を保存できます。")
                    .small()
                    .color(Color32::from_gray(150)),
            );
        }
        for p in &presets {
            let name = text(p, "name");
            ui.horizontal(|ui| {
                if ui
                    .add_sized([ui.available_width() - 34., 24.], egui::Button::new(&name))
                    .clicked()
                {
                    let edits = p["edits"].clone();
                    self.patch("プリセット", |e| {
                        if let Some(o) = edits.as_object() {
                            for (k, v) in o {
                                e.insert(k.clone(), v.clone());
                            }
                        }
                    });
                }
                if ui
                    .small_button(icons::TRASH_2)
                    .on_hover_text("削除")
                    .clicked()
                {
                    let s = self.s.clone();
                    let name = name.clone();
                    self.job(move || {
                        Msg::Presets(s.presets(Some(&json!({"name":name,"delete":true}))))
                    });
                }
            });
        }
        ui.separator();
        ui.label(RichText::new("プロファイル").strong());
        let current = self
            .photo
            .as_ref()
            .and_then(|p| p.edits["profile"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "color".into());
        egui::Grid::new("profiles")
            .num_columns(2)
            .spacing([6., 6.])
            .show(ui, |ui| {
                let w = (ui.available_width() - 6.) / 2.;
                for (i, (v, n)) in PROFILES.iter().enumerate() {
                    let on = current == *v;
                    let b = egui::Button::selectable(on, *n).min_size(egui::vec2(w, 26.));
                    if ui.add(b).clicked() {
                        let v = v.to_string();
                        self.patch("プロファイル", |e| {
                            e.insert("profile".into(), json!(v));
                            e.insert("bw".into(), json!(false));
                        });
                    }
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn crop_tool(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("切り抜きと回転").strong());
        ui.horizontal(|ui| {
            let turn = self.value("turn", 0.) as i64;
            if ui
                .button(format!("{} 左に回転", icons::ROTATE_CCW))
                .clicked()
            {
                self.crop_draft = None;
                self.patch("回転", |e| {
                    e.insert("turn".into(), json!((turn + 3) % 4));
                    e.remove("crop");
                });
            }
            if ui
                .button(format!("{} 右に回転", icons::ROTATE_CW))
                .clicked()
            {
                self.crop_draft = None;
                self.patch("回転", |e| {
                    e.insert("turn".into(), json!((turn + 1) % 4));
                    e.remove("crop");
                });
            }
        });
        ui.horizontal(|ui| {
            for (k, n) in [
                ("flipX", format!("{} 左右反転", icons::FLIP_HORIZONTAL)),
                ("flipY", format!("{} 上下反転", icons::FLIP_VERTICAL)),
            ] {
                let on = self.flag(k);
                if ui.selectable_label(on, n).clicked() {
                    self.patch("反転", |e| {
                        e.insert(k.into(), json!(!on));
                    });
                }
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("縦横比");
            let ratios: [(f32, &str); 9] = [
                (0., "自由形式"),
                (-1., "元の比率"),
                (1., "1 × 1"),
                (1.5, "3 × 2"),
                (4. / 3., "4 × 3"),
                (16. / 9., "16 × 9"),
                (0.8, "4 × 5"),
                (2. / 3., "2 × 3"),
                (9. / 16., "9 × 16"),
            ];
            let label = ratios
                .iter()
                .find(|(r, _)| (*r - self.crop_ratio).abs() < 1e-3)
                .map(|x| x.1)
                .unwrap_or("自由形式");
            egui::ComboBox::from_id_salt("ratio")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (r, n) in ratios {
                        if ui
                            .selectable_label((r - self.crop_ratio).abs() < 1e-3, n)
                            .clicked()
                        {
                            self.crop_ratio = r;
                            if r != 0. {
                                // Centre the largest box of that ratio, like the browser version.
                                let (w, h) =
                                    (self.preview_size[0] as f32, self.preview_size[1] as f32);
                                let ratio = if r < 0. { 1. } else { r * h / w.max(1.) };
                                self.crop_draft = Some(if ratio > 1. {
                                    [0., 0.5 - 0.5 / ratio, 1., 0.5 + 0.5 / ratio]
                                } else {
                                    [0.5 - 0.5 * ratio, 0., 0.5 + 0.5 * ratio, 1.]
                                });
                            }
                        }
                    }
                });
        });
        self.control(ui, "angle", "角度", -45., 45., 0.1, 0., &[]);
        ui.label(
            RichText::new("写真をドラッグして範囲を指定します。範囲の内側をドラッグすると移動、角をドラッグすると大きさを変えます。")
                .small()
                .color(Color32::from_gray(150)),
        );
        ui.add_space(6.);
        ui.horizontal(|ui| {
            if ui.button("リセット").clicked() {
                self.crop_draft = None;
                self.crop_ratio = 0.;
                self.patch("切り抜きリセット", |e| {
                    for k in ["crop", "angle", "turn", "flipX", "flipY"] {
                        e.remove(k);
                    }
                });
            }
            if ui.button("範囲を解除").clicked() {
                self.crop_draft = Some([0., 0., 1., 1.]);
                self.crop_ratio = 0.;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(format!("{} 完了", icons::CHECK)).fill(ACCENT))
                    .on_hover_text("切り抜きを適用（Enter）")
                    .clicked()
                {
                    self.apply_crop();
                }
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !ui.ctx().egui_wants_keyboard_input() {
            self.apply_crop();
        }
    }

    pub(crate) fn apply_crop(&mut self) {
        if let Some(c) = self.crop_draft.take() {
            let full = c == [0., 0., 1., 1.];
            self.patch("切り抜き", |e| {
                if full {
                    e.remove("crop");
                } else {
                    e.insert(
                        "crop".into(),
                        json!(c.map(|v| (v as f64 * 10000.).round() / 10000.)),
                    );
                }
            });
        }
        self.set_tool(Tool::Edit);
    }

    fn info_tool(&mut self, ui: &mut egui::Ui) {
        let Some(p) = &self.photo else { return };
        let v = p.v.clone();
        let pid = p.id.clone();
        let e = &v["exif"];
        let source = match text(&v, "source").as_str() {
            "cloud" => "Immich",
            "local" => "ローカル",
            _ => "サンプル",
        };
        let rows = [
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
            (
                "カメラ",
                e["camera"]
                    .as_str()
                    .or(e["model"].as_str())
                    .unwrap_or("")
                    .to_owned(),
            ),
            (
                "レンズ",
                e["lens"]
                    .as_str()
                    .or(e["lensModel"].as_str())
                    .unwrap_or("")
                    .to_owned(),
            ),
            ("保存先", source.to_owned()),
        ];
        egui::Grid::new("info")
            .num_columns(2)
            .spacing([12., 6.])
            .show(ui, |ui| {
                for (k, val) in rows {
                    if val.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(k).color(Color32::from_gray(150)));
                    ui.label(val);
                    ui.end_row();
                }
            });
        ui.separator();
        let marks = v["marks"].clone();
        for (key, label, fallback, multiline) in [
            (
                "title",
                "タイトル",
                e["title"].as_str().unwrap_or(""),
                false,
            ),
            (
                "caption",
                "説明",
                e["caption"]
                    .as_str()
                    .or(e["description"].as_str())
                    .unwrap_or(""),
                true,
            ),
            ("tags", "キーワード", "", false),
        ] {
            ui.label(label);
            let id = egui::Id::unique(("meta", key, pid.clone()));
            let mut value: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_else(|| {
                marks[key].as_str().map(str::to_owned).unwrap_or_else(|| {
                    if key == "tags" {
                        e["keywords"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(V::as_str)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default()
                    } else {
                        fallback.to_owned()
                    }
                })
            });
            let edit = if multiline {
                egui::TextEdit::multiline(&mut value).desired_rows(3)
            } else {
                egui::TextEdit::singleline(&mut value)
            };
            let r = ui.add(edit.desired_width(f32::INFINITY));
            ui.ctx().data_mut(|d| d.insert_temp(id, value.clone()));
            if r.lost_focus() && marks[key].as_str().unwrap_or(fallback) != value {
                self.mark(key, Some(json!(value)));
            }
        }
        ui.add_space(4.);
        ui.label("カラーラベル");
        ui.horizontal(|ui| {
            let current = marks["label"].as_i64();
            for (i, c) in ["#e66061", "#eac146", "#4eb752", "#5083d5", "#b479d2"]
                .iter()
                .enumerate()
            {
                let (rect, res) =
                    ui.allocate_exact_size(egui::vec2(24., 24.), egui::Sense::click());
                ui.painter().circle_filled(rect.center(), 9., hex(c));
                if current == Some(i as i64) {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.,
                        egui::Stroke::new(2., Color32::WHITE),
                    );
                }
                if res.clicked() {
                    self.mark("label", (current != Some(i as i64)).then(|| json!(i)));
                }
            }
        });
        ui.label(
            RichText::new("評価、フラグ、ラベル、説明はこの PC に保存します。")
                .small()
                .color(Color32::from_gray(150)),
        );
    }

    fn history_tool(&mut self, ui: &mut egui::Ui) {
        let Some(p) = &self.photo else { return };
        let versions = p.v["versions"].as_array().cloned().unwrap_or_default();
        let cloud = p.v["source"] == "cloud";
        ui.horizontal(|ui| {
            ui.label(RichText::new("バージョン").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(format!("{} 作成", icons::PLUS))
                    .on_hover_text("現在の設定をバージョンとして保存")
                    .clicked()
                {
                    self.dialog = Some(super::dialogs::Dialog::Name {
                        title: "バージョンの作成".into(),
                        value: format!("バージョン {}", versions.len() + 1),
                        kind: super::dialogs::NameKind::Version,
                    });
                }
            });
        });
        let mut restore = None;
        let mut remove = None;
        for (i, v) in versions.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [ui.available_width() - 34., 24.],
                        egui::Button::new(text(v, "name")),
                    )
                    .on_hover_text(text(v, "date"))
                    .clicked()
                {
                    restore = Some(v["edits"].clone());
                }
                if ui
                    .small_button(icons::TRASH_2)
                    .on_hover_text("削除")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(edits) = restore {
            self.patch("バージョン復元", |e| {
                e.clear();
                if let Some(o) = edits.as_object() {
                    e.extend(o.clone());
                }
            });
        }
        if let Some(i) = remove {
            self.set_versions(|v| {
                v.remove(i);
            });
        }
        if cloud {
            ui.separator();
            if ui
                .button(format!("{} Immich に設定を保存", icons::CLOUD))
                .clicked()
            {
                self.sync_cloud(true);
            }
            if ui
                .button(format!("{} Immich から設定を復元", icons::CLOUD))
                .clicked()
            {
                self.sync_cloud(false);
            }
        }
        ui.separator();
        ui.label(RichText::new("編集履歴").strong());
        ui.label(
            RichText::new("この写真を開いてからの変更")
                .small()
                .color(Color32::from_gray(150)),
        );
        let names: Vec<String> = self.undo.iter().rev().map(|(n, _)| n.clone()).collect();
        let mut rewind = None;
        for (i, n) in names.iter().enumerate() {
            if ui.button(format!("{n} の前")).clicked() {
                rewind = Some(i);
            }
        }
        if let Some(i) = rewind {
            for _ in 0..=i {
                self.undo(false);
            }
        }
    }

    pub(crate) fn set_versions(&mut self, f: impl FnOnce(&mut Vec<V>)) {
        let Some(p) = &mut self.photo else { return };
        let mut list = p.v["versions"].as_array().cloned().unwrap_or_default();
        f(&mut list);
        p.v["versions"] = json!(list);
        let (s, id) = (self.s.clone(), p.id.clone());
        self.job(move || Msg::Saved {
            result: s.save(&id, &json!({"versions":list})),
            id,
        });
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
                        .and_then(|p| s.sync(&p, &json!({"direction":"push"})))
                        .map(|_| "Immich に設定を保存しました".into()),
                )
            });
        } else {
            self.job(move || Msg::Apply {
                result: s
                    .photo(&id)
                    .and_then(|p| s.sync(&p, &json!({"direction":"pull"})))
                    .map(|v| v["edits"].clone()),
                id,
                name: "Immich から復元",
                replace: true,
            });
        }
    }
}
