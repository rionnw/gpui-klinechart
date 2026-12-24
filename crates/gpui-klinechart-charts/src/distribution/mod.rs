//! Return distribution histogram with parametric Normal PDF, Gaussian KDE,
//! and historical VaR / CVaR risk markers.
//!
//! Provides two rendering tiers:
//! - Tier A (stateless): [`compute_distribution`], [`paint_return_distribution`],
//!   [`paint_return_distribution_with_cache`], and [`paint_distribution_data`].
//! - Tier B (interactive entity): [`ReturnDistributionChart`] with cached
//!   statistics/histograms, bin hover inspection, and tooltip cards.

mod paint;
mod stats;

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use gpui_kit::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Window, canvas, div,
};
use gpui_klinechart::{
    ChartRenderCache, Color, LinePattern, LineStyle, TrendPalette, ValueFormatter,
};

use crate::ChartsError;
use crate::render_util::opt_arc_eq;

pub use paint::{
    paint_distribution_data, paint_return_distribution, paint_return_distribution_with_cache,
};
pub use stats::compute_distribution;

const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
const DEFAULT_FONT_SIZE: f32 = 12.0;
const DEFAULT_SMALL_FONT_SIZE: f32 = 10.5;

fn default_dark_positive() -> Color {
    Color::from_rgb_hex(0x3fb950)
}

fn default_dark_negative() -> Color {
    Color::from_rgb_hex(0xf85149)
}

fn default_dark_tail_loss() -> Color {
    Color::from_rgb_hex(0xda3633)
}

fn default_light_positive() -> Color {
    Color::from_rgb_hex(0x1a7f37)
}

fn default_light_negative() -> Color {
    Color::from_rgb_hex(0xcf222e)
}

fn default_light_tail_loss() -> Color {
    Color::from_rgb_hex(0xa40e26)
}

fn default_confidence_levels() -> Vec<f64> {
    vec![0.95, 0.99]
}

fn default_line_dark(hex: u32, width: f32, dash: Option<(f32, f32)>) -> LineStyle {
    let mut line = LineStyle::default();
    line.color = Color::from_rgb_hex(hex);
    line.width = width;
    if let Some((d, g)) = dash {
        line.pattern = LinePattern::Dashed { dash: d, gap: g };
    }
    line
}

fn default_line_light(hex: u32, width: f32, dash: Option<(f32, f32)>) -> LineStyle {
    let mut line = LineStyle::default();
    line.color = Color::from_rgb_hex(hex);
    line.width = width;
    if let Some((d, g)) = dash {
        line.pattern = LinePattern::Dashed { dash: d, gap: g };
    }
    line
}

/// Historical left-tail Value-at-Risk and Conditional Value-at-Risk (Expected
/// Shortfall) at a given confidence level.
///
/// Returns use the same sign convention as the input series (e.g. a daily
/// return of `-0.024` represents `-2.4%`), and [`Self::cvar`] is always less
/// than or equal to [`Self::var`] for a left-tail distribution.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VarMetric {
    /// Confidence level in `(0.0, 1.0)` (for example `0.95` for VaR 95%).
    pub confidence: f64,
    /// Historical left-tail quantile at `1.0 - confidence`.
    pub var: f64,
    /// Mean return across all observations at or below [`Self::var`].
    pub cvar: f64,
}

/// Descriptive sample statistics and tail-risk metrics for a return slice.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DistributionStats {
    /// Number of finite return observations included in the calculation.
    pub count: usize,
    /// Arithmetic sample mean.
    pub mean: f64,
    /// Exact sample median.
    pub median: f64,
    /// Sample standard deviation using Bessel's correction (`0.0` when `count < 2`).
    pub std_dev: f64,
    /// Adjusted sample skewness (`0.0` when `count < 3` or `std_dev == 0.0`).
    pub skewness: f64,
    /// Adjusted excess kurtosis (normal distribution = `0.0`; `0.0` when `count < 4`
    /// or `std_dev == 0.0`).
    pub excess_kurtosis: f64,
    /// Minimum finite return.
    pub min: f64,
    /// Maximum finite return.
    pub max: f64,
    /// Fraction of finite observations strictly greater than `0.0`.
    pub win_rate: f64,
    /// Sorted, deduplicated VaR / CVaR metrics for each configured confidence level.
    pub var_levels: Vec<VarMetric>,
}

impl DistributionStats {
    fn empty() -> Self {
        Self {
            count: 0,
            mean: 0.0,
            median: 0.0,
            std_dev: 0.0,
            skewness: 0.0,
            excess_kurtosis: 0.0,
            min: 0.0,
            max: 0.0,
            win_rate: 0.0,
            var_levels: Vec::new(),
        }
    }
}

