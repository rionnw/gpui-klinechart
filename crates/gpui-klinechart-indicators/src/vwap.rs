use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Volume Weighted Average Price (cumulative or periodically reset by timestamp
/// bucket using `timestamp.div_euclid(reset_interval_ms)`).
///
/// Timestamps across the workspace are Unix milliseconds (`i64`), so pass
/// millisecond bucket intervals (for example `86_400_000` for UTC daily
/// sessions). Uses typical price `(high + low + close) / 3.0`. Bars with zero
/// cumulative volume emit `None`.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
/// use gpui_klinechart_indicators::{Indicator, Vwap};
///
/// let mut store = BarStore::new();
/// store.try_append(Bar::new(0, 10.0, 12.0, 8.0, 10.0, 100.0).unwrap()).unwrap();
/// store.try_append(Bar::new(60_000, 12.0, 14.0, 10.0, 12.0, 300.0).unwrap()).unwrap();
/// let mut vwap = Vwap::new();
/// vwap.sync(&store);
/// assert_eq!(vwap.values()[0], Some(10.0));
/// assert_eq!(vwap.values()[1], Some(11.5));
/// ```
#[derive(Debug, Clone)]
pub struct Vwap {
    reset_interval_ms: Option<i64>,
    plot: IndicatorPlot,
    prev_bucket: Option<i64>,
    last_bucket: Option<i64>,
    prev_cum_pv: f64,
    prev_cum_vol: f64,
    last_cum_pv: f64,
    last_cum_vol: f64,
    state: SyncState,
}

impl Default for Vwap {
    fn default() -> Self {
        Self::new()
    }
}

impl Vwap {
    /// Creates a cumulative VWAP indicator that never resets across bars.
    #[must_use]
    pub fn new() -> Self {
        Self {
            reset_interval_ms: None,
            plot: IndicatorPlot::line("vwap", "VWAP"),
            prev_bucket: None,
            last_bucket: None,
            prev_cum_pv: 0.0,
            prev_cum_vol: 0.0,
            last_cum_pv: 0.0,
            last_cum_vol: 0.0,
            state: SyncState::new(),
        }
    }

    /// Creates a VWAP indicator that resets whenever
    /// `timestamp.div_euclid(reset_interval_ms)` changes (for example
    /// `86_400_000` for UTC daily sessions when timestamps are Unix
    /// milliseconds).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidParameter`] when
    /// `reset_interval_ms <= 0`.
    pub fn try_with_reset_interval(reset_interval_ms: i64) -> Result<Self, IndicatorError> {
        if reset_interval_ms <= 0 {
            return Err(IndicatorError::InvalidParameter {
                field: "reset_interval_ms",
                value: reset_interval_ms as f64,
            });
        }
        Ok(Self {
            reset_interval_ms: Some(reset_interval_ms),
            ..Self::new()
        })
    }

    /// Returns the configured reset bucket duration in Unix milliseconds, if any.
    #[must_use]
    pub fn reset_interval_ms(&self) -> Option<i64> {
        self.reset_interval_ms
    }

    fn step_at(
        &self,
        store: &BarStore,
        index: usize,
        prior_bucket: Option<i64>,
        prior_cum_pv: f64,
        prior_cum_vol: f64,
    ) -> (Option<i64>, f64, f64, Option<f64>) {
        let bucket = self
            .reset_interval_ms
            .map(|interval| store.timestamps()[index].div_euclid(interval));
        let reset = index == 0 || (self.reset_interval_ms.is_some() && bucket != prior_bucket);
        let typical = (store.highs()[index] + store.lows()[index] + store.closes()[index]) / 3.0;
        let vol = store.volumes()[index];
        let (cum_pv, cum_vol) = if reset {
            (typical * vol, vol)
        } else {
            (prior_cum_pv + typical * vol, prior_cum_vol + vol)
        };
        let value = if cum_vol > 0.0 {
            Some(cum_pv / cum_vol)
        } else {
            None
        };
        (bucket, cum_pv, cum_vol, value)
    }

    fn rebuild(&mut self, store: &BarStore) {
        let len = store.len();
        self.plot.values.clear();
        self.plot.values.reserve(len);
        self.prev_bucket = None;
        self.last_bucket = None;
        self.prev_cum_pv = 0.0;
        self.prev_cum_vol = 0.0;
        self.last_cum_pv = 0.0;
        self.last_cum_vol = 0.0;

        for i in 0..len {
            let prior_bucket = self.last_bucket;
            let prior_pv = self.last_cum_pv;
            let prior_vol = self.last_cum_vol;
            let (bucket, cum_pv, cum_vol, value) =
                self.step_at(store, i, prior_bucket, prior_pv, prior_vol);
            self.prev_bucket = prior_bucket;
            self.prev_cum_pv = prior_pv;
            self.prev_cum_vol = prior_vol;
            self.last_bucket = bucket;
            self.last_cum_pv = cum_pv;
            self.last_cum_vol = cum_vol;
            self.plot.values.push(value);
        }
    }

    fn update_last(&mut self, store: &BarStore) -> bool {
        let Some(index) = store.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != store.len() {
            return false;
        }
        let (bucket, cum_pv, cum_vol, value) = self.step_at(
            store,
            index,
            self.prev_bucket,
            self.prev_cum_pv,
            self.prev_cum_vol,
        );
        self.last_bucket = bucket;
        self.last_cum_pv = cum_pv;
        self.last_cum_vol = cum_vol;
        self.plot.values[index] = value;
        true
    }

    fn append_one(&mut self, store: &BarStore) -> bool {
        if self.plot.values.len() + 1 != store.len() {
            return false;
        }
        let index = store.len() - 1;
        let prior_bucket = self.last_bucket;
        let prior_pv = self.last_cum_pv;
        let prior_vol = self.last_cum_vol;
        let (bucket, cum_pv, cum_vol, value) =
            self.step_at(store, index, prior_bucket, prior_pv, prior_vol);
        self.prev_bucket = prior_bucket;
        self.prev_cum_pv = prior_pv;
        self.prev_cum_vol = prior_vol;
        self.last_bucket = bucket;
        self.last_cum_pv = cum_pv;
        self.last_cum_vol = cum_vol;
        self.plot.values.push(value);
        true
    }
}

impl Indicator for Vwap {
    fn name(&self) -> &str {
        "VWAP"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let values_len = self.plot.values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(store),
            SyncPlan::Appended => self.append_one(store),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(store);
                true
            }
        });
        self.state = state;
        update
    }
}
