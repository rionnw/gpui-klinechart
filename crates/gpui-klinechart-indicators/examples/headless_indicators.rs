//! Pure headless (zero-GPUI) indicator engine example.
//!
//! Demonstrates `BarStore`, `IndicatorManager` with all 9 built-in `Send`
//! indicators (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`,
//! `Vwap`), `sync_all_into` incremental updates, `try_sync_plot_to_value_series`,
//! and moving the manager onto a worker thread.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-indicators --no-default-features --example headless_indicators`

use gpui_klinechart_core::{Bar, BarStore, ValueSeries};
use gpui_klinechart_indicators::{
    Atr, Boll, Ema, IndicatorManager, IndicatorUpdate, Kdj, Macd, Rsi, Sma, Volume, Vwap,
    try_sync_plot_to_value_series,
};

fn main() {
    let mut store = BarStore::new();
    let initial: Vec<Bar> = (0..30)
        .map(|i| {
            let base = 100.0 + (i as f64 * 0.35).sin() * 4.0 + i as f64 * 0.2;
            Bar::new(
                1_764_518_400_000 + i * 60_000,
                base,
                base + 1.2,
                base - 1.1,
                base + 0.4,
                800.0 + i as f64 * 25.0,
            )
            .expect("valid demo bar")
        })
        .collect();
    store
        .try_replace_all(&initial)
        .expect("load initial bar store");

    let mut manager = IndicatorManager::new();
    let sma_id = manager.add(Box::new(Sma::new(10).expect("valid sma")));
    let _ema_id = manager.add(Box::new(Ema::new(12).expect("valid ema")));
    let _rsi_id = manager.add(Box::new(Rsi::new(14).expect("valid rsi")));
    let atr_id = manager.add(Box::new(Atr::new(14).expect("valid atr")));
    let _boll_id = manager.add(Box::new(Boll::new(20, 2.0).expect("valid boll")));
    let vol_id = manager.add(Box::new(Volume::new()));
    let macd_id = manager.add(Box::new(Macd::new(12, 26, 9).expect("valid macd")));
    let kdj_id = manager.add(Box::new(Kdj::new(9, 3, 3).expect("valid kdj")));
    let vwap_id = manager.add(Box::new(
        Vwap::try_with_reset_interval(86_400_000).expect("valid vwap"),
    ));

    // Move both `IndicatorManager` and `BarStore` to a worker thread to prove `Send` + zero UI.
    let worker = std::thread::spawn(move || {
        let mut updates: Vec<(_, IndicatorUpdate)> = Vec::new();
        manager.sync_all_into(&store, &mut updates);
        println!("initial sync (len={}):", store.len());
        for (id, upd) in &updates {
            println!("  indicator {id} -> {upd:?}");
        }

        // Incremental tail replacement (same timestamp).
        let updated_tail = Bar::new(
            1_764_518_400_000 + 29 * 60_000,
            106.0,
            109.5,
            105.0,
            108.8,
            2_100.0,
        )
        .expect("valid tail bar");
        store
            .try_upsert_last(updated_tail)
            .expect("update tail bar");
        manager.sync_all_into(&store, &mut updates);
        println!("after tail update (len={}): {:?}", store.len(), updates);

        // Incremental append (newer timestamp).
        let next_bar = Bar::new(
            1_764_518_400_000 + 30 * 60_000,
            108.8,
            110.2,
            108.1,
            109.6,
            1_950.0,
        )
        .expect("valid appended bar");
        store.try_append(next_bar).expect("append bar");
        manager.sync_all_into(&store, &mut updates);
        println!("after append (len={}): {:?}", store.len(), updates);

        // Bridge SMA output and Volume output into standalone `ValueSeries`.
        let mut sma_series = ValueSeries::new();
        let sma_plot = manager.get_by_id(sma_id).unwrap().plot("sma").unwrap();
        let sma_update = updates.iter().find(|(id, _)| *id == sma_id).unwrap().1;
        try_sync_plot_to_value_series(sma_plot, &store, sma_update, &mut sma_series)
            .expect("sync SMA into ValueSeries");

        let mut vol_series = ValueSeries::non_negative();
        let vol_plot = manager.get_by_id(vol_id).unwrap().plot("volume").unwrap();
        let vol_update = updates.iter().find(|(id, _)| *id == vol_id).unwrap().1;
        try_sync_plot_to_value_series(vol_plot, &store, vol_update, &mut vol_series)
            .expect("sync Volume into non-negative ValueSeries");

        let last_atr = manager
            .get_by_id(atr_id)
            .unwrap()
            .plot("atr")
            .unwrap()
            .values()
            .last()
            .copied()
            .flatten();
        println!(
            "tail values -> SMA(10)={:?}, ATR(14)={last_atr:?}, Volume={:?}",
            sma_series.values().last().copied().flatten(),
            vol_series.values().last().copied().flatten()
        );
        let macd_last = manager
            .get_by_id(macd_id)
            .unwrap()
            .plot("macd")
            .unwrap()
            .values()
            .last()
            .copied()
            .flatten();
        let kdj_k_last = manager
            .get_by_id(kdj_id)
            .unwrap()
            .plot("k")
            .unwrap()
            .values()
            .last()
            .copied()
            .flatten();
        let vwap_last = manager
            .get_by_id(vwap_id)
            .unwrap()
            .plot("vwap")
            .unwrap()
            .values()
            .last()
            .copied()
            .flatten();
        println!("extra tail  -> MACD={macd_last:?}, KDJ.K={kdj_k_last:?}, VWAP={vwap_last:?}");
    });

    worker.join().expect("worker thread panicked");
}
