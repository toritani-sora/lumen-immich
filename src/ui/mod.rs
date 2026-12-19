//! Native editor window built with egui. The developing engine runs in this
//! process, and the HTTP server keeps serving the Android app and the browser
//! version (used for masks, retouching and the node colour page).
mod dialogs;
mod edit;
pub(crate) mod filters;
mod grid;
mod icons;
pub(crate) mod actions;
mod grade;
mod masks;
#[path = "../../rust/meters/lib.rs"]
#[allow(dead_code)]
pub(crate) mod meters;
mod prefs;
mod scopes;
mod widgets;

use crate::library::{App, QueryMap};
use anyhow::{Result, ensure};
use eframe::egui::{
    self, Color32, ColorImage, Context, Key, RichText, TextureHandle, TextureOptions, Vec2,
};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, mpsc},
    time::{Duration, Instant},
};

/// Long edges of live frames while a control moves.
const LIVE_STEPS: [f32; 9] = [400., 560., 720., 960., 1280., 1600., 2048., 2560., 3200.];

pub(crate) const ACCENT: Color32 = Color32::from_rgb(54, 170, 255);
const BASE: Color32 = Color32::from_rgb(24, 24, 26);
const PANEL: Color32 = Color32::from_rgb(32, 32, 35);

/// Results that background threads hand back to the window.
pub(crate) enum Msg {
    Status(Result<V>),
    Albums(Result<V>),
    Listed {
        seq: u64,
        append: bool,
        result: Result<V>,
    },
    Thumb {
        id: String,
        image: Result<ColorImage>,
    },
    /// The newest photos again, quietly, to notice thumbnails Immich remade.
    Fresh {
        seq: u64,
        result: Result<V>,
    },
    Photo {
        seq: u64,
        result: Result<V>,
    },
    Rendered(Rendered),
    Saved {
        id: String,
        result: Result<V>,
    },
    Presets(Result<V>),
    /// Settings to apply to a photo (auto tone, settings restored from Immich).
    Apply {
        id: String,
        name: &'static str,
        replace: bool,
        result: Result<V>,
    },
    Imported(Vec<Result<V>>),
    Done(Result<String>),
    Batch {
        undo: bool,
        result: Result<V>,
    },
    Merged(Result<V>),
    Connected(Result<V>),
}

pub(crate) struct Rendered {
    pub seq: u64,
    pub id: String,
    pub live: bool,
    pub before: bool,
    pub took: Duration,
    pub image: Result<ColorImage>,
}

/// One render request. A newer request replaces one that has not started yet.
struct Job {
    seq: u64,
    id: String,
    data: V,
    live: bool,
    before: bool,
}
/// Two threads: live frames never wait behind an exact 16-bit render, and an
/// exact render starts only once the controls have been still for a moment.
struct Renderer {
    live: Mutex<Option<Job>>,
    live_wake: Condvar,
    exact: Mutex<Option<(Job, Instant)>>,
    exact_wake: Condvar,
    last_live: Mutex<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    Live,
    Sharp,
    Exact,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Edit,
    Presets,
    Crop,
    Heal,
    Mask,
    Grade,
    Info,
    History,
}

pub(crate) struct Photo {
    pub v: V,
    pub id: String,
    pub edits: V,
    /// What the library database holds for this photo.
    pub saved: V,
}

pub(crate) enum Thumb {
    Loading,
    Ready(TextureHandle),
    /// Tried again after a while: Immich may not have made it yet.
    Failed(Instant),
}

/// How long a missing thumbnail waits before it is asked for again.
const THUMB_RETRY: Duration = Duration::from_secs(15);
/// How often the newest photos are listed again to notice new thumbnails.
const FRESH_EVERY: Duration = Duration::from_secs(45);

pub struct Lumen {
    pub(crate) s: App,
    ctx: Context,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    renderer: Arc<Renderer>,
    thumb_queue: Arc<(Mutex<Vec<String>>, Condvar)>,
    pub(crate) web: String,
    check: Option<Instant>,
    check_state: u8,

    pub(crate) status: V,
    pub(crate) albums: Vec<V>,
    pub(crate) source: String,
    pub(crate) album: String,
    pub(crate) query: String,
    pub(crate) raw_only: bool,
    pub(crate) favorite_only: bool,
    pub(crate) edited_only: bool,
    pub(crate) min_stars: i32,
    pub(crate) flag_filter: i32,
    pub(crate) items: Vec<V>,
    pub(crate) next: Option<u64>,
    pub(crate) total: u64,
    list_seq: u64,
    pub(crate) listing: bool,
    pub(crate) thumbs: HashMap<String, Thumb>,
    /// Each listed photo's thumbnail version (Immich's thumbhash).
    thumb_versions: HashMap<String, String>,
    fresh_at: Instant,
    pub(crate) selected: HashSet<String>,
    pub(crate) grid: bool,
    pub(crate) grid_size: f32,
    pub(crate) show_library: bool,
    pub(crate) scroll_to_current: bool,
    /// What the grid and the filmstrip showed last frame (rows; x range).
    pub(crate) grid_rows: (usize, usize),
    pub(crate) strip_view: (f32, f32),
    pub(crate) strip_tries: u8,

    pub(crate) photo: Option<Photo>,
    photo_seq: u64,
    pub(crate) undo: Vec<(String, V)>,
    pub(crate) redo: Vec<(String, V)>,
    gesture: Option<V>,
    save_due: Option<Instant>,
    pub(crate) tool: Tool,
    pub(crate) preview: Option<TextureHandle>,
    pub(crate) preview_size: [usize; 2],
    pub(crate) preview_id: String,
    pub(crate) histogram: Option<[[u32; 256]; 3]>,
    /// Mean RGB of the shown frame, for automatic white balance.
    pub(crate) mean: Option<[f64; 3]>,
    pub(crate) before: Option<TextureHandle>,
    pub(crate) show_before: bool,
    render_seq: u64,
    shown_seq: u64,
    shown_exact: bool,
    want_render: Option<Want>,
    rendering_final: bool,
    live_size: f32,
    live_vote: i32,
    pub(crate) stage_px: f32,
    pub(crate) prefs: prefs::Prefs,
    pub(crate) adv: filters::Adv,
    /// The latest developed frame, kept while a measurement needs it.
    pub(crate) frame: Option<ColorImage>,
    pub(crate) overlay: Option<egui::TextureHandle>,
    pub(crate) scope_tex: Option<egui::TextureHandle>,
    pub(crate) scope: bool,
    pub(crate) clip_lo: bool,
    pub(crate) clip_hi: bool,
    pub(crate) peaking: bool,
    pub(crate) picker: bool,
    pub(crate) hist_drag: Option<(&'static str, &'static str, f64, f32)>,
    pub(crate) filter_draft: Option<filters::Adv>,
    pub(crate) filter_presets: Vec<V>,
    pub(crate) filter_name: Option<String>,
    pub(crate) sort: usize,
    pub(crate) zoom: f32,
    pub(crate) pan: Vec2,
    pub(crate) crop_draft: Option<[f32; 4]>,
    pub(crate) crop_ratio: f32,
    /// Selected mask, the "new mask" page, and the mask-range overlay.
    pub(crate) mask_sel: usize,
    pub(crate) mask_new: bool,
    pub(crate) inspect: bool,
    /// Brush size as a fraction of the frame's short side, and its mode.
    pub(crate) brush: f32,
    pub(crate) brush_erase: bool,
    /// The stroke being drawn, in frame coordinates.
    pub(crate) stroke: Vec<[f32; 2]>,

