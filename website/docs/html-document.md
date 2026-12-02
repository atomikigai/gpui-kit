---
title: HTML Document
description: Show HTML with CSS layout, HiDPI rendering, and text selection in desktop windows.
---

# HTML document

Enable the `html-document` feature on `gpui-kit` for documents that use CSS tables, inline styles, and background images. `HtmlDocument` is a read-only desktop view. It reflows to the available width, paints at the window scale, and supports selecting and copying rendered text.

```rust
use gpui_kit::{html::HtmlDocument, *};

fn main() {
    application().run(|cx| {
        init(cx);
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| HtmlDocument::new("<h1>Mail</h1><p>Monthly update</p>", cx))
        })
        .expect("failed to open HTML document");
    });
}
```

The renderer executes no JavaScript and makes no network requests of its own. Data URL images are decoded inline. Provide `with_image_source` to resolve `cid:` attachments, and call `set_remote_images(RemoteImages::Allowed, cx)` after a user grants permission to fetch remote images. Handle `HtmlDocumentEvent::Rendered` and read `blocked_images()` to show a privacy notice. Check the scheme of any `OpenLink` event before deciding how to open it.

For offscreen HTML rendering, use `Renderer::layout` and `Renderer::paint`. The input width is logical pixels. The paint callback receives BGRA image strips in device pixels.
