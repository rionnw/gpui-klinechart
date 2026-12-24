use std::time::Instant;

use gpui_klinechart_core::{Bar, BarStore, ValueConstraint, ValueSeries};

use crate::{
    Adx, Atr, Boll, Cci, DerivedIndicator, Donchian, Ema, Ichimoku, Indicator, IndicatorError,
    IndicatorManager, IndicatorPlotKind, IndicatorUpdate, Kdj, KeltnerChannel, Macd, Obv,
    ParabolicSar, Rsi, Sma, SmoothingMethod, StochRsi, SuperTrend, Volume, Vwap, WilliamsR,
    try_ema_series, try_sma_series, try_sync_plot_to_value_series,
};

fn bar(ts: i64, close: f64) -> Bar {
    Bar::new(
        ts,
        close,
        close + 1.0,
        close - 1.0,
        close,
        100.0 + ts as f64,
    )
    .unwrap()
}

fn store_from_closes(closes: &[f64]) -> BarStore {
    let mut store = BarStore::new();
    for (i, &c) in closes.iter().enumerate() {
        store.try_append(bar(i as i64 * 60, c)).unwrap();
    }
    store
}

fn assert_opt_slices_close(a: &[Option<f64>], b: &[Option<f64>], eps: f64) {
    assert_eq!(a.len(), b.len());
    for (idx, (lhs, rhs)) in a.iter().zip(b.iter()).enumerate() {
        match (lhs, rhs) {
            (None, None) => {}
            (Some(l), Some(r)) => assert!(
                (l - r).abs() <= eps,
                "mismatch at index {idx}: left={l}, right={r}"
            ),
            _ => panic!("mismatch at index {idx}: left={lhs:?}, right={rhs:?}"),
        }
    }
}

#[test]
fn indicators_and_manager_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Sma>();
    assert_send::<Ema>();
    assert_send::<Rsi>();
    assert_send::<Atr>();
    assert_send::<Boll>();
    assert_send::<Volume>();
    assert_send::<Macd>();
    assert_send::<Kdj>();
    assert_send::<Vwap>();
    assert_send::<SuperTrend>();
    assert_send::<Ichimoku>();
    assert_send::<Cci>();
    assert_send::<Obv>();
    assert_send::<Donchian>();
    assert_send::<Box<dyn Indicator>>();
    assert_send::<IndicatorManager>();
}

