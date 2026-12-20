//! Error types and lightweight stable overlay identifiers.

use std::fmt;

use gpui_klinechart::PaneId;
use thiserror::Error;

/// Stable identifier assigned to a registered price line in
/// `PriceLinePrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PriceLineId(pub(crate) u64);

impl PriceLineId {
    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PriceLineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier assigned to a registered drawing shape in
/// `ShapesPrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId(pub(crate) u64);

impl ShapeId {
    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ShapeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier assigned to a registered band fill in
/// `BandFillPrimitive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BandFillId(pub(crate) u64);

impl BandFillId {
    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for BandFillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Concrete errors returned by fallible overlay constructors and mutations.
///
/// Every fallible API in `gpui-klinechart-overlays` validates all inputs before
/// mutating state, guaranteeing zero partial updates on error.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum OverlayError {
    /// Time interval or background band does not satisfy `start < end`.
    #[error("time band {index} must satisfy start < end, got {start}..{end}")]
    InvalidBand {
        /// Zero-based index of the offending band in the input slice.
        index: usize,
        /// Start timestamp of the offending band.
        start: i64,
        /// End timestamp of the offending band.
        end: i64,
    },
    /// Floating-point field is `NaN` or infinite.
    #[error("overlay field {field} must be finite, got {value}")]
    InvalidFiniteValue {
        /// Field name.
        field: &'static str,
        /// Offending value.
        value: f64,
    },
    /// Dimension or stroke width is not finite and strictly positive.
    #[error("overlay field {field} must be finite and positive, got {value}")]
    InvalidPositiveValue {
        /// Field name.
        field: &'static str,
        /// Offending value.
        value: f32,
    },
    /// Floating-point field falls outside its inclusive valid range.
    #[error("overlay field {field} must be within {min}..={max}, got {value}")]
    InvalidRange {
        /// Field name.
        field: &'static str,
        /// Offending value.
        value: f32,
        /// Inclusive lower bound.
        min: f32,
        /// Inclusive upper bound.
        max: f32,
    },
    /// Integer count field falls outside its inclusive valid range.
    #[error("overlay field {field} must be within {min}..={max}, got {value}")]
    InvalidCount {
        /// Field name.
        field: &'static str,
        /// Offending count.
        value: usize,
        /// Inclusive lower bound.
        min: usize,
        /// Inclusive upper bound.
        max: usize,
    },
    /// Required identifier string is empty or whitespace-only.
    #[error("overlay id field {field} must not be empty")]
    EmptyId {
        /// Field name.
        field: &'static str,
    },
    /// Duplicate identifier encountered inside a single collection.
    #[error("duplicate overlay id {id}")]
    DuplicateId {
        /// Offending duplicate identifier.
        id: String,
    },
    /// Price line identifier does not exist in `PriceLinePrimitive`.
    #[error("price line {line_id} is not registered")]
    PriceLineNotFound {
        /// Missing price line identifier.
        line_id: PriceLineId,
    },
    /// Shape identifier does not exist in `ShapesPrimitive`.
    #[error("shape {shape_id} is not registered")]
    ShapeNotFound {
        /// Missing shape identifier.
        shape_id: ShapeId,
    },
    /// Band fill identifier does not exist in `BandFillPrimitive`.
    #[error("band fill {band_id} is not registered")]
    BandFillNotFound {
        /// Missing band fill identifier.
        band_id: BandFillId,
    },
    /// Subpane identifier is empty or whitespace-only.
    #[error("invalid pane id {pane_id:?}: must not be empty or whitespace-only")]
    InvalidPaneId {
        /// Rejected pane identifier.
        pane_id: String,
    },
}

#[allow(dead_code)]
pub(crate) fn validate_pane(pane: &PaneId) -> Result<(), OverlayError> {
    if let PaneId::Named(id) = pane
        && id.trim().is_empty()
    {
        return Err(OverlayError::InvalidPaneId {
            pane_id: id.to_string(),
        });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_finite(field: &'static str, value: f64) -> Result<(), OverlayError> {
    if !value.is_finite() {
        return Err(OverlayError::InvalidFiniteValue { field, value });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_positive(field: &'static str, value: f32) -> Result<(), OverlayError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(OverlayError::InvalidPositiveValue { field, value });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_range(
    field: &'static str,
    value: f32,
    min: f32,
    max: f32,
) -> Result<(), OverlayError> {
    if !value.is_finite() || value < min || value > max {
        return Err(OverlayError::InvalidRange {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_count(
    field: &'static str,
    value: usize,
    min: usize,
    max: usize,
) -> Result<(), OverlayError> {
    if value < min || value > max {
        return Err(OverlayError::InvalidCount {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_non_empty_id(field: &'static str, id: &str) -> Result<(), OverlayError> {
    if id.trim().is_empty() {
        return Err(OverlayError::EmptyId { field });
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn validate_line_pattern(
    pattern: gpui_klinechart::LinePattern,
) -> Result<(), OverlayError> {
    if let gpui_klinechart::LinePattern::Dashed { dash, gap } = pattern {
        validate_positive("dash", dash)?;
        validate_positive("gap", gap)?;
    }
    Ok(())
}
