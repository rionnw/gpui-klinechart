//! Public chart style contract and partial overrides.
//!
//! All visual styling is explicit data owned by the caller: built-in themes
//! produce a complete [`ChartStyle`], and hosts can apply partial
//! [`ChartStyleOverrides`] on top. No module reads host/global themes.

mod chart;
mod color;
mod error;
mod format;
mod histogram;
mod line;
mod series;

pub use chart::{ChartStyle, ChartStyleOverrides, TimeFormatter, ValueFormatter};
pub use color::Color;
pub use error::StyleError;
pub(crate) use format::{
    format_pane_label, format_time_label, format_time_tick_label, value_tick_metrics,
};
pub use histogram::{HistogramColorMode, HistogramStyle, HistogramStyleOverrides};
pub use line::{LinePattern, LineStyle, LineStyleOverrides, LineType, PointShape};
pub(crate) use series::decimals_for_step;
pub use series::{
    AreaStyle, BarColorOverride, BaselineStyle, MainSeriesAppearance, MainSeriesStyle,
    SeriesAppearance, SeriesStyle, ValueFormat,
};

pub(super) fn check_positive(field: &'static str, value: f32) -> Result<(), StyleError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(StyleError::InvalidPositiveValue { field, value })
    }
}

#[cfg(test)]
mod tests;
