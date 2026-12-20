//! Global power-of-two bucket helpers for high-density chart rendering.
//!
//! Conflation is a render-layer LOD optimization keyed by the global view
//! index (`index / step`) rather than the visible start, so panning does not
//! change bucket contents or make bars flicker. It is display-index
//! aggregation, not host-side market-data time-bucket resampling.

use std::ops::Range;

use gpui_klinechart_core::ChartModel;

use crate::style::BarColorOverride;

pub(super) use crate::layout::{conflation_iteration_range, conflation_step};

/// Returns the logical bar index at the center of a conflation bucket.
pub(super) fn conflation_bucket_center_index(bucket: usize, step: usize) -> f64 {
    let step = step.max(1) as f64;
    (bucket as f64) * step + (step - 1.0) * 0.5
}

/// Visits global conflation buckets overlapping `visible`, aggregating OHLC
/// as `open = first.open`, `high = max(high)`, `low = min(low)`,
/// `close = last.close`.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn for_each_conflated_bar_bucket(
    model: &ChartModel,
    visible: Range<usize>,
    step: usize,
    mut visit: impl FnMut(usize, f64, f64, f64, f64),
) {
    for_each_conflated_bar_bucket_with_colors(
        model,
        &[],
        visible,
        step,
        |bucket, open, high, low, close, _| {
            visit(bucket, open, high, low, close);
        },
    );
}

