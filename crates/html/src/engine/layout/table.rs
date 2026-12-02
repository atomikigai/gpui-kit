//! WebKit-inspired 2-pass auto-table column sizing solver.
//!
//! Computes realistic per-column widths respecting explicit `width` (px or %),
//! intrinsic text/replaced widths, and `colspan`, so narrow columns (`1.`, icons, `login`)
//! shrink-wrap tightly while wide content columns absorb remaining space — matching Chrome.

use crate::engine::dom::{DomTree, NodeData, NodeId};
use crate::engine::style::{Dimension, Display, Length, StyleTree};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::engine::layout::text::FontEngine;

#[derive(Clone, Copy, Debug)]
pub enum CellWidthSpec {
    FixedPx(f32),
    FlexGrow(f32),
}

/// Computes per-cell width overrides for every `td`/`th` belonging directly to `table_id`.
pub fn solve_table_cells(
    dom: &DomTree,
    styles: &StyleTree,
    fonts: &mut FontEngine,
    table_id: NodeId,
    _viewport_width: f32,
) -> FxHashMap<NodeId, CellWidthSpec> {
    let mut rows: Vec<Vec<(NodeId, usize)>> = Vec::new();
    collect_table_rows(dom, styles, table_id, &mut rows);
    if rows.is_empty() {
        return FxHashMap::default();
    }

    let mut num_cols = 0usize;
    for row in &rows {
        let cols: usize = row.iter().map(|(_, span)| *span).sum();
        num_cols = num_cols.max(cols);
    }
    if num_cols == 0 {
        return FxHashMap::default();
    }

    // Track per-column fixed width, max intrinsic width, and whether any cell has multi-word prose.
    let mut col_fixed: SmallVec<[Option<f32>; 8]> = smallvec::smallvec![None; num_cols];
    let mut col_intrinsic: SmallVec<[f32; 8]> = smallvec::smallvec![0.0; num_cols];
    let mut col_is_wide: SmallVec<[bool; 8]> = smallvec::smallvec![false; num_cols];

    for row in &rows {
        let mut col = 0usize;
        for &(cell_id, span) in row {
            if span == 1 && col < num_cols {
                let st = styles.get(cell_id);
                let pad_x = st
                    .padding
                    .left
                    .to_px_no_percent(st.font_size, 16.0, 1280.0, 800.0)
                    + st.padding
                        .right
                        .to_px_no_percent(st.font_size, 16.0, 1280.0, 800.0)
                    + st.border.left.width
                    + st.border.right.width;
                if let Dimension::Length(Length::Px(px)) = st.width {
                    let total = px + pad_x;
                    col_fixed[col] = Some(col_fixed[col].map_or(total, |old| old.max(total)));
                } else {
                    let intrinsic =
                        estimate_cell_intrinsic_width(dom, styles, fonts, cell_id) + pad_x;
                    col_intrinsic[col] = col_intrinsic[col].max(intrinsic);
                    if intrinsic > 140.0 {
                        col_is_wide[col] = true;
                    }
                }
            }
            col += span;
        }
    }

    // Determine whether this table has any narrow fixed/intrinsic columns alongside a wide column
    // (like Hacker News: `[rank ~24px] [vote 16px] [title flex-grow]` or `[logo 22px] [nav flex-grow] [login ~44px]`).
    let any_wide = col_is_wide.iter().any(|&w| w);
    let mut col_specs: SmallVec<[CellWidthSpec; 8]> = SmallVec::with_capacity(num_cols);
    for c in 0..num_cols {
        if let Some(fixed) = col_fixed[c] {
            col_specs.push(CellWidthSpec::FixedPx(fixed.max(4.0)));
        } else if any_wide && !col_is_wide[c] {
            // Shrink-wrap narrow utility columns (rank numbers, vote arrows, short right labels)
            let w = col_intrinsic[c].clamp(14.0, 160.0);
            col_specs.push(CellWidthSpec::FixedPx(w));
        } else {
            // Fluid content column gets proportional flex weight
            let weight = (col_intrinsic[c] / 100.0).clamp(1.0, 8.0);
            col_specs.push(CellWidthSpec::FlexGrow(weight));
        }
    }

    // Map each cell (respecting colspan!) to its combined width spec.
    let mut out = FxHashMap::default();
    for row in &rows {
        let mut col = 0usize;
        for &(cell_id, span) in row {
            if col >= num_cols {
                break;
            }
            let end = (col + span).min(num_cols);
            let mut fixed_sum = 0.0_f32;
            let mut grow_sum = 0.0_f32;
            for spec in &col_specs[col..end] {
                match *spec {
                    CellWidthSpec::FixedPx(px) => fixed_sum += px,
                    CellWidthSpec::FlexGrow(g) => grow_sum += g,
                }
            }
            let cell_spec = if grow_sum > 0.0 {
                CellWidthSpec::FlexGrow(grow_sum)
            } else {
                CellWidthSpec::FixedPx(fixed_sum)
            };
            out.insert(cell_id, cell_spec);
            col = end;
        }
    }
    out
}

