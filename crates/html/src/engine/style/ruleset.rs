//! WebKit-inspired hash-bucketed `RuleSet`, `MatchedDeclarationsCache`, and
//! style tree resolver with scoped invalidation.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::engine::dom::{DirtyFlags, DomTree, NodeData, NodeId};
use rustc_hash::{FxHashMap, FxHasher};
use smallvec::SmallVec;

use crate::engine::style::parser::{
    Declaration, MediaContext, ParsedStylesheet, apply_declaration, parse_inline_style,
};
use crate::engine::style::selector::{BucketKey, Selector, Specificity};
use crate::engine::style::values::{ComputedStyle, TextAlign};

/// Origin cascade priority (WebKit `CascadeOrigin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent = 0,
    Author = 1,
}

#[derive(Clone, Debug)]
struct IndexedRule {
    selector: Selector,
    declarations: Arc<[Declaration]>,
    origin: Origin,
    order: u32,
    /// Selector list as written and the stylesheet it came from, for inspectors.
    selector_text: Arc<str>,
    sheet: u32,
}

/// A rule that matches an element, as an inspector shows it (lowest priority first).
#[derive(Clone, Debug)]
pub struct MatchedRule {
    pub selector: Arc<str>,
    pub specificity: Specificity,
    pub origin: Origin,
    /// Index of the stylesheet passed to [`RuleSet::add_stylesheet_from`].
    pub sheet: u32,
    pub order: u32,
    pub declarations: Arc<[Declaration]>,
}

/// WebKit-style `RuleSet`: indexes rules by their rightmost `#id`, `.class`, `tag`, or `universal`
/// bucket so selector matching only inspects rules relevant to each element.
#[derive(Clone, Debug, Default)]
pub struct RuleSet {
    id_rules: FxHashMap<String, Vec<IndexedRule>>,
    class_rules: FxHashMap<String, Vec<IndexedRule>>,
    tag_rules: FxHashMap<String, Vec<IndexedRule>>,
    universal_rules: Vec<IndexedRule>,
    before_rules: Vec<IndexedRule>,
    after_rules: Vec<IndexedRule>,
    next_order: u32,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_stylesheet(&mut self, sheet: &ParsedStylesheet, origin: Origin) {
        self.add_stylesheet_from(sheet, origin, 0);
    }

    /// Adds a stylesheet tagged with `sheet_index`, reported back by [`RuleSet::matched_rules`].
    pub fn add_stylesheet_from(
        &mut self,
        sheet: &ParsedStylesheet,
        origin: Origin,
        sheet_index: u32,
    ) {
        for rule in &sheet.rules {
            let decls: Arc<[Declaration]> = Arc::from(rule.declarations.as_slice());
            let selector_text: Arc<str> = Arc::from(rule.selector_text.as_str());
            for sel in &rule.selectors.selectors {
                if let Some(pe) = sel.pseudo_element() {
                    let host_sel = sel.without_pseudo_element();
                    let entry = IndexedRule {
                        selector: host_sel,
                        declarations: Arc::clone(&decls),
                        origin,
                        order: self.next_order,
                        selector_text: Arc::clone(&selector_text),
                        sheet: sheet_index,
                    };
                    self.next_order = self.next_order.wrapping_add(1);
                    if pe == "before" {
                        self.before_rules.push(entry);
                    } else if pe == "after" {
                        self.after_rules.push(entry);
                    }
                    continue;
                }
                let entry = IndexedRule {
                    selector: sel.clone(),
                    declarations: Arc::clone(&decls),
                    origin,
                    order: self.next_order,
                    selector_text: Arc::clone(&selector_text),
                    sheet: sheet_index,
                };
                self.next_order = self.next_order.wrapping_add(1);
                match sel.bucket_key() {
                    BucketKey::Id(id) => self.id_rules.entry(id).or_default().push(entry),
                    BucketKey::Class(c) => self.class_rules.entry(c).or_default().push(entry),
                    BucketKey::Tag(t) => self.tag_rules.entry(t).or_default().push(entry),
                    BucketKey::Universal => self.universal_rules.push(entry),
                }
            }
        }
    }

