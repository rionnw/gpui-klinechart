//! GPUI chart component holding model, mounted series, primitives, styles, and repaint lifecycle.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, DispatchPhase, EventEmitter, FocusHandle, HitboxBehavior,
    InteractiveElement, IntoElement, KeyDownEvent, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use gpui_klinechart_core::{Bar, BarStore, LastUpdate, ValueScale, ValueScaleMode, ValueSeries};

use crate::callbacks::{
    ChartEvent, ChartPointerEvent, CrosshairCallback, KeyCallback, PointerAction, PointerCallback,
    PointerEventKind, PointerInterceptCallback, ViewportCallback,
};
use crate::error::ChartError;
use crate::interaction::ActiveDrag;
use crate::layout::ChartLayoutMetrics;
use crate::options::{ChartOptions, CrosshairMode, PinnedCrosshair};
use crate::pane::{PaneId, SeriesId, ValueScaleId};
use crate::primitive::{Primitive, PrimitiveId};
use crate::render::{ChartRenderCache, paint_runtime};
use crate::runtime::ChartRuntime;
use crate::runtime::crosshair::mouse_up_out_temporary_magnet;

use crate::style::{
    BarColorOverride, ChartStyle, ChartStyleOverrides, Color, MainSeriesAppearance,
    MainSeriesStyle, SeriesAppearance, SeriesStyle, ValueFormat,
};

#[inline]
fn is_magnet_modifier(modifiers: &Modifiers, cx: &App) -> bool {
    modifiers.secondary(cx)
}

/// GPUI chart component backed by [`crate::core::ChartModel`] and explicit
/// [`ChartStyle`] injection.
///
/// Mutating methods update the internal runtime and call `cx.notify()` so the
/// next frame repaints through `canvas` and [`crate::render::paint_chart`].
/// Painting is read-only and never mutates state inside callbacks.
pub struct KLineChart {
    state: Rc<RefCell<ChartRuntime>>,
    on_viewport_change: Option<ViewportCallback>,
    on_crosshair_change: Option<CrosshairCallback>,
    on_pointer_event: Option<PointerInterceptCallback>,
    on_click: Option<PointerCallback>,
    on_context_menu: Option<PointerCallback>,
    on_key_down: Option<KeyCallback>,
    last_viewport: Option<(f64, f64)>,
    last_crosshair: Option<Option<(PaneId, i64, f64)>>,
    focus_handle: Option<FocusHandle>,
    render_cache: Rc<ChartRenderCache>,
    batch_depth: u32,
    batch_dirty: bool,
    batch_flush_listeners: bool,
}

impl EventEmitter<ChartEvent> for KLineChart {}

/// Construction, options & batching.
impl KLineChart {
    /// Creates an empty chart with the default dark style and default options.
    #[must_use]
    pub fn new() -> Self {
        let runtime = ChartRuntime::new();
        let last_viewport = Some(runtime.viewport_snapshot());
        Self {
            state: Rc::new(RefCell::new(runtime)),
            on_viewport_change: None,
            on_crosshair_change: None,
            on_pointer_event: None,
            on_click: None,
            on_context_menu: None,
            on_key_down: None,
            last_viewport,
            last_crosshair: Some(None),
            focus_handle: None,
            render_cache: Rc::new(ChartRenderCache::new()),
            batch_depth: 0,
            batch_dirty: false,
            batch_flush_listeners: false,
        }
    }

    /// Creates an empty chart with validated custom interaction options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidOption`] for non-finite or out-of-range
    /// thresholds.
    pub fn try_with_options(options: ChartOptions) -> Result<Self, ChartError> {
        options.validate()?;
        let runtime = ChartRuntime::with_options(options);
        let last_viewport = Some(runtime.viewport_snapshot());
        Ok(Self {
            state: Rc::new(RefCell::new(runtime)),
            on_viewport_change: None,
            on_crosshair_change: None,
            on_pointer_event: None,
            on_click: None,
            on_context_menu: None,
            on_key_down: None,
            last_viewport,
            last_crosshair: Some(None),
            focus_handle: None,
            render_cache: Rc::new(ChartRenderCache::new()),
            batch_depth: 0,
            batch_dirty: false,
            batch_flush_listeners: false,
        })
    }

    /// Copy of the current interaction options.
    #[must_use]
    pub fn options(&self) -> ChartOptions {
        self.state.borrow().options.clone()
    }

    /// Provides scoped read-only access to the current [`ChartOptions`] without
    /// cloning.
    pub fn with_options<R>(&self, f: impl FnOnce(&ChartOptions) -> R) -> R {
        let state = self.state.borrow();
        f(&state.options)
    }

    /// Replaces interaction thresholds after validation and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidOption`] without mutating state when an
    /// option is invalid.
    pub fn try_set_options(
        &mut self,
        options: ChartOptions,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_options(options))
    }

    /// Returns the focus handle tracked by this chart's root element, creating
    /// it lazily if needed.
    pub fn focus_handle(&mut self, cx: &mut Context<Self>) -> FocusHandle {
        self.focus_handle
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Groups multiple chart mutations into a single listener-flush and repaint
    /// cycle. Supports nested batches; if no mutation inside the batch altered
    /// state, no repaint is scheduled.
    pub fn batch<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> R {
        self.batch_depth = self.batch_depth.saturating_add(1);
        let result = f(self, cx);
        self.batch_depth = self.batch_depth.saturating_sub(1);
        if self.batch_depth == 0 && self.batch_dirty {
            self.batch_dirty = false;
            let flush = std::mem::take(&mut self.batch_flush_listeners);
            if flush {
                self.flush_listeners(cx);
            }
            cx.notify();
        }
        result
    }

    fn mark_dirty(&mut self, cx: &mut Context<Self>, flush_listeners: bool) {
        if self.batch_depth > 0 {
            self.batch_dirty = true;
            self.batch_flush_listeners |= flush_listeners;
            return;
        }
        if flush_listeners {
            self.flush_listeners(cx);
        }
        cx.notify();
    }

    fn mutate_result<T>(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut ChartRuntime) -> Result<T, ChartError>,
    ) -> Result<T, ChartError> {
        let result = mutate(&mut self.state.borrow_mut());
        if result.is_ok() {
            self.mark_dirty(cx, true);
        }
        result
    }

    fn notify_after_change(&mut self, cx: &mut Context<Self>) {
        self.mark_dirty(cx, true);
    }

    fn flush_listeners(&mut self, cx: &mut Context<Self>) {
        let (viewport, crosshair) = {
            let state = self.state.borrow();
            (state.viewport_snapshot(), state.crosshair_snapshot())
        };
        if self.last_viewport != Some(viewport) {
            self.last_viewport = Some(viewport);
            if let Some(callback) = self.on_viewport_change.clone() {
                callback(viewport.0, viewport.1);
            }
            cx.emit(ChartEvent::ViewportChanged {
                bar_spacing: viewport.0,
                right_offset: viewport.1,
            });
        }
        if self.last_crosshair != Some(crosshair.clone()) {
            self.last_crosshair = Some(crosshair.clone());
            if let Some(callback) = self.on_crosshair_change.clone() {
                callback(crosshair.clone());
            }
            cx.emit(ChartEvent::CrosshairChanged(crosshair));
        }
    }
}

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

