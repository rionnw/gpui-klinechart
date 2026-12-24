//! Term structure, yield curve, and options implied-volatility smile chart.
//!
//! Provides two rendering tiers:
//! - Tier A ([`paint_term_structure`]): stateless read-only canvas painter for
//!   custom hosts or compact snapshots.
//! - Tier B ([`TermStructureChart`]): interactive GPUI entity with clickable
//!   legend toggle chips, slot-snapped hover crosshair + comparison tooltip,
//!   and click callbacks.

mod paint;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px,
};
use gpui_klinechart::{ChartRenderCache, Color, LineStyle, TrendPalette, ValueFormatter};

use self::paint::{
    CanonicalSlot, LegendChipHit, TermLayout, TermRenderCache, collect_canonical_slots,
    ensure_term_frame, paint_term_structure_cached, paint_term_structure_from_cache,
    slot_index_for_x,
};
use crate::ChartsError;
use crate::render_util::opt_arc_eq;

const DEFAULT_SPREAD_FILL_ALPHA: u8 = 52;
const DEFAULT_PADDING_FRACTION: f64 = 0.12;
const DEFAULT_DELTA_SCALE: f64 = 100.0;
const DEFAULT_LABEL_FONT_SIZE: f32 = 11.0;

/// Single point on a term structure, yield curve, or volatility smile.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TermPoint {
    /// Continuous horizontal position (e.g. years to maturity, contract rank, or strike).
    pub x: f64,
    /// Display label for categorical axes and tooltips (e.g. `"2Y"`, `"CLZ25"`, `"5800"`).
    pub label: String,
    /// Vertical curve value (e.g. yield %, futures price, or implied volatility).
    pub value: f64,
}

impl TermPoint {
    /// Creates a new [`TermPoint`].
    #[must_use]
    pub fn new(x: f64, label: impl Into<String>, value: f64) -> Self {
        Self {
            x,
            label: label.into(),
            value,
        }
    }
}

/// Named curve plotted on a term structure chart.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TermSeries {
    /// Stable identifier used for visibility toggles.
    pub id: String,
    /// Human-readable series name shown in legend chips and tooltips.
    pub name: String,
    /// Curve observations (unsorted, duplicate-X, or non-finite values are handled safely).
    pub points: Vec<TermPoint>,
    /// Stroke color, width, and dash pattern.
    pub line: LineStyle,
    /// Whether circular point markers are drawn at each data knot.
    pub show_markers: bool,
    /// Whether this series is currently visible.
    pub visible: bool,
}

impl TermSeries {
    /// Creates a visible [`TermSeries`] with point markers enabled.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        points: Vec<TermPoint>,
        line: LineStyle,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            points,
            line,
            show_markers: true,
            visible: true,
        }
    }

    /// Sets [`Self::show_markers`].
    #[must_use]
    pub fn with_markers(mut self, show: bool) -> Self {
        self.show_markers = show;
        self
    }

    /// Sets [`Self::visible`].
    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Horizontal spacing strategy for the X axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TermXAxisMode {
    /// Distributes canonical X slots uniformly across the plot width.
    #[default]
    Categorical,
    /// Spaces points linearly according to their numeric `x` coordinate.
    Proportional,
}

/// Curve interpolation strategy between consecutive knots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CurveInterpolation {
    /// Straight line segments connecting consecutive knots.
    Linear,
    /// Shape-preserving Fritsch–Carlson (1980) monotone cubic Hermite spline.
    #[default]
    MonotoneCubic,
}

/// Vertical reference line rendered across the plot (e.g. ATM strike or spot tenor).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TermReferenceX {
    /// Horizontal position in the series' numeric `x` domain.
    pub x: f64,
    /// Optional pill caption displayed near the top of the line (e.g. `"ATM 5800"`).
    pub label: String,
    /// Stroke styling for the vertical guide line and badge border.
    pub line: LineStyle,
}

impl TermReferenceX {
    /// Creates a new [`TermReferenceX`].
    #[must_use]
    pub fn new(x: f64, label: impl Into<String>, line: LineStyle) -> Self {
        Self {
            x,
            label: label.into(),
            line,
        }
    }
}

/// Horizontal reference line rendered across the plot (e.g. 20D realized
/// historical volatility on an IV skew chart or policy rate on a yield curve).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TermReferenceY {
    /// Vertical value in the series' Y domain.
    pub y: f64,
    /// Optional pill caption displayed near the right edge of the line (e.g. `"20D HV 18.4%"`).
    pub label: String,
    /// Stroke styling for the horizontal guide line and badge border.
    pub line: LineStyle,
}

impl TermReferenceY {
    /// Creates a new [`TermReferenceY`].
    #[must_use]
    pub fn new(y: f64, label: impl Into<String>, line: LineStyle) -> Self {
        Self {
            y,
            label: label.into(),
            line,
        }
    }
}

/// Translucent envelope band shaded between two [`TermSeries`] curves (for
/// example a 30-day or 52-week historical IV low/high range).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TermBandFill {
    /// Index of the lower-bound series in the `series` slice.
    pub lower_idx: usize,
    /// Index of the upper-bound series in the `series` slice.
    pub upper_idx: usize,
    /// Fill color (including alpha translucency) shaded between both curves.
    pub fill_color: Color,
    /// Optional tooltip range caption (for example `"52W Range"`); when empty,
    /// defaults to `"{lower.name} – {upper.name}"`.
    pub label: String,
}

impl TermBandFill {
    /// Creates a new [`TermBandFill`] spanning `lower_idx` and `upper_idx`.
    #[must_use]
    pub fn new(
        lower_idx: usize,
        upper_idx: usize,
        fill_color: Color,
        label: impl Into<String>,
    ) -> Self {
        Self {
            lower_idx,
            upper_idx,
            fill_color,
            label: label.into(),
        }
    }
}

/// Pointer hover snapshot snapped to a canonical X slot.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TermHoverInfo {
    /// Index into the sorted, deduplicated canonical X slots.
    pub slot_index: usize,
    /// Numeric `x` coordinate of the hovered slot.
    pub x: f64,
    /// Display label of the hovered slot.
    pub label: String,
    /// Pointer coordinates relative to the chart container's top-left corner.
    pub cursor_local: (f32, f32),
}

impl TermHoverInfo {
    /// Creates a new [`TermHoverInfo`].
    #[must_use]
    pub fn new(
        slot_index: usize,
        x: f64,
        label: impl Into<String>,
        cursor_local: (f32, f32),
    ) -> Self {
        Self {
            slot_index,
            x,
            label: label.into(),
            cursor_local,
        }
    }
}

