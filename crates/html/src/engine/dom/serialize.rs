//! HTML serializer for `outerHTML`, `innerHTML`, and CDP `DOM.getOuterHTML`.

use crate::engine::dom::tree::{DomTree, NodeData, NodeId};

fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_raw_text_element(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"
    )
}

fn escape_text(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn escape_attr(val: &str, out: &mut String) {
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

pub fn serialize_outer_html(tree: &DomTree, id: NodeId) -> String {
    let mut out = String::new();
    write_node(tree, id, &mut out, false);
    out
}

pub fn serialize_inner_html(tree: &DomTree, id: NodeId) -> String {
    let mut out = String::new();
    let raw = tree
        .get(id)
        .and_then(|n| n.as_element())
        .is_some_and(|e| is_raw_text_element(&e.tag));
    for child in tree.children(id) {
        write_node(tree, child, &mut out, raw);
    }
    out
}

fn write_node(tree: &DomTree, id: NodeId, out: &mut String, raw_parent: bool) {
    let Some(node) = tree.get(id) else {
        return;
    };
    match &node.data {
        NodeData::Document | NodeData::ShadowRoot { .. } => {
            for child in tree.children(id) {
                write_node(tree, child, out, false);
            }
        }
        NodeData::Doctype { name } => {
            out.push_str("<!DOCTYPE ");
            out.push_str(name);
            out.push('>');
        }
        NodeData::Text(text) => {
            if raw_parent {
                out.push_str(text);
            } else {
                escape_text(text, out);
            }
        }
        NodeData::Comment(text) => {
            out.push_str("<!--");
            out.push_str(text);
            out.push_str("-->");
        }
        NodeData::Element(el) => {
            out.push('<');
            out.push_str(&el.tag);
            for attr in &el.attrs {
                out.push(' ');
                out.push_str(&attr.name);
                out.push_str("=\"");
                escape_attr(&attr.value, out);
                out.push('"');
            }
            out.push('>');
            if !is_void_element(&el.tag) {
                let raw = is_raw_text_element(&el.tag);
                for child in tree.children(id) {
                    write_node(tree, child, out, raw);
                }
                out.push_str("</");
                out.push_str(&el.tag);
                out.push('>');
            }
        }
    }
}
