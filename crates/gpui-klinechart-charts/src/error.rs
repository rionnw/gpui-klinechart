//! Error types returned by companion chart validation helpers.

use gpui_klinechart::StyleError;
use thiserror::Error;

/// Errors returned when validating companion chart styles or inputs.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum ChartsError {
    /// A floating-point parameter that must be finite and strictly positive was invalid.
    #[error("field '{field}' must be finite and positive, got {value}")]
    InvalidPositiveValue {
        /// Name of the offending field.
        field: &'static str,
        /// Rejected value.
        value: f32,
    },
    /// A floating-point parameter that must be finite and non-negative was invalid.
    #[error("field '{field}' must be finite and non-negative, got {value}")]
    InvalidNonNegativeValue {
        /// Name of the offending field.
        field: &'static str,
        /// Rejected value.
        value: f32,
    },
    /// A floating-point value that must be finite was `NaN` or infinite.
    #[error("field '{field}' must be finite, got {value}")]
    InvalidFiniteValue {
        /// Name of the offending field.
        field: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// Padding fraction fell outside `[0.0, 0.5)` or was non-finite.
    #[error("padding_fraction must be finite and in [0.0, 0.5), got {value}")]
    InvalidPaddingFraction {
        /// Rejected padding fraction.
        value: f64,
    },
    /// A ratio or bounded numeric parameter fell outside its valid range or was non-finite.
    #[error("field '{field}' must be finite and within its valid range, got {value}")]
    InvalidRatio {
        /// Name of the offending field.
        field: &'static str,
        /// Rejected ratio value.
        value: f32,
    },
    /// Explicit vertical value range was non-finite or had `min >= max`.
    #[error("value_range must be finite with min < max, got ({min}, {max})")]
    InvalidValueRange {
        /// Rejected lower bound.
        min: f64,
        /// Rejected upper bound.
        max: f64,
    },
    /// Diverging color domain was non-finite or violated `min < center < max`.
    #[error("color domain must be finite with min < center < max, got ({min}, {center}, {max})")]
    InvalidColorDomain {
        /// Rejected lower bound.
        min: f64,
        /// Rejected center value.
        center: f64,
        /// Rejected upper bound.
        max: f64,
    },
    /// Horizontal slot count was zero.
    #[error("total_slots must be greater than zero, got {slots}")]
    InvalidTotalSlots {
        /// Rejected slot count.
        slots: usize,
    },
    /// A count parameter fell below its minimum allowed value.
    #[error("field '{field}' must be at least {min}, got {value}")]
    InvalidCount {
        /// Name of the offending field.
        field: &'static str,
        /// Minimum allowed count.
        min: usize,
        /// Rejected count value.
        value: usize,
    },
    /// A probability or confidence level fell outside `(0.0, 1.0)` or was non-finite.
    #[error("field '{field}' must be finite and in (0.0, 1.0), got {value}")]
    InvalidProbability {
        /// Name of the offending field.
        field: &'static str,
        /// Rejected probability value.
        value: f64,
    },
    /// Underlying line or color style validation failed.
    #[error(transparent)]
    Style(#[from] StyleError),
}
