//! Primary data, bars, bar-color overrides, and main-series methods on [`KLineChart`].

use gpui_kit::Context;
use gpui_klinechart_core::{Bar, BarStore, LastUpdate, ValueSeries};

use crate::error::ChartError;
use crate::style::{BarColorOverride, MainSeriesAppearance, MainSeriesStyle, SeriesAppearance};

use super::KLineChart;

/// Data, bars & main series.
impl KLineChart {
    /// Provides scoped read-only access to the primary [`BarStore`].
    ///
    /// The internal runtime borrow is released before this method returns, so
    /// callers can safely perform follow-up mutations on `&mut self`.
    pub fn with_bar_store<R>(&self, f: impl FnOnce(&BarStore) -> R) -> R {
        let state = self.state.borrow();
        f(state.model.store())
    }

    /// Number of source bars stored before view filtering.
    #[must_use]
    pub fn bar_count(&self) -> usize {
        self.state.borrow().model.store().len()
    }

    /// Number of stored points in the active primary timeline (OHLC bars or
    /// pure scalar [`ValueSeries`] points) before view filtering.
    #[must_use]
    pub fn main_point_count(&self) -> usize {
        self.state.borrow().model.primary_len()
    }

    /// Returns `true` when the main timeline is driven by a pure scalar
    /// [`ValueSeries`] rather than OHLCV bars.
    #[must_use]
    pub fn is_main_series_scalar(&self) -> bool {
        self.state.borrow().is_main_series_scalar()
    }

    /// Current presentation mode of the main pane series.
    #[must_use]
    pub fn main_series_style(&self) -> MainSeriesStyle {
        self.state.borrow().main_series_style()
    }

    /// Returns whether the primary pane series and its last-price marker are
    /// currently visible.
    #[must_use]
    pub fn is_main_series_visible(&self) -> bool {
        self.state.borrow().is_main_series_visible()
    }

    /// Shows or hides the main pane primary series (candles, OHLC bars, or
    /// scalar main series), its last-price line/label, and primary magnet snap
    /// targets while keeping mounted subseries and primitives active.
    pub fn set_main_series_visible(&mut self, visible: bool, cx: &mut Context<Self>) -> bool {
        let changed = self.state.borrow_mut().set_main_series_visible(visible);
        if changed {
            self.mark_dirty(cx, true);
        }
        changed
    }

    /// Returns the optional per-bar color override at `source_index`.
    #[must_use]
    pub fn bar_color(&self, source_index: usize) -> Option<BarColorOverride> {
        self.state.borrow().bar_color(source_index)
    }

    /// Returns `true` when any per-bar candle/OHLC color overrides are stored.
    #[must_use]
    pub fn has_bar_colors(&self) -> bool {
        self.state.borrow().has_bar_colors()
    }

