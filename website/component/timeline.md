---
title: Timeline
description: A vertical list of events in the order they happened.
---

# Timeline

A vertical list of events, oldest first, joined by a line through their
markers: deployment history, the activity of a message thread, the steps a
task ran. Each event has a title and, optionally, a time, a description, an
icon and content of its own.

Use a [Stepper](./stepper.md) for steps a user moves through.

## Import

```rust
use gpui_kit::component::timeline::{Timeline, TimelineItem, TimelineStatus};
```

## Usage

### Basic Timeline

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

### Status

[TimelineStatus] places an event relative to now. `Completed` is the default;
`Current` draws the marker in the primary color, and `Upcoming` leaves it
hollow with a muted title. Mark at most one event as current. The status is
also part of each item's accessible description.

### Custom Content

`TimelineItem` is a parent element: its children appear under the
description.

```rust
TimelineItem::new("Reply from Ana")
    .time("Yesterday")
    .child(Button::new("open-reply").small().label("Open"))
```

### Sizes

Timeline implements [Sizable]; the size sets the marker diameter.

## API Reference

- [Timeline]
- [TimelineItem]
- [TimelineStatus]

### Timeline

- `new(id: impl Into<ElementId>)` - Create an empty timeline
- `item(item: TimelineItem)` / `items(items: impl IntoIterator<Item = TimelineItem>)` - Append events
- `accessibility_label(label: impl Into<SharedString>)` - Accessible name of the list
- `with_size(size: impl Into<Size>)` - Marker size (implements [Sizable])

### TimelineItem

- `new(title: impl Into<SharedString>)` - Create an event
- `time(time: impl Into<SharedString>)` - When it happened, shown after the title
- `description(text: impl Into<SharedString>)` - A line of detail under the title
- `icon(icon: impl Into<Icon>)` - An icon in the marker instead of a dot
- `status(status: TimelineStatus)` - Completed, current or upcoming

[Timeline]: https://docs.rs/gpui-component/latest/gpui_component/timeline/struct.Timeline.html
[TimelineItem]: https://docs.rs/gpui-component/latest/gpui_component/timeline/struct.TimelineItem.html
[TimelineStatus]: https://docs.rs/gpui-component/latest/gpui_component/timeline/enum.TimelineStatus.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
