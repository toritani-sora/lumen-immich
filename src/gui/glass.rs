//! The Glass UI style: the photo fills the window, softly blurred and
//! darkened, and every control floats over it on smoked-glass panels: a
//! pill at the top, the library on the left, the tool dock and inspector
//! on the right, and the rating bar and filmstrip in a pill under the photo.
//! The browser draws the same in `static/ui-styles.css`.
use super::tools::icon;
use super::{LIBRARY_W, Lumen, dialogs, render::bgra, text, theme};
use gpui::{
    AnyElement, Context, ObjectFit, RenderImage, Window, div, img, prelude::*, px, rgb, rgba,
};
use image::RgbImage;
use std::sync::Arc;

/// Space around and between the floating panels.
pub(super) const PAD: f32 = 14.;

/// The photo, small, blurred and darkened: under smoked glass it reads as
/// frosted glass, which GPUI cannot blur by itself.
pub(super) fn backdrop(rgb_img: &RgbImage) -> Arc<RenderImage> {
    let w = 220u32;
    let h = (rgb_img.height() as u64 * w as u64 / rgb_img.width().max(1) as u64).max(1) as u32;
    let small = image::imageops::thumbnail(rgb_img, w, h);
    let mut soft = image::imageops::blur(&small, 7.);
    for p in soft.pixels_mut() {
        let [r, g, b] = p.0.map(|c| c as f32);
        let grey = 0.299 * r + 0.587 * g + 0.114 * b;
        // A little more colour, then darker, so text on glass stays legible.
        p.0 = [r, g, b].map(|c| ((grey + (c - grey) * 1.3) * 0.58).clamp(0., 255.) as u8);
    }
    bgra(&soft)
}

/// A round icon button on glass.
fn round(id: &'static str, glyph: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(34.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(on, |d| d.bg(rgba(0xffffff26)))
        .hover(|s| s.bg(rgba(0xffffff1f)))
        .child(icon(glyph, 17.).text_color(rgb(0xe9e9ee)))
}

/// One half of a segmented control: a white pill when chosen.
fn segment(id: &'static str, label: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(14.))
        .py(px(5.))
        .rounded_full()
        .text_sm()
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgba(0xf5f5f7f0))
                .text_color(rgb(theme::GLASS_INK))
                .font_weight(gpui::FontWeight::SEMIBOLD)
        })
        .when(!on, |d| {
            d.text_color(rgba(0xf5f5f7c0))
                .hover(|s| s.text_color(rgb(0xffffff)))
        })
        .child(label)
}

fn sep() -> gpui::Div {
    div().w(px(1.)).h(px(18.)).mx_1().bg(rgba(0xffffff24))
}

impl Lumen {
    pub(super) fn glass_on(&self) -> bool {
        theme::STYLE_NOW() == theme::GLASS && !self.clean
    }

    /// Keeps the blurred backdrop in step with the latest exact frame.
    pub(super) fn refresh_backdrop(&mut self, cx: &mut Context<Self>) {
        if theme::STYLE_NOW() != theme::GLASS {
            return;
        }
        if let Some(rgb_img) = self.last_rgb.clone() {
            let fresh = backdrop(&rgb_img);
            if let Some(old) = self.backdrop.replace(fresh) {
                cx.drop_image(old, None);
            }
        }
    }