    pub(crate) presets: Vec<V>,
    pub(crate) sections: HashSet<&'static str>,
    pub(crate) color_band: usize,
    pub(crate) grade_range: usize,
    pub(crate) curve_channel: &'static str,
    pub(crate) dialog: Option<dialogs::Dialog>,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) busy: Option<String>,
    pub(crate) pending: usize,
    pub(crate) clipboard: Option<V>,
    /// Token and count of the last batch edit, kept so it can be undone.
    pub(crate) batch_undo: Option<(String, usize)>,
    /// Culling: panels hidden, the photo fills the window.
    pub(crate) cull: bool,
    pub(crate) grade_node: usize,
    pub(crate) grade_tab: usize,
    pub(crate) grade_channel: usize,
    pub(crate) grade_hue: usize,
    /// Tab hides every panel.
    pub(crate) hidden: bool,
    /// Photo shown beside the current one while comparing.
    pub(crate) pair: Option<String>,
}

fn spawn(tx: &mpsc::Sender<Msg>, ctx: &Context, job: impl FnOnce() -> Msg + Send + 'static) {
    let (tx, ctx) = (tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let msg = job();
        let _ = tx.send(msg);
        ctx.request_repaint();
    });
}

pub(crate) fn text(v: &V, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn decode(bytes: &[u8]) -> Result<ColorImage> {
    let img = image::load_from_memory(bytes)?.into_rgb8();
    Ok(rgb_image(&img))
}
pub(crate) fn rgb_image(img: &image::RgbImage) -> ColorImage {
    ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw())
}

