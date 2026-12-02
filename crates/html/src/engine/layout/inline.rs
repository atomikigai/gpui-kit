//! Inline formatting contexts: a run of text and plain inline elements
//! (`<b>`, `<a>`, `<span>`, `<br>`…) laid out as one paragraph, the way CSS
//! flows inline content into line boxes. Words of different styles share
//! lines, `<br>` breaks them, and whitespace collapses across element edges.
//!
//! Runs holding anything that is not plain inline (images, inline-blocks,
//! boxes with padding or backgrounds) keep the per-node flex layout.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::engine::dom::{DomTree, NodeData, NodeId};
use crate::engine::style::values::BorderStyle;
use crate::engine::style::{
    Color, Display, FontStyle, Length, Position, StyleTree, TextAlign, TextDecoration, WhiteSpace,
};
use rustc_hash::FxHasher;

use crate::engine::layout::geometry::Rect;
use crate::engine::layout::text::{apply_text_transform, collapse_whitespace};

/// One styled piece of a paragraph.
#[derive(Clone, Debug)]
pub struct RichSpan {
    pub text: String,
    /// The text node (or `<br>`) it comes from.
    pub node: NodeId,
    pub family: String,
    pub size: f32,
    /// Negative: `line-height: normal`, resolved from the font when shaping.
    pub line_height: f32,
    pub weight: u16,
    pub style: FontStyle,
    pub letter_spacing: f32,
    pub color: Color,
    pub decoration: TextDecoration,
    /// Inside an `<a href>`: its boxes are kept for hit testing.
    pub link: bool,
    /// Indexes into [`RichText::decos`] of the inline boxes around it.
    pub decos: Vec<u16>,
    /// Not text but horizontal room this wide (an inline box's padding, border or margin).
    pub spacer: f32,
    /// An image on the line: room as wide as the image, which is painted there.
    pub image: Option<InlineImage>,
    /// Text straight inside the block, not in a child inline box (quirks-mode strut).
    pub direct: bool,
}

/// A length of an inline image as declared.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageLen {
    Auto,
    Px(f32),
    /// Of the paragraph's width.
    Percent(f32),
}

/// An image inside a paragraph, sized when the paragraph's width is known.
#[derive(Clone, Debug)]
pub struct InlineImage {
    pub node: NodeId,
    pub natural: (f32, f32),
    pub width: ImageLen,
    pub height: ImageLen,
    pub max_width: ImageLen,
    pub valign: crate::engine::style::values::VerticalAlign,
}

impl InlineImage {
    /// `(width, height)` inside a paragraph `available` px wide (`None`: unbounded).
    pub fn size(&self, available: Option<f32>) -> (f32, f32) {
        let (nw, nh) = self.natural;
        let resolve = |len: ImageLen| match len {
            ImageLen::Px(v) => Some(v),
            ImageLen::Percent(p) => available.map(|a| a * p / 100.0),
            ImageLen::Auto => None,
        };
        let ratio = if nw > 0.0 && nh > 0.0 {
            Some(nh / nw)
        } else {
            None
        };
        let (mut w, mut h) = match (resolve(self.width), resolve(self.height)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ratio.map_or(nh, |r| w * r)),
            (None, Some(h)) => (ratio.map_or(nw, |r| h / r), h),
            (None, None) => (nw, nh),
        };
        if let Some(max) = resolve(self.max_width)
            && w > max
        {
            if self.height == ImageLen::Auto {
                h = ratio.map_or(h, |r| max * r);
            }
            w = max;
        }
        (w.max(0.0), h.max(0.0))
    }
}

/// Background and border of an inline element, painted behind its text on each line.
#[derive(Clone, Debug)]
pub struct InlineDeco {
    pub background: Color,
    /// Widths and colours of the top, right, bottom and left borders.
    pub border: [(f32, Color); 4],
    pub padding_top: f32,
    pub padding_bottom: f32,
    pub font_size: f32,
    pub radius: f32,
}

