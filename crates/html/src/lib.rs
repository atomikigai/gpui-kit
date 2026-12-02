//! Script-free HTML layout and rendering with no implicit network or file access.

#![forbid(unsafe_code)]

use std::sync::Arc;

use data_url::DataUrl;
use rustc_hash::FxHashMap;

#[allow(dead_code, unused_imports)]
mod engine;
mod selection;
#[cfg(any(feature = "gpui-pre", feature = "gpui-fast"))]
mod view;

#[cfg(feature = "gpui-fast")]
extern crate gpui_fast as gpui;
#[cfg(any(feature = "gpui-pre", feature = "gpui-fast"))]
pub use view::{HtmlDocument, HtmlDocumentEvent, init};

use engine::dom::{DomTree, parse_document, serialize_outer_html};
use engine::layout::{FontEngine, IntrinsicSizes, LayoutState, compute_layout, hit_test};
use engine::paint::{
    DecodedImage, DisplayList, GlyphCache, PaintResources, build_display_list, decode_image_bytes,
    rasterize,
};
use engine::style::{
    BackgroundImage, MediaContext, RuleSet, StyleTree, parse_stylesheet, resolve_styles,
    ruleset::Origin, ua::ua_stylesheet,
};
use selection::SelectionMap;

const VIEWPORT_HEIGHT: f32 = 200.;
const STRIP_HEIGHT: u32 = 4096;

/// The default stylesheet used for document fragments and HTML email.
pub const MAIL_DEFAULTS: &str = "html,body{background:#ffffff;color:#1b1b1a}\
body{margin:0;padding:0;font-family:'Segoe UI','Helvetica Neue',Arial,sans-serif;font-size:14px;line-height:1.45;overflow-wrap:anywhere}\
img{max-width:100%;height:auto}table{max-width:100%}";

/// Controls whether the image loader receives remote URLs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemoteImages {
    #[default]
    Blocked,
    Allowed,
}

/// Reuses the font database and glyph cache across documents.
#[derive(Default)]
pub struct Renderer {
    fonts: FontEngine,
    glyphs: GlyphCache,
}

/// An HTML document laid out at a specific width in logical pixels.
pub struct Document {
    dom: DomTree,
    styles: StyleTree,
    layout: LayoutState,
    display_list: DisplayList,
    selection: SelectionMap,
    width: u32,
    height: u32,
    blocked_images: usize,
}

