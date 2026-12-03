use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Size,
    button::Button,
    h_flex,
    meter::{Meter, MeterLevel},
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement as _, IntoElement,
    ParentElement, Render, Role, StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::{ChangeStorySize, section, story_toolbar};

pub struct MeterStory {
    focus_handle: gpui_kit::FocusHandle,
    size: Size,
    disk_used: f64,
}

impl super::Story for MeterStory {
    fn title() -> &'static str {
        "Meter"
    }

    fn description() -> &'static str {
        "A level indicator for a measurement within a known range."
    }

    fn new_view(window: &mut Window, cx: &mut App) -> Entity<impl Render> {
        Self::view(window, cx)
    }
}

impl MeterStory {
    pub fn view(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(window, cx))
    }

    fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            size: Size::default(),
            disk_used: 180.,
        }
    }

    fn change_disk(&mut self, delta: f64, cx: &mut Context<Self>) {
        self.disk_used = (self.disk_used + delta).clamp(0., 256.);
        cx.notify();
    }
}

impl Focusable for MeterStory {
    fn focus_handle(&self, _: &App) -> gpui_kit::FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn init(_: &mut App) {}

impl Render for MeterStory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let disk = Meter::new("disk")
            .with_size(self.size)
            .value(self.disk_used)
            .max(256.)
            .low(128.)
            .high(224.)
            .optimum(0.)
            .value_text(format!("{:.0} of 256 GB", self.disk_used))
            .accessibility_label("Disk");
        let level = match disk.level() {
            MeterLevel::Optimal => "Plenty of space",
            MeterLevel::Suboptimal => "Filling up",
            MeterLevel::Critical => "Almost full",
        };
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
                section("Thresholds")
                    .description(
                        "Low and high split the range; the optimum says which part is preferred.",
                    )
                    .w(px(480.))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                h_flex().justify_between().text_sm().child("Disk").child(
                                    h_flex()
                                        .gap_2()
                                        .text_color(muted)
                                        .child(format!("{:.0} of 256 GB", self.disk_used))
                                        .child("·")
                                        .child(
                                            div()
                                                .id("disk-level")
                                                .role(Role::Status)
                                                .aria_label(level)
                                                .child(level),
                                        ),
                                ),
                            )
                            .child(disk)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("free-space")
                                            .small()
                                            .label("Free 32 GB")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.change_disk(-32., cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("use-space")
                                            .small()
                                            .label("Use 32 GB")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.change_disk(32., cx)
                                            })),
                                    ),
                            ),
                    ),
            )
            .child(
                section("Higher is better")
                    .description("A battery prefers the high part of its range.")
                    .w(px(480.))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .children([90., 45., 12.].into_iter().map(|level| {
                                Meter::new(("battery", level as usize))
                                    .with_size(self.size)
                                    .value(level)
                                    .max(100.)
                                    .low(20.)
                                    .high(60.)
                                    .optimum(100.)
                                    .accessibility_label("Battery")
                            })),
                    ),
            )
            .child(
                section("Without thresholds")
                    .description("A plain meter uses the progress color.")
                    .w(px(480.))
                    .child(
                        Meter::new("cpu")
                            .with_size(self.size)
                            .value(0.42)
                            .accessibility_label("CPU"),
                    ),
            )
    }
}
