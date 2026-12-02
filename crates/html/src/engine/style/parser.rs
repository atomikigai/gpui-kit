//! CSS stylesheet & declaration parser backed by `cssparser 0.38`.
//!
//! Handles style rules, `@media`, `@supports`, `@layer`, `@import`, custom properties (`--*`),
//! `var()`, `calc()`/`min()`/`max()`/`clamp()`, gradients, shadows, and CSS shorthands.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::engine::style::selector::{SelectorList, parse_selector_list, split_top_level};
use crate::engine::style::values::{
    AlignItems, BackgroundImage, BackgroundRepeat, BackgroundSize, BorderSide, BorderStyle,
    BoxShadow, BoxSizing, Color, ComputedStyle, Cursor, Dimension, Display, FlexDirection,
    FlexWrap, FontStyle, GradientStop, GridTrack, JustifyContent, Length, ObjectFit, Overflow,
    Position, TextAlign, TextDecoration, TextTransform, Transform2D, Visibility, WhiteSpace,
    parse_color,
};

#[derive(Clone, Debug)]
pub struct MediaContext {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub prefers_dark: bool,
    pub print: bool,
}

impl Default for MediaContext {
    fn default() -> Self {
        Self {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            prefers_dark: false,
            print: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Clone, Debug)]
pub struct StyleRule {
    pub selectors: SelectorList,
    /// The selector list as written, for inspectors.
    pub selector_text: String,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFaceRule {
    pub family: String,
    pub src_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedStylesheet {
    pub rules: Vec<StyleRule>,
    pub imports: Vec<String>,
    pub font_faces: Vec<FontFaceRule>,
}

/// Parses a CSS stylesheet, flattening `@media`, `@supports`, and `@layer` blocks for `media`.
pub fn parse_stylesheet(css: &str, media: &MediaContext) -> ParsedStylesheet {
    let mut out = ParsedStylesheet::default();
    // `<!--` and `-->` (CDO/CDC) are ignored at the top level of a style sheet;
    // mail wraps whole `<style>` blocks in them to hide CSS from old clients.
    let stripped = strip_comments(css).replace("<!--", " ").replace("-->", " ");
    parse_block_list(&stripped, media, &mut out);
    out
}

/// Parses an inline `style="..."` attribute into declarations.
pub fn parse_inline_style(style_attr: &str) -> Vec<Declaration> {
    parse_declarations(style_attr)
}

fn strip_comments(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            out.push(b as char);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                out.push(bytes[i] as char);
            } else if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\\' && i + 1 < bytes.len() {
            out.push('\\');
            i += 1;
            let ch = css[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push(' ');
            continue;
        }
        // Preserve multi-byte UTF-8 characters properly
        let ch = css[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_block_list(css: &str, media: &MediaContext, out: &mut ParsedStylesheet) {
    let bytes = css.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let prelude_start = i;
        let mut quote: Option<u8> = None;
        let mut found_brace = false;
        while i < len {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if b == b'\\' && i + 1 < len {
                i += 2;
                continue;
            }
            match b {
                b'"' | b'\'' => {
                    quote = Some(b);
                    i += 1;
                }
                b'{' => {
                    found_brace = true;
                    break;
                }
                b';' => break,
                _ => i += 1,
            }
        }
        let prelude = css[prelude_start..i].trim();
        if i >= len {
            break;
        }
        if !found_brace {
            // At-rule ending in `;` (e.g. `@import url("...");`)
            i += 1;
            if let Some(rest) = prelude.strip_prefix("@import")
                && let Some(url) = extract_css_url_or_string(rest.trim())
            {
                out.imports.push(url);
            }
            continue;
        }

        // Consume matching `{ ... }`
        i += 1;
        let body_start = i;
        let mut depth = 1usize;
        quote = None;
        while i < len && depth > 0 {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if b == b'\\' && i + 1 < len {
                i += 2;
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body_end = if depth == 0 { i - 1 } else { i };
        let body = &css[body_start..body_end];

        if let Some(at_rest) = prelude.strip_prefix('@') {
            let lower = at_rest.to_ascii_lowercase();
            if let Some(q) = lower.strip_prefix("media") {
                if eval_media_query(q.trim(), media) {
                    parse_block_list(body, media, out);
                }
            } else if lower.starts_with("supports") || lower.starts_with("layer") {
                parse_block_list(body, media, out);
            } else if lower.starts_with("font-face") {
                let decls = parse_declarations(body);
                let mut family = None;
                let mut src_url = None;
                for d in decls {
                    if d.name == "font-family" {
                        family = Some(
                            d.value
                                .trim()
                                .trim_matches('"')
                                .trim_matches('\'')
                                .to_owned(),
                        );
                    } else if d.name == "src"
                        && let Some(u) = extract_css_url_or_string(&d.value)
                    {
                        src_url = Some(u);
                    }
                }
                if let (Some(family), Some(src_url)) = (family, src_url) {
                    out.font_faces.push(FontFaceRule { family, src_url });
                }
            }
            // Ignore @keyframes, @font-face, @charset, etc. cleanly for now
            continue;
        }

        let selectors = parse_selector_list(prelude);
        if selectors.selectors.is_empty() {
            continue;
        }
        let declarations = parse_declarations(body);
        if !declarations.is_empty() {
            out.rules.push(StyleRule {
                selectors,
                selector_text: prelude.split_whitespace().collect::<Vec<_>>().join(" "),
                declarations,
            });
        }
    }
}

fn eval_media_query(query: &str, media: &MediaContext) -> bool {
    if query.is_empty() {
        return true;
    }
    for branch in query.split(',') {
        if eval_media_branch(branch.trim(), media) {
            return true;
        }
    }
    false
}

fn eval_media_branch(branch: &str, media: &MediaContext) -> bool {
    let normalized: String = branch
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut negate = false;
    let b = if let Some(rest) = normalized.strip_prefix("not ") {
        negate = true;
        rest.trim()
    } else {
        normalized
            .strip_prefix("only ")
            .unwrap_or(&normalized)
            .trim()
    };

    let mut ok = true;
    for part in b.split(" and ") {
        let p = part.trim();
        if p == "all" || p.is_empty() {
            continue;
        }
        if p == "print" {
            ok &= media.print;
            continue;
        }
        if p == "screen" {
            ok &= !media.print;
            continue;
        }
        if let Some(inner) = p.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            if let Some((feat, val)) = inner.split_once(':') {
                let feat = feat.trim();
                let val = val.trim();
                match feat {
                    "min-width" => {
                        if let Some(px) = parse_px_only(val) {
                            ok &= media.viewport_width >= px;
                        }
                    }
                    "max-width" => {
                        if let Some(px) = parse_px_only(val) {
                            ok &= media.viewport_width <= px;
                        }
                    }
                    "min-height" => {
                        if let Some(px) = parse_px_only(val) {
                            ok &= media.viewport_height >= px;
                        }
                    }
                    "max-height" => {
                        if let Some(px) = parse_px_only(val) {
                            ok &= media.viewport_height <= px;
                        }
                    }
                    "prefers-color-scheme" => {
                        ok &= (val == "dark") == media.prefers_dark;
                    }
                    "pointer" | "any-pointer" => {
                        ok &= val != "coarse";
                    }
                    "hover" | "any-hover" => {
                        ok &= val == "hover";
                    }
                    _ => {}
                }
            } else if let Some(res) = eval_media_range(inner.trim(), media) {
                ok &= res;
            }
        }
    }
    if negate { !ok } else { ok }
}

/// Evaluates CSS Media Queries Level 4 range expressions like `width>=768px`, `width < 40rem`,
/// `height >= 800px`, or `640px <= width < 1024px`.
fn eval_media_range(expr: &str, media: &MediaContext) -> Option<bool> {
    let s: String = expr.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let lower = s.to_ascii_lowercase();
    for (feat, actual) in [
        ("width", media.viewport_width),
        ("height", media.viewport_height),
    ] {
        let Some(pos) = lower.find(feat) else {
            continue;
        };
        let lhs = &lower[..pos];
        let rhs = &lower[pos + feat.len()..];
        let mut ok = true;
        let mut matched = false;
        if !lhs.is_empty() {
            if let Some(v) = lhs.strip_suffix("<=").and_then(parse_px_only) {
                ok &= v <= actual;
                matched = true;
            } else if let Some(v) = lhs.strip_suffix(">=").and_then(parse_px_only) {
                ok &= v >= actual;
                matched = true;
            } else if let Some(v) = lhs.strip_suffix('<').and_then(parse_px_only) {
                ok &= v < actual;
                matched = true;
            } else if let Some(v) = lhs.strip_suffix('>').and_then(parse_px_only) {
                ok &= v > actual;
                matched = true;
            }
        }
        if !rhs.is_empty() {
            if let Some(v) = rhs.strip_prefix(">=").and_then(parse_px_only) {
                ok &= actual >= v;
                matched = true;
            } else if let Some(v) = rhs.strip_prefix("<=").and_then(parse_px_only) {
                ok &= actual <= v;
                matched = true;
            } else if let Some(v) = rhs.strip_prefix('>').and_then(parse_px_only) {
                ok &= actual > v;
                matched = true;
            } else if let Some(v) = rhs.strip_prefix('<').and_then(parse_px_only) {
                ok &= actual < v;
                matched = true;
            } else if let Some(v) = rhs.strip_prefix('=').and_then(parse_px_only) {
                ok &= (actual - v).abs() < 0.5;
                matched = true;
            }
        }
        if matched {
            return Some(ok);
        }
    }
    None
}

fn parse_px_only(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("px") {
        v.trim().parse().ok()
    } else if let Some(v) = s.strip_suffix("em").or_else(|| s.strip_suffix("rem")) {
        v.trim().parse::<f32>().ok().map(|n| n * 16.0)
    } else {
        s.parse().ok()
    }
}

fn parse_declarations(body: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for raw in split_top_level(body, ';') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((name, val)) = trimmed.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let name = if name.starts_with("--") {
            name.to_owned()
        } else {
            name.to_ascii_lowercase()
        };
        let mut val = val.trim();
        let mut important = false;
        if let Some(before) = strip_important(val) {
            val = before;
            important = true;
        }
        if !val.is_empty() {
            out.push(Declaration {
                name,
                value: val.to_owned(),
                important,
            });
        }
    }
    out
}

fn strip_important(val: &str) -> Option<&str> {
    let trimmed = val.trim_end();
    if trimmed.len() >= 10 {
        let tail = &trimmed[trimmed.len() - 10..];
        if tail.eq_ignore_ascii_case("!important") {
            return Some(trimmed[..trimmed.len() - 10].trim_end());
        }
    }
    None
}

/// Resolves CSS `var(--name, fallback)` and `env(name, fallback)` expressions.
pub fn substitute_vars(raw: &str, custom_props: &FxHashMap<String, String>) -> String {
    if !raw.contains("var(") && !raw.contains("env(") {
        return raw.to_owned();
    }
    let mut result = raw.to_owned();
    for _ in 0..16 {
        let var_pos = result.find("var(");
        let env_pos = result.find("env(");
        let (pos, is_env) = match (var_pos, env_pos) {
            (Some(v), Some(e)) => {
                if v <= e {
                    (v, false)
                } else {
                    (e, true)
                }
            }
            (Some(v), None) => (v, false),
            (None, Some(e)) => (e, true),
            (None, None) => break,
        };
        let after = &result[pos + 4..];
        let mut depth = 1usize;
        let mut end = None;
        for (idx, ch) in after.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end_idx) = end else {
            break;
        };
        let inner = &after[..end_idx];
        let (var_name, fallback) = match inner.split_once(',') {
            Some((n, fb)) => (n.trim(), Some(fb.trim())),
            None => (inner.trim(), None),
        };
        let replacement = if is_env {
            fallback.unwrap_or("0px")
        } else {
            custom_props
                .get(var_name)
                .map(String::as_str)
                .or(fallback)
                .unwrap_or("")
        };
        let mut next = String::with_capacity(result.len());
        next.push_str(&result[..pos]);
        next.push_str(replacement);
        next.push_str(&after[end_idx + 1..]);
        result = next;
    }
    result
}

/// Applies a single declaration to `style` (using `parent` for `inherit`, `root_font_px` for `rem`).
pub fn apply_declaration(
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    decl: &Declaration,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) {
    if decl.name.starts_with("--") {
        Arc::make_mut(&mut style.custom_properties).insert(decl.name.clone(), decl.value.clone());
        return;
    }
    let resolved = substitute_vars(&decl.value, &style.custom_properties);
    let val = resolved.trim();
    if val.is_empty() {
        return;
    }
    let lower = val.to_ascii_lowercase();
    let font_px = style.font_size;

    match decl.name.as_str() {
        "display" => {
            if let Some(d) = parse_display(&lower) {
                style.display = d;
            }
        }
        "float" => {
            style.float = match lower.as_str() {
                "left" => crate::engine::style::values::Float::Left,
                "right" => crate::engine::style::values::Float::Right,
                _ => crate::engine::style::values::Float::None,
            };
        }
        "vertical-align" => {
            style.vertical_align = match lower.as_str() {
                "top" | "text-top" => crate::engine::style::values::VerticalAlign::Top,
                "middle" => crate::engine::style::values::VerticalAlign::Middle,
                "bottom" | "text-bottom" => crate::engine::style::values::VerticalAlign::Bottom,
                _ => crate::engine::style::values::VerticalAlign::Baseline,
            };
        }
        "border-collapse" => style.border_collapse = lower == "collapse",
        "border-spacing" => {
            if let Some(first) = lower.split_whitespace().next()
                && let Some(len) = parse_length(first, style.font_size, root_font_px, vw, vh)
            {
                style.border_spacing = len
                    .resolve(0.0, style.font_size, root_font_px, vw, vh)
                    .max(0.0);
            }
        }
        "position" => {
            style.position = match lower.as_str() {
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" => Position::Sticky,
                _ => Position::Static,
            };
        }
        "box-sizing" => {
            style.box_sizing = if lower == "border-box" {
                BoxSizing::BorderBox
            } else {
                BoxSizing::ContentBox
            };
        }
        "visibility" => {
            style.visibility = match lower.as_str() {
                "hidden" => Visibility::Hidden,
                "collapse" => Visibility::Collapse,
                "inherit" => parent.visibility,
                _ => Visibility::Visible,
            };
        }
        "overflow" => {
            let parts: SmallVec<[&str; 2]> = lower.split_ascii_whitespace().collect();
            if let Some(ox) = parts.first().and_then(|s| parse_overflow(s)) {
                style.overflow_x = ox;
                style.overflow_y = parts.get(1).and_then(|s| parse_overflow(s)).unwrap_or(ox);
            }
        }
        "overflow-x" => {
            if let Some(o) = parse_overflow(&lower) {
                style.overflow_x = o;
            }
        }
        "overflow-y" => {
            if let Some(o) = parse_overflow(&lower) {
                style.overflow_y = o;
            }
        }
        "z-index" => {
            style.z_index = if lower == "auto" {
                None
            } else {
                lower.parse::<i32>().ok()
            };
        }
        "opacity" => {
            if let Ok(v) = lower.parse::<f32>() {
                style.opacity = v.clamp(0.0, 1.0);
            }
        }
        "cursor" => {
            style.cursor = match lower.as_str() {
                "pointer" => Cursor::Pointer,
                "text" => Cursor::Text,
                "default" => Cursor::Default,
                "move" => Cursor::Move,
                "not-allowed" => Cursor::NotAllowed,
                "wait" => Cursor::Wait,
                "crosshair" => Cursor::Crosshair,
                "grab" => Cursor::Grab,
                "grabbing" => Cursor::Grabbing,
                _ => Cursor::Auto,
            };
        }
        "color" => {
            if lower == "inherit" {
                style.color = parent.color;
            } else if let Some(c) = parse_color(val) {
                style.color = c;
            }
        }
        "background-color" => {
            if lower == "currentcolor" {
                style.background_color = style.color;
            } else if let Some(c) = parse_color(val) {
                style.background_color = c;
            }
        }
        "background-image" => {
            style.background_image = parse_bg_image(val);
        }
        "background-position" => {
            if let Some(pos) = parse_bg_position(val, font_px, root_font_px, vw, vh) {
                style.background_position = pos;
            }
        }
        "background-position-x" => {
            if let Some(d) = parse_bg_pos_axis(val, true, font_px, root_font_px, vw, vh) {
                style.background_position[0] = d;
            }
        }
        "background-position-y" => {
            if let Some(d) = parse_bg_pos_axis(val, false, font_px, root_font_px, vw, vh) {
                style.background_position[1] = d;
            }
        }
        "background-size" => {
            if let Some(sz) = parse_bg_size(val, font_px, root_font_px, vw, vh) {
                style.background_size = sz;
            }
        }
        "background-repeat" => {
            if let Some(rep) = parse_bg_repeat(&lower) {
                style.background_repeat = rep;
            }
        }
        "background" => {
            if lower == "none" || lower == "transparent" {
                style.background_color = Color::TRANSPARENT;
                style.background_image = BackgroundImage::None;
            } else if lower.contains("linear-gradient(") || lower.contains("radial-gradient(") {
                style.background_image = parse_bg_image(val);
            } else if lower.contains("url(") {
                style.background_image = parse_bg_image(val);
                let mut pos_toks: SmallVec<[&str; 2]> = SmallVec::new();
                for tok in split_css_tokens(val) {
                    let tl = tok.to_ascii_lowercase();
                    if tl.starts_with("url(") {
                        continue;
                    }
                    if let Some(rep) = parse_bg_repeat(&tl) {
                        style.background_repeat = rep;
                    } else if let Some(c) = parse_color(tok) {
                        style.background_color = c;
                    } else if let Some((before_slash, after_slash)) = tok.split_once('/') {
                        if !before_slash.is_empty() && pos_toks.len() < 2 {
                            pos_toks.push(before_slash);
                        }
                        if let Some(sz) = parse_bg_size(after_slash, font_px, root_font_px, vw, vh)
                        {
                            style.background_size = sz;
                        }
                    } else if pos_toks.len() < 2
                        && parse_bg_pos_axis(
                            tok,
                            pos_toks.is_empty(),
                            font_px,
                            root_font_px,
                            vw,
                            vh,
                        )
                        .is_some()
                    {
                        pos_toks.push(tok);
                    }
                }
                if !pos_toks.is_empty() {
                    let joined = pos_toks.join(" ");
                    if let Some(pos) = parse_bg_position(&joined, font_px, root_font_px, vw, vh) {
                        style.background_position = pos;
                    }
                }
            } else if let Some(c) = parse_color(val) {
                style.background_color = c;
                style.background_image = BackgroundImage::None;
            } else {
                for tok in split_css_tokens(val) {
                    if let Some(c) = parse_color(tok) {
                        style.background_color = c;
                    }
                }
            }
        }
        "width" | "inline-size" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.width = d;
            }
        }
        "height" | "block-size" => {
            if let Some(d) = parse_dimension_vertical(val, font_px, root_font_px, vw, vh) {
                style.height = d;
            }
        }
        "min-width" | "min-inline-size" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.min_width = d;
            }
        }
        "min-height" | "min-block-size" => {
            if let Some(d) = parse_dimension_vertical(val, font_px, root_font_px, vw, vh) {
                style.min_height = d;
            }
        }
        "max-width" | "max-inline-size" => {
            style.max_width = if lower == "none" {
                Dimension::Auto
            } else {
                parse_dimension(val, font_px, root_font_px, vw, vh).unwrap_or(style.max_width)
            };
        }
        "max-height" | "max-block-size" => {
            style.max_height = if lower == "none" {
                Dimension::Auto
            } else {
                parse_dimension_vertical(val, font_px, root_font_px, vw, vh)
                    .unwrap_or(style.max_height)
            };
        }
        "aspect-ratio" => {
            if lower == "auto" {
                style.aspect_ratio = None;
            } else if let Some((a, b)) = lower.split_once('/') {
                if let (Ok(na), Ok(nb)) = (a.trim().parse::<f32>(), b.trim().parse::<f32>())
                    && nb > 0.0
                {
                    style.aspect_ratio = Some(na / nb);
                }
            } else if let Ok(r) = lower.parse::<f32>()
                && r > 0.0
            {
                style.aspect_ratio = Some(r);
            }
        }
        "margin" => {
            let vals: SmallVec<[Dimension; 4]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            apply_four_edges(&vals, &mut style.margin);
        }
        "margin-top" | "margin-block-start" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.margin.top = d;
            }
        }
        "margin-right" | "margin-inline-end" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.margin.right = d;
            }
        }
        "margin-bottom" | "margin-block-end" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.margin.bottom = d;
            }
        }
        "margin-left" | "margin-inline-start" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.margin.left = d;
            }
        }
        "margin-inline" => {
            let vals: SmallVec<[Dimension; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.margin.left = first;
                style.margin.right = vals.get(1).copied().unwrap_or(first);
            }
        }
        "margin-block" => {
            let vals: SmallVec<[Dimension; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.margin.top = first;
                style.margin.bottom = vals.get(1).copied().unwrap_or(first);
            }
        }
        "padding" => {
            let vals: SmallVec<[Length; 4]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_length(t, font_px, root_font_px, vw, vh))
                .collect();
            apply_four_edges(&vals, &mut style.padding);
        }
        "padding-top" | "padding-block-start" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.padding.top = l;
            }
        }
        "padding-right" | "padding-inline-end" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.padding.right = l;
            }
        }
        "padding-bottom" | "padding-block-end" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.padding.bottom = l;
            }
        }
        "padding-left" | "padding-inline-start" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.padding.left = l;
            }
        }
        "padding-inline" => {
            let vals: SmallVec<[Length; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_length(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.padding.left = first;
                style.padding.right = vals.get(1).copied().unwrap_or(first);
            }
        }
        "padding-block" => {
            let vals: SmallVec<[Length; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_length(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.padding.top = first;
                style.padding.bottom = vals.get(1).copied().unwrap_or(first);
            }
        }
        "inset" => {
            let vals: SmallVec<[Dimension; 4]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            apply_four_edges(&vals, &mut style.inset);
        }
        "inset-inline" => {
            let vals: SmallVec<[Dimension; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.inset.left = first;
                style.inset.right = vals.get(1).copied().unwrap_or(first);
            }
        }
        "inset-block" => {
            let vals: SmallVec<[Dimension; 2]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .collect();
            if let Some(&first) = vals.first() {
                style.inset.top = first;
                style.inset.bottom = vals.get(1).copied().unwrap_or(first);
            }
        }
        "top" | "inset-block-start" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.inset.top = d;
            }
        }
        "right" | "inset-inline-end" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.inset.right = d;
            }
        }
        "bottom" | "inset-block-end" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.inset.bottom = d;
            }
        }
        "left" | "inset-inline-start" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.inset.left = d;
            }
        }
        "border" => {
            let side = parse_border_shorthand(val, font_px, root_font_px, vw, vh);
            style.border.top = side;
            style.border.right = side;
            style.border.bottom = side;
            style.border.left = side;
        }
        "border-top" => {
            style.border.top = parse_border_shorthand(val, font_px, root_font_px, vw, vh)
        }
        "border-right" => {
            style.border.right = parse_border_shorthand(val, font_px, root_font_px, vw, vh)
        }
        "border-bottom" => {
            style.border.bottom = parse_border_shorthand(val, font_px, root_font_px, vw, vh)
        }
        "border-left" => {
            style.border.left = parse_border_shorthand(val, font_px, root_font_px, vw, vh)
        }
        "border-top-width"
        | "border-right-width"
        | "border-bottom-width"
        | "border-left-width"
        | "border-top-style"
        | "border-right-style"
        | "border-bottom-style"
        | "border-left-style"
        | "border-top-color"
        | "border-right-color"
        | "border-bottom-color"
        | "border-left-color" => {
            let mut parts = decl.name.splitn(3, '-').skip(1);
            let (side_name, prop) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let side = match side_name {
                "top" => &mut style.border.top,
                "right" => &mut style.border.right,
                "bottom" => &mut style.border.bottom,
                _ => &mut style.border.left,
            };
            match prop {
                "width" => {
                    if let Some(w) = border_width_token(val.trim(), font_px, root_font_px, vw, vh) {
                        side.width = w;
                    }
                }
                "style" => side.style = parse_border_style(lower.trim()),
                _ => {
                    if lower.trim() == "currentcolor" {
                        side.color = None;
                    } else if let Some(c) = parse_color(val) {
                        side.color = Some(c);
                    }
                }
            }
        }
        // One to four values: top, right, bottom, left as CSS expands them.
        "border-color" => {
            let colors: SmallVec<[Option<Option<Color>>; 4]> = split_css_tokens(val)
                .into_iter()
                .map(|t| {
                    if t.eq_ignore_ascii_case("currentcolor") {
                        Some(None)
                    } else {
                        parse_color(t).map(Some)
                    }
                })
                .collect();
            if colors.iter().all(Option::is_some)
                && let Some([t, r, b, l]) =
                    four_sides(&colors.into_iter().flatten().collect::<SmallVec<[_; 4]>>())
            {
                style.border.top.color = t;
                style.border.right.color = r;
                style.border.bottom.color = b;
                style.border.left.color = l;
            }
        }
        "border-width" => {
            let widths: SmallVec<[Option<f32>; 4]> = split_css_tokens(val)
                .into_iter()
                .map(|t| border_width_token(t, font_px, root_font_px, vw, vh))
                .collect();
            if widths.iter().all(Option::is_some)
                && let Some([t, r, b, l]) =
                    four_sides(&widths.into_iter().flatten().collect::<SmallVec<[_; 4]>>())
            {
                style.border.top.width = t;
                style.border.right.width = r;
                style.border.bottom.width = b;
                style.border.left.width = l;
            }
        }
        "border-style" => {
            let styles: SmallVec<[BorderStyle; 4]> = split_css_tokens(&lower)
                .into_iter()
                .map(parse_border_style)
                .collect();
            if let Some([t, r, b, l]) = four_sides(&styles) {
                style.border.top.style = t;
                style.border.right.style = r;
                style.border.bottom.style = b;
                style.border.left.style = l;
            }
        }
        "border-radius" => {
            let vals: SmallVec<[f32; 4]> = split_css_tokens(val)
                .into_iter()
                .filter_map(|t| {
                    let t = t.split('/').next().unwrap_or(t);
                    parse_length(t, font_px, root_font_px, vw, vh).map(|l| match l {
                        Length::Percent(p) => p.min(50.0) * 10.0, // approximate pill/circle
                        other => other
                            .to_px_no_percent(font_px, root_font_px, vw, vh)
                            .max(0.0),
                    })
                })
                .collect();
            match vals.as_slice() {
                [a] => style.border_radius = [*a, *a, *a, *a],
                [a, b] => style.border_radius = [*a, *b, *a, *b],
                [a, b, c] => style.border_radius = [*a, *b, *c, *b],
                [a, b, c, d, ..] => style.border_radius = [*a, *b, *c, *d],
                [] => {}
            }
        }
        "outline" => {
            if lower == "none" || lower == "0" {
                style.outline_width = 0.0;
            } else {
                let side = parse_border_shorthand(val, font_px, root_font_px, vw, vh);
                style.outline_width = side.width;
                style.outline_color = side.color;
            }
        }
        "box-shadow" => {
            style.box_shadows.clear();
            if lower != "none" {
                for seg in split_top_level(val, ',') {
                    if let Some(sh) = parse_box_shadow(seg.trim(), font_px, root_font_px, vw, vh) {
                        style.box_shadows.push(sh);
                    }
                }
            }
        }
        "transform" => {
            let (ox, oy) = (style.transform.origin_x, style.transform.origin_y);
            style.transform = parse_transform(&lower, font_px, root_font_px, vw, vh);
            style.transform.origin_x = ox;
            style.transform.origin_y = oy;
        }
        "transform-origin" => {
            let (ox, oy) = parse_transform_origin(&lower);
            style.transform.origin_x = ox;
            style.transform.origin_y = oy;
        }
        "scale" => {
            if lower == "none" {
                style.transform.scale_x = 1.0;
                style.transform.scale_y = 1.0;
            } else {
                let toks = split_css_tokens(&lower);
                if let Some(sx) = toks.first().and_then(|t| parse_scale_factor(t)) {
                    let sy = toks
                        .get(1)
                        .and_then(|t| parse_scale_factor(t))
                        .unwrap_or(sx);
                    style.transform.scale_x = sx;
                    style.transform.scale_y = sy;
                }
            }
        }
        "object-fit" => {
            style.object_fit = match lower.as_str() {
                "contain" => ObjectFit::Contain,
                "cover" => ObjectFit::Cover,
                "none" => ObjectFit::None,
                "scale-down" => ObjectFit::ScaleDown,
                _ => ObjectFit::Fill,
            };
        }
        // Flexbox
        "flex-direction" => {
            style.flex_direction = match lower.as_str() {
                "row-reverse" => FlexDirection::RowReverse,
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                _ => FlexDirection::Row,
            };
        }
        "flex-wrap" => {
            style.flex_wrap = match lower.as_str() {
                "wrap" => FlexWrap::Wrap,
                "wrap-reverse" => FlexWrap::WrapReverse,
                _ => FlexWrap::NoWrap,
            };
        }
        "justify-content" => {
            if let Some(jc) = parse_justify(&lower) {
                style.justify_content = jc;
            }
        }
        "justify-items" => {
            style.justify_items = parse_align(&lower);
        }
        "justify-self" => {
            style.justify_self = if lower == "auto" {
                None
            } else {
                parse_align(&lower)
            };
        }
        "align-items" => {
            if let Some(ai) = parse_align(&lower) {
                style.align_items = ai;
            }
        }
        "align-self" => {
            style.align_self = if lower == "auto" {
                None
            } else {
                parse_align(&lower)
            };
        }
        "align-content" => {
            if let Some(ac) = parse_justify(&lower) {
                style.align_content = ac;
            }
        }
        "place-items" => {
            let toks = split_css_tokens(&lower);
            if let Some(ai) = toks.first().and_then(|t| parse_align(t)) {
                style.align_items = ai;
                style.justify_items = toks.get(1).and_then(|t| parse_align(t)).or(Some(ai));
            }
        }
        "flex-grow" => {
            if let Ok(v) = lower.parse::<f32>() {
                style.flex_grow = v.max(0.0);
            }
        }
        "flex-shrink" => {
            if let Ok(v) = lower.parse::<f32>() {
                style.flex_shrink = v.max(0.0);
            }
        }
        "flex-basis" => {
            if let Some(d) = parse_dimension(val, font_px, root_font_px, vw, vh) {
                style.flex_basis = d;
            }
        }
        "flex" => {
            if lower == "none" {
                style.flex_grow = 0.0;
                style.flex_shrink = 0.0;
                style.flex_basis = Dimension::Auto;
            } else if lower == "auto" {
                style.flex_grow = 1.0;
                style.flex_shrink = 1.0;
                style.flex_basis = Dimension::Auto;
            } else {
                let toks = split_css_tokens(val);
                if toks.len() == 1 {
                    if let Ok(g) = toks[0].parse::<f32>() {
                        style.flex_grow = g.max(0.0);
                        style.flex_shrink = 1.0;
                        style.flex_basis = Dimension::Length(Length::Px(0.0));
                    } else if let Some(d) = parse_dimension(toks[0], font_px, root_font_px, vw, vh)
                    {
                        // CSS Flexbox spec: `flex: <flex-basis>` expands to `1 1 <flex-basis>`.
                        style.flex_grow = 1.0;
                        style.flex_shrink = 1.0;
                        style.flex_basis = d;
                    }
                } else {
                    if let Some(g) = toks.first().and_then(|t| t.parse::<f32>().ok()) {
                        style.flex_grow = g.max(0.0);
                    }
                    if let Some(s) = toks.get(1).and_then(|t| t.parse::<f32>().ok()) {
                        style.flex_shrink = s.max(0.0);
                    }
                    if let Some(b) = toks
                        .get(2)
                        .and_then(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                    {
                        style.flex_basis = b;
                    }
                }
            }
        }
        "gap" => {
            let toks = split_css_tokens(val);
            if let Some(first) = toks
                .first()
                .and_then(|t| parse_length(t, font_px, root_font_px, vw, vh))
            {
                style.row_gap = first;
                style.column_gap = toks
                    .get(1)
                    .and_then(|t| parse_length(t, font_px, root_font_px, vw, vh))
                    .unwrap_or(first);
            }
        }
        "row-gap" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.row_gap = l;
            }
        }
        "column-gap" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.column_gap = l;
            }
        }
        "order" => {
            if let Ok(o) = lower.parse::<i32>() {
                style.order = o;
            }
        }
        // Grid
        "grid-template-columns" => {
            style.grid_template_columns = parse_grid_tracks(val, font_px, root_font_px, vw, vh);
        }
        "grid-template-rows" => {
            style.grid_template_rows = parse_grid_tracks(val, font_px, root_font_px, vw, vh);
        }
        "grid-column" => {
            let (s, e) = parse_grid_span(val);
            style.grid_column_start = s;
            style.grid_column_end = e;
        }
        "grid-row" => {
            let (s, e) = parse_grid_span(val);
            style.grid_row_start = s;
            style.grid_row_end = e;
        }
        "grid-area" => {
            let parts: SmallVec<[&str; 4]> = val.split('/').map(str::trim).collect();
            if let Some(rs) = parts.first().and_then(|s| s.parse::<i16>().ok()) {
                style.grid_row_start = Some(rs);
            }
            if let Some(cs) = parts.get(1).and_then(|s| s.parse::<i16>().ok()) {
                style.grid_column_start = Some(cs);
            }
            if let Some(re) = parts.get(2).and_then(|s| s.parse::<i16>().ok()) {
                style.grid_row_end = Some(re);
            }
            if let Some(ce) = parts.get(3).and_then(|s| s.parse::<i16>().ok()) {
                style.grid_column_end = Some(ce);
            }
        }
        // Typography
        "font" => {
            // Shorthand: `[italic|oblique] [bold|100..900] <size>[/<line-height>] <family...>`
            let toks = split_css_tokens(val);
            let mut size_idx = None;
            for (idx, tok) in toks.iter().enumerate() {
                let tl = tok.to_ascii_lowercase();
                if tl == "italic" {
                    style.font_style = FontStyle::Italic;
                } else if tl == "oblique" {
                    style.font_style = FontStyle::Oblique;
                } else if tl == "bold" {
                    style.font_weight = 700;
                } else if let Ok(w) = tl.parse::<u16>()
                    && (100..=900).contains(&w)
                {
                    style.font_weight = w;
                } else {
                    let (sz_part, lh_part) = match tok.split_once('/') {
                        Some((a, b)) => (a, Some(b)),
                        None => (*tok, None),
                    };
                    if let Some(l) = parse_length(sz_part, parent.font_size, root_font_px, vw, vh) {
                        let sz =
                            l.resolve(parent.font_size, parent.font_size, root_font_px, vw, vh);
                        if sz > 0.0 {
                            style.font_size = sz;
                            if let Some(lh) = lh_part {
                                if let Ok(r) = lh.parse::<f32>()
                                    && r > 0.0
                                {
                                    style.line_height_ratio = Some(r);
                                    style.line_height = sz * r;
                                } else if let Some(ll) = parse_length(lh, sz, root_font_px, vw, vh)
                                {
                                    style.line_height_ratio = None;
                                    style.line_height = ll.resolve(sz, sz, root_font_px, vw, vh);
                                }
                            } else {
                                // The shorthand resets line-height to `normal`.
                                style.line_height_ratio =
                                    Some(crate::engine::style::values::LINE_HEIGHT_NORMAL);
                                style.line_height = sz * 1.15;
                            }
                            size_idx = Some(idx);
                            break;
                        }
                    }
                }
            }
            if let Some(idx) = size_idx
                && idx + 1 < toks.len()
            {
                style.font_family = toks[idx + 1..].join(" ");
            }
        }
        "font-family" => {
            if lower == "inherit" {
                style.font_family = parent.font_family.clone();
            } else {
                style.font_family = val.to_owned();
            }
        }
        "font-size" => {
            let px = match lower.as_str() {
                "inherit" => Some(parent.font_size),
                "xx-small" => Some(9.0),
                "x-small" => Some(10.0),
                "small" => Some(13.0),
                "medium" => Some(16.0),
                "large" => Some(18.0),
                "x-large" => Some(24.0),
                "xx-large" => Some(32.0),
                "smaller" => Some(parent.font_size / 1.2),
                "larger" => Some(parent.font_size * 1.2),
                _ => parse_length(val, parent.font_size, root_font_px, vw, vh)
                    .map(|l| l.resolve(parent.font_size, parent.font_size, root_font_px, vw, vh)),
            };
            if let Some(sz) = px
                && sz > 0.0
            {
                style.font_size = sz;
                if let Some(r) = style.line_height_ratio {
                    style.line_height = sz * if r < 0.0 { 1.15 } else { r };
                }
            }
        }
        "font-weight" => {
            style.font_weight = match lower.as_str() {
                "normal" => 400,
                "bold" => 700,
                "bolder" => (parent.font_weight + 200).min(900),
                "lighter" => parent.font_weight.saturating_sub(200).max(100),
                "inherit" => parent.font_weight,
                _ => lower
                    .parse::<u16>()
                    .map(|w| w.clamp(100, 900))
                    .unwrap_or(style.font_weight),
            };
        }
        "font-style" => {
            style.font_style = match lower.as_str() {
                "italic" => FontStyle::Italic,
                "oblique" => FontStyle::Oblique,
                "inherit" => parent.font_style,
                _ => FontStyle::Normal,
            };
        }
        "line-height" => {
            if lower == "normal" {
                style.line_height_ratio = Some(crate::engine::style::values::LINE_HEIGHT_NORMAL);
                style.line_height = style.font_size * 1.15;
            } else if let Ok(ratio) = lower.parse::<f32>()
                && ratio > 0.0
            {
                style.line_height_ratio = Some(ratio);
                style.line_height = style.font_size * ratio;
            } else if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.line_height_ratio = None;
                style.line_height = l.resolve(font_px, font_px, root_font_px, vw, vh);
            }
        }
        "letter-spacing" => {
            if lower == "normal" {
                style.letter_spacing = 0.0;
            } else if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.letter_spacing = l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
        }
        "text-indent" => {
            if let Some(l) = parse_length(val, font_px, root_font_px, vw, vh) {
                style.text_indent = l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
        }
        "text-align" => {
            style.text_align = match lower.as_str() {
                "left" => TextAlign::Left,
                "center" => TextAlign::Center,
                "right" | "end" => TextAlign::Right,
                "justify" => TextAlign::Justify,
                "-webkit-left" => TextAlign::LegacyLeft,
                "-webkit-center" => TextAlign::LegacyCenter,
                "-webkit-right" => TextAlign::LegacyRight,
                _ => TextAlign::Start,
            };
        }
        "text-decoration" | "text-decoration-line" => {
            style.text_decoration = if lower.contains("underline") {
                TextDecoration::Underline
            } else if lower.contains("line-through") {
                TextDecoration::LineThrough
            } else if lower.contains("overline") {
                TextDecoration::Overline
            } else {
                TextDecoration::None
            };
        }
        "text-transform" => {
            style.text_transform = match lower.as_str() {
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                "inherit" => parent.text_transform,
                _ => TextTransform::None,
            };
        }
        "white-space" => {
            style.white_space = match lower.as_str() {
                "nowrap" => WhiteSpace::NoWrap,
                "pre" => WhiteSpace::Pre,
                "pre-wrap" => WhiteSpace::PreWrap,
                "pre-line" => WhiteSpace::PreLine,
                _ => WhiteSpace::Normal,
            };
        }
        "list-style" | "list-style-type" => {
            style.list_style_none = lower.contains("none");
        }
        "text-shadow" => {
            if lower == "none" {
                style.text_shadow = None;
            } else {
                style.text_shadow = parse_box_shadow(val, font_px, root_font_px, vw, vh);
            }
        }
        "content" => {
            if lower == "none" || lower == "normal" {
                style.content = None;
            } else if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
                || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
            {
                style.content = Some(val[1..val.len() - 1].to_owned());
            }
        }
        _ => {}
    }
}

