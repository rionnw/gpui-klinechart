//! Derived scalar smoothing helpers and indicator-on-indicator composition.

use std::fmt;

use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate};

/// Smoothing method applied by [`DerivedIndicator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SmoothingMethod {
    /// Simple moving average over finite input samples.
    Sma,
    /// Exponential moving average seeded by the first `period` consecutive
    /// finite input samples.
    Ema,
}

impl fmt::Display for SmoothingMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sma => f.write_str("SMA"),
            Self::Ema => f.write_str("EMA"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct EmaStepState {
    valid_count: usize,
    seed_sum: f64,
    ema: Option<f64>,
}

#[inline]
fn finite_opt(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

fn sma_step(
    values: &[Option<f64>],
    index: usize,
    period: usize,
    prev_valid_count: usize,
) -> (usize, Option<f64>) {
    if finite_opt(values[index]).is_none() {
        return (0, None);
    }
    let valid_count = prev_valid_count.saturating_add(1);
    if valid_count < period {
        return (valid_count, None);
    }
    let start = index + 1 - period;
    let mut sum = 0.0;
    for &entry in &values[start..=index] {
        let Some(v) = finite_opt(entry) else {
            return (0, None);
        };
        sum += v;
    }
    (valid_count, Some(sum / period as f64))
}

fn ema_step(
    prev: EmaStepState,
    input: Option<f64>,
    period: usize,
    alpha: f64,
) -> (EmaStepState, Option<f64>) {
    let Some(x) = finite_opt(input) else {
        return (EmaStepState::default(), None);
    };
    if let Some(prev_ema) = prev.ema {
        let next_ema = x.mul_add(alpha, prev_ema * (1.0 - alpha));
        (
            EmaStepState {
                valid_count: prev.valid_count,
                seed_sum: prev.seed_sum,
                ema: Some(next_ema),
            },
            Some(next_ema),
        )
    } else {
        let valid_count = prev.valid_count + 1;
        let seed_sum = prev.seed_sum + x;
        if valid_count == period {
            let seed = seed_sum / period as f64;
            (
                EmaStepState {
                    valid_count,
                    seed_sum,
                    ema: Some(seed),
                },
                Some(seed),
            )
        } else {
            (
                EmaStepState {
                    valid_count,
                    seed_sum,
                    ema: None,
                },
                None,
            )
        }
    }
}

/// Computes a Simple Moving Average over an arbitrary optional scalar series.
///
/// Leading `None` warm-up values are skipped. Whenever a `None` gap or a
/// non-finite value (`NaN`, `±inf`) appears, the output at that index is `None`
/// and the active window resets until `period` consecutive finite `Some` values
/// are observed again.
///
/// # Errors
///
/// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
pub fn try_sma_series(
    values: &[Option<f64>],
    period: usize,
) -> Result<Vec<Option<f64>>, IndicatorError> {
    if period == 0 {
        return Err(IndicatorError::InvalidPeriod { period });
    }
    let mut out = Vec::with_capacity(values.len());
    let mut valid_count = 0;
    for i in 0..values.len() {
        let (next_count, smoothed) = sma_step(values, i, period, valid_count);
        valid_count = next_count;
        out.push(smoothed);
    }
    Ok(out)
}

/// Computes an Exponential Moving Average over an arbitrary optional scalar
/// series using `alpha = 2.0 / (period + 1.0)`.
///
/// Leading `None` warm-up values are skipped and the EMA seeds with the simple
/// average of the first `period` consecutive finite `Some` values. Whenever a
/// `None` gap or a non-finite value (`NaN`, `±inf`) appears, the output at that
/// index is `None` and the EMA resets cleanly until `period` consecutive finite
/// `Some` values seed it again.
///
/// # Errors
///
/// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
pub fn try_ema_series(
    values: &[Option<f64>],
    period: usize,
) -> Result<Vec<Option<f64>>, IndicatorError> {
    if period == 0 {
        return Err(IndicatorError::InvalidPeriod { period });
    }
    let alpha = 2.0 / (period as f64 + 1.0);
    let mut out = Vec::with_capacity(values.len());
    let mut state = EmaStepState::default();
    for &entry in values {
        let (next_state, smoothed) = ema_step(state, entry, period, alpha);
        state = next_state;
        out.push(smoothed);
    }
    Ok(out)
}

/// Indicator-on-indicator wrapper that smooths one named output plot of a
/// source [`Indicator`] with [`SmoothingMethod::Sma`] or
/// [`SmoothingMethod::Ema`].
///
/// Emits a single line plot with stable id `"smoothed"` and title
/// `"{method}({period}) of {source_plot_title}"` (for example
/// `"SMA(9) of RSI(14)"`). Delegates [`Indicator::sync`] to the wrapped source
/// first and maintains snapshot rollback state so incremental `UpdatedLast` /
/// `Appended` updates match fresh [`try_sma_series`] / [`try_ema_series`]
/// bit-for-bit.
pub struct DerivedIndicator {
    source: Box<dyn Indicator>,
    source_plot_id: String,
    method: SmoothingMethod,
    period: usize,
    plot: IndicatorPlot,
    prev_sma_valid_count: usize,
    last_sma_valid_count: usize,
    prev_ema_state: EmaStepState,
    last_ema_state: EmaStepState,
}

impl DerivedIndicator {
    /// Creates a derived smoothing indicator over `source`'s `source_plot_id`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`, or
    /// [`IndicatorError::PlotNotFound`] when `source` has no plot matching
    /// `source_plot_id`.
    pub fn try_new(
        source: Box<dyn Indicator>,
        source_plot_id: impl Into<String>,
        method: SmoothingMethod,
        period: usize,
    ) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        let source_plot_id = source_plot_id.into();
        let source_title = source
            .plot(&source_plot_id)
            .ok_or_else(|| IndicatorError::PlotNotFound {
                plot_id: source_plot_id.clone(),
            })?
            .title()
            .to_owned();
        let title = format!("{method}({period}) of {source_title}");
        Ok(Self {
            source,
            source_plot_id,
            method,
            period,
            plot: IndicatorPlot::line("smoothed", title),
            prev_sma_valid_count: 0,
            last_sma_valid_count: 0,
            prev_ema_state: EmaStepState::default(),
            last_ema_state: EmaStepState::default(),
        })
    }

    /// Smoothing method applied to the source plot.
    #[must_use]
    pub fn method(&self) -> SmoothingMethod {
        self.method
    }

    /// Smoothing period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Stable identifier of the smoothed source plot.
    #[must_use]
    pub fn source_plot_id(&self) -> &str {
        &self.source_plot_id
    }

    /// Read-only access to the wrapped source indicator.
    #[must_use]
    pub fn source(&self) -> &dyn Indicator {
        self.source.as_ref()
    }

    fn alpha(&self) -> f64 {
        2.0 / (self.period as f64 + 1.0)
    }

    fn rebuild(&mut self, len: usize) {
        self.plot.values.clear();
        self.plot.values.reserve(len);
        self.prev_sma_valid_count = 0;
        self.last_sma_valid_count = 0;
        self.prev_ema_state = EmaStepState::default();
        self.last_ema_state = EmaStepState::default();

        let Some(source_values) = self
            .source
            .plot(&self.source_plot_id)
            .map(IndicatorPlot::values)
        else {
            self.plot.values.resize(len, None);
            return;
        };
        let copy_len = len.min(source_values.len());
        match self.method {
            SmoothingMethod::Sma => {
                for i in 0..copy_len {
                    let prev = self.last_sma_valid_count;
                    let (next, smoothed) = sma_step(source_values, i, self.period, prev);
                    self.prev_sma_valid_count = prev;
                    self.last_sma_valid_count = next;
                    self.plot.values.push(smoothed);
                }
            }
            SmoothingMethod::Ema => {
                let alpha = self.alpha();
                for &entry in &source_values[..copy_len] {
                    let prev = self.last_ema_state;
                    let (next, smoothed) = ema_step(prev, entry, self.period, alpha);
                    self.prev_ema_state = prev;
                    self.last_ema_state = next;
                    self.plot.values.push(smoothed);
                }
            }
        }
        if copy_len < len {
            self.plot.values.resize(len, None);
            self.prev_sma_valid_count = 0;
            self.last_sma_valid_count = 0;
            self.prev_ema_state = EmaStepState::default();
            self.last_ema_state = EmaStepState::default();
        }
    }
}

impl Indicator for DerivedIndicator {
    fn name(&self) -> &str {
        self.plot.title()
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let source_update = self.source.sync(store);
        let len = store.len();
        let values_len = self.plot.values.len();

        if let Some(source_values) = self
            .source
            .plot(&self.source_plot_id)
            .map(IndicatorPlot::values)
            && source_values.len() == len
        {
            match source_update {
                IndicatorUpdate::Unchanged if values_len == len => {
                    return IndicatorUpdate::Unchanged;
                }
                IndicatorUpdate::UpdatedLast if values_len == len && len > 0 => {
                    let index = len - 1;
                    match self.method {
                        SmoothingMethod::Sma => {
                            let (next, smoothed) = sma_step(
                                source_values,
                                index,
                                self.period,
                                self.prev_sma_valid_count,
                            );
                            self.last_sma_valid_count = next;
                            self.plot.values[index] = smoothed;
                        }
                        SmoothingMethod::Ema => {
                            let alpha = self.alpha();
                            let (next, smoothed) = ema_step(
                                self.prev_ema_state,
                                source_values[index],
                                self.period,
                                alpha,
                            );
                            self.last_ema_state = next;
                            self.plot.values[index] = smoothed;
                        }
                    }
                    return IndicatorUpdate::UpdatedLast;
                }
                IndicatorUpdate::Appended if values_len + 1 == len => {
                    let index = len - 1;
                    match self.method {
                        SmoothingMethod::Sma => {
                            let prev = self.last_sma_valid_count;
                            let (next, smoothed) =
                                sma_step(source_values, index, self.period, prev);
                            self.prev_sma_valid_count = prev;
                            self.last_sma_valid_count = next;
                            self.plot.values.push(smoothed);
                        }
                        SmoothingMethod::Ema => {
                            let alpha = self.alpha();
                            let prev = self.last_ema_state;
                            let (next, smoothed) =
                                ema_step(prev, source_values[index], self.period, alpha);
                            self.prev_ema_state = prev;
                            self.last_ema_state = next;
                            self.plot.values.push(smoothed);
                        }
                    }
                    return IndicatorUpdate::Appended;
                }
                _ => {}
            }
        }

        self.rebuild(len);
        IndicatorUpdate::Rebuilt
    }
}