/// Samples a shape-preserving Fritsch–Carlson (1980) monotone cubic Hermite
/// spline through `(xs, ys)`.
///
/// Mismatched slice tails and non-finite `(x, y)` pairs are ignored, duplicate
/// or unsorted `x` coordinates are sorted and deduplicated (retaining the last
/// finite value per duplicate `x`), and every interval guarantees zero overshoot
/// (`min(y_i, y_{i+1}) <= y(t) <= max(y_i, y_{i+1})`).
///
/// Passing `subdivisions == 0` returns the cleaned knots directly; otherwise
/// each interval emits `subdivisions` interior samples between its endpoints.
#[must_use]
pub fn sample_monotone_cubic(xs: &[f64], ys: &[f64], subdivisions: usize) -> Vec<(f64, f64)> {
    let mut pairs: Vec<(f64, f64)> = xs
        .iter()
        .zip(ys.iter())
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(&x, &y)| (x, y))
        .collect();
    if pairs.is_empty() {
        return Vec::new();
    }

    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut knots: Vec<(f64, f64)> = Vec::with_capacity(pairs.len());
    for (x, y) in pairs {
        if let Some(last) = knots.last_mut()
            && x <= last.0
        {
            *last = (last.0, y);
        } else {
            knots.push((x, y));
        }
    }

    let n = knots.len();
    if n < 2 || subdivisions == 0 {
        return knots;
    }

    let mut h = Vec::with_capacity(n - 1);
    let mut d = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let dx = knots[i + 1].0 - knots[i].0;
        let dy = knots[i + 1].1 - knots[i].1;
        let slope = if dx > 0.0 && dx.is_finite() {
            let s = dy / dx;
            if s.is_finite() { s } else { 0.0 }
        } else {
            0.0
        };
        h.push(dx);
        d.push(slope);
    }

    let mut m = vec![0.0_f64; n];
    if n == 2 {
        m[0] = d[0];
        m[1] = d[0];
    } else {
        // Interior tangents via weighted harmonic mean (preserves monotonicity on uneven spacing).
        for i in 1..(n - 1) {
            if d[i - 1] == 0.0 || d[i] == 0.0 || d[i - 1].signum() != d[i].signum() {
                m[i] = 0.0;
            } else {
                let w1 = 2.0 * h[i] + h[i - 1];
                let w2 = h[i] + 2.0 * h[i - 1];
                let denom = w1 / d[i - 1] + w2 / d[i];
                let tangent = if denom.is_finite() && denom != 0.0 {
                    (w1 + w2) / denom
                } else {
                    0.5 * (d[i - 1] + d[i])
                };
                m[i] = if tangent.is_finite() { tangent } else { 0.0 };
            }
        }

        // One-sided shape-preserving endpoint tangents.
        let h0 = h[0];
        let h1 = h[1];
        let d0 = d[0];
        let d1 = d[1];
        let mut m0 = if (h0 + h1).is_finite() && (h0 + h1) > 0.0 {
            ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1)
        } else {
            d0
        };
        if !m0.is_finite() || d0 == 0.0 || m0.signum() != d0.signum() {
            m0 = 0.0;
        } else if d0.signum() != d1.signum() && m0.abs() > 3.0 * d0.abs() {
            m0 = 3.0 * d0;
        }
        m[0] = m0;

        let hl = h[n - 2];
        let hp = h[n - 3];
        let dl = d[n - 2];
        let dp = d[n - 3];
        let mut ml = if (hl + hp).is_finite() && (hl + hp) > 0.0 {
            ((2.0 * hl + hp) * dl - hl * dp) / (hl + hp)
        } else {
            dl
        };
        if !ml.is_finite() || dl == 0.0 || ml.signum() != dl.signum() {
            ml = 0.0;
        } else if dl.signum() != dp.signum() && ml.abs() > 3.0 * dl.abs() {
            ml = 3.0 * dl;
        }
        m[n - 1] = ml;
    }

    // Fritsch–Carlson radius-3 projection pass guarantees strict segment monotonicity.
    for i in 0..(n - 1) {
        let di = d[i];
        if di == 0.0 || !di.is_finite() {
            m[i] = 0.0;
            m[i + 1] = 0.0;
            continue;
        }
        if m[i].signum() != di.signum() {
            m[i] = 0.0;
        }
        if m[i + 1].signum() != di.signum() {
            m[i + 1] = 0.0;
        }
        let alpha = m[i] / di;
        let beta = m[i + 1] / di;
        let tau_sq = alpha * alpha + beta * beta;
        if !tau_sq.is_finite() {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else if tau_sq > 9.0 {
            let tau = 3.0 / tau_sq.sqrt();
            m[i] = tau * alpha * di;
            m[i + 1] = tau * beta * di;
        }
    }

    let mut out = Vec::with_capacity(n.saturating_add((n - 1).saturating_mul(subdivisions)));
    for i in 0..(n - 1) {
        let (x0, y0) = knots[i];
        let (x1, y1) = knots[i + 1];
        let hi = h[i];
        let m0 = m[i];
        let m1 = m[i + 1];
        let lo = y0.min(y1);
        let hi_y = y0.max(y1);

        out.push((x0, y0));
        let steps = (subdivisions + 1) as f64;
        for s in 1..=subdivisions {
            let t = s as f64 / steps;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;

            let raw_x = if hi.is_finite() {
                x0 + hi * t
            } else {
                x0 * (1.0 - t) + x1 * t
            };
            let x = if raw_x.is_finite() {
                raw_x.clamp(x0, x1)
            } else {
                (x0 * (1.0 - t) + x1 * t).clamp(x0, x1)
            };
            let raw_y = h00 * y0 + h10 * hi * m0 + h01 * y1 + h11 * hi * m1;
            let y = if raw_y.is_finite() {
                raw_y.clamp(lo, hi_y)
            } else {
                let lin_y = y0 + (y1 - y0) * t;
                let safe_y = if lin_y.is_finite() {
                    lin_y
                } else {
                    y0 * (1.0 - t) + y1 * t
                };
                safe_y.clamp(lo, hi_y)
            };
            if x.is_finite() && y.is_finite() {
                out.push((x, y));
            }
        }
    }
    out.push(knots[n - 1]);
    out
}

/// Visual, layout, and comparison configuration for [`TermStructureChart`] and
/// [`paint_term_structure`].
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct TermStructureStyle {
    /// Trend color triplet used for positive/negative spread fills and deltas.
    pub palette: TrendPalette,
    /// Categorical (uniform slot) or proportional (numeric `x`) spacing.
    pub x_axis_mode: TermXAxisMode,
    /// Linear or Fritsch–Carlson monotone cubic curve interpolation.
    pub interpolation: CurveInterpolation,
    /// Optional vertical reference line (e.g. ATM strike or spot tenor).
    pub reference_x: Option<TermReferenceX>,
    /// Optional horizontal reference lines (e.g. 20D HV or policy target rate).
    pub reference_y: Vec<TermReferenceY>,
    /// Optional `(primary_idx, compare_idx)` pair filled with crossing-split spread shading.
    pub spread_fill: Option<(usize, usize)>,
    /// Optional translucent envelope bands shaded between pairs of series
    /// (for example 30-day / 52-week historical IV high-low ranges).
    pub band_fills: Vec<TermBandFill>,
    /// Chart canvas background color.
    pub background: Color,
    /// Grid line and subtle plot border color.
    pub grid_color: Color,
    /// Axis tick label color.
    pub axis_text_color: Color,
    /// Active legend chip and header text color.
    pub legend_text_color: Color,
    /// Dashed vertical hover guide color.
    pub crosshair_color: Color,
    /// Tooltip card and badge background color.
    pub tooltip_bg: Color,
    /// Tooltip card border color.
    pub tooltip_border: Color,
    /// Opacity (`0..=255`) for crossing-split spread shading.
    pub spread_fill_alpha: u8,
    /// Vertical padding fraction applied above and below the data range (`[0.0, 0.5)`).
    pub padding_fraction: f64,
    /// Whether to draw the clickable top legend strip.
    pub show_legend: bool,
    /// Whether to draw horizontal and vertical grid lines.
    pub show_grid: bool,
    /// Whether to draw the hover comparison tooltip card.
    pub show_tooltip: bool,
    /// Unit suffix appended to tooltip delta comparisons (e.g. `"bps"`, `"$/bbl"`).
    pub delta_unit: String,
    /// Multiplier applied to raw differences when displaying deltas (must be finite and positive).
    pub delta_scale: f64,
    /// Font family name passed to GPUI text shaping.
    pub font_family: String,
    /// Base font size in logical pixels for axis, legend, and tooltip text.
    pub label_font_size: f32,
    /// Optional custom value formatter for Y-axis ticks and tooltip readouts.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
}

