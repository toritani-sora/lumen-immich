//! Export, Immich connection and naming dialogs.
use super::{ACCENT, Lumen, Msg, text};
use crate::photo::Export;
use eframe::egui::{self, Color32, RichText};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameKind {
    Preset,
    Version,
}

#[derive(Clone)]
pub(crate) struct ExportOptions {
    pub format: &'static str,
    pub edge: u32,
    pub custom: u32,
    pub quality: u8,
    pub metadata: bool,
    pub limit: bool,
    pub max_kb: u32,
    pub ratio: &'static str,
    pub padding: f32,
    pub color: Color32,
    pub upload: bool,
    pub album: String,
}

pub(crate) enum Dialog {
    Connect {
        url: String,
        key: String,
        remember: bool,
        error: String,
    },
    Export(Box<ExportOptions>),
    Help,
    Offset {
        ev: f64,
    },
    UndoBatch,
    Merge {
        mode: usize,
        deghost: usize,
        projection: usize,
    },
    PasteOptions {
        checked: Vec<bool>,
    },
    Prefs {
        cache: String,
    },
    Name {
        title: String,
        value: String,
        kind: NameKind,
    },
}

const FORMATS: [(&str, &str); 6] = [
    ("jpg", "JPEG"),
    ("tif", "TIFF 16 bit"),
    ("tif32", "TIFF 32 bit 浮動小数点"),
    ("png", "PNG 16 bit"),
    ("webp", "WebP"),
    ("original", "オリジナル（未編集）"),
];
const RATIOS: [(&str, &str); 9] = [
    ("off", "余白なし"),
    ("original", "元の比率"),
    ("1:1", "1:1"),
    ("4:5", "4:5"),
    ("5:4", "5:4"),
    ("2:3", "2:3"),
    ("3:2", "3:2"),
    ("9:16", "9:16"),
    ("16:9", "16:9"),
];
const PRESETS: [(&str, u32, &str, u32, u8); 7] = [
    ("フルサイズ JPEG", 0, "off", 0, 94),
    ("正方形　1080 × 1080", 1080, "1:1", 0, 94),
    ("縦長投稿　1080 × 1350", 1350, "4:5", 0, 94),
    ("ストーリー　1080 × 1920", 1920, "9:16", 0, 94),
    ("横長　1920 × 1080", 1920, "16:9", 0, 94),
    ("メール用　1,024 KB 以内", 2048, "off", 1024, 90),
    ("フルサイズ TIFF 16 bit", 0, "off", 0, 94),
];

impl Lumen {
    pub(crate) fn open_connect(&mut self) {
        self.dialog = Some(Dialog::Connect {
            url: text(&self.status, "url"),
            key: String::new(),
            remember: true,
            error: String::new(),
        });
    }

    pub(crate) fn open_export(&mut self) {
        if self.photo.is_none() {
            self.toast("書き出す写真を選んでください。");
            return;
        }
        self.dialog = Some(Dialog::Export(Box::new(ExportOptions {
            format: "jpg",
            edge: 0,
            custom: 1200,
            quality: 94,
            metadata: false,
            limit: false,
            max_kb: 1024,
            ratio: "off",
            padding: 4.,
            color: Color32::WHITE,
            upload: false,
            album: self.album.clone(),
        })));
    }

    fn export_ids(&self) -> Vec<String> {
        let current = self.photo.as_ref().map(|p| p.id.clone());
        if self.selected.len() > 1 {
            // Keep the library order.
            self.items
                .iter()
                .map(|v| text(v, "id"))
                .filter(|id| self.selected.contains(id))
                .collect()
        } else {
            current.into_iter().collect()
        }
    }

