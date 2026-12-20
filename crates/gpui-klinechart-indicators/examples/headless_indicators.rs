//! Pure headless (zero-GPUI) indicator engine example.
//!
//! Demonstrates `BarStore`, `IndicatorManager` with all 19 built-in `Send`
//! indicators (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`,
//! `Vwap`, `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`, `StochRsi`,
//! `Adx`, `ParabolicSar`, `KeltnerChannel`, `WilliamsR`), a
//! [`DerivedIndicator`] (`SMA(9) of RSI(14)`), a custom incremental
//! [`Indicator`] implementation (`MidRangeIndicator`), `sync_all_into`
//! incremental updates, `try_sync_plot_to_value_series`, and moving the
//! manager onto a worker thread.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-indicators --no-default-features --example headless_indicators`

use gpui_klinechart_core::{Bar, BarStore, ValueSeries};
use gpui_klinechart_indicators::{
    Adx, Atr, Boll, Cci, DerivedIndicator, Donchian, Ema, Ichimoku, Indicator, IndicatorError,
    IndicatorManager, IndicatorPlot, IndicatorUpdate, Kdj, KeltnerChannel, Macd, Obv, ParabolicSar,
    Rsi, Sma, SmoothingMethod, StochRsi, SuperTrend, Volume, Vwap, WilliamsR,
    try_sync_plot_to_value_series,
};

/// Example custom `Send` incremental indicator computing the rolling
/// `(highest_high + lowest_low) / 2.0` midpoint over `period` bars.
struct MidRangeIndicator {
    period: usize,
    plots: [IndicatorPlot; 1],
    last_store_id: Option<u64>,
    last_revision: Option<u64>,
    last_generation: Option<u64>,
}

impl MidRangeIndicator {
    fn new(period: usize) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        Ok(Self {
            period,
            plots: [IndicatorPlot::line(
                "mid_range",
                format!("MidRange({period})"),
            )],
            last_store_id: None,
            last_revision: None,
            last_generation: None,
        })
    }

    fn compute_at(highs: &[f64], lows: &[f64], index: usize, period: usize) -> Option<f64> {
        if index + 1 < period || index >= highs.len() || index >= lows.len() {
            return None;
        }
        let start = index + 1 - period;
        let mut hi = f64::NEG_INFINITY;
        let mut lo = f64::INFINITY;
        for i in start..=index {
            hi = hi.max(highs[i]);
            lo = lo.min(lows[i]);
        }
        Some((hi + lo) * 0.5)
    }
}

impl Indicator for MidRangeIndicator {
    fn name(&self) -> &str {
        "MidRange"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let store_id = store.id();
        let revision = store.revision();
        let generation = store.generation();
        let len = store.len();
        let values_len = self.plots[0].values().len();

        let update = if self.last_store_id == Some(store_id)
            && self.last_generation == Some(generation)
            && self.last_revision == Some(revision)
            && values_len == len
        {
            return IndicatorUpdate::Unchanged;
        } else if self.last_store_id == Some(store_id)
            && self.last_generation == Some(generation)
            && len > 0
            && values_len == len
        {
            let tail = Self::compute_at(store.highs(), store.lows(), len - 1, self.period);
            self.plots[0].values_mut()[len - 1] = tail;
            IndicatorUpdate::UpdatedLast
        } else if self.last_store_id == Some(store_id)
            && self.last_generation == Some(generation)
            && self
                .last_revision
                .is_some_and(|prev| prev.wrapping_add(1) == revision)
            && len == values_len + 1
        {
            let tail = Self::compute_at(store.highs(), store.lows(), len - 1, self.period);
            self.plots[0].values_mut().push(tail);
            IndicatorUpdate::Appended
        } else {
            let highs = store.highs();
            let lows = store.lows();
            let out = self.plots[0].values_mut();
            out.clear();
            out.reserve(len);
            for i in 0..len {
                out.push(Self::compute_at(highs, lows, i, self.period));
            }
            IndicatorUpdate::Rebuilt
        };

        self.last_store_id = Some(store_id);
        self.last_revision = Some(revision);
        self.last_generation = Some(generation);
        update
    }
}

