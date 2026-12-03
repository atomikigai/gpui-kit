---
title: Sparkline
description: 显示近期数值走势的迷你折线图。
---

# Sparkline

Sparkline 是没有坐标轴的小型折线图，放在数值旁边显示它的走势，例如帧时间、CPU 负载或请求速率。数值从左到右按时间先后绘制，非有限值会在线上留出空缺。

需要坐标轴、标签或多条序列时，请使用 [Chart](./chart.md)。

## 导入

```rust
use gpui_kit::component::sparkline::Sparkline;
```

## 用法

### 基础用法

纵向范围会自动适配数值，线条使用第一种图表颜色。

```rust
Sparkline::new("requests", vec![120., 132., 101., 154., 190., 172.])
    .accessibility_label("Requests per second")
```

### 共享历史数据

传入 `Arc<[f32]>`，每一帧都能直接绘制历史缓冲区而无需复制；固定范围后，新数据到来时刻度保持不变。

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

### 外观

```rust
Sparkline::new("load", values)
    .color(cx.theme().chart_2)
    .stroke_width(px(2.))
    .fill(true)
    .large()
```

## 无障碍

Sparkline 以 `accessibility_label` 命名，作为图像暴露给辅助技术；它的描述会朗读最新值、最低值和最高值。

## API 参考

- [Sparkline]

### 方法

- `new(id: impl Into<ElementId>, values: impl Into<Arc<[f32]>>)` - 创建 Sparkline，最早的数值在前
- `range(min: f32, max: f32)` - 固定纵向范围
- `color(color: impl Into<Hsla>)` - 线条颜色（默认 `chart_1`）
- `fill(fill: bool)` - 填充线条下方区域
- `stroke_width(width: impl Into<Pixels>)` - 线宽（默认 1.5 px）
- `accessibility_label(label: impl Into<SharedString>)` - 无障碍名称
- `with_size(size: impl Into<Size>)` - 高度：16、20、24 或 32 px（实现 [Sizable]）

[Sparkline]: https://docs.rs/gpui-component/latest/gpui_component/sparkline/struct.Sparkline.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