/// A paragraph: spans in order plus the settings of the block that holds them.
#[derive(Clone, Debug)]
pub struct RichText {
    pub spans: Vec<RichSpan>,
    pub decos: Vec<InlineDeco>,
    pub align: TextAlign,
    pub wrap: bool,
    /// The block's own font size and line height: the minimum line box (CSS "strut").
    pub strut_size: f32,
    /// Negative: `normal` for `strut_family`.
    pub strut_line_height: f32,
    pub strut_family: String,
    /// Quirks mode: lines without text get no strut (images alone sit flush).
    pub quirks: bool,
    /// Only `<br>`s and no text: one empty line.
    pub empty_line: bool,
    pub key: u64,
}

/// A laid-out paragraph: where it sits and the boxes of its link text.
#[derive(Clone, Debug)]
pub struct InlineBox {
    /// The element whose content it is; painted right after that element's box.
    pub owner: NodeId,
    pub rect: Rect,
    pub text: Arc<RichText>,
    /// `(text node, box)` for every line piece of link text.
    pub links: Vec<(NodeId, Rect)>,
}

/// Pixels of a padding or margin length (percentages count as zero: they resolve
/// against a width inline content does not know).
fn px(len: Length, font: f32) -> f32 {
    match len {
        Length::Percent(_) => 0.0,
        other => other.to_px_no_percent(font, 16.0, 0.0, 0.0).max(0.0),
    }
}

fn border_width(side: &crate::engine::style::BorderSide) -> f32 {
    if side.style == BorderStyle::None {
        0.0
    } else {
        side.width
    }
}

/// Whether `node` can join a paragraph: text, `<br>`, or an inline element with
/// no box of its own (no padding, border, background or positioning) holding
/// only such nodes.
pub fn is_plain_inline(dom: &DomTree, styles: &StyleTree, node: NodeId) -> bool {
    let Some(n) = dom.get(node) else { return false };
    match &n.data {
        NodeData::Text(_) | NodeData::Comment(_) => true,
        NodeData::Element(el) => {
            let st = styles.get(node);
            if st.display.is_none() {
                return true;
            }
            if el.tag == "br" {
                return true;
            }
            if el.tag == "img" {
                return image_joins(st);
            }
            if st.display != Display::Inline
                || matches!(
                    el.tag.as_str(),
                    "img"
                        | "svg"
                        | "input"
                        | "button"
                        | "select"
                        | "textarea"
                        | "iframe"
                        | "video"
                        | "audio"
                        | "canvas"
                        | "object"
                        | "embed"
                        | "picture"
                        | "hr"
                )
                || st.position != Position::Static
                || !matches!(
                    st.background_image,
                    crate::engine::style::BackgroundImage::None
                )
            {
                return false;
            }
            dom.children(node).all(|c| is_plain_inline(dom, styles, c))
        }
        _ => false,
    }
}

/// An image flows in a paragraph when it is a plain inline box: in flow, not
/// floated, without padding or border.
fn image_joins(st: &crate::engine::style::ComputedStyle) -> bool {
    matches!(st.display, Display::Inline | Display::InlineBlock)
        && st.position == Position::Static
        && st.float == crate::engine::style::values::Float::None
        && [
            st.padding.top,
            st.padding.right,
            st.padding.bottom,
            st.padding.left,
        ]
        .iter()
        .all(|p| px(*p, st.font_size) == 0.0)
        && [
            st.border.top,
            st.border.right,
            st.border.bottom,
            st.border.left,
        ]
        .iter()
        .all(|b| border_width(b) == 0.0)
}

fn image_len(dim: crate::engine::style::Dimension, font: f32) -> ImageLen {
    match dim {
        crate::engine::style::Dimension::Length(Length::Percent(p)) => ImageLen::Percent(p),
        crate::engine::style::Dimension::Length(len) => {
            ImageLen::Px(len.to_px_no_percent(font, 16.0, 0.0, 0.0))
        }
        _ => ImageLen::Auto,
    }
}

