//! Shared HarfBuzz/rustybuzz font & text shaping engine (`cosmic-text 0.19`).
//!
//! System fonts are discovered once per [`FontEngine`] (shared across tabs in a `BrowserContext`)
//! to eliminate repeated fontconfig / directory scanning overhead. Family resolution follows
//! Chrome/fontconfig fallback rules: walking the full CSS comma-separated `font-family` chain,
//! honoring installed and `@font-face` fonts, applying standard metric-compatible aliases, and
//! matching Chrome's Linux defaults (`sans-serif` → `Liberation Sans`, `system-ui` → OS UI font).

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::engine::style::{ComputedStyle, FontStyle, TextTransform, WhiteSpace};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Hinting, Metrics, Shaping, Style as CosmicStyle, Weight,
    Wrap,
};
use rustc_hash::{FxHashMap, FxHasher};

use super::inline::RichText;

struct DefaultFamilies {
    sans: Option<String>,
    serif: Option<String>,
    mono: Option<String>,
}

pub struct FontEngine {
    font_system: FontSystem,
    /// Lowercase family name -> canonical family name present in `font_system.db()`.
    installed: FxHashMap<String, String>,
    defaults: DefaultFamilies,
    measure_cache: FxHashMap<u64, (f32, f32)>,
    rich_layouts: FxHashMap<(u64, Option<u32>), Arc<RichLayout>>,
    nbsp_advance: Option<f32>,
    /// Ascent, descent and line gap (in em) of the font each `font-family` resolves to.
    vertical_metrics: FxHashMap<String, (f32, f32, f32)>,
}

impl Default for FontEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl FontEngine {
    pub fn new() -> Self {
        let font_system = FontSystem::new();
        let (installed, defaults) = index_installed_families(&font_system);
        Self {
            font_system,
            installed,
            defaults,
            measure_cache: FxHashMap::default(),
            rich_layouts: FxHashMap::default(),
            nbsp_advance: None,
            vertical_metrics: FxHashMap::default(),
        }
    }

    #[inline]
    pub fn font_system_mut(&mut self) -> &mut FontSystem {
        &mut self.font_system
    }

    /// Resolves a CSS `font-family` list while simultaneously giving mutable access to
    /// [`FontSystem`] via split-field borrows (zero heap allocation on the hot path).
    #[inline]
    pub fn font_system_and_family<'a>(
        &'a mut self,
        css_family: &'a str,
    ) -> (&'a mut FontSystem, Family<'a>) {
        let family = resolve_family_from(&self.installed, &self.defaults, css_family);
        (&mut self.font_system, family)
    }

    /// Loads an `@font-face` TTF/OTF font binary into the live font database.
    pub fn load_font_data(&mut self, bytes: Vec<u8>) {
        self.font_system.db_mut().load_font_data(bytes);
        let (installed, defaults) = index_installed_families(&self.font_system);
        self.installed = installed;
        self.defaults = defaults;
        self.measure_cache.clear();
        self.rich_layouts.clear();
        self.vertical_metrics.clear();
        self.nbsp_advance = None;
    }

    /// Resolves a CSS `font-family` list against installed fonts and Chrome-compatible aliases.
    #[inline]
    pub fn resolve_family<'a>(&'a self, css_family: &'a str) -> Family<'a> {
        resolve_family_from(&self.installed, &self.defaults, css_family)
    }

    /// Builds `cosmic_text::Attrs` matching a [`ComputedStyle`].
    pub fn attrs_for<'a>(&'a self, style: &'a ComputedStyle) -> Attrs<'a> {
        let family = self.resolve_family(&style.font_family);
        build_attrs(
            family,
            style.font_size,
            style.font_weight,
            style.font_style,
            style.letter_spacing,
        )
    }

    /// Shapes `text` inside `max_width` and returns `(measured_width, measured_height)`.
    /// Caches results by `(text, font, size, weight, slant, letter_spacing, white_space, width)`
    /// to eliminate repeated HarfBuzz shaping across Taffy's multi-pass constraint solving.
    pub fn measure_text(
        &mut self,
        text: &str,
        style: &ComputedStyle,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let font_size = style.font_size.max(1.0);
        let line_height = self.line_height(style);
        let bound_w = match style.white_space {
            WhiteSpace::NoWrap | WhiteSpace::Pre => None,
            _ => max_width.filter(|w| w.is_finite() && *w > 0.0),
        };

        let mut hasher = FxHasher::default();
        text.hash(&mut hasher);
        style.font_family.hash(&mut hasher);
        font_size.to_bits().hash(&mut hasher);
        line_height.to_bits().hash(&mut hasher);
        style.font_weight.hash(&mut hasher);
        style.font_style.hash(&mut hasher);
        style.letter_spacing.to_bits().hash(&mut hasher);
        style.white_space.hash(&mut hasher);
        bound_w.map(|w| (w * 2.0).round() as i32).hash(&mut hasher);
        let key = hasher.finish();
        if let Some(&cached) = self.measure_cache.get(&key) {
            return cached;
        }

        let family = resolve_family_from(&self.installed, &self.defaults, &style.font_family);
        let attrs = build_attrs(
            family,
            font_size,
            style.font_weight,
            style.font_style,
            style.letter_spacing,
        );

        let metrics = Metrics::new(font_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_hinting(Hinting::Disabled);

        let wrap = match style.white_space {
            WhiteSpace::NoWrap | WhiteSpace::Pre => Wrap::None,
            WhiteSpace::Normal | WhiteSpace::PreWrap | WhiteSpace::PreLine => Wrap::WordOrGlyph,
        };
        buffer.set_wrap(wrap);
        buffer.set_size(bound_w, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut width: f32 = 0.0;
        let mut lines = 0usize;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            lines += 1;
        }
        // Preserve trailing inter-inline space width (cosmic-text trims trailing whitespace from line_w).
        if text.ends_with(' ') && lines <= 1 {
            width += font_size * 0.27;
        }
        if text.starts_with(' ') && width < font_size * 0.25 {
            width += font_size * 0.27;
        }
        let height = if lines == 0 {
            line_height
        } else {
            lines as f32 * line_height
        };
        // Heights stay fractional, as Chrome's 1/64 px layout units do: rounding
        // each paragraph up would drift a long mail down by pixels.
        let result = (width.ceil() + 0.5, snap(height));
        if self.measure_cache.len() >= 4096 {
            self.measure_cache.clear();
        }
        self.measure_cache.insert(key, result);
        result
    }
}

