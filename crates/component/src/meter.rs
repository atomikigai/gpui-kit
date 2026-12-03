//! A level indicator for a measurement within a known range.

use gpui::{
    App, Background, ElementId, InteractiveElement as _, IntoElement, IsZero as _, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, div, prelude::FluentBuilder, px, relative,
};
use gpui_base::LogicalStyledExt as _;

use crate::{ActiveTheme, Sizable, Size, StyledExt};

/// How a [`Meter`]'s value compares with its preferred range.
///
/// Mirrors the regions of an HTML `<meter>`: `low` and `high` split the range
/// into three parts and `optimum` says which part is preferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterLevel {
    /// In the preferred part of the range, or no thresholds were set.
    Optimal,
    /// Next to the preferred part.
    Suboptimal,
    /// At the far end from the preferred part.
    Critical,
}

/// A horizontal meter showing a measurement within a known range, such as disk
/// usage, memory pressure or a battery level.
///
/// Use [`Progress`](crate::progress::Progress) for the completion of a task. A
/// meter without thresholds draws in the progress color; with `low` and `high`
/// it draws its [`MeterLevel`] in the success, warning and danger colors. The
/// level is also announced in the accessible value text, so it never relies on
/// color alone.
///
/// ```ignore
/// Meter::new("memory")
///     .value(3.1)
///     .max(4.)
///     .high(3.)
///     .optimum(0.)
///     .value_text("3.1 of 4 GB")
///     .accessibility_label("Memory")
/// ```
#[derive(IntoElement)]
pub struct Meter {
    id: ElementId,
    style: crate::lazy_style::LazyStyle,
    value: f64,
    min: f64,
    max: f64,
    low: Option<f64>,
    high: Option<f64>,
    optimum: Option<f64>,
    value_text: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    size: Size,
}

impl Meter {
    /// Create a meter over `0.0..=1.0`.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: crate::lazy_style::LazyStyle::default(),
            value: 0.,
            min: 0.,
            max: 1.,
            low: None,
            high: None,
            optimum: None,
            value_text: None,
            accessibility_label: None,
            size: Size::default(),
        }
    }

    /// Set the measured value. It is clamped to the range when drawn.
    pub fn value(mut self, value: f64) -> Self {
        self.value = value;
        self
    }

    /// Set the lower bound of the range, `0.0` by default.
    pub fn min(mut self, min: f64) -> Self {
        self.min = min;
        self
    }

    /// Set the upper bound of the range, `1.0` by default.
    pub fn max(mut self, max: f64) -> Self {
        self.max = max;
        self
    }

    /// Values below this are in the low part of the range.
    pub fn low(mut self, low: f64) -> Self {
        self.low = Some(low);
        self
    }

    /// Values above this are in the high part of the range.
    pub fn high(mut self, high: f64) -> Self {
        self.high = Some(high);
        self
    }

    /// The preferred value: its part of the range is [`MeterLevel::Optimal`].
    /// Without it, the middle part is preferred.
    pub fn optimum(mut self, optimum: f64) -> Self {
        self.optimum = Some(optimum);
        self
    }

    /// Set the text announced for the value, such as `"3.1 of 4 GB"`.
    ///
    /// Defaults to the percentage of the range.
    pub fn value_text(mut self, text: impl Into<SharedString>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    /// Set the accessible name of the meter.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// The level of the current value, as the meter draws it.
    pub fn level(&self) -> MeterLevel {
        meter_level(
            self.value,
            self.min,
            self.max,
            self.low,
            self.high,
            self.optimum,
        )
    }

    fn ratio(&self) -> f32 {
        let span = self.max - self.min;
        if span.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || !self.value.is_finite() {
            return 0.;
        }
        ((self.value - self.min) / span).clamp(0., 1.) as f32
    }
}

/// The region of `value` following the HTML `<meter>` algorithm.
pub(crate) fn meter_level(
    value: f64,
    min: f64,
    max: f64,
    low: Option<f64>,
    high: Option<f64>,
    optimum: Option<f64>,
) -> MeterLevel {
    if low.is_none() && high.is_none() {
        return MeterLevel::Optimal;
    }
    let (min, max) = if max < min { (min, min) } else { (min, max) };
    let clamp = |v: f64| v.clamp(min, max);
    let value = clamp(value);
    let low = clamp(low.unwrap_or(min));
    let high = clamp(high.unwrap_or(max)).max(low);
    let optimum = clamp(optimum.unwrap_or((min + max) / 2.));

    if optimum < low {
        if value <= low {
            MeterLevel::Optimal
        } else if value <= high {
            MeterLevel::Suboptimal
        } else {
            MeterLevel::Critical
        }
    } else if optimum > high {
        if value >= high {
            MeterLevel::Optimal
        } else if value >= low {
            MeterLevel::Suboptimal
        } else {
            MeterLevel::Critical
        }
    } else if value < low || value > high {
        MeterLevel::Suboptimal
    } else {
        MeterLevel::Optimal
    }
}

