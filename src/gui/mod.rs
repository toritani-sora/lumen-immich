//! The desktop editor, drawn with GPUI.
//!
//! It shares the studio, the renderer settings and the saved edits with the
//! browser, so a photo edited in one shows the same in the other.
mod actions;
mod catalog;
mod check;
mod color_page;
mod color_pick;
mod compare;
mod crop;
mod curve;
mod develop;
mod dialogs;
mod draw;
mod export_presets;
mod filter_model;
mod filters;
mod glass;
mod grade;
mod grade_extra;
mod handles;
mod layers;
mod library;
mod masks;
mod meta;
#[path = "../../rust/meters/lib.rs"]
#[allow(dead_code)]
mod meters;
mod node_graph;
mod on_photo;
mod phone;
mod point_color;
mod prefs;
mod recover;
mod render;
mod scopes;
mod stack;
mod theme;
mod tools;
mod workspaces;

use crate::library::App;
use anyhow::Result;
use futures::{StreamExt, channel::mpsc};
use gpui::{
    AnyElement, App as Cx, Bounds, Context, Entity, FocusHandle, KeyBinding, ObjectFit,
    RenderImage, ScrollStrategy, SharedString, Size, UniformListScrollHandle, Window, WindowBounds,
    WindowOptions, actions, div, img, prelude::*, px, rgb, size,
};
use gpui_component::{
    Root, Theme, ThemeMode, VirtualListScrollHandle, h_virtual_list, slider::SliderState,
};
use render::{Job, Rendered, Renderer};
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use tools::{Naming, Tool};

actions!(
    lumen,
    [
        Next,
        Previous,
        Undo,
        Redo,
        ToggleGrid,
        AddPhotos,
        Confirm,
        Cancel,
        CopySettings,
        PasteSettings
    ]
);

/// Sizes a live frame may take.
const LIVE_STEPS: [f32; 9] = [400., 560., 720., 960., 1280., 1600., 2048., 2560., 3200.];
const MAC: bool = cfg!(target_os = "macos");
const THUMB_RETRY: Duration = Duration::from_secs(15);
const CELL: f32 = 168.;
const LIBRARY_W: f32 = 200.;
const EDITOR_W: f32 = 320.;

pub(crate) enum Msg {
    Status(Result<V>),
    Albums(Result<V>),
    Batch {
        undo: bool,
        result: Result<V>,
    },
    Merged(Result<V>),
    Imported(Vec<Result<V>>),
    Connected(Result<V>),
    Fresh {
        seq: u64,
        result: Result<V>,
    },
    Listed {
        append: bool,
        seq: u64,
        result: Result<V>,
    },
    Photo {
        seq: u64,
        result: Result<V>,
    },
    Thumb {
        id: String,
        image: Result<Arc<RenderImage>>,
    },
    Rendered(Box<Rendered>),
    /// Local RAW files that match a photo whose original is missing.
    Candidates {
        id: String,
        result: Result<V>,
    },
    Recovered {
        id: String,
        result: Result<V>,
    },
    Phone {
        action: String,
        result: Result<V>,
    },
    Workspaces(Result<V>),
    Saved(Result<V>),
    Presets(Result<V>),
    Done(Result<String>),
    /// One effect drawn on the open photo's thumbnail.
    Sample {
        key: String,
        id: &'static str,
        image: Arc<RenderImage>,
    },
    Upright {
        id: String,
        result: Result<V>,
    },
    /// Where a photo lies over the open one, for the layer that places it.
    Aligned {
        id: String,
        layer: String,
        result: Result<V>,
    },
    /// How large a placed photo is.
    Boxed {
        key: String,
        value: Option<[f64; 5]>,
    },
    /// Settings to merge into a photo (auto tone, settings restored from Immich).
    Apply {
        id: String,
        name: &'static str,
        replace: bool,
        result: Result<V>,
    },
}

enum Thumb {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(Instant),
}

struct Photo {
    id: String,
    v: V,
    edits: V,
    saved: V,
}

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Live,
    Sharp,
    Exact,
}