/// One histogram bucket of binned return observations.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct HistogramBin {
    /// Inclusive lower return bound.
    pub start: f64,
    /// Upper return bound (inclusive for the final bin).
    pub end: f64,
    /// Number of finite observations falling inside this bucket.
    pub count: usize,
    /// Fraction of total observations in this bucket (`count / stats.count`).
    pub frequency: f64,
    /// Probability density (`frequency / (end - start)`).
    pub density: f64,
    /// Whether this bin lies inside the left VaR tail at the lowest configured
    /// confidence level.
    pub is_tail_loss: bool,
}

/// Overlay curve selection drawn atop the return histogram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DistributionOverlayMode {
    /// Draw no theoretical or empirical density curve.
    None,
    /// Draw the parametric Gaussian PDF only.
    Normal,
    /// Draw the Silverman-bandwidth Gaussian KDE curve only.
    Kde,
    /// Draw both the Normal PDF and the KDE curve.
    #[default]
    Both,
}

/// Precomputed return distribution histogram, summary statistics, and density curves.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DistributionData {
    /// Sample statistics and tail-risk metrics.
    pub stats: DistributionStats,
    /// Binned histogram bars covering `[stats.min, stats.max]`.
    pub bins: Vec<HistogramBin>,
    /// Sampled parametric Gaussian probability density curve `(x, density)`.
    pub normal_curve: Vec<(f64, f64)>,
    /// Sampled Gaussian KDE density curve `(x, density)`.
    pub kde_curve: Vec<(f64, f64)>,
    /// Display domain lower bound (padded around sample range and Normal tails).
    pub x_min: f64,
    /// Display domain upper bound.
    pub x_max: f64,
    /// Maximum density across histogram bars and both density curves.
    pub max_density: f64,
}

impl DistributionData {
    fn empty() -> Self {
        Self {
            stats: DistributionStats::empty(),
            bins: Vec::new(),
            normal_curve: Vec::new(),
            kde_curve: Vec::new(),
            x_min: 0.0,
            x_max: 0.0,
            max_density: 0.0,
        }
    }
}

/// Hover payload for a hovered histogram bin.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DistributionHoverInfo {
    /// Index of the hovered bin in [`DistributionData::bins`].
    pub bin_index: usize,
    /// Inclusive lower return bound of the hovered bin.
    pub range_start: f64,
    /// Upper return bound of the hovered bin.
    pub range_end: f64,
    /// Number of observations in the hovered bin.
    pub count: usize,
    /// Fraction of total observations in the hovered bin.
    pub frequency: f64,
    /// Interpolated Gaussian PDF density at the bin midpoint when enabled.
    pub normal_density: Option<f64>,
    /// Interpolated KDE density at the bin midpoint when enabled.
    pub kde_density: Option<f64>,
}

/// Styling and layout configuration for [`ReturnDistributionChart`] and
/// [`paint_return_distribution`].
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ReturnDistributionStyle {
    /// Overlay density curve mode (`Both`, `Normal`, `Kde`, `None`).
    pub overlay_mode: DistributionOverlayMode,
    /// Optional explicit bin count (`None` chooses Freedman–Diaconis / Sturges).
    pub bin_count: Option<usize>,
    /// Confidence levels in `(0.0, 1.0)` for VaR / CVaR statistics.
    #[cfg_attr(feature = "serde", serde(default = "default_confidence_levels"))]
    pub confidence_levels: Vec<f64>,
    /// Whether input values are already percentage points (`0.01 = 1%`) rather
    /// than return fractions.
    pub input_is_percent: bool,
    /// Whether to draw a vertical reference line at the sample mean.
    pub show_mean: bool,
    /// Whether to draw a vertical reference line at the sample median.
    pub show_median: bool,
    /// Whether to draw a dashed vertical line at zero return.
    pub show_zero_line: bool,
    /// Whether to draw vertical VaR reference lines for configured levels.
    pub show_var_lines: bool,
    /// Whether to draw vertical CVaR (Expected Shortfall) reference lines.
    pub show_cvar_lines: bool,
    /// Whether to draw horizontal and vertical background grid lines.
    pub show_grid: bool,
    /// Whether to render the compact top statistics header strip.
    pub show_stats_header: bool,
    /// Whether to render the compact top legend strip.
    pub show_legend: bool,
    /// Chart canvas background color.
    pub background: Color,
    /// Grid line color.
    pub grid: Color,
    /// Axis tick label color.
    pub axis_text: Color,
    /// Primary text color (header values and tooltips).
    pub text: Color,
    /// Secondary muted text color (captions and legend).
    pub muted_text: Color,
    /// Fill color for positive-return histogram bars.
    pub positive_bar_color: Color,
    /// Fill color for negative-return histogram bars outside the VaR tail.
    pub negative_bar_color: Color,
    /// Fill color for histogram bars inside the left VaR tail.
    pub tail_loss_bar_color: Color,
    /// Stroke style for the parametric Gaussian PDF curve.
    pub normal_line: LineStyle,
    /// Stroke style for the empirical Gaussian KDE curve.
    pub kde_line: LineStyle,
    /// Stroke style for the zero-return reference line.
    pub zero_line: LineStyle,
    /// Stroke style for the mean reference line.
    pub mean_line: LineStyle,
    /// Stroke style for the median reference line.
    pub median_line: LineStyle,
    /// Stroke style for VaR reference lines.
    pub var_line: LineStyle,
    /// Stroke style for CVaR reference lines.
    pub cvar_line: LineStyle,
    /// Tooltip and pill badge background color.
    pub tooltip_background: Color,
    /// Tooltip and pill badge border color.
    pub tooltip_border: Color,
    /// Tooltip primary text color.
    pub tooltip_text: Color,
    /// Tooltip secondary text color.
    pub tooltip_muted_text: Color,
    /// Base font size in logical pixels.
    pub font_size: f32,
    /// Small font size in logical pixels for axis, legend, and tooltips.
    pub small_font_size: f32,
    /// Font family name.
    pub font_family: String,
    /// Optional custom number/percent formatter for axis and tooltip labels.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
}

