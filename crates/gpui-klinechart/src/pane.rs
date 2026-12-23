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
    ChartModel, ValueConstraint, ValueScale, ValueScaleMode, ValueSeries, fitted_value_range,
};

use crate::error::ChartError;
use crate::style::{MainSeriesStyle, SeriesStyle, ValueFormat};

/// Opaque stable identifier assigned to each mounted external
/// [`gpui_klinechart_core::ValueSeries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeriesId(u64);

impl SeriesId {
    #[must_use]
    pub(crate) const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Reconstructs a [`SeriesId`] from a raw identifier returned by
    /// [`SeriesId::get`] (for example when parsing [`crate::PrimitiveHit`] part
    /// identifiers or loading persisted host state). Unknown identifiers still
    /// fail cleanly with [`crate::ChartError::SeriesNotFound`] or `None` on chart
    /// lookups.
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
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

/// Position-neutral identifier for one vertical value scale inside a pane.
///
/// Every pane always owns a [`ValueScaleId::Right`] scale stored directly on
/// [`PaneAxis::scale`]. Optional [`ValueScaleId::Left`] scales render an
/// independent left-hand axis strip, while [`ValueScaleId::Overlay`] scales
/// fit independently without drawing axis strips or ticks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ValueScaleId {
    /// Primary right-side vertical value scale (default).
    #[default]
    Right,
    /// Optional left-side vertical value scale with its own axis strip and ticks.
    Left,
    /// Named invisible overlay vertical value scale sharing the pane plot area.
    ///
    /// Uses `Arc<str>` so cloning stays an O(1) reference-count bump with no
    /// heap allocation.
    Overlay(Arc<str>),
}

impl ValueScaleId {
    /// Creates a [`ValueScaleId::Overlay`] from any string-like identifier.
    #[must_use]
    pub fn overlay(id: impl Into<Arc<str>>) -> Self {
        Self::Overlay(id.into())
    }

    /// Returns `true` when this identifier targets the primary right scale.
    #[must_use]
    pub const fn is_right(&self) -> bool {
        matches!(self, Self::Right)
    }

    /// Returns `true` when this identifier targets the optional left scale.
    #[must_use]
    pub const fn is_left(&self) -> bool {
        matches!(self, Self::Left)
    }

    /// Returns `true` when this identifier targets an overlay scale.
    #[must_use]
    pub const fn is_overlay(&self) -> bool {
        matches!(self, Self::Overlay(_))
    }

    /// Returns the overlay scale name for [`ValueScaleId::Overlay`], or `None`
    /// for [`ValueScaleId::Right`] and [`ValueScaleId::Left`].
    #[must_use]
    pub fn overlay_id(&self) -> Option<&str> {
        match self {
            Self::Overlay(id) => Some(id.as_ref()),
            Self::Right | Self::Left => None,
        }
    }
}

impl fmt::Display for ValueScaleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Right => f.write_str("right"),
            Self::Left => f.write_str("left"),
            Self::Overlay(id) => f.write_str(id.as_ref()),
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for ValueScaleId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Right => serializer.serialize_unit_variant("ValueScaleId", 0, "Right"),
            Self::Left => serializer.serialize_unit_variant("ValueScaleId", 1, "Left"),
            Self::Overlay(id) => {
                serializer.serialize_newtype_variant("ValueScaleId", 2, "Overlay", id.as_ref())
            }
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ValueScaleId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        enum ValueScaleIdRepr {
            Right,
            Left,
            Overlay(String),
        }
        match ValueScaleIdRepr::deserialize(deserializer)? {
            ValueScaleIdRepr::Right => Ok(Self::Right),
            ValueScaleIdRepr::Left => Ok(Self::Left),
            ValueScaleIdRepr::Overlay(id) => {
                if id.trim().is_empty() {
                    return Err(serde::de::Error::custom("value scale id must not be blank"));
                }
                Ok(Self::overlay(id))
            }
        }
    }
}

