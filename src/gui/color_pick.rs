//! Choosing a colour for a layer: a swatch that opens a square of saturation
//! and brightness, a hue bar, a hex field, ready colours, and a pipette that
//! takes the colour from the photo.
use super::{ACCENT, DIM, LINE, Lumen, TEXT, Want, button, theme};
use gpui::{
    AnyElement, Bounds, Context, Entity, Hsla, MouseButton, MouseDownEvent, Pixels, Point,
    SharedString, Window, canvas, div, linear_color_stop, linear_gradient, prelude::*, px,
    relative, rgb,
};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::json;
use std::{cell::Cell, rc::Rc};

const READY: [u32; 16] = [
    0x000000, 0x404040, 0x808080, 0xc0c0c0, 0xffffff, 0xf5f1e8, 0xe04b3a, 0xf08a24, 0xf2c14e,
    0x7fbf3f, 0x1f8a70, 0x41b8c4, 0x2f6fd6, 0x203060, 0x6b4bd6, 0xb03a7a,
];

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Square,
    Hue,
}

/// The colour being edited.
pub(super) struct ColorEdit {
    /// Where it is stored, as a slider key: `fill.color`.
    path: String,
    name: &'static str,
    /// Hue 0–360, saturation and value 0–1. Kept here so that grey and black
    /// do not lose their hue.
    hsv: [f32; 3],
    input: Entity<InputState>,
    square: Rc<Cell<Bounds<Pixels>>>,
    bar: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Part>,
    /// The next press on the photo takes its colour.
    from_photo: bool,
}

fn to_rgb([h, s, v]: [f32; 3]) -> u32 {
    let f = |n: f32| {
        let k = (n + h / 60.).rem_euclid(6.);
        let c = v - v * s * k.min(4. - k).clamp(0., 1.);
        (c * 255.).round().clamp(0., 255.) as u32
    };
    f(5.) << 16 | f(3.) << 8 | f(1.)
}

