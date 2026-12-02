//! WebKit-inspired CSS style engine for Cortana's experimental browser engine.
//!
//! Architecture highlights:
//! - Hash-bucketed [`RuleSet`] (`#id`, `.class`, `tag`, `universal`) like `WebCore/style/RuleSet.h`.
//! - 64-bit ancestor Bloom filter fast-reject before walking parent chains.
//! - [`StyleTree`] with `Arc<ComputedStyle>` and matched-declarations caching for sibling style sharing.
//! - Full CSS custom properties (`--*` / `var()`), `calc()`/`min()`/`max()`/`clamp()`, `@media`,
//!   gradients, shadows, transforms, Flexbox/Grid, and Chrome-aligned UA defaults.

#![forbid(unsafe_code)]

pub mod parser;
pub mod ruleset;
pub mod selector;
pub mod ua;
pub mod values;

pub use parser::{
    Declaration, FontFaceRule, MediaContext, ParsedStylesheet, StyleRule, parse_inline_style,
    parse_stylesheet,
};
pub use ruleset::{MatchedRule, Origin, RuleSet, StyleTree, resolve_styles};
pub use selector::{Selector, SelectorList, Specificity, parse_selector_list};
pub use values::{
    AlignItems, BackgroundImage, BackgroundRepeat, BackgroundSize, BorderSide, BoxShadow,
    BoxSizing, Color, ComputedStyle, Cursor, Dimension, Display, Edges, FlexDirection, FlexWrap,
    FontStyle, GradientStop, GridTrack, JustifyContent, Length, ObjectFit, Overflow, Position,
    TextAlign, TextDecoration, TextTransform, Transform2D, Visibility, WhiteSpace, parse_color,
};
