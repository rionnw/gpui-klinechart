//! Chart-level style presets, overrides, and label formatter callbacks.

use std::fmt;
use std::sync::Arc;

use super::{
    AreaStyle, BaselineStyle, Color, HistogramColorMode, HistogramStyle, HistogramStyleOverrides,
    LinePattern, LineStyle, LineStyleOverrides, StyleError, TimeZoneOffsetResolver, TrendPalette,
    check_non_negative, check_positive,
};

const DEFAULT_CANDLE_WIDTH_RATIO: f32 = 0.64;

/// Shared time-label formatter callback; may capture host state such as a
/// timezone offset or locale. Callbacks are `Arc`-shared and `Send + Sync`, so
/// `ChartStyle` is `Clone + Send + Sync` and compares formatters by pointer
/// identity (`Arc::ptr_eq`).
pub type TimeFormatter = Arc<dyn Fn(i64) -> String + Send + Sync>;
/// Shared value-label formatter callback; may capture host state such as
/// tick precision or unit suffixes. Like [`TimeFormatter`], this is
/// `Arc`-shared and `Send + Sync`.
pub type ValueFormatter = Arc<dyn Fn(f64) -> String + Send + Sync>;

fn formatter_eq<T: ?Sized>(left: &Option<Arc<T>>, right: &Option<Arc<T>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

fn optional_formatter_eq<T: ?Sized>(
    left: &Option<Option<Arc<T>>>,
    right: &Option<Option<Arc<T>>>,
) -> bool {
    match (left, right) {
        (None, None) | (Some(None), Some(None)) => true,
        (Some(Some(left)), Some(Some(right))) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

/// Complete resolved visual style for a chart.
///
/// Fields are explicit data; painting code reads only this style rather than
/// host globals. Use [`ChartStyle::dark`] / [`ChartStyle::light`] for presets
/// and [`ChartStyle::try_with_overrides`] to customize a subset of fields.
/// Formatter callbacks use `Arc<dyn Fn + Send + Sync>`, so `ChartStyle` is
/// `Clone + Send + Sync`; equality compares callbacks by `Arc::ptr_eq`.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ChartStyle {
    /// Whole view background.
    pub background: Color,
    /// Plot card / axis panel background.
    pub panel_background: Color,
    /// Grid lines.
    pub grid_line: Color,
    /// Axis borders and separators.
    pub border: Color,
    /// Primary text.
    pub text: Color,
    /// Secondary/muted text.
    pub muted_text: Color,
    /// Bullish candle body/wick color.
    pub up_candle: Color,
    /// Bearish candle body/wick color.
    pub down_candle: Color,
    /// When `true`, bullish candle bodies render hollow with a border instead
    /// of a solid fill (default `false`).
    pub hollow_up_candles: bool,
    /// Optional bullish wick color; `None` falls back to [`ChartStyle::up_candle`].
    pub up_wick: Option<Color>,
    /// Optional bearish wick color; `None` falls back to [`ChartStyle::down_candle`].
    pub down_wick: Option<Color>,
    /// Optional bullish candle border color (used when hollow or solid with an
    /// explicit border); `None` falls back to [`ChartStyle::up_candle`] for
    /// hollow candles and no extra border for solid candles.
    pub up_border: Option<Color>,
    /// Optional bearish candle border color; `None` draws no extra border.
    pub down_border: Option<Color>,
    /// Fraction of the horizontal bar slot occupied by each candlestick body;
    /// must be finite and within `(0.0, 1.0]` (default `0.64`). Adjacent candle
    /// gaps scale dynamically as `slot * (1.0 - candle_width_ratio)`.
    pub candle_width_ratio: f32,
    /// Whether horizontal value-axis grid lines are painted (default `true`).
    pub show_horizontal_grid: bool,
    /// Whether vertical time-axis grid lines are painted (default `true`).
    pub show_vertical_grid: bool,
    /// Solid or dashed stroke pattern for horizontal and vertical grid lines
    /// (default [`LinePattern::Solid`]).
    pub grid_line_pattern: LinePattern,
    /// Optional inter-pane separator color; `None` falls back to
    /// [`ChartStyle::border`].
    pub pane_separator_color: Option<Color>,
    /// Logical thickness of inter-pane separator bars (default `3.0`, finite
    /// and positive).
    pub pane_separator_thickness: f32,
    /// Optional candle/OHLC color used when `close == open` (doji/flat bars);
    /// `None` falls back to [`ChartStyle::up_candle`].
    pub flat_candle: Option<Color>,
    /// Optional crosshair line color; `None` uses `muted_text` at alpha `160`.
    pub crosshair_color: Option<Color>,
    /// Stroke width of crosshair lines in logical pixels (default `1.0`,
    /// finite and positive).
    pub crosshair_width: f32,
    /// Solid or dashed stroke pattern for crosshair lines (default `Solid`).
    pub crosshair_pattern: LinePattern,
    /// Optional background color for crosshair axis badges; `None` falls back
    /// to [`ChartStyle::border`].
    pub crosshair_label_background: Option<Color>,
    /// Optional text color for crosshair axis badges; `None` falls back to
    /// [`ChartStyle::text`].
    pub crosshair_label_text: Option<Color>,
    /// Corner radius in logical pixels for crosshair axis badges (default
    /// `0.0`, finite and non-negative).
    pub crosshair_label_corner_radius: f32,
    /// Whether the horizontal crosshair line and right-axis badge are shown
    /// (default `true`).
    pub show_crosshair_horizontal: bool,
    /// Whether the vertical crosshair line and bottom time badge are shown
    /// (default `true`).
    pub show_crosshair_vertical: bool,
    /// Whether the latest-price horizontal line is shown on the main pane
    /// (default `true`).
    pub show_last_price_line: bool,
    /// Optional color override for the latest-price horizontal line; `None`
    /// uses the last bar direction color with
    /// [`ChartStyle::last_price_line_alpha`].
    pub last_price_line_color: Option<Color>,
    /// Stroke width of the latest-price horizontal line in logical pixels
    /// (default `1.0`, finite and positive).
    pub last_price_line_width: f32,
    /// Solid or dashed stroke pattern for the latest-price horizontal line
    /// (default [`LinePattern::Solid`]).
    pub last_price_line_pattern: LinePattern,
    /// Whether the latest-price right-axis badge is shown on the main pane
    /// (default `true`).
    pub show_last_price_label: bool,
    /// Whether the right value axis strip is visible (default `true`).
    pub show_value_axis: bool,
    /// Whether the bottom time axis strip is visible (default `true`).
    pub show_time_axis: bool,
    /// Cycled line colors used by [`ChartStyle::line_style`]; empty means all
    /// lines use [`ChartStyle::default_line`]'s color.
    pub line_palette: Vec<Color>,
    /// Base line style (width, pattern, point markers); palette cycling replaces
    /// its color when the palette is non-empty.
    pub default_line: LineStyle,
    /// Base histogram (vertical column) style.
    pub default_histogram: HistogramStyle,
    /// Alpha applied to the latest-price horizontal line.
    pub last_price_line_alpha: u8,
    /// Axis/label font size.
    pub label_font_size: f32,
    /// Small footer/time-label font size.
    pub small_font_size: f32,
    /// Font family passed to GPUI text shaping. The default `.SystemUIFont`
    /// is GPUI's cross-platform system-font sentinel; hosts may override it
    /// with an explicit family name.
    pub font_family: String,
    /// When `true`, enables OpenType tabular lining numerals (`tnum=1`) when
    /// shaping axis, price, crosshair, and primitive text labels so live
    /// updates do not jitter horizontally (default `true`).
    pub tabular_nums: bool,
    /// Optional custom time label formatter; default labels Unix millisecond
    /// timestamps (`HH:MM`, `HH:MM:SS`, `HH:MM:SS.mmm`, or weight-based labels
    /// on the time axis). Skipped during `serde` serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub time_formatter: Option<TimeFormatter>,
    /// Fixed offset in seconds added to timestamps when deriving built-in
    /// time-axis boundary weights and labels; custom
    /// [`ChartStyle::time_formatter`] callbacks receive raw timestamps.
    pub time_zone_offset_seconds: i64,
    /// Optional per-timestamp timezone offset resolver (returns offset in
    /// seconds for Unix millisecond `timestamp`). When set, overrides
    /// [`ChartStyle::time_zone_offset_seconds`] for built-in time-axis
    /// boundaries and labels (supporting DST transitions). Skipped during
    /// `serde` serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub time_zone_offset_resolver: Option<TimeZoneOffsetResolver>,
    /// Optional custom value-axis/crosshair formatter applied to all panes
    /// unless overridden by [`crate::PaneAxis::value_format`]; `None` uses
    /// built-in mode-aware formatting. Skipped during `serde`
    /// serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
    /// Minimum vertical spacing between adjacent value-axis tick labels as a
    /// multiple of [`ChartStyle::label_font_size`] (default `3.0`, matching
    /// Lightweight Charts).
    pub tick_mark_density: f32,
    /// When `true`, omits value-axis ticks whose label would be clipped by the
    /// top or bottom edge of its pane (default `true`).
    pub entire_text_only: bool,
    /// Minimum value increment used by the axis tick calculator when a pane
    /// has no explicit [`crate::ValueFormat`] (default `0.01`, must be finite
    /// and positive).
    pub value_min_move: f64,
}

impl fmt::Debug for ChartStyle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChartStyle")
            .field("background", &self.background)
            .field("panel_background", &self.panel_background)
            .field("grid_line", &self.grid_line)
            .field("border", &self.border)
            .field("text", &self.text)
            .field("muted_text", &self.muted_text)
            .field("up_candle", &self.up_candle)
            .field("down_candle", &self.down_candle)
            .field("hollow_up_candles", &self.hollow_up_candles)
            .field("up_wick", &self.up_wick)
            .field("down_wick", &self.down_wick)
            .field("up_border", &self.up_border)
            .field("down_border", &self.down_border)
            .field("candle_width_ratio", &self.candle_width_ratio)
            .field("show_horizontal_grid", &self.show_horizontal_grid)
            .field("show_vertical_grid", &self.show_vertical_grid)
            .field("grid_line_pattern", &self.grid_line_pattern)
            .field("pane_separator_color", &self.pane_separator_color)
            .field("pane_separator_thickness", &self.pane_separator_thickness)
            .field("flat_candle", &self.flat_candle)
            .field("crosshair_color", &self.crosshair_color)
            .field("crosshair_width", &self.crosshair_width)
            .field("crosshair_pattern", &self.crosshair_pattern)
            .field(
                "crosshair_label_background",
                &self.crosshair_label_background,
            )
            .field("crosshair_label_text", &self.crosshair_label_text)
            .field(
                "crosshair_label_corner_radius",
                &self.crosshair_label_corner_radius,
            )
            .field("show_crosshair_horizontal", &self.show_crosshair_horizontal)
            .field("show_crosshair_vertical", &self.show_crosshair_vertical)
            .field("show_last_price_line", &self.show_last_price_line)
            .field("last_price_line_color", &self.last_price_line_color)
            .field("last_price_line_width", &self.last_price_line_width)
            .field("last_price_line_pattern", &self.last_price_line_pattern)
            .field("show_last_price_label", &self.show_last_price_label)
            .field("show_value_axis", &self.show_value_axis)
            .field("show_time_axis", &self.show_time_axis)
            .field("line_palette", &self.line_palette)
            .field("default_line", &self.default_line)
            .field("default_histogram", &self.default_histogram)
            .field("last_price_line_alpha", &self.last_price_line_alpha)
            .field("label_font_size", &self.label_font_size)
            .field("small_font_size", &self.small_font_size)
            .field("font_family", &self.font_family)
            .field("tabular_nums", &self.tabular_nums)
            .field(
                "time_formatter",
                &self.time_formatter.as_ref().map(|_| "<formatter>"),
            )
            .field("time_zone_offset_seconds", &self.time_zone_offset_seconds)
            .field(
                "time_zone_offset_resolver",
                &self
                    .time_zone_offset_resolver
                    .as_ref()
                    .map(|_| "<resolver>"),
            )
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<formatter>"),
            )
            .field("tick_mark_density", &self.tick_mark_density)
            .field("entire_text_only", &self.entire_text_only)
            .field("value_min_move", &self.value_min_move)
            .finish()
    }
}

