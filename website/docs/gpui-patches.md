---
title: GPUI Patches
description: Use the maintained native GPUI patches from a GPUI Kit checkout.
---

# GPUI patches

The GPUI Kit workspace uses the patched `gpui-pre` backend. The four patches share one source in GPUI Kit. Together they reduce redraws and GPU work, limit Linux background workers, and enable AccessKit when a private AT-SPI bus is explicitly configured.

Cargo applies patches from the root workspace. To use these patches in an application, check out GPUI Kit next to the application and add the following to the application's root `Cargo.toml`. Keep the GPUI Kit checkout and the application's Kit version aligned.

```toml
[patch.crates-io]
gpui-pre = { path = "../gpui-kit/vendor/gpui-pre" }
gpui-pre-linux = { path = "../gpui-kit/vendor/gpui-pre-linux" }
gpui-pre-wgpu = { path = "../gpui-kit/vendor/gpui-pre-wgpu" }
accesskit_unix = { path = "../gpui-kit/vendor/accesskit_unix" }
```

The patched snapshot is `gpui-pre-* = 0.3.15` with `accesskit_unix = 0.24.1`. Run `cargo tree -i gpui-pre` and, on Linux, `cargo tree -i accesskit_unix@0.24.1` to confirm that Cargo selected the local copies. `Kit` applications using GPUI Fast continue to select the separate Fast backend.

Each patch directory contains `CORTANA.md` with provenance, its rationale, prior measurements, and the commands to repeat them. Update all four patches together when lifting the snapshot pin.
