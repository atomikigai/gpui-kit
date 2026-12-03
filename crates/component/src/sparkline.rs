//! A word-sized line chart of recent values.

use std::sync::Arc;

use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement, PathBuilder,
    Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled, Window, canvas, div, point, prelude::FluentBuilder, px,
};

use crate::{ActiveTheme, Sizable, Size, StyledExt};

/// A small line chart without axes, for the trend of a value next to it: frame
/// times, CPU load, request rate.
///
/// Values are drawn left to right, oldest first. Non-finite values leave a gap.
/// The vertical range defaults to the values' own minimum and maximum; set
/// [`Sparkline::range`] to compare several sparklines on one scale.
///
/// ```ignore
/// Sparkline::new("fps", frame_times.clone())
///     .range(0., 33.3)
///     .fill(true)
///     .accessibility_label("Frame time")
/// ```
#[derive(IntoElement)]
pub struct Sparkline {
    id: ElementId,
    style: crate::lazy_style::LazyStyle,
    values: Arc<[f32]>,
    range: Option<(f32, f32)>,
    color: Option<Hsla>,
    fill: bool,
    stroke_width: Pixels,
    accessibility_label: Option<SharedString>,
    size: Size,
}

impl Sparkline {
    /// Create a sparkline of `values`, oldest first.
    ///
    /// Pass an `Arc<[f32]>` to share a history buffer without copying it.
    pub fn new(id: impl Into<ElementId>, values: impl Into<Arc<[f32]>>) -> Self {
        Self {
            id: id.into(),
            style: crate::lazy_style::LazyStyle::default(),
            values: values.into(),
            range: None,
            color: None,
            fill: false,
            stroke_width: px(1.5),
            accessibility_label: None,
            size: Size::default(),
        }
    }

    /// Fix the vertical range instead of fitting it to the values.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.range = Some((min, max));
        self
    }

    /// Set the line color, the first chart color by default.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Shade the area under the line.
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    /// Set the line width, 1.5 px by default.
    pub fn stroke_width(mut self, width: impl Into<Pixels>) -> Self {
        self.stroke_width = width.into();
        self
    }

    /// Set the accessible name. The description announces the latest value
    /// and the range of the values.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    fn value_range(&self) -> Option<(f32, f32)> {
        let (min, max) = self.range.unwrap_or_else(|| {
            self.values
                .iter()
                .filter(|value| value.is_finite())
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), &value| {
                    (min.min(value), max.max(value))
                })
        });
        (min.is_finite() && max.is_finite()).then_some((min, max.max(min)))
    }

    fn summary(&self) -> Option<String> {
        let latest = self.values.iter().rev().find(|value| value.is_finite())?;
        let (min, max) = self
            .values
            .iter()
            .filter(|value| value.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), &value| {
                (min.min(value), max.max(value))
            });
        Some(format!(
            "latest {}, lowest {}, highest {}",
            format_value(*latest),
            format_value(min),
            format_value(max)
        ))
    }
}