/// Panes & vertical scales.
impl KLineChart {
    /// Total number of panes currently present (including [`PaneId::Main`]).
    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.state.borrow().pane_count()
    }

    /// Stable identifiers of all panes in visual top-to-bottom order.
    #[must_use]
    pub fn pane_ids(&self) -> Vec<PaneId> {
        self.state.borrow().pane_ids()
    }

    /// Window plot bounds for every pane in visual top-to-bottom order, or
    /// `None` before layout.
    #[must_use]
    pub fn pane_rects(&self) -> Option<Vec<(PaneId, Bounds<Pixels>)>> {
        self.state.borrow().pane_rects_window()
    }

    /// Current visible vertical range `(min, max)` for `pane`.
    #[must_use]
    pub fn pane_scale_range(&self, pane: &PaneId) -> Option<(f64, f64)> {
        self.state.borrow().pane_scale_range(pane)
    }

    /// Current vertical scale mode for `pane`, or `None` when absent.
    #[must_use]
    pub fn pane_scale_mode(&self, pane: &PaneId) -> Option<ValueScaleMode> {
        self.state.borrow().pane_scale_mode(pane)
    }

    /// Returns a snapshot clone of the [`ValueScale`] registered under `scale`
    /// on `pane`, or `None` when the pane or scale is unregistered.
    #[must_use]
    pub fn pane_scale_for(&self, pane: &PaneId, scale: &ValueScaleId) -> Option<ValueScale> {
        self.state.borrow().pane_scale_for(pane, scale).cloned()
    }

    /// Ensures `scale` exists on `pane` and pins it so `sync_panes` retains it
    /// even when zero external series reference it.
    ///
    /// Calling with [`ValueScaleId::Right`] succeeds cleanly as a no-op when
    /// `pane` exists.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// or [`ChartError::PaneNotFound`].
    pub fn try_ensure_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_ensure_pane_scale(pane, scale))
    }

    /// Removes a secondary (`Left` or `Overlay`) scale from `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::CannotRemoveRightScale`], [`ChartError::PaneNotFound`],
    /// [`ChartError::ValueScaleNotFound`], or [`ChartError::ValueScaleInUse`].
    pub fn try_remove_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_pane_scale(pane, scale))
    }

    /// Enables or disables mirroring `pane`'s [`ValueScaleId::Left`] raw
    /// `(min, max)` bounds and `auto_scale` state to its primary
    /// [`ValueScaleId::Right`] scale.
    ///
    /// When `true`, ensures and pins `Left`, copies `Right`'s raw `(min, max)`
    /// and `auto_scale` state, and preserves `Left`'s own `ValueScaleMode`,
    /// `base`, `inverted`, and `value_format`. Dragging, wheeling, panning, or
    /// resetting either axis updates both symmetrically. When `false`, clears
    /// mirroring and leaves `Left` pinned independently.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`] when `Left` cannot accept `Right`'s bounds
    /// (for example a `Logarithmic` left scale with non-positive right bounds).
    pub fn try_set_pane_left_scale_mirrored(
        &mut self,
        pane: &PaneId,
        mirrored: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_left_scale_mirrored(pane, mirrored)
        })
    }

    /// Returns `true` when `pane`'s [`ValueScaleId::Left`] scale is currently
    /// mirrored to its primary [`ValueScaleId::Right`] scale.
    #[must_use]
    pub fn is_pane_left_scale_mirrored(&self, pane: &PaneId) -> bool {
        self.state.borrow().is_pane_left_scale_mirrored(pane)
    }

    /// Switches the vertical scale mode of `scale` on `pane` while preserving
    /// raw bounds.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`],
    /// [`ChartError::UnsupportedPaneScaleMode`], or [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_mode_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        mode: ValueScaleMode,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_mode_for(pane, scale, mode)
        })
    }

    /// Inverts or restores `scale` on `pane` and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], or [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_scale_inverted_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        inverted: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_inverted_for(pane, scale, inverted)
        })
    }

    /// Sets or clears the explicit [`ValueFormat`] for `scale` on `pane` and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::Style`].
    pub fn try_set_pane_value_format_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        format: Option<ValueFormat>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_value_format_for(pane, scale, format)
        })
    }

    /// Sets or clears the vertical auto-scale padding fraction for `scale` on
    /// `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::Model`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_scale_padding_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        padding: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_padding_for(pane, scale, padding)
        })
    }

    /// Sets an explicit vertical range on `scale` of `pane` and disables
    /// auto-scaling for that scale.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_range_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        min: f64,
        max: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_range_for(pane, scale, min, max)
        })
    }

    /// Switches the vertical scale mode of `pane` while preserving raw bounds.
    ///
    /// If automatic scaling is enabled and the pane has visible data, the range
    /// is refitted in the requested mode; on error the previous mode and range
    /// are preserved atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`],
    /// [`ChartError::UnsupportedPaneScaleMode`], or [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_mode(
        &mut self,
        pane: &PaneId,
        mode: ValueScaleMode,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_scale_mode(pane, mode))
    }

    /// Whether automatic vertical scaling is currently active on `pane`, or
    /// `None` when `pane` does not exist.
    #[must_use]
    pub fn is_pane_auto_scale_enabled(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_auto_scale_enabled(pane)
    }

    /// Enables or disables automatic scaling on `pane`; enabling immediately
    /// refits enabled auto panes to the active visible range.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for a blank named pane id or
    /// [`ChartError::PaneNotFound`] when `pane` is not registered.
    pub fn try_set_pane_auto_scale(
        &mut self,
        pane: &PaneId,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_auto_scale(pane, enabled))
    }

    /// Enables or disables automatic scaling on `scale` of `pane`; enabling
    /// immediately refits that scale to its active visible range.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], or [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_auto_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        auto_scale: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_auto_scale_for(pane, scale, auto_scale)
        })
    }

    /// Fits all auto-scaled panes to the visible view bars and repaints.
    ///
    /// Panes with manual scaling enabled are left unchanged so live ticks do
    /// not overwrite user zoom. Use [`KLineChart::try_reset_pane_scale`] to
    /// re-enable automatic fitting on a specific pane.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] for invalid padding or when the main auto-scaled
    /// pane fails to fit (for example empty store or range rejected by scale
    /// mode).
    pub fn try_autoscale_panes(
        &mut self,
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let result = self
            .state
            .borrow_mut()
            .try_autoscale_panes(padding_fraction);
        match result {
            Ok(true) => {
                self.mark_dirty(cx, true);
                Ok(())
            }
            Ok(false) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Sets or clears the per-pane vertical auto-scale padding fraction.
    ///
    /// Pass `None` to revert to the chart's default value padding. When `pane`
    /// has auto-scaling enabled and visible data, its vertical range is
    /// refitted immediately.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for a blank named pane id,
    /// [`ChartError::Model`] when `padding_fraction` is non-finite or
    /// negative, or [`ChartError::PaneNotFound`] when `pane` does not exist.
    pub fn try_set_pane_padding(
        &mut self,
        pane: &PaneId,
        padding_fraction: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_padding(pane, padding_fraction)
        })
    }

    /// Re-enables automatic fitting on `pane`, fits it to the visible view
    /// bars, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`],
    /// [`ChartError::InvalidOption`], or [`ChartError::ValueScale`] /
    /// [`ChartError::Model`] when fitting fails.
    pub fn try_reset_pane_scale(
        &mut self,
        pane: &PaneId,
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_reset_pane_scale(pane, padding_fraction)
        })
    }

    /// Re-enables automatic fitting on `scale` of `pane` using that scale's
    /// active padding fraction, fits it to visible view bars, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`],
    /// [`ChartError::ValueScale`], or [`ChartError::Model`] when fitting fails.
    pub fn try_reset_pane_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_reset_pane_scale_for(pane, scale))
    }

    /// Returns the active reference base value used by `Percentage` /
    /// `IndexedTo100` modes on `pane`.
    #[must_use]
    pub fn pane_scale_base(&self, pane: &PaneId) -> Option<f64> {
        self.state.borrow().pane_scale_base(pane)
    }

    /// Returns `true` when `pane` uses an explicit caller-provided reference
    /// base instead of tracking the first visible positive value.
    #[must_use]
    pub fn is_pane_scale_base_explicit(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_scale_base_explicit(pane)
    }

    /// Sets or clears the explicit reference base used by `Percentage` /
    /// `IndexedTo100` modes on `pane`.
    ///
    /// Pass `Some(base)` to lock a fixed reference (for example previous
    /// session close or open price) across panning, zooming, and mode switches.
    /// Pass `None` to revert to automatic anchoring on the first visible
    /// positive value.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`] for a non-finite or non-positive base.
    pub fn try_set_pane_scale_base(
        &mut self,
        pane: &PaneId,
        base: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_scale_base(pane, base))
    }

    /// Sets or clears the explicit reference base used by `Percentage` /
    /// `IndexedTo100` modes on `scale` of `pane`.
    ///
    /// Pass `Some(base)` to lock a fixed reference value, or `None` to revert
    /// to automatic anchoring on the first visible positive value on `scale`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::ValueScale`] for a non-finite or non-positive base.
    pub fn try_set_pane_scale_base_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        base: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_base_for(pane, scale, base)
        })
    }

    /// Returns `true` when `pane`'s vertical axis is inverted (smaller values
    /// at the top).
    #[must_use]
    pub fn is_pane_inverted(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_inverted(pane)
    }

    /// Inverts or restores `pane`'s vertical value axis and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] or [`ChartError::PaneNotFound`]
    /// when `pane` does not exist.
    pub fn try_set_pane_inverted(
        &mut self,
        pane: &PaneId,
        inverted: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_inverted(pane, inverted))
    }

    /// Whether `pane` currently has an explicit [`ValueFormat`] configured.
    #[must_use]
    pub fn has_pane_value_format(&self, pane: &PaneId) -> bool {
        self.state.borrow().has_pane_value_format(pane)
    }

    /// Sets or clears the explicit [`ValueFormat`] (`min_move` and axis label
    /// formatting) for `pane` and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::Style`] when `format` has an invalid `min_move`.
    pub fn try_set_pane_value_format(
        &mut self,
        pane: &PaneId,
        format: Option<ValueFormat>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_value_format(pane, format)
        })
    }

    /// Ensures `pane` exists and pins it so it persists even with zero mounted
    /// series.
    ///
    /// If `pane` already exists, it is marked pinned and its `weight` is
    /// updated while preserving any existing scale range, mode, `auto_scale`,
    /// and `value_format`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::InvalidOption`] for a non-finite/non-positive weight.
    pub fn try_ensure_pane(
        &mut self,
        pane: PaneId,
        weight: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_ensure_pane(pane, weight))
    }

    /// Moves `pane` to visual slot `target_index` (0 = top) while keeping all
    /// series, overlays, axis formats, and scale state attached to it.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`] when
    /// `pane` does not exist, or [`ChartError::InvalidPaneIndex`] when
    /// `target_index >= pane_count()`.
    pub fn try_move_pane(
        &mut self,
        pane: &PaneId,
        target_index: usize,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_move_pane(pane, target_index))
    }

    /// Sets an explicit vertical range on `pane` and disables auto-scaling for
    /// that pane (for example fixed `0.0..=100.0` for RSI).
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`].
    pub fn try_set_pane_range(
        &mut self,
        pane: &PaneId,
        min: f64,
        max: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_range(pane, min, max))
    }

    /// Relative height weight of `pane`, or `None` when absent.
    #[must_use]
    pub fn pane_weight(&self, pane: &PaneId) -> Option<f64> {
        self.state.borrow().pane_weight_by_id(pane)
    }

    /// Updates the relative height weight of `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::InvalidOption`].
    pub fn try_set_pane_weight(
        &mut self,
        pane: &PaneId,
        weight: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_weight(pane, weight))
    }

    /// Removes a named `pane` and clears its associated value-format state.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`],
    /// [`ChartError::CannotRemoveMainPane`] for [`PaneId::Main`],
    /// [`ChartError::PaneNotFound`] when absent, [`ChartError::PaneInUse`]
    /// while series are still mounted on it, or
    /// [`ChartError::PaneHasPrimitives`] while pane-scoped primitives are still
    /// attached to it.
    pub fn try_remove_pane(
        &mut self,
        pane: &PaneId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_pane(pane))
    }
}