impl fmt::Debug for ReturnDistributionStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReturnDistributionStyle")
            .field("overlay_mode", &self.overlay_mode)
            .field("bin_count", &self.bin_count)
            .field("confidence_levels", &self.confidence_levels)
            .field("input_is_percent", &self.input_is_percent)
            .field("show_mean", &self.show_mean)
            .field("show_median", &self.show_median)
            .field("show_zero_line", &self.show_zero_line)
            .field("show_var_lines", &self.show_var_lines)
            .field("show_cvar_lines", &self.show_cvar_lines)
            .field("show_grid", &self.show_grid)
            .field("show_stats_header", &self.show_stats_header)
            .field("show_legend", &self.show_legend)
            .field("background", &self.background)
            .field("grid", &self.grid)
            .field("axis_text", &self.axis_text)
            .field("text", &self.text)
            .field("muted_text", &self.muted_text)
            .field("positive_bar_color", &self.positive_bar_color)
            .field("negative_bar_color", &self.negative_bar_color)
            .field("tail_loss_bar_color", &self.tail_loss_bar_color)
            .field("normal_line", &self.normal_line)
            .field("kde_line", &self.kde_line)
            .field("zero_line", &self.zero_line)
            .field("mean_line", &self.mean_line)
            .field("median_line", &self.median_line)
            .field("var_line", &self.var_line)
            .field("cvar_line", &self.cvar_line)
            .field("tooltip_background", &self.tooltip_background)
            .field("tooltip_border", &self.tooltip_border)
            .field("tooltip_text", &self.tooltip_text)
            .field("tooltip_muted_text", &self.tooltip_muted_text)
            .field("font_size", &self.font_size)
            .field("small_font_size", &self.small_font_size)
            .field("font_family", &self.font_family)
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<fn>"),
            )
            .finish()
    }
}

impl PartialEq for ReturnDistributionStyle {
    fn eq(&self, other: &Self) -> bool {
        self.overlay_mode == other.overlay_mode
            && self.bin_count == other.bin_count
            && self.confidence_levels == other.confidence_levels
            && self.input_is_percent == other.input_is_percent
            && self.show_mean == other.show_mean
            && self.show_median == other.show_median
            && self.show_zero_line == other.show_zero_line
            && self.show_var_lines == other.show_var_lines
            && self.show_cvar_lines == other.show_cvar_lines
            && self.show_grid == other.show_grid
            && self.show_stats_header == other.show_stats_header
            && self.show_legend == other.show_legend
            && self.background == other.background
            && self.grid == other.grid
            && self.axis_text == other.axis_text
            && self.text == other.text
            && self.muted_text == other.muted_text
            && self.positive_bar_color == other.positive_bar_color
            && self.negative_bar_color == other.negative_bar_color
            && self.tail_loss_bar_color == other.tail_loss_bar_color
            && self.normal_line == other.normal_line
            && self.kde_line == other.kde_line
            && self.zero_line == other.zero_line
            && self.mean_line == other.mean_line
            && self.median_line == other.median_line
            && self.var_line == other.var_line
            && self.cvar_line == other.cvar_line
            && self.tooltip_background == other.tooltip_background
            && self.tooltip_border == other.tooltip_border
            && self.tooltip_text == other.tooltip_text
            && self.tooltip_muted_text == other.tooltip_muted_text
            && self.font_size == other.font_size
            && self.small_font_size == other.small_font_size
            && self.font_family == other.font_family
            && opt_arc_eq(&self.value_formatter, &other.value_formatter)
    }
}

