//! Crosshair, vertical magnet snapping, and external timestamp-sync
//! crosshair resolution (single source of truth shared by `paint_crosshair`,
//! `on_crosshair_change`, and `ChartPointerEvent`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use gpui_klinechart_core::{ChartModel, TimeProjection, ValueProjection};

use crate::error::ChartError;
use crate::layout::{PaneRect, pane_effective_height, pane_index_at_y, pane_rects_into};
use crate::options::{CrosshairMode, PinnedCrosshair};
use crate::pane::{PaneAxis, PaneId};
use crate::style::MainSeriesStyle;

use super::ChartRuntime;

/// Computes the `temporary_magnet` target state for `mouse_up_out`, or `None`
/// when no drag is active on this chart so sibling charts never clobber the
/// platform secondary-key magnet state (`Cmd` on macOS, `Ctrl` on Windows/Linux).
pub(crate) fn mouse_up_out_temporary_magnet(active_drag: bool) -> Option<bool> {
    active_drag.then_some(false)
}

/// Vertical pixel radius within which [`CrosshairMode::MagnetWeak`] snaps to
/// the nearest OHLC or series value.
pub(crate) const MAGNET_WEAK_THRESHOLD_PX: f64 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CrosshairCacheKey {
    cache_rev: u64,
    cursor_x_bits: u64,
    cursor_y_bits: u64,
    mode: CrosshairMode,
    bounds_bits: [u64; 4],
    layout_bits: [u64; 3],
    bar_spacing_bits: u64,
    right_offset_bits: u64,
    store_id: u64,
    is_scalar_main: bool,
    primary_rev: u64,
    primary_gen: u64,
    view_rev: u64,
    view_len: usize,
    style_rev: u64,
    main_series_visible: bool,
    main_style_disc: u8,
    panes_hash: u64,
}

/// Fully resolved crosshair coordinates and semantic values for one frame or
/// pointer event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ResolvedCrosshair {
    pub(crate) pane_index: usize,
    pub(crate) in_plot_x: bool,
    pub(crate) show_horizontal: bool,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) nearest_index: Option<usize>,
    pub(crate) timestamp: Option<i64>,
    pub(crate) value: Option<f64>,
    pub(crate) snapped: bool,
}

/// Resolves local cursor coordinates against the active homogeneous panes,
/// scales, and [`CrosshairMode`] (including vertical magnet snapping to OHLC
/// bars, scalar main series, and external series mounted on any pane).
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_crosshair(
    cursor_local: (f64, f64),
    mode: CrosshairMode,
    plot_x: f64,
    plot_y: f64,
    plot_w: f64,
    axis_right: f64,
    stack_bottom: f64,
    model: &ChartModel,
    time_projection: Option<&TimeProjection>,
    panes: &[PaneAxis],
    rects: &[PaneRect],
    main_pane_slot: Option<usize>,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    label_font_size: f32,
    mut projection_at: impl FnMut(usize) -> Option<(ValueProjection, bool)>,
    mut for_each_pane_value: impl FnMut(usize, usize, &mut dyn FnMut(f64)),
) -> Option<ResolvedCrosshair> {
    if mode == CrosshairMode::Hidden || panes.is_empty() {
        return None;
    }
    let wx = plot_x + cursor_local.0;
    let wy = plot_y + cursor_local.1;
    let plot_right = plot_x + plot_w;
    let in_plot_x = wx.is_finite() && wx >= plot_x && wx <= plot_right;
    let in_axis_x = wx.is_finite() && wx > plot_right && wx <= axis_right;
    if !(in_plot_x || in_axis_x) || !wy.is_finite() {
        return None;
    }

    let pane_index = pane_index_at_y(plot_y, stack_bottom - plot_y, panes, wy)?;
    let pane_rect = *rects.get(pane_index)?;
    let axis = panes.get(pane_index)?;
    let is_primary = Some(pane_index) == main_pane_slot;

    let nearest_index = if in_plot_x {
        time_projection.and_then(|proj| proj.x_to_nearest_index(wx))
    } else {
        None
    };
    let x = if in_plot_x {
        nearest_index
            .and_then(|index| time_projection?.bar_center_x(index))
            .unwrap_or(wx)
    } else {
        wx
    };
    let timestamp = nearest_index.and_then(|index| model.view_timestamp(index));

    let (proj, non_negative) = projection_at(pane_index).or_else(|| {
        let non_neg = axis.is_non_negative(model, main_series_style, main_series_visible);
        let (proj_h, _) = pane_effective_height(
            pane_rect.height,
            non_neg,
            axis.scale.is_inverted(),
            axis.scale.mode(),
            axis.scale.min(),
            label_font_size,
        );
        axis.scale
            .projection(pane_rect.top, proj_h)
            .map(|p| (p, non_neg))
    })?;

    let (y, mut value, snapped) = if in_plot_x
        && mode.is_magnet()
        && let Some(view_idx) = nearest_index
    {
        let max_snap_px = if mode == CrosshairMode::MagnetWeak {
            MAGNET_WEAK_THRESHOLD_PX
        } else {
            f64::INFINITY
        };
        let mut best: Option<(f64, f64, f64)> = None;
        let mut consider = |raw_value: f64| {
            if !raw_value.is_finite() || (non_negative && raw_value < 0.0) {
                return;
            }
            let Some(cy) = proj.value_to_y(raw_value) else {
                return;
            };
            if !cy.is_finite() {
                return;
            }
            let dist = (cy - wy).abs();
            if best.is_none_or(|(best_dist, _, _)| dist < best_dist) {
                best = Some((dist, cy, raw_value));
            }
        };

        if is_primary && main_series_visible {
            match main_series_style {
                MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar => {
                    if !model.is_scalar_main()
                        && let Some(bar) = model.view_bar(view_idx)
                    {
                        for candidate in [bar.open, bar.high, bar.low, bar.close] {
                            consider(candidate);
                        }
                    }
                }
                MainSeriesStyle::Scalar(_) => {
                    let scalar = if let Some(series) = model.main_series() {
                        model
                            .view_source_index(view_idx)
                            .and_then(|src| series.values().get(src).copied().flatten())
                    } else {
                        model.view_bar(view_idx).map(|bar| bar.close)
                    };
                    if let Some(v) = scalar {
                        consider(v);
                    }
                }
            }
        }
        if let Some(source_index) = model.view_source_index(view_idx) {
            for_each_pane_value(pane_index, source_index, &mut consider);
        }

        if let Some((best_dist, best_y, best_value)) = best
            && best_dist <= max_snap_px
        {
            let clamped_y = best_y.clamp(pane_rect.top, pane_rect.bottom());
            let snapped_value = if (clamped_y - best_y).abs() <= 1e-9 {
                Some(best_value)
            } else {
                proj.y_to_value(clamped_y)
            };
            (clamped_y, snapped_value, true)
        } else {
            (wy, proj.y_to_value(wy), false)
        }
    } else {
        (wy, proj.y_to_value(wy), false)
    };

    if non_negative {
        value = value.map(|v| v.max(0.0));
    }

    Some(ResolvedCrosshair {
        pane_index,
        in_plot_x,
        show_horizontal: true,
        x,
        y,
        nearest_index,
        timestamp,
        value,
        snapped,
    })
}

