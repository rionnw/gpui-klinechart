use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Moving Average Convergence Divergence (MACD).
///
/// Emits three plots ordered for clean painter stacking (histogram behind
/// lines):
/// - `"histogram"`: signed `macd - signal` histogram (`ValueConstraint::Any`),
/// - `"macd"`: `EMA(fast_period) - EMA(slow_period)`,
/// - `"signal"`: `EMA(signal_period)` over `"macd"`.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
/// use gpui_klinechart_indicators::{Indicator, Macd};
///
/// let mut store = BarStore::new();
/// for (i, close) in [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().enumerate() {
///     store
///         .try_append(Bar::new(i as i64, close, close, close, close, 1.0).unwrap())
///         .unwrap();
/// }
/// let mut macd = Macd::new(2, 3, 2).expect("valid macd");
/// macd.sync(&store);
/// assert!(macd.plot("histogram").unwrap().values()[3].is_some());
/// assert!(macd.plot("macd").unwrap().values()[2].is_some());
/// assert!(macd.plot("signal").unwrap().values()[3].is_some());
/// ```
#[derive(Debug, Clone)]
pub struct Macd {
    fast_period: usize,
    slow_period: usize,
    signal_period: usize,
    plots: [IndicatorPlot; 3],
    prev_fast: Option<f64>,
    last_fast: Option<f64>,
    prev_slow: Option<f64>,
    last_slow: Option<f64>,
    prev_signal: Option<f64>,
    last_signal: Option<f64>,
    state: SyncState,
}

type MacdStep = (
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
);

impl Macd {
    /// Fast EMA lookback period.
    #[must_use]
    pub fn fast_period(&self) -> usize {
        self.fast_period
    }

    /// Slow EMA lookback period.
    #[must_use]
    pub fn slow_period(&self) -> usize {
        self.slow_period
    }

    /// Signal EMA lookback period.
    #[must_use]
    pub fn signal_period(&self) -> usize {
        self.signal_period
    }

    /// Plot identifier for the MACD histogram (`"histogram"`).
    pub const PLOT_HISTOGRAM: &'static str = "histogram";
    /// Plot identifier for the MACD line (`"macd"`).
    pub const PLOT_MACD: &'static str = "macd";
    /// Plot identifier for the MACD signal line (`"signal"`).
    pub const PLOT_SIGNAL: &'static str = "signal";

    /// Creates a MACD indicator requiring `fast_period >= 1`,
    /// `slow_period >= 1`, `signal_period >= 1`, and
    /// `fast_period < slow_period`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any period is `0`, or
    /// [`IndicatorError::InvalidParameter`] if `fast_period >= slow_period`.
    pub fn try_new(
        fast_period: usize,
        slow_period: usize,
        signal_period: usize,
    ) -> Result<Self, IndicatorError> {
        Self::new(fast_period, slow_period, signal_period)
    }

    /// Creates a MACD indicator requiring `fast_period >= 1`,
    /// `slow_period >= 1`, `signal_period >= 1`, and
    /// `fast_period < slow_period`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any period is `0`, or
    /// [`IndicatorError::InvalidParameter`] if `fast_period >= slow_period`.
    pub fn new(
        fast_period: usize,
        slow_period: usize,
        signal_period: usize,
    ) -> Result<Self, IndicatorError> {
        for period in [fast_period, slow_period, signal_period] {
            if period == 0 {
                return Err(IndicatorError::InvalidPeriod { period });
            }
        }
        if fast_period >= slow_period {
            return Err(IndicatorError::InvalidParameter {
                field: "fast_period",
                value: fast_period as f64,
            });
        }
        Ok(Self {
            fast_period,
            slow_period,
            signal_period,
            plots: [
                IndicatorPlot::histogram(
                    Self::PLOT_HISTOGRAM,
                    format!("MACD({fast_period},{slow_period},{signal_period}) Hist"),
                ),
                IndicatorPlot::line(
                    Self::PLOT_MACD,
                    format!("MACD({fast_period},{slow_period})"),
                ),
                IndicatorPlot::line(Self::PLOT_SIGNAL, format!("Signal({signal_period})")),
            ],
            prev_fast: None,
            last_fast: None,
            prev_slow: None,
            last_slow: None,
            prev_signal: None,
            last_signal: None,
            state: SyncState::new(),
        })
    }

    fn ema_step(closes: &[f64], index: usize, period: usize, prev_ema: Option<f64>) -> Option<f64> {
        if index + 1 < period {
            None
        } else if index + 1 == period {
            let sum: f64 = closes[..period].iter().sum();
            Some(sum / period as f64)
        } else {
            let prev = prev_ema?;
            let alpha = 2.0 / (period as f64 + 1.0);
            Some(closes[index].mul_add(alpha, prev * (1.0 - alpha)))
        }
    }

