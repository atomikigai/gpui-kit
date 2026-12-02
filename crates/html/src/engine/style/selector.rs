//! CSS selector parser, specificity calculator, Bloom-accelerated matcher, and
//! rightmost key extractor for WebKit-style `RuleSet` bucketing.

use crate::engine::dom::{DomTree, ElementData, NodeId, NodeState, bloom_bit, hash_ident_lower};
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Specificity {
    pub ids: u16,
    pub classes: u16,
    pub tags: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Exact,
    Includes,  // ~=
    Dash,      // |=
    Prefix,    // ^=
    Suffix,    // $=
    Substring, // *=
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimpleSelector {
    Universal,
    Tag(String),
    Id(String),
    Class(String),
    Attr {
        name: String,
        op: AttrOp,
        value: String,
        case_insensitive: bool,
    },
    PseudoClass(PseudoClass),
    PseudoElement(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PseudoClass {
    Hover,
    Focus,
    FocusVisible,
    FocusWithin,
    Active,
    Link,
    Visited,
    Root,
    Empty,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    NthChild(i32, i32), // An + B
    Checked,
    Disabled,
    Enabled,
    Not(Box<SelectorList>),
    Is(Box<SelectorList>),
    Where(Box<SelectorList>),
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,   // ' '
    Child,        // '>'
    NextSibling,  // '+'
    LaterSibling, // '~'
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompoundSelector {
    pub parts: SmallVec<[SimpleSelector; 4]>,
}

/// Complex selector stored left-to-right: `compounds[0] comb[0] compounds[1] ... compounds[n]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selector {
    pub compounds: SmallVec<[CompoundSelector; 4]>,
    pub combinators: SmallVec<[Combinator; 3]>,
    pub specificity: Specificity,
    /// Ancestor Bloom mask required by all ancestor compounds (before descendant/child combinators).
    pub ancestor_bloom_mask: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectorList {
    pub selectors: SmallVec<[Selector; 2]>,
}

/// Rightmost indexing bucket key for WebKit-style `RuleSet`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BucketKey {
    Id(String),
    Class(String),
    Tag(String),
    Universal,
}

impl Selector {
    /// Extracts the most selective rightmost bucket key (ID > Class > Tag > Universal).
    pub fn bucket_key(&self) -> BucketKey {
        let Some(last) = self.compounds.last() else {
            return BucketKey::Universal;
        };
        let mut class_key: Option<&str> = None;
        let mut tag_key: Option<&str> = None;
        for part in &last.parts {
            match part {
                SimpleSelector::Id(id) => return BucketKey::Id(id.clone()),
                SimpleSelector::Class(c) if class_key.is_none() => class_key = Some(c.as_str()),
                SimpleSelector::Tag(t) if tag_key.is_none() => tag_key = Some(t.as_str()),
                _ => {}
            }
        }
        if let Some(c) = class_key {
            return BucketKey::Class(c.to_owned());
        }
        if let Some(t) = tag_key {
            return BucketKey::Tag(t.to_owned());
        }
        BucketKey::Universal
    }

    /// Strips trailing `::before`/`::after` pseudo-element so the host selector can be matched.
    pub fn without_pseudo_element(&self) -> Self {
        let mut cloned = self.clone();
        if let Some(last) = cloned.compounds.last_mut() {
            last.parts
                .retain(|p| !matches!(p, SimpleSelector::PseudoElement(_)));
        }
        cloned
    }

    /// True if this selector targets a pseudo-element like `::before` or `::after`.
    pub fn pseudo_element(&self) -> Option<&str> {
        let last = self.compounds.last()?;
        for p in &last.parts {
            if let SimpleSelector::PseudoElement(name) = p {
                return Some(name.as_str());
            }
        }
        None
    }

    /// Evaluates whether `node_id` in `dom` matches this selector, using the 64-bit ancestor Bloom
    /// filter to reject non-matching descendant selectors in O(1).
    pub fn matches(&self, dom: &DomTree, node_id: NodeId) -> bool {
        let Some(node) = dom.get(node_id) else {
            return false;
        };
        if (node.ancestor_bloom & self.ancestor_bloom_mask) != self.ancestor_bloom_mask {
            return false;
        }
        let Some(last_idx) = self.compounds.len().checked_sub(1) else {
            return false;
        };
        self.matches_from(dom, node_id, last_idx)
    }

    fn matches_from(&self, dom: &DomTree, node_id: NodeId, idx: usize) -> bool {
        if !matches_compound(dom, node_id, &self.compounds[idx]) {
            return false;
        }
        if idx == 0 {
            return true;
        }
        let comb = self.combinators[idx - 1];
        match comb {
            Combinator::Child => {
                let Some(parent) = dom.node(node_id).parent else {
                    return false;
                };
                self.matches_from(dom, parent, idx - 1)
            }
            Combinator::Descendant => {
                let mut cur = dom.node(node_id).parent;
                while let Some(anc) = cur {
                    if dom.node(anc).as_element().is_some() && self.matches_from(dom, anc, idx - 1)
                    {
                        return true;
                    }
                    cur = dom.node(anc).parent;
                }
                false
            }
            Combinator::NextSibling => {
                let mut cur = dom.node(node_id).prev_sibling;
                while let Some(sib) = cur {
                    if dom.node(sib).as_element().is_some() {
                        return self.matches_from(dom, sib, idx - 1);
                    }
                    cur = dom.node(sib).prev_sibling;
                }
                false
            }
            Combinator::LaterSibling => {
                let mut cur = dom.node(node_id).prev_sibling;
                while let Some(sib) = cur {
                    if dom.node(sib).as_element().is_some() && self.matches_from(dom, sib, idx - 1)
                    {
                        return true;
                    }
                    cur = dom.node(sib).prev_sibling;
                }
                false
            }
        }
    }
}

impl SelectorList {
    pub fn matches(&self, dom: &DomTree, node_id: NodeId) -> bool {
        self.selectors.iter().any(|s| s.matches(dom, node_id))
    }
}

fn matches_compound(dom: &DomTree, node_id: NodeId, compound: &CompoundSelector) -> bool {
    let Some(node) = dom.get(node_id) else {
        return false;
    };
    let Some(el) = node.as_element() else {
        return false;
    };
    for part in &compound.parts {
        if !matches_simple(dom, node_id, node.state, el, part) {
            return false;
        }
    }
    true
}

fn matches_simple(
    dom: &DomTree,
    node_id: NodeId,
    state: NodeState,
    el: &ElementData,
    simple: &SimpleSelector,
) -> bool {
    match simple {
        SimpleSelector::Universal => true,
        SimpleSelector::Tag(t) => el.tag == *t,
        SimpleSelector::Id(id) => el.id.as_deref() == Some(id.as_str()),
        SimpleSelector::Class(c) => el.has_class(c),
        SimpleSelector::Attr {
            name,
            op,
            value,
            case_insensitive,
        } => {
            let Some(actual) = el.attr(name) else {
                return false;
            };
            let eq = |a: &str, b: &str| {
                if *case_insensitive {
                    a.eq_ignore_ascii_case(b)
                } else {
                    a == b
                }
            };
            match op {
                AttrOp::Exists => true,
                AttrOp::Exact => eq(actual, value),
                AttrOp::Includes => {
                    !value.is_empty() && actual.split_ascii_whitespace().any(|w| eq(w, value))
                }
                AttrOp::Dash => {
                    eq(actual, value)
                        || (actual.len() > value.len()
                            && eq(&actual[..value.len()], value)
                            && actual.as_bytes()[value.len()] == b'-')
                }
                AttrOp::Prefix => {
                    !value.is_empty()
                        && actual.len() >= value.len()
                        && eq(&actual[..value.len()], value)
                }
                AttrOp::Suffix => {
                    !value.is_empty()
                        && actual.len() >= value.len()
                        && eq(&actual[actual.len() - value.len()..], value)
                }
                AttrOp::Substring => {
                    if value.is_empty() {
                        false
                    } else if *case_insensitive {
                        actual
                            .to_ascii_lowercase()
                            .contains(&value.to_ascii_lowercase())
                    } else {
                        actual.contains(value.as_str())
                    }
                }
            }
        }
        SimpleSelector::PseudoElement(_) => false,
        SimpleSelector::PseudoClass(pc) => match pc {
            PseudoClass::Hover => state.contains(NodeState::HOVER),
            PseudoClass::Focus | PseudoClass::FocusVisible => state.contains(NodeState::FOCUS),
            PseudoClass::FocusWithin => {
                state.contains(NodeState::FOCUS) || state.contains(NodeState::FOCUS_WITHIN)
            }
            PseudoClass::Active => state.contains(NodeState::ACTIVE),
            PseudoClass::Link => {
                el.tag == "a" && el.has_attr("href") && !state.contains(NodeState::VISITED)
            }
            PseudoClass::Visited => {
                el.tag == "a" && el.has_attr("href") && state.contains(NodeState::VISITED)
            }
            PseudoClass::Root => dom.document_element() == Some(node_id),
            PseudoClass::Empty => dom.children(node_id).all(|cid| {
                matches!(
                    &dom.node(cid).data,
                    crate::engine::dom::NodeData::Comment(_)
                )
            }),
            PseudoClass::FirstChild => dom
                .element_child_index(node_id)
                .is_some_and(|(i, _)| i == 1),
            PseudoClass::LastChild => dom
                .element_child_index(node_id)
                .is_some_and(|(i, total)| i == total),
            PseudoClass::OnlyChild => dom
                .element_child_index(node_id)
                .is_some_and(|(i, total)| i == 1 && total == 1),
            PseudoClass::FirstOfType => {
                let Some(parent) = dom.node(node_id).parent else {
                    return false;
                };
                dom.element_children(parent)
                    .find(|&cid| dom.node(cid).as_element().is_some_and(|e| e.tag == el.tag))
                    == Some(node_id)
            }
            PseudoClass::LastOfType => {
                let Some(parent) = dom.node(node_id).parent else {
                    return false;
                };
                dom.element_children(parent)
                    .filter(|&cid| dom.node(cid).as_element().is_some_and(|e| e.tag == el.tag))
                    .last()
                    == Some(node_id)
            }
            PseudoClass::NthChild(a, b) => {
                let Some((idx, _)) = dom.element_child_index(node_id) else {
                    return false;
                };
                let idx = idx as i32;
                if *a == 0 {
                    idx == *b
                } else {
                    let diff = idx - *b;
                    diff % *a == 0 && diff / *a >= 0
                }
            }
            PseudoClass::Checked => el.checked || state.contains(NodeState::CHECKED),
            PseudoClass::Disabled => el.is_disabled() || state.contains(NodeState::DISABLED),
            PseudoClass::Enabled => !el.is_disabled() && !state.contains(NodeState::DISABLED),
            PseudoClass::Not(list) => !list.matches(dom, node_id),
            PseudoClass::Is(list) | PseudoClass::Where(list) => list.matches(dom, node_id),
            PseudoClass::Unsupported => false,
        },
    }
}

/// Parses a comma-separated CSS selector list.
pub fn parse_selector_list(input: &str) -> SelectorList {
    let mut selectors = SmallVec::new();
    for raw in split_top_level(input, ',') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sel) = parse_complex_selector(trimmed) {
            selectors.push(sel);
        }
    }
    SelectorList { selectors }
}

fn parse_complex_selector(input: &str) -> Option<Selector> {
    let mut compounds: SmallVec<[CompoundSelector; 4]> = SmallVec::new();
    let mut combinators: SmallVec<[Combinator; 3]> = SmallVec::new();

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // Skip leading whitespace
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }

        // Parse one compound selector
        let compound = parse_compound(input, &mut i)?;
        compounds.push(compound);

        // Parse combinator (if more tokens follow)
        let ws_start = i;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let comb = match bytes[i] {
            b'>' => {
                i += 1;
                Combinator::Child
            }
            b'+' => {
                i += 1;
                Combinator::NextSibling
            }
            b'~' => {
                i += 1;
                Combinator::LaterSibling
            }
            _ => {
                if i > ws_start {
                    Combinator::Descendant
                } else {
                    return None;
                }
            }
        };
        combinators.push(comb);
    }

    if compounds.is_empty() || combinators.len() + 1 != compounds.len() {
        return None;
    }

    let specificity = compute_specificity(&compounds);
    let ancestor_bloom_mask = compute_ancestor_bloom(&compounds, &combinators);

    Some(Selector {
        compounds,
        combinators,
        specificity,
        ancestor_bloom_mask,
    })
}

