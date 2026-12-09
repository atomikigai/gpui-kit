# The GPUI Kit fork

This repository is a fork of GPUI Kit that ships GPUI with patches applied.
An application gets them from one dependency line: there is no `[patch]` table
to copy.

```toml
[dependencies]
gpui-kit = { git = "https://github.com/atomikigai/gpui-kit.git", tag = "v0.13.1" }
# or, next to a local checkout:
gpui-kit = { path = "../gpui-kit/crates/kit" }
```

`tests/fixtures/fork-starter` is that application, and the `fork-starter` E2E
case builds it as a git dependency and drives its window.

## How the patches travel

A `[patch.crates-io]` table only applies in the workspace that declares it, so
patching GPUI through one would make every application repeat it. Instead the
patched crates and every crate of the `gpui-pre` family that depends on them
are vendored and linked to each other by `path`:

| Crate | Why it is vendored | Notes |
|---|---|---|
| `gpui-pre` | Patched | Repaint, input, accessibility and text fast paths ([CORTANA.md](../vendor/gpui-pre/CORTANA.md)) |
| `gpui-pre-wgpu` | Patched | Renderer: persistent bind groups, in-place atlas updates, Vulkan ICD filter |
| `gpui-pre-linux` | Patched | Background pool of 2 to 4 workers |
| `accesskit_unix` | Patched | Publishes the tree on a private AT-SPI bus |
| `cosmic-text` | Patched | Font fallback skips fonts whose `cmap` lacks the missing characters ([CORTANA.md](../vendor/cosmic-text/CORTANA.md)) |
| `accesskit_atspi_common` | Patched | Maps `expanded` to the AT-SPI `Expanded`/`Collapsed` states ([CORTANA.md](../vendor/accesskit_atspi_common/CORTANA.md)) |
| `gpui-pre-platform`, `-apple`, `-ios`, `-macos`, `-web`, `-windows` | Depend on a patched crate | Unchanged sources |

Each dependency keeps its exact `version` next to the `path`, so `cargo publish`
still resolves the upstream crates. The workspace excludes `vendor/`: vendored
crates are dependencies, not members, so their tests and dev-dependencies stay
out of the build.

The optional GPUI Fast backend (`gpui-fast`) comes from crates.io unchanged.

## Tools

| Script | Does |
|---|---|
| `script/vendor-gpui` | Copies a missing family crate from the Cargo registry and links every family dependency by `path`. `--check` fails if one is not linked. Run it after updating a vendored crate. |
| `script/check-fork` | Commits a snapshot of the working tree to `target/fork-check/repo`, builds `fork-starter` against it as a `file://` git dependency and fails unless `gpui-pre`, its platform crates and `accesskit_unix` resolve from the fork alone. Prints the binary path. |
| `script/linux-dev-deps` | Without root, downloads and extracts the `-dev` packages a Linux build links against (ALSA, WebKitGTK and its libsoup chain) into `target/native-deps`. Use `eval "$(script/linux-dev-deps)"` before `cargo`. |
| `script/render-ab [REV] [PAIRS] [CORES]` | Builds the headless render benchmark at a revision and in the working tree, runs them interleaved on the same cores and reports the median ratio with a sign test. |
| `script/gallery-e2e` | Generates `tests/e2e/gallery-components-*.e2e.yaml`: one block per gallery story that opens it and exercises what it demonstrates — state changes read from the accessibility tree (pressed, checked, selected, expanded, values, names) and, where the tree cannot see it (size, animation, scroll, drawing), a before/after capture. The gallery runs at 1600×2200 so every control is in view. `--check` fails if a story has no steps. |

## Verification

```sh
eval "$(script/linux-dev-deps)"
script/vendor-gpui --check
script/gallery-e2e --check
cargo build --release -p gpui-component-story
cortana e2e run --all                      # gallery, fork-starter, html-document, data table
cargo test -p gpui-base --lib
cargo test -p gpui-component --lib --features test-support
cargo test -p gpui-kit --features test-support
script/render-ab HEAD 12                   # after a change on a rendering path
```

## Element size

Elements move by value through every builder call and every `render`. A
`StyleRefinement` is 640 bytes, so Base and Component keep optional and
per-part styles in a `LazyStyle` that allocates on first write, and box rare
state styles. `common_elements_stay_small` in the Kit integration tests bounds
the size of the most used elements.

Measured with `script/render-ab` on a screen of 420 common controls: the frame
time fell from 7.06 ms to 6.02 ms (median ratio 0.84, faster in 14 of 14
interleaved pairs).

## Consumers

Cortana, Mail and PCSX2 depend on the sibling checkout by `path` and need no
`[patch]` table for GPUI. Cortana's `we-ui` crate, which names `gpui-pre`
directly, points at `vendor/gpui-pre` by path so there is one GPUI in the
graph.

## v0.13.1

- **Accessibility**: `accesskit_atspi_common` is vendored and maps AccessKit's
  `expanded` to AT-SPI, so open comboboxes, selects, date pickers, tree items
  and accordions are announced as expanded on Linux (0.21.1 dropped the
  state). Notifications are named by their title or message; a `Toggle` with
  a text label is named by it and described by its tooltip, as `Button` is;
  `Combobox` and `DatePicker` fall back to their placeholder for a name.
- **API** (additive): `Toggle::accessibility_label`,
  `Combobox::accessibility_label`, `DatePicker::accessibility_label` and
  `gpui_base::combobox::Combobox::accessibility_label`.
- **Gallery**: `GPUI_STORY_WINDOW_SIZE=WxH` opens the gallery at that size;
  without it, a window opened before the display is known is capped at
  1200×800 instead of overflowing it.
- **Testing**: every gallery story is exercised for what it does, not only
  for what it shows: state read from the accessibility tree after each action,
  and before/after captures for size, motion, scroll and drawing.

## v0.13.0

- **Distribution**: the `gpui-pre` family is vendored and linked by `path`;
  applications need no `[patch]` table. `script/check-fork` proves it with a
  git dependency.
- **Performance**: `LazyStyle` and boxed state styles shrink the common
  elements (`Button` 8144 → 1136 bytes, `Icon` 720 → 88, `Label` 768 → 136,
  `Checkbox` 3744 → 584); frame time −16 % on a screen of common controls.
- **Components**: `Meter` (level within a range, HTML `<meter>` regions),
  `Sparkline` (inline trend from a shared `Arc<[f32]>`) and `Timeline`
  (events in order), available in the lean `component-core` build too.
- **Accessibility**: named window controls; `Rating` is a radio group;
  calendar days, month navigation and weekday headers are exposed; sheets are
  modal dialogs; `accessibility_label` on `AccordionItem`, `Dialog`, `Popover`,
  `Rating` and `Sheet`; a declarative `Dialog` keeps its name when it opens;
  meters announce their level.
- **Fixes**: restored the text-selection clear path that left touch selection
  without its menu (7 failing integration tests); the `html_document` example
  compiles again; the gallery search selects the story named exactly by the
  query; `gpui-pre-wgpu` raises its `recursion_limit` ahead of the nightly
  hard error.
- **Testing**: `gallery-components-1..4` exercise all 86 gallery stories;
  `fork-starter` and `html-document` launch real binaries.
