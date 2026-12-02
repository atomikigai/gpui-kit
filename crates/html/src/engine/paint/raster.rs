//! Fast SIMD `tiny-skia 0.12` + `swash` + `resvg 0.49` rasterizer for [`DisplayList`].
//!
//! Supports viewport AABB culling, rounded corners, linear/radial gradients, box shadows,
//! crisp shaped text, raster images with `object-fit`, inline/external SVGs, and styled form
//! controls. Produces RGBA8, zero-copy BGRA8 (for GPUI `RenderImage`), and PNG output.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use crate::engine::layout::{FontEngine, Rect, build_attrs};
use crate::engine::style::{
    BackgroundRepeat, BackgroundSize, BoxShadow, Color, Dimension, FontStyle, Length, ObjectFit,
    TextAlign, TextDecoration, WhiteSpace,
};
use cosmic_text::{Buffer, Hinting, Metrics, Shaping, Wrap};
use rustc_hash::FxHasher;
use tiny_skia::{
    Color as SkiaColor, FillRule, GradientStop as SkiaStop, LinearGradient as SkiaLinear, Paint,
    Path, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Point, RadialGradient as SkiaRadial,
    Rect as SkiaRect, SpreadMode, Stroke, Transform,
};

use crate::engine::paint::display_list::{DecodedImage, DisplayItem, DisplayList, FormControlKind};
use crate::engine::paint::glyph_cache::{GlyphCache, GlyphContent, PositionedGlyph, ShapedRun};

#[derive(Debug, thiserror::Error)]
pub enum PaintError {
    #[error("invalid framebuffer size {0}x{1}")]
    InvalidSize(u32, u32),
    #[error("PNG encoding failed: {0}")]
    Png(String),
    #[error("image decode failed: {0}")]
    ImageDecode(String),
}

/// Rasterized viewport frame holding premultiplied RGBA8 pixels with fast BGRA8 & PNG converters.
#[derive(Clone)]
pub struct RasterFrame {
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixels (`width * height * 4`).
    pub rgba: Vec<u8>,
}

impl RasterFrame {
    /// Converts straight RGBA8 into BGRA8 (native GPUI `image::RgbaImage` / `RenderImage` format).
    pub fn into_bgra8(mut self) -> Vec<u8> {
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        self.rgba
    }

    pub fn to_bgra8(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.rgba.len()];
        let (src_chunks, _) = self.rgba.as_chunks::<4>();
        let (dst_chunks, _) = out.as_chunks_mut::<4>();
        for (src, dst) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        out
    }

    /// Encodes the frame as PNG bytes using fast zlib compression + Sub filter.
    pub fn encode_png(&self) -> Result<Vec<u8>, PaintError> {
        let mut buf = Vec::with_capacity((self.width * self.height / 4) as usize);
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            &mut buf,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Sub,
        );
        image::ImageEncoder::write_image(
            encoder,
            &self.rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| PaintError::Png(e.to_string()))?;
        Ok(buf)
    }
}

/// Decodes PNG/JPEG/WebP/GIF/BMP bytes into a premultiplied [`DecodedImage`].
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, PaintError> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| PaintError::ImageDecode(e.to_string()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut raw = img.into_raw();
    // Premultiply alpha for tiny-skia PixmapRef blitting
    let (pixels, _) = raw.as_chunks_mut::<4>();
    for px in pixels {
        let a = u16::from(px[3]);
        if a < 255 {
            px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
            px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
            px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
        }
    }
    Ok(DecodedImage {
        width: w,
        height: h,
        rgba: Arc::from(raw.into_boxed_slice()),
    })
}