/// Resolves an externally synchronized timestamp into a vertical-only crosshair
/// (for multi-chart linked layouts across equal or different timeframes).
pub(crate) fn resolve_external_crosshair(
    timestamp: i64,
    mode: CrosshairMode,
    plot_x: f64,
    plot_w: f64,
    model: &ChartModel,
    time_projection: Option<&TimeProjection>,
) -> Option<ResolvedCrosshair> {
    if mode == CrosshairMode::Hidden {
        return None;
    }
    let proj = time_projection?;
    let n = model.view_len();
    if n == 0 {
        return None;
    }
    let lb = model.view_lower_bound_timestamp(timestamp);
    let idx = if lb < n && model.view_timestamp(lb) == Some(timestamp) {
        lb
    } else if lb > 0 && lb < n {
        // Containing-bar convention for cross-timeframe sync (e.g. 10:05 -> 10:00 1h bar).
        lb - 1
    } else if lb == n {
        if n < 2 {
            return None;
        }
        let last_ts = model.view_timestamp(n - 1)?;
        // Use the minimum positive step over the last up to 8 intervals so a
        // weekend or session gap before the tail bar does not inflate the window.
        let mut tail_step = i64::MAX;
        for i in n.saturating_sub(9)..(n - 1) {
            if let (Some(t0), Some(t1)) = (model.view_timestamp(i), model.view_timestamp(i + 1)) {
                let dt = t1.saturating_sub(t0);
                if dt > 0 && dt < tail_step {
                    tail_step = dt;
                }
            }
        }
        if tail_step != i64::MAX && tail_step > 0 && timestamp < last_ts.saturating_add(tail_step) {
            n - 1
        } else {
            return None;
        }
    } else {
        return None;
    };
    let x = proj.bar_center_x(idx)?;
    if !x.is_finite() || x < plot_x || x > plot_x + plot_w {
        return None;
    }
    Some(ResolvedCrosshair {
        pane_index: 0,
        in_plot_x: true,
        show_horizontal: false,
        x,
        y: 0.0,
        nearest_index: Some(idx),
        timestamp: model.view_timestamp(idx),
        value: None,
        snapped: false,
    })
}

