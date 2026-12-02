//! Box geometry and hit-test result types.

use crate::engine::dom::NodeId;
use crate::engine::style::Cursor;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    #[inline]
    pub fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.width
            && self.x + self.width > other.x
            && self.y < other.y + other.height
            && self.y + self.height > other.y
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// Complete resolved geometry for a single DOM node (border, padding, content boxes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoxGeometry {
    pub border_box: Rect,
    pub padding_box: Rect,
    pub content_box: Rect,
    pub z_index: i32,
    pub is_fixed: bool,
    pub clips_overflow: bool,
}

/// Result of spatial hit testing at a viewport point.
#[derive(Clone, Debug)]
pub struct HitTestResult {
    pub node_id: NodeId,
    pub link_node: Option<NodeId>,
    pub link_href: Option<String>,
    pub cursor: Cursor,
    pub is_editable: bool,
    pub border_box: Rect,
}