impl Default for ReturnDistributionStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl ReturnDistributionStyle {
    /// Built-in dark theme.
    #[must_use]
    pub fn dark() -> Self {
        let positive = default_dark_positive();
        let negative = default_dark_negative();
        let tail = default_dark_tail_loss();
        let mut var_line = default_line_dark(0xf85149, 1.2, Some((3.0, 3.0)));
        var_line.color = tail;
        Self {
            overlay_mode: DistributionOverlayMode::Both,
            bin_count: None,
            confidence_levels: default_confidence_levels(),
            input_is_percent: false,
            show_mean: true,
            show_median: true,
            show_zero_line: true,
            show_var_lines: true,
            show_cvar_lines: true,
            show_grid: true,
            show_stats_header: true,
            show_legend: true,
            background: Color::from_rgb_hex(0x0d1117),
            grid: Color::from_rgb_hex(0x1c2636),
            axis_text: Color::from_rgb_hex(0x8b98ab),
            text: Color::from_rgb_hex(0xe6edf3),
            muted_text: Color::from_rgb_hex(0x8b98ab),
            positive_bar_color: positive,
            negative_bar_color: negative,
            tail_loss_bar_color: tail,
            normal_line: default_line_dark(0xd29922, 1.5, Some((5.0, 3.0))),
            kde_line: default_line_dark(0x58a6ff, 2.0, None),
            zero_line: default_line_dark(0x6e7681, 1.0, Some((3.0, 3.0))),
            mean_line: default_line_dark(0x79c0ff, 1.2, None),
            median_line: default_line_dark(0xbc8cff, 1.2, Some((4.0, 3.0))),
            var_line,
            cvar_line: default_line_dark(0xf0883e, 1.2, Some((2.0, 2.0))),
            tooltip_background: Color::from_rgb_hex(0x161b22),
            tooltip_border: Color::from_rgb_hex(0x30363d),
            tooltip_text: Color::from_rgb_hex(0xe6edf3),
            tooltip_muted_text: Color::from_rgb_hex(0x8b98ab),
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            value_formatter: None,
        }
    }

    /// Built-in light theme.
    #[must_use]
    pub fn light() -> Self {
        let positive = default_light_positive();
        let negative = default_light_negative();
        let tail = default_light_tail_loss();
        let mut var_line = default_line_light(0xcf222e, 1.2, Some((3.0, 3.0)));
        var_line.color = tail;
        Self {
            overlay_mode: DistributionOverlayMode::Both,
            bin_count: None,
            confidence_levels: default_confidence_levels(),
            input_is_percent: false,
            show_mean: true,
            show_median: true,
            show_zero_line: true,
            show_var_lines: true,
            show_cvar_lines: true,
            show_grid: true,
            show_stats_header: true,
            show_legend: true,
            background: Color::from_rgb_hex(0xffffff),
            grid: Color::from_rgb_hex(0xeaeef2),
            axis_text: Color::from_rgb_hex(0x57606a),
            text: Color::from_rgb_hex(0x1f2328),
            muted_text: Color::from_rgb_hex(0x57606a),
            positive_bar_color: positive,
            negative_bar_color: negative,
            tail_loss_bar_color: tail,
            normal_line: default_line_light(0x9a6700, 1.5, Some((5.0, 3.0))),
            kde_line: default_line_light(0x0969da, 2.0, None),
            zero_line: default_line_light(0x8c959f, 1.0, Some((3.0, 3.0))),
            mean_line: default_line_light(0x0969da, 1.2, None),
            median_line: default_line_light(0x8250df, 1.2, Some((4.0, 3.0))),
            var_line,
            cvar_line: default_line_light(0xbc4c00, 1.2, Some((2.0, 2.0))),
            tooltip_background: Color::from_rgb_hex(0xf6f8fa),
            tooltip_border: Color::from_rgb_hex(0xd8dee4),
            tooltip_text: Color::from_rgb_hex(0x1f2328),
            tooltip_muted_text: Color::from_rgb_hex(0x57606a),
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            value_formatter: None,
        }
    }

