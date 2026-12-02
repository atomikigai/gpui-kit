use std::ops::Range;

use cosmic_text::{Align, Buffer, Hinting, Metrics, Shaping, Wrap};

use crate::engine::layout::{FontEngine, Rect, build_attrs};
use crate::engine::paint::{DisplayItem, DisplayList};
use crate::engine::style::{TextAlign, WhiteSpace};

#[derive(Default)]
pub(crate) struct SelectionMap {
    pub text: String,
    lines: Vec<TextLine>,
}

#[cfg_attr(
    not(any(feature = "gpui-pre", feature = "gpui-fast")),
    allow(dead_code)
)]
struct TextLine {
    bounds: Rect,
    glyphs: Vec<Glyph>,
}

#[cfg_attr(
    not(any(feature = "gpui-pre", feature = "gpui-fast")),
    allow(dead_code)
)]
struct Glyph {
    bounds: Rect,
    range: Range<usize>,
    rtl: bool,
}

impl SelectionMap {
    pub fn new(list: &DisplayList, fonts: &mut FontEngine) -> Self {
        let mut selection = Self::default();
        for item in &list.items {
            match item {
                DisplayItem::RichText { rect, text, .. } => {
                    let width = Some(rect.width.max(1.));
                    let shaped = fonts.rich_layout(text, width);
                    selection.append(
                        &shaped.buffer,
                        *rect,
                        shaped.lines.iter().map(|line| (line.top, line.height)),
                    );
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
                    white_space,
                    ..
                } if !color.is_transparent() => {
                    let size = font_size.max(1.);
                    let height = if *line_height < 0. {
                        fonts.normal_line_height(font_family, size)
                    } else {
                        line_height.max(size * 1.05)
                    };
                    let (system, family) = fonts.font_system_and_family(font_family);
                    let mut buffer = Buffer::new(system, Metrics::new(size, height));
                    buffer.set_hinting(Hinting::Disabled);
                    buffer.set_wrap(match white_space {
                        WhiteSpace::Pre | WhiteSpace::NoWrap => Wrap::None,
                        _ => Wrap::WordOrGlyph,
                    });
                    buffer.set_size(Some(rect.width.max(1.)), None);
                    let attrs =
                        build_attrs(family, size, *font_weight, *font_style, *letter_spacing);
                    let align = match align.inline() {
                        TextAlign::Center => Some(Align::Center),
                        TextAlign::Right => Some(Align::Right),
                        _ => None,
                    };
                    buffer.set_rich_text(
                        [(text.as_str(), attrs.clone())],
                        &attrs,
                        Shaping::Advanced,
                        align,
                    );
                    buffer.shape_until_scroll(system, false);
                    selection.append(
                        &buffer,
                        *rect,
                        buffer
                            .layout_runs()
                            .map(|run| (run.line_top, run.line_height)),
                    );
                }
                _ => {}
            }
        }
        selection
    }

    fn append(&mut self, buffer: &Buffer, origin: Rect, lines: impl Iterator<Item = (f32, f32)>) {
        let mut previous_line = None;
        let mut offset = 0;
        for (run, (top, height)) in buffer.layout_runs().zip(lines) {
            if previous_line != Some(run.line_i) {
                if !self.text.is_empty() {
                    self.text.push('\n');
                }
                previous_line = Some(run.line_i);
                offset = self.text.len();
                self.text.push_str(run.text);
            }
            let y = origin.y + top;
            let glyphs: Vec<_> = run
                .glyphs
                .iter()
                .filter_map(|glyph| {
                    run.text.get(glyph.start..glyph.end)?;
                    Some(Glyph {
                        bounds: Rect::new(origin.x + glyph.x, y, glyph.w.max(0.), height),
                        range: (offset + glyph.start)..(offset + glyph.end),
                        rtl: glyph.level.is_rtl(),
                    })
                })
                .collect();
            if glyphs.is_empty() {
                continue;
            }
            let left = glyphs
                .iter()
                .map(|glyph| glyph.bounds.x)
                .fold(f32::INFINITY, f32::min);
            let right = glyphs
                .iter()
                .map(|glyph| glyph.bounds.right())
                .fold(left, f32::max);
            self.lines.push(TextLine {
                bounds: Rect::new(left, y, right - left, height),
                glyphs,
            });
        }
    }

    #[cfg(any(feature = "gpui-pre", feature = "gpui-fast"))]
    pub fn offset_at(&self, x: f32, y: f32) -> Option<usize> {
        let distance = |bounds: Rect| {
            let dx = (bounds.x - x).max(x - bounds.right()).max(0.);
            let dy = (bounds.y - y).max(y - bounds.bottom()).max(0.);
            dx * dx + dy * dy
        };
        let line = self
            .lines
            .iter()
            .min_by(|a, b| distance(a.bounds).total_cmp(&distance(b.bounds)))?;
        let glyph = line
            .glyphs
            .iter()
            .min_by(|a, b| distance(a.bounds).total_cmp(&distance(b.bounds)))?;
        let after = x >= glyph.bounds.x + glyph.bounds.width / 2.;
        Some(if after != glyph.rtl {
            glyph.range.end
        } else {
            glyph.range.start
        })
    }

    #[cfg(any(feature = "gpui-pre", feature = "gpui-fast"))]
    pub fn highlights(&self, range: Range<usize>, visible: Rect) -> impl Iterator<Item = Rect> {
        self.lines
            .iter()
            .filter(move |line| line.bounds.intersects(visible))
            .flat_map(|line| line.glyphs.iter())
            .filter(move |glyph| glyph.range.start < range.end && glyph.range.end > range.start)
            .map(|glyph| glyph.bounds)
    }
}