/// Rasterizes a document strip in device pixels, using its logical layout.
pub fn rasterize(
    display_list: &DisplayList,
    width: u32,
    height: u32,
    top: f32,
    scale: f32,
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) -> Result<RasterFrame, PaintError> {
    let w = width.clamp(1, 8192);
    let h = height.clamp(1, 8192);
    let mut pixmap = Pixmap::new(w, h).ok_or(PaintError::InvalidSize(w, h))?;
    pixmap.fill(to_skia_color(display_list.canvas_color));

    let viewport = Rect::new(0.0, 0.0, w as f32, h as f32);
    let mut clip_stack: Vec<Rect> = Vec::new();

    let at_device_scale = |r: Rect| {
        Rect::new(
            r.x * scale,
            r.y * scale - top,
            r.width * scale,
            r.height * scale,
        )
    };
    let scale_radii = |radii: [f32; 4]| radii.map(|radius| radius * scale);

    for item in &display_list.items {
        let active_clip = clip_stack.last().copied();
        match item {
            DisplayItem::PushClip { rect, .. } => {
                let r = at_device_scale(*rect);
                clip_stack.push(r);
            }
            DisplayItem::PopClip => {
                clip_stack.pop();
            }
            DisplayItem::BoxShadow {
                rect,
                shadow,
                radii,
                ..
            } => {
                let r = at_device_scale(*rect);
                let scaled_shadow = BoxShadow {
                    offset_x: shadow.offset_x * scale,
                    offset_y: shadow.offset_y * scale,
                    blur: shadow.blur * scale,
                    spread: shadow.spread * scale,
                    ..shadow.clone()
                };
                let shadow = &scaled_shadow;
                let expand = shadow.blur + shadow.spread.abs() + 2.0;
                let cull = Rect::new(
                    r.x + shadow.offset_x - expand,
                    r.y + shadow.offset_y - expand,
                    r.width + expand * 2.0,
                    r.height + expand * 2.0,
                );
                if !cull.intersects(viewport) {
                    continue;
                }
                draw_box_shadow(&mut pixmap, r, &scaled_shadow, scale_radii(*radii));
            }
            DisplayItem::SolidRect {
                rect, color, radii, ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) {
                    continue;
                }
                fill_rounded_rect(&mut pixmap, r, scale_radii(*radii), to_skia_color(*color));
            }
            DisplayItem::LinearGradient {
                rect,
                angle_deg,
                stops,
                radii,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) {
                    continue;
                }
                draw_linear_gradient(&mut pixmap, r, *angle_deg, stops, scale_radii(*radii));
            }
            DisplayItem::RadialGradient {
                rect, stops, radii, ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) {
                    continue;
                }
                draw_radial_gradient(&mut pixmap, r, stops, scale_radii(*radii));
            }
            DisplayItem::Border {
                rect,
                sides,
                fallback_color,
                radii,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) {
                    continue;
                }
                let side = |mut side: crate::engine::style::BorderSide| {
                    side.width *= scale;
                    side
                };
                let sides = crate::engine::style::Edges {
                    top: side(sides.top),
                    right: side(sides.right),
                    bottom: side(sides.bottom),
                    left: side(sides.left),
                };
                draw_borders(&mut pixmap, r, sides, *fallback_color, scale_radii(*radii));
            }
            DisplayItem::RichText { rect, text, .. } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_rich_text(&mut pixmap, r, active_clip, text, scale, fonts, glyphs);
            }
            DisplayItem::TextRun {
                rect,
                text,
                font_family,
                font_size,
                font_weight,
                font_style,
                line_height,
                letter_spacing,
                color,
                align,
                decoration,
                white_space,
                text_shadow,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                if let Some(sh) = text_shadow {
                    let sr = Rect::new(
                        r.x + sh.offset_x * scale,
                        r.y + sh.offset_y * scale,
                        r.width,
                        r.height,
                    );
                    draw_text_run_clipped(
                        &mut pixmap,
                        sr,
                        active_clip,
                        text,
                        font_family,
                        *font_size * scale,
                        *font_weight,
                        *font_style,
                        *line_height * scale,
                        *letter_spacing * scale,
                        sh.color,
                        *align,
                        TextDecoration::None,
                        *white_space,
                        fonts,
                        glyphs,
                    );
                }
                draw_text_run_clipped(
                    &mut pixmap,
                    r,
                    active_clip,
                    text,
                    font_family,
                    *font_size * scale,
                    *font_weight,
                    *font_style,
                    *line_height * scale,
                    *letter_spacing * scale,
                    *color,
                    *align,
                    *decoration,
                    *white_space,
                    fonts,
                    glyphs,
                );
            }
            DisplayItem::Image {
                rect,
                image,
                object_fit,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_image(&mut pixmap, r, active_clip, image, *object_fit);
            }
            DisplayItem::Svg { rect, xml, .. } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_svg(&mut pixmap, r, active_clip, xml);
            }
            DisplayItem::BackgroundImage {
                rect,
                image,
                position,
                size,
                repeat,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_bg_image(
                    &mut pixmap,
                    r,
                    active_clip,
                    image,
                    *position,
                    *size,
                    *repeat,
                    scale,
                );
            }
            DisplayItem::BackgroundSvg {
                rect,
                xml,
                position,
                size,
                repeat,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_bg_svg(
                    &mut pixmap,
                    r,
                    active_clip,
                    xml,
                    *position,
                    *size,
                    *repeat,
                    scale,
                );
            }
            DisplayItem::FormControl {
                rect,
                kind,
                value,
                placeholder,
                checked,
                focused,
                color,
                bg_color,
                border_color,
                font_size,
                font_weight,
                text_align,
                radii,
                ..
            } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) || active_clip.is_some_and(|c| !r.intersects(c)) {
                    continue;
                }
                draw_form_control(
                    &mut pixmap,
                    r,
                    active_clip,
                    *kind,
                    value,
                    placeholder,
                    *checked,
                    *focused,
                    *color,
                    *bg_color,
                    *border_color,
                    *font_size * scale,
                    *font_weight,
                    *text_align,
                    scale_radii(*radii),
                    fonts,
                    glyphs,
                );
            }
            DisplayItem::HighlightOverlay { rect, label, color } => {
                let r = at_device_scale(*rect);
                if !r.intersects(viewport) {
                    continue;
                }
                let fill = Color::rgba(color.r, color.g, color.b, 48);
                fill_rounded_rect(&mut pixmap, r, [2.0; 4], to_skia_color(fill));
                stroke_rounded_rect(&mut pixmap, r, [2.0; 4], to_skia_color(*color), 2.0);
                if !label.is_empty() {
                    let badge = Rect::new(
                        r.x,
                        (r.y - 18.0).max(2.0),
                        (label.len() as f32 * 7.5 + 10.0).max(32.0),
                        17.0,
                    );
                    fill_rounded_rect(&mut pixmap, badge, [3.0; 4], to_skia_color(*color));
                    draw_text_run(
                        &mut pixmap,
                        Rect::new(badge.x + 5.0, badge.y + 1.0, badge.width - 6.0, 15.0),
                        label,
                        "monospace",
                        11.0,
                        700,
                        FontStyle::Normal,
                        14.0,
                        Color::WHITE,
                        crate::engine::style::TextAlign::Start,
                        TextDecoration::None,
                        WhiteSpace::NoWrap,
                        fonts,
                        glyphs,
                    );
                }
            }
        }
    }

    // When the canvas background is opaque (`a == 255`, 99.9% of web pages), every SrcOver
    // blend keeps `dst.a == 255`, so premultiplied RGBA8 is already identical to straight RGBA8.
    let mut rgba = pixmap.take();
    if display_list.canvas_color.a < 255 {
        let (pixels, _) = rgba.as_chunks_mut::<4>();
        for px in pixels {
            let a = px[3];
            if a > 0 && a < 255 {
                let a16 = u16::from(a);
                px[0] = ((u16::from(px[0]) * 255) / a16).min(255) as u8;
                px[1] = ((u16::from(px[1]) * 255) / a16).min(255) as u8;
                px[2] = ((u16::from(px[2]) * 255) / a16).min(255) as u8;
            }
        }
    }

    Ok(RasterFrame {
        width: w,
        height: h,
        rgba,
    })
}

#[inline]
fn to_skia_color(c: Color) -> SkiaColor {
    SkiaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

fn rounded_rect_path(r: Rect, radii: [f32; 4]) -> Option<Path> {
    if r.width <= 0.0 || r.height <= 0.0 {
        return None;
    }
    let max_r = (r.width * 0.5).min(r.height * 0.5);
    let [tl, tr, br, bl] = [
        radii[0].clamp(0.0, max_r),
        radii[1].clamp(0.0, max_r),
        radii[2].clamp(0.0, max_r),
        radii[3].clamp(0.0, max_r),
    ];
    if tl <= 0.1 && tr <= 0.1 && br <= 0.1 && bl <= 0.1 {
        let sr = SkiaRect::from_xywh(r.x, r.y, r.width, r.height)?;
        return Some(PathBuilder::from_rect(sr));
    }
    const K: f32 = 0.552_284_8;
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.width;
    let y1 = r.y + r.height;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + tl, y0);
    pb.line_to(x1 - tr, y0);
    if tr > 0.0 {
        pb.cubic_to(
            x1 - tr * (1.0 - K),
            y0,
            x1,
            y0 + tr * (1.0 - K),
            x1,
            y0 + tr,
        );
    }
    pb.line_to(x1, y1 - br);
    if br > 0.0 {
        pb.cubic_to(
            x1,
            y1 - br * (1.0 - K),
            x1 - br * (1.0 - K),
            y1,
            x1 - br,
            y1,
        );
    }
    pb.line_to(x0 + bl, y1);
    if bl > 0.0 {
        pb.cubic_to(
            x0 + bl * (1.0 - K),
            y1,
            x0,
            y1 - bl * (1.0 - K),
            x0,
            y1 - bl,
        );
    }
    pb.line_to(x0, y0 + tl);
    if tl > 0.0 {
        pb.cubic_to(
            x0,
            y0 + tl * (1.0 - K),
            x0 + tl * (1.0 - K),
            y0,
            x0 + tl,
            y0,
        );
    }
    pb.close();
    pb.finish()
}