impl Lumen {
    fn new(cc: &eframe::CreationContext<'_>, s: App, web: String, check: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        setup_style(&ctx, &s);
        let prefs = prefs::Prefs::load(&s.home);
        let (tx, rx) = mpsc::channel();
        let renderer = Arc::new(Renderer {
            live: Mutex::new(None),
            live_wake: Condvar::new(),
            exact: Mutex::new(None),
            exact_wake: Condvar::new(),
            last_live: Mutex::new(Instant::now()),
        });
        for exact in [false, true] {
            let (r, s, tx, ctx) = (renderer.clone(), s.clone(), tx.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(if exact { "lumen-exact" } else { "lumen-live" }.into())
                .spawn(move || {
                    if exact {
                        exact_loop(&r, &s, &tx, &ctx)
                    } else {
                        live_loop(&r, &s, &tx, &ctx)
                    }
                })
                .expect("render thread");
        }
        // LightCraft renders live frames on the GPU once its device is ready.
        lumen_engine::gpu_warm_up();
        let thumb_queue = Arc::new((Mutex::new(Vec::<String>::new()), Condvar::new()));
        for _ in 0..3 {
            let (q, s, tx, ctx) = (thumb_queue.clone(), s.clone(), tx.clone(), ctx.clone());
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
                    let _ = tx.send(Msg::Thumb { id, image });
                    ctx.request_repaint();
                }
            });
        }
        let mut app = Self {
            s,
            ctx,
            tx,
            rx,
            renderer,
            thumb_queue,
            web,
            check: check.then(Instant::now),
            check_state: 0,
            status: json!({}),
            albums: Vec::new(),
            source: "sample".into(),
            album: String::new(),
            query: String::new(),
            raw_only: false,
            favorite_only: false,
            edited_only: false,
            min_stars: 0,
            flag_filter: 0,
            items: Vec::new(),
            next: None,
            total: 0,
            list_seq: 0,
            listing: false,
            thumbs: HashMap::new(),
            thumb_versions: HashMap::new(),
            fresh_at: Instant::now(),
            selected: HashSet::new(),
            grid: true,
            grid_size: 190.,
            show_library: true,
            scroll_to_current: false,
            grid_rows: (0, 0),
            strip_view: (0., 0.),
            strip_tries: 0,
            photo: None,
            photo_seq: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            gesture: None,
            save_due: None,
            tool: Tool::Edit,
            preview: None,
            preview_size: [0, 0],
            preview_id: String::new(),
            histogram: None,
            mean: None,
            before: None,
            show_before: false,
            render_seq: 0,
            shown_seq: 0,
            shown_exact: false,
            want_render: None,
            rendering_final: false,
            live_size: 1280.,
            live_vote: 0,
            stage_px: 1600.,
            prefs,
            adv: filters::Adv::default(),
            frame: None,
            overlay: None,
            scope_tex: None,
            scope: false,
            clip_lo: false,
            clip_hi: false,
            peaking: false,
            picker: false,
            hist_drag: None,
            filter_draft: None,
            filter_presets: Vec::new(),
            filter_name: None,
            sort: 0,
            zoom: 0.,
            pan: Vec2::ZERO,
            crop_draft: None,
            crop_ratio: 0.,
            mask_sel: 0,
            mask_new: false,
            inspect: false,
            brush: 0.04,
            brush_erase: false,
            stroke: Vec::new(),
            presets: Vec::new(),
            sections: ["light", "color"].into_iter().collect(),
            color_band: 0,
            grade_range: 0,
            curve_channel: "curve",
            dialog: None,
            toast: None,
            busy: None,
            pending: 0,
            clipboard: None,
            batch_undo: None,
            cull: false,
            grade_node: 0,
            grade_tab: 0,
            grade_channel: 0,
            grade_hue: 0,
            hidden: false,
            pair: None,
        };
        let s = app.s.clone();
        app.job(move || Msg::Status(s.status()));
        let s = app.s.clone();
        app.job(move || Msg::Presets(s.presets(None)));
        if let Some(last) = load_last(&app.s) {
            app.source = text(&last, "source");
            app.album = text(&last, "album");
            if app.source.is_empty() {
                app.source = "sample".into()
            }
        }
        if check {
            app.source = "sample".into();
            app.album.clear();
        }
        app.load_filter_presets();
        app.load_list(false);
        app
    }

    pub(crate) fn job(&mut self, f: impl FnOnce() -> Msg + Send + 'static) {
        self.pending += 1;
        spawn(&self.tx, &self.ctx, f);
    }

    pub(crate) fn toast(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Instant::now()));
    }

    pub(crate) fn failed(&mut self, e: &anyhow::Error) {
        self.toast(e.to_string());
    }

    // ----- library -------------------------------------------------------

    /// Forget thumbnails whose Immich version changed, so they load again.
    fn note_versions(&mut self, items: &[V]) {
        for item in items {
            let id = text(item, "id");
            let version = text(item, "thumb");
            if version.is_empty() {
                continue;
            }
            if let Some(old) = self.thumb_versions.insert(id.clone(), version.clone())
                && old != version
            {
                self.thumbs.remove(&id);
            }
        }
    }

    /// List the newest Immich photos again now and then. Thumbnails that Immich
    /// remade meanwhile then show without reopening the library.
    fn refresh_fresh(&mut self) {
        if self.source != "cloud" {
            return;
        }
        if self.listing || self.fresh_at.elapsed() < FRESH_EVERY {
            self.ctx
                .request_repaint_after(FRESH_EVERY.saturating_sub(self.fresh_at.elapsed()));
            return;
        }
        self.fresh_at = Instant::now();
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

    pub(crate) fn load_list(&mut self, append: bool) {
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
        self.fresh_at = Instant::now();
        let s = self.s.clone();
        self.job(move || Msg::Listed {
            seq,
            append,
            result: s.list(&q),
        });
    }

    pub(crate) fn set_source(&mut self, source: &str, album: &str) {
        self.source = source.into();
        self.album = album.into();
        self.grid = true;
        self.items.clear();
        self.next = None;
        self.load_list(false);
        self.remember();
    }

    fn remember(&self) {
        let _ = std::fs::write(
            self.s.home.join("native-ui.json"),
            json!({"source":self.source,"album":self.album,"id":self.photo.as_ref().map(|p|p.id.clone())})
                .to_string(),
        );
    }

    /// Items after the local filters (rating, flag, edited).
    pub(crate) fn visible(&self) -> Vec<usize> {
        let mut v = self.visible_unsorted();
        let key = |i: &usize| {
            let p = &self.items[*i];
            match self.sort {
                2 => (0., text(p, "name").to_lowercase()),
                3 => (-p["rating"].as_f64().unwrap_or(0.), String::new()),
                4 => (-p["f"]["size"].as_f64().unwrap_or(0.), String::new()),
                _ => (0., String::new()),
            }
        };
        match self.sort {
            1 => {
                v.sort_by(|a, b| text(&self.items[*a], "date").cmp(&text(&self.items[*b], "date")))
            }
            2..=4 => v.sort_by(|a, b| {
                let (x, y) = (key(a), key(b));
                x.0.partial_cmp(&y.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(x.1.cmp(&y.1))
            }),
            _ => {}
        }
        v
    }

    fn visible_unsorted(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&i| {
                let v = &self.items[i];
                let rating = v["rating"].as_i64().unwrap_or(0) as i32;
                let flag = v["marks"]["flag"].as_i64().unwrap_or(0) as i32;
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
                    && (!self.edited_only || v["edited"] == true)
                    && self.adv.matches(v)
            })
            .collect()
    }

    pub(crate) fn want_thumb(&mut self, id: &str) {
        match self.thumbs.get(id) {
            Some(Thumb::Failed(at)) if at.elapsed() >= THUMB_RETRY => {}
            Some(_) => return,
            None => {}
        }
        self.thumbs.insert(id.to_owned(), Thumb::Loading);
        let (list, wake) = &*self.thumb_queue;
        let mut list = list.lock().unwrap();
        list.push(id.to_owned());
        // Thumbnails that scrolled out of view long ago are least urgent.
        if list.len() > 400 {
            let drop: Vec<String> = list.drain(..100).collect();
            for id in drop {
                self.thumbs.remove(&id);
            }
        }
        wake.notify_one();
    }

    pub(crate) fn open(&mut self, id: &str, detail: bool) {
        self.flush_save();
        self.photo_seq += 1;
        let seq = self.photo_seq;
        let s = self.s.clone();
        let id = id.to_owned();
        if detail {
            self.grid = false;
        }
        self.busy = Some("写真を開いています".into());
        self.job(move || Msg::Photo {
            seq,
            result: s.photo(&id),
        });
    }

    pub(crate) fn step(&mut self, delta: i64) {
        let visible = self.visible();
        let Some(current) = self.photo.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        let pos = visible
            .iter()
            .position(|&i| text(&self.items[i], "id") == current);
        let Some(pos) = pos else { return };
        let to = pos as i64 + delta;
        if to >= visible.len() as i64 && self.next.is_some() && !self.listing {
            self.load_list(true);
            return;
        }
        if to < 0 || to >= visible.len() as i64 {
            return;
        }
        let id = text(&self.items[visible[to as usize]], "id");
        self.selected = [id.clone()].into();
        self.scroll_to_current = true;
        self.open(&id, !self.grid);
    }

    // ----- editing -------------------------------------------------------

    /// Start of a change. The state before it becomes one undo step.
    pub(crate) fn begin(&mut self) {
        if self.gesture.is_none()
            && let Some(p) = &self.photo
        {
            self.gesture = Some(p.edits.clone());
        }
    }
    /// End of a change: record undo, save soon, and render exactly.
    pub(crate) fn commit(&mut self, name: &str) {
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
        // Saved at once: the exact render keeps its library thumbnail only
        // when the settings it used are the saved ones.
        self.save_due = Some(Instant::now());
        self.want_render = Some(Want::Sharp);
    }
    /// One complete change, such as a button press.
    pub(crate) fn patch(&mut self, name: &str, f: impl FnOnce(&mut serde_json::Map<String, V>)) {
        self.begin();
        if let Some(p) = &mut self.photo {
            if !p.edits.is_object() {
                p.edits = json!({});
            }
            f(p.edits.as_object_mut().unwrap());
        }
        self.commit(name);
    }

    pub(crate) fn undo(&mut self, redo: bool) {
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
        self.save_due = Some(Instant::now());
        self.request_render(false);
        self.toast(format!(
            "{}　{name}",
            if redo { "やり直し" } else { "元に戻す" }
        ));
    }

    pub(crate) fn flush_save(&mut self) {
        let Some(p) = &mut self.photo else { return };
        self.save_due = None;
        if p.edits == p.saved {
            return;
        }
        p.saved = p.edits.clone();
        let (s, id, edits) = (self.s.clone(), p.id.clone(), p.edits.clone());
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["edited"] = json!(edits != json!({}));
        }
        self.job(move || Msg::Saved {
            result: s.save(&id, &json!({"edits":edits})),
            id,
        });
    }

    /// Ratings, flags, labels and text are saved at once.
    pub(crate) fn mark(&mut self, key: &str, value: Option<V>) {
        let Some(p) = &mut self.photo else { return };
        if !p.v["marks"].is_object() {
            p.v["marks"] = json!({});
        }
        let marks = p.v["marks"].as_object_mut().unwrap();
        match value {
            Some(v) => {
                marks.insert(key.into(), v);
            }
            None => {
                marks.remove(key);
            }
        }
        let marks = p.v["marks"].clone();
        let id = p.id.clone();
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["marks"] = marks.clone();
            item["rating"] = marks["rating"].clone();
            if item["rating"].is_null() {
                item["rating"] = json!(0)
            }
        }
        let s = self.s.clone();
        self.job(move || Msg::Saved {
            result: s.save(&id, &json!({"marks":marks})),
            id,
        });
    }

    pub(crate) fn toggle_favorite(&mut self) {
        let Some(p) = &mut self.photo else { return };
        let value = p.v["favorite"] != true;
        p.v["favorite"] = json!(value);
        let id = p.id.clone();
        if let Some(item) = self.items.iter_mut().find(|v| v["id"] == json!(id)) {
            item["favorite"] = json!(value);
        }
        let s = self.s.clone();
        self.job(move || Msg::Saved {
            result: s.favorite(&id, value),
            id,
        });
    }

    /// What the renderer should develop: the crop tool shows the whole frame.
    fn actual_edits(&self) -> V {
        let Some(p) = &self.photo else {
            return json!({});
        };
        let mut e = p.edits.clone();
        if self.tool == Tool::Crop
            && let Some(o) = e.as_object_mut()
        {
            o.remove("crop");
            o.remove("masks");
            o.remove("heal");
        }
        e
    }

    /// live: a quick frame while a control is moving. Otherwise a sharp live
    /// frame first, then the exact 16-bit render.
    pub(crate) fn request_render(&mut self, live: bool) {
        self.want_render = Some(if live { Want::Live } else { Want::Exact });
    }

    fn full_edge(&self) -> u32 {
        if self.zoom >= 1. {
            0
        } else {
            (self.stage_px * 1.15).clamp(1200., 3600.) as u32
        }
    }

    fn live_edge(&self, full: u32) -> u32 {
        let cap = if full == 0 { 4096. } else { full as f32 };
        // The largest step that fits the stage.
        let mut edge = LIVE_STEPS[0];
        for &v in &LIVE_STEPS {
            if v <= self.live_size && v <= cap {
                edge = v;
            }
        }
        edge as u32
    }

    fn send_render(&mut self, want: Want) {
        let live = want == Want::Live;
        let Some(p) = &self.photo else { return };
        let edits = self.actual_edits();
        let full = self.full_edge();
        let ai = edits["ai"].as_f64().unwrap_or(0.) > 0.;
        let live = live && !ai;
        let edge = if live { self.live_edge(full) } else { full };
        self.render_seq += 1;
        let data = json!({
            "edits": edits,
            "edge": edge,
            "live": live,
            "liveEdge": if live || ai { 0 } else { self.live_edge(full) },
            "thumbnail": !live && self.tool != Tool::Crop,
            "inspect": if self.tool == Tool::Mask && self.inspect { self.mask_sel as i64 } else { -1 },
        });
        let job = Job {
            seq: self.render_seq,
            id: p.id.clone(),
            data,
            live,
            before: false,
        };
        let r = &self.renderer;
        if live {
            *r.live.lock().unwrap() = Some(job);
            r.live_wake.notify_one();
            return;
        }
        self.rendering_final = true;
        let mut delay = Duration::ZERO;
        if !ai {
            // A full-size live frame at once, the exact render once things settle.
            // Toggles, presets and undo show their change this way too, instead
            // of waiting for the exact 16-bit export.
            let mut sharp = job.data.clone();
            sharp["sharp"] = json!(true);
            sharp["live"] = json!(true);
            sharp["liveEdge"] = json!(0);
            sharp["thumbnail"] = json!(false);
            *r.live.lock().unwrap() = Some(Job {
                seq: job.seq,
                id: job.id.clone(),
                data: sharp,
                live: true,
                before: false,
            });
            r.live_wake.notify_one();
            if want == Want::Sharp {
                delay = Duration::from_millis(350);
            }
        }
        *r.exact.lock().unwrap() = Some((job, Instant::now() + delay));
        r.exact_wake.notify_one();
    }

    fn send_before(&mut self) {
        let Some(p) = &self.photo else { return };
        self.render_seq += 1;
        let job = Job {
            seq: self.render_seq,
            id: p.id.clone(),
            data: json!({"edits":{},"edge":self.full_edge(),"live":false}),
            live: false,
            before: true,
        };
        *self.renderer.exact.lock().unwrap() = Some((job, Instant::now()));
        self.renderer.exact_wake.notify_one();
    }

    // ----- messages ------------------------------------------------------

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Rendered(r) => {
                    self.on_rendered(r);
                    continue;
                }
                Msg::Thumb { id, image } => {
                    if self.thumbs.contains_key(&id) {
                        let t = match image {
                            Ok(img) => Thumb::Ready(self.ctx.load_texture(
                                format!("t{id}"),
                                img,
                                TextureOptions::LINEAR,
                            )),
                            Err(_) => {
                                self.ctx.request_repaint_after(THUMB_RETRY);
                                Thumb::Failed(Instant::now())
                            }
                        };
                        self.thumbs.insert(id, t);
                    }
                    continue;
                }
                _ => {}
            }
            self.pending = self.pending.saturating_sub(1);
            match msg {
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
                                self.set_source("sample", "")
                            }
                        }
                    }
                    Err(e) => self.failed(&e),
                },
                Msg::Albums(r) => match r {
                    Ok(v) => self.albums = v.as_array().cloned().unwrap_or_default(),
                    Err(e) => self.failed(&e),
                },
                Msg::Listed {
                    seq,
                    append,
                    result,
                } => {
                    if seq != self.list_seq {
                        continue;
                    }
                    self.listing = false;
                    match result {
                        Ok(mut v) => {
                            let new = v["items"].take();
                            let new = new.as_array().cloned().unwrap_or_default();
                            self.note_versions(&new);
                            if append {
                                let known: HashSet<V> =
                                    self.items.iter().map(|i| i["id"].clone()).collect();
                                self.items
                                    .extend(new.into_iter().filter(|i| !known.contains(&i["id"])));
                            } else {
                                self.items = new;
                                self.selected.clear();
                            }
                            self.next = v["next"].as_u64();
                            self.total = v["total"].as_u64().unwrap_or(self.items.len() as u64);
                            if !append {
                                let last = load_last(&self.s)
                                    .and_then(|l| l["id"].as_str().map(str::to_owned));
                                let visible = self.visible();
                                let pick = last
                                    .filter(|id| {
                                        visible.iter().any(|&i| self.items[i]["id"] == json!(id))
                                    })
                                    .or_else(|| {
                                        visible.first().map(|&i| text(&self.items[i], "id"))
                                    });
                                match pick {
                                    Some(id) => {
                                        self.selected = [id.clone()].into();
                                        self.scroll_to_current = true;
                                        self.open(&id, self.check.is_some());
                                    }
                                    None => {
                                        self.photo = None;
                                        self.preview = None;
                                        self.grid = true;
                                    }
                                }
                            }
                        }
                        Err(e) => self.failed(&e),
                    }
                }
                Msg::Fresh { seq, result } => {
                    // Only the same listing: a filter changed meanwhile lists anew.
                    if seq != self.list_seq || self.listing {
                        continue;
                    }
                    if let Ok(mut v) = result {
                        let new = v["items"].take();
                        let new = new.as_array().cloned().unwrap_or_default();
                        self.note_versions(&new);
                        let at: HashMap<V, usize> = self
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
                    }
                }
                Msg::Photo { seq, result } => {
                    if seq != self.photo_seq {
                        continue;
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
                                // The filmstrip follows the photo once it is
                                // shown. Asking earlier scrolls to the photo
                                // still on screen, as `open` runs in the background.
                                self.scroll_to_current = true;
                                self.undo.clear();
                                self.redo.clear();
                                self.gesture = None;
                                self.before = None;
                                self.show_before = false;
                                self.zoom = 0.;
                                self.pan = Vec2::ZERO;
                                self.crop_draft = None;
                                self.mask_sel = 0;
                                self.mask_new = false;
                                self.inspect = false;
                                self.stroke.clear();
                                if self.tool == Tool::Crop {
                                    self.tool = Tool::Edit;
                                }
                            }
                            self.remember();
                            if !self.grid {
                                self.request_render(false);
                            }
                        }
                        Err(e) => self.failed(&e),
                    }
                }
                Msg::Saved { id, result } => {
                    if let Err(e) = result {
                        self.toast(format!("保存できませんでした: {e}"));
                        if let Some(p) = &mut self.photo
                            && p.id == id
                        {
                            p.saved = json!(null);
                        }
                    } else if self.thumbs.contains_key(&id) && !self.grid {
                        // The edited thumbnail is refreshed after the exact render.
                    }
                }
                Msg::Presets(r) => match r {
                    Ok(v) => self.presets = v.as_array().cloned().unwrap_or_default(),
                    Err(e) => self.failed(&e),
                },
                Msg::Apply {
                    id,
                    name,
                    replace,
                    result,
                } => {
                    self.busy = None;
                    match result {
                        Ok(v) if self.photo.as_ref().is_some_and(|p| p.id == id) => {
                            self.patch(name, |e| {
                                if replace {
                                    e.clear();
                                }
                                if let Some(o) = v.as_object() {
                                    for (k, x) in o {
                                        e.insert(k.clone(), x.clone());
                                    }
                                }
                            });
                            if replace {
                                self.toast("Immich から設定を復元しました");
                            }
                        }
                        Ok(_) => {}
                        Err(e) => self.failed(&e),
                    }
                }
                Msg::Imported(results) => {
                    self.busy = None;
                    let ok = results.iter().filter(|r| r.is_ok()).count();
                    if let Some(Err(e)) = results.iter().find(|r| r.is_err()) {
                        self.toast(format!(
                            "{ok} 枚を追加しました。読み込めない写真があります: {e}"
                        ));
                    } else {
                        self.toast(format!("{ok} 枚の写真を追加しました"));
                    }
                    let s = self.s.clone();
                    self.job(move || Msg::Status(s.status()));
                    self.set_source("local", "");
                }
                Msg::Batch { undo, result } => self.on_batch(undo, result),
                Msg::Merged(r) => self.on_merged(r),
                Msg::Done(r) => {
                    self.busy = None;
                    match r {
                        Ok(m) => self.toast(m),
                        Err(e) => self.failed(&e),
                    }
                }
                Msg::Connected(r) => {
                    self.busy = None;
                    match r {
                        Ok(v) => {
                            let connected = v["connected"] == true;
                            self.dialog = None;
                            self.toast(if connected {
                                "Immich に接続しました"
                            } else {
                                "Immich との接続を解除しました"
                            });
                            self.thumbs.clear();
                            self.ctx.request_repaint();
                            let s = self.s.clone();
                            self.job(move || Msg::Status(s.status()));
                            if connected {
                                self.set_source("cloud", "");
                            }
                        }
                        Err(e) => {
                            if let Some(dialogs::Dialog::Connect { error, .. }) = &mut self.dialog {
                                *error = e.to_string();
                            } else {
                                self.failed(&e)
                            }
                        }
                    }
                }
                Msg::Rendered(_) | Msg::Thumb { .. } => {}
            }
        }
    }

    fn on_rendered(&mut self, r: Rendered) {
        let current = self.photo.as_ref().is_some_and(|p| p.id == r.id);
        if r.before {
            if let (true, Ok(img)) = (current, r.image) {
                self.before = Some(self.ctx.load_texture("before", img, TextureOptions::LINEAR));
            }
            return;
        }
        if !r.live && r.seq == self.render_seq {
            self.rendering_final = false;
            self.busy = None;
        }
        if r.live && r.took > Duration::ZERO {
            let ms = r.took.as_millis();
            // As large as the machine allows at 25–40 ms a frame (30 fps or more),
            // so a moving picture stays close to the finished one. The size moves
            // in steps, and only after frames agree, so LightCraft keeps reusing
            // its cached stages.
            let i = LIVE_STEPS
                .iter()
                .position(|&v| v >= self.live_size)
                .unwrap_or(LIVE_STEPS.len() - 1);
            if ms > 40 {
                self.live_vote = self.live_vote.min(0) - 1;
            } else if ms < 25 {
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
        // A live frame is still newer than the picture on screen while the
        // slider keeps moving; the exact render must be the latest request.
        let stale =
            r.seq < self.shown_seq || (r.seq == self.shown_seq && (r.live || self.shown_exact));
        if !current || stale || (!r.live && r.seq != self.render_seq) {
            return;
        }
        match r.image {
            Ok(img) => {
                self.shown_seq = r.seq;
                self.preview_id = r.id.clone();
                self.shown_exact = !r.live;
                self.preview_size = img.resolution();
                self.keep_frame(&img);
                let (bins, mean) = histogram(&img);
                self.histogram = Some(bins);
                self.mean = Some(mean);
                match &mut self.preview {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => {
                        self.preview = Some(self.ctx.load_texture(
                            "preview",
                            img,
                            TextureOptions::LINEAR,
                        ))
                    }
                }
                if !r.live
                    && let Some(id) = self.photo.as_ref().map(|p| p.id.clone())
                    && self.photo.as_ref().is_some_and(|p| p.edits != json!({}))
                {
                    // The library thumbnail follows the latest exact render.
                    self.thumbs.remove(&id);
                }
                if self.check.is_some() && !r.live {
                    self.check_state = self.check_state.max(1);
                }
            }
            Err(e) => {
                if !r.live {
                    self.failed(&e)
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if ctx.egui_wants_keyboard_input() || self.dialog.is_some() {
            return;
        }
        let (keys, cmd, shift) = ctx.input(|i| {
            (
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Key {
                            key, pressed: true, ..
                        } => Some(*key),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                i.modifiers.command,
                i.modifiers.shift,
            )
        });
        for key in keys {
            match key {
                Key::C if cmd && shift => self.copy_settings(),
                Key::V if cmd && shift => self.paste_settings(),
                Key::J if self.photo.is_some() => self.toggle_peaking(),
                Key::Q if self.photo.is_some() => self.toggle_cull(),
                Key::N if self.photo.is_some() => self.toggle_pair(),
                Key::OpenBracket if self.pair.is_some() => self.move_pair(-1),
                Key::CloseBracket if self.pair.is_some() => self.move_pair(1),
                Key::Enter if self.pair.is_some() => self.pin_pair(),
                Key::Tab => self.hidden = !self.hidden,
                Key::F if !self.grid => ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                    !ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
                )),
                Key::Z if cmd && shift => self.undo(true),
                Key::Z if cmd => self.undo(false),
                Key::Y if cmd => self.undo(true),
                Key::E if cmd && shift => self.open_export(),
                Key::O if cmd => self.import(),
                _ if cmd => {}
                Key::ArrowRight => self.step(1),
                Key::ArrowLeft => self.step(-1),
                Key::G => self.grid = true,
                Key::D | Key::Enter if self.photo.is_some() => {
                    self.grid = false;
                    self.request_render(false)
                }
                Key::E if self.photo.is_some() => {
                    self.grid = false;
                    self.set_tool(Tool::Edit)
                }
                Key::C if self.photo.is_some() => {
                    self.grid = false;
                    self.set_tool(Tool::Crop)
                }
                Key::I if self.photo.is_some() => {
                    self.grid = false;
                    self.set_tool(Tool::Info)
                }
                Key::H if self.photo.is_some() => {
                    self.grid = false;
                    self.set_tool(Tool::Heal)
                }
                Key::M if self.photo.is_some() => {
                    self.grid = false;
                    self.set_tool(Tool::Mask)
                }
                Key::P => self.show_library = !self.show_library,
                Key::Questionmark => self.dialog = Some(dialogs::Dialog::Help),
                Key::Backslash | Key::Y => self.toggle_before(),
                Key::Num0 => self.mark("rating", None),
                Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 => {
                    let n = match key {
                        Key::Num1 => 1,
                        Key::Num2 => 2,
                        Key::Num3 => 3,
                        Key::Num4 => 4,
                        _ => 5,
                    };
                    self.mark("rating", Some(json!(n)))
                }
                Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => {
                    let n = match key {
                        Key::Num6 => 0,
                        Key::Num7 => 1,
                        Key::Num8 => 2,
                        _ => 3,
                    };
                    let same = self
                        .photo
                        .as_ref()
                        .is_some_and(|p| p.v["marks"]["label"] == json!(n));
                    self.mark("label", (!same).then(|| json!(n)))
                }
                Key::Z => self.mark("flag", Some(json!(1))),
                Key::X => self.mark("flag", Some(json!(-1))),
                Key::U => self.mark("flag", None),
                Key::V if self.photo.is_some() => {
                    let bw = self.photo.as_ref().is_some_and(|p| p.edits["bw"] == true);
                    self.patch("白黒", |e| {
                        e.insert("bw".into(), json!(!bw));
                    })
                }
                Key::Space if !self.grid => {
                    self.zoom = if self.zoom > 0. { 0. } else { 1. };
                    self.pan = Vec2::ZERO;
                    self.request_render(false)
                }
                Key::Escape if self.pair.is_some() => self.pair = None,
                Key::Escape if self.cull => self.cull = false,
                Key::Escape if matches!(self.tool, Tool::Crop | Tool::Heal | Tool::Mask) => {
                    self.set_tool(Tool::Edit)
                }
                Key::F11 => {
                    let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full))
                }
                _ => {}
            }
        }
    }

    pub(crate) fn toggle_cull(&mut self) {
        self.cull = !self.cull;
        if self.cull {
            self.set_tool(Tool::Edit);
            self.toast("選別モード：← → で移動、0〜5 で評価、Q または Esc で終了");
        }
    }

    pub(crate) fn toggle_pair(&mut self) {
        if self.pair.take().is_some() {
            return;
        }
        let Some(cur) = self.photo.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        let list: Vec<String> = self
            .visible()
            .iter()
            .map(|i| text(&self.items[*i], "id"))
            .collect();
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
        self.pair = other;
        self.toast("比較：[ ] で候補を変更、Enter で候補を編集、Esc で終了");
    }

    pub(crate) fn move_pair(&mut self, delta: i64) {
        let (Some(cur), Some(pair)) = (
            self.photo.as_ref().map(|p| p.id.clone()),
            self.pair.clone(),
        ) else {
            return;
        };
        let list: Vec<String> = self
            .visible()
            .iter()
            .map(|i| text(&self.items[*i], "id"))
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

    /// The candidate becomes the photo being edited.
    pub(crate) fn pin_pair(&mut self) {
        if let Some(id) = self.pair.take() {
            self.open(&id, false);
        }
    }

    pub(crate) fn copy_settings(&mut self) {
        if let Some(p) = &self.photo {
            self.clipboard = Some(p.edits.clone());
            self.toast("編集設定をコピーしました（Ctrl+Shift+V で貼り付け）");
        }
    }

    /// Paste develop settings. Crop, rotation, masks and retouching stay.
    pub(crate) fn paste_settings(&mut self) {
        let Some(clip) = self.clipboard.clone() else {
            self.toast("先に編集設定をコピーしてください。");
            return;
        };
        const KEEP: [&str; 8] = [
            "crop", "turn", "angle", "flipX", "flipY", "masks", "heal", "aiHeal",
        ];
        self.patch("貼り付け", |e| {
            let kept: Vec<(String, V)> = KEEP
                .iter()
                .filter_map(|k| e.get(*k).map(|v| (k.to_string(), v.clone())))
                .collect();
            e.clear();
            if let Some(o) = clip.as_object() {
                for (k, v) in o {
                    if !KEEP.contains(&k.as_str()) {
                        e.insert(k.clone(), v.clone());
                    }
                }
            }
            e.extend(kept);
        });
    }

    pub(crate) fn toggle_before(&mut self) {
        if self.grid || self.photo.is_none() {
            return;
        }
        self.show_before = !self.show_before;
        if self.show_before && self.before.is_none() {
            self.send_before()
        }
    }

    pub(crate) fn set_tool(&mut self, tool: Tool) {
        let redraw = [Tool::Crop, Tool::Mask]
            .iter()
            .any(|t| self.tool == *t || tool == *t);
        if self.tool == Tool::Crop && tool != Tool::Crop {
            self.crop_draft = None;
        }
        if tool == Tool::Mask {
            self.mask_new = false;
        }
        self.stroke.clear();
        self.tool = tool;
        if redraw {
            self.request_render(false)
        }
    }

    pub(crate) fn import(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("写真を追加")
            .add_filter(
                "写真",
                &[
                    "jpg", "jpeg", "png", "tif", "tiff", "webp", "heic", "heif", "hif", "avif",
                    "jxl", "dng", "arw", "cr2", "cr3", "nef", "nrw", "rw2", "orf", "raf", "pef",
                    "srw", "raw", "3fr", "iiq", "rwl", "bmp",
                ],
            )
            .pick_files();
        if let Some(files) = files {
            self.add_files(files);
        }
    }

    pub(crate) fn add_files(&mut self, files: Vec<std::path::PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.busy = Some(format!("{} 枚を追加しています", files.len()));
        let s = self.s.clone();
        self.job(move || {
            let results = files
                .into_iter()
                .map(|path| -> Result<V> {
                    let name = crate::photo::filename(
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("image"),
                    );
                    let ext = crate::library::extension(&name);
                    ensure!(
                        crate::library::valid_extension(&ext),
                        "未対応の写真形式です: {name}"
                    );
                    // retain() moves its input, so it receives a copy.
                    let dir = tempfile::TempDir::new_in(&s.home)?;
                    let tmp = dir.path().join(format!("input.{ext}"));
                    std::fs::copy(&path, &tmp)?;
                    s.retain(&tmp, &name)
                })
                .collect();
            Msg::Imported(results)
        });
    }

    pub(crate) fn open_web(&mut self) {
        let url = self.web.clone();
        let result = open_url(&url);
        if let Err(e) = result {
            self.failed(&e)
        } else {
            self.toast("ブラウザ版を開きました。編集はこの画面と共有されます。")
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if ui
                .add(egui::Button::new(RichText::new(icons::PANEL_LEFT).size(16.)).frame(false))
                .on_hover_text("ライブラリ（P）")
                .clicked()
            {
                self.show_library = !self.show_library;
            }
            ui.label(
                RichText::new("Lumen")
                    .strong()
                    .size(17.)
                    .color(Color32::WHITE),
            );
            ui.add_space(8.);
            if ui
                .button(format!("{} 写真を追加", icons::PLUS))
                .on_hover_text("写真を追加（Ctrl+O）")
                .clicked()
            {
                self.import();
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text(format!("{} すべての写真を検索", icons::SEARCH))
                    .desired_width(260.),
            );
            if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.grid = true;
                self.load_list(false);
            }
            let n = self.adv.count();
            if ui
                .selectable_label(
                    n > 0,
                    format!(
                        "{}{}",
                        icons::SLIDERS_HORIZONTAL,
                        if n > 0 {
                            format!(" {n}")
                        } else {
                            String::new()
                        }
                    ),
                )
                .on_hover_text("詳細フィルター")
                .clicked()
            {
                self.filter_draft = Some(self.adv.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new("書き出し").fill(ACCENT))
                    .on_hover_text("書き出し（Ctrl+Shift+E）")
                    .clicked()
                {
                    self.open_export();
                }
                let connected = self.status["connected"] == true;
                if ui
                    .button(if connected {
                        format!("{} Immich 接続済み", icons::CLOUD)
                    } else {
                        format!("{} Immich に接続", icons::CLOUD)
                    })
                    .clicked()
                {
                    self.open_connect();
                }
                if ui
                    .button(format!("{} ブラウザ版", icons::GLOBE))
                    .on_hover_text("同じ機能をブラウザでも使えます")
                    .clicked()
                {
                    self.open_web();
                }
                if ui
                    .button(icons::SETTINGS)
                    .on_hover_text("環境設定")
                    .clicked()
                {
                    let cache = self
                        .s
                        .cached_bytes(false)
                        .map(|v| Self::size_text(&v))
                        .unwrap_or_default();
                    self.dialog = Some(dialogs::Dialog::Prefs { cache });
                }
                if ui
                    .button(icons::CIRCLE_HELP)
                    .on_hover_text("使い方（?）")
                    .clicked()
                {
                    self.dialog = Some(dialogs::Dialog::Help);
                }
                if ui
                    .add_enabled(!self.redo.is_empty(), egui::Button::new(icons::REDO_2))
                    .on_hover_text("やり直す（Ctrl+Y）")
                    .clicked()
                {
                    self.undo(true);
                }
                if ui
                    .add_enabled(!self.undo.is_empty(), egui::Button::new(icons::UNDO_2))
                    .on_hover_text("元に戻す（Ctrl+Z）")
                    .clicked()
                {
                    self.undo(false);
                }
                if let Some(b) = &self.busy {
                    ui.spinner();
                    ui.label(RichText::new(b).small());
                } else if self.rendering_final || self.listing {
                    ui.spinner();
                }
            });
        });
    }

    fn run_check(&mut self, ctx: &Context) {
        let Some(started) = self.check else { return };
        if started.elapsed() > Duration::from_secs(90) {
            eprintln!("デスクトップ版の動作確認に失敗しました。");
            std::process::exit(2);
        }
        match self.check_state {
            1 => {
                // An exact render arrived. Change exposure like a user would.
                self.patch("露光量", |e| {
                    e.insert("exposure".into(), json!(1.5));
                });
                self.check_state = 2;
            }
            2 if !self.rendering_final && self.shown_seq == self.render_seq => {
                self.undo(false);
                self.flush_save();
                self.check_state = 3;
            }
            3 if self.pending == 0 => {
                let ok = self
                    .photo
                    .as_ref()
                    .is_some_and(|p| p.edits["exposure"].is_null() && self.preview.is_some());
                if !ok {
                    eprintln!("デスクトップ版の動作確認に失敗しました。");
                    std::process::exit(2);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                self.check_state = 4;
            }
            _ => {}
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

impl eframe::App for Lumen {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive();
        self.refresh_fresh();
        self.shortcuts(&ctx);
        if let Some(due) = self.save_due {
            if Instant::now() >= due {
                self.flush_save();
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }
        let dropped: Vec<_> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            self.add_files(dropped);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.flush_save();
        }

        egui::Panel::top("top")
            .exact_size(44.)
            .frame(
                egui::Frame::new()
                    .fill(BASE)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| self.top_bar(ui));
        if self.show_library && !self.cull && !self.hidden {
            egui::Panel::left("library")
                .resizable(true)
                .default_size(220.)
                .size_range(170.0..=340.)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(10))
                .show(ui, |ui| self.library_panel(ui));
        }
        if !self.grid && self.photo.is_some() && !self.cull && !self.hidden {
            egui::Panel::right("rail")
                .exact_size(46.)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(BASE)
                        .inner_margin(egui::Margin::symmetric(5, 8)),
                )
                .show(ui, |ui| self.tool_rail(ui));
            egui::Panel::right("editor")
                .resizable(true)
                .default_size(330.)
                .size_range(280.0..=460.)
                .frame(
                    egui::Frame::new()
                        .fill(PANEL)
                        .inner_margin(egui::Margin::symmetric(10, 8)),
                )
                .show(ui, |ui| self.editor_panel(ui));
        }
        egui::Panel::bottom("toolbar")
            .exact_size(if self.grid {
                40.
            } else {
                48. + self.prefs.film_size()
            })
            .frame(
                egui::Frame::new()
                    .fill(BASE)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(self.prefs.stage_color()))
            .show(ui, |ui| {
                if self.grid {
                    self.grid_view(ui)
                } else {
                    self.stage(ui)
                }
            });

        // Renders are sent after the layout knows the stage size.
        if let Some(want) = self.want_render.take() {
            self.send_render(want)
        }
        self.dialogs(&ctx);
        self.filter_window(&ctx);
        if let Some((m, at)) = &self.toast {
            if at.elapsed() > Duration::from_millis(3200) {
                self.toast = None;
            } else {
                let m = m.clone();
                egui::Area::new(egui::Id::unique("toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0., -150.])
                    .show(&ctx, |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(50, 50, 54))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(14, 9))
                            .show(ui, |ui| ui.label(RichText::new(m).color(Color32::WHITE)));
                    });
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
        self.run_check(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_save();
        // Saves run on background threads; give them a moment to finish.
        let until = Instant::now() + Duration::from_secs(3);
        while self.pending > 0 && Instant::now() < until {
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Msg::Saved { .. }) => self.pending = self.pending.saturating_sub(1),
                Ok(Msg::Rendered(_) | Msg::Thumb { .. }) => {}
                Ok(_) => self.pending = self.pending.saturating_sub(1),
                Err(_) => {}
            }
        }
        lumen_engine::gpu_shutdown();
    }
}