/// Resolves a programmatically pinned crosshair onto pane/time coordinates.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_pinned_crosshair(
    pinned: &PinnedCrosshair,
    mode: CrosshairMode,
    plot_x: f64,
    plot_w: f64,
    model: &ChartModel,
    time_projection: Option<&TimeProjection>,
    panes: &[PaneAxis],
    rects: &[PaneRect],
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    label_font_size: f32,
    mut projection_at: impl FnMut(usize) -> Option<(ValueProjection, bool)>,
) -> Option<ResolvedCrosshair> {
    if mode == CrosshairMode::Hidden || panes.is_empty() {
        return None;
    }
    let pane_index = panes.iter().position(|axis| axis.id == pinned.pane)?;
    let pane_rect = *rects.get(pane_index)?;
    let axis = panes.get(pane_index)?;
    let (proj, non_negative) = projection_at(pane_index).or_else(|| {
        let non_neg = axis.is_non_negative(model, main_series_style, main_series_visible);
        let (proj_h, _) = pane_effective_height(
            pane_rect.height,
            non_neg,
            axis.scale.is_inverted(),
            axis.scale.mode(),
            axis.scale.min(),
            label_font_size,
        );
        axis.scale
            .projection(pane_rect.top, proj_h)
            .map(|p| (p, non_neg))
    })?;
    let y_opt = proj.value_to_y(pinned.value);
    let show_horizontal =
        y_opt.is_some_and(|y| y.is_finite() && y >= pane_rect.top && y <= pane_rect.bottom());
    let y = y_opt.filter(|v| v.is_finite()).unwrap_or(0.0);

    let (in_plot_x, x, nearest_index, timestamp) = match pinned.timestamp {
        Some(ts) => {
            match resolve_external_crosshair(ts, mode, plot_x, plot_w, model, time_projection) {
                Some(ext) => (true, ext.x, ext.nearest_index, ext.timestamp),
                None => (false, 0.0, None, None),
            }
        }
        None => (false, 0.0, None, None),
    };
    if !show_horizontal && !in_plot_x {
        return None;
    }
    let value = show_horizontal.then_some(if non_negative {
        pinned.value.max(0.0)
    } else {
        pinned.value
    });
    Some(ResolvedCrosshair {
        pane_index,
        in_plot_x,
        show_horizontal,
        x,
        y,
        nearest_index,
        timestamp,
        value,
        snapped: false,
    })
}

impl ChartRuntime {
    pub(crate) fn crosshair_mode(&self) -> CrosshairMode {
        self.options.crosshair_mode
    }

    pub(crate) fn effective_crosshair_mode(&self) -> CrosshairMode {
        self.options
            .crosshair_mode
            .resolve_with_temporary_magnet(self.temporary_magnet_active)
    }

    pub(crate) fn temporary_magnet_active(&self) -> bool {
        self.temporary_magnet_active
    }

    pub(crate) fn set_crosshair_mode(&mut self, mode: CrosshairMode) -> bool {
        if self.options.crosshair_mode == mode {
            return false;
        }
        self.options.crosshair_mode = mode;
        self.invalidate_crosshair_cache();
        true
    }

    pub(crate) fn set_temporary_magnet(&mut self, held: bool) -> bool {
        if self.temporary_magnet_active == held {
            return false;
        }
        self.temporary_magnet_active = held;
        self.invalidate_crosshair_cache();
        true
    }

    pub(crate) fn external_crosshair(&self) -> Option<i64> {
        self.external_crosshair_timestamp
    }

    pub(crate) fn set_external_crosshair(&mut self, timestamp: Option<i64>) -> bool {
        if self.external_crosshair_timestamp == timestamp {
            return false;
        }
        self.external_crosshair_timestamp = timestamp;
        true
    }

    pub(crate) fn pinned_crosshair(&self) -> Option<PinnedCrosshair> {
        self.pinned_crosshair.clone()
    }

    pub(crate) fn try_set_pinned_crosshair(
        &mut self,
        pinned: Option<PinnedCrosshair>,
    ) -> Result<bool, ChartError> {
        if let Some(ref p) = pinned {
            Self::validate_pane(&p.pane)?;
            if !p.value.is_finite() {
                return Err(ChartError::InvalidOption {
                    field: "pinned_crosshair.value",
                    value: p.value,
                });
            }
        }
        if self.pinned_crosshair == pinned {
            return Ok(false);
        }
        self.pinned_crosshair = pinned;
        Ok(true)
    }

