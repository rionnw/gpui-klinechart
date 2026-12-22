//! Homogeneous pane value-scale policies, auto-fitting, and axis pan/zoom
//! scaling.

use std::ops::Range;

use gpui_klinechart_core::{
    ValueConstraint, ValueScale, ValueScaleError, ValueScaleMode, ValueSeries, fitted_value_range,
};

use crate::error::ChartError;
use crate::interaction::AxisDragSnapshot;
use crate::layout::{MIN_PANE_HEIGHT, pane_effective_height, pane_rects_into, sanitize_weight};
use crate::pane::{PaneId, ValueScaleId, fitted_pane_range};
use crate::style::{MainSeriesStyle, SeriesStyle};

use super::ChartRuntime;

/// Scales a pane range in a linear coordinate space while keeping the anchor
/// fixed. When `floor` is set (non-negative panes), the lower bound stays at
/// that floor and only the upper bound scales.
pub(crate) fn scaled_range_anchored(
    low: f64,
    high: f64,
    pivot: f64,
    floor: Option<f64>,
    factor: f64,
) -> Option<(f64, f64)> {
    if !low.is_finite()
        || !high.is_finite()
        || high <= low
        || !pivot.is_finite()
        || !factor.is_finite()
        || factor <= 0.0
    {
        return None;
    }
    let span = high - low;
    let min_span = (span.abs() * 1e-6).max(1e-9);
    let min_factor = if span * factor < min_span {
        min_span / span
    } else {
        factor
    };
    let max_span = (pivot.abs().max(low.abs()).max(high.abs()) * 100.0).max(1e12);
    let max_factor = (max_span / span).max(1.0);
    let effective = if min_factor > 1.0 {
        min_factor.min(max_factor)
    } else {
        min_factor
    };
    if let Some(floor) = floor {
        if !floor.is_finite() || high <= floor {
            return None;
        }
        let next_high = floor + (high - floor) * effective;
        if !next_high.is_finite() || next_high <= floor {
            return None;
        }
        Some((floor, next_high))
    } else {
        let next_low = pivot + (low - pivot) * effective;
        let next_high = pivot + (high - pivot) * effective;
        (next_low.is_finite() && next_high.is_finite() && next_high > next_low)
            .then_some((next_low, next_high))
    }
}

impl ChartRuntime {
    /// Resolves the cached value-scale policy for any pane slot.
    ///
    /// Returns `None` for non-linear scales or signed line-only panes
    /// (center-scaled). Non-negative panes return floor `0.0`; signed
    /// histogram panes anchor zoom at their baseline.
    pub(crate) fn pane_scale_policy(&self, slot: usize) -> Option<(f64, Option<f64>)> {
        self.pane_scale_policy_for(slot, &ValueScaleId::Right)
    }

    pub(crate) fn pane_scale_policy_for(
        &self,
        slot: usize,
        scale: &ValueScaleId,
    ) -> Option<(f64, Option<f64>)> {
        let axis = self.panes.get(slot)?;
        let (mode, all_nn, has_hist, baseline) = if scale.is_right() {
            (
                axis.scale.mode(),
                axis.all_non_negative,
                axis.has_histogram,
                axis.baseline,
            )
        } else {
            let sec = axis.secondary_scale(scale)?;
            (
                sec.scale.mode(),
                sec.all_non_negative,
                sec.has_histogram,
                sec.baseline,
            )
        };
        if mode != ValueScaleMode::Linear {
            return None;
        }
        if all_nn {
            Some((0.0, Some(0.0)))
        } else if has_hist {
            Some((baseline, None))
        } else {
            None
        }
    }