    /// The top pill: name, the grid and develop segments, the actions as
    /// icons and export as the one white button.
    fn glass_top(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let name = self
            .photo
            .as_ref()
            .map(|p| text(&p.v, "name"))
            .unwrap_or_default();
        let note = self
            .note
            .as_ref()
            .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(4))
            .map(|(t, _)| t.clone())
            .or_else(|| self.busy.clone());
        let caption = note.clone().unwrap_or(name);
        let connected = self.status["connected"] == true;
        let pill = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .pl(px(18.))
            .pr(px(6.))
            .py(px(6.))
            .bg(theme::SURFACE())
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xf5f5f7))
                    .mr_2()
                    .child("Lumen"),
            )
            .child(
                div()
                    .max_w(px(300.))
                    .truncate()
                    .text_sm()
                    .text_color(if note.is_some() {
                        rgb(0xf5f5f7)
                    } else {
                        rgb(0xa9a9b2)
                    })
                    .mr_2()
                    .child(caption),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded_full()
                    .bg(rgba(0xffffff14))
                    .child(
                        segment("g-grid", "グリッド", self.grid).on_click(cx.listener(
                            |v, _, _, cx| {
                                v.grid = true;
                                v.follow = true;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        segment("g-detail", "現像", !self.grid).on_click(cx.listener(
                            |v, _, _, cx| {
                                v.grid = false;
                                v.follow = true;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(sep())
            .child(
                round("g-library", "panel-left", self.show_library).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.show_library = !v.show_library;
                        cx.notify();
                    },
                )),
            )
            .child(
                round("g-undo", "undo-2", false)
                    .on_click(cx.listener(|v, _, window, cx| v.undo(false, window, cx))),
            )
            .child(
                round("g-redo", "redo-2", false)
                    .on_click(cx.listener(|v, _, window, cx| v.undo(true, window, cx))),
            )
            .child(
                round("g-import", "plus", false).on_click(cx.listener(|v, _, _, cx| v.import(cx))),
            )
            .child(sep())
            .child(
                round("g-workspace", "panels-top-left", false)
                    .on_click(cx.listener(|v, _, window, cx| v.open_workspaces(window, cx))),
            )
            .child(
                round("g-web", "monitor", false).on_click(cx.listener(|v, _, _, cx| {
                    cx.open_url(&v.web);
                    v.toast("ブラウザ版を開きました。編集はこの画面と共有されます。");
                    cx.notify();
                })),
            )
            .child(
                round("g-phone", "smartphone", self.phone["enabled"] == true)
                    .on_click(cx.listener(|v, _, window, cx| v.open_phone(window, cx))),
            )
            .child(
                round(
                    "g-cloud",
                    if connected { "cloud" } else { "cloud-off" },
                    connected,
                )
                .on_click(cx.listener(|v, _, window, cx| v.open_connect(window, cx))),
            )
            .child(
                round("g-prefs", "settings", false).on_click(cx.listener(|v, _, window, cx| {
                    v.open_prefs(window, cx);
                    cx.notify();
                })),
            )
            .child(
                round("g-help", "circle-help", false).on_click(cx.listener(|v, _, _, cx| {
                    v.dialog = Some(dialogs::Dialog::Help);
                    cx.notify();
                })),
            )
            .child(
                round("g-more", "ellipsis", self.menu_open).on_click(cx.listener(|v, _, _, cx| {
                    v.menu_open = !v.menu_open;
                    cx.notify();
                })),
            )
            .child(
                div()
                    .id("g-export")
                    .ml_1()
                    .px(px(16.))
                    .py(px(7.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .bg(rgba(0xf5f5f7f0))
                    .text_color(rgb(theme::GLASS_INK))
                    .hover(|s| s.bg(rgb(0xffffff)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(icon("share", 15.).text_color(rgb(theme::GLASS_INK)))
                    .child("書き出し")
                    .on_click(cx.listener(|v, _, window, cx| v.open_export(window, cx))),
            );
        div()
            .flex_none()
            .flex()
            .justify_center()
            .child(theme::card(pill.rounded_full()).rounded_full())
            .into_any_element()
    }

    /// Everything under the window's top edge in the Glass style.
    pub(super) fn glass_body(
        &mut self,
        body: AnyElement,
        page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = window;
        if self.backdrop.is_none() && self.last_rgb.is_some() {
            self.refresh_backdrop(cx);
        }
        let backdrop = div()
            .absolute()
            .inset_0()
            .bg(rgb(0x0b0b0d))
            .children(
                self.backdrop
                    .clone()
                    .map(|b| img(b).size_full().object_fit(ObjectFit::Cover)),
            )
            // A soft vignette keeps the edges calm behind the panels.
            .child(div().absolute().inset_0().bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(gpui::hsla(0., 0., 0., 0.10), 0.),
                gpui::linear_color_stop(gpui::hsla(0., 0., 0., 0.42), 1.),
            )));
        let library = (self.show_library && !self.cull && !page).then(|| {
            theme::card(
                div()
                    .w(px(LIBRARY_W))
                    .h_full()
                    .flex()
                    .pb(px(14.))
                    .child(self.library(cx)),
            )
            .rounded(px(26.))
        });
        div()
            .size_full()
            .relative()
            .child(backdrop)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(PAD))
                    .child(self.glass_top(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            .gap(px(12.))
                            .children(library)
                            .child(body),
                    ),
            )
            .into_any_element()
    }

    /// The develop view in the Glass style: the photo floats in the open
    /// middle, the bar and filmstrip in one pill under it, then the dock
    /// and the inspector.
    pub(super) fn glass_develop(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let strip = self.strip;
        let under = theme::card(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .bg(theme::SURFACE())
                .child(self.bottom_bar(cx))
                .when(strip, |d| d.child(self.strip_view(cx))),
        )
        .rounded(px(22.));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.viewer(cx))
                    .when(!self.cull, |d| d.child(under)),
            )
            .when(!self.cull, |d| {
                d.child(
                    theme::card(div().flex().flex_col().child(self.rail(cx)))
                        .rounded(px(24.))
                        .self_center(),
                )
                .child(
                    // Space under the scrolling panel keeps its square clip off
                    // the card's rounded corners.
                    theme::card(div().h_full().flex().pb(px(14.)).child(self.tool_panel(cx)))
                        .rounded(px(26.)),
                )
            })
            .into_any_element()
    }
}
