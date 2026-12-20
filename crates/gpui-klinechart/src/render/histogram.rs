use std::ops::Range;

use gpui_kit::{Bounds, Hsla, Window, fill, point, px, size};
use gpui_klinechart_core::{ValueConstraint, ValueProjection};

use crate::style::{Color, HistogramColorMode, HistogramStyle};

use super::conflation::{conflation_bucket_center_index, conflation_iteration_range};
use super::context::{RenderContext, ScalarSlice, to_hsla};

pub(super) fn paint_histogram_series(
    window: &mut Window,
    series: (ScalarSlice<'_>, ValueConstraint, &[Option<Color>]),
    appearance: (&HistogramStyle, (Hsla, Hsla, Hsla)),
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let (values, domain, point_colors) = series;
    let (style, colors) = appearance;
    let baseline = effective_histogram_baseline(style, domain);
    let Some(baseline_y) = projection.value_to_y(baseline) else {
        return;
    };
    if !baseline_y.is_finite() {
        return;
    }
    let Some(time_projection) = ctx.time_projection else {
        return;
    };
    let step = ctx.conflation_step();
    let range = conflation_iteration_range(visible, ctx.model.view_len(), step);
    if range.is_empty() {
        return;
    }
    let store = ctx.model.store();
    let opens = store.opens();
    let closes = store.closes();
    let slot = time_projection.bar_spacing() * step as f64;
    let min_width = if step > 1 { ctx.hairline } else { 1.0 };
    let mut current_bucket = usize::MAX;
    let mut representative: Option<(f64, f64, Hsla)> = None;
    let paint_bucket =
        |window: &mut Window, bucket: usize, representative: Option<(f64, f64, Hsla)>| {
            let Some((_, value, color)) = representative else {
                return;
            };
            let Some(value_y) = projection.value_to_y(value) else {
                return;
            };
            let Some(center_x) =
                time_projection.logical_to_x(conflation_bucket_center_index(bucket, step))
            else {
                return;
            };
            let width = (slot * f64::from(style.width_ratio))
                .max(min_width)
                .min(slot);
            let left = ctx.snap(center_x - width * 0.5);
            let right = ctx.snap(center_x + width * 0.5);
            let (top, height) = histogram_vertical_box(
                value_y,
                baseline_y,
                value,
                baseline,
                ctx.hairline,
                &|value| ctx.snap(value),
            );
            if !left.is_finite()
                || !right.is_finite()
                || !top.is_finite()
                || !height.is_finite()
                || right <= left
            {
                return;
            }
            window.paint_quad(fill(
                Bounds::new(
                    point(px(left as f32), px(top as f32)),
                    size(px((right - left) as f32), px(height as f32)),
                ),
                color,
            ));
        };
    ctx.model
        .for_each_source_index_in_view(range, |view_index, source_index| {
            let bucket = view_index / step;
            if bucket != current_bucket {
                if current_bucket != usize::MAX {
                    paint_bucket(window, current_bucket, representative.take());
                }
                current_bucket = bucket;
                representative = None;
            }
            let Some((series_index, value)) = values.get_with_series_index(source_index) else {
                return;
            };
            if !value.is_finite() || !histogram_value_allowed(domain, value) {
                return;
            }
            let override_color = point_colors.get(series_index).copied().flatten();
            let bar_dir = opens
                .get(source_index)
                .zip(closes.get(source_index))
                .map(|(&open, &close)| (open, close));
            let color = resolve_histogram_bar_color(
                style.color_mode,
                value,
                baseline,
                override_color,
                bar_dir,
                colors,
            );
            representative = histogram_bucket_winner(representative, value, baseline, color);
        });
    if current_bucket != usize::MAX {
        paint_bucket(window, current_bucket, representative);
    }
}

fn resolve_histogram_bar_color(
    mode: HistogramColorMode,
    value: f64,
    baseline: f64,
    override_color: Option<Color>,
    bar_open_close: Option<(f64, f64)>,
    colors: (Hsla, Hsla, Hsla),
) -> Hsla {
    if let Some(color) = override_color {
        return to_hsla(color);
    }
    let (positive_color, negative_color, neutral_color) = colors;
    match mode {
        HistogramColorMode::ByBarDirection => {
            if let Some((open, close)) = bar_open_close {
                if close > open {
                    positive_color
                } else if close < open {
                    negative_color
                } else {
                    neutral_color
                }
            } else if value > baseline {
                positive_color
            } else if value < baseline {
                negative_color
            } else {
                neutral_color
            }
        }
        HistogramColorMode::ByBaseline => {
            if value > baseline {
                positive_color
            } else if value < baseline {
                negative_color
            } else {
                neutral_color
            }
        }
    }
}

fn histogram_bucket_winner(
    current: Option<(f64, f64, Hsla)>,
    value: f64,
    baseline: f64,
    color: Hsla,
) -> Option<(f64, f64, Hsla)> {
    let deviation = (value - baseline).abs();
    if !deviation.is_finite() {
        return current;
    }
    match current {
        Some((best_deviation, _, _)) if deviation <= best_deviation => current,
        _ => Some((deviation, value, color)),
    }
}

fn effective_histogram_baseline(style: &HistogramStyle, constraint: ValueConstraint) -> f64 {
    if constraint == ValueConstraint::NonNegative {
        style.baseline.max(0.0)
    } else {
        style.baseline
    }
}

fn histogram_value_allowed(constraint: ValueConstraint, value: f64) -> bool {
    if constraint == ValueConstraint::NonNegative {
        value >= 0.0
    } else {
        true
    }
}

fn histogram_vertical_box(
    value_y: f64,
    baseline_y: f64,
    value: f64,
    baseline: f64,
    hairline: f64,
    snap: &impl Fn(f64) -> f64,
) -> (f64, f64) {
    let top = snap(value_y.min(baseline_y));
    let bottom = snap(value_y.max(baseline_y));
    let height = bottom - top;
    if height >= hairline {
        (top, height)
    } else if value >= baseline {
        (bottom - hairline, hairline)
    } else {
        (top, hairline)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        effective_histogram_baseline, histogram_bucket_winner, histogram_value_allowed,
        histogram_vertical_box, resolve_histogram_bar_color,
    };
    use crate::render::context::to_hsla;
    use crate::style::{Color, HistogramColorMode, HistogramStyle};
    use gpui_klinechart_core::ValueConstraint;

    #[test]
    fn non_negative_histogram_rejects_negative_values_and_baseline() {
        assert!(!histogram_value_allowed(ValueConstraint::NonNegative, -0.1));
        assert!(histogram_value_allowed(ValueConstraint::NonNegative, 0.0));
        assert!(histogram_value_allowed(ValueConstraint::Any, -0.1));

        let style = HistogramStyle {
            baseline: -5.0,
            ..HistogramStyle::default()
        };
        assert_eq!(
            effective_histogram_baseline(&style, ValueConstraint::NonNegative),
            0.0
        );
        assert_eq!(
            effective_histogram_baseline(&style, ValueConstraint::Any),
            -5.0
        );
    }

    #[test]
    fn zero_height_histogram_bars_extend_upward_from_baseline() {
        let snap = |value: f64| value.round();
        assert_eq!(
            histogram_vertical_box(100.0, 100.0, 0.0, 0.0, 1.0, &snap),
            (99.0, 1.0)
        );
        assert_eq!(
            histogram_vertical_box(99.6, 100.0, 0.1, 0.0, 1.0, &snap),
            (99.0, 1.0)
        );
        assert_eq!(
            histogram_vertical_box(100.4, 100.0, -0.1, 0.0, 1.0, &snap),
            (100.0, 1.0)
        );
        assert_eq!(
            histogram_vertical_box(80.0, 100.0, 10.0, 0.0, 1.0, &snap),
            (80.0, 20.0)
        );
    }

    #[test]
    fn histogram_bucket_winner_picks_largest_deviation_and_preserves_color() {
        let pos = to_hsla(Color::rgb(0x22, 0xc5, 0x5e));
        let neg = to_hsla(Color::rgb(0xef, 0x44, 0x44));
        let custom = to_hsla(Color::rgb(0x38, 0xbd, 0xf8));

        let winner = histogram_bucket_winner(None, -2.0, 0.0, neg);
        let winner = histogram_bucket_winner(winner, 3.0, 0.0, custom);
        let winner = histogram_bucket_winner(winner, -1.0, 0.0, neg);
        assert_eq!(winner, Some((3.0, 3.0, custom)));
        assert_eq!(
            histogram_bucket_winner(Some((3.0, 3.0, custom)), -3.0, 0.0, neg),
            Some((3.0, 3.0, custom))
        );
        let winner = histogram_bucket_winner(None, 0.0, 10.0, pos);
        let winner = histogram_bucket_winner(winner, 12.0, 10.0, neg);
        assert_eq!(winner, Some((10.0, 0.0, pos)));
        assert_eq!(histogram_bucket_winner(None, f64::NAN, 0.0, pos), None);
    }

    #[test]
    fn histogram_color_resolution_respects_override_then_mode() {
        let pos = to_hsla(Color::rgb(0x22, 0xc5, 0x5e));
        let neg = to_hsla(Color::rgb(0xef, 0x44, 0x44));
        let neu = to_hsla(Color::rgb(0x94, 0xa3, 0xb8));
        let custom = Color::rgb(0xf5, 0x9e, 0x0b);
        let colors = (pos, neg, neu);

        // Per-point color overrides both ByBarDirection and ByBaseline.
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBarDirection,
                100.0,
                0.0,
                Some(custom),
                Some((10.0, 9.0)),
                colors,
            ),
            to_hsla(custom)
        );
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBaseline,
                -5.0,
                0.0,
                Some(custom),
                None,
                colors,
            ),
            to_hsla(custom)
        );

        // ByBarDirection uses close vs open when bar exists, else falls back to baseline.
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBarDirection,
                100.0,
                0.0,
                None,
                Some((10.0, 11.0)),
                colors,
            ),
            pos
        );
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBarDirection,
                100.0,
                0.0,
                None,
                Some((10.0, 9.0)),
                colors,
            ),
            neg
        );
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBarDirection,
                100.0,
                0.0,
                None,
                Some((10.0, 10.0)),
                colors,
            ),
            neu
        );
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBarDirection,
                -2.0,
                0.0,
                None,
                None,
                colors,
            ),
            neg
        );

        // ByBaseline ignores bar direction.
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBaseline,
                100.0,
                0.0,
                None,
                Some((10.0, 9.0)),
                colors,
            ),
            pos
        );
        assert_eq!(
            resolve_histogram_bar_color(
                HistogramColorMode::ByBaseline,
                0.0,
                0.0,
                None,
                Some((10.0, 11.0)),
                colors,
            ),
            neu
        );
    }
}
