//! Calendar/DST boundary resolution and extrapolated time-tick candidate generation.

use gpui_klinechart_core::{TimeTickWeight, civil_time_parts};

use super::{
    CALENDAR_SLOT_COUNT, CALENDAR_SLOT_DAY, CALENDAR_SLOT_MONTH, CALENDAR_SLOT_YEAR,
    INTRADAY_PERIODS_MS, MAX_DIRECT_EXTRAPOLATED_SCAN, MAX_FAST_BOUNDARY_ITERS, MS_PER_DAY,
    STEP_SAMPLE_CAP,
};

pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i128 {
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

pub(super) fn extrapolated_timestamp(
    anchor_idx: i64,
    anchor_ts: i64,
    step: i64,
    index: i64,
) -> Option<i64> {
    let delta = (index as i128 - anchor_idx as i128).checked_mul(step as i128)?;
    let ts = (anchor_ts as i128).checked_add(delta)?;
    i64::try_from(ts).ok()
}

pub(super) fn infer_nominal_step_ms_in_range(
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

pub(super) fn choose_intraday_period(
    nominal_step_ms: Option<i64>,
    max_indexes_per_mark: i64,
) -> Option<i64> {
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

pub(super) fn intraday_weight(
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

pub(super) fn resolve_local_boundary_utc(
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

pub(super) fn classify_and_push_candidate(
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
pub(super) fn push_extrapolated_candidate(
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
pub(super) fn populate_extrapolated_candidates(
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