fn run_job(job: Job, s: &App, tx: &mpsc::Sender<Msg>, ctx: &Context) {
    let started = Instant::now();
    let image = s
        .preview_rgb(&job.id, &job.data)
        .map(|(rgb, _)| rgb_image(&rgb));
    let took = started.elapsed();
    if std::env::var_os("LUMEN_TRACE").is_some() {
        eprintln!(
            "frame live={} edge={} {:?}",
            job.live, job.data["edge"], took
        );
    }
    let _ = tx.send(Msg::Rendered(Rendered {
        seq: job.seq,
        id: job.id,
        live: job.live,
        before: job.before,
        // Only quick frames steer the live size, not a sharp full-size one.
        took: if job.live && job.data["sharp"] != true {
            took
        } else {
            Duration::ZERO
        },
        image,
    }));
    ctx.request_repaint();
}

fn live_loop(r: &Renderer, s: &App, tx: &mpsc::Sender<Msg>, ctx: &Context) {
    loop {
        let job = {
            let mut slot = r.live.lock().unwrap();
            loop {
                if let Some(job) = slot.take() {
                    break job;
                }
                slot = r.live_wake.wait(slot).unwrap();
            }
        };
        *r.last_live.lock().unwrap() = Instant::now();
        run_job(job, s, tx, ctx);
        *r.last_live.lock().unwrap() = Instant::now();
    }
}

