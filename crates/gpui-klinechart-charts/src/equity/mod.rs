//! Equity/return curve and linked underwater drawdown chart.
//!
//! Provides two rendering tiers:
//! - Tier A ([`paint_equity_curve`]): stateless read-only canvas painter for
//!   custom hosts or snapshot tiles.
//! - Tier B ([`EquityCurveChart`]): interactive GPUI entity with clickable
//!   legend chips, synchronized hover crosshair + tooltip, drag-to-measure
//!   range selection, and precomputed drawdown caching.

mod paint;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, DispatchPhase, EventEmitter, HitboxBehavior, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Render, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px,
};
use gpui_klinechart::core::align_timestamps_to_base;
use gpui_klinechart::{
    ChartRenderCache, Color, LinePattern, LineStyle, TimeFormatter, TrendPalette, ValueFormatter,
};

use self::paint::{
    EquityCacheRef, EquityLayout, EquityRenderCache, LegendChipHit, ensure_equity_frame,
    find_benchmark_index, find_primary_index, find_visible_ref_index, nearest_point_index,
    paint_equity_curve_cached, paint_equity_from_cache,
};
use crate::ChartsError;
use crate::render_util::opt_arc_eq;

const DEFAULT_DRAWDOWN_RATIO: f32 = 0.28;
const DEFAULT_FILL_TOP_ALPHA: u8 = 72;
const DEFAULT_DRAWDOWN_FILL_ALPHA: u8 = 64;
const DEFAULT_MAX_DD_BAND_ALPHA: u8 = 34;
const DEFAULT_LABEL_FONT_SIZE: f32 = 11.0;
const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Single timestamped observation on an equity, return, or drawdown curve.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct EquityPoint {
    /// Unix timestamp in milliseconds.
    pub timestamp: i64,
    /// Numeric value (cumulative return fraction, raw NAV, or drawdown fraction).
    pub value: f64,
}

impl EquityPoint {
    /// Creates a new [`EquityPoint`].
    #[must_use]
    pub const fn new(timestamp: i64, value: f64) -> Self {
        Self { timestamp, value }
    }
}

/// Summary statistics for the worst peak-to-trough drawdown in a series.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DrawdownSummary {
    /// Maximum drawdown fraction (`<= 0.0`, e.g. `-0.142` for `-14.2%`).
    pub max_drawdown: f64,
    /// Index of the running peak preceding the worst trough.
    pub peak_index: usize,
    /// Index of the worst trough.
    pub trough_index: usize,
    /// First index after [`Self::trough_index`] where equity regained or
    /// exceeded the peak, if recovery occurred within the slice.
    pub recovery_index: Option<usize>,
}

/// Performance metrics computed across a selected range of points.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PeriodMetrics {
    /// Timestamp of the first valid equity point in the range.
    pub start_timestamp: i64,
    /// Timestamp of the last valid equity point in the range.
    pub end_timestamp: i64,
    /// Compounded period return (`end_equity / start_equity - 1.0`).
    pub period_return: f64,
    /// Matched benchmark period return when timestamps align at both endpoints.
    pub benchmark_return: Option<f64>,
    /// Active return (`period_return - benchmark_return`) when benchmark aligns.
    pub excess_return: Option<f64>,
    /// Worst drawdown fraction (`<= 0.0`) inside the selected range.
    pub max_drawdown: f64,
    /// Total number of points spanned by the clamped slice (inclusive).
    pub point_count: usize,
}

/// Semantic role of an [`EquitySeries`] within the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EquitySeriesRole {
    /// Primary strategy or portfolio equity/return curve.
    #[default]
    Primary,
    /// Comparison benchmark curve.
    Benchmark,
    /// Active/excess return curve relative to a benchmark.
    Excess,
}

/// Named series plotted on the upper pane of an equity curve chart.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct EquitySeries {
    /// Stable identifier used for visibility toggles.
    pub id: String,
    /// Human-readable display label shown in legend and tooltips.
    pub name: String,
    /// Ordered series observations (non-finite values create visual gaps).
    pub points: Vec<EquityPoint>,
    /// Stroke styling for this curve.
    pub line: LineStyle,
    /// Semantic role determining fill, drawdown, and metrics behavior.
    pub role: EquitySeriesRole,
    /// Whether the series is currently visible.
    pub visible: bool,
}

impl EquitySeries {
    /// Creates a visible primary strategy series.
    #[must_use]
    pub fn primary(
        id: impl Into<String>,
        name: impl Into<String>,
        points: Vec<EquityPoint>,
    ) -> Self {
        let mut line = LineStyle::default();
        line.color = TrendPalette::green_up_dark().up;
        line.width = 1.8;
        Self {
            id: id.into(),
            name: name.into(),
            points,
            line,
            role: EquitySeriesRole::Primary,
            visible: true,
        }
    }

    /// Creates a visible benchmark series.
    #[must_use]
    pub fn benchmark(
        id: impl Into<String>,
        name: impl Into<String>,
        points: Vec<EquityPoint>,
    ) -> Self {
        let mut line = LineStyle::default();
        line.color = Color::from_rgb_hex(0x58a6ff);
        line.width = 1.4;
        Self {
            id: id.into(),
            name: name.into(),
            points,
            line,
            role: EquitySeriesRole::Benchmark,
            visible: true,
        }
    }

    /// Creates a visible excess/alpha return series.
    #[must_use]
    pub fn excess(
        id: impl Into<String>,
        name: impl Into<String>,
        points: Vec<EquityPoint>,
    ) -> Self {
        let mut line = LineStyle::default();
        line.color = Color::from_rgb_hex(0xe3b341);
        line.width = 1.25;
        line.pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 3.0,
        };
        Self {
            id: id.into(),
            name: name.into(),
            points,
            line,
            role: EquitySeriesRole::Excess,
            visible: true,
        }
    }

    /// Overrides the series stroke style.
    #[must_use]
    pub fn with_line(mut self, line: LineStyle) -> Self {
        self.line = line;
        self
    }

    /// Overrides the initial visibility flag.
    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Area fill mode applied beneath the primary curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EquityFillMode {
    /// Splits gradient fill at the baseline (`up` above zero, `down` below zero).
    #[default]
    ZeroBaseline,
    /// Single vertical gradient beneath the primary curve down to the pane bottom.
    Area,
    /// Stroke only with no shaded fill.
    None,
}

/// Pointer hover state resolved against the primary timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct EquityHoverState {
    /// Snapped Unix timestamp in milliseconds.
    pub timestamp: i64,
    /// Snapped index into the reference series.
    pub index: usize,
    /// Pointer position relative to the chart bounds' top-left origin.
    pub cursor_local: (f32, f32),
}

impl EquityHoverState {
    /// Creates a new [`EquityHoverState`].
    #[must_use]
    pub const fn new(timestamp: i64, index: usize, cursor_local: (f32, f32)) -> Self {
        Self {
            timestamp,
            index,
            cursor_local,
        }
    }
}

/// Inclusive index range selected via drag-to-measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EquitySelection {
    /// Starting index in the primary series.
    pub start_index: usize,
    /// Ending index in the primary series.
    pub end_index: usize,
}

impl EquitySelection {
    /// Creates a new [`EquitySelection`].
    #[must_use]
    pub const fn new(start_index: usize, end_index: usize) -> Self {
        Self {
            start_index,
            end_index,
        }
    }

    /// Returns `true` when the selection spans two distinct indices.
    #[must_use]
    pub const fn is_non_empty(&self) -> bool {
        self.start_index != self.end_index
    }
}

/// Converts a raw NAV series into cumulative returns normalized to the first
/// finite positive value (`v / v0 - 1.0`).
///
/// Leading non-finite or non-positive points are skipped so the returned slice
/// starts at `0.0`. Subsequent non-finite points preserve their timestamp with
/// `f64::NAN`.
#[must_use]
pub fn cumulative_returns_from_nav(nav: &[EquityPoint]) -> Vec<EquityPoint> {
    let Some(base_idx) = nav
        .iter()
        .position(|p| p.value.is_finite() && p.value > 0.0)
    else {
        return Vec::new();
    };
    let v0 = nav[base_idx].value;
    let mut out = Vec::with_capacity(nav.len() - base_idx);
    for p in &nav[base_idx..] {
        let ret = if p.value.is_finite() {
            let r = p.value / v0 - 1.0;
            if r.is_finite() { r } else { f64::NAN }
        } else {
            f64::NAN
        };
        out.push(EquityPoint::new(p.timestamp, ret));
    }
    out
}

