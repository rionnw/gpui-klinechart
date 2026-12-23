//! Unified scalar series styles and explicit axis price formats.

use std::fmt;
use std::sync::Arc;

use gpui_klinechart_core::ValueConstraint;

use super::{
    ChartStyle, Color, HistogramColorMode, HistogramStyle, HistogramStyleOverrides, LinePattern,
    LineStyle, LineStyleOverrides, StyleError, TrendPalette, ValueFormatter, check_positive,
};

/// Visual style for an area series (stroke line plus top-to-bottom vertical
/// gradient fill down to the pane bottom).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct AreaStyle {
    /// Stroke and optional point-marker style for the upper curve.
    pub line: LineStyle,
    /// Fill color at the top of the shaded region (typically translucent).
    pub top_color: Color,
    /// Fill color at the bottom of the shaded region (typically transparent).
    pub bottom_color: Color,
}

impl AreaStyle {
    /// Default dark-theme area style.
    #[must_use]
    pub fn dark() -> Self {
        let accent = Color::from_rgb_hex(0x2962ff);
        Self {
            line: LineStyle {
                color: accent,
                width: 2.0,
                ..LineStyle::default()
            },
            top_color: accent.with_alpha(92),
            bottom_color: accent.with_alpha(8),
        }
    }

    /// Default light-theme area style.
    #[must_use]
    pub fn light() -> Self {
        let accent = Color::from_rgb_hex(0x1e53e5);
        Self {
            line: LineStyle {
                color: accent,
                width: 2.0,
                ..LineStyle::default()
            },
            top_color: accent.with_alpha(84),
            bottom_color: accent.with_alpha(8),
        }
    }

    /// Validates the underlying line style.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when any line field is invalid.
    pub fn validate(&self) -> Result<(), StyleError> {
        self.line.validate()
    }
}

impl Default for AreaStyle {
    fn default() -> Self {
        Self::dark()
    }
}

/// Visual style for a baseline series that splits stroke and gradient fills
/// above vs below [`BaselineStyle::base_value`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct BaselineStyle {
    /// Horizontal reference value separating upper and lower regions.
    pub base_value: f64,
    /// Stroke width in logical pixels (finite and `> 0`).
    pub line_width: f32,
    /// Solid or dashed stroke pattern.
    pub pattern: LinePattern,
    /// Stroke color above `base_value`.
    pub top_line_color: Color,
    /// Upper fill gradient color near the curve (top of the upper region).
    pub top_fill_color1: Color,
    /// Upper fill gradient color near `base_value`.
    pub top_fill_color2: Color,
    /// Stroke color below `base_value`.
    pub bottom_line_color: Color,
    /// Lower fill gradient color near `base_value`.
    pub bottom_fill_color1: Color,
    /// Lower fill gradient color near the curve (bottom of the lower region).
    pub bottom_fill_color2: Color,
}

impl BaselineStyle {
    /// Default dark-theme baseline style anchored at `base_value`.
    #[must_use]
    pub fn dark(base_value: f64) -> Self {
        let up = Color::from_rgb_hex(0x26a69a);
        let down = Color::from_rgb_hex(0xef5350);
        Self {
            base_value,
            line_width: 2.0,
            pattern: LinePattern::Solid,
            top_line_color: up,
            top_fill_color1: up.with_alpha(92),
            top_fill_color2: up.with_alpha(12),
            bottom_line_color: down,
            bottom_fill_color1: down.with_alpha(12),
            bottom_fill_color2: down.with_alpha(92),
        }
    }

    /// Default light-theme baseline style anchored at `base_value`.
    #[must_use]
    pub fn light(base_value: f64) -> Self {
        let up = Color::from_rgb_hex(0x089981);
        let down = Color::from_rgb_hex(0xf23645);
        Self {
            base_value,
            line_width: 2.0,
            pattern: LinePattern::Solid,
            top_line_color: up,
            top_fill_color1: up.with_alpha(84),
            top_fill_color2: up.with_alpha(10),
            bottom_line_color: down,
            bottom_fill_color1: down.with_alpha(10),
            bottom_fill_color2: down.with_alpha(84),
        }
    }

