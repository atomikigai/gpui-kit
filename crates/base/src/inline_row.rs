use gpui::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, ContentMask, Corners, Edges, Element,
    ElementId, Font, FontWeight, GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId,
    PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextAlign, TextRun, Window, fill,
    point, prelude::FluentBuilder, px, relative, size,
};
use smallvec::SmallVec;

use crate::LayoutDirection;

/// Step back one UTF-8 character boundary from `byte_ix`.
#[inline]
fn prev_char_boundary(text: &str, mut byte_ix: usize) -> usize {
    if byte_ix == 0 {
        return 0;
    }
    byte_ix = byte_ix.min(text.len()) - 1;
    while byte_ix > 0 && !text.is_char_boundary(byte_ix) {
        byte_ix -= 1;
    }
    byte_ix
}

/// A single-line text segment painted inside an [`InlineRow`] without
/// allocating a Taffy node or `Div`.
#[derive(Clone, Debug)]
pub struct InlineRowText {
    text: SharedString,
    color: Option<Hsla>,
    font_size: Option<Pixels>,
    font_weight: Option<FontWeight>,
    width: Option<Pixels>,
    align: TextAlign,
    truncate: bool,
}

impl InlineRowText {
    /// Creates a text segment with inherited font and color.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            color: None,
            font_size: None,
            font_weight: None,
            width: None,
            align: TextAlign::Left,
            truncate: false,
        }
    }

    /// Sets the foreground color for this segment.
    pub fn with_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets an explicit font size for this segment.
    pub fn with_font_size(mut self, font_size: impl Into<Pixels>) -> Self {
        self.font_size = Some(font_size.into());
        self
    }

    /// Sets the font weight for this segment.
    pub fn with_font_weight(mut self, font_weight: FontWeight) -> Self {
        self.font_weight = Some(font_weight);
        self
    }

    /// Gives this segment a fixed slot width instead of sizing to its text.
    pub fn with_width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = Some(width.into());
        self
    }

    /// Aligns the text within its slot when a fixed or flexible width is used.
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// Truncates overflowing text with an ellipsis (`…`) instead of clipping.
    pub fn with_truncate(mut self, truncate: bool) -> Self {
        self.truncate = truncate;
        self
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn color(&self) -> Option<Hsla> {
        self.color
    }

    pub fn font_size(&self) -> Option<Pixels> {
        self.font_size
    }

    pub fn font_weight(&self) -> Option<FontWeight> {
        self.font_weight
    }

    pub fn width(&self) -> Option<Pixels> {
        self.width
    }

    pub fn align(&self) -> TextAlign {
        self.align
    }

    pub fn is_truncated(&self) -> bool {
        self.truncate
    }
}

impl FluentBuilder for InlineRowText {}

/// A single-line pill/badge painted directly inside an [`InlineRow`] without a
/// Taffy layout node.
#[derive(Clone, Debug)]
pub struct InlineRowBadge {
    text: SharedString,
    color: Option<Hsla>,
    bg: Option<Hsla>,
    border_color: Option<Hsla>,
    border_width: Pixels,
    font_size: Option<Pixels>,
    font_weight: Option<FontWeight>,
    padding_x: Pixels,
    padding_y: Pixels,
    radius: Pixels,
    max_width: Option<Pixels>,
}

impl InlineRowBadge {
    /// Creates an unstyled badge segment carrying `text`.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            color: None,
            bg: None,
            border_color: None,
            border_width: px(0.),
            font_size: None,
            font_weight: None,
            padding_x: px(0.),
            padding_y: px(0.),
            radius: px(0.),
            max_width: None,
        }
    }

    pub fn with_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_bg(mut self, bg: Hsla) -> Self {
        self.bg = Some(bg);
        self
    }

    pub fn with_border(mut self, width: impl Into<Pixels>, color: Hsla) -> Self {
        self.border_width = width.into();
        self.border_color = Some(color);
        self
    }

    pub fn with_font_size(mut self, font_size: impl Into<Pixels>) -> Self {
        self.font_size = Some(font_size.into());
        self
    }

    pub fn with_font_weight(mut self, font_weight: FontWeight) -> Self {
        self.font_weight = Some(font_weight);
        self
    }

    pub fn with_padding(mut self, x: impl Into<Pixels>, y: impl Into<Pixels>) -> Self {
        self.padding_x = x.into();
        self.padding_y = y.into();
        self
    }

    pub fn with_radius(mut self, radius: impl Into<Pixels>) -> Self {
        self.radius = radius.into();
        self
    }

    pub fn with_max_width(mut self, max_width: impl Into<Pixels>) -> Self {
        self.max_width = Some(max_width.into());
        self
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn color(&self) -> Option<Hsla> {
        self.color
    }

    pub fn bg(&self) -> Option<Hsla> {
        self.bg
    }

    pub fn border_color(&self) -> Option<Hsla> {
        self.border_color
    }

    pub fn border_width(&self) -> Pixels {
        self.border_width
    }

    pub fn font_size(&self) -> Option<Pixels> {
        self.font_size
    }

    pub fn font_weight(&self) -> Option<FontWeight> {
        self.font_weight
    }

    pub fn padding_x(&self) -> Pixels {
        self.padding_x
    }

    pub fn padding_y(&self) -> Pixels {
        self.padding_y
    }

    pub fn radius(&self) -> Pixels {
        self.radius
    }

    pub fn max_width(&self) -> Option<Pixels> {
        self.max_width
    }
}