impl FontEngine {
    /// The line height of `style` in px. `normal` comes from the font, as in
    /// Chrome: rounded ascent + descent + line gap.
    pub fn line_height(&mut self, style: &ComputedStyle) -> f32 {
        let size = style.font_size.max(1.0);
        if style.line_height_is_normal() {
            self.normal_line_height(&style.font_family, size)
        } else {
            style.effective_line_height().max(size * 1.05)
        }
    }

    /// `line-height: normal` for `css_family` at `size` px.
    pub fn normal_line_height(&mut self, css_family: &str, size: f32) -> f32 {
        let (ascent, descent, gap) = self.font_metrics(css_family);
        (ascent * size).round() + (descent * size).round() + (gap * size).round()
    }

    /// Ascent, descent and line gap in em of the font `css_family` resolves to.
    pub fn font_metrics(&mut self, css_family: &str) -> (f32, f32, f32) {
        if let Some(m) = self.vertical_metrics.get(css_family) {
            return *m;
        }
        let m = self
            .font_vertical_metrics(css_family)
            .unwrap_or((0.905, 0.212, 0.033));
        self.vertical_metrics.insert(css_family.to_owned(), m);
        m
    }

    fn font_vertical_metrics(&mut self, css_family: &str) -> Option<(f32, f32, f32)> {
        let family = resolve_family_from(&self.installed, &self.defaults, css_family);
        let query = cosmic_text::fontdb::Query {
            families: &[family],
            ..Default::default()
        };
        let id = self.font_system.db().query(&query)?;
        let font = self.font_system.get_font(id, Weight::NORMAL)?;
        let m = font.as_swash().metrics(&[]);
        let em = f32::from(m.units_per_em.max(1));
        Some((m.ascent / em, m.descent.abs() / em, m.leading.max(0.0) / em))
    }

    /// Shares paragraph shaping between size measurement, hit testing and painting.
    pub(crate) fn rich_layout(&mut self, text: &RichText, width: Option<f32>) -> Arc<RichLayout> {
        let key = (text.key, width.map(f32::to_bits));
        if let Some(layout) = self.rich_layouts.get(&key) {
            return Arc::clone(layout);
        }
        let buffer = self.rich_buffer(text, width);
        let lines = self.rich_lines(text, &buffer, width);
        let layout = Arc::new(RichLayout { buffer, lines });
        if text.spans.iter().map(|span| span.text.len()).sum::<usize>() <= 4096 {
            if self.rich_layouts.len() >= 256 {
                self.rich_layouts.clear();
            }
            self.rich_layouts.insert(key, Arc::clone(&layout));
        }
        layout
    }

