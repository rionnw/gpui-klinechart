//! Chart model combining primary timeline storage with [`TimeScale`].
//!
//! [`ChartModel`] is the core single-timeline data and horizontal-scale engine
//! used by renderers: it owns the [`BarStore`] (or pure scalar
//! [`ValueSeries`]), the horizontal [`TimeScale`], and view-time filtering,
//! while leaving vertical [`ValueScale`] instances to each host pane so all
//! panes remain homogeneous. Projections are rebuilt once per frame/pane after
//! a resize or scale change.

use std::cell::RefCell;
use std::ops::Range;

use thiserror::Error;

use crate::bar::Bar;
use crate::bar_store::{BarStore, BarStoreError, validate_sequence};
use crate::time_scale::{TimeProjection, TimeScale};
use crate::value_scale::{ValueScale, ValueScaleError, ValueScaleMode};
use crate::value_series::{ValueConstraint, ValueSeries, fitted_value_range, padded_raw_range};

/// Errors returned by [`ChartModel`] fallible operations.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[non_exhaustive]
pub enum ChartModelError {
    /// Autoscaling requires at least one stored bar.
    #[error("cannot autoscale an empty bar store")]
    EmptyStore,
    /// Autoscaling requires at least one bar in the selected range.
    #[error("cannot autoscale an empty bar range")]
    EmptyRange,
    /// A filter passed to [`ChartModel::try_set_view_time_ranges`] has
    /// `start >= end`.
    #[error("view time range {index} must satisfy start < end, got {start}..{end}")]
    InvalidTimeRange {
        /// Index of the rejected range in the caller-provided slice.
        index: usize,
        /// Rejected inclusive start timestamp.
        start: i64,
        /// Rejected exclusive end timestamp.
        end: i64,
    },
    /// Autoscaling requires at least one bar in the current filtered view.
    #[error("cannot autoscale an empty filtered view")]
    EmptyView,
    /// The requested autoscale range lies outside the current view bars.
    #[error("autoscale bar range {start}..{end} is invalid for {len} view bars")]
    InvalidRange {
        /// Requested inclusive start index.
        start: usize,
        /// Requested exclusive end index.
        end: usize,
        /// Number of bars currently visible in the view.
        len: usize,
    },
    /// Autoscale padding must be finite and non-negative.
    #[error("autoscale padding must be finite and non-negative, got {value}")]
    InvalidPadding {
        /// Rejected padding fraction.
        value: f64,
    },
    /// Bar batch validation failed before any state was changed.
    #[error(transparent)]
    BarStorage(#[from] BarStoreError),
    /// The resulting vertical range was rejected by [`ValueScale`].
    #[error(transparent)]
    ValueScale(#[from] ValueScaleError),
}

#[derive(Debug, Clone, Default)]
struct ViewCache {
    key: Option<(bool, u64, usize, Option<i64>)>,
    segments: Vec<Range<usize>>,
    prefix: Vec<usize>,
    view_len: usize,
    revision: u64,
}

impl ViewCache {
    fn source_index(&self, view_index: usize) -> Option<usize> {
        if view_index >= self.view_len {
            return None;
        }
        let segment_index = self.prefix.partition_point(|&end| end <= view_index);
        let segment = self.segments.get(segment_index)?;
        let segment_view_start = if segment_index == 0 {
            0
        } else {
            self.prefix[segment_index - 1]
        };
        Some(segment.start + (view_index - segment_view_start))
    }
}

fn rebuild_view_cache(
    cache: &mut ViewCache,
    timestamps: &[i64],
    ranges: Option<&[(i64, i64)]>,
    key: (bool, u64, usize, Option<i64>),
) {
    cache.segments.clear();
    cache.prefix.clear();
    if let Some(ranges) = ranges {
        cache.segments.reserve(ranges.len());
        for &(start, end) in ranges {
            let source_start = timestamps.partition_point(|&timestamp| timestamp < start);
            let source_end = timestamps.partition_point(|&timestamp| timestamp < end);
            if source_start < source_end {
                cache.segments.push(source_start..source_end);
            }
        }
    } else if !timestamps.is_empty() {
        cache.segments.push(0..timestamps.len());
    }
    cache.prefix.reserve(cache.segments.len());
    let mut view_len = 0usize;
    for segment in &cache.segments {
        view_len += segment.end - segment.start;
        cache.prefix.push(view_len);
    }
    cache.view_len = view_len;
    cache.key = Some(key);
    cache.revision = cache.revision.wrapping_add(1);
}

/// Owns primary timeline data and horizontal time-scale state.
///
/// Defaults to an empty [`BarStore`] and a [`TimeScale`] with `6.0` logical
/// pixels per bar and `right_offset = 5.0`. Vertical [`ValueScale`] instances
/// are owned separately by each chart pane.
///
/// [`ChartModel::store`] always exposes the complete source data. A view filter
/// set through [`ChartModel::try_set_view_time_ranges`] only changes which
/// source bars are visible to projections, rendering, and autoscaling; all
/// mapping caches are derived from the normalized half-open time ranges and
/// `BarStore` counters, so direct `store_mut()` mutations stay consistent.
#[derive(Debug, Clone)]
pub struct ChartModel {
    store: BarStore,
    main_series: Option<ValueSeries>,
    time_scale: TimeScale,
    view_ranges: Option<Vec<(i64, i64)>>,
    view_cache: RefCell<ViewCache>,
}

impl Default for ChartModel {
    fn default() -> Self {
        let mut time_scale = TimeScale::new(6.0).expect("default bar spacing is valid");
        let _ = time_scale.try_set_right_offset(5.0);
        Self::new(time_scale)
    }
}

impl ChartModel {
    /// Creates a model with an explicit [`TimeScale`] and an empty store.
    #[must_use]
    pub fn new(time_scale: TimeScale) -> Self {
        Self {
            store: BarStore::new(),
            main_series: None,
            time_scale,
            view_ranges: None,
            view_cache: RefCell::new(ViewCache::default()),
        }
    }

    /// Returns `true` when the main timeline is driven by a pure scalar
    /// [`ValueSeries`] rather than OHLCV [`BarStore`] data.
    #[must_use]
    pub fn is_scalar_main(&self) -> bool {
        self.main_series.is_some()
    }

    /// Returns the pure scalar main series when active.
    #[must_use]
    pub fn main_series(&self) -> Option<&ValueSeries> {
        self.main_series.as_ref()
    }

    /// Returns mutable access to the pure scalar main series when active.
    pub fn main_series_mut(&mut self) -> Option<&mut ValueSeries> {
        self.main_series.as_mut()
    }

    /// Contiguous timestamps of the active primary timeline (`ValueSeries` in
    /// scalar mode, otherwise [`BarStore`]).
    #[must_use]
    pub fn primary_timestamps(&self) -> &[i64] {
        match &self.main_series {
            Some(series) => series.timestamps(),
            None => self.store.timestamps(),
        }
    }

    /// Number of stored points in the active primary timeline before view
    /// filtering.
    #[must_use]
    pub fn primary_len(&self) -> usize {
        self.primary_timestamps().len()
    }

    /// Structural generation counter of the active primary timeline.
    #[must_use]
    pub fn primary_generation(&self) -> u64 {
        match &self.main_series {
            Some(series) => series.generation(),
            None => self.store.generation(),
        }
    }

    fn sync_view_cache(&self) {
        let timestamps = self.primary_timestamps();
        let key = (
            self.main_series.is_some(),
            self.primary_generation(),
            timestamps.len(),
            timestamps.last().copied(),
        );
        if self.view_cache.borrow().key == Some(key) {
            return;
        }
        let mut cache = self.view_cache.borrow_mut();
        rebuild_view_cache(&mut cache, timestamps, self.view_ranges.as_deref(), key);
    }

    fn invalidate_view_cache(&mut self) {
        self.view_cache.borrow_mut().key = None;
    }

    /// Replaces the view's time-range filter with the union of `ranges`.
    ///
    /// Each `(start, end)` pair is a half-open `[start, end)` interval in the
    /// same timestamp unit as [`Bar::timestamp`]. Ranges are validated before
    /// any state changes, then sorted and merged. An empty slice selects an
    /// explicit empty view; use [`ChartModel::clear_view_time_ranges`] to show
    /// all stored bars again.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidTimeRange`] when any range has
    /// `start >= end`; the previous filter is preserved.
    pub fn try_set_view_time_ranges(
        &mut self,
        ranges: &[(i64, i64)],
    ) -> Result<(), ChartModelError> {
        for (index, &(start, end)) in ranges.iter().enumerate() {
            if start >= end {
                return Err(ChartModelError::InvalidTimeRange { index, start, end });
            }
        }
        let mut normalized = ranges.to_vec();
        normalized.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut merged: Vec<(i64, i64)> = Vec::with_capacity(normalized.len());
        for (start, end) in normalized {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                if end > last.1 {
                    last.1 = end;
                }
                continue;
            }
            merged.push((start, end));
        }
        self.view_ranges = Some(merged);
        self.invalidate_view_cache();
        Ok(())
    }

    /// Removes any time-range filter and shows all stored bars again.
    pub fn clear_view_time_ranges(&mut self) {
        self.view_ranges = None;
        self.invalidate_view_cache();
    }

    /// Returns the normalized view time ranges, or `None` when unfiltered.
    #[must_use]
    pub fn view_time_ranges(&self) -> Option<&[(i64, i64)]> {
        self.view_ranges.as_deref()
    }

    /// Number of bars or scalar points visible in the current view.
    #[must_use]
    pub fn view_len(&self) -> usize {
        if self.view_ranges.is_none() {
            return self.primary_len();
        }
        self.sync_view_cache();
        self.view_cache.borrow().view_len
    }

    /// Monotonic revision bumped whenever the derived view mapping/content is
    /// rebuilt after a filter or store change.
    #[must_use]
    pub fn view_revision(&self) -> u64 {
        self.sync_view_cache();
        self.view_cache.borrow().revision
    }

    /// Maps a view index to its source index in the active primary timeline.
    #[must_use]
    pub fn view_source_index(&self, view_index: usize) -> Option<usize> {
        if self.view_ranges.is_none() {
            return (view_index < self.primary_len()).then_some(view_index);
        }
        self.sync_view_cache();
        self.view_cache.borrow().source_index(view_index)
    }

    /// Returns the bar at `view_index` in the current view, or `None` when in
    /// pure scalar main-series mode.
    #[must_use]
    pub fn view_bar(&self, view_index: usize) -> Option<Bar> {
        if self.main_series.is_some() {
            return None;
        }
        if self.view_ranges.is_none() {
            return self.store.get(view_index);
        }
        let source_index = self.view_source_index(view_index)?;
        self.store.get(source_index)
    }

    /// Returns the timestamp at `view_index` in the current view.
    #[must_use]
    pub fn view_timestamp(&self, view_index: usize) -> Option<i64> {
        let timestamps = self.primary_timestamps();
        if self.view_ranges.is_none() {
            return timestamps.get(view_index).copied();
        }
        let source_index = self.view_source_index(view_index)?;
        timestamps.get(source_index).copied()
    }

    /// Returns the last bar in the current view, or `None` when the view is
    /// empty or in pure scalar main-series mode.
    #[must_use]
    pub fn view_last_bar(&self) -> Option<Bar> {
        if self.main_series.is_some() {
            return None;
        }
        if self.view_ranges.is_none() {
            return self.store.last();
        }
        let len = self.view_len();
        len.checked_sub(1).and_then(|index| self.view_bar(index))
    }

    /// Returns the last finite scalar value visible in the current view.
    ///
    /// In OHLC bar mode this is the last visible bar's `close`; in pure scalar
    /// mode this skips trailing `None` whitespace gaps.
    #[must_use]
    pub fn view_last_scalar(&self) -> Option<f64> {
        match &self.main_series {
            None => self.view_last_bar().map(|bar| bar.close),
            Some(series) => {
                let values = series.values();
                let mut idx = self.view_len();
                while idx > 0 {
                    idx -= 1;
                    if let Some(source_index) = self.view_source_index(idx)
                        && let Some(Some(value)) = values.get(source_index).copied()
                        && value.is_finite()
                    {
                        return Some(value);
                    }
                }
                None
            }
        }
    }

    /// Visits `(view_index, source_index)` pairs for a range of view bars using
    /// one cache lookup per contiguous filtered segment.
    pub fn for_each_source_index_in_view(
        &self,
        range: Range<usize>,
        mut visit: impl FnMut(usize, usize),
    ) {
        let len = self.view_len();
        let end = range.end.min(len);
        if range.start >= end {
            return;
        }
        if self.view_ranges.is_none() {
            for index in range.start..end {
                visit(index, index);
            }
            return;
        }
        self.sync_view_cache();
        let cache = self.view_cache.borrow();
        for (segment_index, segment) in cache.segments.iter().enumerate() {
            let segment_view_end = cache.prefix[segment_index];
            if segment_view_end <= range.start {
                continue;
            }
            let segment_view_start = if segment_index == 0 {
                0
            } else {
                cache.prefix[segment_index - 1]
            };
            let start = range.start.max(segment_view_start);
            let stop = end.min(segment_view_end);
            if start < stop {
                let source_start = segment.start + (start - segment_view_start);
                for offset in 0..(stop - start) {
                    visit(start + offset, source_start + offset);
                }
            }
            if segment_view_end >= end {
                break;
            }
        }
    }

    /// Returns the first view index whose timestamp is `>= timestamp`.
    ///
    /// Returns `view_len()` when no visible bar satisfies the bound.
    #[must_use]
    pub fn view_lower_bound_timestamp(&self, timestamp: i64) -> usize {
        let timestamps = self.primary_timestamps();
        if self.view_ranges.is_none() {
            return timestamps.partition_point(|&value| value < timestamp);
        }
        self.sync_view_cache();
        let cache = self.view_cache.borrow();
        let segment_index = cache
            .segments
            .partition_point(|segment| timestamps[segment.end - 1] < timestamp);
        let Some(segment) = cache.segments.get(segment_index) else {
            return cache.view_len;
        };
        let segment_view_start = if segment_index == 0 {
            0
        } else {
            cache.prefix[segment_index - 1]
        };
        let offset = timestamps[segment.clone()].partition_point(|&value| value < timestamp);
        segment_view_start + offset
    }

    /// Returns the underlying bar store.
    #[must_use]
    pub fn store(&self) -> &BarStore {
        &self.store
    }

    /// Returns mutable access to the bar store.
    ///
    /// Callers that replace or mutate bars should also update the relevant
    /// vertical [`ValueScale`] via [`ChartModel::try_autoscale_value_scale`]
    /// (or configure it explicitly). Mutating `store` while
    /// [`ChartModel::is_scalar_main`] is `true` does not exit scalar mode;
    /// use [`ChartModel::try_replace_bars_and_autoscale`] to switch back to
    /// OHLC bar mode.
    pub fn store_mut(&mut self) -> &mut BarStore {
        &mut self.store
    }

    /// Returns the horizontal time scale.
    #[must_use]
    pub fn time_scale(&self) -> &TimeScale {
        &self.time_scale
    }

    /// Returns mutable access to the horizontal time scale.
    pub fn time_scale_mut(&mut self) -> &mut TimeScale {
        &mut self.time_scale
    }

    /// Builds a per-frame horizontal projection for the current bar count.
    ///
    /// Returns `None` when the store is empty or the plot rectangle is invalid.
    #[must_use]
    pub fn time_projection(&self, plot_left: f64, plot_width: f64) -> Option<TimeProjection> {
        self.time_scale
            .projection(plot_left, plot_width, self.view_len())
    }

    /// Fits `scale` to the current view's lows and highs plus symmetric
    /// padding.
    ///
    /// `padding_fraction` is a fraction of the raw high-low span (for example
    /// `0.07` adds 7% above and below). A flat series gets a small non-zero
    /// range around its value. On logarithmic scales the lower bound is kept
    /// positive when possible.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::EmptyStore`] when the store is empty,
    /// [`ChartModelError::EmptyView`] when a filter hides all bars,
    /// [`ChartModelError::InvalidPadding`] for non-finite or negative padding,
    /// or [`ChartModelError::ValueScale`] when the computed range is rejected
    /// by the active scale mode. On error `scale` is preserved unchanged.
    pub fn try_autoscale_value_scale(
        &self,
        scale: &mut ValueScale,
        padding_fraction: f64,
    ) -> Result<(), ChartModelError> {
        let len = self.view_len();
        self.try_autoscale_value_scale_range(scale, padding_fraction, 0..len)
    }

    /// Fits `scale` to the lows and highs of the selected view index range plus
    /// symmetric padding.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidPadding`] for non-finite or negative
    /// padding, [`ChartModelError::InvalidRange`] when the range does not fit
    /// the current view, [`ChartModelError::EmptyStore`],
    /// [`ChartModelError::EmptyView`], or [`ChartModelError::EmptyRange`] when
    /// no bars can be scanned, or [`ChartModelError::ValueScale`] when the
    /// computed range is rejected by the active scale mode.
    pub fn try_autoscale_value_scale_range(
        &self,
        scale: &mut ValueScale,
        padding_fraction: f64,
        range: Range<usize>,
    ) -> Result<(), ChartModelError> {
        if !padding_fraction.is_finite() || padding_fraction < 0.0 {
            return Err(ChartModelError::InvalidPadding {
                value: padding_fraction,
            });
        }
        let (min, max) = self.value_low_high_for_range(range)?;
        let (low, high) = padded_value_bounds(scale.mode(), min, max, padding_fraction)?;
        scale.try_set_range(low, high)?;
        Ok(())
    }

    fn prepare_replacement_time_scale(
        &self,
        new_view_len: usize,
        plot_rect: Option<(f64, f64)>,
    ) -> (TimeScale, Range<usize>) {
        let mut next_time_scale = self.time_scale.clone();
        if new_view_len == 0 {
            let _ = next_time_scale.try_set_right_offset(0.0);
        } else if let Some((_, width)) = plot_rect {
            next_time_scale.correct_bar_spacing(width, new_view_len);
            next_time_scale.correct_offset(width, new_view_len);
            next_time_scale.do_fix_left_edge(width, new_view_len);
        } else if next_time_scale.fix_right_edge() && next_time_scale.right_offset() > 0.0 {
            let _ = next_time_scale.try_set_right_offset(0.0);
        }
        let visible = if new_view_len == 0 {
            0..0
        } else {
            match plot_rect
                .and_then(|(left, width)| next_time_scale.projection(left, width, new_view_len))
            {
                Some(projection) => {
                    let range = projection.visible_range();
                    if range.is_empty() {
                        0..new_view_len
                    } else {
                        range
                    }
                }
                None => 0..new_view_len,
            }
        };
        (next_time_scale, visible)
    }

    /// Atomically replaces all stored bars, switches out of pure scalar main
    /// mode, and fits `scale` to the visible range of the proposed data.
    ///
    /// Validation, time-scale preparation, and range calculation happen before
    /// any mutation; bars are validated once. `plot_rect` is the main plot
    /// `(left, width)` in the same coordinate space as
    /// [`TimeScale::projection`]; `None` fits all view bars. When the
    /// resulting view is empty (for example `bars = &[]`), `*scale` is left
    /// unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidPadding`] for negative or non-finite
    /// padding, [`ChartModelError::BarStorage`] if `bars` fails validation or
    /// ordering, [`ChartModelError::EmptyStore`] when visible bounds are not
    /// finite, or [`ChartModelError::ValueScale`] when the resulting range is
    /// rejected by the active scale mode. On error the previous store, main
    /// series, `scale`, time scale, and view cache are preserved.
    pub fn try_replace_bars_and_autoscale(
        &mut self,
        bars: &[Bar],
        scale: &mut ValueScale,
        padding_fraction: f64,
        plot_rect: Option<(f64, f64)>,
    ) -> Result<(), ChartModelError> {
        if !padding_fraction.is_finite() || padding_fraction < 0.0 {
            return Err(ChartModelError::InvalidPadding {
                value: padding_fraction,
            });
        }
        validate_sequence(bars, None)?;
        let view_ranges = self.view_ranges.as_deref();
        let new_view_len = candidate_view_len(view_ranges, bars);
        let (next_time_scale, visible) =
            self.prepare_replacement_time_scale(new_view_len, plot_rect);
        let next_value_scale = if new_view_len > 0 {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            visit_view_source_indices(view_ranges, bars, visible, |source_index| {
                let bar = &bars[source_index];
                min = min.min(bar.low);
                max = max.max(bar.high);
            });
            if !min.is_finite() || !max.is_finite() {
                return Err(ChartModelError::EmptyStore);
            }
            let (low, high) = padded_value_bounds(scale.mode(), min, max, padding_fraction)?;
            let mut next_scale = scale.clone();
            next_scale.try_set_range(low, high)?;
            Some(next_scale)
        } else {
            None
        };

        self.store.replace_all_validated(bars);
        self.main_series = None;
        self.time_scale = next_time_scale;
        if let Some(next_scale) = next_value_scale {
            *scale = next_scale;
        }
        self.invalidate_view_cache();
        Ok(())
    }

    /// Atomically switches the main timeline to a pure scalar [`ValueSeries`]
    /// and fits `scale` to its visible range.
    ///
    /// Validation and range calculation happen before any mutation; on error
    /// the previous store, main series, `scale`, time scale, and view cache are
    /// preserved.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidPadding`] for invalid padding or
    /// [`ChartModelError::ValueScale`] when the resulting range is rejected by
    /// the active scale mode.
    pub fn try_replace_main_series_and_autoscale(
        &mut self,
        series: ValueSeries,
        scale: &mut ValueScale,
        padding_fraction: f64,
        baseline: Option<f64>,
        plot_rect: Option<(f64, f64)>,
    ) -> Result<(), ChartModelError> {
        if !padding_fraction.is_finite() || padding_fraction < 0.0 {
            return Err(ChartModelError::InvalidPadding {
                value: padding_fraction,
            });
        }
        let view_ranges = self.view_ranges.as_deref();
        let timestamps = series.timestamps();
        let new_view_len = candidate_timestamps_view_len(view_ranges, timestamps);
        let (next_time_scale, visible) =
            self.prepare_replacement_time_scale(new_view_len, plot_rect);
        let next_value_scale = if new_view_len > 0 {
            let constraint = series.constraint();
            let non_negative = constraint == ValueConstraint::NonNegative;
            let values = series.values();
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            visit_timestamps_view_source_indices(
                view_ranges,
                timestamps,
                visible,
                |source_index| {
                    if let Some(Some(value)) = values.get(source_index).copied()
                        && value.is_finite()
                    {
                        if non_negative && value < 0.0 {
                            return;
                        }
                        min = min.min(value);
                        max = max.max(value);
                    }
                },
            );
            if min.is_finite() && max.is_finite() {
                let (low, high) = fitted_scalar_value_bounds(
                    scale.mode(),
                    min,
                    max,
                    baseline,
                    padding_fraction,
                    constraint,
                )?;
                let mut next_scale = scale.clone();
                next_scale.try_set_range(low, high)?;
                Some(next_scale)
            } else {
                None
            }
        } else {
            None
        };

        self.store.clear();
        self.main_series = Some(series);
        self.time_scale = next_time_scale;
        if let Some(next_scale) = next_value_scale {
            *scale = next_scale;
        }
        self.invalidate_view_cache();
        Ok(())
    }

    /// Fits `scale` to scalar values in `range` (either pure scalar
    /// `ValueSeries` values, or `Bar::close` when backed by OHLC bars).
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError`] for invalid padding, out-of-bounds/empty
    /// range, or scale-mode incompatibility.
    pub fn try_autoscale_scalar_scale_range(
        &self,
        scale: &mut ValueScale,
        padding_fraction: f64,
        range: Range<usize>,
        baseline: Option<f64>,
        constraint: ValueConstraint,
    ) -> Result<(), ChartModelError> {
        if !padding_fraction.is_finite() || padding_fraction < 0.0 {
            return Err(ChartModelError::InvalidPadding {
                value: padding_fraction,
            });
        }
        let (min, max) = self.scalar_low_high_for_range(range, constraint)?;
        let (low, high) = fitted_scalar_value_bounds(
            scale.mode(),
            min,
            max,
            baseline,
            padding_fraction,
            constraint,
        )?;
        scale.try_set_range(low, high)?;
        Ok(())
    }

    /// Returns raw scalar min/max bounds over `range` (`Bar::close` in OHLC bar
    /// mode, or `ValueSeries::values` in pure scalar mode).
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidRange`], [`ChartModelError::EmptyStore`],
    /// [`ChartModelError::EmptyView`], or [`ChartModelError::EmptyRange`].
    pub fn scalar_low_high_for_range(
        &self,
        range: Range<usize>,
        constraint: ValueConstraint,
    ) -> Result<(f64, f64), ChartModelError> {
        self.sync_view_cache();
        let len = self.view_cache.borrow().view_len;
        if range.start > range.end || range.end > len {
            return Err(ChartModelError::InvalidRange {
                start: range.start,
                end: range.end,
                len,
            });
        }
        if range.is_empty() {
            let empty_primary = self.primary_len() == 0;
            return Err(if empty_primary {
                ChartModelError::EmptyStore
            } else if len == 0 && self.view_ranges.is_some() {
                ChartModelError::EmptyView
            } else {
                ChartModelError::EmptyRange
            });
        }

        let non_negative = constraint == ValueConstraint::NonNegative;
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        match &self.main_series {
            Some(series) => {
                let values = series.values();
                self.for_each_source_index_in_view(range, |_, source_index| {
                    if let Some(Some(value)) = values.get(source_index).copied()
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
            None => {
                let closes = self.store.closes();
                self.for_each_source_index_in_view(range, |_, source_index| {
                    let value = closes[source_index];
                    if value.is_finite() {
                        if non_negative && value < 0.0 {
                            return;
                        }
                        min = min.min(value);
                        max = max.max(value);
                    }
                });
            }
        }
        if !min.is_finite() || !max.is_finite() {
            return Err(ChartModelError::EmptyRange);
        }
        Ok((min, max))
    }

    /// Returns the raw low/high value bounds of a view-index range.
    ///
    /// The range uses the same validation and empty-store/view/range error
    /// semantics as [`ChartModel::try_autoscale_value_scale_range`], without
    /// padding or mutating any scale.
    ///
    /// # Errors
    ///
    /// Returns [`ChartModelError::InvalidRange`], [`ChartModelError::EmptyStore`],
    /// [`ChartModelError::EmptyView`], or [`ChartModelError::EmptyRange`] when
    /// the range cannot be scanned.
    pub fn value_low_high_for_range(
        &self,
        range: Range<usize>,
    ) -> Result<(f64, f64), ChartModelError> {
        if let Some(series) = &self.main_series {
            return self.scalar_low_high_for_range(range, series.constraint());
        }
        self.sync_view_cache();
        let len = self.view_cache.borrow().view_len;
        if range.start > range.end || range.end > len {
            return Err(ChartModelError::InvalidRange {
                start: range.start,
                end: range.end,
                len,
            });
        }
        if range.is_empty() {
            let store_empty = self.store.is_empty();
            return Err(if store_empty {
                ChartModelError::EmptyStore
            } else if len == 0 && self.view_ranges.is_some() {
                ChartModelError::EmptyView
            } else {
                ChartModelError::EmptyRange
            });
        }

        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        {
            let cache = self.view_cache.borrow();
            let highs = self.store.highs();
            let lows = self.store.lows();
            for segment_index in 0..cache.segments.len() {
                let segment = &cache.segments[segment_index];
                let segment_view_start = if segment_index == 0 {
                    0
                } else {
                    cache.prefix[segment_index - 1]
                };
                let segment_view_end = cache.prefix[segment_index];
                let start = range.start.max(segment_view_start);
                let end = range.end.min(segment_view_end);
                if start >= end {
                    continue;
                }
                let source_start = segment.start + (start - segment_view_start);
                let source_end = segment.start + (end - segment_view_start);
                for source_index in source_start..source_end {
                    min = min.min(lows[source_index]);
                    max = max.max(highs[source_index]);
                }
            }
        }
        if !min.is_finite() || !max.is_finite() {
            return Err(ChartModelError::EmptyStore);
        }
        Ok((min, max))
    }
}

fn fitted_scalar_value_bounds(
    mode: ValueScaleMode,
    min: f64,
    max: f64,
    baseline: Option<f64>,
    padding_fraction: f64,
    constraint: ValueConstraint,
) -> Result<(f64, f64), ChartModelError> {
    let (mut low, mut high) = fitted_value_range(min, max, baseline, padding_fraction, constraint)
        .ok_or(ChartModelError::EmptyRange)?;
    if mode == ValueScaleMode::Logarithmic {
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
    Ok((low, high))
}

fn padded_value_bounds(
    mode: ValueScaleMode,
    min: f64,
    max: f64,
    padding_fraction: f64,
) -> Result<(f64, f64), ChartModelError> {
    let (mut low, mut high) =
        padded_raw_range(min, max, padding_fraction).ok_or(ChartModelError::EmptyStore)?;
    if mode == ValueScaleMode::Logarithmic {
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
    Ok((low, high))
}

fn candidate_timestamps_view_len(view_ranges: Option<&[(i64, i64)]>, timestamps: &[i64]) -> usize {
    match view_ranges {
        None => timestamps.len(),
        Some(ranges) => ranges
            .iter()
            .map(|&(start, end)| {
                let source_start = timestamps.partition_point(|&ts| ts < start);
                let source_end = timestamps.partition_point(|&ts| ts < end);
                source_end - source_start
            })
            .sum(),
    }
}

fn visit_timestamps_view_source_indices(
    view_ranges: Option<&[(i64, i64)]>,
    timestamps: &[i64],
    visible: Range<usize>,
    mut visit: impl FnMut(usize),
) {
    match view_ranges {
        None => {
            let start = visible.start.min(timestamps.len());
            let end = visible.end.min(timestamps.len());
            for index in start..end {
                visit(index);
            }
        }
        Some(ranges) => {
            let mut view_offset = 0usize;
            for &(start, end) in ranges {
                let source_start = timestamps.partition_point(|&ts| ts < start);
                let source_end = timestamps.partition_point(|&ts| ts < end);
                let segment_view_start = view_offset;
                let segment_view_end = view_offset + (source_end - source_start);
                let lo = visible.start.max(segment_view_start);
                let hi = visible.end.min(segment_view_end);
                if lo < hi {
                    let src_start = source_start + (lo - segment_view_start);
                    let src_end = source_start + (hi - segment_view_start);
                    for index in src_start..src_end {
                        visit(index);
                    }
                }
                view_offset = segment_view_end;
                if segment_view_end >= visible.end {
                    break;
                }
            }
        }
    }
}

fn candidate_view_len(view_ranges: Option<&[(i64, i64)]>, bars: &[Bar]) -> usize {
    match view_ranges {
        None => bars.len(),
        Some(ranges) => ranges
            .iter()
            .map(|&(start, end)| {
                let source_start = bars.partition_point(|bar| bar.timestamp < start);
                let source_end = bars.partition_point(|bar| bar.timestamp < end);
                source_end - source_start
            })
            .sum(),
    }
}

fn visit_view_source_indices(
    view_ranges: Option<&[(i64, i64)]>,
    bars: &[Bar],
    visible: Range<usize>,
    mut visit: impl FnMut(usize),
) {
    match view_ranges {
        None => {
            let start = visible.start.min(bars.len());
            let end = visible.end.min(bars.len());
            for index in start..end {
                visit(index);
            }
        }
        Some(ranges) => {
            let mut view_offset = 0usize;
            for &(start, end) in ranges {
                let source_start = bars.partition_point(|bar| bar.timestamp < start);
                let source_end = bars.partition_point(|bar| bar.timestamp < end);
                let segment_view_start = view_offset;
                let segment_view_end = view_offset + (source_end - source_start);
                let lo = visible.start.max(segment_view_start);
                let hi = visible.end.min(segment_view_end);
                if lo < hi {
                    let src_start = source_start + (lo - segment_view_start);
                    let src_end = source_start + (hi - segment_view_start);
                    for index in src_start..src_end {
                        visit(index);
                    }
                }
                view_offset = segment_view_end;
                if segment_view_end >= visible.end {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ChartModel, ChartModelError};
    use crate::bar::Bar;
    use crate::bar_store::BarStoreError;
    use crate::time_scale::TimeScale;
    use crate::value_scale::{ValueScale, ValueScaleError, ValueScaleMode};

    fn bar(timestamp: i64, low: f64, high: f64) -> Bar {
        let open = low;
        let close = high;
        Bar::new(timestamp, open, high, low, close, 10.0).unwrap()
    }

    fn linear_scale() -> ValueScale {
        ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0).unwrap()
    }

    #[test]
    fn default_model_is_empty_with_valid_default_time_scale() {
        let model = ChartModel::default();
        assert!(model.store().is_empty());
        assert_eq!(model.time_scale().bar_spacing(), 6.0);
        assert_eq!(model.time_scale().right_offset(), 5.0);
        assert!(model.time_projection(0.0, 500.0).is_none());
    }

    #[test]
    fn autoscale_fits_padded_range_and_preserves_explicit_scales() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        model
            .store_mut()
            .try_replace_all(&[bar(1, 90.0, 100.0), bar(2, 95.0, 120.0)])
            .unwrap();
        model.try_autoscale_value_scale(&mut scale, 0.1).unwrap();
        assert_eq!(scale.min(), 87.0);
        assert_eq!(scale.max(), 123.0);

        let projection = scale.projection(10.0, 300.0).unwrap();
        let y_top = projection.value_to_y(123.0).unwrap();
        let y_bottom = projection.value_to_y(87.0).unwrap();
        assert!((y_top - 10.0).abs() < 1e-9);
        assert!((y_bottom - 310.0).abs() < 1e-9);
    }

    #[test]
    fn autoscale_expands_flat_series_to_non_degenerate_range() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        model
            .store_mut()
            .try_replace_all(&[bar(1, 100.0, 100.0)])
            .unwrap();
        model.try_autoscale_value_scale(&mut scale, 0.0).unwrap();
        assert!(scale.min() < 100.0);
        assert!(scale.max() > 100.0);
        assert!(scale.projection(0.0, 100.0).is_some());

        let mut zero = ChartModel::default();
        let mut zero_scale = linear_scale();
        zero.store_mut()
            .try_replace_all(&[bar(1, 0.0, 0.0)])
            .unwrap();
        zero.try_autoscale_value_scale(&mut zero_scale, 0.0)
            .unwrap();
        assert_eq!(zero_scale.min(), -1.0);
        assert_eq!(zero_scale.max(), 1.0);
    }

    #[test]
    fn autoscale_range_fits_only_selected_bars_and_validates_range() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        model
            .store_mut()
            .try_replace_all(&[bar(1, 10.0, 20.0), bar(2, 100.0, 120.0), bar(3, 50.0, 60.0)])
            .unwrap();

        model
            .try_autoscale_value_scale_range(&mut scale, 0.1, 1..2)
            .unwrap();
        assert_eq!(scale.min(), 98.0);
        assert_eq!(scale.max(), 122.0);

        let reversed = std::ops::Range { start: 2, end: 1 };
        assert_eq!(
            model.try_autoscale_value_scale_range(&mut scale, 0.0, reversed),
            Err(ChartModelError::InvalidRange {
                start: 2,
                end: 1,
                len: 3,
            })
        );
        assert_eq!(
            model.try_autoscale_value_scale_range(&mut scale, 0.0, 0..4),
            Err(ChartModelError::InvalidRange {
                start: 0,
                end: 4,
                len: 3,
            })
        );
        assert_eq!(
            model.try_autoscale_value_scale_range(&mut scale, 0.0, 1..1),
            Err(ChartModelError::EmptyRange)
        );
        assert_eq!(scale.min(), 98.0);
        assert_eq!(scale.max(), 122.0);

        let empty = ChartModel::default();
        let mut empty_scale = linear_scale();
        assert_eq!(
            empty.try_autoscale_value_scale_range(&mut empty_scale, 0.0, 0..0),
            Err(ChartModelError::EmptyStore)
        );
    }

    #[test]
    fn autoscale_errors_preserve_previous_range() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        assert_eq!(
            model.try_autoscale_value_scale(&mut scale, 0.1),
            Err(ChartModelError::EmptyStore)
        );
        assert_eq!(scale.min(), 0.0);
        assert_eq!(scale.max(), 1.0);

        model
            .store_mut()
            .try_replace_all(&[bar(1, 90.0, 120.0)])
            .unwrap();
        assert_eq!(
            model.try_autoscale_value_scale(&mut scale, -0.1),
            Err(ChartModelError::InvalidPadding { value: -0.1 })
        );
        assert!(matches!(
            model.try_autoscale_value_scale(&mut scale, f64::NAN),
            Err(ChartModelError::InvalidPadding { value }) if value.is_nan()
        ));
        assert_eq!(scale.min(), 0.0);
        assert_eq!(scale.max(), 1.0);
    }

    #[test]
    fn autoscale_on_log_scale_keeps_lower_bound_positive() {
        let mut scale = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 20.0).unwrap();
        let mut model = ChartModel::new(TimeScale::new(10.0).unwrap());
        model
            .store_mut()
            .try_replace_all(&[bar(1, 0.1, 100.0)])
            .unwrap();
        model.try_autoscale_value_scale(&mut scale, 0.5).unwrap();
        assert!(scale.min() > 0.0);
        assert!(scale.max() > 100.0);
        assert!(scale.projection(0.0, 100.0).is_some());

        let mut invalid_scale = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 20.0).unwrap();
        let mut invalid = ChartModel::new(TimeScale::new(10.0).unwrap());
        invalid
            .store_mut()
            .try_replace_all(&[bar(1, -1.0, 2.0)])
            .unwrap();
        assert_eq!(
            invalid.try_autoscale_value_scale(&mut invalid_scale, 0.0),
            Err(ChartModelError::ValueScale(
                ValueScaleError::NonPositiveValue { value: -1.0 }
            ))
        );
        assert_eq!(invalid_scale.min(), 10.0);
        assert_eq!(invalid_scale.max(), 20.0);
    }

    #[test]
    fn time_projection_uses_current_bar_count() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        let bars: Vec<Bar> = (1..=100)
            .map(|i| bar(i, 90.0 + i as f64 * 0.1, 91.0 + i as f64 * 0.1))
            .collect();
        model.store_mut().try_replace_all(&bars).unwrap();
        model.time_scale_mut().try_set_bar_spacing(10.0).unwrap();
        model.time_scale_mut().try_set_right_offset(0.0).unwrap();
        model.try_autoscale_value_scale(&mut scale, 0.05).unwrap();

        let projection = model.time_projection(0.0, 500.0).unwrap();
        assert_eq!(projection.visible_range(), 50..100);
        assert_eq!(projection.total_bars(), 100);
    }

