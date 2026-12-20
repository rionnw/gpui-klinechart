//! Pure-Rust CLI walkthrough of `gpui-klinechart-core` (zero UI dependency).
//!
//! Demonstrates:
//! - [`Bar`] construction and columnar [`BarStore`] mutations (`try_replace_all`,
//!   `try_upsert_last`, `try_append`, `try_prepend_bars`), tracking `revision()`
//!   vs `generation()`.
//! - Atomic failure semantics on out-of-order appends (no partial mutation).
//! - Scalar [`ValueSeries`], [`ValueConstraint`], [`align_timestamps_to_base`],
//!   and [`fitted_value_range`].
//! - [`ValueScale`] / [`ValueProjection`] across `Linear`, `Logarithmic`,
//!   `Percentage`, and `IndexedTo100` modes, explicit base, and axis inversion.
//! - [`TimeScale`] / [`TimeProjection`], [`TimeTickWeight`], and
//!   [`civil_time_parts`].
//! - [`ChartModel`] view-time filtering (`bar_count` vs `view_bar_count`).
//!
//! Run with:
//! `cargo run -p gpui-klinechart-core --example core_model_and_scales`

use gpui_klinechart_core::{
    Bar, BarStore, BarStoreError, ChartModel, LastUpdate, TimeScale, TimeTickWeight,
    ValueConstraint, ValueScale, ValueScaleMode, ValueSeries, align_timestamps_to_base,
    civil_time_parts, fitted_value_range,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const STEP_MS: i64 = 3_600_000; // 1 hour

fn make_bar(index: i64, close: f64, volume: f64) -> Bar {
    Bar::new(
        START_TS_MS + index * STEP_MS,
        close - 0.5,
        close + 1.5,
        close - 1.5,
        close,
        volume,
    )
    .expect("sample bar must be valid")
}

fn main() {
    // 1. Columnar BarStore mutations & revision/generation semantics.
    let mut store = BarStore::new();
    let initial: Vec<Bar> = (4..12)
        .map(|i| make_bar(i, 100.0 + i as f64 * 2.0, 1_000.0 + i as f64 * 50.0))
        .collect();
    store
        .try_replace_all(&initial)
        .expect("replace initial bars");
    let (rev_after_replace, gen_after_replace) = (store.revision(), store.generation());

    // Upserting the tail timestamp replaces in place: revision bumps, generation stays.
    let updated_tail = make_bar(11, 125.0, 1_800.0);
    assert_eq!(
        store.try_upsert_last(updated_tail).expect("update tail"),
        LastUpdate::Updated(7)
    );
    assert_eq!(store.generation(), gen_after_replace);
    assert!(store.revision() > rev_after_replace);

    // Appending a newer bar bumps revision only.
    let appended = make_bar(12, 128.0, 2_000.0);
    store.try_append(appended).expect("append newer bar");
    assert_eq!(store.generation(), gen_after_replace);
    assert_eq!(store.len(), 9);

    // Atomic error guarantee: out-of-order append fails without mutating counters.
    let rev_before_err = store.revision();
    let gen_before_err = store.generation();
    let len_before_err = store.len();
    let err = store
        .try_append(make_bar(10, 110.0, 500.0))
        .expect_err("older bar must fail append");
    assert!(matches!(err, BarStoreError::OutOfOrder { .. }));
    assert_eq!(store.len(), len_before_err);
    assert_eq!(store.revision(), rev_before_err);
    assert_eq!(store.generation(), gen_before_err);

    // Prepending older history bumps BOTH revision and generation.
    let older: Vec<Bar> = (0..4)
        .map(|i| make_bar(i, 95.0 + i as f64 * 1.5, 900.0))
        .collect();
    store
        .try_prepend_bars(&older)
        .expect("prepend older history");
    assert!(store.generation() > gen_after_replace);
    assert_eq!(store.len(), 13);
    println!(
        "BarStore: len={}, revision={}, generation={}, last_close={:.2}",
        store.len(),
        store.revision(),
        store.generation(),
        store.closes()[store.len() - 1],
    );

    // 2. Scalar ValueSeries, alignment map, and constrained range fitting.
    let mut sparse = ValueSeries::with_constraint(ValueConstraint::NonNegative);
    let sparse_pts: Vec<(i64, Option<f64>)> = store
        .timestamps()
        .iter()
        .copied()
        .enumerate()
        .filter(|(idx, _)| idx % 2 == 0)
        .map(|(idx, ts)| (ts, Some(10.0 + idx as f64 * 3.0)))
        .collect();
    sparse
        .try_replace_all(&sparse_pts)
        .expect("valid sparse series");
    let mut aligned = Vec::new();
    align_timestamps_to_base(store.timestamps(), sparse.timestamps(), &mut aligned);
    assert_eq!(aligned.len(), store.len());
    assert_eq!(aligned[0], Some(0));
    assert_eq!(aligned[1], None);

    let vol_range =
        fitted_value_range(200.0, 2_000.0, Some(0.0), 0.1, ValueConstraint::NonNegative)
            .expect("non-negative range");
    assert!(vol_range.0 >= 0.0);
    println!(
        "ValueSeries: sparse_len={}, aligned_len={}, fitted_non_neg_range=({:.1}, {:.1})",
        sparse.len(),
        aligned.len(),
        vol_range.0,
        vol_range.1,
    );

    // 3. ValueScale + ValueProjection round-trips across all 4 modes.
    let modes = [
        ValueScaleMode::Linear,
        ValueScaleMode::Logarithmic,
        ValueScaleMode::Percentage,
        ValueScaleMode::IndexedTo100,
    ];
    for mode in modes {
        let mut scale = ValueScale::new(mode, 90.0, 140.0).expect("valid value scale");
        if matches!(
            mode,
            ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
        ) {
            scale.try_set_base(100.0).expect("positive finite base");
        }
        scale.set_inverted(mode == ValueScaleMode::Logarithmic);
        let proj = scale.projection(20.0, 300.0).expect("valid projection");
        let y = proj.value_to_y(115.0).expect("forward projection");
        let round_trip = proj.y_to_value(y).expect("inverse projection");
        assert!((round_trip - 115.0).abs() < 1e-9);
        println!(
            "ValueScale({mode:?}, inverted={}): 115.0 -> y={y:.2} -> {round_trip:.6}",
            scale.is_inverted()
        );
    }

    // 4. TimeScale + TimeProjection, boundary weights, and civil calendar parts.
    let mut time_scale = TimeScale::new(12.0).expect("valid bar spacing");
    time_scale
        .try_set_right_offset(2.0)
        .expect("valid right offset");
    let t_proj = time_scale
        .projection(0.0, 240.0, store.len())
        .expect("valid time projection");
    let last_x = t_proj
        .bar_center_x(store.len() - 1)
        .expect("last bar center x");
    assert_eq!(t_proj.x_to_nearest_index(last_x), Some(store.len() - 1));
    let weight = TimeTickWeight::between(store.timestamps()[7], store.timestamps()[8], 0);
    let (year, month, day, hour, minute, _, _) = civil_time_parts(store.timestamps()[8], 0);
    println!(
        "TimeScale: visible_range={:?}, weight={weight:?}, bar[8]={year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC",
        t_proj.visible_range()
    );

    // 5. ChartModel view-time filtering (source data stays untouched).
    let mut model = ChartModel::default();
    let full_bars: Vec<Bar> = store.iter().collect();
    model
        .store_mut()
        .try_replace_all(&full_bars)
        .expect("populate model");
    let window_start = store.timestamps()[3];
    let window_end = store.timestamps()[9];
    model
        .try_set_view_time_ranges(&[(window_start, window_end)])
        .expect("apply half-open view filter");
    assert_eq!(model.store().len(), 13);
    assert_eq!(model.view_len(), 6);
    println!(
        "ChartModel view filter: bar_count={}, view_len={}",
        model.store().len(),
        model.view_len()
    );
}
