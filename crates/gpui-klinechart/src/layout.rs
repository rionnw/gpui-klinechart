//! Shared plot-layout geometry for rendering and hit testing.
//!
//! Both the renderer and interaction runtime derive the plot rectangle and
//! vertical pane split from this single set of pure functions so painted
//! rectangles and hit zones cannot drift apart.

use std::ops::Range;

use gpui_kit::{Bounds, Pixels};
use gpui_klinechart_core::{ChartModel, ValueScaleMode};

use crate::pane::{PaneAxis, PaneId};

/// Post-layout chart geometry snapshot.
///
/// `container_bounds` is in GPUI **window coordinates**; all sub-region
/// rectangles (`plot_bounds`, `value_axis_bounds`, `left_value_axis_bounds`,
/// `time_axis_bounds`, `pane_rects`) are in **chart-local coordinates**
/// relative to `container_bounds.origin`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ChartLayoutMetrics {
    /// Root chart container bounds in GPUI window coordinates.
    pub container_bounds: Bounds<Pixels>,
    /// Combined plot area across all panes in chart-local coordinates.
    pub plot_bounds: Bounds<Pixels>,
    /// Right value-axis strip in chart-local coordinates (`None` when hidden).
    pub value_axis_bounds: Option<Bounds<Pixels>>,
    /// Left value-axis strip in chart-local coordinates (`None` when hidden or unused).
    pub left_value_axis_bounds: Option<Bounds<Pixels>>,
    /// Bottom time-axis strip in chart-local coordinates (`None` when hidden).
    pub time_axis_bounds: Option<Bounds<Pixels>>,
    /// Per-pane plot rectangles in visual top-to-bottom order in chart-local coordinates.
    pub pane_rects: Vec<(PaneId, Bounds<Pixels>)>,
}

impl ChartLayoutMetrics {
    /// Returns the chart-local plot rectangle for `pane`, if present.
    #[must_use]
    pub fn pane_rect(&self, pane: &PaneId) -> Option<Bounds<Pixels>> {
        self.pane_rects
            .iter()
            .find(|(id, _)| id == pane)
            .map(|(_, bounds)| *bounds)
    }
}

/// Largest power-of-two bucket step used for extremely dense data.
const MAX_CONFLATION_STEP: usize = 1 << 30;
/// Maximum number of edge intervals inspected when inferring nominal bar step.
const EDGE_STEP_SAMPLE_INTERVALS: usize = 16;

/// Returns the power-of-two bucket step for the current horizontal density.
///
/// Returns `1` when one bar spans at least one physical pixel (or inputs are
/// invalid); otherwise returns the smallest power of two whose bucket width
/// reaches one physical pixel (`bar_spacing * scale_factor * step >= 1`).
pub(crate) fn conflation_step(bar_spacing: f64, scale_factor: f64) -> usize {
    let physical = bar_spacing * scale_factor;
    if !physical.is_finite() || physical <= 0.0 || physical >= 1.0 {
        return 1;
    }
    let mut step = 2usize;
    while physical * (step as f64) < 1.0 && step < MAX_CONFLATION_STEP {
        step <<= 1;
    }
    step
}

/// Expands `visible` to complete global conflation buckets clamped to
/// `view_len`.
pub(crate) fn conflation_iteration_range(
    visible: Range<usize>,
    view_len: usize,
    step: usize,
) -> Range<usize> {
    let step = step.max(1);
    let end = visible.end.min(view_len);
    let start = visible.start.min(end);
    if start >= end {
        return start..start;
    }
    let first_bucket = start / step;
    let last_bucket = (end - 1) / step;
    let aligned_start = first_bucket.saturating_mul(step).min(view_len);
    let aligned_end = last_bucket
        .saturating_mul(step)
        .saturating_add(step)
        .min(view_len);
    aligned_start..aligned_end.max(aligned_start)
}

