//! Immutable `DisplayList` intermediate representation inspired by WebKit's
//! `WebCore/platform/graphics/displaylists`.

use std::sync::Arc;

use crate::engine::dom::{DomTree, NodeData, NodeId, NodeState, serialize_outer_html};
use crate::engine::layout::{LayoutState, Rect};
use crate::engine::style::{
    BackgroundImage, BackgroundRepeat, BackgroundSize, BorderSide, BoxShadow, Color, Dimension,
    Display, Edges, FontStyle, GradientStop, ObjectFit, StyleTree, TextAlign, TextDecoration,
    Visibility, WhiteSpace,
};
use rustc_hash::FxHashMap;

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA8 pixels ready for fast `tiny_skia::PixmapRef` blitting.
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Debug, Default)]
pub struct PaintResources {
    pub images: FxHashMap<NodeId, Arc<DecodedImage>>,
    pub svgs: FxHashMap<NodeId, Arc<str>>,
    pub bg_images: FxHashMap<NodeId, Arc<DecodedImage>>,
    pub bg_svgs: FxHashMap<NodeId, Arc<str>>,
    pub focused_node: Option<NodeId>,
    pub highlights: Vec<HighlightBox>,
}

#[derive(Clone, Debug)]
pub struct HighlightBox {
    pub rect: Rect,
    pub label: String,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormControlKind {
    TextInput,
    PasswordInput,
    TextArea,
    Checkbox,
    Radio,
    Button,
    Select,
}

#[derive(Clone, Debug)]
pub enum DisplayItem {
    SolidRect {
        rect: Rect,
        color: Color,
        radii: [f32; 4],
        is_fixed: bool,
    },
    LinearGradient {
        rect: Rect,
        angle_deg: f32,
        stops: Vec<GradientStop>,
        radii: [f32; 4],
        is_fixed: bool,
    },
    RadialGradient {
        rect: Rect,
        stops: Vec<GradientStop>,
        radii: [f32; 4],
        is_fixed: bool,
    },
    BoxShadow {
        rect: Rect,
        shadow: BoxShadow,
        radii: [f32; 4],
        is_fixed: bool,
    },
    Border {
        rect: Rect,
        sides: Edges<BorderSide>,
        fallback_color: Color,
        radii: [f32; 4],
        is_fixed: bool,
    },
    TextRun {
        rect: Rect,
        text: String,
        font_family: String,
        font_size: f32,
        font_weight: u16,
        font_style: FontStyle,
        line_height: f32,
        letter_spacing: f32,
        color: Color,
        align: TextAlign,
        decoration: TextDecoration,
        white_space: WhiteSpace,
        text_shadow: Option<BoxShadow>,
        is_fixed: bool,
    },
    /// A paragraph of inline content (see `crate::engine::layout::inline`).
    RichText {
        rect: Rect,
        text: Arc<crate::engine::layout::RichText>,
        is_fixed: bool,
    },
    PushClip {
        rect: Rect,
        radii: [f32; 4],
        is_fixed: bool,
    },
    PopClip,
    Image {
        rect: Rect,
        image: Arc<DecodedImage>,
        object_fit: ObjectFit,
        radii: [f32; 4],
        is_fixed: bool,
    },
    Svg {
        rect: Rect,
        xml: Arc<str>,
        is_fixed: bool,
    },
    BackgroundImage {
        rect: Rect,
        image: Arc<DecodedImage>,
        position: [Dimension; 2],
        size: BackgroundSize,
        repeat: BackgroundRepeat,
        radii: [f32; 4],
        is_fixed: bool,
    },
    BackgroundSvg {
        rect: Rect,
        xml: Arc<str>,
        position: [Dimension; 2],
        size: BackgroundSize,
        repeat: BackgroundRepeat,
        radii: [f32; 4],
        is_fixed: bool,
    },
    FormControl {
        rect: Rect,
        kind: FormControlKind,
        value: String,
        placeholder: String,
        checked: bool,
        focused: bool,
        color: Color,
        bg_color: Color,
        border_color: Color,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        radii: [f32; 4],
        is_fixed: bool,
    },
    HighlightOverlay {
        rect: Rect,
        label: String,
        color: Color,
    },
}

#[derive(Clone, Debug, Default)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    pub content_width: f32,
    pub content_height: f32,
    pub canvas_color: Color,
}