    pub fn rule_count(&self) -> usize {
        self.id_rules.values().map(Vec::len).sum::<usize>()
            + self.class_rules.values().map(Vec::len).sum::<usize>()
            + self.tag_rules.values().map(Vec::len).sum::<usize>()
            + self.universal_rules.len()
    }

    /// Rules matching `node_id` in cascade order (lowest priority first), for inspectors.
    pub fn matched_rules(&self, dom: &DomTree, node_id: NodeId) -> Vec<MatchedRule> {
        let mut buf = SmallVec::new();
        self.collect_matching(dom, node_id, &mut buf);
        buf.iter()
            .map(|r| MatchedRule {
                selector: Arc::clone(&r.selector_text),
                specificity: r.selector.specificity,
                origin: r.origin,
                sheet: r.sheet,
                order: r.order,
                declarations: Arc::clone(&r.declarations),
            })
            .collect()
    }

    /// Every rule with whether any element of `dom` matches it (CSS coverage). `::before` and
    /// `::after` rules count as used when their host matches.
    pub fn coverage(&self, dom: &DomTree) -> Vec<(MatchedRule, bool)> {
        let mut used = rustc_hash::FxHashSet::default();
        let mut buf = SmallVec::new();
        for node in dom.descendants(dom.document()) {
            if dom.node(node).as_element().is_none() {
                continue;
            }
            self.collect_matching(dom, node, &mut buf);
            used.extend(buf.iter().map(|r| r.order));
            for r in self.before_rules.iter().chain(&self.after_rules) {
                if r.selector.matches(dom, node) {
                    used.insert(r.order);
                }
            }
        }
        let all = self
            .id_rules
            .values()
            .chain(self.class_rules.values())
            .chain(self.tag_rules.values())
            .flatten()
            .chain(&self.universal_rules)
            .chain(&self.before_rules)
            .chain(&self.after_rules);
        let mut out: Vec<(MatchedRule, bool)> = all
            .map(|r| {
                (
                    MatchedRule {
                        selector: Arc::clone(&r.selector_text),
                        specificity: r.selector.specificity,
                        origin: r.origin,
                        sheet: r.sheet,
                        order: r.order,
                        declarations: Arc::clone(&r.declarations),
                    },
                    used.contains(&r.order),
                )
            })
            .collect();
        out.sort_by_key(|(r, _)| r.order);
        out
    }

    /// Collects all rules matching `node_id`, sorted by `(origin, specificity, source_order)`.
    fn collect_matching<'a>(
        &'a self,
        dom: &DomTree,
        node_id: NodeId,
        out: &mut SmallVec<[&'a IndexedRule; 16]>,
    ) {
        out.clear();
        let Some(el) = dom.get(node_id).and_then(|n| n.as_element()) else {
            return;
        };
        if let Some(ref id) = el.id
            && let Some(bucket) = self.id_rules.get(id)
        {
            for r in bucket {
                if r.selector.matches(dom, node_id) {
                    out.push(r);
                }
            }
        }
        for cls in &el.classes {
            if let Some(bucket) = self.class_rules.get(cls) {
                for r in bucket {
                    if r.selector.matches(dom, node_id) {
                        out.push(r);
                    }
                }
            }
        }
        if let Some(bucket) = self.tag_rules.get(&el.tag) {
            for r in bucket {
                if r.selector.matches(dom, node_id) {
                    out.push(r);
                }
            }
        }
        for r in &self.universal_rules {
            if r.selector.matches(dom, node_id) {
                out.push(r);
            }
        }
        out.sort_unstable_by_key(|r| (r.origin, r.selector.specificity, r.order));
    }
}

/// Computed style tree parallel to `DomTree`'s arena (`styles[node_id.index()]`).
#[derive(Clone, Debug, Default)]
pub struct StyleTree {
    styles: Vec<Option<Arc<ComputedStyle>>>,
    before: FxHashMap<NodeId, Arc<ComputedStyle>>,
    after: FxHashMap<NodeId, Arc<ComputedStyle>>,
    default_style: Arc<ComputedStyle>,
}