pub(crate) struct Lumen {
    s: App,
    tx: mpsc::UnboundedSender<Msg>,
    /// Saves go through one thread so they reach the library in order.
    saver: std::sync::mpsc::Sender<(String, V)>,
    /// Set by `--desktop-check`.
    check: Option<check::Check>,
    renderer: Arc<Renderer>,
    thumb_queue: Arc<(Mutex<Vec<String>>, Condvar)>,
    focus: FocusHandle,
    status: V,
    source: String,
    items: Vec<V>,
    total: u64,
    list_seq: u64,
    listing: bool,
    grid: bool,
    thumbs: HashMap<String, Thumb>,
    photo: Option<Photo>,
    photo_seq: u64,
    frame: Option<Arc<RenderImage>>,
    frame_size: [u32; 2],
    shown_seq: u64,
    shown_exact: bool,
    render_seq: u64,
    live_size: f32,
    live_vote: i32,
    stage_px: f32,
    sliders: HashMap<String, (Entity<SliderState>, f32, String)>,
    sections: std::collections::HashSet<&'static str>,
    open_list: Option<SharedString>,
    /// The slider whose value is being typed.
    number: Option<(String, Entity<gpui_component::input::InputState>)>,
    tool: Tool,
    mask_sel: usize,
    mask_new: bool,
    /// The selected layer, and whether the panel offers new layers or photos.
    layer_sel: usize,
    layer_new: bool,
    layer_pick: bool,
    fx: layers::LayerUi,
    draw: draw::DrawUi,
    /// The layer colour being chosen.
    color: Option<color_pick::ColorEdit>,
    on_photo: on_photo::OnPhoto,
    inspect: bool,
    brush: f32,
    brush_erase: bool,
    stroke: Vec<[f32; 2]>,
    mask_drag: bool,
    /// Selection tools: the box being drawn (start, end) and the lasso outline.
    sel_box: Option<[f32; 4]>,
    lasso: Vec<[f32; 2]>,
    pointer: Option<gpui::Point<gpui::Pixels>>,
    naming: Option<Naming>,
    meta: meta::MetaFields,
    export_inputs: export_presets::ExportInputs,
    export_presets: Vec<(String, V)>,
    name_input: Entity<gpui_component::input::InputState>,
    crop_draft: Option<[f32; 4]>,
    crop_ratio: f32,
    crop_drag: Option<crop::CropDrag>,
    stage_bounds: Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    presets: Vec<V>,
    color_band: usize,
    curve_channel: &'static str,
    curve_bounds: Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    curve_drag: Option<usize>,
    grade_range: usize,
    cull: bool,
    pair: Option<String>,
    adv: filter_model::Adv,
    filter_presets: Vec<V>,
    filter_inputs: HashMap<String, Entity<gpui_component::input::InputState>>,
    filter_facet: Option<&'static str>,
    thumb_versions: HashMap<String, String>,
    last_rgb: Option<Arc<image::RgbImage>>,
    overlay: Option<Arc<RenderImage>>,
    scope_image: Option<Arc<RenderImage>>,
    peaking: bool,
    clip_lo: bool,
    clip_hi: bool,
    scope: bool,
    /// Which of `scopes::SCOPES` is shown.
    scope_mode: usize,
    /// Colour page preview: all nodes off, or the selected node's key.
    grade_bypass: bool,
    grade_matte: bool,
    /// The warper point being adjusted.
    warp_point: usize,
    /// RAW and JPEG pairs: 0 apart, 1 RAW on top, 2 JPEG on top.
    stack: i32,
    /// Shown photo id → its hidden partner, while pairs are stacked.
    stacked: HashMap<String, String>,
    stills: Vec<grade_extra::Still>,
    picker: bool,
    zoom: bool,
    pan: [f32; 2],
    pan_drag: Option<(gpui::Point<gpui::Pixels>, [f32; 2])>,
    scale_factor: f32,
    prefs: prefs::Prefs,
    show_library: bool,
    /// Photo only: no library, panels or filmstrip (F / Tab).
    clean: bool,
    /// The filmstrip under the photo (/).
    strip: bool,
    clipboard: Option<V>,
    batch_undo: Option<(String, usize)>,
    menu_open: bool,
    web: String,
    dialog: Option<dialogs::Dialog>,
    ui_values: HashMap<String, f32>,
    album: String,
    albums: Vec<V>,
    query: String,
    query_input: Entity<gpui_component::input::InputState>,
    raw_only: bool,
    favorite_only: bool,
    min_stars: i32,
    flag_filter: i32,
    edited_only: bool,
    sort: usize,
    shown: Vec<usize>,
    selected: std::collections::HashSet<String>,
    next: Option<u64>,
    grid_size: f32,
    show_before: bool,
    grade_node: usize,
    grade_tab: usize,
    grade_hue: usize,
    /// The colour page: the wheel picture, each wheel's place, a wheel or
    /// number being dragged, the page's scope and which panels show.
    wheel_img: Option<Arc<RenderImage>>,
    wheel_bounds: [Rc<std::cell::Cell<Bounds<gpui::Pixels>>>; 4],
    wheel_drag: Option<color_page::WheelDrag>,
    scrub: Option<color_page::Scrub>,
    page_scope: usize,
    page_scope_image: Option<Arc<RenderImage>>,
    cp_nodes: bool,
    cp_clips: bool,
    cp_scopes: bool,
    /// The curve's edge when it is not as wide as the side panel.
    curve_edge: Option<f32>,
    histogram: Option<[[u32; 256]; 3]>,
    mean: Option<[f32; 3]>,
    gesture: Option<V>,
    undo: Vec<(String, V)>,
    redo: Vec<(String, V)>,
    grid_scroll: UniformListScrollHandle,
    /// The grid's measured width and its scroll slider: track place, dragging.
    grid_w: Rc<std::cell::Cell<f32>>,
    grid_track: Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    grid_scrub: bool,
    /// Glass: the blurred photo behind the panels.
    backdrop: Option<Arc<RenderImage>>,
    strip_scroll: VirtualListScrollHandle,
    follow: bool,
    note: Option<(String, Instant)>,
    busy: Option<String>,
    /// How far the noise reduction of the open photo is, in percent.
    cleaning: Option<u8>,
    issue: Option<recover::Issue>,
    /// ポイントカラー: the selected point, choosing a colour, adding, showing its range.
    point_sel: usize,
    point_pick: bool,
    point_add: bool,
    point_view: bool,
    /// Saved and built-in workspaces, and the one last applied or saved.
    workspaces: Vec<V>,
    workspace: String,
    /// Android pairing; None where this window has no server of its own.
    pairing: Option<crate::mobile::Pairing>,
    phone: V,
    phone_qr: Option<(String, Arc<RenderImage>)>,
}

/// Opens the GPUI editor and runs until its window closes.
pub fn run(s: App, web: &str, check: bool, pairing: crate::mobile::Pairing) -> Result<()> {
    let web = web.to_owned();
    gpui::Application::with_platform(platform())
        .with_assets(Assets)
        .run(move |cx: &mut Cx| {
            gpui_component::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            cx.bind_keys([
                KeyBinding::new("right", Next, Some("Lumen")),
                KeyBinding::new("left", Previous, Some("Lumen")),
                KeyBinding::new(if MAC { "cmd-z" } else { "ctrl-z" }, Undo, Some("Lumen")),
                KeyBinding::new(
                    if MAC { "cmd-shift-z" } else { "ctrl-shift-z" },
                    Redo,
                    Some("Lumen"),
                ),
                KeyBinding::new(if MAC { "cmd-y" } else { "ctrl-y" }, Redo, Some("Lumen")),
                KeyBinding::new(
                    if MAC { "cmd-o" } else { "ctrl-o" },
                    AddPhotos,
                    Some("Lumen"),
                ),
                KeyBinding::new("g", ToggleGrid, Some("Lumen")),
                KeyBinding::new("enter", Confirm, Some("Lumen")),
                KeyBinding::new("escape", Cancel, None),
                KeyBinding::new(
                    if MAC { "cmd-shift-c" } else { "ctrl-shift-c" },
                    CopySettings,
                    Some("Lumen"),
                ),
                KeyBinding::new(
                    if MAC { "cmd-shift-v" } else { "ctrl-shift-v" },
                    PasteSettings,
                    Some("Lumen"),
                ),
            ]);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            // LUMEN_CHECK_MAXIMIZED: measure at the size people edit at.
            let window_bounds = if std::env::var_os("LUMEN_CHECK_MAXIMIZED").is_some() {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            };
            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Lumen".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let s = s.clone();
            let web = web.clone();
            let pairing = pairing.clone();
            cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| {
                    let mut view = Lumen::new(s, web, window, cx);
                    view.pairing = Some(pairing);
                    view.phone_status();
                    if check {
                        view.start_check(window, cx);
                    }
                    view
                });
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}

/// Lucide icons (ISC) from the browser edition's sprite, as single SVG files
/// at `icons/<name>.svg`: one set of icons for both editions.
struct Assets;

const SPRITE: &str = include_str!("../../static/icons.svg");

fn icon_svg(name: &str) -> Option<String> {
    let start = SPRITE.find(&format!("<symbol id=\"{name}\""))?;
    let body = &SPRITE[start..];
    let open = body.find('>')? + 1;
    let close = body.find("</symbol>")?;
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        &body[open..close]
    ))
}

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"))
            .and_then(icon_svg)
            .map(|s| s.into_bytes().into()))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn platform() -> Rc<dyn gpui::Platform> {
    #[cfg(target_os = "macos")]
    return Rc::new(gpui_platform_macos::MacPlatform::new(false));
    #[cfg(windows)]
    return Rc::new(gpui_platform_windows::WindowsPlatform::new(false).expect("Windows platform"));
    #[cfg(all(unix, not(target_os = "macos")))]
    return gpui_platform_linux::current_platform(false);
}

