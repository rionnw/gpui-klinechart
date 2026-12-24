//! Viewport navigation, time-scale bounds, and coordinate-query methods on [`KLineChart`].

use std::ops::Range;

use gpui_kit::{Bounds, Context, Pixels, Point};

use crate::error::ChartError;
use crate::layout::ChartLayoutMetrics;
use crate::pane::{PaneId, ValueScaleId};

use super::KLineChart;

/// Viewport, time scale & coordinate queries.
impl KLineChart {
    /// Fits all visible bars into the time axis, re-enables automatic fitting
    /// for all panes, and repaints.
    pub fn fit_content(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().fit_content();
        self.notify_after_change(cx);
    }

    /// Restores the default bar spacing and right offset from chart options,
    /// refits auto axes, and repaints.
    pub fn restore_default_time_scale(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().restore_default_time_scale();
        self.notify_after_change(cx);
    }

    /// Sets the time-axis bar spacing (clamped to the configured bounds) and
    /// refits enabled auto axes.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::TimeScale`] for non-finite or non-positive spacing.
    pub fn try_set_bar_spacing(
        &mut self,
        spacing: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_bar_spacing(spacing))
    }

    /// Multiplies the active time-axis bar spacing by `factor` (clamped to
    /// configured bounds) around optional `anchor_window_x` (defaults to the
    /// horizontal plot center), refits auto axes, and repaints.
    ///
    /// Returns `Ok(true)` when the viewport changed.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidOption`] when `factor` is non-finite or
    /// non-positive.
    pub fn try_zoom_by(
        &mut self,
        factor: f64,
        anchor_window_x: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_zoom_by(factor, anchor_window_x))
    }

    /// Sets the time-axis right offset in bar slots (clamped to the dynamic
    /// visible-bars and edge-lock bounds) and refits enabled auto axes.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::TimeScale`] for non-finite offsets.
    pub fn try_set_right_offset(
        &mut self,
        offset: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_right_offset(offset))
    }

    /// Returns the continuous visible logical index range `(from, to)` for the
    /// current viewport, or `None` when empty or not yet laid out.
    #[must_use]
    pub fn visible_logical_range(&self) -> Option<(f64, f64)> {
        self.state.borrow().visible_logical_range()
    }

    /// Returns `(from_timestamp, to_timestamp)` of the earliest and latest
    /// visible view bars, or `None` when no view bar is visible.
    #[must_use]
    pub fn visible_time_range(&self) -> Option<(i64, i64)> {
        self.state.borrow().visible_time_range()
    }

    /// Returns the discrete visible view-index range `start..end` for the
    /// current viewport, or `None` when empty or not yet laid out.
    #[must_use]
    pub fn visible_bar_range(&self) -> Option<Range<usize>> {
        let state = self.state.borrow();
        state.visible_bar_range()
    }

    /// Returns the raw unpadded finite visible data bounds `(min, max)` on
    /// `pane`'s primary right scale across [`Self::visible_bar_range`], or
    /// `None` when the pane is absent, the chart is empty or not yet laid out,
    /// or no finite values are visible.
    ///
    /// For [`PaneId::Main`], folds the visible main series (respecting
    /// [`Self::is_main_series_visible`]) with visible external series and
    /// primitive `autoscale_info` bounds on the primary right scale. Unlike
    /// [`Self::pane_scale_range`], this omits padding, margins, manual zoom,
    /// histogram baselines, and logarithmic/non-negative autoscaling clamps.
    #[must_use]
    pub fn visible_value_range(&self, pane: &PaneId) -> Option<(f64, f64)> {
        let state = self.state.borrow();
        state.visible_value_range(pane)
    }

    /// Updates `bar_spacing` and `right_offset` to fit logical range
    /// `[from, to]` into the current viewport and refits enabled auto axes.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::TimeScale`] when bounds are non-finite or
    /// `to < from`.
    pub fn try_set_logical_range(
        &mut self,
        from: f64,
        to: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_logical_range(from, to))
    }

    /// Fits the visible viewport to timestamps `[from, to]` and refits enabled
    /// auto axes. Non-exact timestamps resolve to their containing bar (clamped
    /// to the first/last view bar) so cross-timeframe sync aligns consistently
    /// with [`Self::set_external_crosshair`].
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidTimeRange`] when `from > to`, or
    /// [`ChartError::TimeScale`] when the resulting logical range is rejected.
    pub fn try_set_visible_time_range(
        &mut self,
        from: i64,
        to: i64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_visible_time_range(from, to))
    }

    /// Scrolls back to the latest bar (`default_right_offset`) while preserving
    /// the current zoom (`bar_spacing`).
    pub fn scroll_to_realtime(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().scroll_to_realtime();
        self.notify_after_change(cx);
    }

    /// Scrolls horizontally so `timestamp` sits centered in the viewport while
    /// preserving the current zoom (`bar_spacing`). Returns `false` when the
    /// chart is empty or not yet laid out.
    pub fn scroll_to_time_preserving_zoom(
        &mut self,
        timestamp: i64,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = self
            .state
            .borrow_mut()
            .scroll_to_time_preserving_zoom(timestamp);
        if changed {
            self.notify_after_change(cx);
        }
        changed
    }

    /// Projects a timestamp onto horizontal window coordinates using the active
    /// view timeline (exact match, interior interpolation, or edge extrapolation).
    #[must_use]
    pub fn time_to_x(&self, timestamp: i64) -> Option<f64> {
        self.state.borrow().time_to_x(timestamp)
    }

    /// Projects a continuous logical bar index onto horizontal window coordinates.
    #[must_use]
    pub fn logical_to_x(&self, logical_index: f64) -> Option<f64> {
        self.state.borrow().logical_to_x(logical_index)
    }

    /// Converts a window-space horizontal coordinate to a continuous logical bar index.
    #[must_use]
    pub fn x_to_logical(&self, window_x: f64) -> Option<f64> {
        self.state.borrow().x_to_logical(window_x)
    }

    /// Converts a window-space horizontal coordinate to an interpolated timestamp.
    #[must_use]
    pub fn x_to_time(&self, window_x: f64) -> Option<i64> {
        self.state.borrow().x_to_time(window_x)
    }

    /// Projects a raw value onto vertical window coordinates in `pane`'s scale.
    #[must_use]
    pub fn value_to_y(&self, pane: &PaneId, value: f64) -> Option<f64> {
        self.state.borrow().value_to_y(pane, value)
    }

    /// Converts a window-space vertical coordinate into a raw value in `pane`'s scale.
    #[must_use]
    pub fn y_to_value(&self, pane: &PaneId, window_y: f64) -> Option<f64> {
        self.state.borrow().y_to_value(pane, window_y)
    }

    /// Projects a raw value onto vertical window coordinates in `scale` on
    /// `pane` (returns `None` when the pane or scale is unregistered).
    #[must_use]
    pub fn value_to_y_for(&self, pane: &PaneId, scale: &ValueScaleId, value: f64) -> Option<f64> {
        self.state.borrow().value_to_y_for(pane, scale, value)
    }

    /// Converts a window-space vertical coordinate into a raw value in `scale`
    /// on `pane` (returns `None` when the pane or scale is unregistered).
    #[must_use]
    pub fn y_to_value_for(
        &self,
        pane: &PaneId,
        scale: &ValueScaleId,
        window_y: f64,
    ) -> Option<f64> {
        self.state.borrow().y_to_value_for(pane, scale, window_y)
    }

    /// Returns the pane occupying window vertical coordinate `window_y`.
    #[must_use]
    pub fn pane_at_y(&self, window_y: f64) -> Option<PaneId> {
        self.state.borrow().pane_at_window_y(window_y)
    }

    /// Returns a post-layout geometry snapshot with `container_bounds` in
    /// window coordinates and all sub-regions in chart-local coordinates, or
    /// `None` before layout.
    #[must_use]
    pub fn layout_metrics(&self) -> Option<ChartLayoutMetrics> {
        self.state.borrow().layout_metrics()
    }

    /// Returns the chart-local plot rectangle for `pane`, or `None` before
    /// layout or when `pane` does not exist.
    #[must_use]
    pub fn pane_local_rect(&self, pane: &PaneId) -> Option<Bounds<Pixels>> {
        self.layout_metrics()?.pane_rect(pane)
    }

    /// Converts a GPUI window coordinate into chart-local coordinates relative
    /// to the container origin, or `None` before layout.
    #[must_use]
    pub fn window_to_local(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        self.state.borrow().window_to_local(position)
    }

    /// Converts a chart-local coordinate relative to the container origin into
    /// GPUI window coordinates, or `None` before layout.
    #[must_use]
    pub fn local_to_window(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        self.state.borrow().local_to_window(position)
    }

    /// Projects a timestamp onto horizontal chart-local coordinates using the
    /// active view timeline.
    #[must_use]
    pub fn time_to_local_x(&self, timestamp: i64) -> Option<f64> {
        self.state.borrow().time_to_local_x(timestamp)
    }

    /// Projects a continuous logical bar index onto horizontal chart-local
    /// coordinates.
    #[must_use]
    pub fn logical_to_local_x(&self, logical_index: f64) -> Option<f64> {
        self.state.borrow().logical_to_local_x(logical_index)
    }

    /// Converts a chart-local horizontal coordinate to a continuous logical bar
    /// index.
    #[must_use]
    pub fn local_x_to_logical(&self, local_x: f64) -> Option<f64> {
        self.state.borrow().local_x_to_logical(local_x)
    }

    /// Converts a chart-local horizontal coordinate to an interpolated
    /// timestamp.
    #[must_use]
    pub fn local_x_to_time(&self, local_x: f64) -> Option<i64> {
        self.state.borrow().local_x_to_time(local_x)
    }

    /// Projects a raw value onto vertical chart-local coordinates in `pane`'s
    /// primary scale.
    #[must_use]
    pub fn value_to_local_y(&self, pane: &PaneId, value: f64) -> Option<f64> {
        self.state.borrow().value_to_local_y(pane, value)
    }

    /// Converts a chart-local vertical coordinate into a raw value in `pane`'s
    /// primary scale.
    #[must_use]
    pub fn local_y_to_value(&self, pane: &PaneId, local_y: f64) -> Option<f64> {
        self.state.borrow().local_y_to_value(pane, local_y)
    }

    /// Projects a raw value onto vertical chart-local coordinates in `scale` on
    /// `pane` (returns `None` when the pane or scale is unregistered).
    #[must_use]
    pub fn value_to_local_y_for(
        &self,
        pane: &PaneId,
        scale: &ValueScaleId,
        value: f64,
    ) -> Option<f64> {
        self.state.borrow().value_to_local_y_for(pane, scale, value)
    }

    /// Converts a chart-local vertical coordinate into a raw value in `scale`
    /// on `pane` (returns `None` when the pane or scale is unregistered).
    #[must_use]
    pub fn local_y_to_value_for(
        &self,
        pane: &PaneId,
        scale: &ValueScaleId,
        local_y: f64,
    ) -> Option<f64> {
        self.state
            .borrow()
            .local_y_to_value_for(pane, scale, local_y)
    }

    /// Returns the pane occupying chart-local vertical coordinate `local_y`.
    #[must_use]
    pub fn pane_at_local_y(&self, local_y: f64) -> Option<PaneId> {
        self.state.borrow().pane_at_local_y(local_y)
    }
}