    pub(crate) fn refresh_pane_policies(&mut self) {
        let pane_count = self.panes.len();
        let mut has_series = vec![false; pane_count];
        let mut has_secondary_series: Vec<Vec<bool>> = self
            .panes
            .iter()
            .map(|axis| vec![false; axis.extra_scales.len()])
            .collect();
        for axis in &mut self.panes {
            axis.has_histogram = false;
            axis.all_non_negative = true;
            axis.baseline = 0.0;
            axis.baseline_low = f64::INFINITY;
            axis.baseline_high = f64::NEG_INFINITY;
            for sec in &mut axis.extra_scales {
                sec.has_histogram = false;
                sec.all_non_negative = true;
                sec.baseline = 0.0;
                sec.baseline_low = f64::INFINITY;
                sec.baseline_high = f64::NEG_INFINITY;
            }
        }

        // Fold primary series into whichever slot currently hosts `PaneId::Main` (Right scale).
        if self.main_series_visible
            && let Some(axis) = self.panes.get_mut(self.main_pane_slot)
        {
            has_series[self.main_pane_slot] = true;
            match self.main_series_style {
                MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar => {
                    axis.all_non_negative = false;
                }
                MainSeriesStyle::Scalar(style) => {
                    let constraint = self
                        .model
                        .main_series()
                        .map_or(ValueConstraint::Any, ValueSeries::constraint);
                    if let SeriesStyle::Histogram(hist) = style {
                        let raw_baseline = hist.baseline;
                        let effective_baseline = if constraint == ValueConstraint::NonNegative {
                            raw_baseline.max(0.0)
                        } else {
                            raw_baseline
                        };
                        axis.baseline = raw_baseline;
                        axis.baseline_low = effective_baseline;
                        axis.baseline_high = effective_baseline;
                        axis.has_histogram = true;
                    }
                    if constraint != ValueConstraint::NonNegative {
                        axis.all_non_negative = false;
                    }
                }
            }
        }

        // Fold all mounted visible external series uniformly into their owning `(pane_slot, value_scale)`.
        for entry in &self.external_series {
            if !entry.visible {
                continue;
            }
            let slot = entry.pane_slot;
            let Some(axis) = self.panes.get_mut(slot) else {
                continue;
            };
            let constraint = entry.series.constraint();
            let (has_hist, all_nn, baseline, baseline_low, baseline_high) =
                if entry.value_scale.is_right() {
                    has_series[slot] = true;
                    (
                        &mut axis.has_histogram,
                        &mut axis.all_non_negative,
                        &mut axis.baseline,
                        &mut axis.baseline_low,
                        &mut axis.baseline_high,
                    )
                } else {
                    let Some(sec_idx) = axis
                        .extra_scales
                        .iter()
                        .position(|sec| sec.id == entry.value_scale)
                    else {
                        continue;
                    };
                    has_secondary_series[slot][sec_idx] = true;
                    let sec = &mut axis.extra_scales[sec_idx];
                    (
                        &mut sec.has_histogram,
                        &mut sec.all_non_negative,
                        &mut sec.baseline,
                        &mut sec.baseline_low,
                        &mut sec.baseline_high,
                    )
                };
            if let SeriesStyle::Histogram(style) = entry.style {
                let raw_baseline = style.baseline;
                let effective_baseline = if constraint == ValueConstraint::NonNegative {
                    raw_baseline.max(0.0)
                } else {
                    raw_baseline
                };
                if !*has_hist {
                    *baseline = raw_baseline;
                    *baseline_low = effective_baseline;
                    *baseline_high = effective_baseline;
                } else {
                    *baseline_low = baseline_low.min(effective_baseline);
                    *baseline_high = baseline_high.max(effective_baseline);
                }
                *has_hist = true;
            }
            if constraint != ValueConstraint::NonNegative {
                *all_nn = false;
            }
        }

        // Empty scales stay signed/unlocked rather than zero-locked.
        for (slot, axis) in self.panes.iter_mut().enumerate() {
            if !has_series[slot] {
                axis.all_non_negative = false;
            }
            for (sec_idx, sec) in axis.extra_scales.iter_mut().enumerate() {
                if !has_secondary_series[slot][sec_idx] {
                    sec.all_non_negative = false;
                }
            }
        }
    }

    pub(crate) fn pane_is_zero_locked(&self, slot: usize) -> bool {
        matches!(self.pane_scale_policy(slot), Some((_, Some(_))))
    }

    pub(crate) fn pane_axis_range_for(
        &self,
        slot: usize,
        scale: &ValueScaleId,
    ) -> Option<(f64, f64)> {
        let s = self.pane_scale_ref(slot, scale)?;
        Some((s.min(), s.max()))
    }

    pub(crate) fn pane_scale(&self, slot: usize) -> Option<&ValueScale> {
        self.panes.get(slot).map(|axis| &axis.scale)
    }

    pub(crate) fn pane_scale_ref(&self, slot: usize, scale: &ValueScaleId) -> Option<&ValueScale> {
        self.panes.get(slot).and_then(|axis| axis.scale_for(scale))
    }

    pub(crate) fn pane_scale_mut(
        &mut self,
        slot: usize,
        scale: &ValueScaleId,
    ) -> Option<&mut ValueScale> {
        let axis = self.panes.get_mut(slot)?;
        if scale.is_right() {
            Some(&mut axis.scale)
        } else {
            axis.secondary_scale_mut(scale).map(|sec| &mut sec.scale)
        }
    }

    pub(crate) fn is_pane_scale_auto_enabled(&self, slot: usize, scale: &ValueScaleId) -> bool {
        let Some(axis) = self.panes.get(slot) else {
            return false;
        };
        if scale.is_right() {
            axis.auto_scale
        } else {
            axis.secondary_scale(scale)
                .is_some_and(|sec| sec.auto_scale)
        }
    }

    pub(crate) fn try_set_pane_range_by_slot(&mut self, slot: usize, min: f64, max: f64) -> bool {
        self.try_set_pane_range_by_slot_for(slot, &ValueScaleId::Right, min, max)
    }

    pub(crate) fn try_set_pane_range_by_slot_for(
        &mut self,
        slot: usize,
        scale: &ValueScaleId,
        min: f64,
        max: f64,
    ) -> bool {
        let Some(axis) = self.panes.get_mut(slot) else {
            return false;
        };
        if scale.is_right() {
            if axis.scale.try_set_range(min, max).is_ok() {
                axis.auto_scale = false;
                true
            } else {
                false
            }
        } else if let Some(sec) = axis.secondary_scale_mut(scale)
            && sec.scale.try_set_range(min, max).is_ok()
        {
            sec.auto_scale = false;
            true
        } else {
            false
        }
    }

    pub(crate) fn pane_weight(&self, slot: usize) -> Option<f64> {
        self.panes.get(slot).map(|axis| axis.weight)
    }

    pub(crate) fn set_pane_weight(&mut self, slot: usize, weight: f64) -> bool {
        if let Some(axis) = self.panes.get_mut(slot) {
            axis.weight = weight;
            true
        } else {
            false
        }
    }

    pub(crate) fn zoom_pane_axis(&mut self, slot: usize, factor: f64) -> bool {
        self.zoom_pane_scale(slot, &ValueScaleId::Right, factor)
    }