fn text(v: &V, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

/// LUMEN_TRACE set: timings go to stderr.
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LUMEN_TRACE").is_some())
}

fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>> {
    Ok(render::bgra(&image::load_from_memory(bytes)?.into_rgb8()))
}

impl Lumen {
    fn new(s: App, web: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = mpsc::unbounded::<Msg>();
        let deliver = {
            let tx = tx.clone();
            Arc::new(move |r: Rendered| {
                let _ = tx.unbounded_send(Msg::Rendered(Box::new(r)));
            })
        };
        let renderer = render::start(&s, deliver);
        let (saver, saves) = std::sync::mpsc::channel::<(String, V)>();
        {
            let (s, tx) = (s.clone(), tx.clone());
            std::thread::spawn(move || {
                for (id, body) in saves {
                    let _ = tx.unbounded_send(Msg::Saved(s.save(&id, &body)));
                }
            });
        }
        let thumb_queue = Arc::new((Mutex::new(Vec::<String>::new()), Condvar::new()));
        for _ in 0..3 {
            let (q, s, tx) = (thumb_queue.clone(), s.clone(), tx.clone());
            std::thread::spawn(move || {
                loop {
                    let id = {
                        let mut list = q.0.lock().unwrap();
                        while list.is_empty() {
                            list = q.1.wait(list).unwrap();
                        }
                        list.pop().unwrap()
                    };
                    let image = s
                        .photo(&id)
                        .and_then(|p| s.thumbnail(&p, false))
                        .and_then(|(bytes, _)| decode(&bytes));
                    if tx.unbounded_send(Msg::Thumb { id, image }).is_err() {
                        break;
                    }
                }
            });
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let mut batch = vec![msg];
                // Take everything already waiting, then draw once.
                while let Ok(m) = rx.try_recv() {
                    batch.push(m);
                }
                let alive = this.update_in(cx, |view, window, cx| {
                    for m in batch {
                        view.receive(m, window, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let last = std::fs::read(s.home.join("native-ui.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<V>(&b).ok());
        let mut source = last.as_ref().map(|l| text(l, "source")).unwrap_or_default();
        if source.is_empty() {
            source = "sample".into();
        }
        let prefs = prefs::Prefs::load(&s.home);
        let draw = draw::DrawUi::load(&s.home);
        theme::apply(prefs.theme, &prefs.colors);
        theme::set_style(prefs.style);
        let album = last.as_ref().map(|l| text(l, "album")).unwrap_or_default();
        let query_input = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx).placeholder("検索（Enter）")
        });
        cx.subscribe_in(
            &query_input,
            window,
            |v: &mut Lumen, input, ev: &gpui_component::input::InputEvent, _, cx| {
                if let gpui_component::input::InputEvent::PressEnter { .. } = ev {
                    v.query = input.read(cx).value().trim().to_owned();
                    v.load_list(false);
                    cx.notify();
                }
            },
        )
        .detach();
        let meta = meta::MetaFields::new(window, cx);
        let export_inputs = export_presets::ExportInputs::new(window, cx);
        let name_input = cx.new(|cx| gpui_component::input::InputState::new(window, cx));
        cx.subscribe_in(
            &name_input,
            window,
            |v: &mut Lumen, _, ev: &gpui_component::input::InputEvent, window, cx| {
                if let gpui_component::input::InputEvent::PressEnter { .. } = ev {
                    v.finish_naming(true, window, cx)
                }
            },
        )
        .detach();
        let mut view = Self {
            s,
            tx,
            saver,
            check: None,
            renderer,
            thumb_queue,
            focus: cx.focus_handle(),
            status: json!({}),
            source,
            items: Vec::new(),
            total: 0,
            list_seq: 0,
            listing: false,
            grid: false,
            thumbs: HashMap::new(),
            photo: None,
            photo_seq: 0,
            frame: None,
            frame_size: [0, 0],
            shown_seq: 0,
            shown_exact: false,
            render_seq: 0,
            live_size: 960.,
            live_vote: 0,
            stage_px: 1000.,
            sliders: HashMap::new(),
            sections: ["light", "color"].into(),
            open_list: None,
            number: None,
            tool: Tool::Edit,
            mask_sel: 0,
            mask_new: false,
            layer_sel: 0,
            layer_new: false,
            layer_pick: false,
            fx: Default::default(),
            draw,
            color: None,
            on_photo: Default::default(),
            inspect: false,
            brush: 0.04,
            brush_erase: false,
            stroke: Vec::new(),
            sel_box: None,
            lasso: Vec::new(),
            mask_drag: false,
            pointer: None,
            naming: None,
            meta,
            export_inputs,
            export_presets: Vec::new(),
            name_input,
            crop_draft: None,
            crop_ratio: 0.,
            crop_drag: None,
            stage_bounds: Rc::default(),
            presets: Vec::new(),
            color_band: 0,
            curve_channel: "curve",
            curve_bounds: Rc::default(),
            curve_drag: None,
            grade_range: 0,
            cull: false,
            pair: None,
            adv: Default::default(),
            filter_presets: Vec::new(),
            filter_inputs: HashMap::new(),
            filter_facet: None,
            thumb_versions: HashMap::new(),
            last_rgb: None,
            overlay: None,
            scope_image: None,
            peaking: false,
            clip_lo: false,
            clip_hi: false,
            scope: false,
            scope_mode: 0,
            grade_bypass: false,
            grade_matte: false,
            warp_point: 0,
            stack: 0,
            stacked: HashMap::new(),
            stills: Vec::new(),
            picker: false,
            zoom: false,
            pan: [0., 0.],
            pan_drag: None,
            scale_factor: 1.,
            prefs,
            show_library: true,
            clean: false,
            strip: true,
            clipboard: None,
            batch_undo: None,
            menu_open: false,
            web,
            dialog: None,
            ui_values: HashMap::new(),
            album,
            albums: Vec::new(),
            query: String::new(),
            query_input,
            raw_only: false,
            favorite_only: false,
            min_stars: 0,
            flag_filter: 0,
            edited_only: false,
            sort: 0,
            shown: Vec::new(),
            selected: Default::default(),
            next: None,
            grid_size: CELL,
            show_before: false,
            grade_node: 0,
            grade_tab: 0,
            grade_hue: 0,
            wheel_img: None,
            wheel_bounds: Default::default(),
            wheel_drag: None,
            scrub: None,
            page_scope: 1,
            page_scope_image: None,
            cp_nodes: true,
            cp_clips: true,
            cp_scopes: true,
            curve_edge: None,
            histogram: None,
            mean: None,
            gesture: None,
            undo: Vec::new(),
            redo: Vec::new(),
            grid_scroll: UniformListScrollHandle::new(),
            grid_w: Rc::default(),
            grid_track: Rc::default(),
            grid_scrub: false,
            backdrop: None,
            strip_scroll: VirtualListScrollHandle::new(),
            follow: false,
            note: None,
            busy: None,
            cleaning: None,
            issue: None,
            point_sel: 0,
            point_pick: false,
            point_add: false,
            point_view: false,
            workspaces: vec![],
            workspace: String::new(),
            pairing: None,
            phone: V::Null,
            phone_qr: None,
        };
        // Immich remakes thumbnails on its own time: look again now and then.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(45))
                    .await;
                if this.update(cx, |v, _| v.refresh_fresh()).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Noise reduction can take a while: show how far it is.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let seen = this.update(cx, |v, cx| {
                    let now = v
                        .photo
                        .as_ref()
                        .and_then(|p| v.s.progress.lock().get(&p.id).copied());
                    if v.cleaning != now {
                        v.cleaning = now;
                        cx.notify();
                    }
                });
                if seen.is_err() {
                    break;
                }
            }
        })
        .detach();
        let s = view.s.clone();
        view.job(move || Msg::Status(s.status()));
        let s = view.s.clone();
        view.job(move || Msg::Presets(s.presets(None)));
        view.load_filter_presets();
        view.load_list(false);
        view
    }

    fn job(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.unbounded_send(f());
        });
    }

    /// Store part of a photo's record, after any save sent before it.
    fn save(&self, id: String, body: V) {
        let _ = self.saver.send((id, body));
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
    }

    // ----- library -------------------------------------------------------

    fn remember(&self) {
        let _ = std::fs::write(
            self.s.home.join("native-ui.json"),
            json!({"source": self.source, "album": self.album, "id": self.photo.as_ref().map(|p| p.id.clone())})
                .to_string(),
        );
    }

    /// Where the open photo is among the shown items.
    fn position(&self) -> Option<usize> {
        let id = &self.photo.as_ref()?.id;
        self.shown
            .iter()
            .position(|&i| self.items[i]["id"].as_str() == Some(id))
    }

    fn open(&mut self, id: &str) {
        self.flush_save();
        self.photo_seq += 1;
        let seq = self.photo_seq;
        let (s, id) = (self.s.clone(), id.to_owned());
        self.busy = Some("写真を開いています".into());
        self.job(move || Msg::Photo {
            seq,
            result: s.photo(&id),
        });
    }

    fn step(&mut self, delta: i64) {
        let Some(pos) = self.position() else { return };
        let to = pos as i64 + delta;
        if to < 0 || to >= self.shown.len() as i64 {
            return;
        }
        let id = text(&self.items[self.shown[to as usize]], "id");
        self.selected = [id.clone()].into();
        self.open(&id);
    }

    fn want_thumb(&mut self, id: &str) {
        let retry = match self.thumbs.get(id) {
            None => true,
            Some(Thumb::Failed(at)) => at.elapsed() > THUMB_RETRY,
            _ => false,
        };
        if retry {
            self.thumbs.insert(id.to_owned(), Thumb::Loading);
            self.thumb_queue.0.lock().unwrap().push(id.to_owned());
            self.thumb_queue.1.notify_one();
        }
    }

    // ----- editing -------------------------------------------------------

    /// What the app is working on, for the note in the top bar.
    fn busy_note(&self) -> Option<String> {
        self.cleaning
            .map(|n| format!("ノイズ除去中　{n}%"))
            .or_else(|| self.busy.clone())
    }

    /// End of a change: one undo step, a save shortly, the sharp picture.
    fn commit(&mut self, name: &str) {
        let Some(p) = &self.photo else { return };
        if let Some(old) = self.gesture.take()
            && old != p.edits
        {
            self.undo.push((name.to_owned(), old));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        // Saved before the exact render ends: the library thumbnail is kept
        // only when it matches the saved settings.
        self.flush_save();
        self.send_render(Want::Sharp);
    }

    fn flush_save(&mut self) {
        let Some(p) = &mut self.photo else { return };
        if p.edits == p.saved {
            return;
        }
        p.saved = p.edits.clone();
        let (id, edits) = (p.id.clone(), p.edits.clone());
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["edited"] = json!(edits != json!({}));
        }
        self.save(id, json!({ "edits": edits }));
    }

    fn undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.photo else { return };
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some((name, edits)) = from.pop() else {
            return;
        };
        to.push((name.clone(), std::mem::replace(&mut p.edits, edits)));
        self.gesture = None;
        self.sync_sliders(window, cx);
        self.flush_save();
        self.send_render(Want::Exact);
        self.toast(format!(
            "{}　{name}",
            if redo { "やり直し" } else { "元に戻す" }
        ));
    }

    fn reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.photo else { return };
        if p.edits == json!({}) {
            return;
        }
        self.gesture = Some(p.edits.clone());
        p.edits = json!({});
        self.sync_sliders(window, cx);
        self.commit("すべてリセット");
    }

    // ----- rendering -----------------------------------------------------

    fn full_edge(&self) -> u32 {
        if self.zoom {
            return 0;
        }
        (self.stage_px * 1.15).clamp(1200., 3600.) as u32
    }

    fn live_edge(&self, full: u32) -> u32 {
        let mut edge = LIVE_STEPS[0];
        for &v in &LIVE_STEPS {
            if v <= self.live_size && v <= full as f32 {
                edge = v;
            }
        }
        edge as u32
    }

    fn send_render(&mut self, want: Want) {
        // Any edit ends the before view.
        if self.show_before && want != Want::Exact {
            self.show_before = false;
        }
        let Some(p) = &self.photo else { return };
        // A photo that cannot be developed waits for 再試行.
        if self
            .issue
            .as_ref()
            .is_some_and(|i| i.id == p.id && !i.retrying)
        {
            return;
        }
        let mut edits = if self.show_before {
            json!({})
        } else {
            p.edits.clone()
        };
        // Previews only: never kept as the library thumbnail.
        let point_view = self.point_inspect();
        let temporary =
            (!self.show_before && self.grade_preview(&mut edits)) || point_view.is_some();
        // The crop tool shows the whole frame.
        let cropping = self.tool == Tool::Crop || self.show_before;
        // Or the finished size, where the canvas and the scaling are set.
        let result = self.tool == Tool::Crop && !self.draw.crop_view.is_empty();
        if cropping
            && !result
            && let Some(o) = edits.as_object_mut()
        {
            for k in [
                "crop",
                "cropQuad",
                "contentScale",
                "canvas",
                "masks",
                "layers",
                "heal",
            ] {
                o.remove(k);
            }
        }
        // Guides are drawn on the photo as it was taken.
        let guides = self.on_photo.guides && self.tool == Tool::Edit;
        if guides && let Some(o) = edits.as_object_mut() {
            for k in on_photo::FRAMING {
                o.remove(k);
            }
        }
        let full = self.full_edge();
        // Noise reduction works at full size and has no sharp fast frame.
        let cleaned = ["ai", "denoise"]
            .iter()
            .any(|k| edits[*k].as_f64().unwrap_or(0.) > 0.);
        let live = want == Want::Live;
        let edge = if live { self.live_edge(full) } else { full };
        self.render_seq += 1;
        let data = json!({
            "edits": edits,
            "edge": edge,
            "live": live,
            "liveEdge": if live || cleaned { 0 } else { self.live_edge(full) },
            "thumbnail": !live && !cropping && !temporary && !guides,
            "inspect": if self.tool == Tool::Mask { self.layer_inspect().unwrap_or(-1) } else { point_view.unwrap_or(-1) },
        });
        let job = Job {
            seq: self.render_seq,
            id: p.id.clone(),
            data,
            live,
            sent: Instant::now(),
        };
        if live {
            self.renderer.live(job);
            return;
        }
        let delay = Duration::ZERO;
        if !cleaned {
            // A full-size live frame at once; the exact render once things settle.
            let mut sharp = job.data.clone();
            sharp["sharp"] = json!(true);
            sharp["live"] = json!(true);
            sharp["liveEdge"] = json!(0);
            sharp["thumbnail"] = json!(false);
            self.renderer.live(Job {
                seq: job.seq,
                id: job.id.clone(),
                data: sharp,
                live: true,
                sent: job.sent,
            });
            // On release the exact render starts at once: the control has
            // stopped, so it no longer competes with live frames.
            if want == Want::Sharp {
                self.renderer.released();
            }
        }
        // An unfinished noise reduction must not keep another photo waiting.
        self.s.stop_cleaning(|id| !cleaned || id != p.id);
        self.renderer.exact(job, delay);
    }

    fn on_rendered(&mut self, r: Rendered, cx: &mut Context<Self>) {
        let current = self.photo.as_ref().is_some_and(|p| p.id == r.id);
        if !r.live && r.seq == self.render_seq {
            self.busy = None;
        }
        if trace() {
            eprintln!(
                "frame {} edge={} wait={:?} work={:?} total={:?}",
                if r.took > Duration::ZERO {
                    "live"
                } else if r.live {
                    "sharp"
                } else {
                    "exact"
                },
                r.image
                    .as_ref()
                    .map(|f| f.size[0].max(f.size[1]))
                    .unwrap_or(0),
                r.started.duration_since(r.sent),
                r.started.elapsed(),
                r.sent.elapsed(),
            );
        }
        if r.live && r.took > Duration::ZERO {
            // As large as the machine allows while a frame still reaches the
            // screen within about one refresh of the control moving (8–14 ms
            // from the change, hand-off to the UI thread included). The sharp
            // full-size frame follows as soon as the control is let go.
            let ms = r.sent.elapsed().as_millis();
            let i = LIVE_STEPS
                .iter()
                .position(|&v| v >= self.live_size)
                .unwrap_or(LIVE_STEPS.len() - 1);
            if ms > 14 {
                self.live_vote = self.live_vote.min(0) - 1;
            } else if ms < 8 {
                self.live_vote = self.live_vote.max(0) + 1;
            } else {
                self.live_vote = 0;
            }
            if self.live_vote <= -2 && i > 0 {
                self.live_size = LIVE_STEPS[i - 1];
                self.live_vote = 0;
            } else if self.live_vote >= 2 && i + 1 < LIVE_STEPS.len() {
                self.live_size = LIVE_STEPS[i + 1];
                self.live_vote = 0;
            }
        }
        let stale =
            r.seq < self.shown_seq || (r.seq == self.shown_seq && (r.live || self.shown_exact));
        if !current || stale || (!r.live && r.seq != self.render_seq) {
            return;
        }
        if r.took > Duration::ZERO
            && let (Ok(f), Some(d)) = (&r.image, self.check.as_mut().and_then(|c| c.drag.as_mut()))
        {
            d.shown.push((r.sent.elapsed(), f.size[0].max(f.size[1])));
        }
        match r.image {
            Ok(f) => {
                if self.issue.as_ref().is_some_and(|i| i.id == r.id) {
                    self.issue = None;
                }
                self.shown_seq = r.seq;
                self.shown_exact = !r.live;
                self.frame_size = f.size;
                self.histogram = Some(f.histogram);
                self.mean = Some(f.mean);
                if r.seq >= self.draw.trail_until {
                    self.draw.trail = None;
                }
                if let Some(old) = self.frame.replace(f.image) {
                    cx.drop_image(old, None);
                }
                if !r.live {
                    self.last_rgb = f.rgb;
                    self.refresh_backdrop(cx);
                    self.refresh_spots(cx);
                    if self.peaking
                        || self.clip_lo
                        || self.clip_hi
                        || self.scope
                        || self.color_page_on()
                    {
                        self.refresh_overlay(cx);
                    }
                }
                // The library thumbnail follows the latest exact render.
                if !r.live
                    && let Some(Thumb::Ready(old)) = self.thumbs.remove(&r.id)
                {
                    cx.drop_image(old, None);
                }
            }
            Err(e) => self.photo_failed(e, cx),
        }
    }

    fn receive(&mut self, msg: Msg, window: &mut Window, cx: &mut Context<Self>) {
        match msg {
            Msg::Rendered(r) => self.on_rendered(*r, cx),
            Msg::Candidates { id, result } => self.on_candidates(id, result),
            Msg::Recovered { id, result } => self.on_recovered(id, result),
            Msg::Phone { action, result } => self.on_phone(action, result),
            Msg::Workspaces(result) => self.on_workspaces(result),
            Msg::Thumb { id, image } => {
                // Only thumbnails still wanted: a newer edit may have dropped it.
                if let Some(slot) = self.thumbs.get_mut(&id) {
                    let t = match image {
                        Ok(img) => Thumb::Ready(img),
                        Err(_) => Thumb::Failed(Instant::now()),
                    };
                    if let Thumb::Ready(old) = std::mem::replace(slot, t) {
                        cx.drop_image(old, None);
                    }
                }
            }
            Msg::Status(r) => match r {
                Ok(v) => {
                    let connected = v["connected"] == true;
                    self.status = v;
                    if connected {
                        let s = self.s.clone();
                        self.job(move || Msg::Albums(s.cloud().and_then(|c| c.albums())));
                    } else {
                        self.albums.clear();
                        if self.source == "cloud" {
                            self.set_source("sample", "");
                        }
                    }
                }
                Err(e) => self.toast(e.to_string()),
            },
            Msg::Imported(r) => self.on_imported(r),
            Msg::Fresh { seq, result } => self.on_fresh(seq, result, cx),
            Msg::Batch { undo, result } => self.on_batch(undo, result, window, cx),
            Msg::Merged(r) => self.on_merged(r),
            Msg::Connected(r) => self.on_connected(r),
            Msg::Albums(r) => match r {
                Ok(v) => self.albums = v.as_array().cloned().unwrap_or_default(),
                Err(e) => self.toast(e.to_string()),
            },
            Msg::Listed {
                seq,
                append,
                result,
            } => {
                if seq != self.list_seq {
                    return;
                }
                self.listing = false;
                match result {
                    Ok(mut v) => {
                        let new = v["items"].take();
                        let new = new.as_array().cloned().unwrap_or_default();
                        self.note_versions(&new, cx);
                        if append {
                            let known: std::collections::HashSet<V> =
                                self.items.iter().map(|i| i["id"].clone()).collect();
                            self.items
                                .extend(new.into_iter().filter(|i| !known.contains(&i["id"])));
                        } else {
                            self.items = new;
                            self.selected.clear();
                        }
                        self.next = v["next"].as_u64();
                        self.total = v["total"].as_u64().unwrap_or(self.items.len() as u64);
                        self.refresh_shown();
                        if !append {
                            let last = std::fs::read(self.s.home.join("native-ui.json"))
                                .ok()
                                .and_then(|b| serde_json::from_slice::<V>(&b).ok())
                                .map(|l| text(&l, "id"));
                            let shown: Vec<String> = self
                                .shown
                                .iter()
                                .map(|&i| text(&self.items[i], "id"))
                                .collect();
                            let pick = last
                                .filter(|id| shown.contains(id))
                                .or_else(|| shown.first().cloned());
                            match pick {
                                Some(id) => {
                                    self.selected = [id.clone()].into();
                                    self.follow = true;
                                    self.open(&id);
                                }
                                None => {
                                    self.photo = None;
                                    self.frame = None;
                                }
                            }
                        }
                    }
                    Err(e) => self.toast(e.to_string()),
                }
            }
            Msg::Photo { seq, result } => {
                if seq != self.photo_seq {
                    return;
                }
                self.busy = None;
                match result {
                    Ok(v) => {
                        let id = text(&v, "id");
                        let edits = if v["edits"].is_object() {
                            v["edits"].clone()
                        } else {
                            json!({})
                        };
                        let same = self.photo.as_ref().is_some_and(|p| p.id == id);
                        self.photo = Some(Photo {
                            id,
                            saved: edits.clone(),
                            edits,
                            v,
                        });
                        if !same {
                            self.issue = None;
                            self.point_sel = 0;
                            self.point_pick = false;
                            self.point_add = false;
                            self.point_view = false;
                            self.show_before = false;
                            self.grade_node = 0;
                            self.zoom = false;
                            self.pan = [0., 0.];
                            self.curve_drag = None;
                            self.crop_draft = None;
                            self.crop_drag = None;
                            self.mask_sel = 0;
                            self.grade_bypass = false;
                            self.grade_matte = false;
                            self.rest_layer_tool();
                            self.rest_on_photo();
                            self.draw.leave_photo();
                            self.layer_sel = self
                                .photo
                                .as_ref()
                                .and_then(|p| p.edits["layers"].as_array().map(Vec::len))
                                .unwrap_or(0)
                                .saturating_sub(1);
                            self.inspect = false;
                            self.stroke.clear();
                            self.mask_drag = false;
                            self.undo.clear();
                            self.redo.clear();
                            self.gesture = None;
                            self.follow = true;
                        }
                        self.sync_sliders(window, cx);
                        self.fill_meta(window, cx);
                        self.remember();
                        self.send_render(Want::Exact);
                    }
                    Err(e) => self.toast(e.to_string()),
                }
            }
            Msg::Apply {
                id,
                name,
                replace,
                result,
            } => {
                self.busy = None;
                match result {
                    Ok(v) if self.photo.as_ref().is_some_and(|p| p.id == id) => {
                        self.patch(name, window, cx, |e| {
                            if replace {
                                e.clear();
                            }
                            if let Some(o) = v.as_object() {
                                for (k, x) in o {
                                    e.insert(k.clone(), x.clone());
                                }
                            }
                        });
                    }
                    Ok(_) => {}
                    Err(e) => self.toast(e.to_string()),
                }
            }
            Msg::Sample { key, id, image } => self.on_sample(&key, id, image),
            Msg::Upright { id, result } => self.on_upright(&id, result, window, cx),
            Msg::Aligned { id, layer, result } => {
                self.on_aligned(&id, &layer, result, window, cx)
            }
            Msg::Boxed { key, value } => {
                self.draw.boxes.borrow_mut().insert(key, Some(value));
            }
            Msg::Done(result) => {
                self.busy = None;
                match result {
                    Ok(m) => self.toast(m),
                    Err(e) => self.toast(e.to_string()),
                }
            }
            Msg::Presets(result) => match result {
                Ok(v) => self.presets = v.as_array().cloned().unwrap_or_default(),
                Err(e) => self.toast(e.to_string()),
            },
            Msg::Saved(result) => {
                if let Err(e) = result {
                    self.toast(format!("保存できません: {e}"));
                }
            }
        }
    }
}

