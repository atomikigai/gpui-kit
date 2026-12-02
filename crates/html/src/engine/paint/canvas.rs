//! Pure-Rust HTML5 `<canvas>` 2D rasterizer backed by `tiny-skia 0.12`.
//!
//! Executes recorded `CanvasRenderingContext2D` commands (`clearRect`, `fillRect`, `strokeRect`,
//! `beginPath`, `moveTo`, `lineTo`, `arc`, `closePath`, `fill`, `stroke`, `fillText`) into a
//! premultiplied [`DecodedImage`] ready for zero-copy blitting into the page's framebuffer.

use std::sync::Arc;

use crate::engine::layout::{FontEngine, Rect};
use crate::engine::style::{Color, FontStyle, TextAlign, TextDecoration, WhiteSpace, parse_color};
use serde_json::Value;
use tiny_skia::{
    Color as SkiaColor, FillRule, Paint, PathBuilder, Pixmap, Rect as SkiaRect, Stroke, Transform,
};

use crate::engine::paint::display_list::DecodedImage;
use crate::engine::paint::glyph_cache::GlyphCache;
use crate::engine::paint::raster::draw_text_into_pixmap;

pub fn render_canvas_2d(
    width: u32,
    height: u32,
    commands: &[Value],
    fonts: &mut FontEngine,
    glyphs: &mut GlyphCache,
) -> Option<Arc<DecodedImage>> {
    let w = width.clamp(1, 4096);
    let h = height.clamp(1, 4096);
    let mut pixmap = Pixmap::new(w, h)?;
    let mut path_builder = PathBuilder::new();
    let mut has_path = false;

    for cmd in commands {
        let op = cmd["op"].as_str().unwrap_or("");
        let alpha = cmd["alpha"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        match op {
            "clearRect" => {
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                let rw = cmd["w"].as_f64().unwrap_or(0.0) as f32;
                let rh = cmd["h"].as_f64().unwrap_or(0.0) as f32;
                if let Some(sr) = SkiaRect::from_xywh(x, y, rw, rh) {
                    let mut paint = Paint::default();
                    paint.set_color(SkiaColor::TRANSPARENT);
                    paint.blend_mode = tiny_skia::BlendMode::Source;
                    pixmap.fill_rect(sr, &paint, Transform::identity(), None);
                }
            }
            "fillRect" => {
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                let rw = cmd["w"].as_f64().unwrap_or(0.0) as f32;
                let rh = cmd["h"].as_f64().unwrap_or(0.0) as f32;
                let c =
                    parse_color(cmd["style"].as_str().unwrap_or("#000000")).unwrap_or(Color::BLACK);
                if let Some(sr) = SkiaRect::from_xywh(x, y, rw, rh) {
                    let mut paint = Paint::default();
                    paint.set_color(skia_rgba(c, alpha));
                    paint.anti_alias = true;
                    pixmap.fill_rect(sr, &paint, Transform::identity(), None);
                }
            }
            "strokeRect" => {
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                let rw = cmd["w"].as_f64().unwrap_or(0.0) as f32;
                let rh = cmd["h"].as_f64().unwrap_or(0.0) as f32;
                let lw = cmd["lineWidth"].as_f64().unwrap_or(1.0).max(0.5) as f32;
                let c =
                    parse_color(cmd["style"].as_str().unwrap_or("#000000")).unwrap_or(Color::BLACK);
                if let Some(sr) = SkiaRect::from_xywh(x, y, rw, rh) {
                    let path = PathBuilder::from_rect(sr);
                    let mut paint = Paint::default();
                    paint.set_color(skia_rgba(c, alpha));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: lw,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            "beginPath" => {
                path_builder = PathBuilder::new();
                has_path = false;
            }
            "moveTo" => {
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                path_builder.move_to(x, y);
                has_path = true;
            }
            "lineTo" => {
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                path_builder.line_to(x, y);
                has_path = true;
            }
            "closePath" => {
                path_builder.close();
            }
            "arc" => {
                let cx = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let cy = cmd["y"].as_f64().unwrap_or(0.0) as f32;
                let r = cmd["r"].as_f64().unwrap_or(0.0).max(0.0) as f32;
                let start = cmd["start"].as_f64().unwrap_or(0.0) as f32;
                let end = cmd["end"].as_f64().unwrap_or(std::f64::consts::TAU) as f32;
                if r > 0.0 {
                    let steps = 28usize;
                    let sweep = end - start;
                    for i in 0..=steps {
                        let a = start + sweep * (i as f32 / steps as f32);
                        let px = cx + r * a.cos();
                        let py = cy + r * a.sin();
                        if i == 0 && !has_path {
                            path_builder.move_to(px, py);
                        } else {
                            path_builder.line_to(px, py);
                        }
                    }
                    has_path = true;
                }
            }
            "fill" => {
                let c =
                    parse_color(cmd["style"].as_str().unwrap_or("#000000")).unwrap_or(Color::BLACK);
                let pb = std::mem::replace(&mut path_builder, PathBuilder::new());
                has_path = false;
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(skia_rgba(c, alpha));
                    paint.anti_alias = true;
                    pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            "stroke" => {
                let c =
                    parse_color(cmd["style"].as_str().unwrap_or("#000000")).unwrap_or(Color::BLACK);
                let lw = cmd["lineWidth"].as_f64().unwrap_or(1.0).max(0.5) as f32;
                let pb = std::mem::replace(&mut path_builder, PathBuilder::new());
                has_path = false;
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(skia_rgba(c, alpha));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: lw,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            "fillText" => {
                let text = cmd["text"].as_str().unwrap_or("");
                let x = cmd["x"].as_f64().unwrap_or(0.0) as f32;
                let y = cmd["y"].as_f64().unwrap_or(14.0) as f32;
                let c =
                    parse_color(cmd["style"].as_str().unwrap_or("#000000")).unwrap_or(Color::BLACK);
                let font_spec = cmd["font"].as_str().unwrap_or("14px sans-serif");
                let font_size = font_spec
                    .split_ascii_whitespace()
                    .find_map(|t| t.strip_suffix("px").and_then(|s| s.parse::<f32>().ok()))
                    .unwrap_or(14.0);
                let bold = font_spec.to_ascii_lowercase().contains("bold");
                draw_text_into_pixmap(
                    &mut pixmap,
                    Rect::new(
                        x,
                        (y - font_size).max(0.0),
                        (w as f32 - x).max(1.0),
                        font_size * 1.4,
                    ),
                    text,
                    "sans-serif",
                    font_size,
                    if bold { 700 } else { 400 },
                    FontStyle::Normal,
                    font_size * 1.2,
                    c,
                    TextAlign::Start,
                    TextDecoration::None,
                    WhiteSpace::NoWrap,
                    fonts,
                    glyphs,
                );
            }
            _ => {}
        }
    }

    Some(Arc::new(DecodedImage {
        width: w,
        height: h,
        rgba: Arc::from(pixmap.take().into_boxed_slice()),
    }))
}

fn skia_rgba(c: Color, alpha: f32) -> SkiaColor {
    let a = (f32::from(c.a) * alpha).clamp(0.0, 255.0).round() as u8;
    SkiaColor::from_rgba8(c.r, c.g, c.b, a)
}
