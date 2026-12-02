---
title: HTML 文档
description: 在桌面窗口中显示支持 CSS 布局、HiDPI 渲染和文本选择的 HTML。
---

# HTML 文档

在 `gpui-kit` 中启用 `html-document` feature，即可呈现含 CSS 表格、内联样式和背景图片的文档。`HtmlDocument` 是只读桌面 View，会按可用宽度重新布局并按窗口缩放比例绘制，支持选择和复制渲染后的文本。

```rust
use gpui_kit::{html::HtmlDocument, *};

fn main() {
    application().run(|cx| {
        init(cx);
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| HtmlDocument::new("<h1>邮件</h1><p>本月动态</p>", cx))
        })
        .expect("failed to open HTML document");
    });
}
```

渲染器不会执行 JavaScript，也不会自行发出网络请求。Data URL 图片会直接解码。可以通过 `with_image_source` 解析 `cid:` 附件，用户同意加载远程图片后再调用 `set_remote_images(RemoteImages::Allowed, cx)`。如需显示隐私提示，监听 `HtmlDocumentEvent::Rendered` 并读取 `blocked_images()`。收到 `OpenLink` 事件后，应用应先检查 URL scheme，再决定如何打开。

离屏渲染可使用 `Renderer::layout` 和 `Renderer::paint`。布局宽度使用逻辑像素，绘制回调输出按设备像素排列的 BGRA 图像条带。