fn parse_display(s: &str) -> Option<Display> {
    Some(match s {
        "none" => Display::None,
        "block" | "flow-root" => Display::Block,
        "inline" => Display::Inline,
        "inline-block" => Display::InlineBlock,
        "flex" => Display::Flex,
        "inline-flex" => Display::InlineFlex,
        "grid" => Display::Grid,
        "inline-grid" => Display::InlineGrid,
        "table" => Display::Table,
        "table-row-group" => Display::TableRowGroup,
        "table-header-group" => Display::TableHeaderGroup,
        "table-footer-group" => Display::TableFooterGroup,
        "table-row" => Display::TableRow,
        "table-cell" => Display::TableCell,
        "list-item" => Display::ListItem,
        "contents" => Display::Contents,
        _ => return None,
    })
}

fn parse_overflow(s: &str) -> Option<Overflow> {
    Some(match s {
        "visible" => Overflow::Visible,
        "hidden" => Overflow::Hidden,
        "scroll" => Overflow::Scroll,
        "auto" => Overflow::Auto,
        "clip" => Overflow::Clip,
        _ => return None,
    })
}

fn parse_justify(s: &str) -> Option<JustifyContent> {
    Some(match s {
        "flex-start" | "start" | "left" => JustifyContent::FlexStart,
        "flex-end" | "end" | "right" => JustifyContent::FlexEnd,
        "center" => JustifyContent::Center,
        "space-between" => JustifyContent::SpaceBetween,
        "space-around" => JustifyContent::SpaceAround,
        "space-evenly" => JustifyContent::SpaceEvenly,
        "stretch" => JustifyContent::Stretch,
        _ => return None,
    })
}

