//! Homogeneous pane identity and vertical-axis descriptor shared across
//! layout, runtime, stateless rendering, and public callbacks.
//!
//! Data stays primary-series centered ([`gpui_klinechart_core::ChartModel`]),
//! while every chart pane ([`PaneId::Main`] or [`PaneId::Named`]) uses the
//! exact same [`PaneAxis`] structure so panes can be reordered, resized,
//! formatted, and scaled symmetrically.

use std::fmt;
use std::sync::Arc;

use gpui_klinechart_core::{
    ChartModel, ValueConstraint, ValueScale, ValueScaleMode, fitted_value_range,
};

use crate::style::{MainSeriesStyle, ValueFormat};

/// Opaque stable identifier assigned to each mounted external
/// [`gpui_klinechart_core::ValueSeries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeriesId(u64);

impl SeriesId {
    #[must_use]
    pub(crate) const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SeriesId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Position-neutral identifier for one chart pane.
///
/// [`PaneId::Main`] identifies the pane hosting the primary timeline series
/// regardless of its visual vertical slot; [`PaneId::Named`] identifies any
/// additional named pane sharing the same time axis.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PaneId {
    /// Pane hosting the primary timeline (OHLC bars or scalar main series).
    Main,
    /// Named pane sharing the horizontal time axis with an independent
    /// [`ValueScale`].
    ///
    /// Uses `Arc<str>` so cloning across pointer and crosshair events is an
    /// O(1) reference-count bump with no heap allocation.
    Named(Arc<str>),
}

impl PaneId {
    /// Creates a [`PaneId::Named`] from any string-like identifier.
    #[must_use]
    pub fn named(id: impl Into<Arc<str>>) -> Self {
        Self::Named(id.into())
    }

    /// Returns `true` when this identifier refers to the primary pane.
    #[must_use]
    pub const fn is_main(&self) -> bool {
        matches!(self, Self::Main)
    }

    /// Returns the name slice for [`PaneId::Named`], or `None` for
    /// [`PaneId::Main`].
    #[must_use]
    pub fn named_id(&self) -> Option<&str> {
        match self {
            Self::Main => None,
            Self::Named(id) => Some(id.as_ref()),
        }
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Main => f.write_str("main"),
            Self::Named(id) => f.write_str(id.as_ref()),
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for PaneId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Main => serializer.serialize_unit_variant("PaneId", 0, "Main"),
            Self::Named(id) => {
                serializer.serialize_newtype_variant("PaneId", 1, "Named", id.as_ref())
            }
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for PaneId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        enum PaneIdRepr {
            Main,
            Named(String),
        }
        match PaneIdRepr::deserialize(deserializer)? {
            PaneIdRepr::Main => Ok(Self::Main),
            PaneIdRepr::Named(id) => {
                if id.trim().is_empty() {
                    return Err(serde::de::Error::custom("subpane id must not be blank"));
                }
                Ok(Self::named(id))
            }
        }
    }
}

/// Homogeneous vertical-axis and layout state for one chart pane.
///
/// Both the primary pane and every named pane share this single type inside
/// `ChartRuntime` and [`crate::ChartFrame`]. `id` stays stable across series
/// updates and pane reordering; `weight` controls the vertical height share;
/// `scale` owns the visible value range and transformation mode.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PaneAxis {
    /// Stable pane identifier.
    pub id: PaneId,
    /// Vertical value scale for this pane.
    pub scale: ValueScale,
    /// Positive height weight relative to sibling panes; invalid values are
    /// treated as `1.0` by layout code.
    pub weight: f64,
    /// Optional explicit axis format (`min_move` + unit formatting). When
    /// `None`, the renderer falls back to `ChartStyle::value_formatter` and
    /// default mode-aware formatting.
    pub value_format: Option<ValueFormat>,
    pub(crate) pinned: bool,
    pub(crate) auto_scale: bool,
    pub(crate) padding_fraction: Option<f64>,
    pub(crate) base_explicit: bool,
    pub(crate) has_histogram: bool,
    pub(crate) all_non_negative: bool,
    pub(crate) baseline: f64,
    pub(crate) baseline_low: f64,
    pub(crate) baseline_high: f64,
}

