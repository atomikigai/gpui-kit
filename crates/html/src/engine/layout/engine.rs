//! Core layout engine bridging `DomTree` + `StyleTree` into `taffy 0.15` + `cosmic-text`.

use crate::engine::dom::{DirtyFlags, DomTree, NodeData, NodeId};
use crate::engine::style::values::Float;
use crate::engine::style::{
    AlignItems, BoxSizing, ComputedStyle, Dimension as CssDim, Display as CssDisplay,
    FlexDirection as CssFlexDir, FlexWrap as CssFlexWrap, GridTrack, JustifyContent as CssJustify,
    Length as CssLen, Overflow as CssOverflow, Position as CssPos, StyleTree, TextAlign,
};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use taffy::prelude::*;

use crate::engine::layout::geometry::{BoxGeometry, Rect};
use crate::engine::layout::inline::{InlineBox, RichText, build_rich_text, is_plain_inline};
use crate::engine::layout::table::CellWidthSpec;
use crate::engine::layout::text::{FontEngine, apply_text_transform, collapse_whitespace};

/// Intrinsic pixel dimensions known for replaced elements (decoded images, SVGs).
#[derive(Clone, Debug, Default)]
pub struct IntrinsicSizes {
    pub sizes: FxHashMap<NodeId, (f32, f32)>,
}

/// Resolved layout result for a page.
#[derive(Clone, Debug, Default)]
pub struct LayoutState {
    pub boxes: FxHashMap<NodeId, BoxGeometry>,
    /// Paint-order list of laid-out DOM nodes (document pre-order).
    pub ordered_nodes: Vec<NodeId>,
    /// Collapsed text stored for laid-out text nodes.
    pub text_strings: FxHashMap<NodeId, String>,
    /// Paragraphs of inline content, in document order.
    pub inline_boxes: Vec<InlineBox>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub content_width: f32,
    pub content_height: f32,
}

impl LayoutState {
    #[inline]
    pub fn box_of(&self, id: NodeId) -> Option<BoxGeometry> {
        self.boxes.get(&id).copied()
    }
}

enum LeafContext {
    Text {
        node_id: NodeId,
        text: String,
    },
    /// An anonymous paragraph of inline content inside `owner`.
    Rich {
        owner: NodeId,
        text: std::sync::Arc<RichText>,
    },
    /// `compressible`: a percentage width or max-width, so its min-content
    /// contribution is zero (CSS Sizing 3, "compressible replaced elements").
    Replaced {
        width: f32,
        height: f32,
        compressible: bool,
    },
}

/// Computes layout for `dom` using `styles`, `fonts`, and `intrinsics` inside `(vw, vh)`.
pub fn compute_layout(
    dom: &mut DomTree,
    styles: &StyleTree,
    fonts: &mut FontEngine,
    intrinsics: &IntrinsicSizes,
    viewport_width: f32,
    viewport_height: f32,
) -> LayoutState {
    let mut taffy: TaffyTree<LeafContext> = TaffyTree::new();
    let mut dom_to_taffy: FxHashMap<NodeId, taffy::NodeId> = FxHashMap::default();
    let mut taffy_to_dom: FxHashMap<taffy::NodeId, NodeId> = FxHashMap::default();
    let mut text_strings: FxHashMap<NodeId, String> = FxHashMap::default();

    let root_node = dom.document_element().unwrap_or_else(|| dom.document());
    let root_font_px = styles.get(root_node).font_size;

    // Tables are laid out as CSS grids (see `build_table_grid`); the old per-cell
    // flex solver stays only for cells outside a proper table structure.
    let table_cells: FxHashMap<NodeId, CellWidthSpec> = FxHashMap::default();

    let Some(root_taffy) = build_taffy_subtree(
        dom,
        styles,
        intrinsics,
        &table_cells,
        root_node,
        &mut taffy,
        &mut dom_to_taffy,
        &mut taffy_to_dom,
        &mut text_strings,
        root_font_px,
        viewport_width,
        viewport_height,
        true,
    ) else {
        return LayoutState {
            viewport_width,
            viewport_height,
            ..Default::default()
        };
    };

    // Ensure root spans at least viewport width.
    if let Ok(mut root_style) = taffy.style(root_taffy).cloned() {
        root_style.size.width = length(viewport_width);
        root_style.min_size.height = length(viewport_height);
        let _ = taffy.set_style(root_taffy, root_style);
    }

    let available = Size {
        width: AvailableSpace::Definite(viewport_width),
        height: AvailableSpace::MaxContent,
    };

    // Tables without a width shrink to their content, like Chrome's auto table
    // layout: measure each one (innermost first); it fills its container up to its
    // max-content width and never gets narrower than its min-content.
    let tables: Vec<(taffy::NodeId, bool)> = dom
        .descendants(dom.document())
        .into_iter()
        .rev()
        .filter(|nid| uses_table_layout(dom, styles.get(*nid), *nid))
        .filter_map(|nid| {
            let auto_width = matches!(styles.get(nid).width, CssDim::Auto);
            dom_to_taffy.get(&nid).map(|tid| (*tid, auto_width))
        })
        .collect();
    for (table, auto_width) in tables {
        let mut measure = |space: AvailableSpace| -> f32 {
            let _ = taffy.compute_layout_with_measure(
                table,
                Size {
                    width: space,
                    height: AvailableSpace::MaxContent,
                },
                |inputs, _id, context, style| measure_leaf(styles, fonts, inputs, context, style),
            );
            taffy.layout(table).map_or(0.0, |l| l.size.width)
        };
        // A table is never narrower than its content, whatever its width says.
        let min_w = measure(AvailableSpace::MinContent);
        let max_w = if auto_width {
            measure(AvailableSpace::MaxContent)
        } else {
            0.0
        };
        if let Ok(mut style) = taffy.style(table).cloned() {
            // Fill the container but stop at max-content: min(max-content, available).
            if auto_width {
                style.size.width = auto();
                style.max_size.width = length(max_w.ceil());
            }
            style.min_size.width = length(min_w.ceil());
            let _ = taffy.set_style(table, style);
        }
    }

    let _ =
        taffy.compute_layout_with_measure(root_taffy, available, |inputs, _id, context, style| {
            measure_leaf(styles, fonts, inputs, context, style)
        });

    let mut boxes = FxHashMap::default();
    let mut ordered_nodes = Vec::with_capacity(dom_to_taffy.len());
    let mut inline_boxes: Vec<InlineBox> = Vec::new();
    let mut max_w = viewport_width;
    let mut max_h = viewport_height;

    collect_geometry(
        &taffy,
        &taffy_to_dom,
        styles,
        root_taffy,
        0.0,
        0.0,
        false,
        &mut boxes,
        &mut ordered_nodes,
        &mut inline_boxes,
        &mut max_w,
        &mut max_h,
    );

    dom.clear_all_dirty(DirtyFlags::LAYOUT);
    // Link text and images inside paragraphs get their boxes now that the
    // paragraphs have their widths; images then paint and hit-test as usual.
    for ib in &mut inline_boxes {
        if ib.text.spans.iter().any(|s| s.link || s.image.is_some()) {
            let (links, images) = fonts.rich_boxes(&ib.text, ib.rect);
            ib.links = links;
            for (node, rect) in images {
                boxes.insert(
                    node,
                    BoxGeometry {
                        border_box: rect,
                        padding_box: rect,
                        content_box: rect,
                        z_index: 0,
                        is_fixed: false,
                        clips_overflow: false,
                    },
                );
                ordered_nodes.push(node);
            }
        }
    }

    LayoutState {
        boxes,
        ordered_nodes,
        text_strings,
        inline_boxes,
        viewport_width,
        viewport_height,
        content_width: max_w.ceil(),
        content_height: max_h.ceil(),
    }
}

