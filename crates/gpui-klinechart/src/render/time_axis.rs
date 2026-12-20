//! Weighted time-axis tick selection and built-in time label formatting.

#[cfg(test)]
use std::ops::Range;

use gpui_kit::{App, Bounds, ContentMask, FontWeight, TextAlign, Window, fill, point, px, size};
use gpui_klinechart_core::{ChartModel, TimeProjection, TimeTickWeight, civil_time_parts};

use crate::layout::infer_view_edge_steps;
use crate::style::{ChartStyle, format_time_tick_label};

use super::context::RenderContext;
use super::draw::paint_text_aligned;

const MAX_TIME_TICKS: usize = 128;
const WEIGHT_SLOT_COUNT: usize = 18;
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
}

/// Reusable time-tick selection scratch buffers and viewport-keyed cache owned
/// by [`super::cache::RenderCache`].
#[derive(Debug)]
pub(crate) struct TimeTickScratch {
    buckets: [Vec<i64>; WEIGHT_SLOT_COUNT],
    marks: Vec<(i64, TimeTickWeight)>,
    next_marks: Vec<(i64, TimeTickWeight)>,
    cache_key: Option<TimeTicksCacheKey>,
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
            buckets: std::array::from_fn(|_| Vec::new()),
            marks: Vec::new(),
            next_marks: Vec::new(),
            cache_key: None,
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

fn push_extrapolated_index(
    index: i64,
    anchor_idx: i64,
    anchor_ts: i64,
    step: i64,
    tz_offset_seconds: i64,
    buckets: &mut [Vec<i64>; WEIGHT_SLOT_COUNT],
) {
    let Some(timestamp) = extrapolated_timestamp(anchor_idx, anchor_ts, step, index) else {
        return;
    };
    let Some(prev) = timestamp.checked_sub(step) else {
        return;
    };
    if let Some(weight) = TimeTickWeight::between(prev, timestamp, tz_offset_seconds) {
        buckets[weight_slot(weight)].push(index);
    }
}

#[allow(clippy::too_many_arguments)]
fn populate_extrapolated_buckets(
    seg_lo: i64,
    seg_hi: i64,
    anchor_idx: i64,
    anchor_ts: i64,
    step: i64,
    max_indexes_per_mark: i64,
    tz_offset_seconds: i64,
    buckets: &mut [Vec<i64>; WEIGHT_SLOT_COUNT],
) {
    if seg_lo > seg_hi || step <= 0 {
        return;
    }
    if seg_hi.saturating_sub(seg_lo) <= MAX_DIRECT_EXTRAPOLATED_SCAN {
        for index in seg_lo..=seg_hi {
            push_extrapolated_index(
                index,
                anchor_idx,
                anchor_ts,
                step,
                tz_offset_seconds,
                buckets,
            );
        }
        return;
    }

    let step_128 = step as i128;
    let anchor_idx_128 = anchor_idx as i128;
    let anchor_ts_128 = anchor_ts as i128;
    let tz_ms_128 = i128::from(tz_offset_seconds) * 1_000;
    let ts_start =
        anchor_ts_128.saturating_add((seg_lo as i128 - anchor_idx_128).saturating_mul(step_128));
    let ts_end =
        anchor_ts_128.saturating_add((seg_hi as i128 - anchor_idx_128).saturating_mul(step_128));
    let ts_prev_start = ts_start.saturating_sub(step_128);
    let min_tick_ms = (max_indexes_per_mark.max(1) as i128).saturating_mul(step_128);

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
        if last_pushed != Some(idx) {
            push_extrapolated_index(idx, anchor_idx, anchor_ts, step, tz_offset_seconds, buckets);
            last_pushed = Some(idx);
        }
        Some(cur_ts)
    };

