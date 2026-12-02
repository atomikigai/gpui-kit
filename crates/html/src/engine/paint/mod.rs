//! WebKit-inspired `DisplayList` IR and fast SIMD CPU rasterizer (`tiny-skia` + `swash` glyph
//! cache + `resvg`) producing zero-copy BGRA8 frames for GPUI and RGBA8/PNG for screenshots.

#![forbid(unsafe_code)]

pub mod canvas;
pub mod display_list;
pub mod glyph_cache;
pub mod raster;

pub use canvas::render_canvas_2d;

pub use display_list::{
    DecodedImage, DisplayItem, DisplayList, FormControlKind, HighlightBox, PaintResources,
    build_display_list,
};
pub use glyph_cache::GlyphCache;
pub use raster::{PaintError, RasterFrame, decode_image_bytes, rasterize};