/// One strip of a rendered document. Pixel data is BGRA in row-major order.
pub struct Strip {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl Strip {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn into_bgra(self) -> Vec<u8> {
        self.bgra
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lays out HTML at the supplied width. The loader receives `cid:` URLs and,
    /// if explicitly enabled, HTTP(S) URLs. Image data URLs are decoded inline.
    pub fn layout(
        &mut self,
        html: &str,
        width: u32,
        remote_images: RemoteImages,
        load: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Document {
        let mut dom = parse_document(html);
        let width = width.clamp(1, 8192);
        let media = MediaContext {
            viewport_width: width as f32,
            viewport_height: VIEWPORT_HEIGHT,
            prefers_dark: false,
            print: false,
        };
        let mut ruleset = RuleSet::new();
        ruleset.add_stylesheet(ua_stylesheet(), Origin::UserAgent);
        if dom.quirks {
            let quirks = parse_stylesheet(engine::style::ua::QUIRKS_CSS, &media);
            ruleset.add_stylesheet(&quirks, Origin::UserAgent);
        }
        let defaults = parse_stylesheet(MAIL_DEFAULTS, &media);
        ruleset.add_stylesheet_from(&defaults, Origin::Author, 1);
        let mut resources = PaintResources::default();
        let mut intrinsics = IntrinsicSizes::default();
        let mut images = ImageLoader {
            policy: remote_images,
            load,
            cache: FxHashMap::default(),
            blocked: 0,
        };

        let nodes = dom.descendants(dom.document());
        let mut sheets = 1;
        for &node in &nodes {
            let Some(element) = dom.node(node).as_element() else {
                continue;
            };
            match element.tag.as_str() {
                "style" => {
                    sheets += 1;
                    let sheet = parse_stylesheet(&dom.text_content(node), &media);
                    ruleset.add_stylesheet_from(&sheet, Origin::Author, sheets);
                }
                "svg" => {
                    resources
                        .svgs
                        .insert(node, Arc::from(serialize_outer_html(&dom, node)));
                }
                "img" => {
                    if let Some(src) = element.attr("src")
                        && let Some(image) = images.resolve(src)
                    {
                        match image {
                            DocumentImage::Svg(svg) => {
                                resources.svgs.insert(node, svg);
                            }
                            DocumentImage::Raster(image) => {
                                intrinsics
                                    .sizes
                                    .insert(node, (image.width as f32, image.height as f32));
                                resources.images.insert(node, image);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let styles = resolve_styles(&mut dom, &ruleset, &media);
        let layout = compute_layout(
            &mut dom,
            &styles,
            &mut self.fonts,
            &intrinsics,
            width as f32,
            VIEWPORT_HEIGHT,
        );
        for node in nodes {
            if dom.node(node).as_element().is_some()
                && let BackgroundImage::Url(href) = &styles.get(node).background_image
                && let Some(image) = images.resolve(href)
            {
                match image {
                    DocumentImage::Svg(svg) => {
                        resources.bg_svgs.insert(node, svg);
                    }
                    DocumentImage::Raster(image) => {
                        resources.bg_images.insert(node, image);
                    }
                }
            }
        }
        let display_list = build_display_list(&dom, &styles, &layout, &resources);
        let selection = SelectionMap::new(&display_list, &mut self.fonts);
        let height = layout.content_height.ceil().max(1.) as u32;
        Document {
            dom,
            styles,
            layout,
            display_list,
            selection,
            width,
            height,
            blocked_images: images.blocked,
        }
    }

    /// Renders at the specified physical pixels per logical pixel. The callback
    /// receives the physical Y offset and the strip, in top-to-bottom order.
    pub fn paint(&mut self, doc: &Document, scale: f32, mut on_strip: impl FnMut(u32, Strip)) {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        let scale = scale.min(8192. / doc.width as f32);
        let width = (doc.width as f32 * scale).round().max(1.) as u32;
        let height = (doc.height as f32 * scale).round().max(1.) as u32;
        for top in (0..height).step_by(STRIP_HEIGHT as usize) {
            let Ok(frame) = rasterize(
                &doc.display_list,
                width,
                (height - top).min(STRIP_HEIGHT),
                top as f32,
                scale,
                &mut self.fonts,
                &mut self.glyphs,
            ) else {
                return;
            };
            on_strip(
                top,
                Strip {
                    width: frame.width,
                    height: frame.height,
                    bgra: frame.into_bgra8(),
                },
            );
        }
    }
}

impl Document {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The number of references to remote images blocked by the policy.
    pub fn blocked_images(&self) -> usize {
        self.blocked_images
    }

    /// A link under a point in logical pixels from the document's top-left corner.
    pub fn link_at(&self, x: f32, y: f32) -> Option<String> {
        hit_test(&self.dom, &self.styles, &self.layout, x, y, 0., 0.)?.link_href
    }

    /// The rendered text in document order.
    pub fn text(&self) -> &str {
        &self.selection.text
    }
}

#[derive(Clone)]
enum DocumentImage {
    Raster(Arc<DecodedImage>),
    Svg(Arc<str>),
}

struct ImageLoader<'a> {
    policy: RemoteImages,
    load: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
    cache: FxHashMap<String, Option<DocumentImage>>,
    blocked: usize,
}

impl ImageLoader<'_> {
    fn resolve(&mut self, url: &str) -> Option<DocumentImage> {
        let url = url.trim_matches(|ch| ch <= ' ');
        let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
        let remote = scheme.eq_ignore_ascii_case("https")
            || scheme.eq_ignore_ascii_case("http")
            || url.starts_with("//");
        if remote && self.policy == RemoteImages::Blocked {
            self.blocked += 1;
            return None;
        }
        if let Some(image) = self.cache.get(url) {
            return image.clone();
        }
        let bytes = if scheme.eq_ignore_ascii_case("data") {
            DataUrl::process(url)
                .ok()?
                .decode_to_vec()
                .ok()
                .map(|(bytes, _)| bytes)
        } else if remote || scheme.eq_ignore_ascii_case("cid") {
            let url = if url.starts_with("//") {
                format!("https:{url}")
            } else {
                uri_safe(url)
            };
            (self.load)(&url)
        } else {
            return None;
        };
        let image = bytes.and_then(|bytes| {
            if bytes[..bytes.len().min(256)]
                .windows(4)
                .any(|window| window == b"<svg")
            {
                Some(DocumentImage::Svg(Arc::from(
                    std::str::from_utf8(&bytes).ok()?,
                )))
            } else {
                Some(DocumentImage::Raster(Arc::new(
                    decode_image_bytes(&bytes).ok()?,
                )))
            }
        });
        self.cache.insert(url.to_owned(), image.clone());
        image
    }
}

fn uri_safe(url: &str) -> String {
    use std::fmt::Write;
    const KEEP: &[u8] = b"-._~:/?#[]@!$&'()*+,;=%";
    let mut out = String::with_capacity(url.len());
    for byte in url.bytes() {
        if byte.is_ascii_alphanumeric() || KEEP.contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
