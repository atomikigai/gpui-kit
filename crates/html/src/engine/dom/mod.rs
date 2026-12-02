//! Arena-allocated HTML5 DOM tree for Cortana's experimental browser engine.
//!
//! Combines Obscura's cache-friendly flat arena (`Vec<Node>` indexed by `NodeId(u32)`)
//! with WebKit's dirty invalidation bits (`DirtyFlags`) and 64-bit ancestor Bloom filter
//! hashes so CSS selector matching can fast-reject non-matching subtrees in O(1).

#![forbid(unsafe_code)]

pub mod parser;
pub mod serialize;
pub mod tree;

pub use parser::{parse_document, parse_fragment};
pub use serialize::{serialize_inner_html, serialize_outer_html};
pub use tree::{
    Attribute, DirtyFlags, DomTree, ElementData, Node, NodeData, NodeId, NodeState, ShadowRootMode,
    bloom_bit, hash_ident_lower,
};