/// Measures a text or replaced leaf for Taffy.
fn measure_leaf(
    styles: &StyleTree,
    fonts: &mut FontEngine,
    inputs: taffy::LayoutInput,
    context: Option<&mut LeafContext>,
    style: &taffy::Style,
) -> taffy::LayoutOutput {
    let context = context.map(|c| &*c);
    taffy::compute_leaf_layout(
        inputs,
        style,
        |_, _| 0.0,
        |known, available_space| {
            let Some(ctx) = context else {
                return Size::ZERO;
            };
            match ctx {
                LeafContext::Text { node_id, text } => {
                    let st = styles.get(*node_id);
                    let max_w = known.width.or(match available_space.width {
                        AvailableSpace::Definite(w) => Some(w),
                        AvailableSpace::MinContent => Some(1.0),
                        AvailableSpace::MaxContent => None,
                    });
                    let (w, h) = fonts.measure_text(text, st, max_w);
                    Size {
                        width: known.width.unwrap_or(w),
                        height: known.height.unwrap_or(h),
                    }
                }
                LeafContext::Rich { text, .. } => {
                    let max_w = known.width.or(match available_space.width {
                        AvailableSpace::Definite(w) => Some(w),
                        AvailableSpace::MinContent => Some(1.0),
                        AvailableSpace::MaxContent => None,
                    });
                    let (w, h) = fonts.measure_rich(text, max_w);
                    Size {
                        width: known.width.unwrap_or(w),
                        height: known.height.unwrap_or(h),
                    }
                }
                LeafContext::Replaced {
                    width,
                    height,
                    compressible,
                } => {
                    if *compressible
                        && known.width.is_none()
                        && matches!(available_space.width, AvailableSpace::MinContent)
                    {
                        return Size {
                            width: 0.0,
                            height: 0.0,
                        };
                    }
                    let w = known.width.unwrap_or(*width);
                    let h = known.height.unwrap_or(
                        if let Some(kw) = known.width
                            && *width > 0.0
                        {
                            kw * (*height / *width)
                        } else {
                            *height
                        },
                    );
                    Size {
                        width: w,
                        height: h,
                    }
                }
            }
        },
    )
}

/// One cell placed on the table grid (0-based, in grid lines minus one).
struct GridCell {
    node: NodeId,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
}

/// Places the cells of `table` on a grid the way HTML tables do: rows in order
/// (row groups flattened), each cell in the next free column, spanning
/// `colspan` columns and `rowspan` rows.
fn place_table_cells(dom: &DomTree, styles: &StyleTree, table: NodeId) -> (Vec<GridCell>, usize) {
    fn rows_of(dom: &DomTree, styles: &StyleTree, parent: NodeId, out: &mut Vec<NodeId>) {
        for child in dom.element_children(parent) {
            match styles.get(child).display {
                CssDisplay::TableRowGroup
                | CssDisplay::TableHeaderGroup
                | CssDisplay::TableFooterGroup => {
                    rows_of(dom, styles, child, out);
                }
                CssDisplay::TableRow => out.push(child),
                _ => {}
            }
        }
    }
    let span = |cell: NodeId, name: &str| -> usize {
        dom.node(cell)
            .as_element()
            .and_then(|e| e.attr(name))
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 64)
    };
    let mut rows = Vec::new();
    rows_of(dom, styles, table, &mut rows);
    // Cells straight under the table (`display:table` > `display:table-cell`) sit
    // in one anonymous row, as CSS builds it.
    let loose: Vec<NodeId> = dom
        .element_children(table)
        .into_iter()
        .filter(|child| styles.get(*child).display == CssDisplay::TableCell)
        .collect();
    let mut row_cells: Vec<Vec<NodeId>> = rows
        .iter()
        .map(|row| {
            dom.element_children(*row)
                .into_iter()
                .filter(|cell| styles.get(*cell).display == CssDisplay::TableCell)
                .collect()
        })
        .collect();
    if !loose.is_empty() {
        row_cells.insert(0, loose);
    }
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut cells = Vec::new();
    let mut columns = 0;
    for (r, row) in row_cells.iter().enumerate() {
        let mut c = 0;
        for &cell in row {
            let (cols, rows_spanned) = (span(cell, "colspan"), span(cell, "rowspan"));
            while taken
                .get(r)
                .and_then(|line| line.get(c))
                .copied()
                .unwrap_or(false)
            {
                c += 1;
            }
            for rr in r..r + rows_spanned {
                if taken.len() <= rr {
                    taken.resize(rr + 1, Vec::new());
                }
                if taken[rr].len() < c + cols {
                    taken[rr].resize(c + cols, false);
                }
                for cc in c..c + cols {
                    taken[rr][cc] = true;
                }
            }
            cells.push(GridCell {
                node: cell,
                row: r,
                col: c,
                rows: rows_spanned,
                cols,
            });
            c += cols;
            columns = columns.max(c);
        }
    }
    (cells, columns)
}