impl StyleTree {
    #[inline]
    pub fn get(&self, id: NodeId) -> &ComputedStyle {
        self.styles
            .get(id.index())
            .and_then(Option::as_deref)
            .unwrap_or(&self.default_style)
    }

    #[inline]
    pub fn get_arc(&self, id: NodeId) -> Arc<ComputedStyle> {
        self.styles
            .get(id.index())
            .and_then(Option::as_ref)
            .map_or_else(|| Arc::clone(&self.default_style), Arc::clone)
    }

    #[inline]
    pub fn before(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.before.get(&id).map(Arc::as_ref)
    }

    #[inline]
    pub fn after(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.after.get(&id).map(Arc::as_ref)
    }
}

/// Resolves computed styles for the entire DOM tree using WebKit-inspired
/// hash-bucketed `RuleSet` + `MatchedDeclarationsCache` (sibling style sharing).
pub fn resolve_styles(dom: &mut DomTree, ruleset: &RuleSet, media: &MediaContext) -> StyleTree {
    dom.ensure_bloom_filters();
    let default_style = Arc::new(ComputedStyle::default());
    let mut styles: Vec<Option<Arc<ComputedStyle>>> = vec![None; dom.len()];
    let mut matched_cache: FxHashMap<u64, Arc<ComputedStyle>> = FxHashMap::default();
    let mut matched_buf: SmallVec<[&IndexedRule; 16]> = SmallVec::new();

    let doc = dom.document();
    styles[doc.index()] = Some(Arc::clone(&default_style));

    let mut root_font_px = 16.0_f32;
    let mut stack: Vec<(NodeId, Arc<ComputedStyle>)> = Vec::with_capacity(64);

    // Push children of document in reverse order so pre-order traversal runs left-to-right.
    let doc_children: SmallVec<[NodeId; 8]> = dom.children(doc).collect();
    for &cid in doc_children.iter().rev() {
        stack.push((cid, Arc::clone(&default_style)));
    }

    while let Some((id, parent_style)) = stack.pop() {
        let Some(node) = dom.get(id) else {
            continue;
        };
        let resolved = match &node.data {
            NodeData::Element(el) => {
                ruleset.collect_matching(dom, id, &mut matched_buf);
                let inline_attr = el.attr("style");

                let cell_pad = if matches!(el.tag.as_str(), "td" | "th") {
                    ancestor_table_cellpadding(dom, id)
                } else {
                    None
                };
                // `<table border>` also draws a 1px border around every cell.
                let cell_border = matches!(el.tag.as_str(), "td" | "th")
                    && ancestor_table_attr(dom, id, "border").is_some_and(|v| {
                        v.trim().is_empty() || v.trim().parse::<f32>().is_ok_and(|w| w > 0.0)
                    });
                // MatchedDeclarationsCache key: parent style pointer + matched rule orders + inline style
                let cache_key = if inline_attr.is_none()
                    && !has_html_presentational_attrs(el)
                    && cell_pad.is_none()
                    && !cell_border
                {
                    let mut hasher = FxHasher::default();
                    (Arc::as_ptr(&parent_style) as usize).hash(&mut hasher);
                    for r in &matched_buf {
                        r.order.hash(&mut hasher);
                    }
                    Some(hasher.finish())
                } else {
                    None
                };

                if let Some(key) = cache_key
                    && let Some(cached) = matched_cache.get(&key)
                {
                    Arc::clone(cached)
                } else {
                    let mut computed = ComputedStyle::inherit_from(&parent_style);
                    let inline_decls = inline_attr.map(parse_inline_style).unwrap_or_default();

                    // First pass: custom properties (--*) in cascade order so var() resolves accurately
                    for r in &matched_buf {
                        for d in r.declarations.iter() {
                            if d.name.starts_with("--") && !d.important {
                                apply_declaration(
                                    &mut computed,
                                    &parent_style,
                                    d,
                                    root_font_px,
                                    media.viewport_width,
                                    media.viewport_height,
                                );
                            }
                        }
                    }
                    for d in &inline_decls {
                        if d.name.starts_with("--") && !d.important {
                            apply_declaration(
                                &mut computed,
                                &parent_style,
                                d,
                                root_font_px,
                                media.viewport_width,
                                media.viewport_height,
                            );
                        }
                    }

                    // Second pass: UA -> HTML presentational hints -> Author -> Inline
                    let apply_hints = |computed: &mut ComputedStyle| {
                        apply_html_presentational_attrs(el, computed);
                        if let Some(pad) = cell_pad {
                            computed.padding = crate::engine::style::values::Edges::all(
                                crate::engine::style::values::Length::Px(pad),
                            );
                        }
                        if cell_border {
                            computed.border = crate::engine::style::values::Edges::all(
                                crate::engine::style::values::BorderSide {
                                    width: 1.0,
                                    style: crate::engine::style::values::BorderStyle::Solid,
                                    color: Some(crate::engine::style::values::Color::rgb(
                                        128, 128, 128,
                                    )),
                                },
                            );
                        }
                    };
                    let mut applied_hints = false;
                    for r in &matched_buf {
                        if !applied_hints && r.origin == Origin::Author {
                            apply_hints(&mut computed);
                            applied_hints = true;
                        }
                        for d in r.declarations.iter() {
                            if !d.important && !d.name.starts_with("--") {
                                apply_declaration(
                                    &mut computed,
                                    &parent_style,
                                    d,
                                    root_font_px,
                                    media.viewport_width,
                                    media.viewport_height,
                                );
                            }
                        }
                    }
                    if !applied_hints {
                        apply_hints(&mut computed);
                    }
                    for d in &inline_decls {
                        if !d.important && !d.name.starts_with("--") {
                            apply_declaration(
                                &mut computed,
                                &parent_style,
                                d,
                                root_font_px,
                                media.viewport_width,
                                media.viewport_height,
                            );
                        }
                    }

                    // Third pass: `!important` declarations
                    for r in &matched_buf {
                        for d in r.declarations.iter() {
                            if d.important {
                                apply_declaration(
                                    &mut computed,
                                    &parent_style,
                                    d,
                                    root_font_px,
                                    media.viewport_width,
                                    media.viewport_height,
                                );
                            }
                        }
                    }
                    for d in &inline_decls {
                        if d.important {
                            apply_declaration(
                                &mut computed,
                                &parent_style,
                                d,
                                root_font_px,
                                media.viewport_width,
                                media.viewport_height,
                            );
                        }
                    }

                    if el.tag == "html" {
                        root_font_px = computed.font_size;
                    }
                    // Used border widths, as Chrome: none without a style, and
                    // whole device pixels (rounded down, at least 1).
                    for side in [
                        &mut computed.border.top,
                        &mut computed.border.right,
                        &mut computed.border.bottom,
                        &mut computed.border.left,
                    ] {
                        if side.style == crate::engine::style::values::BorderStyle::None {
                            side.width = 0.0;
                        } else if side.width > 0.0 {
                            side.width = side.width.floor().max(1.0);
                        }
                    }
                    let arc = Arc::new(computed);
                    if let Some(key) = cache_key
                        && matched_cache.len() < 4096
                    {
                        matched_cache.insert(key, Arc::clone(&arc));
                    }
                    arc
                }
            }
            NodeData::Text(_) => Arc::clone(&parent_style),
            _ => Arc::clone(&parent_style),
        };

        let resolved = quirky_margins(dom, id, resolved);
        styles[id.index()] = Some(Arc::clone(&resolved));

        // Skip descending into `display: none` subtrees for speed (WebKit `IsInDisplayNoneTree`)
        let skip_children =
            matches!(dom.node(id).data, NodeData::Element(_)) && resolved.display.is_none();
        if !skip_children {
            let children: SmallVec<[NodeId; 8]> = dom.children(id).collect();
            for &cid in children.iter().rev() {
                stack.push((cid, Arc::clone(&resolved)));
            }
        }
    }

    dom.clear_all_dirty(DirtyFlags::STYLE);
    dom.clear_all_dirty(DirtyFlags::DESCENDANT_STYLE);

    let mut before = FxHashMap::default();
    let mut after = FxHashMap::default();
    if !ruleset.before_rules.is_empty() || !ruleset.after_rules.is_empty() {
        for nid in dom.descendants(doc) {
            if dom.node(nid).as_element().is_none() {
                continue;
            }
            let Some(host_style) = styles.get(nid.index()).and_then(Option::as_ref) else {
                continue;
            };
            if host_style.display.is_none() {
                continue;
            }
            if let Some(bs) = resolve_pseudo(
                dom,
                nid,
                host_style,
                &ruleset.before_rules,
                root_font_px,
                media,
            ) {
                before.insert(nid, bs);
            }
            if let Some(afs) = resolve_pseudo(
                dom,
                nid,
                host_style,
                &ruleset.after_rules,
                root_font_px,
                media,
            ) {
                after.insert(nid, afs);
            }
        }
    }

    StyleTree {
        styles,
        before,
        after,
        default_style,
    }
}

