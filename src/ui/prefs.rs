//! Preferences and the usage dialog. Values mirror the web UI's settings.
use super::{ACCENT, Lumen};
use eframe::egui::{self, Color32, RichText};
use serde_json::json;

pub(crate) const BACKGROUNDS: [(&str, Color32); 4] = [
    ("ダークグレー", Color32::from_rgb(0x18, 0x18, 0x18)),
    ("ブラック", Color32::from_rgb(0x10, 0x10, 0x10)),
    ("チャコール", Color32::from_rgb(0x30, 0x30, 0x30)),
    ("グレー", Color32::from_rgb(0x55, 0x55, 0x55)),
];
const FILMS: [(f32, &str); 4] = [(0., "自動"), (56., "小"), (80., "中"), (105., "大")];

#[derive(Clone, Copy)]
pub(crate) struct Prefs {
    pub background: usize,
    /// Filmstrip thumbnail height; 0 is automatic.
    pub film: f32,
    pub hist: bool,
    pub solo: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            background: 0,
            film: 0.,
            hist: true,
            solo: false,
        }
    }
}

impl Prefs {
    pub fn load(home: &std::path::Path) -> Self {
        let v: serde_json::Value = std::fs::read_to_string(home.join("native-prefs.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let d = Self::default();
        Self {
            background: (v["background"].as_u64().unwrap_or(0) as usize).min(BACKGROUNDS.len() - 1),
            film: v["film"].as_f64().map(|f| f as f32).unwrap_or(d.film),
            hist: v["hist"].as_bool().unwrap_or(d.hist),
            solo: v["solo"].as_bool().unwrap_or(d.solo),
        }
    }

    pub fn save(&self, home: &std::path::Path) {
        let _ = std::fs::write(
            home.join("native-prefs.json"),
            json!({"background":self.background,"film":self.film,"hist":self.hist,"solo":self.solo})
                .to_string(),
        );
    }

    pub fn stage_color(&self) -> Color32 {
        BACKGROUNDS[self.background].1
    }
    /// Thumbnail edge of the filmstrip.
    pub fn film_size(&self) -> f32 {
        if self.film > 0. { self.film } else { 84. }
    }
}

const KEYS: [(&str, &str); 22] = [
    ("選別モード / ピントの輪郭", "Q / J"),
    ("別の写真と比較", "N"),
    ("ラベル（赤・黄・緑・青）", "6 – 9"),
    ("項目を選んで貼り付け", "Ctrl+Shift+V"),
    ("グリッド / 詳細", "G / D"),
    ("編集 / 切り抜き", "E / C"),
    ("修復 / マスク", "H / M"),
    ("前後の写真へ", "← / →"),
    ("全体表示と拡大", "Space"),
    ("編集前を一時表示", "\\"),
    ("比較 / 全画面", "Y / F"),
    ("パネルを隠す", "Tab"),
    ("評価", "0 – 5"),
    ("採用 / 除外 / 解除", "Z / X / U"),
    ("設定をコピー / 貼り付け", "Ctrl+Shift+C / V"),
    ("元に戻す / やり直す", "Ctrl+Z / Y"),
    ("複数選択", "Ctrl / Shift + クリック"),
    ("書き出し", "Ctrl+Shift+E"),
    ("ライブラリの表示", "P"),
    ("白黒", "V"),
    ("情報", "I"),
    ("マスク / 削除を閉じる", "Esc"),
];

impl Lumen {
    pub(crate) fn help_ui(&mut self, ui: &mut egui::Ui, close: &mut bool) {
        ui.heading("Lumen の使い方");
        ui.add_space(6.);
        for t in [
            "上部の雲のアイコンから Immich に接続します。「写真を追加」またはドラッグ＆ドロップで、この PC の写真も編集できます。",
            "スライダー名や項目名をダブルクリックすると、その項目だけが初期値に戻ります。",
            "調整はこの PC に自動保存され、バージョンパネルで Immich に設定を保存できます。編集後の写真は「書き出し」から別画像として保存します。",
        ] {
            ui.label(t);
            ui.add_space(4.);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(320.)
            .show(ui, |ui| {
                for (name, key) in KEYS {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(key)
                                    .monospace()
                                    .color(Color32::from_gray(200)),
                            );
                        });
                    });
                }
            });
        ui.add_space(6.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("閉じる").fill(ACCENT)).clicked() {
                *close = true;
            }
        });
    }

    pub(crate) fn prefs_ui(&mut self, ui: &mut egui::Ui, cache: &mut String, close: &mut bool) {
        ui.heading("環境設定");
        ui.add_space(6.);
        let mut p = self.prefs;
        egui::Grid::new("prefs")
            .num_columns(2)
            .spacing([14., 10.])
            .show(ui, |ui| {
                ui.label("背景色");
                egui::ComboBox::from_id_salt("bg")
                    .selected_text(BACKGROUNDS[p.background].0)
                    .show_ui(ui, |ui| {
                        for (i, (n, _)) in BACKGROUNDS.iter().enumerate() {
                            ui.selectable_value(&mut p.background, i, *n);
                        }
                    });
                ui.end_row();
                ui.label("フィルムストリップの高さ");
                let cur = FILMS.iter().find(|f| f.0 == p.film).map_or("自動", |f| f.1);
                egui::ComboBox::from_id_salt("film")
                    .selected_text(cur)
                    .show_ui(ui, |ui| {
                        for (v, n) in FILMS {
                            ui.selectable_value(&mut p.film, v, n);
                        }
                    });
                ui.end_row();
            });
        ui.checkbox(&mut p.hist, "ヒストグラムを表示");
        ui.checkbox(&mut p.solo, "一度に 1 つの編集パネルを開く");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("キャッシュ  {cache}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(format!("{} 消去", super::icons::TRASH_2))
                    .clicked()
                {
                    match self.s.cached_bytes(true) {
                        Ok(v) => *cache = Self::size_text(&v),
                        Err(e) => self.toast(format!("{e}")),
                    }
                }
            });
        });
        ui.label(
            RichText::new("Immich から取得した原本と AI の結果を消去します。編集設定と追加した写真は残ります。")
                .small()
                .color(Color32::from_gray(150)),
        );
        ui.add_space(4.);
        ui.label(
            RichText::new(format!(
                "Lumen {}　·　LightCraft 0.22.0",
                env!("CARGO_PKG_VERSION")
            ))
            .small()
            .color(Color32::from_gray(140)),
        );
        ui.add_space(6.);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("閉じる").fill(ACCENT)).clicked() {
                *close = true;
            }
        });
        if p.background != self.prefs.background
            || p.film != self.prefs.film
            || p.hist != self.prefs.hist
            || p.solo != self.prefs.solo
        {
            if p.solo && !self.prefs.solo {
                self.sections = ["light"].into_iter().collect();
            }
            self.prefs = p;
            p.save(&self.s.home);
        }
    }

    pub(crate) fn size_text(v: &serde_json::Value) -> String {
        let bytes = v["size"].as_f64().or_else(|| v.as_f64()).unwrap_or(0.);
        format!("{:.1} MB", bytes / 1_048_576.)
    }
}
