//! Stateless transparent sparkline chart element and canvas painter.
//!
//! Designed for watchlists, tables, and dense tiles: painting never draws a
//! background fill or border, and default area presets fade to alpha `0` so
//! alternating zebra and hover row backgrounds blend without tint artifacts.

use std::ops::Range;

use gpui_kit::base::plot::{PathCaches, ShapeKey};
use gpui_kit::{
    Bounds, ContentMask, Corners, ElementId, IntoElement, Path, PathBuilder, Pixels, Styled as _,
    Window, canvas, fill, linear_color_stop, linear_gradient, point, px, size,
};
use gpui_klinechart::core::{ValueConstraint, fitted_value_range};
use gpui_klinechart::{Color, LinePattern, LineStyle, LineType, TrendPalette};

use crate::ChartsError;
use crate::render_util::{
    color_to_hsla, for_each_lttb_point, make_line, paint_horizontal_line, resolve_dash_array,
};

const DEFAULT_LINE_WIDTH: f32 = 1.5;
const DEFAULT_FILL_TOP_ALPHA: u8 = 72;
const DEFAULT_FILL_BOTTOM_ALPHA: u8 = 0;
const DEFAULT_PADDING_FRACTION: f64 = 0.08;
const DEFAULT_DOWNSAMPLE_SPACING_PX: f32 = 2.5;

/// Downsampling strategy applied per contiguous finite run when painting a
/// sparkline.
///
/// The default [`Self::Lttb`] mode targets roughly one real data vertex per
/// `2.5` logical pixels, matching compact broker watchlist sparklines even when
/// hundreds of intraday samples are supplied.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SparklineDownsample {
    /// Draws every finite point verbatim with no aggregation.
    None,
    /// Trend-preserving Largest-Triangle-Three-Buckets (LTTB) downsampling
    /// targeting at least `min_spacing_px` logical pixels between vertices
    /// (default: `2.5`).
    Lttb {
        /// Minimum horizontal logical-pixel spacing between sampled vertices
        /// (must be finite and `> 0.0`).
        min_spacing_px: f32,
    },
    /// Strict per-bucket min/max envelope (`first`, `min`, `max`, `last`)
    /// preserving every vertical spike inside each `bucket_px` slice.
    MinMax {
        /// Horizontal logical-pixel width of each envelope bucket
        /// (must be finite and `> 0.0`).
        bucket_px: f32,
    },
}

impl Default for SparklineDownsample {
    fn default() -> Self {
        Self::Lttb {
            min_spacing_px: DEFAULT_DOWNSAMPLE_SPACING_PX,
        }
    }
}

/// Styling and layout configuration for [`Sparkline`] and [`paint_sparkline`].
///
/// Area presets intentionally default [`Self::fill_bottom_color`] to alpha `0`
/// so sparklines sit cleanly on arbitrary row backgrounds (zebra striping,
/// hover highlights, light/dark themes) with zero rectangular tint.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct SparklineStyle {
    /// Stroke style for the sparkline curve.
    pub line: LineStyle,
    /// Optional top stop color of the vertical gradient fill beneath the curve.
    pub fill_top_color: Option<Color>,
    /// Optional bottom stop color of the vertical gradient fill beneath the curve.
    pub fill_bottom_color: Option<Color>,
    /// Symmetric vertical padding fraction in `[0.0, 0.5)` applied when
    /// [`Self::value_range`] is `None`.
    pub padding_fraction: f64,
    /// Optional explicit vertical range `(min, max)` with `min < max`.
    pub value_range: Option<(f64, f64)>,
    /// Optional horizontal reference line `(value, style)` (e.g. previous close).
    pub reference_line: Option<(f64, LineStyle)>,
    /// Optional total horizontal slot count (`>= 1`) for right-side whitespace
    /// in partially completed intraday sessions. Clamped up to `values.len()`
    /// if smaller than the data slice.
    pub total_slots: Option<usize>,
    /// Visual downsampling strategy applied per contiguous finite run.
    pub downsample: SparklineDownsample,
    /// When `true`, draws a crisp circular marker at the final finite sample.
    pub show_last_dot: bool,
}

impl Default for SparklineStyle {
    fn default() -> Self {
        Self::area(TrendPalette::green_up_dark().up)
    }
}

impl SparklineStyle {
    /// Creates an area sparkline style with a vertical gradient fading from
    /// alpha `72` to `0`.
    #[must_use]
    pub fn area(color: Color) -> Self {
        Self {
            line: default_line(color),
            fill_top_color: Some(color.with_alpha(DEFAULT_FILL_TOP_ALPHA)),
            fill_bottom_color: Some(color.with_alpha(DEFAULT_FILL_BOTTOM_ALPHA)),
            padding_fraction: DEFAULT_PADDING_FRACTION,
            value_range: None,
            reference_line: None,
            total_slots: None,
            downsample: SparklineDownsample::default(),
            show_last_dot: false,
        }
    }

    /// Creates an area sparkline colored by `delta` via [`TrendPalette::for_change`].
    #[must_use]
    pub fn area_for_change(delta: f64, palette: TrendPalette) -> Self {
        Self::area(palette.for_change(delta))
    }

    /// Creates a stroke-only sparkline style with no gradient fill.
    #[must_use]
    pub fn line(color: Color) -> Self {
        Self {
            line: default_line(color),
            fill_top_color: None,
            fill_bottom_color: None,
            padding_fraction: DEFAULT_PADDING_FRACTION,
            value_range: None,
            reference_line: None,
            total_slots: None,
            downsample: SparklineDownsample::default(),
            show_last_dot: false,
        }
    }

    /// Creates a stroke-only sparkline colored by `delta` via [`TrendPalette::for_change`].
    #[must_use]
    pub fn line_for_change(delta: f64, palette: TrendPalette) -> Self {
        Self::line(palette.for_change(delta))
    }