impl PartialEq for ChartStyle {
    fn eq(&self, other: &Self) -> bool {
        self.background == other.background
            && self.panel_background == other.panel_background
            && self.grid_line == other.grid_line
            && self.border == other.border
            && self.text == other.text
            && self.muted_text == other.muted_text
            && self.up_candle == other.up_candle
            && self.down_candle == other.down_candle
            && self.hollow_up_candles == other.hollow_up_candles
            && self.up_wick == other.up_wick
            && self.down_wick == other.down_wick
            && self.up_border == other.up_border
            && self.down_border == other.down_border
            && self.candle_width_ratio == other.candle_width_ratio
            && self.show_horizontal_grid == other.show_horizontal_grid
            && self.show_vertical_grid == other.show_vertical_grid
            && self.grid_line_pattern == other.grid_line_pattern
            && self.pane_separator_color == other.pane_separator_color
            && self.pane_separator_thickness == other.pane_separator_thickness
            && self.flat_candle == other.flat_candle
            && self.crosshair_color == other.crosshair_color
            && self.crosshair_width == other.crosshair_width
            && self.crosshair_pattern == other.crosshair_pattern
            && self.crosshair_label_background == other.crosshair_label_background
            && self.crosshair_label_text == other.crosshair_label_text
            && self.crosshair_label_corner_radius == other.crosshair_label_corner_radius
            && self.show_crosshair_horizontal == other.show_crosshair_horizontal
            && self.show_crosshair_vertical == other.show_crosshair_vertical
            && self.show_last_price_line == other.show_last_price_line
            && self.last_price_line_color == other.last_price_line_color
            && self.last_price_line_width == other.last_price_line_width
            && self.last_price_line_pattern == other.last_price_line_pattern
            && self.show_last_price_label == other.show_last_price_label
            && self.show_value_axis == other.show_value_axis
            && self.show_time_axis == other.show_time_axis
            && self.line_palette == other.line_palette
            && self.default_line == other.default_line
            && self.default_histogram == other.default_histogram
            && self.last_price_line_alpha == other.last_price_line_alpha
            && self.label_font_size == other.label_font_size
            && self.small_font_size == other.small_font_size
            && self.font_family == other.font_family
            && self.tabular_nums == other.tabular_nums
            && formatter_eq(&self.time_formatter, &other.time_formatter)
            && self.time_zone_offset_seconds == other.time_zone_offset_seconds
            && formatter_eq(
                &self.time_zone_offset_resolver,
                &other.time_zone_offset_resolver,
            )
            && formatter_eq(&self.value_formatter, &other.value_formatter)
            && self.tick_mark_density == other.tick_mark_density
            && self.entire_text_only == other.entire_text_only
            && self.value_min_move == other.value_min_move
    }
}