fn format_value(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The y of `value` in `bounds`, inset by `inset` so the stroke stays inside.
fn y_of(value: f32, (min, max): (f32, f32), bounds: &Bounds<Pixels>, inset: Pixels) -> Pixels {
    let span = max - min;
    let t = if span > 0. {
        ((value - min) / span).clamp(0., 1.)
    } else {
        0.5
    };
    let height = (bounds.size.height - inset * 2.).max(px(0.));
    bounds.bottom() - inset - height * t
}

fn paint_sparkline(
    bounds: Bounds<Pixels>,
    values: &[f32],
    range: (f32, f32),
    stroke_width: Pixels,
    color: Hsla,
    fill: bool,
    window: &mut Window,
) {
    if values.is_empty() {
        return;
    }
    let inset = stroke_width / 2.;
    let step = if values.len() > 1 {
        (bounds.size.width - inset * 2.) / (values.len() - 1) as f32
    } else {
        px(0.)
    };
    let x_of = |index: usize| bounds.left() + inset + step * index as f32;

    let mut line = PathBuilder::stroke(stroke_width);
    let mut area = fill.then(PathBuilder::fill);
    let mut run_start: Option<usize> = None;
    let mut last = 0;
    let close_area = |area: &mut Option<PathBuilder>, start: usize, end: usize| {
        if let Some(area) = area {
            area.line_to(point(x_of(end), bounds.bottom()));
            area.line_to(point(x_of(start), bounds.bottom()));
            area.close();
        }
    };
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            if let Some(start) = run_start.take() {
                close_area(&mut area, start, last);
            }
            continue;
        }
        let at = point(x_of(index), y_of(value, range, &bounds, inset));
        if run_start.is_none() {
            run_start = Some(index);
            line.move_to(at);
            if let Some(area) = area.as_mut() {
                area.move_to(at);
            }
            if values.len() == 1 {
                // One sample: a flat line across the whole width.
                let end = point(bounds.right() - inset, at.y);
                line.line_to(end);
                if let Some(area) = area.as_mut() {
                    area.line_to(end);
                    area.line_to(point(end.x, bounds.bottom()));
                    area.line_to(point(at.x, bounds.bottom()));
                    area.close();
                }
                break;
            }
        } else {
            line.line_to(at);
            if let Some(area) = area.as_mut() {
                area.line_to(at);
            }
        }
        last = index;
    }
    if values.len() > 1
        && let Some(start) = run_start
    {
        close_area(&mut area, start, last);
    }
    if let Some(area) = area.and_then(|area| area.build().ok()) {
        window.paint_path(area, color.opacity(0.16));
    }
    if let Ok(line) = line.build() {
        window.paint_path(line, color);
    }
}

impl Styled for Sparkline {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Sparkline {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Sparkline {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(cx.theme().chart_1);
        let height = match self.size {
            Size::XSmall => px(16.),
            Size::Small => px(20.),
            Size::Medium => px(24.),
            Size::Large => px(32.),
            Size::Size(size) => size,
        };
        let range = self.value_range();
        let summary = self.summary();
        let values = self.values;
        let (stroke_width, fill) = (self.stroke_width, self.fill);

        div()
            .id(self.id)
            .role(Role::Image)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .when_some(summary, |this, summary| this.aria_description(summary))
            .w_full()
            .h(height)
            .refine_style(&self.style)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        if let Some(range) = range {
                            paint_sparkline(
                                bounds,
                                &values,
                                range,
                                stroke_width,
                                color,
                                fill,
                                window,
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn test_sparkline_builder() {
        let sparkline = Sparkline::new("load", vec![1., 3., f32::NAN, 2.])
            .range(0., 4.)
            .fill(true)
            .stroke_width(px(2.))
            .color(gpui::red())
            .accessibility_label("Load");
        assert_eq!(sparkline.value_range(), Some((0., 4.)));
        assert!(sparkline.fill);
        assert_eq!(sparkline.stroke_width, px(2.));
        assert_eq!(
            sparkline.summary().as_deref(),
            Some("latest 2, lowest 1, highest 3")
        );
    }

    #[test]
    fn range_fits_finite_values_or_is_absent() {
        let fitted = Sparkline::new("a", vec![f32::NAN, 2.5, -1., 4.]);
        assert_eq!(fitted.value_range(), Some((-1., 4.)));
        assert_eq!(Sparkline::new("b", Vec::<f32>::new()).value_range(), None);
        assert_eq!(Sparkline::new("c", vec![f32::NAN]).value_range(), None);
        assert_eq!(
            Sparkline::new("d", vec![1.]).summary().as_deref(),
            Some("latest 1, lowest 1, highest 1")
        );
    }

    #[test]
    fn values_map_into_the_inset_bounds() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(20.)));
        assert_eq!(y_of(0., (0., 10.), &bounds, px(1.)), px(19.));
        assert_eq!(y_of(10., (0., 10.), &bounds, px(1.)), px(1.));
        assert_eq!(y_of(99., (0., 10.), &bounds, px(1.)), px(1.));
        // A flat series sits in the middle.
        assert_eq!(y_of(5., (5., 5.), &bounds, px(0.)), px(10.));
    }
}