/// Computes the underwater drawdown curve (`<= 0.0`) and worst peak-to-trough
/// summary in a single `O(N)` pass.
///
/// When `input_is_return` is `true`, values are treated as cumulative return
/// fractions (`equity = 1.0 + value`); otherwise values are treated directly as
/// equity/NAV levels. Non-finite points emit `f64::NAN` without disturbing the
/// running peak.
#[must_use]
pub fn underwater_drawdown(
    points: &[EquityPoint],
    input_is_return: bool,
) -> (Vec<EquityPoint>, Option<DrawdownSummary>) {
    if points.is_empty() {
        return (Vec::new(), None);
    }
    let mut out = Vec::with_capacity(points.len());
    let mut has_peak = false;
    let mut peak = 0.0_f64;
    let mut peak_idx = 0usize;

    let mut max_dd = 0.0_f64;
    let mut max_peak_idx = 0usize;
    let mut max_trough_idx = 0usize;
    let mut max_peak_val = 0.0_f64;
    let mut max_recovery_idx: Option<usize> = None;

    for (i, p) in points.iter().enumerate() {
        if !p.value.is_finite() {
            out.push(EquityPoint::new(p.timestamp, f64::NAN));
            continue;
        }
        let eq = if input_is_return {
            1.0 + p.value
        } else {
            p.value
        };
        if !eq.is_finite() || eq <= 0.0 {
            out.push(EquityPoint::new(p.timestamp, f64::NAN));
            continue;
        }
        if !has_peak {
            has_peak = true;
            peak = eq;
            peak_idx = i;
            max_peak_idx = i;
            max_trough_idx = i;
            max_peak_val = eq;
            out.push(EquityPoint::new(p.timestamp, 0.0));
            continue;
        }

        if eq >= peak {
            if max_recovery_idx.is_none()
                && i > max_trough_idx
                && max_dd < 0.0
                && eq >= max_peak_val
            {
                max_recovery_idx = Some(i);
            }
            if eq > peak {
                peak = eq;
                peak_idx = i;
            }
            out.push(EquityPoint::new(p.timestamp, 0.0));
        } else {
            let raw_dd = (eq - peak) / peak;
            let dd = if raw_dd.is_finite() {
                raw_dd.min(0.0)
            } else {
                f64::NAN
            };
            if dd.is_finite() && dd < max_dd {
                max_dd = dd;
                max_peak_idx = peak_idx;
                max_trough_idx = i;
                max_peak_val = peak;
                max_recovery_idx = None;
            }
            out.push(EquityPoint::new(p.timestamp, dd));
        }
    }

    let summary = has_peak.then_some(DrawdownSummary {
        max_drawdown: max_dd,
        peak_index: max_peak_idx,
        trough_index: max_trough_idx,
        recovery_index: max_recovery_idx,
    });
    (out, summary)
}

fn is_strictly_increasing(points: &[EquityPoint]) -> bool {
    points.windows(2).all(|w| w[0].timestamp < w[1].timestamp)
}

fn normalize_sorted_unique(points: &[EquityPoint]) -> Vec<EquityPoint> {
    let mut copy = points.to_vec();
    copy.sort_by_key(|p| p.timestamp);
    let mut deduped: Vec<EquityPoint> = Vec::with_capacity(copy.len());
    for p in copy {
        if let Some(last) = deduped.last_mut()
            && last.timestamp == p.timestamp
        {
            *last = p;
        } else {
            deduped.push(p);
        }
    }
    deduped
}

/// Computes `strategy - benchmark` aligned by exact Unix millisecond timestamp
/// via [`gpui_klinechart::core::align_timestamps_to_base`].
///
/// Unmatched timestamps and non-finite inputs are skipped cleanly. Unsorted or
/// duplicate timestamps are normalized defensively before alignment.
#[must_use]
pub fn excess_returns(strategy: &[EquityPoint], benchmark: &[EquityPoint]) -> Vec<EquityPoint> {
    if strategy.is_empty() || benchmark.is_empty() {
        return Vec::new();
    }
    let strat_owned;
    let bench_owned;
    let strat_ref = if is_strictly_increasing(strategy) {
        strategy
    } else {
        strat_owned = normalize_sorted_unique(strategy);
        &strat_owned
    };
    let bench_ref = if is_strictly_increasing(benchmark) {
        benchmark
    } else {
        bench_owned = normalize_sorted_unique(benchmark);
        &bench_owned
    };

    let strat_ts: Vec<i64> = strat_ref.iter().map(|p| p.timestamp).collect();
    let bench_ts: Vec<i64> = bench_ref.iter().map(|p| p.timestamp).collect();
    let mut mapping = Vec::with_capacity(strat_ts.len());
    align_timestamps_to_base(&strat_ts, &bench_ts, &mut mapping);

    let mut out = Vec::with_capacity(strat_ref.len().min(bench_ref.len()));
    for (s_pt, maybe_b) in strat_ref.iter().zip(mapping) {
        let Some(b_idx) = maybe_b else {
            continue;
        };
        let b_pt = bench_ref[b_idx];
        if s_pt.value.is_finite() && b_pt.value.is_finite() {
            let diff = s_pt.value - b_pt.value;
            if diff.is_finite() {
                out.push(EquityPoint::new(s_pt.timestamp, diff));
            }
        }
    }
    out
}

fn equity_level(value: f64, input_is_return: bool) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let eq = if input_is_return { 1.0 + value } else { value };
    (eq.is_finite() && eq > 0.0).then_some(eq)
}

fn lookup_exact_timestamp(points: &[EquityPoint], target_ts: i64) -> Option<EquityPoint> {
    if points.is_empty() {
        return None;
    }
    if is_strictly_increasing(points) {
        let idx = points
            .binary_search_by_key(&target_ts, |p| p.timestamp)
            .ok()?;
        Some(points[idx])
    } else {
        points
            .iter()
            .rev()
            .find(|p| p.timestamp == target_ts)
            .copied()
    }
}

/// Computes period return, matched benchmark/excess return, and max drawdown
/// across the inclusive index range `[start_idx, end_idx]`.
///
/// Reversed indices (`start_idx > end_idx`) are swapped automatically, and
/// out-of-range indices are clamped to the last valid element.
#[must_use]
pub fn compute_period_metrics(
    primary: &[EquityPoint],
    benchmark: Option<&[EquityPoint]>,
    start_idx: usize,
    end_idx: usize,
    input_is_return: bool,
) -> Option<PeriodMetrics> {
    if primary.is_empty() {
        return None;
    }
    let max_idx = primary.len() - 1;
    let (raw_lo, raw_hi) = if start_idx <= end_idx {
        (start_idx, end_idx)
    } else {
        (end_idx, start_idx)
    };
    let lo = raw_lo.min(max_idx);
    let hi = raw_hi.min(max_idx);
    let slice = &primary[lo..=hi];

    let (start_pt, start_eq) = slice
        .iter()
        .find_map(|p| equity_level(p.value, input_is_return).map(|eq| (*p, eq)))?;
    let (end_pt, end_eq) = slice
        .iter()
        .rev()
        .find_map(|p| equity_level(p.value, input_is_return).map(|eq| (*p, eq)))?;
    let period_return = end_eq / start_eq - 1.0;
    if !period_return.is_finite() {
        return None;
    }

    let max_drawdown = underwater_drawdown(slice, input_is_return)
        .1
        .map_or(0.0, |summary| summary.max_drawdown);

    let benchmark_return = benchmark.and_then(|bench| {
        let b_start = lookup_exact_timestamp(bench, start_pt.timestamp)?;
        let b_end = lookup_exact_timestamp(bench, end_pt.timestamp)?;
        let bs = equity_level(b_start.value, input_is_return)?;
        let be = equity_level(b_end.value, input_is_return)?;
        let r = be / bs - 1.0;
        r.is_finite().then_some(r)
    });
    let excess_return = benchmark_return.and_then(|b| {
        let e = period_return - b;
        e.is_finite().then_some(e)
    });

    Some(PeriodMetrics {
        start_timestamp: start_pt.timestamp,
        end_timestamp: end_pt.timestamp,
        period_return,
        benchmark_return,
        excess_return,
        max_drawdown,
        point_count: slice.len(),
    })
}

/// Visual, layout, and interaction configuration for [`EquityCurveChart`] and
/// [`paint_equity_curve`].
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct EquityCurveStyle {
    /// Trend color triplet used for positive/negative fills, drawdown, and KPI text.
    pub palette: TrendPalette,
    /// Area fill style applied beneath the primary curve.
    pub fill_mode: EquityFillMode,
    /// Chart canvas background color.
    pub background: Color,
    /// Horizontal/vertical grid line and subtle pane divider color.
    pub grid_color: Color,
    /// Color for axis tick labels and muted captions.
    pub axis_text_color: Color,
    /// Color for legend text and active time badges.
    pub legend_text_color: Color,
    /// Color for the dashed zero/baseline reference line.
    pub zero_line_color: Color,
    /// Color for the synchronized hover crosshair.
    pub crosshair_color: Color,
    /// Maximum opacity (`0..=255`) for the lower underwater drawdown fill.
    pub drawdown_fill_alpha: u8,
    /// Opacity (`0..=255`) for the shaded max-drawdown peak-to-trough band.
    pub max_dd_band_alpha: u8,
    /// Maximum opacity (`0..=255`) for the upper curve gradient fill.
    pub fill_top_alpha: u8,
    /// Whether to display the linked underwater drawdown sub-pane.
    pub show_drawdown: bool,
    /// Fraction of vertical plot height reserved for the drawdown pane (`[0.0, 0.5]`).
    pub drawdown_height_ratio: f32,
    /// Whether to shade and label the worst peak-to-trough drawdown interval.
    pub highlight_max_drawdown: bool,
    /// Whether to draw the dashed zero/baseline horizontal line.
    pub show_zero_line: bool,
    /// Whether to render the compact top legend strip with toggle chips.
    pub show_legend: bool,
    /// Whether to draw horizontal and vertical background grid lines.
    pub show_grid: bool,
    /// Whether to display the hover tooltip card.
    pub show_tooltip: bool,
    /// Whether pointer dragging selects and measures a date range.
    pub enable_range_measure: bool,
    /// Whether to format upper Y-axis and legend values as percentages.
    ///
    /// - When `input_is_return == true` and `as_percentage == true`, values are
    ///   return fractions (e.g. `0.12` renders as `+12.00%`) and drawdown uses
    ///   `equity = 1.0 + value`.
    /// - When `input_is_return == false` and `as_percentage == true`, values
    ///   are already percentage points (e.g. `12.0` renders as `+12.00%`) and
    ///   drawdown uses `equity = value`.
    /// - When `as_percentage == false`, values render as compact raw numbers
    ///   regardless of `input_is_return`.
    pub as_percentage: bool,
    /// Whether input series points represent cumulative returns (`true`,
    /// `equity = 1.0 + value`) or raw equity/NAV levels (`false`,
    /// `equity = value`).
    ///
    /// See [`Self::as_percentage`] for how both flags combine for display.
    pub input_is_return: bool,
    /// Fixed UTC offset in seconds applied to time-axis and tooltip timestamps.
    pub time_zone_offset_seconds: i64,
    /// Font family name passed to GPUI text shaping.
    pub font_family: String,
    /// Base font size in logical pixels for axis, legend, and tooltip text.
    pub label_font_size: f32,
    /// Background color for tooltip, pill badges, and range summary cards.
    pub tooltip_bg: Color,
    /// Border color for tooltip and summary cards.
    pub tooltip_border: Color,
    /// Optional custom value formatter for upper Y-axis, legend, and tooltip values.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
    /// Optional custom timestamp formatter for time-axis and tooltip labels.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub time_formatter: Option<TimeFormatter>,
}