impl Default for ChartStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl ChartStyle {
    /// Built-in dark theme.
    #[must_use]
    pub fn dark() -> Self {
        let line_palette = vec![
            Color::from_rgb_hex(0x58a6ff),
            Color::from_rgb_hex(0xbc8cff),
            Color::from_rgb_hex(0xe3b341),
            Color::from_rgb_hex(0xffa657),
            Color::from_rgb_hex(0xf778ba),
        ];
        let default_line = LineStyle {
            color: line_palette[0],
            width: 1.5,
            ..LineStyle::default()
        };
        Self {
            background: Color::from_rgb_hex(0x0d1117),
            panel_background: Color::from_rgb_hex(0x101722),
            grid_line: Color::from_rgb_hex(0x1c2636),
            border: Color::from_rgb_hex(0x263244),
            text: Color::from_rgb_hex(0xe6edf3),
            muted_text: Color::from_rgb_hex(0x8b98ab),
            up_candle: Color::from_rgb_hex(0x26a69a),
            down_candle: Color::from_rgb_hex(0xef5350),
            hollow_up_candles: false,
            up_wick: None,
            down_wick: None,
            up_border: None,
            down_border: None,
            candle_width_ratio: DEFAULT_CANDLE_WIDTH_RATIO,
            show_horizontal_grid: true,
            show_vertical_grid: true,
            grid_line_pattern: LinePattern::Solid,
            pane_separator_color: None,
            pane_separator_thickness: 3.0,
            flat_candle: None,
            crosshair_color: None,
            crosshair_width: 1.0,
            crosshair_pattern: LinePattern::Solid,
            crosshair_label_background: None,
            crosshair_label_text: None,
            crosshair_label_corner_radius: 0.0,
            show_crosshair_horizontal: true,
            show_crosshair_vertical: true,
            show_last_price_line: true,
            last_price_line_color: None,
            last_price_line_width: 1.0,
            last_price_line_pattern: LinePattern::Solid,
            show_last_price_label: true,
            show_value_axis: true,
            show_time_axis: true,
            line_palette,
            default_line,
            default_histogram: HistogramStyle {
                positive_color: Color::from_rgb_hex(0x26a69a),
                negative_color: Color::from_rgb_hex(0xef5350),
                neutral_color: Color::from_rgb_hex(0x8b98ab),
                baseline: 0.0,
                width_ratio: 0.64,
                color_mode: super::HistogramColorMode::ByBaseline,
            },
            last_price_line_alpha: 179,
            label_font_size: 12.0,
            small_font_size: 11.5,
            font_family: ".SystemUIFont".to_owned(),
            tabular_nums: true,
            time_formatter: None,
            time_zone_offset_seconds: 0,
            time_zone_offset_resolver: None,
            value_formatter: None,
            tick_mark_density: 3.0,
            entire_text_only: true,
            value_min_move: 0.01,
        }
    }

    /// Built-in light theme.
    #[must_use]
    pub fn light() -> Self {
        let line_palette = vec![
            Color::from_rgb_hex(0x0969da),
            Color::from_rgb_hex(0x8250df),
            Color::from_rgb_hex(0xbf8700),
            Color::from_rgb_hex(0xbc4c00),
            Color::from_rgb_hex(0xbf3989),
        ];
        let default_line = LineStyle {
            color: line_palette[0],
            width: 1.5,
            ..LineStyle::default()
        };
        Self {
            background: Color::from_rgb_hex(0xffffff),
            panel_background: Color::from_rgb_hex(0xf6f8fa),
            grid_line: Color::from_rgb_hex(0xeaeef2),
            border: Color::from_rgb_hex(0xd0d7de),
            text: Color::from_rgb_hex(0x1f2328),
            muted_text: Color::from_rgb_hex(0x656d76),
            up_candle: Color::from_rgb_hex(0x089981),
            down_candle: Color::from_rgb_hex(0xf23645),
            hollow_up_candles: false,
            up_wick: None,
            down_wick: None,
            up_border: None,
            down_border: None,
            candle_width_ratio: DEFAULT_CANDLE_WIDTH_RATIO,
            show_horizontal_grid: true,
            show_vertical_grid: true,
            grid_line_pattern: LinePattern::Solid,
            pane_separator_color: None,
            pane_separator_thickness: 3.0,
            flat_candle: None,
            crosshair_color: None,
            crosshair_width: 1.0,
            crosshair_pattern: LinePattern::Solid,
            crosshair_label_background: None,
            crosshair_label_text: None,
            crosshair_label_corner_radius: 0.0,
            show_crosshair_horizontal: true,
            show_crosshair_vertical: true,
            show_last_price_line: true,
            last_price_line_color: None,
            last_price_line_width: 1.0,
            last_price_line_pattern: LinePattern::Solid,
            show_last_price_label: true,
            show_value_axis: true,
            show_time_axis: true,
            line_palette,
            default_line,
            default_histogram: HistogramStyle {
                positive_color: Color::from_rgb_hex(0x089981),
                negative_color: Color::from_rgb_hex(0xf23645),
                neutral_color: Color::from_rgb_hex(0x656d76),
                baseline: 0.0,
                width_ratio: 0.64,
                color_mode: super::HistogramColorMode::ByBaseline,
            },
            last_price_line_alpha: 179,
            label_font_size: 12.0,
            small_font_size: 11.5,
            font_family: ".SystemUIFont".to_owned(),
            tabular_nums: true,
            time_formatter: None,
            time_zone_offset_seconds: 0,
            time_zone_offset_resolver: None,
            value_formatter: None,
            tick_mark_density: 3.0,
            entire_text_only: true,
            value_min_move: 0.01,
        }
    }

    /// Resolves the effective timezone offset in seconds for Unix millisecond
    /// `timestamp`, invoking [`ChartStyle::time_zone_offset_resolver`] when
    /// configured and falling back to [`ChartStyle::time_zone_offset_seconds`].
    #[must_use]
    pub fn resolve_time_zone_offset_seconds(&self, timestamp: i64) -> i64 {
        match &self.time_zone_offset_resolver {
            Some(resolver) => resolver(timestamp),
            None => self.time_zone_offset_seconds,
        }
    }

