use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Size, button::Button, h_flex, sparkline::Sparkline, v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement as _, IntoElement,
    ParentElement, Render, Styled, Window, px,
};

use crate::{ChangeStorySize, section, story_toolbar};

const FRAME_TIMES: [f32; 24] = [
    16.6, 16.8, 16.4, 17.1, 16.6, 18.2, 16.7, 16.5, 22.4, 16.6, 16.9, 16.6, 16.4, 16.8, 33.1, 17.0,
    16.6, 16.5, 16.7, 16.6, 19.8, 16.6, 16.4, 16.7,
];

pub struct SparklineStory {
    focus_handle: gpui_kit::FocusHandle,
    size: Size,
    frame_times: Arc<[f32]>,
    next: usize,
}

impl super::Story for SparklineStory {
    fn title() -> &'static str {
        "Sparkline"
    }

    fn description() -> &'static str {
        "A word-sized line chart of recent values."
    }

    fn new_view(window: &mut Window, cx: &mut App) -> Entity<impl Render> {
        Self::view(window, cx)
    }
}

impl SparklineStory {
    pub fn view(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(window, cx))
    }

    fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            size: Size::default(),
            frame_times: FRAME_TIMES[..16].into(),
            next: 16,
        }
    }

    /// Push the next sample and drop the oldest, like a frame-time history.
    fn add_sample(&mut self, cx: &mut Context<Self>) {
        let sample = FRAME_TIMES[self.next % FRAME_TIMES.len()];
        self.next += 1;
        self.frame_times = self
            .frame_times
            .iter()
            .skip(1)
            .copied()
            .chain([sample])
            .collect();
        cx.notify();
    }
}

impl Focusable for SparklineStory {
    fn focus_handle(&self, _: &App) -> gpui_kit::FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn init(_: &mut App) {}

impl Render for SparklineStory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let latest = self.frame_times.last().copied().unwrap_or_default();
        let muted = cx.theme().muted_foreground;

        v_flex()
            .w_full()
            .gap_3()
            .on_action(cx.listener(|this, action: &ChangeStorySize, _, cx| {
                this.size = action.0;
                cx.notify();
            }))
            .child(story_toolbar(self.size))
            .child(
                section("Frame time")
                    .description("A shared history buffer drawn on a fixed 0–40 ms scale.")
                    .w(px(480.))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_3()
                                    .items_center()
                                    .child(
                                        Sparkline::new("frame-time", self.frame_times.clone())
                                            .with_size(self.size)
                                            .range(0., 40.)
                                            .fill(true)
                                            .flex_1()
                                            .accessibility_label("Frame time"),
                                    )
                                    .child(
                                        h_flex()
                                            .w(px(64.))
                                            .justify_end()
                                            .text_sm()
                                            .text_color(muted)
                                            .child(format!("{latest:.1} ms")),
                                    ),
                            )
                            .child(
                                Button::new("add-sample")
                                    .small()
                                    .label("Add Sample")
                                    .on_click(cx.listener(|this, _, _, cx| this.add_sample(cx))),
                            ),
                    ),
            )
            .child(
                section("Fitted range")
                    .description(
                        "Without a range, the line spans its own lowest and highest values.",
                    )
                    .w(px(480.))
                    .child(
                        Sparkline::new(
                            "requests",
                            vec![120., 132., 101., 154., 190., 172., 210., 205.],
                        )
                        .with_size(self.size)
                        .color(cx.theme().chart_2)
                        .accessibility_label("Requests per second"),
                    ),
            )
    }
}