impl Styled for Meter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Meter {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Meter {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let thresholds = self.low.is_some() || self.high.is_some();
        let level = self.level();
        let ratio = self.ratio();
        let fill: Background = match (thresholds, level) {
            (false, _) => theme.tokens.progress_bar.into(),
            (true, MeterLevel::Optimal) => theme.success.into(),
            (true, MeterLevel::Suboptimal) => theme.warning.into(),
            (true, MeterLevel::Critical) => theme.danger.into(),
        };
        let (height, pill_radius) = match self.size {
            Size::XSmall => (px(4.), px(2.)),
            Size::Small => (px(6.), px(3.)),
            Size::Medium => (px(8.), px(4.)),
            Size::Large => (px(10.), px(5.)),
            Size::Size(size) => (size, size / 2.),
        };
        let radius = if theme.radius.is_zero() {
            px(0.)
        } else {
            pill_radius
        };
        let percent = (ratio * 100.).round();
        let level_text = match (thresholds, level) {
            (false, _) | (true, MeterLevel::Optimal) => None,
            (true, MeterLevel::Suboptimal) => Some("high"),
            (true, MeterLevel::Critical) => Some("critical"),
        };
        let value_text: SharedString = match (self.value_text, level_text) {
            (Some(text), Some(level)) => format!("{text}, {level}").into(),
            (Some(text), None) => text,
            (None, Some(level)) => format!("{percent}%, {level}").into(),
            (None, None) => format!("{percent}%").into(),
        };

        div()
            .id(self.id)
            .role(Role::Meter)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .aria_min_numeric_value(self.min)
            .aria_max_numeric_value(self.max)
            .aria_numeric_value(self.value.clamp(self.min, self.max.max(self.min)))
            .when_some(level_text, |this, level| this.aria_description(level))
            .aria_value(value_text)
            .relative()
            .w_full()
            .h(height)
            .rounded(radius)
            .bg(fill.opacity(0.2))
            .overflow_hidden()
            .refine_style(&self.style)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .inset_s(px(0.), cx)
                    .h_full()
                    .rounded(radius)
                    .bg(fill)
                    .w(relative(ratio)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_meter_builder() {
        let meter = Meter::new("disk")
            .value(70.)
            .min(0.)
            .max(100.)
            .low(25.)
            .high(80.)
            .optimum(0.)
            .value_text("70 of 100 GB")
            .accessibility_label("Disk");
        assert_eq!(meter.ratio(), 0.7);
        assert_eq!(meter.level(), MeterLevel::Suboptimal);
        assert_eq!(meter.value_text.as_deref(), Some("70 of 100 GB"));
        assert_eq!(meter.accessibility_label.as_deref(), Some("Disk"));
    }

    #[test]
    fn levels_follow_the_html_meter_regions() {
        let level = |value| meter_level(value, 0., 100., Some(25.), Some(75.), Some(0.));
        assert_eq!(level(10.), MeterLevel::Optimal);
        assert_eq!(level(50.), MeterLevel::Suboptimal);
        assert_eq!(level(90.), MeterLevel::Critical);

        let battery = |value| meter_level(value, 0., 100., Some(20.), Some(60.), Some(100.));
        assert_eq!(battery(90.), MeterLevel::Optimal);
        assert_eq!(battery(40.), MeterLevel::Suboptimal);
        assert_eq!(battery(10.), MeterLevel::Critical);

        let middle = |value| meter_level(value, 0., 100., Some(30.), Some(70.), None);
        assert_eq!(middle(50.), MeterLevel::Optimal);
        assert_eq!(middle(10.), MeterLevel::Suboptimal);
        assert_eq!(middle(95.), MeterLevel::Suboptimal);

        assert_eq!(
            meter_level(5., 0., 1., None, None, None),
            MeterLevel::Optimal
        );
    }

    #[test]
    fn ratio_handles_empty_and_reversed_ranges() {
        assert_eq!(Meter::new("a").value(3.).min(5.).max(5.).ratio(), 0.);
        assert_eq!(Meter::new("b").value(f64::NAN).ratio(), 0.);
        assert_eq!(Meter::new("c").value(2.).ratio(), 1.);
        assert_eq!(Meter::new("d").value(-1.).ratio(), 0.);
    }
}