    /// Sets [`LineStyle::width`] on the curve stroke.
    #[must_use]
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.line.width = width;
        self
    }

    /// Sets the vertical gradient fill stop alphas, preserving existing RGB
    /// channels when set or falling back to [`Self::line`]'s color.
    #[must_use]
    pub fn with_fill_alpha(mut self, top: u8, bottom: u8) -> Self {
        let top_rgb = self.fill_top_color.unwrap_or(self.line.color);
        let bottom_rgb = self.fill_bottom_color.unwrap_or(self.line.color);
        self.fill_top_color = Some(top_rgb.with_alpha(top));
        self.fill_bottom_color = Some(bottom_rgb.with_alpha(bottom));
        self
    }

    /// Sets explicit top and bottom colors for the vertical gradient fill.
    #[must_use]
    pub fn with_fill_colors(mut self, top: Color, bottom: Color) -> Self {
        self.fill_top_color = Some(top);
        self.fill_bottom_color = Some(bottom);
        self
    }

    /// Removes the gradient fill, leaving only the curve stroke.
    #[must_use]
    pub fn without_fill(mut self) -> Self {
        self.fill_top_color = None;
        self.fill_bottom_color = None;
        self
    }

    /// Sets [`Self::padding_fraction`].
    #[must_use]
    pub fn with_padding(mut self, fraction: f64) -> Self {
        self.padding_fraction = fraction;
        self
    }

    /// Sets an explicit vertical range `(min, max)`.
    #[must_use]
    pub fn with_value_range(mut self, min: f64, max: f64) -> Self {
        self.value_range = Some((min, max));
        self
    }

    /// Sets an optional horizontal reference line at `value` using `line`.
    #[must_use]
    pub fn with_reference_line(mut self, value: f64, line: LineStyle) -> Self {
        self.reference_line = Some((value, line));
        self
    }

    /// Sets [`Self::total_slots`] for fixed-width session progress rendering.
    #[must_use]
    pub fn with_total_slots(mut self, slots: usize) -> Self {
        self.total_slots = Some(slots);
        self
    }

    /// Sets [`Self::downsample`] strategy for dense series aggregation.
    #[must_use]
    pub const fn with_downsample(mut self, downsample: SparklineDownsample) -> Self {
        self.downsample = downsample;
        self
    }

    /// Sets [`Self::show_last_dot`] to render a terminal dot at the last finite sample.
    #[must_use]
    pub const fn with_show_last_dot(mut self, show: bool) -> Self {
        self.show_last_dot = show;
        self
    }

    /// Validates all numeric style fields and nested [`LineStyle`]s.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if line styling, padding fraction, explicit
    /// value range, reference line, slot count, or downsampling config is
    /// invalid.
    pub fn validate(&self) -> Result<(), ChartsError> {
        self.line.validate()?;
        if !self.padding_fraction.is_finite() || !(0.0..0.5).contains(&self.padding_fraction) {
            return Err(ChartsError::InvalidPaddingFraction {
                value: self.padding_fraction,
            });
        }
        if let Some((min, max)) = self.value_range
            && (!min.is_finite() || !max.is_finite() || min >= max)
        {
            return Err(ChartsError::InvalidValueRange { min, max });
        }
        if let Some((value, ref line)) = self.reference_line {
            if !value.is_finite() {
                return Err(ChartsError::InvalidFiniteValue {
                    field: "reference_line_value",
                    value,
                });
            }
            line.validate()?;
        }
        if let Some(slots) = self.total_slots
            && slots == 0
        {
            return Err(ChartsError::InvalidTotalSlots { slots });
        }
        match self.downsample {
            SparklineDownsample::None => {}
            SparklineDownsample::Lttb { min_spacing_px } => {
                if !min_spacing_px.is_finite() || min_spacing_px <= 0.0 {
                    return Err(ChartsError::InvalidPositiveValue {
                        field: "downsample_min_spacing_px",
                        value: min_spacing_px,
                    });
                }
            }
            SparklineDownsample::MinMax { bucket_px } => {
                if !bucket_px.is_finite() || bucket_px <= 0.0 {
                    return Err(ChartsError::InvalidPositiveValue {
                        field: "downsample_bucket_px",
                        value: bucket_px,
                    });
                }
            }
        }
        Ok(())
    }
}

fn default_line(color: Color) -> LineStyle {
    make_line(color, DEFAULT_LINE_WIDTH, LinePattern::Solid)
}

#[inline]
fn vertical_inset(line_width: f32, height: f64) -> f64 {
    (f64::from(line_width) * 0.5).ceil().min(height * 0.25)
}

#[inline]
fn slot_denom(len: usize, total_slots: Option<usize>) -> (usize, f64) {
    let slot_count = total_slots.map_or(len, |slots| slots.max(len));
    let denom = slot_count.saturating_sub(1).max(1) as f64;
    (slot_count, denom)
}

