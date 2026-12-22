//! Style validation errors.

use thiserror::Error;

/// Errors returned when validating a [`crate::style::ChartStyle`] or applying overrides.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum StyleError {
    /// A size/line width/dash field must be finite and strictly positive.
    #[error("style field {field} must be finite and positive, got {value}")]
    InvalidPositiveValue {
        /// Name of the invalid field.
        field: &'static str,
        /// Rejected value.
        value: f32,
    },
    /// A radius/inset field must be finite and non-negative.
    #[error("style field {field} must be finite and non-negative, got {value}")]
    InvalidNonNegativeValue {
        /// Name of the invalid field.
        field: &'static str,
        /// Rejected value.
        value: f32,
    },
    /// A font family configuration string is empty.
    #[error("style field font_family must not be empty")]
    EmptyFontFamily,
    /// A numeric style field must be finite.
    #[error("style field {field} must be finite, got {value}")]
    InvalidFiniteValue {
        /// Name of the invalid field.
        field: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// A double-precision numeric style field must be finite and strictly positive.
    #[error("style field {field} must be finite and positive, got {value}")]
    InvalidPositiveNumber {
        /// Name of the invalid field.
        field: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// A candlestick or histogram width ratio must be finite and within `(0, 1]`.
    #[error("width ratio must be finite and in (0, 1], got {value}")]
    InvalidWidthRatio {
        /// Rejected width ratio.
        value: f32,
    },
    /// A non-negative histogram plot cannot use a negative baseline.
    #[error("histogram baseline must be non-negative for a non-negative plot, got {value}")]
    NegativeHistogramBaseline {
        /// Rejected baseline.
        value: f64,
    },
}