    /// Applies a [`TrendPalette`] to positive/negative/tail bars and VaR line.
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.positive_bar_color = palette.up;
        self.negative_bar_color = palette.down;
        self.tail_loss_bar_color = palette.down;
        self.var_line.color = palette.down;
        self
    }

    /// Sets [`Self::overlay_mode`] and returns `self`.
    #[must_use]
    pub const fn with_overlay_mode(mut self, mode: DistributionOverlayMode) -> Self {
        self.overlay_mode = mode;
        self
    }

    /// Sets [`Self::bin_count`] and returns `self`.
    #[must_use]
    pub const fn with_bin_count(mut self, bin_count: Option<usize>) -> Self {
        self.bin_count = bin_count;
        self
    }

    /// Sets [`Self::confidence_levels`] and returns `self`.
    #[must_use]
    pub fn with_confidence_levels(mut self, levels: Vec<f64>) -> Self {
        self.confidence_levels = levels;
        self
    }

    /// Sets [`Self::input_is_percent`] and returns `self`.
    #[must_use]
    pub const fn with_input_is_percent(mut self, input_is_percent: bool) -> Self {
        self.input_is_percent = input_is_percent;
        self
    }

    /// Sets [`Self::show_stats_header`] and returns `self`.
    #[must_use]
    pub const fn with_show_stats_header(mut self, show: bool) -> Self {
        self.show_stats_header = show;
        self
    }

    /// Sets [`Self::show_legend`] and returns `self`.
    #[must_use]
    pub const fn with_show_legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }

    /// Sets [`Self::show_grid`] and returns `self`.
    #[must_use]
    pub const fn with_show_grid(mut self, show: bool) -> Self {
        self.show_grid = show;
        self
    }

    /// Sets [`Self::show_mean`] and returns `self`.
    #[must_use]
    pub const fn with_show_mean(mut self, show: bool) -> Self {
        self.show_mean = show;
        self
    }

    /// Sets [`Self::show_median`] and returns `self`.
    #[must_use]
    pub const fn with_show_median(mut self, show: bool) -> Self {
        self.show_median = show;
        self
    }

    /// Sets [`Self::show_zero_line`] and returns `self`.
    #[must_use]
    pub const fn with_show_zero_line(mut self, show: bool) -> Self {
        self.show_zero_line = show;
        self
    }

    /// Sets [`Self::show_var_lines`] and returns `self`.
    #[must_use]
    pub const fn with_show_var_lines(mut self, show: bool) -> Self {
        self.show_var_lines = show;
        self
    }

    /// Sets [`Self::show_cvar_lines`] and returns `self`.
    #[must_use]
    pub const fn with_show_cvar_lines(mut self, show: bool) -> Self {
        self.show_cvar_lines = show;
        self
    }

    /// Sets [`Self::font_size`] and returns `self`.
    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets [`Self::small_font_size`] and returns `self`.
    #[must_use]
    pub const fn with_small_font_size(mut self, small_font_size: f32) -> Self {
        self.small_font_size = small_font_size;
        self
    }

    /// Sets [`Self::font_family`] and returns `self`.
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Sets [`Self::value_formatter`] and returns `self`.
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = formatter;
        self
    }

    /// Validates `bin_count`, `confidence_levels`, font sizes, and line styles.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if any parameter or referenced line style is invalid.
    pub fn validate(&self) -> Result<(), ChartsError> {
        stats::validate_params(self.bin_count, &self.confidence_levels)?;
        if !self.font_size.is_finite() || self.font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "font_size",
                value: self.font_size,
            });
        }
        if !self.small_font_size.is_finite() || self.small_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "small_font_size",
                value: self.small_font_size,
            });
        }
        self.normal_line.validate()?;
        self.kde_line.validate()?;
        self.zero_line.validate()?;
        self.mean_line.validate()?;
        self.median_line.validate()?;
        self.var_line.validate()?;
        self.cvar_line.validate()?;
        Ok(())
    }
}

type HoverCallback = Box<dyn Fn(Option<&DistributionHoverInfo>) + 'static>;

/// Interactive GPUI entity rendering a return distribution histogram with
/// cached histogram/KDE computation, bin hover inspection, and tooltip cards.
pub struct ReturnDistributionChart {
    returns: Rc<[f64]>,
    style: Rc<ReturnDistributionStyle>,
    data: Rc<DistributionData>,
    data_revision: u64,
    style_revision: u64,
    hover: Option<DistributionHoverInfo>,
    hover_pos: Option<(f32, f32)>,
    on_hover: Option<HoverCallback>,
    last_layout: Rc<Cell<Option<paint::DistributionLayout>>>,
    text_cache: Rc<ChartRenderCache>,
    #[cfg(test)]
    rebuild_count: Rc<Cell<usize>>,
}

/// Native GPUI events emitted by [`ReturnDistributionChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ReturnDistributionEvent {
    /// The hovered histogram bin changed (`None` when leaving the plot).
    HoverChanged(Option<DistributionHoverInfo>),
}

impl EventEmitter<ReturnDistributionEvent> for ReturnDistributionChart {}

