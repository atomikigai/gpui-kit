//! Flat arena DOM tree with dirty invalidation flags, element state bits, and
//! 64-bit ancestor Bloom filters.

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// Compact 32-bit index into [`DomTree`]'s node arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub u32);

impl NodeId {
    #[inline]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Shadow root encapsulation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShadowRootMode {
    Open,
    Closed,
}

/// Dirty invalidation bitflags inspired by WebKit's `StyleValidity` + layout/paint bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    pub const NONE: Self = Self(0);
    pub const STYLE: Self = Self(1 << 0);
    pub const DESCENDANT_STYLE: Self = Self(1 << 1);
    pub const LAYOUT: Self = Self(1 << 2);
    pub const PAINT: Self = Self(1 << 3);
    pub const ALL: Self = Self(0b0000_1111);

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Interactive pseudo-class state bitflags on an element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NodeState(u16);

impl NodeState {
    pub const NONE: Self = Self(0);
    pub const HOVER: Self = Self(1 << 0);
    pub const FOCUS: Self = Self(1 << 1);
    pub const ACTIVE: Self = Self(1 << 2);
    pub const VISITED: Self = Self(1 << 3);
    pub const CHECKED: Self = Self(1 << 4);
    pub const DISABLED: Self = Self(1 << 5);
    pub const FOCUS_WITHIN: Self = Self(1 << 6);

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub fn set(&mut self, flag: Self, enabled: bool) {
        if enabled {
            self.0 |= flag.0;
        } else {
            self.0 &= !flag.0;
        }
    }

    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }
}

/// HTML attribute (name stored lowercase for HTML elements).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

/// Element payload with pre-parsed classes and cached lowercase tag for O(1) style matching.
#[derive(Clone, Debug)]
pub struct ElementData {
    /// Lowercase local tag name (e.g. `"div"`, `"a"`, `"svg"`).
    pub tag: String,
    /// Namespace URI (`""` or `"http://www.w3.org/1999/xhtml"` for HTML, `"http://www.w3.org/2000/svg"` for SVG).
    pub namespace: String,
    pub attrs: SmallVec<[Attribute; 4]>,
    pub id: Option<String>,
    pub classes: SmallVec<[String; 4]>,
    /// Pre-hashed Bloom bit contribution of this element (tag, id, classes).
    pub self_bloom: u64,
    /// Live form control value (for `<input>`, `<textarea>`, `<select>`).
    pub form_value: Option<String>,
    /// Live checked state (for `<input type="checkbox|radio">`).
    pub checked: bool,
    /// Shadow root attached to this host, if any.
    pub shadow_root: Option<NodeId>,
}

impl ElementData {
    pub fn new(tag: String, namespace: String, attrs: SmallVec<[Attribute; 4]>) -> Self {
        let mut el = Self {
            tag,
            namespace,
            attrs,
            id: None,
            classes: SmallVec::new(),
            self_bloom: 0,
            form_value: None,
            checked: false,
            shadow_root: None,
        };
        el.rebuild_caches();
        el
    }

    /// Recomputes cached `id`, `classes`, `self_bloom`, and initial form defaults from `attrs`.
    pub fn rebuild_caches(&mut self) {
        self.id = None;
        self.classes.clear();
        let mut mask = bloom_bit(hash_ident_lower(&self.tag));
        for attr in &self.attrs {
            if attr.name.eq_ignore_ascii_case("id") && !attr.value.is_empty() {
                self.id = Some(attr.value.clone());
                mask |= bloom_bit(hash_ident_lower(&attr.value));
            } else if attr.name.eq_ignore_ascii_case("class") {
                for cls in attr.value.split_ascii_whitespace() {
                    if !cls.is_empty() {
                        mask |= bloom_bit(hash_ident_lower(cls));
                        self.classes.push(cls.to_owned());
                    }
                }
            }
        }
        self.self_bloom = mask;
    }

    #[inline]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| a.value.as_str())
    }

    #[inline]
    pub fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    #[inline]
    pub fn has_class(&self, cls: &str) -> bool {
        self.classes.iter().any(|c| c == cls)
    }

    #[inline]
    pub fn is_svg(&self) -> bool {
        self.namespace == "http://www.w3.org/2000/svg" || self.tag == "svg"
    }

    pub fn effective_value(&self) -> &str {
        if let Some(ref v) = self.form_value {
            v.as_str()
        } else {
            self.attr("value").unwrap_or("")
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.has_attr("disabled")
    }
}