/// Overlay series & primitives.
impl KLineChart {
    /// Number of mounted external scalar series.
    #[must_use]
    pub fn series_count(&self) -> usize {
        self.state.borrow().series_count()
    }

    /// Stable identifiers of all mounted external series in registration order.
    #[must_use]
    pub fn series_ids(&self) -> Vec<SeriesId> {
        self.state.borrow().series_ids()
    }

    /// Whether a mounted external series with `id` currently exists.
    #[must_use]
    pub fn has_series(&self, id: SeriesId) -> bool {
        self.state.borrow().has_series(id)
    }

    /// Returns the pane hosting external series `id`, or `None` when absent.
    #[must_use]
    pub fn series_pane(&self, id: SeriesId) -> Option<PaneId> {
        self.state.borrow().series_pane(id)
    }

    /// Returns the vertical value scale bound to external series `id`, or
    /// `None` when absent.
    #[must_use]
    pub fn series_scale(&self, series_id: SeriesId) -> Option<ValueScaleId> {
        self.state.borrow().series_scale(series_id).cloned()
    }

    /// Returns the resolved [`SeriesStyle`] of external series `id`, or `None`
    /// when absent.
    #[must_use]
    pub fn series_style(&self, id: SeriesId) -> Option<SeriesStyle> {
        self.state.borrow().series_style(id)
    }

    /// Returns the optional display title configured on mounted series `id`.
    #[must_use]
    pub fn series_title(&self, id: SeriesId) -> Option<String> {
        self.state.borrow().series_title(id).map(str::to_owned)
    }

    /// Returns whether external series `id` is currently visible, or `None` if
    /// unregistered.
    #[must_use]
    pub fn is_series_visible(&self, id: SeriesId) -> Option<bool> {
        self.state.borrow().is_series_visible(id)
    }

