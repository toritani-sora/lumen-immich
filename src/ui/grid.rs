//! Library sources, the photo grid, the filmstrip and the photo stage.
use super::icons;
use super::{ACCENT, Lumen, Thumb, Tool, text};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Vec2, pos2, vec2,
};
use serde_json::{Value as V, json};

const LABELS: [Color32; 5] = [
    Color32::from_rgb(0xe6, 0x60, 0x61),
    Color32::from_rgb(0xea, 0xc1, 0x46),
    Color32::from_rgb(0x4e, 0xb7, 0x52),
    Color32::from_rgb(0x50, 0x83, 0xd5),
    Color32::from_rgb(0xb4, 0x79, 0xd2),
];

fn item_button(ui: &mut egui::Ui, on: bool, label: &str, count: &str) -> bool {
    let w = ui.available_width();
    let (rect, res) = ui.allocate_exact_size(vec2(w, 28.), Sense::click());
    let fill = if on {
        Color32::from_rgb(52, 60, 72)
    } else if res.hovered() {
        Color32::from_rgb(44, 44, 48)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 6, fill);
    ui.painter().text(
        rect.left_center() + vec2(8., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        if on {
            Color32::WHITE
        } else {
            Color32::from_gray(215)
        },
    );
    if !count.is_empty() {
        ui.painter().text(
            rect.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            count,
            FontId::proportional(11.5),
            Color32::from_gray(140),
        );
    }
    res.clicked()
}

impl Lumen {
    pub(crate) fn library_panel(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new("ライブラリ").strong());
                ui.add_space(4.);
                let base = self.album.is_empty();
                if item_button(
                    ui,
                    self.source == "sample" && !self.raw_only && !self.favorite_only,
                    &format!("{}  サンプル", icons::GALLERY_HORIZONTAL),
                    "",
                ) {
                    self.raw_only = false;
                    self.favorite_only = false;
                    self.set_source("sample", "");
                }
                let local = self.status["local"].as_u64().unwrap_or(0).to_string();
                if item_button(
                    ui,
                    self.source == "local" && base,
                    &format!("{}  追加した写真", icons::HARD_DRIVE),
                    &local,
                ) {
                    self.set_source("local", "");
                }
                ui.add_space(6.);
                if item_button(
                    ui,
                    self.favorite_only,
                    &format!("{}  お気に入り", icons::HEART),
                    "",
                ) {
                    self.favorite_only = !self.favorite_only;
                    self.load_list(false);
                }
                if item_button(
                    ui,
                    self.raw_only,
                    &format!("{}  RAW 写真", icons::APERTURE),
                    "",
                ) {
                    self.raw_only = !self.raw_only;
                    self.load_list(false);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Immich").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(icons::SETTINGS_2)
                            .on_hover_text("接続設定")
                            .clicked()
                        {
                            self.open_connect();
                        }
                    });
                });
                if self.status["connected"] == true {
                    if item_button(
                        ui,
                        self.source == "cloud" && base,
                        &format!("{}  クラウド写真", icons::CLOUD),
                        "",
                    ) {
                        self.set_source("cloud", "");
                    }
                    let albums = self.albums.clone();
                    for a in &albums {
                        let id = text(a, "id");
                        let count = a["count"]
                            .as_u64()
                            .or_else(|| a["assetCount"].as_u64())
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        let name = format!("{}  {}", icons::FOLDER, text(a, "name"));
                        if item_button(
                            ui,
                            self.source == "cloud" && self.album == id,
                            &name,
                            &count,
                        ) {
                            self.set_source("cloud", &id);
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("サーバーに接続すると、写真とアルバムをここから開けます。")
                            .small()
                            .color(Color32::from_gray(150)),
                    );
                    if ui.button("Immich に接続").clicked() {
                        self.open_connect();
                    }
                }
                ui.separator();
                ui.label(RichText::new("絞り込み").strong());
                egui::ComboBox::from_id_salt("stars")
                    .width(ui.available_width())
                    .selected_text(match self.min_stars {
                        0 => "すべての評価".to_owned(),
                        -1 => "星なし".to_owned(),
                        n => format!("★ {n} 以上"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.min_stars, 0, "すべての評価");
                        ui.selectable_value(&mut self.min_stars, -1, "星なし");
                        for n in 1..=5 {
                            ui.selectable_value(&mut self.min_stars, n, format!("★ {n} 以上"));
                        }
                    });
                egui::ComboBox::from_id_salt("flags")
                    .width(ui.available_width())
                    .selected_text(
                        ["フラグ（すべて）", "採用", "除外", "未選別", "除外を隠す"][match self
                            .flag_filter
                        {
                            1 => 1,
                            -1 => 2,
                            2 => 3,
                            3 => 4,
                            _ => 0,
                        }],
                    )
                    .show_ui(ui, |ui| {
                        for (v, n) in [
                            (0, "フラグ（すべて）"),
                            (1, "採用"),
                            (-1, "除外"),
                            (2, "未選別"),
                            (3, "除外を隠す"),
                        ] {
                            ui.selectable_value(&mut self.flag_filter, v, n);
                        }
                    });
                ui.checkbox(&mut self.edited_only, "編集済みのみ");
                self.filter_chips(ui);
                ui.add_space(4.);
                ui.label(RichText::new("並べ替え").strong());
                egui::ComboBox::from_id_salt("sort")
                    .width(ui.available_width())
                    .selected_text(super::filters::SORTS[self.sort.min(4)])
                    .show_ui(ui, |ui| {
                        for (i, n) in super::filters::SORTS.iter().enumerate() {
                            ui.selectable_value(&mut self.sort, i, *n);
                        }
                    });
            });
    }

    fn thumb_rect(&mut self, ui: &egui::Ui, rect: Rect, item: &V, selected: bool, current: bool) {
        let id = text(item, "id");
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4, Color32::from_rgb(30, 30, 33));
        let inner = rect.shrink(6.);
        match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => {
                let size = t.resolution_vec2();
                let scale = (inner.width() / size.x).min(inner.height() / size.y);
                let r = Rect::from_center_size(inner.center(), size * scale);
                painter.image(
                    t.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            Some(Thumb::Failed(_)) => {
                painter.text(
                    inner.center(),
                    Align2::CENTER_CENTER,
                    "表示できません",
                    FontId::proportional(11.),
                    Color32::from_gray(120),
                );
            }
            _ => {
                if ui.is_rect_visible(rect) {
                    self.want_thumb(&id);
                }
            }
        }
        let rating = item["rating"].as_u64().unwrap_or(0);
        let mut badges = String::new();
        if item["favorite"] == true {
            badges.push_str(icons::HEART);
        }
        if item["edited"] == true {
            badges.push(' ');
            badges.push_str(icons::SLIDERS_HORIZONTAL);
        }
        match item["marks"]["flag"].as_i64() {
            Some(1) => {
                badges.push(' ');
                badges.push_str(icons::FLAG)
            }
            Some(-1) => {
                badges.push(' ');
                badges.push_str(icons::FLAG_OFF)
            }
            _ => {}
        }
        if item["raw"] == true {
            badges.push_str(" RAW");
        }
        if rating > 0 || !badges.is_empty() {
            let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 20.), rect.max);
            painter.rect_filled(bar, CornerRadius::same(4), Color32::from_black_alpha(140));
            painter.text(
                bar.left_center() + vec2(6., 0.),
                Align2::LEFT_CENTER,
                "★".repeat(rating as usize),
                FontId::proportional(11.),
                Color32::from_rgb(240, 200, 80),
            );
            painter.text(
                bar.right_center() - vec2(6., 0.),
                Align2::RIGHT_CENTER,
                badges.trim(),
                FontId::proportional(11.),
                Color32::WHITE,
            );
        }
        if let Some(l) = item["marks"]["label"].as_u64().filter(|&l| l < 5) {
            painter.rect_filled(
                Rect::from_min_size(rect.min + vec2(5., 5.), vec2(10., 10.)),
                5,
                LABELS[l as usize],
            );
        }
        if current || selected {
            painter.rect_stroke(
                rect,
                4,
                Stroke::new(if current { 2.5 } else { 1.5 }, ACCENT),
                StrokeKind::Inside,
            );
        }
    }

    pub(crate) fn grid_view(&mut self, ui: &mut egui::Ui) {
        let visible = self.visible();
        if visible.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(if self.listing {
                        "読み込み中…"
                    } else if self.source == "local" {
                        "写真がありません。「＋ 写真を追加」か、ウィンドウにドラッグして追加します。"
                    } else {
                        "該当する写真がありません。"
                    })
                    .color(Color32::from_gray(150)),
                );
            });
            return;
        }
        let gap = 6.;
        let cell = self.grid_size;
        let width = ui.available_width() - 16.;
        let cols = ((width + gap) / (cell + gap)).floor().max(1.) as usize;
        let cell = (width - gap * (cols as f32 - 1.)) / cols as f32;
        let rows = visible.len().div_ceil(cols);
        let current = self.photo.as_ref().map(|p| p.id.clone());
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if self.scroll_to_current
            && let Some(cur) = &current
            && let Some(pos) = visible
                .iter()
                .position(|&i| self.items[i]["id"] == json!(cur))
        {
            let row = pos / cols;
            // Only when the photo is out of view: a click must not move the grid.
            let (first, last) = self.grid_rows;
            if row <= first || row + 1 >= last {
                scroll = scroll.vertical_scroll_offset(((row as f32) * (cell + gap) - 80.).max(0.));
            }
            self.scroll_to_current = false;
        }
        let mut clicked: Option<(String, bool, bool)> = None;
        let mut near_end = false;
        scroll.show_rows(ui, cell + gap, rows, |ui, range| {
            self.grid_rows = (range.start, range.end);
            ui.add_space(6.);
            for row in range.clone() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.add_space(8.);
                    for col in 0..cols {
                        let k = row * cols + col;
                        let Some(&i) = visible.get(k) else { break };
                        let (rect, res) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                        let item = self.items[i].clone();
                        let id = text(&item, "id");
                        let sel = self.selected.contains(&id);
                        let cur = current.as_deref() == Some(&id);
                        self.thumb_rect(ui, rect, &item, sel, cur);
                        let res = res.on_hover_text(text(&item, "name"));
                        if res.double_clicked() {
                            clicked = Some((id, true, false));
                        } else if res.clicked() {
                            let multi = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                            clicked = Some((id, false, multi));
                        }
                    }
                });
            }
            if range.end + 3 >= rows {
                near_end = true;
            }
        });
        if near_end && self.next.is_some() && !self.listing {
            self.load_list(true);
        }
        if let Some((id, open, multi)) = clicked {
            if multi {
                if !self.selected.remove(&id) {
                    self.selected.insert(id);
                }
            } else {
                self.selected = [id.clone()].into();
                if open {
                    self.open(&id, true);
                } else if current.as_deref() != Some(&id) {
                    self.open(&id, false);
                }
            }
        }
    }

    pub(crate) fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.grid, format!("{} グリッド", icons::LAYOUT_GRID))
                .on_hover_text("グリッド（G）")
                .clicked()
            {
                self.grid = true;
            }
            if ui
                .add_enabled(
                    self.photo.is_some(),
                    egui::Button::selectable(
                        !self.grid,
                        format!("{} 詳細", icons::RECTANGLE_HORIZONTAL),
                    ),
                )
                .on_hover_text("詳細（D）")
                .clicked()
            {
                self.grid = false;
                self.request_render(false);
            }
            ui.separator();
            let rating = self
                .photo
                .as_ref()
                .map(|p| {
                    p.v["marks"]["rating"]
                        .as_i64()
                        .or_else(|| p.v["exif"]["rating"].as_i64())
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            for n in 1..=5 {
                let on = n <= rating;
                let star = RichText::new(if on { "★" } else { "☆" })
                    .size(16.)
                    .color(if on {
                        Color32::from_rgb(240, 200, 80)
                    } else {
                        Color32::from_gray(150)
                    });
                if ui
                    .add_enabled(self.photo.is_some(), egui::Button::new(star).frame(false))
                    .on_hover_text(format!("{n} つ星（{n}）"))
                    .clicked()
                {
                    self.mark("rating", (n != rating).then(|| json!(n)));
                }
            }
            let flag = self
                .photo
                .as_ref()
                .and_then(|p| p.v["marks"]["flag"].as_i64())
                .unwrap_or(0);
            if ui
                .add_enabled(
                    self.photo.is_some(),
                    egui::Button::selectable(flag == 1, format!("{} 採用", icons::FLAG)),
                )
                .on_hover_text("採用（Z）")
                .clicked()
            {
                self.mark("flag", (flag != 1).then(|| json!(1)));
            }
            if ui
                .add_enabled(
                    self.photo.is_some(),
                    egui::Button::selectable(flag == -1, format!("{} 除外", icons::FLAG_OFF)),
                )
                .on_hover_text("除外（X）")
                .clicked()
            {
                self.mark("flag", (flag != -1).then(|| json!(-1)));
            }
            let fav = self.photo.as_ref().is_some_and(|p| p.v["favorite"] == true);
            if ui
                .add_enabled(
                    self.photo.is_some(),
                    egui::Button::selectable(fav, icons::HEART),
                )
                .on_hover_text("お気に入り")
                .clicked()
            {
                self.toggle_favorite();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.grid {
                    ui.add(egui::Slider::new(&mut self.grid_size, 110.0..=360.0).show_value(false))
                        .on_hover_text("グリッドサイズ");
                    let n = self.visible().len();
                    ui.label(
                        RichText::new(format!(
                            "{n}{} 枚{}",
                            if self.next.is_some() { "+" } else { "" },
                            if self.selected.len() > 1 {
                                format!("（{} 枚を選択）", self.selected.len())
                            } else {
                                String::new()
                            }
                        ))
                        .small(),
                    );
                } else {
                    if ui.selectable_label(self.zoom >= 1., "100%").clicked() {
                        self.zoom = if self.zoom >= 1. { 0. } else { 1. };
                        self.pan = Vec2::ZERO;
                        self.request_render(false);
                    }
                    if ui.selectable_label(self.zoom == 0., "全体").clicked() {
                        self.zoom = 0.;
                        self.pan = Vec2::ZERO;
                        self.request_render(false);
                    }
                    if ui
                        .selectable_label(self.show_before, "編集前")
                        .on_hover_text("編集前と比較（Y または \\）")
                        .clicked()
                    {
                        self.toggle_before();
                    }
                    if ui
                        .button(icons::CHEVRON_RIGHT)
                        .on_hover_text("次の写真（→）")
                        .clicked()
                    {
                        self.step(1);
                    }
                    if ui
                        .button(icons::CHEVRON_LEFT)
                        .on_hover_text("前の写真（←）")
                        .clicked()
                    {
                        self.step(-1);
                    }
                }
            });
        });
        if !self.grid {
            self.filmstrip(ui);
        } else {
            // Shown again later, the filmstrip starts at the current photo.
            self.strip_view = (0., 0.);
        }
    }

    fn filmstrip(&mut self, ui: &mut egui::Ui) {
        let visible = self.visible();
        let current = self.photo.as_ref().map(|p| p.id.clone());
        let size = self.prefs.film_size();
        let mut clicked = None;
        let mut scroll = egui::ScrollArea::horizontal()
            .id_salt("strip")
            .auto_shrink([false, true]);
        if self.strip_view == (0., 0.) {
            self.scroll_to_current = true;
            self.strip_tries = 0;
        }
        if self.scroll_to_current
            && let Some(cur) = &current
            && let Some(pos) = visible
                .iter()
                .position(|&i| self.items[i]["id"] == json!(cur))
        {
            let x = pos as f32 * (size + 4.);
            let (left, right) = self.strip_view;
            // The strip's width settles a frame or two after it appears (the
            // editor panel opens beside it), so check again on the next frames
            // before calling the photo in view.
            let out = x < left || x + size > right;
            if self.strip_tries < 3 || (out && self.strip_tries < 8) {
                self.strip_tries += 1;
                if out {
                    scroll = scroll
                        .horizontal_scroll_offset((x - ui.available_width() / 2.).max(0.));
                }
                ui.ctx().request_repaint();
            } else {
                self.scroll_to_current = false;
                self.strip_tries = 0;
            }
        }
        let mut near_end = false;
        scroll.show_viewport(ui, |ui, view| {
            self.strip_view = (view.left(), view.right());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (k, &i) in visible.iter().enumerate() {
                    let x = k as f32 * (size + 4.);
                    if x + size < view.left() - 400. || x > view.right() + 400. {
                        // A placeholder of the same size: unlike add_space, it
                        // counts toward the strip's width even after the last
                        // drawn item, so scrolling can reach the end.
                        ui.allocate_exact_size(vec2(size, size), Sense::hover());
                        continue;
                    }
                    let (rect, res) = ui.allocate_exact_size(vec2(size, size), Sense::click());
                    let item = self.items[i].clone();
                    let id = text(&item, "id");
                    let cur = current.as_deref() == Some(&id);
                    self.thumb_rect(ui, rect, &item, false, cur);
                    if res.clicked() {
                        clicked = Some(id);
                    }
                    if k + 10 >= visible.len() && x <= view.right() + 400. {
                        near_end = true;
                    }
                }
            });
        });
        if near_end && self.next.is_some() && !self.listing {
            self.load_list(true);
        }
        if let Some(id) = clicked {
            self.selected = [id.clone()].into();
            self.open(&id, true);
        }
    }

    /// Where the developed picture sits in the stage, given zoom and pan.
    fn image_rect(&self, stage: Rect, size: Vec2, ppp: f32) -> Rect {
        let fit = (stage.width() / size.x).min(stage.height() / size.y);
        if self.zoom <= 0. {
            Rect::from_center_size(stage.center(), size * fit)
        } else {
            // 100%: one pixel of the developed original per screen pixel.
            let p = self.photo.as_ref();
            let w = p.and_then(|p| p.v["width"].as_f64()).unwrap_or(0.) as f32;
            let h = p.and_then(|p| p.v["height"].as_f64()).unwrap_or(0.) as f32;
            let long = w.max(h).max(size.x.max(size.y));
            let scale = long / size.x.max(size.y) * self.zoom / ppp;
            Rect::from_center_size(stage.center() + self.pan, size * scale.max(fit))
        }
    }

    pub(crate) fn stage(&mut self, ui: &mut egui::Ui) {
        let whole = ui.max_rect().shrink(14.);
        // While comparing, the edited photo takes the left half.
        let stage = if self.pair.is_some() {
            Rect::from_min_max(whole.min, pos2(whole.center().x - 6., whole.max.y))
        } else {
            whole
        };
        let ppp = ui.ctx().pixels_per_point();
        self.stage_px = stage.width().max(stage.height()) * ppp;
        let res = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
        let Some(p) = &self.photo else { return };
        let painter = ui.painter_at(ui.max_rect());
        let tex = if self.show_before {
            self.before.as_ref().or(self.preview.as_ref())
        } else {
            self.preview.as_ref()
        };
        let current_thumb = match self.thumbs.get(&p.id) {
            Some(Thumb::Ready(t)) => Some(t.clone()),
            _ => None,
        };
        let fresh = self.preview_id == p.id;
        let showing = tex.filter(|_| fresh).cloned().or(current_thumb);
        let Some(t) = showing else {
            painter.text(
                stage.center(),
                Align2::CENTER_CENTER,
                "現像中…",
                FontId::proportional(14.),
                Color32::from_gray(140),
            );
            return;
        };
        let size = t.resolution_vec2();
        // During the crop tool, the full frame is laid out by the original's ratio.
        let rect = self.image_rect(stage, size, ppp);
        painter.image(
            t.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        self.draw_overlay(ui, rect);
        self.pair_side(ui, whole);
        let name = text(&p.v, "name");
        let label = if self.show_before {
            format!("{name}　·　編集前")
        } else {
            name
        };
        painter.text(
            ui.max_rect().left_top() + vec2(10., 8.),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(12.5),
            Color32::from_gray(if self.show_before { 255 } else { 170 }),
        );
        if self.picker {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if res.clicked()
                && let Some(pos) = res.interact_pointer_pos()
                && rect.contains(pos)
            {
                let n = (pos - rect.min) / rect.size();
                self.pick_neutral([n.x, n.y]);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.picker = false;
            }
            return;
        }
        if self.tool == Tool::Crop {
            self.crop_overlay(ui, &res, rect);
            return;
        }
        if matches!(self.tool, Tool::Heal | Tool::Mask) && self.mask_overlay(ui, &res, rect) {
            return;
        }
        if self.zoom > 0. && res.dragged() {
            self.pan += res.drag_delta();
        }
        if res.double_clicked() {
            self.zoom = if self.zoom > 0. { 0. } else { 1. };
            self.pan = Vec2::ZERO;
            if let Some(pos) = res.interact_pointer_pos()
                && self.zoom > 0.
            {
                let after = self.image_rect(stage, size, ppp);
                let rel = (pos - rect.min) / rect.size();
                let target = after.min + rel * after.size();
                self.pan = pos - target;
            }
            self.request_render(false);
        }
    }

    /// The comparison candidate, shown from its thumbnail on the right half.
    fn pair_side(&self, ui: &egui::Ui, whole: Rect) {
        let Some(id) = self.pair.clone() else { return };
        let side = Rect::from_min_max(pos2(whole.center().x + 6., whole.min.y), whole.max);
        let painter = ui.painter_at(side.expand(14.));
        let item = self.items.iter().find(|v| v["id"] == json!(id)).cloned();
        let name = item.as_ref().map(|v| text(v, "name")).unwrap_or_default();
        match self.thumbs.get(&id) {
            Some(Thumb::Ready(t)) => {
                let size = t.resolution_vec2();
                let k = (side.width() / size.x).min(side.height() / size.y);
                let r = Rect::from_center_size(side.center(), size * k);
                painter.image(
                    t.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            _ => {
                painter.text(
                    side.center(),
                    Align2::CENTER_CENTER,
                    "読み込み中…",
                    FontId::proportional(14.),
                    Color32::from_gray(140),
                );
            }
        }
        let stars = item
            .as_ref()
            .and_then(|v| v["rating"].as_u64())
            .map(|n| "★".repeat(n as usize))
            .unwrap_or_default();
        painter.text(
            side.left_top() + vec2(4., -6.),
            Align2::LEFT_TOP,
            format!("候補　{name}　{stars}"),
            FontId::proportional(12.5),
            Color32::from_gray(190),
        );
    }

    fn crop_overlay(&mut self, ui: &egui::Ui, res: &egui::Response, rect: Rect) {
        let Some(p) = &self.photo else { return };
        let saved = p.edits["crop"]
            .as_array()
            .filter(|a| a.len() == 4)
            .map(|a| {
                [
                    a[0].as_f64().unwrap_or(0.) as f32,
                    a[1].as_f64().unwrap_or(0.) as f32,
                    a[2].as_f64().unwrap_or(1.) as f32,
                    a[3].as_f64().unwrap_or(1.) as f32,
                ]
            })
            .unwrap_or([0., 0., 1., 1.]);
        let mut c = self.crop_draft.unwrap_or(saved);
        let to_screen = |x: f32, y: f32| {
            pos2(
                rect.left() + x * rect.width(),
                rect.top() + y * rect.height(),
            )
        };
        let to_norm = |p: Pos2| {
            (
                ((p.x - rect.left()) / rect.width()).clamp(0., 1.),
                ((p.y - rect.top()) / rect.height()).clamp(0., 1.),
            )
        };
        if res.drag_started()
            && let Some(pos) = res.interact_pointer_pos()
        {
            let (x, y) = to_norm(pos);
            let inside = x > c[0] && x < c[2] && y > c[1] && y < c[3];
            let edge = |a: f32, b: f32| (a - b).abs() * rect.width().max(rect.height()) < 14.;
            let mode = if edge(x, c[0]) || edge(x, c[2]) || edge(y, c[1]) || edge(y, c[3]) {
                // Resize from the nearest corner.
                let cx = if (x - c[0]).abs() < (x - c[2]).abs() {
                    0
                } else {
                    2
                };
                let cy = if (y - c[1]).abs() < (y - c[3]).abs() {
                    1
                } else {
                    3
                };
                10 + cx * 4 + cy
            } else if inside {
                1
            } else {
                c = [x, y, x, y];
                2
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::unique("crop-mode"), mode));
        }
        if res.dragged()
            && let Some(pos) = res.interact_pointer_pos()
        {
            let mode: i32 = ui
                .ctx()
                .data(|d| d.get_temp(egui::Id::unique("crop-mode")))
                .unwrap_or(0);
            let (x, y) = to_norm(pos);
            let d = res.drag_delta() / rect.size();
            match mode {
                1 => {
                    let dx = d.x.clamp(-c[0], 1. - c[2]);
                    let dy = d.y.clamp(-c[1], 1. - c[3]);
                    c = [c[0] + dx, c[1] + dy, c[2] + dx, c[3] + dy];
                }
                2 => {
                    c[2] = x;
                    c[3] = y;
                }
                m if m >= 10 => {
                    let cx = ((m - 10) / 4) as usize;
                    let cy = ((m - 10) % 4) as usize;
                    c[cx] = x;
                    c[cy] = y;
                }
                _ => {}
            }
            // Keep the ratio while drawing or resizing.
            if self.crop_ratio != 0. && mode != 1 {
                let ratio = self.adjusted_ratio(rect);
                let w = (c[2] - c[0]).abs();
                let h = w * rect.width() / rect.height() / ratio;
                c[3] = c[1] + h * if c[3] >= c[1] { 1. } else { -1. };
            }
            self.crop_draft = Some(c);
        }
        if res.drag_stopped() {
            let n = [
                c[0].min(c[2]),
                c[1].min(c[3]),
                c[0].max(c[2]),
                c[1].max(c[3]),
            ];
            self.crop_draft = (n[2] - n[0] > 0.01 && n[3] - n[1] > 0.01).then_some(n);
        }
        let n = [
            c[0].min(c[2]),
            c[1].min(c[3]),
            c[0].max(c[2]),
            c[1].max(c[3]),
        ];
        let r = Rect::from_min_max(to_screen(n[0], n[1]), to_screen(n[2], n[3]));
        let painter = ui.painter();
        let shade = Color32::from_black_alpha(150);
        for s in [
            Rect::from_min_max(rect.min, pos2(rect.right(), r.top())),
            Rect::from_min_max(pos2(rect.left(), r.bottom()), rect.max),
            Rect::from_min_max(pos2(rect.left(), r.top()), pos2(r.left(), r.bottom())),
            Rect::from_min_max(pos2(r.right(), r.top()), pos2(rect.right(), r.bottom())),
        ] {
            painter.rect_filled(s, 0, shade);
        }
        painter.rect_stroke(r, 0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for i in 1..3 {
            let t = i as f32 / 3.;
            let x = r.left() + r.width() * t;
            let y = r.top() + r.height() * t;
            painter.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(0.7, Color32::from_white_alpha(120)),
            );
            painter.line_segment(
                [pos2(r.left(), y), pos2(r.right(), y)],
                Stroke::new(0.7, Color32::from_white_alpha(120)),
            );
        }
        for corner in [
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        ] {
            painter.rect_filled(
                Rect::from_center_size(corner, vec2(9., 9.)),
                2,
                Color32::WHITE,
            );
        }
    }

    /// The crop ratio in screen terms. -1 means the original's ratio.
    pub(crate) fn adjusted_ratio(&self, rect: Rect) -> f32 {
        if self.crop_ratio < 0. {
            rect.width() / rect.height()
        } else {
            self.crop_ratio
        }
    }
}
