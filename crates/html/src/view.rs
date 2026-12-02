use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, mpsc};

use futures::channel::oneshot;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EventEmitter, FocusHandle, KeyBinding,
    MouseButton, Pixels, Point, Render, RenderImage, Role, SharedString, Task, Window, actions,
    canvas, div, fill, hsla, img, point, prelude::*, px, size,
};

use crate::{Document, RemoteImages, Renderer, engine::layout::Rect};

const KEY_CONTEXT: &str = "HtmlDocument";

actions!(html_document, [CopySelection, SelectDocument]);

/// Registers keyboard actions for HTML document views.
pub fn init(cx: &mut App) {
    let (copy, select) = if cfg!(target_os = "macos") {
        ("cmd-c", "cmd-a")
    } else {
        ("ctrl-c", "ctrl-a")
    };
    cx.bind_keys([
        KeyBinding::new(copy, CopySelection, Some(KEY_CONTEXT)),
        KeyBinding::new(select, SelectDocument, Some(KEY_CONTEXT)),
    ]);
}

/// Events emitted by an HTML document view.
#[non_exhaustive]
pub enum HtmlDocumentEvent {
    /// The rendered document, including its blocked image count, is available.
    Rendered,
    /// A link was activated. The application chooses whether and how to open it.
    OpenLink(String),
}

type ImageSource = dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync;
type Size = (u32, f32);

#[derive(Clone, Copy, PartialEq)]
struct Request {
    size: Size,
    remote_images: RemoteImages,
}

struct Rendered {
    request: Request,
    document: Document,
    strips: Vec<(Arc<RenderImage>, Pixels)>,
}

struct Job {
    html: Arc<str>,
    request: Request,
    image_source: Option<Arc<ImageSource>>,
    reply: oneshot::Sender<Rendered>,
}

fn worker() -> Option<&'static mpsc::Sender<Job>> {
    static WORKER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("gpui-html".into())
                .spawn(move || {
                    let mut renderer = Renderer::new();
                    while let Ok(job) = receiver.recv() {
                        if job.reply.is_canceled() {
                            continue;
                        }
                        let (width, scale) = job.request.size;
                        let mut load = |url: &str| job.image_source.as_ref()?.as_ref()(url);
                        let document =
                            renderer.layout(&job.html, width, job.request.remote_images, &mut load);
                        let mut strips = Vec::new();
                        renderer.paint(&document, scale, |_, strip| {
                            let width = strip.width();
                            let height = strip.height();
                            let Some(data) =
                                image::RgbaImage::from_raw(width, height, strip.into_bgra())
                            else {
                                return;
                            };
                            let scale = width as f32 / document.width() as f32;
                            let image = Arc::new(RenderImage::new(vec![image::Frame::new(data)]));
                            strips.push((image, px(height as f32 / scale)));
                        });
                        let _ = job.reply.send(Rendered {
                            request: job.request,
                            document,
                            strips,
                        });
                    }
                })
                .ok()?;
            Some(sender)
        })
        .as_ref()
}

/// A read-only, selectable HTML view that reflows to its available width.
/// Rendering and image resolution run off the UI thread.
pub struct HtmlDocument {
    html: Arc<str>,
    label: SharedString,
    focus: FocusHandle,
    image_source: Option<Arc<ImageSource>>,
    remote_images: RemoteImages,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    measured_size: Rc<Cell<Option<Size>>>,
    displayed: Option<Rendered>,
    pending: Option<Task<()>>,
    anchor: Option<usize>,
    selection: Range<usize>,
    over_link: bool,
}

impl EventEmitter<HtmlDocumentEvent> for HtmlDocument {}

impl HtmlDocument {
    /// Creates a document with remote images blocked.
    pub fn new(html: impl Into<Arc<str>>, cx: &mut Context<Self>) -> Self {
        Self {
            html: html.into(),
            label: "HTML document".into(),
            focus: cx.focus_handle().tab_stop(true),
            image_source: None,
            remote_images: RemoteImages::Blocked,
            viewport: Default::default(),
            measured_size: Default::default(),
            displayed: None,
            pending: None,
            anchor: None,
            selection: 0..0,
            over_link: false,
        }
    }

    /// Sets its accessibility name.
    pub fn with_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    /// Supplies bytes for `cid:` and opt-in remote images. The loader runs on a background thread.
    pub fn with_image_source(
        mut self,
        image_source: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        self.image_source = Some(Arc::new(image_source));
        self
    }

    pub fn set_remote_images(&mut self, policy: RemoteImages, cx: &mut Context<Self>) {
        if self.remote_images != policy {
            self.remote_images = policy;
            self.start_render(cx);
        }
    }

    pub fn blocked_images(&self) -> usize {
        self.displayed
            .as_ref()
            .map_or(0, |rendered| rendered.document.blocked_images())
    }

