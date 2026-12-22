//! Weighted time-axis tick selection and built-in time label formatting.

#[cfg(test)]
use std::ops::Range;

use gpui_kit::{App, Bounds, ContentMask, FontWeight, TextAlign, Window, fill, point, px, size};
use gpui_klinechart_core::{ChartModel, TimeProjection, TimeTickWeight, civil_time_parts};

use crate::layout::infer_view_edge_steps;
use std::sync::{Arc, Weak};

use crate::style::{ChartStyle, format_time_tick_label};

use super::context::RenderContext;
use super::draw::{paint_styled_line, paint_text_aligned};

const MAX_TIME_TICKS: usize = 128;
const CALENDAR_SLOT_COUNT: usize = 3;
const CALENDAR_SLOT_DAY: usize = 0;
const CALENDAR_SLOT_MONTH: usize = 1;
const CALENDAR_SLOT_YEAR: usize = 2;
const STEP_SAMPLE_CAP: usize = 32;
/// Clean clock periods that each divide `MS_PER_DAY` (`86_400_000 ms`) evenly,
/// in ascending order. Consecutive ratios never exceed `2.5x` (`2 -> 5`).
const INTRADAY_PERIODS_MS: &[i64] = &[
    1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000,
    120_000, 300_000, 600_000, 900_000, 1_800_000, 3_600_000, 7_200_000, 10_800_000, 14_400_000,
    21_600_000, 43_200_000,
];
const MS_PER_DAY: i128 = 86_400_000;
const DEFAULT_TICK_MARK_MAX_CHAR_LEN: f64 = 8.0;
const SECOND_TICK_MARK_MAX_CHAR_LEN: f64 = 9.0;
const MILLIS_TICK_MARK_MAX_CHAR_LEN: f64 = 12.0;
const CUSTOM_TICK_MARK_MAX_CHAR_LEN: f64 = 10.0;
const VISIBLE_EDGE_EPSILON: f64 = 1e-9;
const MAX_DIRECT_EXTRAPOLATED_SCAN: i64 = 4_096;
const MAX_FAST_BOUNDARY_ITERS: usize = 65_536;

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
    calendar_buckets: [Vec<(i64, TimeTickWeight)>; CALENDAR_SLOT_COUNT],
    intraday_cands: Vec<(i64, TimeTickWeight)>,
    fallback_cands: Vec<(i64, TimeTickWeight)>,
    gap_scratch: Vec<usize>,
    marks: Vec<(i64, TimeTickWeight)>,
    next_marks: Vec<(i64, TimeTickWeight)>,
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