/// Builds the paragraph for `nodes` (consecutive plain-inline siblings) inside
/// `owner`. `None` when there is nothing to show (only collapsible whitespace).
pub fn build_rich_text(
    dom: &DomTree,
    styles: &StyleTree,
    intrinsics: &crate::engine::layout::engine::IntrinsicSizes,
    owner: NodeId,
    nodes: &[NodeId],
) -> Option<RichText> {
    let ost = styles.get(owner);
    let mut spans: Vec<RichSpan> = Vec::new();
    let mut decos: Vec<InlineDeco> = Vec::new();
    let mut saw_break = false;
    let mut cx = Collect {
        dom,
        styles,
        intrinsics,
    };
    for &node in nodes {
        cx.collect(node, &mut spans, &mut decos, &[], &mut saw_break);
    }
    // Spaces at the end of the paragraph, and before each break, collapse away.
    for i in 0..spans.len() {
        let next_is_break = spans.get(i + 1).is_none_or(|s| s.text == "\n");
        if next_is_break && spans[i].text != "\n" && collapses(styles, spans[i].node) {
            let trimmed = spans[i].text.trim_end_matches(' ').len();
            spans[i].text.truncate(trimmed);
        }
    }
    // A last `<br>` ends the line it is on without opening another one; the
    // shaper already treats a final newline that way, so it stays.
    spans.retain(|s| !s.text.is_empty());
    for s in &mut spans {
        s.direct = dom.node(s.node).parent == Some(owner);
    }
    let has_text = spans
        .iter()
        .any(|s| (s.text != "\n" && s.spacer == 0.0) || s.image.is_some());
    if !has_text && spans.is_empty() && !saw_break {
        return None;
    }
    let strut_size = ost.font_size.max(1.0);
    let strut_line_height = if ost.line_height_is_normal() {
        -1.0
    } else {
        ost.effective_line_height().max(strut_size * 1.05)
    };
    let mut hasher = FxHasher::default();
    for s in &spans {
        s.text.hash(&mut hasher);
        s.family.hash(&mut hasher);
        s.size.to_bits().hash(&mut hasher);
        s.line_height.to_bits().hash(&mut hasher);
        s.weight.hash(&mut hasher);
        s.style.hash(&mut hasher);
        s.letter_spacing.to_bits().hash(&mut hasher);
        s.spacer.to_bits().hash(&mut hasher);
        (dom.quirks && s.direct).hash(&mut hasher);
        s.image.is_some().hash(&mut hasher);
        if let Some(img) = &s.image {
            img.natural.0.to_bits().hash(&mut hasher);
            img.natural.1.to_bits().hash(&mut hasher);
            for length in [img.width, img.height, img.max_width] {
                std::mem::discriminant(&length).hash(&mut hasher);
                if let ImageLen::Px(value) | ImageLen::Percent(value) = length {
                    value.to_bits().hash(&mut hasher);
                }
            }
            img.valign.hash(&mut hasher);
        }
    }
    dom.quirks.hash(&mut hasher);
    ost.text_align.hash(&mut hasher);
    strut_line_height.to_bits().hash(&mut hasher);
    ost.font_family.hash(&mut hasher);
    strut_size.to_bits().hash(&mut hasher);
    let wrap = !matches!(ost.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
    wrap.hash(&mut hasher);
    Some(RichText {
        empty_line: !has_text,
        spans,
        decos,
        align: ost.text_align,
        wrap,
        strut_size,
        strut_line_height,
        strut_family: ost.font_family.clone(),
        quirks: dom.quirks,
        key: hasher.finish(),
    })
}

fn collapses(styles: &StyleTree, node: NodeId) -> bool {
    matches!(
        styles.get(node).white_space,
        WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
    )
}

fn span_for(
    dom: &DomTree,
    styles: &StyleTree,
    node: NodeId,
    text: String,
    decos: &[u16],
) -> RichSpan {
    let st = styles.get(node);
    let size = st.font_size.max(1.0);
    RichSpan {
        text,
        node,
        family: st.font_family.clone(),
        size,
        line_height: if st.line_height_is_normal() {
            -1.0
        } else {
            st.effective_line_height().max(size * 1.05)
        },
        weight: st.font_weight,
        style: st.font_style,
        letter_spacing: st.letter_spacing,
        color: st.color,
        decoration: st.text_decoration,
        link: dom.enclosing_link(node).is_some(),
        decos: decos.to_vec(),
        spacer: 0.0,
        image: None,
        direct: false,
    }
}

struct Collect<'a> {
    dom: &'a DomTree,
    styles: &'a StyleTree,
    intrinsics: &'a crate::engine::layout::engine::IntrinsicSizes,
}