    /// Mounts an external timestamped [`ValueSeries`] onto `pane` with explicit
    /// or theme-bound [`SeriesAppearance`] and repaints.
    ///
    /// Points are aligned to the base bar timeline by exact timestamp match.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::Style`] when `appearance` fails validation (including
    /// negative histogram baselines on [`gpui_klinechart_core::ValueConstraint::NonNegative`]
    /// series).
    pub fn try_add_series(
        &mut self,
        series: ValueSeries,
        pane: PaneId,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<SeriesId, ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| {
            runtime.try_add_series(series, pane, appearance)
        })
    }

    /// Mounts an external timestamped [`ValueSeries`] onto `pane` bound to an
    /// explicit vertical `scale` (`Right`, `Left`, or `Overlay`) and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// or [`ChartError::Style`].
    pub fn try_add_series_on_scale(
        &mut self,
        pane: PaneId,
        scale: ValueScaleId,
        series: ValueSeries,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<SeriesId, ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| {
            runtime.try_add_series_on_scale(pane, scale, series, appearance)
        })
    }

    /// Atomically replaces all points of a mounted external series, clears any
    /// previous per-point color overrides, re-aligns timestamps, refits auto
    /// axes, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Series`].
    pub fn try_replace_series_points(
        &mut self,
        id: SeriesId,
        points: &[(i64, Option<f64>)],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_replace_series_points(id, points))
    }

    /// Applies an incremental tail update (`try_upsert_last`) on a mounted
    /// external series, updates timestamp alignment, refits its pane when
    /// auto-scaled, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Series`].
    pub fn try_upsert_series_last(
        &mut self,
        id: SeriesId,
        timestamp: i64,
        value: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<LastUpdate, ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_upsert_series_last(id, timestamp, value)
        })
    }

    /// Sets optional per-point color overrides aligned with the external
    /// series's own point indices (pass an empty `Vec` to clear overrides).
    ///
    /// When a point has `Some(color)`, it takes precedence over
    /// `HistogramColorMode` for histogram series.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered, or
    /// [`ChartError::IndexOutOfBounds`] when `colors.len()` exceeds the series
    /// length.
    pub fn try_set_series_point_colors(
        &mut self,
        id: SeriesId,
        colors: Vec<Option<Color>>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_series_point_colors(id, colors)
        })
    }

    /// Sets or clears one per-point color override on external series `id` in
    /// `O(1)` time without replacing the entire override vector.
    ///
    /// Lazily grows the override buffer only when `color.is_some()` and returns
    /// `Ok(false)` on no-op updates.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered, or
    /// [`ChartError::IndexOutOfBounds`] when `series_index` exceeds the series
    /// length.
    pub fn try_set_series_point_color_at(
        &mut self,
        id: SeriesId,
        series_index: usize,
        color: Option<Color>,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        let changed =
            self.state
                .borrow_mut()
                .try_set_series_point_color_at(id, series_index, color)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(changed)
    }

    /// Clears all per-point color overrides on external series `id` and
    /// repaints only when overrides were present.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_clear_series_point_colors(
        &mut self,
        id: SeriesId,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        let changed = self.state.borrow_mut().try_clear_series_point_colors(id)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(changed)
    }

    /// Updates the drawing appearance (explicit [`crate::SeriesStyle`] or
    /// theme-bound [`SeriesAppearance`]) of a mounted external series and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Style`].
    pub fn try_set_series_style(
        &mut self,
        id: SeriesId,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| runtime.try_set_series_style(id, appearance))
    }

    /// Sets or clears the optional display title for mounted series `id`
    /// (empty/whitespace-only titles normalize to `None`) and repaints only
    /// when the title changed.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_set_series_title(
        &mut self,
        id: SeriesId,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let changed = self.state.borrow_mut().try_set_series_title(id, title)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(())
    }

    /// Moves a mounted external series to `pane`, synchronizes panes, refits
    /// auto axes, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::InvalidPaneId`].
    pub fn try_set_series_pane(
        &mut self,
        id: SeriesId,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_pane(id, pane))
    }

    /// Rebinds a mounted external series to a different vertical `scale` within
    /// its current pane, synchronizes secondary scales, refits auto axes, and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidScaleId`] or [`ChartError::SeriesNotFound`].
    pub fn try_set_series_scale(
        &mut self,
        series_id: SeriesId,
        scale: ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_scale(series_id, scale))
    }

    /// Shows or hides external series `id` on canvas, legends, magnet snapping,
    /// and autoscale without removing it or losing its style slot.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_set_series_visible(
        &mut self,
        id: SeriesId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_visible(id, visible))
    }

    /// Removes a mounted external series by stable [`SeriesId`] and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_remove_series(
        &mut self,
        id: SeriesId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_series(id))
    }

    /// Removes every mounted external series and repaints.
    pub fn clear_series(&mut self, cx: &mut Context<Self>) {
        if self.state.borrow_mut().clear_series() {
            self.notify_after_change(cx);
        }
    }

    /// Number of mounted custom chart primitives.
    #[must_use]
    pub fn primitive_count(&self) -> usize {
        self.state.borrow().primitive_count()
    }

    /// Stable identifiers of all mounted primitives in registration order.
    #[must_use]
    pub fn primitive_ids(&self) -> Vec<PrimitiveId> {
        self.state.borrow().primitive_ids()
    }

    /// Returns whether primitive `id` is currently visible, or `None` if
    /// unregistered.
    #[must_use]
    pub fn is_primitive_visible(&self, id: PrimitiveId) -> Option<bool> {
        self.state.borrow().is_primitive_visible(id)
    }

    /// Mounts a [`Primitive`] using its [`Primitive::scope`], refits auto
    /// scales if it contributes bounds, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] when `scope` names an empty
    /// subpane id.
    pub fn try_add_primitive(
        &mut self,
        primitive: Box<dyn Primitive>,
        cx: &mut Context<Self>,
    ) -> Result<PrimitiveId, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_add_primitive(primitive))
    }

    /// Removes a mounted [`Primitive`] by stable [`PrimitiveId`] and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::PrimitiveNotFound`] when `id` is not registered.
    pub fn try_remove_primitive(
        &mut self,
        id: PrimitiveId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_primitive(id))
    }

    /// Shows or hides primitive `id` across painting, autoscale, and
    /// hit-testing without removing it or losing its Z-order slot.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::PrimitiveNotFound`] when `id` is not registered.
    pub fn try_set_primitive_visible(
        &mut self,
        id: PrimitiveId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_primitive_visible(id, visible))
    }

    /// Removes every mounted [`Primitive`] and repaints.
    pub fn clear_primitives(&mut self, cx: &mut Context<Self>) {
        if self.state.borrow_mut().clear_primitives() {
            self.notify_after_change(cx);
        }
    }

    /// Notifies the chart that interior-mutable primitives (for example
    /// `Rc<RefCell<T>>`) have changed: refreshes cached `scope()`, `layer()`,
    /// `is_hit_testable()`, and pane-slot bindings on all mounted primitives,
    /// re-runs auto-scale refit on main and auto subpanes, and unconditionally
    /// calls `cx.notify()`.
    ///
    /// Returns `true` if any pane's vertical scale range changed.
    pub fn invalidate_primitives(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.state.borrow_mut().invalidate_primitives();
        self.notify_after_change(cx);
        changed
    }
}

/// Styling, crosshair & event callbacks.
impl KLineChart {
    /// Revision incremented whenever the effective style changes.
    #[must_use]
    pub fn style_revision(&self) -> u64 {
        self.state.borrow().style_revision
    }

    /// Copy of the current chart style.
    #[must_use]
    pub fn style(&self) -> ChartStyle {
        self.state.borrow().style.clone()
    }