// ----- drawing -----------------------------------------------------------

use theme::{ACCENT, BG, BTN, BTN_HOVER, DIM, LINE, PANEL, TEXT};

fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let id: SharedString = id.into();
    let (fill, hover, ink) = theme::control_colors(on);
    let glass = theme::STYLE_NOW() == theme::GLASS;
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .when(glass, |d| d.rounded_full().px(px(14.)))
        .when(!glass, |d| d.rounded_md())
        .text_sm()
        .cursor_pointer()
        .bg(fill)
        .text_color(rgb(ink))
        .when(glass && on, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
        .hover(move |s| s.bg(hover))
        .child(label.into())
}

impl Lumen {
    fn top_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut bar = div()
            .h(px(44.))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .bg(theme::SURFACE())
            .border_b_1()
            .border_color(theme::PANEL_EDGE())
            .child(
                div()
                    .text_color(rgb(TEXT()))
                    .font_weight(gpui::FontWeight::BOLD)
                    .mr_4()
                    .child("Lumen"),
            );
        bar = bar
            .child(
                button("grid", "グリッド", self.grid).on_click(cx.listener(|v, _, _, cx| {
                    v.grid = true;
                    v.follow = true;
                    cx.notify();
                })),
            )
            .child(
                button("detail", "現像", !self.grid).on_click(cx.listener(|v, _, _, cx| {
                    v.grid = false;
                    v.follow = true;
                    cx.notify();
                })),
            )
            .child(div().w(px(16.)))
            .child(
                button("undo", "元に戻す", false)
                    .on_click(cx.listener(|v, _, window, cx| v.undo(false, window, cx))),
            )
            .child(
                button("redo", "やり直し", false)
                    .on_click(cx.listener(|v, _, window, cx| v.undo(true, window, cx))),
            )
            .child(div().w(px(16.)))
            .child(
                button("import", "＋ 写真を追加", false)
                    .on_click(cx.listener(|v, _, _, cx| v.import(cx))),
            );
        let note = self
            .note
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(t, _)| t.clone())
            .or_else(|| self.busy_note());
        // The note takes the free space and is cut short rather than
        // pushing the buttons on the right out of the window.
        bar = bar.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .children(note.map(|t| {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(DIM()))
                        .mx_2()
                        .child(t)
                })),
        );
        let connected = self.status["connected"] == true;
        bar.child(
            button("workspace-open", "ワークスペース", false)
                .on_click(cx.listener(|v, _, window, cx| v.open_workspaces(window, cx))),
        )
        .child(
            button("web", "ブラウザ版", false).on_click(cx.listener(|v, _, _, cx| {
                cx.open_url(&v.web);
                v.toast("ブラウザ版を開きました。編集はこの画面と共有されます。");
                cx.notify();
            })),
        )
        .child(
            button(
                "phone-open",
                if self.phone["enabled"] == true {
                    "Android 接続中"
                } else {
                    "Android と接続"
                },
                false,
            )
            .on_click(cx.listener(|v, _, window, cx| v.open_phone(window, cx))),
        )
        .child(
            button(
                "connect-open",
                if connected {
                    "Immich 接続済み"
                } else {
                    "Immich に接続"
                },
                false,
            )
            .on_click(cx.listener(|v, _, window, cx| v.open_connect(window, cx))),
        )
        .child(
            button("prefs-open", "設定", false).on_click(cx.listener(|v, _, window, cx| {
                v.open_prefs(window, cx);
                cx.notify();
            })),
        )
        .child(
            button("help-open", "?", false).on_click(cx.listener(|v, _, _, cx| {
                v.dialog = Some(dialogs::Dialog::Help);
                cx.notify();
            })),
        )
        .child(
            button("ops-open", "その他 ▾", self.menu_open).on_click(cx.listener(|v, _, _, cx| {
                v.menu_open = !v.menu_open;
                cx.notify();
            })),
        )
        .child(
            button("export-open", "書き出し", true)
                .on_click(cx.listener(|v, _, window, cx| v.open_export(window, cx))),
        )
    }

    /// The picture with its overlays, without the bar and strip under it.
    pub(super) fn viewer(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        if self.follow
            && let Some(pos) = self.position()
        {
            self.strip_scroll
                .scroll_to_item(pos, ScrollStrategy::Center);
            self.follow = false;
        }
        let zoomed = self.zoom && self.frame.is_some();
        let picture: AnyElement = match &self.frame {
            Some(f) if zoomed => {
                let r = self.picture_rect();
                let o = self.stage_bounds.get().origin;
                div()
                    .absolute()
                    .left(r.origin.x - o.x)
                    .top(r.origin.y - o.y)
                    .w(r.size.width)
                    .h(r.size.height)
                    .child(img(f.clone()).size_full())
                    .into_any_element()
            }
            Some(f) => img(f.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None if self.issue.is_some() => div().into_any_element(),
            None => div()
                .text_color(rgb(DIM()))
                .child(if self.listing {
                    "読み込み中…"
                } else {
                    "写真がありません"
                })
                .into_any_element(),
        };
        div()
            .id("stage")
            .flex_1()
            .min_h_0()
            .when(theme::STYLE_NOW() != theme::GLASS, |d| {
                d.bg(rgb(self.prefs.stage_color()))
            })
            // Spatial: the stage fills its card, so it takes the card's
            // corners (children are clipped to a rectangle).
            .when(theme::STYLE_NOW() == theme::SPATIAL, |d| {
                if self.strip && !self.clean {
                    d.rounded_t(px(14.))
                } else {
                    d.rounded(px(14.))
                }
            })
            .relative()
            .overflow_hidden()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|v, ev, window, cx| {
                    if v.point_down(ev, window, cx)
                        || v.picker_down(ev, window, cx)
                        || v.color_down(ev, window, cx)
                        || v.on_photo_down(ev, cx)
                        || v.draw_down(ev, window, cx)
                    {
                        cx.notify();
                        return;
                    }
                    v.crop_down(ev, cx);
                    v.mask_down(ev, cx);
                    v.zoom_down(ev, cx);
                }),
            )
            .child({
                let cell = self.stage_bounds.clone();
                gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
            })
            .child(if zoomed {
                picture
            } else {
                div()
                    .absolute()
                    .inset_0()
                    // While comparing, the open photo takes the left half.
                    .when(self.pair.is_some(), |d| d.right(gpui::relative(0.5)))
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture)
                    .into_any_element()
            })
            .children(self.overlay_layer(zoomed))
            .children(self.pair_side())
            .children(self.issue_panel(cx))
            .when(
                self.tool == Tool::Crop
                    && self.draw.crop_view.is_empty()
                    && self.frame.is_some()
                    && !self
                        .photo
                        .as_ref()
                        .is_some_and(|p| p.edits["cropQuad"].is_array()),
                |d| d.child(self.crop_overlay()),
            )
            .when_some(
                self.frame.as_ref().and_then(|_| self.mask_overlay()),
                |d, overlay| d.child(overlay),
            )
            .children(self.draw_overlay(cx))
            .children(self.frame.as_ref().and_then(|_| self.guide_overlay()))
            // The top bar may be too narrow for this, and it can take minutes.
            .when_some(self.cleaning, |d, n| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(18.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded(px(8.))
                                .bg(gpui::rgba((PANEL() << 8) | 0xe6))
                                .border_1()
                                .border_color(gpui::rgb(LINE()))
                                .text_color(gpui::rgb(TEXT()))
                                .text_size(px(13.))
                                .child(format!("ノイズ除去中　{n}%")),
                        ),
                )
            })
    }

    /// The filmstrip of the shown photos.
    pub(super) fn strip_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let strip_edge = self.prefs.film_size();
        let sizes = Rc::new(vec![
            Size::new(px(strip_edge), px(strip_edge));
            self.shown.len()
        ]);
        let strip = h_virtual_list(
            cx.entity(),
            "strip",
            sizes,
            move |view: &mut Lumen, range, _, cx| {
                range
                    .map(|ix| view.thumb_cell(ix, strip_edge, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.strip_scroll);
        div()
            .h(px(strip_edge + 8.))
            .w_full()
            .flex_none()
            .bg(theme::SURFACE())
            .border_t_1()
            .border_color(theme::PANEL_EDGE())
            .py(px(4.))
            .child(strip)
            .into_any_element()
    }

    fn stage(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.viewer(cx))
            .when(!self.clean, |d| d.child(self.bottom_bar(cx)))
            .when(self.strip && !self.clean, |d| d.child(self.strip_view(cx)))
    }
}