fn resolve_pseudo(
    dom: &DomTree,
    nid: NodeId,
    host: &ComputedStyle,
    rules: &[IndexedRule],
    root_font_px: f32,
    media: &MediaContext,
) -> Option<Arc<ComputedStyle>> {
    if rules.is_empty() {
        return None;
    }
    let mut matched: SmallVec<[&IndexedRule; 4]> = SmallVec::new();
    for r in rules {
        if r.selector.matches(dom, nid) {
            matched.push(r);
        }
    }
    if matched.is_empty() {
        return None;
    }
    matched.sort_unstable_by_key(|r| (r.origin, r.selector.specificity, r.order));
    let mut st = ComputedStyle::inherit_from(host);
    for r in matched {
        for d in r.declarations.iter() {
            apply_declaration(
                &mut st,
                host,
                d,
                root_font_px,
                media.viewport_width,
                media.viewport_height,
            );
        }
    }
    st.content.as_ref()?;
    Some(Arc::new(st))
}

fn ancestor_table_cellpadding(dom: &DomTree, node_id: NodeId) -> Option<f32> {
    let mut cur = dom.get(node_id)?.parent;
    while let Some(pid) = cur {
        if let Some(el) = dom.get(pid).and_then(|n| n.as_element())
            && el.tag == "table"
        {
            return el
                .attr("cellpadding")
                .and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok())
                .map(|v| v.max(0.0));
        }
        cur = dom.get(pid).and_then(|n| n.parent);
    }
    None
}