    #[test]
    fn view_time_ranges_filter_merge_and_map_view_indices() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        let bars: Vec<Bar> = (0..7)
            .map(|i| {
                let timestamp = i * 10;
                if i == 6 {
                    bar(timestamp, 1000.0, 2000.0)
                } else {
                    bar(timestamp, 100.0 + i as f64, 110.0 + i as f64)
                }
            })
            .collect();
        model.store_mut().try_replace_all(&bars).unwrap();
        assert_eq!(model.view_len(), 7);
        assert!(model.view_time_ranges().is_none());
        assert_eq!(model.view_source_index(3), Some(3));
        assert_eq!(model.view_timestamp(6), Some(60));

        let ranges = [(30, 60), (0, 20), (20, 25)];
        model.try_set_view_time_ranges(&ranges).unwrap();
        let expected = [(0, 25), (30, 60)];
        assert_eq!(model.view_time_ranges(), Some(expected.as_slice()));
        assert_eq!(model.view_len(), 6);
        assert_eq!(model.view_source_index(0), Some(0));
        assert_eq!(model.view_source_index(2), Some(2));
        assert_eq!(model.view_source_index(3), Some(3));
        assert_eq!(model.view_source_index(5), Some(5));
        assert_eq!(model.view_source_index(6), None);
        assert_eq!(model.view_timestamp(0), Some(0));
        assert_eq!(model.view_timestamp(3), Some(30));
        assert_eq!(model.view_last_bar().unwrap().timestamp, 50);
        assert_eq!(model.view_lower_bound_timestamp(0), 0);
        assert_eq!(model.view_lower_bound_timestamp(10), 1);
        assert_eq!(model.view_lower_bound_timestamp(15), 2);
        assert_eq!(model.view_lower_bound_timestamp(25), 3);
        assert_eq!(model.view_lower_bound_timestamp(30), 3);
        assert_eq!(model.view_lower_bound_timestamp(60), 6);