#[test]
fn constructor_validation_rejects_invalid_parameters() {
    assert_eq!(
        Sma::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Ema::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Rsi::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Atr::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Boll::new(0, 2.0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert!(matches!(
        Boll::new(5, 0.0),
        Err(IndicatorError::InvalidParameter {
            field: "multiplier",
            ..
        })
    ));
    assert!(matches!(
        Boll::new(5, f64::NAN),
        Err(IndicatorError::InvalidParameter {
            field: "multiplier",
            ..
        })
    ));
    assert_eq!(
        Macd::new(0, 26, 9).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Macd::new(12, 0, 9).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Macd::new(12, 26, 0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert!(matches!(
        Macd::new(12, 12, 9),
        Err(IndicatorError::InvalidParameter {
            field: "fast_period",
            ..
        })
    ));
    assert!(matches!(
        Macd::new(20, 12, 9),
        Err(IndicatorError::InvalidParameter {
            field: "fast_period",
            ..
        })
    ));
    assert_eq!(
        Kdj::new(0, 3, 3).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Kdj::new(9, 0, 3).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Kdj::new(9, 3, 0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert!(matches!(
        Vwap::try_with_reset_interval(0),
        Err(IndicatorError::InvalidParameter {
            field: "reset_interval_ms",
            ..
        })
    ));
    assert!(matches!(
        Vwap::try_with_reset_interval(-60),
        Err(IndicatorError::InvalidParameter {
            field: "reset_interval_ms",
            ..
        })
    ));
    assert_eq!(
        SuperTrend::new(0, 3.0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert!(matches!(
        SuperTrend::new(10, 0.0),
        Err(IndicatorError::InvalidParameter {
            field: "multiplier",
            ..
        })
    ));
    assert!(matches!(
        SuperTrend::new(10, f64::INFINITY),
        Err(IndicatorError::InvalidParameter {
            field: "multiplier",
            ..
        })
    ));
    assert_eq!(
        Ichimoku::new(0, 26, 52, 26).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Ichimoku::new(9, 0, 52, 26).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Ichimoku::new(9, 26, 0, 26).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Ichimoku::new(9, 26, 52, 0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Cci::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        Donchian::new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
}

#[test]
fn all_six_indicators_incremental_tail_and_append_match_full_rebuild() {
    let mut store = store_from_closes(&[10.0, 11.0, 10.5, 12.0, 13.0, 12.5, 14.0, 13.5, 15.0]);
    let mut sma = Sma::new(3).unwrap();
    let mut ema = Ema::new(3).unwrap();
    let mut rsi = Rsi::new(3).unwrap();
    let mut atr = Atr::new(3).unwrap();
    let mut boll = Boll::new(4, 2.0).unwrap();
    let mut vol = Volume::new();

    assert_eq!(sma.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(ema.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(rsi.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(atr.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(boll.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(vol.sync(&store), IndicatorUpdate::Rebuilt);

    assert_eq!(sma.plots()[0].title(), "SMA(3)");
    assert_eq!(ema.plots()[0].title(), "EMA(3)");
    assert_eq!(rsi.plots()[0].title(), "RSI(3)");
    assert_eq!(atr.plots()[0].title(), "ATR(3)");
    assert_eq!(boll.plots()[0].title(), "BOLL(4) Basis");
    assert_eq!(boll.plots()[1].title(), "BOLL(4) Upper");
    assert_eq!(boll.plots()[2].title(), "BOLL(4) Lower");
    assert_eq!(vol.plots()[0].title(), "Volume");
    assert_eq!(
        atr.plots()[0].value_constraint(),
        ValueConstraint::NonNegative
    );
    assert_eq!(vol.plots()[0].kind(), IndicatorPlotKind::Histogram);
    assert_eq!(
        vol.plots()[0].value_constraint(),
        ValueConstraint::NonNegative
    );

    // Unchanged when store didn't mutate.
    assert_eq!(sma.sync(&store), IndicatorUpdate::Unchanged);

    // Live updates + appends across 10 steps.
    for step in 0..10 {
        let ts = (9 + step as i64) * 60;
        let close = 15.0 + (step as f64) * 0.7 - ((step % 3) as f64);
        store.try_append(bar(ts, close)).unwrap();
        assert_eq!(sma.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(ema.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(rsi.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(atr.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(boll.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(vol.sync(&store), IndicatorUpdate::Appended);

        let updated = bar(ts, close + 1.25);
        store.try_upsert_last(updated).unwrap();
        assert_eq!(sma.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(ema.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(rsi.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(atr.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(boll.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(vol.sync(&store), IndicatorUpdate::UpdatedLast);
    }

    // Compare against fresh full rebuilds.
    let mut fresh_sma = Sma::new(3).unwrap();
    fresh_sma.sync(&store);
    assert_opt_slices_close(sma.values(), fresh_sma.values(), 1e-10);

    let mut fresh_ema = Ema::new(3).unwrap();
    fresh_ema.sync(&store);
    assert_opt_slices_close(ema.values(), fresh_ema.values(), 1e-10);

    let mut fresh_rsi = Rsi::new(3).unwrap();
    fresh_rsi.sync(&store);
    assert_opt_slices_close(rsi.values(), fresh_rsi.values(), 1e-10);

    let mut fresh_atr = Atr::new(3).unwrap();
    fresh_atr.sync(&store);
    assert_opt_slices_close(atr.values(), fresh_atr.values(), 1e-10);

    let mut fresh_boll = Boll::new(4, 2.0).unwrap();
    fresh_boll.sync(&store);
    for idx in 0..3 {
        assert_opt_slices_close(
            boll.plots()[idx].values(),
            fresh_boll.plots()[idx].values(),
            1e-10,
        );
    }

    let mut fresh_vol = Volume::new();
    fresh_vol.sync(&store);
    assert_opt_slices_close(vol.values(), fresh_vol.values(), 1e-10);
}

#[test]
fn indicator_manager_sync_all_into_reuses_scratch_and_preserves_ids() {
    let mut store = store_from_closes(&[1.0, 2.0, 3.0, 4.0, 5.0]);
    let mut manager = IndicatorManager::new();
    let id1 = manager.add(Box::new(Sma::new(2).unwrap()));
    let id2 = manager.add(Box::new(Ema::new(3).unwrap()));
    assert_eq!(manager.len(), 2);

    let mut scratch = Vec::with_capacity(4);
    manager.sync_all_into(&store, &mut scratch);
    assert_eq!(
        scratch,
        vec![
            (id1, IndicatorUpdate::Rebuilt),
            (id2, IndicatorUpdate::Rebuilt)
        ]
    );
    let ptr = scratch.as_ptr();
    store.try_append(bar(5 * 60, 6.0)).unwrap();
    manager.sync_all_into(&store, &mut scratch);
    assert_eq!(scratch.as_ptr(), ptr);
    assert_eq!(
        scratch,
        vec![
            (id1, IndicatorUpdate::Appended),
            (id2, IndicatorUpdate::Appended)
        ]
    );

    assert!(manager.remove(id1).is_some());
    assert!(manager.get_by_id(id1).is_none());
    assert!(manager.get_by_id(id2).is_some());
    manager.clear();
    assert!(manager.is_empty());
}

#[test]
fn try_sync_plot_to_value_series_self_heals_on_unchanged_and_out_of_order_mismatch() {
    let mut store = store_from_closes(&[10.0, 20.0, 30.0, 40.0]);
    let mut sma = Sma::new(2).unwrap();
    let u0 = sma.sync(&store);
    let mut series = ValueSeries::new();
    assert!(try_sync_plot_to_value_series(&sma.plots()[0], &store, u0, &mut series).unwrap());
    assert_eq!(series.len(), 4);

    // Aligned Unchanged is a no-op.
    let u1 = sma.sync(&store);
    assert_eq!(u1, IndicatorUpdate::Unchanged);
    assert!(!try_sync_plot_to_value_series(&sma.plots()[0], &store, u1, &mut series).unwrap());

    // Tamper with target series -> Unchanged must detect mismatch and self-heal!
    series.try_replace_all(&[(0, Some(999.0))]).unwrap();
    assert!(
        try_sync_plot_to_value_series(
            &sma.plots()[0],
            &store,
            IndicatorUpdate::Unchanged,
            &mut series
        )
        .unwrap()
    );
    assert_eq!(series.len(), 4);
    assert_eq!(series.values()[3], Some(35.0));

    // Tamper target with newer timestamp -> Appended triggers OutOfOrder fallback -> heals!
    series.try_replace_all(&[(999_999, Some(1.0))]).unwrap();
    store.try_append(bar(4 * 60, 50.0)).unwrap();
    let u2 = sma.sync(&store);
    assert_eq!(u2, IndicatorUpdate::Appended);
    assert!(try_sync_plot_to_value_series(&sma.plots()[0], &store, u2, &mut series).unwrap());
    assert_eq!(series.len(), 5);
    assert_eq!(series.values()[4], Some(45.0));
}

#[test]
#[ignore = "performance smoke test; run in release with --ignored --nocapture"]
fn indicator_tail_and_rebuild_hot_path_performance() {
    let bars: Vec<Bar> = (0..10_000)
        .map(|i| {
            let close = 100.0 + (i as f64 * 0.01).sin() * 10.0;
            bar(i as i64 * 60, close)
        })
        .collect();
    let mut store = BarStore::new();
    store.try_replace_all(&bars).unwrap();

    let mut manager = IndicatorManager::new();
    manager.add(Box::new(Sma::new(20).unwrap()));
    manager.add(Box::new(Ema::new(20).unwrap()));
    manager.add(Box::new(Rsi::new(14).unwrap()));
    manager.add(Box::new(Atr::new(14).unwrap()));
    manager.add(Box::new(Boll::new(20, 2.0).unwrap()));
    manager.add(Box::new(Volume::new()));
    manager.add(Box::new(Macd::new(12, 26, 9).unwrap()));
    manager.add(Box::new(Kdj::new(9, 3, 3).unwrap()));
    manager.add(Box::new(Vwap::new()));
    manager.add(Box::new(SuperTrend::new(10, 3.0).unwrap()));
    manager.add(Box::new(Ichimoku::standard()));
    manager.add(Box::new(Cci::new(20).unwrap()));
    manager.add(Box::new(Obv::new()));
    manager.add(Box::new(Donchian::new(20).unwrap()));

    let mut scratch = Vec::with_capacity(14);
    let t_rebuild = Instant::now();
    manager.sync_all_into(&store, &mut scratch);
    let rebuild_ms = t_rebuild.elapsed().as_secs_f64() * 1_000.0;

    let t_tail = Instant::now();
    for step in 0..5_000 {
        let last_ts = store.timestamps().last().copied().unwrap();
        let next = bar(last_ts, 105.0 + (step as f64) * 0.001);
        store.try_upsert_last(next).unwrap();
        manager.sync_all_into(&store, &mut scratch);
    }
    let tail_ms = t_tail.elapsed().as_secs_f64() * 1_000.0;
    println!(
        "indicator_tail_and_rebuild_hot_path_performance (14 indicators): 10k rebuild={rebuild_ms:.2}ms, 5k tail updates={tail_ms:.2}ms"
    );
    assert!(
        rebuild_ms < 100.0,
        "10k rebuild too slow: {rebuild_ms:.2}ms"
    );
    assert!(tail_ms < 100.0, "5k tail updates too slow: {tail_ms:.2}ms");
}

#[test]
fn all_six_indicators_upsert_then_append_before_sync_match_full_rebuild() {
    let mut store = store_from_closes(&[10.0, 11.0, 10.5, 12.0, 13.0, 12.5, 14.0, 13.5, 15.0]);
    let mut sma = Sma::new(3).unwrap();
    let mut ema = Ema::new(3).unwrap();
    let mut rsi = Rsi::new(3).unwrap();
    let mut atr = Atr::new(3).unwrap();
    let mut boll = Boll::new(4, 2.0).unwrap();
    let mut vol = Volume::new();

    sma.sync(&store);
    ema.sync(&store);
    rsi.sync(&store);
    atr.sync(&store);
    boll.sync(&store);
    vol.sync(&store);

    // Mutate the tail AND append a new bar before calling sync() once.
    // len increases by 1 while revision increases by 2 -> must rebuild!
    let last_ts = store.timestamps()[store.len() - 1];
    store.try_upsert_last(bar(last_ts, 22.0)).unwrap();
    store.try_append(bar(last_ts + 60, 18.0)).unwrap();

    assert_eq!(sma.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(ema.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(rsi.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(atr.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(boll.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(vol.sync(&store), IndicatorUpdate::Rebuilt);

    // Multiple tail updates + append before one sync().
    let next_ts = last_ts + 60;
    store.try_upsert_last(bar(next_ts, 19.5)).unwrap();
    store.try_upsert_last(bar(next_ts, 14.0)).unwrap();
    store.try_append(bar(next_ts + 60, 16.0)).unwrap();

    assert_eq!(sma.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(ema.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(rsi.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(atr.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(boll.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(vol.sync(&store), IndicatorUpdate::Rebuilt);

    let mut fresh_sma = Sma::new(3).unwrap();
    fresh_sma.sync(&store);
    assert_opt_slices_close(sma.values(), fresh_sma.values(), 1e-10);

    let mut fresh_ema = Ema::new(3).unwrap();
    fresh_ema.sync(&store);
    assert_opt_slices_close(ema.values(), fresh_ema.values(), 1e-10);

    let mut fresh_rsi = Rsi::new(3).unwrap();
    fresh_rsi.sync(&store);
    assert_opt_slices_close(rsi.values(), fresh_rsi.values(), 1e-10);

    let mut fresh_atr = Atr::new(3).unwrap();
    fresh_atr.sync(&store);
    assert_opt_slices_close(atr.values(), fresh_atr.values(), 1e-10);

    let mut fresh_boll = Boll::new(4, 2.0).unwrap();
    fresh_boll.sync(&store);
    for idx in 0..3 {
        assert_opt_slices_close(
            boll.plots()[idx].values(),
            fresh_boll.plots()[idx].values(),
            1e-10,
        );
    }

    let mut fresh_vol = Volume::new();
    fresh_vol.sync(&store);
    assert_opt_slices_close(vol.values(), fresh_vol.values(), 1e-10);
}

#[test]
fn indicator_rebuilds_when_switched_to_distinct_bar_store_with_same_counters() {
    let mut store_a = BarStore::new();
    let bars_a: Vec<Bar> = [10.0, 20.0, 30.0, 40.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| bar(i as i64 * 60, c))
        .collect();
    store_a.try_replace_all(&bars_a).unwrap();

    let mut store_b = BarStore::new();
    let bars_b: Vec<Bar> = [100.0, 200.0, 300.0, 400.0]
        .iter()
        .enumerate()
        .map(|(i, &c)| bar(i as i64 * 60, c))
        .collect();
    store_b.try_replace_all(&bars_b).unwrap();

    assert_ne!(store_a.id(), store_b.id());
    assert_eq!(store_a.generation(), store_b.generation());
    assert_eq!(store_a.revision(), store_b.revision());
    assert_eq!(store_a.len(), store_b.len());

    let mut sma = Sma::new(2).unwrap();
    assert_eq!(sma.sync(&store_a), IndicatorUpdate::Rebuilt);
    assert_eq!(sma.values()[3], Some(35.0));

    // Distinct BarStore with identical (generation, revision, len) must rebuild, not return Unchanged.
    assert_eq!(sma.sync(&store_b), IndicatorUpdate::Rebuilt);
    assert_eq!(sma.values()[3], Some(350.0));
}

#[test]
fn macd_incremental_seed_edge_cases_and_prepend_match_full_rebuild() {
    for (fast, slow, signal) in [(3, 6, 3), (1, 2, 1), (2, 5, 1)] {
        let mut store = BarStore::new();
        let mut inc = Macd::new(fast, slow, signal).unwrap();
        assert_eq!(inc.name(), "MACD");
        assert_eq!(inc.plots()[0].id(), "histogram");
        assert_eq!(inc.plots()[0].kind(), IndicatorPlotKind::Histogram);
        assert_eq!(inc.plots()[0].value_constraint(), ValueConstraint::Any);
        assert_eq!(inc.plots()[1].id(), "macd");
        assert_eq!(inc.plots()[2].id(), "signal");

        let prices = [
            100.0, 102.0, 101.0, 103.5, 102.2, 105.0, 104.1, 106.3, 103.0, 102.5, 104.8, 107.2,
            106.0, 108.5,
        ];
        for (i, &c) in prices.iter().enumerate() {
            let ts = (i as i64 + 10) * 60;
            store.try_append(bar(ts, c)).unwrap();
            let upd = inc.sync(&store);
            if i == 0 {
                assert_eq!(upd, IndicatorUpdate::Rebuilt);
            } else {
                assert_eq!(upd, IndicatorUpdate::Appended);
            }
            // Repeated live tail upserts on every bar (including warm-up and seed bars).
            for delta in [0.9, -1.4, 0.35] {
                store.try_upsert_last(bar(ts, c + delta)).unwrap();
                assert_eq!(inc.sync(&store), IndicatorUpdate::UpdatedLast);
                let mut fresh = Macd::new(fast, slow, signal).unwrap();
                assert_eq!(fresh.sync(&store), IndicatorUpdate::Rebuilt);
                for p in 0..3 {
                    assert_opt_slices_close(
                        inc.plots()[p].values(),
                        fresh.plots()[p].values(),
                        1e-11,
                    );
                }
            }
        }

        // Prepend forces full rebuild matching a fresh instance.
        store
            .try_prepend_bars(&[bar(0, 99.0), bar(60, 99.5), bar(120, 100.2)])
            .unwrap();
        assert_eq!(inc.sync(&store), IndicatorUpdate::Rebuilt);
        let mut fresh = Macd::new(fast, slow, signal).unwrap();
        fresh.sync(&store);
        for p in 0..3 {
            assert_opt_slices_close(inc.plots()[p].values(), fresh.plots()[p].values(), 1e-11);
        }
    }
}

#[test]
fn kdj_flat_window_incremental_upserts_and_prepend_match_full_rebuild() {
    let mut store = BarStore::new();
    let mut inc = Kdj::new(3, 3, 3).unwrap();
    assert_eq!(inc.name(), "KDJ");
    assert_eq!(inc.plots()[0].id(), "k");
    assert_eq!(inc.plots()[1].id(), "d");
    assert_eq!(inc.plots()[2].id(), "j");

    // First 4 bars are completely flat (high == low == close) -> RSV must be 50.0.
    for i in 0..4 {
        store
            .try_append(Bar::new((i + 10) * 60, 100.0, 100.0, 100.0, 100.0, 50.0).unwrap())
            .unwrap();
        let _ = inc.sync(&store);
    }
    assert_eq!(inc.plot("k").unwrap().values()[0], None);
    assert_eq!(inc.plot("k").unwrap().values()[1], None);
    assert_eq!(inc.plot("k").unwrap().values()[2], Some(50.0));
    assert_eq!(inc.plot("d").unwrap().values()[2], Some(50.0));
    assert_eq!(inc.plot("j").unwrap().values()[2], Some(50.0));

    // Varying bars with repeated tail upserts.
    let closes = [101.0, 104.0, 99.5, 103.0, 106.5, 102.0, 100.0];
    for (offset, &c) in closes.iter().enumerate() {
        let ts = (14 + offset as i64) * 60;
        store
            .try_append(Bar::new(ts, c, c + 1.5, c - 1.2, c, 80.0).unwrap())
            .unwrap();
        assert_eq!(inc.sync(&store), IndicatorUpdate::Appended);
        for delta in [1.1, -2.0, 0.4] {
            let next_c = c + delta;
            store
                .try_upsert_last(
                    Bar::new(
                        ts,
                        c,
                        next_c.max(c) + 2.0,
                        next_c.min(c) - 1.5,
                        next_c,
                        95.0,
                    )
                    .unwrap(),
                )
                .unwrap();
            assert_eq!(inc.sync(&store), IndicatorUpdate::UpdatedLast);
            let mut fresh = Kdj::new(3, 3, 3).unwrap();
            fresh.sync(&store);
            for p in 0..3 {
                assert_opt_slices_close(inc.plots()[p].values(), fresh.plots()[p].values(), 1e-11);
            }
        }
    }

    store
        .try_prepend_bars(&[bar(0, 98.0), bar(60, 99.0)])
        .unwrap();
    assert_eq!(inc.sync(&store), IndicatorUpdate::Rebuilt);
    let mut fresh = Kdj::new(3, 3, 3).unwrap();
    fresh.sync(&store);
    for p in 0..3 {
        assert_opt_slices_close(inc.plots()[p].values(), fresh.plots()[p].values(), 1e-11);
    }
}

#[test]
fn vwap_cumulative_periodic_reset_zero_volume_and_prepend_match_full_rebuild() {
    // Cumulative with zero-volume start and repeated upsert on bar 0.
    let mut cum_store = BarStore::new();
    let mut cum = Vwap::new();
    assert_eq!(cum.reset_interval_ms(), None);
    cum_store
        .try_append(Bar::new(0, 10.0, 10.0, 10.0, 10.0, 0.0).unwrap())
        .unwrap();
    assert_eq!(cum.sync(&cum_store), IndicatorUpdate::Rebuilt);
    assert_eq!(cum.plot("vwap").unwrap().values()[0], None);

    cum_store
        .try_upsert_last(Bar::new(0, 10.0, 12.0, 8.0, 10.0, 100.0).unwrap())
        .unwrap();
    assert_eq!(cum.sync(&cum_store), IndicatorUpdate::UpdatedLast);
    assert_eq!(cum.plot("vwap").unwrap().values()[0], Some(10.0));

    // Zero-volume bar after positive volume preserves prior VWAP.
    cum_store
        .try_append(Bar::new(60_000, 50.0, 50.0, 50.0, 50.0, 0.0).unwrap())
        .unwrap();
    assert_eq!(cum.sync(&cum_store), IndicatorUpdate::Appended);
    assert_eq!(cum.plot("vwap").unwrap().values()[1], Some(10.0));

    // Periodic reset every 3_600_000 ms (1 hour) across bucket boundary with repeated upserts.
    let mut store = BarStore::new();
    let mut reset = Vwap::try_with_reset_interval(3_600_000).unwrap();
    assert_eq!(reset.reset_interval_ms(), Some(3_600_000));
    let samples = [
        (3_000_000, 10.0, 12.0, 8.0, 10.0, 100.0),
        (3_300_000, 12.0, 14.0, 10.0, 12.0, 300.0), // same bucket: (10*100 + 12*300)/400 = 11.5
        (3_600_000, 20.0, 22.0, 18.0, 20.0, 50.0),  // new bucket resets -> 20.0
        (3_900_000, 22.0, 26.0, 22.0, 24.0, 50.0),  // typical=24.0 -> (20+24)/2 = 22.0
    ];
    for &(ts, o, h, l, c, v) in &samples {
        store
            .try_append(Bar::new(ts, o, h, l, c, v).unwrap())
            .unwrap();
        let _ = reset.sync(&store);
        store
            .try_upsert_last(Bar::new(ts, o, h + 1.0, l, c + 0.5, v + 20.0).unwrap())
            .unwrap();
        assert_eq!(reset.sync(&store), IndicatorUpdate::UpdatedLast);
        let mut fresh = Vwap::try_with_reset_interval(3_600_000).unwrap();
        fresh.sync(&store);
        assert_opt_slices_close(
            reset.plot("vwap").unwrap().values(),
            fresh.plot("vwap").unwrap().values(),
            1e-11,
        );
    }

    // Verify reset occurred cleanly on exact bucket boundary.
    let mut check_store = BarStore::new();
    for &(ts, o, h, l, c, v) in &samples {
        check_store
            .try_append(Bar::new(ts, o, h, l, c, v).unwrap())
            .unwrap();
    }
    let mut check = Vwap::try_with_reset_interval(3_600_000).unwrap();
    check.sync(&check_store);
    assert_opt_slices_close(
        check.plot("vwap").unwrap().values(),
        &[Some(10.0), Some(11.5), Some(20.0), Some(22.0)],
        1e-11,
    );

    // Prepend triggers full rebuild.
    store
        .try_prepend_bars(&[Bar::new(2_400_000, 9.0, 10.0, 8.0, 9.0, 100.0).unwrap()])
        .unwrap();
    assert_eq!(reset.sync(&store), IndicatorUpdate::Rebuilt);
    let mut fresh = Vwap::try_with_reset_interval(3_600_000).unwrap();
    fresh.sync(&store);
    assert_opt_slices_close(
        reset.plot("vwap").unwrap().values(),
        fresh.plot("vwap").unwrap().values(),
        1e-11,
    );
}

#[test]
fn five_new_indicators_numerical_references_edge_cases_and_full_lifecycle_parity() {
    let assert_all_match =
        |store: &BarStore, st: &SuperTrend, ich: &Ichimoku, cci: &Cci, obv: &Obv, dc: &Donchian| {
            let mut f_st = SuperTrend::new(st.period(), st.multiplier()).unwrap();
            let mut f_ich = Ichimoku::new(
                ich.conversion_period(),
                ich.base_period(),
                ich.span_b_period(),
                ich.displacement(),
            )
            .unwrap();
            let mut f_cci = Cci::new(cci.period()).unwrap();
            let mut f_obv = Obv::new();
            let mut f_dc = Donchian::new(dc.period()).unwrap();

            f_st.sync(store);
            f_ich.sync(store);
            f_cci.sync(store);
            f_obv.sync(store);
            f_dc.sync(store);

            for p in 0..3 {
                assert_opt_slices_close(st.plots()[p].values(), f_st.plots()[p].values(), 1e-11);
            }
            for p in 0..5 {
                assert_opt_slices_close(ich.plots()[p].values(), f_ich.plots()[p].values(), 1e-11);
            }
            assert_opt_slices_close(cci.plots()[0].values(), f_cci.plots()[0].values(), 1e-11);
            assert_opt_slices_close(obv.plots()[0].values(), f_obv.plots()[0].values(), 1e-11);
            for p in 0..3 {
                assert_opt_slices_close(dc.plots()[p].values(), f_dc.plots()[p].values(), 1e-11);
            }
        };

    // 1. Exact numerical reference tests: flat window + zero volume + hand-verified formulas.
    let mut ref_store = BarStore::new();
    let ref_bars = [
        Bar::new(0, 10.0, 10.0, 10.0, 10.0, 0.0).unwrap(),
        Bar::new(1, 10.0, 10.0, 10.0, 10.0, 50.0).unwrap(),
        Bar::new(2, 10.0, 10.0, 10.0, 10.0, 100.0).unwrap(), // flat window -> CCI = 0.0, OBV = 0.0
        Bar::new(3, 10.0, 16.0, 10.0, 13.0, 200.0).unwrap(), // close up -> OBV = 200.0
        Bar::new(4, 13.0, 14.0, 8.0, 11.0, 150.0).unwrap(),  // close down -> OBV = 50.0
        Bar::new(5, 11.0, 13.0, 9.0, 11.0, 90.0).unwrap(),   // close equal -> OBV = 50.0
    ];
    ref_store.try_replace_all(&ref_bars).unwrap();

    let mut obv_ref = Obv::new();
    obv_ref.sync(&ref_store);
    assert_opt_slices_close(
        obv_ref.values(),
        &[
            Some(0.0),
            Some(0.0),
            Some(0.0),
            Some(200.0),
            Some(50.0),
            Some(50.0),
        ],
        1e-12,
    );

    let mut cci_ref = Cci::new(3).unwrap();
    cci_ref.sync(&ref_store);
    assert_eq!(cci_ref.values()[0], None);
    assert_eq!(cci_ref.values()[1], None);
    assert_eq!(cci_ref.values()[2], Some(0.0)); // flat window mean_dev == 0 -> 0.0
    // Index 3: tp = [10, 10, 13], mean = 11, mean_dev = (1+1+2)/3 = 4/3, cci = 2 / (0.015 * 4/3) = 100.0
    assert!((cci_ref.values()[3].unwrap() - 100.0).abs() < 1e-11);

    let mut dc_ref = Donchian::new(3).unwrap();
    dc_ref.sync(&ref_store);
    assert_eq!(dc_ref.plot("upper").unwrap().values()[1], None);
    assert_eq!(dc_ref.plot("upper").unwrap().values()[3], Some(16.0));
    assert_eq!(dc_ref.plot("lower").unwrap().values()[3], Some(10.0));
    assert_eq!(dc_ref.plot("middle").unwrap().values()[3], Some(13.0));
    assert_eq!(dc_ref.plot("upper").unwrap().values()[4], Some(16.0));
    assert_eq!(dc_ref.plot("lower").unwrap().values()[4], Some(8.0));
    assert_eq!(dc_ref.plot("middle").unwrap().values()[4], Some(12.0));

    // Standard Ichimoku defaults.
    let std_ich = Ichimoku::standard();
    assert_eq!(std_ich.conversion_period(), 9);
    assert_eq!(std_ich.base_period(), 26);
    assert_eq!(std_ich.span_b_period(), 52);
    assert_eq!(std_ich.displacement(), 26);

    // 2. SuperTrend trend-flip verification (sharp rally then sharp crash).
    let mut flip_store = BarStore::new();
    let flip_closes = [
        100.0, 101.0, 102.0, 104.0, 107.0, 110.0, 108.0, 100.0, 92.0, 88.0, 96.0, 106.0,
    ];
    for (i, &c) in flip_closes.iter().enumerate() {
        flip_store
            .try_append(Bar::new(i as i64 * 1000, c, c + 1.5, c - 1.5, c, 100.0).unwrap())
            .unwrap();
    }
    let mut st_flip = SuperTrend::new(3, 1.5).unwrap();
    st_flip.sync(&flip_store);
    let has_up = st_flip
        .plot("up")
        .unwrap()
        .values()
        .iter()
        .any(|v| v.is_some());
    let has_down = st_flip
        .plot("down")
        .unwrap()
        .values()
        .iter()
        .any(|v| v.is_some());
    assert!(
        has_up && has_down,
        "expected both uptrend and downtrend segments"
    );
    for i in 0..flip_store.len() {
        let st_v = st_flip.plot("supertrend").unwrap().values()[i];
        let up_v = st_flip.plot("up").unwrap().values()[i];
        let dn_v = st_flip.plot("down").unwrap().values()[i];
        if i + 1 < 3 {
            assert_eq!((st_v, up_v, dn_v), (None, None, None));
        } else {
            assert!(up_v.is_some() ^ dn_v.is_some());
            assert_eq!(st_v, up_v.or(dn_v));
        }
    }

    // 3. Full incremental-vs-rebuild parity lifecycle across all 5 indicators.
    let mut store = BarStore::new();
    let mut st = SuperTrend::new(3, 2.0).unwrap();
    let mut ich = Ichimoku::new(3, 4, 5, 2).unwrap();
    let mut cci = Cci::new(3).unwrap();
    let mut obv = Obv::new();
    let mut dc = Donchian::new(3).unwrap();

    let prices = [
        100.0, 102.0, 101.0, 105.0, 108.0, 103.0, 97.0, 94.0, 99.0, 106.0, 111.0, 109.0,
    ];
    for (i, &c) in prices.iter().enumerate() {
        let ts = (20 + i as i64) * 500;
        store
            .try_append(
                Bar::new(ts, c, c + 2.0, c - 1.5, c + 0.3, 100.0 + i as f64 * 10.0).unwrap(),
            )
            .unwrap();
        let st_u = st.sync(&store);
        let ich_u = ich.sync(&store);
        let cci_u = cci.sync(&store);
        let obv_u = obv.sync(&store);
        let dc_u = dc.sync(&store);

        if i == 0 {
            assert_eq!(st_u, IndicatorUpdate::Rebuilt);
            assert_eq!(ich_u, IndicatorUpdate::Rebuilt);
        } else {
            assert_eq!(st_u, IndicatorUpdate::Appended);
            assert_eq!(cci_u, IndicatorUpdate::Appended);
            assert_eq!(obv_u, IndicatorUpdate::Appended);
            assert_eq!(dc_u, IndicatorUpdate::Appended);
            // Ichimoku must return Rebuilt whenever len > displacement (2) so chikou updates!
            let expected_ich = if store.len() > 2 {
                IndicatorUpdate::Rebuilt
            } else {
                IndicatorUpdate::Appended
            };
            assert_eq!(ich_u, expected_ich);
        }
        assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

        // Repeated tail upserts mutating high, low, close, and volume.
        for (d_h, d_l, d_c, d_v) in [
            (4.0, -0.5, 2.5, 250.0),
            (0.5, -5.0, -3.5, 40.0),
            (1.5, -1.5, 0.0, 180.0),
        ] {
            store
                .try_upsert_last(
                    Bar::new(
                        ts,
                        c,
                        c.max(c + d_c) + d_h,
                        c.min(c + d_c) + d_l,
                        c + d_c,
                        d_v,
                    )
                    .unwrap(),
                )
                .unwrap();
            assert_eq!(st.sync(&store), IndicatorUpdate::UpdatedLast);
            let ich_upd = ich.sync(&store);
            let expected_ich = if store.len() > 2 {
                IndicatorUpdate::Rebuilt
            } else {
                IndicatorUpdate::UpdatedLast
            };
            assert_eq!(ich_upd, expected_ich);
            assert_eq!(cci.sync(&store), IndicatorUpdate::UpdatedLast);
            assert_eq!(obv.sync(&store), IndicatorUpdate::UpdatedLast);
            assert_eq!(dc.sync(&store), IndicatorUpdate::UpdatedLast);
            assert_all_match(&store, &st, &ich, &cci, &obv, &dc);
        }
    }

    // Check chikou exact alignment.
    let closes = store.closes();
    for i in 0..store.len() {
        assert_eq!(
            ich.plot("chikou").unwrap().values()[i],
            closes.get(i + 2).copied()
        );
    }

    // try_append_bars
    let last_ts = *store.timestamps().last().unwrap();
    store
        .try_append_bars(&[
            Bar::new(last_ts + 500, 108.0, 110.0, 106.0, 107.0, 300.0).unwrap(),
            Bar::new(last_ts + 1000, 107.0, 112.0, 107.0, 111.0, 400.0).unwrap(),
        ])
        .unwrap();
    assert_eq!(st.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(ich.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(cci.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(obv.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(dc.sync(&store), IndicatorUpdate::Rebuilt);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

    // try_prepend_bars
    store
        .try_prepend_bars(&[
            Bar::new(0, 95.0, 96.0, 94.0, 95.5, 120.0).unwrap(),
            Bar::new(500, 95.5, 98.0, 95.0, 97.5, 140.0).unwrap(),
        ])
        .unwrap();
    assert_eq!(st.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(ich.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(cci.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(obv.sync(&store), IndicatorUpdate::Rebuilt);
    assert_eq!(dc.sync(&store), IndicatorUpdate::Rebuilt);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

    // pop
    let _ = store.pop();
    st.sync(&store);
    ich.sync(&store);
    cci.sync(&store);
    obv.sync(&store);
    dc.sync(&store);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

    // truncate
    store.truncate(7);
    st.sync(&store);
    ich.sync(&store);
    cci.sync(&store);
    obv.sync(&store);
    dc.sync(&store);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

    // try_replace_all
    store.try_replace_all(&ref_bars).unwrap();
    st.sync(&store);
    ich.sync(&store);
    cci.sync(&store);
    obv.sync(&store);
    dc.sync(&store);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);

    // clear
    store.clear();
    st.sync(&store);
    ich.sync(&store);
    cci.sync(&store);
    obv.sync(&store);
    dc.sync(&store);
    assert_all_match(&store, &st, &ich, &cci, &obv, &dc);
    assert!(st.values().is_empty());
    assert!(ich.values().is_empty());
    assert!(cci.values().is_empty());
    assert!(obv.values().is_empty());
    assert!(dc.values().is_empty());
}

fn assert_opt_slices_bits_eq(a: &[Option<f64>], b: &[Option<f64>], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}: length mismatch");
    for (idx, (lhs, rhs)) in a.iter().zip(b.iter()).enumerate() {
        match (lhs, rhs) {
            (None, None) => {}
            (Some(l), Some(r)) => assert_eq!(
                l.to_bits(),
                r.to_bits(),
                "{label}: bit mismatch at index {idx}: left={l} ({:#x}), right={r} ({:#x})",
                l.to_bits(),
                r.to_bits(),
            ),
            _ => panic!("{label}: mismatch at index {idx}: left={lhs:?}, right={rhs:?}"),
        }
    }
}

fn assert_indicator_bits_match_fresh(
    store: &BarStore,
    actual: &dyn Indicator,
    fresh: &mut dyn Indicator,
) {
    fresh.sync(store);
    assert_eq!(
        actual.plots().len(),
        fresh.plots().len(),
        "{}: plot count mismatch",
        actual.name()
    );
    for (act, exp) in actual.plots().iter().zip(fresh.plots().iter()) {
        assert_eq!(act.id(), exp.id());
        assert_opt_slices_bits_eq(
            act.values(),
            exp.values(),
            &format!("{}.{}", actual.name(), act.id()),
        );
    }
}

#[test]
fn v02_indicators_and_derived_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<StochRsi>();
    assert_send::<Adx>();
    assert_send::<ParabolicSar>();
    assert_send::<KeltnerChannel>();
    assert_send::<WilliamsR>();
    assert_send::<DerivedIndicator>();
    assert_send::<SmoothingMethod>();
}

#[test]
fn v02_constructor_and_helper_validation() {
    // StochRsi
    for args in [(0, 3, 3, 3), (3, 0, 3, 3), (3, 3, 0, 3), (3, 3, 3, 0)] {
        assert_eq!(
            StochRsi::try_new(args.0, args.1, args.2, args.3).unwrap_err(),
            IndicatorError::InvalidPeriod { period: 0 }
        );
    }
    let stoch = StochRsi::try_new(14, 10, 3, 5).unwrap();
    assert_eq!(
        (
            stoch.rsi_period(),
            stoch.stoch_period(),
            stoch.k_smooth(),
            stoch.d_smooth()
        ),
        (14, 10, 3, 5)
    );

    // Adx
    assert_eq!(
        Adx::try_new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(Adx::try_new(14).unwrap().period(), 14);

    // ParabolicSar
    for (step, max_step, expected_field) in [
        (0.0, 0.2, "step"),
        (-0.02, 0.2, "step"),
        (f64::NAN, 0.2, "step"),
        (f64::INFINITY, 0.2, "step"),
        (0.02, 0.0, "max_step"),
        (0.02, -0.2, "max_step"),
        (0.02, f64::NAN, "max_step"),
        (0.02, f64::INFINITY, "max_step"),
        (0.3, 0.2, "step"),
    ] {
        match ParabolicSar::try_new(step, max_step).unwrap_err() {
            IndicatorError::InvalidParameter { field, .. } => {
                assert_eq!(field, expected_field, "step={step}, max_step={max_step}");
            }
            other => panic!("unexpected error for ({step}, {max_step}): {other:?}"),
        }
    }
    let psar = ParabolicSar::try_new(0.02, 0.2).unwrap();
    assert_eq!((psar.step(), psar.max_step()), (0.02, 0.2));
    // step == max_step is allowed.
    let psar_eq = ParabolicSar::try_new(0.2, 0.2).unwrap();
    assert_eq!((psar_eq.step(), psar_eq.max_step()), (0.2, 0.2));

    // KeltnerChannel
    assert_eq!(
        KeltnerChannel::try_new(0, 10, 2.0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        KeltnerChannel::try_new(20, 0, 2.0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    for bad_mult in [0.0, -1.5, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            KeltnerChannel::try_new(20, 10, bad_mult),
            Err(IndicatorError::InvalidParameter {
                field: "multiplier",
                ..
            })
        ));
    }
    let kc = KeltnerChannel::try_new(20, 10, 1.5).unwrap();
    assert_eq!(
        (kc.ema_period(), kc.atr_period(), kc.multiplier()),
        (20, 10, 1.5)
    );

    // WilliamsR
    assert_eq!(
        WilliamsR::try_new(0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(WilliamsR::try_new(14).unwrap().period(), 14);

    // Derived helpers and DerivedIndicator
    assert_eq!(
        try_sma_series(&[Some(1.0)], 0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert_eq!(
        try_ema_series(&[Some(1.0)], 0).unwrap_err(),
        IndicatorError::InvalidPeriod { period: 0 }
    );
    assert!(matches!(
        DerivedIndicator::try_new(
            Box::new(Rsi::new(14).unwrap()),
            "rsi",
            SmoothingMethod::Sma,
            0
        ),
        Err(IndicatorError::InvalidPeriod { period: 0 })
    ));
    match DerivedIndicator::try_new(
        Box::new(Rsi::new(14).unwrap()),
        "missing_plot",
        SmoothingMethod::Ema,
        9,
    ) {
        Err(IndicatorError::PlotNotFound { plot_id }) => assert_eq!(plot_id, "missing_plot"),
        Ok(_) => panic!("expected PlotNotFound error"),
        Err(other) => panic!("unexpected error: {other:?}"),
    }
    let derived = DerivedIndicator::try_new(
        Box::new(Rsi::new(14).unwrap()),
        "rsi",
        SmoothingMethod::Sma,
        9,
    )
    .unwrap();
    assert_eq!(derived.method(), SmoothingMethod::Sma);
    assert_eq!(derived.period(), 9);
    assert_eq!(derived.source_plot_id(), "rsi");
    assert_eq!(derived.source().name(), "RSI");
    assert_eq!(
        derived.plot("smoothed").unwrap().title(),
        "SMA(9) of RSI(14)"
    );
}

#[test]
fn stoch_rsi_reference_and_flat_window() {
    // 1. Flat prices -> RSI stays constant at 50.0 -> max == min -> raw_stoch == 0.0 -> %K == %D == 0.0.
    let flat = store_from_closes(&[100.0; 10]);
    let mut stoch_flat = StochRsi::try_new(2, 2, 2, 2).unwrap();
    stoch_flat.sync(&flat);
    assert_eq!(
        stoch_flat.plot("k").unwrap().values()[..4],
        [None, None, None, None]
    );
    assert_eq!(stoch_flat.plot("k").unwrap().values()[4], Some(0.0));
    assert_eq!(stoch_flat.plot("d").unwrap().values()[4], None);
    assert_eq!(stoch_flat.plot("d").unwrap().values()[5], Some(0.0));

    // 2. Varying prices -> compare against standalone Rsi + hand formula.
    let closes = [100.0, 102.0, 101.0, 103.0, 100.0, 99.0, 104.0, 106.0, 105.0];
    let store = store_from_closes(&closes);
    let mut rsi = Rsi::new(2).unwrap();
    rsi.sync(&store);
    let rv = rsi.values();
    let mut raw = Vec::new();
    for i in 0..closes.len() {
        if i < 3 {
            raw.push(None);
        } else {
            let r0 = rv[i - 1].unwrap();
            let r1 = rv[i].unwrap();
            let mn = r0.min(r1);
            let mx = r0.max(r1);
            raw.push(Some(if mx == mn {
                0.0
            } else {
                (r1 - mn) / (mx - mn) * 100.0
            }));
        }
    }
    let expected_k = try_sma_series(&raw, 2).unwrap();
    let expected_d = try_sma_series(&expected_k, 2).unwrap();

    let mut stoch = StochRsi::try_new(2, 2, 2, 2).unwrap();
    stoch.sync(&store);
    assert_opt_slices_bits_eq(stoch.plot("k").unwrap().values(), &expected_k, "stoch_k");
    assert_opt_slices_bits_eq(stoch.plot("d").unwrap().values(), &expected_d, "stoch_d");
    for v in stoch
        .plot("k")
        .unwrap()
        .values()
        .iter()
        .chain(stoch.plot("d").unwrap().values().iter())
        .flatten()
    {
        assert!((0.0..=100.0).contains(v), "StochRSI out of range: {v}");
    }
}

#[test]
fn adx_reference_flat_and_period_one() {
    // 1. Flat bars (TR == 0, +DM == 0, -DM == 0) -> ADX, +DI, -DI all 0.0 after warm-up.
    let mut flat_store = BarStore::new();
    for i in 0..10 {
        flat_store
            .try_append(Bar::new(i * 1000, 50.0, 50.0, 50.0, 50.0, 10.0).unwrap())
            .unwrap();
    }
    let mut adx_flat = Adx::try_new(3).unwrap();
    adx_flat.sync(&flat_store);
    assert_eq!(adx_flat.plot("plus_di").unwrap().values()[2], None);
    assert_eq!(adx_flat.plot("plus_di").unwrap().values()[3], Some(0.0));
    assert_eq!(adx_flat.plot("minus_di").unwrap().values()[3], Some(0.0));
    assert_eq!(adx_flat.plot("adx").unwrap().values()[4], None);
    assert_eq!(adx_flat.plot("adx").unwrap().values()[5], Some(0.0));

    // 2. Hand-calculated ADX(2):
    // bar 0: H=10, L=8, C=9
    // bar 1: H=12, L=9, C=11 -> TR=3, +DM=2, -DM=0
    // bar 2: H=13, L=10, C=12 -> TR=3, +DM=1, -DM=0
    //   at i=2: smooth_tr=6, smooth_+dm=3, smooth_-dm=0 -> +DI=50, -DI=0, DX=100
    // bar 3: H=12, L=8, C=9 -> TR=max(4,0,4)=4, up=-1, down=2 -> +DM=0, -DM=2
    //   at i=3: smooth_tr=6-3+4=7, smooth_+dm=3-1.5+0=1.5, smooth_-dm=0-0+2=2
    //           +DI=100*1.5/7, -DI=100*2/7, DX=100*0.5/3.5=100/7
    //           ADX=(100 + 100/7)/2 = 400/7
    // bar 4: H=11, L=7, C=8 -> TR=max(4,2,2)=4, up=-1, down=1 -> +DM=0, -DM=1
    //   at i=4: smooth_tr=7-3.5+4=7.5, smooth_+dm=1.5-0.75+0=0.75, smooth_-dm=2-1+1=2
    //           +DI=10, -DI=100*2/7.5, DX=100*(2/7.5-0.1)/(2/7.5+0.1)=100*(1.25/2.75)
    let bars = [
        Bar::new(0, 9.0, 10.0, 8.0, 9.0, 1.0).unwrap(),
        Bar::new(1, 10.0, 12.0, 9.0, 11.0, 1.0).unwrap(),
        Bar::new(2, 11.0, 13.0, 10.0, 12.0, 1.0).unwrap(),
        Bar::new(3, 12.0, 12.0, 8.0, 9.0, 1.0).unwrap(),
        Bar::new(4, 9.0, 11.0, 7.0, 8.0, 1.0).unwrap(),
    ];
    let mut store = BarStore::new();
    store.try_replace_all(&bars).unwrap();
    let mut adx = Adx::try_new(2).unwrap();
    adx.sync(&store);

    let dx3 = 100.0_f64 * ((100.0_f64 * 1.5 / 7.0) - (100.0_f64 * 2.0 / 7.0)).abs()
        / ((100.0_f64 * 1.5 / 7.0) + (100.0_f64 * 2.0 / 7.0));
    let adx3 = (100.0_f64 + dx3) * 0.5;
    let pdi4 = 100.0_f64 * (0.75 / 7.5);
    let mdi4 = 100.0_f64 * (2.0 / 7.5);
    let dx4 = 100.0_f64 * (pdi4 - mdi4).abs() / (pdi4 + mdi4);
    let adx4 = (adx3 + dx4) * 0.5;

    assert_opt_slices_close(
        adx.plot("plus_di").unwrap().values(),
        &[None, None, Some(50.0), Some(100.0 * 1.5 / 7.0), Some(pdi4)],
        1e-12,
    );
    assert_opt_slices_close(
        adx.plot("minus_di").unwrap().values(),
        &[None, None, Some(0.0), Some(100.0 * 2.0 / 7.0), Some(mdi4)],
        1e-12,
    );
    assert_opt_slices_close(
        adx.plot("adx").unwrap().values(),
        &[None, None, None, Some(adx3), Some(adx4)],
        1e-12,
    );

    // 3. period == 1 emits +DI, -DI, and ADX starting at index 1 (ADX == DX).
    let mut adx1 = Adx::try_new(1).unwrap();
    adx1.sync(&store);
    assert_eq!(adx1.plot("adx").unwrap().values()[0], None);
    assert!((adx1.plot("plus_di").unwrap().values()[1].unwrap() - 200.0 / 3.0).abs() < 1e-12);
    assert_eq!(adx1.plot("minus_di").unwrap().values()[1], Some(0.0));
    assert_eq!(adx1.plot("adx").unwrap().values()[1], Some(100.0));
}

#[test]
fn parabolic_sar_reference_and_af_cap() {
    let bars = [
        Bar::new(0, 10.0, 12.0, 9.0, 10.0, 1.0).unwrap(),
        Bar::new(1, 10.0, 14.0, 10.0, 13.0, 1.0).unwrap(),
        Bar::new(2, 13.0, 16.0, 12.0, 15.0, 1.0).unwrap(),
        Bar::new(3, 15.0, 18.0, 14.0, 17.0, 1.0).unwrap(),
        Bar::new(4, 17.0, 17.5, 8.0, 8.5, 1.0).unwrap(),
        Bar::new(5, 8.5, 9.0, 7.0, 7.5, 1.0).unwrap(),
    ];
    let mut store = BarStore::new();
    store.try_replace_all(&bars).unwrap();
    let mut psar = ParabolicSar::try_new(0.02, 0.2).unwrap();
    psar.sync(&store);
    assert_opt_slices_close(
        psar.values(),
        &[
            None,
            Some(9.0),
            Some(9.0),
            Some(9.28),
            Some(18.0),
            Some(18.0),
        ],
        1e-12,
    );

    // Initial downtrend (close[1] < close[0]) and reversal to uptrend.
    let down_bars = [
        Bar::new(0, 20.0, 22.0, 19.0, 20.0, 1.0).unwrap(),
        Bar::new(1, 20.0, 20.5, 17.0, 18.0, 1.0).unwrap(),
        Bar::new(2, 18.0, 19.0, 15.0, 16.0, 1.0).unwrap(),
        Bar::new(3, 16.0, 25.0, 14.0, 24.0, 1.0).unwrap(), // outside reversal up (new low 14.0 clamped!)
    ];
    store.try_replace_all(&down_bars).unwrap();
    let mut psar_cap_eq = ParabolicSar::try_new(0.1, 0.1).unwrap();
    psar_cap_eq.sync(&store);
    assert_opt_slices_close(
        psar_cap_eq.values(),
        &[None, Some(22.0), Some(22.0), Some(14.0)],
        1e-12,
    );

    // step < max_step: verify AF increments from 0.05 -> 0.10 -> 0.12 (capped, not 0.15) -> 0.12.
    let rally_bars = [
        Bar::new(0, 10.0, 11.0, 9.0, 10.0, 1.0).unwrap(),
        Bar::new(1, 10.0, 15.0, 10.0, 14.0, 1.0).unwrap(),
        Bar::new(2, 14.0, 20.0, 13.0, 19.0, 1.0).unwrap(),
        Bar::new(3, 19.0, 30.0, 18.0, 29.0, 1.0).unwrap(),
        Bar::new(4, 29.0, 40.0, 28.0, 39.0, 1.0).unwrap(),
        Bar::new(5, 39.0, 50.0, 38.0, 49.0, 1.0).unwrap(),
    ];
    store.try_replace_all(&rally_bars).unwrap();
    let mut psar_cap = ParabolicSar::try_new(0.05, 0.12).unwrap();
    psar_cap.sync(&store);
    assert_opt_slices_close(
        psar_cap.values(),
        &[
            None,
            Some(9.0),
            Some(9.0),
            Some(10.0),
            Some(12.4),
            Some(15.712),
        ],
        1e-12,
    );
}

#[test]
fn keltner_channel_matches_ema_and_atr() {
    let closes = [
        100.0, 101.0, 103.0, 102.0, 105.0, 107.0, 106.0, 104.0, 108.0, 110.0,
    ];
    let store = store_from_closes(&closes);

    // Case 1: ema_period > atr_period
    let mut kc = KeltnerChannel::try_new(5, 3, 2.0).unwrap();
    let mut ema = Ema::new(5).unwrap();
    let mut atr = Atr::new(3).unwrap();
    kc.sync(&store);
    ema.sync(&store);
    atr.sync(&store);
    for i in 0..store.len() {
        let u = kc.plot("upper").unwrap().values()[i];
        let m = kc.plot("middle").unwrap().values()[i];
        let l = kc.plot("lower").unwrap().values()[i];
        if i < 4 {
            assert_eq!((u, m, l), (None, None, None));
        } else {
            let mid = ema.values()[i].unwrap();
            let a = atr.values()[i].unwrap();
            assert_eq!(m.unwrap().to_bits(), mid.to_bits());
            assert_eq!(u.unwrap().to_bits(), (mid + 2.0 * a).to_bits());
            assert_eq!(l.unwrap().to_bits(), (mid - 2.0 * a).to_bits());
        }
    }

    // Case 2: atr_period > ema_period -> all three wait until max(ema, atr) - 1.
    let mut kc2 = KeltnerChannel::try_new(3, 6, 1.5).unwrap();
    kc2.sync(&store);
    for i in 0..5 {
        assert_eq!(kc2.plot("upper").unwrap().values()[i], None);
        assert_eq!(kc2.plot("middle").unwrap().values()[i], None);
        assert_eq!(kc2.plot("lower").unwrap().values()[i], None);
    }
    assert!(kc2.plot("upper").unwrap().values()[5].is_some());
    assert!(kc2.plot("middle").unwrap().values()[5].is_some());
    assert!(kc2.plot("lower").unwrap().values()[5].is_some());
}

#[test]
fn williams_r_reference_and_flat_range() {
    let bars = [
        Bar::new(0, 10.0, 10.0, 10.0, 10.0, 1.0).unwrap(),
        Bar::new(1, 10.0, 10.0, 10.0, 10.0, 1.0).unwrap(),
        Bar::new(2, 10.0, 10.0, 10.0, 10.0, 1.0).unwrap(), // flat window -> 0.0
        Bar::new(3, 10.0, 20.0, 10.0, 20.0, 1.0).unwrap(), // close == hi -> +0.0 (not -0.0)
        Bar::new(4, 20.0, 20.0, 10.0, 10.0, 1.0).unwrap(), // close == lo -> -100.0
        Bar::new(5, 10.0, 20.0, 10.0, 15.0, 1.0).unwrap(), // mid -> -50.0
    ];
    let mut store = BarStore::new();
    store.try_replace_all(&bars).unwrap();
    let mut wr = WilliamsR::try_new(3).unwrap();
    wr.sync(&store);
    let values = wr.values();
    assert_opt_slices_bits_eq(
        values,
        &[None, None, Some(0.0), Some(0.0), Some(-100.0), Some(-50.0)],
        "williams_r",
    );
}

#[test]
fn derived_batch_helpers_handle_gaps_and_non_finite() {
    let series = [
        None,
        None,
        Some(10.0),
        Some(12.0),
        Some(14.0),
        None,
        Some(20.0),
        Some(22.0),
        Some(f64::NAN),
        Some(30.0),
        Some(32.0),
        Some(34.0),
        Some(f64::INFINITY),
        Some(40.0),
        Some(42.0),
        Some(44.0),
    ];
    let sma = try_sma_series(&series, 3).unwrap();
    assert_opt_slices_bits_eq(
        &sma,
        &[
            None,
            None,
            None,
            None,
            Some(12.0),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(32.0),
            None,
            None,
            None,
            Some(42.0),
        ],
        "try_sma_series",
    );

    let ema_input = [
        None,
        Some(10.0),
        Some(11.0),
        Some(12.0),
        Some(20.0),
        Some(f64::NEG_INFINITY),
        Some(30.0),
        Some(33.0),
        Some(36.0),
    ];
    let ema = try_ema_series(&ema_input, 3).unwrap();
    assert_opt_slices_close(
        &ema,
        &[
            None,
            None,
            None,
            Some(11.0),
            Some(15.5),
            None,
            None,
            None,
            Some(33.0),
        ],
        1e-12,
    );
    assert!(try_sma_series(&[], 3).unwrap().is_empty());
    assert!(try_ema_series(&[], 3).unwrap().is_empty());
    assert_eq!(
        try_sma_series(&[Some(5.0), None, Some(f64::NAN), Some(7.0)], 1).unwrap(),
        vec![Some(5.0), None, None, Some(7.0)]
    );
    assert_eq!(
        try_ema_series(&[Some(5.0), None, Some(f64::NAN), Some(7.0)], 1).unwrap(),
        vec![Some(5.0), None, None, Some(7.0)]
    );
}

#[test]
fn v02_indicators_and_derived_incremental_vs_rebuild_bit_parity() {
    type Builder = fn() -> Box<dyn Indicator>;

    let specs: [(&str, Builder, bool); 10] = [
        (
            "stoch_rsi",
            || Box::new(StochRsi::try_new(3, 3, 2, 2).unwrap()),
            false,
        ),
        ("adx", || Box::new(Adx::try_new(3).unwrap()), false),
        (
            "psar",
            || Box::new(ParabolicSar::try_new(0.04, 0.2).unwrap()),
            false,
        ),
        (
            "keltner",
            || Box::new(KeltnerChannel::try_new(4, 3, 2.0).unwrap()),
            false,
        ),
        (
            "williams_r",
            || Box::new(WilliamsR::try_new(4).unwrap()),
            false,
        ),
        (
            "rsi_sma",
            || {
                Box::new(
                    DerivedIndicator::try_new(
                        Box::new(Rsi::new(14).unwrap()),
                        "rsi",
                        SmoothingMethod::Sma,
                        3,
                    )
                    .unwrap(),
                )
            },
            false,
        ),
        (
            "rsi_ema",
            || {
                Box::new(
                    DerivedIndicator::try_new(
                        Box::new(Rsi::new(14).unwrap()),
                        "rsi",
                        SmoothingMethod::Ema,
                        3,
                    )
                    .unwrap(),
                )
            },
            false,
        ),
        (
            "obv_sma",
            || {
                Box::new(
                    DerivedIndicator::try_new(Box::new(Obv::new()), "obv", SmoothingMethod::Sma, 3)
                        .unwrap(),
                )
            },
            false,
        ),
        (
            "obv_ema",
            || {
                Box::new(
                    DerivedIndicator::try_new(Box::new(Obv::new()), "obv", SmoothingMethod::Ema, 3)
                        .unwrap(),
                )
            },
            false,
        ),
        (
            "ich_sma",
            || {
                Box::new(
                    DerivedIndicator::try_new(
                        Box::new(Ichimoku::new(3, 4, 5, 2).unwrap()),
                        "chikou",
                        SmoothingMethod::Sma,
                        2,
                    )
                    .unwrap(),
                )
            },
            true,
        ),
    ];

    let mut instances: Vec<Box<dyn Indicator>> =
        specs.iter().map(|(_, build, _)| build()).collect();

    let assert_all = |store: &BarStore, items: &[Box<dyn Indicator>]| {
        for (ind, (label, build, _)) in items.iter().zip(specs.iter()) {
            let mut fresh = build();
            assert_indicator_bits_match_fresh(store, ind.as_ref(), fresh.as_mut());
            // Check DerivedIndicator against standalone batch helpers bit-for-bit.
            if let Some((src_plot_id, method)) = match *label {
                "rsi_sma" => Some(("rsi", SmoothingMethod::Sma)),
                "rsi_ema" => Some(("rsi", SmoothingMethod::Ema)),
                "obv_sma" => Some(("obv", SmoothingMethod::Sma)),
                "obv_ema" => Some(("obv", SmoothingMethod::Ema)),
                _ => None,
            } {
                let mut fresh_src: Box<dyn Indicator> = if src_plot_id == "rsi" {
                    Box::new(Rsi::new(14).unwrap())
                } else {
                    Box::new(Obv::new())
                };
                fresh_src.sync(store);
                let raw = fresh_src.plot(src_plot_id).unwrap().values();
                let batch = match method {
                    SmoothingMethod::Sma => try_sma_series(raw, 3).unwrap(),
                    SmoothingMethod::Ema => try_ema_series(raw, 3).unwrap(),
                };
                assert_opt_slices_bits_eq(ind.values(), &batch, label);
            }
        }
    };

    let mut store = BarStore::new();

    // Empty sync -> Rebuilt, second empty sync -> Unchanged.
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
    }
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Unchanged);
    }

    // 25 oscillating bars covering RSI(14) warm-up, SMA/EMA seeds, PSAR flips, ADX warm-up.
    let prices = [
        100.0, 102.0, 101.0, 105.0, 108.0, 103.0, 97.0, 94.0, 99.0, 106.0, 111.0, 109.0, 104.0,
        100.0, 102.0, 107.0, 113.0, 118.0, 115.0, 108.0, 102.0, 103.0, 109.0, 114.0, 112.0,
    ];
    for (i, &c) in prices.iter().enumerate() {
        let ts = (50 + i as i64) * 1000;
        store
            .try_append(
                Bar::new(ts, c, c + 2.0, c - 1.5, c + 0.3, 100.0 + i as f64 * 12.0).unwrap(),
            )
            .unwrap();
        for (ind, (label, _, is_ichimoku)) in instances.iter_mut().zip(specs.iter()) {
            let expected = if *is_ichimoku && store.len() > 2 {
                IndicatorUpdate::Rebuilt
            } else {
                IndicatorUpdate::Appended
            };
            assert_eq!(
                ind.sync(&store),
                expected,
                "{label} append at len={}",
                store.len()
            );
        }
        assert_all(&store, &instances);

        // Multiple tail upserts including sharp reversals and flat bars.
        for (d_h, d_l, d_c, d_v) in [
            (4.5, -0.5, 3.0, 260.0),
            (0.5, -6.5, -5.0, 35.0),
            (0.0, 0.0, 0.0, 180.0),
            (1.5, -1.5, 0.2, 140.0),
        ] {
            store
                .try_upsert_last(
                    Bar::new(
                        ts,
                        c,
                        c.max(c + d_c) + d_h,
                        c.min(c + d_c) + d_l,
                        c + d_c,
                        d_v,
                    )
                    .unwrap(),
                )
                .unwrap();
            for (ind, (label, _, is_ichimoku)) in instances.iter_mut().zip(specs.iter()) {
                let expected = if *is_ichimoku && store.len() > 2 {
                    IndicatorUpdate::Rebuilt
                } else {
                    IndicatorUpdate::UpdatedLast
                };
                assert_eq!(
                    ind.sync(&store),
                    expected,
                    "{label} upsert at len={}",
                    store.len()
                );
            }
            assert_all(&store, &instances);
        }
    }

    // Batch append -> Rebuilt.
    let last_ts = *store.timestamps().last().unwrap();
    store
        .try_append_bars(&[
            Bar::new(last_ts + 1000, 112.0, 115.0, 110.0, 114.0, 310.0).unwrap(),
            Bar::new(last_ts + 2000, 114.0, 116.0, 109.0, 110.0, 420.0).unwrap(),
        ])
        .unwrap();
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
    }
    assert_all(&store, &instances);

    // Prepend -> Rebuilt.
    store
        .try_prepend_bars(&[
            Bar::new(1000, 96.0, 98.0, 95.0, 97.0, 110.0).unwrap(),
            Bar::new(2000, 97.0, 99.0, 96.5, 98.5, 130.0).unwrap(),
        ])
        .unwrap();
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
    }
    assert_all(&store, &instances);

    // pop / truncate / switch store / clear.
    let _ = store.pop();
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
    }
    assert_all(&store, &instances);

    store.truncate(10);
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
    }
    assert_all(&store, &instances);

    let other_store = store_from_closes(&[50.0, 52.0, 51.0, 55.0, 54.0, 58.0, 60.0, 59.0]);
    for ind in &mut instances {
        assert_eq!(ind.sync(&other_store), IndicatorUpdate::Rebuilt);
    }
    assert_all(&other_store, &instances);

    store.clear();
    for ind in &mut instances {
        assert_eq!(ind.sync(&store), IndicatorUpdate::Rebuilt);
        assert!(ind.values().is_empty());
    }
}

#[test]
fn derived_indicator_incremental_gap_rollback_bit_parity() {
    use crate::{IndicatorPlot, SyncPlan, SyncState};

    /// Test-only source emitting `None` (vol 0), `Some(NaN)` (vol 1),
    /// `Some(+inf)` (vol 2), or `Some(close)` otherwise.
    struct GapSource {
        plot: IndicatorPlot,
        state: SyncState,
    }

    impl GapSource {
        fn new() -> Self {
            Self {
                plot: IndicatorPlot::line("val", "GapVal"),
                state: SyncState::new(),
            }
        }

        fn value_at(closes: &[f64], volumes: &[f64], index: usize) -> Option<f64> {
            match volumes[index] {
                0.0 => None,
                1.0 => Some(f64::NAN),
                2.0 => Some(f64::INFINITY),
                _ => Some(closes[index]),
            }
        }
    }

    impl Indicator for GapSource {
        fn name(&self) -> &str {
            "GapVal"
        }

        fn plots(&self) -> &[IndicatorPlot] {
            std::slice::from_ref(&self.plot)
        }

        fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
            let closes = store.closes();
            let volumes = store.volumes();
            let values_len = self.plot.values().len();
            let mut state = self.state;
            let update = state.sync(store, values_len, |plan| match plan {
                SyncPlan::UpdatedLast => {
                    let Some(idx) = closes.len().checked_sub(1) else {
                        return false;
                    };
                    self.plot.values_mut()[idx] = Self::value_at(closes, volumes, idx);
                    true
                }
                SyncPlan::Appended => {
                    let idx = closes.len() - 1;
                    self.plot
                        .values_mut()
                        .push(Self::value_at(closes, volumes, idx));
                    true
                }
                SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                    let out = self.plot.values_mut();
                    out.clear();
                    for i in 0..closes.len() {
                        out.push(Self::value_at(closes, volumes, i));
                    }
                    true
                }
            });
            self.state = state;
            update
        }
    }

    let assert_gap_parity = |store: &BarStore,
                             sma: &DerivedIndicator,
                             ema: &DerivedIndicator,
                             sma1: &DerivedIndicator,
                             ema1: &DerivedIndicator| {
        let mut src_ref = GapSource::new();
        src_ref.sync(store);
        let raw = src_ref.plot("val").unwrap().values();

        assert_opt_slices_bits_eq(
            sma.values(),
            &try_sma_series(raw, 3).unwrap(),
            "gap_sma3_batch",
        );
        assert_opt_slices_bits_eq(
            ema.values(),
            &try_ema_series(raw, 3).unwrap(),
            "gap_ema3_batch",
        );
        assert_opt_slices_bits_eq(
            sma1.values(),
            &try_sma_series(raw, 1).unwrap(),
            "gap_sma1_batch",
        );
        assert_opt_slices_bits_eq(
            ema1.values(),
            &try_ema_series(raw, 1).unwrap(),
            "gap_ema1_batch",
        );

        assert_indicator_bits_match_fresh(
            store,
            sma,
            &mut DerivedIndicator::try_new(
                Box::new(GapSource::new()),
                "val",
                SmoothingMethod::Sma,
                3,
            )
            .unwrap(),
        );
        assert_indicator_bits_match_fresh(
            store,
            ema,
            &mut DerivedIndicator::try_new(
                Box::new(GapSource::new()),
                "val",
                SmoothingMethod::Ema,
                3,
            )
            .unwrap(),
        );
        assert_indicator_bits_match_fresh(
            store,
            sma1,
            &mut DerivedIndicator::try_new(
                Box::new(GapSource::new()),
                "val",
                SmoothingMethod::Sma,
                1,
            )
            .unwrap(),
        );
        assert_indicator_bits_match_fresh(
            store,
            ema1,
            &mut DerivedIndicator::try_new(
                Box::new(GapSource::new()),
                "val",
                SmoothingMethod::Ema,
                1,
            )
            .unwrap(),
        );
    };

    let mut store = BarStore::new();
    let mut sma =
        DerivedIndicator::try_new(Box::new(GapSource::new()), "val", SmoothingMethod::Sma, 3)
            .unwrap();
    let mut ema =
        DerivedIndicator::try_new(Box::new(GapSource::new()), "val", SmoothingMethod::Ema, 3)
            .unwrap();
    let mut sma1 =
        DerivedIndicator::try_new(Box::new(GapSource::new()), "val", SmoothingMethod::Sma, 1)
            .unwrap();
    let mut ema1 =
        DerivedIndicator::try_new(Box::new(GapSource::new()), "val", SmoothingMethod::Ema, 1)
            .unwrap();

    let mk = |ts: i64, close: f64, vol: f64| {
        Bar::new(ts, close, close + 1.0, close - 1.0, close, vol).unwrap()
    };

    // Initial 5 valid bars -> SMA(3) and EMA(3) are warmed up and active.
    for (i, c) in [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().enumerate() {
        store.try_append(mk(i as i64 * 1000, c, 10.0)).unwrap();
        let expected = if i == 0 {
            IndicatorUpdate::Rebuilt
        } else {
            IndicatorUpdate::Appended
        };
        assert_eq!(sma.sync(&store), expected);
        assert_eq!(ema.sync(&store), expected);
        assert_eq!(sma1.sync(&store), expected);
        assert_eq!(ema1.sync(&store), expected);
        assert_gap_parity(&store, &sma, &ema, &sma1, &ema1);
    }

    // Consecutive UpdatedLast toggles across Some -> None -> Some -> NaN -> inf -> Some.
    for (c, vol) in [
        (14.0, 0.0),
        (20.0, 10.0),
        (20.0, 1.0),
        (18.0, 10.0),
        (18.0, 0.0),
        (18.0, 2.0),
        (15.0, 10.0),
    ] {
        store.try_upsert_last(mk(4000, c, vol)).unwrap();
        assert_eq!(sma.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(ema.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(sma1.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(ema1.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_gap_parity(&store, &sma, &ema, &sma1, &ema1);
    }

    // Append a None gap bar, then toggle it Some -> None -> NaN -> Some.
    store.try_append(mk(5000, 16.0, 0.0)).unwrap();
    assert_eq!(sma.sync(&store), IndicatorUpdate::Appended);
    assert_eq!(ema.sync(&store), IndicatorUpdate::Appended);
    assert_eq!(sma1.sync(&store), IndicatorUpdate::Appended);
    assert_eq!(ema1.sync(&store), IndicatorUpdate::Appended);
    assert_eq!(sma.values()[5], None);
    assert_eq!(ema.values()[5], None);
    assert_gap_parity(&store, &sma, &ema, &sma1, &ema1);

    for (c, vol) in [
        (30.0, 10.0),
        (30.0, 0.0),
        (30.0, 1.0),
        (25.0, 10.0),
        (25.0, 0.0),
    ] {
        store.try_upsert_last(mk(5000, c, vol)).unwrap();
        assert_eq!(sma.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(ema.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(sma1.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_eq!(ema1.sync(&store), IndicatorUpdate::UpdatedLast);
        assert_gap_parity(&store, &sma, &ema, &sma1, &ema1);
    }

    // Append 4 valid bars after the gap so both SMA(3) and EMA(3) re-seed cleanly.
    for (i, c) in [26.0, 27.0, 28.0, 29.0].into_iter().enumerate() {
        store
            .try_append(mk((6 + i as i64) * 1000, c, 10.0))
            .unwrap();
        assert_eq!(sma.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(ema.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(sma1.sync(&store), IndicatorUpdate::Appended);
        assert_eq!(ema1.sync(&store), IndicatorUpdate::Appended);
        assert_gap_parity(&store, &sma, &ema, &sma1, &ema1);
    }
    assert_eq!(sma.values()[6], None);
    assert_eq!(sma.values()[7], None);
    assert!(sma.values()[8].is_some());
    assert!(ema.values()[8].is_some());
}

#[test]
fn v02_period_one_incremental_parity() {
    type Builder = fn() -> Box<dyn Indicator>;
    let specs: [(&str, Builder); 4] = [
        ("stoch_rsi_1", || {
            Box::new(StochRsi::try_new(1, 1, 1, 1).unwrap())
        }),
        ("adx_1", || Box::new(Adx::try_new(1).unwrap())),
        ("keltner_1", || {
            Box::new(KeltnerChannel::try_new(1, 1, 2.0).unwrap())
        }),
        ("williams_r_1", || Box::new(WilliamsR::try_new(1).unwrap())),
    ];
    let mut instances: Vec<Box<dyn Indicator>> = specs.iter().map(|(_, b)| b()).collect();
    let mut store = BarStore::new();

    for (i, &c) in [100.0, 104.0, 104.0, 98.0, 105.0, 103.0].iter().enumerate() {
        let ts = i as i64 * 1000;
        store
            .try_append(Bar::new(ts, c, c + 2.0, c - 1.5, c + 0.5, 50.0).unwrap())
            .unwrap();
        for (ind, (label, build)) in instances.iter_mut().zip(specs.iter()) {
            let expected = if i == 0 {
                IndicatorUpdate::Rebuilt
            } else {
                IndicatorUpdate::Appended
            };
            assert_eq!(ind.sync(&store), expected, "{label} append at i={i}");
            let mut fresh = build();
            assert_indicator_bits_match_fresh(&store, ind.as_ref(), fresh.as_mut());
        }

        for (h, l, close) in [
            (c, c, c),
            (c + 5.0, c - 0.5, c + 4.5),
            (c + 0.5, c - 4.0, c - 3.5),
        ] {
            store
                .try_upsert_last(Bar::new(ts, c, h.max(close), l.min(close), close, 60.0).unwrap())
                .unwrap();
            for (ind, (label, build)) in instances.iter_mut().zip(specs.iter()) {
                assert_eq!(
                    ind.sync(&store),
                    IndicatorUpdate::UpdatedLast,
                    "{label} upsert at i={i}"
                );
                let mut fresh = build();
                assert_indicator_bits_match_fresh(&store, ind.as_ref(), fresh.as_mut());
            }
        }
    }
}

#[test]
fn vwap_with_session_bucket_resets_and_matches_incremental_parity() {
    use std::sync::Arc;

    // Session flips at timestamp >= 1_000_000 (simulating an arbitrary non-UTC
    // exchange open / DST boundary).
    let bucket_fn = Arc::new(|ts: i64| if ts < 1_000_000 { 1 } else { 2 });
    let mut vwap = Vwap::with_session_bucket(bucket_fn.clone());
    assert!(vwap.has_session_bucket());
    assert_eq!(vwap.reset_interval_ms(), None);

    let mut store = BarStore::new();
    let seq = [
        Bar::new(900_000, 10.0, 12.0, 8.0, 10.0, 100.0).unwrap(),
        Bar::new(960_000, 12.0, 14.0, 10.0, 12.0, 300.0).unwrap(),
        // New session starts here -> cumulative PV & Vol must reset!
        Bar::new(1_000_000, 20.0, 22.0, 18.0, 20.0, 50.0).unwrap(),
        Bar::new(1_060_000, 22.0, 24.0, 20.0, 22.0, 150.0).unwrap(),
    ];

    for bar in seq {
        store.try_append(bar).unwrap();
        let _ = vwap.sync(&store);
        let mut fresh = Vwap::with_session_bucket(bucket_fn.clone());
        assert_indicator_bits_match_fresh(&store, &vwap, &mut fresh);
    }

    assert_eq!(vwap.values()[0], Some(10.0));
    assert_eq!(vwap.values()[1], Some(11.5));
    assert_eq!(vwap.values()[2], Some(20.0));
    assert_eq!(vwap.values()[3], Some(21.5));

    // Tail update at session boundary must preserve parity.
    store
        .try_upsert_last(Bar::new(1_060_000, 22.0, 26.0, 20.0, 24.0, 150.0).unwrap())
        .unwrap();
    assert_eq!(vwap.sync(&store), IndicatorUpdate::UpdatedLast);
    let mut fresh = Vwap::with_session_bucket(bucket_fn);
    assert_indicator_bits_match_fresh(&store, &vwap, &mut fresh);
}