impl std::fmt::Debug for TermStructureStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TermStructureStyle")
            .field("palette", &self.palette)
            .field("x_axis_mode", &self.x_axis_mode)
            .field("interpolation", &self.interpolation)
            .field("reference_x", &self.reference_x)
            .field("reference_y", &self.reference_y)
            .field("spread_fill", &self.spread_fill)
            .field("band_fills", &self.band_fills)
            .field("background", &self.background)
            .field("grid_color", &self.grid_color)
            .field("axis_text_color", &self.axis_text_color)
            .field("legend_text_color", &self.legend_text_color)
            .field("crosshair_color", &self.crosshair_color)
            .field("tooltip_bg", &self.tooltip_bg)
            .field("tooltip_border", &self.tooltip_border)
            .field("spread_fill_alpha", &self.spread_fill_alpha)
            .field("padding_fraction", &self.padding_fraction)
            .field("show_legend", &self.show_legend)
            .field("show_grid", &self.show_grid)
            .field("show_tooltip", &self.show_tooltip)
            .field("delta_unit", &self.delta_unit)
            .field("delta_scale", &self.delta_scale)
            .field("font_family", &self.font_family)
            .field("label_font_size", &self.label_font_size)
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<fn>"),
            )
            .finish()
    }
}

impl PartialEq for TermStructureStyle {
    fn eq(&self, other: &Self) -> bool {
        self.palette == other.palette
            && self.x_axis_mode == other.x_axis_mode
            && self.interpolation == other.interpolation
            && self.reference_x == other.reference_x
            && self.reference_y == other.reference_y
            && self.spread_fill == other.spread_fill
            && self.band_fills == other.band_fills
            && self.background == other.background
            && self.grid_color == other.grid_color
            && self.axis_text_color == other.axis_text_color
            && self.legend_text_color == other.legend_text_color
            && self.crosshair_color == other.crosshair_color
            && self.tooltip_bg == other.tooltip_bg
            && self.tooltip_border == other.tooltip_border
            && self.spread_fill_alpha == other.spread_fill_alpha
            && self.padding_fraction == other.padding_fraction
            && self.show_legend == other.show_legend
            && self.show_grid == other.show_grid
            && self.show_tooltip == other.show_tooltip
            && self.delta_unit == other.delta_unit
            && self.delta_scale == other.delta_scale
            && self.font_family == other.font_family
            && self.label_font_size == other.label_font_size
            && opt_arc_eq(&self.value_formatter, &other.value_formatter)
    }
}

