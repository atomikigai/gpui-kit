//! Spec-compliant HTML5 parser backed by `html5ever 0.40`, building [`DomTree`] directly
//! in a single pass with zero intermediate tree conversions.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute as HtmlAttr, LocalName, Namespace, QualName, ns};
use smallvec::SmallVec;

use crate::engine::dom::tree::{Attribute, DomTree, NodeData, NodeId};

/// Wrapper implementing `html5ever::interface::ElemName` via an owned `QualName` so
/// `TreeSink::elem_name` needs zero unsafe code.
#[derive(Debug)]
struct OwnedElemName(QualName);

impl html5ever::interface::ElemName for OwnedElemName {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

struct ArenaSink {
    tree: RefCell<DomTree>,
    quirks: Cell<QuirksMode>,
    qual_names: RefCell<Vec<Option<QualName>>>,
}

impl ArenaSink {
    fn new() -> Self {
        Self {
            tree: RefCell::new(DomTree::new()),
            quirks: Cell::new(QuirksMode::NoQuirks),
            qual_names: RefCell::new(vec![None]),
        }
    }

    fn record_qual_name(&self, id: NodeId, name: Option<QualName>) {
        let mut qn = self.qual_names.borrow_mut();
        if qn.len() <= id.index() {
            qn.resize(id.index() + 1, None);
        }
        qn[id.index()] = name;
    }
}

impl TreeSink for ArenaSink {
    type Handle = NodeId;
    type Output = DomTree;
    type ElemName<'a> = OwnedElemName;

    fn finish(self) -> Self::Output {
        let mut tree = self.tree.into_inner();
        tree.quirks = self.quirks.get() == QuirksMode::Quirks;
        tree.ensure_bloom_filters();
        tree
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Self::Handle {
        self.tree.borrow().document()
    }

    fn elem_name<'a>(&'a self, target: &'a Self::Handle) -> Self::ElemName<'a> {
        let qn = self
            .qual_names
            .borrow()
            .get(target.index())
            .and_then(Option::clone)
            .unwrap_or_else(|| QualName::new(None, ns!(html), LocalName::from("div")));
        OwnedElemName(qn)
    }

    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<HtmlAttr>,
        _flags: ElementFlags,
    ) -> Self::Handle {
        let mut out_attrs = SmallVec::with_capacity(attrs.len());
        for a in attrs {
            out_attrs.push(Attribute {
                name: a.name.local.to_ascii_lowercase().to_string(),
                value: a.value.to_string(),
            });
        }
        let id = self
            .tree
            .borrow_mut()
            .create_element(&*name.local, &*name.ns, out_attrs);
        self.record_qual_name(id, Some(name));
        id
    }

    fn create_comment(&self, text: StrTendril) -> Self::Handle {
        let id = self.tree.borrow_mut().create_comment(text.to_string());
        self.record_qual_name(id, None);
        id
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Self::Handle {
        let id = self.tree.borrow_mut().create_comment(String::new());
        self.record_qual_name(id, None);
        id
    }

    fn append(&self, parent: &Self::Handle, child: NodeOrText<Self::Handle>) {
        let mut tree = self.tree.borrow_mut();
        match child {
            NodeOrText::AppendNode(id) => tree.append_child(*parent, id),
            NodeOrText::AppendText(text) => {
                if let Some(last) = tree.node(*parent).last_child
                    && let Some(NodeData::Text(existing)) = tree.get_mut(last).map(|n| &mut n.data)
                {
                    existing.push_str(&text);
                    return;
                }
                let id = tree.create_text(text.to_string());
                drop(tree);
                self.record_qual_name(id, None);
                self.tree.borrow_mut().append_child(*parent, id);
            }
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Self::Handle,
        prev_element: &Self::Handle,
        child: NodeOrText<Self::Handle>,
    ) {
        let has_parent = self.tree.borrow().node(*element).parent.is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        _public_id: StrTendril,
        _system_id: StrTendril,
    ) {
        let doc = self.tree.borrow().document();
        let id = self.tree.borrow_mut().create_doctype(name.to_string());
        self.record_qual_name(id, None);
        self.tree.borrow_mut().append_child(doc, id);
    }

    fn get_template_contents(&self, target: &Self::Handle) -> Self::Handle {
        *target
    }

    fn same_node(&self, x: &Self::Handle, y: &Self::Handle) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.quirks.set(mode);
    }

    fn append_before_sibling(&self, sibling: &Self::Handle, new_node: NodeOrText<Self::Handle>) {
        let parent = self.tree.borrow().node(*sibling).parent;
        let Some(parent) = parent else {
            return;
        };
        match new_node {
            NodeOrText::AppendNode(id) => {
                self.tree.borrow_mut().insert_before(parent, id, *sibling);
            }
            NodeOrText::AppendText(text) => {
                let id = self.tree.borrow_mut().create_text(text.to_string());
                self.record_qual_name(id, None);
                self.tree.borrow_mut().insert_before(parent, id, *sibling);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &Self::Handle, attrs: Vec<HtmlAttr>) {
        let mut tree = self.tree.borrow_mut();
        for attr in attrs {
            let name = attr.name.local.to_ascii_lowercase().to_string();
            let missing = tree
                .get(*target)
                .and_then(|n| n.as_element())
                .is_some_and(|e| !e.has_attr(&name));
            if missing {
                tree.set_attr(*target, &name, attr.value.to_string());
            }
        }
    }

    fn remove_from_parent(&self, target: &Self::Handle) {
        self.tree.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &Self::Handle, new_parent: &Self::Handle) {
        let children: SmallVec<[NodeId; 8]> = self.tree.borrow().children(*node).collect();
        let mut tree = self.tree.borrow_mut();
        for child in children {
            tree.append_child(*new_parent, child);
        }
    }
}

/// Parses a complete HTML5 document into a [`DomTree`].
pub fn parse_document(html: &str) -> DomTree {
    let sink = ArenaSink::new();
    html5ever::parse_document(sink, html5ever::ParseOpts::default()).one(html)
}

/// Parses an HTML5 fragment in the context of `context_tag` (e.g. `"div"`).
pub fn parse_fragment(html: &str, context_tag: &str) -> DomTree {
    let sink = ArenaSink::new();
    let context_name = QualName::new(None, ns!(html), LocalName::from(context_tag));
    html5ever::parse_fragment(
        sink,
        html5ever::ParseOpts::default(),
        context_name,
        Vec::new(),
        false,
    )
    .one(html)
}