fn resolve_vertical_range(values: &[f64], style: &SparklineStyle) -> Option<(f64, f64)> {
    if let Some((min, max)) = style.value_range {
        return (min.is_finite() && max.is_finite() && min < max).then_some((min, max));
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for &value in values {
        if value.is_finite() {
            min = min.min(value);
            max = max.max(value);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    let baseline = style.reference_line.map(|(value, _)| value);
    fitted_value_range(
        min,
        max,
        baseline,
        style.padding_fraction,
        ValueConstraint::Any,
    )
}

fn for_each_finite_run(values: &[f64], mut visit: impl FnMut(Range<usize>)) {
    let mut start: Option<usize> = None;
    for (idx, &value) in values.iter().enumerate() {
        if value.is_finite() {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(run_start) = start.take() {
            visit(run_start..idx);
        }
    }
    if let Some(run_start) = start {
        visit(run_start..values.len());
    }
}

fn envelope_points(
    first: (usize, f64),
    min: (usize, f64),
    max: (usize, f64),
    last: (usize, f64),
) -> ([(usize, f64); 4], usize) {
    let ordered = if min.0 <= max.0 {
        [first, min, max, last]
    } else {
        [first, max, min, last]
    };
    let mut out = [(0usize, 0.0_f64); 4];
    let mut count = 0usize;
    for pt in ordered {
        if count == 0 || out[count - 1].0 != pt.0 {
            out[count] = pt;
            count += 1;
        }
    }
    (out, count)
}

fn emit_run_verbatim(values: &[f64], run: Range<usize>, mut visit: impl FnMut(usize, f64)) {
    for (idx, &value) in values[run.clone()].iter().enumerate() {
        visit(run.start + idx, value);
    }
}

fn for_each_run_point(
    values: &[f64],
    run: Range<usize>,
    denom: f64,
    width: f64,
    downsample: SparklineDownsample,
    mut visit: impl FnMut(usize, f64),
) {
    let run_len = run.len();
    if run_len <= 2 || width < 1.0 || matches!(downsample, SparklineDownsample::None) {
        emit_run_verbatim(values, run, visit);
        return;
    }

    let run_px = ((run_len - 1) as f64 / denom) * width;
    match downsample {
        SparklineDownsample::None => emit_run_verbatim(values, run, visit),
        SparklineDownsample::Lttb { min_spacing_px } => {
            let spacing = f64::from(min_spacing_px);
            if !spacing.is_finite() || spacing <= 0.0 || !run_px.is_finite() {
                emit_run_verbatim(values, run, visit);
                return;
            }
            let raw_buckets = run_px / spacing;
            if !raw_buckets.is_finite() || raw_buckets + 1.0 >= run_len as f64 {
                emit_run_verbatim(values, run, visit);
                return;
            }
            let target = (raw_buckets.floor() as usize).saturating_add(1).max(2);
            for_each_lttb_point(values, run, target, visit);
        }
        SparklineDownsample::MinMax { bucket_px } => {
            let bw = f64::from(bucket_px);
            if !bw.is_finite() || bw <= 0.0 || !run_px.is_finite() {
                emit_run_verbatim(values, run, visit);
                return;
            }
            let bucket_count = (run_px / bw).floor().max(1.0);
            if !bucket_count.is_finite() || bucket_count * 2.0 >= run_len as f64 {
                emit_run_verbatim(values, run, visit);
                return;
            }

            let mut current_col = usize::MAX;
            let mut has_value = false;
            let mut first = (0usize, 0.0_f64);
            let mut min = (0usize, 0.0_f64);
            let mut max = (0usize, 0.0_f64);
            let mut last = (0usize, 0.0_f64);

            for (offset, &value) in values[run.clone()].iter().enumerate() {
                let idx = run.start + offset;
                let col = (((idx as f64 / denom) * width) / bw).floor().max(0.0) as usize;
                if col != current_col {
                    if has_value {
                        let (pts, count) = envelope_points(first, min, max, last);
                        for &(p_idx, p_val) in &pts[..count] {
                            visit(p_idx, p_val);
                        }
                    }
                    current_col = col;
                    has_value = true;
                    first = (idx, value);
                    min = (idx, value);
                    max = (idx, value);
                    last = (idx, value);
                } else {
                    last = (idx, value);
                    if value < min.1 {
                        min = (idx, value);
                    }
                    if value > max.1 {
                        max = (idx, value);
                    }
                }
            }
            if has_value {
                let (pts, count) = envelope_points(first, min, max, last);
                for &(p_idx, p_val) in &pts[..count] {
                    visit(p_idx, p_val);
                }
            }
        }
    }
}

fn estimate_curve_span(
    values: &[f64],
    denom: f64,
    width: f64,
    downsample: SparklineDownsample,
    map_x: impl Fn(usize) -> f64,
    map_y: impl Fn(f64) -> f64,
    is_step: bool,
) -> f64 {
    let mut total = 0.0_f64;
    for_each_finite_run(values, |run| {
        if run.len() < 2 {
            return;
        }
        let mut prev: Option<(f64, f64)> = None;
        for_each_run_point(values, run, denom, width, downsample, |idx, value| {
            let x = map_x(idx);
            let y = map_y(value);
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            if let Some((px_val, py_val)) = prev {
                let dx = (x - px_val).abs();
                let dy = (y - py_val).abs();
                total += if is_step { dx + dy } else { dx.hypot(dy) };
            }
            prev = Some((x, y));
        });
    });
    total
}

#[inline]
fn norm_f64_bits(v: f64) -> u64 {
    if v.is_nan() {
        f64::NAN.to_bits()
    } else if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

fn sparkline_shape_key(
    kind_tag: u8,
    values: &[f64],
    style: &SparklineStyle,
    bounds: Bounds<Pixels>,
) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut h = DefaultHasher::new();
    kind_tag.hash(&mut h);
    f32::from(bounds.size.width).to_bits().hash(&mut h);
    f32::from(bounds.size.height).to_bits().hash(&mut h);
    values.len().hash(&mut h);
    for &v in values {
        norm_f64_bits(v).hash(&mut h);
    }
    style.line.width.to_bits().hash(&mut h);
    match style.line.line_type {
        LineType::Simple => 0u8.hash(&mut h),
        LineType::Step => 1u8.hash(&mut h),
        _ => 2u8.hash(&mut h),
    }
    match style.line.pattern {
        LinePattern::Solid => 0u8.hash(&mut h),
        LinePattern::Dashed { dash, gap } => {
            1u8.hash(&mut h);
            dash.to_bits().hash(&mut h);
            gap.to_bits().hash(&mut h);
        }
        _ => 2u8.hash(&mut h),
    }
    norm_f64_bits(style.padding_fraction).hash(&mut h);
    style
        .value_range
        .map(|(lo, hi)| (norm_f64_bits(lo), norm_f64_bits(hi)))
        .hash(&mut h);
    style
        .reference_line
        .as_ref()
        .map(|(v, _)| norm_f64_bits(*v))
        .hash(&mut h);
    style.total_slots.hash(&mut h);
    match style.downsample {
        SparklineDownsample::None => 0u8.hash(&mut h),
        SparklineDownsample::Lttb { min_spacing_px } => {
            1u8.hash(&mut h);
            min_spacing_px.to_bits().hash(&mut h);
        }
        SparklineDownsample::MinMax { bucket_px } => {
            2u8.hash(&mut h);
            bucket_px.to_bits().hash(&mut h);
        }
    }
    ShapeKey::new(h.finish())
        .f32(f32::from(bounds.size.width))
        .f32(f32::from(bounds.size.height))
        .finish()
}

/// Paints a transparent sparkline directly into `bounds` using GPUI's window
/// canvas primitives.
///
/// Paint never panics and silently returns when `style` fails validation or
/// when `bounds` is non-finite or empty. All output is masked to `bounds`, and
/// no background or border is painted.
pub fn paint_sparkline(
    values: &[f64],
    style: &SparklineStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    paint_sparkline_inner(values, style, bounds, None, window);
}

#[allow(clippy::too_many_arguments)]
fn build_fill_path(
    values: &[f64],
    style: &SparklineStyle,
    denom: f64,
    width: f64,
    bottom_y: f64,
    is_step: bool,
    map_x: impl Fn(usize) -> f64,
    map_y: impl Fn(f64) -> f64,
) -> Option<Path> {
    let mut fill_builder = PathBuilder::fill();
    let mut has_polygon = false;
    for_each_finite_run(values, |run| {
        if run.len() < 2 {
            return;
        }
        let mut run_points = 0usize;
        let mut prev_y = 0.0_f64;
        let mut last_x = 0.0_f64;
        let mut first_pt: Option<(f64, f64)> = None;
        for_each_run_point(values, run, denom, width, style.downsample, |idx, value| {
            let x = map_x(idx);
            let y = map_y(value);
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            if run_points == 0 {
                first_pt = Some((x, y));
            } else {
                if run_points == 1
                    && let Some((fx, fy)) = first_pt
                {
                    fill_builder.move_to(point(px(fx as f32), px(bottom_y as f32)));
                    fill_builder.line_to(point(px(fx as f32), px(fy as f32)));
                }
                if is_step {
                    fill_builder.line_to(point(px(x as f32), px(prev_y as f32)));
                }
                fill_builder.line_to(point(px(x as f32), px(y as f32)));
            }
            prev_y = y;
            last_x = x;
            run_points += 1;
        });
        if run_points >= 2 {
            fill_builder.line_to(point(px(last_x as f32), px(bottom_y as f32)));
            fill_builder.close();
            has_polygon = true;
        }
    });
    has_polygon.then(|| fill_builder.build().ok()).flatten()
}

#[allow(clippy::too_many_arguments)]
fn build_stroke_path(
    values: &[f64],
    style: &SparklineStyle,
    denom: f64,
    width: f64,
    is_step: bool,
    map_x: impl Fn(usize) -> f64,
    map_y: impl Fn(f64) -> f64,
) -> Option<Path> {
    let mut stroke_builder = PathBuilder::stroke(px(style.line.width));
    if matches!(style.line.pattern, LinePattern::Dashed { .. }) {
        let curve_span = estimate_curve_span(
            values,
            denom,
            width,
            style.downsample,
            &map_x,
            &map_y,
            is_step,
        );
        if let Some((dash, gap)) = resolve_dash_array(style.line.pattern, curve_span) {
            stroke_builder = stroke_builder.dash_array(&[px(dash), px(gap)]);
        }
    }
    let mut has_stroke = false;
    for_each_finite_run(values, |run| {
        if run.len() < 2 {
            return;
        }
        let mut run_points = 0usize;
        let mut prev_y = 0.0_f64;
        for_each_run_point(values, run, denom, width, style.downsample, |idx, value| {
            let x = map_x(idx);
            let y = map_y(value);
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            if run_points == 0 {
                stroke_builder.move_to(point(px(x as f32), px(y as f32)));
            } else {
                if is_step {
                    stroke_builder.line_to(point(px(x as f32), px(prev_y as f32)));
                }
                stroke_builder.line_to(point(px(x as f32), px(y as f32)));
                has_stroke = true;
            }
            prev_y = y;
            run_points += 1;
        });
    });
    has_stroke.then(|| stroke_builder.build().ok()).flatten()
}

fn paint_sparkline_inner(
    values: &[f64],
    style: &SparklineStyle,
    bounds: Bounds<Pixels>,
    mut path_caches: Option<&mut PathCaches>,
    window: &mut Window,
) {
    if style.validate().is_err() {
        return;
    }
    let x0 = f32::from(bounds.origin.x) as f64;
    let y0 = f32::from(bounds.origin.y) as f64;
    let width = f32::from(bounds.size.width) as f64;
    let height = f32::from(bounds.size.height) as f64;
    if !x0.is_finite()
        || !y0.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return;
    }

    let Some((min_val, max_val)) = resolve_vertical_range(values, style) else {
        return;
    };
    let span = max_val - min_val;
    if !span.is_finite() || span <= 0.0 {
        return;
    }

    let inset = vertical_inset(style.line.width, height);
    let usable_h = (height - inset * 2.0).max(0.0);
    let bottom_y = y0 + height;
    let (slot_count, denom) = slot_denom(values.len(), style.total_slots);
    let map_x = |idx: usize| -> f64 {
        if slot_count <= 1 {
            x0 + width * 0.5
        } else {
            x0 + (idx as f64 / denom) * width
        }
    };
    let map_y = |value: f64| -> f64 { y0 + inset + ((max_val - value) / span) * usable_h };
    let is_step = style.line.line_type == LineType::Step;

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        // 1. Gradient fill polygons (runs with >= 2 points only).
        if let (Some(top), Some(bottom)) = (style.fill_top_color, style.fill_bottom_color)
            && (top.a() > 0 || bottom.a() > 0)
            && values.len() >= 2
        {
            let fill_path = if let Some(caches) = path_caches.as_deref_mut() {
                let (fill_cache, _) = caches.slot_pair(0);
                let key = sparkline_shape_key(0, values, style, bounds);
                fill_cache.get(key, bounds.origin, || {
                    build_fill_path(values, style, denom, width, bottom_y, is_step, map_x, map_y)
                })
            } else {
                build_fill_path(values, style, denom, width, bottom_y, is_step, map_x, map_y)
            };
            if let Some(path) = fill_path {
                let gradient = linear_gradient(
                    180.0,
                    linear_color_stop(color_to_hsla(top), 0.0),
                    linear_color_stop(color_to_hsla(bottom), 1.0),
                );
                window.paint_path(path, gradient);
            }
        }

        // 2. Optional horizontal reference line clipped vertically to bounds.
        if let Some((ref_val, ref ref_line)) = style.reference_line {
            let ref_y = map_y(ref_val);
            if ref_y.is_finite() && ref_y >= y0 && ref_y <= bottom_y {
                paint_horizontal_line(window, x0, x0 + width, ref_y, ref_line);
            }
        }

        if values.is_empty() {
            return;
        }

        // 3. Curve stroke and crisp dots for isolated single-point runs.
        let stroke_color = color_to_hsla(style.line.color);
        let dot_diameter = (style.line.width * 2.0)
            .max(3.0)
            .min(width as f32)
            .min(height as f32);

        for_each_finite_run(values, |run| {
            if run.len() == 1 {
                let idx = run.start;
                let x = map_x(idx);
                let y = map_y(values[idx]);
                if x.is_finite() && y.is_finite() && dot_diameter > 0.0 {
                    let half = f64::from(dot_diameter) * 0.5;
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px((x - half) as f32), px((y - half) as f32)),
                                size(px(dot_diameter), px(dot_diameter)),
                            ),
                            stroke_color,
                        )
                        .corner_radii(Corners::all(px(dot_diameter * 0.5))),
                    );
                }
            }
        });

        let stroke_path = if let Some(caches) = path_caches {
            let (_, stroke_cache) = caches.slot_pair(0);
            let key = sparkline_shape_key(1, values, style, bounds);
            stroke_cache.get(key, bounds.origin, || {
                build_stroke_path(values, style, denom, width, is_step, map_x, map_y)
            })
        } else {
            build_stroke_path(values, style, denom, width, is_step, map_x, map_y)
        };

        if let Some(path) = stroke_path {
            window.paint_path(path, stroke_color);
        }

        if style.show_last_dot
            && let Some((last_idx, &last_val)) =
                values.iter().enumerate().rev().find(|(_, v)| v.is_finite())
        {
            let x = map_x(last_idx);
            let y = map_y(last_val);
            let last_dot_d = (style.line.width * 2.5)
                .max(4.0)
                .min(width as f32)
                .min(height as f32);
            if x.is_finite() && y.is_finite() && last_dot_d > 0.0 {
                let half = f64::from(last_dot_d) * 0.5;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px((x - half) as f32), px((y - half) as f32)),
                            size(px(last_dot_d), px(last_dot_d)),
                        ),
                        stroke_color,
                    )
                    .corner_radii(Corners::all(px(last_dot_d * 0.5))),
                );
            }
        }
    });
}