    if min_tick_ms >= 366 * MS_PER_DAY {
        let start_i64 = ts_prev_start.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
        let (mut year, ..) = civil_time_parts(start_i64, tz_offset_seconds);
        let raw_stride = (min_tick_ms / (366 * MS_PER_DAY)).max(1);
        let year_stride = if raw_stride > 16 {
            i64::try_from((raw_stride / 4).max(1)).unwrap_or(i64::MAX)
        } else {
            1
        };
        year = year.saturating_add(1);
        for _ in 0..MAX_FAST_BOUNDARY_ITERS {
            let boundary_utc = days_from_civil(year, 1, 1) * MS_PER_DAY - tz_ms_128;
            if boundary_utc > ts_end {
                break;
            }
            if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
                if cur_ts > ts_end {
                    break;
                }
                let next_i64 = cur_ts.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
                let (cur_year, ..) = civil_time_parts(next_i64, tz_offset_seconds);
                let advanced = cur_year.saturating_add(year_stride);
                year = advanced.max(year.saturating_add(1));
            } else {
                year = year.saturating_add(year_stride);
            }
        }
        return;
    }

    if min_tick_ms >= 31 * MS_PER_DAY {
        let start_i64 = ts_prev_start.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
        let (mut year, mut month, ..) = civil_time_parts(start_i64, tz_offset_seconds);
        month += 1;
        if month > 12 {
            month = 1;
            year = year.saturating_add(1);
        }
        for _ in 0..MAX_FAST_BOUNDARY_ITERS {
            let boundary_utc = days_from_civil(year, month, 1) * MS_PER_DAY - tz_ms_128;
            if boundary_utc > ts_end {
                break;
            }
            if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
                if cur_ts > ts_end {
                    break;
                }
                let next_i64 = cur_ts.clamp((i64::MIN / 2) as i128, (i64::MAX / 2) as i128) as i64;
                let (cy, cm, ..) = civil_time_parts(next_i64, tz_offset_seconds);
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
                month += 1;
                if month > 12 {
                    month = 1;
                    year = year.saturating_add(1);
                }
            }
        }
        return;
    }

    const DIVISORS: &[i128] = &[
        86_400_000, 43_200_000, 21_600_000, 10_800_000, 3_600_000, 1_800_000, 300_000, 60_000,
        30_000, 15_000, 5_000, 1_000, 500, 100, 10, 1,
    ];
    let d = DIVISORS
        .iter()
        .copied()
        .find(|&candidate| candidate <= min_tick_ms)
        .unwrap_or(1);
    let mut k = ts_prev_start.saturating_add(tz_ms_128).div_euclid(d) + 1;
    for _ in 0..MAX_FAST_BOUNDARY_ITERS {
        let boundary_utc = k.saturating_mul(d).saturating_sub(tz_ms_128);
        if boundary_utc > ts_end {
            break;
        }
        if let Some(cur_ts) = emit_for_boundary(boundary_utc) {
            if cur_ts > ts_end {
                break;
            }
            let next_k = cur_ts.saturating_add(tz_ms_128).div_euclid(d) + 1;
            k = next_k.max(k + 1);
        } else {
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
    };
    if scratch.cache_key == Some(key) {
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
    let count = select_time_ticks_with_scratch(
        (vis_start, vis_end_inclusive),
        view_len,
        (head_step, first_ts),
        (tail_step, last_ts),
        time_projection.bar_spacing(),
        max_label_width,
        |index| model.view_timestamp(index),
        |index| time_projection.logical_to_x(index as f64),
        style.time_zone_offset_seconds,
        &mut scratch.buckets,
        &mut scratch.marks,
        &mut scratch.next_marks,
        &mut scratch.cached_ticks,
    );
    scratch.cache_key = Some(key);
    scratch.cached_count = count;
    scratch.cached_max_label_width = max_label_width;
    count
}

fn weight_slot(weight: TimeTickWeight) -> usize {
    match weight {
        TimeTickWeight::Millisecond1 => 0,
        TimeTickWeight::Millisecond10 => 1,
        TimeTickWeight::Millisecond100 => 2,
        TimeTickWeight::Millisecond500 => 3,
        TimeTickWeight::Second => 4,
        TimeTickWeight::Second5 => 5,
        TimeTickWeight::Second15 => 6,
        TimeTickWeight::Second30 => 7,
        TimeTickWeight::Minute1 => 8,
        TimeTickWeight::Minute5 => 9,
        TimeTickWeight::Minute30 => 10,
        TimeTickWeight::Hour1 => 11,
        TimeTickWeight::Hour3 => 12,
        TimeTickWeight::Hour6 => 13,
        TimeTickWeight::Hour12 => 14,
        TimeTickWeight::Day => 15,
        TimeTickWeight::Month => 16,
        TimeTickWeight::Year => 17,
        _ => 17,
    }
}

fn slot_weight(slot: usize) -> TimeTickWeight {
    match slot {
        0 => TimeTickWeight::Millisecond1,
        1 => TimeTickWeight::Millisecond10,
        2 => TimeTickWeight::Millisecond100,
        3 => TimeTickWeight::Millisecond500,
        4 => TimeTickWeight::Second,
        5 => TimeTickWeight::Second5,
        6 => TimeTickWeight::Second15,
        7 => TimeTickWeight::Second30,
        8 => TimeTickWeight::Minute1,
        9 => TimeTickWeight::Minute5,
        10 => TimeTickWeight::Minute30,
        11 => TimeTickWeight::Hour1,
        12 => TimeTickWeight::Hour3,
        13 => TimeTickWeight::Hour6,
        14 => TimeTickWeight::Hour12,
        15 => TimeTickWeight::Day,
        16 => TimeTickWeight::Month,
        _ => TimeTickWeight::Year,
    }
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
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(snapped_x as f32), px(ctx.layout.plot_y as f32)),
                        size(px(ctx.hairline as f32), px(stack_height as f32)),
                    ),
                    ctx.palette.grid_line,
                ));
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
    if visible.is_empty() || total_bars == 0 {
        return 0;
    }
    let vis_start = visible.start as i64;
    let vis_end_inclusive = visible.end.saturating_sub(1) as i64;
    let mut buckets: [Vec<i64>; WEIGHT_SLOT_COUNT] = std::array::from_fn(|_| Vec::new());
    let mut marks = Vec::with_capacity(selected.len().min(64));
    let mut next_marks = Vec::with_capacity(selected.len().min(64));
    select_time_ticks_with_scratch(
        (vis_start, vis_end_inclusive),
        total_bars,
        (None, timestamp_at(0)),
        (None, timestamp_at(total_bars - 1)),
        bar_spacing,
        max_label_width,
        timestamp_at,
        |index| usize::try_from(index).ok().and_then(&x_at),
        tz_offset_seconds,
        &mut buckets,
        &mut marks,
        &mut next_marks,
        selected,
    )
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
    tz_offset_seconds: i64,
    buckets: &mut [Vec<i64>; WEIGHT_SLOT_COUNT],
    marks: &mut Vec<(i64, TimeTickWeight)>,
    next_marks: &mut Vec<(i64, TimeTickWeight)>,
    selected: &mut [SelectedTimeTick],
) -> usize {
    let capacity = selected.len();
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

    for bucket in buckets.iter_mut() {
        bucket.clear();
    }
    marks.clear();
    next_marks.clear();

    // Segment 1: left extrapolated slots `< 0`.
    if win_lo < 0
        && let (Some(step), Some(anchor)) = (head_step, first_ts)
    {
        populate_extrapolated_buckets(
            win_lo,
            win_hi.min(-1),
            0,
            anchor,
            step,
            max_indexes_per_mark,
            tz_offset_seconds,
            buckets,
        );
    }

    // Segment 2: real bars inside `0..=last_valid`.
    let real_lo = win_lo.max(0);
    let real_hi = win_hi.min(last_valid);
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
            let weight = match previous {
                Some(previous_timestamp) => {
                    TimeTickWeight::between(previous_timestamp, timestamp, tz_offset_seconds)
                }
                None => {
                    let fallback_prev = timestamp_at(index + 1)
                        .and_then(|next| next.checked_sub(timestamp))
                        .filter(|&delta| delta > 0)
                        .and_then(|delta| timestamp.checked_sub(delta))
                        .unwrap_or_else(|| timestamp.saturating_sub(1));
                    TimeTickWeight::between(fallback_prev, timestamp, tz_offset_seconds)
                }
            };
            previous = Some(timestamp);
            if let Some(weight) = weight {
                buckets[weight_slot(weight)].push(index as i64);
            }
        }
    }

    // Segment 3: right extrapolated slots `> last_valid`.
    if win_hi > last_valid
        && let (Some(step), Some(anchor)) = (tail_step, last_ts)
    {
        populate_extrapolated_buckets(
            (last_valid + 1).max(win_lo),
            win_hi,
            last_valid,
            anchor,
            step,
            max_indexes_per_mark,
            tz_offset_seconds,
            buckets,
        );
    }

    let min_gap = 2_i64.saturating_mul(max_indexes_per_mark);
    for slot in (0..WEIGHT_SLOT_COUNT).rev() {
        let slice = &buckets[slot];
        if slice.is_empty() {
            continue;
        }
        let weight = slot_weight(slot);
        next_marks.clear();
        let mut has_open_gap = false;
        let mut left_bound = sent_lo;
        let mut slice_cursor = 0usize;

        for &(existing, existing_weight) in marks.iter() {
            let right_bound = existing;
            if right_bound.saturating_sub(left_bound) >= min_gap {
                let mut cur_left = left_bound;
                let limit = right_bound.saturating_sub(max_indexes_per_mark);
                loop {
                    let target = cur_left.saturating_add(max_indexes_per_mark);
                    if target > limit {
                        break;
                    }
                    let rel = slice[slice_cursor..].partition_point(|&x| x < target);
                    slice_cursor += rel;
                    if slice_cursor >= slice.len() {
                        break;
                    }
                    let cand = slice[slice_cursor];
                    if cand > limit {
                        break;
                    }
                    if cand.saturating_sub(cur_left) >= min_gap {
                        has_open_gap = true;
                    }
                    next_marks.push((cand, weight));
                    cur_left = cand;
                    slice_cursor += 1;
                }
                if right_bound.saturating_sub(cur_left) >= min_gap {
                    has_open_gap = true;
                }
            }
            next_marks.push((existing, existing_weight));
            left_bound = right_bound;
        }

        if sent_hi.saturating_sub(left_bound) >= min_gap {
            let mut cur_left = left_bound;
            let limit = sent_hi.saturating_sub(max_indexes_per_mark);
            loop {
                let target = cur_left.saturating_add(max_indexes_per_mark);
                if target > limit {
                    break;
                }
                let rel = slice[slice_cursor..].partition_point(|&x| x < target);
                slice_cursor += rel;
                if slice_cursor >= slice.len() {
                    break;
                }
                let cand = slice[slice_cursor];
                if cand > limit {
                    break;
                }
                if cand.saturating_sub(cur_left) >= min_gap {
                    has_open_gap = true;
                }
                next_marks.push((cand, weight));
                cur_left = cand;
                slice_cursor += 1;
            }
            if sent_hi.saturating_sub(cur_left) >= min_gap {
                has_open_gap = true;
            }
        }

        std::mem::swap(marks, next_marks);
        if !has_open_gap {
            break;
        }
    }

    let mut len = 0usize;
    for &(index, weight) in marks.iter() {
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
        selected[len] = (timestamp, weight, x);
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
        None => format_time_tick_label(timestamp, weight, style.time_zone_offset_seconds),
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
        style.time_formatter = Some(std::rc::Rc::new(|value| format!("custom:{value}")));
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
        style.time_formatter = Some(std::rc::Rc::new(|value| format!("F{value}")));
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

        let mut buckets: [Vec<i64>; super::WEIGHT_SLOT_COUNT] = std::array::from_fn(|_| Vec::new());
        let mut marks = Vec::new();
        let mut next_marks = Vec::new();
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
            0,
            &mut buckets,
            &mut marks,
            &mut next_marks,
            &mut selected,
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
                0,
                &mut buckets,
                &mut marks,
                &mut next_marks,
                &mut selected,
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
            let mut fast_buckets: [Vec<i64>; super::WEIGHT_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            let mut direct_buckets: [Vec<i64>; super::WEIGHT_SLOT_COUNT] =
                std::array::from_fn(|_| Vec::new());
            super::populate_extrapolated_buckets(
                1,
                seg_len,
                0,
                start,
                step,
                max_indexes_per_mark,
                tz,
                &mut fast_buckets,
            );
            for index in 1..=seg_len {
                super::push_extrapolated_index(index, 0, start, step, tz, &mut direct_buckets);
            }
            let min_tick_ms = (max_indexes_per_mark as i128) * (step as i128);
            let check_from_slot = if min_tick_ms >= 366 * super::MS_PER_DAY {
                super::weight_slot(TimeTickWeight::Year)
            } else if min_tick_ms >= 31 * super::MS_PER_DAY {
                super::weight_slot(TimeTickWeight::Month)
            } else if min_tick_ms >= super::MS_PER_DAY {
                super::weight_slot(TimeTickWeight::Day)
            } else if min_tick_ms >= 12 * 3_600_000 {
                super::weight_slot(TimeTickWeight::Hour12)
            } else if min_tick_ms >= 6 * 3_600_000 {
                super::weight_slot(TimeTickWeight::Hour6)
            } else if min_tick_ms >= 3 * 3_600_000 {
                super::weight_slot(TimeTickWeight::Hour3)
            } else if min_tick_ms >= 3_600_000 {
                super::weight_slot(TimeTickWeight::Hour1)
            } else if min_tick_ms >= 30 * 60_000 {
                super::weight_slot(TimeTickWeight::Minute30)
            } else if min_tick_ms >= 5 * 60_000 {
                super::weight_slot(TimeTickWeight::Minute5)
            } else if min_tick_ms >= 60_000 {
                super::weight_slot(TimeTickWeight::Minute1)
            } else if min_tick_ms >= 30_000 {
                super::weight_slot(TimeTickWeight::Second30)
            } else if min_tick_ms >= 15_000 {
                super::weight_slot(TimeTickWeight::Second15)
            } else if min_tick_ms >= 5_000 {
                super::weight_slot(TimeTickWeight::Second5)
            } else if min_tick_ms >= 1_000 {
                super::weight_slot(TimeTickWeight::Second)
            } else if min_tick_ms >= 500 {
                super::weight_slot(TimeTickWeight::Millisecond500)
            } else if min_tick_ms >= 100 {
                super::weight_slot(TimeTickWeight::Millisecond100)
            } else if min_tick_ms >= 10 {
                super::weight_slot(TimeTickWeight::Millisecond10)
            } else {
                0
            };
            for slot in check_from_slot..super::WEIGHT_SLOT_COUNT {
                assert_eq!(
                    fast_buckets[slot], direct_buckets[slot],
                    "mismatch for step={step}, bar_spacing={bar_spacing}, tz={tz}, slot={slot}"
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
}