fn to_hsv(c: u32) -> [f32; 3] {
    let [r, g, b] = [c >> 16, c >> 8, c].map(|x| (x & 255) as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d <= 0. {
        return [0., 0., max];
    }
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [(h * 60.).rem_euclid(360.), d / max, max]
}

fn solid(c: u32) -> Hsla {
    rgb(c).into()
}

impl Lumen {
    /// A named colour of the selected layer; its swatch opens the picker.
    pub(super) fn color_field(
        &mut self,
        path: String,
        name: &'static str,
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = theme::parse_hex(&current.to_lowercase()).unwrap_or(0x808080);
        let open = self.color.as_ref().is_some_and(|c| c.path == path);
        let key = path.clone();
        let head = div()
            .id(SharedString::from(format!("color-{path}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .text_sm()
            .cursor_pointer()
            .child(div().flex_1().text_color(rgb(DIM())).child(name))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child(theme::hex(now)),
            )
            .child(
                div()
                    .w(px(40.))
                    .h(px(20.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if open { ACCENT() } else { LINE() }))
                    .bg(rgb(now)),
            )
            .on_click(cx.listener(move |v, _, window, cx| {
                if v.color.take().is_none_or(|c| c.path != key) {
                    v.open_color(key.clone(), name, now, window, cx);
                }
                cx.notify();
            }));
        let mut col = div().flex().flex_col().py_1().gap_1().child(head);
        if open {
            col = col.child(self.color_panel(now, cx));
        }
        col.into_any_element()
    }

    fn open_color(
        &mut self,
        path: String,
        name: &'static str,
        now: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(theme::hex(now), window, cx);
            s
        });
        cx.subscribe_in(&input, window, |v, input, ev: &InputEvent, _, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let typed = input.read(cx).value().trim().to_lowercase();
            if let Some(c) = theme::parse_hex(&typed)
                && v.color.as_ref().is_some_and(|e| to_rgb(e.hsv) != c)
            {
                v.color_set(to_hsv(c), true, cx);
            }
        })
        .detach();
        self.color = Some(ColorEdit {
            path,
            name,
            hsv: to_hsv(now),
            input,
            square: Default::default(),
            bar: Default::default(),
            drag: None,
            from_photo: false,
        });
    }

    fn color_set(&mut self, hsv: [f32; 3], done: bool, cx: &mut Context<Self>) {
        let Some(c) = &mut self.color else { return };
        c.hsv = hsv;
        let (path, name) = (c.path.clone(), c.name);
        let Some((section, field)) = super::layers::parse_layer_key(&path) else {
            return;
        };
        let photo = !Self::is_ui_only(section);
        if photo {
            self.begin();
        }
        self.layer_put(section, field, json!(theme::hex(to_rgb(hsv))));
        if !photo {
            cx.notify();
            return;
        }
        self.spot_changed(section, field);
        if done {
            self.commit(name);
        } else {
            self.send_render(Want::Live);
        }
        cx.notify();
    }

    /// Follows the stored colour after undo or another layer is chosen.
    pub(super) fn sync_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &self.color else { return };
        let stored = super::layers::parse_layer_key(&c.path)
            .map(|(section, field)| self.layer_value(section, field))
            .and_then(|v| theme::parse_hex(&v.as_str()?.to_lowercase()));
        let Some(c) = &mut self.color else { return };
        if let Some(now) = stored.filter(|&s| s != to_rgb(c.hsv)) {
            c.hsv = to_hsv(now);
        }
        let shown = theme::hex(to_rgb(c.hsv));
        let input = c.input.clone();
        if input.read(cx).value().trim().to_lowercase() != shown {
            input.update(cx, |s, cx| s.set_value(shown, window, cx));
        }
    }

    pub(super) fn color_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.color
            .as_ref()
            .is_some_and(|c| gpui::Focusable::focus_handle(c.input.read(cx), cx).is_focused(window))
    }

    pub(super) fn color_dragging(&self) -> bool {
        self.color.as_ref().is_some_and(|c| c.drag.is_some())
    }

    pub(super) fn color_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(c) = &self.color else { return };
        let Some(part) = c.drag else { return };
        let b = if part == Part::Square {
            c.square.get()
        } else {
            c.bar.get()
        };
        let x = (f32::from(at.x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.);
        let y = (f32::from(at.y - b.origin.y) / f32::from(b.size.height).max(1.)).clamp(0., 1.);
        let [h, s, v] = c.hsv;
        let hsv = match part {
            Part::Square => [h, x, 1. - y],
            Part::Hue => [(x * 360.).min(359.9), s, v],
        };
        self.color_set(hsv, false, cx);
    }

    pub(super) fn color_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &mut self.color else { return };
        if c.drag.take().is_some() {
            let name = c.name;
            self.sync_color(window, cx);
            self.commit(name);
            cx.notify();
        }
    }

    /// A press on the photo while its colour is being taken.
    pub(super) fn color_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.color.as_ref().is_some_and(|c| c.from_photo) {
            return false;
        }
        if let Some(c) = &mut self.color {
            c.from_photo = false;
        }
        if let Some(c) = self.sample_photo(ev.position) {
            let [r, g, b] = c.map(|v| (v * 255.).round() as u32);
            self.color_set(to_hsv(r << 16 | g << 8 | b), true, cx);
            self.sync_color(window, cx);
        }
        true
    }

    fn color_panel(&mut self, now: u32, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = &self.color else {
            return div().into_any_element();
        };
        // Undo and other layers change the colour behind the picker's back.
        let hsv = if to_rgb(c.hsv) == now {
            c.hsv
        } else {
            to_hsv(now)
        };
        let [h, s, v] = hsv;
        let (square, bar) = (c.square.clone(), c.bar.clone());
        let (input, from_photo) = (c.input.clone(), c.from_photo);
        let clear = |c: u32| solid(c).opacity(0.);
        let grab = |part: Part| {
            cx.listener(move |v: &mut Lumen, ev: &MouseDownEvent, _, cx| {
                if let Some(c) = &mut v.color {
                    c.drag = Some(part);
                }
                v.color_move(ev.position, cx);
            })
        };
        let ring = |size: f32| {
            div()
                .absolute()
                .size(px(size))
                .rounded_full()
                .border_2()
                .border_color(rgb(0xffffff))
                .shadow_sm()
        };
        let field = div()
            .id("color-square")
            .relative()
            .w_full()
            .h(px(130.))
            .rounded_md()
            .overflow_hidden()
            .cursor_crosshair()
            .bg(rgb(to_rgb([h, 1., 1.])))
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(solid(0xffffff), 0.),
                linear_color_stop(clear(0xffffff), 1.),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                0.,
                linear_color_stop(solid(0), 0.),
                linear_color_stop(clear(0), 1.),
            )))
            .child(
                canvas(move |b, _, _| square.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                ring(12.)
                    .left(relative(s))
                    .top(relative(1. - v))
                    .ml(px(-6.))
                    .mt(px(-6.))
                    .bg(rgb(now)),
            )
            .on_mouse_down(MouseButton::Left, grab(Part::Square));
        let mut stripes = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(3.))
            .h(px(10.))
            .flex()
            .flex_row();
        for i in 0..6 {
            let at = |k: i32| solid(to_rgb([k as f32 * 60., 1., 1.]));
            stripes = stripes.child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(at(i), 0.),
                linear_color_stop(at(i + 1), 1.),
            )));
        }
        let hue = div()
            .id("color-hue")
            .relative()
            .w_full()
            .h(px(16.))
            .cursor_pointer()
            .child(stripes)
            .child(
                canvas(move |b, _, _| bar.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                ring(16.)
                    .left(relative(h / 360.))
                    .ml(px(-8.))
                    .bg(rgb(to_rgb([h, 1., 1.]))),
            )
            .on_mouse_down(MouseButton::Left, grab(Part::Hue));
        let mut ready = div().flex().flex_row().flex_wrap().gap_1();
        for c in READY {
            ready = ready.child(
                div()
                    .id(SharedString::from(format!("color-ready-{c:06x}")))
                    .size(px(18.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(if c == now { ACCENT() } else { LINE() }))
                    .bg(rgb(c))
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.color_set(to_hsv(c), true, cx);
                        v.sync_color(window, cx);
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded_md()
            .bg(rgb(theme::BG()))
            .text_color(rgb(TEXT()))
            .child(field)
            .child(hue)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&input).small()))
                    .child(button("color-photo", "写真から選ぶ", from_photo).on_click(
                        cx.listener(|v, _, _, cx| {
                            if let Some(c) = &mut v.color {
                                c.from_photo = !c.from_photo;
                            }
                            cx.notify();
                        }),
                    )),
            )
            .child(ready)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip() {
        for c in READY
            .into_iter()
            .chain([0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xfedcba])
        {
            assert_eq!(to_rgb(to_hsv(c)), c, "{c:06x}");
        }
        assert_eq!(to_rgb([120., 1., 1.]), 0x00ff00);
        assert_eq!(to_rgb([360., 1., 1.]), 0xff0000);
    }
}