fn parse_compound(input: &str, i: &mut usize) -> Option<CompoundSelector> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut parts: SmallVec<[SimpleSelector; 4]> = SmallVec::new();

    while *i < len {
        let b = bytes[*i];
        if b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~' | b',') {
            break;
        }
        match b {
            b'*' => {
                *i += 1;
                parts.push(SimpleSelector::Universal);
            }
            b'#' => {
                *i += 1;
                let ident = read_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                parts.push(SimpleSelector::Id(ident));
            }
            b'.' => {
                *i += 1;
                let ident = read_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                parts.push(SimpleSelector::Class(ident));
            }
            b'[' => {
                *i += 1;
                let start = *i;
                let mut quote: Option<u8> = None;
                while *i < len {
                    let c = bytes[*i];
                    if let Some(q) = quote {
                        if c == q && (bytes[*i - 1] != b'\\') {
                            quote = None;
                        }
                    } else if c == b'"' || c == b'\'' {
                        quote = Some(c);
                    } else if c == b']' {
                        break;
                    }
                    *i += 1;
                }
                if *i >= len || bytes[*i] != b']' {
                    return None;
                }
                let inner = &input[start..*i];
                *i += 1;
                parts.push(parse_attr_selector(inner)?);
            }
            b':' => {
                *i += 1;
                let is_double = *i < len && bytes[*i] == b':';
                if is_double {
                    *i += 1;
                }
                let name = read_ident(input, i).to_ascii_lowercase();
                if name.is_empty() {
                    return None;
                }
                let arg = if *i < len && bytes[*i] == b'(' {
                    Some(read_balanced_parens(input, i)?)
                } else {
                    None
                };
                if is_double || matches!(name.as_str(), "before" | "after") {
                    parts.push(SimpleSelector::PseudoElement(name));
                } else {
                    parts.push(SimpleSelector::PseudoClass(parse_pseudo_class(
                        &name,
                        arg.as_deref(),
                    )));
                }
            }
            _ => {
                let ident = read_ident(input, i);
                if ident.is_empty() {
                    return None;
                }
                parts.push(SimpleSelector::Tag(ident.to_ascii_lowercase()));
            }
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(CompoundSelector { parts })
    }
}

