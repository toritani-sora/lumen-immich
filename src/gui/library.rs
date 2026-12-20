//! The library side of the GPUI editor: sources and albums, filters and sort,
//! search, the grid with its badges and multi-select, paging, and the bar
//! under the photos (rating, flags, favourite, grid size, before/after).
use super::tools::icon;
use super::{ACCENT, DIM, LIBRARY_W, LINE, Lumen, Msg, TEXT, Thumb, Want, button, text};
use crate::library::QueryMap;
use gpui::{
    AnyElement, ClickEvent, Context, ObjectFit, ScrollStrategy, SharedString, canvas, div, img,
    prelude::*, px, rgb, uniform_list,
};
use gpui_component::Sizable as _;
use serde_json::{Value as V, json};

pub(super) const SORTS: [&str; 5] = [
    "撮影日（新しい順）",
    "撮影日（古い順）",
    "ファイル名",
    "評価（高い順）",
    "ファイルサイズ（大きい順）",
];
const STARS: [(i32, &str); 7] = [
    (0, "すべて"),
    (-1, "星なし"),
    (1, "★1+"),
    (2, "★2+"),
    (3, "★3+"),
    (4, "★4+"),
    (5, "★5"),
];
const FLAGS: [(i32, &str); 5] = [
    (0, "すべて"),
    (1, "採用"),
    (-1, "除外"),
    (2, "未選別"),
    (3, "除外を隠す"),
];
const LABELS: [u32; 5] = [0xe66061, 0xeac146, 0x4eb752, 0x5083d5, 0xb479d2];
const GAP: f32 = 6.;

impl Lumen {
    pub(super) fn load_list(&mut self, append: bool) {
        if !append {
            self.flush_save();
        }
        self.list_seq += 1;
        let seq = self.list_seq;
        let mut q = QueryMap::new();
        q.insert("source".into(), self.source.clone());
        q.insert(
            "page".into(),
            if append { self.next.unwrap_or(1) } else { 1 }.to_string(),
        );
        q.insert("album".into(), self.album.clone());
        q.insert("query".into(), self.query.clone());
        q.insert("raw".into(), self.raw_only.to_string());
        q.insert("favorite".into(), self.favorite_only.to_string());
        self.listing = true;
        let s = self.s.clone();
        self.job(move || Msg::Listed {
            seq,
            append,
            result: s.list(&q),
        });
    }

    /// Immich gives each thumbnail a version (its thumbhash); a new one means
    /// Immich remade it, so the copy held here is dropped and fetched again.
    pub(super) fn note_versions(&mut self, items: &[V], cx: &mut Context<Self>) {
        for item in items {
            let id = text(item, "id");
            let version = text(item, "thumb");
            if version.is_empty() {
                continue;
            }
            if let Some(old) = self.thumb_versions.insert(id.clone(), version.clone())
                && old != version
                && let Some(Thumb::Ready(img)) = self.thumbs.remove(&id)
            {
                cx.drop_image(img, None);
            }
        }
    }

    /// Lists the newest Immich photos again now and then, so thumbnails that
    /// Immich remade show without reopening the library.
    pub(super) fn refresh_fresh(&mut self) {
        if self.source != "cloud" || self.listing {
            return;
        }
        let seq = self.list_seq;
        let mut q = QueryMap::new();
        q.insert("source".into(), self.source.clone());
        q.insert("page".into(), "1".into());
        q.insert("album".into(), self.album.clone());
        q.insert("query".into(), self.query.clone());
        q.insert("raw".into(), self.raw_only.to_string());
        q.insert("favorite".into(), self.favorite_only.to_string());
        let s = self.s.clone();
        self.job(move || Msg::Fresh {
            seq,
            result: s.list(&q),
        });
    }