        model.time_scale_mut().try_set_bar_spacing(10.0).unwrap();
        model.time_scale_mut().try_set_right_offset(0.0).unwrap();
        let projection = model.time_projection(0.0, 30.0).unwrap();
        assert_eq!(projection.total_bars(), 6);
        assert_eq!(projection.visible_range(), 3..6);

        let revision_before = model.view_revision();
        model.try_autoscale_value_scale(&mut scale, 0.0).unwrap();
        assert!(scale.max() < 200.0);
        assert_eq!(model.view_revision(), revision_before);

        // Appending outside the filter keeps the view mapping stable while the
        // underlying store changes.
        model.store_mut().try_append(bar(70, 90.0, 95.0)).unwrap();
        assert_eq!(model.store().len(), 8);
        assert_eq!(model.view_len(), 6);
        assert!(model.view_revision() > revision_before);

        // Clearing restores every stored bar, including the outlier tail.
        model.clear_view_time_ranges();
        assert_eq!(model.view_len(), 8);
        assert!(model.view_time_ranges().is_none());
        assert_eq!(model.view_source_index(7), Some(7));

        // An explicit empty range array selects an empty view rather than all.
        model.try_set_view_time_ranges(&[]).unwrap();
        assert_eq!(model.view_len(), 0);
        assert_eq!(model.view_time_ranges(), Some(&[][..]));
        assert!(model.time_projection(0.0, 500.0).is_none());
        assert_eq!(
            model.try_autoscale_value_scale(&mut scale, 0.0),
            Err(ChartModelError::EmptyView)
        );
        assert!(model.view_last_bar().is_none());