/// Infers nominal `(head_step, tail_step)` intervals in timestamp units from up
/// to 16 adjacent intervals at each end of the active view timeline, taking the
/// minimum strictly positive delta so weekend or overnight gaps do not inflate
/// extrapolation past empty regions.
pub(crate) fn infer_view_edge_steps(model: &ChartModel) -> (Option<i64>, Option<i64>) {
    let view_len = model.view_len();
    if view_len < 2 {
        return (None, None);
    }
    let intervals = view_len - 1;
    let mut head_step = i64::MAX;
    for i in 0..intervals.min(EDGE_STEP_SAMPLE_INTERVALS) {
        if let (Some(t0), Some(t1)) = (model.view_timestamp(i), model.view_timestamp(i + 1)) {
            let dt = t1.saturating_sub(t0);
            if dt > 0 && dt < head_step {
                head_step = dt;
            }
        }
    }
    let mut tail_step = i64::MAX;
    for i in intervals.saturating_sub(EDGE_STEP_SAMPLE_INTERVALS)..intervals {
        if let (Some(t0), Some(t1)) = (model.view_timestamp(i), model.view_timestamp(i + 1)) {
            let dt = t1.saturating_sub(t0);
            if dt > 0 && dt < tail_step {
                tail_step = dt;
            }
        }
    }
    (
        (head_step != i64::MAX && head_step > 0).then_some(head_step),
        (tail_step != i64::MAX && tail_step > 0).then_some(tail_step),
    )
}

/// Minimum dynamic right value-axis width (logical pixels).
pub(crate) const MIN_VALUE_AXIS_WIDTH: f64 = 58.0;
/// Maximum dynamic right value-axis width (logical pixels).
pub(crate) const MAX_VALUE_AXIS_WIDTH: f64 = 152.0;
/// Default right value-axis width before the first text measurement pass.
pub(crate) const DEFAULT_VALUE_AXIS_WIDTH: f64 = 64.0;
/// Quantization step for dynamic value-axis width so realtime ticks do not
/// jitter the plot width.
pub(crate) const VALUE_AXIS_WIDTH_STEP: f64 = 8.0;
/// Shrink hysteresis preventing dynamic value-axis width from oscillating
/// between adjacent quantization buckets on small value fluctuations.
pub(crate) const VALUE_AXIS_SHRINK_HYSTERESIS: f64 = VALUE_AXIS_WIDTH_STEP * 2.0;
/// Total horizontal padding added around the widest value-axis label.
pub(crate) const VALUE_AXIS_HORIZONTAL_PAD: f64 = 18.0;
/// Pointer hit radius around a pane separator (logical pixels, total 16px band).
pub(crate) const PANE_SEPARATOR_HIT_RADIUS: f64 = 8.0;
/// Rendered logical height of a hovered or actively dragged inter-pane separator.
pub(crate) const PANE_SEPARATOR_HOVER_THICKNESS: f64 = 4.0;
/// Default weight of a subpane relative to the main pane.
pub(crate) const DEFAULT_SUBPANE_WEIGHT: f64 = 0.28;
/// Minimum rendered height of any pane when dragging separators.
pub(crate) const MIN_PANE_HEIGHT: f64 = 48.0;

/// Vertical rectangle of one pane inside the plot stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneRect {
    pub top: f64,
    pub height: f64,
}

impl PaneRect {
    pub(crate) fn bottom(self) -> f64 {
        self.top + self.height
    }
}

/// Quantizes measured maximum axis-label width upward in `8px` steps (clamped
/// to `MIN_VALUE_AXIS_WIDTH..=MAX_VALUE_AXIS_WIDTH`), matching Lightweight
/// Charts so realtime value updates never jitter layout.
pub(crate) fn quantize_value_axis_width(max_text_width: f64) -> f64 {
    if !max_text_width.is_finite() || max_text_width <= 0.0 {
        return DEFAULT_VALUE_AXIS_WIDTH;
    }
    let raw = (max_text_width + VALUE_AXIS_HORIZONTAL_PAD).clamp(MIN_VALUE_AXIS_WIDTH, 148.0);
    ((raw / VALUE_AXIS_WIDTH_STEP).ceil() * VALUE_AXIS_WIDTH_STEP)
        .clamp(MIN_VALUE_AXIS_WIDTH, MAX_VALUE_AXIS_WIDTH)
}

/// Applies asymmetric hysteresis to a newly measured value-axis width: grows
/// immediately to avoid clipping labels, and shrinks only when at least
/// [`VALUE_AXIS_SHRINK_HYSTERESIS`] narrower than `current`.
pub(crate) fn stabilize_value_axis_width(current: f64, measured: f64) -> f64 {
    if !measured.is_finite() || measured <= 0.0 {
        return current;
    }
    if !current.is_finite() || current <= 0.0 {
        return measured;
    }
    if measured > current || measured + VALUE_AXIS_SHRINK_HYSTERESIS <= current {
        measured
    } else {
        current
    }
}

