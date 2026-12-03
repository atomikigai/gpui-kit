---
title: Timeline
description: 按发生顺序排列事件的纵向列表。
---

# Timeline

Timeline 是按时间先后排列事件的纵向列表，各事件的标记由一条线串起来，适合展示部署记录、邮件会话中的往来，或一项任务执行过的步骤。每个事件都有标题，还可以带时间、说明、图标和自定义内容。

需要用户逐步完成的流程，请使用 [Stepper](./stepper.md)。

## 导入

```rust
use gpui_kit::component::timeline::{Timeline, TimelineItem, TimelineStatus};
```

## 用法

### 基础用法

```rust
Timeline::new("activity")
    .accessibility_label("Activity")
    .item(TimelineItem::new("Build started").time("10:20"))
    .item(
        TimelineItem::new("Tests passed")
            .time("10:24")
            .description("466 integration tests")
            .icon(IconName::Check),
    )
    .item(TimelineItem::new("Deploying").status(TimelineStatus::Current))
    .item(TimelineItem::new("Verified").status(TimelineStatus::Upcoming))
```

### 状态

[TimelineStatus] 表示事件相对于当前的位置。默认是 `Completed`；`Current` 的标记使用主色，`Upcoming` 的标记为空心，标题为次要颜色。最多只把一个事件标为当前。状态也会写进每个事件的无障碍描述。

### 自定义内容

`TimelineItem` 可以包含子元素，它们显示在说明下方。

```rust
TimelineItem::new("Reply from Ana")
    .time("Yesterday")
    .child(Button::new("open-reply").small().label("Open"))
```

### 尺寸

Timeline 实现了 [Sizable]，尺寸决定标记的直径。

## API 参考

- [Timeline]
- [TimelineItem]
- [TimelineStatus]

### Timeline

- `new(id: impl Into<ElementId>)` - 创建空的 Timeline
- `item(item: TimelineItem)` / `items(items: impl IntoIterator<Item = TimelineItem>)` - 追加事件
- `accessibility_label(label: impl Into<SharedString>)` - 列表的无障碍名称
- `with_size(size: impl Into<Size>)` - 标记尺寸（实现 [Sizable]）

### TimelineItem

- `new(title: impl Into<SharedString>)` - 创建事件
- `time(time: impl Into<SharedString>)` - 发生时间，显示在标题后
- `description(text: impl Into<SharedString>)` - 标题下方的一行说明
- `icon(icon: impl Into<Icon>)` - 在标记中用图标代替圆点
- `status(status: TimelineStatus)` - 已完成、当前或未开始

[Timeline]: https://docs.rs/gpui-component/latest/gpui_component/timeline/struct.Timeline.html
[TimelineItem]: https://docs.rs/gpui-component/latest/gpui_component/timeline/struct.TimelineItem.html
[TimelineStatus]: https://docs.rs/gpui-component/latest/gpui_component/timeline/enum.TimelineStatus.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