fn parse_align(s: &str) -> Option<AlignItems> {
    Some(match s {
        "stretch" => AlignItems::Stretch,
        "flex-start" | "start" => AlignItems::FlexStart,
        "flex-end" | "end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        _ => return None,
    })
}

fn parse_border_style(s: &str) -> BorderStyle {
    match s {
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        // 3D styles are drawn flat in their colour: close to Chrome at 1px.
        "inset" | "outset" | "groove" | "ridge" => BorderStyle::Solid,
        _ => BorderStyle::None,
    }
}

/// Expands 1–4 CSS box values to `[top, right, bottom, left]`.
fn four_sides<T: Copy>(v: &[T]) -> Option<[T; 4]> {
    match *v {
        [a] => Some([a, a, a, a]),
        [a, b] => Some([a, b, a, b]),
        [a, b, c] => Some([a, b, c, b]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

fn border_width_token(t: &str, font_px: f32, root_font_px: f32, vw: f32, vh: f32) -> Option<f32> {
    match t.to_ascii_lowercase().as_str() {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => parse_length(t, font_px, root_font_px, vw, vh)
            .map(|l| l.to_px_no_percent(font_px, root_font_px, vw, vh).max(0.0)),
    }
}

fn parse_border_shorthand(
    val: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> BorderSide {
    let lower = val.trim().to_ascii_lowercase();
    if lower == "none" || lower == "0" {
        return BorderSide::default();
    }
    let mut side = BorderSide {
        width: 3.0,
        style: BorderStyle::None,
        color: None,
    };
    for tok in split_css_tokens(val) {
        let tl = tok.to_ascii_lowercase();
        match tl.as_str() {
            "solid" | "dashed" | "dotted" | "double" | "none" | "hidden" | "inset" | "outset"
            | "groove" | "ridge" => {
                side.style = parse_border_style(&tl);
            }
            "thin" => side.width = 1.0,
            "medium" => side.width = 3.0,
            "thick" => side.width = 5.0,
            _ => {
                if let Some(c) = parse_color(tok) {
                    side.color = Some(c);
                } else if let Some(l) = parse_length(tok, font_px, root_font_px, vw, vh) {
                    side.width = l.to_px_no_percent(font_px, root_font_px, vw, vh).max(0.0);
                }
            }
        }
    }
    if side.style == BorderStyle::None {
        side.width = 0.0;
    }
    side
}

pub fn parse_length(
    raw: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<Length> {
    parse_length_with_basis(raw, font_px, root_font_px, vw, vh, vw)
}

fn parse_length_with_basis(
    raw: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    pct_basis: f32,
) -> Option<Length> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s == "0" {
        return Some(Length::Px(0.0));
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("calc(")
        || lower.starts_with("min(")
        || lower.starts_with("max(")
        || lower.starts_with("clamp(")
    {
        return eval_math_length(&lower, font_px, root_font_px, vw, vh, pct_basis).map(Length::Px);
    }
    if let Some(v) = lower.strip_suffix("px") {
        return v.trim().parse::<f32>().ok().map(Length::Px);
    }
    if let Some(v) = lower.strip_suffix('%') {
        return v.trim().parse::<f32>().ok().map(Length::Percent);
    }
    if let Some(v) = lower.strip_suffix("rem") {
        return v.trim().parse::<f32>().ok().map(Length::Rem);
    }
    if let Some(v) = lower.strip_suffix("em") {
        return v.trim().parse::<f32>().ok().map(Length::Em);
    }
    if let Some(v) = lower
        .strip_suffix("dvw")
        .or_else(|| lower.strip_suffix("svw"))
        .or_else(|| lower.strip_suffix("lvw"))
        .or_else(|| lower.strip_suffix("vw"))
    {
        return v.trim().parse::<f32>().ok().map(Length::Vw);
    }
    if let Some(v) = lower
        .strip_suffix("dvh")
        .or_else(|| lower.strip_suffix("svh"))
        .or_else(|| lower.strip_suffix("lvh"))
        .or_else(|| lower.strip_suffix("vh"))
    {
        return v.trim().parse::<f32>().ok().map(Length::Vh);
    }
    if let Some(v) = lower.strip_suffix("vmin") {
        return v.trim().parse::<f32>().ok().map(Length::Vmin);
    }
    if let Some(v) = lower.strip_suffix("vmax") {
        return v.trim().parse::<f32>().ok().map(Length::Vmax);
    }
    if let Some(v) = lower.strip_suffix("pt") {
        return v
            .trim()
            .parse::<f32>()
            .ok()
            .map(|pt| Length::Px(pt * 1.333_333));
    }
    if let Some(v) = lower.strip_suffix("ch") {
        return v
            .trim()
            .parse::<f32>()
            .ok()
            .map(|ch| Length::Px(ch * font_px * 0.55));
    }
    None
}

fn eval_math_length(
    expr: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    pct_basis: f32,
) -> Option<f32> {
    if let Some(inner) = expr.strip_prefix("calc(").and_then(|s| s.strip_suffix(')')) {
        return eval_calc_expr(inner.trim(), font_px, root_font_px, vw, vh, pct_basis);
    }
    if let Some(inner) = expr.strip_prefix("min(").and_then(|s| s.strip_suffix(')')) {
        return split_top_level(inner, ',')
            .into_iter()
            .filter_map(|p| eval_term(p.trim(), font_px, root_font_px, vw, vh, pct_basis))
            .reduce(f32::min);
    }
    if let Some(inner) = expr.strip_prefix("max(").and_then(|s| s.strip_suffix(')')) {
        return split_top_level(inner, ',')
            .into_iter()
            .filter_map(|p| eval_term(p.trim(), font_px, root_font_px, vw, vh, pct_basis))
            .reduce(f32::max);
    }
    if let Some(inner) = expr
        .strip_prefix("clamp(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: SmallVec<[f32; 3]> = split_top_level(inner, ',')
            .into_iter()
            .filter_map(|p| eval_term(p.trim(), font_px, root_font_px, vw, vh, pct_basis))
            .collect();
        if parts.len() == 3 {
            return Some(parts[1].clamp(parts[0], parts[2]));
        }
    }
    None
}

fn eval_calc_expr(
    expr: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    pct_basis: f32,
) -> Option<f32> {
    if let Some((l, r)) = expr.split_once(" + ") {
        return Some(
            eval_calc_expr(l.trim(), font_px, root_font_px, vw, vh, pct_basis)?
                + eval_calc_expr(r.trim(), font_px, root_font_px, vw, vh, pct_basis)?,
        );
    }
    if let Some((l, r)) = expr.split_once(" - ") {
        return Some(
            eval_calc_expr(l.trim(), font_px, root_font_px, vw, vh, pct_basis)?
                - eval_calc_expr(r.trim(), font_px, root_font_px, vw, vh, pct_basis)?,
        );
    }
    if let Some((l, r)) = expr.split_once('*') {
        return Some(
            eval_term(l.trim(), font_px, root_font_px, vw, vh, pct_basis)?
                * eval_term(r.trim(), font_px, root_font_px, vw, vh, pct_basis)?,
        );
    }
    if let Some((l, r)) = expr.split_once('/') {
        let denom = eval_term(r.trim(), font_px, root_font_px, vw, vh, pct_basis)?;
        if denom.abs() > 1e-6 {
            return Some(eval_term(l.trim(), font_px, root_font_px, vw, vh, pct_basis)? / denom);
        }
    }
    eval_term(expr, font_px, root_font_px, vw, vh, pct_basis)
}

fn eval_term(
    tok: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
    pct_basis: f32,
) -> Option<f32> {
    if let Some(l) = parse_length_with_basis(tok, font_px, root_font_px, vw, vh, pct_basis) {
        return Some(l.resolve(pct_basis, font_px, root_font_px, vw, vh));
    }
    tok.parse::<f32>().ok()
}

fn parse_dimension_vertical(
    raw: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<Dimension> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "auto" => Some(Dimension::Auto),
        "min-content" => Some(Dimension::MinContent),
        "max-content" => Some(Dimension::MaxContent),
        "fit-content" => Some(Dimension::FitContent),
        _ => parse_length_with_basis(raw, font_px, root_font_px, vw, vh, vh).map(Dimension::Length),
    }
}

fn parse_bg_pos_axis(
    tok: &str,
    horizontal: bool,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<Dimension> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "left" if horizontal => Some(Dimension::Length(Length::Percent(0.0))),
        "right" if horizontal => Some(Dimension::Length(Length::Percent(100.0))),
        "top" if !horizontal => Some(Dimension::Length(Length::Percent(0.0))),
        "bottom" if !horizontal => Some(Dimension::Length(Length::Percent(100.0))),
        "center" => Some(Dimension::Length(Length::Percent(50.0))),
        _ => parse_length(tok, font_px, root_font_px, vw, vh).map(Dimension::Length),
    }
}

fn parse_bg_position(
    val: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<[Dimension; 2]> {
    let toks = split_css_tokens(val);
    if toks.is_empty() {
        return None;
    }
    if toks.len() == 1 {
        let tl = toks[0].to_ascii_lowercase();
        return match tl.as_str() {
            "top" => Some([
                Dimension::Length(Length::Percent(50.0)),
                Dimension::Length(Length::Percent(0.0)),
            ]),
            "bottom" => Some([
                Dimension::Length(Length::Percent(50.0)),
                Dimension::Length(Length::Percent(100.0)),
            ]),
            "left" => Some([
                Dimension::Length(Length::Percent(0.0)),
                Dimension::Length(Length::Percent(50.0)),
            ]),
            "right" => Some([
                Dimension::Length(Length::Percent(100.0)),
                Dimension::Length(Length::Percent(50.0)),
            ]),
            "center" => Some([
                Dimension::Length(Length::Percent(50.0)),
                Dimension::Length(Length::Percent(50.0)),
            ]),
            _ => {
                let x = parse_bg_pos_axis(toks[0], true, font_px, root_font_px, vw, vh)?;
                Some([x, Dimension::Length(Length::Percent(50.0))])
            }
        };
    }
    let x = parse_bg_pos_axis(toks[0], true, font_px, root_font_px, vw, vh)?;
    let y = parse_bg_pos_axis(toks[1], false, font_px, root_font_px, vw, vh)?;
    Some([x, y])
}

fn parse_bg_size(
    val: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<BackgroundSize> {
    let lower = val.trim().to_ascii_lowercase();
    match lower.as_str() {
        "auto" => Some(BackgroundSize::Auto),
        "cover" => Some(BackgroundSize::Cover),
        "contain" => Some(BackgroundSize::Contain),
        _ => {
            let toks = split_css_tokens(val);
            let w = parse_dimension(toks.first()?, font_px, root_font_px, vw, vh)?;
            let h = toks
                .get(1)
                .and_then(|t| parse_dimension(t, font_px, root_font_px, vw, vh))
                .unwrap_or(Dimension::Auto);
            Some(BackgroundSize::Explicit(w, h))
        }
    }
}

fn parse_bg_repeat(lower: &str) -> Option<BackgroundRepeat> {
    match lower.trim() {
        "no-repeat" => Some(BackgroundRepeat::NoRepeat),
        "repeat" => Some(BackgroundRepeat::Repeat),
        "repeat-x" => Some(BackgroundRepeat::RepeatX),
        "repeat-y" => Some(BackgroundRepeat::RepeatY),
        _ => None,
    }
}

fn parse_transform_origin(lower: &str) -> (f32, f32) {
    let toks = split_css_tokens(lower);
    let mut ox = 0.5_f32;
    let mut oy = 0.5_f32;
    let parse_frac = |t: &str| -> Option<f32> {
        if let Some(p) = t.strip_suffix('%') {
            p.parse::<f32>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0))
        } else if t == "0" || t == "0px" {
            Some(0.0)
        } else {
            None
        }
    };
    for (idx, tok) in toks.iter().enumerate() {
        match *tok {
            "left" => ox = 0.0,
            "right" => ox = 1.0,
            "top" => oy = 0.0,
            "bottom" => oy = 1.0,
            "center" => {
                if idx == 0 {
                    ox = 0.5;
                } else {
                    oy = 0.5;
                }
            }
            other => {
                if let Some(f) = parse_frac(other) {
                    if idx == 0 {
                        ox = f;
                    } else {
                        oy = f;
                    }
                }
            }
        }
    }
    (ox, oy)
}

pub fn parse_dimension(
    raw: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<Dimension> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "auto" => Some(Dimension::Auto),
        "min-content" => Some(Dimension::MinContent),
        "max-content" => Some(Dimension::MaxContent),
        "fit-content" => Some(Dimension::FitContent),
        _ => parse_length(raw, font_px, root_font_px, vw, vh).map(Dimension::Length),
    }
}

fn apply_four_edges<T: Copy>(vals: &[T], target: &mut crate::engine::style::values::Edges<T>) {
    match vals {
        [a] => {
            target.top = *a;
            target.right = *a;
            target.bottom = *a;
            target.left = *a;
        }
        [v, h] => {
            target.top = *v;
            target.bottom = *v;
            target.right = *h;
            target.left = *h;
        }
        [t, h, b] => {
            target.top = *t;
            target.right = *h;
            target.left = *h;
            target.bottom = *b;
        }
        [t, r, b, l, ..] => {
            target.top = *t;
            target.right = *r;
            target.bottom = *b;
            target.left = *l;
        }
        [] => {}
    }
}

fn parse_bg_image(val: &str) -> BackgroundImage {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("none") {
        return BackgroundImage::None;
    }
    // CSS Backgrounds Level 3: evaluate comma-separated layers in order and skip fully
    // transparent gradients (commonly used as progressive-enhancement fallbacks ahead of `url(...)`).
    let mut fallback_grad: Option<BackgroundImage> = None;
    for layer in split_top_level(trimmed, ',') {
        let parsed = parse_single_bg_layer(layer.trim());
        match &parsed {
            BackgroundImage::Url(_) => return parsed,
            BackgroundImage::LinearGradient { stops, .. }
            | BackgroundImage::RadialGradient { stops } => {
                if stops.iter().any(|s| !s.color.is_transparent()) {
                    return parsed;
                }
                if fallback_grad.is_none() {
                    fallback_grad = Some(parsed);
                }
            }
            BackgroundImage::None => {}
        }
    }
    fallback_grad.unwrap_or(BackgroundImage::None)
}

fn parse_single_bg_layer(trimmed: &str) -> BackgroundImage {
    if let Some(url_pos) = trimmed.find("url(") {
        let grad_pos = trimmed
            .find("linear-gradient(")
            .or_else(|| trimmed.find("radial-gradient("));
        if grad_pos.is_none_or(|gp| url_pos < gp)
            && let Some(url) = extract_css_url_or_string(&trimmed[url_pos..])
        {
            return BackgroundImage::Url(url);
        }
    }
    if let Some(start) = trimmed.find("linear-gradient(")
        && let Some(inner) = extract_paren_inner(&trimmed[start + "linear-gradient(".len()..])
    {
        let parts = split_top_level(inner, ',');
        let mut angle_deg = 180.0_f32;
        let mut idx = 0;
        if let Some(first) = parts.first() {
            let fl = first.trim().to_ascii_lowercase();
            if let Some(deg) = fl.strip_suffix("deg").and_then(|s| s.parse::<f32>().ok()) {
                angle_deg = deg;
                idx = 1;
            } else if fl.starts_with("to ") {
                angle_deg = match fl.as_str() {
                    "to top" => 0.0,
                    "to right" => 90.0,
                    "to bottom" => 180.0,
                    "to left" => 270.0,
                    "to top right" => 45.0,
                    "to bottom right" => 135.0,
                    "to bottom left" => 225.0,
                    "to top left" => 315.0,
                    _ => 180.0,
                };
                idx = 1;
            }
        }
        let mut stops = Vec::new();
        for stop_str in &parts[idx..] {
            if let Some(stop) = parse_gradient_stop(stop_str.trim()) {
                stops.push(stop);
            }
        }
        if stops.len() >= 2 {
            return BackgroundImage::LinearGradient { angle_deg, stops };
        }
    }
    if let Some(start) = trimmed.find("radial-gradient(")
        && let Some(inner) = extract_paren_inner(&trimmed[start + "radial-gradient(".len()..])
    {
        let mut stops = Vec::new();
        for stop_str in split_top_level(inner, ',') {
            if let Some(stop) = parse_gradient_stop(stop_str.trim()) {
                stops.push(stop);
            }
        }
        if stops.len() >= 2 {
            return BackgroundImage::RadialGradient { stops };
        }
    }
    if let Some(url) = extract_css_url_or_string(trimmed) {
        return BackgroundImage::Url(url);
    }
    BackgroundImage::None
}

fn parse_gradient_stop(s: &str) -> Option<GradientStop> {
    let toks = split_css_tokens(s);
    let color = parse_color(toks.first()?)?;
    let position = toks
        .get(1)
        .and_then(|p| p.strip_suffix('%'))
        .and_then(|p| p.parse::<f32>().ok())
        .map(|p| (p / 100.0).clamp(0.0, 1.0));
    Some(GradientStop { color, position })
}

fn parse_box_shadow(
    raw: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Option<BoxShadow> {
    let mut inset = false;
    let mut color = Color::rgba(0, 0, 0, 64);
    let mut nums: SmallVec<[f32; 4]> = SmallVec::new();
    for tok in split_css_tokens(raw) {
        if tok.eq_ignore_ascii_case("inset") {
            inset = true;
        } else if let Some(c) = parse_color(tok) {
            color = c;
        } else if let Some(l) = parse_length(tok, font_px, root_font_px, vw, vh) {
            nums.push(l.to_px_no_percent(font_px, root_font_px, vw, vh));
        }
    }
    if nums.len() < 2 {
        return None;
    }
    Some(BoxShadow {
        offset_x: nums[0],
        offset_y: nums[1],
        blur: nums.get(2).copied().unwrap_or(0.0).max(0.0),
        spread: nums.get(3).copied().unwrap_or(0.0),
        color,
        inset,
    })
}

fn parse_transform(lower: &str, font_px: f32, root_font_px: f32, vw: f32, vh: f32) -> Transform2D {
    let mut t = Transform2D::IDENTITY;
    if lower == "none" {
        return t;
    }
    for tok in split_css_tokens(lower) {
        if let Some(inner) = tok
            .strip_prefix("translatex(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(l) = parse_length(inner, font_px, root_font_px, vw, vh) {
                t.translate_x += l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
        } else if let Some(inner) = tok
            .strip_prefix("translatey(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(l) = parse_length(inner, font_px, root_font_px, vw, vh) {
                t.translate_y += l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
        } else if let Some(inner) = tok
            .strip_prefix("translate(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let parts = split_top_level(inner, ',');
            if let Some(l) = parts
                .first()
                .and_then(|p| parse_length(p, font_px, root_font_px, vw, vh))
            {
                t.translate_x += l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
            if let Some(l) = parts
                .get(1)
                .and_then(|p| parse_length(p, font_px, root_font_px, vw, vh))
            {
                t.translate_y += l.to_px_no_percent(font_px, root_font_px, vw, vh);
            }
        } else if let Some(inner) = tok.strip_prefix("scale(").and_then(|s| s.strip_suffix(')')) {
            let parts = split_top_level(inner, ',');
            if let Some(sx) = parts.first().and_then(|p| p.trim().parse::<f32>().ok()) {
                t.scale_x *= sx;
                t.scale_y *= parts
                    .get(1)
                    .and_then(|p| p.trim().parse::<f32>().ok())
                    .unwrap_or(sx);
            }
        } else if let Some(inner) = tok
            .strip_prefix("rotate(")
            .and_then(|s| s.strip_suffix(')'))
            && let Some(deg) = inner
                .trim()
                .strip_suffix("deg")
                .and_then(|s| s.parse::<f32>().ok())
        {
            t.rotate_deg += deg;
        }
    }
    t
}

fn parse_grid_tracks(
    val: &str,
    font_px: f32,
    root_font_px: f32,
    vw: f32,
    vh: f32,
) -> Vec<GridTrack> {
    let mut out = Vec::new();
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("none") {
        return out;
    }
    for tok in split_css_tokens(trimmed) {
        let lower = tok.to_ascii_lowercase();
        if let Some(inner) = lower
            .strip_prefix("repeat(")
            .and_then(|s| s.strip_suffix(')'))
            && let Some((count_str, track_str)) = inner.split_once(',')
        {
            let count = count_str.trim().parse::<usize>().unwrap_or(3).min(24);
            let sub = parse_grid_tracks(track_str, font_px, root_font_px, vw, vh);
            for _ in 0..count {
                out.extend_from_slice(&sub);
            }
            continue;
        }
        if let Some(inner) = lower
            .strip_prefix("minmax(")
            .and_then(|s| s.strip_suffix(')'))
            && let Some((min_s, max_s)) = inner.split_once(',')
        {
            let min_px = parse_length(min_s.trim(), font_px, root_font_px, vw, vh)
                .map_or(0.0, |l| l.to_px_no_percent(font_px, root_font_px, vw, vh));
            let max_fr = max_s
                .trim()
                .strip_suffix("fr")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1.0);
            out.push(GridTrack::MinMax(min_px, max_fr));
            continue;
        }
        if lower == "auto" {
            out.push(GridTrack::Auto);
        } else if let Some(fr) = lower.strip_suffix("fr").and_then(|s| s.parse::<f32>().ok()) {
            out.push(GridTrack::Fr(fr.max(0.01)));
        } else if let Some(l) = parse_length(&lower, font_px, root_font_px, vw, vh) {
            match l {
                Length::Percent(p) => out.push(GridTrack::Percent(p)),
                other => out.push(GridTrack::Px(other.to_px_no_percent(
                    font_px,
                    root_font_px,
                    vw,
                    vh,
                ))),
            }
        }
    }
    out
}

fn parse_grid_span(val: &str) -> (Option<i16>, Option<i16>) {
    if let Some((a, b)) = val.split_once('/') {
        let start = a.trim().parse::<i16>().ok();
        let end = if let Some(sp) = b.trim().strip_prefix("span ") {
            sp.trim()
                .parse::<i16>()
                .ok()
                .map(|n| start.unwrap_or(1) + n)
        } else {
            b.trim().parse::<i16>().ok()
        };
        return (start, end);
    }
    if let Some(sp) = val.trim().strip_prefix("span ") {
        return (None, sp.trim().parse::<i16>().ok().map(|n| -n));
    }
    (val.trim().parse::<i16>().ok(), None)
}

fn extract_paren_inner(after_open: &str) -> Option<&str> {
    let mut depth = 1usize;
    for (i, ch) in after_open.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&after_open[..i]);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_css_url_or_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.find("url(")
        && let Some(inner) = extract_paren_inner(&trimmed[pos + 4..])
    {
        let u = inner.trim().trim_matches('"').trim_matches('\'');
        if !u.is_empty() {
            return Some(u.to_owned());
        }
    }
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        return Some(trimmed[1..trimmed.len() - 1].to_owned());
    }
    None
}

fn split_css_tokens(input: &str) -> SmallVec<[&str; 6]> {
    let mut out = SmallVec::new();
    let mut start: Option<usize> = None;
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (i, ch) in input.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                if start.is_none() {
                    start = Some(i);
                }
                quote = Some(ch);
            }
            '(' => {
                if start.is_none() {
                    start = Some(i);
                }
                depth += 1;
            }
            ')' => depth = depth.saturating_sub(1),
            c if c.is_ascii_whitespace() && depth == 0 => {
                if let Some(s) = start.take() {
                    out.push(&input[s..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if let Some(s) = start {
        out.push(&input[s..]);
    }
    out
}

fn parse_scale_factor(tok: &str) -> Option<f32> {
    let t = tok.trim();
    if let Some(p) = t.strip_suffix('%') {
        p.parse::<f32>().ok().map(|v| v / 100.0)
    } else {
        t.parse::<f32>().ok()
    }
}
