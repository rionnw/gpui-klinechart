//! Weighted balanced time-tick selection across real and extrapolated ranges.

#[cfg(test)]
use std::ops::Range;

use gpui_klinechart_core::TimeTickWeight;

#[cfg(test)]
use super::SelectedTimeTick;
use super::extrapolate::{
    choose_intraday_period, classify_and_push_candidate, extrapolated_timestamp,
    infer_nominal_step_ms_in_range, intraday_weight, populate_extrapolated_candidates,
};
use super::{
    CALENDAR_SLOT_DAY, CALENDAR_SLOT_MONTH, CALENDAR_SLOT_YEAR, MS_PER_DAY, TimeTickScratch,
    finer_step,
};

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn select_time_ticks(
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
pub(super) fn select_time_ticks_with_scratch(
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
