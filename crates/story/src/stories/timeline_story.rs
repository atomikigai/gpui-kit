use gpui_kit::component::{
    IconName, Sizable as _, Size,
    button::Button,
    timeline::{Timeline, TimelineItem, TimelineStatus},
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement as _, IntoElement,
    ParentElement, Render, Styled, Window, prelude::FluentBuilder as _, px,
};

use crate::{ChangeStorySize, section, story_toolbar};

const STEPS: [(&str, &str, &str); 4] = [
    ("Build started", "10:20", "Commit 5c4b3fd on main"),
    ("Tests passed", "10:24", "466 integration tests"),
    ("Deploying to production", "10:25", "3 of 4 regions updated"),
    ("Verified", "10:31", "Health checks green in every region"),
];

pub struct TimelineStory {
    focus_handle: gpui_kit::FocusHandle,
    size: Size,
    current: usize,
}

impl super::Story for TimelineStory {
    fn title() -> &'static str {
        "Timeline"
    }

    fn description() -> &'static str {
        "A vertical list of events in the order they happened."
    }

    fn new_view(window: &mut Window, cx: &mut App) -> Entity<impl Render> {
        Self::view(window, cx)
    }
}

impl TimelineStory {
    pub fn view(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(window, cx))
    }

    fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            size: Size::default(),
            current: 2,
        }
    }
}

impl Focusable for TimelineStory {
    fn focus_handle(&self, _: &App) -> gpui_kit::FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn init(_: &mut App) {}

impl Render for TimelineStory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.current;
        let finished = current >= STEPS.len();

        v_flex()
            .w_full()
            .gap_3()
            .on_action(cx.listener(|this, action: &ChangeStorySize, _, cx| {
                this.size = action.0;
                cx.notify();
            }))
            .child(story_toolbar(self.size))
            .child(
                section("Deployment")
                    .description("Completed, current and upcoming events.")
                    .w(px(480.))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_4()
                            .child(
                                Timeline::new("deployment")
                                    .with_size(self.size)
                                    .accessibility_label("Deployment")
                                    .items(STEPS.iter().enumerate().map(
                                        |(index, (title, time, description))| {
                                            let status = if index < current {
                                                TimelineStatus::Completed
                                            } else if index == current {
                                                TimelineStatus::Current
                                            } else {
                                                TimelineStatus::Upcoming
                                            };
                                            TimelineItem::new(*title)
                                                .status(status)
                                                .description(*description)
                                                .when(index < current, |item| {
                                                    item.time(*time).icon(IconName::Check)
                                                })
                                        },
                                    )),
                            )
                            .child(
                                Button::new("advance")
                                    .small()
                                    .label(if finished { "Restart" } else { "Next Step" })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.current = if this.current >= STEPS.len() {
                                            0
                                        } else {
                                            this.current + 1
                                        };
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}
