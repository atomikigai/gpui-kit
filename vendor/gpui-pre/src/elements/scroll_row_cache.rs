use crate::{
    App, Bounds, EntityId, PaintIndex, Pixels, Point, PrepaintStateIndex, Size, TextStyle, Window,
    px,
};
use collections::FxHashSet;
use std::ops::Range;

/// Key capturing all frame-wide inputs that must match for cached scroll rows to remain valid.
#[derive(Clone, PartialEq)]
pub(crate) struct ScrollRowCacheKey {
    pub(crate) viewport_mask: Bounds<Pixels>,
    pub(crate) scale_factor_bits: u32,
    pub(crate) rem_size: Pixels,
    pub(crate) text_style: TextStyle,
    pub(crate) opacity_bits: u32,
    pub(crate) item_width: Pixels,
    pub(crate) item_count: usize,
    pub(crate) y_flipped: bool,
    pub(crate) a11y_active: bool,
    pub(crate) focus_generation: u64,
}

impl ScrollRowCacheKey {
    pub(crate) fn capture(
        viewport_mask: Bounds<Pixels>,
        item_width: Pixels,
        item_count: usize,
        y_flipped: bool,
        window: &Window,
        _cx: &App,
    ) -> Self {
        Self {
            viewport_mask,
            scale_factor_bits: window.scale_factor().to_bits(),
            rem_size: window.rem_size(),
            text_style: window.text_style(),
            opacity_bits: window.element_opacity().to_bits(),
            item_width,
            item_count,
            y_flipped,
            a11y_active: window.a11y.is_active(),
            focus_generation: window.focus_generation,
        }
    }
}

/// Recorded prepaint and paint ranges for a single visible list row from the previous frame.
#[derive(Clone)]
pub(crate) struct CachedRow {
    pub(crate) item_ix: usize,
    pub(crate) origin: Point<Pixels>,
    pub(crate) size: Size<Pixels>,
    pub(crate) prepaint_range: Range<PrepaintStateIndex>,
    pub(crate) paint_range: Range<PaintIndex>,
    pub(crate) translatable: bool,
    pub(crate) unclipped_y: bool,
}

/// Per-list cache of previously drawn rows that can be translated during scroll-only frames.
#[derive(Default)]
pub(crate) struct ScrollRowCache {
    pub(crate) key: Option<ScrollRowCacheKey>,
    pub(crate) painted_frame: u64,
    pub(crate) prev_mouse_pos: Point<Pixels>,
    pub(crate) measured_item_size: Option<Size<Pixels>>,
    pub(crate) accessed_entities: FxHashSet<EntityId>,
    pub(crate) rows: Vec<CachedRow>,
}

impl ScrollRowCache {
    pub(crate) fn clear(&mut self) {
        self.key = None;
        self.painted_frame = 0;
        self.measured_item_size = None;
        self.accessed_entities.clear();
        self.rows.clear();
    }

    /// If `current_view` was replayed from its `ViewElement::cached` buffer on
    /// the previous frame, rebase each cached row's prepaint and paint ranges
    /// into `window.rendered_frame` so scroll row reuse works right after
    /// cached frames (e.g. scrollbar fades or sibling view redraws).
    pub(crate) fn rebase_for_rendered_frame(&mut self, current_view: EntityId, window: &Window) {
        if self.painted_frame == 0 || self.painted_frame + 1 == window.frame_number {
            return;
        }
        let Some(reused) = window.rendered_frame.reused_views.get(&current_view) else {
            return;
        };
        if !reused.paint_valid || reused.source_frame != self.painted_frame {
            return;
        }
        let mut rebased = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let (Some(p_start), Some(p_end), Some(q_start), Some(q_end)) = (
                row.prepaint_range
                    .start
                    .rebase(&reused.prepaint_base, &reused.prepaint_current),
                row.prepaint_range
                    .end
                    .rebase(&reused.prepaint_base, &reused.prepaint_current),
                row.paint_range
                    .start
                    .rebase(&reused.paint_base, &reused.paint_current),
                row.paint_range
                    .end
                    .rebase(&reused.paint_base, &reused.paint_current),
            ) else {
                return;
            };
            rebased.push(CachedRow {
                item_ix: row.item_ix,
                origin: row.origin,
                size: row.size,
                prepaint_range: p_start..p_end,
                paint_range: q_start..q_end,
                translatable: row.translatable,
                unclipped_y: row.unclipped_y,
            });
        }
        self.rows = rebased;
        self.painted_frame = window.frame_number.saturating_sub(1);
    }

    pub(crate) fn can_reuse_frame(
        &self,
        key: &ScrollRowCacheKey,
        current_view: EntityId,
        window: &Window,
        cx: &App,
    ) -> bool {
        self.painted_frame != 0
            && self.painted_frame + 1 == window.frame_number
            && !window.full_refresh
            && !window.is_inspector_picking(cx)
            && (!window.a11y.is_active() || window.a11y.was_active_last_frame())
            && !window.non_scroll_dirty_views.contains(&current_view)
            && (window.non_scroll_dirty_views.is_empty()
                || !self
                    .accessed_entities
                    .iter()
                    .any(|id| window.non_scroll_dirty_views.contains(id)))
            && self.key.as_ref() == Some(key)
    }

    /// Looks up a previously painted row by `item_ix`. `self.rows` is kept sorted by `item_ix`.
    pub(crate) fn get_row(&self, item_ix: usize) -> Option<&CachedRow> {
        let pos = self
            .rows
            .binary_search_by_key(&item_ix, |r| r.item_ix)
            .ok()?;
        Some(&self.rows[pos])
    }

    pub(crate) fn can_reuse_row(
        &self,
        row: &CachedRow,
        new_origin: Point<Pixels>,
        new_size: Size<Pixels>,
        viewport: Bounds<Pixels>,
        mouse_pos: Point<Pixels>,
        window: &Window,
    ) -> bool {
        if !row.translatable || row.size != new_size {
            return false;
        }
        let prev_bounds = Bounds::new(row.origin, row.size);
        let delta = new_origin - row.origin;
        // If this row did not move, a sibling scroll handle (such as DataTable's
        // horizontal scroll) may have triggered the redraw; rebuild instead of reusing.
        if delta == Point::default() {
            return false;
        }
        let hover_bounds = &window.rendered_frame.hover_sensitive_bounds[row
            .prepaint_range
            .start
            .hover_bounds_index
            ..row.prepaint_range.end.hover_bounds_index];
        for &hb in hover_bounds {
            let shifted = Bounds::new(hb.origin + delta, hb.size);
            if hb.contains(&self.prev_mouse_pos)
                || hb.contains(&mouse_pos)
                || shifted.contains(&mouse_pos)
            {
                return false;
            }
        }
        // When scrolling reveals a viewport edge, any row previously clipped against that
        // edge may have dropped primitives unless it was painted with unclipped vertical recording.
        if !row.unclipped_y {
            if delta.y > px(0.) && prev_bounds.top() <= viewport.top() {
                return false;
            }
            if delta.y < px(0.) && prev_bounds.bottom() >= viewport.bottom() {
                return false;
            }
        }
        if delta.x > px(0.) && prev_bounds.left() <= viewport.left() {
            return false;
        }
        if delta.x < px(0.) && prev_bounds.right() >= viewport.right() {
            return false;
        }
        true
    }
}
