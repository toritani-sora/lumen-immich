//! Dialogs of the GPUI editor: Immich connection and export; adding photos
//! from files or by dropping them on the window. Options and texts follow
//! the browser.
use super::develop::spec;
use super::{DIM, LINE, Lumen, Msg, PANEL, TEXT, button, text};
use crate::photo::Export;
use anyhow::{Result, ensure};
use gpui::{
    AnyElement, Context, Entity, PathPromptOptions, SharedString, Window, div, prelude::*, px, rgb,
    rgba,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use serde_json::{Value as V, json};
use std::path::PathBuf;

pub(super) const FORMATS: [(&str, &str); 6] = [
    ("jpg", "JPEG"),
    ("tif", "TIFF 16 bit"),
    ("tif32", "TIFF 32 bit 浮動小数点"),
    ("png", "PNG 16 bit"),
    ("webp", "WebP"),
    ("original", "オリジナル（未編集）"),
];
pub(super) const RATIOS: [(&str, &str); 9] = [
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
pub(super) const EDGES: [u32; 8] = [0, 4096, 2560, 2048, 1920, 1600, 1350, 1080];
pub(super) const LIMITS: [u32; 5] = [300, 500, 1024, 2048, 5000];
/// (name, edge, ratio, max KB, quality)
pub(super) const PRESETS: [(&str, u32, &str, u32, u8); 7] = [
    ("フルサイズ JPEG", 0, "off", 0, 94),
    ("正方形 1080", 1080, "1:1", 0, 94),
    ("縦長投稿 1080×1350", 1350, "4:5", 0, 94),
    ("ストーリー 1080×1920", 1920, "9:16", 0, 94),
    ("横長 1920×1080", 1920, "16:9", 0, 94),
    ("メール用 1,024 KB", 2048, "off", 1024, 90),
    ("フルサイズ TIFF", 0, "off", 0, 94),
];
pub(super) const PHOTO_EXTENSIONS: [&str; 27] = [
    "jpg", "jpeg", "png", "tif", "tiff", "webp", "heic", "heif", "hif", "avif", "jxl", "dng",
    "arw", "cr2", "cr3", "nef", "nrw", "rw2", "orf", "raf", "pef", "srw", "raw", "3fr", "iiq",
    "rwl", "bmp",
];

#[derive(Clone)]
pub(super) struct ExportOptions {
    pub(super) format: &'static str,
    pub(super) edge: u32,
    pub(super) metadata: bool,
    pub(super) limit: bool,
    pub(super) max_kb: u32,
    pub(super) ratio: &'static str,
    /// Frame colour when not typed in.
    pub(super) color: String,
    pub(super) custom_edge: bool,
    pub(super) custom_kb: bool,
    pub(super) custom_color: bool,
    /// The preset name field is open.
    pub(super) naming: bool,
    pub(super) message: String,
    pub(super) upload: bool,
    pub(super) album: String,
}

pub(super) enum Dialog {
    Connect {
        url: Entity<InputState>,
        key: Entity<InputState>,
        remember: bool,
        error: String,
    },
    Export(ExportOptions),
    PasteOptions {
        checked: Vec<bool>,
    },
    Offset,
    UndoBatch,
    Merge {
        mode: usize,
        deghost: usize,
        projection: usize,
    },
    Prefs {
        cache: String,
        /// Hex fields for the UI colours, in theme::FIELDS order.
        colors: Vec<Entity<InputState>>,
        /// My colours (マイカラー), shared with the browser via the server.
        palettes: Vec<serde_json::Value>,
        my_name: Entity<InputState>,
    },
    Help,
    Filter,
    Phone(super::phone::PhoneDialog),
    Workspaces(super::workspaces::WorkspaceDialog),
}

fn option_row(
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

fn field(name: &'static str, body: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .py_1()
        .child(div().text_xs().text_color(rgb(DIM())).child(name))
        .child(body)
        .into_any_element()
}

/// A short typed value with its unit.
fn px_field(state: &Entity<InputState>, unit: &'static str) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(div().w(px(140.)).child(Input::new(state).small()))
        .child(div().text_xs().text_color(rgb(DIM())).child(unit))
        .into_any_element()
}

fn wrap() -> gpui::Div {
    div().flex().flex_row().flex_wrap().gap_1()
}

impl Lumen {
    pub(super) fn open_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = text(&self.status, "url");
        let url = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("https://immich.example.com");
            s.set_value(&current, window, cx);
            s
        });
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("API キー")
        });
        self.dialog = Some(Dialog::Connect {
            url,
            key,
            remember: true,
            error: String::new(),
        });
        cx.notify();
    }

    pub(super) fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.photo.is_none() {
            self.toast("書き出す写真を選んでください。");
            return;
        }
        self.ui_values.insert("ui.quality".into(), 94.);
        self.ui_values.insert("ui.padding".into(), 4.);
        self.load_export_presets();
        let i = &self.export_inputs;
        let (e, k, c, n) = (
            i.edge.clone(),
            i.kb.clone(),
            i.color.clone(),
            i.name.clone(),
        );
        self.set_input(&e, "1200".into(), window, cx);
        self.set_input(&k, "1024".into(), window, cx);
        self.set_input(&c, "#ffffff".into(), window, cx);
        self.set_input(&n, String::new(), window, cx);
        self.dialog = Some(Dialog::Export(ExportOptions {
            format: "jpg",
            edge: 0,
            metadata: false,
            limit: false,
            max_kb: 1024,
            ratio: "off",
            color: "#ffffff".into(),
            custom_edge: false,
            custom_kb: false,
            custom_color: false,
            naming: false,
            message: String::new(),
            upload: false,
            album: self.album.clone(),
        }));
        cx.notify();
    }

    fn export_ids(&self) -> Vec<String> {
        if self.selected.len() > 1 {
            // Keep the library order.
            self.items
                .iter()
                .map(|v| text(v, "id"))
                .filter(|id| self.selected.contains(id))
                .collect()
        } else {
            self.photo.iter().map(|p| p.id.clone()).collect()
        }
    }

    fn run_export(&mut self, o: ExportOptions, cx: &mut Context<Self>) {
        self.flush_save();
        let ids = self.export_ids();
        if ids.is_empty() || ids.len() > 80 {
            self.toast("書き出しは 1 〜 80 枚です。");
            return;
        }
        let (edge, max_kb, color) = match self.export_values(&o, cx) {
            Ok(v) => v,
            Err(e) => {
                if let Some(Dialog::Export(d)) = &mut self.dialog {
                    d.message = e;
                }
                return;
            }
        };
        let quality = self.ui_values.get("ui.quality").copied().unwrap_or(94.) as u8;
        let padding = self.ui_values.get("ui.padding").copied().unwrap_or(4.);
        let multiple = ids.len() > 1;
        let mut data = json!({
            "ids": ids, "format": o.format, "upload": o.upload, "album": o.album,
            "quality": quality, "edge": edge,
            "metadata": o.format == "jpg" && o.metadata,
            "maxKB": if o.format == "jpg" && o.limit { max_kb } else { 0 },
        });
        if o.ratio != "off" && o.format != "original" {
            data["frame"] = json!({
                "ratio": o.ratio,
                "color": color,
                "padding": padding,
            });
        }
        self.dialog = None;
        if o.upload {
            self.start_export(data, None);
            return;
        }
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
                let ext = if o.format == "tif32" { "tif" } else { o.format };
                format!("{stem}-Lumen.{ext}")
            }
        };
        let dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .map(|h| {
                let d = h.join("Downloads");
                if d.is_dir() { d } else { h }
            })
            .unwrap_or_else(|| self.s.home.clone());
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |v, cx| {
                    v.start_export(data, Some(path));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_export(&mut self, data: V, target: Option<PathBuf>) {
        let upload = target.is_none();
        self.busy = Some(if upload {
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
                        "書き出しが完了しました　{}（{kb:.1} KB）",
                        to.file_name().and_then(|n| n.to_str()).unwrap_or("")
                    ))
                }
            });
            Msg::Done(result)
        });
    }

    pub(super) fn import(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("写真を追加".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |v, cx| {
                    v.add_files(paths);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn add_files(&mut self, files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files
            .into_iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| PHOTO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
            })
            .collect();
        if files.is_empty() {
            self.toast("追加できる写真がありません。");
            return;
        }
        self.busy = Some(format!("{} 枚を追加しています", files.len()));
        let s = self.s.clone();
        self.job(move || {
            let results = files
                .into_iter()
                .map(|path| -> Result<V> {
                    let name = crate::photo::filename(
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("image"),
                    );
                    let ext = crate::library::extension(&name);
                    ensure!(
                        crate::library::valid_extension(&ext),
                        "未対応の写真形式です: {name}"
                    );
                    // retain() moves its input, so it receives a copy.
                    let dir = tempfile::TempDir::new_in(&s.home)?;
                    let tmp = dir.path().join(format!("input.{ext}"));
                    std::fs::copy(&path, &tmp)?;
                    s.retain(&tmp, &name)
                })
                .collect();
            Msg::Imported(results)
        });
    }

    pub(super) fn on_imported(&mut self, results: Vec<Result<V>>) {
        self.busy = None;
        let ok = results.iter().filter(|r| r.is_ok()).count();
        if let Some(Err(e)) = results.iter().find(|r| r.is_err()) {
            self.toast(format!(
                "{ok} 枚を追加しました。読み込めない写真があります: {e}"
            ));
        } else {
            self.toast(format!("{ok} 枚の写真を追加しました"));
        }
        let s = self.s.clone();
        self.job(move || Msg::Status(s.status()));
        self.source.clear();
        self.set_source("local", "");
    }

    pub(super) fn on_connected(&mut self, r: Result<V>) {
        self.busy = None;
        match r {
            Ok(v) => {
                let connected = v["connected"] == true;
                self.dialog = None;
                self.toast(if connected {
                    "Immich に接続しました"
                } else {
                    "Immich との接続を解除しました"
                });
                self.thumbs.clear();
                let s = self.s.clone();
                self.job(move || Msg::Status(s.status()));
                if connected {
                    self.set_source("cloud", "");
                }
            }
            Err(e) => {
                if let Some(Dialog::Connect { error, .. }) = &mut self.dialog {
                    *error = e.to_string();
                } else {
                    self.toast(e.to_string())
                }
            }
        }
    }

    fn connect_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Connect {
            url,
            key,
            remember,
            error,
        }) = &self.dialog
        else {
            return Vec::new();
        };
        let (url, key, remember, error) = (url.clone(), key.clone(), *remember, error.clone());
        let connected = self.status["connected"] == true;
        let mut rows = vec![
            field("サーバーの URL", Input::new(&url)),
            field("API キー", Input::new(&key)),
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("Immich の「アカウント設定 → API キー」で作成したキーを入力します。")
                .into_any_element(),
            option_row("connect-remember", "この PC に保存する", remember)
                .w(px(140.))
                .mt_1()
                .on_click(cx.listener(|v, _, _, cx| {
                    if let Some(Dialog::Connect { remember, .. }) = &mut v.dialog {
                        *remember = !*remember;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        ];
        if !error.is_empty() {
            rows.push(
                div()
                    .text_sm()
                    .text_color(rgb(0xff786e))
                    .child(error)
                    .into_any_element(),
            );
        }
        let mut buttons = div().flex().flex_row().gap_2().mt_3();
        if connected {
            buttons = buttons.child(button("disconnect", "接続を解除", false).on_click(
                cx.listener(|v, _, _, cx| {
                    let s = v.s.clone();
                    v.busy = Some("切断しています".into());
                    v.job(move || Msg::Connected(s.disconnect()));
                    cx.notify();
                }),
            ));
        }
        buttons = buttons
            .child(div().flex_1())
            .child(
                button("dialog-close", "閉じる", false).on_click(cx.listener(|v, _, _, cx| {
                    v.dialog = None;
                    cx.notify();
                })),
            )
            .child(
                button("connect", "接続", true).on_click(cx.listener(move |v, _, _, cx| {
                    let u = url.read(cx).value().trim().to_owned();
                    let k = key.read(cx).value().trim().to_owned();
                    if u.is_empty() || k.is_empty() {
                        if let Some(Dialog::Connect { error, .. }) = &mut v.dialog {
                            *error = "URL と API キーを入力してください。".into();
                        }
                        cx.notify();
                        return;
                    }
                    let s = v.s.clone();
                    let body = json!({"url": u, "key": k, "remember": remember});
                    v.busy = Some("接続しています".into());
                    v.job(move || Msg::Connected(s.connect(&body)));
                    cx.notify();
                })),
            );
        rows.push(buttons.into_any_element());
        rows
    }

    pub(super) fn export_change(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ExportOptions),
    ) {
        if let Some(Dialog::Export(o)) = &mut self.dialog {
            f(o);
        }
        cx.notify();
    }

    fn export_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Export(o)) = &self.dialog else {
            return Vec::new();
        };
        let o = o.clone();
        let n = self.export_ids().len();
        let can_push = self.status["connected"] == true && n == 1;
        let mut rows = vec![
            div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child(if n > 1 {
                    format!("{n} 枚を ZIP に保存します")
                } else {
                    self.photo
                        .as_ref()
                        .map(|p| text(&p.v, "name"))
                        .unwrap_or_default()
                })
                .into_any_element(),
        ];
        let mut presets = wrap();
        for (i, (name, edge, ratio, kb, q)) in PRESETS.into_iter().enumerate() {
            presets = presets.child(option_row(format!("ex-preset-{i}"), name, false).on_click(
                cx.listener(move |v, _, window, cx| {
                    v.ui_values.insert("ui.quality".into(), q as f32);
                    v.ui_values
                        .insert("ui.padding".into(), if ratio == "4:5" { 4. } else { 0. });
                    v.sync_sliders(window, cx);
                    v.export_change(cx, |o| {
                        o.format = if name.contains("TIFF") { "tif" } else { "jpg" };
                        o.edge = edge;
                        o.ratio = RATIOS.iter().find(|r| r.0 == ratio).map_or("off", |r| r.0);
                        o.limit = kb > 0;
                        if kb > 0 {
                            o.max_kb = kb;
                        }
                        o.color = if ratio == "9:16" || ratio == "16:9" {
                            "#171717".into()
                        } else {
                            "#ffffff".into()
                        };
                        o.custom_edge = false;
                        o.custom_kb = false;
                        o.custom_color = false;
                        o.message.clear();
                    });
                }),
            ));
        }
        for (i, (name, value)) in self.export_presets.clone().into_iter().enumerate() {
            presets = presets.child(
                div()
                    .flex()
                    .flex_row()
                    .child(
                        option_row(format!("ex-user-{i}"), name, false)
                            .rounded_r_none()
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.apply_export_preset(&value, window, cx)
                            })),
                    )
                    .child(
                        option_row(format!("ex-user-del-{i}"), "×", false)
                            .rounded_l_none()
                            .text_color(rgb(DIM()))
                            .on_click(
                                cx.listener(move |v, _, _, cx| v.delete_export_preset(i, cx)),
                            ),
                    ),
            );
        }
        presets = presets.child(
            option_row("ex-user-add", "＋ 現在の設定を保存", o.naming).on_click(cx.listener(
                |v, _, window, cx| {
                    let name = v.export_inputs.name.clone();
                    v.export_change(cx, |o| o.naming = !o.naming);
                    name.update(cx, |s, cx| s.focus(window, cx));
                },
            )),
        );
        rows.push(field("プリセット", presets));
        if o.naming {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.export_inputs.name).small()),
                    )
                    .child(
                        button("ex-user-save", "保存", true)
                            .on_click(cx.listener(|v, _, _, cx| v.save_export_preset(cx))),
                    )
                    .into_any_element(),
            );
        }
        let mut dest = wrap().child(
            option_row("ex-local", "この PC に保存", !o.upload)
                .on_click(cx.listener(|v, _, _, cx| v.export_change(cx, |o| o.upload = false))),
        );
        if can_push {
            dest = dest.child(
                option_row("ex-cloud", "Immich に別画像として保存", o.upload).on_click(
                    cx.listener(|v, _, _, cx| {
                        v.export_change(cx, |o| {
                            o.upload = true;
                            if o.format == "original" {
                                o.format = "jpg";
                            }
                        })
                    }),
                ),
            );
        }
        rows.push(field("保存先", dest));
        if o.upload {
            let mut albums = wrap().child(
                option_row("ex-album-none", "ライブラリのみ", o.album.is_empty())
                    .on_click(cx.listener(|v, _, _, cx| v.export_change(cx, |o| o.album.clear()))),
            );
            for a in self.albums.clone() {
                let id = text(&a, "id");
                let on = o.album == id;
                albums = albums.child(
                    option_row(format!("ex-album-{id}"), text(&a, "name"), on).on_click(
                        cx.listener(move |v, _, _, cx| {
                            let id = id.clone();
                            v.export_change(cx, |o| o.album = id)
                        }),
                    ),
                );
            }
            rows.push(field("アルバム", albums));
        }
        let mut formats = wrap();
        for (k, name) in FORMATS {
            if k == "original" && o.upload {
                continue;
            }
            formats = formats.child(
                option_row(format!("ex-fmt-{k}"), name, o.format == k).on_click(
                    cx.listener(move |v, _, _, cx| v.export_change(cx, |o| o.format = k)),
                ),
            );
        }
        rows.push(field("ファイル形式", formats));
        if o.format != "original" {
            let mut edges = wrap();
            for e in EDGES {
                let name = if e == 0 {
                    "フルサイズ".to_owned()
                } else {
                    format!("{e} px")
                };
                edges = edges.child(
                    option_row(format!("ex-edge-{e}"), name, !o.custom_edge && o.edge == e)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.export_change(cx, |o| {
                                o.edge = e;
                                o.custom_edge = false;
                            })
                        })),
                );
            }
            edges = edges.child(
                option_row("ex-edge-custom", "カスタム…", o.custom_edge).on_click(
                    cx.listener(|v, _, _, cx| v.export_change(cx, |o| o.custom_edge = true)),
                ),
            );
            rows.push(field("長辺のサイズ", edges));
            if o.custom_edge {
                rows.push(px_field(&self.export_inputs.edge, "px"));
            }
            let mut ratios = wrap();
            for (k, name) in RATIOS {
                ratios = ratios.child(
                    option_row(format!("ex-ratio-{k}"), name, o.ratio == k).on_click(
                        cx.listener(move |v, _, _, cx| v.export_change(cx, |o| o.ratio = k)),
                    ),
                );
            }
            rows.push(field("余白を含む縦横比", ratios));
            if o.ratio != "off" {
                rows.push(self.slider(spec("ui.padding", "最小余白 %", 0., 25., 0.5, 4.), cx));
                rows.push(field(
                    "余白の色",
                    wrap()
                        .child(
                            option_row("ex-white", "白", !o.custom_color && o.color == "#ffffff")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.export_change(cx, |o| {
                                        o.color = "#ffffff".into();
                                        o.custom_color = false;
                                    })
                                })),
                        )
                        .child(
                            option_row("ex-black", "黒", !o.custom_color && o.color == "#171717")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.export_change(cx, |o| {
                                        o.color = "#171717".into();
                                        o.custom_color = false;
                                    })
                                })),
                        )
                        .child(option_row("ex-color", "指定…", o.custom_color).on_click(
                            cx.listener(|v, _, _, cx| {
                                v.export_change(cx, |o| o.custom_color = true)
                            }),
                        )),
                ));
                if o.custom_color {
                    rows.push(px_field(&self.export_inputs.color, ""));
                }
            }
            if o.format == "jpg" || o.format == "webp" {
                rows.push(self.slider(
                    spec(
                        "ui.quality",
                        if o.limit { "画質の上限" } else { "画質" },
                        1.,
                        100.,
                        1.,
                        94.,
                    ),
                    cx,
                ));
            }
            if o.format == "jpg" {
                let mut limits =
                    wrap().child(option_row("ex-nolimit", "上限なし", !o.limit).on_click(
                        cx.listener(|v, _, _, cx| v.export_change(cx, |o| o.limit = false)),
                    ));
                for kb in LIMITS {
                    limits = limits.child(
                        option_row(
                            format!("ex-kb-{kb}"),
                            format!("{kb} KB"),
                            o.limit && !o.custom_kb && o.max_kb == kb,
                        )
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.export_change(cx, |o| {
                                o.limit = true;
                                o.max_kb = kb;
                                o.custom_kb = false;
                            })
                        })),
                    );
                }
                limits = limits.child(
                    option_row("ex-kb-custom", "カスタム…", o.limit && o.custom_kb).on_click(
                        cx.listener(|v, _, _, cx| {
                            v.export_change(cx, |o| {
                                o.limit = true;
                                o.custom_kb = true;
                            })
                        }),
                    ),
                );
                rows.push(field("1 枚の容量上限", limits));
                if o.limit && o.custom_kb {
                    rows.push(px_field(&self.export_inputs.kb, "KB"));
                }
                rows.push(
                    option_row("ex-meta", "基本情報を含める（位置情報は除く）", o.metadata)
                        .mt_1()
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.export_change(cx, |o| o.metadata = !o.metadata)
                        }))
                        .into_any_element(),
                );
            }
        }
        if !o.message.is_empty() {
            rows.push(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(0xe8a87c))
                    .child(o.message.clone())
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .mt_3()
                .child(div().flex_1())
                .child(
                    button("dialog-close", "キャンセル", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.dialog = None;
                            cx.notify();
                        },
                    )),
                )
                .child(button("export-go", "書き出し", true).on_click(cx.listener(
                    move |v, _, _, cx| {
                        if let Some(Dialog::Export(o)) = &v.dialog {
                            let o = o.clone();
                            v.run_export(o, cx);
                        }
                        cx.notify();
                    },
                )))
                .into_any_element(),
        );
        rows
    }

    /// The open dialog over the window, if any.
    pub(super) fn dialog_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, body) = match self.dialog.as_ref()? {
            Dialog::Connect { .. } => ("Immich に接続", self.connect_body(cx)),
            Dialog::Export(_) => ("写真の書き出し", self.export_body(cx)),
            Dialog::PasteOptions { .. } => ("項目を選んで貼り付け", self.paste_options_body(cx)),
            Dialog::Offset => ("露光量をまとめて加減", self.offset_body(cx)),
            Dialog::UndoBatch => ("一括編集を取り消す", self.undo_batch_body(cx)),
            Dialog::Merge { .. } => ("写真を結合", self.merge_body(cx)),
            Dialog::Prefs { .. } => ("環境設定", self.prefs_body(cx)),
            Dialog::Help => ("Lumen の使い方", self.help_body(cx)),
            Dialog::Filter => ("詳細フィルター", self.filter_body(cx)),
            Dialog::Phone(_) => ("Android と接続", self.phone_body(cx)),
            Dialog::Workspaces(_) => ("ワークスペース", self.workspaces_body(cx)),
        };
        Some(
            div()
                .id("dialog-layer")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000099))
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                // Clicks stop here and do not reach the editor below.
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("dialog")
                        .w(px(480.))
                        .max_h(px(720.))
                        .overflow_y_scroll()
                        .p_4()
                        .rounded_lg()
                        .bg(rgb(PANEL()))
                        .border_1()
                        .border_color(rgb(LINE()))
                        // Glass: a rounded smoked-glass sheet like the panels.
                        .map(|d| {
                            if super::theme::STYLE_NOW() == super::theme::GLASS {
                                super::theme::card(d)
                                    .rounded(px(26.))
                                    .p_5()
                                    .bg(super::theme::glass_sheet())
                            } else {
                                d
                            }
                        })
                        .text_color(rgb(TEXT()))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(title),
                        )
                        .children(body),
                )
                .into_any_element(),
        )
    }
}