impl Default for TermStructureStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl TermStructureStyle {
    /// Built-in dark theme matching `gpui-klinechart`'s dark palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            palette: TrendPalette::green_up_dark(),
            x_axis_mode: TermXAxisMode::Categorical,
            interpolation: CurveInterpolation::MonotoneCubic,
            reference_x: None,
            reference_y: Vec::new(),
            spread_fill: None,
            band_fills: Vec::new(),
            background: Color::from_rgb_hex(0x0d1117),
            grid_color: Color::from_rgb_hex(0x1c2636),
            axis_text_color: Color::from_rgb_hex(0x8b98ab),
            legend_text_color: Color::from_rgb_hex(0xe6edf3),
            crosshair_color: Color::from_rgb_hex(0x6e7f96),
            tooltip_bg: Color::rgba(0x13, 0x19, 0x22, 240),
            tooltip_border: Color::from_rgb_hex(0x2a3648),
            spread_fill_alpha: DEFAULT_SPREAD_FILL_ALPHA,
            padding_fraction: DEFAULT_PADDING_FRACTION,
            show_legend: true,
            show_grid: true,
            show_tooltip: true,
            delta_unit: "bps".to_owned(),
            delta_scale: DEFAULT_DELTA_SCALE,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            value_formatter: None,
        }
    }

    /// Built-in light theme matching `gpui-klinechart`'s light palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            palette: TrendPalette::green_up_light(),
            x_axis_mode: TermXAxisMode::Categorical,
            interpolation: CurveInterpolation::MonotoneCubic,
            reference_x: None,
            reference_y: Vec::new(),
            spread_fill: None,
            band_fills: Vec::new(),
            background: Color::from_rgb_hex(0xffffff),
            grid_color: Color::from_rgb_hex(0xeaeef2),
            axis_text_color: Color::from_rgb_hex(0x656d76),
            legend_text_color: Color::from_rgb_hex(0x1f2328),
            crosshair_color: Color::from_rgb_hex(0x6e7781),
            tooltip_bg: Color::rgba(0xff, 0xff, 0xff, 245),
            tooltip_border: Color::from_rgb_hex(0xd0d7de),
            spread_fill_alpha: DEFAULT_SPREAD_FILL_ALPHA,
            padding_fraction: DEFAULT_PADDING_FRACTION,
            show_legend: true,
            show_grid: true,
            show_tooltip: true,
            delta_unit: "bps".to_owned(),
            delta_scale: DEFAULT_DELTA_SCALE,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            value_formatter: None,
        }
    }

    /// Sets [`Self::palette`].
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.palette = palette;
        self
    }

    /// Sets [`Self::x_axis_mode`].
    #[must_use]
    pub fn with_x_axis_mode(mut self, mode: TermXAxisMode) -> Self {
        self.x_axis_mode = mode;
        self
    }

    /// Sets [`Self::interpolation`].
    #[must_use]
    pub fn with_interpolation(mut self, interpolation: CurveInterpolation) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// Sets [`Self::reference_x`].
    #[must_use]
    pub fn with_reference_x(mut self, reference_x: Option<TermReferenceX>) -> Self {
        self.reference_x = reference_x;
        self
    }

    /// Sets [`Self::reference_y`].
    #[must_use]
    pub fn with_reference_y(mut self, reference_y: Vec<TermReferenceY>) -> Self {
        self.reference_y = reference_y;
        self
    }

    /// Enables crossing-split spread shading between `primary_idx` and `compare_idx`.
    #[must_use]
    pub fn with_spread_fill(mut self, primary_idx: usize, compare_idx: usize) -> Self {
        self.spread_fill = Some((primary_idx, compare_idx));
        self
    }

    /// Appends a translucent envelope band shaded between `lower_idx` and
    /// `upper_idx` (e.g. a 30-day or 52-week historical range).
    #[must_use]
    pub fn with_band_fill(
        mut self,
        lower_idx: usize,
        upper_idx: usize,
        fill_color: Color,
        label: impl Into<String>,
    ) -> Self {
        self.band_fills
            .push(TermBandFill::new(lower_idx, upper_idx, fill_color, label));
        self
    }

    /// Replaces [`Self::band_fills`].
    #[must_use]
    pub fn with_band_fills(mut self, band_fills: Vec<TermBandFill>) -> Self {
        self.band_fills = band_fills;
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

    /// Sets [`Self::delta_unit`] and [`Self::delta_scale`].
    #[must_use]
    pub fn with_delta_unit(mut self, unit: impl Into<String>, scale: f64) -> Self {
        self.delta_unit = unit.into();
        self.delta_scale = scale;
        self
    }

    /// Sets [`Self::padding_fraction`].
    #[must_use]
    pub fn with_padding(mut self, padding_fraction: f64) -> Self {
        self.padding_fraction = padding_fraction;
        self
    }

    /// Sets [`Self::value_formatter`].
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = formatter;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Validates numeric layout, scaling, and reference line styling parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidPaddingFraction`] if `padding_fraction` is
    /// non-finite or outside `[0.0, 0.5)`, [`ChartsError::InvalidFiniteValue`]
    /// if `delta_scale` or `reference_x.x` is non-finite,
    /// [`ChartsError::InvalidPositiveValue`] if `delta_scale` or
    /// `label_font_size` is non-positive/non-finite, or [`ChartsError::Style`]
    /// if `reference_x.line` fails validation.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.padding_fraction.is_finite() || !(0.0..0.5).contains(&self.padding_fraction) {
            return Err(ChartsError::InvalidPaddingFraction {
                value: self.padding_fraction,
            });
        }
        if !self.delta_scale.is_finite() {
            return Err(ChartsError::InvalidFiniteValue {
                field: "delta_scale",
                value: self.delta_scale,
            });
        }
        if self.delta_scale <= 0.0 {
            let value = if self.delta_scale < 0.0 && (self.delta_scale as f32) == 0.0 {
                -f32::MIN_POSITIVE
            } else {
                self.delta_scale as f32
            };
            return Err(ChartsError::InvalidPositiveValue {
                field: "delta_scale",
                value,
            });
        }
        if !self.label_font_size.is_finite() || self.label_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "label_font_size",
                value: self.label_font_size,
            });
        }
        if let Some(ref rx) = self.reference_x {
            if !rx.x.is_finite() {
                return Err(ChartsError::InvalidFiniteValue {
                    field: "reference_x.x",
                    value: rx.x,
                });
            }
            rx.line.validate()?;
        }
        for ry in &self.reference_y {
            if !ry.y.is_finite() {
                return Err(ChartsError::InvalidFiniteValue {
                    field: "reference_y.y",
                    value: ry.y,
                });
            }
            ry.line.validate()?;
        }
        Ok(())
    }
}

/// Stateless read-only painter for term structure, yield curve, and volatility
/// smile charts.
///
/// Silently returns when `style` fails validation or when `bounds` is empty or
/// non-finite. All painting is clipped via content masks.
pub fn paint_term_structure(
    series: &[TermSeries],
    style: &TermStructureStyle,
    hover: Option<&TermHoverInfo>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_term_structure_cached(
        series,
        style,
        hover,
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

type HoverCallback = Box<dyn Fn(Option<&TermHoverInfo>) + 'static>;
type ClickCallback = Box<dyn Fn(&TermHoverInfo) + 'static>;

/// Interactive GPUI entity rendering term structures, yield curves, and IV smiles.
pub struct TermStructureChart {
    series: Rc<[TermSeries]>,
    style: Rc<TermStructureStyle>,
    slots: Rc<[CanonicalSlot]>,
    data_revision: u64,
    style_revision: u64,
    hover: Option<TermHoverInfo>,
    on_hover: Option<HoverCallback>,
    on_click: Option<ClickCallback>,
    last_layout: Rc<Cell<Option<TermLayout>>>,
    render_cache: Rc<RefCell<Option<TermRenderCache>>>,
    text_cache: Rc<ChartRenderCache>,
    #[cfg(test)]
    render_rebuild_count: Rc<Cell<usize>>,
    legend_hits: Rc<RefCell<Vec<LegendChipHit>>>,
}

/// Native GPUI events emitted by [`TermStructureChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TermStructureEvent {
    /// The hovered canonical X slot changed (`None` when leaving the plot).
    HoverChanged(Option<TermHoverInfo>),
    /// A canonical X slot inside the plot was clicked.
    Clicked(TermHoverInfo),
}

impl EventEmitter<TermStructureEvent> for TermStructureChart {}

impl TermStructureChart {
    /// Creates a new interactive [`TermStructureChart`] entity after validating
    /// `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`TermStructureStyle::validate`] fails.
    pub fn try_new(
        series: Vec<TermSeries>,
        style: TermStructureStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(series, style, cx))
    }

    /// Creates a new interactive [`TermStructureChart`] entity.
    ///
    /// Accepts any `style` without calling [`TermStructureStyle::validate`];
    /// if invalid, painting is a silent no-op without painting a background
    /// until a valid style is applied via [`Self::try_set_style`].
    pub fn new(
        series: Vec<TermSeries>,
        style: TermStructureStyle,
        _cx: &mut Context<Self>,
    ) -> Self {
        let slots: Rc<[CanonicalSlot]> = Rc::from(collect_canonical_slots(&series));
        Self {
            series: Rc::from(series),
            style: Rc::new(style),
            slots,
            data_revision: 1,
            style_revision: 1,
            hover: None,
            on_hover: None,
            on_click: None,
            last_layout: Rc::new(Cell::new(None)),
            render_cache: Rc::new(RefCell::new(None)),
            text_cache: Rc::new(ChartRenderCache::new()),
            #[cfg(test)]
            render_rebuild_count: Rc::new(Cell::new(0)),
            legend_hits: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn rebuild_slots(&mut self) {
        self.slots = Rc::from(collect_canonical_slots(&self.series));
    }

    /// Replaces the displayed series and clears any stale hover state.
    pub fn set_series(&mut self, series: Vec<TermSeries>, cx: &mut Context<Self>) {
        self.series = Rc::from(series);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        self.rebuild_slots();
        if self.hover.take().is_some() {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(TermStructureEvent::HoverChanged(None));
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
        style: TermStructureStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let layout_changed = style.x_axis_mode != self.style.x_axis_mode
            || style.show_legend != self.style.show_legend
            || style.label_font_size != self.style.label_font_size
            || style.font_family != self.style.font_family
            || style.padding_fraction != self.style.padding_fraction
            || !opt_arc_eq(&style.value_formatter, &self.style.value_formatter);
        self.style = Rc::new(style);
        self.style_revision = self.style_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        if layout_changed && self.hover.take().is_some() {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(TermStructureEvent::HoverChanged(None));
        }
        cx.notify();
        Ok(())
    }

    /// Returns the active chart style.
    #[must_use]
    pub fn style(&self) -> &TermStructureStyle {
        &self.style
    }

    /// Returns all configured series.
    #[must_use]
    pub fn series(&self) -> &[TermSeries] {
        &self.series
    }

    /// Toggles visibility for the series with matching `id`, returning `true` if found.
    pub fn toggle_series_visible(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(idx) = self.series.iter().position(|s| s.id == id) else {
            return false;
        };
        let mut next = self.series.to_vec();
        next[idx].visible = !next[idx].visible;
        self.series = Rc::from(next);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        self.rebuild_slots();
        if let Some(ref mut h) = self.hover {
            if let Some(new_idx) = slot_index_for_x(&self.slots, h.x) {
                let slot = &self.slots[new_idx];
                let changed = h.slot_index != new_idx || h.label != slot.label;
                h.slot_index = new_idx;
                h.x = slot.x;
                h.label = slot.label.clone();
                if changed {
                    if let Some(cb) = &self.on_hover {
                        cb(self.hover.as_ref());
                    }
                    cx.emit(TermStructureEvent::HoverChanged(self.hover.clone()));
                }
            } else {
                self.hover = None;
                if let Some(cb) = &self.on_hover {
                    cb(None);
                }
                cx.emit(TermStructureEvent::HoverChanged(None));
            }
        }
        cx.notify();
        true
    }

    /// Returns the currently hovered canonical slot, if any.
    #[must_use]
    pub fn hovered_slot(&self) -> Option<&TermHoverInfo> {
        self.hover.as_ref()
    }

    /// Registers a callback invoked when the hovered canonical slot changes.
    pub fn on_hover(&mut self, callback: impl Fn(Option<&TermHoverInfo>) + 'static) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback invoked when the user clicks inside the plot area.
    pub fn on_click(&mut self, callback: impl Fn(&TermHoverInfo) + 'static) -> &mut Self {
        self.on_click = Some(Box::new(callback));
        self
    }

    fn resolve_hover(&self, layout: TermLayout, abs_x: f32, abs_y: f32) -> Option<TermHoverInfo> {
        let idx = layout.nearest_slot(abs_x, &self.slots)?;
        let slot = &self.slots[idx];
        let local_x = abs_x - f32::from(layout.container.origin.x);
        let local_y = abs_y - f32::from(layout.container.origin.y);
        Some(TermHoverInfo::new(
            idx,
            slot.x,
            slot.label.clone(),
            (local_x, local_y),
        ))
    }

    fn hit_test_legend(&self, abs_x: f32, abs_y: f32) -> Option<String> {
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
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        if !layout.contains_plot(abs_x, abs_y) {
            return;
        }
        if let Some(info) = self.resolve_hover(layout, abs_x, abs_y) {
            let prev_slot = self.hover.as_ref().map(|h| h.slot_index);
            self.hover = Some(info.clone());
            if prev_slot != Some(info.slot_index) {
                if let Some(cb) = &self.on_hover {
                    cb(self.hover.as_ref());
                }
                cx.emit(TermStructureEvent::HoverChanged(self.hover.clone()));
            }
            if let Some(cb) = &self.on_click {
                cb(&info);
            }
            cx.emit(TermStructureEvent::Clicked(info));
            cx.notify();
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if !layout.contains_plot(abs_x, abs_y) {
            if self.hover.take().is_some() {
                if let Some(cb) = &self.on_hover {
                    cb(None);
                }
                cx.emit(TermStructureEvent::HoverChanged(None));
                cx.notify();
            }
            return;
        }
        let next_hover = self.resolve_hover(layout, abs_x, abs_y);
        if self.hover != next_hover {
            let prev_slot = self.hover.as_ref().map(|h| h.slot_index);
            let next_slot = next_hover.as_ref().map(|h| h.slot_index);
            self.hover = next_hover;
            if prev_slot != next_slot {
                if let Some(cb) = &self.on_hover {
                    cb(self.hover.as_ref());
                }
                cx.emit(TermStructureEvent::HoverChanged(self.hover.clone()));
            }
            cx.notify();
        }
    }

    fn handle_hover_change(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered && self.hover.take().is_some() {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(TermStructureEvent::HoverChanged(None));
            cx.notify();
        }
    }
}

impl Render for TermStructureChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let series_prepaint = Rc::clone(&self.series);
        let series_paint = Rc::clone(&self.series);
        let style_prepaint = Rc::clone(&self.style);
        let style_paint = Rc::clone(&self.style);
        let hover = self.hover.clone();
        let slots_prepaint = Rc::clone(&self.slots);
        let slots_paint = Rc::clone(&self.slots);
        let data_revision = self.data_revision;
        let style_revision = self.style_revision;
        let last_layout = Rc::clone(&self.last_layout);
        let render_cache_prepaint = Rc::clone(&self.render_cache);
        let render_cache_paint = Rc::clone(&self.render_cache);
        let text_cache_prepaint = Rc::clone(&self.text_cache);
        let text_cache_paint = Rc::clone(&self.text_cache);
        #[cfg(test)]
        let rebuild_counter = Rc::clone(&self.render_rebuild_count);
        let legend_hits = Rc::clone(&self.legend_hits);
        let weak_for_sync = cx.entity().downgrade();

        div()
            .id(("term-structure-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_change))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let prev = last_layout.get();
                        let (layout, hits) = ensure_term_frame(
                            &series_prepaint,
                            &style_prepaint,
                            &slots_prepaint,
                            render_cache_prepaint.as_ref(),
                            data_revision,
                            style_revision,
                            Some(text_cache_prepaint.as_ref()),
                            #[cfg(test)]
                            Some(&rebuild_counter),
                            bounds,
                            window,
                        );
                        last_layout.set(layout);
                        *legend_hits.borrow_mut() = hits;
                        let geom_changed = match (prev, layout) {
                            (Some(a), Some(b)) => a.container != b.container || a.plot != b.plot,
                            (Some(_), None) => true,
                            _ => false,
                        };
                        if geom_changed {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    if chart.hover.take().is_some() {
                                        if let Some(cb) = &chart.on_hover {
                                            cb(None);
                                        }
                                        cx.emit(TermStructureEvent::HoverChanged(None));
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    move |bounds, (), window, cx| {
                        paint_term_structure_from_cache(
                            &series_paint,
                            &style_paint,
                            hover.as_ref(),
                            &slots_paint,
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

    fn line(hex: u32) -> LineStyle {
        let mut l = LineStyle::default();
        l.color = Color::from_rgb_hex(hex);
        l.width = 2.0;
        l
    }

    #[test]
    fn monotone_cubic_preserves_monotonicity_and_zero_overshoot_on_step() {
        // Steep step data that classic cubic splines dramatically overshoot.
        let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let ys = [0.0, 0.0, 0.0, 10.0, 10.0, 10.0, 10.0];
        let sampled = sample_monotone_cubic(&xs, &ys, 16);
        assert_eq!(sampled.len(), xs.len() + (xs.len() - 1) * 16);

        // Strictly non-decreasing across the entire curve and bounded inside [0, 10].
        for w in sampled.windows(2) {
            assert!(w[1].0 > w[0].0, "x must strictly increase");
            assert!(
                w[1].1 >= w[0].1 - 1e-12,
                "step spline overshot downward: {w:?}"
            );
            assert!(w[1].1 >= 0.0 && w[1].1 <= 10.0);
        }

        // Exact knot interpolation.
        for (i, (&kx, &ky)) in xs.iter().zip(ys.iter()).enumerate() {
            let s = sampled[i * 17];
            assert!((s.0 - kx).abs() < 1e-12);
            assert!((s.1 - ky).abs() < 1e-12);
        }

        // Check non-monotone peak/trough data stays bounded on every single interval.
        let mx = [0.0, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0];
        let my = [5.35, 5.42, 5.28, 4.95, 4.48, 4.18, 4.24, 4.46];
        let curve = sample_monotone_cubic(&mx, &my, 12);
        for i in 0..(mx.len() - 1) {
            let lo = my[i].min(my[i + 1]);
            let hi = my[i].max(my[i + 1]);
            let seg = &curve[i * 13..=(i + 1) * 13];
            for &(sx, sy) in seg {
                assert!(
                    sy >= lo - 1e-12 && sy <= hi + 1e-12,
                    "interval {i} overshot at x={sx}: y={sy} not in [{lo}, {hi}]"
                );
            }
        }
    }

    #[test]
    fn monotone_cubic_handles_degenerate_and_dirty_inputs() {
        assert!(sample_monotone_cubic(&[], &[], 8).is_empty());
        assert!(sample_monotone_cubic(&[f64::NAN], &[1.0], 8).is_empty());
        assert_eq!(sample_monotone_cubic(&[1.0], &[4.2], 8), vec![(1.0, 4.2)]);
        assert_eq!(
            sample_monotone_cubic(&[1.0, 2.0, 3.0], &[4.0, 5.0], 8),
            sample_monotone_cubic(&[1.0, 2.0], &[4.0, 5.0], 8)
        );
        // Zero subdivisions emits knots only.
        assert_eq!(
            sample_monotone_cubic(&[3.0, 1.0, 2.0], &[6.0, 2.0, 4.0], 0),
            vec![(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]
        );
        // Duplicate X keeps last finite value, ignores NaN/Inf, never divides by zero.
        let cleaned = sample_monotone_cubic(
            &[1.0, 1.0, 2.0, f64::INFINITY, 3.0],
            &[2.0, 5.0, 5.0, 9.0, 5.0],
            4,
        );
        assert_eq!(cleaned.len(), 3 + 2 * 4);
        assert!(
            cleaned
                .iter()
                .all(|&(x, y)| x.is_finite() && y.is_finite() && (y - 5.0).abs() < 1e-12)
        );
    }

    #[test]
    fn monotone_cubic_handles_extreme_overflow_and_negative_tiny_delta_scale() {
        let extreme = sample_monotone_cubic(&[-f64::MAX, f64::MAX], &[-f64::MAX, f64::MAX], 4);
        assert_eq!(extreme.len(), 6);
        assert!(extreme.iter().all(|&(x, y)| x.is_finite() && y.is_finite()));
        assert!(
            extreme
                .windows(2)
                .all(|w| w[1].0 >= w[0].0 && w[1].1 >= w[0].1)
        );

        let err = TermStructureStyle::dark()
            .with_delta_unit("bps", -1e-50)
            .validate()
            .expect_err("tiny negative delta_scale must fail");
        match err {
            ChartsError::InvalidPositiveValue { value, .. } => {
                assert!(value < 0.0, "must preserve negative sign, got {value}");
            }
            other => panic!("unexpected error variant: {other:?}"),
        }
    }

    #[test]
    fn find_value_at_slot_matches_sort_last_wins_and_nan_rules() {
        let s = TermSeries::new(
            "dup",
            "Dup",
            vec![
                TermPoint::new(2.0, "2Y", 4.1),
                TermPoint::new(2.0, "2Y", 4.9),
                TermPoint::new(3.0, "3Y", 5.0),
                TermPoint::new(3.0, "3Y", f64::NAN),
                TermPoint::new(4.0 + 1e-11, "4Y", 6.2),
                TermPoint::new(4.0, "4Y", f64::NAN),
            ],
            line(0x58a6ff),
        );
        assert_eq!(paint::find_value_at_slot(&s, 2.0), Some(4.9));
        assert_eq!(paint::find_value_at_slot(&s, 3.0), None);
        assert_eq!(paint::find_value_at_slot(&s, 4.0), Some(6.2));
    }

    #[test]
    fn style_validate_and_partial_eq() {
        assert!(TermStructureStyle::dark().validate().is_ok());
        assert!(TermStructureStyle::light().validate().is_ok());
        assert!(
            TermStructureStyle::dark()
                .with_padding(-0.01)
                .validate()
                .is_err()
        );
        assert!(
            TermStructureStyle::dark()
                .with_padding(0.5)
                .validate()
                .is_err()
        );
        assert!(
            TermStructureStyle::dark()
                .with_padding(f64::NAN)
                .validate()
                .is_err()
        );
        assert!(
            TermStructureStyle::dark()
                .with_delta_unit("bps", 0.0)
                .validate()
                .is_err()
        );
        assert!(
            TermStructureStyle::dark()
                .with_delta_unit("bps", -10.0)
                .validate()
                .is_err()
        );
        assert!(
            TermStructureStyle::dark()
                .with_delta_unit("bps", f64::INFINITY)
                .validate()
                .is_err()
        );

        let mut bad_font = TermStructureStyle::dark();
        bad_font.label_font_size = 0.0;
        assert!(bad_font.validate().is_err());

        let bad_ref = TermReferenceX::new(f64::NAN, "ATM", line(0x58a6ff));
        assert!(
            TermStructureStyle::dark()
                .with_reference_x(Some(bad_ref))
                .validate()
                .is_err()
        );

        let fmt: ValueFormatter = std::sync::Arc::new(|v| format!("{v:.2}%"));
        let s1 = TermStructureStyle::dark().with_value_formatter(Some(std::sync::Arc::clone(&fmt)));
        let s2 = TermStructureStyle::dark().with_value_formatter(Some(fmt));
        let s3 = TermStructureStyle::dark();
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_data_and_style() {
        let ref_x = TermReferenceX::new(5800.0, "ATM 5800", line(0xe3b341));
        let style = TermStructureStyle::light()
            .with_x_axis_mode(TermXAxisMode::Proportional)
            .with_interpolation(CurveInterpolation::Linear)
            .with_reference_x(Some(ref_x))
            .with_spread_fill(0, 1)
            .with_delta_unit("vol pts", 1.0)
            .with_padding(0.15)
            .with_value_formatter(Some(std::sync::Arc::new(|v| format!("{v:.1}"))));

        let json = serde_json::to_string(&style).expect("serialize style");
        let decoded: TermStructureStyle = serde_json::from_str(&json).expect("deserialize style");
        let mut expected = style.clone();
        expected.value_formatter = None;
        assert_eq!(decoded, expected);

        let default_style: TermStructureStyle = serde_json::from_str("{}").expect("default style");
        assert_eq!(default_style, TermStructureStyle::default());

        let s = TermSeries::new(
            "today",
            "Today",
            vec![
                TermPoint::new(0.25, "3M", 5.25),
                TermPoint::new(10.0, "10Y", 4.35),
            ],
            line(0x58a6ff),
        );
        let s_json = serde_json::to_string(&s).expect("serialize series");
        let s_dec: TermSeries = serde_json::from_str(&s_json).expect("deserialize series");
        assert_eq!(s_dec, s);
    }

    type SmokeCase = (
        f32,
        f32,
        Vec<TermSeries>,
        TermStructureStyle,
        Option<TermHoverInfo>,
    );

    struct StatelessSmokeView {
        cases: Vec<SmokeCase>,
    }

    impl Render for StatelessSmokeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().flex().flex_col().size_full();
            for (w, h, series, style, hover) in self.cases.iter().cloned() {
                root = root.child(
                    div().w(px(w)).h(px(h)).child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                paint_term_structure(
                                    &series,
                                    &style,
                                    hover.as_ref(),
                                    bounds,
                                    window,
                                    cx,
                                );
                            },
                        )
                        .size_full(),
                    ),
                );
            }
            root
        }
    }

    struct HostView {
        chart: Entity<TermStructureChart>,
    }

    impl Render for HostView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn headless_stateless_paint_matrix_and_edge_cases(cx: &mut TestAppContext) {
        let s0 = TermSeries::new(
            "today",
            "Today",
            vec![
                TermPoint::new(0.25, "3M", 5.20),
                TermPoint::new(2.0, "2Y", 4.55),
                TermPoint::new(5.0, "5Y", 4.20),
                TermPoint::new(10.0, "10Y", 4.35),
                TermPoint::new(30.0, "30Y", 4.60),
            ],
            line(0x58a6ff),
        );
        let mut dashed = line(0xe3b341);
        dashed.pattern = gpui_klinechart::LinePattern::Dashed {
            dash: 4.0,
            gap: 3.0,
        };
        let s1 = TermSeries::new(
            "prev",
            "1Y Ago",
            vec![
                TermPoint::new(0.25, "3M", 4.80),
                TermPoint::new(2.0, "2Y", 4.85),
                TermPoint::new(5.0, "5Y", 4.30),
                TermPoint::new(10.0, "10Y", 4.10),
                TermPoint::new(30.0, "30Y", 4.35),
            ],
            dashed,
        );
        let hover = TermHoverInfo::new(2, 5.0, "5Y", (200.0, 100.0));
        let ref_x = TermReferenceX::new(5.0, "5Y Pivot", line(0xa371f7));

        let cases = vec![
            (360.0, 220.0, vec![], TermStructureStyle::dark(), None),
            (
                360.0,
                220.0,
                vec![TermSeries::new(
                    "one",
                    "One",
                    vec![TermPoint::new(1.0, "1Y", 4.5)],
                    line(0x58a6ff),
                )],
                TermStructureStyle::dark(),
                Some(TermHoverInfo::new(0, 1.0, "1Y", (150.0, 90.0))),
            ),
            (
                360.0,
                220.0,
                vec![s0.clone(), s1.clone()],
                TermStructureStyle::dark()
                    .with_x_axis_mode(TermXAxisMode::Categorical)
                    .with_interpolation(CurveInterpolation::MonotoneCubic)
                    .with_spread_fill(0, 1)
                    .with_reference_x(Some(ref_x.clone())),
                Some(hover.clone()),
            ),
            (
                360.0,
                220.0,
                vec![s0.clone(), s1.clone()],
                TermStructureStyle::light()
                    .with_x_axis_mode(TermXAxisMode::Proportional)
                    .with_interpolation(CurveInterpolation::Linear)
                    .with_spread_fill(0, 1)
                    .with_reference_x(Some(ref_x)),
                Some(hover),
            ),
            (
                360.0,
                220.0,
                vec![TermSeries::new(
                    "dirty",
                    "Dirty",
                    vec![
                        TermPoint::new(1.0, "1Y", 4.0),
                        TermPoint::new(2.0, "2Y", f64::NAN),
                        TermPoint::new(3.0, "3Y", 4.0),
                        TermPoint::new(3.0, "3Y", 4.0),
                    ],
                    line(0x3fb950),
                )],
                TermStructureStyle::dark(),
                None,
            ),
            (
                10.0,
                10.0,
                vec![s0.clone()],
                TermStructureStyle::dark(),
                None,
            ),
            // Narrow clamp cutoff edge (128..160px) and short-plot large-font Y ticks.
            (
                140.0,
                160.0,
                vec![s0.clone()],
                TermStructureStyle::dark(),
                None,
            ),
            (
                220.0,
                40.0,
                vec![s0],
                {
                    let mut large = TermStructureStyle::dark();
                    large.label_font_size = 28.0;
                    large
                },
                None,
            ),
            (0.0, 0.0, vec![], TermStructureStyle::dark(), None),
            (
                320.0,
                200.0,
                vec![s1],
                TermStructureStyle::dark().with_padding(0.8),
                None,
            ),
        ];

        let window = cx.open_window(size(px(400.0), px(1800.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw stateless term structure matrix");
    }

    #[gpui_kit::test]
    fn headless_entity_hover_click_and_legend_toggle(cx: &mut TestAppContext) {
        let s0 = TermSeries::new(
            "today",
            "Today",
            vec![
                TermPoint::new(0.25, "3M", 5.20),
                TermPoint::new(2.0, "2Y", 4.50),
                TermPoint::new(10.0, "10Y", 4.35),
            ],
            line(0x58a6ff),
        );
        let s1 = TermSeries::new(
            "year",
            "1Y Ago",
            vec![
                TermPoint::new(0.25, "3M", 4.90),
                TermPoint::new(2.0, "2Y", 4.80),
                TermPoint::new(10.0, "10Y", 4.10),
            ],
            line(0xf0883e),
        );

        let hovered = Rc::new(RefCell::new(None::<TermHoverInfo>));
        let hovered_cb = Rc::clone(&hovered);
        let clicked = Rc::new(RefCell::new(None::<TermHoverInfo>));
        let clicked_cb = Rc::clone(&clicked);
        let chart_slot: Rc<RefCell<Option<Entity<TermStructureChart>>>> =
            Rc::new(RefCell::new(None));
        let chart_slot_init = Rc::clone(&chart_slot);

        let window = cx.open_window(size(px(720.0), px(380.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = TermStructureChart::new(
                    vec![s0, s1],
                    TermStructureStyle::dark().with_spread_fill(0, 1),
                    cx,
                );
                c.on_hover(move |info| {
                    *hovered_cb.borrow_mut() = info.cloned();
                });
                c.on_click(move |info| {
                    *clicked_cb.borrow_mut() = Some(info.clone());
                });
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
        let builds_after_init = chart.read_with(cx, |c, _| c.render_rebuild_count.get());
        assert_eq!(builds_after_init, 1);

        cx.update_window(window.into(), |_, window, cx| {
            // Repeated hover sweeps reuse cached sampled spline runs and layout.
            window.pointer_move(point(px(120.0), px(180.0)), None, cx);
            window.render_frame(cx);
            let mid = point(px(330.0), px(180.0));
            window.pointer_move(mid, None, cx);
            window.render_frame(cx);
            let h_snap = hovered.borrow().clone();
            assert_eq!(h_snap.as_ref().map(|h| h.label.as_str()), Some("2Y"));
            assert_eq!(
                chart.read(cx).render_rebuild_count.get(),
                builds_after_init,
                "hover sweeps must not rebuild sampled spline runs or layout"
            );

            // Click fires on_click callback with the snapped slot.
            window.pointer_down(mid, MouseButton::Left, cx);
            window.pointer_up(mid, MouseButton::Left, cx);
            window.render_frame(cx);
            let c_snap = clicked.borrow().clone();
            assert_eq!(c_snap.as_ref().map(|h| h.label.as_str()), Some("2Y"));

            // Toggle visibility via API and validate atomic error rejection.
            let toggled = chart.update(cx, |c, cx| c.toggle_series_visible("year", cx));
            assert!(toggled);
            let bad = chart.update(cx, |c, cx| {
                c.try_set_style(TermStructureStyle::dark().with_delta_unit("bps", -1.0), cx)
            });
            assert!(bad.is_err());
            assert_eq!(chart.read(cx).style().delta_scale, 100.0);

            // Toggle first legend chip directly by clicking inside its recorded bounds.
            let chip_center = chart.read(cx).legend_hits.borrow()[0].bounds.center();
            window.pointer_down(chip_center, MouseButton::Left, cx);
            window.pointer_up(chip_center, MouseButton::Left, cx);
            window.render_frame(cx);
            assert!(!chart.read(cx).series()[0].visible);

            // Moving outside plot clears hover.
            window.pointer_move(point(px(710.0), px(370.0)), None, cx);
            window.render_frame(cx);
            assert!(hovered.borrow().is_none());
        })
        .expect("interactive assertions");
    }

    #[gpui_kit::test]
    fn headless_toggle_series_visible_re_resolves_hover_by_x(cx: &mut TestAppContext) {
        let s0 = TermSeries::new(
            "a",
            "Series A",
            vec![
                TermPoint::new(1.0, "1Y", 4.0),
                TermPoint::new(2.0, "2Y", 4.2),
                TermPoint::new(3.0, "3Y", 4.4),
            ],
            line(0x58a6ff),
        );
        let s1 = TermSeries::new(
            "b",
            "Series B",
            vec![
                TermPoint::new(2.0, "2Y", 4.5),
                TermPoint::new(3.0, "3Y", 4.7),
            ],
            line(0xf0883e),
        );

        let hover_log = Rc::new(RefCell::new(Vec::<Option<(usize, String)>>::new()));
        let hover_cb = Rc::clone(&hover_log);
        let chart_slot: Rc<RefCell<Option<Entity<TermStructureChart>>>> =
            Rc::new(RefCell::new(None));
        let chart_slot_init = Rc::clone(&chart_slot);

        let window = cx.open_window(size(px(640.0), px(360.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = TermStructureChart::new(vec![s0, s1], TermStructureStyle::dark(), cx);
                c.on_hover(move |info| {
                    hover_cb
                        .borrow_mut()
                        .push(info.map(|h| (h.slot_index, h.label.clone())));
                });
                c
            });
            *chart_slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = chart_slot.borrow().clone().expect("chart entity");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            // Hover middle slot ("2Y", index 1).
            window.pointer_move(point(px(300.0), px(180.0)), None, cx);
            window.render_frame(cx);
            assert_eq!(
                chart
                    .read(cx)
                    .hovered_slot()
                    .map(|h| (h.slot_index, h.label.as_str())),
                Some((1, "2Y"))
            );

            // Hiding Series A removes slot "1Y", shifting "2Y" from index 1 -> index 0.
            hover_log.borrow_mut().clear();
            chart.update(cx, |c, cx| {
                assert!(c.toggle_series_visible("a", cx));
            });
            assert_eq!(
                chart
                    .read(cx)
                    .hovered_slot()
                    .map(|h| (h.slot_index, h.label.as_str())),
                Some((0, "2Y"))
            );
            assert_eq!(hover_log.borrow().last(), Some(&Some((0, "2Y".to_owned()))));

            // Hiding Series B removes all remaining slots, clearing hover.
            hover_log.borrow_mut().clear();
            chart.update(cx, |c, cx| {
                assert!(c.toggle_series_visible("b", cx));
            });
            assert!(chart.read(cx).hovered_slot().is_none());
            assert_eq!(hover_log.borrow().last(), Some(&None));
        })
        .expect("toggle hover re-resolution assertions");
    }

    #[gpui_kit::test]
    fn heterogeneous_knot_sets_interpolate_hover_in_categorical_and_proportional_modes(
        cx: &mut TestAppContext,
    ) {
        let s_a = TermSeries::new(
            "a",
            "Series A",
            vec![
                TermPoint::new(0.0, "0", 4.0),
                TermPoint::new(1.0, "1", 5.0),
                TermPoint::new(4.0, "4", 8.0),
            ],
            line(0x58a6ff),
        );
        // Series B omits slot 1 (x = 1.0).
        let s_b = TermSeries::new(
            "b",
            "Series B",
            vec![TermPoint::new(0.0, "0", 2.0), TermPoint::new(4.0, "4", 6.0)],
            line(0xf0883e),
        );
        let series = vec![s_a, s_b];

        // Categorical: slots are u = 0, 1, 2 -> Series B spans [0, 2], midpoint at u = 1 is 4.0.
        let cat_style = TermStructureStyle::dark()
            .with_x_axis_mode(TermXAxisMode::Categorical)
            .with_interpolation(CurveInterpolation::Linear)
            .with_spread_fill(0, 1);
        let cat_vals = paint::sample_series_at_slot_for_test(&series, &cat_style, 1);
        assert_eq!(cat_vals.len(), 2);
        assert!((cat_vals[0].unwrap() - 5.0).abs() < 1e-9);
        assert!((cat_vals[1].unwrap() - 4.0).abs() < 1e-9);
        assert!(((cat_vals[0].unwrap() - cat_vals[1].unwrap()) - 1.0).abs() < 1e-9);

        // Proportional: x = 0, 1, 4 -> Series B spans [0, 4], linear value at x = 1 is 3.0.
        let prop_style = TermStructureStyle::dark()
            .with_x_axis_mode(TermXAxisMode::Proportional)
            .with_interpolation(CurveInterpolation::Linear)
            .with_spread_fill(0, 1);
        let prop_vals = paint::sample_series_at_slot_for_test(&series, &prop_style, 1);
        assert_eq!(prop_vals.len(), 2);
        assert!((prop_vals[0].unwrap() - 5.0).abs() < 1e-9);
        assert!((prop_vals[1].unwrap() - 3.0).abs() < 1e-9);
        assert!(((prop_vals[0].unwrap() - prop_vals[1].unwrap()) - 2.0).abs() < 1e-9);

        // MonotoneCubic also produces finite interpolated values for Series B at intermediate slot 1.
        let cubic_style = TermStructureStyle::dark()
            .with_x_axis_mode(TermXAxisMode::Proportional)
            .with_interpolation(CurveInterpolation::MonotoneCubic)
            .with_spread_fill(0, 1);
        let cubic_vals = paint::sample_series_at_slot_for_test(&series, &cubic_style, 1);
        assert!((cubic_vals[1].unwrap() - 3.0).abs() < 1e-6);

        // Smoke paint both modes while hovering intermediate slot 1.
        let hover = TermHoverInfo::new(1, 1.0, "1", (160.0, 120.0));
        let cases = vec![
            (360.0, 220.0, series.clone(), cat_style, Some(hover.clone())),
            (360.0, 220.0, series, prop_style, Some(hover)),
        ];
        let window = cx.open_window(size(px(400.0), px(500.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw heterogeneous knot hover");
    }

    #[gpui_kit::test]
    fn historical_band_fill_paints_normal_crossing_and_hidden_series(cx: &mut TestAppContext) {
        let s_cur = TermSeries::new(
            "cur",
            "Current IV",
            vec![
                TermPoint::new(1.0, "30D", 20.0),
                TermPoint::new(2.0, "60D", 18.5),
                TermPoint::new(3.0, "90D", 19.2),
            ],
            line(0x58a6ff),
        );
        let s_lo = TermSeries::new(
            "lo",
            "52W Low",
            vec![
                TermPoint::new(1.0, "30D", 15.0),
                TermPoint::new(2.0, "60D", 16.0),
                TermPoint::new(3.0, "90D", 21.0), // intentionally crosses above s_hi at 90D
            ],
            line(0x6e7681),
        )
        .with_markers(false);
        let s_hi = TermSeries::new(
            "hi",
            "52W High",
            vec![
                TermPoint::new(1.0, "30D", 28.0),
                TermPoint::new(2.0, "60D", 26.0),
                TermPoint::new(3.0, "90D", 19.0),
            ],
            line(0x6e7681),
        )
        .with_markers(false);

        let style = TermStructureStyle::dark().with_band_fill(
            1,
            2,
            Color::from_rgb_hex(0x58a6ff).with_alpha(36),
            "52W Range",
        );
        assert!(style.validate().is_ok());
        assert_eq!(style.band_fills.len(), 1);

        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&style).expect("serialize band style");
            let decoded: TermStructureStyle =
                serde_json::from_str(&json).expect("deserialize band style");
            assert_eq!(decoded.band_fills, style.band_fills);
        }

        let mut hidden_series = vec![s_cur.clone(), s_lo.clone(), s_hi.clone()];
        hidden_series[1].visible = false;
        let hover = TermHoverInfo::new(1, 2.0, "60D", (180.0, 110.0));
        let cases = vec![
            (
                360.0,
                220.0,
                vec![s_cur, s_lo, s_hi],
                style.clone(),
                Some(hover.clone()),
            ),
            (360.0, 220.0, hidden_series, style, Some(hover)),
        ];
        let window = cx.open_window(size(px(400.0), px(500.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw historical band fills");
    }
}
