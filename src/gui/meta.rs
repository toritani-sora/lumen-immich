//! Title, caption and keywords of the info panel, kept in the photo's marks
//! on this computer as the browser does. Each change is saved at once:
//! clicking outside a field does not always take the keyboard from it.

use super::{DIM, Lumen};
use gpui::{AnyElement, AppContext, Context, Entity, Window, div, prelude::*, px, rgb};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use serde_json::{Value as V, json};

pub(super) struct MetaFields {
    title: Entity<InputState>,
    caption: Entity<TextareaState>,
    tags: Entity<InputState>,
}

impl MetaFields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Lumen>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx));
        let caption = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6));
        let tags = cx.new(|cx| InputState::new(window, cx).placeholder("カンマ区切り"));
        for (state, key) in [(&title, "title"), (&tags, "tags")] {
            cx.subscribe_in(state, window, move |v: &mut Lumen, s, ev, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let value = s.read(cx).value().to_string();
                    v.save_meta(key, value);
                    cx.notify();
                }
            })
            .detach();
        }
        cx.subscribe_in(&caption, window, |v: &mut Lumen, s, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let value = s.read(cx).value().to_string();
                v.save_meta("caption", value);
                cx.notify();
            }
        })
        .detach();
        Self {
            title,
            caption,
            tags,
        }
    }

    /// Whether one of the fields has the keyboard.
    pub(super) fn focused(&self, window: &Window, cx: &gpui::App) -> bool {
        use gpui::Focusable;
        self.title.read(cx).focus_handle(cx).is_focused(window)
            || self.caption.read(cx).focus_handle(cx).is_focused(window)
            || self.tags.read(cx).focus_handle(cx).is_focused(window)
    }
}

/// The stored value, else what the camera or Immich recorded.
fn current(p: &V, key: &str) -> String {
    let marks = &p["marks"];
    let exif = &p["exif"];
    if let Some(s) = marks[key].as_str() {
        return s.to_owned();
    }
    match key {
        "title" => exif["title"].as_str().unwrap_or("").to_owned(),
        "caption" => exif["caption"]
            .as_str()
            .or_else(|| exif["description"].as_str())
            .unwrap_or("")
            .to_owned(),
        _ => exif["keywords"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
    }
}

impl Lumen {
    /// Fill the fields from the photo just opened.
    pub(super) fn fill_meta(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.photo else { return };
        let (t, c, k) = (
            current(&p.v, "title"),
            current(&p.v, "caption"),
            current(&p.v, "tags"),
        );
        let m = &self.meta;
        m.title.update(cx, |s, cx| s.set_value(t, window, cx));
        m.caption.update(cx, |s, cx| s.set_value(c, window, cx));
        m.tags.update(cx, |s, cx| s.set_value(k, window, cx));
    }

    fn save_meta(&mut self, key: &str, value: String) {
        let Some(p) = &self.photo else { return };
        if current(&p.v, key) == value {
            return;
        }
        self.mark(key, Some(json!(value)));
    }

    pub(super) fn meta_rows(&self) -> Vec<AnyElement> {
        let label = |t: &'static str| div().mt_2().text_sm().text_color(rgb(DIM())).child(t);
        vec![
            label("タイトル").into_any_element(),
            Input::new(&self.meta.title).into_any_element(),
            label("説明").into_any_element(),
            div()
                .min_h(px(48.))
                .child(Textarea::new(&self.meta.caption))
                .into_any_element(),
            label("キーワード").into_any_element(),
            Input::new(&self.meta.tags).into_any_element(),
        ]
    }
}
