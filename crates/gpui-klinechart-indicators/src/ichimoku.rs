use std::collections::VecDeque;

use gpui_klinechart_core::BarStore;

use crate::{
    Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState,
    fill_rolling_extrema, window_midpoint,
};

/// Ichimoku Kinko Hyo emitting five bar-aligned line plots:
/// `"tenkan"`, `"kijun"`, `"senkou_a"`, `"senkou_b"`, and `"chikou"`.
///
/// All five plots align 1:1 with [`BarStore::len`]:
/// - `"senkou_a"` / `"senkou_b"` are shifted backward into display alignment so
///   `i >= displacement` reads `(tenkan[i - displacement] + kijun[i - displacement]) * 0.5`
///   and the `span_b_period` midpoint ending at `i - displacement`.
/// - `"chikou"` at `i` stores `closes.get(i + displacement)`.
///
/// # Live-Sync Behavior
///
/// Once `store.len() > displacement`, each incremental `update_last` or
/// `append_one` mutates interior index `len - 1 - displacement` in `"chikou"`.
/// Accordingly, [`Indicator::sync`] performs `O(period)` internal updates while
/// returning [`IndicatorUpdate::Rebuilt`] so `IndicatorOverlayController` (and
/// `try_sync_plot_to_value_series`) refresh the interior `"chikou"` sample
/// without staleness (which triggers a full series `ReplaceAll` on downstream
/// adapters).
#[derive(Debug, Clone)]
pub struct Ichimoku {
    conversion_period: usize,
    base_period: usize,
    span_b_period: usize,
    displacement: usize,
    plots: [IndicatorPlot; 5],
    deque: VecDeque<usize>,
    hi_buf: Vec<f64>,
    lo_buf: Vec<f64>,
    state: SyncState,
}

impl Ichimoku {
    /// Tenkan-sen (conversion line) lookback period.
    #[must_use]
    pub fn conversion_period(&self) -> usize {
        self.conversion_period
    }

    /// Kijun-sen (base line) lookback period.
    #[must_use]
    pub fn base_period(&self) -> usize {
        self.base_period
    }

    /// Senkou Span B lookback period.
    #[must_use]
    pub fn span_b_period(&self) -> usize {
        self.span_b_period
    }

    /// Cloud and Chikou displacement in bars.
    #[must_use]
    pub fn displacement(&self) -> usize {
        self.displacement
    }

    /// Plot identifier for Tenkan-sen (`"tenkan"`).
    pub const PLOT_TENKAN: &'static str = "tenkan";
    /// Plot identifier for Kijun-sen (`"kijun"`).
    pub const PLOT_KIJUN: &'static str = "kijun";
    /// Plot identifier for Senkou Span A (`"senkou_a"`).
    pub const PLOT_SENKOU_A: &'static str = "senkou_a";
    /// Plot identifier for Senkou Span B (`"senkou_b"`).
    pub const PLOT_SENKOU_B: &'static str = "senkou_b";
    /// Plot identifier for Chikou Span (`"chikou"`).
    pub const PLOT_CHIKOU: &'static str = "chikou";

    /// Creates an Ichimoku indicator with all four parameters `>= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any parameter is `0`.
    pub fn try_new(
        conversion_period: usize,
        base_period: usize,
        span_b_period: usize,
        displacement: usize,
    ) -> Result<Self, IndicatorError> {
        Self::new(conversion_period, base_period, span_b_period, displacement)
    }

    /// Creates an Ichimoku indicator with all four parameters `>= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if any parameter is `0`.
    pub fn new(
        conversion_period: usize,
        base_period: usize,
        span_b_period: usize,
        displacement: usize,
    ) -> Result<Self, IndicatorError> {
        for p in [conversion_period, base_period, span_b_period, displacement] {
            if p == 0 {
                return Err(IndicatorError::InvalidPeriod { period: p });
            }
        }
        Ok(Self {
            conversion_period,
            base_period,
            span_b_period,
            displacement,
            plots: [
                IndicatorPlot::line(Self::PLOT_TENKAN, format!("Tenkan({conversion_period})")),
                IndicatorPlot::line(Self::PLOT_KIJUN, format!("Kijun({base_period})")),
                IndicatorPlot::line(Self::PLOT_SENKOU_A, "Senkou A"),
                IndicatorPlot::line(Self::PLOT_SENKOU_B, "Senkou B"),
                IndicatorPlot::line(Self::PLOT_CHIKOU, "Chikou"),
            ],
            deque: VecDeque::new(),
            hi_buf: Vec::new(),
            lo_buf: Vec::new(),
            state: SyncState::new(),
        })
    }

    /// Standard Ichimoku configuration `(9, 26, 52, 26)`.
    #[must_use]
    pub fn standard() -> Self {
        Self::new(9, 26, 52, 26).expect("standard Ichimoku periods are valid")
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        let len = closes.len();
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(len);
        }
        if len == 0 {
            return;
        }

