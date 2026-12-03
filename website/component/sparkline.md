---
title: Sparkline
description: A word-sized line chart of recent values.
---

# Sparkline

A small line chart without axes, for the trend of a value shown next to it:
frame times, CPU load, request rate. Values are drawn left to right, oldest
first, and a non-finite value leaves a gap.

Use a [Chart](./chart.md) when the reader needs axes, labels or several
series.

## Import

```rust
use gpui_kit::component::sparkline::Sparkline;
```

## Usage

### Basic Sparkline

The vertical range fits the values. The line uses the first chart color.

```rust
Sparkline::new("requests", vec![120., 132., 101., 154., 190., 172.])
    .accessibility_label("Requests per second")
```

### A Shared History

Pass an `Arc<[f32]>` to draw a history buffer without copying it on each
frame, and fix the range so the scale stays put as values arrive.

```rust
struct Overlay {
    frame_times: Arc<[f32]>,
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_3()
            .child(
                Sparkline::new("frame-time", self.frame_times.clone())
                    .range(0., 40.)
                    .fill(true)
                    .flex_1()
                    .accessibility_label("Frame time"),
            )
            .child(format!("{:.1} ms", self.frame_times.last().copied().unwrap_or_default()))
    }
}
```

### Appearance

```rust
Sparkline::new("load", values)
    .color(cx.theme().chart_2)
    .stroke_width(px(2.))
    .fill(true)
    .large()
```

## Accessibility

The sparkline is an image named by `accessibility_label`. Its description
announces the latest, lowest and highest values.

## API Reference

- [Sparkline]

### Methods

- `new(id: impl Into<ElementId>, values: impl Into<Arc<[f32]>>)` - Create a sparkline, oldest value first
- `range(min: f32, max: f32)` - Fix the vertical range
- `color(color: impl Into<Hsla>)` - Line color (default: `chart_1`)
- `fill(fill: bool)` - Shade the area under the line
- `stroke_width(width: impl Into<Pixels>)` - Line width (default: 1.5 px)
- `accessibility_label(label: impl Into<SharedString>)` - Accessible name
- `with_size(size: impl Into<Size>)` - Height: 16, 20, 24 or 32 px (implements [Sizable])

[Sparkline]: https://docs.rs/gpui-component/latest/gpui_component/sparkline/struct.Sparkline.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