/// Computes compact bottom time-axis height from the active small font size
/// (`26px` at `11.5px` font, matching Lightweight Charts).
pub(crate) fn time_axis_height(font_size: f32) -> f64 {
    let fs = if font_size.is_finite() && font_size > 0.0 {
        f64::from(font_size)
    } else {
        11.5
    };
    (fs + 14.5).round().clamp(22.0, 32.0)
}

/// Computes the total plot stack `(x, y, width, height)` with optional left
/// and right value-axis strips filling the canvas bounds with no outer
/// dead-zone padding.
pub(crate) fn plot_area_for_dual_layout(
    width: f64,
    height: f64,
    left_axis_width: f64,
    right_axis_width: f64,
    time_height: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !width.is_finite()
        || !height.is_finite()
        || !left_axis_width.is_finite()
        || !right_axis_width.is_finite()
        || !time_height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || left_axis_width < 0.0
        || right_axis_width < 0.0
        || time_height < 0.0
    {
        return None;
    }
    let plot_w = width - left_axis_width - right_axis_width;
    let plot_h = height - time_height;
    if plot_w <= 0.0 || plot_h <= 0.0 {
        return None;
    }
    Some((left_axis_width, 0.0, plot_w, plot_h))
}

/// Computes the total plot stack `(x, y, width, height)` filling the canvas
/// bounds with no left axis and no outer dead-zone padding.
#[cfg(test)]
pub(crate) fn plot_area_for_layout(
    width: f64,
    height: f64,
    axis_width: f64,
    time_height: f64,
) -> Option<(f64, f64, f64, f64)> {
    plot_area_for_dual_layout(width, height, 0.0, axis_width, time_height)
}

/// Computes the plot stack using default axis dimensions.
#[cfg(test)]
pub(crate) fn plot_area_for_size(width: f64, height: f64) -> Option<(f64, f64, f64, f64)> {
    plot_area_for_layout(
        width,
        height,
        DEFAULT_VALUE_AXIS_WIDTH,
        time_axis_height(11.5),
    )
}

/// Reserves a bottom pixel inset inside non-negative linear panes so the `0`
/// baseline tick and label sit cleanly above the pane separator without being
/// clipped or emitting negative ticks.
pub(crate) fn non_negative_bottom_inset(
    non_negative: bool,
    inverted: bool,
    mode: ValueScaleMode,
    scale_min: f64,
    pane_height: f64,
    font_size: f32,
) -> f64 {
    if !non_negative
        || inverted
        || mode != ValueScaleMode::Linear
        || !scale_min.is_finite()
        || !(0.0..=1e-12).contains(&scale_min)
        || !pane_height.is_finite()
    {
        return 0.0;
    }
    let desired = (f64::from(font_size.max(1.0)) * 0.5 + 3.0).ceil().max(8.0);
    if pane_height > desired * 3.0 {
        desired
    } else {
        0.0
    }
}

/// Returns `(effective_projection_height, bottom_inset)` for one pane,
/// shrinking the vertical scale height by [`non_negative_bottom_inset`] so the
/// `0` tick stays visible above the bottom separator.
pub(crate) fn pane_effective_height(
    rect_height: f64,
    non_negative: bool,
    inverted: bool,
    mode: ValueScaleMode,
    scale_min: f64,
    font_size: f32,
) -> (f64, f64) {
    let inset = non_negative_bottom_inset(
        non_negative,
        inverted,
        mode,
        scale_min,
        rect_height,
        font_size,
    );
    ((rect_height - inset).max(0.0), inset)
}

pub(crate) fn sanitize_weight(weight: f64) -> f64 {
    if weight.is_finite() && weight > 0.0 {
        weight
    } else {
        1.0
    }
}

fn pane_weight_at(panes: &[PaneAxis], index: usize) -> f64 {
    panes
        .get(index)
        .map(|axis| sanitize_weight(axis.weight))
        .unwrap_or(1.0)
}

fn total_pane_weight(panes: &[PaneAxis]) -> f64 {
    let total = panes
        .iter()
        .map(|axis| sanitize_weight(axis.weight))
        .sum::<f64>();
    if total.is_finite() && total > 0.0 {
        total
    } else {
        panes.len().max(1) as f64
    }
}

