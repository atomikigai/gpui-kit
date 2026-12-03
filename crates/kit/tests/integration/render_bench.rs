//! Frame cost of a screen of common controls, without a GPU.
//!
//! Ignored by default. Run it in release to compare two builds:
//!
//! ```sh
//! cargo test --release -p gpui-kit --features test-support --test integration \
//!     render_bench -- --ignored --nocapture
//! ```
//!
//! `RENDER_BENCH_FRAMES` sets the number of measured frames (default 300).
//! It prints `PERF_METRIC frame_us=<median>` and the p95.

use std::time::Instant;

use crate::common;
use gpui_kit::component::{
    Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    label::Label,
    switch::Switch,
    tab::{Tab, TabBar},
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, size};

const ROWS: usize = 60;

struct Controls;

impl Render for Controls {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children((0..ROWS).map(|row| {
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(IconName::Inbox).small())
                    .child(Label::new(format!("Row {row}")))
                    .child(Button::new(("save", row)).primary().label("Save").small())
                    .child(
                        Button::new(("more", row))
                            .ghost()
                            .icon(IconName::Ellipsis)
                            .tooltip("More actions"),
                    )
                    .child(
                        Checkbox::new(("done", row))
                            .label("Done")
                            .checked(row % 2 == 0),
                    )
                    .child(Switch::new(("on", row)).checked(row % 3 == 0))
                    .child(
                        TabBar::new(("tabs", row))
                            .selected_index(row % 2)
                            .children([Tab::new().label("One"), Tab::new().label("Two")]),
                    )
            }))
    }
}

#[gpui_kit::test]
#[ignore = "benchmark; run with --ignored --nocapture in release"]
fn render_bench(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (window, _) = common::open_window(cx, Some(size(px(1400.), px(2400.))), |_, cx| {
        cx.new(|_| Controls)
    });
    let frames: usize = std::env::var("RENDER_BENCH_FRAMES")
        .ok()
        .and_then(|frames| frames.parse().ok())
        .unwrap_or(300);
    let mut times = Vec::with_capacity(frames);
    cx.update_window(window.into(), |_, window, cx| {
        for _ in 0..20 {
            window.render_frame(cx);
        }
        for _ in 0..frames {
            let start = Instant::now();
            window.render_frame(cx);
            times.push(start.elapsed().as_secs_f64() * 1e6);
        }
    })
    .unwrap();
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    let p95 = times[(times.len() * 95).div_ceil(100) - 1];
    println!("PERF_METRIC frame_us={median:.1}");
    println!("PERF_METRIC frame_p95_us={p95:.1}");
}