        // Invalid ranges are atomic and preserve the previous filter.
        model.clear_view_time_ranges();
        let invalid = [(0, 10), (50, 20)];
        assert_eq!(
            model.try_set_view_time_ranges(&invalid),
            Err(ChartModelError::InvalidTimeRange {
                index: 1,
                start: 50,
                end: 20,
            })
        );
        assert!(model.view_time_ranges().is_none());
        assert_eq!(model.view_len(), 8);
    }

    #[test]
    fn view_cache_tracks_direct_store_mutations() {
        let mut model = ChartModel::default();
        model.try_set_view_time_ranges(&[(10, 30)]).unwrap();
        model
            .store_mut()
            .try_replace_all(&[bar(0, 1.0, 2.0), bar(10, 1.0, 2.0)])
            .unwrap();
        assert_eq!(model.view_len(), 1);
        model
            .store_mut()
            .try_replace_all(&[
                bar(10, 1.0, 2.0),
                bar(15, 1.0, 2.0),
                bar(20, 1.0, 2.0),
                bar(25, 1.0, 2.0),
                bar(100, 1.0, 2.0),
            ])
            .unwrap();
        assert_eq!(model.view_len(), 4);
        assert_eq!(model.view_timestamp(3), Some(25));
        model.store_mut().truncate(2);
        assert_eq!(model.view_len(), 2);
    }

    #[test]
    fn value_low_high_for_range_reports_raw_bounds() {
        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[bar(1, 90.0, 100.0), bar(2, 95.0, 120.0)])
            .unwrap();
        assert_eq!(model.value_low_high_for_range(0..2), Ok((90.0, 120.0)));
    }

    #[test]
    fn replace_bars_and_autoscale_is_atomic_and_clamps_offset() {
        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        model
            .store_mut()
            .try_replace_all(&[bar(0, 10.0, 11.0), bar(1, 12.0, 13.0)])
            .unwrap();
        model.try_autoscale_value_scale(&mut scale, 0.0).unwrap();
        let before_scale = scale.clone();
        model.time_scale_mut().try_set_right_offset(-50.0).unwrap();

        let invalid = [bar(2, 10.0, 11.0), bar(1, 10.0, 11.0)];
        assert!(matches!(
            model.try_replace_bars_and_autoscale(&invalid, &mut scale, 0.1, Some((0.0, 500.0))),
            Err(ChartModelError::BarStorage(
                BarStoreError::OutOfOrder { .. }
            ))
        ));
        assert_eq!(model.store().len(), 2);
        assert_eq!(scale, before_scale);
        assert_eq!(model.time_scale().right_offset(), -50.0);

        let replacement: Vec<Bar> = (0..5)
            .map(|i| bar(i, 20.0 + i as f64, 21.0 + i as f64))
            .collect();
        model
            .try_replace_bars_and_autoscale(&replacement, &mut scale, 0.0, Some((0.0, 500.0)))
            .unwrap();
        assert_eq!(model.store().len(), 5);
        // With 5 bars (base = 4) and MIN_VISIBLE_BARS_COUNT = 2, min_right_offset = -4 - 1 + 2 = -3.
        assert_eq!(model.time_scale().right_offset(), -3.0);
        assert_eq!(scale.min(), 20.0);
        assert!(scale.max() > 21.0 && scale.max() <= 25.0);
    }

    #[test]
    fn error_messages_are_specific() {
        assert_eq!(
            ChartModelError::EmptyStore.to_string(),
            "cannot autoscale an empty bar store"
        );
        assert_eq!(
            ChartModelError::InvalidPadding { value: -1.0 }.to_string(),
            "autoscale padding must be finite and non-negative, got -1"
        );
        assert_eq!(
            ChartModelError::ValueScale(ValueScaleError::NonFiniteRange).to_string(),
            "value range must be finite"
        );
        assert_eq!(
            ChartModelError::EmptyView.to_string(),
            "cannot autoscale an empty filtered view"
        );
        assert_eq!(
            ChartModelError::InvalidTimeRange {
                index: 1,
                start: 5,
                end: 5,
            }
            .to_string(),
            "view time range 1 must satisfy start < end, got 5..5"
        );
    }

    #[test]
    fn scalar_main_series_drives_timeline_view_filter_and_autoscale() {
        use crate::value_series::ValueSeries;

        let mut model = ChartModel::default();
        let mut scale = linear_scale();
        let mut series = ValueSeries::new();
        series
            .try_replace_all(&[(10, Some(100.0)), (20, None), (30, Some(120.0)), (40, None)])
            .unwrap();

        model
            .try_replace_main_series_and_autoscale(series, &mut scale, 0.0, None, None)
            .unwrap();
        assert!(model.is_scalar_main());
        assert!(model.store().is_empty());
        assert_eq!(model.primary_len(), 4);
        assert_eq!(model.view_len(), 4);
        assert_eq!(model.view_timestamp(1), Some(20));
        assert!(model.view_bar(0).is_none());
        assert!(model.view_last_bar().is_none());
        // Skips trailing None whitespace.
        assert_eq!(model.view_last_scalar(), Some(120.0));
        assert_eq!(scale.min(), 100.0);
        assert_eq!(scale.max(), 120.0);

        // View time ranges filter scalar main series cleanly.
        model.try_set_view_time_ranges(&[(10, 25)]).unwrap();
        assert_eq!(model.view_len(), 2);
        assert_eq!(model.view_last_scalar(), Some(100.0));
        model.try_autoscale_value_scale(&mut scale, 0.0).unwrap();
        assert!(scale.min() < 100.0 && scale.max() > 100.0);
        model.clear_view_time_ranges();

        // NonNegative scalar histogram main series anchors lower bound at 0.0.
        let mut non_neg = ValueSeries::non_negative();
        non_neg
            .try_replace_all(&[(10, Some(5.0)), (20, Some(15.0))])
            .unwrap();
        model
            .try_replace_main_series_and_autoscale(non_neg, &mut scale, 0.0, Some(0.0), None)
            .unwrap();
        assert_eq!(scale.min(), 0.0);
        assert_eq!(scale.max(), 15.0);

        // Logarithmic rejection is atomic and preserves previous scalar series.
        let mut log_scale = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 20.0).unwrap();
        let mut log_model = ChartModel::new(TimeScale::new(10.0).unwrap());
        let mut neg = ValueSeries::new();
        neg.try_replace_all(&[(1, Some(-5.0)), (2, Some(10.0))])
            .unwrap();
        assert_eq!(
            log_model.try_replace_main_series_and_autoscale(neg, &mut log_scale, 0.0, None, None),
            Err(ChartModelError::ValueScale(
                ValueScaleError::NonPositiveValue { value: -5.0 }
            ))
        );
        assert!(!log_model.is_scalar_main());

        // Switching back to OHLC bars clears scalar main mode atomically.
        model
            .try_replace_bars_and_autoscale(&[bar(1, 50.0, 60.0)], &mut scale, 0.0, None)
            .unwrap();
        assert!(!model.is_scalar_main());
        assert_eq!(model.store().len(), 1);
        assert_eq!(model.view_last_bar().unwrap().close, 60.0);
        assert_eq!(model.view_last_scalar(), Some(60.0));
    }
}
