//! Pre-rasterized `swash` glyph bitmap cache keyed by `cosmic_text::CacheKey`.
//!
//! Renders vector outlines with vertical/stem hinting and RGB subpixel LCD coverage masks
//! (`Format::Subpixel`, matching Chrome/FreeType on Linux) while preserving full RGBA color
//! for color emoji / bitmap strikes.

use cosmic_text::{CacheKey, CacheKeyFlags, FontSystem};
use rustc_hash::FxHashMap;
use swash::scale::{Render, ScaleContext, Source, StrikeWith, image::Content};
use swash::zeno::{Angle, Format, Transform, Vector};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphContent {
    /// 8-bit grayscale alpha coverage mask (1 byte/pixel).
    Mask,
    /// 32-bit RGB subpixel LCD coverage mask (`[r, g, b, _]`, 4 bytes/pixel).
    SubpixelMask,
    /// 32-bit RGBA color glyph bitmap (4 bytes/pixel).
    Color,
}

#[derive(Clone)]
pub struct CachedGlyph {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub content: GlyphContent,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy)]
pub struct PositionedGlyph {
    pub x: f32,
    pub y: f32,
    pub cache_key: CacheKey,
}

#[derive(Clone)]
pub struct ShapedRun {
    pub glyphs: Vec<PositionedGlyph>,
    pub line_spans: Vec<(f32, f32, f32)>, // (start_x_rel, line_y, line_w)
}

pub struct GlyphCache {
    scale_ctx: ScaleContext,
    entries: FxHashMap<CacheKey, Option<CachedGlyph>>,
    shaped_runs: FxHashMap<u64, ShapedRun>,
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphCache {
    pub fn new() -> Self {
        Self {
            scale_ctx: ScaleContext::new(),
            entries: FxHashMap::default(),
            shaped_runs: FxHashMap::default(),
        }
    }

    #[inline]
    pub fn get_shaped(&self, key: u64) -> Option<&ShapedRun> {
        self.shaped_runs.get(&key)
    }

    pub fn insert_shaped(&mut self, key: u64, run: ShapedRun) {
        if self.shaped_runs.len() >= 2048 {
            self.shaped_runs.clear();
        }
        self.shaped_runs.insert(key, run);
    }

    pub fn get_or_rasterize(
        &mut self,
        font_system: &mut FontSystem,
        key: CacheKey,
    ) -> Option<&CachedGlyph> {
        if self.entries.len() > 8192 {
            self.entries.clear();
        }
        if !self.entries.contains_key(&key) {
            let rasterized = rasterize_swash(font_system, &mut self.scale_ctx, key);
            self.entries.insert(key, rasterized);
        }
        self.entries.get(&key).and_then(Option::as_ref)
    }
}

fn rasterize_swash(
    font_system: &mut FontSystem,
    scale_ctx: &mut ScaleContext,
    key: CacheKey,
) -> Option<CachedGlyph> {
    let font = font_system.get_font(key.font_id, key.font_weight)?;
    let swash_font = font.as_swash();
    let font_size = f32::from_bits(key.font_size_bits);

    let mut builder = scale_ctx
        .builder(swash_font)
        .size(font_size)
        .hint(!key.flags.contains(CacheKeyFlags::DISABLE_HINTING));

    if let Some(variation) = swash_font
        .variations()
        .find_by_tag(swash::Tag::from_be_bytes(*b"wght"))
    {
        builder = builder.normalized_coords(swash_font.variations().normalized_coords([(
            swash::Tag::from_be_bytes(*b"wght"),
            f32::from(key.font_weight.0).clamp(variation.min_value(), variation.max_value()),
        )]));
    }
    let mut scaler = builder.build();

    let offset = if key.flags.contains(CacheKeyFlags::PIXEL_FONT) {
        Vector::new(key.x_bin.as_float().round(), key.y_bin.as_float().round())
    } else {
        Vector::new(key.x_bin.as_float(), key.y_bin.as_float())
    };

    let img = Render::new(&[
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
    ])
    .format(Format::Subpixel)
    .offset(offset)
    .transform(if key.flags.contains(CacheKeyFlags::FAKE_ITALIC) {
        Some(Transform::skew(
            Angle::from_degrees(14.0),
            Angle::from_degrees(0.0),
        ))
    } else {
        None
    })
    .render(&mut scaler, key.glyph_id)?;

    let content = match img.content {
        Content::Mask => GlyphContent::Mask,
        Content::SubpixelMask => GlyphContent::SubpixelMask,
        Content::Color => GlyphContent::Color,
    };

    Some(CachedGlyph {
        left: img.placement.left,
        top: img.placement.top,
        width: img.placement.width,
        height: img.placement.height,
        content,
        data: img.data,
    })
}