impl Collect<'_> {
    fn collect(
        &mut self,
        node: NodeId,
        spans: &mut Vec<RichSpan>,
        decos: &mut Vec<InlineDeco>,
        open: &[u16],
        saw_break: &mut bool,
    ) {
        let (dom, styles) = (self.dom, self.styles);
        let Some(n) = dom.get(node) else { return };
        match &n.data {
            NodeData::Text(raw) => {
                let st = styles.get(node);
                let mut text = collapse_whitespace(raw, st.white_space);
                if collapses(styles, node) {
                    // A space after a space (or at a line start) collapses away.
                    let at_line_start = spans
                        .iter()
                        .rev()
                        .find(|s| !s.text.is_empty())
                        .is_none_or(|s| s.text.ends_with(' ') || s.text.ends_with('\n'));
                    if at_line_start {
                        text = text.trim_start_matches(' ').to_owned();
                    }
                }
                if text.is_empty() {
                    return;
                }
                let text = apply_text_transform(&text, st.text_transform).into_owned();
                spans.push(span_for(dom, styles, node, text, open));
            }
            NodeData::Element(el) => {
                if styles.get(node).display.is_none() {
                    return;
                }
                if el.tag == "img" {
                    let st = styles.get(node);
                    let natural = crate::engine::layout::engine::replaced_intrinsic_size(
                        el,
                        st,
                        self.intrinsics,
                        node,
                    )
                    .unwrap_or((0.0, 0.0));
                    let mut span = span_for(dom, styles, node, "\u{a0}".to_owned(), open);
                    span.image = Some(InlineImage {
                        node,
                        natural,
                        width: image_len(st.width, st.font_size),
                        height: image_len(st.height, st.font_size),
                        max_width: image_len(st.max_width, st.font_size),
                        valign: st.vertical_align,
                    });
                    spans.push(span);
                    return;
                }
                if el.tag == "br" {
                    *saw_break = true;
                    if let Some(last) = spans.last_mut()
                        && collapses(styles, last.node)
                    {
                        let trimmed = last.text.trim_end_matches(' ').len();
                        last.text.truncate(trimmed);
                    }
                    spans.push(span_for(dom, styles, node, "\n".to_owned(), open));
                    return;
                }
                let st = styles.get(node);
                let fs = st.font_size;
                let margin = |d: crate::engine::style::Dimension| match d {
                    crate::engine::style::Dimension::Length(len) => px(len, fs),
                    _ => 0.0,
                };
                let b = &st.border;
                let border = [
                    (border_width(&b.top), b.top.color.unwrap_or(st.color)),
                    (border_width(&b.right), b.right.color.unwrap_or(st.color)),
                    (border_width(&b.bottom), b.bottom.color.unwrap_or(st.color)),
                    (border_width(&b.left), b.left.color.unwrap_or(st.color)),
                ];
                let has_box =
                    !st.background_color.is_transparent() || border.iter().any(|(w, _)| *w > 0.0);
                let mut inner: Vec<u16> = open.to_vec();
                if has_box {
                    decos.push(InlineDeco {
                        background: st.background_color,
                        border,
                        padding_top: px(st.padding.top, fs),
                        padding_bottom: px(st.padding.bottom, fs),
                        font_size: fs,
                        radius: st.border_radius[0],
                    });
                    inner.push((decos.len() - 1) as u16);
                }
                let spacer = |spans: &mut Vec<RichSpan>, width: f32, decos: &[u16]| {
                    if width > 0.05 {
                        let mut span = span_for(dom, styles, node, "\u{a0}".to_owned(), decos);
                        span.spacer = width;
                        span.link = false;
                        spans.push(span);
                    }
                };
                spacer(spans, margin(st.margin.left), open);
                spacer(spans, px(st.padding.left, fs) + border[3].0, &inner);
                for child in dom.children(node) {
                    self.collect(child, spans, decos, &inner, saw_break);
                }
                spacer(spans, px(st.padding.right, fs) + border[1].0, &inner);
                spacer(spans, margin(st.margin.right), open);
            }
            _ => {}
        }
    }
}
