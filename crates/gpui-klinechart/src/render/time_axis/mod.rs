//! Weighted time-axis tick selection and built-in time label formatting.

mod extrapolate;
mod paint;
#[cfg(test)]
mod tests;
mod ticks;

use std::sync::{Arc, Weak};

use gpui_klinechart_core::{ChartModel, TimeProjection, TimeTickWeight};

use crate::layout::infer_view_edge_steps;
use crate::style::{ChartStyle, format_time_tick_label_into};

#[cfg(test)]
use self::extrapolate::{
    choose_intraday_period, days_from_civil, populate_extrapolated_candidates,
    push_extrapolated_candidate, resolve_local_boundary_utc,
};
pub(in crate::render) use self::paint::{paint_time_axis, paint_vertical_grid};
use self::ticks::select_time_ticks_with_scratch;

const MAX_TIME_TICKS: usize = 128;
pub(super) const CALENDAR_SLOT_COUNT: usize = 3;
pub(super) const CALENDAR_SLOT_DAY: usize = 0;
pub(super) const CALENDAR_SLOT_MONTH: usize = 1;
pub(super) const CALENDAR_SLOT_YEAR: usize = 2;
pub(super) const STEP_SAMPLE_CAP: usize = 32;
/// Clean clock periods that each divide `MS_PER_DAY` (`86_400_000 ms`) evenly,
/// in ascending order. Consecutive ratios never exceed `2.5x` (`2 -> 5`).
pub(super) const INTRADAY_PERIODS_MS: &[i64] = &[
    1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000,
    120_000, 300_000, 600_000, 900_000, 1_800_000, 3_600_000, 7_200_000, 10_800_000, 14_400_000,
    21_600_000, 43_200_000,
];
pub(super) const MS_PER_DAY: i128 = 86_400_000;
const DEFAULT_TICK_MARK_MAX_CHAR_LEN: f64 = 8.0;
const SECOND_TICK_MARK_MAX_CHAR_LEN: f64 = 9.0;
const MILLIS_TICK_MARK_MAX_CHAR_LEN: f64 = 12.0;
const CUSTOM_TICK_MARK_MAX_CHAR_LEN: f64 = 10.0;
const VISIBLE_EDGE_EPSILON: f64 = 1e-9;
pub(super) const MAX_DIRECT_EXTRAPOLATED_SCAN: i64 = 4_096;
pub(super) const MAX_FAST_BOUNDARY_ITERS: usize = 65_536;