fn ancestor_table_attr<'a>(dom: &'a DomTree, node_id: NodeId, name: &str) -> Option<&'a str> {
    let mut cur = dom.get(node_id)?.parent;
    while let Some(pid) = cur {
        if let Some(el) = dom.get(pid).and_then(|n| n.as_element())
            && el.tag == "table"
        {
            return el.attr(name);
        }
        cur = dom.get(pid).and_then(|n| n.parent);
    }
    None
}

/// Blink's quirks-mode margin quirk: the default (UA) top margin of the first
/// block in `<body>` or a cell, and the bottom margin of the last block in a
/// cell, collapse away. Author margins stay.
fn quirky_margins(dom: &DomTree, id: NodeId, style: Arc<ComputedStyle>) -> Arc<ComputedStyle> {
    use crate::engine::style::values::{Dimension, Length};
    if !dom.quirks {
        return style;
    }
    let Some(el) = dom.node(id).as_element() else {
        return style;
    };
    let ua_em = match el.tag.as_str() {
        "p" | "ul" | "ol" | "dl" | "blockquote" | "h3" | "pre" | "figure" | "menu" | "dir" => 1.0,
        "h1" => 0.67,
        "h2" => 0.83,
        "h4" => 1.33,
        "h5" => 1.67,
        "h6" => 2.33,
        _ => return style,
    };
    let Some(parent) = dom.node(id).parent else {
        return style;
    };
    let Some(parent_tag) = dom.node(parent).as_element().map(|e| e.tag.as_str()) else {
        return style;
    };
    let in_body = parent_tag == "body";
    let in_cell = matches!(parent_tag, "td" | "th");
    if !in_body && !in_cell {
        return style;
    }
    // Only whitespace and comments around it count as nothing.
    let blank = |sib: NodeId| match &dom.node(sib).data {
        NodeData::Text(t) => t.trim().is_empty(),
        NodeData::Comment(_) => true,
        _ => false,
    };
    let mut first = true;
    let mut cur = dom.node(id).prev_sibling;
    while let Some(sib) = cur {
        if !blank(sib) {
            first = false;
            break;
        }
        cur = dom.node(sib).prev_sibling;
    }
    let mut last = true;
    let mut cur = dom.node(id).next_sibling;
    while let Some(sib) = cur {
        if !blank(sib) {
            last = false;
            break;
        }
        cur = dom.node(sib).next_sibling;
    }
    let ua = ua_em * style.font_size;
    let is_ua = |d: &Dimension| match d {
        Dimension::Length(Length::Px(v)) => (v - ua).abs() < 0.05,
        Dimension::Length(Length::Em(v)) => (v - ua_em).abs() < 0.005,
        _ => false,
    };
    let drop_top = first && is_ua(&style.margin.top);
    let drop_bottom = in_cell && last && is_ua(&style.margin.bottom);
    if !drop_top && !drop_bottom {
        return style;
    }
    let mut s = (*style).clone();
    if drop_top {
        s.margin.top = Dimension::Length(Length::Px(0.0));
    }
    if drop_bottom {
        s.margin.bottom = Dimension::Length(Length::Px(0.0));
    }
    Arc::new(s)
}