    /// Shapes a paragraph into a buffer `width` wide (unbounded when `None`).
    /// Each glyph's `metadata` is the index of its span.
    fn rich_buffer(
        &mut self,
        text: &crate::engine::layout::inline::RichText,
        width: Option<f32>,
    ) -> Buffer {
        let nbsp = self.nbsp_advance();
        // Resolve `normal` line heights up front (the span loop borrows the fonts).
        for s in text.spans.iter().filter(|s| s.line_height < 0.0) {
            if !self.vertical_metrics.contains_key(&s.family) {
                self.normal_line_height(&s.family, s.size);
            }
        }
        let strut = self.strut_line_height(text);
        let metrics = Metrics::new(text.strut_size, strut);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_hinting(Hinting::Disabled);
        buffer.set_wrap(if text.wrap {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        });
        buffer.set_size(width.filter(|w| w.is_finite() && *w > 0.0), None);
        let spans: Vec<(&str, Attrs)> = text
            .spans
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if s.spacer > 0.0 || s.image.is_some() {
                    // A no-break space at 1px, widened by letter-spacing to the room asked for.
                    let room = s.image.as_ref().map_or(s.spacer, |img| img.size(width).0);
                    let family = resolve_family_from(&self.installed, &self.defaults, "sans-serif");
                    let attrs = build_attrs(family, 1.0, 400, FontStyle::Normal, room - nbsp)
                        .metrics(Metrics::new(1.0, strut))
                        .metadata(i);
                    return (s.text.as_str(), attrs);
                }
                let line_height = if s.line_height < 0.0 {
                    let (asc, desc, gap) = self
                        .vertical_metrics
                        .get(&s.family)
                        .copied()
                        .unwrap_or((0.905, 0.212, 0.033));
                    (asc * s.size).round() + (desc * s.size).round() + (gap * s.size).round()
                } else {
                    s.line_height
                };
                let family = resolve_family_from(&self.installed, &self.defaults, &s.family);
                let attrs = build_attrs(family, s.size, s.weight, s.style, s.letter_spacing)
                    .metrics(Metrics::new(s.size, line_height.max(strut)))
                    .metadata(i);
                (s.text.as_str(), attrs)
            })
            .collect();
        let default_family = resolve_family_from(
            &self.installed,
            &self.defaults,
            text.spans.first().map_or("serif", |s| s.family.as_str()),
        );
        let defaults = Attrs::new().family(default_family);
        let align = match text.align.inline() {
            crate::engine::style::TextAlign::Center => Some(cosmic_text::Align::Center),
            crate::engine::style::TextAlign::Right => Some(cosmic_text::Align::Right),
            crate::engine::style::TextAlign::Justify => Some(cosmic_text::Align::Justified),
            _ => None,
        };
        buffer.set_rich_text(spans, &defaults, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
    }

    /// Line boxes of a shaped paragraph, as CSS builds them: each line is as
    /// tall as its inline content above and below the baseline (text by its
    /// font's ascent, descent and half-leading, images standing on the baseline),
    /// never less than the block's own strut except in quirks mode on lines
    /// without text. One entry per layout run of `buffer`.
    fn rich_lines(
        &mut self,
        text: &crate::engine::layout::inline::RichText,
        buffer: &Buffer,
        width: Option<f32>,
    ) -> Vec<RichLine> {
        use crate::engine::style::values::VerticalAlign;
        let strut_lh = self.strut_line_height(text);
        let (sa, sd, _) = self.font_metrics(&text.strut_family);
        let (sa, sd) = (
            (sa * text.strut_size).round(),
            (sd * text.strut_size).round(),
        );
        let strut_top = sa + (strut_lh - sa - sd) / 2.0;
        let strut_bottom = strut_lh - strut_top;
        let x_middle = text.strut_size * 0.26;
        let mut lines = Vec::new();
        let mut y = 0.0f32;
        for run in buffer.layout_runs() {
            let (mut top, mut bottom, mut flush) = (0.0f32, 0.0f32, 0.0f32);
            // Quirks mode gives the line the block's strut only for text straight in the block.
            let mut has_text = false;
            let mut last = usize::MAX;
            for glyph in run.glyphs {
                if glyph.metadata == last {
                    continue;
                }
                last = glyph.metadata;
                let Some(s) = text.spans.get(glyph.metadata) else {
                    continue;
                };
                if let Some(img) = &s.image {
                    let (_, h) = img.size(width);
                    match img.valign {
                        VerticalAlign::Middle => {
                            top = top.max(h / 2.0 + x_middle);
                            bottom = bottom.max(h / 2.0 - x_middle);
                        }
                        VerticalAlign::Top | VerticalAlign::Bottom => flush = flush.max(h),
                        VerticalAlign::Baseline => top = top.max(h),
                    }
                } else if s.spacer == 0.0 {
                    has_text |= !text.quirks || s.direct;
                    let (a, d, gap) = self.font_metrics(&s.family);
                    let (a, d) = ((a * s.size).round(), (d * s.size).round());
                    let lh = if s.line_height < 0.0 {
                        a + d + (gap * s.size).round()
                    } else {
                        s.line_height
                    };
                    let t = a + (lh - a - d) / 2.0;
                    top = top.max(t);
                    bottom = bottom.max(lh - t);
                }
            }
            if has_text || run.glyphs.is_empty() {
                top = top.max(strut_top);
                bottom = bottom.max(strut_bottom);
            }
            if flush > top + bottom {
                bottom = flush - top;
            }
            lines.push(RichLine {
                top: y,
                height: top + bottom,
                baseline: y + top,
            });
            y += top + bottom;
        }
        lines
    }

    /// Where the link text and the images of a paragraph laid out in `rect` are:
    /// `(links, images)`, links one box per line piece.
    pub fn rich_boxes(
        &mut self,
        text: &crate::engine::layout::inline::RichText,
        rect: crate::engine::layout::geometry::Rect,
    ) -> (
        Vec<(
            crate::engine::dom::NodeId,
            crate::engine::layout::geometry::Rect,
        )>,
        Vec<(
            crate::engine::dom::NodeId,
            crate::engine::layout::geometry::Rect,
        )>,
    ) {
        use crate::engine::style::values::VerticalAlign;
        let width = Some(rect.width.max(1.0));
        let shaped = self.rich_layout(text, width);
        let (mut links, mut images) = (Vec::new(), Vec::new());
        for (run, line) in shaped.buffer.layout_runs().zip(&shaped.lines) {
            let mut i = 0;
            while i < run.glyphs.len() {
                let span = run.glyphs[i].metadata;
                let start = run.glyphs[i].x;
                let mut end = start + run.glyphs[i].w;
                let mut j = i + 1;
                while j < run.glyphs.len() && run.glyphs[j].metadata == span {
                    end = end.max(run.glyphs[j].x + run.glyphs[j].w);
                    j += 1;
                }
                if let Some(s) = text.spans.get(span) {
                    if let Some(img) = &s.image {
                        let (w, h) = img.size(width);
                        let y = match img.valign {
                            VerticalAlign::Middle => {
                                line.baseline - text.strut_size * 0.26 - h / 2.0
                            }
                            VerticalAlign::Top => line.top,
                            VerticalAlign::Bottom => line.top + line.height - h,
                            VerticalAlign::Baseline => line.baseline - h,
                        };
                        let r = crate::engine::layout::geometry::Rect::new(
                            rect.x + start,
                            rect.y + y,
                            w,
                            h,
                        );
                        images.push((img.node, r));
                        if s.link {
                            links.push((s.node, r));
                        }
                    } else if s.link {
                        links.push((
                            s.node,
                            crate::engine::layout::geometry::Rect::new(
                                rect.x + start.min(end),
                                rect.y + line.top,
                                (end - start).abs(),
                                line.height,
                            ),
                        ));
                    }
                }
                i = j;
            }
        }
        (links, images)
    }

    fn strut_line_height(&mut self, text: &crate::engine::layout::inline::RichText) -> f32 {
        if text.strut_line_height < 0.0 {
            self.normal_line_height(&text.strut_family, text.strut_size)
        } else {
            text.strut_line_height
        }
    }

    /// Advance of a no-break space in the sans-serif font at 1px.
    fn nbsp_advance(&mut self) -> f32 {
        if let Some(advance) = self.nbsp_advance {
            return advance;
        }
        let family = resolve_family_from(&self.installed, &self.defaults, "sans-serif");
        let attrs = Attrs::new().family(family);
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(100.0, 120.0));
        buffer.set_text("\u{a0}", &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let advance = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|g| g.w))
            .next()
            .unwrap_or(25.0)
            / 100.0;
        self.nbsp_advance = Some(advance);
        advance
    }

    /// `(width, height)` of a paragraph inside `max_width`.
    pub fn measure_rich(
        &mut self,
        text: &crate::engine::layout::inline::RichText,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if text.empty_line {
            // Only breaks: each one ends an empty line.
            let lines = text.spans.iter().filter(|s| s.text == "\n").count().max(1);
            return (0.0, snap(lines as f32 * self.strut_line_height(text)));
        }
        let bound = max_width.filter(|w| w.is_finite() && *w > 0.0);
        let mut hasher = FxHasher::default();
        text.key.hash(&mut hasher);
        bound.map(|w| (w * 2.0).round() as i32).hash(&mut hasher);
        0xA5u8.hash(&mut hasher);
        let key = hasher.finish();
        if let Some(&cached) = self.measure_cache.get(&key) {
            return cached;
        }
        let shaped = self.rich_layout(text, bound);
        let width = shaped
            .buffer
            .layout_runs()
            .fold(0.0f32, |w, run| w.max(run.line_w));
        let height = shaped.lines.last().map_or(0.0, |l| l.top + l.height);
        // Heights stay fractional, as Chrome's 1/64 px layout units do: rounding
        // each paragraph up would drift a long mail down by pixels.
        let result = (width.ceil() + 0.5, snap(height));
        if self.measure_cache.len() >= 4096 {
            self.measure_cache.clear();
        }
        self.measure_cache.insert(key, result);
        result
    }
}