/// Stateless GPUI element rendering a transparent sparkline sized to fill its
/// parent container.
pub struct Sparkline<T: AsRef<[f64]> + 'static> {
    values: T,
    style: SparklineStyle,
    id: Option<ElementId>,
}

impl<T: AsRef<[f64]> + 'static> Sparkline<T> {
    /// Assigns a stable GPUI [`ElementId`] so the tessellated fill and stroke
    /// paths are cached across frames in the window's element state via
    /// [`gpui_kit::base::plot::PathCaches`].
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl<T: AsRef<[f64]> + 'static> IntoElement for Sparkline<T> {
    type Element = gpui_kit::Canvas<()>;

    fn into_element(self) -> Self::Element {
        let Self { values, style, id } = self;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if let Some(id) = id {
                    let caches = PathCaches::for_paint(id, window, cx);
                    caches.update(cx, |caches, _| {
                        paint_sparkline_inner(
                            values.as_ref(),
                            &style,
                            bounds,
                            Some(caches),
                            window,
                        );
                    });
                } else {
                    paint_sparkline_inner(values.as_ref(), &style, bounds, None, window);
                }
            },
        )
        .size_full()
    }
}

/// Creates a stateless [`Sparkline`] element borrowing or owning `values`
/// (e.g. `Arc<[f64]>`, `Vec<f64>`, `[f64; N]`, or `&'static [f64]`).
#[must_use]
pub fn sparkline<T: AsRef<[f64]> + 'static>(values: T, style: SparklineStyle) -> Sparkline<T> {
    Sparkline {
        values,
        style,
        id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Context, ParentElement as _, Render, TestAppContext, div};

    #[test]
    fn presets_default_to_transparent_bottom_stop() {
        let palette = TrendPalette::green_up_dark();
        let up = SparklineStyle::area_for_change(1.25, palette);
        assert_eq!(up.line.color, palette.up);
        assert_eq!(up.line.width, 1.5);
        assert_eq!(up.fill_top_color, Some(palette.up.with_alpha(72)));
        assert_eq!(up.fill_bottom_color, Some(palette.up.with_alpha(0)));
        assert_eq!(up.fill_bottom_color.unwrap().a(), 0);

        let down = SparklineStyle::area_for_change(-0.5, palette);
        assert_eq!(down.line.color, palette.down);
        assert_eq!(down.fill_bottom_color.unwrap().a(), 0);

        let flat = SparklineStyle::area_for_change(0.0, palette);
        assert_eq!(flat.line.color, palette.neutral);

        let line = SparklineStyle::line_for_change(-1.0, TrendPalette::red_up_dark());
        assert_eq!(line.line.color, TrendPalette::red_up_dark().down);
        assert_eq!(line.fill_top_color, None);
        assert_eq!(line.fill_bottom_color, None);
    }

    #[test]
    fn validate_reports_every_invalid_field() {
        let ok = SparklineStyle::default();
        assert!(ok.validate().is_ok());

        assert!(matches!(
            ok.with_line_width(0.0).validate(),
            Err(ChartsError::Style(_))
        ));
        assert!(matches!(
            ok.with_padding(-0.01).validate(),
            Err(ChartsError::InvalidPaddingFraction { .. })
        ));
        assert!(matches!(
            ok.with_padding(0.5).validate(),
            Err(ChartsError::InvalidPaddingFraction { .. })
        ));
        assert!(matches!(
            ok.with_padding(f64::NAN).validate(),
            Err(ChartsError::InvalidPaddingFraction { .. })
        ));
        assert!(matches!(
            ok.with_value_range(10.0, 10.0).validate(),
            Err(ChartsError::InvalidValueRange {
                min: 10.0,
                max: 10.0
            })
        ));
        assert!(matches!(
            ok.with_value_range(f64::NAN, 10.0).validate(),
            Err(ChartsError::InvalidValueRange { .. })
        ));
        assert!(matches!(
            ok.with_reference_line(f64::INFINITY, LineStyle::default())
                .validate(),
            Err(ChartsError::InvalidFiniteValue {
                field: "reference_line_value",
                ..
            })
        ));
        let mut bad_ref_line = LineStyle::default();
        bad_ref_line.width = -1.0;
        assert!(matches!(
            ok.with_reference_line(100.0, bad_ref_line).validate(),
            Err(ChartsError::Style(_))
        ));
        assert!(matches!(
            ok.with_total_slots(0).validate(),
            Err(ChartsError::InvalidTotalSlots { slots: 0 })
        ));
        for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
            assert!(matches!(
                ok.with_downsample(SparklineDownsample::Lttb {
                    min_spacing_px: bad
                })
                .validate(),
                Err(ChartsError::InvalidPositiveValue {
                    field: "downsample_min_spacing_px",
                    ..
                })
            ));
            assert!(matches!(
                ok.with_downsample(SparklineDownsample::MinMax { bucket_px: bad })
                    .validate(),
                Err(ChartsError::InvalidPositiveValue {
                    field: "downsample_bucket_px",
                    ..
                })
            ));
        }
        assert!(
            ok.with_downsample(SparklineDownsample::None)
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn vertical_range_handles_empty_flat_zero_and_reference_line() {
        let style = SparklineStyle::default();
        assert_eq!(resolve_vertical_range(&[], &style), None);
        assert_eq!(
            resolve_vertical_range(&[f64::NAN, f64::INFINITY], &style),
            None
        );

        let with_ref = style.with_reference_line(100.0, LineStyle::default());
        assert_eq!(resolve_vertical_range(&[], &with_ref), None);

        let with_explicit = with_ref.with_value_range(95.0, 105.0);
        assert_eq!(
            resolve_vertical_range(&[], &with_explicit),
            Some((95.0, 105.0))
        );

        let (lo_zero, hi_zero) = resolve_vertical_range(&[0.0, 0.0], &style).unwrap();
        assert!(lo_zero < 0.0 && hi_zero > 0.0);
        assert!((lo_zero + hi_zero).abs() < 1e-12);

        let (lo_flat, hi_flat) = resolve_vertical_range(&[100.0], &style).unwrap();
        assert!(lo_flat < 100.0 && hi_flat > 100.0);
        assert!(((lo_flat + hi_flat) * 0.5 - 100.0).abs() < 1e-9);

        let (lo_ref, hi_ref) = resolve_vertical_range(&[10.0, 12.0], &with_ref).unwrap();
        assert!(lo_ref < 10.0 && hi_ref > 100.0);
    }

    #[test]
    fn finite_runs_split_on_nan_and_inf() {
        let values = [
            f64::NAN,
            1.0,
            2.0,
            f64::INFINITY,
            3.0,
            f64::NEG_INFINITY,
            4.0,
            5.0,
        ];
        let mut runs = Vec::new();
        for_each_finite_run(&values, |r| runs.push(r));
        assert_eq!(runs, vec![1..3, 4..5, 6..8]);
    }

    #[test]
    fn slot_denom_clamps_total_slots_to_len() {
        assert_eq!(slot_denom(10, Some(240)), (240, 239.0));
        assert_eq!(slot_denom(10, Some(4)), (10, 9.0));
        assert_eq!(slot_denom(1, None), (1, 1.0));
        assert_eq!(slot_denom(0, Some(5)), (5, 4.0));
    }

    #[test]
    fn downsampling_bounds_vertices_and_preserves_peaks_and_troughs() {
        let mut values = vec![10.0_f64; 1_000];
        values[250] = 99.0;
        values[750] = -42.0;

        let width = 100.0;
        let (_, denom) = slot_denom(values.len(), None);
        let mut emitted = Vec::new();
        for_each_run_point(
            &values,
            0..values.len(),
            denom,
            width,
            SparklineDownsample::MinMax { bucket_px: 1.0 },
            |idx, val| {
                emitted.push((idx, val));
            },
        );

        assert!(emitted.len() <= (width.ceil() as usize) * 4);
        assert!(emitted.iter().any(|&(i, v)| i == 250 && v == 99.0));
        assert!(emitted.iter().any(|&(i, v)| i == 750 && v == -42.0));
        assert!(emitted.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn lttb_respects_total_slots_and_preserves_shape() {
        let mut values = vec![10.0_f64; 160];
        values[45] = 28.0;
        values[115] = -6.0;
        let width = 108.0;
        let (_, denom) = slot_denom(values.len(), Some(240));
        let mut emitted = Vec::new();
        for_each_run_point(
            &values,
            0..values.len(),
            denom,
            width,
            SparklineDownsample::Lttb {
                min_spacing_px: 2.5,
            },
            |idx, val| emitted.push((idx, val)),
        );
        // 159 / 239 * 108 ≈ 71.8px -> floor(71.8 / 2.5) + 1 = 29 vertices.
        assert_eq!(emitted.len(), 29);
        assert_eq!(emitted.first().copied(), Some((0, 10.0)));
        assert_eq!(emitted.last().copied(), Some((159, 10.0)));
        assert!(emitted.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(emitted.iter().any(|&(_, v)| v == 28.0));
        assert!(emitted.iter().any(|&(_, v)| v == -6.0));
    }

    #[test]
    fn lttb_handles_short_flat_target2_gaps_and_extreme_values() {
        // run.len() <= target emits verbatim.
        let short = [1.0, 2.0, 3.0, 4.0];
        let mut out = Vec::new();
        for_each_run_point(
            &short,
            0..short.len(),
            3.0,
            100.0,
            SparklineDownsample::Lttb {
                min_spacing_px: 2.5,
            },
            |i, v| out.push((i, v)),
        );
        assert_eq!(out, vec![(0, 1.0), (1, 2.0), (2, 3.0), (3, 4.0)]);

        // target == 2 emits exact endpoints only.
        let many = vec![5.0; 50];
        out.clear();
        for_each_run_point(
            &many,
            0..many.len(),
            49.0,
            2.0,
            SparklineDownsample::Lttb {
                min_spacing_px: 10.0,
            },
            |i, v| out.push((i, v)),
        );
        assert_eq!(out, vec![(0, 5.0), (49, 5.0)]);

        // Flat values remain strictly ordered and preserve endpoints.
        out.clear();
        for_each_run_point(
            &many,
            0..many.len(),
            49.0,
            50.0,
            SparklineDownsample::Lttb {
                min_spacing_px: 5.0,
            },
            |i, v| out.push((i, v)),
        );
        assert_eq!(out.first().copied(), Some((0, 5.0)));
        assert_eq!(out.last().copied(), Some((49, 5.0)));
        assert!(out.windows(2).all(|w| w[0].0 < w[1].0));

        // Extreme finite values must not overflow or panic.
        let mut extreme = vec![0.0_f64; 80];
        extreme[20] = f64::MAX;
        extreme[55] = -f64::MAX;
        out.clear();
        for_each_run_point(
            &extreme,
            0..extreme.len(),
            79.0,
            60.0,
            SparklineDownsample::Lttb {
                min_spacing_px: 3.0,
            },
            |i, v| out.push((i, v)),
        );
        assert!(out.iter().any(|&(_, v)| v == f64::MAX));
        assert!(out.iter().any(|&(_, v)| v == -f64::MAX));
        assert!(out.windows(2).all(|w| w[0].0 < w[1].0));

        // SparklineDownsample::None emits every point verbatim.
        out.clear();
        for_each_run_point(
            &many,
            0..many.len(),
            49.0,
            10.0,
            SparklineDownsample::None,
            |i, v| out.push((i, v)),
        );
        assert_eq!(out.len(), 50);

        // MinMax triggers properly under total_slots and preserves extremes.
        let mut partial = vec![10.0_f64; 160];
        partial[80] = 44.0;
        out.clear();
        let (_, p_denom) = slot_denom(partial.len(), Some(240));
        for_each_run_point(
            &partial,
            0..partial.len(),
            p_denom,
            108.0,
            SparklineDownsample::MinMax { bucket_px: 1.0 },
            |i, v| out.push((i, v)),
        );
        assert!(out.len() < partial.len());
        assert!(out.iter().any(|&(i, v)| i == 80 && v == 44.0));
    }

    #[test]
    fn builder_interactions_preserve_custom_fill_rgb_and_update_line_width() {
        let base_color = Color::from_rgb_hex(0x26a69a);
        let custom_top = Color::from_rgb_hex(0x112233);
        let custom_bottom = Color::from_rgb_hex(0x445566);

        let styled = SparklineStyle::area(base_color)
            .with_line_width(2.5)
            .with_fill_colors(custom_top, custom_bottom)
            .with_fill_alpha(120, 12);
        assert_eq!(styled.line.width, 2.5);
        assert_eq!(styled.fill_top_color, Some(custom_top.with_alpha(120)));
        assert_eq!(styled.fill_bottom_color, Some(custom_bottom.with_alpha(12)));

        let cleared = styled.without_fill();
        assert_eq!(cleared.fill_top_color, None);
        assert_eq!(cleared.fill_bottom_color, None);

        let restored = cleared.with_fill_alpha(80, 0);
        assert_eq!(restored.fill_top_color, Some(base_color.with_alpha(80)));
        assert_eq!(restored.fill_bottom_color, Some(base_color.with_alpha(0)));
    }

    #[test]
    fn vertical_range_returns_none_on_extreme_overflow() {
        let style = SparklineStyle::default();
        assert_eq!(resolve_vertical_range(&[-f64::MAX, f64::MAX], &style), None);
    }

    #[test]
    fn dash_array_clamps_small_values_and_falls_back_when_segments_exceed_cap() {
        let tiny = LinePattern::Dashed {
            dash: 0.001,
            gap: 0.001,
        };
        assert_eq!(resolve_dash_array(tiny, 120.0), Some((1.0, 1.0)));
        assert_eq!(resolve_dash_array(tiny, 5_000.0), None);
        assert_eq!(resolve_dash_array(LinePattern::Solid, 120.0), None);
    }

    #[test]
    fn dense_runs_with_gaps_inside_single_pixel_column_preserve_extremes() {
        // 1000 slots over width=10 -> column 0 spans indices 0..100.
        // Place two separate finite runs inside column 0 split by NaN.
        let mut values = vec![10.0_f64; 1_000];
        values[20] = 50.0;
        values[40] = f64::NAN;
        values[60] = -25.0;

        let width = 10.0;
        let (_, denom) = slot_denom(values.len(), None);
        let mut runs = Vec::new();
        for_each_finite_run(&values, |r| runs.push(r));
        assert_eq!(runs, vec![0..40, 41..1_000]);

        let mut run_pts = Vec::new();
        for run in runs {
            let mut pts = Vec::new();
            for_each_run_point(
                &values,
                run,
                denom,
                width,
                SparklineDownsample::MinMax { bucket_px: 1.0 },
                |idx, val| {
                    pts.push((idx, val));
                },
            );
            run_pts.push(pts);
        }
        assert!(run_pts[0].iter().any(|&(i, v)| i == 20 && v == 50.0));
        assert!(run_pts[0].iter().all(|&(i, _)| i < 40));
        assert!(run_pts[1].iter().any(|&(i, v)| i == 60 && v == -25.0));
        assert!(run_pts[1].iter().all(|&(i, _)| i >= 41));
        assert!(run_pts[0].len() + run_pts[1].len() <= (width.ceil() as usize + 1) * 4);
    }

    #[test]
    fn step_and_dashed_styles_validate() {
        let mut line = LineStyle::default();
        line.line_type = LineType::Step;
        line.pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        };
        let mut style = SparklineStyle::line(Color::from_rgb_hex(0x58a6ff));
        style.line = line;
        assert!(style.validate().is_ok());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_and_default_deserialize() {
        let mut ref_line = LineStyle::default();
        ref_line.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };
        let style = SparklineStyle::area(Color::from_rgb_hex(0x26a69a))
            .with_padding(0.12)
            .with_value_range(90.0, 110.0)
            .with_reference_line(100.0, ref_line)
            .with_total_slots(240)
            .with_downsample(SparklineDownsample::MinMax { bucket_px: 1.5 });
        let json = serde_json::to_string(&style).unwrap();
        let decoded: SparklineStyle = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, style);

        let none_json = serde_json::to_string(&SparklineDownsample::None).unwrap();
        assert_eq!(
            serde_json::from_str::<SparklineDownsample>(&none_json).unwrap(),
            SparklineDownsample::None
        );

        let default_decoded: SparklineStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(default_decoded, SparklineStyle::default());
        assert_eq!(
            default_decoded.downsample,
            SparklineDownsample::Lttb {
                min_spacing_px: DEFAULT_DOWNSAMPLE_SPACING_PX
            }
        );
    }

    struct SmokeView {
        cases: Vec<(f32, f32, Vec<f64>, SparklineStyle)>,
    }

    impl Render for SmokeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().flex().flex_col().size_full();
            for (w, h, vals, style) in self.cases.iter().cloned() {
                root = root.child(div().w(px(w)).h(px(h)).child(sparkline(vals, style)));
            }
            root
        }
    }

    #[gpui_kit::test]
    fn headless_paint_smoke_covers_edge_cases(cx: &mut TestAppContext) {
        let mut ref_line = LineStyle::default();
        ref_line.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };
        let mut tiny_dash_line = LineStyle::default();
        tiny_dash_line.pattern = LinePattern::Dashed {
            dash: 0.001,
            gap: 0.001,
        };
        let mut step_style = SparklineStyle::area(Color::from_rgb_hex(0x58a6ff));
        step_style.line.line_type = LineType::Step;
        let mut tiny_dash_style = SparklineStyle::line(Color::from_rgb_hex(0x58a6ff));
        tiny_dash_style.line = tiny_dash_line;
        let dense: Vec<f64> = (0..600)
            .map(|i| 100.0 + (i as f64 * 0.1).sin() * 5.0)
            .collect();
        let jagged: Vec<f64> = (0..300)
            .map(|i| if i % 2 == 0 { 0.0 } else { 100.0 })
            .collect();

        let cases = vec![
            (120.0, 40.0, vec![], SparklineStyle::default()),
            (
                120.0,
                40.0,
                vec![],
                SparklineStyle::default()
                    .with_value_range(90.0, 110.0)
                    .with_reference_line(100.0, ref_line),
            ),
            (120.0, 40.0, vec![42.0], SparklineStyle::default()),
            (120.0, 40.0, vec![0.0, 0.0, 0.0], SparklineStyle::default()),
            (
                120.0,
                40.0,
                vec![10.0, 11.0, f64::NAN, 12.0, f64::INFINITY, 13.0, 14.0],
                SparklineStyle::default().with_total_slots(16),
            ),
            (
                120.0,
                40.0,
                dense,
                step_style.with_reference_line(100.0, ref_line),
            ),
            // Narrow value_range forces data and reference line outside bounds (masked).
            (
                120.0,
                40.0,
                vec![0.0, 50.0, 100.0, 150.0],
                SparklineStyle::default()
                    .with_value_range(60.0, 80.0)
                    .with_reference_line(10.0, ref_line),
            ),
            // Huge line width relative to box height (masked).
            (
                120.0,
                40.0,
                vec![10.0, 20.0, 5.0, 30.0],
                SparklineStyle::default().with_line_width(40.0),
            ),
            // Invalid style returns silently.
            (
                120.0,
                40.0,
                vec![10.0, 20.0],
                SparklineStyle::default().with_line_width(0.0),
            ),
            // Tiny dash values clamp and fall back to solid without blowing up.
            (
                120.0,
                40.0,
                jagged,
                tiny_dash_style.with_reference_line(50.0, tiny_dash_line),
            ),
            // Zero-sized bounds return silently.
            (0.0, 0.0, vec![10.0, 20.0], SparklineStyle::default()),
            (120.0, 0.0, vec![10.0, 20.0], SparklineStyle::default()),
        ];

        let window = cx.open_window(size(px(200.0), px(600.0)), |_w, _cx| SmokeView { cases });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw smoke window");
    }

    #[gpui_kit::test]
    fn keyed_sparkline_caches_paths_across_frames_and_invalidates_on_change(
        cx: &mut TestAppContext,
    ) {
        struct KeyedSparkView {
            values: Vec<f64>,
            style: SparklineStyle,
        }

        impl Render for KeyedSparkView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .w(px(160.0))
                    .h(px(48.0))
                    .child(sparkline(self.values.clone(), self.style).id("cached-sparkline-row"))
            }
        }

        let vals_a = vec![10.0, 12.0, 11.5, 14.0, 13.5, 15.0];
        let vals_b = vec![10.0, 12.0, 11.5, 14.0, 13.5, 16.0];
        let style = SparklineStyle::area(Color::from_rgb_hex(0x26a69a));
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(160.0), px(48.0)));
        let bounds_wider = Bounds::new(point(px(0.0), px(0.0)), size(px(180.0), px(48.0)));

        // Shape key is stable for identical inputs and distinct across data/style/bounds changes.
        assert_eq!(
            sparkline_shape_key(1, &vals_a, &style, bounds),
            sparkline_shape_key(1, &vals_a, &style, bounds),
        );
        assert_ne!(
            sparkline_shape_key(1, &vals_a, &style, bounds),
            sparkline_shape_key(1, &vals_b, &style, bounds),
        );
        assert_ne!(
            sparkline_shape_key(1, &vals_a, &style, bounds),
            sparkline_shape_key(1, &vals_a, &style, bounds_wider),
        );
        assert_ne!(
            sparkline_shape_key(1, &vals_a, &style, bounds),
            sparkline_shape_key(1, &vals_a, &style.with_line_width(2.5), bounds),
        );

        let window = cx.open_window(size(px(200.0), px(100.0)), |_w, _cx| KeyedSparkView {
            values: vals_a.clone(),
            style,
        });

        // Two consecutive identical draws exercise the cached PathCaches hit path cleanly.
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            let _ = window.draw(cx);
        })
        .expect("draw keyed sparkline twice");

        // Verify PathCaches warms inside a real canvas paint pass and stays warm across frames.
        let caches = std::rc::Rc::new(std::cell::RefCell::new(PathCaches::default()));
        let caches_for_view = std::rc::Rc::clone(&caches);
        let vals_for_direct = vals_a.clone();
        struct DirectCacheView {
            values: Vec<f64>,
            style: SparklineStyle,
            caches: std::rc::Rc<std::cell::RefCell<PathCaches>>,
        }
        impl Render for DirectCacheView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let values = self.values.clone();
                let style = self.style;
                let caches = std::rc::Rc::clone(&self.caches);
                div().w(px(160.0)).h(px(48.0)).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _cx| {
                            paint_sparkline_inner(
                                &values,
                                &style,
                                bounds,
                                Some(&mut caches.borrow_mut()),
                                window,
                            );
                        },
                    )
                    .size_full(),
                )
            }
        }
        let direct_win =
            cx.open_window(size(px(200.0), px(100.0)), move |_w, _cx| DirectCacheView {
                values: vals_for_direct,
                style,
                caches: caches_for_view,
            });
        cx.update_window(direct_win.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(caches.borrow_mut().slot_pair(0).0.is_warm());
            assert!(caches.borrow_mut().slot_pair(0).1.is_warm());
            let _ = window.draw(cx);
        })
        .expect("direct path cache warmup");

        // Mutating values invalidates key and renders cleanly.
        window
            .update(cx, |v, _window, cx| {
                v.values = vals_b;
                cx.notify();
            })
            .expect("update values");
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("redraw after value update");
    }
}
