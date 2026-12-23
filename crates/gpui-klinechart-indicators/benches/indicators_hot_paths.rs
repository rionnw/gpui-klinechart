//! Criterion benchmarks for all 19 `gpui-klinechart-indicators` built-ins.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use gpui_klinechart_core::{Bar, BarStore};
use gpui_klinechart_indicators::{
    Adx, Atr, Boll, Cci, Donchian, Ema, Ichimoku, Indicator, IndicatorManager, Kdj, KeltnerChannel,
    Macd, Obv, ParabolicSar, Rsi, Sma, StochRsi, SuperTrend, Volume, Vwap, WilliamsR,
};

const BAR_COUNT: usize = 10_000;
const UPSERT_COUNT: usize = 5_000;
const BASE_TS: i64 = 1_767_225_600_000;
const STEP_MS: i64 = 60_000;

fn make_bar(timestamp: i64, close: f64, volume: f64) -> Bar {
    Bar::new(
        timestamp,
        close - 0.1,
        close + 0.8,
        close - 0.8,
        close,
        volume,
    )
    .expect("valid benchmark bar")
}

fn sample_store() -> BarStore {
    let bars: Vec<Bar> = (0..BAR_COUNT)
        .map(|i| {
            let close = 100.0 + (i as f64 * 0.01).sin() * 10.0 + (i as f64 * 0.001);
            make_bar(
                BASE_TS + i as i64 * STEP_MS,
                close,
                500.0 + (i % 97) as f64 * 10.0,
            )
        })
        .collect();
    let mut store = BarStore::new();
    store.try_replace_all(&bars).expect("valid bars");
    store
}

fn build_all_19_manager() -> IndicatorManager {
    let mut manager = IndicatorManager::new();
    manager.add(Box::new(Sma::new(20).expect("valid sma")));
    manager.add(Box::new(Ema::new(20).expect("valid ema")));
    manager.add(Box::new(Rsi::new(14).expect("valid rsi")));
    manager.add(Box::new(Atr::new(14).expect("valid atr")));
    manager.add(Box::new(Boll::new(20, 2.0).expect("valid boll")));
    manager.add(Box::new(Volume::new()));
    manager.add(Box::new(Macd::new(12, 26, 9).expect("valid macd")));
    manager.add(Box::new(Kdj::new(9, 3, 3).expect("valid kdj")));
    manager.add(Box::new(Vwap::new()));
    manager.add(Box::new(
        SuperTrend::new(10, 3.0).expect("valid supertrend"),
    ));
    manager.add(Box::new(Ichimoku::standard()));
    manager.add(Box::new(Cci::new(20).expect("valid cci")));
    manager.add(Box::new(Obv::new()));
    manager.add(Box::new(Donchian::new(20).expect("valid donchian")));
    manager.add(Box::new(
        StochRsi::try_new(14, 14, 3, 3).expect("valid stoch_rsi"),
    ));
    manager.add(Box::new(Adx::try_new(14).expect("valid adx")));
    manager.add(Box::new(
        ParabolicSar::try_new(0.02, 0.2).expect("valid psar"),
    ));
    manager.add(Box::new(
        KeltnerChannel::try_new(20, 10, 2.0).expect("valid keltner"),
    ));
    manager.add(Box::new(WilliamsR::try_new(14).expect("valid williams_r")));
    manager
}

fn bench_manager_all_19(c: &mut Criterion) {
    let base_store = sample_store();
    let mut group = c.benchmark_group("indicators_all_19");

    group.bench_function("rebuild_10k", |b| {
        let mut scratch = Vec::with_capacity(19);
        b.iter_batched(
            build_all_19_manager,
            |mut manager| {
                manager.sync_all_into(black_box(&base_store), &mut scratch);
                black_box(scratch.len())
            },
            BatchSize::SmallInput,
        );
    });

    let mut store = base_store.clone();
    let mut manager = build_all_19_manager();
    let mut scratch = Vec::with_capacity(19);
    manager.sync_all_into(&store, &mut scratch);
    let last_ts = store.last_timestamp().expect("non-empty store");

    group.bench_function("upsert_5k_tail", |b| {
        b.iter(|| {
            for step in 0..UPSERT_COUNT {
                let next = make_bar(
                    last_ts,
                    105.0 + (step as f64) * 0.001,
                    800.0 + (step % 50) as f64,
                );
                store.try_upsert_last(next).expect("valid tail upsert");
                manager.sync_all_into(&store, &mut scratch);
            }
            black_box(scratch.len())
        });
    });

    group.finish();
}

fn bench_individual_rebuild_10k(c: &mut Criterion) {
    type IndicatorFactory = fn() -> Box<dyn Indicator>;

    let store = sample_store();
    let mut group = c.benchmark_group("indicator_rebuild_10k");

    let cases: [(&str, IndicatorFactory); 19] = [
        ("sma", || Box::new(Sma::new(20).expect("valid sma"))),
        ("ema", || Box::new(Ema::new(20).expect("valid ema"))),
        ("rsi", || Box::new(Rsi::new(14).expect("valid rsi"))),
        ("atr", || Box::new(Atr::new(14).expect("valid atr"))),
        ("boll", || Box::new(Boll::new(20, 2.0).expect("valid boll"))),
        ("volume", || Box::new(Volume::new())),
        ("macd", || {
            Box::new(Macd::new(12, 26, 9).expect("valid macd"))
        }),
        ("kdj", || Box::new(Kdj::new(9, 3, 3).expect("valid kdj"))),
        ("vwap", || Box::new(Vwap::new())),
        ("supertrend", || {
            Box::new(SuperTrend::new(10, 3.0).expect("valid supertrend"))
        }),
        ("ichimoku", || Box::new(Ichimoku::standard())),
        ("cci", || Box::new(Cci::new(20).expect("valid cci"))),
        ("obv", || Box::new(Obv::new())),
        ("donchian", || {
            Box::new(Donchian::new(20).expect("valid donchian"))
        }),
        ("stoch_rsi", || {
            Box::new(StochRsi::try_new(14, 14, 3, 3).expect("valid stoch_rsi"))
        }),
        ("adx", || Box::new(Adx::try_new(14).expect("valid adx"))),
        ("psar", || {
            Box::new(ParabolicSar::try_new(0.02, 0.2).expect("valid psar"))
        }),
        ("keltner", || {
            Box::new(KeltnerChannel::try_new(20, 10, 2.0).expect("valid keltner"))
        }),
        ("williams_r", || {
            Box::new(WilliamsR::try_new(14).expect("valid williams_r"))
        }),
    ];

    for (name, factory) in cases {
        group.bench_function(name, |b| {
            b.iter_batched(
                factory,
                |mut indicator| black_box(indicator.sync(black_box(&store))),
                BatchSize::SmallInput,
            );
        });
    }

    group.finish();
}

criterion_group!(benches, bench_manager_all_19, bench_individual_rebuild_10k);
criterion_main!(benches);