fn exact_loop(r: &Renderer, s: &App, tx: &mpsc::Sender<Msg>, ctx: &Context) {
    loop {
        let mut slot = r.exact.lock().unwrap();
        let Some((_, at)) = slot.as_ref() else {
            drop(r.exact_wake.wait(slot).unwrap());
            continue;
        };
        let now = Instant::now();
        // Wait while a control is still moving: the exact render would only
        // take the cores from the live frames and be out of date at once.
        let moving = r.last_live.lock().unwrap().elapsed() < Duration::from_millis(250)
            || r.live.lock().unwrap().is_some();
        if now < *at || moving {
            let wait = at
                .saturating_duration_since(now)
                .max(Duration::from_millis(60));
            drop(r.exact_wake.wait_timeout(slot, wait).unwrap());
            continue;
        }
        let (job, _) = slot.take().unwrap();
        drop(slot);
        run_job(job, s, tx, ctx);
    }
}

fn histogram(img: &ColorImage) -> ([[u32; 256]; 3], [f64; 3]) {
    let mut bins = [[0u32; 256]; 3];
    let mut sum = [0f64; 3];
    let px = img.pixels();
    let step = (px.len() / 200_000).max(1);
    let mut n = 0.;
    for c in px.iter().step_by(step) {
        bins[0][c.r() as usize] += 1;
        bins[1][c.g() as usize] += 1;
        bins[2][c.b() as usize] += 1;
        sum[0] += c.r() as f64;
        sum[1] += c.g() as f64;
        sum[2] += c.b() as f64;
        n += 1.;
    }
    let n: f64 = if n > 0. { n } else { 1. };
    (bins, sum.map(|v| v / n))
}

