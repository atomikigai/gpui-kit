---
title: Meter
description: 在已知范围内显示测量值的电平指示器。
---

# Meter

Meter 是横向的电平指示器，用来显示已知范围内的测量值，例如磁盘用量、内存压力或电池电量。它沿用 HTML `<meter>` 的分区规则：`low` 和 `high` 把范围分成三段，`optimum` 指明哪一段更理想。

任务的完成进度请用 [Progress](./progress.md)；会上下波动的数量用 Meter。

## 导入

```rust
use gpui_kit::component::meter::{Meter, MeterLevel};
```

## 用法

### 基础用法

默认范围是 `0.0..=1.0`。没有设置阈值时，Meter 使用进度条颜色。

```rust
Meter::new("cpu")
    .value(0.42)
    .accessibility_label("CPU")
```

### 阈值

设置 `low` 或 `high` 后，Meter 用成功、警告和危险颜色表示当前级别。非最佳级别还会写进无障碍数值文本，因此不会只靠颜色传达含义。

```rust
// 越低越好：磁盘快满时为危险。
Meter::new("disk")
    .value(212.)
    .max(256.)
    .low(128.)
    .high(224.)
    .optimum(0.)
    .value_text("212 of 256 GB")
    .accessibility_label("Disk")

// 越高越好。
Meter::new("battery")
    .value(12.)
    .max(100.)
    .low(20.)
    .high(60.)
    .optimum(100.)
    .accessibility_label("Battery")
```

### 用文字说明级别

`level()` 返回 Meter 当前绘制的 [MeterLevel]，旁边的文字可以据此给出一致的说明。

```rust
let disk = Meter::new("disk").value(used).max(total).high(total * 0.9).optimum(0.);
let note = match disk.level() {
    MeterLevel::Optimal => "空间充足",
    MeterLevel::Suboptimal => "空间渐满",
    MeterLevel::Critical => "空间即将用尽",
};
```

### 尺寸

Meter 实现了 [Sizable]：`xsmall()`、`small()`、默认的 medium 和 `large()` 决定它的高度。

## API 参考

- [Meter]
- [MeterLevel]

### 方法

- `new(id: impl Into<ElementId>)` - 创建范围为 `0.0..=1.0` 的 Meter
- `value(value: f64)` - 设置测量值，绘制时会限制在范围内
- `min(min: f64)` / `max(max: f64)` - 设置范围
- `low(low: f64)` / `high(high: f64)` - 把范围分成三段
- `optimum(optimum: f64)` - 理想值；未设置时中间一段最理想
- `value_text(text: impl Into<SharedString>)` - 朗读的数值文本（默认为百分比）
- `accessibility_label(label: impl Into<SharedString>)` - 无障碍名称
- `level() -> MeterLevel` - Meter 当前绘制的级别
- `with_size(size: impl Into<Size>)` - 设置高度（实现 [Sizable]）

[Meter]: https://docs.rs/gpui-component/latest/gpui_component/meter/struct.Meter.html
[MeterLevel]: https://docs.rs/gpui-component/latest/gpui_component/meter/enum.MeterLevel.html
[Sizable]: https://docs.rs/gpui-component/latest/gpui_component/trait.Sizable.html