impl std::fmt::Debug for EquityCurveStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EquityCurveStyle")
            .field("palette", &self.palette)
            .field("fill_mode", &self.fill_mode)
            .field("background", &self.background)
            .field("grid_color", &self.grid_color)
            .field("axis_text_color", &self.axis_text_color)
            .field("legend_text_color", &self.legend_text_color)
            .field("zero_line_color", &self.zero_line_color)
            .field("crosshair_color", &self.crosshair_color)
            .field("drawdown_fill_alpha", &self.drawdown_fill_alpha)
            .field("max_dd_band_alpha", &self.max_dd_band_alpha)
            .field("fill_top_alpha", &self.fill_top_alpha)
            .field("show_drawdown", &self.show_drawdown)
            .field("drawdown_height_ratio", &self.drawdown_height_ratio)
            .field("highlight_max_drawdown", &self.highlight_max_drawdown)
            .field("show_zero_line", &self.show_zero_line)
            .field("show_legend", &self.show_legend)
            .field("show_grid", &self.show_grid)
            .field("show_tooltip", &self.show_tooltip)
            .field("enable_range_measure", &self.enable_range_measure)
            .field("as_percentage", &self.as_percentage)
            .field("input_is_return", &self.input_is_return)
            .field("time_zone_offset_seconds", &self.time_zone_offset_seconds)
            .field("font_family", &self.font_family)
            .field("label_font_size", &self.label_font_size)
            .field("tooltip_bg", &self.tooltip_bg)
            .field("tooltip_border", &self.tooltip_border)
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<fn>"),
            )
            .field(
                "time_formatter",
                &self.time_formatter.as_ref().map(|_| "<fn>"),
            )
            .finish()
    }
}

impl PartialEq for EquityCurveStyle {
    fn eq(&self, other: &Self) -> bool {
        self.palette == other.palette
            && self.fill_mode == other.fill_mode
            && self.background == other.background
            && self.grid_color == other.grid_color
            && self.axis_text_color == other.axis_text_color
            && self.legend_text_color == other.legend_text_color
            && self.zero_line_color == other.zero_line_color
            && self.crosshair_color == other.crosshair_color
            && self.drawdown_fill_alpha == other.drawdown_fill_alpha
            && self.max_dd_band_alpha == other.max_dd_band_alpha
            && self.fill_top_alpha == other.fill_top_alpha
            && self.show_drawdown == other.show_drawdown
            && self.drawdown_height_ratio == other.drawdown_height_ratio
            && self.highlight_max_drawdown == other.highlight_max_drawdown
            && self.show_zero_line == other.show_zero_line
            && self.show_legend == other.show_legend
            && self.show_grid == other.show_grid
            && self.show_tooltip == other.show_tooltip
            && self.enable_range_measure == other.enable_range_measure
            && self.as_percentage == other.as_percentage
            && self.input_is_return == other.input_is_return
            && self.time_zone_offset_seconds == other.time_zone_offset_seconds
            && self.font_family == other.font_family
            && self.label_font_size == other.label_font_size
            && self.tooltip_bg == other.tooltip_bg
            && self.tooltip_border == other.tooltip_border
            && opt_arc_eq(&self.value_formatter, &other.value_formatter)
            && opt_arc_eq(&self.time_formatter, &other.time_formatter)
    }
}

