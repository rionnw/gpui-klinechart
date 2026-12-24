use std::collections::VecDeque;

use gpui_klinechart_core::BarStore;

use crate::{
    Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState,
    fill_rolling_extrema, window_high_low,
};

/// Williams %R momentum oscillator emitting a single line plot (`"wr"`).
///
/// Computes `((highest_high - close) / (highest_high - lowest_low)) * -100.0`
/// over the rolling `period`-bar window, producing values in `[-100.0, 0.0]`.
/// When `highest_high == lowest_low` (flat range), outputs `0.0`. Signed
/// `-0.0` (when `close == highest_high`) is normalized to `+0.0`.
///
/// Uses a shared monotonic deque for `O(N)` full rebuilds and `O(period)` tail
/// updates matching rebuild output bit-for-bit.
#[derive(Debug, Clone)]
pub struct WilliamsR {
    period: usize,
    plot: IndicatorPlot,
    deque: VecDeque<usize>,
    hi_buf: Vec<f64>,
    lo_buf: Vec<f64>,
    state: SyncState,
}

impl WilliamsR {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the Williams %R line (`"wr"`).
    pub const PLOT_WR: &'static str = "wr";

    /// Creates a Williams %R indicator with `period >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        Ok(Self {
            period,
            plot: IndicatorPlot::line(Self::PLOT_WR, format!("%R({period})")),
            deque: VecDeque::new(),
            hi_buf: Vec::new(),
            lo_buf: Vec::new(),
            state: SyncState::new(),
        })
    }

    fn wr_value(hi: f64, lo: f64, close: f64) -> f64 {
        let span = hi - lo;
        if span == 0.0 {
            return 0.0;
        }
        let value = ((hi - close) / span) * -100.0;
        if value == 0.0 { 0.0 } else { value }
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        let len = highs.len().min(lows.len()).min(closes.len());
        self.plot.values.clear();
        self.plot.values.reserve(len);
        if len == 0 {
            return;
        }
        fill_rolling_extrema(
            &highs[..len],
            self.period,
            true,
            &mut self.deque,
            &mut self.hi_buf,
        );
        fill_rolling_extrema(
            &lows[..len],
            self.period,
            false,
            &mut self.deque,
            &mut self.lo_buf,
        );
        for i in 0..len {
            if i + 1 < self.period {
                self.plot.values.push(None);
            } else {
                self.plot.values.push(Some(Self::wr_value(
                    self.hi_buf[i],
                    self.lo_buf[i],
                    closes[i],
                )));
            }
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        let len = highs.len().min(lows.len()).min(closes.len());
        let Some(index) = len.checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != len {
            return false;
        }
        self.plot.values[index] = window_high_low(highs, lows, index, self.period)
            .map(|(hi, lo)| Self::wr_value(hi, lo, closes[index]));
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        let len = highs.len().min(lows.len()).min(closes.len());
        if self.plot.values.len() + 1 != len {
            return false;
        }
        let index = len - 1;
        self.plot.values.push(
            window_high_low(highs, lows, index, self.period)
                .map(|(hi, lo)| Self::wr_value(hi, lo, closes[index])),
        );
        true
    }
}

impl Indicator for WilliamsR {
    fn name(&self) -> &str {
        "Williams %R"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let values_len = self.plot.values.len();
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