    /// Applies `palette` to the upper/lower stroke and gradient fills while
    /// preserving each gradient stop's existing alpha channel.
    #[must_use]
    pub const fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.top_line_color = palette.up;
        self.bottom_line_color = palette.down;
        self.top_fill_color1 = palette.up.with_alpha(self.top_fill_color1.a());
        self.top_fill_color2 = palette.up.with_alpha(self.top_fill_color2.a());
        self.bottom_fill_color1 = palette.down.with_alpha(self.bottom_fill_color1.a());
        self.bottom_fill_color2 = palette.down.with_alpha(self.bottom_fill_color2.a());
        self
    }

    /// Validates `base_value`, `line_width`, and `pattern`.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when any numeric field is invalid.
    pub fn validate(&self) -> Result<(), StyleError> {
        if !self.base_value.is_finite() {
            return Err(StyleError::InvalidFiniteValue {
                field: "baseline_value",
                value: self.base_value,
            });
        }
        check_positive("line_width", self.line_width)?;
        if let LinePattern::Dashed { dash, gap } = self.pattern {
            check_positive("line_dash", dash)?;
            check_positive("line_gap", gap)?;
        }
        Ok(())
    }
}

impl Default for BaselineStyle {
    fn default() -> Self {
        Self::dark(0.0)
    }
}

/// Per-bar color override for candlestick and OHLC bar rendering.
///
/// Each field independently overrides the corresponding theme color when
/// `Some`; `None` retains the chart style's default up/down color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct BarColorOverride {
    /// Override color for candle body (or OHLC bar stroke).
    pub body: Option<Color>,
    /// Override color for candle upper/lower wicks.
    pub wick: Option<Color>,
    /// Override color for candle body border (and hollow candle outline).
    pub border: Option<Color>,
}

impl BarColorOverride {
    /// Creates an override setting both body and wick to `color`.
    #[must_use]
    pub const fn solid(color: Color) -> Self {
        Self {
            body: Some(color),
            wick: Some(color),
            border: None,
        }
    }

    /// Creates an override setting only the candle body color.
    #[must_use]
    pub const fn body(color: Color) -> Self {
        Self {
            body: Some(color),
            wick: None,
            border: None,
        }
    }

    /// Sets the wick color override and returns `self`.
    #[must_use]
    pub const fn with_wick(mut self, color: Color) -> Self {
        self.wick = Some(color);
        self
    }

    /// Sets the body border color override and returns `self`.
    #[must_use]
    pub const fn with_border(mut self, color: Color) -> Self {
        self.border = Some(color);
        self
    }

    /// Returns `true` when no channel override is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.body.is_none() && self.wick.is_none() && self.border.is_none()
    }
}

/// Resolved drawing style for a scalar series (external
/// [`gpui_klinechart_core::ValueSeries`], main scalar display, or indicator plot).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SeriesStyle {
    /// Connected line plot.
    Line(LineStyle),
    /// Connected line plot with vertical gradient fill down to the pane bottom.
    Area(AreaStyle),
    /// Split-color line and dual gradient fill above/below a reference baseline.
    Baseline(BaselineStyle),
    /// Vertical column histogram around a baseline.
    Histogram(HistogramStyle),
}

impl SeriesStyle {
    /// Validates the underlying style.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when any numeric field is invalid.
    pub fn validate(&self) -> Result<(), StyleError> {
        match self {
            Self::Line(style) => style.validate(),
            Self::Area(style) => style.validate(),
            Self::Baseline(style) => style.validate(),
            Self::Histogram(style) => style.validate(),
        }
    }