impl Default for EquityCurveStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl EquityCurveStyle {
    /// Built-in dark theme matching `gpui-klinechart`'s dark palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            palette: TrendPalette::green_up_dark(),
            fill_mode: EquityFillMode::ZeroBaseline,
            background: Color::from_rgb_hex(0x0d1117),
            grid_color: Color::from_rgb_hex(0x1c2636),
            axis_text_color: Color::from_rgb_hex(0x8b98ab),
            legend_text_color: Color::from_rgb_hex(0xe6edf3),
            zero_line_color: Color::from_rgb_hex(0x4a5568),
            crosshair_color: Color::from_rgb_hex(0x6e7f96),
            drawdown_fill_alpha: DEFAULT_DRAWDOWN_FILL_ALPHA,
            max_dd_band_alpha: DEFAULT_MAX_DD_BAND_ALPHA,
            fill_top_alpha: DEFAULT_FILL_TOP_ALPHA,
            show_drawdown: true,
            drawdown_height_ratio: DEFAULT_DRAWDOWN_RATIO,
            highlight_max_drawdown: true,
            show_zero_line: true,
            show_legend: true,
            show_grid: true,
            show_tooltip: true,
            enable_range_measure: true,
            as_percentage: true,
            input_is_return: true,
            time_zone_offset_seconds: 0,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            tooltip_bg: Color::rgba(0x13, 0x19, 0x22, 240),
            tooltip_border: Color::from_rgb_hex(0x2a3648),
            value_formatter: None,
            time_formatter: None,
        }
    }

    /// Built-in light theme matching `gpui-klinechart`'s light palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            palette: TrendPalette::green_up_light(),
            fill_mode: EquityFillMode::ZeroBaseline,
            background: Color::from_rgb_hex(0xffffff),
            grid_color: Color::from_rgb_hex(0xeaeef2),
            axis_text_color: Color::from_rgb_hex(0x656d76),
            legend_text_color: Color::from_rgb_hex(0x1f2328),
            zero_line_color: Color::from_rgb_hex(0x8c959f),
            crosshair_color: Color::from_rgb_hex(0x6e7781),
            drawdown_fill_alpha: 56,
            max_dd_band_alpha: 28,
            fill_top_alpha: 64,
            show_drawdown: true,
            drawdown_height_ratio: DEFAULT_DRAWDOWN_RATIO,
            highlight_max_drawdown: true,
            show_zero_line: true,
            show_legend: true,
            show_grid: true,
            show_tooltip: true,
            enable_range_measure: true,
            as_percentage: true,
            input_is_return: true,
            time_zone_offset_seconds: 0,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            tooltip_bg: Color::rgba(0xff, 0xff, 0xff, 245),
            tooltip_border: Color::from_rgb_hex(0xd0d7de),
            value_formatter: None,
            time_formatter: None,
        }
    }

    /// Sets [`Self::palette`].
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.palette = palette;
        self
    }

    /// Sets [`Self::fill_mode`].
    #[must_use]
    pub fn with_fill_mode(mut self, mode: EquityFillMode) -> Self {
        self.fill_mode = mode;
        self
    }

    /// Sets [`Self::show_drawdown`].
    #[must_use]
    pub fn with_show_drawdown(mut self, show: bool) -> Self {
        self.show_drawdown = show;
        self
    }

    /// Sets [`Self::drawdown_height_ratio`].
    #[must_use]
    pub fn with_drawdown_height_ratio(mut self, ratio: f32) -> Self {
        self.drawdown_height_ratio = ratio;
        self
    }

    /// Sets [`Self::highlight_max_drawdown`].
    #[must_use]
    pub fn with_highlight_max_drawdown(mut self, highlight: bool) -> Self {
        self.highlight_max_drawdown = highlight;
        self
    }

    /// Sets [`Self::show_zero_line`].
    #[must_use]
    pub fn with_show_zero_line(mut self, show: bool) -> Self {
        self.show_zero_line = show;
        self
    }

    /// Sets [`Self::show_legend`].
    #[must_use]
    pub fn with_show_legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }

    /// Sets [`Self::show_grid`].
    #[must_use]
    pub fn with_show_grid(mut self, show: bool) -> Self {
        self.show_grid = show;
        self
    }

    /// Sets [`Self::show_tooltip`].
    #[must_use]
    pub fn with_show_tooltip(mut self, show: bool) -> Self {
        self.show_tooltip = show;
        self
    }

    /// Sets [`Self::enable_range_measure`].
    #[must_use]
    pub fn with_enable_range_measure(mut self, enable: bool) -> Self {
        self.enable_range_measure = enable;
        self
    }

    /// Sets [`Self::as_percentage`].
    #[must_use]
    pub fn with_as_percentage(mut self, as_percentage: bool) -> Self {
        self.as_percentage = as_percentage;
        self
    }

    /// Sets [`Self::input_is_return`].
    #[must_use]
    pub fn with_input_is_return(mut self, input_is_return: bool) -> Self {
        self.input_is_return = input_is_return;
        self
    }

    /// Sets [`Self::time_zone_offset_seconds`].
    #[must_use]
    pub fn with_time_zone_offset_seconds(mut self, offset_seconds: i64) -> Self {
        self.time_zone_offset_seconds = offset_seconds;
        self
    }

    /// Sets [`Self::value_formatter`].
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = formatter;
        self
    }

    /// Sets [`Self::time_formatter`].
    #[must_use]
    pub fn with_time_formatter(mut self, formatter: Option<TimeFormatter>) -> Self {
        self.time_formatter = formatter;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Validates numeric layout parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidRatio`] when `drawdown_height_ratio` is
    /// non-finite or outside `[0.0, 0.5]`, and
    /// [`ChartsError::InvalidPositiveValue`] when `label_font_size` is
    /// non-finite or non-positive.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.drawdown_height_ratio.is_finite()
            || !(0.0..=0.5).contains(&self.drawdown_height_ratio)
        {
            return Err(ChartsError::InvalidRatio {
                field: "drawdown_height_ratio",
                value: self.drawdown_height_ratio,
            });
        }
        if !self.label_font_size.is_finite() || self.label_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "label_font_size",
                value: self.label_font_size,
            });
        }
        Ok(())
    }
}

/// Stateless read-only painter for the equity curve and linked underwater
/// drawdown chart.
///
/// Silently returns when `style` fails validation or when `bounds` is empty or
/// non-finite. All painting is clipped via content masks.
pub fn paint_equity_curve(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    hover: Option<&EquityHoverState>,
    selection: Option<EquitySelection>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_equity_curve_cached(
        series,
        style,
        hover,
        selection,
        None,
        None,
        None,
        None,
        None,
        #[cfg(test)]
        None,
        bounds,
        window,
        cx,
    );
}

type HoverCallback = Box<dyn Fn(Option<&EquityHoverState>) + 'static>;
type RangeSelectCallback = Box<dyn Fn(Option<&PeriodMetrics>) + 'static>;

/// Interactive dual-pane equity curve and underwater drawdown chart entity.
pub struct EquityCurveChart {
    series: Rc<[EquitySeries]>,
    visibility_mask: Rc<[bool]>,
    series_sorted: Vec<bool>,
    style: Rc<EquityCurveStyle>,
    data_revision: u64,
    style_revision: u64,
    primary_idx: Option<usize>,
    benchmark_idx: Option<usize>,
    drawdown_points: Rc<[EquityPoint]>,
    drawdown_summary: Option<DrawdownSummary>,
    hover: Option<EquityHoverState>,
    selection: Option<EquitySelection>,
    selected_metrics: Option<PeriodMetrics>,
    drag_anchor_index: Option<usize>,
    drag_anchor_x: f32,
    drag_moved: bool,
    on_hover: Option<HoverCallback>,
    on_range_select: Option<RangeSelectCallback>,
    last_layout: Rc<Cell<Option<EquityLayout>>>,
    render_cache: Rc<RefCell<Option<EquityRenderCache>>>,
    text_cache: Rc<ChartRenderCache>,
    #[cfg(test)]
    render_rebuild_count: Rc<Cell<usize>>,
    legend_hits: Rc<RefCell<Vec<LegendChipHit>>>,
}

/// Native GPUI events emitted by [`EquityCurveChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum EquityCurveEvent {
    /// The hovered point changed (`None` when leaving the plot or resetting).
    HoverChanged(Option<EquityHoverState>),
    /// The drag-to-measure range selection changed (`None` when cleared).
    RangeSelected(Option<(EquitySelection, PeriodMetrics)>),
}

impl EventEmitter<EquityCurveEvent> for EquityCurveChart {}

impl EquityCurveChart {
    /// Creates a new interactive [`EquityCurveChart`] entity after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`EquityCurveStyle::validate`] fails.
    pub fn try_new(
        series: Vec<EquitySeries>,
        style: EquityCurveStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(series, style, cx))
    }

    /// Creates a new interactive [`EquityCurveChart`] entity.
    ///
    /// Accepts any `style` without calling [`EquityCurveStyle::validate`]; if
    /// invalid, painting is a silent no-op without painting a background until
    /// a valid style is applied via [`Self::try_set_style`].
    pub fn new(
        series: Vec<EquitySeries>,
        style: EquityCurveStyle,
        _cx: &mut Context<Self>,
    ) -> Self {
        let mut chart = Self {
            visibility_mask: series.iter().map(|s| s.visible).collect::<Vec<_>>().into(),
            series_sorted: Vec::new(),
            series: Rc::from(series),
            style: Rc::new(style),
            data_revision: 1,
            style_revision: 1,
            primary_idx: None,
            benchmark_idx: None,
            drawdown_points: Rc::from([]),
            drawdown_summary: None,
            hover: None,
            selection: None,
            selected_metrics: None,
            drag_anchor_index: None,
            drag_anchor_x: 0.0,
            drag_moved: false,
            on_hover: None,
            on_range_select: None,
            last_layout: Rc::new(Cell::new(None)),
            render_cache: Rc::new(RefCell::new(None)),
            text_cache: Rc::new(ChartRenderCache::new()),
            #[cfg(test)]
            render_rebuild_count: Rc::new(Cell::new(0)),
            legend_hits: Rc::new(RefCell::new(Vec::new())),
        };
        chart.rebuild_cache();
        chart
    }

    fn primary_visible(&self) -> bool {
        self.primary_idx.is_some_and(|i| self.series[i].visible)
    }

    fn active_ref_series_idx(&self) -> Option<usize> {
        find_visible_ref_index(&self.series, self.primary_idx)
    }

    fn rebuild_cache(&mut self) {
        self.primary_idx = find_primary_index(&self.series);
        self.benchmark_idx = find_benchmark_index(&self.series);
        self.visibility_mask = self
            .series
            .iter()
            .map(|s| s.visible)
            .collect::<Vec<_>>()
            .into();
        self.series_sorted = self
            .series
            .iter()
            .map(|s| {
                s.points
                    .windows(2)
                    .all(|w| w[0].timestamp <= w[1].timestamp)
            })
            .collect();
        if let Some(p_idx) = self.primary_idx {
            let pts = &self.series[p_idx].points;
            let (dd, summary) = underwater_drawdown(pts, self.style.input_is_return);
            self.drawdown_points = Rc::from(dd);
            self.drawdown_summary = summary;
        } else {
            self.drawdown_points = Rc::from([]);
            self.drawdown_summary = None;
        }
        self.recompute_selected_metrics();
    }

    fn recompute_selected_metrics(&mut self) {
        if !self.primary_visible() {
            self.selected_metrics = None;
            return;
        }
        let Some(sel) = self.selection.filter(EquitySelection::is_non_empty) else {
            self.selected_metrics = None;
            return;
        };
        let Some(p_idx) = self.primary_idx else {
            self.selected_metrics = None;
            return;
        };
        let primary = &self.series[p_idx].points;
        let benchmark = self.benchmark_idx.map(|b| self.series[b].points.as_slice());
        self.selected_metrics = compute_period_metrics(
            primary,
            benchmark,
            sel.start_index,
            sel.end_index,
            self.style.input_is_return,
        );
    }

    /// Replaces the displayed series and refreshes cached drawdown/metrics.
    pub fn set_series(&mut self, series: Vec<EquitySeries>, cx: &mut Context<Self>) {
        self.series = Rc::from(series);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        let had_sel = self.selection.take().is_some();
        let had_hover = self.hover.take().is_some();
        self.drag_anchor_index = None;
        self.drag_moved = false;
        self.rebuild_cache();
        if had_hover {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(EquityCurveEvent::HoverChanged(None));
        }
        if had_sel {
            if let Some(cb) = &self.on_range_select {
                cb(None);
            }
            cx.emit(EquityCurveEvent::RangeSelected(None));
        }
        cx.notify();
    }

    /// Validates and replaces the chart style atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating the current style if validation fails.
    pub fn try_set_style(
        &mut self,
        style: EquityCurveStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let mode_changed = style.input_is_return != self.style.input_is_return;
        let prev_metrics = self.selected_metrics;
        self.style = Rc::new(style);
        self.style_revision = self.style_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        if !self.style.show_legend {
            self.legend_hits.borrow_mut().clear();
        }
        if !self.style.enable_range_measure {
            self.drag_anchor_index = None;
            self.drag_moved = false;
        }
        if mode_changed {
            self.rebuild_cache();
            if self.selected_metrics != prev_metrics {
                if let Some(cb) = &self.on_range_select {
                    cb(self.selected_metrics.as_ref());
                }
                cx.emit(EquityCurveEvent::RangeSelected(
                    self.selection.zip(self.selected_metrics),
                ));
            }
        }
        cx.notify();
        Ok(())
    }

    /// Returns the active chart style.
    #[must_use]
    pub fn style(&self) -> &EquityCurveStyle {
        &self.style
    }

    /// Returns all configured series.
    #[must_use]
    pub fn series(&self) -> &[EquitySeries] {
        &self.series
    }

    /// Toggles the visibility of the series matching `id`, returning `true` if found.
    pub fn toggle_series_visible(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(idx) = self.series.iter().position(|s| s.id == id) else {
            return false;
        };
        let was_primary_visible = self.primary_visible();
        let prev_ref_idx = self.active_ref_series_idx();
        let mut next = self.series.to_vec();
        next[idx].visible = !next[idx].visible;
        self.series = Rc::from(next);
        self.visibility_mask = self
            .series
            .iter()
            .map(|s| s.visible)
            .collect::<Vec<_>>()
            .into();

        let is_primary_visible = self.primary_visible();
        if was_primary_visible && !is_primary_visible {
            self.drag_anchor_index = None;
            self.drag_moved = false;
            let had_sel = self.selection.take().is_some() | self.selected_metrics.take().is_some();
            if had_sel {
                if let Some(cb) = &self.on_range_select {
                    cb(None);
                }
                cx.emit(EquityCurveEvent::RangeSelected(None));
            }
        }

        let next_ref_idx = self.active_ref_series_idx();
        if let Some(prev_hover) = self.hover {
            match next_ref_idx {
                None => {
                    self.hover = None;
                    if let Some(cb) = &self.on_hover {
                        cb(None);
                    }
                    cx.emit(EquityCurveEvent::HoverChanged(None));
                }
                Some(ref_idx) if Some(ref_idx) != prev_ref_idx => {
                    let pts = &self.series[ref_idx].points;
                    let sorted = self.series_sorted.get(ref_idx).copied().unwrap_or(false);
                    let next_hover =
                        nearest_point_index(pts, prev_hover.timestamp, sorted).map(|new_idx| {
                            EquityHoverState::new(
                                pts[new_idx].timestamp,
                                new_idx,
                                prev_hover.cursor_local,
                            )
                        });
                    if self.hover != next_hover {
                        self.hover = next_hover;
                        if let Some(cb) = &self.on_hover {
                            cb(self.hover.as_ref());
                        }
                        cx.emit(EquityCurveEvent::HoverChanged(self.hover));
                    }
                }
                Some(_) => {}
            }
        }

        cx.notify();
        true
    }

    /// Updates the stroke style of the series matching `id` in place without
    /// clearing hover, selection, or visibility state. Returns `true` if found.
    pub fn set_series_line(&mut self, id: &str, line: LineStyle, cx: &mut Context<Self>) -> bool {
        let Some(idx) = self.series.iter().position(|s| s.id == id) else {
            return false;
        };
        let mut next = self.series.to_vec();
        next[idx].line = line;
        self.series = Rc::from(next);
        cx.notify();
        true
    }

    /// Clears any active drag-to-measure range selection.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        let had = self.selection.take().is_some();
        self.selected_metrics = None;
        self.drag_anchor_index = None;
        self.drag_moved = false;
        if had {
            if let Some(cb) = &self.on_range_select {
                cb(None);
            }
            cx.emit(EquityCurveEvent::RangeSelected(None));
            cx.notify();
        }
    }

    /// Returns the precomputed worst drawdown summary for the primary series,
    /// or `None` when no primary series exists or it is hidden.
    #[must_use]
    pub fn drawdown_summary(&self) -> Option<&DrawdownSummary> {
        let primary_visible = self
            .primary_idx
            .and_then(|i| self.series.get(i))
            .is_some_and(|s| s.visible);
        if primary_visible {
            self.drawdown_summary.as_ref()
        } else {
            None
        }
    }

    /// Returns performance metrics for the active selected range, if any.
    #[must_use]
    pub fn selected_metrics(&self) -> Option<&PeriodMetrics> {
        self.selected_metrics.as_ref()
    }

    /// Registers a callback invoked whenever the hovered point changes.
    pub fn on_hover(
        &mut self,
        callback: impl Fn(Option<&EquityHoverState>) + 'static,
    ) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback invoked whenever the range selection changes.
    pub fn on_range_select(
        &mut self,
        callback: impl Fn(Option<&PeriodMetrics>) + 'static,
    ) -> &mut Self {
        self.on_range_select = Some(Box::new(callback));
        self
    }

    fn resolve_hover(
        &self,
        layout: EquityLayout,
        abs_x: f32,
        abs_y: f32,
    ) -> Option<EquityHoverState> {
        let ref_idx = self.active_ref_series_idx()?;
        let pts = &self.series[ref_idx].points;
        if pts.is_empty() {
            return None;
        }
        let sorted = self.series_sorted.get(ref_idx).copied().unwrap_or(false);
        let target_ts = layout.unmap_x_timestamp(f64::from(abs_x));
        let index = nearest_point_index(pts, target_ts, sorted)?;
        let ts = pts[index].timestamp;
        let cx_local = abs_x - f32::from(layout.container.origin.x);
        let cy_local = abs_y - f32::from(layout.container.origin.y);
        Some(EquityHoverState::new(ts, index, (cx_local, cy_local)))
    }

    fn hit_test_legend(&self, abs_x: f32, abs_y: f32) -> Option<String> {
        if !self.style.show_legend {
            return None;
        }
        let pt = point(px(abs_x), px(abs_y));
        let hits = self.legend_hits.borrow();
        for chip in hits.iter() {
            if chip.bounds.contains(&pt) {
                return Some(chip.series_id.clone());
            }
        }
        None
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if let Some(series_id) = self.hit_test_legend(abs_x, abs_y) {
            self.toggle_series_visible(&series_id, cx);
            return;
        }
        if !self.style.enable_range_measure || !self.primary_visible() {
            return;
        }
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        if !layout.contains_plot_x_y(abs_x, abs_y) {
            return;
        }
        if let Some(hover) = self.resolve_hover(layout, abs_x, abs_y) {
            self.drag_anchor_index = Some(hover.index);
            self.drag_anchor_x = abs_x;
            self.drag_moved = false;
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hitbox_hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        let in_plot = hitbox_hovered && layout.contains_plot_x_y(abs_x, abs_y);
        if self.drag_anchor_index.is_some() && event.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(cx);
        }
        let dragging = self.drag_anchor_index.is_some();

        if !in_plot && !dragging {
            if self.hover.take().is_some() {
                if let Some(cb) = &self.on_hover {
                    cb(None);
                }
                cx.emit(EquityCurveEvent::HoverChanged(None));
                cx.notify();
            }
            return;
        }

        let next_hover = self.resolve_hover(layout, abs_x, abs_y);
        let mut changed = false;
        if self.hover != next_hover {
            self.hover = next_hover;
            if let Some(cb) = &self.on_hover {
                cb(self.hover.as_ref());
            }
            cx.emit(EquityCurveEvent::HoverChanged(self.hover));
            changed = true;
        }

        if self.style.enable_range_measure
            && self.primary_visible()
            && let (Some(anchor), Some(cur)) = (self.drag_anchor_index, next_hover)
            && (self.drag_moved || (abs_x - self.drag_anchor_x).abs() >= DRAG_THRESHOLD_PX)
        {
            self.drag_moved = true;
            let next_sel = EquitySelection::new(anchor, cur.index);
            if next_sel.is_non_empty() {
                if self.selection != Some(next_sel) {
                    self.selection = Some(next_sel);
                    self.recompute_selected_metrics();
                    if let Some(cb) = &self.on_range_select {
                        cb(self.selected_metrics.as_ref());
                    }
                    cx.emit(EquityCurveEvent::RangeSelected(
                        self.selection.zip(self.selected_metrics),
                    ));
                    changed = true;
                }
            } else if self.selection.take().is_some() {
                self.selected_metrics = None;
                if let Some(cb) = &self.on_range_select {
                    cb(None);
                }
                cx.emit(EquityCurveEvent::RangeSelected(None));
                changed = true;
            }
        }

        if changed {
            cx.notify();
        }
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag_anchor_index.take().is_none() {
            return;
        }
        if !self.drag_moved {
            self.clear_selection(cx);
        } else {
            self.drag_moved = false;
            cx.notify();
        }
    }

    fn handle_hover_change(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered && self.drag_anchor_index.is_none() && self.hover.take().is_some() {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(EquityCurveEvent::HoverChanged(None));
            cx.notify();
        }
    }
}