fn has_html_presentational_attrs(el: &crate::engine::dom::ElementData) -> bool {
    el.has_attr("hidden")
        || el.has_attr("width")
        || el.has_attr("height")
        || el.has_attr("bgcolor")
        || el.has_attr("align")
        || el.has_attr("cellpadding")
        || el.has_attr("cellspacing")
        || el.has_attr("valign")
        || el.has_attr("border")
        || el.has_attr("background")
        || matches!(el.tag.as_str(), "table" | "td" | "th" | "font")
}

fn apply_html_presentational_attrs(
    el: &crate::engine::dom::ElementData,
    style: &mut ComputedStyle,
) {
    if el.has_attr("hidden") {
        style.display = crate::engine::style::values::Display::None;
    }
    if matches!(
        el.tag.as_str(),
        "img" | "svg" | "table" | "td" | "th" | "iframe" | "canvas"
    ) {
        if let Some(w) = el.attr("width") {
            let wt = w.trim();
            if let Ok(px) = wt.parse::<f32>() {
                style.width = crate::engine::style::values::Dimension::Length(
                    crate::engine::style::values::Length::Px(px),
                );
            } else if let Some(p) = wt.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()) {
                style.width = crate::engine::style::values::Dimension::Length(
                    crate::engine::style::values::Length::Percent(p),
                );
            }
        }
        if let Some(h) = el.attr("height") {
            let ht = h.trim();
            if let Ok(px) = ht.parse::<f32>() {
                style.height = crate::engine::style::values::Dimension::Length(
                    crate::engine::style::values::Length::Px(px),
                );
            } else if let Some(p) = ht.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()) {
                style.height = crate::engine::style::values::Dimension::Length(
                    crate::engine::style::values::Length::Percent(p),
                );
            }
        }
    }
    // `background="url"` on tables, cells and body: a tiled background image.
    if matches!(el.tag.as_str(), "table" | "td" | "th" | "tr" | "body")
        && let Some(url) = el
            .attr("background")
            .map(str::trim)
            .filter(|u| !u.is_empty())
    {
        style.background_image = crate::engine::style::values::BackgroundImage::Url(url.to_owned());
    }
    if let Some(bg) = el.attr("bgcolor")
        && let Some(c) = crate::engine::style::values::parse_color(bg)
    {
        style.background_color = c;
    }
    // `<table align="left|right">` floats, `align="center"` centers the table itself.
    if matches!(el.tag.as_str(), "table" | "img")
        && let Some(align) = el.attr("align")
    {
        match align.trim().to_ascii_lowercase().as_str() {
            "left" => style.float = crate::engine::style::values::Float::Left,
            "right" => style.float = crate::engine::style::values::Float::Right,
            "center" if el.tag == "table" => {
                style.margin.left = crate::engine::style::values::Dimension::Auto;
                style.margin.right = crate::engine::style::values::Dimension::Auto;
            }
            _ => {}
        }
    }
    if let Some(valign) = el.attr("valign") {
        style.vertical_align = match valign.trim().to_ascii_lowercase().as_str() {
            "top" => crate::engine::style::values::VerticalAlign::Top,
            "bottom" => crate::engine::style::values::VerticalAlign::Bottom,
            "baseline" => crate::engine::style::values::VerticalAlign::Baseline,
            _ => crate::engine::style::values::VerticalAlign::Middle,
        };
    }
    if el.tag == "table" {
        if let Some(spacing) = el
            .attr("cellspacing")
            .and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok())
        {
            style.border_spacing = spacing.max(0.0);
        }
        if let Some(width) = el.attr("border").and_then(|v| {
            v.trim()
                .parse::<f32>()
                .ok()
                .or(Some(1.0))
                .filter(|_| !v.trim().is_empty())
        }) && width > 0.0
        {
            let side = crate::engine::style::values::BorderSide {
                width,
                style: crate::engine::style::values::BorderStyle::Solid,
                color: Some(crate::engine::style::values::Color::rgb(128, 128, 128)),
            };
            style.border = crate::engine::style::values::Edges::all(side);
        }
    }
    if let Some(align) = el
        .attr("align")
        .filter(|_| el.tag != "table" && el.tag != "img")
    {
        let alignment = match align.trim().to_ascii_lowercase().as_str() {
            "center" => Some(TextAlign::LegacyCenter),
            "right" => Some(TextAlign::LegacyRight),
            "left" => Some(TextAlign::LegacyLeft),
            _ => None,
        };
        if let Some(alignment) = alignment {
            style.text_align = match el.tag.as_str() {
                "div" | "p" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => alignment,
                _ => alignment.inline(),
            };
        }
    }
    // `<font size color face>`, still common in mail.
    if el.tag == "font" {
        if let Some(size) = el.attr("size").map(str::trim) {
            const SIZES: [f32; 7] = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
            let level = if let Some(delta) = size.strip_prefix('+') {
                delta.parse::<i32>().ok().map(|d| 3 + d)
            } else if let Some(delta) = size.strip_prefix('-') {
                delta.parse::<i32>().ok().map(|d| 3 - d)
            } else {
                size.parse::<i32>().ok()
            };
            if let Some(level) = level {
                style.font_size = SIZES[(level.clamp(1, 7) - 1) as usize];
                if let Some(ratio) = style.line_height_ratio {
                    style.line_height = style.font_size * if ratio < 0.0 { 1.15 } else { ratio };
                }
            }
        }
        if let Some(color) = el
            .attr("color")
            .and_then(crate::engine::style::values::parse_color)
        {
            style.color = color;
        }
        if let Some(face) = el.attr("face").filter(|face| !face.trim().is_empty()) {
            style.font_family = face.to_owned();
        }
    }
    if el.tag == "table"
        && let Some(cp) = el
            .attr("cellpadding")
            .and_then(|s| s.trim().parse::<f32>().ok())
        && cp == 0.0
    {
        std::sync::Arc::make_mut(&mut style.custom_properties)
            .insert("--we-cellpadding".to_owned(), "0".to_owned());
    }
    if matches!(el.tag.as_str(), "td" | "th")
        && style
            .custom_properties
            .get("--we-cellpadding")
            .map(String::as_str)
            == Some("0")
    {
        style.padding =
            crate::engine::style::values::Edges::all(crate::engine::style::values::Length::Px(0.0));
    }
}

#[allow(dead_code)]
fn _ensure_specificity_used(_: Specificity) {}