impl ReturnDistributionChart {
    /// Creates a new [`ReturnDistributionChart`] entity after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`ReturnDistributionStyle::validate`] fails.
    pub fn try_new(
        returns: Vec<f64>,
        style: ReturnDistributionStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(returns, style, cx))
    }

    /// Creates a new [`ReturnDistributionChart`] entity with `returns` and `style`.
    ///
    /// Accepts `style` without validating so invalid styles paint a silent
    /// no-op until replaced via [`Self::try_set_style`].
    pub fn new(returns: Vec<f64>, style: ReturnDistributionStyle, _cx: &mut Context<Self>) -> Self {
        let data = Rc::new(compute_data_for(&returns, &style));
        Self {
            returns: Rc::from(returns),
            style: Rc::new(style),
            data,
            data_revision: 1,
            style_revision: 1,
            hover: None,
            hover_pos: None,
            on_hover: None,
            last_layout: Rc::new(Cell::new(None)),
            text_cache: Rc::new(ChartRenderCache::new()),
            #[cfg(test)]
            rebuild_count: Rc::new(Cell::new(0)),
        }
    }

    fn recompute_data(&mut self) {
        self.data = Rc::new(compute_data_for(&self.returns, &self.style));
        self.data_revision = self.data_revision.wrapping_add(1);
        #[cfg(test)]
        self.rebuild_count.set(self.rebuild_count.get() + 1);
    }

    /// Replaces the displayed return observations and clears stale hover state.
    pub fn set_returns(&mut self, returns: Vec<f64>, cx: &mut Context<Self>) {
        self.returns = Rc::from(returns);
        self.recompute_data();
        let had_hover = self.hover.take().is_some();
        self.hover_pos = None;
        if had_hover {
            self.fire_hover(cx);
        }
        cx.notify();
    }

    /// Returns the configured return observations.
    #[must_use]
    pub fn returns(&self) -> &[f64] {
        &self.returns
    }

    /// Returns the active chart style.
    #[must_use]
    pub fn style(&self) -> &ReturnDistributionStyle {
        &self.style
    }

    /// Returns the computed distribution data (histogram, curves, stats).
    #[must_use]
    pub fn data(&self) -> &DistributionData {
        &self.data
    }

    /// Returns summary statistics for the current return slice.
    #[must_use]
    pub fn stats(&self) -> &DistributionStats {
        &self.data.stats
    }

    /// Returns the active hovered bin payload, if any.
    #[must_use]
    pub fn hover_info(&self) -> Option<&DistributionHoverInfo> {
        self.hover.as_ref()
    }

    /// Validates and replaces the chart style atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state when validation fails.
    pub fn try_set_style(
        &mut self,
        style: ReturnDistributionStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let data_affecting = style.bin_count != self.style.bin_count
            || style.confidence_levels != self.style.confidence_levels;
        let layout_affecting = style.font_size != self.style.font_size
            || style.small_font_size != self.style.small_font_size
            || style.font_family != self.style.font_family
            || style.show_grid != self.style.show_grid
            || style.show_stats_header != self.style.show_stats_header
            || style.show_legend != self.style.show_legend
            || style.show_mean != self.style.show_mean
            || style.show_median != self.style.show_median
            || style.show_zero_line != self.style.show_zero_line
            || style.show_var_lines != self.style.show_var_lines
            || style.show_cvar_lines != self.style.show_cvar_lines;
        self.style = Rc::new(style);
        self.style_revision = self.style_revision.wrapping_add(1);
        if data_affecting {
            self.recompute_data();
        }
        if data_affecting || layout_affecting {
            if self.hover.take().is_some() {
                self.hover_pos = None;
                self.fire_hover(cx);
            }
        } else if let Some(h) = &self.hover {
            let updated = paint::build_hover_info(&self.data, &self.style, h.bin_index);
            if updated != self.hover {
                self.hover = updated;
                self.fire_hover(cx);
            }
        }
        cx.notify();
        Ok(())
    }

    /// Registers a callback invoked when the hovered histogram bin changes.
    pub fn on_hover(
        &mut self,
        callback: impl Fn(Option<&DistributionHoverInfo>) + 'static,
    ) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    fn fire_hover(&self, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_hover {
            cb(self.hover.as_ref());
        }
        cx.emit(ReturnDistributionEvent::HoverChanged(self.hover.clone()));
    }

    fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.hover.take().is_some() {
            self.hover_pos = None;
            self.fire_hover(cx);
            cx.notify();
        } else {
            self.hover_pos = None;
        }
    }

    fn handle_hover_change(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered {
            self.clear_hover(cx);
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        self.update_hover_at(abs_x, abs_y, cx);
    }

    fn update_hover_at(&mut self, abs_x: f32, abs_y: f32, cx: &mut Context<Self>) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        if !layout.contains_plot(abs_x, abs_y) {
            self.clear_hover(cx);
            return;
        }
        let next_hover = layout
            .hit_bin(abs_x, &self.data.bins)
            .and_then(|idx| paint::build_hover_info(&self.data, &self.style, idx));
        if self.hover != next_hover {
            self.hover = next_hover;
            self.hover_pos = self.hover.as_ref().map(|_| (abs_x, abs_y));
            self.fire_hover(cx);
            cx.notify();
        } else if self.hover.is_some() {
            self.hover_pos = Some((abs_x, abs_y));
            cx.notify();
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        self.update_hover_at(abs_x, abs_y, cx);
    }
}

fn compute_data_for(returns: &[f64], style: &ReturnDistributionStyle) -> DistributionData {
    compute_distribution(returns, style.bin_count, &style.confidence_levels)
        .unwrap_or_else(|_| DistributionData::empty())
}

