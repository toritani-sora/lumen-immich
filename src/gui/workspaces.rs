//! ワークスペース: named window layouts, shared with the browser through the
//! library (`workspaces.json`). Applying one sets the library and filmstrip,
//! grid or detail, the tool, the open panels, the panel width and the scope.
use super::dialogs::Dialog;
use super::tools::Tool;
use super::{DIM, Lumen, Msg, button, text};
use gpui::{AnyElement, Context, Entity, SharedString, Window, div, prelude::*, rgb};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use serde_json::{Value as V, json};

const TOOLS: [(Tool, &str); 8] = [
    (Tool::Edit, "edit"),
    (Tool::Presets, "presets"),
    (Tool::Crop, "crop"),
    (Tool::Heal, "heal"),
    (Tool::Mask, "mask"),
    (Tool::Grade, "grade"),
    (Tool::History, "history"),
    (Tool::Info, "info"),
];
const SECTIONS: [&str; 11] = [
    "light", "color", "mixer", "point", "grading", "effects", "glow", "detail", "optics", "blur",
    "geometry",
];
const WIDTHS: [f32; 4] = [0., 270., 305., 355.];

pub(super) struct WorkspaceDialog {
    pub name: Entity<InputState>,
    pub error: String,
}

impl Lumen {
    pub(super) fn current_layout(&self) -> V {
        let tool = TOOLS
            .iter()
            .find(|t| t.0 == self.tool)
            .map_or("edit", |t| t.1);
        let sections: Vec<&str> = SECTIONS
            .iter()
            .copied()
            .filter(|s| self.sections.contains(s))
            .collect();
        let width = if WIDTHS.contains(&self.prefs.width) {
            self.prefs.width as u64
        } else {
            0
        };
        json!({"library": self.show_library, "strip": self.strip, "grid": self.grid,
            "tool": tool, "sections": sections, "width": width, "scope": self.scope})
    }

    pub(super) fn apply_layout(&mut self, l: &V, name: &str) {
        self.show_library = l["library"] != false;
        self.strip = l["strip"] != false;
        self.scope = l["scope"] == true;
        if let Some(list) = l["sections"].as_array() {
            self.sections = SECTIONS
                .iter()
                .copied()
                .filter(|s| list.iter().any(|x| x == s))
                .collect();
        }
        let width = l["width"].as_f64().unwrap_or(0.) as f32;
        if WIDTHS.contains(&width) && self.prefs.width != width {
            self.prefs.width = width;
            self.prefs.save(&self.s.home);
        }
        let tool = TOOLS
            .iter()
            .find(|t| l["tool"] == t.1)
            .map_or(Tool::Edit, |t| t.0);
        self.grid = l["grid"] == true;
        if !self.grid {
            self.set_tool(tool);
            self.follow = true;
        }
        self.workspace = name.to_owned();
        self.toast(format!("ワークスペース「{name}」"));
    }

    pub(super) fn load_workspaces(&self, body: Option<V>) {
        let s = self.s.clone();
        self.job(move || Msg::Workspaces(s.workspaces(body.as_ref())));
    }

    pub(super) fn open_workspaces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("名前"));
        self.dialog = Some(Dialog::Workspaces(WorkspaceDialog {
            name,
            error: String::new(),
        }));
        self.load_workspaces(None);
        cx.notify();
    }

    pub(super) fn on_workspaces(&mut self, result: anyhow::Result<V>) {
        match result {
            Ok(v) => self.workspaces = v.as_array().cloned().unwrap_or_default(),
            Err(e) => {
                if let Some(Dialog::Workspaces(d)) = &mut self.dialog {
                    d.error = e.to_string();
                } else {
                    self.toast(e.to_string());
                }
            }
        }
    }

    pub(super) fn workspaces_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Workspaces(d)) = &self.dialog else {
            return vec![];
        };
        let (name, error) = (d.name.clone(), d.error.clone());
        let mut rows: Vec<AnyElement> = vec![];
        for (i, w) in self.workspaces.iter().enumerate() {
            let title = text(w, "name");
            let builtin = w["builtin"] == true;
            let on = self.workspace == title;
            let layout = w["layout"].clone();
            let (apply_name, delete_name) = (title.clone(), title.clone());
            let mut row = div().flex().flex_row().items_center().gap_2().child(
                button(SharedString::from(format!("ws-{i}")), title, on)
                    .flex_1()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.dialog = None;
                        v.apply_layout(&layout, &apply_name);
                        if v.scope {
                            v.refresh_overlay(cx);
                        }
                        cx.notify();
                    })),
            );
            if !builtin {
                row = row.child(
                    button(SharedString::from(format!("ws-del-{i}")), "削除", false).on_click(
                        cx.listener(move |v, _, _, cx| {
                            if v.workspace == delete_name {
                                v.workspace.clear();
                            }
                            v.load_workspaces(Some(json!({"name": delete_name, "delete": true})));
                            cx.notify();
                        }),
                    ),
                );
            }
            rows.push(row.into_any_element());
        }
        if self.workspaces.is_empty() {
            rows.push(
                div()
                    .text_sm()
                    .text_color(rgb(DIM()))
                    .child("読み込んでいます")
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .mt_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(rgb(DIM())).child("現在の配置を保存"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&name).small()))
                        .child(button("ws-save", "保存", true).on_click(cx.listener(
                            move |v, _, _, cx| {
                                let typed = name.read(cx).value().trim().to_owned();
                                if typed.is_empty() {
                                    if let Some(Dialog::Workspaces(d)) = &mut v.dialog {
                                        d.error = "ワークスペース名を確認してください。".into();
                                    }
                                } else {
                                    let layout = v.current_layout();
                                    v.workspace = typed.clone();
                                    v.load_workspaces(Some(json!({"name": typed, "layout": layout})));
                                    v.toast(format!("ワークスペース「{typed}」を保存しました"));
                                }
                                cx.notify();
                            },
                        ))),
                )
                .child(div().text_xs().text_color(rgb(DIM())).child(
                    "ライブラリとフィルムストリップの表示、グリッド、開いているツールとパネル、パネル幅を保存します。アプリとブラウザ版で共有されます。",
                ))
                .into_any_element(),
        );
        if !error.is_empty() {
            rows.push(
                div()
                    .text_sm()
                    .text_color(rgb(0xff8a80))
                    .child(error)
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .mt_2()
                .child(div().flex_1())
                .child(
                    button("dialog-close", "閉じる", false).on_click(cx.listener(|v, _, _, cx| {
                        v.dialog = None;
                        cx.notify();
                    })),
                )
                .into_any_element(),
        );
        rows
    }
}