impl FluentBuilder for InlineRowBadge {}

enum RowSlot {
    Text { segment: InlineRowText, flex: bool },
    Badge(InlineRowBadge),
    FixedElement { width: Pixels, element: AnyElement },
    Spacer,
    Space(Pixels),
}

#[doc(hidden)]
pub struct InlineRowPrepaintState(Vec<PreparedSlot>);

enum PreparedSlot {
    Text {
        bounds: Bounds<Pixels>,
        origin: Point<Pixels>,
        line_height: Pixels,
        needs_clip: bool,
        shaped: ShapedLine,
    },
    Badge {
        bounds: Bounds<Pixels>,
        bg: Option<Hsla>,
        border_color: Option<Hsla>,
        border_width: Pixels,
        radius: Pixels,
        text_origin: Point<Pixels>,
        line_height: Pixels,
        needs_clip: bool,
        shaped: ShapedLine,
    },
    Element(AnyElement),
}

/// A single-node horizontal row for fixed-height single-line rows (sidebars,
/// lists, toolbars, table-like rows) that lays out its items with arithmetic
/// instead of allocating a Taffy node per child.
///
/// Unstyled by default: wrap it in a styled container for backgrounds, hover
/// states, borders, or click handlers.
pub struct InlineRow {
    gap: Pixels,
    height: Option<Pixels>,
    padding: Edges<Pixels>,
    slots: SmallVec<[RowSlot; 8]>,
}

/// Creates a new [`InlineRow`].
pub fn inline_row() -> InlineRow {
    InlineRow::new()
}

impl InlineRow {
    /// Creates an empty [`InlineRow`] with zero gap and padding.
    pub fn new() -> Self {
        Self {
            gap: px(0.),
            height: None,
            padding: Edges::default(),
            slots: SmallVec::new(),
        }
    }

    /// Sets the horizontal gap inserted between adjacent items.
    pub fn with_gap(mut self, gap: impl Into<Pixels>) -> Self {
        self.gap = gap.into();
        self
    }

    /// Sets an explicit row height. When unset, the row fills its parent height.
    pub fn with_height(mut self, height: impl Into<Pixels>) -> Self {
        self.height = Some(height.into());
        self
    }

    /// Sets inner padding around the row's items.
    pub fn with_padding(mut self, padding: Edges<Pixels>) -> Self {
        self.padding = padding;
        self
    }

    /// Appends a natural-width (or explicit `.with_width`) single-line text item.
    pub fn text(mut self, segment: InlineRowText) -> Self {
        self.slots.push(RowSlot::Text {
            segment,
            flex: false,
        });
        self
    }

    /// Appends a flexible single-line text item that fills remaining row width.
    pub fn text_flex(mut self, segment: InlineRowText) -> Self {
        self.slots.push(RowSlot::Text {
            segment,
            flex: true,
        });
        self
    }

    /// Appends a pill/badge painted directly without a Taffy node.
    pub fn badge(mut self, badge: InlineRowBadge) -> Self {
        self.slots.push(RowSlot::Badge(badge));
        self
    }

    /// Appends an arbitrary child element given a fixed horizontal slot width.
    pub fn fixed(mut self, width: impl Into<Pixels>, element: impl IntoElement) -> Self {
        self.slots.push(RowSlot::FixedElement {
            width: width.into(),
            element: element.into_any_element(),
        });
        self
    }

