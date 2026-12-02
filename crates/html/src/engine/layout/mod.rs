//! WebKit LFC-inspired layout engine built on `taffy 0.15` (Flexbox/Grid/Block)
//! and `cosmic-text 0.19` (HarfBuzz/rustybuzz shaping + UAX#14 line breaking).

#![forbid(unsafe_code)]

pub mod engine;
pub mod geometry;
pub mod hit_test;
pub mod inline;
pub mod table;
pub mod text;

pub use engine::{IntrinsicSizes, LayoutState, compute_layout};
pub use geometry::{BoxGeometry, HitTestResult, Rect};
pub use hit_test::hit_test;
pub use inline::{InlineBox, InlineDeco, RichSpan, RichText};
pub use text::{FontEngine, RichLine, apply_text_transform, build_attrs};