        // Tenkan-sen
        fill_rolling_extrema(
            highs,
            self.conversion_period,
            true,
            &mut self.deque,
            &mut self.hi_buf,
        );
        fill_rolling_extrema(
            lows,
            self.conversion_period,
            false,
            &mut self.deque,
            &mut self.lo_buf,
        );
        for i in 0..len {
            let val =
                (i + 1 >= self.conversion_period).then(|| (self.hi_buf[i] + self.lo_buf[i]) * 0.5);
            self.plots[0].values.push(val);
        }

        // Kijun-sen
        fill_rolling_extrema(
            highs,
            self.base_period,
            true,
            &mut self.deque,
            &mut self.hi_buf,
        );
        fill_rolling_extrema(
            lows,
            self.base_period,
            false,
            &mut self.deque,
            &mut self.lo_buf,
        );
        for i in 0..len {
            let val = (i + 1 >= self.base_period).then(|| (self.hi_buf[i] + self.lo_buf[i]) * 0.5);
            self.plots[1].values.push(val);
        }

        // Senkou Span A (displaced forward by `displacement`, so bar i reads i - displacement)
        let d = self.displacement;
        for i in 0..len {
            let val = if i >= d {
                match (self.plots[0].values[i - d], self.plots[1].values[i - d]) {
                    (Some(t), Some(k)) => Some((t + k) * 0.5),
                    _ => None,
                }
            } else {
                None
            };
            self.plots[2].values.push(val);
        }

        // Senkou Span B
        fill_rolling_extrema(
            highs,
            self.span_b_period,
            true,
            &mut self.deque,
            &mut self.hi_buf,
        );
        fill_rolling_extrema(
            lows,
            self.span_b_period,
            false,
            &mut self.deque,
            &mut self.lo_buf,
        );
        for i in 0..len {
            let val = if i >= d {
                let src = i - d;
                (src + 1 >= self.span_b_period).then(|| (self.hi_buf[src] + self.lo_buf[src]) * 0.5)
            } else {
                None
            };
            self.plots[3].values.push(val);
        }

        // Chikou Span (lagging line: bar i stores close[i + displacement])
        for i in 0..len {
            self.plots[4].values.push(closes.get(i + d).copied());
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> Option<bool> {
        let len = closes.len();
        let index = len.checked_sub(1)?;
        if self.plots.iter().any(|p| p.values.len() != len) {
            return None;
        }
        let d = self.displacement;
        self.plots[0].values[index] = window_midpoint(highs, lows, index, self.conversion_period);
        self.plots[1].values[index] = window_midpoint(highs, lows, index, self.base_period);
        self.plots[2].values[index] = if index >= d {
            match (
                self.plots[0].values[index - d],
                self.plots[1].values[index - d],
            ) {
                (Some(t), Some(k)) => Some((t + k) * 0.5),
                _ => None,
            }
        } else {
            None
        };
        self.plots[3].values[index] = if index >= d {
            window_midpoint(highs, lows, index - d, self.span_b_period)
        } else {
            None
        };
        self.plots[4].values[index] = None;
        let interior_changed = len > d;
        if interior_changed {
            self.plots[4].values[len - 1 - d] = Some(closes[index]);
        }
        Some(interior_changed)
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> Option<bool> {
        let len = closes.len();
        if self.plots.iter().any(|p| p.values.len() + 1 != len) {
            return None;
        }
        let index = len - 1;
        let d = self.displacement;
        let tenkan = window_midpoint(highs, lows, index, self.conversion_period);
        let kijun = window_midpoint(highs, lows, index, self.base_period);
        let senkou_a = if index >= d {
            match (
                self.plots[0].values[index - d],
                self.plots[1].values[index - d],
            ) {
                (Some(t), Some(k)) => Some((t + k) * 0.5),
                _ => None,
            }
        } else {
            None
        };
        let senkou_b = if index >= d {
            window_midpoint(highs, lows, index - d, self.span_b_period)
        } else {
            None
        };
        self.plots[0].values.push(tenkan);
        self.plots[1].values.push(kijun);
        self.plots[2].values.push(senkou_a);
        self.plots[3].values.push(senkou_b);
        self.plots[4].values.push(None);
        let interior_changed = len > d;
        if interior_changed {
            self.plots[4].values[len - 1 - d] = Some(closes[index]);
        }
        Some(interior_changed)
    }
}

impl Indicator for Ichimoku {
    fn name(&self) -> &str {
        "Ichimoku"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let plan = self.state.plan(store, self.plots[0].values.len());
        if matches!(plan, SyncPlan::Unchanged) {
            return IndicatorUpdate::Unchanged;
        }
        let update = match plan {
            SyncPlan::UpdatedLast => match self.update_last(highs, lows, closes) {
                Some(true) => IndicatorUpdate::Rebuilt,
                Some(false) => IndicatorUpdate::UpdatedLast,
                None => {
                    self.rebuild(highs, lows, closes);
                    IndicatorUpdate::Rebuilt
                }
            },
            SyncPlan::Appended => match self.append_one(highs, lows, closes) {
                Some(true) => IndicatorUpdate::Rebuilt,
                Some(false) => IndicatorUpdate::Appended,
                None => {
                    self.rebuild(highs, lows, closes);
                    IndicatorUpdate::Rebuilt
                }
            },
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(highs, lows, closes);
                IndicatorUpdate::Rebuilt
            }
        };
        self.state.record(store);
        update
    }
}