fn read_ident(input: &str, i: &mut usize) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::new();
    while *i < len {
        let b = bytes[*i];
        if b == b'\\' && *i + 1 < len {
            *i += 1;
            if bytes[*i].is_ascii_hexdigit() {
                let hex_start = *i;
                while *i < len && *i - hex_start < 6 && bytes[*i].is_ascii_hexdigit() {
                    *i += 1;
                }
                if let Ok(code) = u32::from_str_radix(&input[hex_start..*i], 16)
                    && let Some(ch) = char::from_u32(code)
                {
                    out.push(ch);
                }
                // CSS hex escape consumes one optional trailing whitespace.
                if *i < len && bytes[*i].is_ascii_whitespace() {
                    *i += 1;
                }
            } else {
                let ch = input[*i..].chars().next().unwrap_or(' ');
                out.push(ch);
                *i += ch.len_utf8();
            }
        } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80 {
            let ch = input[*i..].chars().next().unwrap_or(' ');
            out.push(ch);
            *i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn read_balanced_parens(input: &str, i: &mut usize) -> Option<String> {
    let bytes = input.as_bytes();
    if bytes.get(*i) != Some(&b'(') {
        return None;
    }
    *i += 1;
    let start = *i;
    let mut depth = 1usize;
    while *i < bytes.len() && depth > 0 {
        match bytes[*i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        *i += 1;
    }
    if depth != 0 {
        return None;
    }
    Some(input[start..*i - 1].to_owned())
}

fn parse_attr_selector(inner: &str) -> Option<SimpleSelector> {
    let s = inner.trim();
    if s.is_empty() {
        return None;
    }
    let ops = [
        ("~=", AttrOp::Includes),
        ("|=", AttrOp::Dash),
        ("^=", AttrOp::Prefix),
        ("$=", AttrOp::Suffix),
        ("*=", AttrOp::Substring),
        ("=", AttrOp::Exact),
    ];
    for (pat, op) in ops {
        if let Some((lhs, rhs)) = s.split_once(pat) {
            let name = lhs.trim().to_ascii_lowercase();
            let mut rhs = rhs.trim();
            let mut case_insensitive = false;
            if rhs.ends_with(" i") || rhs.ends_with(" I") {
                case_insensitive = true;
                rhs = rhs[..rhs.len() - 2].trim();
            }
            let value = rhs
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| rhs.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(rhs)
                .to_owned();
            return Some(SimpleSelector::Attr {
                name,
                op,
                value,
                case_insensitive,
            });
        }
    }
    Some(SimpleSelector::Attr {
        name: s.to_ascii_lowercase(),
        op: AttrOp::Exists,
        value: String::new(),
        case_insensitive: false,
    })
}

fn parse_pseudo_class(name: &str, arg: Option<&str>) -> PseudoClass {
    match name {
        "hover" => PseudoClass::Hover,
        "focus" => PseudoClass::Focus,
        "focus-visible" => PseudoClass::FocusVisible,
        "focus-within" => PseudoClass::FocusWithin,
        "active" => PseudoClass::Active,
        "link" => PseudoClass::Link,
        "visited" => PseudoClass::Visited,
        "root" => PseudoClass::Root,
        "empty" => PseudoClass::Empty,
        "first-child" => PseudoClass::FirstChild,
        "last-child" => PseudoClass::LastChild,
        "only-child" => PseudoClass::OnlyChild,
        "first-of-type" => PseudoClass::FirstOfType,
        "last-of-type" => PseudoClass::LastOfType,
        "checked" => PseudoClass::Checked,
        "disabled" => PseudoClass::Disabled,
        "enabled" => PseudoClass::Enabled,
        "nth-child" => arg
            .and_then(parse_an_plus_b)
            .map_or(PseudoClass::Unsupported, |(a, b)| {
                PseudoClass::NthChild(a, b)
            }),
        "not" => arg.map_or(PseudoClass::Unsupported, |a| {
            PseudoClass::Not(Box::new(parse_selector_list(a)))
        }),
        "is" => arg.map_or(PseudoClass::Unsupported, |a| {
            PseudoClass::Is(Box::new(parse_selector_list(a)))
        }),
        "where" => arg.map_or(PseudoClass::Unsupported, |a| {
            PseudoClass::Where(Box::new(parse_selector_list(a)))
        }),
        _ => PseudoClass::Unsupported,
    }
}

fn parse_an_plus_b(raw: &str) -> Option<(i32, i32)> {
    let s: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let lower = s.to_ascii_lowercase();
    if lower == "odd" {
        return Some((2, 1));
    }
    if lower == "even" {
        return Some((2, 0));
    }
    if let Ok(b) = lower.parse::<i32>() {
        return Some((0, b));
    }
    let (a_str, b_str) = lower.split_once('n')?;
    let a = match a_str {
        "" | "+" => 1,
        "-" => -1,
        other => other.parse::<i32>().ok()?,
    };
    let b = if b_str.is_empty() {
        0
    } else {
        b_str.parse::<i32>().ok()?
    };
    Some((a, b))
}

fn compute_specificity(compounds: &[CompoundSelector]) -> Specificity {
    let mut spec = Specificity::default();
    for c in compounds {
        for p in &c.parts {
            match p {
                SimpleSelector::Id(_) => spec.ids = spec.ids.saturating_add(1),
                SimpleSelector::Class(_)
                | SimpleSelector::Attr { .. }
                | SimpleSelector::PseudoClass(
                    PseudoClass::Hover
                    | PseudoClass::Focus
                    | PseudoClass::FocusVisible
                    | PseudoClass::FocusWithin
                    | PseudoClass::Active
                    | PseudoClass::Link
                    | PseudoClass::Visited
                    | PseudoClass::Root
                    | PseudoClass::Empty
                    | PseudoClass::FirstChild
                    | PseudoClass::LastChild
                    | PseudoClass::OnlyChild
                    | PseudoClass::FirstOfType
                    | PseudoClass::LastOfType
                    | PseudoClass::NthChild(_, _)
                    | PseudoClass::Checked
                    | PseudoClass::Disabled
                    | PseudoClass::Enabled,
                ) => spec.classes = spec.classes.saturating_add(1),
                SimpleSelector::Tag(_) | SimpleSelector::PseudoElement(_) => {
                    spec.tags = spec.tags.saturating_add(1);
                }
                SimpleSelector::PseudoClass(PseudoClass::Not(list) | PseudoClass::Is(list)) => {
                    if let Some(max) = list.selectors.iter().map(|s| s.specificity).max() {
                        spec.ids = spec.ids.saturating_add(max.ids);
                        spec.classes = spec.classes.saturating_add(max.classes);
                        spec.tags = spec.tags.saturating_add(max.tags);
                    }
                }
                SimpleSelector::Universal
                | SimpleSelector::PseudoClass(PseudoClass::Where(_) | PseudoClass::Unsupported) => {
                }
            }
        }
    }
    spec
}

fn compute_ancestor_bloom(compounds: &[CompoundSelector], combinators: &[Combinator]) -> u64 {
    let mut mask = 0u64;
    // Walk right-to-left: once we cross a Descendant or Child combinator, all remaining
    // left compounds that are joined by Descendant/Child are guaranteed to be ancestors!
    let mut in_ancestors = false;
    for idx in (0..combinators.len()).rev() {
        match combinators[idx] {
            Combinator::Descendant | Combinator::Child => {
                in_ancestors = true;
            }
            Combinator::NextSibling | Combinator::LaterSibling => {
                // Siblings are NOT ancestors of the subject unless an ancestor combinator happened right of them.
                if !in_ancestors {
                    continue;
                }
            }
        }
        if in_ancestors {
            for p in &compounds[idx].parts {
                match p {
                    SimpleSelector::Tag(t) => mask |= bloom_bit(hash_ident_lower(t)),
                    SimpleSelector::Id(id) => mask |= bloom_bit(hash_ident_lower(id)),
                    SimpleSelector::Class(c) => mask |= bloom_bit(hash_ident_lower(c)),
                    _ => {}
                }
            }
        }
    }
    mask
}

pub(crate) fn split_top_level(input: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            c if c == sep && paren == 0 && bracket == 0 => {
                out.push(&input[start..idx]);
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&input[start..]);
    out
}