/// Lays a table out as a CSS grid: one track per column (fixed, percentage or
/// auto from its cells), `border-spacing` as the gap and around the edges, and
/// each cell stretched over its row with its content aligned by `vertical-align`.
#[allow(clippy::too_many_arguments)]
fn build_table_grid(
    dom: &DomTree,
    styles: &StyleTree,
    intrinsics: &IntrinsicSizes,
    table_cells: &FxHashMap<NodeId, CellWidthSpec>,
    table: NodeId,
    mut ts: taffy::Style,
    taffy: &mut TaffyTree<LeafContext>,
    dom_to_taffy: &mut FxHashMap<NodeId, taffy::NodeId>,
    taffy_to_dom: &mut FxHashMap<taffy::NodeId, NodeId>,
    text_strings: &mut FxHashMap<NodeId, String>,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<taffy::NodeId> {
    let st = styles.get(table);
    let (cells, columns) = place_table_cells(dom, styles, table);
    if cells.is_empty() {
        // No table parts inside (`<a style="display:table">text</a>`): one anonymous
        // cell, which lays out like a block.
        let mut children: SmallVec<[taffy::NodeId; 8]> = SmallVec::new();
        for child in dom.children(table) {
            if let Some(tid) = build_taffy_subtree(
                dom,
                styles,
                intrinsics,
                table_cells,
                child,
                taffy,
                dom_to_taffy,
                taffy_to_dom,
                text_strings,
                root_font_px,
                vw,
                vh,
                false,
            ) {
                children.push(tid);
            }
        }
        ts.display = taffy::Display::Flex;
        ts.flex_direction = taffy::FlexDirection::Column;
        ts.justify_content = taffy::JustifyContent::CENTER;
        let tid = taffy.new_with_children(ts, &children).ok()?;
        dom_to_taffy.insert(table, tid);
        taffy_to_dom.insert(tid, table);
        return Some(tid);
    }
    let spacing = if st.border_collapse {
        0.0
    } else {
        st.border_spacing
    };

    // Column tracks from single-column cells: the widest fixed width wins, then
    // the largest percentage; otherwise the column sizes to its content.
    let mut fixed: Vec<Option<f32>> = vec![None; columns];
    let mut percents: Vec<Option<f32>> = vec![None; columns];
    let mut maxes: Vec<Option<f32>> = vec![None; columns];
    for cell in cells.iter().filter(|cell| cell.cols == 1) {
        let cs = styles.get(cell.node);
        match cs.width {
            CssDim::Length(CssLen::Percent(p)) => {
                percents[cell.col] = Some(percents[cell.col].map_or(p, |old: f32| old.max(p)));
            }
            CssDim::Length(len) => {
                let px = len.to_px_no_percent(cs.font_size, root_font_px, vw, vh);
                let extra = if cs.box_sizing == BoxSizing::BorderBox {
                    0.0
                } else {
                    cs.padding
                        .left
                        .to_px_no_percent(cs.font_size, root_font_px, vw, vh)
                        + cs.padding
                            .right
                            .to_px_no_percent(cs.font_size, root_font_px, vw, vh)
                        + cs.border.left.width
                        + cs.border.right.width
                };
                let total = px + extra;
                fixed[cell.col] = Some(fixed[cell.col].map_or(total, |old: f32| old.max(total)));
            }
            _ => {}
        }
        if let CssDim::Length(len) = cs.max_width
            && !matches!(len, CssLen::Percent(_))
        {
            let px = len.to_px_no_percent(cs.font_size, root_font_px, vw, vh);
            maxes[cell.col] = Some(maxes[cell.col].map_or(px, |old: f32| old.max(px)));
        }
    }
    // A cell's max-width caps its column only while the table sizes to its
    // content; a table with a width spreads that width over its columns anyway.
    let auto_table = matches!(st.width, CssDim::Auto);
    ts.display = taffy::Display::Grid;
    ts.grid_template_columns = (0..columns)
        // A column is never narrower than its content: a width is a wish that
        // min-content overrides, as in Chrome's auto table layout.
        .map(|c| match (fixed[c], percents[c]) {
            (Some(px), _) => minmax(
                MinTrackSizingFunction::min_content(),
                MaxTrackSizingFunction::from(LengthPercentage::length(px)),
            ),
            (None, Some(p)) => minmax(
                MinTrackSizingFunction::min_content(),
                MaxTrackSizingFunction::from(LengthPercentage::percent(p / 100.0)),
            ),
            (None, None) => match maxes[c] {
                Some(px) if auto_table => fit_content(LengthPercentage::length(px)),
                _ => auto(),
            },
        })
        .collect();
    ts.grid_auto_rows = vec![auto()];
    ts.gap = Size {
        width: length(spacing),
        height: length(spacing),
    };
    let add = |lp: LengthPercentage| match lp.expand() {
        taffy::style::ExpandedLengthPercentage::Length(v) => LengthPercentage::length(v + spacing),
        _ => lp,
    };
    ts.padding = taffy::Rect {
        top: add(ts.padding.top),
        right: add(ts.padding.right),
        bottom: add(ts.padding.bottom),
        left: add(ts.padding.left),
    };
    // Tracks start at their content size; extra width goes to auto columns.
    ts.justify_content = taffy::JustifyContent::STRETCH;
    ts.align_items = taffy::AlignItems::STRETCH;

    let mut children: SmallVec<[taffy::NodeId; 16]> = SmallVec::new();
    for cell in &cells {
        let Some(tid) = build_taffy_subtree(
            dom,
            styles,
            intrinsics,
            table_cells,
            cell.node,
            taffy,
            dom_to_taffy,
            taffy_to_dom,
            text_strings,
            root_font_px,
            vw,
            vh,
            false,
        ) else {
            continue;
        };
        if let Ok(mut cs) = taffy.style(tid).cloned() {
            let line = |start: usize, count: usize| taffy::Line {
                start: taffy::GridPlacement::from_line_index(start as i16 + 1),
                end: taffy::GridPlacement::from_span(count as u16),
            };
            cs.grid_row = line(cell.row, cell.rows);
            cs.grid_column = line(cell.col, cell.cols);
            // The track decides the width; the cell fills it. A height is a
            // minimum: the row grows to its tallest cell and every cell fills it.
            cs.size.width = auto();
            // Chrome ignores min-/max-width on cells (CSS 2.1 leaves them undefined).
            cs.max_size.width = auto();
            cs.min_size.width = auto();
            if !cs.size.height.is_auto() {
                if let Some(px) = cs.size.height.into_option() {
                    cs.min_size.height = LengthPercentageAuto::length(px);
                }
                // The row is that tall, padding and borders included (Chrome).
                cs.box_sizing = taffy::BoxSizing::BorderBox;
                cs.size.height = auto();
            }
            cs.flex_grow = 0.0;
            cs.flex_basis = auto();
            cs.align_self = Some(taffy::AlignSelf::STRETCH);
            cs.justify_self = Some(taffy::JustifySelf::STRETCH);
            let valign = styles.get(cell.node).vertical_align;
            let main = match valign {
                crate::engine::style::values::VerticalAlign::Top
                | crate::engine::style::values::VerticalAlign::Baseline => {
                    taffy::JustifyContent::FLEX_START
                }
                crate::engine::style::values::VerticalAlign::Middle => {
                    taffy::JustifyContent::CENTER
                }
                crate::engine::style::values::VerticalAlign::Bottom => {
                    taffy::JustifyContent::FLEX_END
                }
            };
            match cs.display {
                // A block cell becomes a column so its content can sit at the top,
                // middle or bottom of a taller row.
                taffy::Display::Block => {
                    cs.display = taffy::Display::Flex;
                    cs.flex_direction = taffy::FlexDirection::Column;
                    cs.justify_content = main;
                    cs.align_items = taffy::AlignItems::STRETCH;
                    let text_align = styles.get(cell.node).text_align;
                    let inline_self = match text_align.inline() {
                        TextAlign::Center => taffy::AlignSelf::CENTER,
                        TextAlign::Right => taffy::AlignSelf::FLEX_END,
                        _ => taffy::AlignSelf::FLEX_START,
                    };
                    for child in taffy.children(tid).unwrap_or_default() {
                        let Some(child_dom) = taffy_to_dom.get(&child).copied() else {
                            continue;
                        };
                        let child_st = styles.get(child_dom);
                        // Inline-level boxes keep their size and follow text-align.
                        let inline = child_st.display.is_inline_level()
                            && !matches!(dom.node(child_dom).data, NodeData::Text(_));
                        let alignment = if inline {
                            Some(inline_self)
                        } else if child_st.display == CssDisplay::Table
                            && child_st.float == Float::None
                            && child_st.align_self.is_none()
                        {
                            // Cells are flex columns so vertical-align works.
                            // Preserve legacy block alignment for nested tables.
                            match text_align {
                                TextAlign::LegacyCenter => Some(taffy::AlignSelf::CENTER),
                                TextAlign::LegacyRight => Some(taffy::AlignSelf::FLEX_END),
                                TextAlign::LegacyLeft => Some(taffy::AlignSelf::FLEX_START),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        if let Some(alignment) = alignment
                            && let Ok(mut child_style) = taffy.style(child).cloned()
                        {
                            child_style.align_self = Some(alignment);
                            let _ = taffy.set_style(child, child_style);
                        }
                    }
                }
                taffy::Display::Flex if cs.flex_wrap == taffy::FlexWrap::Wrap => {
                    cs.align_content = match valign {
                        crate::engine::style::values::VerticalAlign::Middle => {
                            taffy::AlignContent::CENTER
                        }
                        crate::engine::style::values::VerticalAlign::Bottom => {
                            taffy::AlignContent::FLEX_END
                        }
                        _ => taffy::AlignContent::FLEX_START,
                    };
                }
                _ => {}
            }
            let _ = taffy.set_style(tid, cs);
        }
        children.push(tid);
    }
    let tid = taffy.new_with_children(ts, &children).ok()?;
    dom_to_taffy.insert(table, tid);
    taffy_to_dom.insert(tid, table);
    Some(tid)
}

#[allow(clippy::too_many_arguments)]
fn build_taffy_subtree(
    dom: &DomTree,
    styles: &StyleTree,
    intrinsics: &IntrinsicSizes,
    table_cells: &FxHashMap<NodeId, CellWidthSpec>,
    node_id: NodeId,
    taffy: &mut TaffyTree<LeafContext>,
    dom_to_taffy: &mut FxHashMap<NodeId, taffy::NodeId>,
    taffy_to_dom: &mut FxHashMap<taffy::NodeId, NodeId>,
    text_strings: &mut FxHashMap<NodeId, String>,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    is_root: bool,
) -> Option<taffy::NodeId> {
    let node = dom.get(node_id)?;
    let st = styles.get(node_id);

    match &node.data {
        NodeData::Comment(_) | NodeData::Doctype { .. } => None,
        NodeData::Text(raw) => {
            let collapsed = collapse_whitespace(raw, st.white_space);
            // Determine if this text node sits next to inline siblings so we preserve single
            // inter-inline spaces (CSS Text Level 3) instead of gluing words together!
            let has_prev_inline = has_adjacent_inline(dom, styles, node_id, false);
            let has_next_inline = has_adjacent_inline(dom, styles, node_id, true);
            if collapsed.trim().is_empty() {
                if !(has_prev_inline && has_next_inline) {
                    return None;
                }
                // Keep single separating space between two inline elements (e.g. `</span> <a>`)
                let text = " ".to_owned();
                text_strings.insert(node_id, text.clone());
                let ts = taffy::Style {
                    flex_shrink: 0.0,
                    ..Default::default()
                };
                let tid = taffy
                    .new_leaf_with_context(ts, LeafContext::Text { node_id, text })
                    .ok()?;
                dom_to_taffy.insert(node_id, tid);
                taffy_to_dom.insert(tid, node_id);
                return Some(tid);
            }
            let mut slice = collapsed.as_str();
            if !has_prev_inline {
                slice = slice.trim_start();
            }
            if !has_next_inline {
                slice = slice.trim_end();
            }
            let text = apply_text_transform(slice, st.text_transform).into_owned();
            text_strings.insert(node_id, text.clone());
            let ts = taffy::Style {
                flex_shrink: 1.0,
                max_size: Size {
                    width: percent(1.0),
                    height: auto(),
                },
                ..Default::default()
            };
            let tid = taffy
                .new_leaf_with_context(ts, LeafContext::Text { node_id, text })
                .ok()?;
            dom_to_taffy.insert(node_id, tid);
            taffy_to_dom.insert(tid, node_id);
            Some(tid)
        }
        NodeData::Element(el) => {
            if st.display.is_none()
                || matches!(
                    el.tag.as_str(),
                    "head"
                        | "title"
                        | "meta"
                        | "link"
                        | "style"
                        | "script"
                        | "noscript"
                        | "template"
                )
            {
                return None;
            }

            // Replaced elements: img, svg, input, textarea, select, hr
            if let Some((iw, ih)) = replaced_intrinsic_size(el, st, intrinsics, node_id) {
                let mut ts = convert_style(st, root_font_px, vw, vh, is_root);
                let has_aspect = matches!(el.tag.as_str(), "img" | "svg") && iw > 0.0 && ih > 0.0;
                if has_aspect && ts.aspect_ratio.is_none() {
                    ts.aspect_ratio = Some(iw / ih);
                }
                let width_auto = matches!(st.width, CssDim::Auto);
                let height_auto = matches!(st.height, CssDim::Auto);
                let has_max_h = !matches!(st.max_height, CssDim::Auto);
                let has_max_w = !matches!(st.max_width, CssDim::Auto);
                let flex_sized_width = st.flex_grow > 0.0 || !matches!(st.flex_basis, CssDim::Auto);
                if width_auto && height_auto {
                    if has_aspect && has_max_h {
                        // Let Taffy clamp height by `max-height` and derive width from `aspect_ratio`.
                        ts.size.height = length(ih);
                    } else if has_aspect && has_max_w {
                        // Let Taffy clamp width by `max-width` and derive height from `aspect_ratio`.
                        ts.size.width = length(iw);
                    } else {
                        if !flex_sized_width {
                            ts.size.width = length(iw);
                        }
                        ts.size.height = length(ih);
                    }
                } else if width_auto && !has_aspect && !flex_sized_width {
                    ts.size.width = length(iw);
                } else if height_auto && !has_aspect {
                    ts.size.height = length(ih);
                }
                let tid = taffy
                    .new_leaf_with_context(
                        ts,
                        LeafContext::Replaced {
                            width: iw,
                            height: ih,
                            compressible: matches!(st.width, CssDim::Length(CssLen::Percent(_)))
                                || matches!(st.max_width, CssDim::Length(CssLen::Percent(_))),
                        },
                    )
                    .ok()?;
                dom_to_taffy.insert(node_id, tid);
                taffy_to_dom.insert(tid, node_id);
                return Some(tid);
            }

            let mut ts = convert_style(st, root_font_px, vw, vh, is_root);

            if uses_table_layout(dom, st, node_id) {
                return build_table_grid(
                    dom,
                    styles,
                    intrinsics,
                    table_cells,
                    node_id,
                    ts,
                    taffy,
                    dom_to_taffy,
                    taffy_to_dom,
                    text_strings,
                    root_font_px,
                    vw,
                    vh,
                );
            }

            // Table layout mapping onto Taffy Flex rows/columns using our 2-pass column solver
            match st.display {
                CssDisplay::Table
                | CssDisplay::TableRowGroup
                | CssDisplay::TableHeaderGroup
                | CssDisplay::TableFooterGroup => {
                    ts.display = taffy::Display::Flex;
                    ts.flex_direction = taffy::FlexDirection::Column;
                    if st.display != CssDisplay::Table {
                        ts.size.width = percent(1.0);
                    }
                }
                CssDisplay::TableRow => {
                    ts.display = taffy::Display::Flex;
                    ts.flex_direction = taffy::FlexDirection::Row;
                    ts.size.width = percent(1.0);
                    ts.align_items = taffy::AlignItems::FLEX_START;
                }
                CssDisplay::TableCell => {
                    ts.display = taffy::Display::Block;
                    match table_cells.get(&node_id).copied() {
                        Some(CellWidthSpec::FixedPx(px)) => {
                            ts.size.width = length(px);
                            ts.flex_grow = 0.0;
                            ts.flex_shrink = 0.0;
                        }
                        Some(CellWidthSpec::FlexGrow(g)) => {
                            ts.flex_grow = g;
                            ts.flex_shrink = 1.0;
                            ts.flex_basis = length(0.0);
                        }
                        None => {
                            ts.flex_grow = 1.0;
                            ts.flex_basis = length(0.0);
                        }
                    }
                }
                _ => {}
            }

            let mut child_tids: SmallVec<[taffy::NodeId; 8]> = SmallVec::new();
            let mut has_inline_children = false;
            let mut has_block_children = false;

            // Inline content of a block container flows as paragraphs (one
            // anonymous leaf per run between block children) when it is all plain.
            if (matches!(
                st.display,
                CssDisplay::Block
                    | CssDisplay::ListItem
                    | CssDisplay::TableCell
                    | CssDisplay::InlineBlock
            ) || holds_blocks(dom, styles, node_id))
                && el.tag != "button"
            {
                let children: Vec<NodeId> = dom.children(node_id).collect();
                let inline_child = |c: NodeId| match &dom.node(c).data {
                    NodeData::Text(t) => !t.trim().is_empty(),
                    NodeData::Element(e) => {
                        let cst = styles.get(c);
                        !cst.display.is_none()
                            && (cst.display.is_inline_level() || e.tag == "br")
                            && !holds_blocks(dom, styles, c)
                    }
                    _ => false,
                };
                let any_inline = children.iter().any(|&c| inline_child(c));
                let all_plain = children
                    .iter()
                    .all(|&c| !inline_child(c) || is_plain_inline(dom, styles, c));
                if any_inline && all_plain {
                    let mut run: Vec<NodeId> = Vec::new();
                    let flush =
                        |run: &mut Vec<NodeId>,
                         taffy: &mut TaffyTree<LeafContext>,
                         child_tids: &mut SmallVec<[taffy::NodeId; 8]>| {
                            if run.is_empty() {
                                return;
                            }
                            if let Some(text) =
                                build_rich_text(dom, styles, intrinsics, node_id, run)
                                && let Ok(tid) = taffy.new_leaf_with_context(
                                    taffy::Style::default(),
                                    LeafContext::Rich {
                                        owner: node_id,
                                        text: std::sync::Arc::new(text),
                                    },
                                )
                            {
                                child_tids.push(tid);
                            }
                            run.clear();
                        };
                    for cid in children {
                        let plain_inline = match &dom.node(cid).data {
                            NodeData::Text(_) | NodeData::Comment(_) => true,
                            NodeData::Element(e) => {
                                let cst = styles.get(cid);
                                cst.display.is_none()
                                    || ((cst.display.is_inline_level() || e.tag == "br")
                                        && !holds_blocks(dom, styles, cid))
                            }
                            _ => false,
                        };
                        if plain_inline {
                            run.push(cid);
                            continue;
                        }
                        flush(&mut run, taffy, &mut child_tids);
                        if let Some(ctid) = build_taffy_subtree(
                            dom,
                            styles,
                            intrinsics,
                            table_cells,
                            cid,
                            taffy,
                            dom_to_taffy,
                            taffy_to_dom,
                            text_strings,
                            root_font_px,
                            vw,
                            vh,
                            false,
                        ) {
                            child_tids.push(ctid);
                        }
                    }
                    flush(&mut run, taffy, &mut child_tids);
                    if ts.display != taffy::Display::Grid {
                        ts.display = taffy::Display::Block;
                    }
                    let child_tids = wrap_floats(styles, taffy, taffy_to_dom, child_tids);
                    let tid = taffy.new_with_children(ts, &child_tids).ok()?;
                    dom_to_taffy.insert(node_id, tid);
                    taffy_to_dom.insert(tid, node_id);
                    return Some(tid);
                }
            }

            for cid in dom.children(node_id) {
                // HTML5 `<picture>` is a transparent source-selection wrapper (`display: contents`
                // in Blink), so promote its children directly into the parent formatting context
                // allowing `img { max-height: 100% }` to resolve against the real containing block.
                let is_transparent_picture = dom
                    .get(cid)
                    .and_then(crate::engine::dom::Node::as_element)
                    .is_some_and(|e| e.tag == "picture")
                    && !styles.get(cid).display.is_none();
                let mut children_to_visit: SmallVec<[NodeId; 4]> = SmallVec::new();
                if is_transparent_picture {
                    for gcid in dom.children(cid) {
                        children_to_visit.push(gcid);
                    }
                } else {
                    children_to_visit.push(cid);
                }
                for visit_id in children_to_visit {
                    if let Some(cnode) = dom.get(visit_id) {
                        match &cnode.data {
                            NodeData::Text(t) if !t.trim().is_empty() => has_inline_children = true,
                            NodeData::Element(_) => {
                                let cst = styles.get(visit_id);
                                if !cst.display.is_none() {
                                    if cst.display.is_inline_level()
                                        && !holds_blocks(dom, styles, visit_id)
                                    {
                                        has_inline_children = true;
                                    } else {
                                        has_block_children = true;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(ctid) = build_taffy_subtree(
                        dom,
                        styles,
                        intrinsics,
                        table_cells,
                        visit_id,
                        taffy,
                        dom_to_taffy,
                        taffy_to_dom,
                        text_strings,
                        root_font_px,
                        vw,
                        vh,
                        false,
                    ) {
                        child_tids.push(ctid);
                    }
                }
            }

            // If an element is inline-level WITHOUT block children, or a block/table-cell containing
            // only inline children (like <p>, <a>, <li>, <button>, <td><span class="pagetop">...),
            // use row-wrapping Flex so inline runs flow side-by-side and wrap cleanly like Chrome!
            // IMPORTANT: an `inline-block` containing block children establishes a Block Formatting
            // Context (CSS 2.1) so its block children stretch to its full width instead of shrinking!
            // An inline box holding blocks (`<font><p>…</p></font>`) is split around
            // them in CSS: lay it out as a block so the blocks stack.
            let inline_row = (st.display == CssDisplay::Inline && !has_block_children)
                || (st.display == CssDisplay::InlineBlock && !has_block_children)
                || (matches!(
                    st.display,
                    CssDisplay::Block | CssDisplay::ListItem | CssDisplay::TableCell
                ) && has_inline_children
                    && !has_block_children
                    && (child_tids.len() > 1
                        || matches!(st.text_align.inline(), TextAlign::Center | TextAlign::Right)));
            if inline_row {
                ts.display = taffy::Display::Flex;
                ts.flex_direction = taffy::FlexDirection::Row;
                ts.flex_wrap = taffy::FlexWrap::Wrap;
                ts.align_items = taffy::AlignItems::BASELINE;
                match st.text_align.inline() {
                    TextAlign::Center => {
                        ts.justify_content = taffy::JustifyContent::CENTER;
                    }
                    TextAlign::Right => {
                        ts.justify_content = taffy::JustifyContent::FLEX_END;
                    }
                    _ => {}
                }
                if matches!(st.display, CssDisplay::Inline | CssDisplay::InlineBlock)
                    && matches!(st.width, CssDim::Auto)
                {
                    ts.size.width = auto();
                    // Shrink-to-fit: never wider than the line it sits on.
                    if matches!(st.max_width, CssDim::Auto) {
                        ts.max_size.width = percent(1.0);
                    }
                    if st.align_self.is_none() {
                        ts.align_self = Some(match st.text_align.inline() {
                            TextAlign::Center => taffy::AlignSelf::CENTER,
                            TextAlign::Right => taffy::AlignSelf::FLEX_END,
                            _ => taffy::AlignSelf::FLEX_START,
                        });
                    }
                }
            } else if matches!(
                st.display,
                CssDisplay::Block
                    | CssDisplay::ListItem
                    | CssDisplay::InlineBlock
                    | CssDisplay::Inline
            ) && has_inline_children
                && has_block_children
            {
                // Keep Stretch so block children stay constrained to the container width and wrap cleanly,
                // while inline children align via align_self.
                ts.display = taffy::Display::Flex;
                ts.flex_direction = taffy::FlexDirection::Column;
                ts.align_items = taffy::AlignItems::STRETCH;
            }

            // Button text centering
            if el.tag == "button"
                && matches!(st.display, CssDisplay::InlineBlock | CssDisplay::Inline)
            {
                ts.display = taffy::Display::Flex;
                ts.flex_direction = taffy::FlexDirection::Row;
                ts.justify_content = taffy::JustifyContent::CENTER;
                ts.align_items = taffy::AlignItems::CENTER;
            }

            let child_tids = if inline_row {
                child_tids
            } else {
                wrap_floats(styles, taffy, taffy_to_dom, child_tids)
            };
            let tid = taffy.new_with_children(ts, &child_tids).ok()?;
            dom_to_taffy.insert(node_id, tid);
            taffy_to_dom.insert(tid, node_id);
            Some(tid)
        }
        NodeData::Document | NodeData::ShadowRoot { .. } => {
            let mut child_tids: SmallVec<[taffy::NodeId; 4]> = SmallVec::new();
            for cid in dom.children(node_id) {
                if let Some(ctid) = build_taffy_subtree(
                    dom,
                    styles,
                    intrinsics,
                    table_cells,
                    cid,
                    taffy,
                    dom_to_taffy,
                    taffy_to_dom,
                    text_strings,
                    root_font_px,
                    vw,
                    vh,
                    false,
                ) {
                    child_tids.push(ctid);
                }
            }
            let ts = taffy::Style {
                display: taffy::Display::Block,
                ..Default::default()
            };
            let tid = taffy.new_with_children(ts, &child_tids).ok()?;
            dom_to_taffy.insert(node_id, tid);
            taffy_to_dom.insert(tid, node_id);
            Some(tid)
        }
    }
}

/// An inline element holding blocks (`<font><p>…</p></font>`): CSS splits it
/// into blocks, so its parent sees a block.
fn holds_blocks(dom: &DomTree, styles: &StyleTree, node: NodeId) -> bool {
    styles.get(node).display == CssDisplay::Inline
        && dom.children(node).any(|c| {
            dom.node(c).as_element().is_some() && {
                let d = styles.get(c).display;
                !d.is_none() && !d.is_inline_level()
            }
        })
}

/// Floats side by side: each run of consecutive floated children goes into an
/// anonymous wrapping row, left floats in order from the left and right floats
/// from the right, like mail's `<table align="left">` columns. What follows the
/// run starts below it (content does not flow around floats).
fn wrap_floats(
    styles: &StyleTree,
    taffy: &mut TaffyTree<LeafContext>,
    taffy_to_dom: &FxHashMap<taffy::NodeId, NodeId>,
    children: SmallVec<[taffy::NodeId; 8]>,
) -> SmallVec<[taffy::NodeId; 8]> {
    let float_of = |tid: &taffy::NodeId| {
        taffy_to_dom
            .get(tid)
            .map_or(Float::None, |dom| styles.get(*dom).float)
    };
    if !children.iter().any(|c| float_of(c) != Float::None) {
        return children;
    }
    let mut out: SmallVec<[taffy::NodeId; 8]> = SmallVec::new();
    let mut run: Vec<taffy::NodeId> = Vec::new();
    let flush = |run: &mut Vec<taffy::NodeId>,
                 out: &mut SmallVec<[taffy::NodeId; 8]>,
                 taffy: &mut TaffyTree<LeafContext>| {
        if run.is_empty() {
            return;
        }
        let mut lefts: Vec<taffy::NodeId> = run
            .iter()
            .copied()
            .filter(|c| float_of(c) == Float::Left)
            .collect();
        let rights: Vec<taffy::NodeId> = run
            .iter()
            .copied()
            .filter(|c| float_of(c) == Float::Right)
            .rev()
            .collect();
        if let Some(first) = rights.first()
            && let Ok(mut style) = taffy.style(*first).cloned()
        {
            style.margin.left = LengthPercentageAuto::auto();
            let _ = taffy.set_style(*first, style);
        }
        lefts.extend(rights);
        let row = taffy::Style {
            display: taffy::Display::Flex,
            flex_direction: taffy::FlexDirection::Row,
            flex_wrap: taffy::FlexWrap::Wrap,
            align_items: taffy::AlignItems::FLEX_START,
            size: Size {
                width: percent(1.0),
                height: auto(),
            },
            ..Default::default()
        };
        for child in &lefts {
            if let Ok(mut style) = taffy.style(*child).cloned() {
                style.flex_shrink = 0.0;
                let _ = taffy.set_style(*child, style);
            }
        }
        if let Ok(tid) = taffy.new_with_children(row, &lefts) {
            out.push(tid);
        }
        run.clear();
    };
    for child in children {
        if float_of(&child) != Float::None {
            run.push(child);
        } else {
            flush(&mut run, &mut out, taffy);
            out.push(child);
        }
    }
    flush(&mut run, &mut out, taffy);
    out
}

fn uses_table_layout(dom: &DomTree, style: &ComputedStyle, node: NodeId) -> bool {
    // A floated HTML table with display:inline still lays out its rows as a
    // table. Email templates use this combination for side-by-side columns.
    style.display == CssDisplay::Table
        || (style.display == CssDisplay::Inline
            && style.float != Float::None
            && dom
                .node(node)
                .as_element()
                .is_some_and(|el| el.tag == "table"))
}

/// Returns true if `node_id` has an adjacent sibling (prev when `forward == false`, next when `true`)
/// that is an inline-level element or non-empty text node.
fn has_adjacent_inline(dom: &DomTree, styles: &StyleTree, node_id: NodeId, forward: bool) -> bool {
    let mut cur = if forward {
        dom.node(node_id).next_sibling
    } else {
        dom.node(node_id).prev_sibling
    };
    while let Some(sib) = cur {
        if let Some(node) = dom.get(sib) {
            match &node.data {
                NodeData::Comment(_) => {}
                NodeData::Text(t) => {
                    if !t.trim().is_empty() {
                        return true;
                    }
                }
                NodeData::Element(_) => {
                    let st = styles.get(sib);
                    if !st.display.is_none() {
                        return st.float == Float::None && st.display.is_inline_level();
                    }
                }
                _ => return false,
            }
        }
        cur = if forward {
            dom.node(sib).next_sibling
        } else {
            dom.node(sib).prev_sibling
        };
    }
    false
}

pub(crate) fn replaced_intrinsic_size(
    el: &crate::engine::dom::ElementData,
    st: &ComputedStyle,
    intrinsics: &IntrinsicSizes,
    node_id: NodeId,
) -> Option<(f32, f32)> {
    match el.tag.as_str() {
        "img" => {
            if let Some(&(w, h)) = intrinsics.sizes.get(&node_id) {
                Some((w.max(1.0), h.max(1.0)))
            } else {
                // Not loaded (blocked or broken): only the size the markup declares.
                let w = el
                    .attr("width")
                    .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                    .unwrap_or(0.0);
                let h = el
                    .attr("height")
                    .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                    .unwrap_or(0.0);
                Some((w, h))
            }
        }
        "svg" => {
            if let Some(&(w, h)) = intrinsics.sizes.get(&node_id) {
                Some((w.max(1.0), h.max(1.0)))
            } else {
                let vb = parse_svg_viewbox(el.attr("viewbox").or_else(|| el.attr("viewBox")));
                let attr_w = el
                    .attr("width")
                    .and_then(|s| parse_svg_attr_len(s, st.font_size));
                let attr_h = el
                    .attr("height")
                    .and_then(|s| parse_svg_attr_len(s, st.font_size));
                let (w, h) = match (attr_w, attr_h, vb) {
                    (Some(w), Some(h), _) => (w, h),
                    (Some(w), None, Some((vw, vh))) if vw > 0.0 => (w, w * (vh / vw)),
                    (None, Some(h), Some((vw, vh))) if vh > 0.0 => (h * (vw / vh), h),
                    (None, None, Some((vw, vh))) => (vw, vh),
                    (Some(w), None, _) => (w, w),
                    (None, Some(h), _) => (h, h),
                    (None, None, None) => (32.0, 32.0),
                };
                Some((w.max(0.0), h.max(0.0)))
            }
        }
        "canvas" => {
            let w = el
                .attr("width")
                .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                .unwrap_or(300.0);
            let h = el
                .attr("height")
                .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                .unwrap_or(150.0);
            Some((w.max(1.0), h.max(1.0)))
        }
        "input" => {
            let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
            match ty.as_str() {
                "checkbox" | "radio" => Some((16.0, 16.0)),
                "submit" | "button" | "reset" => {
                    let label = el.attr("value").unwrap_or("Submit");
                    let w = (label.len() as f32 * st.font_size * 0.6 + 24.0).max(64.0);
                    Some((w, st.font_size + 14.0))
                }
                _ => Some((220.0, (st.font_size * 1.4 + 14.0).max(32.0))),
            }
        }
        "textarea" => {
            let rows = el
                .attr("rows")
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(2)
                .clamp(1, 20);
            let cols = el
                .attr("cols")
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(20)
                .clamp(4, 120);
            let pad_y = st
                .padding
                .top
                .to_px_no_percent(st.font_size, 16.0, 1280.0, 800.0)
                + st.padding
                    .bottom
                    .to_px_no_percent(st.font_size, 16.0, 1280.0, 800.0);
            let h = rows as f32 * st.effective_line_height() + pad_y + 4.0;
            let w = (cols as f32 * st.font_size * 0.58).max(160.0);
            Some((w, h))
        }
        "select" => Some((160.0, (st.font_size * 1.4 + 12.0).max(30.0))),
        "br" => Some((0.0, st.effective_line_height())),
        _ => None,
    }
}

fn parse_svg_viewbox(raw: Option<&str>) -> Option<(f32, f32)> {
    let s = raw?.trim();
    let mut nums = s
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse::<f32>().ok());
    let _min_x = nums.next()?;
    let _min_y = nums.next()?;
    let w = nums.next()?;
    let h = nums.next()?;
    (w > 0.0 && h > 0.0).then_some((w, h))
}

fn parse_svg_attr_len(raw: &str, font_size: f32) -> Option<f32> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix("px") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = s.strip_suffix("rem") {
        v.trim().parse::<f32>().ok().map(|n| n * 16.0)
    } else if let Some(v) = s.strip_suffix("em") {
        v.trim().parse::<f32>().ok().map(|n| n * font_size)
    } else if s.ends_with('%') {
        None
    } else {
        s.parse::<f32>().ok()
    }
}

fn convert_style(
    st: &ComputedStyle,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    is_root: bool,
) -> taffy::Style {
    let fpx = st.font_size;
    let display = match st.display {
        CssDisplay::None => taffy::Display::None,
        CssDisplay::Flex | CssDisplay::InlineFlex => taffy::Display::Flex,
        CssDisplay::Grid | CssDisplay::InlineGrid => taffy::Display::Grid,
        _ => taffy::Display::Block,
    };
    let position = match st.position {
        CssPos::Absolute | CssPos::Fixed => taffy::Position::Absolute,
        _ => taffy::Position::Relative,
    };
    let box_sizing = match st.box_sizing {
        BoxSizing::BorderBox => taffy::BoxSizing::BorderBox,
        BoxSizing::ContentBox => taffy::BoxSizing::ContentBox,
    };

    let conv_dim = |d: CssDim| -> taffy::Dimension {
        match d {
            CssDim::Auto | CssDim::MinContent | CssDim::MaxContent | CssDim::FitContent => auto(),
            CssDim::Length(CssLen::Percent(p)) => percent(p / 100.0),
            CssDim::Length(other) => length(other.to_px_no_percent(fpx, root_font_px, vw, vh)),
        }
    };
    let conv_lpa = |d: CssDim| -> LengthPercentageAuto {
        match d {
            CssDim::Auto | CssDim::MinContent | CssDim::MaxContent | CssDim::FitContent => auto(),
            CssDim::Length(CssLen::Percent(p)) => percent(p / 100.0),
            CssDim::Length(other) => length(other.to_px_no_percent(fpx, root_font_px, vw, vh)),
        }
    };
    let conv_lp = |l: CssLen| -> LengthPercentage {
        match l {
            CssLen::Percent(p) => percent(p / 100.0),
            other => length(other.to_px_no_percent(fpx, root_font_px, vw, vh)),
        }
    };

    let mut grid_template_columns: Vec<GridTemplateComponent<String>> = st
        .grid_template_columns
        .iter()
        .map(|t| match *t {
            GridTrack::Px(px) => length(px),
            GridTrack::Percent(p) => percent(p / 100.0),
            GridTrack::Fr(f) => fr(f),
            GridTrack::Auto => auto(),
            GridTrack::MinMax(min_px, max_fr) => minmax(length(min_px), fr(max_fr)),
        })
        .collect();
    if st.display == CssDisplay::Grid && grid_template_columns.is_empty() {
        // CSS Grid: an implicit single-column grid stretches across the container width so
        // `justify-items: center|end` aligns items within the full container.
        grid_template_columns.push(minmax(length(0.0), fr(1.0)));
    }
    let grid_template_rows: Vec<GridTemplateComponent<String>> = st
        .grid_template_rows
        .iter()
        .map(|t| match *t {
            GridTrack::Px(px) => length(px),
            GridTrack::Percent(p) => percent(p / 100.0),
            GridTrack::Fr(f) => fr(f),
            GridTrack::Auto => auto(),
            GridTrack::MinMax(min_px, max_fr) => minmax(length(min_px), fr(max_fr)),
        })
        .collect();

    let mut out = taffy::Style {
        display,
        position,
        box_sizing,
        overflow: taffy::Point {
            x: match st.overflow_x {
                CssOverflow::Hidden | CssOverflow::Clip => taffy::Overflow::Hidden,
                CssOverflow::Scroll | CssOverflow::Auto => taffy::Overflow::Scroll,
                CssOverflow::Visible => taffy::Overflow::Visible,
            },
            y: match st.overflow_y {
                CssOverflow::Hidden | CssOverflow::Clip => taffy::Overflow::Hidden,
                CssOverflow::Scroll | CssOverflow::Auto => taffy::Overflow::Scroll,
                CssOverflow::Visible => taffy::Overflow::Visible,
            },
        },
        size: Size {
            width: conv_dim(st.width),
            height: conv_dim(st.height),
        },
        min_size: Size {
            width: conv_lpa(st.min_width),
            height: conv_lpa(st.min_height),
        },
        max_size: Size {
            width: conv_lpa(st.max_width),
            height: conv_lpa(st.max_height),
        },
        aspect_ratio: st.aspect_ratio,
        margin: taffy::Rect {
            top: conv_lpa(st.margin.top),
            right: conv_lpa(st.margin.right),
            bottom: conv_lpa(st.margin.bottom),
            left: conv_lpa(st.margin.left),
        },
        padding: taffy::Rect {
            top: conv_lp(st.padding.top),
            right: conv_lp(st.padding.right),
            bottom: conv_lp(st.padding.bottom),
            left: conv_lp(st.padding.left),
        },
        border: taffy::Rect {
            top: length(st.border.top.width),
            right: length(st.border.right.width),
            bottom: length(st.border.bottom.width),
            left: length(st.border.left.width),
        },
        inset: taffy::Rect {
            top: conv_lpa(st.inset.top),
            right: conv_lpa(st.inset.right),
            bottom: conv_lpa(st.inset.bottom),
            left: conv_lpa(st.inset.left),
        },
        text_align: match st.text_align {
            TextAlign::LegacyLeft => taffy::TextAlign::LegacyLeft,
            TextAlign::LegacyCenter => taffy::TextAlign::LegacyCenter,
            TextAlign::LegacyRight => taffy::TextAlign::LegacyRight,
            _ => taffy::TextAlign::Auto,
        },
        flex_direction: match st.flex_direction {
            CssFlexDir::Row => taffy::FlexDirection::Row,
            CssFlexDir::RowReverse => taffy::FlexDirection::RowReverse,
            CssFlexDir::Column => taffy::FlexDirection::Column,
            CssFlexDir::ColumnReverse => taffy::FlexDirection::ColumnReverse,
        },
        flex_wrap: match st.flex_wrap {
            CssFlexWrap::NoWrap => taffy::FlexWrap::NoWrap,
            CssFlexWrap::Wrap => taffy::FlexWrap::Wrap,
            CssFlexWrap::WrapReverse => taffy::FlexWrap::WrapReverse,
        },
        justify_content: match st.justify_content {
            CssJustify::FlexStart => taffy::JustifyContent::FLEX_START,
            CssJustify::FlexEnd => taffy::JustifyContent::FLEX_END,
            CssJustify::Center => taffy::JustifyContent::CENTER,
            CssJustify::SpaceBetween => taffy::JustifyContent::SPACE_BETWEEN,
            CssJustify::SpaceAround => taffy::JustifyContent::SPACE_AROUND,
            CssJustify::SpaceEvenly => taffy::JustifyContent::SPACE_EVENLY,
            CssJustify::Stretch => taffy::JustifyContent::STRETCH,
        },
        align_items: match st.align_items {
            AlignItems::Stretch => taffy::AlignItems::STRETCH,
            AlignItems::FlexStart => taffy::AlignItems::FLEX_START,
            AlignItems::FlexEnd => taffy::AlignItems::FLEX_END,
            AlignItems::Center => taffy::AlignItems::CENTER,
            AlignItems::Baseline => taffy::AlignItems::BASELINE,
        },
        justify_items: st.justify_items.map_or(
            taffy::Style::<String>::DEFAULT.justify_items,
            |j| match j {
                AlignItems::Stretch => taffy::AlignItems::STRETCH,
                AlignItems::FlexStart => taffy::AlignItems::FLEX_START,
                AlignItems::FlexEnd => taffy::AlignItems::FLEX_END,
                AlignItems::Center => taffy::AlignItems::CENTER,
                AlignItems::Baseline => taffy::AlignItems::BASELINE,
            },
        ),
        justify_self: st.justify_self.map(|j| match j {
            AlignItems::Stretch => taffy::AlignSelf::STRETCH,
            AlignItems::FlexStart => taffy::AlignSelf::FLEX_START,
            AlignItems::FlexEnd => taffy::AlignSelf::FLEX_END,
            AlignItems::Center => taffy::AlignSelf::CENTER,
            AlignItems::Baseline => taffy::AlignSelf::BASELINE,
        }),
        align_self: st.align_self.map(|a| match a {
            AlignItems::Stretch => taffy::AlignSelf::STRETCH,
            AlignItems::FlexStart => taffy::AlignSelf::FLEX_START,
            AlignItems::FlexEnd => taffy::AlignSelf::FLEX_END,
            AlignItems::Center => taffy::AlignSelf::CENTER,
            AlignItems::Baseline => taffy::AlignSelf::BASELINE,
        }),
        flex_grow: st.flex_grow,
        flex_shrink: st.flex_shrink,
        flex_basis: conv_dim(st.flex_basis),
        gap: Size {
            width: conv_lp(st.column_gap),
            height: conv_lp(st.row_gap),
        },
        grid_template_columns,
        grid_template_rows,
        grid_row: taffy::Line {
            start: st.grid_row_start.map_or(
                taffy::GridPlacement::Auto,
                taffy::GridPlacement::from_line_index,
            ),
            end: st.grid_row_end.map_or(
                taffy::GridPlacement::Auto,
                taffy::GridPlacement::from_line_index,
            ),
        },
        grid_column: taffy::Line {
            start: st.grid_column_start.map_or(
                taffy::GridPlacement::Auto,
                taffy::GridPlacement::from_line_index,
            ),
            end: st.grid_column_end.map_or(
                taffy::GridPlacement::Auto,
                taffy::GridPlacement::from_line_index,
            ),
        },
        ..Default::default()
    };

    if is_root {
        out.size.width = length(vw);
        // CSS 2.1 / CSS Sizing: percentage height on the root element (`html { height: 100% }`)
        // resolves against the initial containing block (viewport height).
        if let CssDim::Length(CssLen::Percent(p)) = st.height {
            out.size.height = length(vh * (p / 100.0));
        }
        if let CssDim::Length(CssLen::Percent(p)) = st.min_height {
            out.min_size.height = length(vh * (p / 100.0));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_geometry(
    taffy: &TaffyTree<LeafContext>,
    taffy_to_dom: &FxHashMap<taffy::NodeId, NodeId>,
    styles: &StyleTree,
    tid: taffy::NodeId,
    parent_x: f32,
    parent_y: f32,
    parent_fixed: bool,
    boxes: &mut FxHashMap<NodeId, BoxGeometry>,
    ordered: &mut Vec<NodeId>,
    inline_boxes: &mut Vec<InlineBox>,
    max_w: &mut f32,
    max_h: &mut f32,
) {
    let Ok(layout) = taffy.layout(tid) else {
        return;
    };
    if let Some(LeafContext::Rich { owner, text }) = taffy.get_node_context(tid) {
        let rect = Rect::new(
            parent_x + layout.location.x,
            parent_y + layout.location.y,
            layout.size.width,
            layout.size.height,
        );
        if !parent_fixed {
            *max_w = max_w.max(rect.right());
            *max_h = max_h.max(rect.bottom());
        }
        inline_boxes.push(InlineBox {
            owner: *owner,
            rect,
            text: text.clone(),
            links: Vec::new(),
        });
        return;
    }
    let x = parent_x + layout.location.x;
    let y = parent_y + layout.location.y;
    let w = layout.size.width;
    let h = layout.size.height;

    let mut is_fixed = parent_fixed;
    if let Some(&dom_id) = taffy_to_dom.get(&tid) {
        let st = styles.get(dom_id);
        if st.position == CssPos::Fixed {
            is_fixed = true;
        }
        let border_box = Rect::new(x, y, w, h);
        let bl = layout.border.left;
        let bt = layout.border.top;
        let br = layout.border.right;
        let bb = layout.border.bottom;
        let padding_box = Rect::new(
            x + bl,
            y + bt,
            (w - bl - br).max(0.0),
            (h - bt - bb).max(0.0),
        );
        let pl = layout.padding.left;
        let pt = layout.padding.top;
        let pr = layout.padding.right;
        let pb = layout.padding.bottom;
        let content_box = Rect::new(
            padding_box.x + pl,
            padding_box.y + pt,
            (padding_box.width - pl - pr).max(0.0),
            (padding_box.height - pt - pb).max(0.0),
        );
        let clips_overflow = !matches!(st.overflow_x, CssOverflow::Visible)
            || !matches!(st.overflow_y, CssOverflow::Visible);

        boxes.insert(
            dom_id,
            BoxGeometry {
                border_box,
                padding_box,
                content_box,
                z_index: st.z_index.unwrap_or(0),
                is_fixed,
                clips_overflow,
            },
        );
        ordered.push(dom_id);

        if !is_fixed {
            *max_w = max_w.max(border_box.right());
            *max_h = max_h.max(border_box.bottom());
        }
    }

    if let Ok(children) = taffy.children(tid) {
        for child in children {
            collect_geometry(
                taffy,
                taffy_to_dom,
                styles,
                child,
                x,
                y,
                is_fixed,
                boxes,
                ordered,
                inline_boxes,
                max_w,
                max_h,
            );
        }
    }
}