pub(crate) struct RichLayout {
    pub buffer: Buffer,
    pub lines: Vec<RichLine>,
}

/// One line box of a paragraph, in px from its top.
#[derive(Clone, Copy, Debug)]
pub struct RichLine {
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
}

/// Rounds to Chrome's layout unit (1/64 px).
fn snap(v: f32) -> f32 {
    (v * 64.0).round() / 64.0
}

/// Builds `cosmic_text::Attrs` with weight, slant, and pixel-accurate `letter-spacing`.
#[inline]
pub fn build_attrs(
    family: Family<'_>,
    font_size: f32,
    font_weight: u16,
    font_style: FontStyle,
    letter_spacing_px: f32,
) -> Attrs<'_> {
    let slant = match font_style {
        FontStyle::Normal => CosmicStyle::Normal,
        FontStyle::Italic => CosmicStyle::Italic,
        FontStyle::Oblique => CosmicStyle::Oblique,
    };
    let mut attrs = Attrs::new()
        .family(family)
        .weight(Weight(font_weight.clamp(100, 900)))
        .style(slant);
    if letter_spacing_px.abs() > 0.01 && font_size > 0.5 {
        attrs = attrs.letter_spacing(letter_spacing_px / font_size);
    }
    attrs
}

fn index_installed_families(
    font_system: &FontSystem,
) -> (FxHashMap<String, String>, DefaultFamilies) {
    let mut map = FxHashMap::default();
    for face in font_system.db().faces() {
        for (name, _) in &face.families {
            let lower = name.to_ascii_lowercase();
            map.entry(lower).or_insert_with(|| name.clone());
        }
    }
    let pick_first = |candidates: &[&str]| -> Option<String> {
        candidates.iter().find_map(|c| map.get(*c).cloned())
    };
    // Match Chromium/Linux generic web font defaults (Arial/Times/Mono metric-compatible).
    let defaults = DefaultFamilies {
        sans: pick_first(&[
            "liberation sans",
            "arimo",
            "arial",
            "noto sans",
            "dejavu sans",
        ]),
        serif: pick_first(&[
            "liberation serif",
            "tinos",
            "times new roman",
            "noto serif",
            "dejavu serif",
        ]),
        mono: pick_first(&[
            "dejavu sans mono",
            "liberation mono",
            "cousine",
            "noto mono",
        ]),
    };
    (map, defaults)
}

