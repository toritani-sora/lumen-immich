//! Preferences, the usage dialog and single-key shortcuts of the GPUI
//! editor. Preferences are kept in `native-prefs.json`.
use super::dialogs::Dialog;
use super::tools::Tool;
use super::{DIM, Lumen, TEXT, button, text, theme};
use gpui::Entity;
use gpui::{AnyElement, Context, KeyDownEvent, SharedString, Window, div, prelude::*, px, rgb};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use serde_json::json;

pub(super) const BACKGROUNDS: [(&str, u32); 4] = [
    ("ダークグレー", 0x181818),
    ("ブラック", 0x101010),
    ("チャコール", 0x303030),
    ("グレー", 0x555555),
];
const FILMS: [(f32, &str); 4] = [(0., "自動"), (56., "小"), (80., "中"), (105., "大")];
/// Edit panel widths, as in the browser; 0 is automatic.
const WIDTHS: [(f32, &str); 4] = [(0., "自動"), (270., "狭い"), (305., "標準"), (355., "広い")];
/// Space above and below each control: automatic, compact, standard, roomy.
const DENSITIES: [(u8, &str, f32); 4] = [
    (0, "自動", 4.),
    (1, "コンパクト", 1.),
    (2, "標準", 4.),
    (3, "広め", 8.),
];

const KEYS: [(&str, &str); 31] = [
    ("グリッド / 詳細", "G / D"),
    ("編集 / 切り抜き", "E / C"),
    ("削除 / マスク", "H / M"),
    ("前後の写真へ", "← / →"),
    ("編集前を表示", "\\ / Y"),
    ("全体表示と 100%", "Space / ダブルクリック"),
    ("ピントの輪郭", "J"),
    ("選別モード", "Q"),
    ("別の写真と比較（候補の変更 / 編集）", "N（[ ] / Enter）"),
    ("評価", "0 – 5"),
    ("自動送りの一時反転", "Shift + 評価"),
    ("採用 / 除外 / 解除", "Z / X / U"),
    ("ラベル（赤・黄・緑・青・紫）", "6 – 9 / 0 は評価"),
    ("設定をコピー / 貼り付け", "⌘ / Ctrl + Shift + C / V"),
    ("元に戻す / やり直す", "⌘ / Ctrl + Z / Shift + Z"),
    ("複数選択", "⌘ / Ctrl / Shift + クリック"),
    ("書き出し", "⌘ / Ctrl + Shift + E"),
    ("ライブラリの表示", "P"),
    ("全画面（写真だけを表示）", "F / Tab"),
    ("フィルムストリップの表示", "/"),
    ("写真を追加", "⌘ / Ctrl + O"),
    ("白黒", "V"),
    ("情報", "I"),
    ("プリセット", "R"),
    ("バージョンと履歴", "B"),
    ("切り抜きの確定", "Enter"),
    ("ブラシの大きさ", "[ / ]"),
    ("選んだ点やピンを削除", "Delete"),
    ("コピー元の指定（コピースタンプなど）", "Alt + クリック"),
    ("カラー：全ノード オフ / キー表示", "Shift + D / H"),
    ("ダイアログを閉じる", "Esc"),
];

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Prefs {
    pub background: usize,
    /// Filmstrip thumbnail edge; 0 is automatic.
    pub film: f32,
    pub hist: bool,
    pub solo: bool,
    /// Rating or flagging while culling moves to the next photo.
    pub advance: bool,
    pub width: f32,
    pub density: u8,
    /// UI colours: a theme of themes.json and any colour changed by hand.
    pub theme: usize,
    pub colors: [Option<u32>; 8],
    /// UI style: an index of `theme::UI_STYLES`.
    pub style: usize,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            background: 0,
            film: 0.,
            hist: true,
            solo: false,
            advance: true,
            width: 0.,
            density: 0,
            theme: 0,
            colors: [None; 8],
            style: 0,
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
            advance: v["advance"].as_bool().unwrap_or(d.advance),
            width: v["width"]
                .as_f64()
                .map(|f| f as f32)
                .filter(|w| WIDTHS.iter().any(|x| x.0 == *w))
                .unwrap_or(d.width),
            density: (v["density"].as_u64().unwrap_or(0) as u8).min(3),
            theme: theme::themes()
                .iter()
                .position(|t| t["id"] == v["theme"])
                .unwrap_or(0),
            colors: theme::FIELDS.map(|f| v["colors"][f].as_str().and_then(theme::parse_hex)),
            style: theme::UI_STYLES
                .iter()
                .position(|s| v["uiStyle"] == s.0)
                .unwrap_or(0),
        }
    }

    pub fn save(&self, home: &std::path::Path) {
        let _ = std::fs::write(
            home.join("native-prefs.json"),
            json!({"background": self.background, "film": self.film,
                "hist": self.hist, "solo": self.solo, "advance": self.advance,
                "width": self.width, "density": self.density,
                "theme": theme::themes().get(self.theme).map(|t| t["id"].clone()),
                "uiStyle": theme::UI_STYLES[self.style.min(3)].0,
                "colors": theme::FIELDS.iter().zip(self.colors).filter_map(|(f, c)| Some((f.to_string(), json!(theme::hex(c?))))).collect::<serde_json::Map<_, _>>()})
            .to_string(),
        );
    }

    pub fn stage_color(&self) -> u32 {
        BACKGROUNDS[self.background].1
    }

    /// Width of the edit panel.
    pub fn panel_width(&self) -> f32 {
        if self.width > 0. {
            self.width
        } else {
            super::EDITOR_W
        }
    }

    /// Space above and below each slider.
    pub fn row_pad(&self) -> f32 {
        DENSITIES[self.density as usize].2
    }

    pub fn film_size(&self) -> f32 {
        if self.film > 0. { self.film } else { 84. }
    }
}