    /// Validates numeric sizes and line style fields.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] for non-finite/non-positive size or line values.
    pub fn validate(&self) -> Result<(), StyleError> {
        self.default_line.validate()?;
        self.default_histogram.validate()?;
        if !self.candle_width_ratio.is_finite()
            || self.candle_width_ratio <= 0.0
            || self.candle_width_ratio > 1.0
        {
            return Err(StyleError::InvalidWidthRatio {
                value: self.candle_width_ratio,
            });
        }
        if let LinePattern::Dashed { dash, gap } = self.grid_line_pattern {
            check_positive("grid_line_dash", dash)?;
            check_positive("grid_line_gap", gap)?;
        }
        check_positive("pane_separator_thickness", self.pane_separator_thickness)?;
        check_positive("crosshair_width", self.crosshair_width)?;
        if let LinePattern::Dashed { dash, gap } = self.crosshair_pattern {
            check_positive("crosshair_dash", dash)?;
            check_positive("crosshair_gap", gap)?;
        }
        check_non_negative(
            "crosshair_label_corner_radius",
            self.crosshair_label_corner_radius,
        )?;
        check_positive("last_price_line_width", self.last_price_line_width)?;
        if let LinePattern::Dashed { dash, gap } = self.last_price_line_pattern {
            check_positive("last_price_line_dash", dash)?;
            check_positive("last_price_line_gap", gap)?;
        }
        if self.font_family.trim().is_empty() {
            return Err(StyleError::EmptyFontFamily);
        }
        check_positive("label_font_size", self.label_font_size)?;
        check_positive("small_font_size", self.small_font_size)?;
        check_positive("tick_mark_density", self.tick_mark_density)?;
        if !self.value_min_move.is_finite() || self.value_min_move <= 0.0 {
            return Err(StyleError::InvalidPositiveNumber {
                field: "value_min_move",
                value: self.value_min_move,
            });
        }
        Ok(())
    }

    /// Returns a copy with `overrides` applied on top of this style.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] if the merged style is invalid.
    pub fn try_with_overrides(&self, overrides: &ChartStyleOverrides) -> Result<Self, StyleError> {
        overrides.try_apply(self)
    }

    /// Returns the resolved [`LineStyle`] for line index `index`.
    ///
    /// The base is [`ChartStyle::default_line`]; if `line_palette` is non-empty
    /// its color is replaced by `line_palette[index % len]`.
    #[must_use]
    pub fn line_style(&self, index: usize) -> LineStyle {
        let mut style = self.default_line;
        if !self.line_palette.is_empty() {
            style.color = self.line_palette[index % self.line_palette.len()];
        }
        style
    }

    /// Resolves line index `index` and applies per-line `overrides`.
    ///
    /// Use this to configure a specific indicator/line without changing the
    /// chart-level defaults.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when the merged line style is invalid.
    pub fn try_line_style_with_overrides(
        &self,
        index: usize,
        overrides: &LineStyleOverrides,
    ) -> Result<LineStyle, StyleError> {
        overrides.try_apply(&self.line_style(index))
    }

    /// Resolves the default histogram style with optional per-plot overrides.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when the merged histogram style is invalid.
    pub fn try_histogram_style_with_overrides(
        &self,
        overrides: &HistogramStyleOverrides,
    ) -> Result<HistogramStyle, StyleError> {
        overrides.try_apply(&self.default_histogram)
    }

    /// Derives an [`AreaStyle`] from this chart theme.
    ///
    /// The upper curve uses [`ChartStyle::line_style`]`(0)` (falling back to
    /// [`ChartStyle::default_line`] when `line_palette` is empty). The shaded
    /// fill fades from alpha `72` at the line down to alpha `8` at the pane
    /// bottom.
    #[must_use]
    pub fn area_style(&self) -> AreaStyle {
        let line = self.line_style(0);
        AreaStyle {
            line,
            top_color: line.color.with_alpha(72),
            bottom_color: line.color.with_alpha(8),
        }
    }

    /// Derives a [`BaselineStyle`] anchored at `base_value` using
    /// [`ChartStyle::up_candle`] and [`ChartStyle::down_candle`].
    ///
    /// # Errors
    ///
    /// Returns [`StyleError::InvalidFiniteValue`] when `base_value` is NaN or
    /// infinite.
    pub fn try_baseline_style(&self, base_value: f64) -> Result<BaselineStyle, StyleError> {
        if !base_value.is_finite() {
            return Err(StyleError::InvalidFiniteValue {
                field: "baseline_base_value",
                value: base_value,
            });
        }
        let up = self.up_candle;
        let down = self.down_candle;
        let style = BaselineStyle {
            base_value,
            line_width: self.default_line.width,
            pattern: self.default_line.pattern,
            top_line_color: up,
            top_fill_color1: up.with_alpha(72),
            top_fill_color2: up.with_alpha(8),
            bottom_line_color: down,
            bottom_fill_color1: down.with_alpha(8),
            bottom_fill_color2: down.with_alpha(72),
        };
        style.validate()?;
        Ok(style)
    }

    /// Applies `palette` to `up_candle`, `down_candle`, and `default_histogram`
    /// and returns `self`.
    ///
    /// Explicit `up_wick`, `down_wick`, `up_border`, `down_border`, and
    /// `flat_candle` overrides are left untouched (when `None`, they keep
    /// their existing fallback behavior).
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.up_candle = palette.up;
        self.down_candle = palette.down;
        self.default_histogram = self.default_histogram.with_trend_palette(palette);
        self
    }

    /// Extracts the active [`TrendPalette`] from `up_candle`, `down_candle`,
    /// and `flat_candle` (falling back to `default_histogram.neutral_color`).
    #[must_use]
    pub fn trend_palette(&self) -> TrendPalette {
        TrendPalette::new(
            self.up_candle,
            self.down_candle,
            self.flat_candle
                .unwrap_or(self.default_histogram.neutral_color),
        )
    }

    /// Derives a theme-matched volume [`HistogramStyle`].
    ///
    /// Uses `baseline = 0.0` and [`HistogramColorMode::ByBarDirection`],
    /// inheriting `width_ratio` and `neutral_color` from
    /// [`ChartStyle::default_histogram`] and tinting positive/negative bars
    /// with [`ChartStyle::up_candle`] / [`ChartStyle::down_candle`] using the
    /// default histogram alphas.
    #[must_use]
    pub fn volume_histogram_style(&self) -> HistogramStyle {
        let base = self.default_histogram;
        HistogramStyle {
            positive_color: self.up_candle.with_alpha(base.positive_color.a()),
            negative_color: self.down_candle.with_alpha(base.negative_color.a()),
            neutral_color: base.neutral_color,
            color_mode: HistogramColorMode::ByBarDirection,
            width_ratio: base.width_ratio,
            baseline: 0.0,
        }
    }
}

