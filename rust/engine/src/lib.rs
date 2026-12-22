//! Lumen's native photo development and postprocessing pipeline.
#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
mod blur;
mod brush;
mod effects;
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
pub use effects::{
    active_curve, apply, apply_geometry8, apply_layered, apply_precise, apply_precise_with_node_thumbs, apply_with_node_thumbs, only_geometry,
};
pub use grading::validate_grade_graph;
pub use layers::{BLENDS, Sources, VIEW as LAYER_VIEW, image_assets, layers_from_masks, validate_layers};
pub use point_color::validate_point_colors;
pub use native::{
    auto, close_live, develop, gpu_name, gpu_shutdown, gpu_warm_up, lensfun_path, merge, metadata, render, render_edited,
    render_live, render_live8, warm_live,
};
pub use raw_clean::{RawClean, clean_raw, raw_clean_size, raw_cleaner, raw_is_clean};
pub use output::{dither8, dither8_from16, quantize16};

pub type Rgb16Image = image::ImageBuffer<image::Rgb<u16>, Vec<u16>>;
static ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn setup(root: &Path) {
    ROOT.get_or_init(|| root.to_path_buf());
}