impl Render for ReturnDistributionChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data_prepaint = Rc::clone(&self.data);
        let data_paint = Rc::clone(&self.data);
        let style_prepaint = Rc::clone(&self.style);
        let style_paint = Rc::clone(&self.style);
        let hovered_bin = self.hover.as_ref().map(|h| h.bin_index);
        let hover_pos = self.hover_pos;
        let last_layout = Rc::clone(&self.last_layout);
        let text_cache_prepaint = Rc::clone(&self.text_cache);
        let text_cache_paint = Rc::clone(&self.text_cache);
        let weak_for_sync = cx.entity().downgrade();

        div()
            .id(("return-distribution-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_change))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let prev = last_layout.get();
                        let prepared = paint::prepare_distribution_layout(
                            &data_prepaint,
                            &style_prepaint,
                            Some(text_cache_prepaint.as_ref()),
                            bounds,
                            window,
                        );
                        let layout = prepared.as_ref().map(|p| p.layout);
                        last_layout.set(layout);
                        let geom_changed = match (prev, layout) {
                            (Some(a), Some(b)) => a.plot != b.plot || a.x_axis != b.x_axis,
                            (Some(_), None) => true,
                            _ => false,
                        };
                        if geom_changed {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    chart.clear_hover(cx);
                                });
                            });
                        }
                        prepared
                    },
                    move |bounds, prepared, window, cx| {
                        let Some(prepared) = prepared else {
                            return;
                        };
                        let local_cursor = hover_pos.map(|(x, y)| {
                            (
                                x - f32::from(bounds.origin.x),
                                y - f32::from(bounds.origin.y),
                            )
                        });
                        paint::paint_distribution_with_layout(
                            &data_paint,
                            &style_paint,
                            hovered_bin,
                            local_cursor,
                            &prepared,
                            Some(text_cache_paint.as_ref()),
                            bounds,
                            window,
                            cx,
                        );
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, Entity, TestAppContext, point, px, size};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn distribution_stats_handle_constant_empty_and_non_finite_inputs() {
        let empty = compute_distribution(&[], None, &[0.95]).expect("empty ok");
        assert_eq!(empty.stats.count, 0);
        assert!(empty.bins.is_empty());

        let dirty = compute_distribution(
            &[f64::NAN, 0.02, f64::INFINITY, 0.02, f64::NEG_INFINITY],
            None,
            &[0.95],
        )
        .expect("constant ok");
        assert_eq!(dirty.stats.count, 2);
        assert_eq!(dirty.stats.mean, 0.02);
        assert_eq!(dirty.stats.std_dev, 0.0);
        assert_eq!(dirty.stats.skewness, 0.0);
        assert_eq!(dirty.stats.excess_kurtosis, 0.0);
        assert_eq!(dirty.stats.win_rate, 1.0);
        assert_eq!(dirty.bins.len(), 1);
        assert_eq!(dirty.bins[0].count, 2);
    }

    #[test]
    fn distribution_var_cvar_ordering_and_validation_errors() {
        let samples = [
            -0.08, -0.05, -0.03, -0.02, -0.01, 0.0, 0.01, 0.02, 0.03, 0.04,
        ];
        let data = compute_distribution(&samples, Some(6), &[0.95, 0.99]).expect("valid");
        assert_eq!(data.stats.count, samples.len());
        assert_eq!(data.bins.len(), 6);
        for level in &data.stats.var_levels {
            assert!(level.cvar <= level.var + 1e-12);
        }
        assert!(data.stats.var_levels[1].var <= data.stats.var_levels[0].var);

        let bad_bins = compute_distribution(&samples, Some(0), &[0.95]).unwrap_err();
        assert!(matches!(bad_bins, ChartsError::InvalidCount { .. }));
        let bad_conf = compute_distribution(&samples, None, &[1.0]).unwrap_err();
        assert!(matches!(bad_conf, ChartsError::InvalidProbability { .. }));
        let nan_conf = compute_distribution(&samples, None, &[f64::NAN]).unwrap_err();
        assert!(matches!(nan_conf, ChartsError::InvalidProbability { .. }));
    }

    #[test]
    fn style_validation_and_kde_integral_is_near_one() {
        assert!(ReturnDistributionStyle::dark().validate().is_ok());
        assert!(ReturnDistributionStyle::light().validate().is_ok());
        assert!(
            ReturnDistributionStyle::dark()
                .with_bin_count(Some(0))
                .validate()
                .is_err()
        );
        assert!(
            ReturnDistributionStyle::dark()
                .with_confidence_levels(vec![0.0])
                .validate()
                .is_err()
        );
        assert!(
            ReturnDistributionStyle::dark()
                .with_font_size(0.0)
                .validate()
                .is_err()
        );

        let mut rng = 42_u64;
        let mut samples = Vec::with_capacity(400);
        for _ in 0..400 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let u = ((rng >> 11) as f64) / ((1u64 << 53) as f64) - 0.5;
            samples.push(u * 0.06);
        }
        let data = compute_distribution(&samples, None, &[0.95, 0.99]).expect("valid");
        assert!(data.kde_curve.len() >= 2);
        let mut area = 0.0_f64;
        for w in data.kde_curve.windows(2) {
            area += 0.5 * (w[0].1 + w[1].1) * (w[1].0 - w[0].0);
        }
        assert!(
            (area - 1.0).abs() < 0.08,
            "KDE area should approximate 1.0, got {area}"
        );
    }

    #[gpui_kit::test]
    fn headless_stateless_and_entity_hover_caches_data(cx: &mut TestAppContext) {
        struct SmokeView;
        impl Render for SmokeView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let samples = [-0.02, -0.01, 0.0, 0.01, 0.02];
                div().size_full().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            paint_return_distribution(
                                &samples,
                                &ReturnDistributionStyle::dark(),
                                bounds,
                                window,
                                cx,
                            );
                            paint_return_distribution(
                                &samples,
                                &ReturnDistributionStyle::dark().with_font_size(-1.0),
                                bounds,
                                window,
                                cx,
                            );
                        },
                    )
                    .size_full(),
                )
            }
        }

        let window = cx.open_window(size(px(360.0), px(240.0)), |_, _| SmokeView);
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("stateless smoke");

        let returns: Vec<f64> = (-40..=40).map(|i| i as f64 * 0.002).collect();
        let hovered_count = Rc::new(Cell::new(0usize));
        let hover_cb = Rc::clone(&hovered_count);
        let chart_slot: Rc<RefCell<Option<Entity<ReturnDistributionChart>>>> =
            Rc::new(RefCell::new(None));
        let slot_init = Rc::clone(&chart_slot);
        struct Host {
            chart: Entity<ReturnDistributionChart>,
        }
        impl Render for Host {
            fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.chart.clone())
            }
        }
        let win = cx.open_window(size(px(640.0), px(400.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = ReturnDistributionChart::new(
                    returns.clone(),
                    ReturnDistributionStyle::dark(),
                    cx,
                );
                c.on_hover(move |h| {
                    if h.is_some() {
                        hover_cb.set(hover_cb.get() + 1);
                    }
                });
                c
            });
            *slot_init.borrow_mut() = Some(chart.clone());
            Host { chart }
        });
        let chart = chart_slot.borrow().clone().expect("chart entity");
        cx.update_window(win.into(), |_, window, cx| {
            window.render_frame(cx);
            let rebuild_before = chart.read(cx).rebuild_count.get();
            // Sweep mouse across plot to trigger hover.
            for x in (60..600).step_by(40) {
                window.pointer_move(point(px(x as f32), px(180.0)), None, cx);
                window.render_frame(cx);
            }
            assert!(chart.read(cx).rebuild_count.get() == rebuild_before);
            assert!(chart.read(cx).stats().count == returns.len());
            // Invalid style update rejects atomically.
            let res = chart.update(cx, |c, cx| {
                c.try_set_style(ReturnDistributionStyle::dark().with_bin_count(Some(0)), cx)
            });
            assert!(res.is_err());
            assert_eq!(chart.read(cx).stats().count, returns.len());
            let _ = hovered_count.get();
            assert!(chart.read(cx).data().bins.len() >= 5);

            // Hover a valid bin, then change overlay_mode only (updates in-place),
            // then change both bin_count + show_legend (clears hover with a single None callback).
            window.pointer_move(point(px(300.0), px(180.0)), None, cx);
            window.render_frame(cx);
            assert!(chart.read(cx).hover_info().is_some());

            let events = Rc::new(RefCell::new(Vec::<Option<usize>>::new()));
            let events_cb = Rc::clone(&events);
            chart.update(cx, |c, _cx| {
                c.on_hover(move |h| events_cb.borrow_mut().push(h.map(|info| info.bin_index)));
            });
            chart
                .update(cx, |c, cx| {
                    c.try_set_style(
                        ReturnDistributionStyle::dark()
                            .with_overlay_mode(DistributionOverlayMode::None),
                        cx,
                    )
                })
                .expect("overlay_mode update");
            assert_eq!(events.borrow().len(), 1);
            assert!(events.borrow()[0].is_some());
            assert!(
                chart
                    .read(cx)
                    .hover_info()
                    .and_then(|h| h.normal_density)
                    .is_none()
            );

            events.borrow_mut().clear();
            chart
                .update(cx, |c, cx| {
                    c.try_set_style(
                        ReturnDistributionStyle::dark()
                            .with_bin_count(Some(8))
                            .with_show_legend(false),
                        cx,
                    )
                })
                .expect("data + layout update");
            assert_eq!(*events.borrow(), vec![None]);
            assert!(chart.read(cx).hover_info().is_none());
        })
        .expect("entity hover smoke");
    }
}
