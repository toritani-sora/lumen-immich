//! Culling (the photo alone, for rating quickly) and side-by-side comparison
//! with another photo of the library, as in the egui editor.
use super::tools::Tool;
use super::{DIM, Lumen, Thumb, text};
use gpui::{AnyElement, ObjectFit, div, img, prelude::*, px, relative, rgb};

impl Lumen {
    pub(super) fn toggle_cull(&mut self) {
        if self.photo.is_none() {
            return;
        }
        self.cull = !self.cull;
        if self.cull {
            self.grid = false;
            self.set_tool(Tool::Edit);
            self.toast("選別モード：← → で移動、0〜5 で評価、Q または Esc で終了");
        }
    }

    fn shown_ids(&self) -> Vec<String> {
        self.shown
            .iter()
            .map(|&i| text(&self.items[i], "id"))
            .collect()
    }

    pub(super) fn toggle_pair(&mut self) {
        if self.pair.take().is_some() {
            return;
        }
        let Some(cur) = self.photo.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        let list = self.shown_ids();
        if list.len() < 2 {
            self.toast("比較する写真を 2 枚以上表示してください。");
            return;
        }
        let other = list
            .iter()
            .find(|id| **id != cur && self.selected.contains(*id))
            .cloned()
            .or_else(|| {
                let at = list.iter().position(|id| *id == cur).unwrap_or(0);
                list.get((at + 1) % list.len()).cloned()
            });
        if let Some(id) = &other {
            self.want_thumb(id);
        }
        self.grid = false;
        self.set_tool(Tool::Edit);
        self.pair = other;
        self.toast("比較：[ ] で候補を変更、Enter で候補を編集、Esc で終了");
    }

    pub(super) fn move_pair(&mut self, delta: i64) {
        let (Some(cur), Some(pair)) =
            (self.photo.as_ref().map(|p| p.id.clone()), self.pair.clone())
        else {
            return;
        };
        let list: Vec<String> = self
            .shown_ids()
            .into_iter()
            .filter(|id| *id != cur)
            .collect();
        if list.is_empty() {
            return;
        }
        let at = list.iter().position(|id| *id == pair).unwrap_or(0) as i64;
        let next = list[(at + delta).rem_euclid(list.len() as i64) as usize].clone();
        self.want_thumb(&next);
        self.pair = Some(next);
    }

    /// Edit the candidate: it becomes the open photo.
    pub(super) fn pin_pair(&mut self) {
        if let Some(id) = self.pair.take() {
            self.open(&id);
        }
    }

    /// The candidate on the right half of the stage.
    pub(super) fn pair_side(&mut self) -> Option<AnyElement> {
        let id = self.pair.clone()?;
        self.want_thumb(&id);
        let item = self
            .items
            .iter()
            .find(|v| v["id"] == serde_json::json!(id))
            .cloned();
        let name = item.as_ref().map(|v| text(v, "name")).unwrap_or_default();
        let stars = item
            .as_ref()
            .and_then(|v| v["rating"].as_u64())
            .map(|n| "★".repeat(n as usize))
            .unwrap_or_default();
        let picture: AnyElement = match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => img(t.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            _ => div()
                .text_color(rgb(DIM))
                .child("読み込み中…")
                .into_any_element(),
        };
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(relative(0.5))
                .p_3()
                .pt(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .child(picture)
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(12.))
                        .text_sm()
                        .text_color(rgb(0xbebec2))
                        .child(format!("候補　{name}　{stars}")),
                )
                .into_any_element(),
        )
    }
}
