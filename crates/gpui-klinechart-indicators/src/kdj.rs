use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Stochastic KDJ oscillator emitting three line plots (`"k"`, `"d"`, `"j"`).
///
/// Seeds `K` and `D` at `50.0` on the first valid RSV bar (`index == period - 1`),
/// computes `RSV = (close - lowest_low) / (highest_high - lowest_low) * 100`
/// (falling back to `50.0` on a flat window), and outputs `J = 3*K - 2*D`.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
/// use gpui_klinechart_indicators::{Indicator, Kdj};
///
/// let mut store = BarStore::new();
/// for i in 0..5 {
///     let base = 100.0 + i as f64;
///     store
///         .try_append(Bar::new(i * 60, base, base + 2.0, base - 2.0, base + 1.0, 10.0).unwrap())
///         .unwrap();
/// }
/// let mut kdj = Kdj::new(3, 3, 3).expect("valid kdj");
/// kdj.sync(&store);
/// assert!(kdj.plot("k").unwrap().values()[1].is_none());
/// assert!(kdj.plot("k").unwrap().values()[2].is_some());
/// ```
#[derive(Debug, Clone)]
pub struct Kdj {
    period: usize,
    k_smooth: usize,
    d_smooth: usize,
    plots: [IndicatorPlot; 3],
    prev_k: Option<f64>,
    last_k: Option<f64>,
    prev_d: Option<f64>,
    last_d: Option<f64>,
    state: SyncState,
}

impl Kdj {
    /// Lookback window in bars for RSV high/low extremes.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Smoothing period for the `K` line.
    #[must_use]
    pub fn k_smooth(&self) -> usize {
        self.k_smooth
    }

    /// Smoothing period for the `D` line.
    #[must_use]
    pub fn d_smooth(&self) -> usize {
        self.d_smooth
    }

    /// Plot identifier for the K line (`"k"`).
    pub const PLOT_K: &'static str = "k";
    /// Plot identifier for the D line (`"d"`).
    pub const PLOT_D: &'static str = "d";
    /// Plot identifier for the J line (`"j"`).
    pub const PLOT_J: &'static str = "j";

    /// Creates a KDJ indicator with `period >= 1`, `k_smooth >= 1`, and
    /// `d_smooth >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any period is `0`.
    pub fn try_new(
        period: usize,
        k_smooth: usize,
        d_smooth: usize,
    ) -> Result<Self, IndicatorError> {
        Self::new(period, k_smooth, d_smooth)
    }

    /// Creates a KDJ indicator with `period >= 1`, `k_smooth >= 1`, and
    /// `d_smooth >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any period is `0`.
    pub fn new(period: usize, k_smooth: usize, d_smooth: usize) -> Result<Self, IndicatorError> {
        for p in [period, k_smooth, d_smooth] {
            if p == 0 {
                return Err(IndicatorError::InvalidPeriod { period: p });
            }
        }
        Ok(Self {
            period,
            k_smooth,
            d_smooth,
            plots: [
                IndicatorPlot::line(
                    Self::PLOT_K,
                    format!("KDJ({period},{k_smooth},{d_smooth}) K"),
                ),
                IndicatorPlot::line(Self::PLOT_D, "D"),
                IndicatorPlot::line(Self::PLOT_J, "J"),
            ],
            prev_k: None,
            last_k: None,
            prev_d: None,
            last_d: None,
            state: SyncState::new(),
        })
    }

    fn step_at(
        &self,
        highs: &[f64],
        lows: &[f64],
        closes: &[f64],
        index: usize,
        prev_k: Option<f64>,
        prev_d: Option<f64>,
    ) -> (Option<f64>, Option<f64>, Option<f64>) {
        if index + 1 < self.period {
            return (None, None, None);
        }
        let start = index + 1 - self.period;
        let mut lowest = f64::INFINITY;
        let mut highest = f64::NEG_INFINITY;
        for i in start..=index {
            lowest = lowest.min(lows[i]);
            highest = highest.max(highs[i]);
        }
        let rsv = if highest > lowest {
            (closes[index] - lowest) / (highest - lowest) * 100.0
        } else {
            50.0
        };
        let (pk, pd) = if index + 1 == self.period {
            (50.0, 50.0)
        } else {
            match (prev_k, prev_d) {
                (Some(k), Some(d)) => (k, d),
                _ => return (None, None, None),
            }
        };
        let ks = self.k_smooth as f64;
        let ds = self.d_smooth as f64;
        let k = (pk * (ks - 1.0) + rsv) / ks;
        let d = (pd * (ds - 1.0) + k) / ds;
        let j = 3.0 * k - 2.0 * d;
        (Some(k), Some(d), Some(j))
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(closes.len());
        }
        self.prev_k = None;
        self.last_k = None;
        self.prev_d = None;
        self.last_d = None;

        for i in 0..closes.len() {
            let prev_k = self.last_k;
            let prev_d = self.last_d;
            let (k, d, j) = self.step_at(highs, lows, closes, i, prev_k, prev_d);
            self.prev_k = prev_k;
            self.prev_d = prev_d;
            self.last_k = k;
            self.last_d = d;
            self.plots[0].values.push(k);
            self.plots[1].values.push(d);
            self.plots[2].values.push(j);
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() != closes.len())
        {
            return false;
        }
        if index + 1 > self.period && (self.prev_k.is_none() || self.prev_d.is_none()) {
            return false;
        }
        let (k, d, j) = self.step_at(highs, lows, closes, index, self.prev_k, self.prev_d);
        self.last_k = k;
        self.last_d = d;
        self.plots[0].values[index] = k;
        self.plots[1].values[index] = d;
        self.plots[2].values[index] = j;
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() + 1 != closes.len())
        {
            return false;
        }
        let index = closes.len() - 1;
        if index + 1 > self.period && (self.last_k.is_none() || self.last_d.is_none()) {
            return false;
        }
        let prev_k = self.last_k;
        let prev_d = self.last_d;
        let (k, d, j) = self.step_at(highs, lows, closes, index, prev_k, prev_d);
        self.prev_k = prev_k;
        self.prev_d = prev_d;
        self.last_k = k;
        self.last_d = d;
        self.plots[0].values.push(k);
        self.plots[1].values.push(d);
        self.plots[2].values.push(j);
        true
    }
}

impl Indicator for Kdj {
    fn name(&self) -> &str {
        "KDJ"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let values_len = self.plots[0].values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(highs, lows, closes),
            SyncPlan::Appended => self.append_one(highs, lows, closes),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(highs, lows, closes);
                true
            }
        });
        self.state = state;
        update
    }
}