    /// Resolves the semantic display color of a point for last-price badges
    /// and legend readouts, matching the histogram/baseline coloring rules used
    /// by the renderer.
    ///
    /// Per-point histogram overrides (`point_colors`) are applied by the caller
    /// (for example `SeriesFrame::resolved_color_at`).
    #[must_use]
    pub fn resolve_color_at(
        &self,
        value: Option<f64>,
        bar_open_close: Option<(f64, f64)>,
        constraint: ValueConstraint,
    ) -> Color {
        match self {
            Self::Line(style) => style.color,
            Self::Area(style) => style.line.color,
            Self::Baseline(style) => {
                if value.is_some_and(|v| v < style.base_value) {
                    style.bottom_line_color
                } else {
                    style.top_line_color
                }
            }
            Self::Histogram(style) => {
                let baseline = if constraint == ValueConstraint::NonNegative {
                    style.baseline.max(0.0)
                } else {
                    style.baseline
                };
                match style.color_mode {
                    HistogramColorMode::ByBarDirection => {
                        if let Some((open, close)) = bar_open_close {
                            if close > open {
                                style.positive_color
                            } else if close < open {
                                style.negative_color
                            } else {
                                style.neutral_color
                            }
                        } else {
                            histogram_value_color(value, baseline, style)
                        }
                    }
                    HistogramColorMode::ByBaseline => histogram_value_color(value, baseline, style),
                }
            }
        }
    }
}

fn histogram_value_color(value: Option<f64>, baseline: f64, style: &HistogramStyle) -> Color {
    match value {
        Some(v) if v < baseline => style.negative_color,
        Some(v) if v == baseline => style.neutral_color,
        _ => style.positive_color,
    }
}

/// Presentation mode for the chart's main pane series.
///
/// `Candlestick`, `HollowCandlestick`, and `OhlcBar` require OHLC bar data;
/// `Scalar` renders either `Bar::close` (when backed by OHLC bars) or pure
/// [`gpui_klinechart_core::ValueSeries`] values.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MainSeriesStyle {
    /// Standard Japanese candlesticks (requires OHLC bars).
    #[default]
    Candlestick,
    /// Hollow Japanese candlesticks with outlined bullish bodies and solid
    /// bearish bodies (requires OHLC bars).
    HollowCandlestick,
    /// Classic OHLC bars with left open tick and right close tick (requires OHLC bars).
    OhlcBar,
    /// Scalar series presentation (`Line`, `Area`, `Baseline`, or `Histogram`).
    Scalar(SeriesStyle),
}

impl MainSeriesStyle {
    /// Validates the style when scalar presentation is selected.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when an inner scalar style is invalid.
    pub fn validate(&self) -> Result<(), StyleError> {
        match self {
            Self::Candlestick | Self::HollowCandlestick | Self::OhlcBar => Ok(()),
            Self::Scalar(style) => style.validate(),
        }
    }
}

/// Declarative appearance specification for a scalar series (mounted external
/// [`gpui_klinechart_core::ValueSeries`] or main scalar series).
///
/// Theme-bound variants are atomically re-resolved against the new
/// [`ChartStyle`] inside [`crate::KLineChart::try_set_style`] and
/// [`crate::KLineChart::try_apply_style_overrides`], keeping mounted series
/// synchronized with dark/light theme changes without callbacks or re-entrancy.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SeriesAppearance {
    /// Fixed explicit style that does not change when [`ChartStyle`] changes.
    Explicit(SeriesStyle),
    /// Theme-bound line resolved via [`ChartStyle::try_line_style_with_overrides`].
    ThemeLine {
        /// Index into [`ChartStyle::line_palette`].
        palette_slot: usize,
        /// Optional per-series partial overrides applied over the resolved line.
        overrides: LineStyleOverrides,
    },
    /// Theme-bound histogram resolved from [`ChartStyle::volume_histogram_style`]
    /// (when `use_candle_colors` is `true`) or [`ChartStyle::default_histogram`],
    /// with optional per-series overrides applied on top.
    ThemeHistogram {
        /// When `true`, derives positive/negative colors from `up_candle`/`down_candle`
        /// with `HistogramColorMode::ByBarDirection` and `baseline = 0.0`.
        use_candle_colors: bool,
        /// Optional per-series partial overrides.
        overrides: HistogramStyleOverrides,
    },
    /// Theme-bound area resolved via [`ChartStyle::area_style`].
    ThemeArea,
    /// Theme-bound baseline resolved via [`ChartStyle::try_baseline_style`].
    ThemeBaseline {
        /// Horizontal reference value separating upper and lower regions.
        base_value: f64,
    },
}