    /// Sets optional per-bar color overrides indexed by source bar index.
    ///
    /// Pass an empty `Vec` or call [`Self::clear_bar_colors`] to restore
    /// theme coloring. Existing overrides are automatically shifted when older
    /// history is prepended via [`Self::try_prepend_bars`], and cleared when
    /// bars are replaced.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::MainSeriesRequiresBars`] while in pure scalar mode,
    /// or [`ChartError::IndexOutOfBounds`] when `colors.len() > bar_count()`.
    pub fn try_set_bar_colors(
        &mut self,
        colors: Vec<Option<BarColorOverride>>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_bar_colors(colors))
    }

    /// Sets or clears one per-bar color override in `O(1)` time without
    /// replacing the entire override vector.
    ///
    /// Lazily grows the internal override buffer only when `color.is_some()`
    /// and returns `Ok(false)` on no-op updates.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::MainSeriesRequiresBars`] while in pure scalar mode,
    /// or [`ChartError::IndexOutOfBounds`] when `source_index >= bar_count()`.
    pub fn try_set_bar_color_at(
        &mut self,
        source_index: usize,
        color: Option<BarColorOverride>,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        let changed = self
            .state
            .borrow_mut()
            .try_set_bar_color_at(source_index, color)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(changed)
    }

    /// Clears all per-bar candle/OHLC color overrides and repaints only when
    /// overrides were present.
    pub fn clear_bar_colors(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.state.borrow_mut().clear_bar_colors();
        if changed {
            self.mark_dirty(cx, false);
        }
        changed
    }

    /// Clears primary OHLC bars (or exits scalar main mode back to empty OHLC
    /// mode), clears per-bar color overrides, syncs external series alignments,
    /// refits auto panes, and repaints only when state changed.
    ///
    /// Existing pane scale configuration (mode, manual lock, padding, format)
    /// is preserved.
    pub fn clear_bars(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.state.borrow_mut().clear_bars();
        if changed {
            self.mark_dirty(cx, true);
        }
        changed
    }

    /// Returns the optional second-line subtitle (e.g. bar countdown) shown
    /// inside the right-axis latest-price pill.
    #[must_use]
    pub fn last_price_subtitle(&self) -> Option<String> {
        self.state.borrow().last_price_subtitle().map(str::to_owned)
    }

    /// Sets or clears the optional second-line subtitle (e.g. bar countdown)
    /// rendered inside the right-axis latest-price pill.
    ///
    /// Empty or whitespace-only strings normalize to `None`. Digit-only text
    /// updates (e.g. `"04:59"` → `"04:58"`) reuse the cached value-axis width.
    pub fn set_last_price_subtitle(
        &mut self,
        subtitle: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = self.state.borrow_mut().set_last_price_subtitle(subtitle);
        if changed {
            self.mark_dirty(cx, false);
        }
        changed
    }

    /// Switches the presentation mode of the main pane series (`Candlestick`,
    /// `HollowCandlestick`, `OhlcBar`, or `Scalar(Line | Area | Baseline | Histogram)`),
    /// refits automatic scales, and repaints.
    ///
    /// When backed by OHLC bars, switching to a scalar style renders `Bar::close`
    /// while keeping all bars and mounted series intact.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::MainSeriesRequiresBars`] when selecting
    /// `Candlestick`, `HollowCandlestick`, or `OhlcBar` while in pure scalar mode,
    /// or [`ChartError::Style`] when the inner style fails validation.
    pub fn try_set_main_series_style(
        &mut self,
        appearance: impl Into<MainSeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| runtime.try_set_main_series_style(appearance))
    }

    /// Switches the main timeline to a pure scalar [`ValueSeries`] with explicit
    /// or theme-bound [`SeriesAppearance`], fits scales (`padding_fraction`),
    /// syncs external series alignments, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Style`] or [`ChartError::Model`] atomically on
    /// validation or scale errors.
    pub fn try_set_main_series(
        &mut self,
        series: ValueSeries,
        appearance: impl Into<SeriesAppearance>,
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| {
            runtime.try_set_main_series(series, appearance, padding_fraction)
        })
    }

    /// Applies a live tail update on the pure scalar main series, updates
    /// external series alignments, reconciles the time axis on append, refits
    /// auto-scaled panes when visible data changes (leaving manually scaled
    /// panes unchanged), and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::MainSeriesNotScalar`] when the chart is in OHLC bar
    /// mode, or [`ChartError::Series`] when the update fails validation.
    pub fn try_upsert_main_series_last(
        &mut self,
        timestamp: i64,
        value: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<LastUpdate, ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_upsert_main_series_last(timestamp, value)
        })
    }

    /// Prepends older history points to the pure scalar main series, updates
    /// external series alignments, refits auto axes, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::MainSeriesNotScalar`] when the chart is in OHLC bar
    /// mode, or [`ChartError::Series`] when validation fails.
    pub fn try_prepend_main_series_points(
        &mut self,
        points: &[(i64, Option<f64>)],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_prepend_main_series_points(points))
    }

    /// Copy of the newest source bar, if any.
    #[must_use]
    pub fn last_bar(&self) -> Option<Bar> {
        self.state.borrow().model.store().last()
    }

    /// Returns the source bar whose timestamp exactly matches `timestamp`, or
    /// `None` when absent or while in pure scalar main-series mode.
    ///
    /// Unlike [`Self::bar_at_view_index`], this queries the unfiltered source
    /// [`BarStore`] directly.
    #[must_use]
    pub fn bar_at_timestamp(&self, timestamp: i64) -> Option<Bar> {
        let state = self.state.borrow();
        if state.model.is_scalar_main() {
            return None;
        }
        let store = state.model.store();
        let index = store.timestamps().binary_search(&timestamp).ok()?;
        store.get(index)
    }

    /// Returns the bar at `view_index` in the current view, or `None` when out
    /// of bounds or while in pure scalar main-series mode.
    #[must_use]
    pub fn bar_at_view_index(&self, view_index: usize) -> Option<Bar> {
        let state = self.state.borrow();
        state.model.view_bar(view_index)
    }

    /// Number of bars visible in the current time-range view.
    #[must_use]
    pub fn view_bar_count(&self) -> usize {
        self.state.borrow().model.view_len()
    }

    /// Copy of the last bar visible in the current time-range view.
    #[must_use]
    pub fn view_last_bar(&self) -> Option<Bar> {
        self.state.borrow().model.view_last_bar()
    }

    /// Normalized time ranges currently applied to the view, or `None` when
    /// the chart shows all stored bars.
    #[must_use]
    pub fn view_time_ranges(&self) -> Option<Vec<(i64, i64)>> {
        self.state
            .borrow()
            .model
            .view_time_ranges()
            .map(<[(i64, i64)]>::to_vec)
    }

    /// Filters the displayed bars to the union of half-open `[start, end)`
    /// timestamp ranges without modifying the stored source bars.
    ///
    /// Invalid ranges (`start >= end`) are rejected atomically. On success the
    /// view fits the filtered bars, automatic price scaling is re-enabled, and
    /// the chart repaints. An empty slice selects an explicit empty view.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Model`] for an invalid time range.
    pub fn try_set_view_time_ranges(
        &mut self,
        ranges: &[(i64, i64)],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_view_time_ranges(ranges))
    }

    /// Clears the time-range filter so all stored bars are visible again, fits
    /// the restored view, and repaints.
    pub fn clear_view_time_ranges(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().clear_view_time_ranges();
        self.notify_after_change(cx);
    }

    /// Replaces all bars, fits the price scale (`padding_fraction` of the
    /// high-low span), and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] when bar validation, autoscaling, or store
    /// replacement fails; on failure the previous state is preserved for
    /// validation errors.
    pub fn try_set_bars(
        &mut self,
        bars: &[Bar],
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_bars(bars, padding_fraction))
    }

    /// Applies a live tail update (`try_upsert_last`), refits auto-scaled
    /// panes when visible data changes (leaving manually scaled panes
    /// unchanged), and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] when the bar fails validation or ordering.
    pub fn try_upsert_last(
        &mut self,
        bar: Bar,
        cx: &mut Context<Self>,
    ) -> Result<LastUpdate, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_upsert_last(bar))
    }

    /// Appends one validated bar newer than the current tail, refits
    /// auto-scaled panes when visible data changes (leaving manually scaled
    /// panes unchanged), and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Store`] for invalid OHLCV or non-increasing
    /// timestamps.
    pub fn try_append(&mut self, bar: Bar, cx: &mut Context<Self>) -> Result<usize, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_append(bar))
    }

    /// Atomically appends a validated batch of newer bars, syncs alignments,
    /// refits auto-scaled panes when visible data changes (leaving manually
    /// scaled panes unchanged), and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Store`] when any bar is invalid or the batch is
    /// not strictly increasing after the current tail.
    pub fn try_append_bars(
        &mut self,
        bars: &[Bar],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_append_bars(bars))
    }

    /// Prepends older history bars, syncs series alignments, refits auto axes,
    /// and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Store`] when any bar is invalid, the batch is not
    /// strictly increasing, or its newest bar is not older than the current
    /// first bar.
    pub fn try_prepend_bars(
        &mut self,
        bars: &[Bar],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_prepend_bars(bars))
    }
}