    pub(crate) fn zoom_pane_scale(
        &mut self,
        slot: usize,
        scale: &ValueScaleId,
        factor: f64,
    ) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let Some((min, max)) = self.pane_axis_range_for(slot, scale) else {
            return false;
        };
        let next = match self.pane_scale_policy_for(slot, scale) {
            Some((pivot, floor)) => scaled_range_anchored(min, max, pivot, floor, factor),
            None => self
                .pane_scale_ref(slot, scale)
                .and_then(|s| s.scaled_range_around_center(min, max, factor)),
        };
        let Some((next_min, next_max)) = next else {
            return false;
        };
        self.try_set_pane_range_by_slot_for(slot, scale, next_min, next_max)
    }

    pub(crate) fn pane_padding(&self, slot: usize) -> f64 {
        self.pane_scale_padding(slot, &ValueScaleId::Right)
    }

    pub(crate) fn pane_scale_padding(&self, slot: usize, scale: &ValueScaleId) -> f64 {
        let Some(axis) = self.panes.get(slot) else {
            return self.value_padding;
        };
        if scale.is_right() {
            axis.padding_fraction.unwrap_or(self.value_padding)
        } else {
            axis.secondary_scale(scale)
                .and_then(|sec| sec.padding_fraction)
                .unwrap_or(self.value_padding)
        }
    }

    #[cfg(test)]
    pub(crate) fn zoom_main_value_axis(&mut self, factor: f64) -> bool {
        self.zoom_pane_axis(self.main_pane_slot, factor)
    }

    pub(crate) fn scale_pane_value_to(
        &mut self,
        slot: usize,
        scale: &ValueScaleId,
        start_y: f64,
        snapshot_min: f64,
        snapshot_max: f64,
        current_y: f64,
    ) -> bool {
        let Some(rect) = self.pane_rect(slot) else {
            return false;
        };
        let plot_h = rect.height;
        if !plot_h.is_finite() || plot_h <= 0.0 {
            return false;
        }
        let start_rel = start_y - rect.top;
        let current_rel = current_y - rect.top;
        let start_inv = (plot_h - start_rel).max(0.0);
        let current_inv = (plot_h - current_rel).max(0.0);
        let h_pad = plot_h.max(1.0) * 0.2;
        let coeff = ((start_inv + h_pad) / (current_inv + h_pad)).clamp(0.1, 20.0);
        let next = match self.pane_scale_policy_for(slot, scale) {
            Some((pivot, floor)) => {
                scaled_range_anchored(snapshot_min, snapshot_max, pivot, floor, coeff)
            }
            None => self
                .pane_scale_ref(slot, scale)
                .and_then(|s| s.scaled_range_around_center(snapshot_min, snapshot_max, coeff)),
        };
        let Some((min, max)) = next else {
            return false;
        };
        self.try_set_pane_range_by_slot_for(slot, scale, min, max)
    }

    pub(crate) fn pan_pane_value_from_snapshot(
        &mut self,
        slot: usize,
        snapshot: AxisDragSnapshot,
        current_y: f64,
    ) -> bool {
        if self.pane_is_zero_locked(slot) {
            return false;
        }
        let Some(rect) = self.pane_rect(slot) else {
            return false;
        };
        let Some((min, max)) = self.pane_scale(slot).and_then(|scale| {
            scale.panned_range_by_pixels(
                snapshot.min,
                snapshot.max,
                current_y - snapshot.start_y,
                rect.height,
            )
        }) else {
            return false;
        };
        self.try_set_pane_range_by_slot(slot, min, max)
    }

    /// Resolves the `(upper_slot, lower_slot)` pane pair that exchanges height
    /// when dragging `boundary`.
    ///
    /// Trades height between `PaneId::Main` and the adjacent subpane on the
    /// opposite side of `boundary` so resizing a lower subpane never shrinks or
    /// distorts upper/sibling subpanes while keeping the separator locked 1:1
    /// to the pointer.
    pub(crate) fn resize_pair_for_boundary(&self, boundary: usize) -> Option<(usize, usize)> {
        if boundary + 1 >= self.panes.len() || self.main_pane_slot >= self.panes.len() {
            return None;
        }
        if self.main_pane_slot <= boundary {
            Some((self.main_pane_slot, boundary + 1))
        } else {
            Some((boundary, self.main_pane_slot))
        }
    }

    pub(crate) fn resize_pane_boundary(
        &mut self,
        boundary: usize,
        delta_y: f64,
        start_upper: f64,
        start_lower: f64,
    ) -> bool {
        if !delta_y.is_finite() || !start_upper.is_finite() || !start_lower.is_finite() {
            return false;
        }
        let Some((_, _, _, plot_h)) = self.plot_area() else {
            return false;
        };
        let Some((upper_slot, lower_slot)) = self.resize_pair_for_boundary(boundary) else {
            return false;
        };
        if plot_h <= 0.0 {
            return false;
        }
        let total: f64 = self
            .panes
            .iter()
            .map(|axis| sanitize_weight(axis.weight))
            .sum();
        if !total.is_finite() || total <= 0.0 {
            return false;
        }
        let pair_total = start_upper + start_lower;
        if !pair_total.is_finite() || pair_total <= 0.0 {
            return false;
        }
        let pair_px = plot_h * pair_total / total;
        if pair_px <= 2.0 * MIN_PANE_HEIGHT {
            return false;
        }
        let start_upper_px = plot_h * start_upper / total;
        let new_upper_px =
            (start_upper_px + delta_y).clamp(MIN_PANE_HEIGHT, pair_px - MIN_PANE_HEIGHT);
        let weight_scale = total / plot_h;
        let new_upper = new_upper_px * weight_scale;
        let new_lower = pair_total - new_upper;
        let old_upper = self.pane_weight(upper_slot).unwrap_or(start_upper);
        let old_lower = self.pane_weight(lower_slot).unwrap_or(start_lower);
        if (new_upper - old_upper).abs() <= f64::EPSILON
            && (new_lower - old_lower).abs() <= f64::EPSILON
        {
            return false;
        }
        self.set_pane_weight(upper_slot, new_upper);
        self.set_pane_weight(lower_slot, new_lower);
        let _ = self.refit_auto_panes();
        true
    }

    pub(crate) fn reset_pane_scale(&mut self, slot: usize) {
        self.reset_pane_scale_for(slot, &ValueScaleId::Right);
    }

    pub(crate) fn reset_pane_scale_for(&mut self, slot: usize, scale: &ValueScaleId) {
        let padding = self.pane_scale_padding(slot, scale);
        let Some(axis) = self.panes.get_mut(slot) else {
            return;
        };
        if scale.is_right() {
            axis.auto_scale = true;
        } else if let Some(sec) = axis.secondary_scale_mut(scale) {
            sec.auto_scale = true;
        } else {
            return;
        }
        let _ = self.fit_pane_scale(slot, scale, padding);
    }

    /// Fits one specific `(slot, scale)` pair. Preserves existing scale on error.
    pub(crate) fn fit_pane_scale(
        &mut self,
        slot: usize,
        scale_id: &ValueScaleId,
        padding_fraction: f64,
    ) -> Result<bool, ChartError> {
        if scale_id.is_right() {
            return self.fit_pane_slot(slot, padding_fraction);
        }
        let range = self.autoscale_bar_range();
        if range.is_empty() {
            return Ok(false);
        }
        let (mut min, mut max) = self.collect_scale_bounds(slot, scale_id, &range);
        if !min.is_finite() || !max.is_finite() {
            return Ok(false);
        }
        let Some(sec) = self
            .panes
            .get_mut(slot)
            .and_then(|axis| axis.secondary_scale_mut(scale_id))
        else {
            return Ok(false);
        };
        let previous = (sec.scale.min(), sec.scale.max());
        if sec.has_histogram {
            min = min.min(sec.baseline_low);
            max = max.max(sec.baseline_high);
        }
        let next_range = fitted_pane_range(
            min,
            max,
            sec.baseline,
            padding_fraction,
            sec.has_histogram,
            sec.all_non_negative,
        );
        if let Some((mut low, mut high)) = next_range {
            if sec.scale.mode() == ValueScaleMode::Logarithmic {
                if min <= 0.0 {
                    return Err(ValueScaleError::NonPositiveValue { value: min }.into());
                }
                if low <= 0.0 {
                    low = min * 0.5;
                }
                if high <= low {
                    high = low * 1.01;
                }
            }
            if (low != sec.scale.min() || high != sec.scale.max())
                && sec.scale.try_set_range(low, high).is_ok()
            {
                return Ok((sec.scale.min(), sec.scale.max()) != previous);
            }
        }
        Ok(false)
    }

    /// Fits one specific pane slot's `Right` scale (used by `try_reset_pane_scale`
    /// and `try_set_pane_scale_mode`). Preserves existing scale on error.
    pub(crate) fn fit_pane_slot(
        &mut self,
        slot: usize,
        padding_fraction: f64,
    ) -> Result<bool, ChartError> {
        if slot == self.main_pane_slot {
            return self.fit_primary_pane(padding_fraction);
        }
        let Some(axis) = self.panes.get(slot) else {
            return Ok(false);
        };
        let previous = (axis.scale.min(), axis.scale.max());
        let range = self.autoscale_bar_range();
        if range.is_empty() {
            return Ok(false);
        }
        let (mut min, mut max) = self.collect_pane_bounds(slot, &range);
        if !min.is_finite() || !max.is_finite() {
            return Ok(false);
        }
        let inverted = self.panes[slot].scale.is_inverted();
        let margins = self.collect_pane_margins(slot, &range, inverted);
        let pane_rect = self.pane_rect(slot);
        let axis = &self.panes[slot];
        if axis.has_histogram {
            min = min.min(axis.baseline_low);
            max = max.max(axis.baseline_high);
        }
        let mode = axis.scale.mode();
        let all_non_negative = axis.all_non_negative;
        let next_range = fitted_pane_range(
            min,
            max,
            axis.baseline,
            padding_fraction,
            axis.has_histogram,
            all_non_negative,
        );
        if let Some((mut low, mut high)) = next_range {
            if mode == ValueScaleMode::Logarithmic {
                if min <= 0.0 {
                    return Err(gpui_klinechart_core::ValueScaleError::NonPositiveValue {
                        value: min,
                    }
                    .into());
                }
                if low <= 0.0 {
                    low = min * 0.5;
                }
                if high <= low {
                    high = low * 1.01;
                }
            }
            if (margins.0 > 0.0 || margins.1 > 0.0)
                && let Some(rect) = pane_rect
            {
                let data_min = if all_non_negative { min.max(0.0) } else { min };
                let data_max = if all_non_negative { max.max(0.0) } else { max };
                let (proj_h, bottom_inset) = pane_effective_height(
                    rect.height,
                    all_non_negative,
                    inverted,
                    mode,
                    low,
                    self.style.label_font_size,
                );
                let zero_locked = all_non_negative && mode == ValueScaleMode::Linear && low == 0.0;
                (low, high) = apply_autoscale_pixel_margins(
                    data_min,
                    data_max,
                    low,
                    high,
                    mode,
                    inverted,
                    zero_locked,
                    all_non_negative,
                    proj_h,
                    bottom_inset,
                    margins.0,
                    margins.1,
                );
            }
            let scale = &mut self.panes[slot].scale;
            if (low != scale.min() || high != scale.max()) && scale.try_set_range(low, high).is_ok()
            {
                return Ok((scale.min(), scale.max()) != previous);
            }
        }
        Ok(false)
    }

    pub(crate) fn collect_pane_margins(
        &self,
        slot: usize,
        range: &Range<usize>,
        inverted: bool,
    ) -> (f64, f64) {
        let mut margins = (0.0, 0.0);
        for entry in &self.primitives {
            if !entry.visible || entry.pane_slot != Some(slot) {
                continue;
            }
            margins = merge_autoscale_margins(
                margins,
                entry.primitive.autoscale_margins(
                    &self.model,
                    range.clone(),
                    &self.style,
                    inverted,
                ),
            );
        }
        margins
    }

    pub(crate) fn collect_pane_bounds(&self, slot: usize, range: &Range<usize>) -> (f64, f64) {
        self.collect_scale_bounds(slot, &ValueScaleId::Right, range)
    }

    pub(crate) fn visible_value_range(&self, pane: &PaneId) -> Option<(f64, f64)> {
        let slot = self.pane_slot(pane)?;
        let range = self.visible_bar_range()?;
        let (mut min, mut max) = self.collect_pane_bounds(slot, &range);
        if slot == self.main_pane_slot && self.main_series_visible {
            let main_bounds = match self.main_series_style {
                MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar => self.model.value_low_high_for_range(range),
                MainSeriesStyle::Scalar(_) => {
                    let domain = self
                        .model
                        .main_series()
                        .map_or(ValueConstraint::Any, ValueSeries::constraint);
                    self.model.scalar_low_high_for_range(range, domain)
                }
            };
            if let Ok((lo, hi)) = main_bounds {
                min = min.min(lo);
                max = max.max(hi);
            }
        }
        (min.is_finite() && max.is_finite() && min <= max).then_some((min, max))
    }

    pub(crate) fn collect_scale_bounds(
        &self,
        slot: usize,
        scale: &ValueScaleId,
        range: &Range<usize>,
    ) -> (f64, f64) {
        let model = &self.model;
        let non_negative_prim = scale.is_right()
            && self
                .panes
                .get(slot)
                .is_some_and(|axis| axis.all_non_negative && axis.has_histogram);
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for entry in &self.external_series {
            if !entry.visible || entry.pane_slot != slot || entry.value_scale != *scale {
                continue;
            }
            let non_negative = entry.series.constraint() == ValueConstraint::NonNegative;
            let values = entry.series.values();
            let index_map = &entry.index_map;
            model.for_each_source_index_in_view(range.clone(), |_, source_index| {
                if let Some(series_index) = index_map.get(source_index).copied().flatten()
                    && let Some(Some(value)) = values.get(series_index).copied()
                    && value.is_finite()
                {
                    if non_negative && value < 0.0 {
                        return;
                    }
                    min = min.min(value);
                    max = max.max(value);
                }
            });
        }
        if scale.is_right() {
            for entry in &self.primitives {
                if !entry.visible || entry.pane_slot != Some(slot) {
                    continue;
                }
                if let Some((lo, hi)) = entry.primitive.autoscale_info(model, range.clone())
                    && let Some((lo, hi)) = normalize_bounds(lo, hi)
                {
                    if non_negative_prim && hi < 0.0 {
                        continue;
                    }
                    let lo = if non_negative_prim { lo.max(0.0) } else { lo };
                    min = min.min(lo);
                    max = max.max(hi);
                }
            }
        }
        (min, max)
    }

    pub(crate) fn fit_primary_pane(&mut self, padding_fraction: f64) -> Result<bool, ChartError> {
        crate::options::validate_padding(padding_fraction)?;
        let main_slot = self.main_pane_slot;
        let previous = (
            self.panes[main_slot].scale.min(),
            self.panes[main_slot].scale.max(),
        );
        let range = self.autoscale_bar_range();
        let scan_range = if range.is_empty() {
            0..self.model.view_len()
        } else {
            range
        };
        let mode = self.panes[main_slot].scale.mode();
        let is_log = mode == ValueScaleMode::Logarithmic;
        let is_non_negative_main = self.panes[main_slot].all_non_negative && !is_log;
        let (mut min, mut max, baseline, domain) = if !self.main_series_visible {
            (f64::INFINITY, f64::NEG_INFINITY, None, ValueConstraint::Any)
        } else {
            match self.main_series_style {
                MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar => {
                    let (lo, hi) = self.model.value_low_high_for_range(scan_range.clone())?;
                    (lo, hi, None, ValueConstraint::Any)
                }
                MainSeriesStyle::Scalar(style) => {
                    let raw_baseline = match style {
                        SeriesStyle::Histogram(hist) => Some(hist.baseline),
                        _ => None,
                    };
                    let domain = self
                        .model
                        .main_series()
                        .map_or(ValueConstraint::Any, ValueSeries::constraint);
                    let baseline = if is_non_negative_main && mode == ValueScaleMode::Linear {
                        raw_baseline.or(Some(0.0))
                    } else {
                        raw_baseline
                    };
                    let (lo, hi) = self
                        .model
                        .scalar_low_high_for_range(scan_range.clone(), domain)?;
                    (lo, hi, baseline, domain)
                }
            }
        };

        // Fold visible external series mounted on the primary pane's Right scale before padding.
        let model = &self.model;
        for entry in &self.external_series {
            if !entry.visible || entry.pane_slot != main_slot || !entry.value_scale.is_right() {
                continue;
            }
            let non_negative =
                is_non_negative_main || entry.series.constraint() == ValueConstraint::NonNegative;
            let values = entry.series.values();
            let index_map = &entry.index_map;
            model.for_each_source_index_in_view(scan_range.clone(), |_, source_index| {
                if let Some(series_index) = index_map.get(source_index).copied().flatten()
                    && let Some(Some(value)) = values.get(series_index).copied()
                    && value.is_finite()
                {
                    if (is_log && value <= 0.0) || (non_negative && value < 0.0) {
                        return;
                    }
                    min = min.min(value);
                    max = max.max(value);
                }
            });
        }

        // Fold primary-pane primitive autoscale contributions (FullStack is skipped).
        let inverted = self.panes[main_slot].scale.is_inverted();
        let mut margins = (0.0, 0.0);
        for entry in &self.primitives {
            if !entry.visible || entry.pane_slot != Some(main_slot) {
                continue;
            }
            if let Some((lo, hi)) = entry.primitive.autoscale_info(model, scan_range.clone())
                && let Some((lo, hi)) = normalize_bounds(lo, hi)
            {
                if is_log && hi <= 0.0 {
                    continue;
                }
                if is_non_negative_main && hi < 0.0 {
                    continue;
                }
                let lo = if is_log {
                    if lo > 0.0 { lo } else { hi }
                } else if is_non_negative_main {
                    lo.max(0.0)
                } else {
                    lo
                };
                min = min.min(lo);
                max = max.max(hi);
            }
            margins = merge_autoscale_margins(
                margins,
                entry
                    .primitive
                    .autoscale_margins(model, scan_range.clone(), &self.style, inverted),
            );
        }

        if !self.main_series_visible && (!min.is_finite() || !max.is_finite()) {
            return Ok(false);
        }
        let (mut low, mut high) = fitted_value_range(min, max, baseline, padding_fraction, domain)
            .ok_or(gpui_klinechart_core::ChartModelError::EmptyRange)?;
        if is_log {
            if min <= 0.0 {
                return Err(ValueScaleError::NonPositiveValue { value: min }.into());
            }
            if low <= 0.0 {
                low = min * 0.5;
            }
            if high <= low {
                high = low * 1.01;
            }
        }
        if (margins.0 > 0.0 || margins.1 > 0.0)
            && let Some(rect) = self.pane_rect(main_slot)
        {
            let (mut data_min, mut data_max) = match baseline {
                Some(b) if b.is_finite() => {
                    let effective_b = match domain {
                        ValueConstraint::Any => b,
                        ValueConstraint::NonNegative => b.max(0.0),
                        _ => b,
                    };
                    (min.min(effective_b), max.max(effective_b))
                }
                _ => (min, max),
            };
            if domain == ValueConstraint::NonNegative {
                data_min = data_min.max(0.0);
                data_max = data_max.max(0.0);
            }
            let (proj_h, bottom_inset) = pane_effective_height(
                rect.height,
                is_non_negative_main,
                inverted,
                mode,
                low,
                self.style.label_font_size,
            );
            let zero_locked = is_non_negative_main && mode == ValueScaleMode::Linear && low == 0.0;
            (low, high) = apply_autoscale_pixel_margins(
                data_min,
                data_max,
                low,
                high,
                mode,
                inverted,
                zero_locked,
                domain == ValueConstraint::NonNegative,
                proj_h,
                bottom_inset,
                margins.0,
                margins.1,
            );
        }
        self.panes[main_slot].scale.try_set_range(low, high)?;
        Ok((
            self.panes[main_slot].scale.min(),
            self.panes[main_slot].scale.max(),
        ) != previous)
    }

    pub(crate) fn fit_auto_panes(
        &mut self,
        range: &Range<usize>,
        override_padding: Option<f64>,
    ) -> bool {
        let pane_count = self.panes.len();
        if pane_count == 0 {
            return false;
        }
        let main_slot = self.main_pane_slot;
        let mut changed = self.sync_auto_scale_bases();
        if self
            .panes
            .get(main_slot)
            .is_some_and(|axis| axis.auto_scale)
        {
            let padding = override_padding.unwrap_or_else(|| self.pane_padding(main_slot));
            changed |= self.fit_primary_pane(padding).unwrap_or(false);
        }
        self.fit_bounds.clear();
        self.fit_bounds
            .resize(pane_count, (f64::INFINITY, f64::NEG_INFINITY));
        self.fit_margins.clear();
        self.fit_margins.resize(pane_count, (0.0, 0.0));
        {
            let model = &self.model;
            let fit_bounds = &mut self.fit_bounds;
            let fit_margins = &mut self.fit_margins;
            for entry in &self.external_series {
                if !entry.visible || !entry.value_scale.is_right() {
                    continue;
                }
                let slot = entry.pane_slot;
                if slot == main_slot || slot >= pane_count {
                    continue;
                }
                let non_negative = entry.series.constraint() == ValueConstraint::NonNegative;
                let values = entry.series.values();
                let index_map = &entry.index_map;
                let (mut min, mut max) = fit_bounds[slot];
                model.for_each_source_index_in_view(range.clone(), |_, source_index| {
                    if let Some(series_index) = index_map.get(source_index).copied().flatten()
                        && let Some(Some(value)) = values.get(series_index).copied()
                        && value.is_finite()
                    {
                        if non_negative && value < 0.0 {
                            return;
                        }
                        min = min.min(value);
                        max = max.max(value);
                    }
                });
                fit_bounds[slot] = (min, max);
            }
            for entry in &self.primitives {
                if !entry.visible {
                    continue;
                }
                let Some(slot) = entry.pane_slot else {
                    continue;
                };
                if slot == main_slot || slot >= pane_count {
                    continue;
                }
                let non_negative = self
                    .panes
                    .get(slot)
                    .is_some_and(|axis| axis.all_non_negative && axis.has_histogram);
                if let Some((lo, hi)) = entry.primitive.autoscale_info(model, range.clone())
                    && let Some((lo, hi)) = normalize_bounds(lo, hi)
                {
                    if non_negative && hi < 0.0 {
                        continue;
                    }
                    let lo = if non_negative { lo.max(0.0) } else { lo };
                    let (cur_min, cur_max) = fit_bounds[slot];
                    fit_bounds[slot] = (cur_min.min(lo), cur_max.max(hi));
                }
                let inverted = self.panes[slot].scale.is_inverted();
                fit_margins[slot] = merge_autoscale_margins(
                    fit_margins[slot],
                    entry
                        .primitive
                        .autoscale_margins(model, range.clone(), &self.style, inverted),
                );
            }
        }
        if let Some((_, plot_y, _, plot_h)) = self.plot_area() {
            pane_rects_into(plot_y, plot_h, &self.panes, &mut self.fit_rects);
        } else {
            self.fit_rects.clear();
        }
        for (slot, axis) in self.panes.iter_mut().enumerate() {
            if slot == main_slot || !axis.auto_scale {
                continue;
            }
            let (mut min, mut max) = self.fit_bounds[slot];
            if !min.is_finite() || !max.is_finite() {
                continue;
            }
            if axis.has_histogram {
                min = min.min(axis.baseline_low);
                max = max.max(axis.baseline_high);
            }
            let padding = override_padding
                .or(axis.padding_fraction)
                .unwrap_or(self.value_padding);
            let next_range = fitted_pane_range(
                min,
                max,
                axis.baseline,
                padding,
                axis.has_histogram,
                axis.all_non_negative,
            );
            if let Some((mut low, mut high)) = next_range {
                let mode = axis.scale.mode();
                let inverted = axis.scale.is_inverted();
                if mode == ValueScaleMode::Logarithmic {
                    if min <= 0.0 {
                        continue;
                    }
                    if low <= 0.0 {
                        low = min * 0.5;
                    }
                    if high <= low {
                        high = low * 1.01;
                    }
                }
                let margins = self.fit_margins[slot];
                if (margins.0 > 0.0 || margins.1 > 0.0)
                    && let Some(rect) = self.fit_rects.get(slot).copied()
                {
                    let data_min = if axis.all_non_negative {
                        min.max(0.0)
                    } else {
                        min
                    };
                    let data_max = if axis.all_non_negative {
                        max.max(0.0)
                    } else {
                        max
                    };
                    let (proj_h, bottom_inset) = pane_effective_height(
                        rect.height,
                        axis.all_non_negative,
                        inverted,
                        mode,
                        low,
                        self.style.label_font_size,
                    );
                    let zero_locked =
                        axis.all_non_negative && mode == ValueScaleMode::Linear && low == 0.0;
                    (low, high) = apply_autoscale_pixel_margins(
                        data_min,
                        data_max,
                        low,
                        high,
                        mode,
                        inverted,
                        zero_locked,
                        axis.all_non_negative,
                        proj_h,
                        bottom_inset,
                        margins.0,
                        margins.1,
                    );
                }
                let scale = &mut axis.scale;
                if (low != scale.min() || high != scale.max())
                    && scale.try_set_range(low, high).is_ok()
                {
                    changed = true;
                }
            }
        }
        // Fit all secondary (`Left` / `Overlay`) scales independently across every pane.
        if !range.is_empty() {
            for slot in 0..self.panes.len() {
                let sec_count = self.panes[slot].extra_scales.len();
                for sec_idx in 0..sec_count {
                    let (scale_id, auto_scale, sec_padding) = {
                        let sec = &self.panes[slot].extra_scales[sec_idx];
                        (sec.id.clone(), sec.auto_scale, sec.padding_fraction)
                    };
                    if !auto_scale {
                        continue;
                    }
                    let padding = override_padding
                        .or(sec_padding)
                        .unwrap_or(self.value_padding);
                    changed |= self
                        .fit_pane_scale(slot, &scale_id, padding)
                        .unwrap_or(false);
                }
            }
        }
        changed
    }

    pub(crate) fn pane_auto_scale(&self, slot: usize) -> bool {
        self.panes
            .get(slot)
            .map(|axis| axis.auto_scale)
            .unwrap_or(true)
    }

    pub(crate) fn pane_drag_snapshot(&self, slot: usize, start_y: f64) -> Option<AxisDragSnapshot> {
        self.pane_drag_snapshot_for(slot, &ValueScaleId::Right, start_y)
    }

    pub(crate) fn pane_drag_snapshot_for(
        &self,
        slot: usize,
        scale: &ValueScaleId,
        start_y: f64,
    ) -> Option<AxisDragSnapshot> {
        let (min, max) = self.pane_axis_range_for(slot, scale)?;
        Some(AxisDragSnapshot { start_y, min, max })
    }
}