    pub(crate) fn resolve_crosshair_with_rects(
        &self,
        cursor_local: (f64, f64),
        mode: CrosshairMode,
        rects: &[PaneRect],
        time_projection: Option<&TimeProjection>,
    ) -> Option<ResolvedCrosshair> {
        if mode == CrosshairMode::Hidden || self.panes.is_empty() {
            return None;
        }
        let bounds = self.bounds?;
        let (local_plot_x, local_plot_y, plot_w, stack_height) = self.plot_area()?;
        let x0 = f32::from(bounds.origin.x) as f64;
        let y0 = f32::from(bounds.origin.y) as f64;
        let plot_x = x0 + local_plot_x;
        let plot_y = y0 + local_plot_y;
        let stack_bottom = plot_y + stack_height;
        let local_cursor = (cursor_local.0 - local_plot_x, cursor_local.1 - local_plot_y);
        let external_series = &self.external_series;

        resolve_crosshair(
            local_cursor,
            mode,
            plot_x,
            plot_y,
            plot_w,
            plot_x + plot_w + self.effective_value_axis_width(),
            stack_bottom,
            &self.model,
            time_projection,
            &self.panes,
            rects,
            Some(self.main_pane_slot),
            self.main_series_style,
            self.main_series_visible,
            self.style.label_font_size,
            |_| None,
            |pane_slot, source_index, visit| {
                for entry in external_series {
                    if !entry.visible
                        || entry.pane_slot != pane_slot
                        || !entry.value_scale.is_right()
                    {
                        continue;
                    }
                    if let Some(series_index) = entry.index_map.get(source_index).copied().flatten()
                        && let Some(Some(value)) = entry.series.values().get(series_index).copied()
                    {
                        visit(value);
                    }
                }
            },
        )
    }

    fn crosshair_cache_key(
        &self,
        cursor_local: (f64, f64),
        mode: CrosshairMode,
    ) -> Option<CrosshairCacheKey> {
        let bounds = self.bounds?;
        let mut panes_hasher = DefaultHasher::new();
        self.panes.len().hash(&mut panes_hasher);
        self.main_pane_slot.hash(&mut panes_hasher);
        for axis in &self.panes {
            axis.id.is_main().hash(&mut panes_hasher);
            axis.weight.to_bits().hash(&mut panes_hasher);
            axis.all_non_negative.hash(&mut panes_hasher);
            axis.has_histogram.hash(&mut panes_hasher);
            axis.scale.is_inverted().hash(&mut panes_hasher);
            std::mem::discriminant(&axis.scale.mode()).hash(&mut panes_hasher);
            axis.scale.min().to_bits().hash(&mut panes_hasher);
            axis.scale.max().to_bits().hash(&mut panes_hasher);
            axis.scale.base().to_bits().hash(&mut panes_hasher);
        }
        let main_style_disc = match self.main_series_style {
            MainSeriesStyle::Candlestick => 0,
            MainSeriesStyle::HollowCandlestick => 1,
            MainSeriesStyle::OhlcBar => 2,
            MainSeriesStyle::Scalar(_) => 3,
        };
        let is_scalar_main = self.model.is_scalar_main();
        let primary_rev = if is_scalar_main {
            self.model.main_series().map_or(0, |s| s.revision())
        } else {
            self.model.store().revision()
        };
        Some(CrosshairCacheKey {
            cache_rev: self.crosshair_cache_rev,
            cursor_x_bits: cursor_local.0.to_bits(),
            cursor_y_bits: cursor_local.1.to_bits(),
            mode,
            bounds_bits: [
                (f32::from(bounds.origin.x) as f64).to_bits(),
                (f32::from(bounds.origin.y) as f64).to_bits(),
                (f32::from(bounds.size.width) as f64).to_bits(),
                (f32::from(bounds.size.height) as f64).to_bits(),
            ],
            layout_bits: [
                self.effective_left_axis_width().to_bits(),
                self.effective_value_axis_width().to_bits(),
                self.effective_time_axis_height().to_bits(),
            ],
            bar_spacing_bits: self.model.time_scale().bar_spacing().to_bits(),
            right_offset_bits: self.model.time_scale().right_offset().to_bits(),
            store_id: self.model.store().id(),
            is_scalar_main,
            primary_rev,
            primary_gen: self.model.primary_generation(),
            view_rev: self.model.view_revision(),
            view_len: self.model.view_len(),
            style_rev: self.style_revision,
            main_series_visible: self.main_series_visible,
            main_style_disc,
            panes_hash: panes_hasher.finish(),
        })
    }

    /// Cached variant of [`Self::resolve_crosshair_with_rects`] sharing
    /// `self.crosshair_cache` without re-borrowing `self.hit_rects_scratch`.
    ///
    /// Callers must pass `rects` computed from `self.panes` and the current
    /// `self.plot_area()` origin/height, and `time_projection` computed from
    /// `self.model.time_projection(plot_x, plot_w)`.
    pub(crate) fn resolve_crosshair_cached_with_rects(
        &self,
        cursor_local: (f64, f64),
        mode: CrosshairMode,
        rects: &[PaneRect],
        time_projection: Option<&TimeProjection>,
    ) -> Option<ResolvedCrosshair> {
        debug_assert_eq!(rects.len(), self.panes.len());
        debug_assert_eq!(
            time_projection.map(TimeProjection::bar_spacing),
            self.bounds
                .and_then(|_| self.plot_area())
                .map(|_| self.model.time_scale().bar_spacing())
                .filter(|_| time_projection.is_some())
        );
        if mode == CrosshairMode::Hidden || self.panes.is_empty() {
            return None;
        }
        let key = self.crosshair_cache_key(cursor_local, mode)?;
        let cached_hit = self
            .crosshair_cache
            .borrow()
            .as_ref()
            .filter(|(cached_key, _)| *cached_key == key)
            .map(|(_, cached)| *cached);
        if let Some(hit) = cached_hit {
            return hit;
        }
        let resolved =
            self.resolve_crosshair_with_rects(cursor_local, mode, rects, time_projection);
        *self.crosshair_cache.borrow_mut() = Some((key, resolved));
        resolved
    }

