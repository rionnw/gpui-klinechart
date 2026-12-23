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
mod trend;

pub use chart::{ChartStyle, ChartStyleOverrides, TimeFormatter, ValueFormatter};
pub use color::Color;
pub use error::StyleError;
pub use format::TimeZoneOffsetResolver;
#[cfg(test)]
pub(crate) use format::format_time_tick_label;
pub(crate) use format::{
    format_pane_label, format_pane_label_into, format_time_label, format_time_label_into,
    format_time_tick_label_into, hash_value_format, value_tick_metrics,
};
pub use histogram::{HistogramColorMode, HistogramStyle, HistogramStyleOverrides};
pub use line::{LinePattern, LineStyle, LineStyleOverrides, LineType, PointShape};
pub(crate) use series::decimals_for_step;
pub use series::{
    AreaStyle, BarColorOverride, BaselineStyle, MainSeriesAppearance, MainSeriesStyle,
    SeriesAppearance, SeriesStyle, ValueFormat,
};
pub use trend::TrendPalette;

pub(super) fn check_positive(field: &'static str, value: f32) -> Result<(), StyleError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(StyleError::InvalidPositiveValue { field, value })
    }
}

pub(super) fn check_non_negative(field: &'static str, value: f32) -> Result<(), StyleError> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(StyleError::InvalidNonNegativeValue { field, value })
    }
}

#[cfg(feature = "serde")]
pub(super) mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<T, S>(
        value: &Option<Option<T>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        T: Serialize,
        S: Serializer,
    {
        match value {
            Some(inner) => inner.serialize(serializer),
            None => serializer.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
    where
        T: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}

#[cfg(test)]
mod tests;