/// Visits pane rectangles in visual top-to-bottom order; returning `false`
/// stops iteration.
fn visit_pane_rects(
    stack_top: f64,
    stack_height: f64,
    panes: &[PaneAxis],
    mut visit: impl FnMut(usize, PaneRect) -> bool,
) {
    let count = panes.len();
    if count == 0 {
        return;
    }
    let total = total_pane_weight(panes);
    let mut top = stack_top;
    let mut used = 0.0;
    for index in 0..count {
        let weight = pane_weight_at(panes, index);
        let height = if index + 1 == count {
            (stack_height - used).max(0.0)
        } else {
            stack_height * (weight / total)
        };
        let rect = PaneRect { top, height };
        if !visit(index, rect) {
            break;
        }
        top += height;
        used += height;
    }
}

/// Splits a total plot stack height into vertical pane rectangles by weight,
/// reusing caller-owned `out`.
pub(crate) fn pane_rects_into(
    stack_top: f64,
    stack_height: f64,
    panes: &[PaneAxis],
    out: &mut Vec<PaneRect>,
) {
    out.clear();
    out.reserve(panes.len());
    visit_pane_rects(stack_top, stack_height, panes, |_, rect| {
        out.push(rect);
        true
    });
}

/// Splits a total plot stack height into vertical pane rectangles by weight.
pub(crate) fn pane_rects(stack_top: f64, stack_height: f64, panes: &[PaneAxis]) -> Vec<PaneRect> {
    let mut rects = Vec::new();
    pane_rects_into(stack_top, stack_height, panes, &mut rects);
    rects
}

/// Computes one pane rectangle without allocating a layout vector.
pub(crate) fn pane_rect_at(
    stack_top: f64,
    stack_height: f64,
    panes: &[PaneAxis],
    target: usize,
) -> Option<PaneRect> {
    let mut result = None;
    visit_pane_rects(stack_top, stack_height, panes, |index, rect| {
        if index == target {
            result = Some(rect);
            false
        } else {
            true
        }
    });
    result
}

/// Returns the pane index containing `y` without allocating.
pub(crate) fn pane_index_at_y(
    stack_top: f64,
    stack_height: f64,
    panes: &[PaneAxis],
    y: f64,
) -> Option<usize> {
    let count = panes.len();
    let mut result = None;
    visit_pane_rects(stack_top, stack_height, panes, |index, rect| {
        let last = index + 1 == count;
        let inside = y >= rect.top
            && if last {
                y <= rect.bottom()
            } else {
                y < rect.bottom()
            };
        if inside {
            result = Some(index);
            false
        } else {
            true
        }
    });
    result
}

/// Returns the nearest upper-pane boundary index within `hit_radius` of `y`
/// without allocating.
pub(crate) fn separator_index_at_y(
    stack_top: f64,
    stack_height: f64,
    panes: &[PaneAxis],
    y: f64,
    hit_radius: f64,
) -> Option<usize> {
    let count = panes.len();
    if count < 2 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    visit_pane_rects(stack_top, stack_height, panes, |index, rect| {
        if index + 1 >= count {
            return false;
        }
        let dist = (y - rect.bottom()).abs();
        if dist <= hit_radius && best.is_none_or(|(_, best_dist)| dist < best_dist) {
            best = Some((index, dist));
        }
        true
    });
    best.map(|(index, _)| index)
}