impl From<SeriesStyle> for SeriesAppearance {
    fn from(style: SeriesStyle) -> Self {
        Self::Explicit(style)
    }
}

impl SeriesAppearance {
    /// Resolves and validates this appearance against `chart_style` and
    /// `domain`.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] if the resolved style is invalid or assigns a
    /// negative histogram baseline to a [`ValueConstraint::NonNegative`] series.
    pub fn try_resolve(
        &self,
        chart_style: &ChartStyle,
        constraint: ValueConstraint,
    ) -> Result<SeriesStyle, StyleError> {
        let resolved = match self {
            Self::Explicit(style) => {
                style.validate()?;
                *style
            }
            Self::ThemeLine {
                palette_slot,
                overrides,
            } => SeriesStyle::Line(
                chart_style.try_line_style_with_overrides(*palette_slot, overrides)?,
            ),
            Self::ThemeHistogram {
                use_candle_colors,
                overrides,
            } => {
                let base = if *use_candle_colors {
                    chart_style.volume_histogram_style()
                } else {
                    chart_style.default_histogram
                };
                SeriesStyle::Histogram(overrides.try_apply(&base)?)
            }
            Self::ThemeArea => {
                let area = chart_style.area_style();
                area.validate()?;
                SeriesStyle::Area(area)
            }
            Self::ThemeBaseline { base_value } => {
                SeriesStyle::Baseline(chart_style.try_baseline_style(*base_value)?)
            }
        };
        if let SeriesStyle::Histogram(hist) = resolved
            && constraint == ValueConstraint::NonNegative
            && hist.baseline < 0.0
        {
            return Err(StyleError::NegativeHistogramBaseline {
                value: hist.baseline,
            });
        }
        Ok(resolved)
    }
}

/// Declarative presentation specification for the chart's main pane series.
///
/// Mirrors [`MainSeriesStyle`] while allowing [`MainSeriesAppearance::Scalar`]
/// to bind to [`ChartStyle`] via [`SeriesAppearance`].
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MainSeriesAppearance {
    /// Standard Japanese candlesticks (requires OHLC bars).
    #[default]
    Candlestick,
    /// Hollow Japanese candlesticks (requires OHLC bars).
    HollowCandlestick,
    /// Classic OHLC bars (requires OHLC bars).
    OhlcBar,
    /// Scalar series presentation (explicit or theme-bound).
    Scalar(SeriesAppearance),
}

impl From<MainSeriesStyle> for MainSeriesAppearance {
    fn from(style: MainSeriesStyle) -> Self {
        match style {
            MainSeriesStyle::Candlestick => Self::Candlestick,
            MainSeriesStyle::HollowCandlestick => Self::HollowCandlestick,
            MainSeriesStyle::OhlcBar => Self::OhlcBar,
            MainSeriesStyle::Scalar(inner) => Self::Scalar(SeriesAppearance::Explicit(inner)),
        }
    }
}

impl MainSeriesAppearance {
    /// Resolves and validates this main-series appearance against `chart_style`
    /// and `main_constraint`.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when an inner scalar style fails validation.
    pub fn try_resolve(
        &self,
        chart_style: &ChartStyle,
        main_constraint: ValueConstraint,
    ) -> Result<MainSeriesStyle, StyleError> {
        match self {
            Self::Candlestick => Ok(MainSeriesStyle::Candlestick),
            Self::HollowCandlestick => Ok(MainSeriesStyle::HollowCandlestick),
            Self::OhlcBar => Ok(MainSeriesStyle::OhlcBar),
            Self::Scalar(appearance) => Ok(MainSeriesStyle::Scalar(
                appearance.try_resolve(chart_style, main_constraint)?,
            )),
        }
    }
}

