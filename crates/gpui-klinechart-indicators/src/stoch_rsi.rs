use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, Rsi};

/// Stochastic RSI oscillator emitting two line plots (`"k"` and `"d"`).
///
/// Computes Wilder [`Rsi`] over closing prices, applies a rolling stochastic
/// oscillator over `stoch_period` RSI values, and smooths the result with two
/// simple moving averages (`k_smooth` for `%K`, `d_smooth` for `%D`):
///
/// - `raw_stoch = (rsi - min_rsi) / (max_rsi - min_rsi) * 100.0`
/// - When `max_rsi == min_rsi` (flat RSI window), `raw_stoch` outputs `0.0`.
/// - `%K = SMA(raw_stoch, k_smooth)`
/// - `%D = SMA(%K, d_smooth)`
///
/// Embeds [`Rsi`] internally so incremental `UpdatedLast` / `Appended` updates
/// reuse Wilder RSI rollback state and match full rebuilds bit-for-bit.
#[derive(Debug, Clone)]
pub struct StochRsi {
    rsi: Rsi,
    stoch_period: usize,
    k_smooth: usize,
    d_smooth: usize,
    raw_stoch: Vec<Option<f64>>,
    plots: [IndicatorPlot; 2],
}

impl StochRsi {
    /// Wilder RSI lookback period in bars.
    #[must_use]
    pub fn rsi_period(&self) -> usize {
        self.rsi.period()
    }

    /// Stochastic high/low window length applied to RSI values.
    #[must_use]
    pub fn stoch_period(&self) -> usize {
        self.stoch_period
    }

    /// Simple moving average smoothing period for `%K`.
    #[must_use]
    pub fn k_smooth(&self) -> usize {
        self.k_smooth
    }

    /// Simple moving average smoothing period for `%D`.
    #[must_use]
    pub fn d_smooth(&self) -> usize {
        self.d_smooth
    }

    /// Plot identifier for the `%K` line (`"k"`).
    pub const PLOT_K: &'static str = "k";
    /// Plot identifier for the `%D` line (`"d"`).
    pub const PLOT_D: &'static str = "d";

    /// Creates a Stochastic RSI indicator with all four periods `>= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any period is `0`.
    pub fn try_new(
        rsi_period: usize,
        stoch_period: usize,
        k_smooth: usize,
        d_smooth: usize,
    ) -> Result<Self, IndicatorError> {
        let rsi = Rsi::new(rsi_period)?;
        for period in [stoch_period, k_smooth, d_smooth] {
            if period == 0 {
                return Err(IndicatorError::InvalidPeriod { period });
            }
        }
        Ok(Self {
            rsi,
            stoch_period,
            k_smooth,
            d_smooth,
            raw_stoch: Vec::new(),
            plots: [
                IndicatorPlot::line(
                    Self::PLOT_K,
                    format!("StochRSI({rsi_period},{stoch_period},{k_smooth},{d_smooth}) K"),
                ),
                IndicatorPlot::line(Self::PLOT_D, "D"),
            ],
        })
    }

    fn compute_raw_stoch(rsi_values: &[Option<f64>], index: usize, period: usize) -> Option<f64> {
        let start = (index + 1).checked_sub(period)?;
        let current = rsi_values[index]?;
        let mut min_r = f64::INFINITY;
        let mut max_r = f64::NEG_INFINITY;
        for entry in &rsi_values[start..=index] {
            let value = (*entry)?;
            min_r = min_r.min(value);
            max_r = max_r.max(value);
        }
        let span = max_r - min_r;
        if span == 0.0 {
            Some(0.0)
        } else {
            Some((current - min_r) / span * 100.0)
        }
    }

    fn compute_sma(values: &[Option<f64>], index: usize, period: usize) -> Option<f64> {
        let start = (index + 1).checked_sub(period)?;
        let mut sum = 0.0;
        for entry in &values[start..=index] {
            sum += (*entry)?;
        }
        Some(sum / period as f64)
    }

    fn rebuild(&mut self, len: usize) {
        let rsi_values = self.rsi.values();
        self.raw_stoch.clear();
        self.raw_stoch.reserve(len);
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(len);
        }
        for i in 0..len {
            let raw = Self::compute_raw_stoch(rsi_values, i, self.stoch_period);
            self.raw_stoch.push(raw);
            let k = Self::compute_sma(&self.raw_stoch, i, self.k_smooth);
            self.plots[0].values.push(k);
            let d = Self::compute_sma(&self.plots[0].values, i, self.d_smooth);
            self.plots[1].values.push(d);
        }
    }
}

impl Indicator for StochRsi {
    fn name(&self) -> &str {
        "StochRSI"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let rsi_update = self.rsi.sync(store);
        let len = store.len();
        let rsi_values = self.rsi.values();
        let aligned_len = self.raw_stoch.len();
        let plots_aligned = self.plots.iter().all(|p| p.values.len() == aligned_len);

        if plots_aligned && rsi_values.len() == len {
            match rsi_update {
                IndicatorUpdate::Unchanged if aligned_len == len => {
                    return IndicatorUpdate::Unchanged;
                }
                IndicatorUpdate::UpdatedLast if aligned_len == len && len > 0 => {
                    let index = len - 1;
                    self.raw_stoch[index] =
                        Self::compute_raw_stoch(rsi_values, index, self.stoch_period);
                    self.plots[0].values[index] =
                        Self::compute_sma(&self.raw_stoch, index, self.k_smooth);
                    self.plots[1].values[index] =
                        Self::compute_sma(&self.plots[0].values, index, self.d_smooth);
                    return IndicatorUpdate::UpdatedLast;
                }
                IndicatorUpdate::Appended if aligned_len + 1 == len => {
                    let index = len - 1;
                    let raw = Self::compute_raw_stoch(rsi_values, index, self.stoch_period);
                    self.raw_stoch.push(raw);
                    let k = Self::compute_sma(&self.raw_stoch, index, self.k_smooth);
                    self.plots[0].values.push(k);
                    let d = Self::compute_sma(&self.plots[0].values, index, self.d_smooth);
                    self.plots[1].values.push(d);
                    return IndicatorUpdate::Appended;
                }
                _ => {}
            }
        }

        self.rebuild(len);
        IndicatorUpdate::Rebuilt
    }
}