/// Projects `timestamp` onto horizontal screen coordinates using a sorted
/// view-timestamp slice and precomputed `(head_step, tail_step)` edge steps.
///
/// Exact match -> bar center, interior -> linear interpolation, exterior ->
/// linear extrapolation from the nearest edge pair.
pub(crate) fn timestamp_to_screen_x_in_slice(
    timestamps: &[i64],
    edge_steps: (Option<i64>, Option<i64>),
    time_projection: &gpui_klinechart_core::TimeProjection,
    timestamp: i64,
) -> Option<f64> {
    let len = timestamps.len();
    if len == 0 {
        return None;
    }
    let lb = timestamps.partition_point(|&ts| ts < timestamp);
    if lb < len && timestamps[lb] == timestamp {
        return time_projection.bar_center_x(lb);
    }
    if lb > 0 && lb < len {
        let t0 = timestamps[lb - 1];
        let t1 = timestamps[lb];
        let dt = (t1 as i128 - t0 as i128) as f64;
        if dt > 0.0 {
            let frac = (timestamp as i128 - t0 as i128) as f64 / dt;
            return time_projection.logical_to_x((lb - 1) as f64 + frac);
        }
        return time_projection.bar_center_x(lb);
    }
    if len < 2 {
        return None;
    }
    if lb == 0 {
        let t0 = timestamps[0];
        let step = edge_steps.0?;
        let offset = (timestamp as i128 - t0 as i128) as f64 / step as f64;
        return time_projection.logical_to_x(offset);
    }
    let last = len - 1;
    let t1 = timestamps[last];
    let step = edge_steps.1?;
    let offset = (timestamp as i128 - t1 as i128) as f64 / step as f64;
    time_projection.logical_to_x(last as f64 + offset)
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_VALUE_AXIS_WIDTH, MAX_VALUE_AXIS_WIDTH, MIN_VALUE_AXIS_WIDTH, PaneRect,
        non_negative_bottom_inset, pane_index_at_y, pane_rect_at, pane_rects, plot_area_for_layout,
        plot_area_for_size, quantize_value_axis_width, separator_index_at_y, time_axis_height,
    };
    use crate::pane::{PaneAxis, PaneId};
    use gpui_klinechart_core::{ValueScale, ValueScaleMode};

    fn pane(id: PaneId, weight: f64) -> PaneAxis {
        PaneAxis::new(
            id,
            ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0).unwrap(),
            weight,
        )
    }

    #[test]
    fn plot_area_requires_positive_usable_space() {
        assert!(plot_area_for_size(0.0, 600.0).is_none());
        assert!(plot_area_for_size(800.0, 0.0).is_none());
        assert!(plot_area_for_size(f64::NAN, 600.0).is_none());
        assert!(plot_area_for_layout(60.0, 600.0, 64.0, 26.0).is_none());
        assert!(plot_area_for_layout(800.0, 24.0, 64.0, 26.0).is_none());
        let (x, y, w, h) = plot_area_for_size(800.0, 600.0).unwrap();
        assert_eq!((x, y), (0.0, 0.0));
        assert_eq!((w, h), (800.0 - DEFAULT_VALUE_AXIS_WIDTH, 600.0 - 26.0));
    }

    #[test]
    fn dynamic_axis_helpers_match_lwc_quantization_and_zero_inset() {
        assert_eq!(quantize_value_axis_width(0.0), DEFAULT_VALUE_AXIS_WIDTH);
        assert_eq!(
            quantize_value_axis_width(f64::NAN),
            DEFAULT_VALUE_AXIS_WIDTH
        );
        assert_eq!(quantize_value_axis_width(30.0), 64.0);
        assert_eq!(quantize_value_axis_width(48.0), 72.0);
        assert_eq!(quantize_value_axis_width(200.0), MAX_VALUE_AXIS_WIDTH);
        assert!(quantize_value_axis_width(10.0) >= MIN_VALUE_AXIS_WIDTH);

        // Stabilizer grows immediately, holds within 16px shrink hysteresis, and shrinks beyond it.
        assert_eq!(super::stabilize_value_axis_width(64.0, 72.0), 72.0);
        assert_eq!(super::stabilize_value_axis_width(80.0, 72.0), 80.0);
        assert_eq!(super::stabilize_value_axis_width(80.0, 64.0), 64.0);
        assert_eq!(super::stabilize_value_axis_width(80.0, f64::NAN), 80.0);
        assert_eq!(super::stabilize_value_axis_width(80.0, 0.0), 80.0);
        assert_eq!(super::stabilize_value_axis_width(0.0, 72.0), 72.0);

        assert_eq!(time_axis_height(11.5), 26.0);
        assert_eq!(time_axis_height(2.0), 22.0);
        assert_eq!(time_axis_height(30.0), 32.0);

        assert_eq!(
            non_negative_bottom_inset(true, false, ValueScaleMode::Linear, 0.0, 120.0, 12.0),
            9.0
        );
        assert_eq!(
            non_negative_bottom_inset(true, true, ValueScaleMode::Linear, 0.0, 120.0, 12.0),
            0.0
        );
        assert_eq!(
            non_negative_bottom_inset(false, false, ValueScaleMode::Linear, 0.0, 120.0, 12.0),
            0.0
        );
        assert_eq!(
            non_negative_bottom_inset(true, false, ValueScaleMode::Linear, 10.0, 120.0, 12.0),
            0.0
        );
        assert_eq!(
            non_negative_bottom_inset(true, false, ValueScaleMode::Logarithmic, 0.0, 120.0, 12.0),
            0.0
        );
        assert_eq!(
            non_negative_bottom_inset(true, false, ValueScaleMode::Linear, 0.0, 20.0, 12.0),
            0.0
        );
    }

    #[test]
    fn pane_rects_split_by_weight_and_fill_total_height() {
        let panes = [pane(PaneId::Main, 1.0), pane(PaneId::named("sub"), 0.28)];
        let rects = pane_rects(16.0, 538.0, &panes);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].top, 16.0);
        assert!((rects[0].height - 538.0 / 1.28).abs() < 1e-9);
        assert_eq!(rects[1].top, rects[0].bottom());
        assert!((rects[1].bottom() - (16.0 + 538.0)).abs() < 1e-9);
        assert_eq!(pane_rect_at(16.0, 538.0, &panes, 1), Some(rects[1]));

        let invalid = [
            pane(PaneId::Main, 1.0),
            pane(PaneId::named("sub"), f64::NAN),
        ];
        assert_eq!(
            pane_rects(0.0, 10.0, &invalid),
            vec![
                PaneRect {
                    top: 0.0,
                    height: 5.0
                },
                PaneRect {
                    top: 5.0,
                    height: 5.0
                }
            ]
        );
        let single = [pane(PaneId::Main, 1.0)];
        assert_eq!(
            pane_rects(0.0, 10.0, &single),
            vec![PaneRect {
                top: 0.0,
                height: 10.0
            }]
        );
        let empty: [PaneAxis; 0] = [];
        assert!(pane_rects(0.0, 10.0, &empty).is_empty());
    }

    #[test]
    fn pane_hit_helpers_match_layout_without_allocation() {
        let panes = [
            pane(PaneId::Main, 1.0),
            pane(PaneId::named("a"), 0.28),
            pane(PaneId::named("b"), 0.2),
        ];
        let rects = pane_rects(16.0, 538.0, &panes);
        for (index, rect) in rects.iter().enumerate() {
            let middle = rect.top + rect.height * 0.5;
            assert_eq!(pane_index_at_y(16.0, 538.0, &panes, middle), Some(index));
            assert_eq!(pane_rect_at(16.0, 538.0, &panes, index), Some(*rect));
        }
        let boundary = rects[0].bottom();
        assert_eq!(
            separator_index_at_y(16.0, 538.0, &panes, boundary + 1.0, 4.0),
            Some(0)
        );
        assert_eq!(
            separator_index_at_y(
                16.0,
                538.0,
                &panes,
                boundary + 7.5,
                super::PANE_SEPARATOR_HIT_RADIUS
            ),
            Some(0)
        );
        assert_eq!(
            separator_index_at_y(
                16.0,
                538.0,
                &panes,
                boundary - 7.5,
                super::PANE_SEPARATOR_HIT_RADIUS
            ),
            Some(0)
        );
        assert_eq!(
            separator_index_at_y(
                16.0,
                538.0,
                &panes,
                boundary + 9.0,
                super::PANE_SEPARATOR_HIT_RADIUS
            ),
            None
        );
        assert_eq!(
            separator_index_at_y(16.0, 538.0, &panes, boundary + 20.0, 4.0),
            None
        );
        // On a compact stack where two boundaries are both within hit_radius, pick the closest one.
        let compact = [
            pane(PaneId::Main, 1.0),
            pane(PaneId::named("a"), 1.0),
            pane(PaneId::named("b"), 1.0),
        ];
        // Heights are 10, 10, 10 -> boundaries at 10.0 and 20.0.
        assert_eq!(
            separator_index_at_y(0.0, 30.0, &compact, 14.0, 8.0),
            Some(0)
        );
        assert_eq!(
            separator_index_at_y(0.0, 30.0, &compact, 16.0, 8.0),
            Some(1)
        );
        let bottom = rects[2].bottom();
        assert_eq!(pane_index_at_y(16.0, 538.0, &panes, bottom), Some(2));
    }
}