/// Kind of node stored in the DOM arena.
#[derive(Clone, Debug)]
pub enum NodeData {
    Document,
    Doctype { name: String },
    Element(Box<ElementData>),
    Text(String),
    Comment(String),
    ShadowRoot { host: NodeId, mode: ShadowRootMode },
}

/// Single arena node with intrusive sibling/child links for O(1) tree edits.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub data: NodeData,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
    pub dirty: DirtyFlags,
    pub state: NodeState,
    /// Ancestor Bloom filter: bitwise OR of `self_bloom` for all strict ancestors.
    pub ancestor_bloom: u64,
    /// True once removed from the live arena (tombstone keeps indices stable).
    pub removed: bool,
}

impl Node {
    #[inline]
    pub fn as_element(&self) -> Option<&ElementData> {
        match &self.data {
            NodeData::Element(el) => Some(el),
            _ => None,
        }
    }

    #[inline]
    pub fn as_element_mut(&mut self) -> Option<&mut ElementData> {
        match &mut self.data {
            NodeData::Element(el) => Some(el),
            _ => None,
        }
    }

    #[inline]
    pub fn as_text(&self) -> Option<&str> {
        match &self.data {
            NodeData::Text(t) => Some(t.as_str()),
            _ => None,
        }
    }
}

/// Fast FNV-1a 64-bit ASCII-lowercased hash for Bloom filters and quick selector checks.
#[inline]
pub fn hash_ident_lower(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= u64::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Maps a 64-bit hash into two set bits in a 64-bit Bloom mask (reduces false positives).
#[inline]
pub const fn bloom_bit(hash: u64) -> u64 {
    let b1 = 1u64 << (hash & 63);
    let b2 = 1u64 << ((hash >> 6) & 63);
    b1 | b2
}

/// Arena-backed DOM tree.
#[derive(Clone, Debug)]
pub struct DomTree {
    /// Parsed without a standards doctype: Chrome then lays tables out in quirks mode.
    pub quirks: bool,
    nodes: Vec<Node>,
    document: NodeId,
    id_index: FxHashMap<String, NodeId>,
    epoch: u64,
    bloom_dirty: bool,
}

impl Default for DomTree {
    fn default() -> Self {
        Self::new()
    }
}

impl DomTree {
    pub fn new() -> Self {
        let doc = Node {
            id: NodeId(0),
            data: NodeData::Document,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            dirty: DirtyFlags::ALL,
            state: NodeState::NONE,
            ancestor_bloom: 0,
            removed: false,
        };
        Self {
            quirks: false,
            nodes: vec![doc],
            document: NodeId(0),
            id_index: FxHashMap::default(),
            epoch: 1,
            bloom_dirty: true,
        }
    }

    #[inline]
    pub const fn document(&self) -> NodeId {
        self.document
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[inline]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    #[inline]
    pub fn bump_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    #[inline]
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index()).filter(|n| !n.removed)
    }

    #[inline]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id.index()).filter(|n| !n.removed)
    }

    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    #[inline]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn create_node(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        let mut state = NodeState::NONE;
        if let NodeData::Element(ref el) = data {
            if el.has_attr("checked") {
                state.set(NodeState::CHECKED, true);
            }
            if el.has_attr("disabled") {
                state.set(NodeState::DISABLED, true);
            }
            if let Some(ref el_id) = el.id {
                self.id_index.entry(el_id.clone()).or_insert(id);
            }
        }
        let mut node = Node {
            id,
            data,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            dirty: DirtyFlags::ALL,
            state,
            ancestor_bloom: 0,
            removed: false,
        };
        if let NodeData::Element(ref mut el) = node.data
            && el.has_attr("checked")
        {
            el.checked = true;
        }
        self.nodes.push(node);
        self.bump_epoch();
        self.bloom_dirty = true;
        id
    }

    pub fn create_element(
        &mut self,
        tag: impl Into<String>,
        namespace: impl Into<String>,
        attrs: SmallVec<[Attribute; 4]>,
    ) -> NodeId {
        let tag = tag.into().to_ascii_lowercase();
        let el = ElementData::new(tag, namespace.into(), attrs);
        self.create_node(NodeData::Element(Box::new(el)))
    }

    pub fn create_text(&mut self, text: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Text(text.into()))
    }

    pub fn create_comment(&mut self, comment: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Comment(comment.into()))
    }

    pub fn create_doctype(&mut self, name: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Doctype { name: name.into() })
    }

    /// Detaches `child` from its current parent without marking it removed.
    pub fn detach(&mut self, child: NodeId) {
        let Some(parent) = self.nodes.get(child.index()).and_then(|n| n.parent) else {
            return;
        };
        let prev = self.nodes[child.index()].prev_sibling;
        let next = self.nodes[child.index()].next_sibling;

        if let Some(p) = prev {
            self.nodes[p.index()].next_sibling = next;
        } else {
            self.nodes[parent.index()].first_child = next;
        }
        if let Some(n) = next {
            self.nodes[n.index()].prev_sibling = prev;
        } else {
            self.nodes[parent.index()].last_child = prev;
        }

        let node = &mut self.nodes[child.index()];
        node.parent = None;
        node.prev_sibling = None;
        node.next_sibling = None;
        self.mark_dirty(parent, DirtyFlags::ALL);
        self.bloom_dirty = true;
        self.bump_epoch();
    }

    /// Appends `child` as the last child of `parent`.
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        if parent == child {
            return;
        }
        if self.nodes[child.index()].parent.is_some() {
            self.detach(child);
        }
        let prev_last = self.nodes[parent.index()].last_child;
        if let Some(last) = prev_last {
            self.nodes[last.index()].next_sibling = Some(child);
        } else {
            self.nodes[parent.index()].first_child = Some(child);
        }
        self.nodes[parent.index()].last_child = Some(child);
        let c = &mut self.nodes[child.index()];
        c.parent = Some(parent);
        c.prev_sibling = prev_last;
        c.next_sibling = None;
        c.removed = false;

        self.mark_dirty(child, DirtyFlags::ALL);
        self.mark_dirty(parent, DirtyFlags::LAYOUT);
        self.bloom_dirty = true;
        self.bump_epoch();
    }

    /// Inserts `new_child` immediately before `reference` under `reference`'s parent.
    pub fn insert_before(&mut self, parent: NodeId, new_child: NodeId, reference: NodeId) {
        if new_child == reference || new_child == parent {
            return;
        }
        if self.nodes[reference.index()].parent != Some(parent) {
            self.append_child(parent, new_child);
            return;
        }
        if self.nodes[new_child.index()].parent.is_some() {
            self.detach(new_child);
        }
        let prev = self.nodes[reference.index()].prev_sibling;
        if let Some(p) = prev {
            self.nodes[p.index()].next_sibling = Some(new_child);
        } else {
            self.nodes[parent.index()].first_child = Some(new_child);
        }
        self.nodes[reference.index()].prev_sibling = Some(new_child);
        let c = &mut self.nodes[new_child.index()];
        c.parent = Some(parent);
        c.prev_sibling = prev;
        c.next_sibling = Some(reference);
        c.removed = false;

        self.mark_dirty(new_child, DirtyFlags::ALL);
        self.mark_dirty(parent, DirtyFlags::LAYOUT);
        self.bloom_dirty = true;
        self.bump_epoch();
    }

    /// Removes `node` from its parent and clears children links.
    pub fn remove_child(&mut self, node: NodeId) {
        self.detach(node);
        if let Some(el) = self.nodes[node.index()].as_element()
            && let Some(ref el_id) = el.id
            && self.id_index.get(el_id) == Some(&node)
        {
            self.id_index.remove(el_id);
        }
    }

    /// Removes all children of `parent`.
    pub fn clear_children(&mut self, parent: NodeId) {
        let children: SmallVec<[NodeId; 8]> = self.children(parent).collect();
        for child in children {
            self.remove_child(child);
        }
    }

    /// Attaches a shadow root to an element host.
    pub fn attach_shadow(&mut self, host: NodeId, mode: ShadowRootMode) -> Option<NodeId> {
        let is_el = matches!(self.get(host).map(|n| &n.data), Some(NodeData::Element(_)));
        if !is_el {
            return None;
        }
        if self
            .get(host)
            .and_then(Node::as_element)
            .and_then(|e| e.shadow_root)
            .is_some()
        {
            return None;
        }
        let root_id = self.create_node(NodeData::ShadowRoot { host, mode });
        if let Some(el) = self.nodes[host.index()].as_element_mut() {
            el.shadow_root = Some(root_id);
        }
        self.mark_dirty(host, DirtyFlags::ALL);
        Some(root_id)
    }

    /// Sets an attribute on an element and triggers scoped style/layout invalidation.
    pub fn set_attr(&mut self, id: NodeId, name: &str, value: String) {
        let lower = name.to_ascii_lowercase();
        let old_id = self
            .nodes
            .get(id.index())
            .and_then(Node::as_element)
            .and_then(|e| e.id.clone());
        let Some(node) = self.nodes.get_mut(id.index()) else {
            return;
        };
        let NodeData::Element(ref mut el) = node.data else {
            return;
        };
        if let Some(existing) = el
            .attrs
            .iter_mut()
            .find(|a| a.name.eq_ignore_ascii_case(&lower))
        {
            if existing.value == value {
                return;
            }
            existing.value = value;
        } else {
            el.attrs.push(Attribute {
                name: lower.clone(),
                value,
            });
        }
        if lower == "disabled" {
            node.state.set(NodeState::DISABLED, true);
        } else if lower == "checked" {
            el.checked = true;
            node.state.set(NodeState::CHECKED, true);
        }
        el.rebuild_caches();
        let new_id = el.id.clone();

        if lower == "id" {
            if let Some(old) = old_id
                && self.id_index.get(&old) == Some(&id)
            {
                self.id_index.remove(&old);
            }
            if let Some(new) = new_id {
                self.id_index.insert(new, id);
            }
        }
        self.bloom_dirty = true;
        self.mark_dirty(id, DirtyFlags::ALL);
        self.bump_epoch();
    }

    /// Removes an attribute from an element.
    pub fn remove_attr(&mut self, id: NodeId, name: &str) {
        let lower = name.to_ascii_lowercase();
        let old_id = self
            .nodes
            .get(id.index())
            .and_then(Node::as_element)
            .and_then(|e| e.id.clone());
        let Some(node) = self.nodes.get_mut(id.index()) else {
            return;
        };
        let NodeData::Element(ref mut el) = node.data else {
            return;
        };
        let before = el.attrs.len();
        el.attrs.retain(|a| !a.name.eq_ignore_ascii_case(&lower));
        if el.attrs.len() == before {
            return;
        }
        if lower == "disabled" {
            node.state.set(NodeState::DISABLED, false);
        } else if lower == "checked" {
            el.checked = false;
            node.state.set(NodeState::CHECKED, false);
        }
        el.rebuild_caches();
        if lower == "id"
            && let Some(old) = old_id
            && self.id_index.get(&old) == Some(&id)
        {
            self.id_index.remove(&old);
        }
        self.bloom_dirty = true;
        self.mark_dirty(id, DirtyFlags::ALL);
        self.bump_epoch();
    }

    /// Updates interactive pseudo-class state (hover/focus/active) and returns true if changed.
    pub fn set_state(&mut self, id: NodeId, flag: NodeState, enabled: bool) -> bool {
        let Some(node) = self.nodes.get_mut(id.index()) else {
            return false;
        };
        if node.state.contains(flag) == enabled {
            return false;
        }
        node.state.set(flag, enabled);
        self.mark_dirty(id, DirtyFlags::STYLE);
        self.bump_epoch();
        true
    }

    /// Updates live value of a form control (`<input>`, `<textarea>`, `<select>`).
    pub fn set_form_value(&mut self, id: NodeId, value: String) {
        if let Some(el) = self
            .nodes
            .get_mut(id.index())
            .and_then(Node::as_element_mut)
        {
            if el.form_value.as_deref() == Some(value.as_str()) {
                return;
            }
            el.form_value = Some(value);
            self.mark_dirty(id, DirtyFlags::LAYOUT);
            self.mark_dirty(id, DirtyFlags::PAINT);
            self.bump_epoch();
        }
    }

    /// Toggles checked state of checkbox/radio input.
    pub fn set_checked(&mut self, id: NodeId, checked: bool) {
        if let Some(node) = self.nodes.get_mut(id.index()) {
            node.state.set(NodeState::CHECKED, checked);
            if let Some(el) = node.as_element_mut() {
                el.checked = checked;
            }
            self.mark_dirty(id, DirtyFlags::STYLE);
            self.mark_dirty(id, DirtyFlags::PAINT);
            self.bump_epoch();
        }
    }

    /// Replaces the text contents of a node (for text nodes edits in-place; for elements replaces children).
    pub fn set_text_content(&mut self, id: NodeId, text: String) {
        if let Some(NodeData::Text(t)) = self.nodes.get_mut(id.index()).map(|n| &mut n.data) {
            if *t == text {
                return;
            }
            *t = text;
            if let Some(parent) = self.nodes[id.index()].parent {
                self.mark_dirty(parent, DirtyFlags::LAYOUT);
            }
            self.mark_dirty(id, DirtyFlags::ALL);
            self.bump_epoch();
            return;
        }
        self.clear_children(id);
        if !text.is_empty() {
            let txt = self.create_text(text);
            self.append_child(id, txt);
        }
        self.mark_dirty(id, DirtyFlags::ALL);
    }

    /// Marks `id` dirty and propagates `DESCENDANT_STYLE` / `LAYOUT` / `PAINT` up to root.
    pub fn mark_dirty(&mut self, id: NodeId, flags: DirtyFlags) {
        if let Some(node) = self.nodes.get_mut(id.index()) {
            node.dirty.insert(flags);
        }
        let mut cur = self.nodes.get(id.index()).and_then(|n| n.parent);
        let mut up_flags = DirtyFlags::NONE;
        if flags.contains(DirtyFlags::STYLE) || flags.contains(DirtyFlags::DESCENDANT_STYLE) {
            up_flags.insert(DirtyFlags::DESCENDANT_STYLE);
        }
        if flags.contains(DirtyFlags::LAYOUT) {
            up_flags.insert(DirtyFlags::LAYOUT);
        }
        if flags.contains(DirtyFlags::PAINT) {
            up_flags.insert(DirtyFlags::PAINT);
        }
        if up_flags.is_empty() {
            return;
        }
        while let Some(pid) = cur {
            let pnode = &mut self.nodes[pid.index()];
            if pnode.dirty.contains(up_flags) {
                break;
            }
            pnode.dirty.insert(up_flags);
            cur = pnode.parent;
        }
    }

    /// Clears dirty flags across all nodes after a full style/layout/paint pass.
    pub fn clear_all_dirty(&mut self, flags: DirtyFlags) {
        for node in &mut self.nodes {
            node.dirty.remove(flags);
        }
    }

    /// Recomputes 64-bit ancestor Bloom filter masks if the tree structure changed.
    pub fn ensure_bloom_filters(&mut self) {
        if !self.bloom_dirty {
            return;
        }
        let mut stack: Vec<(NodeId, u64)> = Vec::with_capacity(64);
        stack.push((self.document, 0));
        while let Some((id, inherited)) = stack.pop() {
            let node = &mut self.nodes[id.index()];
            node.ancestor_bloom = inherited;
            let next_mask = match &node.data {
                NodeData::Element(el) => inherited | el.self_bloom,
                _ => inherited,
            };
            let mut child = node.last_child;
            while let Some(cid) = child {
                stack.push((cid, next_mask));
                child = self.nodes[cid.index()].prev_sibling;
            }
        }
        self.bloom_dirty = false;
    }

    /// Direct children iterator.
    #[inline]
    pub fn children(&self, parent: NodeId) -> ChildrenIter<'_> {
        let next = self.nodes.get(parent.index()).and_then(|n| n.first_child);
        ChildrenIter { tree: self, next }
    }

    /// Direct element children iterator.
    #[inline]
    pub fn element_children(&self, parent: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(parent)
            .filter(|&id| matches!(self.nodes[id.index()].data, NodeData::Element(_)))
    }

    /// Pre-order descendants iterator (does not include `root` itself).
    pub fn descendants(&self, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = Vec::with_capacity(32);
        let mut c = self.nodes.get(root.index()).and_then(|n| n.last_child);
        while let Some(cid) = c {
            stack.push(cid);
            c = self.nodes[cid.index()].prev_sibling;
        }
        while let Some(id) = stack.pop() {
            out.push(id);
            let mut child = self.nodes[id.index()].last_child;
            while let Some(cid) = child {
                stack.push(cid);
                child = self.nodes[cid.index()].prev_sibling;
            }
        }
        out
    }

    /// O(1) lookup by HTML `id` attribute.
    pub fn get_element_by_id(&self, id: &str) -> Option<NodeId> {
        if let Some(&nid) = self.id_index.get(id)
            && let Some(node) = self.get(nid)
            && node.parent.is_some()
            && node.as_element().and_then(|e| e.id.as_deref()) == Some(id)
        {
            return Some(nid);
        }
        // Fallback linear scan if multiple nodes shared an id and the indexed one was detached.
        for nid in self.descendants(self.document) {
            if let Some(el) = self.nodes[nid.index()].as_element()
                && el.id.as_deref() == Some(id)
            {
                return Some(nid);
            }
        }
        None
    }

    /// Returns the first `<html>` element under document.
    pub fn document_element(&self) -> Option<NodeId> {
        self.element_children(self.document).find(|&id| {
            self.nodes[id.index()]
                .as_element()
                .is_some_and(|e| e.tag == "html")
        })
    }

    /// Returns the `<head>` element if present.
    pub fn head(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html).find(|&id| {
            self.nodes[id.index()]
                .as_element()
                .is_some_and(|e| e.tag == "head")
        })
    }

    /// Returns the `<body>` element if present.
    pub fn body(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html).find(|&id| {
            self.nodes[id.index()]
                .as_element()
                .is_some_and(|e| e.tag == "body")
        })
    }

    /// Returns the `<title>` text if present.
    pub fn title(&self) -> String {
        for id in self.descendants(self.document) {
            if let Some(el) = self.nodes[id.index()].as_element()
                && el.tag == "title"
            {
                return self.text_content(id).trim().to_owned();
            }
        }
        String::new()
    }

    /// Concatenated text content of `root` and its descendants (standard `Node.textContent`).
    pub fn text_content(&self, root: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(root, &mut out, false);
        out
    }

    /// Visible-ish text skipping `<script>`, `<style>`, `<noscript>`, `<template>`.
    pub fn visible_text(&self, root: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(root, &mut out, true);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String, skip_non_rendered: bool) {
        match &self.nodes[id.index()].data {
            NodeData::Text(t) => out.push_str(t),
            NodeData::Element(el) => {
                if skip_non_rendered
                    && matches!(
                        el.tag.as_str(),
                        "script" | "style" | "noscript" | "template" | "head"
                    )
                {
                    return;
                }
                if skip_non_rendered && el.tag == "br" {
                    out.push('\n');
                    return;
                }
                let mut child = self.nodes[id.index()].first_child;
                while let Some(cid) = child {
                    self.collect_text(cid, out, skip_non_rendered);
                    child = self.nodes[cid.index()].next_sibling;
                }
            }
            NodeData::Document | NodeData::ShadowRoot { .. } => {
                let mut child = self.nodes[id.index()].first_child;
                while let Some(cid) = child {
                    self.collect_text(cid, out, skip_non_rendered);
                    child = self.nodes[cid.index()].next_sibling;
                }
            }
            _ => {}
        }
    }

    /// Finds all elements with a given lowercase tag name in document order.
    pub fn elements_by_tag(&self, tag: &str) -> Vec<NodeId> {
        let lower = tag.to_ascii_lowercase();
        let all = lower == "*";
        self.descendants(self.document)
            .into_iter()
            .filter(|&id| {
                self.nodes[id.index()]
                    .as_element()
                    .is_some_and(|e| all || e.tag == lower)
            })
            .collect()
    }

    /// Returns 1-based element index among parent's element children and total element siblings.
    pub fn element_child_index(&self, id: NodeId) -> Option<(usize, usize)> {
        let parent = self.nodes.get(id.index())?.parent?;
        let mut idx = 0usize;
        let mut found = None;
        for cid in self.element_children(parent) {
            idx += 1;
            if cid == id {
                found = Some(idx);
            }
        }
        found.map(|i| (i, idx))
    }

    /// Walks up from `id` to find the nearest ancestor `<a href="...">` element.
    pub fn enclosing_link(&self, mut id: NodeId) -> Option<(NodeId, String)> {
        loop {
            let node = self.get(id)?;
            if let Some(el) = node.as_element()
                && el.tag == "a"
                && let Some(href) = el.attr("href")
            {
                return Some((id, href.to_owned()));
            }
            id = node.parent?;
        }
    }
}

pub struct ChildrenIter<'a> {
    tree: &'a DomTree,
    next: Option<NodeId>,
}

impl Iterator for ChildrenIter<'_> {
    type Item = NodeId;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        self.next = self.tree.nodes[cur.index()].next_sibling;
        Some(cur)
    }
}