fn size_text(v: &serde_json::Value) -> String {
    let bytes = v["size"].as_f64().or_else(|| v.as_f64()).unwrap_or(0.);
    format!("{:.1} MB", bytes / 1_048_576.)
}

fn chip(id: impl Into<SharedString>, name: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2()
        .py(px(3.))
        .text_xs()
        .cursor_pointer()
        .map(|d| {
            let (fill, hover, ink) = theme::control_colors(on);
            let d = if theme::STYLE_NOW() == theme::GLASS {
                d.rounded_full().px(px(10.))
            } else {
                d.rounded_md()
            };
            d.bg(fill).text_color(rgb(ink)).hover(move |s| s.bg(hover))
        })
        .child(name)
}

impl Lumen {
    pub(super) fn open_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cache = self
            .s
            .cached_bytes(false)
            .map(|v| size_text(&v))
            .unwrap_or_default();
        let colors = self.color_inputs(window, cx);
        let palettes = self.load_palettes(None);
        let my_name = cx.new(|cx| InputState::new(window, cx).placeholder("マイカラーの名前"));
        self.dialog = Some(Dialog::Prefs {
            cache,
            colors,
            palettes,
            my_name,
        });
    }

    /// My colours from the server; with a body, saves or deletes one first.
    fn load_palettes(&mut self, body: Option<serde_json::Value>) -> Vec<serde_json::Value> {
        match self.s.palettes(body.as_ref()) {
            Ok(v) => v.as_array().cloned().unwrap_or_default(),
            Err(e) => {
                self.toast(e.to_string());
                Vec::new()
            }
        }
    }

    /// The colours in use, in `theme::FIELDS` order.
    fn colors_now(&self) -> [u32; 8] {
        let base = theme::base(self.prefs.theme);
        std::array::from_fn(|i| self.prefs.colors[i].unwrap_or(base[i]))
    }

    fn use_palette(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Prefs {
            palettes, my_name, ..
        }) = &self.dialog
        else {
            return;
        };
        let (Some(pc), name) = (
            palettes
                .get(i)
                .and_then(|p| theme::palette_colors(&p["colors"])),
            palettes.get(i).map(|p| text(p, "name").to_owned()),
        ) else {
            return;
        };
        let my_name = my_name.clone();
        my_name.update(cx, |s, cx| {
            s.set_value(name.unwrap_or_default(), window, cx)
        });
        let base = theme::base(self.prefs.theme);
        self.set_prefs(cx, |p| {
            p.colors = std::array::from_fn(|i| (pc[i] != base[i]).then_some(pc[i]))
        });
        let fresh = self.color_inputs(window, cx);
        if let Some(Dialog::Prefs { colors, .. }) = &mut self.dialog {
            *colors = fresh;
        }
    }

    /// Saves the colours typed in the fields under the typed name, or
    /// deletes the named (or else the matching) entry.
    fn save_palette(&mut self, delete: bool, cx: &mut Context<Self>) {
        if !delete && !self.apply_colors(cx) {
            return;
        }
        let Some(Dialog::Prefs {
            palettes, my_name, ..
        }) = &self.dialog
        else {
            return;
        };
        let typed = my_name.read(cx).value().trim().to_owned();
        let now = self.colors_now();
        let name = if delete && !palettes.iter().any(|p| text(p, "name") == typed) {
            palettes
                .iter()
                .find(|p| theme::palette_colors(&p["colors"]) == Some(now))
                .map(|p| text(p, "name").to_owned())
                .unwrap_or_default()
        } else {
            typed
        };
        if name.is_empty() {
            self.toast(if delete {
                "削除するマイカラーを選んでください"
            } else {
                "マイカラーの名前を入力してください"
            });
            cx.notify();
            return;
        }
        let colors: serde_json::Map<String, serde_json::Value> = theme::FIELDS
            .iter()
            .zip(now)
            .map(|(f, c)| (f.to_string(), json!(theme::hex(c))))
            .collect();
        let body = if delete {
            json!({"name": name, "delete": true})
        } else {
            json!({"name": name, "colors": colors})
        };
        let fresh = self.load_palettes(Some(body));
        if let Some(Dialog::Prefs { palettes, .. }) = &mut self.dialog {
            *palettes = fresh;
        }
        self.toast(format!(
            "マイカラー「{name}」を{}しました",
            if delete { "削除" } else { "保存" }
        ));
        cx.notify();
    }

    /// Hex fields showing the colours in use.
    fn color_inputs(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Entity<InputState>> {
        let base = theme::base(self.prefs.theme);
        (0..8)
            .map(|i| {
                let c = self.prefs.colors[i].unwrap_or(base[i]);
                cx.new(|cx| {
                    let mut s = InputState::new(window, cx);
                    s.set_value(theme::hex(c), window, cx);
                    s
                })
            })
            .collect()
    }

    fn set_theme(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.set_prefs(cx, |p| {
            p.theme = i;
            p.colors = [None; 8];
        });
        let fresh = self.color_inputs(window, cx);
        if let Some(Dialog::Prefs { colors, .. }) = &mut self.dialog {
            *colors = fresh;
        }
    }

    /// Reads the hex fields; a colour equal to the theme's is not kept.
    /// False when a field is not a colour.
    fn apply_colors(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Dialog::Prefs { colors, .. }) = &self.dialog else {
            return false;
        };
        let typed: Vec<String> = colors
            .iter()
            .map(|c| c.read(cx).value().trim().to_lowercase())
            .collect();
        let base = theme::base(self.prefs.theme);
        let mut out = [None; 8];
        for (i, t) in typed.iter().enumerate() {
            match theme::parse_hex(t) {
                Some(c) if c != base[i] => out[i] = Some(c),
                Some(_) => {}
                None => {
                    self.toast(format!("色は #1a2b3c の形で入力してください（{t}）"));
                    return false;
                }
            }
        }
        self.set_prefs(cx, |p| p.colors = out);
        true
    }

    fn set_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        let mut p = self.prefs;
        f(&mut p);
        if p.solo && !self.prefs.solo {
            self.sections = ["light"].into_iter().collect();
        }
        self.prefs = p;
        p.save(&self.s.home);
        theme::apply(p.theme, &p.colors);
        theme::set_style(p.style);
        cx.notify();
    }

    pub(super) fn prefs_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Prefs {
            cache,
            colors,
            palettes,
            my_name,
        }) = &self.dialog
        else {
            return Vec::new();
        };
        let (cache, inputs, palettes, my_name) = (
            cache.clone(),
            colors.clone(),
            palettes.clone(),
            my_name.clone(),
        );
        let p = self.prefs;
        let label = |t: &'static str| div().text_xs().text_color(rgb(DIM())).mt_2().child(t);
        let mut bg = div().flex().flex_row().flex_wrap().gap_1();
        for (i, (name, _)) in BACKGROUNDS.iter().enumerate() {
            bg =
                bg.child(chip(format!("bg-{i}"), name, p.background == i).on_click(
                    cx.listener(move |v, _, _, cx| v.set_prefs(cx, |p| p.background = i)),
                ));
        }
        let mut film = div().flex().flex_row().flex_wrap().gap_1();
        for (f, name) in FILMS {
            film = film.child(
                chip(format!("film-{name}"), name, p.film == f)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_prefs(cx, |p| p.film = f))),
            );
        }
        let mut widths = div().flex().flex_row().flex_wrap().gap_1();
        for (w, name) in WIDTHS {
            widths =
                widths
                    .child(chip(format!("width-{name}"), name, p.width == w).on_click(
                        cx.listener(move |v, _, _, cx| v.set_prefs(cx, |p| p.width = w)),
                    ));
        }
        let mut density = div().flex().flex_row().flex_wrap().gap_1();
        for (d, name, _) in DENSITIES {
            density = density.child(
                chip(format!("density-{d}"), name, p.density == d)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_prefs(cx, |p| p.density = d))),
            );
        }
        let mut styles = div().flex().flex_row().flex_wrap().gap_1();
        for (i, (_, name)) in theme::UI_STYLES.iter().enumerate() {
            styles =
                styles
                    .child(chip(format!("ui-style-{i}"), name, p.style == i).on_click(
                        cx.listener(move |v, _, _, cx| v.set_prefs(cx, |p| p.style = i)),
                    ));
        }
        let list = theme::themes();
        // Grouped as in the browser: standard, museums in Japan, abroad.
        let mut themes = div().flex().flex_col().gap_1();
        let mut group = String::new();
        let mut row = div().flex().flex_row().flex_wrap().gap_1();
        for (i, t) in list.iter().enumerate() {
            let g = text(t, "group").to_owned();
            if g != group {
                themes = themes.child(row);
                row = div().flex().flex_row().flex_wrap().gap_1();
                themes = themes.child(div().text_xs().text_color(rgb(DIM())).mt_1().child(
                    match g.as_str() {
                        "Lumen" => "標準".to_owned(),
                        "日本" => "美術館（日本）".to_owned(),
                        "海外" => "美術館（海外）".to_owned(),
                        _ => g.clone(),
                    },
                ));
                group = g;
            }
            let name: SharedString = text(t, "name").into();
            row = row.child(
                chip(format!("theme-{i}"), "", p.theme == i)
                    .flex()
                    .items_center()
                    .child(name)
                    .on_click(cx.listener(move |v, _, window, cx| v.set_theme(i, window, cx))),
            );
        }
        themes = themes.child(row);
        let now = self.colors_now();
        let mut mine = div().flex().flex_row().flex_wrap().gap_1();
        for (i, pal) in palettes.iter().enumerate() {
            let pc = theme::palette_colors(&pal["colors"]).unwrap_or(now);
            let name: SharedString = text(pal, "name").to_owned().into();
            mine = mine.child(
                chip(format!("my-{i}"), "", pc == now)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .size(px(13.))
                            .rounded_full()
                            .border_1()
                            .border_color(gpui::rgba(0xffffff55))
                            .bg(rgb(pc[0]))
                            .child(
                                div()
                                    .size(px(6.))
                                    .ml(px(5.))
                                    .mt(px(5.))
                                    .rounded_full()
                                    .bg(rgb(pc[6])),
                            ),
                    )
                    .child(name)
                    .on_click(cx.listener(move |v, _, window, cx| v.use_palette(i, window, cx))),
            );
        }
        if palettes.is_empty() {
            mine = mine.child(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("まだありません。下の色を変えて名前を付けて保存すると、ここに並びます（ブラウザ版と共有）。"),
            );
        }
        let basis = list
            .get(p.theme)
            .map(|t| format!("{} {}", text(t, "basis"), text(theme::data(), "note")))
            .unwrap_or_default();
        let names = theme::data()["fields"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut grid = div().flex().flex_col().gap_1();
        for (i, input) in inputs.iter().enumerate() {
            let name = names
                .get(i)
                .and_then(|f| f[1].as_str())
                .unwrap_or_default()
                .to_owned();
            let current = p.colors[i].unwrap_or(theme::base(p.theme)[i]);
            grid = grid.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(14.))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(super::LINE()))
                            .bg(rgb(current)),
                    )
                    .child(div().flex_1().text_xs().child(name))
                    .child(div().w(px(110.)).child(Input::new(input).small())),
            );
        }
        vec![
            label("UI スタイル").into_any_element(),
            styles.into_any_element(),
            label("UI の色").into_any_element(),
            themes.into_any_element(),
            div().text_xs().text_color(rgb(DIM())).child(basis).into_any_element(),
            label("マイカラー").into_any_element(),
            mine.into_any_element(),
            label("カスタムカラー（色を個別に変更）").into_any_element(),
            grid.into_any_element(),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&my_name).small()))
                .child(button("my-save", "マイカラーに保存", false).on_click(cx.listener(
                    |v, _, _, cx| v.save_palette(false, cx),
                )))
                .child(button("my-delete", "削除", false).on_click(cx.listener(
                    |v, _, _, cx| v.save_palette(true, cx),
                )))
                .into_any_element(),
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(button("theme-apply", "色を適用", false).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.apply_colors(cx);
                    },
                )))
                .child(button("theme-reset", "テーマの色に戻す", false).on_click(cx.listener(
                    |v, _, window, cx| {
                        let i = v.prefs.theme;
                        v.set_theme(i, window, cx);
                    },
                )))
                .into_any_element(),
            label("背景色").into_any_element(),
            bg.into_any_element(),
            label("フィルムストリップの大きさ").into_any_element(),
            film.into_any_element(),
            label("編集パネルの幅").into_any_element(),
            widths.into_any_element(),
            label("編集パネルの密度").into_any_element(),
            density.into_any_element(),
            label("選別").into_any_element(),
            chip(
                "pref-advance",
                "評価・フラグの後に次の写真へ（Shift で一時反転）",
                p.advance,
            )
            .on_click(cx.listener(|v, _, _, cx| v.set_prefs(cx, |p| p.advance = !p.advance)))
            .into_any_element(),
            label("編集パネル").into_any_element(),
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(chip("pref-hist", "ヒストグラムを表示", p.hist).on_click(
                    cx.listener(|v, _, _, cx| v.set_prefs(cx, |p| p.hist = !p.hist)),
                ))
                .child(
                    chip("pref-solo", "一度に 1 つのパネルを開く", p.solo).on_click(
                        cx.listener(|v, _, _, cx| v.set_prefs(cx, |p| p.solo = !p.solo)),
                    ),
                )
                .into_any_element(),
            label("キャッシュ").into_any_element(),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(div().flex_1().text_sm().child(cache))
                .child(button("cache-clear", "消去", false).on_click(cx.listener(
                    |v, _, _, cx| {
                        match v.s.cached_bytes(true) {
                            Ok(r) => {
                                if let Some(Dialog::Prefs { cache, .. }) = &mut v.dialog {
                                    *cache = size_text(&r);
                                }
                            }
                            Err(e) => v.toast(e.to_string()),
                        }
                        cx.notify();
                    },
                )))
                .into_any_element(),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("Immich から取得した原本と AI の結果を消去します。編集設定と追加した写真は残ります。")
                .into_any_element(),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .mt_2()
                .child(format!("Lumen {}", env!("CARGO_PKG_VERSION")))
                .into_any_element(),
            self.close_row(cx),
        ]
    }

    fn close_row(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .mt_3()
            .child(div().flex_1())
            .child(
                button("dialog-close", "閉じる", true).on_click(cx.listener(|v, _, _, cx| {
                    v.dialog = None;
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    pub(super) fn help_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows: Vec<AnyElement> = [
            "上部の「Immich に接続」からサーバーに接続します。「写真を追加」またはドラッグ＆ドロップで、この PC の写真も編集できます。",
            "スライダー名をダブルクリックすると、その項目だけが初期値に戻ります。",
            "調整はこの PC に自動保存され、バージョンと履歴で Immich に設定を保存できます。編集後の写真は「書き出し」から別画像として保存します。",
        ]
        .into_iter()
        .map(|t| div().text_sm().py_1().child(t).into_any_element())
        .collect();
        for (name, key) in KEYS {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .text_sm()
                    .py(px(2.))
                    .child(div().flex_1().child(name))
                    .child(
                        div()
                            .text_color(rgb(TEXT()))
                            .font_family("monospace")
                            .child(key),
                    )
                    .into_any_element(),
            );
        }
        rows.push(self.close_row(cx));
        rows
    }

    /// Single keys, as in the browser. Nothing fires while a
    /// field has the keyboard or a dialog is open.
    pub(super) fn on_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.typing(window, cx) {
            return;
        }
        let k = &ev.keystroke;
        let m = k.modifiers;
        if m.secondary(cx) && m.shift && k.key == "e" {
            self.open_export(window, cx);
            return;
        }
        // Ctrl+K: the search field, as in the browser.
        if m.secondary(cx) && !m.shift && !m.alt && k.key == "k" {
            self.show_library = true;
            self.query_input
                .update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if m.control || m.platform || m.alt || m.function {
            return;
        }
        let key = k.key.as_str();
        let has = self.photo.is_some();
        match key {
            "d" if m.shift && self.tool == Tool::Grade && has => self.toggle_grade_view(false),
            "h" if m.shift && self.tool == Tool::Grade && has => self.toggle_grade_view(true),
            "d" if has => {
                self.grid = false;
                self.follow = true;
            }
            "e" => self.show_tool(Tool::Edit),
            "c" => self.show_tool(Tool::Crop),
            "h" => self.show_tool(Tool::Heal),
            "m" => self.show_tool(Tool::Mask),
            "i" => self.show_tool(Tool::Info),
            "r" => self.show_tool(Tool::Presets),
            "b" => self.show_tool(Tool::History),
            "p" => self.show_library = !self.show_library,
            "\\" | "y" => self.toggle_before(),
            "space" => self.toggle_zoom(None),
            "j" => self.toggle_peaking(cx),
            "q" => self.toggle_cull(),
            "n" => self.toggle_pair(),
            "[" if self.pair.is_some() => self.move_pair(-1),
            "]" if self.pair.is_some() => self.move_pair(1),
            "[" | "]" | "delete" | "backspace" if self.draw_key(key, window, cx) => {}
            "z" | "x" | "u" if has => {
                let flag = match key {
                    "z" => 1,
                    "x" => -1,
                    _ => 0,
                };
                self.rate_and_move("flag", flag, m.shift);
            }
            "0" | "1" | "2" | "3" | "4" | "5" if has => {
                let n: i64 = key.parse().unwrap_or(0);
                self.rate_and_move("rating", n, m.shift);
            }
            "6" | "7" | "8" | "9" if has => {
                let l: i64 = key.parse::<i64>().unwrap_or(6) - 6;
                self.rate_and_move("label", l, m.shift);
            }
            "f" | "tab" => self.clean = !self.clean,
            "/" => self.strip = !self.strip,
            "v" if has => {
                let bw = self.photo.as_ref().is_some_and(|p| p.edits["bw"] == true);
                self.patch("白黒", window, cx, |e| {
                    if bw {
                        e.remove("bw");
                    } else {
                        e.insert("bw".into(), json!(true));
                    }
                });
            }
            _ => return,
        }
        cx.notify();
    }

    fn show_tool(&mut self, tool: Tool) {
        if self.photo.is_none() {
            return;
        }
        self.grid = false;
        self.set_tool(tool);
    }

    /// True while a text field or a dialog has the keyboard.
    pub(super) fn typing(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.dialog.is_some()
            || self.naming.is_some()
            || gpui::Focusable::focus_handle(self.query_input.read(cx), cx).is_focused(window)
            || self.meta.focused(window, cx)
            || self.fx.focused(window, cx)
            || self.draw.focused(window, cx)
            || self.color_focused(window, cx)
            || self.number_focused(window, cx)
    }
}
