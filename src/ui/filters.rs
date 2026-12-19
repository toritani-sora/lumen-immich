//! Advanced library filter (text, attributes, metadata ranges, date) and saved
//! filters. Conditions run on the loaded items, as in the web UI.
use super::{ACCENT, Lumen, text};
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};

const NONE: &str = "";

/// (key, label, fixed values). Values are compared as strings.
pub(crate) const FACETS: [(&str, &str); 16] = [
    ("fmt", "ファイル形式"),
    ("rating", "評価"),
    ("flag", "フラグ"),
    ("label", "カラーラベル"),
    ("orient", "向き"),
    ("make", "メーカー"),
    ("cam", "カメラ"),
    ("lens", "レンズ"),
    ("year", "年"),
    ("month", "月"),
    ("wday", "曜日"),
    ("country", "国"),
    ("state", "都道府県・州"),
    ("city", "市区町村"),
    ("people", "人物"),
    ("kw", "キーワード・タグ"),
];
pub(crate) const MULTI: [&str; 2] = ["people", "kw"];

/// (key, label, step)
pub(crate) const RANGES: [(&str, &str, f64); 8] = [
    ("iso", "ISO", 1.),
    ("ap", "絞り（F 値）", 0.1),
    ("fl", "焦点距離（mm）", 1.),
    ("ss", "シャッター速度（秒）", 0.0001),
    ("ev", "露出補正（EV）", 0.1),
    ("hour", "撮影時刻（時）", 1.),
    ("mp", "画素数（MP）", 0.1),
    ("mb", "ファイルサイズ（MB）", 0.1),
];

pub(crate) const TRIS: [(&str, &str, [&str; 2]); 4] = [
    ("edited", "編集", ["編集済み", "未編集"]),
    ("fav", "お気に入り", ["お気に入り", "お気に入り以外"]),
    ("flash", "フラッシュ", ["発光", "発光なし"]),
    ("gps", "位置情報", ["位置情報あり", "位置情報なし"]),
];

pub(crate) const TEXT_FIELDS: [(&str, &str); 6] = [
    ("all", "すべての項目"),
    ("name", "ファイル名"),
    ("camera", "カメラ・レンズ"),
    ("place", "場所"),
    ("kw", "人物・キーワード"),
    ("desc", "タイトル・説明"),
];
pub(crate) const TEXT_MODES: [(&str, &str); 4] = [
    ("all", "すべて含む"),
    ("any", "いずれかを含む"),
    ("none", "含まない"),
    ("start", "単語の先頭が一致"),
];

pub(crate) const SORTS: [&str; 5] = [
    "撮影日（新しい順）",
    "撮影日（古い順）",
    "ファイル名",
    "評価（高い順）",
    "ファイルサイズ（大きい順）",
];

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Facet {
    pub sel: BTreeSet<String>,
    pub not: bool,
    pub all: bool,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Adv {
    pub text: String,
    pub text_mode: String,
    pub text_field: String,
    pub fc: BTreeMap<String, Facet>,
    pub rg: BTreeMap<String, (Option<f64>, Option<f64>)>,
    pub tri: BTreeMap<String, u8>,
    pub from: String,
    pub to: String,
}

fn date_parts(p: &V) -> Option<(i32, u32, u32, u32)> {
    let d = p["date"].as_str()?;
    let n = |a: usize, b: usize| d.get(a..b)?.parse::<u32>().ok();
    Some((n(0, 4)? as i32, n(5, 7)?, n(8, 10)?, n(11, 13).unwrap_or(0)))
}

/// 0 = Sunday.
fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7)) as u32
}

fn format_of(p: &V) -> String {
    if p["raw"] == true {
        return "RAW".into();
    }
    let ext = text(p, "name")
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" => "JPEG",
        "heic" | "heif" | "hif" => "HEIC",
        "png" => "PNG",
        "tif" | "tiff" => "TIFF",
        "webp" => "WebP",
        "avif" => "AVIF",
        "jxl" => "JPEG XL",
        _ => "その他",
    }
    .into()
}

fn orient_of(p: &V) -> String {
    let (w, h) = (
        p["width"].as_f64().unwrap_or(0.),
        p["height"].as_f64().unwrap_or(0.),
    );
    if w <= 0. || h <= 0. {
        return NONE.into();
    }
    let r = w / h;
    if r >= 2. || r <= 0.5 {
        "pano"
    } else if r > 1.05 {
        "land"
    } else if r < 1. / 1.05 {
        "port"
    } else {
        "square"
    }
    .into()
}