impl Render for Lumen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        self.scale_factor = window.scale_factor();
        let page = self.color_page_on();
        let center = f32::from(viewport.width)
            - if page {
                self.page_side_width(f32::from(viewport.width))
            } else {
                0.
            }
            - if self.show_library && !self.cull && !self.clean && !page {
                LIBRARY_W
            } else {
                0.
            }
            - if self.grid || self.cull || self.clean || page {
                0.
            } else {
                self.prefs.panel_width() + 44.
            };
        self.stage_px = center.max(f32::from(viewport.height) - 160.);
        let glass = self.glass_on();
        let body: AnyElement = if page {
            self.color_page(window, cx)
        } else if glass && !self.grid {
            self.glass_develop(cx)
        } else if self.grid {
            theme::card(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(self.grid_view(center, cx)))
                    .child(self.bottom_bar(cx)),
            )
            .into_any_element()
        } else {
            let gap = theme::floating() && !self.clean;
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_row()
                .when(gap, |d| d.gap_2())
                .child(theme::card(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .child(self.stage(cx)),
                ))
                .when(!self.cull && !self.clean, |d| {
                    d.child(theme::card(div().h_full().flex().child(self.rail(cx))))
                        .child(theme::card(
                            div().h_full().flex().child(self.tool_panel(cx)),
                        ))
                })
                .into_any_element()
        };
        let floating = theme::floating() && !self.clean;
        let (glass_body, plain_body) = if glass {
            (Some(self.glass_body(body, page, window, cx)), None)
        } else {
            (None, Some(body))
        };
        // Redraw once the note should disappear.
        if let Some((_, at)) = &self.note {
            let left = Duration::from_secs(4).saturating_sub(at.elapsed());
            if left > Duration::ZERO {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(left).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            } else {
                self.note = None;
            }
        }
        let typing = self.typing(window, cx);
        div()
            // While a name is typed, letters and Enter go to the field.
            .key_context(if self.naming.is_some() || typing {
                "LumenTyping"
            } else {
                "Lumen"
            })
            .on_mouse_move(cx.listener(|v, ev: &gpui::MouseMoveEvent, window, cx| {
                if let Some((from, pan)) = v.pan_drag {
                    v.pan = [
                        pan[0] + f32::from(ev.position.x - from.x),
                        pan[1] + f32::from(ev.position.y - from.y),
                    ];
                    cx.notify();
                }
                if v.curve_drag.is_some() {
                    v.curve_move(ev.position, cx)
                }
                if v.crop_drag.is_some() {
                    v.crop_move(ev.position, cx)
                }
                if v.wheel_drag.is_some() {
                    v.wheel_move(ev.position, ev.modifiers.shift, cx)
                }
                if v.scrub.is_some() {
                    v.scrub_move(ev.position, ev.modifiers.shift, cx)
                }
                if v.grid_scrub {
                    v.grid_scrub_to(ev.position.y, cx)
                }
                if v.color_dragging() {
                    v.color_move(ev.position, cx)
                }
                if v.on_photo_busy() {
                    v.on_photo_move(ev.position, window, cx)
                }
                v.pointer = Some(ev.position);
                if v.draw_busy() {
                    v.draw_move(ev.position, ev.modifiers, window, cx)
                }
                if !v.stroke.is_empty() || v.mask_drag || v.sel_box.is_some() || !v.lasso.is_empty()
                {
                    v.mask_move(ev.position, cx)
                } else if matches!(v.tool, Tool::Heal | Tool::Mask)
                    || v.tool == Tool::Crop && v.draw.crop_view == "keep"
                {
                    // The brush ring follows the pointer.
                    cx.notify()
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|v, _, window, cx| {
                    v.pan_drag = None;
                    v.curve_up(cx);
                    v.crop_up(cx);
                    v.mask_up(window, cx);
                    v.draw_up(window, cx);
                    v.color_up(window, cx);
                    v.on_photo_up(window, cx);
                    v.wheel_up(window, cx);
                    if v.grid_scrub {
                        v.grid_scrub = false;
                        cx.notify();
                    }
                    v.scrub_up(window, cx);
                }),
            )
            .on_action(cx.listener(|v, _: &Confirm, window, cx| {
                if v.pair.is_some() {
                    v.pin_pair();
                    cx.notify();
                } else if v.tool == Tool::Crop {
                    v.apply_crop(window, cx)
                }
            }))
            .track_focus(&self.focus)
            .on_action(cx.listener(|v, _: &Next, _, cx| {
                v.step(1);
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &Previous, _, cx| {
                v.step(-1);
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &Undo, window, cx| v.undo(false, window, cx)))
            .on_action(cx.listener(|v, _: &Redo, window, cx| v.undo(true, window, cx)))
            .on_action(cx.listener(|v, _: &AddPhotos, _, cx| {
                v.import(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &ToggleGrid, _, cx| {
                v.grid = !v.grid;
                v.follow = true;
                cx.notify();
            }))
            .on_key_down(
                cx.listener(|v, ev: &gpui::KeyDownEvent, window, cx| v.on_key(ev, window, cx)),
            )
            .on_action(cx.listener(|v, _: &CopySettings, _, cx| {
                v.copy_settings();
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &PasteSettings, window, cx| {
                v.paste_settings(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &Cancel, _, cx| {
                if v.dialog.take().is_some() || v.pair.take().is_some() || v.menu_open {
                    v.menu_open = false;
                } else if v.clean {
                    v.clean = false;
                } else if v.cull {
                    v.cull = false;
                } else {
                    return;
                }
                cx.notify();
            }))
            .on_drop(cx.listener(|v, paths: &gpui::ExternalPaths, _, cx| {
                v.add_files(paths.paths().to_vec());
                cx.notify();
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(BG()))
            .text_color(rgb(TEXT()))
            .when_some(glass_body, |d, b| d.child(b))
            .when(!glass, |d| {
                d.child(
                    theme::card(div().when(floating, |d| d.mx_2().mt_2())).child(self.top_bar(cx)),
                )
            })
            .when(!glass, |d| {
                d.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        .when(floating, |d| d.p_2().gap_2())
                        .when(
                            self.show_library && !self.cull && !self.clean && !page,
                            |d| d.child(theme::card(div().h_full().flex().child(self.library(cx)))),
                        )
                        .children(plain_body),
                )
            })
            .children(self.ops_menu(cx))
            .children(self.dialog_layer(cx))
    }
}