impl DisplayList {
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Builds a flat, stacking-order-sorted [`DisplayList`] from DOM + Style + Layout.
pub fn build_display_list(
    dom: &DomTree,
    styles: &StyleTree,
    layout: &LayoutState,
    resources: &PaintResources,
) -> DisplayList {
    // Canvas background follows CSS spec: body background if html is transparent, else white.
    let mut canvas_color = Color::WHITE;
    if let Some(html) = dom.document_element() {
        let hbg = styles.get(html).background_color;
        if !hbg.is_transparent() {
            canvas_color = hbg;
        }
    }
    if let Some(body) = dom.body() {
        let bbg = styles.get(body).background_color;
        if !bbg.is_transparent() {
            canvas_color = bbg;
        }
    }

    // Fast-path pre-scan: skip stacking-context HashMap/Vec sort and parent-chain transform/clip
    // walks completely when no node in the document uses z-index, CSS transforms, or clipping.
    let mut has_nonzero_z = false;
    let mut has_any_transform = false;
    let mut has_any_clip = false;
    for &nid in &layout.ordered_nodes {
        let st = styles.get(nid);
        if st.z_index.is_some_and(|z| z != 0) {
            has_nonzero_z = true;
        }
        let tr = st.transform;
        if tr.translate_x.abs() > 1e-4
            || tr.translate_y.abs() > 1e-4
            || (tr.scale_x - 1.0).abs() > 1e-4
            || (tr.scale_y - 1.0).abs() > 1e-4
        {
            has_any_transform = true;
        }
        if layout.box_of(nid).is_some_and(|g| g.clips_overflow) {
            has_any_clip = true;
        }
    }

    let sorted_nodes: Vec<NodeId> = if has_nonzero_z {
        // Sort laid-out nodes by CSS 2.1 Appendix E stacking context order so children of a
        // `z-index` container paint on top of their own container instead of behind it.
        let node_ord: FxHashMap<NodeId, usize> = layout
            .ordered_nodes
            .iter()
            .enumerate()
            .map(|(ord, &nid)| (nid, ord))
            .collect();
        let mut paint_order: Vec<(Vec<(i32, usize)>, NodeId)> = layout
            .ordered_nodes
            .iter()
            .enumerate()
            .filter_map(|(ord, &nid)| {
                let _geom = layout.box_of(nid)?;
                let key = stacking_context_key(dom, styles, &node_ord, nid, ord);
                Some((key, nid))
            })
            .collect();
        paint_order.sort_by(|a, b| a.0.cmp(&b.0));
        paint_order.into_iter().map(|(_, nid)| nid).collect()
    } else {
        Vec::new()
    };
    let ordered_slice: &[NodeId] = if has_nonzero_z {
        &sorted_nodes
    } else {
        &layout.ordered_nodes
    };

    let mut items = Vec::with_capacity(ordered_slice.len() * 2);
    let mut inline_by_owner: rustc_hash::FxHashMap<NodeId, Vec<usize>> =
        rustc_hash::FxHashMap::default();
    for (index, ib) in layout.inline_boxes.iter().enumerate() {
        inline_by_owner.entry(ib.owner).or_default().push(index);
    }

    // CSS paint order (Appendix E), simplified: backgrounds and borders of
    // blocks first, then inline content (text, images, inline-blocks) of the
    // whole page, then positioned boxes. An image that overflows its block thus
    // stays above the next block's background, as in Chrome.
    let mut content_items: Vec<DisplayItem> = Vec::new();
    let mut positioned_items: Vec<DisplayItem> = Vec::new();
    for &nid in ordered_slice {
        let start = items.len();
        let Some(node) = dom.get(nid) else {
            continue;
        };
        let Some(geom) = layout.box_of(nid) else {
            continue;
        };
        let st = styles.get(nid);
        if st.visibility != Visibility::Visible || st.opacity <= 0.001 || geom.border_box.is_empty()
        {
            continue;
        }
        let opacity = st.opacity;
        let apply_alpha = |c: Color| -> Color {
            if opacity >= 0.999 {
                c
            } else {
                Color::rgba(c.r, c.g, c.b, (f32::from(c.a) * opacity).round() as u8)
            }
        };

        let xform = if has_any_transform {
            effective_transform(dom, styles, layout, nid)
        } else {
            Affine2D::IDENTITY
        };
        let border_box = xform.apply_rect(geom.border_box);
        let content_box = xform.apply_rect(geom.content_box);
        let scale_factor = xform.font_scale();

        // If an ancestor clips overflow, check for nearest clipping element
        let clip_rect = if has_any_clip {
            find_ancestor_clip(dom, styles, layout, nid, has_any_transform)
        } else {
            None
        };
        if let Some((cr, cradii, cfixed)) = clip_rect {
            items.push(DisplayItem::PushClip {
                rect: cr,
                radii: cradii,
                is_fixed: cfixed,
            });
        }

        match &node.data {
            NodeData::Element(el) => {
                if st.display == Display::TableCell
                    && let Some(row) = node.parent
                    && styles.get(row).display == Display::TableRow
                    && layout.box_of(row).is_none()
                {
                    // The table grid flattens rows and row groups. Paint their
                    // colors through the originating cells, leaving spacing clear.
                    let group = dom.node(row).parent.filter(|&id| {
                        matches!(
                            styles.get(id).display,
                            Display::TableRowGroup
                                | Display::TableHeaderGroup
                                | Display::TableFooterGroup
                        ) && layout.box_of(id).is_none()
                    });
                    for layer in group.into_iter().chain(std::iter::once(row)) {
                        let layer_style = styles.get(layer);
                        let color = layer_style.background_color;
                        if layer_style.visibility == Visibility::Visible && !color.is_transparent()
                        {
                            items.push(DisplayItem::SolidRect {
                                rect: border_box,
                                color: apply_alpha(color),
                                radii: [0.0; 4],
                                is_fixed: geom.is_fixed,
                            });
                        }
                    }
                }

                // 1. Drop box shadows
                for shadow in &st.box_shadows {
                    if !shadow.inset {
                        let mut sh = shadow.clone();
                        sh.color = apply_alpha(sh.color);
                        items.push(DisplayItem::BoxShadow {
                            rect: border_box,
                            shadow: sh,
                            radii: st.border_radius,
                            is_fixed: geom.is_fixed,
                        });
                    }
                }

                // 2. Background color & gradient
                if !st.background_color.is_transparent() {
                    items.push(DisplayItem::SolidRect {
                        rect: border_box,
                        color: apply_alpha(st.background_color),
                        radii: st.border_radius,
                        is_fixed: geom.is_fixed,
                    });
                }
                match &st.background_image {
                    BackgroundImage::LinearGradient { angle_deg, stops } => {
                        items.push(DisplayItem::LinearGradient {
                            rect: border_box,
                            angle_deg: *angle_deg,
                            stops: stops.to_vec(),
                            radii: st.border_radius,
                            is_fixed: geom.is_fixed,
                        });
                    }
                    BackgroundImage::RadialGradient { stops } => {
                        items.push(DisplayItem::RadialGradient {
                            rect: border_box,
                            stops: stops.to_vec(),
                            radii: st.border_radius,
                            is_fixed: geom.is_fixed,
                        });
                    }
                    BackgroundImage::Url(_) => {
                        if let Some(img) = resources.bg_images.get(&nid) {
                            items.push(DisplayItem::BackgroundImage {
                                rect: border_box,
                                image: Arc::clone(img),
                                position: st.background_position,
                                size: st.background_size,
                                repeat: st.background_repeat,
                                radii: st.border_radius,
                                is_fixed: geom.is_fixed,
                            });
                        } else if let Some(svg) = resources.bg_svgs.get(&nid) {
                            items.push(DisplayItem::BackgroundSvg {
                                rect: border_box,
                                xml: Arc::clone(svg),
                                position: st.background_position,
                                size: st.background_size,
                                repeat: st.background_repeat,
                                radii: st.border_radius,
                                is_fixed: geom.is_fixed,
                            });
                        }
                    }
                    BackgroundImage::None => {}
                }

                // 3. Borders
                let has_border = st.border.top.width > 0.0
                    || st.border.right.width > 0.0
                    || st.border.bottom.width > 0.0
                    || st.border.left.width > 0.0;
                if has_border {
                    items.push(DisplayItem::Border {
                        rect: border_box,
                        sides: st.border,
                        fallback_color: apply_alpha(st.color),
                        radii: st.border_radius,
                        is_fixed: geom.is_fixed,
                    });
                }

                // 3b. Pseudo-element `::before` generated content
                if let Some(before) = styles.before(nid)
                    && let Some(ref text) = before.content
                    && !text.is_empty()
                {
                    let transformed =
                        crate::engine::layout::apply_text_transform(text, before.text_transform)
                            .into_owned();
                    items.push(DisplayItem::TextRun {
                        rect: content_box,
                        text: transformed,
                        font_family: before.font_family.clone(),
                        font_size: before.font_size,
                        font_weight: before.font_weight,
                        font_style: before.font_style,
                        line_height: before.effective_line_height(),
                        letter_spacing: before.letter_spacing,
                        color: apply_alpha(before.color),
                        align: TextAlign::Start,
                        decoration: before.text_decoration,
                        white_space: before.white_space,
                        text_shadow: before.text_shadow.clone(),
                        is_fixed: geom.is_fixed,
                    });
                }

                // 4. List marker bullet for `<li>`
                if el.tag == "li" && !st.list_style_none {
                    let bullet_size = (st.font_size * 0.34).clamp(4.0, 7.0);
                    let bx = border_box.x - bullet_size * 2.4;
                    let by = border_box.y + st.effective_line_height() * 0.5 - bullet_size * 0.5;
                    items.push(DisplayItem::SolidRect {
                        rect: Rect::new(bx, by, bullet_size, bullet_size),
                        color: apply_alpha(st.color),
                        radii: [bullet_size * 0.5; 4],
                        is_fixed: geom.is_fixed,
                    });
                }

                // 5. Replaced elements: img, canvas, svg, form controls
                match el.tag.as_str() {
                    "img" | "canvas" => {
                        if let Some(img) = resources.images.get(&nid) {
                            items.push(DisplayItem::Image {
                                rect: content_box,
                                image: Arc::clone(img),
                                object_fit: st.object_fit,
                                radii: st.border_radius,
                                is_fixed: geom.is_fixed,
                            });
                        } else if let Some(svg) = resources.svgs.get(&nid) {
                            items.push(DisplayItem::Svg {
                                rect: content_box,
                                xml: Arc::clone(svg),
                                is_fixed: geom.is_fixed,
                            });
                        } else if el.tag == "img"
                            && let Some(alt) = el.attr("alt")
                            && !alt.is_empty()
                        {
                            items.push(DisplayItem::TextRun {
                                rect: content_box,
                                text: alt.to_owned(),
                                font_family: st.font_family.clone(),
                                font_size: st.font_size.min(13.0),
                                font_weight: 400,
                                font_style: FontStyle::Normal,
                                line_height: st.effective_line_height(),
                                letter_spacing: 0.0,
                                color: Color::rgb(110, 118, 129),
                                align: TextAlign::Start,
                                decoration: TextDecoration::None,
                                white_space: WhiteSpace::Normal,
                                text_shadow: None,
                                is_fixed: geom.is_fixed,
                            });
                        }
                    }
                    "svg" => {
                        let raw_xml = resources
                            .svgs
                            .get(&nid)
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| serialize_outer_html(dom, nid));
                        let resolved_color = apply_alpha(st.color);
                        let hex = format!(
                            "#{:02x}{:02x}{:02x}",
                            resolved_color.r, resolved_color.g, resolved_color.b
                        );
                        let mut xml =
                            normalize_html5_svg_xml(&raw_xml.replace("currentColor", &hex));
                        if !xml.contains("xmlns=") {
                            xml = xml.replacen(
                                "<svg",
                                "<svg xmlns=\"http://www.w3.org/2000/svg\"",
                                1,
                            );
                        }
                        if opacity < 0.999 && !xml.contains("opacity=") {
                            xml =
                                xml.replacen("<svg", &format!("<svg opacity=\"{opacity:.2}\""), 1);
                        }
                        items.push(DisplayItem::Svg {
                            rect: border_box,
                            xml: Arc::from(xml),
                            is_fixed: geom.is_fixed,
                        });
                    }
                    "input" | "textarea" | "select" => {
                        let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
                        let kind = if el.tag == "textarea" {
                            FormControlKind::TextArea
                        } else if el.tag == "select" {
                            FormControlKind::Select
                        } else {
                            match ty.as_str() {
                                "password" => FormControlKind::PasswordInput,
                                "checkbox" => FormControlKind::Checkbox,
                                "radio" => FormControlKind::Radio,
                                "submit" | "button" | "reset" => FormControlKind::Button,
                                _ => FormControlKind::TextInput,
                            }
                        };
                        let value = if el.tag == "select" {
                            let val = el.effective_value();
                            if !val.is_empty() {
                                val.to_owned()
                            } else {
                                dom.descendants(nid)
                                    .into_iter()
                                    .find(|&cid| {
                                        dom.node(cid)
                                            .as_element()
                                            .is_some_and(|e| e.tag == "option")
                                    })
                                    .map(|cid| dom.text_content(cid).trim().to_owned())
                                    .unwrap_or_default()
                            }
                        } else {
                            el.effective_value().to_owned()
                        };
                        let focused = resources.focused_node == Some(nid)
                            || node.state.contains(NodeState::FOCUS);
                        let border_color = if focused {
                            Color::rgb(79, 140, 255)
                        } else {
                            st.border.top.color.unwrap_or(Color::rgb(130, 140, 160))
                        };
                        items.push(DisplayItem::FormControl {
                            rect: border_box,
                            kind,
                            value,
                            placeholder: el.attr("placeholder").unwrap_or("").to_owned(),
                            checked: el.checked || node.state.contains(NodeState::CHECKED),
                            focused,
                            color: apply_alpha(st.color),
                            bg_color: apply_alpha(st.background_color),
                            border_color,
                            font_size: st.font_size * scale_factor,
                            font_weight: st.font_weight,
                            text_align: st.text_align,
                            radii: st.border_radius,
                            is_fixed: geom.is_fixed,
                        });
                    }
                    _ => {}
                }
            }
            NodeData::Text(_) => {
                if let Some(text) = layout.text_strings.get(&nid)
                    && !text.is_empty()
                {
                    let indent = st.text_indent * scale_factor;
                    let text_rect = if indent.abs() > 1e-3 {
                        Rect::new(
                            border_box.x + indent,
                            border_box.y,
                            border_box.width,
                            border_box.height,
                        )
                    } else {
                        border_box
                    };
                    items.push(DisplayItem::TextRun {
                        rect: text_rect,
                        text: text.clone(),
                        font_family: st.font_family.clone(),
                        font_size: st.font_size * scale_factor,
                        font_weight: st.font_weight,
                        font_style: st.font_style,
                        line_height: if st.line_height_is_normal() {
                            -1.0
                        } else {
                            st.effective_line_height() * scale_factor
                        },
                        letter_spacing: st.letter_spacing * scale_factor,
                        color: apply_alpha(st.color),
                        align: st.text_align,
                        decoration: st.text_decoration,
                        white_space: st.white_space,
                        text_shadow: st.text_shadow.clone(),
                        is_fixed: geom.is_fixed,
                    });
                }
            }
            _ => {}
        }

        if clip_rect.is_some() {
            items.push(DisplayItem::PopClip);
        }

        for &index in inline_by_owner.get(&nid).map_or(&[][..], Vec::as_slice) {
            let ib = &layout.inline_boxes[index];
            let clip = ib.text.spans.first().and_then(|span| {
                find_ancestor_clip(dom, styles, layout, span.node, has_any_transform)
            });
            if let Some((cr, cradii, cfixed)) = clip {
                items.push(DisplayItem::PushClip {
                    rect: cr,
                    radii: cradii,
                    is_fixed: cfixed,
                });
            }
            items.push(DisplayItem::RichText {
                rect: ib.rect,
                text: ib.text.clone(),
                is_fixed: geom.is_fixed,
            });
            if clip.is_some() {
                items.push(DisplayItem::PopClip);
            }
        }

        let emitted: Vec<DisplayItem> = items.drain(start..).collect();
        if emitted.is_empty() {
            continue;
        }
        match paint_layer(dom, styles, nid) {
            Layer::Positioned => positioned_items.extend(emitted),
            Layer::Atomic => content_items.extend(emitted),
            Layer::Block => {
                // Split this node's items into box decoration and content, each
                // keeping the clips around it.
                let mut clips: Vec<DisplayItem> = Vec::new();
                for item in emitted {
                    match item {
                        DisplayItem::PushClip { .. } => {
                            items.push(item.clone());
                            content_items.push(item.clone());
                            clips.push(item);
                        }
                        DisplayItem::PopClip => {
                            items.push(DisplayItem::PopClip);
                            content_items.push(DisplayItem::PopClip);
                            clips.pop();
                        }
                        DisplayItem::TextRun { .. }
                        | DisplayItem::RichText { .. }
                        | DisplayItem::Image { .. }
                        | DisplayItem::Svg { .. }
                        | DisplayItem::FormControl { .. } => content_items.push(item),
                        other => items.push(other),
                    }
                }
            }
        }
    }
    items.extend(content_items);
    items.extend(positioned_items);

