use std::time::Instant;

use gpui_klinechart_core::{Bar, BarStore, ValueConstraint, ValueSeries};

use crate::{
    Atr, Boll, Cci, Donchian, Ema, Ichimoku, Indicator, IndicatorError, IndicatorManager,
    IndicatorPlotKind, IndicatorUpdate, Kdj, Macd, Obv, Rsi, Sma, SuperTrend, Volume, Vwap,
    try_sync_plot_to_value_series,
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
