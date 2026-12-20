//! The advanced library filter of the GPUI editor (text, attributes, ranges,
//! dates, lists) and saved filters. The conditions run on the loaded items as in the browser.
use super::dialogs::Dialog;
use super::filter_model::{
    Adv, FACETS, MULTI, RANGES, TEXT_FIELDS, TEXT_MODES, TRIS, facet_name, values_of,
};
use super::{ACCENT, DIM, Lumen, TEXT, button, text};
use gpui::{AnyElement, Context, Entity, SharedString, Window, div, prelude::*, px, rgb};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{Value as V, json};
use std::collections::BTreeMap;

fn chip(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2()
        .py(px(2.))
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

fn heading(t: &'static str) -> AnyElement {
    div()
        .mt_3()
        .mb_1()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(t)
        .into_any_element()
}

impl Lumen {
    pub(super) fn load_filter_presets(&mut self) {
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

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_shown();
        self.follow = true;
        cx.notify();
    }

    fn filter_input(
        &mut self,
        key: String,
        value: String,
        hint: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = hint.to_owned();
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(hint);
            s.set_value(&value, window, cx);
            s
        });
        let k = key.clone();
        cx.subscribe_in(
            &input,
            window,
            move |v: &mut Lumen, input, ev: &InputEvent, _, cx| {
                if !matches!(ev, InputEvent::Change) {
                    return;
                }
                let t = input.read(cx).value().to_string();
                v.filter_typed(&k, t, cx);
            },
        )
        .detach();
        self.filter_inputs.insert(key, input);
    }

    fn filter_typed(&mut self, key: &str, t: String, cx: &mut Context<Self>) {
        match key {
            "text" => self.adv.text = t,
            "from" => self.adv.from = t.trim().to_owned(),
            "to" => self.adv.to = t.trim().to_owned(),
            "name" => return,
            _ => {
                let mut parts = key.splitn(3, ':');
                let (Some("rg"), Some(k), Some(side)) = (parts.next(), parts.next(), parts.next())
                else {
                    return;
                };
                let v = t.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let r = self.adv.rg.entry(k.to_owned()).or_insert((None, None));
                if side == "0" {
                    r.0 = v;
                } else {
                    r.1 = v;
                }
            }
        }
        self.filter_changed(cx);
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_inputs.clear();
        let a = self.adv.clone();
        self.filter_input(
            "text".into(),
            a.text.clone(),
            "文字で絞り込む（-語 で除外）",
            window,
            cx,
        );
        self.filter_input("from".into(), a.from.clone(), "2026-01-01", window, cx);
        self.filter_input("to".into(), a.to.clone(), "2026-12-31", window, cx);
        for (k, _, _) in RANGES {
            let r = a.rg.get(k).copied().unwrap_or((None, None));
            for (side, v) in [(0, r.0), (1, r.1)] {
                let value = v.map(|v| v.to_string()).unwrap_or_default();
                self.filter_input(format!("rg:{k}:{side}"), value, "", window, cx);
            }
        }
        self.filter_input("name".into(), String::new(), "条件の名前", window, cx);
        self.dialog = Some(Dialog::Filter);
        cx.notify();
    }

    fn input(&self, key: &str) -> Option<Entity<InputState>> {
        self.filter_inputs.get(key).cloned()
    }

    /// The filter button, the conditions in use and the saved filters,
    /// in the library panel.
    pub(super) fn filter_side(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.adv.count();
        let mut col = div().flex().flex_col().gap_1().child(
            chip(
                "adv-open",
                if n > 0 {
                    format!("詳細フィルター（{n}）")
                } else {
                    "詳細フィルター".to_owned()
                },
                n > 0,
            )
            .on_click(cx.listener(|v, _, window, cx| v.open_filter(window, cx))),
        );
        for (k, t) in self.adv.chips() {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(0xbebec2))
                    .child(div().flex_1().min_w_0().child(t))
                    .child(
                        div()
                            .id(SharedString::from(format!("adv-x-{k}")))
                            .px_1()
                            .cursor_pointer()
                            .text_color(rgb(DIM()))
                            .hover(|s| s.text_color(rgb(TEXT())))
                            .child("×")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.adv.remove_chip(&k);
                                v.filter_changed(cx);
                            })),
                    ),
            );
        }
        if !self.filter_presets.is_empty() {
            let mut list = div().flex().flex_row().flex_wrap().gap_1();
            for (i, p) in self.filter_presets.iter().enumerate() {
                list = list.child(
                    chip(format!("adv-saved-{i}"), text(p, "name"), false).on_click(cx.listener(
                        move |v, _, _, cx| {
                            if let Some(p) = v.filter_presets.get(i) {
                                v.adv = Adv::from_json(&p["adv"]);
                            }
                            v.filter_changed(cx);
                        },
                    )),
                );
            }
            col = col
                .child(div().text_xs().text_color(rgb(DIM())).child("保存した条件"))
                .child(list);
        }
        col.into_any_element()
    }

    pub(super) fn filter_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let a = self.adv.clone();
        let mut rows = Vec::new();
        if let Some(i) = self.input("text") {
            rows.push(Input::new(&i).into_any_element());
        }
        let mut fields = div().flex().flex_row().flex_wrap().gap_1().py_1();
        for (k, n) in TEXT_FIELDS {
            let on = a.text_field == k || (a.text_field.is_empty() && k == "all");
            fields = fields.child(chip(format!("tf-{k}"), n, on).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.adv.text_field = k.to_owned();
                    v.filter_changed(cx);
                },
            )));
        }
        rows.push(fields.into_any_element());
        let mut modes = div().flex().flex_row().flex_wrap().gap_1();
        for (k, n) in TEXT_MODES {
            let on = a.text_mode == k || (a.text_mode.is_empty() && k == "all");
            modes = modes.child(chip(format!("tm-{k}"), n, on).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.adv.text_mode = k.to_owned();
                    v.filter_changed(cx);
                },
            )));
        }
        rows.push(modes.into_any_element());
        rows.push(heading("属性"));
        for (k, label, names) in TRIS {
            let cur = a.tri.get(k).copied().unwrap_or(0);
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .py(px(2.))
                .child(div().w(px(96.)).text_sm().child(label));
            for (val, n) in [(0u8, "指定なし"), (1, names[0]), (2, names[1])] {
                row = row.child(chip(format!("tri-{k}-{val}"), n, cur == val).on_click(
                    cx.listener(move |v, _, _, cx| {
                        v.adv.tri.insert(k.to_owned(), val);
                        v.filter_changed(cx);
                    }),
                ));
            }
            rows.push(row.into_any_element());
        }
        rows.push(heading("撮影日"));
        if let (Some(f), Some(t)) = (self.input("from"), self.input("to")) {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(140.)).child(Input::new(&f)))
                    .child("〜")
                    .child(div().w(px(140.)).child(Input::new(&t)))
                    .into_any_element(),
            );
        }
        rows.push(heading("範囲"));
        for (k, label, _) in RANGES {
            let (Some(lo), Some(hi)) = (
                self.input(&format!("rg:{k}:0")),
                self.input(&format!("rg:{k}:1")),
            ) else {
                continue;
            };
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .py(px(1.))
                    .child(div().flex_1().text_sm().child(label))
                    .child(div().w(px(90.)).child(Input::new(&lo)))
                    .child("〜")
                    .child(div().w(px(90.)).child(Input::new(&hi)))
                    .into_any_element(),
            );
        }
        rows.push(heading("一覧から選ぶ"));
        for (k, label) in FACETS {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for p in &self.items {
                for v in values_of(p, k) {
                    *counts.entry(v).or_default() += 1;
                }
            }
            if counts.len() <= 1 && !a.fc.contains_key(k) {
                continue;
            }
            let c = a.fc.get(k).cloned().unwrap_or_default();
            let open = self.filter_facet == Some(k);
            let head = if c.sel.is_empty() {
                label.to_owned()
            } else {
                format!("{label}（{}）", c.sel.len())
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("facet-{k}")))
                    .text_sm()
                    .py(px(3.))
                    .cursor_pointer()
                    .child(format!("{}  {head}", if open { "▾" } else { "▸" }))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.filter_facet = if v.filter_facet == Some(k) {
                            None
                        } else {
                            Some(k)
                        };
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if !open {
                continue;
            }
            let mut opts = div().flex().flex_row().gap_1().child(
                chip(format!("fc-not-{k}"), "以外", c.not).on_click(cx.listener(
                    move |v, _, _, cx| {
                        let f = v.adv.fc.entry(k.to_owned()).or_default();
                        f.not = !f.not;
                        v.filter_changed(cx);
                    },
                )),
            );
            if MULTI.contains(&k) {
                opts = opts.child(chip(format!("fc-all-{k}"), "すべてを含む", c.all).on_click(
                    cx.listener(move |v, _, _, cx| {
                        let f = v.adv.fc.entry(k.to_owned()).or_default();
                        f.all = !f.all;
                        v.filter_changed(cx);
                    }),
                ));
            }
            rows.push(opts.into_any_element());
            let mut vals: Vec<(String, usize)> = counts.into_iter().collect();
            if k == "year" {
                vals.reverse();
            }
            let mut list = div().flex().flex_row().flex_wrap().gap_1().py_1();
            for (i, (val, n)) in vals.into_iter().take(200).enumerate() {
                let on = c.sel.contains(&val);
                let name = format!("{}  ({n})", facet_name(k, &val));
                list = list.child(chip(format!("fc-{k}-{i}"), name, on).on_click(cx.listener(
                    move |v, _, _, cx| {
                        let f = v.adv.fc.entry(k.to_owned()).or_default();
                        if !f.sel.remove(&val) {
                            f.sel.insert(val.clone());
                        }
                        v.filter_changed(cx);
                    },
                )));
            }
            rows.push(list.into_any_element());
        }
        rows.push(heading("この条件を保存"));
        if let Some(name) = self.input("name") {
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&name)))
                    .child(button("adv-save", "保存", false).on_click(cx.listener(
                        move |v, _, window, cx| {
                            let n = name.read(cx).value().trim().to_owned();
                            if n.is_empty() || v.adv.is_empty() {
                                v.toast("条件と名前を入力してください。");
                            } else {
                                v.filter_presets
                                    .push(json!({"name": n, "adv": v.adv.to_json()}));
                                v.filter_presets.truncate(100);
                                v.store_filter_presets();
                                name.update(cx, |s, cx| s.set_value("", window, cx));
                                v.toast("条件を保存しました");
                            }
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .mt_3()
                .child(
                    button("adv-clear", "すべて解除", false).on_click(cx.listener(
                        |v, _, window, cx| {
                            v.adv = Adv::default();
                            v.open_filter(window, cx);
                            v.filter_changed(cx);
                        },
                    )),
                )
                .child(div().flex_1())
                .child(button("dialog-close", "閉じる", true).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.dialog = None;
                        cx.notify();
                    },
                )))
                .into_any_element(),
        );
        rows
    }
}