    pub(crate) fn resolve_crosshair_at(
        &self,
        cursor_local: (f64, f64),
        mode: CrosshairMode,
    ) -> Option<ResolvedCrosshair> {
        if mode == CrosshairMode::Hidden || self.panes.is_empty() {
            return None;
        }
        let key = self.crosshair_cache_key(cursor_local, mode)?;
        let cached_hit = self
            .crosshair_cache
            .borrow()
            .as_ref()
            .filter(|(cached_key, _)| *cached_key == key)
            .map(|(_, cached)| *cached);
        if let Some(hit) = cached_hit {
            return hit;
        }
        let bounds = self.bounds?;
        let (local_plot_x, local_plot_y, plot_w, stack_height) = self.plot_area()?;
        let plot_x = f32::from(bounds.origin.x) as f64 + local_plot_x;
        let plot_y = f32::from(bounds.origin.y) as f64 + local_plot_y;
        let mut rects = self.hit_rects_scratch.borrow_mut();
        pane_rects_into(plot_y, stack_height, &self.panes, &mut rects);
        let time_projection = self.model.time_projection(plot_x, plot_w);
        let resolved =
            self.resolve_crosshair_with_rects(cursor_local, mode, &rects, time_projection.as_ref());
        *self.crosshair_cache.borrow_mut() = Some((key, resolved));
        resolved
    }

    /// Returns `(pane, timestamp, value)` for the LOCAL crosshair under the
    /// current cursor using the effective [`CrosshairMode`], or `None` when
    /// hidden or outside the plot value area. Intentionally ignores
    /// `external_crosshair_timestamp` so multi-chart sync never loops.
    pub(crate) fn crosshair_snapshot(&self) -> Option<(PaneId, i64, f64)> {
        let local = self.pointer.cursor_local?;
        if !self.point_in_bounds(local) {
            return None;
        }
        let resolved = self.resolve_crosshair_at(local, self.effective_crosshair_mode())?;
        if !resolved.in_plot_x {
            return None;
        }
        let timestamp = resolved.timestamp?;
        let value = resolved.value?;
        let pane = self.panes.get(resolved.pane_index)?.id.clone();
        Some((pane, timestamp, value))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, Modifiers, MouseButton, point, px, size};
    use gpui_klinechart_core::{Bar, ValueConstraint, ValueSeries};

    use super::{
        MAGNET_WEAK_THRESHOLD_PX, mouse_up_out_temporary_magnet, resolve_crosshair,
        resolve_external_crosshair,
    };
    use crate::callbacks::{ChartHitRegion, PointerEventKind};
    use crate::layout::pane_rects;
    use crate::options::CrosshairMode;
    use crate::pane::PaneId;
    use crate::runtime::ChartRuntime;
    use crate::style::{
        AreaStyle, HistogramStyleOverrides, MainSeriesStyle, SeriesAppearance, SeriesStyle,
    };

    fn ohlc_bar(ts: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar::new(ts, open, high, low, close, 100.0).unwrap()
    }

    #[test]
    fn crosshair_mode_temporary_magnet_resolution_matches_lwc_semantics() {
        assert!(!CrosshairMode::Normal.is_magnet());
        assert!(CrosshairMode::Magnet.is_magnet());
        assert!(CrosshairMode::MagnetWeak.is_magnet());
        assert!(!CrosshairMode::Hidden.is_magnet());

        assert_eq!(
            CrosshairMode::Normal.resolve_with_temporary_magnet(false),
            CrosshairMode::Normal
        );
        assert_eq!(
            CrosshairMode::Normal.resolve_with_temporary_magnet(true),
            CrosshairMode::Magnet
        );
        assert_eq!(
            CrosshairMode::Magnet.resolve_with_temporary_magnet(false),
            CrosshairMode::Magnet
        );
        assert_eq!(
            CrosshairMode::Magnet.resolve_with_temporary_magnet(true),
            CrosshairMode::Magnet
        );
        assert_eq!(
            CrosshairMode::MagnetWeak.resolve_with_temporary_magnet(false),
            CrosshairMode::MagnetWeak
        );
        assert_eq!(
            CrosshairMode::MagnetWeak.resolve_with_temporary_magnet(true),
            CrosshairMode::Magnet
        );
        assert_eq!(
            CrosshairMode::Hidden.resolve_with_temporary_magnet(false),
            CrosshairMode::Hidden
        );
        assert_eq!(
            CrosshairMode::Hidden.resolve_with_temporary_magnet(true),
            CrosshairMode::Hidden
        );
    }