/// Explicit axis formatting and minimum tick increment for a pane, aligned with
/// Vertical-axis unit and tick-step formatting policy.
///
/// Like [`ValueFormatter`], `Custom` holds an `Arc` callback so `ValueFormat`
/// is `Clone + Send + Sync` and compares custom formatters by pointer identity
/// (`Arc::ptr_eq`).
#[derive(Clone)]
#[non_exhaustive]
pub enum ValueFormat {
    /// Fixed minimum decimal places (`precision` decimals, `min_move` tick
    /// step), suitable for prices, oscillators, and spreads. When zoomed in
    /// finely enough that the active tick step requires more digits, extra
    /// digits are added so adjacent labels stay distinct.
    Decimal {
        /// Fixed minimum decimal places (`<= 10`).
        precision: usize,
        /// Minimum tick increment for axis tick generation (finite and `> 0`).
        min_move: f64,
    },
    /// Compact large-magnitude formatting (`K` / `M` / `B` / `T`), suitable for
    /// integer stock volumes (`min_move = 1.0`), fractional crypto volumes
    /// (`min_move = 0.001`), open interest, or market cap.
    Compact {
        /// Maximum fractional digits shown after unit scaling (`<= 4` effective
        /// after suffix scaling, `<= 10` below 1K).
        precision: usize,
        /// Minimum tick increment for axis tick generation (finite and `> 0`).
        min_move: f64,
    },
    /// Formats values with a trailing `%`.
    Percent {
        /// Decimal places (`<= 10`).
        precision: usize,
        /// Minimum tick increment for axis tick generation (finite and `> 0`).
        min_move: f64,
    },
    /// User-supplied custom formatter callback with explicit tick `min_move`.
    Custom {
        /// Minimum tick increment for axis tick generation (finite and `> 0`).
        min_move: f64,
        /// Formatter callback.
        formatter: ValueFormatter,
    },
}

impl Default for ValueFormat {
    fn default() -> Self {
        Self::Decimal {
            precision: 2,
            min_move: 0.01,
        }
    }
}

impl fmt::Debug for ValueFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decimal {
                precision,
                min_move,
            } => f
                .debug_struct("Decimal")
                .field("precision", precision)
                .field("min_move", min_move)
                .finish(),
            Self::Compact {
                precision,
                min_move,
            } => f
                .debug_struct("Compact")
                .field("precision", precision)
                .field("min_move", min_move)
                .finish(),
            Self::Percent {
                precision,
                min_move,
            } => f
                .debug_struct("Percent")
                .field("precision", precision)
                .field("min_move", min_move)
                .finish(),
            Self::Custom { min_move, .. } => f
                .debug_struct("Custom")
                .field("min_move", min_move)
                .field("formatter", &"<formatter>")
                .finish(),
        }
    }
}

impl PartialEq for ValueFormat {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Decimal {
                    precision: p1,
                    min_move: m1,
                },
                Self::Decimal {
                    precision: p2,
                    min_move: m2,
                },
            ) => p1 == p2 && m1 == m2,
            (
                Self::Compact {
                    precision: p1,
                    min_move: m1,
                },
                Self::Compact {
                    precision: p2,
                    min_move: m2,
                },
            ) => p1 == p2 && m1 == m2,
            (
                Self::Percent {
                    precision: p1,
                    min_move: m1,
                },
                Self::Percent {
                    precision: p2,
                    min_move: m2,
                },
            ) => p1 == p2 && m1 == m2,
            (
                Self::Custom {
                    min_move: m1,
                    formatter: f1,
                },
                Self::Custom {
                    min_move: m2,
                    formatter: f2,
                },
            ) => m1 == m2 && Arc::ptr_eq(f1, f2),
            _ => false,
        }
    }
}

impl ValueFormat {
    /// Fixed-decimal price format convenience constructor.
    #[must_use]
    pub const fn price(precision: usize, min_move: f64) -> Self {
        Self::Decimal {
            precision,
            min_move,
        }
    }

    /// Standard integer volume format (`K/M/B/T`, `precision = 2`, `min_move = 1.0`).
    #[must_use]
    pub const fn volume() -> Self {
        Self::Compact {
            precision: 2,
            min_move: 1.0,
        }
    }

    /// Returns the configured minimum tick increment.
    #[must_use]
    pub fn min_move(&self) -> f64 {
        match self {
            Self::Decimal { min_move, .. }
            | Self::Compact { min_move, .. }
            | Self::Percent { min_move, .. }
            | Self::Custom { min_move, .. } => *min_move,
        }
    }