    /// Appends a flexible spacer that absorbs remaining horizontal space.
    pub fn spacer(mut self) -> Self {
        self.slots.push(RowSlot::Spacer);
        self
    }

    /// Appends a fixed-width empty gap.
    pub fn space(mut self, width: impl Into<Pixels>) -> Self {
        self.slots.push(RowSlot::Space(width.into()));
        self
    }

    pub fn gap(&self) -> Pixels {
        self.gap
    }

    pub fn height(&self) -> Option<Pixels> {
        self.height
    }

    pub fn padding(&self) -> Edges<Pixels> {
        self.padding
    }
}

impl Default for InlineRow {
    fn default() -> Self {
        Self::new()
    }
}

fn shape_with_optional_truncate(
    text: SharedString,
    font: Font,
    font_size: Pixels,
    color: Hsla,
    max_width: Option<Pixels>,
    truncate: bool,
    window: &Window,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.clone(), font_size, &[run], None);
    let Some(limit) = max_width else {
        return shaped;
    };
    if !truncate || shaped.width() <= limit || text.is_empty() {
        return shaped;
    }
    let ell_run = TextRun {
        len: "…".len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let ellipsis_width = window
        .text_system()
        .shape_line(SharedString::new_static("…"), font_size, &[ell_run], None)
        .width();
    let target = (limit - ellipsis_width).max(px(0.));
    let mut cut = shaped.closest_index_for_x(target).min(text.len());
    while cut > 0 && shaped.x_for_index(cut) > target {
        cut = prev_char_boundary(&text, cut);
    }
    let mut truncated = String::with_capacity(cut + "…".len());
    truncated.push_str(&text[..cut]);
    truncated.push('…');
    let truncated_run = TextRun {
        len: truncated.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(truncated.into(), font_size, &[truncated_run], None)
}

impl Element for InlineRow {
    type RequestLayoutState = ();
    type PrepaintState = InlineRowPrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.flex_grow = 1.0;
        style.flex_shrink = 1.0;
        style.size.width = relative(1.).into();
        style.size.height = match self.height {
            Some(height) => height.into(),
            None => relative(1.).into(),
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if self.slots.is_empty() {
            return InlineRowPrepaintState(Vec::new());
        }

        let base_text_style = window.text_style();
        let rem_size = window.rem_size();
        let base_font = base_text_style.font();
        let base_color = base_text_style.color;
        let base_font_size = base_text_style.font_size.to_pixels(rem_size);
        let is_rtl = LayoutDirection::global(cx).is_rtl();

        let inner_left = bounds.origin.x + self.padding.left;
        let inner_top = bounds.origin.y + self.padding.top;
        let inner_width = (bounds.size.width - self.padding.left - self.padding.right).max(px(0.));
        let inner_height =
            (bounds.size.height - self.padding.top - self.padding.bottom).max(px(0.));

        let slot_count = self.slots.len();
        let total_gaps = if slot_count > 1 {
            self.gap * (slot_count - 1) as f32
        } else {
            px(0.)
        };

        // Pass 1: measure non-flex items and count flex slots.
        enum Measured {
            Text {
                shaped: ShapedLine,
                line_height: Pixels,
                align: TextAlign,
                width: Pixels,
            },
            FlexText {
                segment: InlineRowText,
            },
            Badge {
                badge: InlineRowBadge,
                shaped: ShapedLine,
                line_height: Pixels,
                width: Pixels,
            },
            Element {
                width: Pixels,
                element: AnyElement,
            },
            FlexSpacer,
            Space(Pixels),
        }

        let mut measured = Vec::with_capacity(slot_count);
        let mut fixed_sum = total_gaps;
        let mut flex_count = 0usize;

        for slot in self.slots.drain(..) {
            match slot {
                RowSlot::Text { segment, flex } if flex => {
                    flex_count += 1;
                    measured.push(Measured::FlexText { segment });
                }
                RowSlot::Text { segment, flex: _ } => {
                    let font_size = segment.font_size.unwrap_or(base_font_size);
                    let line_height = base_text_style
                        .line_height
                        .to_pixels(font_size.into(), rem_size);
                    let color = segment.color.unwrap_or(base_color);
                    let font = match segment.font_weight {
                        Some(weight) if weight != base_font.weight => Font {
                            weight,
                            ..base_font.clone()
                        },
                        _ => base_font.clone(),
                    };
                    let shaped = shape_with_optional_truncate(
                        segment.text,
                        font,
                        font_size,
                        color,
                        segment.width,
                        segment.truncate,
                        window,
                    );
                    let width = segment.width.unwrap_or_else(|| shaped.width());
                    fixed_sum += width;
                    measured.push(Measured::Text {
                        shaped,
                        line_height,
                        align: segment.align,
                        width,
                    });
                }
                RowSlot::Badge(badge) => {
                    let font_size = badge.font_size.unwrap_or(base_font_size);
                    let line_height = base_text_style
                        .line_height
                        .to_pixels(font_size.into(), rem_size);
                    let color = badge.color.unwrap_or(base_color);
                    let font = match badge.font_weight {
                        Some(weight) if weight != base_font.weight => Font {
                            weight,
                            ..base_font.clone()
                        },
                        _ => base_font.clone(),
                    };
                    let max_text_w = badge
                        .max_width
                        .map(|w| (w - badge.padding_x * 2.).max(px(0.)));
                    let shaped = shape_with_optional_truncate(
                        badge.text.clone(),
                        font,
                        font_size,
                        color,
                        max_text_w,
                        max_text_w.is_some(),
                        window,
                    );
                    let width = (shaped.width() + badge.padding_x * 2.)
                        .min(badge.max_width.unwrap_or(Pixels::MAX));
                    fixed_sum += width;
                    measured.push(Measured::Badge {
                        badge,
                        shaped,
                        line_height,
                        width,
                    });
                }
                RowSlot::FixedElement { width, element } => {
                    fixed_sum += width;
                    measured.push(Measured::Element { width, element });
                }
                RowSlot::Spacer => {
                    flex_count += 1;
                    measured.push(Measured::FlexSpacer);
                }
                RowSlot::Space(width) => {
                    fixed_sum += width;
                    measured.push(Measured::Space(width));
                }
            }
        }

        let flex_width = if flex_count > 0 {
            ((inner_width - fixed_sum) / flex_count as f32).max(px(0.))
        } else {
            px(0.)
        };

        // Pass 2: assign positions with pure arithmetic (mirroring in RTL).
        let mut cursor = px(0.);
        let mut prepared = Vec::with_capacity(slot_count);

        for (ix, item) in measured.into_iter().enumerate() {
            if ix > 0 {
                cursor += self.gap;
            }
            let slot_x = |rel_x: Pixels, width: Pixels| {
                if is_rtl {
                    inner_left + inner_width - rel_x - width
                } else {
                    inner_left + rel_x
                }
            };
            match item {
                Measured::Text {
                    shaped,
                    line_height,
                    align,
                    width,
                } => {
                    let x = slot_x(cursor, width);
                    let slot_bounds = Bounds::new(point(x, inner_top), size(width, inner_height));
                    let text_w = shaped.width();
                    let text_x = match (align, is_rtl) {
                        (TextAlign::Center, _) => x + (width - text_w) * 0.5,
                        (TextAlign::Right, false) | (TextAlign::Left, true) => x + width - text_w,
                        (TextAlign::Left, false) | (TextAlign::Right, true) => x,
                    };
                    let text_y = inner_top + (inner_height - line_height) * 0.5;
                    let needs_clip = text_w > width || text_x < x;
                    prepared.push(PreparedSlot::Text {
                        bounds: slot_bounds,
                        origin: point(text_x, text_y),
                        line_height,
                        needs_clip,
                        shaped,
                    });
                    cursor += width;
                }
                Measured::FlexText { segment } => {
                    let width = flex_width;
                    let font_size = segment.font_size.unwrap_or(base_font_size);
                    let line_height = base_text_style
                        .line_height
                        .to_pixels(font_size.into(), rem_size);
                    let color = segment.color.unwrap_or(base_color);
                    let font = match segment.font_weight {
                        Some(weight) if weight != base_font.weight => Font {
                            weight,
                            ..base_font.clone()
                        },
                        _ => base_font.clone(),
                    };
                    let shaped = shape_with_optional_truncate(
                        segment.text,
                        font,
                        font_size,
                        color,
                        Some(width),
                        segment.truncate,
                        window,
                    );
                    let x = slot_x(cursor, width);
                    let slot_bounds = Bounds::new(point(x, inner_top), size(width, inner_height));
                    let text_w = shaped.width();
                    let text_x = match (segment.align, is_rtl) {
                        (TextAlign::Center, _) => x + (width - text_w) * 0.5,
                        (TextAlign::Right, false) | (TextAlign::Left, true) => x + width - text_w,
                        (TextAlign::Left, false) | (TextAlign::Right, true) => x,
                    };
                    let text_y = inner_top + (inner_height - line_height) * 0.5;
                    let needs_clip = text_w > width || text_x < x;
                    prepared.push(PreparedSlot::Text {
                        bounds: slot_bounds,
                        origin: point(text_x, text_y),
                        line_height,
                        needs_clip,
                        shaped,
                    });
                    cursor += width;
                }
                Measured::Badge {
                    badge,
                    shaped,
                    line_height,
                    width,
                } => {
                    let x = slot_x(cursor, width);
                    let badge_h = (line_height + badge.padding_y * 2.).min(inner_height);
                    let badge_y = inner_top + (inner_height - badge_h) * 0.5;
                    let badge_bounds = Bounds::new(point(x, badge_y), size(width, badge_h));
                    let text_x = x + badge.padding_x;
                    let text_y = badge_y + (badge_h - line_height) * 0.5;
                    let inner_w = (width - badge.padding_x * 2.).max(px(0.));
                    let needs_clip = shaped.width() > inner_w;
                    prepared.push(PreparedSlot::Badge {
                        bounds: badge_bounds,
                        bg: badge.bg,
                        border_color: badge.border_color,
                        border_width: badge.border_width,
                        radius: badge.radius,
                        text_origin: point(text_x, text_y),
                        line_height,
                        needs_clip,
                        shaped,
                    });
                    cursor += width;
                }
                Measured::Element { width, mut element } => {
                    let x = slot_x(cursor, width);
                    let measured_size = element.layout_as_root(
                        size(
                            AvailableSpace::Definite(width),
                            AvailableSpace::Definite(inner_height),
                        ),
                        window,
                        cx,
                    );
                    let el_y = inner_top + (inner_height - measured_size.height).max(px(0.)) * 0.5;
                    element.prepaint_at(point(x, el_y), window, cx);
                    prepared.push(PreparedSlot::Element(element));
                    cursor += width;
                }
                Measured::FlexSpacer => {
                    cursor += flex_width;
                }
                Measured::Space(width) => {
                    cursor += width;
                }
            }
        }

        InlineRowPrepaintState(prepared)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for slot in prepaint.0.iter_mut() {
                match slot {
                    PreparedSlot::Text {
                        bounds,
                        origin,
                        line_height,
                        needs_clip,
                        shaped,
                    } => {
                        if shaped.text.is_empty() {
                            continue;
                        }
                        if *needs_clip {
                            window.with_content_mask(
                                Some(ContentMask { bounds: *bounds }),
                                |window| {
                                    let _ = shaped.paint(
                                        *origin,
                                        *line_height,
                                        TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                },
                            );
                        } else {
                            let _ = shaped.paint(
                                *origin,
                                *line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                    PreparedSlot::Badge {
                        bounds,
                        bg,
                        border_color,
                        border_width,
                        radius,
                        text_origin,
                        line_height,
                        needs_clip,
                        shaped,
                    } => {
                        let bg_fill = bg.unwrap_or_else(gpui::transparent_black);
                        if bg.is_some() || (border_color.is_some() && *border_width > px(0.)) {
                            if let Some(border_color) =
                                border_color.filter(|_| *border_width > px(0.))
                            {
                                window.paint_quad(PaintQuad {
                                    bounds: *bounds,
                                    corner_radii: Corners::all(*radius),
                                    background: bg_fill.into(),
                                    border_widths: Edges::all(*border_width),
                                    border_color,
                                    border_style: BorderStyle::default(),
                                });
                            } else {
                                window.paint_quad(fill(*bounds, bg_fill).corner_radii(*radius));
                            }
                        }
                        if !shaped.text.is_empty() {
                            if *needs_clip {
                                window.with_content_mask(
                                    Some(ContentMask { bounds: *bounds }),
                                    |window| {
                                        let _ = shaped.paint(
                                            *text_origin,
                                            *line_height,
                                            TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    },
                                );
                            } else {
                                let _ = shaped.paint(
                                    *text_origin,
                                    *line_height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                    PreparedSlot::Element(element) => {
                        element.paint(window, cx);
                    }
                }
            }
        });
    }
}
