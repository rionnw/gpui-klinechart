use gpui_klinechart_core::BarStore;

use crate::{Atr, Ema, Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate};

/// Keltner Channels around an exponential moving average using Wilder ATR bands.
///
/// Emits three index-aligned line plots:
/// - `"upper"`: `EMA(close) + multiplier * ATR`
/// - `"middle"`: `EMA(close)`
/// - `"lower"`: `EMA(close) - multiplier * ATR`
///
/// All three plots emit `None` until both internal [`Ema`] and [`Atr`] have
/// warmed up (at bar index `max(ema_period, atr_period) - 1`), guaranteeing
/// `lower <= middle <= upper` wherever values are present.
#[derive(Debug, Clone)]
pub struct KeltnerChannel {
    ema: Ema,
    atr: Atr,
    multiplier: f64,
    plots: [IndicatorPlot; 3],
}

impl KeltnerChannel {
    /// Exponential moving average period for the middle band.
    #[must_use]
    pub fn ema_period(&self) -> usize {
        self.ema.period()
    }

    /// Wilder ATR period for band width.
    #[must_use]
    pub fn atr_period(&self) -> usize {
        self.atr.period()
    }

    /// ATR band multiplier.
    #[must_use]
    pub fn multiplier(&self) -> f64 {
        self.multiplier
    }

    /// Creates a Keltner Channel indicator with `ema_period >= 1`,
    /// `atr_period >= 1`, and finite positive `multiplier`.
    ///
    /// Plot identifier for the Keltner upper band (`"upper"`).
    pub const PLOT_UPPER: &'static str = "upper";
    /// Plot identifier for the Keltner middle EMA band (`"middle"`).
    pub const PLOT_MIDDLE: &'static str = "middle";
    /// Plot identifier for the Keltner lower band (`"lower"`).
    pub const PLOT_LOWER: &'static str = "lower";

    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] if either period is `0`, or
    /// [`IndicatorError::InvalidParameter`] if `multiplier` is non-finite or
    /// `<= 0.0`.
    pub fn try_new(
        ema_period: usize,
        atr_period: usize,
        multiplier: f64,
    ) -> Result<Self, IndicatorError> {
        let ema = Ema::new(ema_period)?;
        let atr = Atr::new(atr_period)?;
        if !multiplier.is_finite() || multiplier <= 0.0 {
            return Err(IndicatorError::InvalidParameter {
                field: "multiplier",
                value: multiplier,
            });
        }
        Ok(Self {
            ema,
            atr,
            multiplier,
            plots: [
                IndicatorPlot::line(
                    Self::PLOT_UPPER,
                    format!("KC({ema_period},{atr_period},{multiplier}) Upper"),
                ),
                IndicatorPlot::line(
                    Self::PLOT_MIDDLE,
                    format!("KC({ema_period},{atr_period},{multiplier}) Mid"),
                ),
                IndicatorPlot::line(
                    Self::PLOT_LOWER,
                    format!("KC({ema_period},{atr_period},{multiplier}) Lower"),
                ),
            ],
        })
    }

    fn band_at(
        ema: Option<f64>,
        atr: Option<f64>,
        multiplier: f64,
    ) -> (Option<f64>, Option<f64>, Option<f64>) {
        match (ema, atr) {
            (Some(mid), Some(a)) => {
                let offset = multiplier * a;
                (Some(mid + offset), Some(mid), Some(mid - offset))
            }
            _ => (None, None, None),
        }
    }

    fn rebuild(&mut self, len: usize) {
        let ema_values = self.ema.values();
        let atr_values = self.atr.values();
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(len);
        }
        for i in 0..len {
            let (u, m, l) = Self::band_at(ema_values[i], atr_values[i], self.multiplier);
            self.plots[0].values.push(u);
            self.plots[1].values.push(m);
            self.plots[2].values.push(l);
        }
    }
}

impl Indicator for KeltnerChannel {
    fn name(&self) -> &str {
        "KC"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let ema_update = self.ema.sync(store);
        let atr_update = self.atr.sync(store);
        let len = store.len();
        let ema_values = self.ema.values();
        let atr_values = self.atr.values();
        let aligned_len = self.plots[0].values.len();
        let plots_aligned = self.plots.iter().all(|p| p.values.len() == aligned_len);

        if plots_aligned && ema_values.len() == len && atr_values.len() == len {
            match (ema_update, atr_update) {
                (IndicatorUpdate::Unchanged, IndicatorUpdate::Unchanged) if aligned_len == len => {
                    return IndicatorUpdate::Unchanged;
                }
                (IndicatorUpdate::UpdatedLast, IndicatorUpdate::UpdatedLast)
                    if aligned_len == len && len > 0 =>
                {
                    let index = len - 1;
                    let (u, m, l) =
                        Self::band_at(ema_values[index], atr_values[index], self.multiplier);
                    self.plots[0].values[index] = u;
                    self.plots[1].values[index] = m;
                    self.plots[2].values[index] = l;
                    return IndicatorUpdate::UpdatedLast;
                }
                (IndicatorUpdate::Appended, IndicatorUpdate::Appended)
                    if aligned_len + 1 == len =>
                {
                    let index = len - 1;
                    let (u, m, l) =
                        Self::band_at(ema_values[index], atr_values[index], self.multiplier);
                    self.plots[0].values.push(u);
                    self.plots[1].values.push(m);
                    self.plots[2].values.push(l);
                    return IndicatorUpdate::Appended;
                }
                _ => {}
            }
        }

        self.rebuild(len);
        IndicatorUpdate::Rebuilt
    }
}