/// Partial style overrides applied over a base [`ChartStyle`].
///
/// `None` means "keep the base value"; `Some(value)` replaces that field.
/// Overrides are validated after merging via [`ChartStyleOverrides::try_apply`].
/// Formatter callbacks use `Arc<dyn Fn + Send + Sync>`, so
/// `ChartStyleOverrides` is `Clone + Send + Sync`.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
/// use gpui_klinechart::prelude::*;
///
/// let overrides = ChartStyleOverrides::default()
///     .with_hollow_up_candles(true)
///     .with_show_grid(false)
///     .with_time_zone_offset_seconds(8 * 3_600)
///     .with_value_formatter(Some(Arc::new(|value| format!("{value:.2}"))));
///
/// let style = overrides.try_apply(&ChartStyle::dark()).expect("valid style");
/// assert!(style.hollow_up_candles);
/// assert!(!style.show_horizontal_grid);
/// assert_eq!(style.time_zone_offset_seconds, 28_800);
/// ```
#[derive(Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ChartStyleOverrides {
    /// Optional replacement whole-view background.
    pub background: Option<Color>,
    /// Optional replacement plot/axis panel background.
    pub panel_background: Option<Color>,
    /// Optional replacement grid line color.
    pub grid_line: Option<Color>,
    /// Optional replacement border color.
    pub border: Option<Color>,
    /// Optional replacement primary text color.
    pub text: Option<Color>,
    /// Optional replacement secondary text color.
    pub muted_text: Option<Color>,
    /// Optional replacement bullish candle color.
    pub up_candle: Option<Color>,
    /// Optional replacement bearish candle color.
    pub down_candle: Option<Color>,
    /// Optional replacement for hollow bullish candle rendering.
    pub hollow_up_candles: Option<bool>,
    /// Optional override for bullish wick color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub up_wick: Option<Option<Color>>,
    /// Optional override for bearish wick color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub down_wick: Option<Option<Color>>,
    /// Optional override for bullish border color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub up_border: Option<Option<Color>>,
    /// Optional override for bearish border color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub down_border: Option<Option<Color>>,
    /// Optional replacement candlestick body width ratio in `(0.0, 1.0]`.
    pub candle_width_ratio: Option<f32>,
    /// Optional replacement for horizontal grid visibility.
    pub show_horizontal_grid: Option<bool>,
    /// Optional replacement for vertical grid visibility.
    pub show_vertical_grid: Option<bool>,
    /// Optional replacement grid stroke pattern.
    pub grid_line_pattern: Option<LinePattern>,
    /// Optional override for inter-pane separator color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub pane_separator_color: Option<Option<Color>>,
    /// Optional replacement inter-pane separator thickness.
    pub pane_separator_thickness: Option<f32>,
    /// Optional override for flat candle (`close == open`) color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub flat_candle: Option<Option<Color>>,
    /// Optional override for crosshair line color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub crosshair_color: Option<Option<Color>>,
    /// Optional replacement crosshair stroke width in logical pixels.
    pub crosshair_width: Option<f32>,
    /// Optional replacement crosshair stroke pattern.
    pub crosshair_pattern: Option<LinePattern>,
    /// Optional override for crosshair badge background; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub crosshair_label_background: Option<Option<Color>>,
    /// Optional override for crosshair badge text color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub crosshair_label_text: Option<Option<Color>>,
    /// Optional replacement corner radius for crosshair axis badges.
    pub crosshair_label_corner_radius: Option<f32>,
    /// Optional replacement for horizontal crosshair line visibility.
    pub show_crosshair_horizontal: Option<bool>,
    /// Optional replacement for vertical crosshair line visibility.
    pub show_crosshair_vertical: Option<bool>,
    /// Optional replacement for latest-price line visibility.
    pub show_last_price_line: Option<bool>,
    /// Optional override for latest-price line color; `Some(None)` clears it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub last_price_line_color: Option<Option<Color>>,
    /// Optional replacement latest-price line width in logical pixels.
    pub last_price_line_width: Option<f32>,
    /// Optional replacement latest-price line stroke pattern.
    pub last_price_line_pattern: Option<LinePattern>,
    /// Optional replacement for latest-price axis label visibility.
    pub show_last_price_label: Option<bool>,
    /// Optional replacement for right value-axis visibility.
    pub show_value_axis: Option<bool>,
    /// Optional replacement for bottom time-axis visibility.
    pub show_time_axis: Option<bool>,
    /// Optional replacement indicator line palette.
    pub line_palette: Option<Vec<Color>>,
    /// Optional partial overrides for the default line style.
    pub default_line: Option<LineStyleOverrides>,
    /// Optional partial overrides for the default histogram style.
    pub default_histogram: Option<HistogramStyleOverrides>,
    /// Optional replacement alpha for the latest-price horizontal line.
    pub last_price_line_alpha: Option<u8>,
    /// Optional replacement axis/label font size.
    pub label_font_size: Option<f32>,
    /// Optional replacement small/time-label font size.
    pub small_font_size: Option<f32>,
    /// Optional replacement font family name.
    pub font_family: Option<String>,
    /// Optional replacement for OpenType tabular lining numerals (`tnum=1`).
    pub tabular_nums: Option<bool>,
    /// Optional override for the time formatter; `Some(None)` clears it.
    /// Skipped during `serde` serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub time_formatter: Option<Option<TimeFormatter>>,
    /// Optional replacement fixed time-zone offset in seconds.
    pub time_zone_offset_seconds: Option<i64>,
    /// Optional override for the per-timestamp timezone offset resolver;
    /// `Some(None)` clears it back to [`ChartStyle::time_zone_offset_seconds`].
    /// Skipped during `serde` serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub time_zone_offset_resolver: Option<Option<TimeZoneOffsetResolver>>,
    /// Optional override for the value formatter; `Some(None)` clears it.
    /// Skipped during `serde` serialization/deserialization.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<Option<ValueFormatter>>,
    /// Optional replacement value-axis tick density multiplier.
    pub tick_mark_density: Option<f32>,
    /// Optional replacement for clipping edge-truncated value ticks.
    pub entire_text_only: Option<bool>,
    /// Optional replacement minimum value increment for axis ticks.
    pub value_min_move: Option<f64>,
}