fn fill_rounded_rect(pixmap: &mut Pixmap, r: Rect, radii: [f32; 4], color: SkiaColor) {
    if r.width <= 0.0 || r.height <= 0.0 {
        return;
    }
    // Fast SIMD axis-aligned rect fill (avoids PathBuilder & edge tessellation overhead).
    if radii[0] <= 0.1 && radii[1] <= 0.1 && radii[2] <= 0.1 && radii[3] <= 0.1 {
        if let Some(sr) = SkiaRect::from_xywh(r.x, r.y, r.width, r.height) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = false;
            pixmap.fill_rect(sr, &paint, Transform::identity(), None);
        }
        return;
    }
    let Some(path) = rounded_rect_path(r, radii) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn stroke_rounded_rect(
    pixmap: &mut Pixmap,
    r: Rect,
    radii: [f32; 4],
    color: SkiaColor,
    width: f32,
) {
    let inset = width * 0.5;
    let inner = Rect::new(
        r.x + inset,
        r.y + inset,
        (r.width - width).max(0.0),
        (r.height - width).max(0.0),
    );
    let Some(path) = rounded_rect_path(inner, radii) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Default::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_box_shadow(
    pixmap: &mut Pixmap,
    r: Rect,
    shadow: &crate::engine::style::BoxShadow,
    radii: [f32; 4],
) {
    let base_alpha = f32::from(shadow.color.a);
    let max_grow = shadow.spread + shadow.blur * 0.55;
    // Fast perimeter-band shadow for large elements: avoids overdrawing the hidden card interior.
    if shadow.blur > 0.5 && r.width > max_grow * 3.0 && r.height > max_grow * 3.0 {
        for &(t, weight) in &[(0.45f32, 0.58f32), (1.0f32, 0.28f32)] {
            let grow = shadow.spread + shadow.blur * t * 0.55;
            let alpha = (base_alpha * weight).clamp(1.0, 255.0) as u8;
            let sr = Rect::new(
                r.x + shadow.offset_x - grow,
                r.y + shadow.offset_y - grow,
                (r.width + grow * 2.0).max(0.0),
                (r.height + grow * 2.0).max(0.0),
            );
            let stroke_w = (grow + shadow.offset_y.abs().max(shadow.offset_x.abs()) + 2.0)
                .clamp(2.0, r.height.min(r.width) * 0.5);
            let c = SkiaColor::from_rgba8(shadow.color.r, shadow.color.g, shadow.color.b, alpha);
            stroke_rounded_rect(pixmap, sr, radii, c, stroke_w);
        }
        return;
    }
    let layers = if shadow.blur > 0.5 { 2usize } else { 1 };
    for i in 0..layers {
        let t = if layers == 1 {
            0.0
        } else {
            (i as f32 + 1.0) / (layers as f32)
        };
        let grow = shadow.spread + shadow.blur * t * 0.55;
        let alpha = (base_alpha / (layers as f32 + 0.3) * (1.1 - t * 0.55)).clamp(1.0, 255.0) as u8;
        let sr = Rect::new(
            r.x + shadow.offset_x - grow,
            r.y + shadow.offset_y - grow,
            (r.width + grow * 2.0).max(0.0),
            (r.height + grow * 2.0).max(0.0),
        );
        let c = SkiaColor::from_rgba8(shadow.color.r, shadow.color.g, shadow.color.b, alpha);
        fill_rounded_rect(pixmap, sr, radii, c);
    }
}

fn draw_linear_gradient(
    pixmap: &mut Pixmap,
    r: Rect,
    angle_deg: f32,
    stops: &[crate::engine::style::GradientStop],
    radii: [f32; 4],
) {
    let Some(path) = rounded_rect_path(r, radii) else {
        return;
    };
    let rad = (angle_deg - 90.0).to_radians();
    let dx = rad.cos();
    let dy = rad.sin();
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let half_len = (r.width.abs() * dx.abs() + r.height.abs() * dy.abs()) * 0.5;
    let start = Point::from_xy(cx - dx * half_len, cy - dy * half_len);
    let end = Point::from_xy(cx + dx * half_len, cy + dy * half_len);

    let n = stops.len().max(2);
    let skia_stops: Vec<SkiaStop> = stops
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let pos = s
                .position
                .unwrap_or_else(|| i as f32 / (n - 1).max(1) as f32);
            SkiaStop::new(pos, to_skia_color(s.color))
        })
        .collect();

    if let Some(shader) = SkiaLinear::new(
        start,
        end,
        skia_stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        };
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_radial_gradient(
    pixmap: &mut Pixmap,
    r: Rect,
    stops: &[crate::engine::style::GradientStop],
    radii: [f32; 4],
) {
    let Some(path) = rounded_rect_path(r, radii) else {
        return;
    };
    let center = Point::from_xy(r.x + r.width * 0.5, r.y + r.height * 0.5);
    let radius = (r.width * 0.5).max(r.height * 0.5).max(1.0);
    let n = stops.len().max(2);
    let skia_stops: Vec<SkiaStop> = stops
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let pos = s
                .position
                .unwrap_or_else(|| i as f32 / (n - 1).max(1) as f32);
            SkiaStop::new(pos, to_skia_color(s.color))
        })
        .collect();
    if let Some(shader) = SkiaRadial::new(
        center,
        0.0,
        center,
        radius,
        skia_stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        };
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_borders(
    pixmap: &mut Pixmap,
    r: Rect,
    sides: crate::engine::style::Edges<crate::engine::style::BorderSide>,
    fallback: Color,
    radii: [f32; 4],
) {
    // Fast uniform border path (handles rounded borders crisply!)
    let uniform = (sides.top.width - sides.right.width).abs() < 0.01
        && (sides.top.width - sides.bottom.width).abs() < 0.01
        && (sides.top.width - sides.left.width).abs() < 0.01
        && sides.top.color == sides.right.color
        && sides.top.color == sides.bottom.color
        && sides.top.color == sides.left.color;
    if uniform && sides.top.width > 0.0 {
        let c = sides.top.color.unwrap_or(fallback);
        stroke_rounded_rect(pixmap, r, radii, to_skia_color(c), sides.top.width);
        return;
    }
    if sides.top.width > 0.0 {
        fill_rounded_rect(
            pixmap,
            Rect::new(r.x, r.y, r.width, sides.top.width),
            [0.0; 4],
            to_skia_color(sides.top.color.unwrap_or(fallback)),
        );
    }
    if sides.bottom.width > 0.0 {
        fill_rounded_rect(
            pixmap,
            Rect::new(
                r.x,
                r.y + r.height - sides.bottom.width,
                r.width,
                sides.bottom.width,
            ),
            [0.0; 4],
            to_skia_color(sides.bottom.color.unwrap_or(fallback)),
        );
    }
    if sides.left.width > 0.0 {
        fill_rounded_rect(
            pixmap,
            Rect::new(r.x, r.y, sides.left.width, r.height),
            [0.0; 4],
            to_skia_color(sides.left.color.unwrap_or(fallback)),
        );
    }
    if sides.right.width > 0.0 {
        fill_rounded_rect(
            pixmap,
            Rect::new(
                r.x + r.width - sides.right.width,
                r.y,
                sides.right.width,
                r.height,
            ),
            [0.0; 4],
            to_skia_color(sides.right.color.unwrap_or(fallback)),
        );
    }
}

/// Precomputed Skia-style gamma/contrast LUTs for crisp text compositing (fits in L1 cache).
struct TextGammaLuts {
    /// sRGB `[0..=255]` -> linear `u16` `[0..=4095]` (`γ = 1.8`, for light text on dark backgrounds).
    srgb_to_lin: [u16; 256],
    /// linear `[0..=4095]` -> sRGB `u8` `[0..=255]`.
    lin_to_srgb: [u8; 4096],
    /// Slight FreeType/Skia stem darkening curve for dark text on light backgrounds.
    dark_cov: [u8; 256],
}

