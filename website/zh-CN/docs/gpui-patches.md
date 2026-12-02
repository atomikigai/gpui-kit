---
title: GPUI 补丁
description: 从 GPUI Kit 的本地 checkout 使用原生 GPUI 补丁。
---

# GPUI 补丁

GPUI Kit workspace 使用应用了补丁的 `gpui-pre` 后端。四个补丁统一在 GPUI Kit 中维护，用于减少重绘和 GPU 工作量、限制 Linux 后台线程数，以及在明确配置了私有 AT-SPI 总线时启用 AccessKit。

Cargo 会读取根 workspace 中的补丁配置。要在应用中使用这些补丁，请将 GPUI Kit 放在应用目录旁边，并将以下配置加入应用根目录的 `Cargo.toml`。应用依赖的 GPUI Kit 版本应与本地 checkout 一致。

```toml
[patch.crates-io]
gpui-pre = { path = "../gpui-kit/vendor/gpui-pre" }
gpui-pre-linux = { path = "../gpui-kit/vendor/gpui-pre-linux" }
gpui-pre-wgpu = { path = "../gpui-kit/vendor/gpui-pre-wgpu" }
accesskit_unix = { path = "../gpui-kit/vendor/accesskit_unix" }
```

当前补丁对应 `gpui-pre-* = 0.3.15` 和 `accesskit_unix = 0.24.1`。运行 `cargo tree -i gpui-pre`，并在 Linux 上运行 `cargo tree -i accesskit_unix@0.24.1`，即可确认 Cargo 选用了本地源码。启用 GPUI Fast 的应用仍使用独立的 Fast 后端。

每个补丁目录中的 `CORTANA.md` 记录了补丁来源、原因、已有测量结果和复测命令。升级 GPUI snapshot 时，请一并更新四个补丁。