impl fmt::Debug for ChartStyleOverrides {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChartStyleOverrides")
            .field("background", &self.background)
            .field("panel_background", &self.panel_background)
            .field("grid_line", &self.grid_line)
            .field("border", &self.border)
            .field("text", &self.text)
            .field("muted_text", &self.muted_text)
            .field("up_candle", &self.up_candle)
            .field("down_candle", &self.down_candle)
            .field("hollow_up_candles", &self.hollow_up_candles)
            .field("up_wick", &self.up_wick)
            .field("down_wick", &self.down_wick)
            .field("up_border", &self.up_border)
            .field("down_border", &self.down_border)
            .field("candle_width_ratio", &self.candle_width_ratio)
            .field("show_horizontal_grid", &self.show_horizontal_grid)
            .field("show_vertical_grid", &self.show_vertical_grid)
            .field("grid_line_pattern", &self.grid_line_pattern)
            .field("pane_separator_color", &self.pane_separator_color)
            .field("pane_separator_thickness", &self.pane_separator_thickness)
            .field("flat_candle", &self.flat_candle)
            .field("crosshair_color", &self.crosshair_color)
            .field("crosshair_width", &self.crosshair_width)
            .field("crosshair_pattern", &self.crosshair_pattern)
            .field(
                "crosshair_label_background",
                &self.crosshair_label_background,
            )
            .field("crosshair_label_text", &self.crosshair_label_text)
            .field(
                "crosshair_label_corner_radius",
                &self.crosshair_label_corner_radius,
            )
            .field("show_crosshair_horizontal", &self.show_crosshair_horizontal)
            .field("show_crosshair_vertical", &self.show_crosshair_vertical)
            .field("show_last_price_line", &self.show_last_price_line)
            .field("last_price_line_color", &self.last_price_line_color)
            .field("last_price_line_width", &self.last_price_line_width)
            .field("last_price_line_pattern", &self.last_price_line_pattern)
            .field("show_last_price_label", &self.show_last_price_label)
            .field("show_value_axis", &self.show_value_axis)
            .field("show_time_axis", &self.show_time_axis)
            .field("line_palette", &self.line_palette)
            .field("default_line", &self.default_line)
            .field("default_histogram", &self.default_histogram)
            .field("last_price_line_alpha", &self.last_price_line_alpha)
            .field("label_font_size", &self.label_font_size)
            .field("small_font_size", &self.small_font_size)
            .field("font_family", &self.font_family)
            .field("tabular_nums", &self.tabular_nums)
            .field(
                "time_formatter",
                &self
                    .time_formatter
                    .as_ref()
                    .map(|inner| inner.as_ref().map(|_| "<formatter>")),
            )
            .field("time_zone_offset_seconds", &self.time_zone_offset_seconds)
            .field(
                "time_zone_offset_resolver",
                &self
                    .time_zone_offset_resolver
                    .as_ref()
                    .map(|inner| inner.as_ref().map(|_| "<resolver>")),
            )
            .field(
                "value_formatter",
                &self
                    .value_formatter
                    .as_ref()
                    .map(|inner| inner.as_ref().map(|_| "<formatter>")),
            )
            .field("tick_mark_density", &self.tick_mark_density)
            .field("entire_text_only", &self.entire_text_only)
            .field("value_min_move", &self.value_min_move)
            .finish()
    }
}

impl PartialEq for ChartStyleOverrides {
    fn eq(&self, other: &Self) -> bool {
        self.background == other.background
            && self.panel_background == other.panel_background
            && self.grid_line == other.grid_line
            && self.border == other.border
            && self.text == other.text
            && self.muted_text == other.muted_text
            && self.up_candle == other.up_candle
            && self.down_candle == other.down_candle
            && self.hollow_up_candles == other.hollow_up_candles
            && self.up_wick == other.up_wick
            && self.down_wick == other.down_wick
            && self.up_border == other.up_border
            && self.down_border == other.down_border
            && self.candle_width_ratio == other.candle_width_ratio
            && self.show_horizontal_grid == other.show_horizontal_grid
            && self.show_vertical_grid == other.show_vertical_grid
            && self.grid_line_pattern == other.grid_line_pattern
            && self.pane_separator_color == other.pane_separator_color
            && self.pane_separator_thickness == other.pane_separator_thickness
            && self.flat_candle == other.flat_candle
            && self.crosshair_color == other.crosshair_color
            && self.crosshair_width == other.crosshair_width
            && self.crosshair_pattern == other.crosshair_pattern
            && self.crosshair_label_background == other.crosshair_label_background
            && self.crosshair_label_text == other.crosshair_label_text
            && self.crosshair_label_corner_radius == other.crosshair_label_corner_radius
            && self.show_crosshair_horizontal == other.show_crosshair_horizontal
            && self.show_crosshair_vertical == other.show_crosshair_vertical
            && self.show_last_price_line == other.show_last_price_line
            && self.last_price_line_color == other.last_price_line_color
            && self.last_price_line_width == other.last_price_line_width
            && self.last_price_line_pattern == other.last_price_line_pattern
            && self.show_last_price_label == other.show_last_price_label
            && self.show_value_axis == other.show_value_axis
            && self.show_time_axis == other.show_time_axis
            && self.line_palette == other.line_palette
            && self.default_line == other.default_line
            && self.default_histogram == other.default_histogram
            && self.last_price_line_alpha == other.last_price_line_alpha
            && self.label_font_size == other.label_font_size
            && self.small_font_size == other.small_font_size
            && self.font_family == other.font_family
            && self.tabular_nums == other.tabular_nums
            && optional_formatter_eq(&self.time_formatter, &other.time_formatter)
            && self.time_zone_offset_seconds == other.time_zone_offset_seconds
            && optional_formatter_eq(
                &self.time_zone_offset_resolver,
                &other.time_zone_offset_resolver,
            )
            && optional_formatter_eq(&self.value_formatter, &other.value_formatter)
            && self.tick_mark_density == other.tick_mark_density
            && self.entire_text_only == other.entire_text_only
            && self.value_min_move == other.value_min_move
    }
}

impl ChartStyleOverrides {
    /// Sets [`Self::background`] and returns `self`.
    #[must_use]
    pub fn with_background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    /// Sets [`Self::panel_background`] and returns `self`.
    #[must_use]
    pub fn with_panel_background(mut self, color: Color) -> Self {
        self.panel_background = Some(color);
        self
    }

    /// Sets [`Self::grid_line`] and returns `self`.
    #[must_use]
    pub fn with_grid_line(mut self, color: Color) -> Self {
        self.grid_line = Some(color);
        self
    }

    /// Sets [`Self::border`] and returns `self`.
    #[must_use]
    pub fn with_border(mut self, color: Color) -> Self {
        self.border = Some(color);
        self
    }

    /// Sets [`Self::text`] and returns `self`.
    #[must_use]
    pub fn with_text(mut self, color: Color) -> Self {
        self.text = Some(color);
        self
    }

    /// Sets [`Self::muted_text`] and returns `self`.
    #[must_use]
    pub fn with_muted_text(mut self, color: Color) -> Self {
        self.muted_text = Some(color);
        self
    }

    /// Sets [`Self::up_candle`] and returns `self`.
    #[must_use]
    pub fn with_up_candle(mut self, color: Color) -> Self {
        self.up_candle = Some(color);
        self
    }

    /// Sets [`Self::down_candle`] and returns `self`.
    #[must_use]
    pub fn with_down_candle(mut self, color: Color) -> Self {
        self.down_candle = Some(color);
        self
    }

    /// Sets [`Self::candle_width_ratio`] and returns `self`.
    #[must_use]
    pub fn with_candle_width_ratio(mut self, ratio: f32) -> Self {
        self.candle_width_ratio = Some(ratio);
        self
    }