    /// Validates that `min_move` is finite and strictly positive.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError::InvalidPositiveNumber`] when `min_move` is not
    /// finite and strictly positive.
    pub fn validate(&self) -> Result<(), StyleError> {
        let min_move = self.min_move();
        if !min_move.is_finite() || min_move <= 0.0 {
            return Err(StyleError::InvalidPositiveNumber {
                field: "min_move",
                value: min_move,
            });
        }
        Ok(())
    }

    /// Formats one finite scalar value using this format and active tick `step`.
    #[must_use]
    pub fn format_value(&self, value: f64, step: f64) -> String {
        let mut out = String::new();
        self.format_value_into(&mut out, value, step);
        out
    }

    /// Formats one finite scalar value into `out` after clearing it, avoiding
    /// heap allocation once `out` has capacity (except for `Custom` callbacks).
    pub(crate) fn format_value_into(&self, out: &mut String, value: f64, step: f64) {
        use std::fmt::Write as _;
        out.clear();
        if !value.is_finite() {
            out.push('—');
            return;
        }
        match self {
            Self::Decimal { precision, .. } => {
                let decimals = (*precision).max(decimals_for_step(step)).min(10);
                let normalized = normalize_zero(value, decimals);
                let _ = write!(out, "{normalized:.decimals$}");
            }
            Self::Compact { precision, .. } => {
                format_compact_volume_into(out, value, *precision, step);
            }
            Self::Percent { precision, .. } => {
                let decimals = (*precision).max(decimals_for_step(step)).min(10);
                let normalized = normalize_zero(value, decimals);
                let _ = write!(out, "{normalized:.decimals$}%");
            }
            Self::Custom { formatter, .. } => {
                out.push_str(&formatter(value));
            }
        }
    }
}

pub(crate) fn decimals_for_step(step: f64) -> usize {
    let step = step.abs();
    if !step.is_finite() || step <= 0.0 {
        return 2;
    }
    let mut scale = 1.0_f64;
    for decimals in 0..=10 {
        let scaled = step * scale;
        if (scaled - scaled.round()).abs() <= 1e-6 * scaled.abs().max(1.0) {
            return decimals;
        }
        scale *= 10.0;
    }
    (-step.log10().floor()).clamp(0.0, 10.0) as usize
}

fn normalize_zero(value: f64, decimals: usize) -> f64 {
    if value.abs() < 0.5 * 10.0_f64.powi(-(decimals as i32)) {
        0.0
    } else {
        value
    }
}

pub(crate) fn format_compact_volume_into(
    out: &mut String,
    value: f64,
    precision: usize,
    step: f64,
) {
    use std::fmt::Write as _;
    out.clear();
    let abs = value.abs();
    let unit = if abs >= 1e12 {
        Some(("T", 1e12))
    } else if abs >= 1e9 {
        Some(("B", 1e9))
    } else if abs >= 1e6 {
        Some(("M", 1e6))
    } else if abs >= 1e3 {
        Some(("K", 1e3))
    } else {
        None
    };
    if let Some((suffix, divisor)) = unit {
        let scaled = value / divisor;
        let step_decimals = decimals_for_step(step / divisor);
        let decimals = precision.max(step_decimals).min(4);
        let normalized = normalize_zero(scaled, decimals);
        let _ = write!(out, "{normalized:.decimals$}");
        if out.contains('.') {
            let trimmed = out.trim_end_matches('0').trim_end_matches('.').len();
            out.truncate(trimmed);
        }
        out.push_str(suffix);
    } else {
        let decimals = if precision == 0 || (abs - abs.round()).abs() < 1e-9 && step >= 1.0 {
            0
        } else {
            precision.max(decimals_for_step(step)).min(10)
        };
        let normalized = normalize_zero(value, decimals);
        let _ = write!(out, "{normalized:.decimals$}");
        if decimals > 0 && step >= 1.0 && out.contains('.') {
            let trimmed = out.trim_end_matches('0').trim_end_matches('.').len();
            out.truncate(trimmed);
        }
    }
}