    for hl in &resources.highlights {
        items.push(DisplayItem::HighlightOverlay {
            rect: hl.rect,
            label: hl.label.clone(),
            color: hl.color,
        });
    }

    DisplayList {
        items,
        content_width: layout.content_width,
        content_height: layout.content_height,
        canvas_color,
    }
}

#[derive(Clone, Copy)]
struct Affine2D {
    sx: f32,
    sy: f32,
    tx: f32,
    ty: f32,
}

impl Affine2D {
    const IDENTITY: Self = Self {
        sx: 1.0,
        sy: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    #[inline]
    fn is_identity(self) -> bool {
        (self.sx - 1.0).abs() < 1e-4
            && (self.sy - 1.0).abs() < 1e-4
            && self.tx.abs() < 1e-4
            && self.ty.abs() < 1e-4
    }

    #[inline]
    fn compose(outer: Self, inner: Self) -> Self {
        Self {
            sx: outer.sx * inner.sx,
            sy: outer.sy * inner.sy,
            tx: outer.sx * inner.tx + outer.tx,
            ty: outer.sy * inner.ty + outer.ty,
        }
    }

    #[inline]
    fn apply_rect(self, r: Rect) -> Rect {
        if self.is_identity() {
            return r;
        }
        let x0 = r.x * self.sx + self.tx;
        let y0 = r.y * self.sy + self.ty;
        let x1 = (r.x + r.width) * self.sx + self.tx;
        let y1 = (r.y + r.height) * self.sy + self.ty;
        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }

    #[inline]
    fn font_scale(self) -> f32 {
        if self.is_identity() {
            1.0
        } else {
            ((self.sx.abs() + self.sy.abs()) * 0.5).clamp(0.1, 10.0)
        }
    }
}

fn stacking_context_key(
    dom: &DomTree,
    styles: &StyleTree,
    node_ord: &FxHashMap<NodeId, usize>,
    nid: NodeId,
    ord: usize,
) -> Vec<(i32, usize)> {
    let mut ancestors: Vec<(i32, usize)> = Vec::new();
    let mut cur = dom.get(nid).and_then(|n| n.parent);
    while let Some(pid) = cur {
        if let Some(pnode) = dom.get(pid) {
            if matches!(pnode.data, NodeData::Element(_))
                && let Some(z) = styles.get(pid).z_index
                && z != 0
            {
                let pord = node_ord.get(&pid).copied().unwrap_or(0);
                ancestors.push((z, pord));
            }
            cur = pnode.parent;
        } else {
            break;
        }
    }
    ancestors.reverse();
    let is_element = dom
        .get(nid)
        .is_some_and(|n| matches!(n.data, NodeData::Element(_)));
    if is_element
        && let Some(z) = styles.get(nid).z_index
        && z != 0
    {
        ancestors.push((z, ord));
        ancestors.push((i32::MIN, ord));
    } else {
        ancestors.push((0, ord));
    }
    ancestors
}

fn effective_transform(
    dom: &DomTree,
    styles: &StyleTree,
    layout: &LayoutState,
    nid: NodeId,
) -> Affine2D {
    let mut chain = [Affine2D::IDENTITY; 16];
    let mut count = 0usize;
    // Text nodes inherit their parent's ComputedStyle Arc, so they never carry an own transform.
    let mut cur = match dom.get(nid) {
        Some(n) if matches!(n.data, NodeData::Text(_)) => n.parent,
        Some(_) => Some(nid),
        None => None,
    };
    while let Some(id) = cur {
        let tr = styles.get(id).transform;
        let has_xform = tr.translate_x.abs() > 1e-4
            || tr.translate_y.abs() > 1e-4
            || (tr.scale_x - 1.0).abs() > 1e-4
            || (tr.scale_y - 1.0).abs() > 1e-4;
        if has_xform && let Some(g) = layout.box_of(id) {
            let orig_x = g.border_box.x + g.border_box.width * tr.origin_x;
            let orig_y = g.border_box.y + g.border_box.height * tr.origin_y;
            let step = Affine2D {
                sx: tr.scale_x,
                sy: tr.scale_y,
                tx: orig_x * (1.0 - tr.scale_x) + tr.translate_x,
                ty: orig_y * (1.0 - tr.scale_y) + tr.translate_y,
            };
            if count < chain.len() {
                chain[count] = step;
                count += 1;
            }
        }
        cur = dom.get(id).and_then(|n| n.parent);
    }
    if count == 0 {
        return Affine2D::IDENTITY;
    }
    let mut acc = Affine2D::IDENTITY;
    for step in chain[..count].iter().rev() {
        acc = Affine2D::compose(acc, *step);
    }
    acc
}

enum Layer {
    /// Block-level box: its background goes under all inline content.
    Block,
    /// Inside an inline-level box (inline-block, image): painted whole with inline content.
    Atomic,
    /// Inside a positioned box: painted last.
    Positioned,
}

fn paint_layer(dom: &DomTree, styles: &StyleTree, nid: NodeId) -> Layer {
    let mut layer = Layer::Block;
    let mut cur = Some(nid);
    while let Some(id) = cur {
        let st = styles.get(id);
        if st.position != crate::engine::style::Position::Static {
            return Layer::Positioned;
        }
        if dom.node(id).as_element().is_some() && st.display.is_inline_level() {
            layer = Layer::Atomic;
        }
        cur = dom.node(id).parent;
    }
    layer
}

fn find_ancestor_clip(
    dom: &DomTree,
    styles: &StyleTree,
    layout: &LayoutState,
    nid: NodeId,
    has_any_transform: bool,
) -> Option<(Rect, [f32; 4], bool)> {
    let mut cur = dom.get(nid)?.parent;
    while let Some(pid) = cur {
        if let Some(geom) = layout.box_of(pid)
            && geom.clips_overflow
            && !geom.padding_box.is_empty()
        {
            let rect = if has_any_transform {
                effective_transform(dom, styles, layout, pid).apply_rect(geom.padding_box)
            } else {
                geom.padding_box
            };
            return Some((rect, [0.0; 4], geom.is_fixed));
        }
        cur = dom.get(pid).and_then(|n| n.parent);
    }
    None
}

/// Restores SVG XML camelCase tag and attribute names lowercased by the HTML5 parser so
/// `usvg`/`resvg` applies `viewBox`, gradients, masks, and clipPaths accurately.
fn normalize_html5_svg_xml(xml: &str) -> String {
    const REPLACEMENTS: &[(&str, &str)] = &[
        ("viewbox=", "viewBox="),
        ("preserveaspectratio=", "preserveAspectRatio="),
        ("gradientunits=", "gradientUnits="),
        ("gradienttransform=", "gradientTransform="),
        ("spreadmethod=", "spreadMethod="),
        ("patternunits=", "patternUnits="),
        ("patterntransform=", "patternTransform="),
        ("clippathunits=", "clipPathUnits="),
        ("maskunits=", "maskUnits="),
        ("maskcontentunits=", "maskContentUnits="),
        ("filterunits=", "filterUnits="),
        ("stddeviation=", "stdDeviation="),
        ("<lineargradient", "<linearGradient"),
        ("</lineargradient>", "</linearGradient>"),
        ("<radialgradient", "<radialGradient"),
        ("</radialgradient>", "</radialGradient>"),
        ("<clippath", "<clipPath"),
        ("</clippath>", "</clipPath>"),
        ("<foreignobject", "<foreignObject"),
        ("</foreignobject>", "</foreignObject>"),
        ("<textpath", "<textPath"),
        ("</textpath>", "</textPath>"),
    ];
    let mut out = xml.to_owned();
    for &(from, to) in REPLACEMENTS {
        if out.contains(from) {
            out = out.replace(from, to);
        }
    }
    out
}