fn resolve_family_from<'a>(
    installed: &'a FxHashMap<String, String>,
    defaults: &'a DefaultFamilies,
    css_family: &'a str,
) -> Family<'a> {
    for part in css_family.split(',') {
        let clean = part.trim().trim_matches('"').trim_matches('\'');
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_ascii_lowercase();
        match lower.as_str() {
            // `system-ui` uses the OS/fontconfig UI sans font (`Noto Sans` on modern Linux, matching Chrome).
            "system-ui" | "ui-sans-serif" => {
                return Family::SansSerif;
            }
            // Apple's names mean nothing to Chrome on Linux: it keeps walking the list.
            "-apple-system" | "blinkmacsystemfont" => continue,
            "sans-serif" => {
                return match defaults.sans.as_deref() {
                    Some(name) => Family::Name(name),
                    None => Family::SansSerif,
                };
            }
            "serif" | "ui-serif" => {
                return match defaults.serif.as_deref() {
                    Some(name) => Family::Name(name),
                    None => Family::Serif,
                };
            }
            "monospace" | "ui-monospace" | "sfmono-regular" => {
                return match defaults.mono.as_deref() {
                    Some(name) => Family::Name(name),
                    None => Family::Monospace,
                };
            }
            "cursive" => return Family::Cursive,
            "fantasy" => return Family::Fantasy,
            _ => {}
        }

        // Exact match in installed system fonts or loaded `@font-face` rules.
        if let Some(canonical) = installed.get(&lower) {
            return Family::Name(canonical.as_str());
        }

        // Standard metric-compatible web font aliases on Linux (matching fontconfig + Chrome).
        let alias: Option<&[&str]> = match lower.as_str() {
            "arial" => Some(&["liberation sans", "arimo"]),
            // Chrome takes fontconfig's substitute only when it is metric-compatible:
            // `Helvetica Neue` and `Georgia` have none, so the list goes on.
            "helvetica" => Some(&["liberation sans", "arimo", "nimbus sans"]),
            "times new roman" | "times" => Some(&["liberation serif", "tinos"]),
            "courier new" | "courier" => Some(&["liberation mono", "cousine", "dejavu sans mono"]),
            "georgia" => Some(&["gelasio"]),
            "calibri" => Some(&["carlito"]),
            "cambria" => Some(&["caladea"]),
            _ => None,
        };
        if let Some(candidates) = alias {
            for cand in candidates {
                if let Some(canonical) = installed.get(*cand) {
                    return Family::Name(canonical.as_str());
                }
            }
        }
        // Font not installed — continue walking the CSS fallback chain!
    }

    // Nothing in the list exists: Chrome falls back to its standard font, which
    // is the serif one (Times New Roman → Liberation Serif on Linux).
    match defaults.serif.as_deref() {
        Some(name) => Family::Name(name),
        None => Family::Serif,
    }
}

