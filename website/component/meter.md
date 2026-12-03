---
title: Meter
description: A level indicator for a measurement within a known range.
---

# Meter

A horizontal level indicator for a measurement within a known range, such as
disk usage, memory pressure or a battery level. It follows the regions of an
HTML `<meter>`: `low` and `high` split the range into three parts and
`optimum` says which part is preferred.

Use [Progress](./progress.md) for the completion of a task, and Meter for a
quantity that can go up and down.

## Import

```rust
use gpui_kit::component::meter::{Meter, MeterLevel};
```

## Usage

### Basic Meter

The range is `0.0..=1.0` by default. Without thresholds the meter uses the
progress color.

```rust
Meter::new("cpu")
    .value(0.42)
    .accessibility_label("CPU")
```

### Thresholds

With `low` or `high` the meter draws its level in the success, warning and
danger colors. A level other than optimal is also added to the accessible value
text, so it never relies on color alone.

```rust
// Lower is better: full disks are critical.
Meter::new("disk")
    .value(212.)
    .max(256.)
    .low(128.)
    .high(224.)
    .optimum(0.)
    .value_text("212 of 256 GB")
    .accessibility_label("Disk")

// Higher is better.
Meter::new("battery")
    .value(12.)
    .max(100.)
    .low(20.)
    .high(60.)
    .optimum(100.)
    .accessibility_label("Battery")
```

### Showing the Level in Text

`level()` returns the [MeterLevel] the meter draws, so the surrounding text can
say the same thing.

```rust
let disk = Meter::new("disk").value(used).max(total).high(total * 0.9).optimum(0.);
let note = match disk.level() {
    MeterLevel::Optimal => "Plenty of space",
    MeterLevel::Suboptimal => "Filling up",
    MeterLevel::Critical => "Almost full",
};
```

### Sizes

Meter implements [Sizable]: `xsmall()`, `small()`, the default medium and
`large()` set its height.

## API Reference

- [Meter]
- [MeterLevel]

### Methods

- `new(id: impl Into<ElementId>)` - Create a meter over `0.0..=1.0`
- `value(value: f64)` - Set the measured value; it is clamped when drawn
- `min(min: f64)` / `max(max: f64)` - Set the range
- `low(low: f64)` / `high(high: f64)` - Split the range into three parts
- `optimum(optimum: f64)` - The preferred value; the middle part when unset
- `value_text(text: impl Into<SharedString>)` - Text announced for the value (default: percentage)
- `accessibility_label(label: impl Into<SharedString>)` - Accessible name
- `level() -> MeterLevel` - The level the meter draws
- `with_size(size: impl Into<Size>)` - Set the height (implements [Sizable])

[Meter]: https://docs.rs/gpui-component/latest/gpui_component/meter/struct.Meter.html
[MeterLevel]: https://docs.rs/gpui-component/latest/gpui_component/meter/enum.MeterLevel.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
