//! The free-entry fields of the export dialog (long edge, size limit, frame
//! colour) and export presets saved on this computer.

use super::Lumen;
use super::dialogs::{Dialog, ExportOptions, RATIOS};
use gpui::{AppContext, Context, Entity, Window};
use gpui_component::input::InputState;
use serde_json::{Value as V, json};

const FILE: &str = "native-export-presets.json";
const MAX_PRESETS: usize = 50;

pub(super) struct ExportInputs {
    pub(super) edge: Entity<InputState>,
    pub(super) kb: Entity<InputState>,
    pub(super) color: Entity<InputState>,
    pub(super) name: Entity<InputState>,
}

impl ExportInputs {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Lumen>) -> Self {
        Self {
            edge: cx.new(|cx| InputState::new(window, cx).placeholder("16 〜 32000")),
            kb: cx.new(|cx| InputState::new(window, cx).placeholder("100 〜 50000")),
            color: cx.new(|cx| InputState::new(window, cx).placeholder("#ffffff")),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("新しいプリセットの名前")),
        }
    }
}

/// A colour written as #rgb or #rrggbb.
pub(super) fn valid_color(s: &str) -> bool {
    let h = s.strip_prefix('#').unwrap_or("");
    (h.len() == 3 || h.len() == 6) && h.chars().all(|c| c.is_ascii_hexdigit())
}

impl Lumen {
    fn input_text(&self, e: &Entity<InputState>, cx: &Context<Self>) -> String {
        e.read(cx).value().trim().to_owned()
    }

    pub(super) fn set_input(
        &self,
        e: &Entity<InputState>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        e.update(cx, |s, cx| s.set_value(value, window, cx));
    }

    pub(super) fn load_export_presets(&mut self) {
        self.export_presets = std::fs::read(self.s.home.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<(String, V)>>(&b).ok())
            .unwrap_or_default();
    }

    fn store_export_presets(&self) {
        if let Ok(b) = serde_json::to_vec(&self.export_presets) {
            let _ = std::fs::write(self.s.home.join(FILE), b);
        }
    }

    /// The edge, size limit and colour the dialog asks for, checked as the
    /// browser checks them.
    pub(super) fn export_values(
        &self,
        o: &ExportOptions,
        cx: &Context<Self>,
    ) -> Result<(u32, u32, String), String> {
        let edge = if o.custom_edge {
            match self.input_text(&self.export_inputs.edge, cx).parse::<u32>() {
                Ok(n) if (16..=32000).contains(&n) => n,
                _ => return Err("長辺は 16 ～ 32,000 px の整数で入力してください。".into()),
            }
        } else {
            o.edge
        };
        let kb = if o.custom_kb {
            match self.input_text(&self.export_inputs.kb, cx).parse::<u32>() {
                Ok(n) if (100..=50000).contains(&n) => n,
                _ => {
                    return Err("容量の上限は 100 ～ 50,000 KB の整数で入力してください。".into());
                }
            }
        } else {
            o.max_kb
        };
        let color = if o.custom_color {
            let c = self.input_text(&self.export_inputs.color, cx);
            if !valid_color(&c) {
                return Err("余白の色は #ffffff の形で入力してください。".into());
            }
            c
        } else {
            o.color.clone()
        };
        Ok((edge, kb, color))
    }

    pub(super) fn save_export_preset(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Export(o)) = &self.dialog else {
            return;
        };
        let o = o.clone();
        let name = self.input_text(&self.export_inputs.name, cx);
        let taken = super::dialogs::PRESETS.iter().any(|p| p.0 == name)
            || self.export_presets.iter().any(|p| p.0 == name);
        let result = if name.is_empty() || taken {
            Err("別のプリセット名を入力してください。".to_owned())
        } else if self.export_presets.len() >= MAX_PRESETS {
            Err("書き出しプリセットは 50 件までです。".to_owned())
        } else if o.format == "original" {
            Err("現像後のファイル形式を選んでください。".to_owned())
        } else {
            self.export_values(&o, cx)
        };
        match result {
            Ok((edge, kb, color)) => {
                let value = json!({
                    "format": o.format,
                    "edge": edge,
                    "quality": self.ui_values.get("ui.quality").copied().unwrap_or(94.),
                    "ratio": o.ratio,
                    "color": color,
                    "padding": self.ui_values.get("ui.padding").copied().unwrap_or(4.),
                    "maxKB": if o.limit { kb } else { 0 },
                });
                self.export_presets.push((name, value));
                self.store_export_presets();
                if let Some(Dialog::Export(o)) = &mut self.dialog {
                    o.naming = false;
                    o.message = "保存先と基本情報を除いて保存しました".into();
                }
            }
            Err(e) => {
                if let Some(Dialog::Export(o)) = &mut self.dialog {
                    o.message = e;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn delete_export_preset(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.export_presets.len() {
            self.export_presets.remove(i);
            self.store_export_presets();
            if let Some(Dialog::Export(o)) = &mut self.dialog {
                o.message = "プリセットを削除しました".into();
            }
        }
        cx.notify();
    }

    pub(super) fn apply_export_preset(
        &mut self,
        v: &V,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let num = |k: &str, d: f64| v[k].as_f64().unwrap_or(d);
        self.ui_values
            .insert("ui.quality".into(), num("quality", 94.) as f32);
        self.ui_values
            .insert("ui.padding".into(), num("padding", 4.) as f32);
        self.sync_sliders(window, cx);
        let edge = num("edge", 0.) as u32;
        let kb = num("maxKB", 0.) as u32;
        let color = v["color"].as_str().unwrap_or("#ffffff").to_owned();
        let custom_edge = edge != 0 && !super::dialogs::EDGES.contains(&edge);
        let custom_kb = kb != 0 && !super::dialogs::LIMITS.contains(&kb);
        let custom_color = color != "#ffffff" && color != "#171717";
        if custom_edge {
            self.set_input(&self.export_inputs.edge, edge.to_string(), window, cx);
        }
        if custom_kb {
            self.set_input(&self.export_inputs.kb, kb.to_string(), window, cx);
        }
        if custom_color {
            self.set_input(&self.export_inputs.color, color.clone(), window, cx);
        }
        let format = super::dialogs::FORMATS
            .iter()
            .find(|f| Some(f.0) == v["format"].as_str() && f.0 != "original")
            .map_or("jpg", |f| f.0);
        let ratio = v["ratio"].as_str().unwrap_or("off");
        self.export_change(cx, |o| {
            o.format = format;
            o.edge = if custom_edge { 0 } else { edge };
            o.custom_edge = custom_edge;
            o.ratio = RATIOS.iter().find(|r| r.0 == ratio).map_or("off", |r| r.0);
            o.limit = kb > 0;
            if kb > 0 && !custom_kb {
                o.max_kb = kb;
            }
            o.custom_kb = custom_kb;
            o.color = if custom_color {
                "#ffffff".into()
            } else {
                color
            };
            o.custom_color = custom_color;
            o.message.clear();
        });
    }
}