/// Applies CSS `text-transform` (`uppercase`, `lowercase`, `capitalize`, `none`).
pub fn apply_text_transform(text: &str, transform: TextTransform) -> Cow<'_, str> {
    match transform {
        TextTransform::None => Cow::Borrowed(text),
        TextTransform::Uppercase => Cow::Owned(text.to_uppercase()),
        TextTransform::Lowercase => Cow::Owned(text.to_lowercase()),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut at_word_start = true;
            for ch in text.chars() {
                if ch.is_whitespace() || ch == '-' || ch == '/' {
                    out.push(ch);
                    at_word_start = true;
                } else if at_word_start {
                    for uc in ch.to_uppercase() {
                        out.push(uc);
                    }
                    at_word_start = false;
                } else {
                    out.push(ch);
                }
            }
            Cow::Owned(out)
        }
    }
}

/// Collapses HTML whitespace according to CSS `white-space`.
pub fn collapse_whitespace(raw: &str, ws: WhiteSpace) -> String {
    match ws {
        WhiteSpace::Pre | WhiteSpace::PreWrap => raw.to_owned(),
        WhiteSpace::PreLine => {
            let mut out = String::with_capacity(raw.len());
            let mut prev_space = false;
            for ch in raw.chars() {
                if ch == '\n' {
                    out.push('\n');
                    prev_space = false;
                } else if ch.is_ascii_whitespace() {
                    if !prev_space {
                        out.push(' ');
                        prev_space = true;
                    }
                } else {
                    out.push(ch);
                    prev_space = false;
                }
            }
            out
        }
        WhiteSpace::Normal | WhiteSpace::NoWrap => {
            let mut out = String::with_capacity(raw.len());
            let mut prev_space = false;
            for ch in raw.chars() {
                if ch.is_ascii_whitespace() {
                    if !prev_space {
                        out.push(' ');
                        prev_space = true;
                    }
                } else {
                    out.push(ch);
                    prev_space = false;
                }
            }
            out
        }
    }
}