    /// False when the user cancelled the file dialog.
    fn run_export(&mut self, o: &ExportOptions) -> bool {
        self.flush_save();
        let ids = self.export_ids();
        if ids.is_empty() || ids.len() > 80 {
            self.toast("書き出しは 1 〜 80 枚です。");
            return false;
        }
        let multiple = ids.len() > 1;
        let edge = if o.edge == u32::MAX { o.custom } else { o.edge };
        let mut data = json!({
            "ids": ids, "format": o.format, "upload": o.upload, "album": o.album,
            "quality": o.quality, "edge": edge,
            "metadata": o.format == "jpg" && o.metadata,
            "maxKB": if o.format == "jpg" && o.limit { o.max_kb } else { 0 },
        });
        if o.ratio != "off" && o.format != "original" {
            data["frame"] = json!({
                "ratio": o.ratio,
                "color": format!("#{:02x}{:02x}{:02x}", o.color.r(), o.color.g(), o.color.b()),
                "padding": o.padding,
            });
        }
        let target = if o.upload {
            None
        } else {
            let name = if multiple {
                "Lumen.zip".to_owned()
            } else {
                let p = self
                    .photo
                    .as_ref()
                    .map(|p| text(&p.v, "name"))
                    .unwrap_or_default();
                if o.format == "original" {
                    p
                } else {
                    let stem = p.rsplit_once('.').map(|x| x.0).unwrap_or(&p).to_owned();
                    format!(
                        "{stem}-Lumen.{}",
                        if o.format == "tif32" { "tif" } else { o.format }
                    )
                }
            };
            let ext = name.rsplit('.').next().unwrap_or("jpg").to_owned();
            match rfd::FileDialog::new()
                .set_title("書き出し先")
                .set_file_name(&name)
                .add_filter(ext.to_uppercase(), &[ext.as_str()])
                .save_file()
            {
                Some(path) => Some(path),
                None => return false,
            }
        };
        self.busy = Some(if o.upload {
            "Immich に保存しています".into()
        } else {
            "書き出しています".into()
        });
        let s = self.s.clone();
        self.job(move || {
            let result = s.export(&data).and_then(|out| match out {
                Export::Cloud(_) => Ok("Immich に保存しました".to_owned()),
                Export::Local(d) => {
                    let to = target.ok_or_else(|| anyhow::anyhow!("保存先がありません。"))?;
                    if std::fs::rename(&d.file, &to).is_err() {
                        std::fs::copy(&d.file, &to)?;
                    }
                    let kb = std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0) as f64 / 1024.;
                    Ok(format!(
                        "書き出しが完了しました　{}（{:.1} KB）",
                        to.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                        kb
                    ))
                }
            });
            Msg::Done(result)
        });
        true
    }

    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(440.);
            match &mut dialog {
                Dialog::Connect {
                    url,
                    key,
                    remember,
                    error,
                } => {
                    ui.heading("Immich に接続");
                    ui.add_space(6.);
                    ui.label("サーバーの URL");
                    ui.add(
                        egui::TextEdit::singleline(url)
                            .hint_text("https://immich.example.com")
                            .desired_width(f32::INFINITY),
                    );
                    ui.label("API キー");
                    ui.add(
                        egui::TextEdit::singleline(key)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    ui.label(
                        RichText::new(
                            "Immich の「アカウント設定 → API キー」で作成したキーを入力します。",
                        )
                        .small()
                        .color(Color32::from_gray(150)),
                    );
                    ui.checkbox(remember, "この PC に保存する");
                    if !error.is_empty() {
                        ui.colored_label(Color32::from_rgb(255, 120, 110), error.as_str());
                    }
                    ui.add_space(6.);
                    ui.horizontal(|ui| {
                        if self.status["connected"] == true && ui.button("接続を解除").clicked()
                        {
                            let s = self.s.clone();
                            self.busy = Some("切断しています".into());
                            self.job(move || Msg::Connected(s.disconnect()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ready = !url.trim().is_empty() && !key.trim().is_empty();
                            if ui
                                .add_enabled(ready, egui::Button::new("接続").fill(ACCENT))
                                .clicked()
                            {
                                error.clear();
                                let s = self.s.clone();
                                let body =
                                    json!({"url":url.trim(),"key":key.trim(),"remember":*remember});
                                self.busy = Some("接続しています".into());
                                self.job(move || Msg::Connected(s.connect(&body)));
                            }
                            if ui.button("閉じる").clicked() {
                                close = true;
                            }
                        });
                    });
                }
                Dialog::Export(o) => {
                    let n = self.export_ids().len();
                    ui.heading("写真の書き出し");
                    ui.label(
                        RichText::new(if n > 1 {
                            format!("{n} 枚を ZIP に保存します")
                        } else {
                            self.photo
                                .as_ref()
                                .map(|p| text(&p.v, "name"))
                                .unwrap_or_default()
                        })
                        .small()
                        .color(Color32::from_gray(160)),
                    );
                    ui.add_space(6.);
                    egui::Grid::new("export")
                        .num_columns(2)
                        .spacing([12., 8.])
                        .show(ui, |ui| {
                            ui.label("プリセット");
                            egui::ComboBox::from_id_salt("expreset")
                                .selected_text("選択…")
                                .width(260.)
                                .show_ui(ui, |ui| {
                                    for (name, edge, ratio, kb, q) in PRESETS {
                                        if ui.selectable_label(false, name).clicked() {
                                            o.format =
                                                if name.contains("TIFF") { "tif" } else { "jpg" };
                                            o.edge = edge;
                                            o.ratio = RATIOS
                                                .iter()
                                                .find(|r| r.0 == ratio)
                                                .map(|r| r.0)
                                                .unwrap_or("off");
                                            o.limit = kb > 0;
                                            if kb > 0 {
                                                o.max_kb = kb;
                                            }
                                            o.quality = q;
                                            o.padding = if ratio == "4:5" { 4. } else { 0. };
                                            o.color = if ratio == "9:16" || ratio == "16:9" {
                                                Color32::from_rgb(0x17, 0x17, 0x17)
                                            } else {
                                                Color32::WHITE
                                            };
                                        }
                                    }
                                });
                            ui.end_row();
                            let can_push = self.status["connected"] == true && n == 1;
                            ui.label("保存先");
                            egui::ComboBox::from_id_salt("dest")
                                .selected_text(if o.upload {
                                    "Immich に別画像として保存"
                                } else {
                                    "この PC に保存"
                                })
                                .width(260.)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut o.upload, false, "この PC に保存");
                                    if can_push {
                                        ui.selectable_value(
                                            &mut o.upload,
                                            true,
                                            "Immich に別画像として保存",
                                        );
                                    }
                                });
                            ui.end_row();
                            if o.upload {
                                ui.label("アルバム");
                                let name = self
                                    .albums
                                    .iter()
                                    .find(|a| text(a, "id") == o.album)
                                    .map(|a| text(a, "name"))
                                    .unwrap_or_else(|| "ライブラリのみ".into());
                                egui::ComboBox::from_id_salt("exalbum")
                                    .selected_text(name)
                                    .width(260.)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut o.album,
                                            String::new(),
                                            "ライブラリのみ",
                                        );
                                        for a in &self.albums {
                                            ui.selectable_value(
                                                &mut o.album,
                                                text(a, "id"),
                                                text(a, "name"),
                                            );
                                        }
                                    });
                                ui.end_row();
                            }
                            ui.label("ファイル形式");
                            egui::ComboBox::from_id_salt("format")
                                .selected_text(
                                    FORMATS
                                        .iter()
                                        .find(|f| f.0 == o.format)
                                        .map(|f| f.1)
                                        .unwrap_or(""),
                                )
                                .width(260.)
                                .show_ui(ui, |ui| {
                                    for (v, name) in FORMATS {
                                        if v == "original" && o.upload {
                                            continue;
                                        }
                                        ui.selectable_value(&mut o.format, v, name);
                                    }
                                });
                            ui.end_row();
                            if o.format != "original" {
                                ui.label("長辺のサイズ");
                                ui.horizontal(|ui| {
                                    let label = match o.edge {
                                        0 => "フルサイズ".to_owned(),
                                        u32::MAX => "カスタム".to_owned(),
                                        e => format!("{e} px"),
                                    };
                                    egui::ComboBox::from_id_salt("edge")
                                        .selected_text(label)
                                        .width(130.)
                                        .show_ui(ui, |ui| {
                                            for e in [0, 4096, 2560, 2048, 1920, 1600, 1350, 1080] {
                                                ui.selectable_value(
                                                    &mut o.edge,
                                                    e,
                                                    if e == 0 {
                                                        "フルサイズ".into()
                                                    } else {
                                                        format!("{e} px")
                                                    },
                                                );
                                            }
                                            ui.selectable_value(&mut o.edge, u32::MAX, "カスタム…");
                                        });
                                    if o.edge == u32::MAX {
                                        ui.add(
                                            egui::DragValue::new(&mut o.custom)
                                                .range(16..=32000)
                                                .suffix(" px"),
                                        );
                                    }
                                });
                                ui.end_row();
                                ui.label("余白を含む縦横比");
                                egui::ComboBox::from_id_salt("exratio")
                                    .selected_text(
                                        RATIOS
                                            .iter()
                                            .find(|r| r.0 == o.ratio)
                                            .map(|r| r.1)
                                            .unwrap_or(""),
                                    )
                                    .width(260.)
                                    .show_ui(ui, |ui| {
                                        for (v, name) in RATIOS {
                                            ui.selectable_value(&mut o.ratio, v, name);
                                        }
                                    });
                                ui.end_row();
                                if o.ratio != "off" {
                                    ui.label("最小余白");
                                    ui.add(
                                        egui::Slider::new(&mut o.padding, 0.0..=25.0)
                                            .step_by(0.5)
                                            .suffix(" %"),
                                    );
                                    ui.end_row();
                                    ui.label("余白の色");
                                    ui.horizontal(|ui| {
                                        if ui.button("白").clicked() {
                                            o.color = Color32::WHITE;
                                        }
                                        if ui.button("黒").clicked() {
                                            o.color = Color32::from_rgb(0x17, 0x17, 0x17);
                                        }
                                        ui.color_edit_button_srgba(&mut o.color);
                                    });
                                    ui.end_row();
                                }
                                if o.format == "jpg" || o.format == "webp" {
                                    ui.label(if o.limit { "画質の上限" } else { "画質" });
                                    ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                                    ui.end_row();
                                }
                                if o.format == "jpg" {
                                    ui.label("");
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut o.limit, "1 枚の容量上限");
                                        if o.limit {
                                            ui.add(
                                                egui::DragValue::new(&mut o.max_kb)
                                                    .range(100..=50000)
                                                    .suffix(" KB"),
                                            );
                                        }
                                    });
                                    ui.end_row();
                                    ui.label("");
                                    ui.checkbox(
                                        &mut o.metadata,
                                        "基本情報を含める（位置情報は除く）",
                                    );
                                    ui.end_row();
                                }
                            }
                        });
                    ui.add_space(8.);
                    let mut go = false;
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new("書き出し").fill(ACCENT)).clicked() {
                                go = true;
                            }
                            if ui.button("キャンセル").clicked() {
                                close = true;
                            }
                        });
                    });
                    if go {
                        let opts = (**o).clone();
                        if self.run_export(&opts) {
                            close = true;
                        }
                    }
                }
                Dialog::Help => self.help_ui(ui, &mut close),
                Dialog::Offset { ev } => self.offset_ui(ui, ev, &mut close),
                Dialog::UndoBatch => self.undo_batch_ui(ui, &mut close),
                Dialog::Merge {
                    mode,
                    deghost,
                    projection,
                } => self.merge_ui(ui, (mode, deghost, projection), &mut close),
                Dialog::PasteOptions { checked } => self.paste_options_ui(ui, checked, &mut close),
                Dialog::Prefs { cache } => self.prefs_ui(ui, cache, &mut close),
                Dialog::Name { title, value, kind } => {
                    ui.heading(title.as_str());
                    ui.add_space(6.);
                    let r = ui.add(
                        egui::TextEdit::singleline(value)
                            .desired_width(f32::INFINITY)
                            .char_limit(80),
                    );
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(6.);
                    let mut ok = enter;
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new("保存").fill(ACCENT)).clicked() {
                                ok = true;
                            }
                            if ui.button("キャンセル").clicked() {
                                close = true;
                            }
                        });
                    });
                    let name = value.trim().to_owned();
                    if ok && !name.is_empty() {
                        match kind {
                            NameKind::Preset => {
                                if self.presets.iter().any(|p| text(p, "name") == name) {
                                    self.toast("同じ名前が使われています。");
                                } else {
                                    let mut edits = self
                                        .photo
                                        .as_ref()
                                        .map(|p| p.edits.clone())
                                        .unwrap_or_default();
                                    if let Some(e) = edits.as_object_mut() {
                                        for k in [
                                            "crop", "masks", "heal", "turn", "angle", "flipX",
                                            "flipY",
                                        ] {
                                            e.remove(k);
                                        }
                                    }
                                    let s = self.s.clone();
                                    self.job(move || {
                                        Msg::Presets(
                                            s.presets(Some(&json!({"name":name,"edits":edits}))),
                                        )
                                    });
                                    close = true;
                                }
                            }
                            NameKind::Version => {
                                let edits = self
                                    .photo
                                    .as_ref()
                                    .map(|p| p.edits.clone())
                                    .unwrap_or_default();
                                let date =
                                    chrono::Local::now().format("%Y/%m/%d %H:%M:%S").to_string();
                                self.set_versions(|v| {
                                    v.insert(0, json!({"name":name,"date":date,"edits":edits}))
                                });
                                close = true;
                            }
                        }
                    }
                }
            }
        });
        if modal.should_close() {
            close = true;
        }
        if !close && self.dialog.is_none() {
            self.dialog = Some(dialog);
        }
    }
}