    /// Provides scoped read-only access to the current [`ChartStyle`] without
    /// cloning.
    pub fn with_style<R>(&self, f: impl FnOnce(&ChartStyle) -> R) -> R {
        let state = self.state.borrow();
        f(&state.style)
    }

    /// Replaces the complete chart style, validates it, invalidates style
    /// revision, re-resolves line styles, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Style`] and preserves the previous style when
    /// validation fails.
    pub fn try_set_style(
        &mut self,
        style: ChartStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_style(style))
    }

    /// Applies partial [`ChartStyleOverrides`] on top of the current style and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Style`] and preserves the previous style when
    /// validation fails.
    pub fn try_apply_style_overrides(
        &mut self,
        overrides: &ChartStyleOverrides,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_apply_style_overrides(overrides))
    }

    /// Configured base crosshair mode (before temporary platform secondary-key
    /// magnet: `Cmd` on macOS, `Ctrl` on Windows/Linux).
    #[must_use]
    pub fn crosshair_mode(&self) -> CrosshairMode {
        self.state.borrow().crosshair_mode()
    }

    /// Effective crosshair mode after applying temporary platform secondary-key
    /// magnet (`Cmd` on macOS, `Ctrl` on Windows/Linux).
    #[must_use]
    pub fn effective_crosshair_mode(&self) -> CrosshairMode {
        self.state.borrow().effective_crosshair_mode()
    }

    /// Whether temporary platform secondary-key magnet snapping (`Cmd` on
    /// macOS, `Ctrl` on Windows/Linux) is currently engaged.
    #[must_use]
    pub fn temporary_magnet_active(&self) -> bool {
        self.state.borrow().temporary_magnet_active()
    }

    /// Updates the base crosshair mode, notifies crosshair listeners, and
    /// repaints when changed.
    pub fn set_crosshair_mode(&mut self, mode: CrosshairMode, cx: &mut Context<Self>) {
        let changed = self.state.borrow_mut().set_crosshair_mode(mode);
        if changed {
            self.notify_after_change(cx);
        }
    }

    /// Timestamp currently driving the synchronized external crosshair overlay,
    /// or `None` when cleared.
    #[must_use]
    pub fn external_crosshair(&self) -> Option<i64> {
        self.state.borrow().external_crosshair()
    }

    /// Sets or clears the synchronized external crosshair timestamp for linked
    /// multi-chart views.
    ///
    /// When no local cursor is active inside this chart, the renderer draws a
    /// vertical guide line and time badge at the containing bar (unless
    /// [`CrosshairMode::Hidden`]). Never invokes `on_crosshair_change` so
    /// linked charts cannot trigger feedback loops.
    pub fn set_external_crosshair(&mut self, timestamp: Option<i64>, cx: &mut Context<Self>) {
        if self.state.borrow_mut().set_external_crosshair(timestamp) {
            self.mark_dirty(cx, false);
        }
    }

    /// Current programmatically pinned crosshair specification, if any.
    #[must_use]
    pub fn pinned_crosshair(&self) -> Option<PinnedCrosshair> {
        self.state.borrow().pinned_crosshair()
    }

    /// Sets or clears a programmatically pinned crosshair that takes precedence
    /// over both live cursor hover and synchronized external crosshairs.
    ///
    /// If the target pane is removed or both `value` and `timestamp` fall
    /// outside the visible plot range, rendering falls back to the live cursor
    /// or external crosshair. Never invokes `on_crosshair_change` or emits
    /// [`ChartEvent::CrosshairChanged`].
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::InvalidOption`] when `value` is non-finite without
    /// mutating state.
    pub fn try_set_pinned_crosshair(
        &mut self,
        pinned: Option<PinnedCrosshair>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let changed = self.state.borrow_mut().try_set_pinned_crosshair(pinned)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(())
    }

    /// Clears the programmatically pinned crosshair and restores live tracking.
    /// Returns `true` when a pinned crosshair was previously active.
    pub fn clear_pinned_crosshair(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self
            .state
            .borrow_mut()
            .try_set_pinned_crosshair(None)
            .expect("clearing pinned crosshair is infallible");
        if changed {
            self.mark_dirty(cx, false);
        }
        changed
    }

    /// Installs or clears the horizontal viewport change callback.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. The callback runs after pointer/wheel
    /// panning, zooming, layout fits, and programmatic view mutations that
    /// change `(bar_spacing, right_offset)`.
    pub fn set_on_viewport_change(&mut self, callback: Option<ViewportCallback>) {
        if callback.is_some() && self.batch_depth == 0 {
            self.last_viewport = Some(self.state.borrow().viewport_snapshot());
        }
        self.on_viewport_change = callback;
    }

    /// Installs or clears the crosshair change callback.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. The callback receives `None` when the
    /// cursor leaves the plot area.
    pub fn set_on_crosshair_change(&mut self, callback: Option<CrosshairCallback>) {
        if callback.is_some() && self.batch_depth == 0 {
            self.last_crosshair = Some(self.state.borrow().crosshair_snapshot());
        }
        self.on_crosshair_change = callback;
    }

    /// Installs or clears the primary pointer/scroll interceptor invoked before
    /// built-in chart pan/zoom/scale and observer callbacks.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. Returning [`PointerAction::Consume`] on
    /// `Down` enters external pointer capture until the matching `Up` /
    /// `mouse_up_out` event; returning [`PointerAction::Consume`] or
    /// [`PointerAction::PropagateAndRepaint`] immediately triggers auto-scale
    /// refit and `cx.notify()` in the same frame.
    pub fn set_on_pointer_event(&mut self, callback: Option<PointerInterceptCallback>) {
        self.on_pointer_event = callback;
    }

    /// Installs or clears the read-only observer invoked on unconsumed
    /// left-button `Click` / `DoubleClick` events.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener.
    pub fn set_on_click(&mut self, callback: Option<PointerCallback>) {
        self.on_click = callback;
    }

    /// Installs or clears the read-only observer invoked on unconsumed
    /// right-button `ContextMenu` events.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener.
    pub fn set_on_context_menu(&mut self, callback: Option<PointerCallback>) {
        self.on_context_menu = callback;
    }

    /// Installs or clears the keyboard callback invoked when this chart holds
    /// focus and receives a [`gpui_kit::KeyDownEvent`].
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. Returning `true` stops propagation,
    /// refreshes auto-scaled panes, and repaints in the same frame. When unset
    /// or returning `false`, built-in keyboard navigation runs if
    /// [`ChartOptions::enable_keyboard_navigation`] is `true` and no
    /// Ctrl/Cmd/Alt modifier is held.
    pub fn set_on_key_down(&mut self, callback: Option<KeyCallback>) {
        self.on_key_down = callback;
    }

    fn dispatch_pointer_intercept(&self, event: &ChartPointerEvent) -> PointerAction {
        match &self.on_pointer_event {
            Some(cb) => cb(event),
            None => PointerAction::Propagate,
        }
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let allow = is_magnet_modifier(&event.modifiers, cx)
                && (state.pointer.cursor_local.is_some() || !state.pointer.drag.is_none());
            state.set_temporary_magnet(allow)
        };
        if changed {
            self.notify_after_change(cx);
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(callback) = self.on_key_down.clone()
            && callback(event)
        {
            cx.stop_propagation();
            let _ = self.state.borrow_mut().refit_auto_panes();
            self.notify_after_change(cx);
            return;
        }
        let modifiers = &event.keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        let handled = self
            .state
            .borrow_mut()
            .handle_key_navigation(event.keystroke.key.as_str(), modifiers.shift);
        if handled {
            cx.stop_propagation();
            self.notify_after_change(cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fh = self
            .focus_handle
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&fh, cx);
        let shift_changed = self
            .state
            .borrow_mut()
            .set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx));
        let (local, pointer_event) = {
            let state = self.state.borrow();
            let Some(local) = state.local_from_window(event.position) else {
                drop(state);
                if shift_changed {
                    self.notify_after_change(cx);
                }
                return;
            };
            if !state.point_in_bounds(local) {
                drop(state);
                if shift_changed {
                    self.notify_after_change(cx);
                }
                return;
            }
            let hit = state.hit_test_primitives(event.position);
            let kind = if event.button == MouseButton::Right {
                PointerEventKind::ContextMenu
            } else {
                PointerEventKind::Down
            };
            let pe = state.build_pointer_event(
                kind,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            );
            (local, pe)
        };

        let action = self.dispatch_pointer_intercept(&pointer_event);
        if action == PointerAction::Consume {
            let mut state = self.state.borrow_mut();
            if event.button != MouseButton::Right {
                state.pointer.drag = ActiveDrag::ExternalCapture {
                    button: event.button,
                };
                state.pointer.press_origin = (event.button == MouseButton::Left).then_some((
                    local.0,
                    local.1,
                    event.click_count,
                ));
                state.pointer.was_inside_bounds = true;
            }
            state.pointer.cursor_local = Some(local);
            state.pointer.hover_cursor = pointer_event.hit.as_ref().and_then(|(_, h)| h.cursor);
            let _ = state.refit_auto_panes();
            drop(state);
            self.notify_after_change(cx);
            return;
        }

        let mut force_notify = shift_changed;
        if action == PointerAction::PropagateAndRepaint {
            let _ = self.state.borrow_mut().refit_auto_panes();
            force_notify = true;
        }

        if event.button == MouseButton::Right {
            if let Some(cb) = &self.on_context_menu {
                cb(&pointer_event);
            }
            cx.emit(ChartEvent::ContextMenu(pointer_event));
            if force_notify {
                self.notify_after_change(cx);
            }
            return;
        }

        if event.button != MouseButton::Left {
            if force_notify {
                self.notify_after_change(cx);
            }
            return;
        }

        let changed = {
            let mut state = self.state.borrow_mut();
            state.pointer.was_inside_bounds = true;
            state.pointer.press_origin = Some((local.0, local.1, event.click_count));
            let now = state.elapsed_ms();
            state.begin_pointer_press(local, event.click_count, now)
        };
        if changed || force_notify {
            self.notify_after_change(cx);
        }
    }

    fn on_hover(&mut self, hovered: &bool, window: &mut Window, cx: &mut Context<Self>) {
        if *hovered {
            return;
        }
        let (changed, was_inside, leave_event) = {
            let mut state = self.state.borrow_mut();
            if !state.pointer.drag.is_none() {
                return;
            }
            let was_inside = state.pointer.was_inside_bounds;
            let mut changed = was_inside;
            state.pointer.was_inside_bounds = false;
            if state.pointer.cursor_local.take().is_some() {
                changed = true;
            }
            if state.pointer.hover_cursor.take().is_some() {
                changed = true;
            }
            changed |= state.set_temporary_magnet(false);
            let pe = (was_inside && self.on_pointer_event.is_some()).then(|| {
                state.build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    window.modifiers(),
                    window.mouse_position(),
                    None,
                )
            });
            (changed, was_inside, pe)
        };
        let mut repaint = changed;
        if let Some(leave_event) = leave_event {
            let action = self.dispatch_pointer_intercept(&leave_event);
            if action != PointerAction::Propagate {
                let _ = self.state.borrow_mut().refit_auto_panes();
                repaint = true;
            }
        }
        if was_inside {
            cx.emit(ChartEvent::PointerLeft);
        }
        if repaint {
            self.notify_after_change(cx);
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hitbox_hovered: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (local, is_inside, was_inside, drag_snapshot, pre_shift_changed, hit) = {
            let mut state = self.state.borrow_mut();
            let Some(local) = state.local_from_window(event.position) else {
                return;
            };
            let is_inside = hitbox_hovered && state.point_in_bounds(local);
            let drag = state.pointer.drag;
            let (pre_shift_changed, hit) = if is_inside
                && (drag.is_none() || matches!(drag, ActiveDrag::ExternalCapture { .. }))
            {
                let shift_changed =
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx));
                (shift_changed, state.hit_test_primitives(event.position))
            } else {
                (false, None)
            };
            (
                local,
                is_inside,
                state.pointer.was_inside_bounds,
                drag,
                pre_shift_changed,
                hit,
            )
        };

        // External pointer capture routes Move/implicit-Up exclusively to on_pointer_event.
        if let ActiveDrag::ExternalCapture { button } = drag_snapshot {
            let released = event.pressed_button != Some(button);
            let (shift_changed, pe) = {
                let mut state = self.state.borrow_mut();
                state.pointer.was_inside_bounds = is_inside;
                state.pointer.cursor_local = is_inside.then_some(local);
                state.pointer.hover_cursor = hit.as_ref().and_then(|(_, h)| h.cursor);
                let next_magnet = if released && !is_inside {
                    false
                } else {
                    is_magnet_modifier(&event.modifiers, cx)
                };
                let shift_changed = pre_shift_changed | state.set_temporary_magnet(next_magnet);
                if released {
                    state.pointer.drag = ActiveDrag::None;
                    state.pointer.press_origin = None;
                }
                let pe = state.build_pointer_event(
                    if released {
                        PointerEventKind::Up
                    } else {
                        PointerEventKind::Move
                    },
                    Some(button),
                    event.modifiers,
                    event.position,
                    hit,
                );
                (shift_changed, pe)
            };
            let action = self.dispatch_pointer_intercept(&pe);
            if released && !is_inside {
                if self.on_pointer_event.is_some() {
                    let leave_event = self.state.borrow().build_pointer_event(
                        PointerEventKind::Leave,
                        None,
                        event.modifiers,
                        event.position,
                        None,
                    );
                    let _ = self.dispatch_pointer_intercept(&leave_event);
                }
                cx.emit(ChartEvent::PointerLeft);
            }
            if released || shift_changed || action != PointerAction::Propagate {
                let _ = self.state.borrow_mut().refit_auto_panes();
                self.notify_after_change(cx);
            }
            return;
        }

        // Edge-triggered Leave when moving from inside bounds to outside with no active drag.
        if was_inside && !is_inside && drag_snapshot.is_none() {
            let leave_event = {
                let mut state = self.state.borrow_mut();
                state.pointer.was_inside_bounds = false;
                state.pointer.cursor_local = None;
                state.set_temporary_magnet(false);
                state.pointer.hover_cursor = None;
                state.build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                )
            };
            let action = self.dispatch_pointer_intercept(&leave_event);
            if action != PointerAction::Propagate {
                let _ = self.state.borrow_mut().refit_auto_panes();
            }
            cx.emit(ChartEvent::PointerLeft);
            self.notify_after_change(cx);
            return;
        }

        // Stay cleared while remaining outside bounds (or under an `.occlude()` sibling)
        // with no active drag so subsequent move events do not resurrect the crosshair.
        if !is_inside && drag_snapshot.is_none() {
            let changed = {
                let mut state = self.state.borrow_mut();
                let mut changed = state.pointer.was_inside_bounds;
                state.pointer.was_inside_bounds = false;
                if state.pointer.cursor_local.take().is_some() {
                    changed = true;
                }
                if state.pointer.hover_cursor.take().is_some() {
                    changed = true;
                }
                changed |= state.set_temporary_magnet(false);
                changed
            };
            if changed {
                self.notify_after_change(cx);
            }
            return;
        }

        let new_hover = hit.as_ref().and_then(|(_, h)| h.cursor);
        let (hover_changed, shift_changed, emit_move_events, move_event, move_hit) = {
            let mut state = self.state.borrow_mut();
            if drag_snapshot.is_none() || is_inside {
                state.pointer.was_inside_bounds = is_inside;
            }
            let hover_changed = state.pointer.hover_cursor != new_hover;
            state.pointer.hover_cursor = new_hover;
            let shift_changed = pre_shift_changed
                | if is_inside || !drag_snapshot.is_none() {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                } else {
                    false
                };
            let emit_move_events =
                state.options.emit_pointer_move_events && is_inside && drag_snapshot.is_none();
            let need_intercept =
                self.on_pointer_event.is_some() && (is_inside || !drag_snapshot.is_none());
            let (pe, move_hit) = if need_intercept {
                let move_hit = emit_move_events.then(|| hit.clone()).flatten();
                let pe = state.build_pointer_event(
                    PointerEventKind::Move,
                    event.pressed_button,
                    event.modifiers,
                    event.position,
                    hit,
                );
                (Some(pe), move_hit)
            } else {
                (None, hit)
            };
            (hover_changed, shift_changed, emit_move_events, pe, move_hit)
        };

        let mut force_notify = hover_changed || shift_changed;
        let mut refitted_by_intercept = false;
        if let Some(ref pe) = move_event {
            match self.dispatch_pointer_intercept(pe) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                    refitted_by_intercept = true;
                }
                PointerAction::Propagate => {}
            }
        }

        let (changed, implicit_leave, pointer_moved_event) = {
            let mut state = self.state.borrow_mut();
            let now = state.elapsed_ms();
            let mut changed = false;
            let mut implicit_leave = false;
            if !state.pointer.drag.is_none() && event.pressed_button != Some(MouseButton::Left) {
                let _ = state.pointer_release(Some(local.0), now, cx.reduce_motion());
                changed = true;
                if !is_inside && state.pointer.was_inside_bounds {
                    state.pointer.was_inside_bounds = false;
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.set_temporary_magnet(false);
                    implicit_leave = true;
                }
            }
            if !implicit_leave {
                changed |= state.pointer_move(local, now);
            }
            let pointer_moved_event =
                if !implicit_leave && emit_move_events && state.pointer.drag.is_none() {
                    if !refitted_by_intercept && let Some(pe) = move_event {
                        Some(pe)
                    } else {
                        Some(state.build_pointer_event(
                            PointerEventKind::Move,
                            event.pressed_button,
                            event.modifiers,
                            event.position,
                            move_hit,
                        ))
                    }
                } else {
                    None
                };
            (changed, implicit_leave, pointer_moved_event)
        };
        if let Some(pe) = pointer_moved_event {
            cx.emit(ChartEvent::PointerMoved(pe));
        }
        if implicit_leave {
            if self.on_pointer_event.is_some() {
                let leave_event = self.state.borrow().build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                );
                let action = self.dispatch_pointer_intercept(&leave_event);
                if action != PointerAction::Propagate {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                }
            }
            cx.emit(ChartEvent::PointerLeft);
        }
        if changed || force_notify {
            self.notify_after_change(cx);
        }
    }

    fn handle_mouse_up(&mut self, event: &MouseUpEvent, out: bool, cx: &mut Context<Self>) {
        let (was_external, was_dragging, shift_changed, click_kind, hit, was_inside) = {
            let mut state = self.state.borrow_mut();
            let local = state.local_from_window(event.position);
            let now = state.elapsed_ms();
            let was_inside = state.pointer.was_inside_bounds;
            if matches!(
                state.pointer.drag,
                ActiveDrag::ExternalCapture { button } if button == event.button
            ) {
                state.pointer.drag = ActiveDrag::None;
                let press_origin = if event.button == MouseButton::Left {
                    state.pointer.press_origin.take()
                } else {
                    None
                };
                let double_click = !out
                    && event.button == MouseButton::Left
                    && matches!(
                        (press_origin, local),
                        (Some((ox, oy, count)), Some((lx, ly)))
                            if count >= 2 && (lx - ox).hypot(ly - oy) <= 3.0
                    );
                let shift_changed = if out {
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.pointer.was_inside_bounds = false;
                    mouse_up_out_temporary_magnet(true)
                        .is_some_and(|next| state.set_temporary_magnet(next))
                } else {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                };
                let hit = if out {
                    None
                } else {
                    state.hit_test_primitives(event.position)
                };
                (
                    true,
                    false,
                    shift_changed,
                    double_click.then_some(PointerEventKind::DoubleClick),
                    hit,
                    was_inside,
                )
            } else {
                let was_dragging = !state.pointer.drag.is_none();
                if event.button == MouseButton::Left && was_dragging {
                    let _ = state.pointer_release(local.map(|l| l.0), now, cx.reduce_motion());
                }
                let press_origin = if event.button == MouseButton::Left {
                    state.pointer.press_origin.take()
                } else {
                    None
                };
                let click_kind = if !out
                    && event.button == MouseButton::Left
                    && let (Some((ox, oy, count)), Some((lx, ly))) = (press_origin, local)
                    && (lx - ox).hypot(ly - oy) <= 3.0
                {
                    Some(if count >= 2 {
                        PointerEventKind::DoubleClick
                    } else {
                        PointerEventKind::Click
                    })
                } else {
                    None
                };
                let shift_changed = if out {
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.pointer.was_inside_bounds = false;
                    mouse_up_out_temporary_magnet(was_dragging)
                        .is_some_and(|next| state.set_temporary_magnet(next))
                } else {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                };
                let hit = if out {
                    None
                } else {
                    state.hit_test_primitives(event.position)
                };
                (
                    false,
                    was_dragging,
                    shift_changed,
                    click_kind,
                    hit,
                    was_inside,
                )
            }
        };

        if was_external {
            let mut up_event = self.state.borrow().build_pointer_event(
                PointerEventKind::Up,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            );
            let _ = self.dispatch_pointer_intercept(&up_event);
            if click_kind == Some(PointerEventKind::DoubleClick) {
                up_event.kind = PointerEventKind::DoubleClick;
                let _ = self.dispatch_pointer_intercept(&up_event);
            }
            if out {
                if self.on_pointer_event.is_some() {
                    let leave_event = self.state.borrow().build_pointer_event(
                        PointerEventKind::Leave,
                        None,
                        event.modifiers,
                        event.position,
                        None,
                    );
                    let _ = self.dispatch_pointer_intercept(&leave_event);
                }
                cx.emit(ChartEvent::PointerLeft);
            }
            let _ = self.state.borrow_mut().refit_auto_panes();
            self.notify_after_change(cx);
            return;
        }

        let mut force_notify = was_dragging || out || shift_changed;
        let up_event = if self.on_pointer_event.is_some() || click_kind.is_some() {
            Some(self.state.borrow().build_pointer_event(
                PointerEventKind::Up,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            ))
        } else {
            None
        };

        let mut up_consumed = false;
        if let Some(ref pe) = up_event {
            match self.dispatch_pointer_intercept(pe) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                    up_consumed = true;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
        }

        if let (false, Some(kind), Some(mut click_event)) = (up_consumed, click_kind, up_event) {
            click_event.kind = kind;
            let click_action = self.dispatch_pointer_intercept(&click_event);
            match click_action {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
            if let Some(cb) = &self.on_click {
                cb(&click_event);
            }
            match kind {
                PointerEventKind::DoubleClick => cx.emit(ChartEvent::DoubleClicked(click_event)),
                PointerEventKind::Click => cx.emit(ChartEvent::Clicked(click_event)),
                _ => {}
            }
        }

        if out && was_inside {
            if self.on_pointer_event.is_some() {
                let leave_event = self.state.borrow().build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                );
                let action = self.dispatch_pointer_intercept(&leave_event);
                if action != PointerAction::Propagate {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                }
            }
            cx.emit(ChartEvent::PointerLeft);
        }

        if force_notify {
            self.notify_after_change(cx);
        }
    }

    fn end_drag(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.handle_mouse_up(event, false, cx);
    }

    fn end_drag_out(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.handle_mouse_up(event, true, cx);
    }

    fn on_scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (dx, dy) = scroll_delta_pixels(event.delta, window.line_height());
        let mut force_notify = self
            .state
            .borrow_mut()
            .set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx));
        if self.on_pointer_event.is_some() {
            let scroll_event = {
                let state = self.state.borrow();
                let hit = state.hit_test_primitives(event.position);
                state.build_pointer_event(
                    PointerEventKind::Scroll {
                        delta_x: dx,
                        delta_y: dy,
                    },
                    None,
                    event.modifiers,
                    event.position,
                    hit,
                )
            };
            match self.dispatch_pointer_intercept(&scroll_event) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
        }
        let changed = {
            let mut state = self.state.borrow_mut();
            let local = state.local_from_window(event.position);
            state.scroll_wheel(local, dx, dy)
        };
        if changed || force_notify {
            self.notify_after_change(cx);
        }
    }
}

/// Normalizes `ScrollDelta` into logical pixels, calibrating discrete wheel
/// notches (`ScrollDelta::Lines` on Windows/Linux) so high line heights do not
/// overshoot zoom while leaving trackpad pixel deltas untouched.
fn scroll_delta_pixels(delta: ScrollDelta, line_height: Pixels) -> (f64, f64) {
    match delta {
        ScrollDelta::Pixels(pixels) => {
            let dx = f32::from(pixels.x) as f64;
            let dy = f32::from(pixels.y) as f64;
            (
                if dx.is_finite() { dx } else { 0.0 },
                if dy.is_finite() { dy } else { 0.0 },
            )
        }
        ScrollDelta::Lines(lines) => {
            let raw_line_h = f32::from(line_height) as f64;
            let line_px = if raw_line_h.is_finite() {
                raw_line_h.clamp(16.0, 20.0)
            } else {
                18.0
            };
            let dx = lines.x as f64 * line_px;
            let dy = lines.y as f64 * line_px;
            (
                if dx.is_finite() {
                    dx.clamp(-120.0, 120.0)
                } else {
                    0.0
                },
                if dy.is_finite() {
                    dy.clamp(-120.0, 120.0)
                } else {
                    0.0
                },
            )
        }
    }
}

impl Default for KLineChart {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for KLineChart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kinetic_active = {
            let mut state = self.state.borrow_mut();
            let now = state.elapsed_ms();
            state.step_kinetic(now)
        };
        if kinetic_active {
            let entity_id = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(entity_id));
        }
        self.flush_listeners(cx);
        let cursor = self.state.borrow().cursor_style();
        let state_prepaint = self.state.clone();
        let state_paint = self.state.clone();
        let render_cache_prepaint = self.render_cache.clone();
        let render_cache_paint = self.render_cache.clone();
        let viewport_dirty = Rc::new(Cell::new(false));
        let viewport_dirty_prepaint = viewport_dirty.clone();
        let viewport_dirty_paint = viewport_dirty;
        let entity_id = cx.entity_id();
        let weak_chart = cx.entity().downgrade();
        let focus_handle = self
            .focus_handle
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        div()
            .id(("kline-chart", cx.entity_id()))
            .track_focus(&focus_handle)
            .cursor(cursor)
            .size_full()
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_hover(cx.listener(Self::on_hover))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::end_drag))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::end_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_drag_out))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::end_drag_out))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::end_drag_out))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        let mut state = state_prepaint.borrow_mut();
                        let before = state.viewport_snapshot();
                        let next_sf = f64::from(window.scale_factor().max(1.0));
                        let sf_changed = (state.scale_factor - next_sf).abs() > 1e-6;
                        state.scale_factor = next_sf;
                        state.set_bounds(bounds);
                        if sf_changed && state.options.enable_conflation {
                            let _ = state.refit_auto_panes();
                        }
                        if state.has_left_value_axis() && state.pointer.drag.is_none() {
                            let sig = state.left_axis_width_signature();
                            if sig != state.left_axis_width_sig {
                                let had_prev = state.left_axis_width_sig.is_some();
                                let measured = crate::render::measure_runtime_left_value_axis_width(
                                    &state,
                                    render_cache_prepaint.text_cache(),
                                    window,
                                );
                                let target = if had_prev {
                                    crate::layout::stabilize_value_axis_width(
                                        state.left_value_axis_width,
                                        measured,
                                    )
                                } else {
                                    measured
                                };
                                state.set_left_value_axis_width(target);
                                state.left_axis_width_sig = state.left_axis_width_signature();
                            }
                        }
                        if state.style.show_value_axis && state.pointer.drag.is_none() {
                            let sig = state.axis_width_signature();
                            if sig != state.axis_width_sig {
                                let had_prev = state.axis_width_sig.is_some();
                                let measured = crate::render::measure_runtime_value_axis_width(
                                    &state,
                                    render_cache_prepaint.text_cache(),
                                    window,
                                );
                                let target = if had_prev {
                                    crate::layout::stabilize_value_axis_width(
                                        state.value_axis_width,
                                        measured,
                                    )
                                } else {
                                    measured
                                };
                                state.set_value_axis_width(target);
                                state.axis_width_sig = state.axis_width_signature();
                            }
                        }
                        if state.viewport_snapshot() != before {
                            viewport_dirty_prepaint.set(true);
                        }
                        drop(state);
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| {
                        if viewport_dirty_paint.take() {
                            cx.notify(entity_id);
                        }
                        let weak_for_move = weak_chart.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let hitbox_hovered = hitbox.is_hovered_at(event.position, window);
                                let _ = weak_for_move.update(cx, |chart, cx| {
                                    chart.on_mouse_move(event, hitbox_hovered, window, cx);
                                });
                            }
                        });
                        let state = state_paint.borrow();
                        paint_runtime(&state, &render_cache_paint, bounds, window, cx);
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
#[path = "chart_entity_tests.rs"]
mod entity_tests;