pub(crate) fn facet_name(key: &str, v: &str) -> String {
    if v == NONE {
        return "（不明）".into();
    }
    match key {
        "rating" => match v {
            "0" => "星なし".into(),
            n => "★".repeat(n.parse().unwrap_or(0)),
        },
        "flag" => match v {
            "1" => "採用",
            "-1" => "除外",
            _ => "未選別",
        }
        .into(),
        "label" => ["赤", "黄", "緑", "青", "紫", "ラベルなし"]
            [v.parse::<usize>().unwrap_or(5).min(5)]
        .into(),
        "orient" => match v {
            "land" => "横向き",
            "port" => "縦向き",
            "square" => "正方形",
            _ => "パノラマ（2:1 以上）",
        }
        .into(),
        "month" => format!("{v} 月"),
        "wday" => format!(
            "{}曜日",
            ["日", "月", "火", "水", "木", "金", "土"][v.parse::<usize>().unwrap_or(0) % 7]
        ),
        _ => v.into(),
    }
}

/// The values of a facet for one photo.
pub(crate) fn values_of(p: &V, key: &str) -> Vec<String> {
    let f = &p["f"];
    let one = |v: Option<String>| vec![v.filter(|s| !s.is_empty()).unwrap_or_default()];
    let s = |k: &str| f[k].as_str().map(str::to_owned);
    let list = |k: &str| {
        let v: Vec<String> = f[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if v.is_empty() {
            vec![NONE.to_owned()]
        } else {
            v
        }
    };
    let date = date_parts(p);
    match key {
        "fmt" => vec![format_of(p)],
        "rating" => vec![p["rating"].as_i64().unwrap_or(0).to_string()],
        "flag" => vec![p["marks"]["flag"].as_i64().unwrap_or(0).to_string()],
        "label" => vec![p["marks"]["label"].as_i64().unwrap_or(5).to_string()],
        "orient" => vec![orient_of(p)],
        "make" => one(s("make")),
        "cam" => one(s("cam")),
        "lens" => one(s("lens")),
        "year" => one(date.map(|d| d.0.to_string())),
        "month" => one(date.map(|d| d.1.to_string())),
        "wday" => one(date.map(|d| weekday(d.0, d.1, d.2).to_string())),
        "country" => one(s("country")),
        "state" => one(s("state")),
        "city" => one(s("city")),
        "people" => list("people"),
        "kw" => list("kw"),
        _ => vec![NONE.into()],
    }
}

fn range_value(p: &V, key: &str) -> Option<f64> {
    let f = &p["f"];
    let n = |k: &str| f[k].as_f64();
    match key {
        "iso" | "ap" | "fl" | "ss" | "ev" => n(key),
        "hour" => date_parts(p).map(|d| d.3 as f64),
        "mp" => {
            let (w, h) = (p["width"].as_f64()?, p["height"].as_f64()?);
            (w > 0. && h > 0.).then(|| w * h / 1e6)
        }
        "mb" => n("size").filter(|s| *s > 0.).map(|s| s / 1_048_576.),
        _ => None,
    }
}

fn haystack(p: &V, field: &str) -> String {
    let f = &p["f"];
    let s = |k: &str| f[k].as_str().unwrap_or("").to_owned();
    let list = |k: &str| -> Vec<String> {
        f[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let name = vec![text(p, "name")];
    let camera = vec![s("make"), s("cam"), s("lens")];
    let place = vec![s("country"), s("state"), s("city")];
    let kw: Vec<String> = list("kw").into_iter().chain(list("people")).collect();
    let desc = vec![
        s("text"),
        p["marks"]["title"].as_str().unwrap_or("").to_owned(),
    ];
    let parts: Vec<String> = match field {
        "name" => name,
        "camera" => camera,
        "place" => place,
        "kw" => kw,
        "desc" => desc,
        _ => [name, camera, place, kw, desc].concat(),
    };
    parts
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase()
}

fn near(v: f64) -> f64 {
    v.abs() * 0.01 + 1e-9
}

impl Adv {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.fc.values().all(|c| c.sel.is_empty())
            && self.rg.values().all(|r| r.0.is_none() && r.1.is_none())
            && self.tri.values().all(|v| *v == 0)
            && self.from.is_empty()
            && self.to.is_empty()
    }

    pub fn count(&self) -> usize {
        usize::from(!self.text.trim().is_empty())
            + self.fc.values().filter(|c| !c.sel.is_empty()).count()
            + self
                .rg
                .values()
                .filter(|r| r.0.is_some() || r.1.is_some())
                .count()
            + self.tri.values().filter(|v| **v != 0).count()
            + usize::from(!self.from.is_empty() || !self.to.is_empty())
    }

    pub fn matches(&self, p: &V) -> bool {
        let words: Vec<String> = self
            .text
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if !words.is_empty() {
            let h = haystack(p, &self.text_field);
            let has = |w: &str| {
                if self.text_mode == "start" {
                    h.split(|c: char| c.is_whitespace() || "/_-.,()".contains(c))
                        .any(|t| t.starts_with(w))
                } else {
                    h.contains(w)
                }
            };
            let ok = match self.text_mode.as_str() {
                "any" => words.iter().any(|w| has(w)),
                "none" => !words.iter().any(|w| has(w)),
                _ => words.iter().all(|w| match w.strip_prefix('-') {
                    Some(r) if !r.is_empty() => !has(r),
                    _ => has(w),
                }),
            };
            if !ok {
                return false;
            }
        }
        for (k, c) in &self.fc {
            if c.sel.is_empty() {
                continue;
            }
            let v = values_of(p, k);
            let test = if MULTI.contains(&k.as_str()) && c.all {
                c.sel.iter().all(|s| v.contains(s))
            } else {
                v.iter().any(|x| c.sel.contains(x))
            };
            if test == c.not {
                return false;
            }
        }
        for (k, (a, b)) in &self.rg {
            if a.is_none() && b.is_none() {
                continue;
            }
            let Some(v) = range_value(p, k).filter(|v| v.is_finite()) else {
                return false;
            };
            let wrap = k == "hour" && a.zip(*b).is_some_and(|(a, b)| a > b);
            let lo = a.is_none_or(|a| v >= a - near(a));
            let hi = b.is_none_or(|b| v <= b + near(b));
            if !(if wrap { lo || hi } else { lo && hi }) {
                return false;
            }
        }
        for (k, v) in &self.tri {
            if *v == 0 {
                continue;
            }
            let have = match k.as_str() {
                "edited" => Some(p["edited"] == true),
                "fav" => Some(p["favorite"] == true),
                "flash" => p["f"]["flash"].as_bool(),
                "gps" => Some(p["f"]["gps"].as_bool().unwrap_or(!p["f"]["gps"].is_null())),
                _ => None,
            };
            if have != Some(*v == 1) {
                return false;
            }
        }
        if !self.from.is_empty() || !self.to.is_empty() {
            let Some((y, m, d, _)) = date_parts(p) else {
                return false;
            };
            let day = format!("{y:04}-{m:02}-{d:02}");
            if (!self.from.is_empty() && day < self.from) || (!self.to.is_empty() && day > self.to)
            {
                return false;
            }
        }
        true
    }

    pub fn to_json(&self) -> V {
        json!({
            "text": self.text, "textMode": self.text_mode, "textField": self.text_field,
            "fc": self.fc.iter().map(|(k, c)| (k.clone(), json!({"sel": c.sel, "not": c.not, "all": c.all}))).collect::<serde_json::Map<_, _>>(),
            "rg": self.rg.iter().map(|(k, r)| (k.clone(), json!([r.0, r.1]))).collect::<serde_json::Map<_, _>>(),
            "tri": self.tri,
            "from": self.from, "to": self.to,
        })
    }

    pub fn from_json(v: &V) -> Self {
        let mut a = Self {
            text: v["text"].as_str().unwrap_or("").into(),
            text_mode: v["textMode"].as_str().unwrap_or("all").into(),
            text_field: v["textField"].as_str().unwrap_or("all").into(),
            from: v["from"].as_str().unwrap_or("").into(),
            to: v["to"].as_str().unwrap_or("").into(),
            ..Self::default()
        };
        for (k, c) in v["fc"].as_object().into_iter().flatten() {
            if FACETS.iter().any(|f| f.0 == k) {
                a.fc.insert(
                    k.clone(),
                    Facet {
                        sel: c["sel"]
                            .as_array()
                            .map(|l| {
                                l.iter()
                                    .filter_map(|s| s.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        not: c["not"] == true,
                        all: c["all"] == true,
                    },
                );
            }
        }
        for (k, r) in v["rg"].as_object().into_iter().flatten() {
            if RANGES.iter().any(|f| f.0 == k) {
                a.rg.insert(k.clone(), (r[0].as_f64(), r[1].as_f64()));
            }
        }
        for (k, t) in v["tri"].as_object().into_iter().flatten() {
            if TRIS.iter().any(|f| f.0 == k) {
                a.tri.insert(k.clone(), t.as_u64().unwrap_or(0) as u8);
            }
        }
        a
    }

    pub(crate) fn chips(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if !self.text.trim().is_empty() {
            out.push(("text".into(), format!("「{}」", self.text.trim())));
        }
        for (k, c) in self.fc.iter().filter(|c| !c.1.sel.is_empty()) {
            let label = FACETS.iter().find(|f| f.0 == k).map_or("", |f| f.1);
            let vals: Vec<String> = c.sel.iter().take(3).map(|v| facet_name(k, v)).collect();
            out.push((
                format!("fc:{k}"),
                format!(
                    "{label}{}：{}",
                    if c.not { "（以外）" } else { "" },
                    vals.join("、")
                ),
            ));
        }
        for (k, r) in self
            .rg
            .iter()
            .filter(|r| r.1.0.is_some() || r.1.1.is_some())
        {
            let label = RANGES.iter().find(|f| f.0 == k).map_or("", |f| f.1);
            let t = match *r {
                (Some(a), Some(b)) => format!("{a} 〜 {b}"),
                (Some(a), None) => format!("{a} 以上"),
                (None, Some(b)) => format!("{b} 以下"),
                _ => String::new(),
            };
            out.push((format!("rg:{k}"), format!("{label} {t}")));
        }
        for (k, v) in self.tri.iter().filter(|t| *t.1 != 0) {
            if let Some(t) = TRIS.iter().find(|t| t.0 == k) {
                out.push((format!("tri:{k}"), t.2[*v as usize - 1].to_owned()));
            }
        }
        if !self.from.is_empty() || !self.to.is_empty() {
            out.push((
                "date".into(),
                format!("撮影日 {} 〜 {}", self.from, self.to),
            ));
        }
        out
    }

    pub(crate) fn remove_chip(&mut self, key: &str) {
        let (kind, k) = key.split_once(':').unwrap_or((key, ""));
        match kind {
            "text" => self.text.clear(),
            "fc" => {
                self.fc.remove(k);
            }
            "rg" => {
                self.rg.remove(k);
            }
            "tri" => {
                self.tri.remove(k);
            }
            _ => {
                self.from.clear();
                self.to.clear();
            }
        }
    }
}

fn range_field(ui: &mut egui::Ui, value: &mut Option<f64>, step: f64) {
    let mut s = value.map(|v| v.to_string()).unwrap_or_default();
    let r = ui.add(egui::TextEdit::singleline(&mut s).desired_width(64.));
    if r.changed() {
        *value = s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    }
    let _ = step;
}

impl Lumen {
    pub(crate) fn load_filter_presets(&mut self) {
        self.filter_presets = std::fs::read_to_string(self.s.home.join("native-filters.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<V>(&t).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
    }

    fn store_filter_presets(&self) {
        let _ = std::fs::write(
            self.s.home.join("native-filters.json"),
            V::Array(self.filter_presets.clone()).to_string(),
        );
    }

    /// Chips and the saved-filter picker, shown in the library panel.
    pub(crate) fn filter_chips(&mut self, ui: &mut egui::Ui) {
        let n = self.adv.count();
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    n > 0,
                    format!(
                        "{} 詳細フィルター{}",
                        super::icons::SLIDERS_HORIZONTAL,
                        if n > 0 {
                            format!(" {n}")
                        } else {
                            String::new()
                        }
                    ),
                )
                .clicked()
            {
                self.filter_draft = Some(self.adv.clone());
            }
        });
        let mut remove = None;
        for (k, t) in self.adv.chips() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t).small().color(Color32::from_gray(190)));
                if ui.small_button(super::icons::X).clicked() {
                    remove = Some(k);
                }
            });
        }
        if let Some(k) = remove {
            self.adv.remove_chip(&k);
        }
        if !self.filter_presets.is_empty() {
            let mut pick = None;
            egui::ComboBox::from_id_salt("saved_filters")
                .width(ui.available_width())
                .selected_text("保存した条件")
                .show_ui(ui, |ui| {
                    for (i, p) in self.filter_presets.iter().enumerate() {
                        if ui.selectable_label(false, text(p, "name")).clicked() {
                            pick = Some(i);
                        }
                    }
                });
            if let Some(i) = pick {
                self.adv = Adv::from_json(&self.filter_presets[i]["adv"]);
            }
        }
    }

    /// The filter editor window. Applies on every change so the grid follows.
    pub(crate) fn filter_window(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.filter_draft.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        let items = &self.items;
        egui::Window::new("詳細フィルター")
            .open(&mut open)
            .default_width(460.)
            .default_height(560.)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut a.text)
                                .hint_text("文字で絞り込む（-語 で除外）")
                                .desired_width(200.),
                        );
                        let cur = TEXT_FIELDS
                            .iter()
                            .find(|f| f.0 == a.text_field)
                            .map_or(TEXT_FIELDS[0].1, |f| f.1);
                        egui::ComboBox::from_id_salt("tf")
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                for (k, n) in TEXT_FIELDS {
                                    ui.selectable_value(&mut a.text_field, k.to_owned(), n);
                                }
                            });
                        let cur = TEXT_MODES
                            .iter()
                            .find(|f| f.0 == a.text_mode)
                            .map_or(TEXT_MODES[0].1, |f| f.1);
                        egui::ComboBox::from_id_salt("tm")
                            .selected_text(cur)
                            .show_ui(ui, |ui| {
                                for (k, n) in TEXT_MODES {
                                    ui.selectable_value(&mut a.text_mode, k.to_owned(), n);
                                }
                            });
                    });
                    ui.separator();
                    ui.label(RichText::new("属性").strong());
                    for (k, label, names) in TRIS {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            let v = a.tri.entry(k.to_owned()).or_insert(0);
                            ui.selectable_value(v, 0, "指定なし");
                            ui.selectable_value(v, 1, names[0]);
                            ui.selectable_value(v, 2, names[1]);
                        });
                    }
                    ui.separator();
                    ui.label(RichText::new("撮影日").strong());
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut a.from)
                                .hint_text("2026-01-01")
                                .desired_width(100.),
                        );
                        ui.label("〜");
                        ui.add(
                            egui::TextEdit::singleline(&mut a.to)
                                .hint_text("2026-12-31")
                                .desired_width(100.),
                        );
                    });
                    ui.separator();
                    ui.label(RichText::new("範囲").strong());
                    for (k, label, step) in RANGES {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            let r = a.rg.entry(k.to_owned()).or_insert((None, None));
                            range_field(ui, &mut r.0, step);
                            ui.label("〜");
                            range_field(ui, &mut r.1, step);
                        });
                    }
                    ui.separator();
                    ui.label(RichText::new("一覧から選ぶ").strong());
                    for (k, label) in FACETS {
                        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                        for p in items {
                            for v in values_of(p, k) {
                                *counts.entry(v).or_default() += 1;
                            }
                        }
                        if counts.len() <= 1 && !a.fc.contains_key(k) {
                            continue;
                        }
                        let c = a.fc.entry(k.to_owned()).or_default();
                        let head = if c.sel.is_empty() {
                            label.to_owned()
                        } else {
                            format!("{label}（{}）", c.sel.len())
                        };
                        egui::CollapsingHeader::new(head).id_salt(k).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut c.not, "以外");
                                if MULTI.contains(&k) {
                                    ui.checkbox(&mut c.all, "すべてを含む");
                                }
                            });
                            let mut vals: Vec<(&String, &usize)> = counts.iter().collect();
                            if k == "year" {
                                vals.reverse();
                            }
                            for (v, n) in vals.into_iter().take(200) {
                                let mut on = c.sel.contains(v);
                                if ui
                                    .checkbox(&mut on, format!("{}  ({n})", facet_name(k, v)))
                                    .changed()
                                {
                                    if on {
                                        c.sel.insert(v.clone());
                                    } else {
                                        c.sel.remove(v);
                                    }
                                }
                            }
                        });
                    }
                    ui.add_space(8.);
                    ui.horizontal(|ui| {
                        if ui.button("すべて解除").clicked() {
                            a = Adv::default();
                        }
                        if ui
                            .add_enabled(!a.is_empty(), egui::Button::new("この条件を保存"))
                            .clicked()
                        {
                            self.filter_name = Some(String::new());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new("閉じる").fill(ACCENT)).clicked() {
                                done = true;
                            }
                        });
                    });
                    if let Some(name) = &mut self.filter_name {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(name).hint_text("条件の名前"));
                        });
                    }
                });
            });
        // Save under a name when the name box is confirmed with Enter.
        if let Some(name) = self.filter_name.clone()
            && !name.trim().is_empty()
            && ctx.input(|i| i.key_pressed(egui::Key::Enter))
        {
            self.filter_presets
                .push(json!({"name": name.trim(), "adv": a.to_json()}));
            self.filter_presets.truncate(100);
            self.store_filter_presets();
            self.filter_name = None;
            self.toast("条件を保存しました");
        }
        self.adv = a.clone();
        if open && !done {
            self.filter_draft = Some(a);
        }
    }
}
