//! Criterion benchmarks for `gpui-klinechart-core` hot paths.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use gpui_klinechart_core::{Bar, BarStore, TimeScale, ValueScale, ValueScaleMode};

const BAR_COUNT: usize = 10_000;
const BASE_TS: i64 = 1_767_225_600_000;
const STEP_MS: i64 = 60_000;

fn sample_bars(start_ts: i64, count: usize) -> Vec<Bar> {
    (0..count)
        .map(|i| {
            let close = 100.0 + (i as f64 * 0.01).sin() * 15.0 + i as f64 * 0.001;
            let open = close - 0.15;
            let high = close + 0.75;
            let low = close - 0.75;
            let volume = 1_000.0 + (i % 100) as f64 * 12.5;
            Bar::new(
                start_ts + i as i64 * STEP_MS,
                open,
                high,
                low,
                close,
                volume,
            )
            .expect("valid benchmark bar")
        })
        .collect()
}

fn bench_value_projection(c: &mut Criterion) {
    let values: Vec<f64> = (0..BAR_COUNT)
        .map(|i| 80.0 + (i as f64 * 0.013).sin() * 20.0 + (i as f64) * 0.004)
        .collect();

    let mut group = c.benchmark_group("value_projection_value_to_y_10k");
    for (name, mode) in [
        ("linear", ValueScaleMode::Linear),
        ("logarithmic", ValueScaleMode::Logarithmic),
        ("percentage", ValueScaleMode::Percentage),
        ("indexed_to_100", ValueScaleMode::IndexedTo100),
    ] {
        let mut scale = ValueScale::new(mode, 50.0, 160.0).expect("valid scale");
        if matches!(
            mode,
            ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
        ) {
            scale.try_set_base(100.0).expect("valid base");
        }
        let proj = scale.projection(10.0, 600.0).expect("valid projection");
        group.bench_function(name, |b| {
            b.iter(|| {
                let mut sum = 0.0_f64;
                for &v in black_box(&values) {
                    if let Some(y) = proj.value_to_y(v) {
                        sum += y;
                    }
                }
                black_box(sum)
            });
        });
    }
    group.finish();
}

fn bench_time_projection(c: &mut Criterion) {
    let scale = TimeScale::new(6.0).expect("valid spacing");
    let proj = scale
        .projection(40.0, 1_200.0, BAR_COUNT)
        .expect("valid projection");

    c.bench_function("time_projection_bar_center_x_10k", |b| {
        b.iter(|| {
            let mut sum = 0.0_f64;
            for idx in 0..black_box(BAR_COUNT) {
                if let Some(x) = proj.bar_center_x(idx) {
                    sum += x;
                }
            }
            black_box(sum)
        });
    });
}

fn bench_value_scale_ticks(c: &mut Criterion) {
    let scale = ValueScale::new(ValueScaleMode::Linear, 92.35, 148.90).expect("valid scale");
    let mut ticks = Vec::with_capacity(64);

    c.bench_function("value_scale_ticks_with_edge_margins_into", |b| {
        b.iter(|| {
            scale.ticks_with_edge_margins_into(
                black_box(520.0),
                black_box(48.0),
                black_box(0.01),
                black_box(12.0),
                black_box(0.0),
                &mut ticks,
            );
            black_box(ticks.len())
        });
    });
}

fn bench_bar_store_mutations(c: &mut Criterion) {
    let bars = sample_bars(BASE_TS, BAR_COUNT);
    let mut base_store = BarStore::new();
    base_store.try_replace_all(&bars).expect("valid seed bars");

    let mut group = c.benchmark_group("bar_store_mutations");

    let mut upsert_store = base_store.clone();
    let last_ts = upsert_store.last_timestamp().expect("non-empty store");
    group.bench_function("try_upsert_last_1k_inplace", |b| {
        b.iter(|| {
            for step in 0..1_000_usize {
                let c = 110.0 + (step as f64) * 0.001;
                let bar = Bar::new(last_ts, 110.0, c + 1.0, 109.0, c, 2_000.0 + step as f64)
                    .expect("valid upsert bar");
                black_box(
                    upsert_store
                        .try_upsert_last(bar)
                        .expect("in-place upsert succeeds"),
                );
            }
            black_box(upsert_store.revision())
        });
    });

    let older_bars = sample_bars(BASE_TS - 1_000 * STEP_MS, 1_000);
    group.bench_function("try_prepend_bars_1k_into_10k", |b| {
        b.iter_batched(
            || base_store.clone(),
            |mut store| {
                store
                    .try_prepend_bars(black_box(&older_bars))
                    .expect("valid prepend");
                black_box(store.len())
            },
            BatchSize::LargeInput,
        );
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_value_projection,
    bench_time_projection,
    bench_value_scale_ticks,
    bench_bar_store_mutations
);
criterion_main!(benches);