impl PaneAxis {
    /// Creates an auto-scaled pane axis with explicit identity, scale, and
    /// weight. [`PaneId::Main`] is pinned by default.
    #[must_use]
    pub fn new(id: PaneId, scale: ValueScale, weight: f64) -> Self {
        let pinned = id.is_main();
        Self {
            id,
            scale,
            weight,
            value_format: None,
            pinned,
            auto_scale: true,
            padding_fraction: None,
            base_explicit: false,
            has_histogram: false,
            all_non_negative: false,
            baseline: 0.0,
            baseline_low: f64::INFINITY,
            baseline_high: f64::NEG_INFINITY,
        }
    }

    /// Creates the primary pane axis with default weight `1.0`.
    #[must_use]
    pub fn main(scale: ValueScale) -> Self {
        Self::new(PaneId::Main, scale, 1.0)
    }

    pub(crate) fn default_main() -> Self {
        Self::main(
            ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0)
                .expect("static default linear axis range is valid"),
        )
    }

    pub(crate) fn default_auto(id: PaneId, weight: f64) -> Self {
        Self::new(
            id,
            ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0)
                .expect("static default linear axis range is valid"),
            weight,
        )
    }

    /// Effective tick `min_move` for this pane: explicit `value_format` wins,
    /// non-negative histogram panes default to `1.0`, else `configured_min_move`.
    pub(crate) fn min_move(&self, configured_min_move: f64) -> f64 {
        if let Some(format) = &self.value_format {
            return format.min_move();
        }
        if self.all_non_negative && self.has_histogram {
            1.0
        } else {
            configured_min_move
        }
    }

    /// Unified non-negative policy shared across runtime, crosshair, hit-test,
    /// and renderer so `PaneId::Main` and `PaneId::Named` never diverge.
    pub(crate) fn is_non_negative(
        &self,
        model: &ChartModel,
        main_series_style: MainSeriesStyle,
        main_series_visible: bool,
    ) -> bool {
        self.all_non_negative
            || (self.id.is_main()
                && main_series_visible
                && main_pane_is_non_negative(model, main_series_style))
    }
}

/// Returns `true` when the main pane hosts a non-negative scalar series
/// (`Line`, `Area`, `Baseline`, or `Histogram`), keeping linear floor locking
/// and bottom zero-tick insets consistent with named non-negative panes.
pub(crate) fn main_pane_is_non_negative(
    model: &ChartModel,
    main_series_style: MainSeriesStyle,
) -> bool {
    matches!(main_series_style, MainSeriesStyle::Scalar(_))
        && model
            .main_series()
            .is_some_and(|series| series.constraint() == ValueConstraint::NonNegative)
}

/// Returns the latest visible value for the primary pane (`close` for OHLC
/// styles, or the tail scalar value for scalar main series).
pub(crate) fn main_pane_last_value(
    model: &ChartModel,
    main_series_style: MainSeriesStyle,
) -> Option<f64> {
    match main_series_style {
        MainSeriesStyle::Candlestick | MainSeriesStyle::OhlcBar => {
            model.view_last_bar().map(|bar| bar.close)
        }
        MainSeriesStyle::Scalar(_) => model.view_last_scalar(),
    }
}

/// Fits one pane's value bounds using its cached aggregate policy.
pub(crate) fn fitted_pane_range(
    min: f64,
    max: f64,
    baseline: f64,
    padding_fraction: f64,
    has_histogram: bool,
    all_non_negative: bool,
) -> Option<(f64, f64)> {
    if all_non_negative {
        fitted_value_range(
            min,
            max,
            Some(baseline),
            padding_fraction,
            ValueConstraint::NonNegative,
        )
        .map(|(_, high)| (0.0, high))
    } else if has_histogram {
        fitted_value_range(
            min,
            max,
            Some(baseline),
            padding_fraction,
            ValueConstraint::Any,
        )
    } else {
        fitted_value_range(min, max, None, padding_fraction, ValueConstraint::Any)
    }
}