fn load_last(s: &App) -> Option<V> {
    std::fs::read(s.home.join("native-ui.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
}

pub(crate) fn open_url(url: &str) -> Result<()> {
    ensure!(url.starts_with("http://127.0.0.1:"), "URL を開けません。");
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .status()?
    };
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(url).status()?;
    ensure!(status.success(), "ブラウザを開けません。");
    Ok(())
}

fn setup_style(ctx: &Context, s: &App) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [
        ("biz", "BIZUDPGothic-Regular.ttf"),
        ("biz-bold", "BIZUDPGothic-Bold.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(s.root.join("static").join(file)) {
            fonts
                .font_data
                .insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        }
    }
    fonts.font_data.insert(
        "icons".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("icons.ttf"))),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("icons".into());
    }
    if fonts.font_data.contains_key("biz") {
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            // Latin glyphs from the default font, Japanese from BIZ UDPGothic.
            list.insert(1.min(list.len()), "biz".into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8., 6.);
        style.spacing.button_padding = egui::vec2(9., 4.);
        style.spacing.slider_width = 180.;
        style.spacing.interact_size.y = 24.;
        for (t, size) in [
            (egui::TextStyle::Body, 13.5),
            (egui::TextStyle::Button, 13.5),
            (egui::TextStyle::Small, 11.5),
            (egui::TextStyle::Heading, 17.),
        ] {
            if let Some(f) = style.text_styles.get_mut(&t) {
                f.size = size;
            }
        }
        let v = &mut style.visuals;
        v.panel_fill = PANEL;
        v.window_fill = Color32::from_rgb(36, 36, 40);
        v.extreme_bg_color = Color32::from_rgb(20, 20, 22);
        v.selection.bg_fill = ACCENT.linear_multiply(0.55);
        v.hyperlink_color = ACCENT;
        v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(200);
        v.widgets.inactive.fg_stroke.color = Color32::from_gray(225);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(48, 48, 52);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(62, 62, 68);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(70, 70, 78);
        v.window_corner_radius = 10.into();
    });
}

