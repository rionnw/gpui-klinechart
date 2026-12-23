//! Public chart error type shared by the component shell and runtime.

use gpui_klinechart_core::{
    BarStoreError, ChartModelError, ValueScaleError, ValueScaleMode, ValueSeriesError,
};
use thiserror::Error;

use crate::pane::{PaneId, SeriesId, ValueScaleId};
use crate::primitive::PrimitiveId;
use crate::style::StyleError;

/// Errors returned by [`crate::KLineChart`] operations.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum ChartError {
    /// Bar storage mutation failed.
    #[error(transparent)]
    Store(#[from] BarStoreError),
    /// Model-level operation failed.
    #[error(transparent)]
    Model(#[from] ChartModelError),
    /// Style configuration failed.
    #[error(transparent)]
    Style(#[from] StyleError),
    /// A chart option threshold is invalid.
    #[error("chart option {field} has invalid value {value}")]
    InvalidOption {
        /// Name of the invalid option.
        field: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// A subpane identifier must be non-empty.
    #[error("pane id must not be empty")]
    InvalidPaneId,
    /// A value scale identifier must be non-empty.
    #[error("value scale id must not be empty")]
    InvalidScaleId,
    /// The requested vertical value scale is not registered on the target pane.
    #[error("value scale {scale} is not registered on pane {pane}")]
    ValueScaleNotFound {
        /// Target pane identifier.
        pane: PaneId,
        /// Requested value scale identifier.
        scale: ValueScaleId,
    },
    /// Time-scale configuration failed.
    #[error(transparent)]
    TimeScale(#[from] gpui_klinechart_core::TimeScaleError),
    /// External scalar series storage or update failed.
    #[error(transparent)]
    Series(#[from] ValueSeriesError),
    /// The requested external series identifier is not registered.
    #[error("series {series_id} is not registered")]
    SeriesNotFound {
        /// Requested stable external series identifier.
        series_id: SeriesId,
    },
    /// Operation requires OHLC bar data while the chart is in pure scalar mode.
    #[error("candlestick and OHLC bar operations require OHLC bar data")]
    MainSeriesRequiresBars,
    /// Operation requires a pure scalar main series while the chart is in OHLC bar mode.
    #[error("main series is in OHLC bar mode, expected scalar ValueSeries")]
    MainSeriesNotScalar,
    /// The requested custom primitive identifier is not registered.
    #[error("primitive {primitive_id} is not registered")]
    PrimitiveNotFound {
        /// Requested stable primitive identifier.
        primitive_id: PrimitiveId,
    },
    /// Vertical value scale configuration failed.
    #[error(transparent)]
    ValueScale(#[from] ValueScaleError),
    /// The requested pane does not exist.
    #[error("pane {pane} is not registered")]
    PaneNotFound {
        /// Requested pane identifier.
        pane: PaneId,
    },
    /// A requested timestamp range is inverted (`from > to`).
    #[error("time range must satisfy from <= to, got ({from}, {to})")]
    InvalidTimeRange {
        /// Requested start timestamp.
        from: i64,
        /// Requested end timestamp.
        to: i64,
    },
    /// A pane cannot be removed while series are still mounted on it.
    #[error("pane {pane} still has {series_count} mounted series")]
    PaneInUse {
        /// Target pane identifier.
        pane: PaneId,
        /// Number of series still mounted on the pane.
        series_count: usize,
    },
    /// A pane cannot be removed while pane-scoped primitives are still attached to it.
    #[error("pane {pane} still has {primitive_count} attached primitives")]
    PaneHasPrimitives {
        /// Target pane identifier.
        pane: PaneId,
        /// Number of pane-scoped primitives still attached to the pane.
        primitive_count: usize,
    },
    /// The requested vertical scale mode is not supported for this pane.
    #[error("pane does not support value scale mode {mode:?}")]
    UnsupportedPaneScaleMode {
        /// Rejected value scale mode.
        mode: ValueScaleMode,
    },
    /// The primary right vertical value scale cannot be removed.
    #[error("cannot remove the right value scale")]
    CannotRemoveRightScale,
    /// A vertical value scale cannot be removed while series are still bound to it.
    #[error("value scale {scale} on pane {pane} still has {series_count} mounted series")]
    ValueScaleInUse {
        /// Target pane identifier.
        pane: PaneId,
        /// Target value scale identifier.
        scale: ValueScaleId,
        /// Number of series still bound to the scale.
        series_count: usize,
    },
    /// The primary pane hosting the main series cannot be removed.
    #[error("cannot remove the main pane")]
    CannotRemoveMainPane,
    /// Target pane index is outside the active pane list.
    #[error("pane index {index} is out of bounds for {count} panes")]
    InvalidPaneIndex {
        /// Requested target index.
        index: usize,
        /// Active pane count.
        count: usize,
    },
    /// A requested bar or series point index is outside the stored range.
    #[error("index {index} is out of bounds for length {len}")]
    IndexOutOfBounds {
        /// Requested index.
        index: usize,
        /// Stored length.
        len: usize,
    },
}