    pub fn is_rendered(&self) -> bool {
        self.displayed.is_some()
    }

    fn request(&self) -> Option<Request> {
        Some(Request {
            size: self.measured_size.get()?,
            remote_images: self.remote_images,
        })
    }

    fn start_render(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.request() else {
            return;
        };
        if self.pending.is_some()
            || self
                .displayed
                .as_ref()
                .is_some_and(|view| view.request == request)
        {
            return;
        }

        let (reply, result) = oneshot::channel();
        let job = Job {
            html: self.html.clone(),
            request,
            image_source: self.image_source.clone(),
            reply,
        };
        if worker().is_none_or(|worker| worker.send(job).is_err()) {
            return;
        }
        self.pending = Some(cx.spawn(async move |this, cx| {
            let Ok(rendered) = result.await else {
                let _ = this.update(cx, |this, _| this.pending = None);
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                if this.request() == Some(rendered.request) {
                    this.anchor = None;
                    this.selection = 0..0;
                    this.displayed = Some(rendered);
                    cx.emit(HtmlDocumentEvent::Rendered);
                    cx.notify();
                } else {
                    this.start_render(cx);
                }
            });
        }));
    }

    fn document_point(&self, position: Point<Pixels>) -> (f32, f32) {
        let origin = self.viewport.get().origin;
        (
            f32::from(position.x - origin.x),
            f32::from(position.y - origin.y),
        )
    }

    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let (x, y) = self.document_point(position);
        self.displayed.as_ref()?.document.selection.offset_at(x, y)
    }

    fn link_at(&self, position: Point<Pixels>) -> Option<String> {
        let (x, y) = self.document_point(position);
        self.displayed.as_ref()?.document.link_at(x, y)
    }

    fn copy(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty()
            && let Some(rendered) = &self.displayed
            && let Some(text) = rendered.document.text().get(self.selection.clone())
        {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        }
    }

    fn select_document(&mut self, _: &SelectDocument, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(rendered) = &self.displayed {
            self.selection = 0..rendered.document.text().len();
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Render for HtmlDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = self.viewport.clone();
        let measured_size = self.measured_size.clone();
        let entity = cx.weak_entity();
        let paint_entity = entity.clone();
        let selection = self.selection.clone();
        let measure = canvas(
            move |bounds: Bounds<Pixels>, window, cx| {
                viewport.set(bounds);
                let width = (f32::from(bounds.size.width).floor() as u32).min(8192);
                let next = (width, window.scale_factor());
                if width > 0 && measured_size.replace(Some(next)) != Some(next) {
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |this, cx| this.start_render(cx));
                    });
                }
            },
            move |bounds, _, window, cx| {
                if selection.is_empty() {
                    return;
                }
                let mask = window.content_mask().bounds;
                let visible = Rect::new(
                    f32::from(mask.origin.x - bounds.origin.x),
                    f32::from(mask.origin.y - bounds.origin.y),
                    f32::from(mask.size.width),
                    f32::from(mask.size.height),
                );
                if let Some(entity) = paint_entity.upgrade()
                    && let Some(view) = &entity.read(cx).displayed
                {
                    for rect in view.document.selection.highlights(selection, visible) {
                        let origin =
                            point(bounds.origin.x + px(rect.x), bounds.origin.y + px(rect.y));
                        window.paint_quad(fill(
                            Bounds::new(origin, size(px(rect.width), px(rect.height))),
                            hsla(0.59, 0.8, 0.50, 0.28),
                        ));
                    }
                }
            },
        )
        .absolute()
        .size_full();

        div()
            .id("html-document")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .role(Role::Document)
            .aria_label(self.label.clone())
            .relative()
            .w_full()
            .min_h(px(1.))
            .flex()
            .flex_col()
            .when(self.over_link, |view| {
                view.cursor(CursorStyle::PointingHand)
            })
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_document))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.anchor = this.offset_at(event.position);
                    this.selection = 0..0;
                    window.prevent_default();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    if let Some(anchor) = this.anchor
                        && let Some(head) = this.offset_at(event.position)
                    {
                        let selection = anchor.min(head)..anchor.max(head);
                        if selection != this.selection {
                            this.selection = selection;
                            cx.notify();
                        }
                    }
                } else {
                    let over_link = this.link_at(event.position).is_some();
                    if this.over_link != over_link {
                        this.over_link = over_link;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.anchor = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.anchor = None),
            )
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                if this.selection.is_empty()
                    && let Some(url) = this.link_at(event.position())
                {
                    cx.emit(HtmlDocumentEvent::OpenLink(url));
                }
            }))
            .when_some(self.displayed.as_ref(), |view, rendered| {
                view.children(rendered.strips.iter().map(|(image, height)| {
                    img(image.clone())
                        .w(px(rendered.document.width() as f32))
                        .h(*height)
                        .flex_none()
                }))
            })
            .child(measure)
    }
}