/// The app icon, drawn from the same shapes as static/logo.svg.
fn icon() -> egui::IconData {
    const N: usize = 64;
    type Shape = (&'static [(f32, f32)], [u8; 3]);
    let shapes: [Shape; 3] = [
        (
            &[(10., 29.), (19., 8.), (24., 8.), (15., 29.)],
            [0x79, 0xdf, 0xff],
        ),
        (&[(18., 29.), (24., 15.), (31., 29.)], [0x36, 0xaa, 0xff]),
        (
            &[(18., 29.), (24., 15.), (26.5, 20.1), (23., 29.)],
            [0xa8, 0xea, 0xff],
        ),
    ];
    let inside = |poly: &[(f32, f32)], x: f32, y: f32| {
        let mut c = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let (xi, yi) = poly[i];
            let (xj, yj) = poly[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    let mut rgba = vec![0u8; N * N * 4];
    for py in 0..N {
        for px in 0..N {
            let mut acc = [0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = (px as f32 + (sx as f32 + 0.5) / 4.) * 40. / N as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / 4.) * 40. / N as f32;
                    let (dx, dy) = ((x - 20.).abs() - 10., (y - 20.).abs() - 10.);
                    let rounded = dx <= 0. || dy <= 0. || dx * dx + dy * dy <= 100.;
                    if !rounded {
                        continue;
                    }
                    let mut col = [0x06, 0x25, 0x38];
                    for (poly, c) in &shapes {
                        if inside(poly, x, y) {
                            col = *c;
                        }
                    }
                    acc[0] += col[0] as f32;
                    acc[1] += col[1] as f32;
                    acc[2] += col[2] as f32;
                    acc[3] += 255.;
                }
            }
            let i = (py * N + px) * 4;
            let a = acc[3] / 16.;
            if a > 0. {
                for k in 0..3 {
                    rgba[i + k] = (acc[k] / (acc[3] / 255.)) as u8;
                }
            }
            rgba[i + 3] = a as u8;
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}

pub fn run(s: App, web: &str, check: bool) -> Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Lumen")
        .with_app_id("jp.lumenstudio.Lumen")
        .with_inner_size([1260., 810.])
        .with_min_inner_size([820., 550.])
        .with_maximized(!check)
        .with_icon(icon())
        .with_drag_and_drop(true);
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let web = web.to_owned();
    eframe::run_native(
        "Lumen",
        options,
        Box::new(move |cc| Ok(Box::new(Lumen::new(cc, s, web, check)))),
    )
    .map_err(|e| anyhow::anyhow!("ウィンドウを作成できません: {e}"))
}