impl Render for EquityCurveChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let series_prepaint = Rc::clone(&self.series);
        let series_paint = Rc::clone(&self.series);
        let visibility_mask = Rc::clone(&self.visibility_mask);
        let style_prepaint = Rc::clone(&self.style);
        let style_paint = Rc::clone(&self.style);
        let data_revision = self.data_revision;
        let style_revision = self.style_revision;
        let hover = self.hover;
        let selection = self.selection;
        let dd_points_prepaint = Rc::clone(&self.drawdown_points);
        let dd_points_paint = Rc::clone(&self.drawdown_points);
        let dd_summary = self.drawdown_summary;
        let sel_metrics = self.selected_metrics;
        let last_layout = Rc::clone(&self.last_layout);
        let render_cache_prepaint = Rc::clone(&self.render_cache);
        let render_cache_paint = Rc::clone(&self.render_cache);
        let text_cache_prepaint = Rc::clone(&self.text_cache);
        let text_cache_paint = Rc::clone(&self.text_cache);
        #[cfg(test)]
        let rebuild_counter = Rc::clone(&self.render_rebuild_count);
        let legend_hits = Rc::clone(&self.legend_hits);
        let weak_self = cx.entity().downgrade();
        let weak_for_sync = weak_self.clone();

        div()
            .id(("equity-curve-chart", cx.entity_id()))
            .size_full()
            .on_hover(cx.listener(Self::handle_hover_change))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let prev = last_layout.get();
                        let (layout, hits) = ensure_equity_frame(
                            &series_prepaint,
                            &style_prepaint,
                            Some(&dd_points_prepaint),
                            dd_summary.as_ref(),
                            EquityCacheRef {
                                cache: &render_cache_prepaint,
                                data_revision,
                                style_revision,
                                visibility_mask: &visibility_mask,
                            },
                            Some(text_cache_prepaint.as_ref()),
                            #[cfg(test)]
                            Some(&rebuild_counter),
                            bounds,
                            window,
                        );
                        last_layout.set(layout);
                        *legend_hits.borrow_mut() = hits;
                        let geom_changed = match (prev, layout) {
                            (Some(a), Some(b)) => {
                                a.container != b.container
                                    || a.upper_plot != b.upper_plot
                                    || a.lower_plot != b.lower_plot
                            }
                            (Some(_), None) => true,
                            _ => false,
                        };
                        if geom_changed {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    if chart.drag_anchor_index.is_none()
                                        && chart.hover.take().is_some()
                                    {
                                        if let Some(cb) = &chart.on_hover {
                                            cb(None);
                                        }
                                        cx.notify();
                                    }
                                });
                            });
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| {
                        let weak_for_move = weak_self.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let inside = hitbox.is_hovered_at(event.position, window);
                                let _ = weak_for_move.update(cx, |chart, cx| {
                                    chart.handle_mouse_move(event, inside, cx);
                                });
                            }
                        });
                        let weak_for_up = weak_self.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                let _ = weak_for_up.update(cx, |chart, cx| {
                                    chart.finish_drag(cx);
                                });
                            }
                        });
                        paint_equity_from_cache(
                            &series_paint,
                            &style_paint,
                            hover.as_ref(),
                            selection,
                            Some(&dd_points_paint),
                            dd_summary.as_ref(),
                            sel_metrics.as_ref(),
                            render_cache_paint.as_ref(),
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

    const DAY_MS: i64 = 86_400_000;

    fn pts(vals: &[(i64, f64)]) -> Vec<EquityPoint> {
        vals.iter()
            .map(|&(d, v)| EquityPoint::new(1_704_067_200_000 + d * DAY_MS, v))
            .collect()
    }

    #[test]
    fn cumulative_returns_from_nav_handles_leading_invalid_and_gaps() {
        assert!(cumulative_returns_from_nav(&[]).is_empty());
        assert!(
            cumulative_returns_from_nav(&pts(&[(0, 0.0), (1, -5.0), (2, f64::NAN)])).is_empty()
        );

        let nav = pts(&[
            (0, f64::NAN),
            (1, 0.0),
            (2, 100.0),
            (3, 125.0),
            (4, f64::NAN),
            (5, 90.0),
        ]);
        let ret = cumulative_returns_from_nav(&nav);
        assert_eq!(ret.len(), 4);
        assert_eq!(ret[0].timestamp, nav[2].timestamp);
        assert!((ret[0].value - 0.0).abs() < 1e-12);
        assert!((ret[1].value - 0.25).abs() < 1e-12);
        assert!(ret[2].value.is_nan());
        assert!((ret[3].value - (-0.10)).abs() < 1e-12);
    }

    #[test]
    fn underwater_drawdown_tracks_peak_trough_and_recovery_in_both_modes() {
        let (empty_dd, empty_sum) = underwater_drawdown(&[], true);
        assert!(empty_dd.is_empty());
        assert!(empty_sum.is_none());

        // Return mode: equity = [1.0, 1.10, 1.045, 0.946, 1.10, 1.20, 1.05]
        let rets = pts(&[
            (0, 0.0),
            (1, 0.10),
            (2, f64::NAN),
            (3, -0.054),
            (4, 0.10),
            (5, 0.20),
            (6, 0.05),
        ]);
        let (dd, summary) = underwater_drawdown(&rets, true);
        let summary = summary.expect("drawdown summary");
        assert_eq!(dd.len(), rets.len());
        assert!(dd[2].value.is_nan());
        assert_eq!(summary.peak_index, 1);
        assert_eq!(summary.trough_index, 3);
        assert_eq!(summary.recovery_index, Some(4));
        assert!((summary.max_drawdown - (-0.154 / 1.10)).abs() < 1e-9);

        // NAV mode without recovery.
        let nav = pts(&[(0, 100.0), (1, 120.0), (2, 108.0), (3, 96.0), (4, 114.0)]);
        let (nav_dd, nav_sum) = underwater_drawdown(&nav, false);
        let nav_sum = nav_sum.expect("nav summary");
        assert_eq!(nav_sum.peak_index, 1);
        assert_eq!(nav_sum.trough_index, 3);
        assert_eq!(nav_sum.recovery_index, None);
        assert!((nav_sum.max_drawdown - (-0.20)).abs() < 1e-12);
        assert!((nav_dd[4].value - (-0.05)).abs() < 1e-12);

        // Flat / monotonically rising has zero drawdown.
        let flat = pts(&[(0, 0.0), (1, 0.0), (2, 0.0)]);
        let (flat_dd, flat_sum) = underwater_drawdown(&flat, true);
        assert!(flat_dd.iter().all(|p| p.value == 0.0));
        assert_eq!(flat_sum.unwrap().max_drawdown, 0.0);
        assert_eq!(flat_sum.unwrap().recovery_index, None);
    }

    #[test]
    fn excess_returns_aligns_timestamps_and_handles_unsorted_and_gaps() {
        let strat = pts(&[(2, 0.10), (0, 0.01), (1, 0.04), (3, f64::NAN), (4, 0.20)]);
        let bench = pts(&[(0, 0.005), (2, 0.06), (3, 0.07), (4, 0.12), (4, 0.15)]);
        let ex = excess_returns(&strat, &bench);
        assert_eq!(ex.len(), 3);
        assert!((ex[0].value - 0.005).abs() < 1e-12);
        assert!((ex[1].value - 0.04).abs() < 1e-12);
        // Duplicate timestamp 4 keeps last benchmark value (0.15).
        assert!((ex[2].value - 0.05).abs() < 1e-12);

        assert!(excess_returns(&[], &bench).is_empty());
        assert!(excess_returns(&strat, &[]).is_empty());
    }

    #[test]
    fn compute_period_metrics_handles_reversal_clamping_and_benchmark() {
        let strat = pts(&[(0, 0.0), (1, 0.20), (2, 0.08), (3, 0.30)]);
        let bench = pts(&[(0, 0.0), (1, 0.10), (3, 0.20)]);
        assert!(compute_period_metrics(&[], Some(&bench), 0, 1, true).is_none());

        // Reversed indices and out-of-range clamp.
        let m = compute_period_metrics(&strat, Some(&bench), 99, 1, true).expect("metrics");
        assert_eq!(m.point_count, 3);
        assert!((m.period_return - (1.30 / 1.20 - 1.0)).abs() < 1e-12);
        let expected_bench = 1.20 / 1.10 - 1.0;
        assert!((m.benchmark_return.unwrap() - expected_bench).abs() < 1e-12);
        assert!((m.excess_return.unwrap() - (m.period_return - expected_bench)).abs() < 1e-12);
        assert!((m.max_drawdown - (-0.12 / 1.20)).abs() < 1e-12);

        // Unmatched benchmark endpoint yields None for benchmark_return.
        let m2 = compute_period_metrics(&strat, Some(&bench), 1, 2, true).expect("metrics");
        assert!(m2.benchmark_return.is_none());
        assert!(m2.excess_return.is_none());
    }

    #[test]
    fn style_validate_and_partial_eq() {
        assert!(EquityCurveStyle::dark().validate().is_ok());
        assert!(EquityCurveStyle::light().validate().is_ok());
        assert!(
            EquityCurveStyle::dark()
                .with_drawdown_height_ratio(-0.1)
                .validate()
                .is_err()
        );
        assert!(
            EquityCurveStyle::dark()
                .with_drawdown_height_ratio(0.51)
                .validate()
                .is_err()
        );
        assert!(
            EquityCurveStyle::dark()
                .with_drawdown_height_ratio(f32::NAN)
                .validate()
                .is_err()
        );
        let mut bad_font = EquityCurveStyle::dark();
        bad_font.label_font_size = 0.0;
        assert!(bad_font.validate().is_err());

        let fmt: ValueFormatter = std::sync::Arc::new(|v| format!("{v:.2}"));
        let s1 = EquityCurveStyle::dark().with_value_formatter(Some(std::sync::Arc::clone(&fmt)));
        let s2 = EquityCurveStyle::dark().with_value_formatter(Some(fmt));
        let s3 = EquityCurveStyle::dark();
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_data_and_style() {
        let style = EquityCurveStyle::light()
            .with_fill_mode(EquityFillMode::Area)
            .with_drawdown_height_ratio(0.32)
            .with_show_tooltip(false)
            .with_value_formatter(Some(std::sync::Arc::new(|v| format!("{v:.1}"))));
        let json = serde_json::to_string(&style).expect("serialize style");
        let decoded: EquityCurveStyle = serde_json::from_str(&json).expect("deserialize style");
        let mut expected = style.clone();
        expected.value_formatter = None;
        assert_eq!(decoded, expected);

        let default_style: EquityCurveStyle = serde_json::from_str("{}").expect("default style");
        assert_eq!(default_style, EquityCurveStyle::default());

        let series = EquitySeries::primary("strat", "Strategy", pts(&[(0, 0.0), (1, 0.05)]));
        let s_json = serde_json::to_string(&series).expect("serialize series");
        let s_dec: EquitySeries = serde_json::from_str(&s_json).expect("deserialize series");
        assert_eq!(s_dec, series);

        let summary = DrawdownSummary {
            max_drawdown: -0.14,
            peak_index: 2,
            trough_index: 5,
            recovery_index: Some(9),
        };
        let d_json = serde_json::to_string(&summary).expect("serialize summary");
        assert_eq!(
            serde_json::from_str::<DrawdownSummary>(&d_json).unwrap(),
            summary
        );
    }

    struct HostView {
        chart: Entity<EquityCurveChart>,
    }

    impl Render for HostView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    struct StatelessSmokeView {
        cases: Vec<(f32, f32, Vec<EquitySeries>, EquityCurveStyle)>,
    }

    impl Render for StatelessSmokeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().flex().flex_col().size_full();
            for (w, h, series, style) in self.cases.iter().cloned() {
                root = root.child(
                    div().w(px(w)).h(px(h)).child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                paint_equity_curve(&series, &style, None, None, bounds, window, cx);
                            },
                        )
                        .size_full(),
                    ),
                );
            }
            root
        }
    }

    #[gpui_kit::test]
    fn headless_stateless_paint_handles_edge_cases(cx: &mut TestAppContext) {
        let cases = vec![
            (320.0, 200.0, vec![], EquityCurveStyle::dark()),
            (
                320.0,
                200.0,
                vec![EquitySeries::primary("one", "One", pts(&[(0, 0.05)]))],
                EquityCurveStyle::dark(),
            ),
            (
                320.0,
                200.0,
                vec![EquitySeries::primary(
                    "flat",
                    "Flat",
                    pts(&[(0, 0.0), (1, 0.0), (2, 0.0)]),
                )],
                EquityCurveStyle::light(),
            ),
            (
                320.0,
                200.0,
                vec![EquitySeries::primary(
                    "nan",
                    "NaN",
                    pts(&[(0, 0.0), (1, f64::NAN), (2, f64::INFINITY), (3, -0.1)]),
                )],
                EquityCurveStyle::dark().with_fill_mode(EquityFillMode::Area),
            ),
            // Tiny / zero bounds and invalid style must not panic.
            (10.0, 10.0, vec![], EquityCurveStyle::dark()),
            (0.0, 0.0, vec![], EquityCurveStyle::dark()),
            (
                320.0,
                200.0,
                vec![],
                EquityCurveStyle::dark().with_drawdown_height_ratio(2.0),
            ),
        ];
        let window = cx.open_window(size(px(400.0), px(800.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw stateless equity smoke");
    }

    #[gpui_kit::test]
    fn headless_entity_hover_range_select_and_legend_toggle(cx: &mut TestAppContext) {
        let strat_pts: Vec<EquityPoint> = (0..60)
            .map(|i| {
                let r = (i as f64 * 0.008) - if (20..35).contains(&i) { 0.16 } else { 0.0 };
                EquityPoint::new(1_704_067_200_000 + i * DAY_MS, r)
            })
            .collect();
        let bench_pts: Vec<EquityPoint> = (0..60)
            .map(|i| EquityPoint::new(1_704_067_200_000 + i * DAY_MS, i as f64 * 0.004))
            .collect();
        let ex_pts = excess_returns(&strat_pts, &bench_pts);

        let hovered = Rc::new(RefCell::new(None::<EquityHoverState>));
        let hovered_cb = Rc::clone(&hovered);
        let selected = Rc::new(RefCell::new(None::<PeriodMetrics>));
        let selected_cb = Rc::clone(&selected);

        let chart_slot: Rc<RefCell<Option<Entity<EquityCurveChart>>>> = Rc::new(RefCell::new(None));
        let chart_slot_init = Rc::clone(&chart_slot);
        let window = cx.open_window(size(px(800.0), px(420.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = EquityCurveChart::new(
                    vec![
                        EquitySeries::primary("strat", "Strategy", strat_pts),
                        EquitySeries::benchmark("bench", "SPY", bench_pts),
                        EquitySeries::excess("alpha", "Excess", ex_pts),
                    ],
                    EquityCurveStyle::dark(),
                    cx,
                );
                c.on_hover(move |h| *hovered_cb.borrow_mut() = h.copied());
                c.on_range_select(move |m| *selected_cb.borrow_mut() = m.copied());
                c
            });
            *chart_slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = chart_slot.borrow().clone().expect("chart entity");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("initial frame");

        cx.update_window(window.into(), |_, window, cx| {
            // Hover sweep snaps to timeline and notifies callback.
            let p1 = point(px(200.0), px(140.0));
            let p2 = point(px(480.0), px(140.0));
            window.pointer_move(p1, None, cx);
            window.render_frame(cx);
            assert!(hovered.borrow().is_some());

            // Drag selects a range and computes period metrics.
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_move(p2, Some(MouseButton::Left), cx);
            window.pointer_up(p2, MouseButton::Left, cx);
            window.render_frame(cx);
            let metrics = selected.borrow().expect("selected metrics");
            assert!(metrics.point_count > 1);
            assert!(metrics.benchmark_return.is_some());
            assert!(metrics.excess_return.is_some());
            assert!(chart.read(cx).selected_metrics().is_some());

            // Clicking without drag clears selection.
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_up(p1, MouseButton::Left, cx);
            window.render_frame(cx);
            assert!(chart.read(cx).selected_metrics().is_none());

            // Clicking legend chip toggles visibility.
            let was_visible = chart.read(cx).series()[1].visible;
            let chip_bounds = chart.read(cx).legend_hits.borrow()[1].bounds;
            let chip_center = chip_bounds.center();
            window.pointer_down(chip_center, MouseButton::Left, cx);
            window.pointer_up(chip_center, MouseButton::Left, cx);
            window.render_frame(cx);
            assert_eq!(chart.read(cx).series()[1].visible, !was_visible);

            // Invalid style update fails atomically.
            chart.update(cx, |c, cx| {
                assert!(
                    c.try_set_style(EquityCurveStyle::dark().with_drawdown_height_ratio(0.9), cx)
                        .is_err()
                );
                assert!(c.drawdown_summary().unwrap().max_drawdown < -0.05);
            });
        })
        .expect("interactive assertions");
    }

    #[test]
    fn underwater_drawdown_skips_non_positive_equity_after_peak() {
        let rets = pts(&[(0, 0.1), (1, -1.0), (2, -1.5), (3, -0.2), (4, 0.2)]);
        let (dd, sum) = underwater_drawdown(&rets, true);
        assert_eq!(dd[0].value, 0.0);
        assert!(dd[1].value.is_nan());
        assert!(dd[2].value.is_nan());
        assert!((dd[3].value - (-0.3 / 1.1)).abs() < 1e-12);
        assert_eq!(dd[4].value, 0.0);
        let summary = sum.expect("summary");
        assert!((summary.max_drawdown - (-0.3 / 1.1)).abs() < 1e-12);
        assert_eq!(summary.recovery_index, Some(4));

        let nav = pts(&[(0, 100.0), (1, 0.0), (2, -20.0), (3, 80.0)]);
        let (nav_dd, nav_sum) = underwater_drawdown(&nav, false);
        assert!(nav_dd[1].value.is_nan());
        assert!(nav_dd[2].value.is_nan());
        assert!((nav_dd[3].value - (-0.2)).abs() < 1e-12);
        assert!((nav_sum.unwrap().max_drawdown - (-0.2)).abs() < 1e-12);
    }

    #[gpui_kit::test]
    fn headless_narrow_short_and_extreme_float_paint_do_not_panic(cx: &mut TestAppContext) {
        let extreme = EquitySeries::primary(
            "ext",
            "Extreme",
            pts(&[(0, -1e308), (1, 1e308), (2, 0.0), (3, -0.5)]),
        );
        let normal = EquitySeries::primary(
            "norm",
            "Normal",
            pts(&[(0, 0.0), (1, 0.15), (2, -0.10), (3, 0.05)]),
        );
        let mut big_font = EquityCurveStyle::light();
        big_font.label_font_size = 40.0;
        let cases = vec![
            (120.0, 200.0, vec![normal.clone()], EquityCurveStyle::dark()),
            (140.0, 200.0, vec![normal.clone()], EquityCurveStyle::dark()),
            (154.0, 200.0, vec![normal.clone()], EquityCurveStyle::dark()),
            (
                160.0,
                200.0,
                vec![normal.clone()],
                EquityCurveStyle::light(),
            ),
            (40.0, 120.0, vec![normal.clone()], EquityCurveStyle::dark()),
            (220.0, 100.0, vec![normal.clone()], big_font),
            (320.0, 200.0, vec![extreme], EquityCurveStyle::dark()),
        ];
        let window = cx.open_window(size(px(400.0), px(1200.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw narrow/short/extreme equity smoke");
    }

    #[gpui_kit::test]
    fn entity_callbacks_style_guards_and_outside_drag(cx: &mut TestAppContext) {
        let strat_pts: Vec<EquityPoint> = (0..20)
            .map(|i| EquityPoint::new(1_704_067_200_000 + i * DAY_MS, 100.0 + i as f64))
            .collect();
        let hover_calls = Rc::new(RefCell::new(Vec::<bool>::new()));
        let sel_calls = Rc::new(RefCell::new(Vec::<Option<f64>>::new()));
        let hover_cb = Rc::clone(&hover_calls);
        let sel_cb = Rc::clone(&sel_calls);
        let chart_slot: Rc<RefCell<Option<Entity<EquityCurveChart>>>> = Rc::new(RefCell::new(None));
        let chart_slot_init = Rc::clone(&chart_slot);

        let window = cx.open_window(size(px(640.0), px(360.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = EquityCurveChart::new(
                    vec![EquitySeries::primary(
                        "strat",
                        "Strategy",
                        strat_pts.clone(),
                    )],
                    EquityCurveStyle::dark()
                        .with_input_is_return(false)
                        .with_as_percentage(false),
                    cx,
                );
                c.on_hover(move |h| hover_cb.borrow_mut().push(h.is_some()))
                    .on_range_select(move |m| sel_cb.borrow_mut().push(m.map(|v| v.period_return)));
                c
            });
            *chart_slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = chart_slot.borrow().clone().expect("chart");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("initial frame");

        // set_series with no prior hover or selection must not emit None callbacks.
        chart.update(cx, |c, cx| {
            c.set_series(
                vec![EquitySeries::primary(
                    "strat",
                    "Strategy",
                    strat_pts.clone(),
                )],
                cx,
            );
        });
        assert!(hover_calls.borrow().is_empty());
        assert!(sel_calls.borrow().is_empty());

        // Drag from inside plot to outside bounds and release outside.
        cx.update_window(window.into(), |_, window, cx| {
            let p_start = point(px(120.0), px(120.0));
            let p_outside = point(px(700.0), px(120.0));
            window.pointer_down(p_start, MouseButton::Left, cx);
            window.pointer_move(p_outside, Some(MouseButton::Left), cx);
            window.pointer_up(p_outside, MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .expect("drag outside");
        assert!(chart.read_with(cx, |c, _| c.selected_metrics().is_some()));
        assert!(chart.read_with(cx, |c, _| c.drag_anchor_index.is_none()));

        // Toggling input_is_return updates selected_metrics and notifies on_range_select.
        sel_calls.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            let style = c.style().clone().with_input_is_return(true);
            c.try_set_style(style, cx).unwrap();
        });
        assert!(!sel_calls.borrow().is_empty());

        // Disabling legend clears hits and blocks hit_test_legend.
        let chip_pt = chart.read_with(cx, |c, _| c.legend_hits.borrow()[0].bounds.center());
        chart.update(cx, |c, cx| {
            let style = c.style().clone().with_show_legend(false);
            c.try_set_style(style, cx).unwrap();
            assert!(c.legend_hits.borrow().is_empty());
            assert!(
                c.hit_test_legend(f32::from(chip_pt.x), f32::from(chip_pt.y))
                    .is_none()
            );
        });

        // Disabling enable_range_measure clears any active drag anchor.
        chart.update(cx, |c, cx| {
            c.drag_anchor_index = Some(2);
            let style = c.style().clone().with_enable_range_measure(false);
            c.try_set_style(style, cx).unwrap();
            assert!(c.drag_anchor_index.is_none());
        });

        // set_series_line updates line color while preserving selection and visibility.
        chart.update(cx, |c, cx| {
            let mut line = LineStyle::default();
            line.color = Color::from_rgb_hex(0xff00aa);
            assert!(c.set_series_line("strat", line, cx));
            assert_eq!(c.series()[0].line.color, Color::from_rgb_hex(0xff00aa));
            assert!(c.selected_metrics().is_some());
        });

        // Re-hover inside the plot after layout-shifting style changes cleared stale hover,
        // then verify set_series when hovered AND selected emits both None callbacks once.
        cx.update_window(window.into(), |_, window, cx| {
            window.pointer_move(point(px(220.0), px(120.0)), None, cx);
            window.render_frame(cx);
        })
        .expect("re-hover inside plot");
        assert!(chart.read_with(cx, |c, _| c.hover.is_some()));

        hover_calls.borrow_mut().clear();
        sel_calls.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            c.set_series(
                vec![EquitySeries::primary("strat", "Strategy", strat_pts)],
                cx,
            );
        });
        assert_eq!(*hover_calls.borrow(), vec![false]);
        assert_eq!(*sel_calls.borrow(), vec![None]);
    }

    #[gpui_kit::test]
    fn hidden_primary_hides_drawdown_clears_selection_and_switches_ref_series(
        cx: &mut TestAppContext,
    ) {
        let strat_pts = pts(&[(0, 0.0), (1, 0.12), (2, -0.05), (3, 0.08), (4, 0.15)]);
        let bench_pts = pts(&[(0, 0.0), (2, 0.04), (4, 0.09)]);
        let hover_log = Rc::new(RefCell::new(Vec::<Option<i64>>::new()));
        let sel_log = Rc::new(RefCell::new(Vec::<Option<usize>>::new()));
        let hover_cb = Rc::clone(&hover_log);
        let sel_cb = Rc::clone(&sel_log);
        let slot: Rc<RefCell<Option<Entity<EquityCurveChart>>>> = Rc::new(RefCell::new(None));
        let slot_init = Rc::clone(&slot);

        let window = cx.open_window(size(px(800.0), px(420.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = EquityCurveChart::new(
                    vec![
                        EquitySeries::primary("strat", "Strategy", strat_pts),
                        EquitySeries::benchmark("bench", "Benchmark", bench_pts),
                    ],
                    EquityCurveStyle::dark(),
                    cx,
                );
                c.on_hover(move |h| hover_cb.borrow_mut().push(h.map(|v| v.timestamp)))
                    .on_range_select(move |m| sel_cb.borrow_mut().push(m.map(|v| v.point_count)));
                c
            });
            *slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = slot.borrow().clone().expect("chart");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("initial draw");
        assert!(
            chart.read_with(cx, |c, _| c.last_layout.get().unwrap().lower_plot.is_some()),
            "drawdown pane must show when primary is visible"
        );
        let builds_after_init = chart.read_with(cx, |c, _| c.render_rebuild_count.get());

        // Hover across points and verify repeated hover moves hit the LTTB/layout cache.
        cx.update_window(window.into(), |_, window, cx| {
            window.pointer_move(point(px(220.0), px(150.0)), None, cx);
            window.render_frame(cx);
            window.pointer_move(point(px(360.0), px(150.0)), None, cx);
            window.render_frame(cx);
            window.pointer_move(point(px(500.0), px(150.0)), None, cx);
            window.render_frame(cx);
        })
        .expect("hover sweeps");
        assert_eq!(
            chart.read_with(cx, |c, _| c.render_rebuild_count.get()),
            builds_after_init,
            "hover sweeps must not rebuild EquityRenderCache"
        );

        // Select a range on primary.
        cx.update_window(window.into(), |_, window, cx| {
            let p1 = point(px(120.0), px(150.0));
            let p2 = point(px(520.0), px(150.0));
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_move(p2, Some(MouseButton::Left), cx);
            window.pointer_up(p2, MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .expect("drag range");
        assert!(chart.read_with(cx, |c, _| c.selected_metrics().is_some()));

        // Hiding primary clears selection (emitting None), drops drawdown pane, and switches ref to benchmark.
        hover_log.borrow_mut().clear();
        sel_log.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            assert!(c.toggle_series_visible("strat", cx));
        });
        assert_eq!(*sel_log.borrow(), vec![None]);
        assert!(chart.read_with(cx, |c, _| c.selected_metrics().is_none()));
        assert!(chart.read_with(cx, |c, _| c.selection.is_none()));

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("draw without primary");
        assert!(
            chart.read_with(cx, |c, _| c.last_layout.get().unwrap().lower_plot.is_none()),
            "drawdown pane must hide when primary is hidden"
        );

        // Hovering now snaps to visible benchmark timestamps (days 0, 2, 4).
        let bench_ts = [
            1_704_067_200_000_i64,
            1_704_067_200_000 + 2 * DAY_MS,
            1_704_067_200_000 + 4 * DAY_MS,
        ];
        cx.update_window(window.into(), |_, window, cx| {
            window.pointer_move(point(px(220.0), px(150.0)), None, cx);
            window.render_frame(cx);
        })
        .expect("hover benchmark");
        let snapped = chart.read_with(cx, |c, _| c.hover.map(|h| h.timestamp));
        assert!(
            snapped.is_some_and(|ts| bench_ts.contains(&ts)),
            "expected benchmark timestamp, got {snapped:?}"
        );

        // Hiding the remaining benchmark series clears hover cleanly and emits None.
        hover_log.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            assert!(c.toggle_series_visible("bench", cx));
        });
        assert!(chart.read_with(cx, |c, _| c.hover.is_none()));
        assert_eq!(*hover_log.borrow(), vec![None]);
    }

    #[gpui_kit::test]
    fn single_point_drag_does_not_create_or_keep_selection(cx: &mut TestAppContext) {
        assert!(!EquitySelection::new(2, 2).is_non_empty());
        assert!(EquitySelection::new(2, 3).is_non_empty());

        // Only 2 points far apart horizontally so moving >= DRAG_THRESHOLD_PX stays on index 0.
        let strat_pts = pts(&[(0, 0.0), (1, 0.10)]);
        let sel_log = Rc::new(RefCell::new(Vec::<Option<usize>>::new()));
        let sel_cb = Rc::clone(&sel_log);
        let slot: Rc<RefCell<Option<Entity<EquityCurveChart>>>> = Rc::new(RefCell::new(None));
        let slot_init = Rc::clone(&slot);

        let window = cx.open_window(size(px(800.0), px(360.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = EquityCurveChart::new(
                    vec![EquitySeries::primary("strat", "Strategy", strat_pts)],
                    EquityCurveStyle::dark(),
                    cx,
                );
                c.on_range_select(move |m| sel_cb.borrow_mut().push(m.map(|v| v.point_count)));
                c
            });
            *slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = slot.borrow().clone().expect("chart");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let p_start = point(px(60.0), px(140.0));
            let p_same_idx = point(px(80.0), px(140.0)); // 20px > DRAG_THRESHOLD_PX, still snaps to index 0
            window.pointer_down(p_start, MouseButton::Left, cx);
            window.pointer_move(p_same_idx, Some(MouseButton::Left), cx);
            window.pointer_up(p_same_idx, MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .expect("single-point drag");
        assert!(chart.read_with(cx, |c, _| c.selection.is_none()));
        assert!(chart.read_with(cx, |c, _| c.selected_metrics().is_none()));
        assert!(sel_log.borrow().is_empty());

        // Drag to index 1, then collapse back to anchor index 0 -> clears selection and emits None.
        cx.update_window(window.into(), |_, window, cx| {
            let p_start = point(px(60.0), px(140.0));
            let p_end = point(px(650.0), px(140.0));
            window.pointer_down(p_start, MouseButton::Left, cx);
            window.pointer_move(p_end, Some(MouseButton::Left), cx);
            assert!(chart.read(cx).selected_metrics().is_some());
            window.pointer_move(p_start, Some(MouseButton::Left), cx);
            window.pointer_up(p_start, MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .expect("collapse drag back to anchor");
        assert!(chart.read_with(cx, |c, _| c.selection.is_none()));
        assert!(chart.read_with(cx, |c, _| c.selected_metrics().is_none()));
        assert_eq!(sel_log.borrow().as_slice(), &[Some(2), None]);
    }
}