pub(crate) fn normalize_bounds(a: f64, b: f64) -> Option<(f64, f64)> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    Some((a.min(b), a.max(b)))
}

#[inline]
fn merge_autoscale_margins(cur: (f64, f64), add: (f64, f64)) -> (f64, f64) {
    let top = if add.0.is_finite() && add.0 > 0.0 {
        cur.0.max(add.0)
    } else {
        cur.0
    };
    let bot = if add.1.is_finite() && add.1 > 0.0 {
        cur.1.max(add.1)
    } else {
        cur.1
    };
    (top, bot)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_autoscale_pixel_margins(
    data_min: f64,
    data_max: f64,
    low: f64,
    high: f64,
    mode: ValueScaleMode,
    inverted: bool,
    zero_locked: bool,
    non_negative: bool,
    proj_h: f64,
    bottom_inset: f64,
    top_px: f64,
    bottom_px: f64,
) -> (f64, f64) {
    let top_px = if top_px.is_finite() && top_px > 0.0 {
        top_px
    } else {
        0.0
    };
    let bottom_px = if bottom_px.is_finite() && bottom_px > 0.0 {
        bottom_px
    } else {
        0.0
    };
    if top_px == 0.0 && bottom_px == 0.0 {
        return (low, high);
    }
    if !proj_h.is_finite()
        || proj_h <= 1.0
        || !data_min.is_finite()
        || !data_max.is_finite()
        || data_max < data_min
        || !low.is_finite()
        || !high.is_finite()
        || high <= low
    {
        return (low, high);
    }

    let (mut high_px, mut low_px) = if inverted {
        (bottom_px, if zero_locked { 0.0 } else { top_px })
    } else {
        (
            top_px,
            if zero_locked {
                0.0
            } else {
                (bottom_px - bottom_inset.max(0.0)).max(0.0)
            },
        )
    };
    let max_total_px = proj_h * 0.70;
    let total_px = high_px + low_px;
    if total_px > max_total_px && total_px > 0.0 {
        let scale = max_total_px / total_px;
        high_px *= scale;
        low_px *= scale;
    }

    let is_log = mode == ValueScaleMode::Logarithmic;
    let (t_dmin, t_dmax, t_lo, t_hi) = if is_log {
        if data_min <= 0.0 || data_max <= 0.0 || low <= 0.0 || high <= 0.0 {
            return (low, high);
        }
        (data_min.ln(), data_max.ln(), low.ln(), high.ln())
    } else {
        (data_min, data_max, low, high)
    };
    let t_span = t_hi - t_lo;
    if !t_span.is_finite() || t_span <= 0.0 {
        return (low, high);
    }

    let cur_high_px = proj_h * ((t_hi - t_dmax) / t_span).max(0.0);
    let cur_low_px = proj_h * ((t_dmin - t_lo) / t_span).max(0.0);
    if cur_high_px >= high_px - 1e-9 && cur_low_px >= low_px - 1e-9 {
        return (low, high);
    }

    if zero_locked {
        if high_px <= cur_high_px || t_dmax <= t_lo {
            return (low, high);
        }
        let frac = (high_px / proj_h).clamp(0.0, 0.70);
        let next_t_hi = t_lo + (t_dmax - t_lo) / (1.0 - frac);
        let next_hi = if is_log { next_t_hi.exp() } else { next_t_hi };
        return if next_hi.is_finite() && next_hi > low {
            (low, next_hi.max(high))
        } else {
            (low, high)
        };
    }

    let (next_t_lo, next_t_hi) = if t_dmax <= t_dmin {
        let mut next_lo = t_lo;
        let mut next_hi = t_hi;
        if cur_high_px < high_px {
            let alpha = (high_px / proj_h).clamp(0.0, 0.70);
            next_hi = t_dmax + (t_dmax - next_lo) * (alpha / (1.0 - alpha));
        }
        if cur_low_px < low_px {
            let beta = (low_px / proj_h).clamp(0.0, 0.70);
            next_lo = t_dmin - (next_hi - t_dmin) * (beta / (1.0 - beta));
        }
        (next_lo, next_hi)
    } else {
        let mut alpha = (cur_high_px / proj_h).max(high_px / proj_h);
        let mut beta = (cur_low_px / proj_h).max(low_px / proj_h);
        if alpha + beta > 0.95 {
            let scale = 0.95 / (alpha + beta);
            alpha *= scale;
            beta *= scale;
        }
        let next_t_span = (t_dmax - t_dmin) / (1.0 - alpha - beta);
        (t_dmin - beta * next_t_span, t_dmax + alpha * next_t_span)
    };

    let (mut next_lo, next_hi) = if is_log {
        (next_t_lo.exp(), next_t_hi.exp())
    } else {
        (next_t_lo, next_t_hi)
    };
    if non_negative && !is_log {
        next_lo = next_lo.max(0.0);
    }
    if next_lo.is_finite() && next_hi.is_finite() && next_hi > next_lo && (!is_log || next_lo > 0.0)
    {
        (next_lo, next_hi)
    } else {
        (low, high)
    }
}