fn collect_table_rows(
    dom: &DomTree,
    styles: &StyleTree,
    parent: NodeId,
    rows: &mut Vec<Vec<(NodeId, usize)>>,
) {
    for cid in dom.element_children(parent) {
        let st = styles.get(cid);
        match st.display {
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                collect_table_rows(dom, styles, cid, rows);
            }
            Display::TableRow => {
                let mut cells = Vec::new();
                for cell_id in dom.element_children(cid) {
                    if styles.get(cell_id).display == Display::TableCell {
                        let span = dom
                            .node(cell_id)
                            .as_element()
                            .and_then(|e| e.attr("colspan"))
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 32);
                        cells.push((cell_id, span));
                    }
                }
                if !cells.is_empty() {
                    rows.push(cells);
                }
            }
            _ => {}
        }
    }
}

fn estimate_cell_intrinsic_width(
    dom: &DomTree,
    styles: &StyleTree,
    fonts: &mut FontEngine,
    cell_id: NodeId,
) -> f32 {
    // Do not descend into nested tables when estimating outer cell intrinsic width.
    let mut text_buf = String::new();
    let mut extra_px = 0.0_f32;
    let mut has_nested_table = false;
    collect_cell_content(
        dom,
        styles,
        cell_id,
        &mut text_buf,
        &mut extra_px,
        &mut has_nested_table,
    );
    if has_nested_table {
        return 600.0;
    }
    let st = styles.get(cell_id);
    let collapsed: String = text_buf
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text_w = if collapsed.is_empty() {
        0.0
    } else {
        fonts.measure_text(&collapsed, st, None).0
    };
    (text_w + extra_px).ceil()
}

fn collect_cell_content(
    dom: &DomTree,
    styles: &StyleTree,
    nid: NodeId,
    text: &mut String,
    extra_px: &mut f32,
    has_nested_table: &mut bool,
) {
    for cid in dom.children(nid) {
        let Some(node) = dom.get(cid) else {
            continue;
        };
        match &node.data {
            NodeData::Text(t) => {
                if !text.is_empty() && !text.ends_with(' ') {
                    text.push(' ');
                }
                text.push_str(t);
            }
            NodeData::Element(el) => {
                let st = styles.get(cid);
                if st.display.is_none() {
                    continue;
                }
                if st.display == Display::Table {
                    *has_nested_table = true;
                    return;
                }
                if matches!(el.tag.as_str(), "img" | "svg" | "input") {
                    let w = match st.width {
                        Dimension::Length(Length::Px(px)) => px,
                        _ => el
                            .attr("width")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(18.0),
                    };
                    *extra_px += w + 4.0;
                } else {
                    if let Dimension::Length(Length::Px(px)) = st.width {
                        *extra_px = extra_px.max(px);
                    }
                    collect_cell_content(dom, styles, cid, text, extra_px, has_nested_table);
                }
            }
            _ => {}
        }
    }
}