    fn step_at(
        &self,
        closes: &[f64],
        index: usize,
        prev_fast: Option<f64>,
        prev_slow: Option<f64>,
        prev_signal: Option<f64>,
    ) -> MacdStep {
        let fast = Self::ema_step(closes, index, self.fast_period, prev_fast);
        let slow = Self::ema_step(closes, index, self.slow_period, prev_slow);
        let macd = match (fast, slow) {
            (Some(f), Some(s)) => Some(f - s),
            _ => None,
        };
        let signal_seed_idx = self.slow_period + self.signal_period - 2;
        let signal = (|| {
            if index < signal_seed_idx {
                None
            } else if index == signal_seed_idx {
                let current = macd?;
                let start = self.slow_period - 1;
                let mut sum = current;
                for v in &self.plots[1].values[start..index] {
                    sum += (*v)?;
                }
                Some(sum / self.signal_period as f64)
            } else {
                let current = macd?;
                let prev = prev_signal?;
                let alpha = 2.0 / (self.signal_period as f64 + 1.0);
                Some(current.mul_add(alpha, prev * (1.0 - alpha)))
            }
        })();
        let hist = match (macd, signal) {
            (Some(m), Some(s)) => Some(m - s),
            _ => None,
        };
        (fast, slow, signal, macd, hist)
    }

    fn rebuild(&mut self, closes: &[f64]) {
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(closes.len());
        }
        self.prev_fast = None;
        self.last_fast = None;
        self.prev_slow = None;
        self.last_slow = None;
        self.prev_signal = None;
        self.last_signal = None;

        for i in 0..closes.len() {
            let prev_fast = self.last_fast;
            let prev_slow = self.last_slow;
            let prev_signal = self.last_signal;
            let (fast, slow, signal, macd, hist) =
                self.step_at(closes, i, prev_fast, prev_slow, prev_signal);
            self.prev_fast = prev_fast;
            self.prev_slow = prev_slow;
            self.prev_signal = prev_signal;
            self.last_fast = fast;
            self.last_slow = slow;
            self.last_signal = signal;
            self.plots[0].values.push(hist);
            self.plots[1].values.push(macd);
            self.plots[2].values.push(signal);
        }
    }

    fn update_last(&mut self, closes: &[f64]) -> bool {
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
        let signal_seed_idx = self.slow_period + self.signal_period - 2;
        if index >= self.fast_period && self.prev_fast.is_none() {
            return false;
        }
        if index >= self.slow_period && self.prev_slow.is_none() {
            return false;
        }
        if index > signal_seed_idx && self.prev_signal.is_none() {
            return false;
        }
        if index == signal_seed_idx
            && self.plots[1].values[(self.slow_period - 1)..index]
                .iter()
                .any(Option::is_none)
        {
            return false;
        }
        let (fast, slow, signal, macd, hist) = self.step_at(
            closes,
            index,
            self.prev_fast,
            self.prev_slow,
            self.prev_signal,
        );
        self.last_fast = fast;
        self.last_slow = slow;
        self.last_signal = signal;
        self.plots[0].values[index] = hist;
        self.plots[1].values[index] = macd;
        self.plots[2].values[index] = signal;
        true
    }

    fn append_one(&mut self, closes: &[f64]) -> bool {
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() + 1 != closes.len())
        {
            return false;
        }
        let index = closes.len() - 1;
        let signal_seed_idx = self.slow_period + self.signal_period - 2;
        if index >= self.fast_period && self.last_fast.is_none() {
            return false;
        }
        if index >= self.slow_period && self.last_slow.is_none() {
            return false;
        }
        if index > signal_seed_idx && self.last_signal.is_none() {
            return false;
        }
        if index == signal_seed_idx
            && self.plots[1].values[(self.slow_period - 1)..index]
                .iter()
                .any(Option::is_none)
        {
            return false;
        }
        let prev_fast = self.last_fast;
        let prev_slow = self.last_slow;
        let prev_signal = self.last_signal;
        let (fast, slow, signal, macd, hist) =
            self.step_at(closes, index, prev_fast, prev_slow, prev_signal);
        self.prev_fast = prev_fast;
        self.prev_slow = prev_slow;
        self.prev_signal = prev_signal;
        self.last_fast = fast;
        self.last_slow = slow;
        self.last_signal = signal;
        self.plots[0].values.push(hist);
        self.plots[1].values.push(macd);
        self.plots[2].values.push(signal);
        true
    }
}

impl Indicator for Macd {
    fn name(&self) -> &str {
        "MACD"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let closes = store.closes();
        let values_len = self.plots[0].values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(closes),
            SyncPlan::Appended => self.append_one(closes),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(closes);
                true
            }
        });
        self.state = state;
        update
    }
}
