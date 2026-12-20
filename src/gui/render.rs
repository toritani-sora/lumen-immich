//! Background renderers for the GPUI editor: one thread for live frames while
//! a control moves, one for the exact 16-bit render once it settles. The same
//! scheme as before, delivering BGRA images that GPUI draws as is.
use crate::library::App;
use gpui::RenderImage;
use serde_json::Value as V;
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

pub(crate) struct Job {
    pub seq: u64,
    pub id: String,
    pub data: V,
    pub live: bool,
    /// When the control changed, for the latency trace (LUMEN_TRACE).
    pub sent: Instant,
}

pub(crate) struct Rendered {
    pub seq: u64,
    pub id: String,
    pub live: bool,
    /// Time a quick live frame took, everything up to the screen image
    /// included; zero for sharp and exact ones.
    pub took: Duration,
    /// When the control changed and when the job started.
    pub sent: Instant,
    pub started: Instant,
    pub image: anyhow::Result<Frame>,
}

/// A developed frame: the picture for the screen and the samples that the
/// histogram and other measurements read.
pub(crate) struct Frame {
    pub image: Arc<RenderImage>,
    pub size: [u32; 2],
    pub histogram: [[u32; 256]; 3],
    /// Mean red, green and blue (0–255), for the automatic white balance.
    pub mean: [f32; 3],
    /// The pixels, for the measurements (exact frames only).
    pub rgb: Option<Arc<image::RgbImage>>,
}

#[derive(Default)]
pub(crate) struct Renderer {
    pub live: Mutex<Option<Job>>,
    pub live_wake: Condvar,
    pub exact: Mutex<Option<(Job, Instant)>>,
    pub exact_wake: Condvar,
    pub last_live: Mutex<Option<Instant>>,
    /// Set when the control is let go, cleared by the next moving frame.
    pub released: std::sync::atomic::AtomicBool,
}

pub(crate) type Deliver = Arc<dyn Fn(Rendered) + Send + Sync>;

pub(crate) fn start(s: &App, deliver: Deliver) -> Arc<Renderer> {
    let renderer = Arc::new(Renderer::default());
    for exact in [false, true] {
        let (r, s, deliver) = (renderer.clone(), s.clone(), deliver.clone());
        std::thread::Builder::new()
            .name(
                if exact {
                    "lumen-gpui-exact"
                } else {
                    "lumen-gpui-live"
                }
                .into(),
            )
            .spawn(move || {
                if exact {
                    exact_loop(&r, &s, &deliver)
                } else {
                    live_loop(&r, &s, &deliver)
                }
            })
            .expect("render thread");
    }
    lumen_engine::gpu_warm_up();
    renderer
}

impl Renderer {
    pub fn live(&self, job: Job) {
        if job.data["sharp"] != true {
            self.released.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        *self.live.lock().unwrap() = Some(job);
        self.live_wake.notify_one();
    }
    /// The control was let go: the exact render need not wait for quiet.
    pub fn released(&self) {
        self.released.store(true, std::sync::atomic::Ordering::SeqCst);
        self.exact_wake.notify_one();
    }
    pub fn exact(&self, job: Job, delay: Duration) {
        *self.exact.lock().unwrap() = Some((job, Instant::now() + delay));
        self.exact_wake.notify_one();
    }
}

/// RGB pixels as the BGRA image GPUI uploads. Rows in parallel: a live
/// frame is several megapixels and this sits between the develop and the screen.
pub(crate) fn bgra(rgb: &image::RgbImage) -> Arc<RenderImage> {
    use rayon::prelude::*;
    let (w, h) = rgb.dimensions();
    let mut out = vec![255u8; w as usize * h as usize * 4];
    let row = (w as usize * 3).max(1);
    out.par_chunks_mut(w as usize * 4)
        .zip(rgb.as_raw().par_chunks(row))
        .for_each(|(dst, src)| {
            for (d, p) in dst.chunks_exact_mut(4).zip(src.chunks_exact(3)) {
                d[0] = p[2];
                d[1] = p[1];
                d[2] = p[0];
            }
        });
    let buffer = image::RgbaImage::from_raw(w, h, out).expect("same size");
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        buffer
    )]))
}

/// RGBA bytes (straight alpha) as an image for the screen.
pub(crate) fn bgra_rgba(w: u32, h: u32, rgba: &[u8]) -> Arc<RenderImage> {
    let mut out = Vec::with_capacity(rgba.len());
    for p in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    let buffer = image::RgbaImage::from_raw(w, h, out).expect("same size");
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        buffer
    )]))
}

fn histogram(rgb: &image::RgbImage) -> ([[u32; 256]; 3], [f32; 3]) {
    let mut bins = [[0u32; 256]; 3];
    let mut sum = [0f64; 3];
    let mut count = 0f64;
    let px = rgb.as_raw();
    let n = px.len() / 3;
    let step = (n / 200_000).max(1);
    for i in (0..n).step_by(step) {
        for c in 0..3 {
            let v = px[i * 3 + c];
            bins[c][v as usize] += 1;
            sum[c] += v as f64;
        }
        count += 1.;
    }
    let count = count.max(1.);
    (bins, sum.map(|v| (v / count) as f32))
}

fn run_job(job: Job, s: &App, deliver: &Deliver) {
    let started = Instant::now();
    let image = s.preview_rgb(&job.id, &job.data).map(|(rgb, _)| {
        let (histogram, mean) = histogram(&rgb);
        Frame {
            size: [rgb.width(), rgb.height()],
            histogram,
            mean,
            image: bgra(&rgb),
            rgb: (!job.live).then(|| Arc::new(rgb)),
        }
    });
    let took = started.elapsed();
    deliver(Rendered {
        seq: job.seq,
        id: job.id,
        live: job.live,
        took: if job.live && job.data["sharp"] != true {
            took
        } else {
            Duration::ZERO
        },
        sent: job.sent,
        started,
        image,
    });
}

fn live_loop(r: &Renderer, s: &App, deliver: &Deliver) {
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
        // Only frames of a moving control hold the exact render back; the
        // full-size frame sent on release does not.
        let moving = job.data["sharp"] != true;
        if moving {
            *r.last_live.lock().unwrap() = Some(Instant::now());
        }
        run_job(job, s, deliver);
        if moving {
            *r.last_live.lock().unwrap() = Some(Instant::now());
        }
    }
}

fn exact_loop(r: &Renderer, s: &App, deliver: &Deliver) {
    loop {
        let mut slot = r.exact.lock().unwrap();
        let Some((_, at)) = slot.as_ref() else {
            drop(r.exact_wake.wait(slot).unwrap());
            continue;
        };
        let now = Instant::now();
        // Wait while a control still moves: the exact render would take the
        // cores from the live frames and be out of date at once.
        let moving = !r.released.load(std::sync::atomic::Ordering::SeqCst)
            && (r
                .last_live
                .lock()
                .unwrap()
                .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
                || r.live.lock().unwrap().is_some());
        if now < *at || moving {
            let wait = at
                .saturating_duration_since(now)
                .max(Duration::from_millis(60));
            drop(r.exact_wake.wait_timeout(slot, wait).unwrap());
            continue;
        }
        let (job, _) = slot.take().unwrap();
        drop(slot);
        run_job(job, s, deliver);
    }
}