    pub(super) fn on_fresh(&mut self, seq: u64, result: anyhow::Result<V>, cx: &mut Context<Self>) {
        // Only the same listing: a filter changed meanwhile lists anew.
        if seq != self.list_seq || self.listing {
            return;
        }
        if let Ok(mut v) = result {
            let new = v["items"].take();
            let new = new.as_array().cloned().unwrap_or_default();
            self.note_versions(&new, cx);
            let at: std::collections::HashMap<V, usize> = self
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| (item["id"].clone(), i))
                .collect();
            for item in new {
                if let Some(&i) = at.get(&item["id"]) {
                    self.items[i] = item;
                }
            }
            self.refresh_shown();
        }
    }

    pub(super) fn set_source(&mut self, source: &str, album: &str) {
        if self.source == source && self.album == album && !self.items.is_empty() {
            return;
        }
        self.source = source.into();
        self.album = album.into();
        self.items.clear();
        self.shown.clear();
        self.selected.clear();
        self.next = None;
        self.photo = None;
        self.frame = None;
        self.load_list(false);
        self.remember();
    }

    /// Recomputes which loaded items are shown, and in what order.
    pub(super) fn refresh_shown(&mut self) {
        let mut v: Vec<usize> = (0..self.items.len())
            .filter(|&i| {
                let p = &self.items[i];
                let rating = p["rating"].as_i64().unwrap_or(0) as i32;
                let flag = p["marks"]["flag"].as_i64().unwrap_or(0) as i32;
                (self.min_stars == 0
                    || (self.min_stars < 0 && rating == 0)
                    || (self.min_stars > 0 && rating >= self.min_stars))
                    && match self.flag_filter {
                        1 => flag == 1,
                        -1 => flag == -1,
                        2 => flag == 0,
                        3 => flag != -1,
                        _ => true,
                    }
                    && (!self.edited_only || p["edited"] == true)
                    && self.adv.matches(p)
            })
            .collect();
        let items = &self.items;
        match self.sort {
            1 => v.sort_by(|a, b| text(&items[*a], "date").cmp(&text(&items[*b], "date"))),
            2 => v.sort_by_key(|i| text(&items[*i], "name").to_lowercase()),
            3 => v.sort_by_key(|i| -items[*i]["rating"].as_i64().unwrap_or(0)),
            4 => v.sort_by(|a, b| {
                let size = |i: &usize| items[*i]["f"]["size"].as_f64().unwrap_or(0.);
                size(b).total_cmp(&size(a))
            }),
            _ => {}
        }
        self.shown = self.stack_pairs(v);
    }

    /// Fit or 100%, around a point of the stage (its centre when None).
    pub(super) fn toggle_zoom(&mut self, at: Option<gpui::Point<gpui::Pixels>>) {
        if self.photo.is_none() || self.grid {
            return;
        }
        let before = self.picture_rect();
        self.zoom = !self.zoom;
        self.pan = [0., 0.];
        if self.zoom
            && let Some(pos) = at
        {
            // Keep the clicked point under the pointer.
            let after = self.picture_rect();
            let rx = f32::from(pos.x - before.origin.x) / f32::from(before.size.width).max(1.);
            let ry = f32::from(pos.y - before.origin.y) / f32::from(before.size.height).max(1.);
            let tx = f32::from(after.origin.x) + rx * f32::from(after.size.width);
            let ty = f32::from(after.origin.y) + ry * f32::from(after.size.height);
            self.pan = [f32::from(pos.x) - tx, f32::from(pos.y) - ty];
        }
        self.send_render(Want::Exact);
    }

    pub(super) fn zoom_down(&mut self, ev: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if matches!(
            self.tool,
            super::tools::Tool::Crop | super::tools::Tool::Mask | super::tools::Tool::Heal
        ) {
            return;
        }
        if ev.click_count >= 2 {
            self.pan_drag = None;
            self.toggle_zoom(Some(ev.position));
        } else if self.zoom {
            self.pan_drag = Some((ev.position, self.pan));
        }
        cx.notify();
    }

    pub(super) fn toggle_before(&mut self) {
        if self.grid || self.photo.is_none() {
            return;
        }
        self.show_before = !self.show_before;
        self.send_render(Want::Exact);
    }

    pub(super) fn toggle_favorite(&mut self) {
        let Some(p) = &mut self.photo else { return };
        let value = p.v["favorite"] != true;
        p.v["favorite"] = json!(value);
        let id = p.id.clone();
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["favorite"] = json!(value);
        }
        let s = self.s.clone();
        self.job(move || Msg::Saved(s.favorite(&id, value)));
    }

    fn side_item(
        &self,
        id: String,
        glyph: &'static str,
        name: String,
        count: String,
        on: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(SharedString::from(id))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .text_color(rgb(if on { TEXT() } else { 0xb4b4b8 }))
            .when(on, |d| d.bg(rgb(0x2f2f34)))
            .hover(|s| s.bg(rgb(super::BTN())))
            .child(icon(glyph, 15.).text_color(rgb(if on { TEXT() } else { 0xb4b4b8 })))
            .child(div().flex_1().min_w_0().overflow_hidden().child(name))
            .child(div().text_xs().text_color(rgb(DIM())).child(count))
    }

    fn chips(
        &self,
        id: &'static str,
        list: &[(i32, &'static str)],
        current: i32,
        cx: &mut Context<Self>,
        set: fn(&mut Lumen, i32),
    ) -> AnyElement {
        let mut row = div().flex().flex_row().flex_wrap().gap_1();
        for &(v, name) in list {
            let on = v == current;
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-{v}")))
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
                    .child(name)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        set(view, v);
                        view.refresh_shown();
                        view.follow = true;
                        cx.notify();
                    })),
            );
        }
        row.into_any_element()
    }

    fn heading_row(&self, name: &'static str) -> gpui::Div {
        div()
            .mt_3()
            .mb_1()
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(DIM()))
            .child(name)
    }

    pub(super) fn library(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let base = self.album.is_empty();
        let local = self.status["local"].as_u64().unwrap_or(0).to_string();
        let mut col = div()
            .id("library")
            .w(px(LIBRARY_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p_2()
            .bg(super::theme::SURFACE())
            .border_r_1()
            .border_color(super::theme::PANEL_EDGE())
            .overflow_y_scroll()
            .child(self.heading_row("ライブラリ").mt_0())
            .child(
                gpui_component::input::Input::new(&self.query_input)
                    .small()
                    .mb_1(),
            )
            .child(
                self.side_item(
                    "src-sample".into(),
                    "gallery-horizontal",
                    "サンプル".into(),
                    String::new(),
                    self.source == "sample",
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.set_source("sample", "");
                    cx.notify();
                })),
            )
            .child(
                self.side_item(
                    "src-local".into(),
                    "hard-drive",
                    "追加した写真".into(),
                    local,
                    self.source == "local" && base,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.set_source("local", "");
                    cx.notify();
                })),
            )
            .child(div().h(px(4.)))
            .child(
                self.side_item(
                    "fav-only".into(),
                    "heart",
                    "お気に入り".into(),
                    String::new(),
                    self.favorite_only,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.favorite_only = !v.favorite_only;
                    v.load_list(false);
                    cx.notify();
                })),
            )
            .child(
                self.side_item(
                    "raw-only".into(),
                    "aperture",
                    "RAW 写真".into(),
                    String::new(),
                    self.raw_only,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.raw_only = !v.raw_only;
                    v.load_list(false);
                    cx.notify();
                })),
            )
            .child(self.heading_row("Immich"));
        if self.status["connected"] == true {
            col = col.child(
                self.side_item(
                    "src-cloud".into(),
                    "cloud",
                    "クラウド写真".into(),
                    String::new(),
                    self.source == "cloud" && base,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.set_source("cloud", "");
                    cx.notify();
                })),
            );
            for a in self.albums.clone() {
                let id = text(&a, "id");
                let count = a["count"]
                    .as_u64()
                    .or_else(|| a["assetCount"].as_u64())
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                let on = self.source == "cloud" && self.album == id;
                col = col.child(
                    self.side_item(format!("album-{id}"), "folder", text(&a, "name"), count, on)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.set_source("cloud", &id);
                            cx.notify();
                        })),
                );
            }
        } else {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("サーバーに接続すると、写真とアルバムをここから開けます。"),
            );
        }
        col.child(self.heading_row("評価"))
            .child(self.chips("stars", &STARS, self.min_stars, cx, |v, n| v.min_stars = n))
            .child(self.heading_row("フラグ"))
            .child(self.chips("flags", &FLAGS, self.flag_filter, cx, |v, n| {
                v.flag_filter = n
            }))
            .child(
                self.chips(
                    "edited",
                    &[(1, "編集済みのみ")],
                    i32::from(self.edited_only),
                    cx,
                    |v, _| v.edited_only = !v.edited_only,
                )
                .into_any_element(),
            )
            .child(self.heading_row("RAW と JPEG"))
            .child(
                self.chips("stack", &super::stack::STACKS, self.stack, cx, |v, n| {
                    v.stack = n;
                    if n != 0 {
                        v.toast("同名・同時刻の RAW と JPEG を重ねます。編集と書き出しは表示中の 1 枚だけです。");
                    }
                })
                .into_any_element(),
            )
            .child(self.heading_row("条件"))
            .child(self.filter_side(cx))
            .child(self.heading_row("並べ替え"))
            .children(SORTS.iter().enumerate().map(|(i, name)| {
                let on = self.sort == i;
                div()
                    .id(SharedString::from(format!("sort-{i}")))
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(rgb(if on { TEXT() } else { 0xb4b4b8 }))
                    .when(on, |d| d.bg(rgb(0x2f2f34)))
                    .hover(|s| s.bg(rgb(super::BTN())))
                    .child(*name)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.sort = i;
                        v.refresh_shown();
                        v.follow = true;
                        cx.notify();
                    }))
            }))
    }

    pub(super) fn thumb_cell(
        &mut self,
        ix: usize,
        edge: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.shown.get(ix).and_then(|&i| self.items.get(i)) else {
            return div().into_any_element();
        };
        let item = item.clone();
        let id = text(&item, "id");
        let current = self.photo.as_ref().is_some_and(|p| p.id == id);
        let selected = self.selected.contains(&id);
        self.want_thumb(&id);
        let picture: AnyElement = match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => img(t.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Some(Thumb::Failed(_)) => div()
                .text_xs()
                .text_color(rgb(DIM()))
                .child("表示できません")
                .into_any_element(),
            _ => div().into_any_element(),
        };
        let rating = item["rating"].as_u64().unwrap_or(0).min(5) as usize;
        let small = edge < 120.;
        let mut badges = div().flex().flex_row().items_center().gap_1();
        if item["favorite"] == true {
            badges = badges.child(icon("heart", 11.).text_color(rgb(0xffffff)));
        }
        if item["edited"] == true {
            badges = badges.child(icon("sliders-horizontal", 11.).text_color(rgb(0xffffff)));
        }
        match item["marks"]["flag"].as_i64() {
            Some(1) => badges = badges.child(icon("flag", 11.).text_color(rgb(0xffffff))),
            Some(-1) => badges = badges.child(icon("flag-off", 11.).text_color(rgb(0xffffff))),
            _ => {}
        }
        if item["raw"] == true && !small {
            badges = badges.child(div().text_xs().child("RAW"));
        }
        let paired = self.stacked.contains_key(&id);
        if paired {
            badges = badges
                .child(icon("layers-2", 11.).text_color(rgb(0xffffff)))
                .child(div().text_xs().child("2"));
        }
        let has_badges = paired
            || rating > 0
            || item["favorite"] == true
            || item["edited"] == true
            || item["marks"]["flag"].as_i64().is_some_and(|f| f != 0)
            || (item["raw"] == true && !small);
        let label = item["marks"]["label"]
            .as_u64()
            .filter(|&l| l < 5)
            .map(|l| LABELS[l as usize]);
        let open_id = id.clone();
        div()
            .id(SharedString::from(format!("t-{id}")))
            .w(px(edge))
            .h(px(edge))
            .flex_none()
            .p(px(GAP / 2.))
            .child(
                div()
                    .size_full()
                    .map(|d| {
                        if super::theme::STYLE_NOW() == super::theme::GLASS {
                            // Glass: a soft tile; the open photo gets a white ring.
                            d.rounded(px(12.))
                                .bg(gpui::rgba(0xffffff0d))
                                .border_2()
                                .border_color(if current {
                                    gpui::rgba(0xf5f5f7ff)
                                } else if selected {
                                    gpui::rgba(0xf5f5f799)
                                } else {
                                    gpui::rgba(0x00000000)
                                })
                        } else {
                            d.rounded_md()
                                .bg(rgb(super::BG()))
                                .border_2()
                                .border_color(rgb(if current {
                                    super::theme::HIGHLIGHT()
                                } else if selected {
                                    ACCENT()
                                } else {
                                    super::BG()
                                }))
                        }
                    })
                    .p(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .relative()
                    .overflow_hidden()
                    .child(picture)
                    .when_some(label, |d, c| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(5.))
                                .left(px(5.))
                                .size(px(10.))
                                .rounded_full()
                                .bg(rgb(c)),
                        )
                    })
                    .when(has_badges, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(18.))
                                .px(px(5.))
                                .flex()
                                .flex_row()
                                .items_center()
                                .bg(gpui::rgba(0x0000008c))
                                .text_xs()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_color(rgb(0xf0c850))
                                        .child("★".repeat(rating)),
                                )
                                .child(badges.text_color(rgb(0xffffff))),
                        )
                    }),
            )
            .cursor_pointer()
            .on_click(cx.listener(move |v, ev: &ClickEvent, _, cx| {
                let m = ev.modifiers();
                if m.secondary(cx) || m.shift {
                    // Multi-select for batch operations; the open photo stays.
                    if !v.selected.remove(&open_id) {
                        v.selected.insert(open_id.clone());
                    }
                    cx.notify();
                    return;
                }
                v.selected = [open_id.clone()].into();
                if ev.click_count() >= 2 {
                    v.grid = false;
                    v.follow = true;
                }
                if v.photo.as_ref().is_none_or(|p| p.id != open_id) {
                    v.open(&open_id);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn grid_view(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        if self.shown.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(DIM()))
                .child(if self.listing {
                    "読み込み中…"
                } else if self.source == "local" {
                    "写真がありません。"
                } else {
                    "該当する写真がありません。"
                })
                .into_any_element();
        }
        // The width the grid really has, once laid out: panels and the gaps
        // of a floating style take their share.
        let measured = self.grid_w.get();
        let width = if measured > 0. { measured } else { width - 24. };
        let usable = width - 16.;
        let per_row = (usable / self.grid_size).floor().max(1.) as usize;
        let cell = usable / per_row as f32;
        let rows = self.shown.len().div_ceil(per_row);
        if self.follow
            && let Some(pos) = self.position()
        {
            self.grid_scroll
                .scroll_to_item(pos / per_row, ScrollStrategy::Nearest);
            self.follow = false;
        }
        let list = uniform_list(
            "grid",
            rows,
            cx.processor(
                move |view: &mut Lumen, range: std::ops::Range<usize>, _, cx| {
                    // The next page loads when the end comes into view.
                    if range.end + 3 >= rows && view.next.is_some() && !view.listing {
                        view.load_list(true);
                    }
                    range
                        .map(|row| {
                            let start = row * per_row;
                            let end = (start + per_row).min(view.shown.len());
                            div()
                                .flex()
                                .flex_row()
                                .px_2()
                                .children((start..end).map(|ix| view.thumb_cell(ix, cell, cx)))
                        })
                        .collect::<Vec<_>>()
                },
            ),
        )
        .track_scroll(&self.grid_scroll)
        .size_full();
        let cell_w = self.grid_w.clone();
        div()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .child(
                        canvas(
                            move |b, _, _| cell_w.set(f32::from(b.size.width)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(list),
            )
            .child(self.grid_scrubber(rows, per_row, cx))
            .into_any_element()
    }

    /// Where the grid is scrolled, 0 (top) to 1 (bottom).
    fn grid_place(&self) -> f32 {
        let h = &self.grid_scroll.0.borrow().base_handle;
        let max = f32::from(h.max_offset().y);
        if max <= 0. {
            0.
        } else {
            (-f32::from(h.offset().y) / max).clamp(0., 1.)
        }
    }

    pub(super) fn grid_scrub_to(&mut self, y: gpui::Pixels, cx: &mut Context<Self>) {
        let b = self.grid_track.get();
        let h = f32::from(b.size.height).max(1.);
        let t = (f32::from(y - b.origin.y) / h).clamp(0., 1.);
        let handle = self.grid_scroll.0.borrow().base_handle.clone();
        let max = f32::from(handle.max_offset().y);
        handle.set_offset(gpui::point(px(0.), px(-t * max)));
        // Near the end the next page of photos loads.
        if t > 0.97 && self.next.is_some() && !self.listing {
            self.load_list(true);
        }
        cx.notify();
    }

    /// A slider beside the grid: drag it to go straight to photos further down,
    /// with the month of the photos there.
    fn grid_scrubber(&mut self, rows: usize, per_row: usize, cx: &mut Context<Self>) -> AnyElement {
        let overflow = f32::from(self.grid_scroll.0.borrow().base_handle.max_offset().y) > 1.;
        if rows < 3 || !overflow {
            // Still reserve the space, so the grid keeps its width.
            return div().w(px(22.)).flex_none().into_any_element();
        }
        let t = self.grid_place();
        let ix = ((t * rows as f32) as usize * per_row).min(self.shown.len().saturating_sub(1));
        let date = self
            .shown
            .get(ix)
            .and_then(|&i| self.items.get(i))
            .map(|v| month_label(&text(v, "date")))
            .unwrap_or_default();
        let cell = self.grid_track.clone();
        let active = self.grid_scrub;
        let glass = super::theme::STYLE_NOW() == super::theme::GLASS;
        let knob = if glass {
            0xf5f5f7
        } else {
            super::theme::HIGHLIGHT()
        };
        div()
            .id("grid-scrub")
            .w(px(22.))
            .h_full()
            .flex_none()
            .py_3()
            .cursor_ns_resize()
            .child(
                div()
                    .size_full()
                    .relative()
                    .flex()
                    .justify_center()
                    .child(
                        canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                    .child(
                        div()
                            .w(px(3.))
                            .h_full()
                            .rounded_full()
                            .bg(gpui::rgba(0xffffff1f)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(gpui::relative(t))
                            .mt(px(-14.))
                            .w(px(8.))
                            .h(px(28.))
                            .rounded_full()
                            .bg(rgb(knob))
                            .shadow_md(),
                    )
                    .when((active || t > 0.) && !date.is_empty(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(gpui::relative(t))
                                .mt(px(-12.))
                                .right(px(18.))
                                .px_2()
                                .py(px(3.))
                                .rounded_full()
                                .whitespace_nowrap()
                                .text_xs()
                                .bg(gpui::rgba(0x18181ce6))
                                .border_1()
                                .border_color(gpui::rgba(0xffffff26))
                                .text_color(rgb(0xf5f5f7))
                                .when(!active, |d| d.opacity(0.0))
                                .child(date),
                        )
                    }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|v, ev: &gpui::MouseDownEvent, _, cx| {
                    v.grid_scrub = true;
                    v.grid_scrub_to(ev.position.y, cx);
                }),
            )
            .into_any_element()
    }

    /// Rating, flags and favourite of the open photo, and the view controls.
    pub(super) fn bottom_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let has = self.photo.is_some();
        let marks = self
            .photo
            .as_ref()
            .map(|p| p.v["marks"].clone())
            .unwrap_or(V::Null);
        let rating = marks["rating"]
            .as_i64()
            .or_else(|| {
                self.photo
                    .as_ref()
                    .and_then(|p| p.v["exif"]["rating"].as_i64())
            })
            .unwrap_or(0);
        let flag = marks["flag"].as_i64().unwrap_or(0);
        let fav = self.photo.as_ref().is_some_and(|p| p.v["favorite"] == true);
        let mut bar = div()
            .h(px(36.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_3()
            .bg(super::theme::SURFACE())
            .border_t_1()
            .border_color(super::theme::PANEL_EDGE())
            .text_sm();
        for n in 1..=5i64 {
            let on = n <= rating;
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("bar-star-{n}")))
                    .px(px(2.))
                    .cursor_pointer()
                    .text_color(rgb(if on { 0xf0c850 } else { 0x8c8c90 }))
                    .child(if on { "★" } else { "☆" })
                    .when(has, |d| {
                        d.on_click(cx.listener(move |v, _, _, cx| {
                            v.mark("rating", (n != rating).then(|| json!(n)));
                            v.refresh_shown();
                            cx.notify();
                        }))
                    }),
            );
        }
        bar = bar
            .child(div().w(px(8.)))
            .child(button("bar-pick", "採用", flag == 1).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.mark("flag", (flag != 1).then(|| json!(1)));
                    v.refresh_shown();
                    cx.notify();
                },
            )))
            .child(
                button("bar-reject", "除外", flag == -1).on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.mark("flag", (flag != -1).then(|| json!(-1)));
                        v.refresh_shown();
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .id("bar-fav")
                    .px_2()
                    .cursor_pointer()
                    .child(icon("heart", 16.).text_color(rgb(if fav { 0xe66061 } else { DIM() })))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.toggle_favorite();
                        cx.notify();
                    })),
            )
            .child(div().flex_1());
        if self.grid {
            let n = self.shown.len();
            let more = if self.next.is_some() { "+" } else { "" };
            let sel = if self.selected.len() > 1 {
                format!("（{} 枚を選択）", self.selected.len())
            } else {
                String::new()
            };
            bar = bar
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(DIM()))
                        .mr_2()
                        .child(format!("{n}{more} 枚{sel}")),
                )
                .child(
                    button("grid-smaller", "−", false).on_click(cx.listener(|v, _, _, cx| {
                        v.grid_size = (v.grid_size - 30.).max(110.);
                        v.follow = true;
                        cx.notify();
                    })),
                )
                .child(
                    button("grid-larger", "+", false).on_click(cx.listener(|v, _, _, cx| {
                        v.grid_size = (v.grid_size + 30.).min(360.);
                        v.follow = true;
                        cx.notify();
                    })),
                );
        } else {
            bar = bar
                .child(button("bar-zoom", "100%", self.zoom).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.toggle_zoom(None);
                        cx.notify();
                    },
                )))
                .child(
                    button("bar-before", "編集前", self.show_before).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.toggle_before();
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button("bar-prev", "‹", false).on_click(cx.listener(|v, _, _, cx| {
                        v.step(-1);
                        cx.notify();
                    })),
                )
                .child(
                    button("bar-next", "›", false).on_click(cx.listener(|v, _, _, cx| {
                        v.step(1);
                        cx.notify();
                    })),
                );
        }
        bar.into_any_element()
    }
}

/// "2024年5月" from an EXIF ("2024:05:01 10:00:00") or ISO date.
fn month_label(date: &str) -> String {
    let d: Vec<&str> = date
        .get(..10)
        .unwrap_or("")
        .split([':', '-'])
        .collect();
    match (
        d.first().and_then(|y| y.parse::<u32>().ok()),
        d.get(1).and_then(|m| m.parse::<u32>().ok()),
    ) {
        (Some(y), Some(m)) if (1..=12).contains(&m) => format!("{y}年{m}月"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod month_tests {
    #[test]
    fn months_read_exif_and_iso_dates() {
        assert_eq!(super::month_label("2024:05:01 10:00:00"), "2024年5月");
        assert_eq!(super::month_label("2023-12-31T23:00:00.000Z"), "2023年12月");
        assert_eq!(super::month_label(""), "");
    }
}