/// Internal axis state for one non-`Right` scale (`Left` or `Overlay`) owned
/// by a [`PaneAxis`].
#[derive(Debug, Clone)]
pub(crate) struct SecondaryScaleAxis {
    pub(crate) id: ValueScaleId,
    pub(crate) scale: ValueScale,
    pub(crate) value_format: Option<ValueFormat>,
    pub(crate) pinned: bool,
    pub(crate) mirrored_to_right: bool,
    pub(crate) auto_scale: bool,
    pub(crate) padding_fraction: Option<f64>,
    pub(crate) base_explicit: bool,
    pub(crate) has_histogram: bool,
    pub(crate) all_non_negative: bool,
    pub(crate) baseline: f64,
    pub(crate) baseline_low: f64,
    pub(crate) baseline_high: f64,
}

impl SecondaryScaleAxis {
    pub(crate) fn new(id: ValueScaleId, scale: ValueScale) -> Self {
        Self {
            id,
            scale,
            value_format: None,
            pinned: false,
            mirrored_to_right: false,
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

    pub(crate) fn default_auto(id: ValueScaleId) -> Self {
        Self::new(
            id,
            ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0)
                .expect("static default linear axis range is valid"),
        )
    }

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
}

/// Homogeneous vertical-axis and layout state for one chart pane.
///
/// Both the primary pane and every named pane share this single type inside
/// `ChartRuntime` and [`crate::ChartFrame`]. `id` stays stable across series
/// updates and pane reordering; `weight` controls the vertical height share;
/// `scale` owns the visible value range and transformation mode for the
/// primary [`ValueScaleId::Right`] scale, while optional `Left` and `Overlay`
/// scales live alongside it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PaneAxis {
    /// Stable pane identifier.
    pub id: PaneId,
    /// Vertical value scale for this pane's primary [`ValueScaleId::Right`] axis.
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
    pub(crate) had_primitive_autoscale: bool,
    pub(crate) extra_scales: Vec<SecondaryScaleAxis>,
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
            had_primitive_autoscale: false,
            extra_scales: Vec::new(),
        }
    }

    /// Creates the primary pane axis with default weight `1.0`.
    #[must_use]
    pub fn main(scale: ValueScale) -> Self {
        Self::new(PaneId::Main, scale, 1.0)
    }

    /// Returns this pane's optional [`ValueScaleId::Left`] scale.
    #[must_use]
    pub fn left_scale(&self) -> Option<&ValueScale> {
        self.extra_scales
            .iter()
            .find(|sec| sec.id.is_left())
            .map(|sec| &sec.scale)
    }

    /// Returns the [`ValueScale`] registered under `id` on this pane, if any.
    #[must_use]
    pub fn scale_for(&self, id: &ValueScaleId) -> Option<&ValueScale> {
        if id.is_right() {
            Some(&self.scale)
        } else {
            self.extra_scales
                .iter()
                .find(|sec| sec.id == *id)
                .map(|sec| &sec.scale)
        }
    }

    /// Attaches or replaces this pane's pinned [`ValueScaleId::Left`] scale and
    /// returns `self`.
    #[must_use]
    pub fn with_left_scale(mut self, scale: ValueScale) -> Self {
        if let Some(sec) = self.extra_scales.iter_mut().find(|sec| sec.id.is_left()) {
            sec.scale = scale;
            sec.pinned = true;
        } else {
            let mut sec = SecondaryScaleAxis::new(ValueScaleId::Left, scale);
            sec.pinned = true;
            self.extra_scales.push(sec);
        }
        self
    }

    /// Sets or clears the explicit [`ValueFormat`] on this pane's attached
    /// [`ValueScaleId::Left`] scale (no-op when no left scale is attached) and
    /// returns `self`.
    #[must_use]
    pub fn with_left_value_format(mut self, value_format: Option<ValueFormat>) -> Self {
        if let Some(sec) = self.extra_scales.iter_mut().find(|sec| sec.id.is_left()) {
            sec.value_format = value_format;
        }
        self
    }

    /// Attaches or replaces a named [`ValueScaleId::Overlay`] scale on this
    /// pane after validating that `id` is not blank.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidScaleId`] when `id` is empty or whitespace.
    pub fn try_with_overlay_scale(
        mut self,
        id: impl Into<Arc<str>>,
        scale: ValueScale,
    ) -> Result<Self, ChartError> {
        let scale_id = ValueScaleId::overlay(id);
        Self::validate_scale_id(&scale_id)?;
        if let Some(sec) = self.extra_scales.iter_mut().find(|sec| sec.id == scale_id) {
            sec.scale = scale;
        } else {
            self.extra_scales
                .push(SecondaryScaleAxis::new(scale_id, scale));
        }
        Ok(self)
    }

    pub(crate) fn validate_scale_id(id: &ValueScaleId) -> Result<(), ChartError> {
        if let ValueScaleId::Overlay(name) = id
            && name.trim().is_empty()
        {
            return Err(ChartError::InvalidScaleId);
        }
        Ok(())
    }

    pub(crate) fn has_left_scale(&self) -> bool {
        self.extra_scales.iter().any(|sec| sec.id.is_left())
    }

    pub(crate) fn is_left_scale_mirrored(&self) -> bool {
        self.extra_scales
            .iter()
            .any(|sec| sec.id.is_left() && sec.mirrored_to_right)
    }

    pub(crate) fn secondary_scale(&self, id: &ValueScaleId) -> Option<&SecondaryScaleAxis> {
        self.extra_scales.iter().find(|sec| sec.id == *id)
    }

    pub(crate) fn secondary_scale_mut(
        &mut self,
        id: &ValueScaleId,
    ) -> Option<&mut SecondaryScaleAxis> {
        self.extra_scales.iter_mut().find(|sec| sec.id == *id)
    }

    pub(crate) fn scale_mut_for(&mut self, id: &ValueScaleId) -> Option<&mut ValueScale> {
        if id.is_right() {
            Some(&mut self.scale)
        } else {
            self.secondary_scale_mut(id).map(|sec| &mut sec.scale)
        }
    }

    pub(crate) fn scale_auto_for(&self, id: &ValueScaleId) -> Option<bool> {
        if id.is_right() {
            Some(self.auto_scale)
        } else {
            self.secondary_scale(id).map(|sec| sec.auto_scale)
        }
    }

    pub(crate) fn scale_policy_for(
        &self,
        id: &ValueScaleId,
    ) -> Option<(ValueScaleMode, bool, bool, f64)> {
        if id.is_right() {
            Some((
                self.scale.mode(),
                self.all_non_negative,
                self.has_histogram,
                self.baseline,
            ))
        } else {
            self.secondary_scale(id).map(|sec| {
                (
                    sec.scale.mode(),
                    sec.all_non_negative,
                    sec.has_histogram,
                    sec.baseline,
                )
            })
        }
    }

    pub(crate) fn scale_padding_for(&self, id: &ValueScaleId, fallback: f64) -> f64 {
        if id.is_right() {
            self.padding_fraction.unwrap_or(fallback)
        } else {
            self.secondary_scale(id)
                .and_then(|sec| sec.padding_fraction)
                .unwrap_or(fallback)
        }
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

    /// Returns `(effective_projection_height, bottom_inset)` for `scale` on
    /// this pane.
    ///
    /// When [`ValueScaleId::Left`] is mirrored to `Right`:
    /// - Matching inversion reuses `Right`'s `(proj_h, bottom_inset)` so both
    ///   axes stay vertically locked 1:1.
    /// - Differing inversion uses `(rect_height.max(0.0), 0.0)` so a bottom
    ///   zero-tick inset never lands on the wrong edge.
    pub(crate) fn scale_effective_height_and_inset(
        &self,
        scale: &ValueScaleId,
        model: &ChartModel,
        main_series_style: MainSeriesStyle,
        main_series_visible: bool,
        rect_height: f64,
        label_font_size: f32,
    ) -> (f64, f64) {
        if scale.is_right() {
            let non_negative = self.is_non_negative(model, main_series_style, main_series_visible);
            return crate::layout::pane_effective_height(
                rect_height,
                non_negative,
                self.scale.is_inverted(),
                self.scale.mode(),
                self.scale.min(),
                label_font_size,
            );
        }
        let Some(sec) = self.secondary_scale(scale) else {
            return (rect_height.max(0.0), 0.0);
        };
        if sec.mirrored_to_right {
            return if sec.scale.is_inverted() == self.scale.is_inverted() {
                let non_negative =
                    self.is_non_negative(model, main_series_style, main_series_visible);
                crate::layout::pane_effective_height(
                    rect_height,
                    non_negative,
                    self.scale.is_inverted(),
                    self.scale.mode(),
                    self.scale.min(),
                    label_font_size,
                )
            } else {
                (rect_height.max(0.0), 0.0)
            };
        }
        crate::layout::pane_effective_height(
            rect_height,
            sec.all_non_negative,
            sec.scale.is_inverted(),
            sec.scale.mode(),
            sec.scale.min(),
            label_font_size,
        )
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
        MainSeriesStyle::Candlestick
        | MainSeriesStyle::HollowCandlestick
        | MainSeriesStyle::OhlcBar => model.view_last_bar().map(|bar| bar.close),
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

fn fold_series_policy(
    has_histogram: &mut bool,
    all_non_negative: &mut bool,
    baseline: &mut f64,
    baseline_low: &mut f64,
    baseline_high: &mut f64,
    constraint: ValueConstraint,
    style: SeriesStyle,
) {
    if let SeriesStyle::Histogram(hist) = style {
        let raw_baseline = hist.baseline;
        let effective_baseline = if constraint == ValueConstraint::NonNegative {
            raw_baseline.max(0.0)
        } else {
            raw_baseline
        };
        if !*has_histogram {
            *baseline = raw_baseline;
            *baseline_low = effective_baseline;
            *baseline_high = effective_baseline;
        } else {
            *baseline_low = baseline_low.min(effective_baseline);
            *baseline_high = baseline_high.max(effective_baseline);
        }
        *has_histogram = true;
    }
    if constraint != ValueConstraint::NonNegative {
        *all_non_negative = false;
    }
}

/// Computes `(has_histogram, all_non_negative, baseline, baseline_low, baseline_high)`
/// uniformly for every pane's primary `Right` axis and secondary scales so
/// stateful `ChartRuntime` and stateless `ChartFrame` painting never diverge.
pub(crate) fn compute_pane_policies<'a>(
    panes: &mut [PaneAxis],
    main_pane_slot: Option<usize>,
    model: &ChartModel,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    visible_series: impl IntoIterator<Item = (usize, &'a ValueScaleId, ValueConstraint, SeriesStyle)>,
) {
    let mut has_series = vec![false; panes.len()];
    let any_extra = panes.iter().any(|axis| !axis.extra_scales.is_empty());
    let mut has_secondary_series: Vec<Vec<bool>> = if any_extra {
        panes
            .iter()
            .map(|axis| vec![false; axis.extra_scales.len()])
            .collect()
    } else {
        Vec::new()
    };

    for axis in panes.iter_mut() {
        axis.has_histogram = false;
        axis.all_non_negative = true;
        axis.baseline = 0.0;
        axis.baseline_low = f64::INFINITY;
        axis.baseline_high = f64::NEG_INFINITY;
        for sec in &mut axis.extra_scales {
            sec.has_histogram = false;
            sec.all_non_negative = true;
            sec.baseline = 0.0;
            sec.baseline_low = f64::INFINITY;
            sec.baseline_high = f64::NEG_INFINITY;
        }
    }

    // Fold primary series into whichever slot currently hosts `PaneId::Main` (Right scale).
    if main_series_visible
        && let Some(main_slot) = main_pane_slot
        && let Some(axis) = panes.get_mut(main_slot)
    {
        has_series[main_slot] = true;
        match main_series_style {
            MainSeriesStyle::Candlestick
            | MainSeriesStyle::HollowCandlestick
            | MainSeriesStyle::OhlcBar => {
                axis.all_non_negative = false;
            }
            MainSeriesStyle::Scalar(style) => {
                let constraint = model
                    .main_series()
                    .map_or(ValueConstraint::Any, ValueSeries::constraint);
                fold_series_policy(
                    &mut axis.has_histogram,
                    &mut axis.all_non_negative,
                    &mut axis.baseline,
                    &mut axis.baseline_low,
                    &mut axis.baseline_high,
                    constraint,
                    style,
                );
            }
        }
    }

    // Fold all visible external series uniformly into their owning `(pane_slot, value_scale)`.
    for (slot, value_scale, constraint, style) in visible_series {
        let Some(axis) = panes.get_mut(slot) else {
            continue;
        };
        if value_scale.is_right() {
            has_series[slot] = true;
            fold_series_policy(
                &mut axis.has_histogram,
                &mut axis.all_non_negative,
                &mut axis.baseline,
                &mut axis.baseline_low,
                &mut axis.baseline_high,
                constraint,
                style,
            );
        } else {
            let Some(sec_idx) = axis
                .extra_scales
                .iter()
                .position(|sec| sec.id == *value_scale)
            else {
                continue;
            };
            has_secondary_series[slot][sec_idx] = true;
            let sec = &mut axis.extra_scales[sec_idx];
            fold_series_policy(
                &mut sec.has_histogram,
                &mut sec.all_non_negative,
                &mut sec.baseline,
                &mut sec.baseline_low,
                &mut sec.baseline_high,
                constraint,
                style,
            );
        }
    }

    // Empty scales stay signed/unlocked rather than zero-locked.
    for (slot, axis) in panes.iter_mut().enumerate() {
        if !has_series[slot] {
            axis.all_non_negative = false;
        }
        if let Some(sec_flags) = has_secondary_series.get(slot) {
            for (sec_idx, sec) in axis.extra_scales.iter_mut().enumerate() {
                if !sec_flags[sec_idx] {
                    sec.all_non_negative = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneAxis, PaneId, SeriesId, ValueScaleId};
    use crate::error::ChartError;
    use gpui_klinechart_core::{ValueScale, ValueScaleMode};

    #[test]
    fn series_id_from_raw_roundtrips_identifier() {
        let id = SeriesId::new(42);
        assert_eq!(SeriesId::from_raw(id.get()), id);
        assert_eq!(SeriesId::from_raw(0).get(), 0);
    }

    #[test]
    fn value_scale_id_helpers_and_pane_axis_secondary_scales() {
        let right = ValueScaleId::default();
        assert!(right.is_right());
        assert!(!right.is_left());
        assert!(!right.is_overlay());
        assert_eq!(right.overlay_id(), None);
        assert_eq!(right.to_string(), "right");

        let left = ValueScaleId::Left;
        assert!(left.is_left());
        assert_eq!(left.to_string(), "left");

        let ovr = ValueScaleId::overlay("vol");
        assert!(ovr.is_overlay());
        assert_eq!(ovr.overlay_id(), Some("vol"));
        assert_eq!(ovr.to_string(), "vol");

        let right_scale = ValueScale::new(ValueScaleMode::Linear, 100.0, 200.0).unwrap();
        let left_scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 50.0).unwrap();
        let ovr_scale = ValueScale::new(ValueScaleMode::Linear, -10.0, 10.0).unwrap();
        let axis = PaneAxis::new(PaneId::Main, right_scale.clone(), 1.0)
            .with_left_scale(left_scale.clone())
            .with_left_value_format(Some(crate::style::ValueFormat::volume()))
            .try_with_overlay_scale("vol", ovr_scale.clone())
            .unwrap();
        assert_eq!(axis.scale_for(&right), Some(&right_scale));
        assert_eq!(axis.left_scale(), Some(&left_scale));
        assert!(axis.secondary_scale(&left).unwrap().pinned);
        assert!(axis.secondary_scale(&left).unwrap().value_format.is_some());
        assert_eq!(axis.scale_for(&left), Some(&left_scale));
        assert_eq!(axis.scale_for(&ovr), Some(&ovr_scale));
        assert_eq!(axis.scale_for(&ValueScaleId::overlay("missing")), None);

        let err = axis
            .try_with_overlay_scale("   ", ovr_scale)
            .expect_err("blank overlay scale id must fail");
        assert_eq!(err, ChartError::InvalidScaleId);
    }
}