static TEXT_GAMMA: LazyLock<TextGammaLuts> = LazyLock::new(|| {
    let mut srgb_to_lin = [0u16; 256];
    for (i, slot) in srgb_to_lin.iter_mut().enumerate() {
        let v = (i as f32) / 255.0;
        *slot = (v.powf(1.8) * 4095.0).round().clamp(0.0, 4095.0) as u16;
    }
    let mut lin_to_srgb = [0u8; 4096];
    for (i, slot) in lin_to_srgb.iter_mut().enumerate() {
        let v = (i as f32) / 4095.0;
        *slot = (v.powf(1.0 / 1.8) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    let mut dark_cov = [0u8; 256];
    for (i, slot) in dark_cov.iter_mut().enumerate() {
        let v = (i as f32) / 255.0;
        *slot = (v.powf(0.84) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    TextGammaLuts {
        srgb_to_lin,
        lin_to_srgb,
        dark_cov,
    }
});

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_into_pixmap(
    pixmap: &mut Pixmap,
    r: Rect,
    text: &str,
    font_family: &str,
    font_size: f32,
    font_weight: u16,
    font_style: FontStyle,
    line_height: f32,
    color: Color,
    align: crate::engine::style::TextAlign,
    decoration: TextDecoration,
    white_space: WhiteSpace,
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) {
    draw_text_run_clipped(
        pixmap,
        r,
        None,
        text,
        font_family,
        font_size,
        font_weight,
        font_style,
        line_height,
        0.0,
        color,
        align,
        decoration,
        white_space,
        fonts,
        glyphs,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_text_run(
    pixmap: &mut Pixmap,
    r: Rect,
    text: &str,
    font_family: &str,
    font_size: f32,
    font_weight: u16,
    font_style: FontStyle,
    line_height: f32,
    color: Color,
    align: crate::engine::style::TextAlign,
    decoration: TextDecoration,
    white_space: WhiteSpace,
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) {
    draw_text_run_clipped(
        pixmap,
        r,
        None,
        text,
        font_family,
        font_size,
        font_weight,
        font_style,
        line_height,
        0.0,
        color,
        align,
        decoration,
        white_space,
        fonts,
        glyphs,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_text_run_clipped(
    pixmap: &mut Pixmap,
    r: Rect,
    clip: Option<Rect>,
    text: &str,
    font_family: &str,
    font_size: f32,
    font_weight: u16,
    font_style: FontStyle,
    line_height: f32,
    letter_spacing: f32,
    color: Color,
    align: crate::engine::style::TextAlign,
    decoration: TextDecoration,
    white_space: WhiteSpace,
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) {
    if text.is_empty() || color.is_transparent() {
        return;
    }
    let fs = font_size.max(1.0);
    let lh = if line_height < 0.0 {
        fonts.normal_line_height(font_family, fs)
    } else {
        line_height.max(fs * 1.05)
    };
    // Always pass the container width to cosmic-text so `Align::Center`/`Right` aligns within
    // `r.width` even when `Wrap::None` disables line wrapping (e.g. centered buttons).
    let bound_w = Some(r.width.max(1.0));

    // Shaped-run cache: skips HarfBuzz shaping & Buffer allocation on repeated frames/scrolls.
    let mut hasher = FxHasher::default();
    text.hash(&mut hasher);
    font_family.hash(&mut hasher);
    fs.to_bits().hash(&mut hasher);
    lh.to_bits().hash(&mut hasher);
    font_weight.hash(&mut hasher);
    font_style.hash(&mut hasher);
    letter_spacing.to_bits().hash(&mut hasher);
    align.hash(&mut hasher);
    white_space.hash(&mut hasher);
    bound_w.map(|w| (w * 2.0).round() as i32).hash(&mut hasher);
    let shape_key = hasher.finish();

    let (font_system, family) = fonts.font_system_and_family(font_family);
    let shaped = if let Some(cached) = glyphs.get_shaped(shape_key) {
        cached.clone()
    } else {
        let metrics = Metrics::new(fs, lh);
        let mut buffer = Buffer::new(font_system, metrics);
        buffer.set_hinting(Hinting::Disabled);
        let wrap = match white_space {
            WhiteSpace::NoWrap | WhiteSpace::Pre => Wrap::None,
            _ => Wrap::WordOrGlyph,
        };
        buffer.set_wrap(wrap);
        buffer.set_size(bound_w, None);
        let attrs = build_attrs(family, fs, font_weight, font_style, letter_spacing);
        let cosmic_align = match align.inline() {
            crate::engine::style::TextAlign::Center => Some(cosmic_text::Align::Center),
            crate::engine::style::TextAlign::Right => Some(cosmic_text::Align::Right),
            crate::engine::style::TextAlign::Justify => Some(cosmic_text::Align::Justified),
            _ => None,
        };
        buffer.set_text(text, &attrs, Shaping::Advanced, cosmic_align);
        buffer.shape_until_scroll(font_system, false);

        let mut pos_glyphs = Vec::new();
        let mut line_spans = Vec::new();
        for run in buffer.layout_runs() {
            if run.line_w > 0.0 {
                let start_x = run.glyphs.first().map(|g| g.x).unwrap_or(0.0);
                line_spans.push((start_x, run.line_y, run.line_w));
            }
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, run.line_y), 1.0);
                pos_glyphs.push(PositionedGlyph {
                    x: physical.x as f32,
                    y: physical.y as f32,
                    cache_key: physical.cache_key,
                });
            }
        }
        let built = ShapedRun {
            glyphs: pos_glyphs,
            line_spans,
        };
        glyphs.insert_shaped(shape_key, built.clone());
        built
    };

    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let (cx0, cy0, cx1, cy1) = match clip {
        Some(c) => (
            (c.x.floor() as i32).max(0),
            (c.y.floor() as i32).max(0),
            (c.right().ceil() as i32).min(pw),
            (c.bottom().ceil() as i32).min(ph),
        ),
        None => (0, 0, pw, ph),
    };
    let pixels = pixmap.data_mut();
    let luts = &*TEXT_GAMMA;
    let fg_luma =
        (u32::from(color.r) * 77 + u32::from(color.g) * 150 + u32::from(color.b) * 29) >> 8;
    let mut underline_spans: Vec<(f32, f32, f32, f32)> = Vec::new();
    let dec_thickness = (fs / 14.0).clamp(1.0, 2.2);

    if decoration != TextDecoration::None {
        for &(start_x_rel, line_y, line_w) in &shaped.line_spans {
            let uy = match decoration {
                TextDecoration::Underline => r.y + line_y + (fs * 0.12).clamp(1.5, 3.0),
                TextDecoration::LineThrough => r.y + line_y - fs * 0.3,
                TextDecoration::Overline => r.y + line_y - fs * 0.85,
                TextDecoration::None => 0.0,
            };
            underline_spans.push((r.x + start_x_rel, uy, line_w, dec_thickness));
        }
    }

    let base_x = r.x.round() as i32;
    let base_y = r.y.round() as i32;
    for pg in &shaped.glyphs {
        let Some(img) = glyphs.get_or_rasterize(font_system, pg.cache_key) else {
            continue;
        };
        blit_glyph(
            pixels,
            pw,
            (cx0, cy0, cx1, cy1),
            img,
            base_x + pg.x as i32,
            base_y + pg.y as i32,
            color,
            fg_luma,
            luts,
        );
    }

    for (ux, uy, uw, uh) in underline_spans {
        fill_rounded_rect(
            pixmap,
            Rect::new(ux, uy, uw, uh),
            [0.0; 4],
            to_skia_color(color),
        );
    }
}

/// Blends one rasterized glyph whose origin is `(x, y)` into `pixels`, inside the clip.
#[allow(clippy::too_many_arguments)]
fn blit_glyph(
    pixels: &mut [u8],
    pw: i32,
    (cx0, cy0, cx1, cy1): (i32, i32, i32, i32),
    img: &crate::engine::paint::glyph_cache::CachedGlyph,
    x: i32,
    y: i32,
    color: Color,
    fg_luma: u32,
    luts: &TextGammaLuts,
) {
    let gx0 = x + img.left;
    let gy0 = y - img.top;
    let gw = img.width as i32;
    let gh = img.height as i32;

    for row in 0..gh {
        let py = gy0 + row;
        if py < cy0 || py >= cy1 {
            continue;
        }
        for col in 0..gw {
            let px = gx0 + col;
            if px < cx0 || px >= cx1 {
                continue;
            }
            let dst_idx = ((py * pw + px) * 4) as usize;
            match img.content {
                GlyphContent::Color => {
                    let sidx = ((row * gw + col) * 4) as usize;
                    let sa = img.data[sidx + 3];
                    if sa == 0 {
                        continue;
                    }
                    blend_over_premul(
                        &mut pixels[dst_idx..dst_idx + 4],
                        img.data[sidx],
                        img.data[sidx + 1],
                        img.data[sidx + 2],
                        sa,
                    );
                }
                GlyphContent::SubpixelMask => {
                    let sidx = ((row * gw + col) * 4) as usize;
                    let cr = img.data[sidx];
                    let cg = img.data[sidx + 1];
                    let cb = img.data[sidx + 2];
                    if (cr | cg | cb) == 0 {
                        continue;
                    }
                    let dst = &mut pixels[dst_idx..dst_idx + 4];
                    if dst[3] == 255 {
                        let ar = if color.a == 255 {
                            cr
                        } else {
                            ((u16::from(cr) * u16::from(color.a) + 127) / 255) as u8
                        };
                        let ag = if color.a == 255 {
                            cg
                        } else {
                            ((u16::from(cg) * u16::from(color.a) + 127) / 255) as u8
                        };
                        let ab = if color.a == 255 {
                            cb
                        } else {
                            ((u16::from(cb) * u16::from(color.a) + 127) / 255) as u8
                        };
                        blend_subpixel_opaque(dst, color, fg_luma, ar, ag, ab, luts);
                    } else {
                        let avg = ((u16::from(cr) + u16::from(cg) + u16::from(cb) + 1) / 3) as u8;
                        let alpha = ((u16::from(avg) * u16::from(color.a) + 127) / 255) as u8;
                        blend_over_premul(dst, color.r, color.g, color.b, alpha);
                    }
                }
                GlyphContent::Mask => {
                    let cov = img.data[(row * gw + col) as usize];
                    if cov == 0 {
                        continue;
                    }
                    let dst = &mut pixels[dst_idx..dst_idx + 4];
                    let alpha = ((u16::from(cov) * u16::from(color.a) + 127) / 255) as u8;
                    if dst[3] == 255 {
                        blend_subpixel_opaque(dst, color, fg_luma, alpha, alpha, alpha, luts);
                    } else {
                        blend_over_premul(dst, color.r, color.g, color.b, alpha);
                    }
                }
            }
        }
    }
}

/// Paints a paragraph of styled spans laid out in `r`.
fn draw_rich_text(
    pixmap: &mut Pixmap,
    r: Rect,
    clip: Option<Rect>,
    text: &crate::engine::layout::RichText,
    scale: f32,
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) {
    if text.empty_line {
        return;
    }
    let shaped = fonts.rich_layout(text, Some((r.width / scale).max(1.0)));
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let bounds = match clip {
        Some(c) => (
            (c.x.floor() as i32).max(0),
            (c.y.floor() as i32).max(0),
            (c.right().ceil() as i32).min(pw),
            (c.bottom().ceil() as i32).min(ph),
        ),
        None => (0, 0, pw, ph),
    };
    let luts = &*TEXT_GAMMA;
    let base_x = r.x.round() as i32;
    let base_y = r.y.round() as i32;
    let mut lines: Vec<(Rect, Color)> = Vec::new();
    // Inline boxes first: background and border behind each line piece.
    if !text.decos.is_empty() {
        for (run, line) in shaped.buffer.layout_runs().zip(&shaped.lines) {
            for (index, deco) in text.decos.iter().enumerate() {
                let mut range: Option<(f32, f32)> = None;
                for glyph in run.glyphs {
                    if text
                        .spans
                        .get(glyph.metadata)
                        .is_some_and(|s| s.decos.contains(&(index as u16)))
                    {
                        let (a, b) = (glyph.x * scale, (glyph.x + glyph.w) * scale);
                        range = Some(range.map_or((a, b), |(x0, x1)| (x0.min(a), x1.max(b))));
                    }
                }
                let Some((x0, x1)) = range else { continue };
                let [top, right, bottom, left] =
                    deco.border.map(|(width, color)| (width * scale, color));
                let fs = deco.font_size * scale;
                let y0 =
                    r.y + line.baseline * scale - fs * 0.905 - deco.padding_top * scale - top.0;
                let y1 = r.y
                    + line.baseline * scale
                    + fs * 0.212
                    + deco.padding_bottom * scale
                    + bottom.0;
                let outer = Rect::new(r.x + x0, y0, x1 - x0, y1 - y0);
                let clipped = |rect: Rect| match clip {
                    Some(c) => {
                        let (a0, b0) = (rect.x.max(c.x), rect.y.max(c.y));
                        let (a1, b1) = (rect.right().min(c.right()), rect.bottom().min(c.bottom()));
                        (a1 > a0 && b1 > b0).then(|| Rect::new(a0, b0, a1 - a0, b1 - b0))
                    }
                    None => Some(rect),
                };
                if !deco.background.is_transparent()
                    && let Some(rect) = clipped(outer)
                {
                    let radius = if clip.is_some() {
                        0.0
                    } else {
                        deco.radius * scale
                    };
                    fill_rounded_rect(pixmap, rect, [radius; 4], to_skia_color(deco.background));
                }
                let sides = [
                    (Rect::new(outer.x, outer.y, outer.width, top.0), top.1),
                    (
                        Rect::new(outer.right() - right.0, outer.y, right.0, outer.height),
                        right.1,
                    ),
                    (
                        Rect::new(outer.x, outer.bottom() - bottom.0, outer.width, bottom.0),
                        bottom.1,
                    ),
                    (Rect::new(outer.x, outer.y, left.0, outer.height), left.1),
                ];
                for (rect, color) in sides {
                    if rect.width > 0.0
                        && rect.height > 0.0
                        && let Some(rect) = clipped(rect)
                    {
                        fill_rounded_rect(pixmap, rect, [0.0; 4], to_skia_color(color));
                    }
                }
            }
        }
    }
    {
        let pixels = pixmap.data_mut();
        let font_system = fonts.font_system_mut();
        for (run, line) in shaped.buffer.layout_runs().zip(&shaped.lines) {
            if (r.y + line.top * scale) as i32 > bounds.3
                || ((r.y + line.top * scale + line.height * scale) as i32) < bounds.1
            {
                continue;
            }
            for glyph in run.glyphs {
                let Some(span) = text.spans.get(glyph.metadata) else {
                    continue;
                };
                if span.color.is_transparent() || span.spacer > 0.0 || span.image.is_some() {
                    continue;
                }
                let physical = glyph.physical((0.0, line.baseline * scale), scale);
                let Some(img) = glyphs.get_or_rasterize(font_system, physical.cache_key) else {
                    continue;
                };
                let c = span.color;
                let fg_luma =
                    (u32::from(c.r) * 77 + u32::from(c.g) * 150 + u32::from(c.b) * 29) >> 8;
                blit_glyph(
                    pixels,
                    pw,
                    bounds,
                    img,
                    base_x + physical.x,
                    base_y + physical.y,
                    c,
                    fg_luma,
                    luts,
                );
            }
            // Decorations: one line per span piece on this line.
            let mut i = 0;
            while i < run.glyphs.len() {
                let meta = run.glyphs[i].metadata;
                let x0 = run.glyphs[i].x;
                let mut x1 = x0 + run.glyphs[i].w;
                let mut j = i + 1;
                while j < run.glyphs.len() && run.glyphs[j].metadata == meta {
                    x1 = x1.max(run.glyphs[j].x + run.glyphs[j].w);
                    j += 1;
                }
                if let Some(span) = text.spans.get(meta)
                    && span.decoration != TextDecoration::None
                    && span.spacer == 0.0
                    && span.image.is_none()
                {
                    let fs = span.size;
                    let thickness = (fs / 14.0).clamp(1.0, 2.2);
                    let y = r.y
                        + line.baseline * scale
                        + scale
                            * match span.decoration {
                                TextDecoration::Underline => (fs * 0.12).clamp(1.5, 3.0),
                                TextDecoration::LineThrough => -fs * 0.3,
                                TextDecoration::Overline => -fs * 0.85,
                                TextDecoration::None => 0.0,
                            };
                    lines.push((
                        Rect::new(r.x + x0 * scale, y, (x1 - x0) * scale, thickness * scale),
                        span.color,
                    ));
                }
                i = j;
            }
        }
    }
    for (rect, color) in lines {
        let rect = match clip {
            Some(c) => {
                let (x0, y0) = (rect.x.max(c.x), rect.y.max(c.y));
                let (x1, y1) = (rect.right().min(c.right()), rect.bottom().min(c.bottom()));
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                Rect::new(x0, y0, x1 - x0, y1 - y0)
            }
            None => rect,
        };
        fill_rounded_rect(pixmap, rect, [0.0; 4], to_skia_color(color));
    }
}

/// Gamma- and contrast-aware RGB subpixel LCD blend onto an opaque destination pixel.
#[inline]
fn blend_subpixel_opaque(
    dst: &mut [u8],
    fg: Color,
    fg_luma: u32,
    cov_r: u8,
    cov_g: u8,
    cov_b: u8,
    luts: &TextGammaLuts,
) {
    let bg_luma = (u32::from(dst[0]) * 77 + u32::from(dst[1]) * 150 + u32::from(dst[2]) * 29) >> 8;
    if fg_luma > bg_luma {
        // Light text on dark background: blend in linear light (γ = 1.8) so thin strokes stay bright.
        dst[0] = blend_chan_linear(dst[0], fg.r, cov_r, luts);
        dst[1] = blend_chan_linear(dst[1], fg.g, cov_g, luts);
        dst[2] = blend_chan_linear(dst[2], fg.b, cov_b, luts);
    } else {
        // Dark text on light background: apply FreeType/Skia stem-darkening curve in sRGB.
        dst[0] = blend_chan_srgb(dst[0], fg.r, luts.dark_cov[cov_r as usize]);
        dst[1] = blend_chan_srgb(dst[1], fg.g, luts.dark_cov[cov_g as usize]);
        dst[2] = blend_chan_srgb(dst[2], fg.b, luts.dark_cov[cov_b as usize]);
    }
}

#[inline]
fn blend_chan_linear(bg: u8, fg: u8, cov: u8, luts: &TextGammaLuts) -> u8 {
    if cov == 0 {
        return bg;
    }
    if cov == 255 {
        return fg;
    }
    let c = u32::from(cov);
    let fl = u32::from(luts.srgb_to_lin[fg as usize]);
    let bl = u32::from(luts.srgb_to_lin[bg as usize]);
    let out = (fl * c + bl * (255 - c) + 127) / 255;
    luts.lin_to_srgb[out.min(4095) as usize]
}

#[inline]
fn blend_chan_srgb(bg: u8, fg: u8, cov: u8) -> u8 {
    if cov == 0 {
        return bg;
    }
    if cov == 255 {
        return fg;
    }
    let c = u16::from(cov);
    ((u16::from(fg) * c + u16::from(bg) * (255 - c) + 127) / 255) as u8
}

#[inline]
fn blend_over_premul(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 255 {
        dst[0] = sr;
        dst[1] = sg;
        dst[2] = sb;
        dst[3] = 255;
        return;
    }
    let sa16 = u16::from(sa);
    let inv = 255 - sa16;
    let sr_p = (u16::from(sr) * sa16 + 127) / 255;
    let sg_p = (u16::from(sg) * sa16 + 127) / 255;
    let sb_p = (u16::from(sb) * sa16 + 127) / 255;
    dst[0] = (sr_p + (u16::from(dst[0]) * inv + 127) / 255).min(255) as u8;
    dst[1] = (sg_p + (u16::from(dst[1]) * inv + 127) / 255).min(255) as u8;
    dst[2] = (sb_p + (u16::from(dst[2]) * inv + 127) / 255).min(255) as u8;
    dst[3] = (sa16 + (u16::from(dst[3]) * inv + 127) / 255).min(255) as u8;
}

#[inline]
fn intersect_clip(r: Rect, clip: Option<Rect>) -> Rect {
    match clip {
        Some(c) => {
            let x0 = r.x.max(c.x);
            let y0 = r.y.max(c.y);
            let x1 = r.right().min(c.right());
            let y1 = r.bottom().min(c.bottom());
            Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
        }
        None => r,
    }
}

#[inline]
fn resolve_bg_dim(d: Dimension, container: f32) -> Option<f32> {
    match d {
        Dimension::Length(Length::Px(px)) => Some(px),
        Dimension::Length(Length::Percent(pct)) => Some(container * pct / 100.0),
        Dimension::Length(l) => Some(l.resolve(container, 16.0, 16.0, container, container)),
        Dimension::Auto | Dimension::MinContent | Dimension::MaxContent | Dimension::FitContent => {
            None
        }
    }
}

fn resolve_bg_box(
    r: Rect,
    iw: f32,
    ih: f32,
    position: [Dimension; 2],
    size: BackgroundSize,
) -> (f32, f32, f32, f32) {
    let (dw, dh) = match size {
        BackgroundSize::Auto => (iw, ih),
        BackgroundSize::Cover => {
            let s = (r.width / iw).max(r.height / ih);
            (iw * s, ih * s)
        }
        BackgroundSize::Contain => {
            let s = (r.width / iw).min(r.height / ih);
            (iw * s, ih * s)
        }
        BackgroundSize::Explicit(wd, hd) => {
            match (resolve_bg_dim(wd, r.width), resolve_bg_dim(hd, r.height)) {
                (Some(w), Some(h)) => (w.max(0.1), h.max(0.1)),
                (Some(w), None) => (w.max(0.1), (w * ih / iw).max(0.1)),
                (None, Some(h)) => ((h * iw / ih).max(0.1), h.max(0.1)),
                (None, None) => (iw, ih),
            }
        }
    };
    let tx = match position[0] {
        Dimension::Length(Length::Px(px)) => r.x + px,
        Dimension::Length(Length::Percent(pct)) => r.x + (r.width - dw) * (pct / 100.0),
        Dimension::Length(l) => r.x + l.resolve(r.width - dw, 16.0, 16.0, r.width, r.height),
        _ => r.x,
    };
    let ty = match position[1] {
        Dimension::Length(Length::Px(py)) => r.y + py,
        Dimension::Length(Length::Percent(pct)) => r.y + (r.height - dh) * (pct / 100.0),
        Dimension::Length(l) => r.y + l.resolve(r.height - dh, 16.0, 16.0, r.width, r.height),
        _ => r.y,
    };
    (dw, dh, tx, ty)
}

fn draw_image(
    pixmap: &mut Pixmap,
    r: Rect,
    active_clip: Option<Rect>,
    image: &DecodedImage,
    object_fit: ObjectFit,
) {
    if image.width == 0 || image.height == 0 || r.width <= 0.0 || r.height <= 0.0 {
        return;
    }
    let Some(src) = PixmapRef::from_bytes(&image.rgba, image.width, image.height) else {
        return;
    };
    let iw = image.width as f32;
    let ih = image.height as f32;
    let (sx, sy, tx, ty) = match object_fit {
        ObjectFit::Contain => {
            let scale = (r.width / iw).min(r.height / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            (
                scale,
                scale,
                r.x + (r.width - dw) * 0.5,
                r.y + (r.height - dh) * 0.5,
            )
        }
        ObjectFit::Cover => {
            let scale = (r.width / iw).max(r.height / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            (
                scale,
                scale,
                r.x + (r.width - dw) * 0.5,
                r.y + (r.height - dh) * 0.5,
            )
        }
        ObjectFit::None => (1.0, 1.0, r.x, r.y),
        ObjectFit::ScaleDown => {
            let scale = (r.width / iw).min(r.height / ih).min(1.0);
            (scale, scale, r.x, r.y)
        }
        ObjectFit::Fill => (r.width / iw, r.height / ih, r.x, r.y),
    };
    let clip = intersect_clip(r, active_clip);
    if clip.is_empty() {
        return;
    }
    let dw = iw * sx;
    let dh = ih * sy;
    let fits_inside = tx >= clip.x - 0.5
        && ty >= clip.y - 0.5
        && tx + dw <= clip.right() + 0.5
        && ty + dh <= clip.bottom() + 0.5;
    let paint = PixmapPaint::default();
    if fits_inside {
        let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx, ty);
        pixmap.draw_pixmap(0, 0, src, &paint, transform, None);
        return;
    }
    let x0 = clip.x.floor().max(0.0) as u32;
    let y0 = clip.y.floor().max(0.0) as u32;
    let x1 = clip.right().ceil().min(pixmap.width() as f32) as u32;
    let y1 = clip.bottom().ceil().min(pixmap.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let Some(mut sub) = Pixmap::new(x1 - x0, y1 - y0) else {
        return;
    };
    let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx - x0 as f32, ty - y0 as f32);
    sub.draw_pixmap(0, 0, src, &paint, transform, None);
    pixmap.draw_pixmap(
        x0 as i32,
        y0 as i32,
        sub.as_ref(),
        &paint,
        Transform::identity(),
        None,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "CSS background position, size, and repeat are independent properties"
)]
fn draw_bg_image(
    pixmap: &mut Pixmap,
    r: Rect,
    active_clip: Option<Rect>,
    image: &DecodedImage,
    position: [Dimension; 2],
    size: BackgroundSize,
    repeat: BackgroundRepeat,
    scale: f32,
) {
    if image.width == 0 || image.height == 0 || r.width <= 0.0 || r.height <= 0.0 {
        return;
    }
    let clip = intersect_clip(r, active_clip);
    if clip.is_empty() {
        return;
    }
    let Some(src) = PixmapRef::from_bytes(&image.rgba, image.width, image.height) else {
        return;
    };
    let iw = image.width as f32;
    let ih = image.height as f32;
    let (dw, dh, tx, ty) = resolve_bg_box(
        Rect::new(r.x / scale, r.y / scale, r.width / scale, r.height / scale),
        iw,
        ih,
        position,
        size,
    );
    let (dw, dh, tx, ty) = (dw * scale, dh * scale, tx * scale, ty * scale);
    let sx = dw / iw;
    let sy = dh / ih;
    let paint = PixmapPaint::default();

    let x0 = clip.x.floor().max(0.0) as u32;
    let y0 = clip.y.floor().max(0.0) as u32;
    let x1 = clip.right().ceil().min(pixmap.width() as f32) as u32;
    let y1 = clip.bottom().ceil().min(pixmap.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    if repeat == BackgroundRepeat::NoRepeat
        && tx >= clip.x - 0.5
        && ty >= clip.y - 0.5
        && tx + dw <= clip.right() + 0.5
        && ty + dh <= clip.bottom() + 0.5
    {
        let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx, ty);
        pixmap.draw_pixmap(0, 0, src, &paint, transform, None);
        return;
    }

    let Some(mut sub) = Pixmap::new(x1 - x0, y1 - y0) else {
        return;
    };
    let (xs, ys) = bg_tile_offsets(tx, ty, dw, dh, clip, repeat);
    for &ox in &xs {
        for &oy in &ys {
            let transform = Transform::from_row(sx, 0.0, 0.0, sy, ox - x0 as f32, oy - y0 as f32);
            sub.draw_pixmap(0, 0, src, &paint, transform, None);
        }
    }
    pixmap.draw_pixmap(
        x0 as i32,
        y0 as i32,
        sub.as_ref(),
        &paint,
        Transform::identity(),
        None,
    );
}

fn bg_tile_offsets(
    tx: f32,
    ty: f32,
    dw: f32,
    dh: f32,
    clip: Rect,
    repeat: BackgroundRepeat,
) -> (Vec<f32>, Vec<f32>) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    if matches!(repeat, BackgroundRepeat::Repeat | BackgroundRepeat::RepeatX) && dw >= 1.0 {
        let mut x = tx - ((tx - clip.x).max(0.0) / dw).ceil() * dw;
        while x < clip.right() && xs.len() < 64 {
            if x + dw > clip.x {
                xs.push(x);
            }
            x += dw;
        }
    } else {
        xs.push(tx);
    }
    if matches!(repeat, BackgroundRepeat::Repeat | BackgroundRepeat::RepeatY) && dh >= 1.0 {
        let mut y = ty - ((ty - clip.y).max(0.0) / dh).ceil() * dh;
        while y < clip.bottom() && ys.len() < 64 {
            if y + dh > clip.y {
                ys.push(y);
            }
            y += dh;
        }
    } else {
        ys.push(ty);
    }
    (xs, ys)
}

fn svg_options() -> usvg::Options<'static> {
    usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn draw_svg(pixmap: &mut Pixmap, r: Rect, active_clip: Option<Rect>, xml: &str) {
    let opt = svg_options();
    let Ok(tree) = usvg::Tree::from_str(xml, &opt) else {
        return;
    };
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 || r.width <= 0.0 || r.height <= 0.0 {
        return;
    }
    // Preserve aspect ratio (SVG default `preserveAspectRatio="xMidYMid meet"`)
    let scale = (r.width / size.width()).min(r.height / size.height());
    let tx = r.x + (r.width - size.width() * scale) * 0.5;
    let ty = r.y + (r.height - size.height() * scale) * 0.5;
    if let Some(clip) = active_clip {
        let c = intersect_clip(r, Some(clip));
        let x0 = c.x.floor().max(0.0) as u32;
        let y0 = c.y.floor().max(0.0) as u32;
        let x1 = c.right().ceil().min(pixmap.width() as f32) as u32;
        let y1 = c.bottom().ceil().min(pixmap.height() as f32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let Some(mut sub) = Pixmap::new(x1 - x0, y1 - y0) else {
            return;
        };
        let transform = Transform::from_row(scale, 0.0, 0.0, scale, tx - x0 as f32, ty - y0 as f32);
        resvg::render(&tree, transform, &mut sub.as_mut());
        pixmap.draw_pixmap(
            x0 as i32,
            y0 as i32,
            sub.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    } else {
        let transform = Transform::from_row(scale, 0.0, 0.0, scale, tx, ty);
        resvg::render(&tree, transform, &mut pixmap.as_mut());
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "CSS background position, size, and repeat are independent properties"
)]
fn draw_bg_svg(
    pixmap: &mut Pixmap,
    r: Rect,
    active_clip: Option<Rect>,
    xml: &str,
    position: [Dimension; 2],
    size: BackgroundSize,
    repeat: BackgroundRepeat,
    scale: f32,
) {
    let opt = svg_options();
    let Ok(tree) = usvg::Tree::from_str(xml, &opt) else {
        return;
    };
    let svg_size = tree.size();
    let iw = svg_size.width();
    let ih = svg_size.height();
    if iw <= 0.0 || ih <= 0.0 || r.width <= 0.0 || r.height <= 0.0 {
        return;
    }
    let clip = intersect_clip(r, active_clip);
    let x0 = clip.x.floor().max(0.0) as u32;
    let y0 = clip.y.floor().max(0.0) as u32;
    let x1 = clip.right().ceil().min(pixmap.width() as f32) as u32;
    let y1 = clip.bottom().ceil().min(pixmap.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (dw, dh, tx, ty) = resolve_bg_box(
        Rect::new(r.x / scale, r.y / scale, r.width / scale, r.height / scale),
        iw,
        ih,
        position,
        size,
    );
    let (dw, dh, tx, ty) = (dw * scale, dh * scale, tx * scale, ty * scale);
    let sx = dw / iw;
    let sy = dh / ih;
    let Some(mut sub) = Pixmap::new(x1 - x0, y1 - y0) else {
        return;
    };
    let (xs, ys) = bg_tile_offsets(tx, ty, dw, dh, clip, repeat);
    for &ox in &xs {
        for &oy in &ys {
            let transform = Transform::from_row(sx, 0.0, 0.0, sy, ox - x0 as f32, oy - y0 as f32);
            resvg::render(&tree, transform, &mut sub.as_mut());
        }
    }
    pixmap.draw_pixmap(
        x0 as i32,
        y0 as i32,
        sub.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_form_control(
    pixmap: &mut Pixmap,
    r: Rect,
    active_clip: Option<Rect>,
    kind: FormControlKind,
    value: &str,
    placeholder: &str,
    checked: bool,
    focused: bool,
    color: Color,
    bg_color: Color,
    border_color: Color,
    font_size: f32,
    font_weight: u16,
    text_align: TextAlign,
    radii: [f32; 4],
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) {
    match kind {
        FormControlKind::Checkbox | FormControlKind::Radio => {
            let cr = if kind == FormControlKind::Radio {
                [r.width * 0.5; 4]
            } else {
                [3.0; 4]
            };
            let fill = if checked {
                Color::rgb(79, 140, 255)
            } else if bg_color.is_transparent() {
                Color::WHITE
            } else {
                bg_color
            };
            fill_rounded_rect(pixmap, r, cr, to_skia_color(fill));
            stroke_rounded_rect(pixmap, r, cr, to_skia_color(border_color), 1.5);
            if checked {
                let inner = Rect::new(
                    r.x + r.width * 0.28,
                    r.y + r.height * 0.28,
                    r.width * 0.44,
                    r.height * 0.44,
                );
                fill_rounded_rect(pixmap, inner, cr, to_skia_color(Color::WHITE));
            }
        }
        FormControlKind::Button => {
            if focused {
                stroke_rounded_rect(pixmap, r, radii, to_skia_color(border_color), 2.0);
            }
            let label = if value.is_empty() { "Submit" } else { value };
            let text_rect = Rect::new(
                r.x + 6.0,
                r.y + ((r.height - font_size * 1.25) * 0.5).max(1.0),
                (r.width - 12.0).max(1.0),
                font_size * 1.4,
            );
            let clip = Some(intersect_clip(r, active_clip));
            draw_text_run_clipped(
                pixmap,
                text_rect,
                clip,
                label,
                "sans-serif",
                font_size,
                font_weight,
                FontStyle::Normal,
                font_size * 1.25,
                0.0,
                color,
                text_align,
                TextDecoration::None,
                WhiteSpace::NoWrap,
                fonts,
                glyphs,
            );
        }
        FormControlKind::TextInput
        | FormControlKind::PasswordInput
        | FormControlKind::TextArea
        | FormControlKind::Select => {
            if focused {
                stroke_rounded_rect(pixmap, r, radii, to_skia_color(border_color), 2.0);
            }
            let shown_text: String = if value.is_empty() {
                placeholder.to_owned()
            } else if kind == FormControlKind::PasswordInput {
                "•".repeat(value.chars().count())
            } else {
                value.to_owned()
            };
            let text_color = if value.is_empty() {
                Color::rgba(color.r, color.g, color.b, 128)
            } else {
                color
            };
            let pad_x = 8.0;
            let pad_y = if kind == FormControlKind::TextArea {
                ((r.height - font_size * 1.25) * 0.5).clamp(2.0, 6.0)
            } else {
                ((r.height - font_size * 1.25) * 0.5).max(2.0)
            };
            let text_rect = Rect::new(
                r.x + pad_x,
                r.y + pad_y,
                (r.width - pad_x * 2.0).max(1.0),
                (r.height - pad_y).max(font_size),
            );
            let clip = Some(intersect_clip(r, active_clip));
            if !shown_text.is_empty() {
                draw_text_run_clipped(
                    pixmap,
                    text_rect,
                    clip,
                    &shown_text,
                    "sans-serif",
                    font_size,
                    font_weight,
                    FontStyle::Normal,
                    font_size * 1.3,
                    0.0,
                    text_color,
                    text_align,
                    TextDecoration::None,
                    if kind == FormControlKind::TextArea {
                        WhiteSpace::PreWrap
                    } else {
                        WhiteSpace::NoWrap
                    },
                    fonts,
                    glyphs,
                );
            }
            // Draw focused text caret
            if focused {
                let caret_x = (r.x + pad_x + (value.chars().count() as f32 * font_size * 0.54))
                    .min(r.right() - 6.0);
                fill_rounded_rect(
                    pixmap,
                    Rect::new(
                        caret_x,
                        r.y + pad_y,
                        1.5,
                        (font_size * 1.2).min(r.height - 6.0),
                    ),
                    [0.0; 4],
                    to_skia_color(color),
                );
            }
            if kind == FormControlKind::Select {
                draw_text_run_clipped(
                    pixmap,
                    Rect::new(r.right() - 18.0, r.y + pad_y, 14.0, font_size * 1.2),
                    clip,
                    "▾",
                    "sans-serif",
                    font_size,
                    400,
                    FontStyle::Normal,
                    font_size * 1.2,
                    0.0,
                    color,
                    TextAlign::Start,
                    TextDecoration::None,
                    WhiteSpace::NoWrap,
                    fonts,
                    glyphs,
                );
            }
        }
    }
}
