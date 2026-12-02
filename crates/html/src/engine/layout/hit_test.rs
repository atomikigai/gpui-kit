//! Stacking-order spatial hit testing for interactive mouse events and agent `elementFromPoint`.

use crate::engine::dom::{DomTree, NodeData, NodeId};
use crate::engine::style::{Cursor, StyleTree, Visibility};

use crate::engine::layout::engine::LayoutState;
use crate::engine::layout::geometry::HitTestResult;

/// Finds the topmost visible element at viewport coordinates `(vx, vy)` given current scroll `(sx, sy)`.
pub fn hit_test(
    dom: &DomTree,
    styles: &StyleTree,
    layout: &LayoutState,
    vx: f32,
    vy: f32,
    scroll_x: f32,
    scroll_y: f32,
) -> Option<HitTestResult> {
    // Sort candidate nodes by (z_index, document_order) and scan from topmost to bottommost.
    let mut best: Option<(i32, usize, NodeId, crate::engine::layout::geometry::Rect)> = None;

    for (order, &nid) in layout.ordered_nodes.iter().enumerate() {
        let Some(geom) = layout.box_of(nid) else {
            continue;
        };
        let st = styles.get(nid);
        if st.visibility != Visibility::Visible || st.display.is_none() || st.opacity <= 0.001 {
            continue;
        }
        let (px, py) = if geom.is_fixed {
            (vx, vy)
        } else {
            (vx + scroll_x, vy + scroll_y)
        };
        if !geom.border_box.contains(px, py) {
            continue;
        }
        // Prefer elements over bare text nodes (if a text node is hit, resolve its parent element).
        let target_id = match dom.get(nid).map(|n| &n.data) {
            Some(NodeData::Text(_)) => dom.node(nid).parent.unwrap_or(nid),
            Some(NodeData::Element(_)) => nid,
            _ => continue,
        };
        let key = (geom.z_index, order);
        if best.is_none_or(|(bz, bo, _, _)| key >= (bz, bo)) {
            let rect = layout
                .box_of(target_id)
                .map_or(geom.border_box, |g| g.border_box);
            best = Some((geom.z_index, order, target_id, rect));
        }
    }

    let (_, _, mut node_id, mut border_box) = best?;
    // Inside a paragraph, the piece of link text under the point.
    for ib in layout.inline_boxes.iter().filter(|ib| ib.owner == node_id) {
        if let Some((text_node, rect)) = ib
            .links
            .iter()
            .find(|(_, r)| r.contains(vx + scroll_x, vy + scroll_y))
        {
            node_id = dom.node(*text_node).parent.unwrap_or(*text_node);
            border_box = *rect;
            break;
        }
    }
    let link = dom.enclosing_link(node_id);
    let (link_node, link_href) = match link {
        Some((lid, href)) => (Some(lid), Some(href)),
        None => (None, None),
    };
    let el = dom.get(node_id).and_then(|n| n.as_element());
    let is_editable = el.is_some_and(|e| {
        matches!(e.tag.as_str(), "textarea")
            || (e.tag == "input"
                && !matches!(
                    e.attr("type").unwrap_or("text"),
                    "button" | "submit" | "reset" | "checkbox" | "radio" | "hidden"
                ))
    });
    let st = styles.get(node_id);
    let cursor = match st.cursor {
        Cursor::Auto => {
            if link_href.is_some()
                || el.is_some_and(|e| {
                    e.tag == "button"
                        || (e.tag == "input"
                            && matches!(
                                e.attr("type").unwrap_or("text"),
                                "button" | "submit" | "reset" | "checkbox" | "radio"
                            ))
                })
            {
                Cursor::Pointer
            } else if is_editable {
                Cursor::Text
            } else {
                Cursor::Default
            }
        }
        other => other,
    };

    Some(HitTestResult {
        node_id,
        link_node,
        link_href,
        cursor,
        is_editable,
        border_box,
    })
}
