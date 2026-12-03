//! A vertical list of events in the order they happened.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, div, prelude::FluentBuilder, px,
};
use gpui_base::LogicalStyledExt as _;

use crate::{ActiveTheme, Icon, Sizable, Size, StyledExt, h_flex, v_flex};

/// Where a [`TimelineItem`] stands relative to now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimelineStatus {
    /// It happened.
    #[default]
    Completed,
    /// It is happening now. At most one item should be current.
    Current,
    /// It has not happened yet.
    Upcoming,
}

impl TimelineStatus {
    fn description(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Current => "current",
            Self::Upcoming => "upcoming",
        }
    }
}

/// One event of a [`Timeline`]: a title, and optionally when it happened, a
/// description, an icon in its marker and content of its own.
#[derive(IntoElement)]
pub struct TimelineItem {
    title: SharedString,
    time: Option<SharedString>,
    description: Option<SharedString>,
    icon: Option<Icon>,
    status: TimelineStatus,
    children: Vec<AnyElement>,
    // Set by the timeline.
    index: usize,
    count: usize,
    size: Size,
}

impl TimelineItem {
    /// Create an event titled `title`.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            time: None,
            description: None,
            icon: None,
            status: TimelineStatus::default(),
            children: Vec::new(),
            index: 0,
            count: 1,
            size: Size::default(),
        }
    }

    /// When the event happened, shown after the title: `"10:24"`, `"Yesterday"`.
    pub fn time(mut self, time: impl Into<SharedString>) -> Self {
        self.time = Some(time.into());
        self
    }

    /// A line of detail under the title.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// An icon in the marker instead of a dot.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Where the event stands relative to now, [`TimelineStatus::Completed`]
    /// by default.
    pub fn status(mut self, status: TimelineStatus) -> Self {
        self.status = status;
        self
    }
}

impl ParentElement for TimelineItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn marker_size(size: Size) -> Pixels {
    match size {
        Size::XSmall | Size::Small => px(16.),
        Size::Medium => px(20.),
        Size::Large => px(24.),
        Size::Size(size) => size,
    }
}

impl RenderOnce for TimelineItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let marker = marker_size(self.size);
        let is_last = self.index + 1 == self.count;
        let (marker_fg, marker_border, marker_bg) = match self.status {
            TimelineStatus::Completed => (theme.muted_foreground, theme.border, theme.background),
            TimelineStatus::Current => (theme.primary_foreground, theme.primary, theme.primary),
            TimelineStatus::Upcoming => (theme.muted_foreground, theme.border, theme.background),
        };
        let dot = match self.status {
            TimelineStatus::Completed => Some(theme.muted_foreground),
            TimelineStatus::Current => Some(theme.primary_foreground),
            TimelineStatus::Upcoming => None,
        };
        let description = match &self.time {
            Some(time) => format!("{time}, {}", self.status.description()),
            None => self.status.description().to_string(),
        };

        h_flex()
            .id(("timeline-item", self.index))
            .role(Role::ListItem)
            .aria_label(self.title.clone())
            .aria_description(description)
            .aria_position_in_set(self.index + 1)
            .aria_size_of_set(self.count)
            .flex_row_dir(cx)
            .items_stretch()
            .gap_3()
            .child(
                v_flex()
                    .flex_none()
                    .items_center()
                    .w(marker)
                    .child(
                        h_flex()
                            .flex_none()
                            .size(marker)
                            .justify_center()
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(marker_border)
                            .bg(marker_bg)
                            .text_color(marker_fg)
                            .map(|this| match self.icon {
                                Some(icon) => this.child(icon.size(marker * 0.6)),
                                None => this.when_some(dot, |this, dot| {
                                    this.child(div().size(marker * 0.35).rounded_full().bg(dot))
                                }),
                            }),
                    )
                    .when(!is_last, |this| {
                        this.child(div().flex_1().w(px(1.)).min_h(px(8.)).bg(theme.border))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .when(!is_last, |this| this.pb_4())
                    .child(
                        h_flex()
                            .flex_row_dir(cx)
                            .min_h(marker)
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_medium()
                                    .when(self.status == TimelineStatus::Upcoming, |this| {
                                        this.text_color(theme.muted_foreground)
                                    })
                                    .child(self.title),
                            )
                            .when_some(self.time, |this, time| {
                                this.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(time),
                                )
                            }),
                    )
                    .when_some(self.description, |this, description| {
                        this.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(description),
                        )
                    })
                    .children(self.children),
            )
    }
}

/// A vertical list of events, oldest first, joined by a line through their
/// markers: deployment history, the activity of a message thread, the steps a
/// task ran.
///
/// Use [`Stepper`](crate::stepper::Stepper) for steps a user moves through.
///
/// ```ignore
/// Timeline::new("activity")
///     .item(TimelineItem::new("Build started").time("10:20"))
///     .item(TimelineItem::new("Tests passed").time("10:24").icon(IconName::Check))
///     .item(TimelineItem::new("Deploying").status(TimelineStatus::Current))
/// ```
#[derive(IntoElement)]
pub struct Timeline {
    id: ElementId,
    style: crate::lazy_style::LazyStyle,
    items: Vec<TimelineItem>,
    accessibility_label: Option<SharedString>,
    size: Size,
}

impl Timeline {
    /// Create an empty timeline.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: crate::lazy_style::LazyStyle::default(),
            items: Vec::new(),
            accessibility_label: None,
            size: Size::default(),
        }
    }

    /// Append an event.
    pub fn item(mut self, item: TimelineItem) -> Self {
        self.items.push(item);
        self
    }

    /// Append several events.
    pub fn items(mut self, items: impl IntoIterator<Item = TimelineItem>) -> Self {
        self.items.extend(items);
        self
    }

    /// Set the accessible name of the list.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for Timeline {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Timeline {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Timeline {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let count = self.items.len();
        let size = self.size;
        v_flex()
            .id(self.id)
            .role(Role::List)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .w_full()
            .refine_style(&self.style)
            .children(
                self.items
                    .into_iter()
                    .enumerate()
                    .map(move |(index, mut item)| {
                        item.index = index;
                        item.count = count;
                        item.size = size;
                        item
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IconName;

    #[test]
    fn test_timeline_builder() {
        let timeline = Timeline::new("activity")
            .accessibility_label("Activity")
            .item(TimelineItem::new("Build started").time("10:20"))
            .items([
                TimelineItem::new("Tests passed")
                    .time("10:24")
                    .description("412 tests")
                    .icon(IconName::Check),
                TimelineItem::new("Deploying").status(TimelineStatus::Current),
            ]);
        assert_eq!(timeline.items.len(), 3);
        assert_eq!(timeline.accessibility_label.as_deref(), Some("Activity"));
        assert_eq!(timeline.items[0].status, TimelineStatus::Completed);
        assert_eq!(timeline.items[1].description.as_deref(), Some("412 tests"));
        assert!(timeline.items[1].icon.is_some());
        assert_eq!(timeline.items[2].status, TimelineStatus::Current);
    }
}
