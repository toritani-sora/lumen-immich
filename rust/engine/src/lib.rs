//! Lumen's native photo development and postprocessing pipeline.
#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
mod align;
mod blur;
mod brush;
mod canvas;
mod draw;
mod effects;
mod fx;
mod geometry;
mod grading;
mod layers;
mod native;
mod output;
mod point_color;
mod raw_clean;
mod selection;
mod settings;
pub mod tone_curve;
pub use align::align;
pub use canvas::validate as validate_canvas;
pub use draw::{CATALOG as DRAW_CATALOG, layer_box, text::fonts};
pub use effects::{
    active_curve, apply, apply_geometry8, apply_layered, apply_precise,
    apply_precise_with_node_thumbs, apply_with_node_thumbs, only_geometry,
};
pub use fx::{CATALOG as EFFECT_CATALOG, blends, sample as effect_sample};
pub use grading::validate_grade_graph;
pub use layers::{
    MAX_LAYERS, OWN as OWN_PHOTO, Sources, VIEW as LAYER_VIEW, image_assets, layers_from_masks,
    validate_comps, validate_layers, validate_notes, validate_saved,
};
pub use native::{
    auto, close_live, develop, gpu_name, gpu_shutdown, gpu_warm_up, lensfun_path, merge, metadata,
    render, render_edited, render_live, render_live8, upright, warm_live,
};
pub use output::{dither8, dither8_from16, quantize16};
pub use point_color::validate_point_colors;
pub use raw_clean::{RawClean, clean_raw, raw_clean_size, raw_cleaner, raw_is_clean};
pub use settings::{is_slider, validate_upright};

pub type Rgb16Image = image::ImageBuffer<image::Rgb<u16>, Vec<u16>>;
static ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn setup(root: &Path) {
    ROOT.get_or_init(|| root.to_path_buf());
}