    #[test]
    fn magnet_and_magnet_weak_snap_ohlc_scalar_and_named_pane_values() {
        let mut runtime = ChartRuntime::new();
        runtime.set_bounds(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(800.0), px(600.0)),
        ));
        let bars: Vec<Bar> = (0..10)
            .map(|i| ohlc_bar(i * 60, 100.0, 110.0, 90.0, 105.0))
            .collect();
        runtime.try_set_bars(&bars, 0.15).unwrap();
        runtime.fit_content();
        let (plot_x, plot_y, plot_w, stack_h) = runtime.plot_area().unwrap();
        let rects = pane_rects(plot_y, stack_h, &runtime.panes);
        let main_proj = runtime.panes[0]
            .scale
            .projection(rects[0].top, rects[0].height)
            .unwrap();
        let bar_x = runtime
            .model
            .time_projection(plot_x, plot_w)
            .unwrap()
            .bar_center_x(5)
            .unwrap();
        let high_y = main_proj.value_to_y(110.0).unwrap();
        let low_y = main_proj.value_to_y(90.0).unwrap();
        let far_y = (high_y - (MAGNET_WEAK_THRESHOLD_PX + 12.0)).max(rects[0].top + 1.0);
        assert!((high_y - far_y).abs() > MAGNET_WEAK_THRESHOLD_PX);
        let near_y = high_y - 10.0;

        // Hidden returns None even if cursor is inside the plot.
        assert!(
            runtime
                .resolve_crosshair_at((bar_x, near_y), CrosshairMode::Hidden)
                .is_none()
        );

        // Normal leaves Y free and unsnapped.
        let normal = runtime
            .resolve_crosshair_at((bar_x, near_y), CrosshairMode::Normal)
            .unwrap();
        assert!(!normal.snapped);
        assert!(normal.show_horizontal);
        assert!((normal.y - near_y).abs() < 1e-9);

        // MagnetWeak snaps when within 28px and stays free beyond 28px.
        let weak_near = runtime
            .resolve_crosshair_at((bar_x, near_y), CrosshairMode::MagnetWeak)
            .unwrap();
        assert!(weak_near.snapped);
        assert_eq!(weak_near.value, Some(110.0));
        assert!((weak_near.y - high_y).abs() < 1e-9);

        let weak_far = runtime
            .resolve_crosshair_at((bar_x, far_y), CrosshairMode::MagnetWeak)
            .unwrap();
        assert!(!weak_far.snapped);
        assert!((weak_far.y - far_y).abs() < 1e-9);

        // Strong Magnet snaps even far beyond 28px.
        let strong_far = runtime
            .resolve_crosshair_at((bar_x, far_y), CrosshairMode::Magnet)
            .unwrap();
        assert!(strong_far.snapped);
        assert_eq!(strong_far.value, Some(110.0));
        assert!((strong_far.y - high_y).abs() < 1e-9);

        // Closer to low snaps to 90.0.
        let strong_low = runtime
            .resolve_crosshair_at((bar_x, low_y + 15.0), CrosshairMode::Magnet)
            .unwrap();
        assert!(strong_low.snapped);
        assert_eq!(strong_low.value, Some(90.0));

        // External NonNegative pane snaps to series value and clamps >= 0.0.
        let mut vol = ValueSeries::with_constraint(ValueConstraint::NonNegative);
        let pts: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(250.0))).collect();
        vol.try_replace_all(&pts).unwrap();
        runtime
            .try_add_series(
                vol,
                PaneId::named("vol"),
                SeriesAppearance::ThemeHistogram {
                    use_candle_colors: false,
                    overrides: HistogramStyleOverrides::default(),
                },
            )
            .unwrap();
        runtime.refit_auto_panes();
        let sub_rects = runtime.pane_layout().unwrap();
        let sub_mid_y = sub_rects[1].top + sub_rects[1].height * 0.5;
        let sub_snap = runtime
            .resolve_crosshair_at((bar_x, sub_mid_y), CrosshairMode::Magnet)
            .unwrap();
        assert_eq!(sub_snap.pane_index, 1);
        assert!(sub_snap.snapped);
        assert_eq!(sub_snap.value, Some(250.0));

        // Moving named pane above Main keeps resolution aligned with slot order.
        runtime.try_move_pane(&PaneId::named("vol"), 0).unwrap();
        let moved_rects = runtime.pane_layout().unwrap();
        let moved_vol_y = moved_rects[0].top + moved_rects[0].height * 0.5;
        let moved_snap = runtime
            .resolve_crosshair_at((bar_x, moved_vol_y), CrosshairMode::Magnet)
            .unwrap();
        assert_eq!(moved_snap.pane_index, 0);
        assert_eq!(moved_snap.value, Some(250.0));

        // Direct pure `resolve_crosshair` test for scalar main series mode.
        let mut scalar_runtime = ChartRuntime::new();
        scalar_runtime.set_bounds(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(800.0), px(600.0)),
        ));
        let mut equity = ValueSeries::new();
        equity
            .try_replace_all(&[(0, Some(10.0)), (60, Some(20.0)), (120, Some(30.0))])
            .unwrap();
        scalar_runtime
            .try_set_main_series(equity, SeriesStyle::Area(AreaStyle::dark()), 0.1)
            .unwrap();
        scalar_runtime.fit_content();
        let (sx, sy, sw, sh) = scalar_runtime.plot_area().unwrap();
        let srects = pane_rects(sy, sh, &scalar_runtime.panes);
        let stproj = scalar_runtime.model.time_projection(sx, sw);
        let sbar_x = stproj.as_ref().unwrap().bar_center_x(1).unwrap();
        let resolved = resolve_crosshair(
            (sbar_x - sx, srects[0].top + 10.0 - sy),
            CrosshairMode::Magnet,
            sx,
            sy,
            sw,
            sx + sw,
            sy + sh,
            &scalar_runtime.model,
            stproj.as_ref(),
            &scalar_runtime.panes,
            &srects,
            Some(0),
            MainSeriesStyle::Scalar(SeriesStyle::Area(AreaStyle::dark())),
            true,
            12.0,
            |_| None,
            |_, _, _| {},
        )
        .unwrap();
        assert!(resolved.snapped);
        assert_eq!(resolved.value, Some(20.0));
    }

    #[test]
    fn resolve_external_crosshair_handles_exact_cross_tf_tail_and_out_of_range() {
        let mut runtime = ChartRuntime::new();
        runtime.set_bounds(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(800.0), px(600.0)),
        ));
        // 1h bars at 0, 3600, 7200, 10800.
        let bars: Vec<Bar> = (0..4)
            .map(|i| ohlc_bar(i * 3600, 100.0, 110.0, 90.0, 105.0))
            .collect();
        runtime.try_set_bars(&bars, 0.05).unwrap();
        runtime.fit_content();
        let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
        let proj = runtime.model.time_projection(plot_x, plot_w);

        // Hidden suppresses external crosshair.
        assert!(
            resolve_external_crosshair(
                3600,
                CrosshairMode::Hidden,
                plot_x,
                plot_w,
                &runtime.model,
                proj.as_ref()
            )
            .is_none()
        );
        // Exact bar match.
        let exact = resolve_external_crosshair(
            3600,
            CrosshairMode::Normal,
            plot_x,
            plot_w,
            &runtime.model,
            proj.as_ref(),
        )
        .unwrap();
        assert!(!exact.show_horizontal);
        assert_eq!(exact.nearest_index, Some(1));
        assert_eq!(exact.timestamp, Some(3600));
        assert_eq!(exact.value, None);

        // Cross-timeframe interior timestamp (01:15 -> 01:00 bar).
        let interior = resolve_external_crosshair(
            4500,
            CrosshairMode::Normal,
            plot_x,
            plot_w,
            &runtime.model,
            proj.as_ref(),
        )
        .unwrap();
        assert_eq!(interior.nearest_index, Some(1));
        assert_eq!(interior.timestamp, Some(3600));

        // Inside live tail candle half-open window [10800, 14400) snaps to tail bar 3.
        let tail = resolve_external_crosshair(
            14_399,
            CrosshairMode::Normal,
            plot_x,
            plot_w,
            &runtime.model,
            proj.as_ref(),
        )
        .unwrap();
        assert_eq!(tail.nearest_index, Some(3));

        // Exact right boundary (14400 = next candle open), before first bar, or past tail returns None.
        assert!(
            resolve_external_crosshair(
                14_400,
                CrosshairMode::Normal,
                plot_x,
                plot_w,
                &runtime.model,
                proj.as_ref()
            )
            .is_none()
        );
        assert!(
            resolve_external_crosshair(
                -1,
                CrosshairMode::Normal,
                plot_x,
                plot_w,
                &runtime.model,
                proj.as_ref()
            )
            .is_none()
        );
        assert!(
            resolve_external_crosshair(
                15_000,
                CrosshairMode::Normal,
                plot_x,
                plot_w,
                &runtime.model,
                proj.as_ref()
            )
            .is_none()
        );

        // Weekend gap before the tail bar must not inflate the tail snap window.
        let gapped_bars = vec![
            ohlc_bar(0, 100.0, 110.0, 90.0, 105.0),
            ohlc_bar(3600, 100.0, 110.0, 90.0, 105.0),
            ohlc_bar(7200, 100.0, 110.0, 90.0, 105.0),
            ohlc_bar(7200 + 48 * 3600, 100.0, 110.0, 90.0, 105.0),
        ];
        runtime.try_set_bars(&gapped_bars, 0.05).unwrap();
        runtime.fit_content();
        let proj_gap = runtime.model.time_projection(plot_x, plot_w);
        let tail_ts = gapped_bars.last().unwrap().timestamp;
        assert!(
            resolve_external_crosshair(
                tail_ts + 3599,
                CrosshairMode::Normal,
                plot_x,
                plot_w,
                &runtime.model,
                proj_gap.as_ref()
            )
            .is_some()
        );
        assert!(
            resolve_external_crosshair(
                tail_ts + 10 * 3600,
                CrosshairMode::Normal,
                plot_x,
                plot_w,
                &runtime.model,
                proj_gap.as_ref()
            )
            .is_none()
        );
    }

    #[test]
    fn build_pointer_event_uses_magnet_snapped_coordinates_only_when_magnet_active() {
        let mut runtime = ChartRuntime::new();
        runtime.set_bounds(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(800.0), px(600.0)),
        ));
        let bars: Vec<Bar> = (0..10)
            .map(|i| ohlc_bar(i * 60, 100.0, 110.0, 90.0, 105.0))
            .collect();
        runtime.try_set_bars(&bars, 0.05).unwrap();
        runtime.fit_content();
        let (plot_x, plot_y, plot_w, stack_h) = runtime.plot_area().unwrap();
        let rects = pane_rects(plot_y, stack_h, &runtime.panes);
        let main_proj = runtime.panes[0]
            .scale
            .projection(rects[0].top, rects[0].height)
            .unwrap();
        let bar_x = runtime
            .model
            .time_projection(plot_x, plot_w)
            .unwrap()
            .bar_center_x(4)
            .unwrap();
        let off_y = main_proj.value_to_y(110.0).unwrap() - 40.0;
        let win_pos = point(px((bar_x + 4.0) as f32), px(off_y.max(10.0) as f32));

        let normal_ev = runtime.build_pointer_event(
            PointerEventKind::Move,
            Some(MouseButton::Left),
            Modifiers::default(),
            win_pos,
            None,
        );
        assert_eq!(normal_ev.region, ChartHitRegion::Plot);
        assert!((normal_ev.value.unwrap() - 110.0).abs() > 0.5);

        runtime.set_crosshair_mode(CrosshairMode::Magnet);
        let magnet_ev = runtime.build_pointer_event(
            PointerEventKind::Move,
            Some(MouseButton::Left),
            Modifiers::default(),
            win_pos,
            None,
        );
        assert_eq!(magnet_ev.logical_index, Some(4.0));
        assert_eq!(magnet_ev.timestamp, Some(bars[4].timestamp));
        assert_eq!(magnet_ev.value, Some(110.0));
    }

    #[test]
    fn mouse_up_out_temporary_magnet_preserves_idle_and_clears_on_drag_release() {
        assert_eq!(mouse_up_out_temporary_magnet(false), None);
        assert_eq!(mouse_up_out_temporary_magnet(true), Some(false));
    }

    #[test]
    fn magnet_ignores_left_and_overlay_series_on_right_scale() {
        use crate::pane::ValueScaleId;
        use crate::style::LineStyleOverrides;

        let mut runtime = ChartRuntime::new();
        runtime.set_bounds(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(800.0), px(600.0)),
        ));
        let bars: Vec<Bar> = (0..10)
            .map(|i| ohlc_bar(i * 60, 100.0, 110.0, 90.0, 100.0))
            .collect();
        runtime.try_set_bars(&bars, 0.1).unwrap();
        runtime.fit_content();

        // Add visible Left and Overlay series whose raw values sit right inside the Right range.
        let mut left_series = ValueSeries::new();
        let left_pts: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(104.0))).collect();
        left_series.try_replace_all(&left_pts).unwrap();
        runtime
            .try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::Left,
                left_series,
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: LineStyleOverrides::default(),
                },
            )
            .unwrap();

        let mut ovr_series = ValueSeries::new();
        let ovr_pts: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(105.0))).collect();
        ovr_series.try_replace_all(&ovr_pts).unwrap();
        runtime
            .try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::overlay("ovr"),
                ovr_series,
                SeriesAppearance::ThemeLine {
                    palette_slot: 1,
                    overrides: LineStyleOverrides::default(),
                },
            )
            .unwrap();

        let (plot_x, plot_y, plot_w, stack_h) = runtime.plot_area().unwrap();
        let rects = pane_rects(plot_y, stack_h, &runtime.panes);
        let main_proj = runtime.panes[0]
            .scale
            .projection(rects[0].top, rects[0].height)
            .unwrap();
        let bar_x = runtime
            .model
            .time_projection(plot_x, plot_w)
            .unwrap()
            .bar_center_x(5)
            .unwrap();
        let probe_y = main_proj.value_to_y(104.5).unwrap();
        let snapped = runtime
            .resolve_crosshair_at((bar_x, probe_y), CrosshairMode::Magnet)
            .unwrap();
        assert!(snapped.snapped);
        assert!(
            matches!(snapped.value, Some(v) if v == 100.0 || v == 110.0),
            "magnet must snap only to Right-scale targets, got {:?}",
            snapped.value
        );
    }
}