fn main() {
    let mut store = BarStore::new();
    // Generate 80 bars so `Ichimoku::standard()` (52-bar lookback + 26-bar shift) warms up cleanly.
    let initial: Vec<Bar> = (0..80)
        .map(|i| {
            let base = 100.0 + (i as f64 * 0.25).sin() * 4.0 + i as f64 * 0.12;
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
    let st_id = manager.add(Box::new(
        SuperTrend::new(10, 3.0).expect("valid supertrend"),
    ));
    let ich_id = manager.add(Box::new(Ichimoku::standard()));
    let cci_id = manager.add(Box::new(Cci::new(20).expect("valid cci")));
    let obv_id = manager.add(Box::new(Obv::new()));
    let dc_id = manager.add(Box::new(Donchian::new(20).expect("valid donchian")));
    let stoch_rsi_id = manager.add(Box::new(
        StochRsi::try_new(14, 14, 3, 3).expect("valid stoch rsi"),
    ));
    let adx_id = manager.add(Box::new(Adx::try_new(14).expect("valid adx")));
    let psar_id = manager.add(Box::new(
        ParabolicSar::try_new(0.02, 0.2).expect("valid psar"),
    ));
    let kc_id = manager.add(Box::new(
        KeltnerChannel::try_new(20, 10, 2.0).expect("valid keltner"),
    ));
    let wr_id = manager.add(Box::new(WilliamsR::try_new(14).expect("valid williams r")));
    let derived_id = manager.add(Box::new(
        DerivedIndicator::try_new(
            Box::new(Rsi::new(14).expect("valid rsi")),
            "rsi",
            SmoothingMethod::Sma,
            9,
        )
        .expect("valid derived indicator"),
    ));
    let custom_id = manager.add(Box::new(
        MidRangeIndicator::new(10).expect("valid custom mid-range"),
    ));

    // Move both `IndicatorManager` and `BarStore` to a worker thread to prove `Send` + zero UI.
    let worker = std::thread::spawn(move || {
        let mut updates: Vec<(_, IndicatorUpdate)> = Vec::new();
        manager.sync_all_into(&store, &mut updates);
        println!(
            "initial sync (len={}, indicators={}):",
            store.len(),
            updates.len()
        );
        for (id, upd) in &updates {
            let name = manager.get_by_id(*id).map(Indicator::name).unwrap_or("?");
            println!("  indicator {id} ({name}) -> {upd:?}");
        }

        // Incremental tail replacement (same timestamp).
        // `Ichimoku` intentionally reports `Rebuilt` when interior `chikou` shifts.
        let last_ts = initial.last().expect("non-empty initial").timestamp;
        let updated_tail =
            Bar::new(last_ts, 110.0, 113.5, 109.0, 112.8, 2_100.0).expect("valid tail bar");
        store
            .try_upsert_last(updated_tail)
            .expect("update tail bar");
        manager.sync_all_into(&store, &mut updates);
        assert!(updates.iter().all(|(id, u)| {
            if *id == ich_id {
                *u == IndicatorUpdate::Rebuilt
            } else {
                *u == IndicatorUpdate::UpdatedLast
            }
        }));
        println!("after tail update (len={}): {updates:?}", store.len());

        // Incremental append (newer timestamp).
        let next_bar = Bar::new(last_ts + 60_000, 112.8, 114.2, 112.1, 113.6, 1_950.0)
            .expect("valid appended bar");
        store.try_append(next_bar).expect("append bar");
        manager.sync_all_into(&store, &mut updates);
        assert!(updates.iter().all(|(id, u)| {
            if *id == ich_id {
                *u == IndicatorUpdate::Rebuilt
            } else {
                *u == IndicatorUpdate::Appended
            }
        }));
        println!("after append (len={}): {updates:?}", store.len());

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

        let tail_of = |id, plot_id| {
            manager
                .get_by_id(id)
                .and_then(|ind| ind.plot(plot_id))
                .and_then(|plot| plot.values().last().copied().flatten())
        };
        println!(
            "tail values -> SMA(10)={:?}, ATR(14)={:?}, Volume={:?}",
            sma_series.values().last().copied().flatten(),
            tail_of(atr_id, "atr"),
            vol_series.values().last().copied().flatten()
        );
        println!(
            "oscillators -> MACD={:?}, KDJ.K={:?}, VWAP={:?}, CCI(20)={:?}, OBV={:?}",
            tail_of(macd_id, "macd"),
            tail_of(kdj_id, "k"),
            tail_of(vwap_id, "vwap"),
            tail_of(cci_id, "cci"),
            tail_of(obv_id, "obv"),
        );
        println!(
            "trend/cloud -> SuperTrend={:?}, Tenkan={:?}, SenkouA={:?}, Donchian.Mid={:?}, PSAR={:?}, KC.Mid={:?}, Custom.MidRange={:?}",
            tail_of(st_id, "supertrend"),
            tail_of(ich_id, "tenkan"),
            tail_of(ich_id, "senkou_a"),
            tail_of(dc_id, "middle"),
            tail_of(psar_id, "psar"),
            tail_of(kc_id, "middle"),
            tail_of(custom_id, "mid_range"),
        );
        println!(
            "momentum/derived -> StochRSI.K={:?}, ADX={:?}, %R(14)={:?}, SMA(9) of RSI(14)={:?}",
            tail_of(stoch_rsi_id, "k"),
            tail_of(adx_id, "adx"),
            tail_of(wr_id, "wr"),
            tail_of(derived_id, "smoothed"),
        );
    });

    worker.join().expect("worker thread panicked");
}