fn days_from_civil(year: i64, month: u32, day: u32) -> i128 {
    let y = year as i128 - i128::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i128;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i128 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn ceil_div_pos(num: i128, den: i128) -> Option<i128> {
    if den <= 0 {
        return None;
    }
    let q = num.div_euclid(den);
    let r = num.rem_euclid(den);
    if r > 0 { q.checked_add(1) } else { Some(q) }
}

fn extrapolated_timestamp(anchor_idx: i64, anchor_ts: i64, step: i64, index: i64) -> Option<i64> {
    let delta = (index as i128 - anchor_idx as i128).checked_mul(step as i128)?;
    let ts = (anchor_ts as i128).checked_add(delta)?;
    i64::try_from(ts).ok()
}

fn infer_nominal_step_ms_in_range(
    lo: usize,
    hi: usize,
    total_bars: usize,
    timestamp_at: &impl Fn(usize) -> Option<i64>,
) -> (Option<i64>, usize) {
    let mut samples = [0i64; STEP_SAMPLE_CAP];
    let mut count = 0usize;
    if lo < hi {
        let span = hi - lo;
        if span <= STEP_SAMPLE_CAP {
            for i in lo..hi {
                if let (Some(t0), Some(t1)) = (timestamp_at(i), timestamp_at(i + 1)) {
                    let dt = t1.saturating_sub(t0);
                    if dt > 0 {
                        samples[count] = dt;
                        count += 1;
                    }
                }
            }
        } else {
            for k in 0..STEP_SAMPLE_CAP {
                let i = lo + (k * span) / STEP_SAMPLE_CAP;
                if let (Some(t0), Some(t1)) = (timestamp_at(i), timestamp_at(i + 1)) {
                    let dt = t1.saturating_sub(t0);
                    if dt > 0 {
                        samples[count] = dt;
                        count += 1;
                    }
                }
            }
        }
    } else if lo == hi {
        let pair = if lo + 1 < total_bars {
            (timestamp_at(lo), timestamp_at(lo + 1))
        } else if lo > 0 {
            (timestamp_at(lo - 1), timestamp_at(lo))
        } else {
            (None, None)
        };
        if let (Some(t0), Some(t1)) = pair {
            let dt = t1.saturating_sub(t0);
            if dt > 0 {
                samples[0] = dt;
                count = 1;
            }
        }
    }
    if count == 0 {
        return (None, 0);
    }
    samples[..count].sort_unstable();
    (Some(samples[count / 2]), count)
}

fn choose_intraday_period(nominal_step_ms: Option<i64>, max_indexes_per_mark: i64) -> Option<i64> {
    let step = nominal_step_ms.filter(|&s| s > 0 && i128::from(s) < MS_PER_DAY)?;
    let m = max_indexes_per_mark.max(1);
    if m == 1 {
        return Some(if MS_PER_DAY % i128::from(step) == 0 {
            step
        } else {
            1
        });
    }
    let min_tick_ms = i128::from(m).saturating_mul(i128::from(step));
    if min_tick_ms >= MS_PER_DAY {
        return None;
    }
    if let Some(&period) = INTRADAY_PERIODS_MS
        .iter()
        .find(|&&p| i128::from(p) >= min_tick_ms && p % step == 0)
    {
        return Some(period);
    }
    INTRADAY_PERIODS_MS
        .iter()
        .copied()
        .find(|&p| i128::from(p) >= min_tick_ms)
}

fn intraday_weight_from_local_ms(prev_ms: u32, cur_ms: u32) -> TimeTickWeight {
    if prev_ms / 43_200_000 != cur_ms / 43_200_000 {
        TimeTickWeight::Hour12
    } else if prev_ms / 21_600_000 != cur_ms / 21_600_000 {
        TimeTickWeight::Hour6
    } else if prev_ms / 10_800_000 != cur_ms / 10_800_000 {
        TimeTickWeight::Hour3
    } else if prev_ms / 3_600_000 != cur_ms / 3_600_000 {
        TimeTickWeight::Hour1
    } else if prev_ms / 1_800_000 != cur_ms / 1_800_000 {
        TimeTickWeight::Minute30
    } else if prev_ms / 300_000 != cur_ms / 300_000 {
        TimeTickWeight::Minute5
    } else if prev_ms / 60_000 != cur_ms / 60_000 {
        TimeTickWeight::Minute1
    } else if prev_ms / 30_000 != cur_ms / 30_000 {
        TimeTickWeight::Second30
    } else if prev_ms / 15_000 != cur_ms / 15_000 {
        TimeTickWeight::Second15
    } else if prev_ms / 5_000 != cur_ms / 5_000 {
        TimeTickWeight::Second5
    } else if prev_ms / 1_000 != cur_ms / 1_000 {
        TimeTickWeight::Second
    } else if prev_ms / 500 != cur_ms / 500 {
        TimeTickWeight::Millisecond500
    } else if prev_ms / 100 != cur_ms / 100 {
        TimeTickWeight::Millisecond100
    } else if prev_ms / 10 != cur_ms / 10 {
        TimeTickWeight::Millisecond10
    } else {
        TimeTickWeight::Millisecond1
    }
}

fn intraday_weight(
    prev: i64,
    cur: i64,
    prev_tz: i64,
    cur_tz: i64,
    prev_ms: u32,
    cur_ms: u32,
) -> Option<TimeTickWeight> {
    if prev_tz == cur_tz {
        TimeTickWeight::between(prev, cur, cur_tz)
    } else {
        Some(intraday_weight_from_local_ms(prev_ms, cur_ms))
    }
}

fn resolve_local_boundary_utc(
    local_ms: i128,
    hint_tz_seconds: i64,
    tz_offset_at: &impl Fn(i64) -> i64,
) -> i128 {
    let clamp_i64 = |v: i128| v.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
    let local_at = |utc: i128| -> i128 {
        utc.saturating_add(i128::from(tz_offset_at(clamp_i64(utc))) * 1_000)
    };
    let approx = local_ms.saturating_sub(i128::from(hint_tz_seconds) * 1_000);
    let tz1 = tz_offset_at(clamp_i64(approx));
    let refined1 = local_ms.saturating_sub(i128::from(tz1) * 1_000);
    let tz2 = tz_offset_at(clamp_i64(refined1));
    let tz_prev = tz_offset_at(clamp_i64(approx.saturating_sub(MS_PER_DAY)));
    let tz_next = tz_offset_at(clamp_i64(approx.saturating_add(MS_PER_DAY)));

    let mut best_valid: Option<i128> = None;
    let mut best_invalid: Option<i128> = None;
    for off in [hint_tz_seconds, tz1, tz2, tz_prev, tz_next] {
        let cand = local_ms.saturating_sub(i128::from(off) * 1_000);
        if local_at(cand) >= local_ms {
            best_valid = Some(best_valid.map_or(cand, |b| b.min(cand)));
        } else {
            best_invalid = Some(best_invalid.map_or(cand, |b| b.max(cand)));
        }
    }

    if let Some(mut hi) = best_valid {
        if local_at(hi.saturating_sub(1)) < local_ms {
            return hi;
        }
        if let Some(mut lo) = best_invalid
            && lo < hi
        {
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if local_at(mid) >= local_ms {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return hi;
        }
        return hi;
    }

    let mut lo = best_invalid.unwrap_or(approx);
    let mut hi = lo;
    for _ in 0..4 {
        hi = hi.saturating_add(MS_PER_DAY);
        if local_at(hi) >= local_ms {
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if local_at(mid) >= local_ms {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return hi;
        }
        lo = hi;
    }
    approx
}

fn classify_and_push_candidate(
    index: i64,
    prev: i64,
    cur: i64,
    chosen_period: Option<i64>,
    tz_offset_at: &impl Fn(i64) -> i64,
    calendar_buckets: &mut [Vec<(i64, TimeTickWeight)>; CALENDAR_SLOT_COUNT],
    intraday_cands: &mut Vec<(i64, TimeTickWeight)>,
) {
    if cur <= prev {
        return;
    }
    let prev_tz = tz_offset_at(prev);
    let cur_tz = tz_offset_at(cur);
    let prev_local = i128::from(prev) + i128::from(prev_tz) * 1_000;
    let cur_local = i128::from(cur) + i128::from(cur_tz) * 1_000;
    let prev_day = prev_local.div_euclid(MS_PER_DAY);
    let cur_day = cur_local.div_euclid(MS_PER_DAY);
    if cur_day > prev_day {
        let (prev_year, prev_month, ..) = civil_time_parts(prev, prev_tz);
        let (year, month, ..) = civil_time_parts(cur, cur_tz);
        if year > prev_year {
            calendar_buckets[CALENDAR_SLOT_YEAR].push((index, TimeTickWeight::Year));
        } else if year == prev_year && month > prev_month {
            calendar_buckets[CALENDAR_SLOT_MONTH].push((index, TimeTickWeight::Month));
        } else {
            calendar_buckets[CALENDAR_SLOT_DAY].push((index, TimeTickWeight::Day));
        }
        return;
    }
    if cur_day == prev_day
        && let Some(period) = chosen_period
    {
        let period = period as u32;
        let prev_ms = (prev_local - prev_day * MS_PER_DAY) as u32;
        let cur_ms = (cur_local - cur_day * MS_PER_DAY) as u32;
        if prev_ms / period != cur_ms / period
            && let Some(weight) = intraday_weight(prev, cur, prev_tz, cur_tz, prev_ms, cur_ms)
        {
            intraday_cands.push((index, weight));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_extrapolated_candidate(
    index: i64,
    anchor_idx: i64,
    anchor_ts: i64,
    step: i64,
    chosen_period: Option<i64>,
    tz_offset_at: &impl Fn(i64) -> i64,
    calendar_buckets: &mut [Vec<(i64, TimeTickWeight)>; CALENDAR_SLOT_COUNT],
    intraday_cands: &mut Vec<(i64, TimeTickWeight)>,
) {
    let Some(timestamp) = extrapolated_timestamp(anchor_idx, anchor_ts, step, index) else {
        return;
    };
    let Some(prev) = timestamp.checked_sub(step) else {
        return;
    };
    classify_and_push_candidate(
        index,
        prev,
        timestamp,
        chosen_period,
        tz_offset_at,
        calendar_buckets,
        intraday_cands,
    );
}

#[allow(clippy::too_many_arguments)]
fn populate_extrapolated_candidates(
    seg_lo: i64,
    seg_hi: i64,
    anchor_idx: i64,
    anchor_ts: i64,
    step: i64,
    max_indexes_per_mark: i64,
    chosen_period: Option<i64>,
    tz_offset_at: &impl Fn(i64) -> i64,
    calendar_buckets: &mut [Vec<(i64, TimeTickWeight)>; CALENDAR_SLOT_COUNT],
    intraday_cands: &mut Vec<(i64, TimeTickWeight)>,
) {
    if seg_lo > seg_hi || step <= 0 {
        return;
    }
    if seg_hi.saturating_sub(seg_lo) <= MAX_DIRECT_EXTRAPOLATED_SCAN {
        for index in seg_lo..=seg_hi {
            push_extrapolated_candidate(
                index,
                anchor_idx,
                anchor_ts,
                step,
                chosen_period,
                tz_offset_at,
                calendar_buckets,
                intraday_cands,
            );
        }
        return;
    }

    let step_128 = step as i128;
    let anchor_idx_128 = anchor_idx as i128;
    let anchor_ts_128 = anchor_ts as i128;
    let ts_start =
        anchor_ts_128.saturating_add((seg_lo as i128 - anchor_idx_128).saturating_mul(step_128));
    let ts_end =
        anchor_ts_128.saturating_add((seg_hi as i128 - anchor_idx_128).saturating_mul(step_128));
    let ts_prev_start = ts_start.saturating_sub(step_128);
    let min_tick_ms = (max_indexes_per_mark.max(1) as i128).saturating_mul(step_128);
    let clamp_i64 = |v: i128| v.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
    let start_i64 = clamp_i64(ts_prev_start);
    let mut hint_tz = tz_offset_at(start_i64);

    let mut last_pushed: Option<i64> = None;
    let mut emit_for_boundary = |boundary_utc: i128| -> Option<i128> {
        let idx_128 = anchor_idx_128.checked_add(ceil_div_pos(
            boundary_utc.checked_sub(anchor_ts_128)?,
            step_128,
        )?)?;
        let idx = i64::try_from(idx_128).ok()?;
        if idx < seg_lo {
            return None;
        }
        if idx > seg_hi {
            return Some(ts_end.saturating_add(1));
        }
        let cur_ts =
            anchor_ts_128.saturating_add((idx_128 - anchor_idx_128).saturating_mul(step_128));
        if last_pushed.is_none_or(|prev| idx > prev) {
            push_extrapolated_candidate(
                idx,
                anchor_idx,
                anchor_ts,
                step,
                chosen_period,
                tz_offset_at,
                calendar_buckets,
                intraday_cands,
            );
            last_pushed = Some(idx);
        }
        Some(cur_ts)
    };

    if min_tick_ms >= 366 * MS_PER_DAY {
        let (mut year, ..) = civil_time_parts(start_i64, hint_tz);
        let raw_stride = (min_tick_ms / (366 * MS_PER_DAY)).max(1);
        let year_stride = if raw_stride > 16 {
            i64::try_from((raw_stride / 4).max(1)).unwrap_or(i64::MAX)
        } else {
            1
        };
        year = year.saturating_add(1);
        for _ in 0..MAX_FAST_BOUNDARY_ITERS {
            let boundary_utc = resolve_local_boundary_utc(
                days_from_civil(year, 1, 1) * MS_PER_DAY,
                hint_tz,
                tz_offset_at,
            );
            if boundary_utc > ts_end {
                break;
            }
            if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
                if cur_ts > ts_end {
                    break;
                }
                let next_i64 = clamp_i64(cur_ts);
                hint_tz = tz_offset_at(next_i64);
                let (cur_year, ..) = civil_time_parts(next_i64, hint_tz);
                let advanced = cur_year.saturating_add(year_stride);
                year = advanced.max(year.saturating_add(1));
            } else {
                hint_tz = tz_offset_at(clamp_i64(boundary_utc));
                year = year.saturating_add(year_stride);
            }
        }
        return;
    }

    if min_tick_ms >= 31 * MS_PER_DAY {
        let (mut year, mut month, ..) = civil_time_parts(start_i64, hint_tz);
        month += 1;
        if month > 12 {
            month = 1;
            year = year.saturating_add(1);
        }
        for _ in 0..MAX_FAST_BOUNDARY_ITERS {
            let boundary_utc = resolve_local_boundary_utc(
                days_from_civil(year, month, 1) * MS_PER_DAY,
                hint_tz,
                tz_offset_at,
            );
            if boundary_utc > ts_end {
                break;
            }
            if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
                if cur_ts > ts_end {
                    break;
                }
                let next_i64 = clamp_i64(cur_ts);
                hint_tz = tz_offset_at(next_i64);
                let (cy, cm, ..) = civil_time_parts(next_i64, hint_tz);
                let (mut ny, mut nm) = (cy, cm + 1);
                if nm > 12 {
                    nm = 1;
                    ny = ny.saturating_add(1);
                }
                if (ny, nm) > (year, month) {
                    year = ny;
                    month = nm;
                } else {
                    month += 1;
                    if month > 12 {
                        month = 1;
                        year = year.saturating_add(1);
                    }
                }
            } else {
                hint_tz = tz_offset_at(clamp_i64(boundary_utc));
                month += 1;
                if month > 12 {
                    month = 1;
                    year = year.saturating_add(1);
                }
            }
        }
        return;
    }

    let d = match chosen_period {
        Some(p) if p > 0 && MS_PER_DAY % i128::from(p) == 0 => i128::from(p),
        _ => MS_PER_DAY,
    };
    let mut k = ts_prev_start
        .saturating_add(i128::from(hint_tz) * 1_000)
        .div_euclid(d)
        + 1;
    for _ in 0..MAX_FAST_BOUNDARY_ITERS {
        let boundary_utc = resolve_local_boundary_utc(k.saturating_mul(d), hint_tz, tz_offset_at);
        if boundary_utc > ts_end {
            break;
        }
        if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
            if cur_ts > ts_end {
                break;
            }
            hint_tz = tz_offset_at(clamp_i64(cur_ts));
            let next_k = cur_ts
                .saturating_add(i128::from(hint_tz) * 1_000)
                .div_euclid(d)
                + 1;
            k = next_k.max(k + 1);
        } else {
            hint_tz = tz_offset_at(clamp_i64(boundary_utc));
            k += 1;
        }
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

pub(super) fn paint_vertical_grid(
    window: &mut Window,
    selected: &[SelectedTimeTick],
    ctx: &RenderContext<'_>,
) {
    if selected.is_empty() {
        return;
    }
    let stack_height = (ctx.stack_bottom - ctx.layout.plot_y).max(0.0);
    if stack_height <= 0.0 {
        return;
    }
    window.with_content_mask(
        Some(ContentMask {
            bounds: ctx.stack_bounds,
        }),
        |window| {
            for &(_, _, center_x) in selected {
                if center_x < ctx.layout.plot_x || center_x > ctx.layout.plot_right {
                    continue;
                }
                let snapped_x = ctx.snap(center_x);
                paint_styled_line(
                    window,
                    (snapped_x, ctx.layout.plot_y),
                    (snapped_x, ctx.stack_bottom),
                    1.0,
                    ctx.style.grid_line_pattern,
                    ctx.palette.grid_line,
                    ctx.hairline,
                );
            }
        },
    );
}

pub(super) fn paint_time_axis(
    window: &mut Window,
    cx: &mut App,
    selected: &[SelectedTimeTick],
    max_label_width: f64,
    ctx: &RenderContext<'_>,
) {
    if selected.is_empty() {
        return;
    }
    let font_size = ctx.style.small_font_size;
    let ticks_top = ctx.stack_bottom;
    window.with_content_mask(
        Some(ContentMask {
            bounds: ctx.time_axis_bounds,
        }),
        |window| {
            for &(timestamp, weight, center_x) in selected {
                if center_x < ctx.layout.plot_x - max_label_width
                    || center_x > ctx.layout.plot_right + max_label_width
                {
                    continue;
                }
                let snapped_x = ctx.snap(center_x);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(snapped_x as f32), px(ticks_top as f32)),
                        size(px(ctx.hairline as f32), px(4.0)),
                    ),
                    ctx.palette.border,
                ));
                let label = format_weighted_time_label(timestamp, weight, ctx.style);
                let font_weight = if weight >= TimeTickWeight::Month {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                };
                paint_text_aligned(
                    window,
                    cx,
                    &label,
                    (center_x as f32, (ticks_top + 6.0) as f32),
                    (TextAlign::Center, Some(px(0.0))),
                    (font_size, ctx.palette.muted_text, font_weight),
                    ctx,
                );
            }
        },
    );
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn select_time_ticks(
    visible: Range<usize>,
    total_bars: usize,
    bar_spacing: f64,
    max_label_width: f64,
    timestamp_at: impl Fn(usize) -> Option<i64>,
    x_at: impl Fn(usize) -> Option<f64>,
    tz_offset_seconds: i64,
    selected: &mut [SelectedTimeTick],
) -> usize {
    if visible.is_empty() || total_bars == 0 || selected.is_empty() {
        return 0;
    }
    let vis_start = visible.start as i64;
    let vis_end_inclusive = visible.end.saturating_sub(1) as i64;
    let mut scratch = TimeTickScratch::default();
    let count = select_time_ticks_with_scratch(
        (vis_start, vis_end_inclusive),
        total_bars,
        (None, timestamp_at(0)),
        (None, timestamp_at(total_bars - 1)),
        bar_spacing,
        max_label_width,
        timestamp_at,
        |index| usize::try_from(index).ok().and_then(&x_at),
        &|_| tz_offset_seconds,
        &mut scratch,
    );
    let len = count.min(selected.len());
    selected[..len].copy_from_slice(&scratch.cached_ticks[..len]);
    len
}

fn has_open_gap_in_marks(
    marks: &[(i64, TimeTickWeight)],
    sent_lo: i64,
    sent_hi: i64,
    min_open_gap: i64,
) -> bool {
    let Some(first) = marks.first() else {
        return sent_hi.saturating_sub(sent_lo) >= min_open_gap;
    };
    if first.0.saturating_sub(sent_lo) >= min_open_gap {
        return true;
    }
    for pair in marks.windows(2) {
        if pair[1].0.saturating_sub(pair[0].0) >= min_open_gap {
            return true;
        }
    }
    marks
        .last()
        .is_some_and(|last| sent_hi.saturating_sub(last.0) >= min_open_gap)
}

#[allow(clippy::too_many_arguments)]
fn merge_candidates_balanced(
    cands: &[(i64, TimeTickWeight)],
    marks: &mut Vec<(i64, TimeTickWeight)>,
    next_marks: &mut Vec<(i64, TimeTickWeight)>,
    gap_scratch: &mut Vec<usize>,
    sent_lo: i64,
    sent_hi: i64,
    max_indexes_per_mark: i64,
    min_open_gap: i64,
) -> bool {
    if cands.is_empty() {
        return has_open_gap_in_marks(marks, sent_lo, sent_hi, min_open_gap);
    }
    next_marks.clear();
    let min_gap = 2_i64.saturating_mul(max_indexes_per_mark);
    let mut has_open_gap = false;

    if marks.is_empty() {
        let lo_target = sent_lo.saturating_add(max_indexes_per_mark);
        let hi_target = sent_hi.saturating_sub(max_indexes_per_mark);
        if lo_target > hi_target {
            return sent_hi.saturating_sub(sent_lo) >= min_open_gap;
        }
        let lo = cands.partition_point(|&(x, _)| x < lo_target);
        let hi = cands.partition_point(|&(x, _)| x <= hi_target);
        let sub = &cands[lo..hi];
        if sub.is_empty() {
            return sent_hi.saturating_sub(sent_lo) >= min_open_gap;
        }
        let mut start = 0usize;
        if max_indexes_per_mark > 1
            && sub.len() > 1
            && sub[1].0.saturating_sub(sub[0].0) < max_indexes_per_mark
        {
            let first_limit = sub[0].0.saturating_add(max_indexes_per_mark);
            for (i, &(x, _)) in sub.iter().enumerate() {
                if x >= first_limit {
                    break;
                }
                if x.rem_euclid(max_indexes_per_mark) == 0 {
                    start = i;
                    break;
                }
            }
        }
        let mut cur_left = sent_lo;
        let mut cursor = start;
        while cursor < sub.len() {
            let cand = sub[cursor];
            if cand.0.saturating_sub(cur_left) >= min_open_gap {
                has_open_gap = true;
            }
            next_marks.push(cand);
            cur_left = cand.0;
            let next_target = cur_left.saturating_add(max_indexes_per_mark);
            cursor += 1;
            let rel = sub[cursor..].partition_point(|&(x, _)| x < next_target);
            cursor += rel;
        }
        if sent_hi.saturating_sub(cur_left) >= min_open_gap {
            has_open_gap = true;
        }
        std::mem::swap(marks, next_marks);
        return has_open_gap;
    }

    // Left sentinel `(sent_lo, marks[0].0)`: pack right-to-left from `marks[0]`
    // so panning the left viewport edge does not shift established phase.
    let first_mark = marks[0].0;
    if first_mark.saturating_sub(sent_lo) >= min_gap {
        let lo_target = sent_lo.saturating_add(max_indexes_per_mark);
        let hi_target = first_mark.saturating_sub(max_indexes_per_mark);
        let lo = cands.partition_point(|&(x, _)| x < lo_target);
        let hi = cands.partition_point(|&(x, _)| x <= hi_target);
        let sub = &cands[lo..hi];
        gap_scratch.clear();
        let mut cur_right = first_mark;
        let mut hi_limit = sub.len();
        while hi_limit > 0 {
            let target = cur_right.saturating_sub(max_indexes_per_mark);
            let pos = sub[..hi_limit].partition_point(|&(x, _)| x <= target);
            if pos == 0 {
                break;
            }
            let picked = pos - 1;
            gap_scratch.push(picked);
            cur_right = sub[picked].0;
            hi_limit = picked;
        }
        gap_scratch.reverse();
        let mut cur_left = sent_lo;
        for &idx in gap_scratch.iter() {
            let cand = sub[idx];
            if cand.0.saturating_sub(cur_left) >= min_open_gap {
                has_open_gap = true;
            }
            next_marks.push(cand);
            cur_left = cand.0;
        }
        if first_mark.saturating_sub(cur_left) >= min_open_gap {
            has_open_gap = true;
        }
    } else if first_mark.saturating_sub(sent_lo) >= min_open_gap {
        has_open_gap = true;
    }
    next_marks.push(marks[0]);

    // Interior gaps `(left_bound, right_bound)`: exact 2-pass balanced placement.
    for pair in marks.windows(2) {
        let left_bound = pair[0].0;
        let right_bound = pair[1].0;
        if right_bound.saturating_sub(left_bound) >= min_gap {
            let lo_target = left_bound.saturating_add(max_indexes_per_mark);
            let hi_target = right_bound.saturating_sub(max_indexes_per_mark);
            let lo = cands.partition_point(|&(x, _)| x < lo_target);
            let hi = cands.partition_point(|&(x, _)| x <= hi_target);
            let sub = &cands[lo..hi];
            if sub.is_empty() {
                if right_bound.saturating_sub(left_bound) >= min_open_gap {
                    has_open_gap = true;
                }
            } else {
                // Pass 1: right-to-left greedy finds maximum feasible count `k`
                // and each pick's rightmost feasible candidate index.
                gap_scratch.clear();
                let mut cur_right = right_bound;
                let mut hi_limit = sub.len();
                while hi_limit > 0 {
                    let target = cur_right.saturating_sub(max_indexes_per_mark);
                    let pos = sub[..hi_limit].partition_point(|&(x, _)| x <= target);
                    if pos == 0 {
                        break;
                    }
                    let picked = pos - 1;
                    gap_scratch.push(picked);
                    cur_right = sub[picked].0;
                    hi_limit = picked;
                }
                gap_scratch.reverse();
                let k = gap_scratch.len();
                if k == 0 {
                    if right_bound.saturating_sub(left_bound) >= min_open_gap {
                        has_open_gap = true;
                    }
                } else {
                    // Pass 2: left-to-right centered snapping within `[cand_lo, max_idx]`.
                    let gap = i128::from(right_bound) - i128::from(left_bound);
                    let denom = (k + 1) as i128;
                    let mut cur_left = left_bound;
                    let mut cand_lo = 0usize;
                    for (j, &max_idx) in gap_scratch.iter().enumerate() {
                        let min_x = cur_left.saturating_add(max_indexes_per_mark);
                        let rel = sub[cand_lo..=max_idx].partition_point(|&(x, _)| x < min_x);
                        cand_lo += rel;
                        if cand_lo > max_idx {
                            break;
                        }
                        let ideal = (i128::from(left_bound)
                            + (gap * (j as i128 + 1) + denom / 2) / denom)
                            as i64;
                        let slice = &sub[cand_lo..=max_idx];
                        let pos = slice.partition_point(|&(x, _)| x < ideal);
                        let chosen_rel = if pos == 0 {
                            0
                        } else if pos >= slice.len() {
                            slice.len() - 1
                        } else {
                            let d_left = i128::from(ideal) - i128::from(slice[pos - 1].0);
                            let d_right = i128::from(slice[pos].0) - i128::from(ideal);
                            if d_left <= d_right { pos - 1 } else { pos }
                        };
                        let chosen = cand_lo + chosen_rel;
                        let cand = sub[chosen];
                        if cand.0.saturating_sub(cur_left) >= min_open_gap {
                            has_open_gap = true;
                        }
                        next_marks.push(cand);
                        cur_left = cand.0;
                        cand_lo = chosen + 1;
                    }
                    if right_bound.saturating_sub(cur_left) >= min_open_gap {
                        has_open_gap = true;
                    }
                }
            }
        } else if right_bound.saturating_sub(left_bound) >= min_open_gap {
            has_open_gap = true;
        }
        next_marks.push(pair[1]);
    }

    // Right sentinel `(last_mark, sent_hi)`: pack left-to-right from `last_mark`.
    let last_mark = marks[marks.len() - 1].0;
    if sent_hi.saturating_sub(last_mark) >= min_gap {
        let lo_target = last_mark.saturating_add(max_indexes_per_mark);
        let hi_target = sent_hi.saturating_sub(max_indexes_per_mark);
        let lo = cands.partition_point(|&(x, _)| x < lo_target);
        let hi = cands.partition_point(|&(x, _)| x <= hi_target);
        let sub = &cands[lo..hi];
        let mut cur_left = last_mark;
        let mut cursor = 0usize;
        while cursor < sub.len() {
            let cand = sub[cursor];
            if cand.0.saturating_sub(cur_left) >= min_open_gap {
                has_open_gap = true;
            }
            next_marks.push(cand);
            cur_left = cand.0;
            let next_target = cur_left.saturating_add(max_indexes_per_mark);
            cursor += 1;
            let rel = sub[cursor..].partition_point(|&(x, _)| x < next_target);
            cursor += rel;
        }
        if sent_hi.saturating_sub(cur_left) >= min_open_gap {
            has_open_gap = true;
        }
    } else if sent_hi.saturating_sub(last_mark) >= min_open_gap {
        has_open_gap = true;
    }

    std::mem::swap(marks, next_marks);
    has_open_gap
}

#[allow(clippy::too_many_arguments)]
fn collect_mixed_gap_candidates(
    g_lo: i64,
    g_hi: i64,
    real_lo: i64,
    real_hi: i64,
    total_bars: usize,
    first_ts: Option<i64>,
    head_step: Option<i64>,
    max_indexes_per_mark: i64,
    chosen_period: Option<i64>,
    timestamp_at: &impl Fn(usize) -> Option<i64>,
    tz_offset_at: &impl Fn(i64) -> i64,
    fallback_cands: &mut Vec<(i64, TimeTickWeight)>,
) {
    let min_open_gap = 3_i64.saturating_mul(max_indexes_per_mark);
    if g_hi.saturating_sub(g_lo) < min_open_gap {
        return;
    }
    let gap_real_lo = g_lo.max(real_lo);
    let gap_real_hi = g_hi.min(real_hi);
    if gap_real_lo >= gap_real_hi {
        return;
    }
    let (local_step, _) = infer_nominal_step_ms_in_range(
        gap_real_lo as usize,
        gap_real_hi as usize,
        total_bars,
        timestamp_at,
    );
    let Some(local_period) = choose_intraday_period(local_step, max_indexes_per_mark) else {
        return;
    };
    if chosen_period.is_some_and(|p| local_period >= p) {
        return;
    }
    let cand_lo = g_lo.saturating_add(max_indexes_per_mark).max(gap_real_lo);
    let cand_hi = g_hi.saturating_sub(max_indexes_per_mark).min(gap_real_hi);
    if cand_lo > cand_hi {
        return;
    }
    let period_u32 = local_period as u32;
    let start_u = cand_lo as usize;
    let end_u = cand_hi as usize;
    let mut previous = if start_u > 0 {
        timestamp_at(start_u - 1)
    } else if let (Some(t0), Some(step)) = (first_ts, head_step) {
        t0.checked_sub(step)
    } else {
        None
    };
    for index in start_u..=end_u {
        let Some(timestamp) = timestamp_at(index) else {
            continue;
        };
        if let Some(prev) = previous
            && timestamp > prev
        {
            let prev_tz = tz_offset_at(prev);
            let cur_tz = tz_offset_at(timestamp);
            let prev_local = i128::from(prev) + i128::from(prev_tz) * 1_000;
            let cur_local = i128::from(timestamp) + i128::from(cur_tz) * 1_000;
            let prev_day = prev_local.div_euclid(MS_PER_DAY);
            let cur_day = cur_local.div_euclid(MS_PER_DAY);
            if cur_day == prev_day {
                let prev_ms = (prev_local - prev_day * MS_PER_DAY) as u32;
                let cur_ms = (cur_local - cur_day * MS_PER_DAY) as u32;
                if prev_ms / period_u32 != cur_ms / period_u32
                    && let Some(weight) =
                        intraday_weight(prev, timestamp, prev_tz, cur_tz, prev_ms, cur_ms)
                {
                    fallback_cands.push((index as i64, weight));
                }
            }
        }
        previous = Some(timestamp);
    }
}

#[allow(clippy::too_many_arguments)]
fn select_time_ticks_with_scratch(
    (vis_start, vis_end_inclusive): (i64, i64),
    total_bars: usize,
    (head_step, first_ts): (Option<i64>, Option<i64>),
    (tail_step, last_ts): (Option<i64>, Option<i64>),
    bar_spacing: f64,
    max_label_width: f64,
    timestamp_at: impl Fn(usize) -> Option<i64>,
    x_at: impl Fn(i64) -> Option<f64>,
    tz_offset_at: &impl Fn(i64) -> i64,
    scratch: &mut TimeTickScratch,
) -> usize {
    let capacity = scratch.cached_ticks.len();
    if vis_start > vis_end_inclusive
        || total_bars == 0
        || capacity == 0
        || !bar_spacing.is_finite()
        || bar_spacing <= 0.0
        || !max_label_width.is_finite()
        || max_label_width <= 0.0
    {
        return 0;
    }

    let max_indexes_per_mark = (max_label_width / bar_spacing).ceil().max(1.0) as i64;
    let index_per_label = (max_label_width / bar_spacing).round() as i64;
    let last_valid = (total_bars - 1) as i64;

    let pad = max_indexes_per_mark.max(index_per_label);
    let two_pad = 2_i64.saturating_mul(pad);
    let mut first_bar = vis_start.saturating_sub(index_per_label);
    let mut last_bar = vis_end_inclusive.saturating_add(index_per_label);
    let mut win_lo = vis_start.saturating_sub(two_pad);
    let mut win_hi = vis_end_inclusive.saturating_add(two_pad);
    let can_extrapolate_left = head_step.is_some() && first_ts.is_some();
    let can_extrapolate_right = tail_step.is_some() && last_ts.is_some();
    if !can_extrapolate_left {
        first_bar = first_bar.max(0);
        win_lo = win_lo.max(0);
    }
    if !can_extrapolate_right {
        last_bar = last_bar.min(last_valid);
        win_hi = win_hi.min(last_valid);
    }
    if win_lo > win_hi {
        return 0;
    }
    let sent_lo = win_lo.saturating_sub(max_indexes_per_mark);
    let sent_hi = win_hi.saturating_add(max_indexes_per_mark);

    for bucket in scratch.calendar_buckets.iter_mut() {
        bucket.clear();
    }
    scratch.intraday_cands.clear();
    scratch.fallback_cands.clear();
    scratch.marks.clear();
    scratch.next_marks.clear();

    let real_lo = win_lo.max(0);
    let real_hi = win_hi.min(last_valid);
    let nominal_step_ms = if real_lo <= real_hi {
        let (median, sample_count) = infer_nominal_step_ms_in_range(
            real_lo as usize,
            real_hi as usize,
            total_bars,
            &timestamp_at,
        );
        if sample_count >= 3 {
            median
        } else {
            finer_step(head_step, tail_step).or(median)
        }
    } else {
        finer_step(head_step, tail_step)
    };
    let chosen_period = choose_intraday_period(nominal_step_ms, max_indexes_per_mark);

    // Segment 1: left extrapolated slots `< 0`.
    if win_lo < 0
        && let (Some(step), Some(anchor)) = (head_step, first_ts)
    {
        populate_extrapolated_candidates(
            win_lo,
            win_hi.min(-1),
            0,
            anchor,
            step,
            max_indexes_per_mark,
            chosen_period,
            tz_offset_at,
            &mut scratch.calendar_buckets,
            &mut scratch.intraday_cands,
        );
    }

    // Segment 2: real bars inside `0..=last_valid`.
    if real_lo <= real_hi {
        let real_lo_u = real_lo as usize;
        let real_hi_u = real_hi as usize;
        let mut previous = if real_lo_u > 0 {
            timestamp_at(real_lo_u - 1)
        } else if let (Some(t0), Some(step)) = (first_ts, head_step) {
            t0.checked_sub(step)
        } else {
            None
        };
        for index in real_lo_u..=real_hi_u {
            let Some(timestamp) = timestamp_at(index) else {
                continue;
            };
            let prev_ts = previous.unwrap_or_else(|| {
                timestamp_at(index + 1)
                    .and_then(|next| next.checked_sub(timestamp))
                    .filter(|&delta| delta > 0)
                    .and_then(|delta| timestamp.checked_sub(delta))
                    .unwrap_or_else(|| timestamp.saturating_sub(1))
            });
            classify_and_push_candidate(
                index as i64,
                prev_ts,
                timestamp,
                chosen_period,
                tz_offset_at,
                &mut scratch.calendar_buckets,
                &mut scratch.intraday_cands,
            );
            previous = Some(timestamp);
        }
    }

    // Segment 3: right extrapolated slots `> last_valid`.
    if win_hi > last_valid
        && let (Some(step), Some(anchor)) = (tail_step, last_ts)
    {
        populate_extrapolated_candidates(
            (last_valid + 1).max(win_lo),
            win_hi,
            last_valid,
            anchor,
            step,
            max_indexes_per_mark,
            chosen_period,
            tz_offset_at,
            &mut scratch.calendar_buckets,
            &mut scratch.intraday_cands,
        );
    }

    // Phase 1: calendar hierarchy (Year -> Month -> Day) with balanced subdivision.
    let min_gap = 2_i64.saturating_mul(max_indexes_per_mark);
    let mut has_open_gap = true;
    for slot in [CALENDAR_SLOT_YEAR, CALENDAR_SLOT_MONTH, CALENDAR_SLOT_DAY] {
        let slice = &scratch.calendar_buckets[slot];
        if slice.is_empty() {
            continue;
        }
        has_open_gap = merge_candidates_balanced(
            slice,
            &mut scratch.marks,
            &mut scratch.next_marks,
            &mut scratch.gap_scratch,
            sent_lo,
            sent_hi,
            max_indexes_per_mark,
            min_gap,
        );
        if !has_open_gap {
            break;
        }
    }

    // Phase 2: single clean intraday period filling remaining gaps.
    let min_open_gap = 3_i64.saturating_mul(max_indexes_per_mark);
    let has_large_open_gap = if has_open_gap && chosen_period.is_some() {
        merge_candidates_balanced(
            &scratch.intraday_cands,
            &mut scratch.marks,
            &mut scratch.next_marks,
            &mut scratch.gap_scratch,
            sent_lo,
            sent_hi,
            max_indexes_per_mark,
            min_open_gap,
        )
    } else if has_open_gap {
        has_open_gap_in_marks(&scratch.marks, sent_lo, sent_hi, min_open_gap)
    } else {
        false
    };

    // Mixed-frequency fallback: only when gaps >= 3 * M remain open.
    if has_large_open_gap && real_lo < real_hi {
        if scratch.marks.is_empty() {
            collect_mixed_gap_candidates(
                sent_lo,
                sent_hi,
                real_lo,
                real_hi,
                total_bars,
                first_ts,
                head_step,
                max_indexes_per_mark,
                chosen_period,
                &timestamp_at,
                tz_offset_at,
                &mut scratch.fallback_cands,
            );
        } else {
            let first_mark = scratch.marks[0].0;
            collect_mixed_gap_candidates(
                sent_lo,
                first_mark,
                real_lo,
                real_hi,
                total_bars,
                first_ts,
                head_step,
                max_indexes_per_mark,
                chosen_period,
                &timestamp_at,
                tz_offset_at,
                &mut scratch.fallback_cands,
            );
            for pair in scratch.marks.windows(2) {
                collect_mixed_gap_candidates(
                    pair[0].0,
                    pair[1].0,
                    real_lo,
                    real_hi,
                    total_bars,
                    first_ts,
                    head_step,
                    max_indexes_per_mark,
                    chosen_period,
                    &timestamp_at,
                    tz_offset_at,
                    &mut scratch.fallback_cands,
                );
            }
            let last_mark = scratch.marks[scratch.marks.len() - 1].0;
            collect_mixed_gap_candidates(
                last_mark,
                sent_hi,
                real_lo,
                real_hi,
                total_bars,
                first_ts,
                head_step,
                max_indexes_per_mark,
                chosen_period,
                &timestamp_at,
                tz_offset_at,
                &mut scratch.fallback_cands,
            );
        }
        if !scratch.fallback_cands.is_empty() {
            let _ = merge_candidates_balanced(
                &scratch.fallback_cands,
                &mut scratch.marks,
                &mut scratch.next_marks,
                &mut scratch.gap_scratch,
                sent_lo,
                sent_hi,
                max_indexes_per_mark,
                min_open_gap,
            );
        }
    }

    let mut len = 0usize;
    for &(index, weight) in scratch.marks.iter() {
        if index < first_bar || index > last_bar {
            continue;
        }
        let timestamp = if index < 0 {
            let (Some(step), Some(anchor)) = (head_step, first_ts) else {
                continue;
            };
            let Some(ts) = extrapolated_timestamp(0, anchor, step, index) else {
                continue;
            };
            ts
        } else if index > last_valid {
            let (Some(step), Some(anchor)) = (tail_step, last_ts) else {
                continue;
            };
            let Some(ts) = extrapolated_timestamp(last_valid, anchor, step, index) else {
                continue;
            };
            ts
        } else {
            let Some(ts) = timestamp_at(index as usize) else {
                continue;
            };
            ts
        };
        let Some(x) = x_at(index) else {
            continue;
        };
        if !x.is_finite() {
            continue;
        }
        if len == capacity {
            break;
        }
        scratch.cached_ticks[len] = (timestamp, weight, x);
        len += 1;
    }
    len
}

fn format_weighted_time_label(
    timestamp: i64,
    weight: TimeTickWeight,
    style: &crate::style::ChartStyle,
) -> String {
    match &style.time_formatter {
        Some(formatter) => formatter(timestamp),
        None => format_time_tick_label(
            timestamp,
            weight,
            style.resolve_time_zone_offset_seconds(timestamp),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SelectedTimeTick, format_weighted_time_label, max_tick_label_width, select_time_ticks,
    };
    use crate::style::{ChartStyle, format_time_label, format_time_tick_label};
    use gpui_klinechart_core::{TimeTickWeight, civil_time_parts};

    fn assert_selected_ticks_do_not_overlap(selected: &[SelectedTimeTick], max_label_width: f64) {
        for pair in selected.windows(2) {
            let (_, _, left_x) = pair[0];
            let (_, _, right_x) = pair[1];
            assert!(
                right_x - left_x >= max_label_width - 1e-9,
                "tick labels overlap: {left_x} vs {right_x} (min spacing {max_label_width})"
            );
        }
    }

    #[test]
    fn weighted_time_ticks_prioritize_major_boundaries_and_avoid_overlap() {
        let start = 1_767_225_600_000_i64 + 14 * 86_400_000; // 2026-01-15 00:00 UTC
        let timestamps: Vec<i64> = (0..480).map(|i| start + i * 3_600_000).collect();
        let bar_spacing = 10.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(3_600_000));
        let mut selected = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let count = select_time_ticks(
            0..timestamps.len(),
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut selected,
        );
        let selected = &selected[..count];
        assert!((10..=128).contains(&count));
        assert_selected_ticks_do_not_overlap(selected, max_label_width);
        assert!(selected.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for &(timestamp, weight, _) in selected {
            let index = timestamps.binary_search(&timestamp).expect("real tick");
            let current = timestamps[index];
            let previous = if index > 0 {
                timestamps[index - 1]
            } else {
                current - 3_600_000
            };
            assert_eq!(TimeTickWeight::between(previous, current, 0), Some(weight));
        }
        assert!(
            selected
                .iter()
                .any(|&(_, weight, _)| weight == TimeTickWeight::Month)
        );
        assert!(
            selected
                .iter()
                .any(|&(_, weight, _)| weight == TimeTickWeight::Day)
        );
        assert!(selected.iter().any(|&(_, weight, _)| {
            matches!(
                weight,
                TimeTickWeight::Hour1
                    | TimeTickWeight::Hour3
                    | TimeTickWeight::Hour6
                    | TimeTickWeight::Hour12
            )
        }));
    }

    #[test]
    fn weighted_time_ticks_stay_pinned_when_panning_one_bar() {
        let start = 1_767_225_600_000_i64 + 14 * 86_400_000; // 2026-01-15 00:00 UTC
        let timestamps: Vec<i64> = (0..480).map(|i| start + i * 3_600_000).collect();
        let bar_spacing = 6.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(3_600_000));
        let mut first = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let mut second = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let first_count = select_time_ticks(
            30..450,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut first,
        );
        let second_count = select_time_ticks(
            31..451,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut second,
        );
        let first = &first[..first_count];
        let second = &second[..second_count];
        assert_selected_ticks_do_not_overlap(first, max_label_width);
        assert_selected_ticks_do_not_overlap(second, max_label_width);
        assert!(
            first
                .iter()
                .any(|&(_, weight, _)| weight >= TimeTickWeight::Day)
        );
        assert!(
            first
                .iter()
                .any(|&(_, weight, _)| weight == TimeTickWeight::Month)
        );
        let lo_ts = timestamps[31];
        let hi_ts = timestamps[449];
        for &(ts, weight, x) in first {
            if weight < TimeTickWeight::Day || !(lo_ts..=hi_ts).contains(&ts) {
                continue;
            }
            let pinned = second
                .iter()
                .find(|&&(other_ts, _, _)| other_ts == ts)
                .unwrap_or_else(|| panic!("major tick {ts} disappeared after panning"));
            assert_eq!(pinned.1, weight);
            assert_eq!(pinned.2, x);
        }
    }

    #[test]
    fn one_minute_bar_ticks_stay_stable_across_day_pan_and_avoid_overlap() {
        let start = 1_767_225_600_000_i64 + 20 * 3_600_000; // 2026-01-01 20:00 UTC
        let timestamps: Vec<i64> = (0..600).map(|i| start + i * 60_000).collect();
        let bar_spacing = 4.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(60_000));
        let mut first = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let mut second = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let first_count = select_time_ticks(
            0..580,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut first,
        );
        let second_count = select_time_ticks(
            1..581,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut second,
        );
        let first = &first[..first_count];
        let second = &second[..second_count];
        assert_selected_ticks_do_not_overlap(first, max_label_width);
        assert_selected_ticks_do_not_overlap(second, max_label_width);
        let day_tick = first
            .iter()
            .find(|&&(_, weight, _)| weight == TimeTickWeight::Day)
            .expect("day boundary tick");
        assert_eq!(day_tick.0, timestamps[240]);
        let pinned = second
            .iter()
            .find(|&&(ts, _, _)| ts == day_tick.0)
            .expect("day tick stays pinned after panning one bar");
        assert_eq!(pinned.1, TimeTickWeight::Day);
        assert_eq!(pinned.2, day_tick.2);
    }

    #[test]
    fn five_minute_bars_starting_at_odd_phase_keep_uniform_spacing() {
        let start = 1_767_225_600_000_i64 + 3_600_000; // 2026-01-01 01:00 UTC
        let timestamps: Vec<i64> = (0..49).map(|i| start + i * 300_000).collect(); // 01:00..=05:00
        let bar_spacing = 40.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(300_000));
        let mut selected = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        // visible starts at 01:45 (index 9) and ends at 04:20 (index 40).
        let count = select_time_ticks(
            9..41,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut selected,
        );
        let selected = &selected[..count];
        assert!(count >= 10);
        assert_selected_ticks_do_not_overlap(selected, max_label_width);
        assert_eq!(
            selected[0].0,
            start + 8 * 300_000,
            "first tick should anchor to 01:40 rather than locking onto 01:45"
        );
        for pair in selected.windows(2) {
            let delta = pair[1].0 - pair[0].0;
            assert_eq!(
                delta, 600_000,
                "expected uniform 10-minute spacing between {} and {}",
                pair[0].0, pair[1].0
            );
        }
    }

    #[test]
    fn panning_one_bar_preserves_minor_tick_phase() {
        let start = 1_767_225_600_000_i64 + 3_600_000; // 2026-01-01 01:00 UTC
        let timestamps: Vec<i64> = (0..49).map(|i| start + i * 300_000).collect(); // 01:00..=05:00
        let bar_spacing = 40.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(300_000));
        let mut first = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let mut second = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let first_count = select_time_ticks(
            9..41,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut first,
        );
        let second_count = select_time_ticks(
            10..42,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut second,
        );
        let overlap_range = timestamps[10]..=timestamps[40];
        let first_overlap: Vec<(i64, TimeTickWeight)> = first[..first_count]
            .iter()
            .filter(|&&(ts, _, _)| overlap_range.contains(&ts))
            .map(|&(ts, weight, _)| (ts, weight))
            .collect();
        let second_overlap: Vec<(i64, TimeTickWeight)> = second[..second_count]
            .iter()
            .filter(|&&(ts, _, _)| overlap_range.contains(&ts))
            .map(|&(ts, weight, _)| (ts, weight))
            .collect();
        assert!(!first_overlap.is_empty());
        assert_eq!(first_overlap, second_overlap);
    }

    #[test]
    fn zoomed_in_high_weight_mark_at_overscan_edge_does_not_blank_axis() {
        let start = 1_767_225_600_000_i64 + 18 * 3_600_000; // 2026-01-01 18:00 UTC
        let timestamps: Vec<i64> = (0..25).map(|i| start + i * 300_000).collect(); // 18:00..=20:00
        let bar_spacing = 160.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(300_000));
        let mut selected = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        // visible covers 18:25..=18:50 (indices 5..11); win_hi reaches 19:00 (index 12, Hour1).
        let count = select_time_ticks(
            5..11,
            timestamps.len(),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            0,
            &mut selected,
        );
        let visible_ts: Vec<i64> = selected[..count]
            .iter()
            .map(|&(ts, _, _)| ts)
            .filter(|ts| (timestamps[5]..=timestamps[10]).contains(ts))
            .collect();
        assert_eq!(visible_ts, timestamps[5..11].to_vec());
    }

    #[test]
    fn weighted_time_labels_respect_style_offset_and_custom_formatter() {
        let mut style = crate::style::ChartStyle::dark();
        style.time_zone_offset_seconds = 8 * 3_600;
        // 2025-12-31 16:00:00.000 UTC is 2026-01-01 00:00:00.000 at UTC+8.
        let timestamp = 1_767_225_600_000_i64 - 8 * 3_600_000;
        assert_eq!(
            format_weighted_time_label(timestamp, TimeTickWeight::Year, &style),
            "2026"
        );
        assert_eq!(
            format_weighted_time_label(timestamp, TimeTickWeight::Month, &style),
            "Jan"
        );
        assert_eq!(
            format_weighted_time_label(timestamp, TimeTickWeight::Day, &style),
            "1"
        );
        assert_eq!(
            format_weighted_time_label(timestamp, TimeTickWeight::Hour1, &style),
            "00:00"
        );
        style.time_formatter = Some(std::sync::Arc::new(|value| format!("custom:{value}")));
        assert_eq!(
            format_weighted_time_label(timestamp, TimeTickWeight::Year, &style),
            format!("custom:{timestamp}")
        );
    }

    #[test]
    fn time_tick_formats_by_granularity_and_offset() {
        let timestamp = 1_767_225_600_000_i64 + 13 * 3_600_000 + 5 * 60_000 + 9_000 + 427; // 2026-01-01 13:05:09.427 UTC
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Year, 0),
            "2026"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Month, 0),
            "Jan"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Day, 0),
            "1"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Hour12, 0),
            "13:05"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Minute1, 0),
            "13:05"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Second, 0),
            "13:05:09"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Millisecond100, 0),
            "13:05:09.427"
        );
        assert_eq!(
            format_time_tick_label(timestamp, TimeTickWeight::Year, -5 * 3_600),
            "2026"
        );
        assert_eq!(
            format_time_tick_label(timestamp + 4 * 3_600_000, TimeTickWeight::Month, -6 * 3_600),
            "Jan"
        );
        assert_eq!(
            format_time_tick_label(
                1_767_225_600_000_i64 + 18 * 3_600_000,
                TimeTickWeight::Day,
                8 * 3_600
            ),
            "2"
        );
        assert_eq!(
            format_time_tick_label(1_764_547_200_000_i64, TimeTickWeight::Hour1, 0),
            "00:00"
        );
        assert_eq!(civil_time_parts(timestamp, 0), (2026, 1, 1, 13, 5, 9, 427));
        let mut style = ChartStyle::dark();
        style.time_formatter = Some(std::sync::Arc::new(|value| format!("F{value}")));
        assert_eq!(
            format_time_label(timestamp, &style),
            format!("F{timestamp}")
        );
    }

    #[test]
    fn subsecond_tick_selection_and_extrapolation_reserve_millis_width() {
        use gpui_klinechart_core::{Bar, ChartModel};

        let start = 1_767_225_600_000_i64 + 10 * 3_600_000;
        let step = 100_i64; // 100 ms ticks
        let bars: Vec<Bar> = (0..100)
            .map(|i| Bar::new(start + i * step, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap())
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        model.time_scale_mut().try_set_bar_spacing(40.0).unwrap();
        model.time_scale_mut().try_set_right_offset(8.0).unwrap();

        let style = ChartStyle::dark();
        let mut scratch = super::TimeTickScratch::default();
        let proj = model.time_projection(0.0, 1_000.0).unwrap();
        let count = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        let ticks = &scratch.cached_ticks[..count];
        assert!(count >= 4);
        let millis_w = max_tick_label_width(style.small_font_size, false, Some(step));
        assert!(millis_w > max_tick_label_width(style.small_font_size, false, Some(1_000)));
        assert!(
            max_tick_label_width(style.small_font_size, false, Some(1_000))
                > max_tick_label_width(style.small_font_size, false, Some(60_000))
        );
        assert_selected_ticks_do_not_overlap(ticks, millis_w);
        assert!(ticks.iter().any(|&(_, w, _)| w < TimeTickWeight::Second));
    }

    #[test]
    #[ignore = "performance smoke test; run in release with --ignored --nocapture"]
    fn time_tick_selection_hot_path_performance() {
        use std::hint::black_box;
        use std::time::Instant;

        let start = 1_767_225_600_000_i64;
        let timestamps: Vec<i64> = (0..100_000).map(|index| start + index * 60_000).collect();
        let bar_spacing = 1.0;
        let max_label_width = max_tick_label_width(11.5, false, Some(60_000));
        let mut selected = [(0i64, TimeTickWeight::Second, 0.0_f64); 128];
        let visible = 10_000..90_000;
        let iterations = 20usize;
        let mut count = 0usize;
        for _ in 0..2 {
            count = select_time_ticks(
                visible.clone(),
                timestamps.len(),
                bar_spacing,
                max_label_width,
                |index| timestamps.get(index).copied(),
                |index| Some(index as f64 * bar_spacing),
                0,
                &mut selected,
            );
        }
        let begin = Instant::now();
        for _ in 0..iterations {
            count += select_time_ticks(
                visible.clone(),
                timestamps.len(),
                bar_spacing,
                max_label_width,
                |index| timestamps.get(index).copied(),
                |index| Some(index as f64 * bar_spacing),
                0,
                &mut selected,
            );
        }
        let elapsed = begin.elapsed();
        let per_frame_ms = elapsed.as_secs_f64() * 1_000.0 / iterations as f64;
        black_box(count);
        eprintln!(
            "time tick selection ({} visible bars): {per_frame_ms:.3} ms/frame",
            visible.len()
        );
        assert!(count > 0);
        assert!(
            per_frame_ms < 25.0,
            "time tick selection regressed to {per_frame_ms:.3} ms/frame"
        );

        let mut scratch = super::TimeTickScratch::default();
        // Warm scratch capacity once.
        let vis_pair = (visible.start as i64, visible.end.saturating_sub(1) as i64);
        let first_ts = timestamps.first().copied();
        let last_ts = timestamps.last().copied();
        let mut scratch_count = super::select_time_ticks_with_scratch(
            vis_pair,
            timestamps.len(),
            (None, first_ts),
            (None, last_ts),
            bar_spacing,
            max_label_width,
            |index| timestamps.get(index).copied(),
            |index| Some(index as f64 * bar_spacing),
            &|_| 0,
            &mut scratch,
        );
        let begin_scratch = Instant::now();
        for _ in 0..iterations {
            scratch_count += super::select_time_ticks_with_scratch(
                vis_pair,
                timestamps.len(),
                (None, first_ts),
                (None, last_ts),
                bar_spacing,
                max_label_width,
                |index| timestamps.get(index).copied(),
                |index| Some(index as f64 * bar_spacing),
                &|_| 0,
                &mut scratch,
            );
        }
        let scratch_ms = begin_scratch.elapsed().as_secs_f64() * 1_000.0 / iterations as f64;
        black_box(scratch_count);
        eprintln!(
            "time tick selection w/ scratch ({} visible bars): {scratch_ms:.3} ms/frame",
            visible.len()
        );
        assert!(scratch_count > 0);
        assert!(
            scratch_ms < 25.0,
            "scratch time tick selection regressed to {scratch_ms:.3} ms/frame"
        );
    }

    #[test]
    fn time_tick_cache_hits_on_unchanged_viewport_and_invalidates_on_pan_tz_or_filter() {
        use gpui_klinechart_core::{Bar, ChartModel};

        let start = 1_767_225_600_000_i64;
        let bars: Vec<Bar> = (0..240)
            .map(|i| Bar::new(start + i * 300_000, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap())
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        let mut style = ChartStyle::dark();
        let mut scratch = super::TimeTickScratch::default();

        let proj = model.time_projection(0.0, 800.0).unwrap();
        let c1 = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        assert!(c1 > 0);
        assert_eq!(scratch.cache_misses, 1);
        assert_eq!(scratch.cache_hits, 0);

        let c2 = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        assert_eq!(c2, c1);
        assert_eq!(scratch.cache_misses, 1);
        assert_eq!(scratch.cache_hits, 1);

        // In-place try_upsert_last (LastUpdate::Updated) must achieve a cache hit!
        let mut updated = bars[bars.len() - 1];
        updated.close = 100.8;
        updated.high = 101.2;
        model.store_mut().try_upsert_last(updated).unwrap();
        let c_upsert = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        assert_eq!(c_upsert, c1);
        assert_eq!(scratch.cache_misses, 1);
        assert_eq!(scratch.cache_hits, 2);

        // Appending a new bar invalidates the cache.
        let appended = Bar::new(
            updated.timestamp + 300_000,
            100.8,
            101.5,
            100.0,
            101.1,
            12.0,
        )
        .unwrap();
        model.store_mut().try_upsert_last(appended).unwrap();
        let proj_appended = model.time_projection(0.0, 800.0).unwrap();
        let _ = super::prepare_time_ticks(&model, Some(&proj_appended), 0.0, &style, &mut scratch);
        assert_eq!(scratch.cache_misses, 2);

        // Panning right_offset invalidates the cache.
        model.time_scale_mut().try_set_right_offset(-20.0).unwrap();
        let proj_pan = model.time_projection(0.0, 800.0).unwrap();
        let _ = super::prepare_time_ticks(&model, Some(&proj_pan), 0.0, &style, &mut scratch);
        assert_eq!(scratch.cache_misses, 3);

        // Changing timezone offset invalidates the cache even with identical projection.
        style.time_zone_offset_seconds = 8 * 3_600;
        let _ = super::prepare_time_ticks(&model, Some(&proj_pan), 0.0, &style, &mut scratch);
        assert_eq!(scratch.cache_misses, 4);

        // Changing view_time_ranges bumps view_revision and invalidates the cache.
        model
            .try_set_view_time_ranges(&[(start, start + 120 * 300_000)])
            .unwrap();
        let proj_filter = model.time_projection(0.0, 800.0).unwrap();
        let _ = super::prepare_time_ticks(&model, Some(&proj_filter), 0.0, &style, &mut scratch);
        assert_eq!(scratch.cache_misses, 5);

        // Resizing plot width invalidates the cache for extrapolated empty regions.
        let proj_wide = model.time_projection(0.0, 1_100.0).unwrap();
        let _ = super::prepare_time_ticks(&model, Some(&proj_wide), 0.0, &style, &mut scratch);
        assert_eq!(scratch.cache_misses, 6);

        // Single-bar dataset must not fabricate extra extrapolated timestamps.
        let mut single_model = ChartModel::default();
        single_model
            .store_mut()
            .try_replace_all(&[bars[0]])
            .unwrap();
        single_model
            .time_scale_mut()
            .try_set_right_offset(20.0)
            .unwrap();
        let single_proj = single_model.time_projection(0.0, 800.0).unwrap();
        let single_count =
            super::prepare_time_ticks(&single_model, Some(&single_proj), 0.0, &style, &mut scratch);
        assert!(single_count <= 1);
        if single_count == 1 {
            assert_eq!(scratch.cached_ticks[0].0, bars[0].timestamp);
        }
    }

    #[test]
    fn days_from_civil_roundtrips_civil_time_parts() {
        let cases = [
            (1970, 1, 1, 0),
            (2000, 2, 29, 0),
            (2024, 2, 29, 8 * 3_600),
            (2026, 1, 1, -5 * 3_600),
            (1969, 12, 31, 0),
            (2100, 3, 1, 0),
        ];
        for (year, month, day, tz) in cases {
            let utc_ts = (super::days_from_civil(year, month, day) * super::MS_PER_DAY
                - tz as i128 * 1_000) as i64;
            let (ry, rm, rd, rh, rmin, rs, rms) = civil_time_parts(utc_ts, tz);
            assert_eq!(
                (ry, rm, rd, rh, rmin, rs, rms),
                (year, month, day, 0, 0, 0, 0)
            );
        }
    }

    #[test]
    fn time_ticks_extrapolate_across_right_and_left_empty_regions() {
        use gpui_klinechart_core::{Bar, ChartModel};

        let start = 1_767_225_600_000_i64 + 3_600_000; // 2026-01-01 01:00 UTC
        let step = 300_000_i64;
        let bars: Vec<Bar> = (0..12)
            .map(|i| Bar::new(start + i * step, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap())
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        let style = ChartStyle::dark();
        let mut scratch = super::TimeTickScratch::default();
        let max_label_width = max_tick_label_width(style.small_font_size, false, Some(step));
        let plot_w = 1_000.0;
        model.time_scale_mut().try_set_bar_spacing(40.0).unwrap();

        // Right blank space only.
        model.time_scale_mut().try_set_right_offset(16.0).unwrap();
        let proj = model.time_projection(0.0, plot_w).unwrap();
        let count = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        let ticks = &scratch.cached_ticks[..count];
        let last_real_x = proj.bar_center_x(bars.len() - 1).unwrap();
        assert_selected_ticks_do_not_overlap(ticks, max_label_width);
        assert!(ticks.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(
            ticks.iter().any(|&(_, _, x)| x > last_real_x + 40.0),
            "expected extrapolated ticks in right whitespace beyond {last_real_x}"
        );
        for pair in ticks.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, 600_000);
        }

        // Left blank space only.
        model.time_scale_mut().try_set_right_offset(-1.0).unwrap();
        let proj_left = model.time_projection(0.0, plot_w).unwrap();
        let count_left =
            super::prepare_time_ticks(&model, Some(&proj_left), 0.0, &style, &mut scratch);
        let ticks_left = &scratch.cached_ticks[..count_left];
        let first_real_x = proj_left.bar_center_x(0).unwrap();
        assert_selected_ticks_do_not_overlap(ticks_left, max_label_width);
        assert!(ticks_left.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(
            ticks_left.iter().any(|&(_, _, x)| x < first_real_x - 40.0),
            "expected extrapolated ticks in left whitespace before {first_real_x}"
        );

        // Both sides blank simultaneously (very few bars centered on a wide plot).
        let short_bars: Vec<Bar> = bars[4..8].to_vec();
        model.store_mut().try_replace_all(&short_bars).unwrap();
        model.time_scale_mut().try_set_right_offset(10.0).unwrap();
        let proj_both = model.time_projection(0.0, plot_w).unwrap();
        let count_both =
            super::prepare_time_ticks(&model, Some(&proj_both), 0.0, &style, &mut scratch);
        let ticks_both = &scratch.cached_ticks[..count_both];
        let first_x = proj_both.bar_center_x(0).unwrap();
        let last_x = proj_both.bar_center_x(short_bars.len() - 1).unwrap();
        assert_selected_ticks_do_not_overlap(ticks_both, max_label_width);
        assert!(ticks_both.iter().any(|&(_, _, x)| x < first_x - 40.0));
        assert!(ticks_both.iter().any(|&(_, _, x)| x > last_x + 40.0));
    }

    #[test]
    fn time_ticks_extrapolation_ignores_edge_session_gap() {
        use gpui_klinechart_core::{Bar, ChartModel};

        let start = 1_767_225_600_000_i64 + 9 * 3_600_000; // 2026-01-01 09:00 UTC
        let step = 600_000_i64; // 10m
        let mut bars: Vec<Bar> = (0..10)
            .map(|i| Bar::new(start + i * step, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap())
            .collect();
        // Overnight 10.5h gap immediately before the last bar.
        let last_ts = bars.last().unwrap().timestamp + 37_800_000;
        bars.push(Bar::new(last_ts, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap());

        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        model.time_scale_mut().try_set_bar_spacing(40.0).unwrap();
        model.time_scale_mut().try_set_right_offset(12.0).unwrap();
        let proj = model.time_projection(0.0, 1_000.0).unwrap();
        let style = ChartStyle::dark();
        let mut scratch = super::TimeTickScratch::default();
        let count = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut scratch);
        let right_ticks: Vec<i64> = scratch.cached_ticks[..count]
            .iter()
            .filter(|&&(ts, _, _)| ts > last_ts)
            .map(|&(ts, _, _)| ts)
            .collect();
        assert!(
            right_ticks.len() >= 3,
            "expected multiple right extrapolated ticks, got {right_ticks:?}"
        );
        // At 40px/bar and 10m bars, `max_indexes_per_mark = 2`, so Minute30 boundaries
        // (1_800_000ms = 3 bars apart < 2 * 2) fill uniformly with zero open gaps.
        for pair in right_ticks.windows(2) {
            assert_eq!(
                pair[1] - pair[0],
                1_800_000,
                "right ticks must extrapolate by 10m bar step (30m weight boundaries), not overnight gap"
            );
        }
    }

    #[test]
    fn fast_extrapolated_boundary_scan_matches_direct_scan_at_extreme_zoom() {
        let start = 1_767_225_600_000_i64;
        // (step_ms, bar_spacing, seg_len, tz_offset) exercising ms, divisor, Month, and Year paths.
        let cases = [
            (100_i64, 1.0_f64, 6_000_i64, 0_i64),
            (60_000_i64, 1.0_f64, 6_000_i64, 0_i64),
            (3_600_000_i64, 0.5_f64, 6_000_i64, 8 * 3_600),
            (86_400_000_i64, 1.0_f64, 6_000_i64, 0_i64),
            (7 * 86_400_000_i64, 0.8_f64, 6_000_i64, -5 * 3_600),
        ];
        for (step, bar_spacing, seg_len, tz) in cases {
            let max_label_width = max_tick_label_width(11.5, false, Some(step));
            let max_indexes_per_mark = (max_label_width / bar_spacing).ceil().max(1.0) as i64;
            let chosen_period = super::choose_intraday_period(Some(step), max_indexes_per_mark);
            let mut fast_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut fast_intraday: Vec<(i64, TimeTickWeight)> = Vec::new();
            let mut direct_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut direct_intraday: Vec<(i64, TimeTickWeight)> = Vec::new();
            super::populate_extrapolated_candidates(
                1,
                seg_len,
                0,
                start,
                step,
                max_indexes_per_mark,
                chosen_period,
                &|_| tz,
                &mut fast_cal,
                &mut fast_intraday,
            );
            for index in 1..=seg_len {
                super::push_extrapolated_candidate(
                    index,
                    0,
                    start,
                    step,
                    chosen_period,
                    &|_| tz,
                    &mut direct_cal,
                    &mut direct_intraday,
                );
            }
            let min_tick_ms = (max_indexes_per_mark as i128) * (step as i128);
            let check_from_slot = if min_tick_ms >= 366 * super::MS_PER_DAY {
                super::CALENDAR_SLOT_YEAR
            } else if min_tick_ms >= 31 * super::MS_PER_DAY {
                super::CALENDAR_SLOT_MONTH
            } else {
                super::CALENDAR_SLOT_DAY
            };
            for slot in check_from_slot..super::CALENDAR_SLOT_COUNT {
                assert_eq!(
                    fast_cal[slot], direct_cal[slot],
                    "calendar mismatch for step={step}, bar_spacing={bar_spacing}, tz={tz}, slot={slot}"
                );
            }
            if min_tick_ms < 31 * super::MS_PER_DAY {
                assert_eq!(
                    fast_intraday, direct_intraday,
                    "intraday mismatch for step={step}, bar_spacing={bar_spacing}, tz={tz}"
                );
            }
        }
    }

    #[test]
    fn finer_step_selects_narrower_edge_for_mixed_frequency_width() {
        assert_eq!(super::finer_step(Some(500), Some(60_000)), Some(500));
        assert_eq!(super::finer_step(Some(60_000), Some(200)), Some(200));
        assert_eq!(super::finer_step(Some(1_000), None), Some(1_000));
        assert_eq!(super::finer_step(None, Some(5_000)), Some(5_000));
        assert_eq!(super::finer_step(None, None), None);

        let millis_w =
            max_tick_label_width(11.5, false, super::finer_step(Some(500), Some(60_000)));
        let minute_w = max_tick_label_width(11.5, false, Some(60_000));
        assert!(millis_w > minute_w);
    }

    #[test]
    fn sub_second_ticks_respect_nonzero_timezone_offset() {
        // 2026-01-01 00:00:00.000 UTC -> 08:00:00.000 in UTC+8.
        let base_utc = 1_767_225_600_000_i64;
        let tz_offset = 8 * 3_600_i64;
        let timestamps: Vec<i64> = (0..120).map(|i| base_utc + i * 100).collect();
        let max_label_width = max_tick_label_width(11.5, false, Some(100));
        let mut out = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
        let count = select_time_ticks(
            0..timestamps.len(),
            timestamps.len(),
            30.0,
            max_label_width,
            |i| timestamps.get(i).copied(),
            |i| Some(i as f64 * 30.0),
            tz_offset,
            &mut out,
        );
        let selected = &out[..count];
        assert!(!selected.is_empty());
        assert!(selected.iter().any(|&(ts, weight, _)| {
            let label = crate::style::format_time_tick_label(ts, weight, tz_offset);
            label.starts_with("08:00:") && label.contains('.')
        }));
    }

    #[test]
    fn subsecond_500ms_and_intraday_zooms_produce_uniform_intervals() {
        // 2025-11-30 16:00:00.000 UTC
        let start = 1_764_518_400_000_i64;
        let max_label_width = max_tick_label_width(11.5, false, Some(500));

        // Screenshot 1 repro: 500ms bars at M = 4 must select exact 2_000ms spacing.
        let bars_500ms: Vec<i64> = (0..400).map(|i| start + i * 500).collect();
        let spacing_m4 = max_label_width / 3.5; // ceil = 4
        let mut out = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
        let c4 = select_time_ticks(
            40..120,
            bars_500ms.len(),
            spacing_m4,
            max_label_width,
            |i| bars_500ms.get(i).copied(),
            |i| Some(i as f64 * spacing_m4),
            0,
            &mut out,
        );
        let ticks_m4 = &out[..c4];
        assert!(ticks_m4.len() >= 10);
        assert_selected_ticks_do_not_overlap(ticks_m4, max_label_width);
        for pair in ticks_m4.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, 2_000);
        }

        // Screenshot 2 repro: 500ms bars at M = 12 must select exact 10_000ms spacing.
        let spacing_m12 = max_label_width / 11.5; // ceil = 12
        let c12 = select_time_ticks(
            60..280,
            bars_500ms.len(),
            spacing_m12,
            max_label_width,
            |i| bars_500ms.get(i).copied(),
            |i| Some(i as f64 * spacing_m12),
            0,
            &mut out,
        );
        let ticks_m12 = &out[..c12];
        assert!(ticks_m12.len() >= 8);
        assert_selected_ticks_do_not_overlap(ticks_m12, max_label_width);
        for pair in ticks_m12.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, 10_000);
        }

        // Sweep across sub-second, second, minute, and hour bar steps and zoom factors.
        let sweep_cases: &[(i64, &[i64])] = &[
            (100, &[2, 3, 4, 5, 7, 10, 12, 20]),
            (500, &[2, 3, 4, 5, 6, 10, 12, 20, 30]),
            (1_000, &[2, 3, 4, 5, 6, 10, 12, 15, 20, 30]),
            (60_000, &[2, 3, 4, 5, 6, 10, 12, 15, 20, 30]),
            (3_600_000, &[2, 3, 4, 6, 8, 12]),
        ];
        for &(step, ms) in sweep_cases {
            let count_bars = (360usize).max((86_400_000_i64 / step).min(4_000) as usize);
            let ts: Vec<i64> = (0..count_bars).map(|i| start + i as i64 * step).collect();
            let w = max_tick_label_width(11.5, false, Some(step));
            for &m in ms {
                let spacing = w / (m as f64 - 0.1);
                assert_eq!((w / spacing).ceil() as i64, m);
                let vis_len = (20 * m as usize).min(ts.len().saturating_sub(20)).max(20);
                let vis_start = 10;
                let vis_end = (vis_start + vis_len).min(ts.len() - 10);
                if vis_end <= vis_start {
                    continue;
                }
                let mut first = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
                let mut second = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
                let n1 = select_time_ticks(
                    vis_start..vis_end,
                    ts.len(),
                    spacing,
                    w,
                    |i| ts.get(i).copied(),
                    |i| Some(i as f64 * spacing),
                    0,
                    &mut first,
                );
                let n2 = select_time_ticks(
                    (vis_start + 1)..(vis_end + 1),
                    ts.len(),
                    spacing,
                    w,
                    |i| ts.get(i).copied(),
                    |i| Some(i as f64 * spacing),
                    0,
                    &mut second,
                );
                let s1 = &first[..n1];
                let s2 = &second[..n2];
                assert_selected_ticks_do_not_overlap(s1, w);
                assert_selected_ticks_do_not_overlap(s2, w);

                // For uniform intraday spans (no calendar day crossings in selection),
                // every adjacent tick delta must be identical.
                let has_day_cross = s1.iter().any(|&(_, wt, _)| wt >= TimeTickWeight::Day);
                if !has_day_cross && s1.len() >= 2 {
                    let expected = super::choose_intraday_period(Some(step), m).unwrap();
                    let min_d = s1.windows(2).map(|p| p[1].0 - p[0].0).min().unwrap();
                    let max_d = s1.windows(2).map(|p| p[1].0 - p[0].0).max().unwrap();
                    assert_eq!(
                        (min_d, max_d),
                        (expected, expected),
                        "uneven spacing for step={step}, M={m}: ticks={s1:?}"
                    );
                }

                // 1-bar pan must preserve tick phase across the interior overlap.
                if vis_end - vis_start > 4 * m as usize {
                    let margin = 2 * m as usize * step as usize;
                    let lo_ts = ts[vis_start + 1] + margin as i64;
                    let hi_ts = ts[vis_end - 1] - margin as i64;
                    if lo_ts < hi_ts {
                        let o1: Vec<(i64, TimeTickWeight)> = s1
                            .iter()
                            .filter(|&&(t, _, _)| (lo_ts..=hi_ts).contains(&t))
                            .map(|&(t, wt, _)| (t, wt))
                            .collect();
                        let o2: Vec<(i64, TimeTickWeight)> = s2
                            .iter()
                            .filter(|&&(t, _, _)| (lo_ts..=hi_ts).contains(&t))
                            .map(|&(t, wt, _)| (t, wt))
                            .collect();
                        if !o1.is_empty() && !o2.is_empty() {
                            assert_eq!(o1, o2, "pan phase shifted for step={step}, M={m}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn calendar_subdivision_balances_months_and_trading_days_without_left_packing() {
        // Year -> Month with daily calendar bars across 2025..=2027 at M = 150 (~5 months):
        // must choose Jul (roughly 6m/6m) instead of left-packing Jun (5m/7m).
        let y2025 = (super::days_from_civil(2025, 1, 1) * super::MS_PER_DAY) as i64;
        let daily: Vec<i64> = (0..1095).map(|d| y2025 + d * 86_400_000).collect();
        let w = max_tick_label_width(11.5, false, Some(86_400_000));
        let spacing_5m = w / 149.5; // M = 150
        let mut out = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
        let count_y = select_time_ticks(
            0..daily.len(),
            daily.len(),
            spacing_5m,
            w,
            |i| daily.get(i).copied(),
            |i| Some(i as f64 * spacing_5m),
            0,
            &mut out,
        );
        let year_month_ticks: Vec<(i64, u32, TimeTickWeight)> = out[..count_y]
            .iter()
            .map(|&(ts, wt, _)| {
                let (y, m, ..) = civil_time_parts(ts, 0);
                (y, m, wt)
            })
            .collect();
        assert!(
            year_month_ticks.contains(&(2026, 7, TimeTickWeight::Month)),
            "expected balanced Jul tick between 2026 and 2027, got {year_month_ticks:?}"
        );
        assert!(
            !year_month_ticks.contains(&(2026, 6, TimeTickWeight::Month)),
            "must not left-pack Jun between 2026 and 2027, got {year_month_ticks:?}"
        );

        // Month -> Day with 21 trading days per month across 3 months (63 bars).
        let mut trading_days = Vec::with_capacity(63);
        for (year, month) in [(2026, 1), (2026, 2), (2026, 3)] {
            let month_start = (super::days_from_civil(year, month, 1) * super::MS_PER_DAY) as i64;
            for d in 0..21_i64 {
                trading_days.push(month_start + d * 86_400_000);
            }
        }
        // At M = 6 on a 21-bar month interior, balanced placement picks indices 21+7=28 and 21+14=35 (gaps 7, 7, 7).
        let spacing_m6 = w / 5.5;
        let c6 = select_time_ticks(
            0..trading_days.len(),
            trading_days.len(),
            spacing_m6,
            w,
            |i| trading_days.get(i).copied(),
            |i| Some(i as f64 * spacing_m6),
            0,
            &mut out,
        );
        let feb_m6: Vec<usize> = out[..c6]
            .iter()
            .map(|&(ts, _, _)| trading_days.binary_search(&ts).unwrap())
            .filter(|&idx| (21..=42).contains(&idx))
            .collect();
        assert_eq!(feb_m6, vec![21, 28, 35, 42]);

        // At M = 8 on a 21-bar month interior, balanced placement picks 10/11 split (index 31 or 32), not left-packed 29.
        let spacing_m8 = w / 7.5;
        let c8 = select_time_ticks(
            0..trading_days.len(),
            trading_days.len(),
            spacing_m8,
            w,
            |i| trading_days.get(i).copied(),
            |i| Some(i as f64 * spacing_m8),
            0,
            &mut out,
        );
        let feb_m8: Vec<usize> = out[..c8]
            .iter()
            .map(|&(ts, _, _)| trading_days.binary_search(&ts).unwrap())
            .filter(|&idx| (21..=42).contains(&idx))
            .collect();
        assert_eq!(feb_m8.len(), 3);
        let g1 = feb_m8[1] - feb_m8[0];
        let g2 = feb_m8[2] - feb_m8[1];
        assert!(
            g1.abs_diff(g2) <= 1,
            "expected balanced ~10/11 split in 21-day month at M=8, got {feb_m8:?}"
        );
    }

    #[test]
    fn mixed_frequency_bars_fill_dense_segment_without_blank_axis() {
        let start = 1_767_225_600_000_i64 + 9 * 3_600_000; // 2026-01-01 09:00 UTC
        let mut ts = Vec::with_capacity(360);
        for i in 0..120_i64 {
            ts.push(start + i * 1_000);
        }
        let minute_start = start + 120_000;
        for i in 0..240_i64 {
            ts.push(minute_start + i * 60_000);
        }
        let w = max_tick_label_width(11.5, false, Some(1_000));
        let spacing = w / 19.5; // M = 20
        let mut out = [(0i64, TimeTickWeight::Second, 0.0_f64); super::MAX_TIME_TICKS];
        let count = select_time_ticks(
            0..ts.len(),
            ts.len(),
            spacing,
            w,
            |i| ts.get(i).copied(),
            |i| Some(i as f64 * spacing),
            0,
            &mut out,
        );
        let ticks = &out[..count];
        assert_selected_ticks_do_not_overlap(ticks, w);
        assert!(
            ticks.iter().any(|&(t, _, _)| t < minute_start),
            "expected fallback ticks inside the 1s segment, got {ticks:?}"
        );
        assert!(
            ticks.iter().any(|&(t, _, _)| t >= minute_start),
            "expected ticks inside the 1m segment, got {ticks:?}"
        );
    }

    #[test]
    fn dst_resolver_handles_us_eastern_spring_forward_fall_back_and_cache_invalidation() {
        use std::sync::Arc;

        use gpui_klinechart_core::{Bar, ChartModel};

        // 2026-03-08 07:00:00 UTC: US Eastern springs forward EST (-5h) -> EDT (-4h).
        let spring_utc =
            (super::days_from_civil(2026, 3, 8) * super::MS_PER_DAY) as i64 + 7 * 3_600_000;
        // 2026-11-01 06:00:00 UTC: US Eastern falls back EDT (-4h) -> EST (-5h).
        let fall_utc =
            (super::days_from_civil(2026, 11, 1) * super::MS_PER_DAY) as i64 + 6 * 3_600_000;
        let us_eastern: crate::style::TimeZoneOffsetResolver = Arc::new(move |ts| {
            if ts >= spring_utc && ts < fall_utc {
                -4 * 3_600
            } else {
                -5 * 3_600
            }
        });
        let tz_at = |ts: i64| us_eastern(ts);

        // Spring-forward: 48 hourly bars starting 2026-03-07 12:00 UTC.
        let sp_start = spring_utc - 19 * 3_600_000;
        let sp_ts: Vec<i64> = (0..48).map(|i| sp_start + i * 3_600_000).collect();
        let w = max_tick_label_width(11.5, false, Some(3_600_000));
        let mut scratch = super::TimeTickScratch::default();
        let spacing = 120.0; // M = 1 so every hourly bar is eligible.
        let count = super::select_time_ticks_with_scratch(
            (0, (sp_ts.len() - 1) as i64),
            sp_ts.len(),
            (None, Some(sp_ts[0])),
            (None, Some(*sp_ts.last().unwrap())),
            spacing,
            w,
            |i| sp_ts.get(i).copied(),
            |i| Some(i as f64 * spacing),
            &tz_at,
            &mut scratch,
        );
        let sp_ticks: Vec<(i64, TimeTickWeight, String)> = scratch.cached_ticks[..count]
            .iter()
            .map(|&(ts, wt, _)| (ts, wt, format_time_tick_label(ts, wt, tz_at(ts))))
            .collect();
        // Midnight EST on Mar 8 = 05:00 UTC; midnight EDT on Mar 9 = 04:00 UTC (23h apart!).
        let mar8_midnight = spring_utc - 2 * 3_600_000;
        let mar9_midnight = mar8_midnight + 23 * 3_600_000;
        assert!(
            sp_ticks
                .iter()
                .any(|(ts, wt, _)| *ts == mar8_midnight && *wt == TimeTickWeight::Day)
        );
        assert!(
            sp_ticks
                .iter()
                .any(|(ts, wt, _)| *ts == mar9_midnight && *wt == TimeTickWeight::Day)
        );
        // 06:00 UTC = 01:00 EST; 07:00 UTC = 03:00 EDT (02:00 never appears).
        let sp_06 = sp_ticks
            .iter()
            .find(|(ts, _, _)| *ts == spring_utc - 3_600_000)
            .unwrap();
        let sp_07 = sp_ticks
            .iter()
            .find(|(ts, _, _)| *ts == spring_utc)
            .unwrap();
        assert_eq!(sp_06.2, "01:00");
        assert_eq!(sp_07.2, "03:00");

        // Fall-back: 48 hourly bars starting 2026-10-31 12:00 UTC.
        let fb_start = fall_utc - 18 * 3_600_000;
        let fb_ts: Vec<i64> = (0..48).map(|i| fb_start + i * 3_600_000).collect();
        let fb_count = super::select_time_ticks_with_scratch(
            (0, (fb_ts.len() - 1) as i64),
            fb_ts.len(),
            (None, Some(fb_ts[0])),
            (None, Some(*fb_ts.last().unwrap())),
            spacing,
            w,
            |i| fb_ts.get(i).copied(),
            |i| Some(i as f64 * spacing),
            &tz_at,
            &mut scratch,
        );
        let fb_ticks: Vec<(i64, TimeTickWeight, String)> = scratch.cached_ticks[..fb_count]
            .iter()
            .map(|&(ts, wt, _)| (ts, wt, format_time_tick_label(ts, wt, tz_at(ts))))
            .collect();
        // Midnight EDT on Nov 1 = 04:00 UTC (Month boundary Oct 31 -> Nov 1);
        // midnight EST on Nov 2 = 05:00 UTC (Day boundary, 25h later!).
        let nov1_midnight = fall_utc - 2 * 3_600_000;
        let nov2_midnight = nov1_midnight + 25 * 3_600_000;
        assert!(
            fb_ticks
                .iter()
                .any(|(ts, wt, _)| *ts == nov1_midnight && *wt == TimeTickWeight::Month)
        );
        assert!(
            fb_ticks
                .iter()
                .any(|(ts, wt, _)| *ts == nov2_midnight && *wt == TimeTickWeight::Day)
        );
        assert_eq!(
            format_time_tick_label(
                fall_utc - 3_600_000,
                TimeTickWeight::Hour1,
                tz_at(fall_utc - 3_600_000)
            ),
            "01:00"
        );
        assert_eq!(
            format_time_tick_label(fall_utc, TimeTickWeight::Hour1, tz_at(fall_utc)),
            "01:00"
        );
        assert_eq!(
            format_time_tick_label(
                fall_utc + 3_600_000,
                TimeTickWeight::Hour1,
                tz_at(fall_utc + 3_600_000)
            ),
            "02:00"
        );
        assert!(fb_ticks.windows(2).all(|p| p[0].0 < p[1].0));

        // Fast extrapolated boundary scan (> MAX_DIRECT_EXTRAPOLATED_SCAN) crossing spring-forward
        // and fall-back must terminate cleanly and match direct scan on calendar boundaries.
        for start in [spring_utc - 24 * 3_600_000, fall_utc - 24 * 3_600_000] {
            let step = 3_600_000_i64;
            let seg_len = 6_000_i64;
            let max_w = max_tick_label_width(11.5, false, Some(step));
            let m = (max_w / 1.0).ceil().max(1.0) as i64;
            let period = super::choose_intraday_period(Some(step), m);
            let mut fast_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut fast_intra = Vec::new();
            let mut direct_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut direct_intra = Vec::new();
            super::populate_extrapolated_candidates(
                1,
                seg_len,
                0,
                start,
                step,
                m,
                period,
                &tz_at,
                &mut fast_cal,
                &mut fast_intra,
            );
            for idx in 1..=seg_len {
                super::push_extrapolated_candidate(
                    idx,
                    0,
                    start,
                    step,
                    period,
                    &tz_at,
                    &mut direct_cal,
                    &mut direct_intra,
                );
            }
            assert_eq!(fast_cal, direct_cal);
            assert!(fast_intra.windows(2).all(|p| p[0].0 < p[1].0));
        }

        // Cache invalidation when swapping time_zone_offset_resolver uses Weak identity
        // (ABA-safe even without bumping style_revision).
        let bars: Vec<Bar> = sp_ts
            .iter()
            .map(|&ts| Bar::new(ts, 100.0, 101.0, 99.0, 100.5, 10.0).unwrap())
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        let proj = model.time_projection(0.0, 800.0).unwrap();
        let mut style = ChartStyle::dark();
        let mut cache_scratch = super::TimeTickScratch::default();

        style.time_zone_offset_resolver = Some(us_eastern.clone());
        let _ = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut cache_scratch);
        assert_eq!(cache_scratch.cache_misses, 1);
        assert_eq!(cache_scratch.cache_hits, 0);

        let _ = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut cache_scratch);
        assert_eq!(cache_scratch.cache_misses, 1);
        assert_eq!(cache_scratch.cache_hits, 1);

        let utc_resolver: crate::style::TimeZoneOffsetResolver = Arc::new(|_| 0);
        style.time_zone_offset_resolver = Some(utc_resolver);
        let _ = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut cache_scratch);
        assert_eq!(cache_scratch.cache_misses, 2);

        style.time_zone_offset_resolver = None;
        let _ = super::prepare_time_ticks(&model, Some(&proj), 0.0, &style, &mut cache_scratch);
        assert_eq!(cache_scratch.cache_misses, 3);
        assert!(cache_scratch.tz_resolver_weak.is_none());
    }

    #[test]
    fn midnight_dst_fast_extrapolation_matches_direct_scan() {
        // America/Havana midnight spring-forward: 2026-03-08 05:00 UTC jumps -05:00 -> -04:00
        // (23:59:59.999 -05:00 -> 01:00:00.000 -04:00; 00:00 never occurs locally).
        let havana_spring =
            (super::days_from_civil(2026, 3, 8) * super::MS_PER_DAY) as i64 + 5 * 3_600_000;
        let havana_tz = move |ts: i64| {
            if ts >= havana_spring {
                -4 * 3_600
            } else {
                -5 * 3_600
            }
        };
        // Repeated midnight fall-back (e.g. Brazil): before 2026-02-15 03:00 UTC offset is -02:00
        // (02:00 UTC = 00:00 -02:00); at/after 03:00 UTC offset is -03:00 (03:00 UTC = 00:00 -03:00).
        let brazil_fall =
            (super::days_from_civil(2026, 2, 15) * super::MS_PER_DAY) as i64 + 3 * 3_600_000;
        let brazil_tz = move |ts: i64| {
            if ts >= brazil_fall {
                -3 * 3_600
            } else {
                -2 * 3_600
            }
        };

        // Direct boundary helper checks.
        let mar8_local = super::days_from_civil(2026, 3, 8) * super::MS_PER_DAY;
        assert_eq!(
            super::resolve_local_boundary_utc(mar8_local, -5 * 3_600, &havana_tz),
            havana_spring as i128
        );
        assert_eq!(
            super::resolve_local_boundary_utc(mar8_local, -4 * 3_600, &havana_tz),
            havana_spring as i128
        );
        let feb15_local = super::days_from_civil(2026, 2, 15) * super::MS_PER_DAY;
        let feb15_first = feb15_local + 2 * 3_600_000;
        assert_eq!(
            super::resolve_local_boundary_utc(feb15_local, -2 * 3_600, &brazil_tz),
            feb15_first
        );
        assert_eq!(
            super::resolve_local_boundary_utc(feb15_local, -3 * 3_600, &brazil_tz),
            feb15_first
        );

        type TzFn<'a> = &'a dyn Fn(i64) -> i64;
        // Fast vs direct scan parity for intraday (d < MS_PER_DAY), Day, Month, and Year paths.
        let cases: &[(i64, i64, f64, i64, TzFn<'_>)] = &[
            (
                havana_spring - 48 * 3_600_000,
                3_600_000,
                1.0,
                6_000,
                &havana_tz,
            ),
            (
                havana_spring - 48 * 3_600_000,
                3_600_000,
                10.0,
                6_000,
                &havana_tz,
            ),
            (
                brazil_fall - 48 * 3_600_000,
                3_600_000,
                1.0,
                6_000,
                &brazil_tz,
            ),
            (
                brazil_fall - 48 * 3_600_000,
                3_600_000,
                10.0,
                6_000,
                &brazil_tz,
            ),
            (
                havana_spring - 30 * 86_400_000,
                86_400_000,
                0.8,
                6_000,
                &havana_tz,
            ),
            (
                brazil_fall - 30 * 86_400_000,
                7 * 86_400_000,
                0.8,
                6_000,
                &brazil_tz,
            ),
        ];
        for &(start, step, spacing, seg_len, tz_fn) in cases {
            let max_w = max_tick_label_width(11.5, false, Some(step));
            let m = (max_w / spacing).ceil().max(1.0) as i64;
            let period = super::choose_intraday_period(Some(step), m);
            let mut fast_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut fast_intra = Vec::new();
            let mut direct_cal: [Vec<(i64, TimeTickWeight)>; super::CALENDAR_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut direct_intra = Vec::new();
            super::populate_extrapolated_candidates(
                1,
                seg_len,
                0,
                start,
                step,
                m,
                period,
                &|ts| tz_fn(ts),
                &mut fast_cal,
                &mut fast_intra,
            );
            for idx in 1..=seg_len {
                super::push_extrapolated_candidate(
                    idx,
                    0,
                    start,
                    step,
                    period,
                    &|ts| tz_fn(ts),
                    &mut direct_cal,
                    &mut direct_intra,
                );
            }
            let min_tick_ms = (m as i128) * (step as i128);
            let check_from = if min_tick_ms >= 366 * super::MS_PER_DAY {
                super::CALENDAR_SLOT_YEAR
            } else if min_tick_ms >= 31 * super::MS_PER_DAY {
                super::CALENDAR_SLOT_MONTH
            } else {
                super::CALENDAR_SLOT_DAY
            };
            for slot in check_from..super::CALENDAR_SLOT_COUNT {
                assert_eq!(
                    fast_cal[slot], direct_cal[slot],
                    "calendar mismatch for start={start}, step={step}, spacing={spacing}, slot={slot}"
                );
            }
            if min_tick_ms < 31 * super::MS_PER_DAY {
                assert_eq!(
                    fast_intra, direct_intra,
                    "intraday mismatch for start={start}, step={step}, spacing={spacing}"
                );
            }
        }
    }
}