    /// Sets `up_candle` and `down_candle` and updates `default_histogram`
    /// colors in place without overwriting any existing histogram `baseline`,
    /// `width_ratio`, or `color_mode` overrides.
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.up_candle = Some(palette.up);
        self.down_candle = Some(palette.down);
        let hist = self
            .default_histogram
            .get_or_insert_with(HistogramStyleOverrides::default);
        *hist = hist.with_trend_palette(palette);
        self
    }

    /// Sets [`Self::hollow_up_candles`] and returns `self`.
    #[must_use]
    pub fn with_hollow_up_candles(mut self, hollow: bool) -> Self {
        self.hollow_up_candles = Some(hollow);
        self
    }

    /// Sets [`Self::up_wick`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_up_wick(mut self, color: Option<Color>) -> Self {
        self.up_wick = Some(color);
        self
    }

    /// Sets [`Self::down_wick`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_down_wick(mut self, color: Option<Color>) -> Self {
        self.down_wick = Some(color);
        self
    }

    /// Sets [`Self::up_border`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_up_border(mut self, color: Option<Color>) -> Self {
        self.up_border = Some(color);
        self
    }

    /// Sets [`Self::down_border`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_down_border(mut self, color: Option<Color>) -> Self {
        self.down_border = Some(color);
        self
    }

    /// Sets [`Self::show_horizontal_grid`] and returns `self`.
    #[must_use]
    pub fn with_show_horizontal_grid(mut self, show: bool) -> Self {
        self.show_horizontal_grid = Some(show);
        self
    }

    /// Sets [`Self::show_vertical_grid`] and returns `self`.
    #[must_use]
    pub fn with_show_vertical_grid(mut self, show: bool) -> Self {
        self.show_vertical_grid = Some(show);
        self
    }

    /// Sets both [`Self::show_horizontal_grid`] and
    /// [`Self::show_vertical_grid`] and returns `self`.
    #[must_use]
    pub fn with_show_grid(mut self, show: bool) -> Self {
        self.show_horizontal_grid = Some(show);
        self.show_vertical_grid = Some(show);
        self
    }

    /// Sets [`Self::show_value_axis`] and returns `self`.
    #[must_use]
    pub fn with_show_value_axis(mut self, show: bool) -> Self {
        self.show_value_axis = Some(show);
        self
    }

    /// Sets [`Self::show_time_axis`] and returns `self`.
    #[must_use]
    pub fn with_show_time_axis(mut self, show: bool) -> Self {
        self.show_time_axis = Some(show);
        self
    }

    /// Sets [`Self::crosshair_pattern`] and returns `self`.
    #[must_use]
    pub fn with_crosshair_pattern(mut self, pattern: LinePattern) -> Self {
        self.crosshair_pattern = Some(pattern);
        self
    }

    /// Sets [`Self::grid_line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_grid_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.grid_line_pattern = Some(pattern);
        self
    }

    /// Sets [`Self::pane_separator_color`] (`Some(c)` sets it; `None` clears it)
    /// and returns `self`.
    #[must_use]
    pub fn with_pane_separator_color(mut self, color: Option<Color>) -> Self {
        self.pane_separator_color = Some(color);
        self
    }

    /// Sets [`Self::pane_separator_thickness`] and returns `self`.
    #[must_use]
    pub fn with_pane_separator_thickness(mut self, thickness: f32) -> Self {
        self.pane_separator_thickness = Some(thickness);
        self
    }

    /// Sets [`Self::flat_candle`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_flat_candle(mut self, color: Option<Color>) -> Self {
        self.flat_candle = Some(color);
        self
    }

    /// Sets [`Self::crosshair_color`] (`Some(c)` sets it; `None` clears it) and
    /// returns `self`.
    #[must_use]
    pub fn with_crosshair_color(mut self, color: Option<Color>) -> Self {
        self.crosshair_color = Some(color);
        self
    }

    /// Sets [`Self::crosshair_width`] and returns `self`.
    #[must_use]
    pub fn with_crosshair_width(mut self, width: f32) -> Self {
        self.crosshair_width = Some(width);
        self
    }

    /// Sets [`Self::crosshair_label_background`] (`Some(c)` sets it; `None`
    /// clears it) and returns `self`.
    #[must_use]
    pub fn with_crosshair_label_background(mut self, color: Option<Color>) -> Self {
        self.crosshair_label_background = Some(color);
        self
    }

    /// Sets [`Self::crosshair_label_text`] (`Some(c)` sets it; `None` clears
    /// it) and returns `self`.
    #[must_use]
    pub fn with_crosshair_label_text(mut self, color: Option<Color>) -> Self {
        self.crosshair_label_text = Some(color);
        self
    }

    /// Sets [`Self::crosshair_label_corner_radius`] and returns `self`.
    #[must_use]
    pub fn with_crosshair_label_corner_radius(mut self, radius: f32) -> Self {
        self.crosshair_label_corner_radius = Some(radius);
        self
    }

    /// Sets [`Self::show_crosshair_horizontal`] and returns `self`.
    #[must_use]
    pub fn with_show_crosshair_horizontal(mut self, show: bool) -> Self {
        self.show_crosshair_horizontal = Some(show);
        self
    }

    /// Sets [`Self::show_crosshair_vertical`] and returns `self`.
    #[must_use]
    pub fn with_show_crosshair_vertical(mut self, show: bool) -> Self {
        self.show_crosshair_vertical = Some(show);
        self
    }

    /// Sets [`Self::show_last_price_line`] and returns `self`.
    #[must_use]
    pub fn with_show_last_price_line(mut self, show: bool) -> Self {
        self.show_last_price_line = Some(show);
        self
    }

    /// Sets [`Self::last_price_line_color`] (`Some(c)` sets it; `None` clears
    /// it) and returns `self`.
    #[must_use]
    pub fn with_last_price_line_color(mut self, color: Option<Color>) -> Self {
        self.last_price_line_color = Some(color);
        self
    }

    /// Sets [`Self::last_price_line_width`] and returns `self`.
    #[must_use]
    pub fn with_last_price_line_width(mut self, width: f32) -> Self {
        self.last_price_line_width = Some(width);
        self
    }

    /// Sets [`Self::last_price_line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_last_price_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.last_price_line_pattern = Some(pattern);
        self
    }

    /// Sets [`Self::show_last_price_label`] and returns `self`.
    #[must_use]
    pub fn with_show_last_price_label(mut self, show: bool) -> Self {
        self.show_last_price_label = Some(show);
        self
    }

    /// Sets [`Self::line_palette`] and returns `self`.
    #[must_use]
    pub fn with_line_palette(mut self, palette: Vec<Color>) -> Self {
        self.line_palette = Some(palette);
        self
    }

    /// Sets [`Self::default_line`] and returns `self`.
    #[must_use]
    pub fn with_default_line(mut self, overrides: LineStyleOverrides) -> Self {
        self.default_line = Some(overrides);
        self
    }

    /// Sets [`Self::default_histogram`] and returns `self`.
    #[must_use]
    pub fn with_default_histogram(mut self, overrides: HistogramStyleOverrides) -> Self {
        self.default_histogram = Some(overrides);
        self
    }

    /// Sets [`Self::last_price_line_alpha`] and returns `self`.
    #[must_use]
    pub fn with_last_price_line_alpha(mut self, alpha: u8) -> Self {
        self.last_price_line_alpha = Some(alpha);
        self
    }

    /// Sets [`Self::time_zone_offset_seconds`] and returns `self`.
    #[must_use]
    pub fn with_time_zone_offset_seconds(mut self, offset_seconds: i64) -> Self {
        self.time_zone_offset_seconds = Some(offset_seconds);
        self
    }

    /// Sets [`Self::time_zone_offset_resolver`] (`Some(r)` installs a resolver;
    /// `None` clears it back to [`ChartStyle::time_zone_offset_seconds`]) and
    /// returns `self`.
    #[must_use]
    pub fn with_time_zone_offset_resolver(
        mut self,
        resolver: Option<TimeZoneOffsetResolver>,
    ) -> Self {
        self.time_zone_offset_resolver = Some(resolver);
        self
    }

    /// Sets [`Self::time_formatter`] (`Some(f)` installs a formatter; `None`
    /// clears it back to default formatting) and returns `self`.
    #[must_use]
    pub fn with_time_formatter(mut self, formatter: Option<TimeFormatter>) -> Self {
        self.time_formatter = Some(formatter);
        self
    }

    /// Sets [`Self::value_formatter`] (`Some(f)` installs a formatter; `None`
    /// clears it back to default formatting) and returns `self`.
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = Some(formatter);
        self
    }

    /// Sets [`Self::font_family`] and returns `self`.
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = Some(font_family.into());
        self
    }

    /// Sets [`Self::tabular_nums`] and returns `self`.
    #[must_use]
    pub fn with_tabular_nums(mut self, enabled: bool) -> Self {
        self.tabular_nums = Some(enabled);
        self
    }

    /// Sets [`Self::label_font_size`] and returns `self`.
    #[must_use]
    pub fn with_label_font_size(mut self, size: f32) -> Self {
        self.label_font_size = Some(size);
        self
    }

    /// Sets [`Self::small_font_size`] and returns `self`.
    #[must_use]
    pub fn with_small_font_size(mut self, size: f32) -> Self {
        self.small_font_size = Some(size);
        self
    }

    /// Sets [`Self::tick_mark_density`] and returns `self`.
    #[must_use]
    pub fn with_tick_mark_density(mut self, density: f32) -> Self {
        self.tick_mark_density = Some(density);
        self
    }

    /// Sets [`Self::entire_text_only`] and returns `self`.
    #[must_use]
    pub fn with_entire_text_only(mut self, enabled: bool) -> Self {
        self.entire_text_only = Some(enabled);
        self
    }

    /// Sets [`Self::value_min_move`] and returns `self`.
    #[must_use]
    pub fn with_value_min_move(mut self, min_move: f64) -> Self {
        self.value_min_move = Some(min_move);
        self
    }

    /// Applies these overrides to `base` and validates the merged style.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] if the merged style has invalid sizes or line
    /// style values. The base style is never mutated.
    pub fn try_apply(&self, base: &ChartStyle) -> Result<ChartStyle, StyleError> {
        let mut style = base.clone();
        if let Some(value) = self.background {
            style.background = value;
        }
        if let Some(value) = self.panel_background {
            style.panel_background = value;
        }
        if let Some(value) = self.grid_line {
            style.grid_line = value;
        }
        if let Some(value) = self.border {
            style.border = value;
        }
        if let Some(value) = self.text {
            style.text = value;
        }
        if let Some(value) = self.muted_text {
            style.muted_text = value;
        }
        if let Some(value) = self.up_candle {
            style.up_candle = value;
        }
        if let Some(value) = self.down_candle {
            style.down_candle = value;
        }
        if let Some(value) = self.hollow_up_candles {
            style.hollow_up_candles = value;
        }
        if let Some(value) = self.up_wick {
            style.up_wick = value;
        }
        if let Some(value) = self.down_wick {
            style.down_wick = value;
        }
        if let Some(value) = self.up_border {
            style.up_border = value;
        }
        if let Some(value) = self.down_border {
            style.down_border = value;
        }
        if let Some(value) = self.candle_width_ratio {
            style.candle_width_ratio = value;
        }
        if let Some(value) = self.show_horizontal_grid {
            style.show_horizontal_grid = value;
        }
        if let Some(value) = self.show_vertical_grid {
            style.show_vertical_grid = value;
        }
        if let Some(value) = self.grid_line_pattern {
            style.grid_line_pattern = value;
        }
        if let Some(value) = self.pane_separator_color {
            style.pane_separator_color = value;
        }
        if let Some(value) = self.pane_separator_thickness {
            style.pane_separator_thickness = value;
        }
        if let Some(value) = self.flat_candle {
            style.flat_candle = value;
        }
        if let Some(value) = self.crosshair_color {
            style.crosshair_color = value;
        }
        if let Some(value) = self.crosshair_width {
            style.crosshair_width = value;
        }
        if let Some(value) = self.crosshair_pattern {
            style.crosshair_pattern = value;
        }
        if let Some(value) = self.crosshair_label_background {
            style.crosshair_label_background = value;
        }
        if let Some(value) = self.crosshair_label_text {
            style.crosshair_label_text = value;
        }
        if let Some(value) = self.crosshair_label_corner_radius {
            style.crosshair_label_corner_radius = value;
        }
        if let Some(value) = self.show_crosshair_horizontal {
            style.show_crosshair_horizontal = value;
        }
        if let Some(value) = self.show_crosshair_vertical {
            style.show_crosshair_vertical = value;
        }
        if let Some(value) = self.show_last_price_line {
            style.show_last_price_line = value;
        }
        if let Some(value) = self.last_price_line_color {
            style.last_price_line_color = value;
        }
        if let Some(value) = self.last_price_line_width {
            style.last_price_line_width = value;
        }
        if let Some(value) = self.last_price_line_pattern {
            style.last_price_line_pattern = value;
        }
        if let Some(value) = self.show_last_price_label {
            style.show_last_price_label = value;
        }
        if let Some(value) = self.show_value_axis {
            style.show_value_axis = value;
        }
        if let Some(value) = self.show_time_axis {
            style.show_time_axis = value;
        }
        if let Some(value) = &self.line_palette {
            style.line_palette = value.clone();
        }
        if let Some(value) = &self.default_line {
            style.default_line = value.try_apply(&style.default_line)?;
        }
        if let Some(value) = &self.default_histogram {
            style.default_histogram = value.try_apply(&style.default_histogram)?;
        }
        if let Some(value) = self.last_price_line_alpha {
            style.last_price_line_alpha = value;
        }
        if let Some(value) = self.label_font_size {
            style.label_font_size = value;
        }
        if let Some(value) = self.small_font_size {
            style.small_font_size = value;
        }
        if let Some(value) = &self.font_family {
            style.font_family = value.clone();
        }
        if let Some(value) = self.tabular_nums {
            style.tabular_nums = value;
        }
        if let Some(value) = &self.time_formatter {
            style.time_formatter = value.clone();
        }
        if let Some(value) = self.time_zone_offset_seconds {
            style.time_zone_offset_seconds = value;
        }
        if let Some(value) = &self.time_zone_offset_resolver {
            style.time_zone_offset_resolver = value.clone();
        }
        if let Some(value) = &self.value_formatter {
            style.value_formatter = value.clone();
        }
        if let Some(value) = self.tick_mark_density {
            style.tick_mark_density = value;
        }
        if let Some(value) = self.entire_text_only {
            style.entire_text_only = value;
        }
        if let Some(value) = self.value_min_move {
            style.value_min_move = value;
        }
        style.validate()?;
        Ok(style)
    }
}