/// Visits global conflation buckets overlapping `visible` while resolving the
/// last non-`None` [`BarColorOverride`] inside each bucket (zero overhead when
/// `bar_colors` is empty).
pub(super) fn for_each_conflated_bar_bucket_with_colors(
    model: &ChartModel,
    bar_colors: &[Option<BarColorOverride>],
    visible: Range<usize>,
    step: usize,
    mut visit: impl FnMut(usize, f64, f64, f64, f64, Option<BarColorOverride>),
) {
    let step = step.max(1);
    let view_len = model.view_len();
    let range = conflation_iteration_range(visible, view_len, step);
    if range.is_empty() {
        return;
    }
    let has_colors = !bar_colors.is_empty();
    let store = model.store();
    let opens = store.opens();
    let highs = store.highs();
    let lows = store.lows();
    let closes = store.closes();
    let mut current_bucket = usize::MAX;
    let mut open = 0.0;
    let mut high = 0.0;
    let mut low = 0.0;
    let mut close = 0.0;
    let mut color_override: Option<BarColorOverride> = None;
    model.for_each_source_index_in_view(range, |view_index, source_index| {
        let (Some(&next_open), Some(&next_high), Some(&next_low), Some(&next_close)) = (
            opens.get(source_index),
            highs.get(source_index),
            lows.get(source_index),
            closes.get(source_index),
        ) else {
            return;
        };
        let next_override = if has_colors {
            bar_colors.get(source_index).copied().flatten()
        } else {
            None
        };
        let bucket = view_index / step;
        if bucket != current_bucket {
            if current_bucket != usize::MAX {
                visit(current_bucket, open, high, low, close, color_override);
            }
            current_bucket = bucket;
            open = next_open;
            high = next_high;
            low = next_low;
            close = next_close;
            color_override = next_override;
        } else {
            high = high.max(next_high);
            low = low.min(next_low);
            close = next_close;
            if next_override.is_some() {
                color_override = next_override;
            }
        }
    });
    if current_bucket != usize::MAX {
        visit(current_bucket, open, high, low, close, color_override);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        conflation_bucket_center_index, conflation_iteration_range, conflation_step,
        for_each_conflated_bar_bucket,
    };
    use gpui_klinechart_core::{Bar, ChartModel};

    #[test]
    fn conflation_step_reaches_one_physical_pixel_with_power_of_two() {
        assert_eq!(conflation_step(10.0, 1.0), 1);
        assert_eq!(conflation_step(1.0, 1.0), 1);
        assert_eq!(conflation_step(0.8, 1.0), 2);
        assert_eq!(conflation_step(0.45, 1.0), 4);
        assert_eq!(conflation_step(0.4, 2.0), 2);
        assert_eq!(conflation_step(0.6, 2.0), 1);
        assert_eq!(conflation_step(0.125, 1.0), 8);
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(conflation_step(invalid, 1.0), 1);
            assert_eq!(conflation_step(1.0, invalid), 1);
        }
        assert!(conflation_step(1e-12, 1.0).is_power_of_two());
    }

    #[test]
    fn conflation_iteration_range_aligns_to_global_buckets() {
        assert_eq!(conflation_iteration_range(5..9, 20, 4), 4..12);
        assert_eq!(conflation_iteration_range(6..10, 20, 4), 4..12);
        assert_eq!(conflation_iteration_range(0..4, 20, 4), 0..4);
        assert_eq!(conflation_iteration_range(18..20, 20, 4), 16..20);
        assert_eq!(conflation_iteration_range(5..9, 20, 1), 5..9);
        assert_eq!(conflation_iteration_range(7..7, 20, 4), 7..7);
        assert_eq!(conflation_iteration_range(10..20, 6, 4), 6..6);
        assert_eq!(conflation_bucket_center_index(1, 4), 5.5);
        assert_eq!(conflation_bucket_center_index(3, 1), 3.0);
    }

    #[test]
    fn conflated_bar_buckets_aggregate_ohlc_and_stay_stable_while_panning() {
        let bars: Vec<Bar> = (0..9)
            .map(|index| {
                let base = 100.0 + index as f64;
                let open = base;
                let high = base + 2.0 + (index % 3) as f64;
                let low = base - 1.0 - (index % 2) as f64;
                let close = base + if index % 2 == 0 { 1.0 } else { -0.5 };
                Bar::new(index as i64 * 60, open, high, low, close, 10.0).unwrap()
            })
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();

        let mut first = Vec::new();
        for_each_conflated_bar_bucket(&model, 1..9, 4, |bucket, open, high, low, close| {
            first.push((bucket, open, high, low, close));
        });
        assert_eq!(first.len(), 3);
        for (bucket, open, high, low, close) in &first {
            let start = *bucket * 4;
            let end = (start + 4).min(bars.len());
            assert_eq!(*open, bars[start].open);
            assert_eq!(*close, bars[end - 1].close);
            assert_eq!(
                *high,
                bars[start..end]
                    .iter()
                    .map(|bar| bar.high)
                    .fold(f64::NEG_INFINITY, f64::max)
            );
            assert_eq!(
                *low,
                bars[start..end]
                    .iter()
                    .map(|bar| bar.low)
                    .fold(f64::INFINITY, f64::min)
            );
        }
        assert_eq!(first[0].0, 0);
        assert_eq!(first[0].1, bars[0].open);
        assert_eq!(first[0].4, bars[3].close);
        assert_eq!(first[1].1, bars[4].open);
        assert_eq!(first[1].4, bars[7].close);
        assert_eq!(first[2].1, bars[8].open);
        assert_eq!(first[2].4, bars[8].close);

        let mut shifted = Vec::new();
        for_each_conflated_bar_bucket(&model, 2..9, 4, |bucket, open, high, low, close| {
            shifted.push((bucket, open, high, low, close));
        });
        assert_eq!(first, shifted);

        let mut empty = 0usize;
        for_each_conflated_bar_bucket(&model, 5..5, 4, |_, _, _, _, _| empty += 1);
        assert_eq!(empty, 0);

        // Per-bar color overrides resolve to the last non-None entry in each bucket.
        use crate::style::{BarColorOverride, Color};
        let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
        let cyan = BarColorOverride::body(Color::from_rgb_hex(0x06b6d4));
        let mut overrides = vec![None; bars.len()];
        overrides[0] = Some(gold);
        overrides[2] = Some(cyan);
        overrides[5] = Some(gold);
        let mut bucket_colors = Vec::new();
        super::for_each_conflated_bar_bucket_with_colors(
            &model,
            &overrides,
            0..9,
            4,
            |bucket, _, _, _, _, ovr| {
                bucket_colors.push((bucket, ovr));
            },
        );
        assert_eq!(
            bucket_colors,
            vec![(0, Some(cyan)), (1, Some(gold)), (2, None)]
        );
    }

    #[test]
    #[ignore = "performance smoke test; run in release with --ignored --nocapture"]
    fn conflation_aggregation_hot_path_performance() {
        use std::hint::black_box;
        use std::time::Instant;

        let bars: Vec<Bar> = (0..100_000)
            .map(|index| {
                let base = 100.0 + (index % 1_000) as f64 * 0.01;
                Bar::new(
                    index as i64 * 60,
                    base,
                    base + 0.5,
                    base - 0.5,
                    base + 0.1,
                    100.0,
                )
                .unwrap()
            })
            .collect();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        let step = conflation_step(0.05, 2.0);
        let visible = 0..100_000;
        let iterations = 20usize;
        let mut buckets = 0usize;
        for _ in 0..2 {
            for_each_conflated_bar_bucket(&model, visible.clone(), step, |_, _, _, _, _| {
                buckets += 1;
            });
        }
        let begin = Instant::now();
        for _ in 0..iterations {
            for_each_conflated_bar_bucket(&model, visible.clone(), step, |_, _, _, _, _| {
                buckets += 1;
            });
        }
        let elapsed = begin.elapsed();
        let per_frame_ms = elapsed.as_secs_f64() * 1_000.0 / iterations as f64;
        black_box(buckets);
        eprintln!(
            "conflation aggregation ({} bars, step {step}): {per_frame_ms:.3} ms/frame",
            model.store().len()
        );
        assert!(buckets > 0);
        assert!(
            per_frame_ms < 25.0,
            "conflation aggregation regressed to {per_frame_ms:.3} ms/frame"
        );
    }
}