/// `(timestamp, weight, center_x)` for one selected time-axis tick (including
/// extrapolated ticks across empty left/right regions).
pub(super) type SelectedTimeTick = (i64, TimeTickWeight, f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimeTicksCacheKey {
    /// Identifies the owning `ChartModel`'s `BarStore` instance across OHLC/scalar swaps;
    /// `is_scalar_main`, `generation`, `view_revision`, `view_len`, `first_ts`, and `last_ts`
    /// cover primary-series changes (keeping in-place tail updates at a 100% cache hit).
    store_id: u64,
    is_scalar_main: bool,
    generation: u64,
    view_revision: u64,
    view_len: usize,
    first_ts: Option<i64>,
    last_ts: Option<i64>,
    vis_start: i64,
    vis_end_inclusive: i64,
    bar_spacing_bits: u64,
    plot_x_bits: u64,
    plot_w_bits: u64,
    right_offset_bits: u64,
    max_label_width_bits: u64,
    tz_offset_seconds: i64,
    has_tz_resolver: bool,
}

/// Reusable time-tick selection scratch buffers and viewport-keyed cache owned
/// by [`super::cache::RenderCache`].
#[derive(Debug)]
pub(crate) struct TimeTickScratch {
    pub(super) calendar_buckets: [Vec<(i64, TimeTickWeight)>; CALENDAR_SLOT_COUNT],
    pub(super) intraday_cands: Vec<(i64, TimeTickWeight)>,
    pub(super) fallback_cands: Vec<(i64, TimeTickWeight)>,
    pub(super) gap_scratch: Vec<usize>,
    pub(super) marks: Vec<(i64, TimeTickWeight)>,
    pub(super) next_marks: Vec<(i64, TimeTickWeight)>,
    cache_key: Option<TimeTicksCacheKey>,
    tz_resolver_weak: Option<Weak<dyn Fn(i64) -> i64 + Send + Sync>>,
    pub(super) cached_ticks: [SelectedTimeTick; MAX_TIME_TICKS],
    cached_count: usize,
    pub(super) cached_max_label_width: f64,
    #[cfg(test)]
    pub(crate) cache_hits: u64,
    #[cfg(test)]
    pub(crate) cache_misses: u64,
}

impl Default for TimeTickScratch {
    fn default() -> Self {
        Self {
            calendar_buckets: std::array::from_fn(|_| Vec::new()),
            intraday_cands: Vec::new(),
            fallback_cands: Vec::new(),
            gap_scratch: Vec::new(),
            marks: Vec::new(),
            next_marks: Vec::new(),
            cache_key: None,
            tz_resolver_weak: None,
            cached_ticks: [(0i64, TimeTickWeight::Second, 0.0_f64); MAX_TIME_TICKS],
            cached_count: 0,
            cached_max_label_width: 0.0,
            #[cfg(test)]
            cache_hits: 0,
            #[cfg(test)]
            cache_misses: 0,
        }
    }
}

fn canonical_bits(value: f64) -> u64 {
    if value == 0.0 {
        0.0_f64.to_bits()
    } else {
        value.to_bits()
    }
}

pub(super) fn prepare_time_ticks(
    model: &ChartModel,
    time_projection: Option<&TimeProjection>,
    plot_x: f64,
    style: &ChartStyle,
    scratch: &mut TimeTickScratch,
) -> usize {
    let view_len = model.view_len();
    if view_len == 0 {
        return 0;
    }
    let Some(time_projection) = time_projection else {
        return 0;
    };
    let plot_left = time_projection.plot_left();
    let plot_width = time_projection.plot_width();
    let (Some(left_logical), Some(right_logical)) = (
        time_projection.x_to_logical(plot_left),
        time_projection.x_to_logical(plot_left + plot_width),
    ) else {
        return 0;
    };
    let (head_step, tail_step) = infer_view_edge_steps(model);
    let first_ts = model.view_timestamp(0);
    let last_ts = model.view_timestamp(view_len - 1);
    let last_valid = (view_len - 1) as i64;
    let mut vis_start = ((left_logical - 0.5 + VISIBLE_EDGE_EPSILON).floor() + 1.0) as i64;
    let mut vis_end_inclusive = ((right_logical + 0.5 - VISIBLE_EDGE_EPSILON).ceil() - 1.0) as i64;
    if head_step.is_none() || first_ts.is_none() {
        vis_start = vis_start.max(0);
    }
    if tail_step.is_none() || last_ts.is_none() {
        vis_end_inclusive = vis_end_inclusive.min(last_valid);
    }
    if vis_start > vis_end_inclusive {
        return 0;
    }
    let max_label_width = max_tick_label_width(
        style.small_font_size,
        style.time_formatter.is_some(),
        finer_step(head_step, tail_step),
    );
    let has_tz_resolver = style.time_zone_offset_resolver.is_some();
    let resolver_matches = match (&style.time_zone_offset_resolver, &scratch.tz_resolver_weak) {
        (None, None) => true,
        (Some(r), Some(weak)) => {
            weak.strong_count() > 0
                && std::ptr::eq(weak.as_ptr().cast::<()>(), Arc::as_ptr(r).cast::<()>())
        }
        _ => false,
    };
    let key = TimeTicksCacheKey {
        store_id: model.store().id(),
        is_scalar_main: model.is_scalar_main(),
        generation: model.primary_generation(),
        view_revision: model.view_revision(),
        view_len,
        first_ts,
        last_ts,
        vis_start,
        vis_end_inclusive,
        bar_spacing_bits: canonical_bits(time_projection.bar_spacing()),
        plot_x_bits: canonical_bits(plot_x),
        plot_w_bits: canonical_bits(plot_width),
        right_offset_bits: canonical_bits(model.time_scale().right_offset()),
        max_label_width_bits: canonical_bits(max_label_width),
        tz_offset_seconds: style.time_zone_offset_seconds,
        has_tz_resolver,
    };
    if scratch.cache_key == Some(key) && resolver_matches {
        #[cfg(test)]
        {
            scratch.cache_hits = scratch.cache_hits.saturating_add(1);
        }
        return scratch.cached_count;
    }
    #[cfg(test)]
    {
        scratch.cache_misses = scratch.cache_misses.saturating_add(1);
    }
    let tz_offset_at = |ts: i64| style.resolve_time_zone_offset_seconds(ts);
    let count = select_time_ticks_with_scratch(
        (vis_start, vis_end_inclusive),
        view_len,
        (head_step, first_ts),
        (tail_step, last_ts),
        time_projection.bar_spacing(),
        max_label_width,
        |index| model.view_timestamp(index),
        |index| time_projection.logical_to_x(index as f64),
        &tz_offset_at,
        scratch,
    );
    scratch.cache_key = Some(key);
    scratch.tz_resolver_weak = style.time_zone_offset_resolver.as_ref().map(Arc::downgrade);
    scratch.cached_count = count;
    scratch.cached_max_label_width = max_label_width;
    count
}

fn finer_step(head_step: Option<i64>, tail_step: Option<i64>) -> Option<i64> {
    match (head_step, tail_step) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

fn max_tick_label_width(font_size: f32, custom_formatter: bool, bar_step_ms: Option<i64>) -> f64 {
    let pixels_per_8 = (f64::from(font_size) + 4.0) * 5.0;
    let char_len = if custom_formatter {
        CUSTOM_TICK_MARK_MAX_CHAR_LEN
    } else if bar_step_ms.is_some_and(|step| step > 0 && step < 1_000) {
        MILLIS_TICK_MARK_MAX_CHAR_LEN
    } else if bar_step_ms.is_some_and(|step| step > 0 && step < 60_000) {
        SECOND_TICK_MARK_MAX_CHAR_LEN
    } else {
        DEFAULT_TICK_MARK_MAX_CHAR_LEN
    };
    (pixels_per_8 * (char_len / DEFAULT_TICK_MARK_MAX_CHAR_LEN)).max(1.0)
}

#[cfg(test)]
fn format_weighted_time_label(
    timestamp: i64,
    weight: TimeTickWeight,
    style: &crate::style::ChartStyle,
) -> String {
    let mut out = String::new();
    format_weighted_time_label_into(&mut out, timestamp, weight, style);
    out
}

fn format_weighted_time_label_into(
    out: &mut String,
    timestamp: i64,
    weight: TimeTickWeight,
    style: &crate::style::ChartStyle,
) {
    out.clear();
    match &style.time_formatter {
        Some(formatter) => out.push_str(&formatter(timestamp)),
        None => format_time_tick_label_into(
            out,
            timestamp,
            weight,
            style.resolve_time_zone_offset_seconds(timestamp),
        ),
    }
}
