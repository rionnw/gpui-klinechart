//! Layout geometry, canonical X-slot resolution, spread-fill crossing splits,
//! curve sampling, and canvas painting for [`super::TermStructureChart`] and
//! [`super::paint_term_structure`].

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, PathBuilder, Pixels, TextAlign, Window,
    fill, point, px, size,
};
use gpui_klinechart::{ChartRenderCache, Color, LinePattern};

use super::{
    CurveInterpolation, TermHoverInfo, TermSeries, TermStructureStyle, TermXAxisMode,
    sample_monotone_cubic,
};
use crate::render_util::{
    bounds_cache_key, color_to_hsla, make_line, nice_axis_ticks, paint_dot, paint_horizontal_line,
    paint_pill_badge, paint_text, paint_tooltip_card, paint_vertical_line, resolve_dash_array,
    shape_text,
};

const OUTER_PAD_LEFT: f64 = 12.0;
const OUTER_PAD_TOP: f64 = 8.0;
const OUTER_PAD_RIGHT: f64 = 6.0;
const LEGEND_HEIGHT: f64 = 26.0;
const X_AXIS_HEIGHT: f64 = 24.0;
const Y_AXIS_MIN_WIDTH: f64 = 54.0;
const Y_AXIS_MAX_WIDTH: f64 = 88.0;
const CURVE_SUBDIVISIONS: usize = 16;
const MARKER_RADIUS: f32 = 3.2;
const HOVER_MARKER_RADIUS: f32 = 4.5;

/// Hit-test rectangle for a clickable series chip inside the legend strip.
#[derive(Debug, Clone)]
pub(super) struct LegendChipHit {
    pub(super) series_id: String,
    pub(super) bounds: Bounds<Pixels>,
}

type Polyline = Vec<(f64, f64)>;
type PolylineRuns = Vec<Polyline>;

/// Canonical deduplicated X coordinate shared across all visible series.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CanonicalSlot {
    pub(super) x: f64,
    pub(super) label: String,
}

/// Pre-resolved plot geometry cached for pointer hit-testing and slot snapping.
#[derive(Debug, Clone, Copy)]
pub(super) struct TermLayout {
    pub(super) container: Bounds<Pixels>,
    pub(super) legend_rect: Option<Bounds<Pixels>>,
    pub(super) plot: Bounds<Pixels>,
    pub(super) x_axis: Option<Bounds<Pixels>>,
    pub(super) y_axis_width: f64,
    pub(super) x_pad: f64,
    pub(super) u_min: f64,
    pub(super) u_max: f64,
    pub(super) x_axis_mode: TermXAxisMode,
}

impl TermLayout {
    #[allow(clippy::too_many_arguments)]
    fn compute(
        bounds: Bounds<Pixels>,
        series: &[TermSeries],
        style: &TermStructureStyle,
        u_min: f64,
        u_max: f64,
        y_axis_width: f64,
    ) -> Option<Self> {
        let x0 = f32::from(bounds.origin.x) as f64;
        let y0 = f32::from(bounds.origin.y) as f64;
        let total_w = f32::from(bounds.size.width) as f64;
        let total_h = f32::from(bounds.size.height) as f64;
        if !x0.is_finite()
            || !y0.is_finite()
            || !total_w.is_finite()
            || !total_h.is_finite()
            || total_w <= 24.0
            || total_h <= 24.0
        {
            return None;
        }

        let axis_w = if total_w < 160.0 {
            0.0
        } else {
            let max_axis_w = Y_AXIS_MAX_WIDTH.min(total_w * 0.35);
            let min_axis_w = Y_AXIS_MIN_WIDTH.min(max_axis_w);
            y_axis_width.clamp(min_axis_w, max_axis_w)
        };
        let pad_left = if total_w < 80.0 { 4.0 } else { OUTER_PAD_LEFT };
        let pad_right = if total_w < 80.0 { 4.0 } else { OUTER_PAD_RIGHT };
        let plot_x = x0 + pad_left;
        let plot_w = (total_w - pad_left - pad_right - axis_w).max(0.0);
        if plot_w <= 4.0 {
            return None;
        }

        let show_legend = style.show_legend && !series.is_empty() && total_h >= 96.0;
        let legend_font_size = (style.label_font_size - 0.5).max(9.5);
        let legend_strip_h = ((legend_font_size * 1.65).max(20.0) as f64 + 6.0).max(LEGEND_HEIGHT);
        let legend_h = if show_legend { legend_strip_h } else { 0.0 };
        let legend_rect = show_legend.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((y0 + OUTER_PAD_TOP) as f32)),
                size(px((plot_w + axis_w) as f32), px(legend_h as f32)),
            )
        });

        let show_x_axis = total_h >= 72.0;
        let x_axis_h = if show_x_axis { X_AXIS_HEIGHT } else { 0.0 };
        let plot_y = y0 + OUTER_PAD_TOP + legend_h;
        let plot_h = (total_h - OUTER_PAD_TOP - legend_h - x_axis_h).max(0.0);
        if plot_h <= 4.0 {
            return None;
        }

        let x_pad = if plot_w > 64.0 {
            (plot_w * 0.045).clamp(14.0, 30.0)
        } else {
            (plot_w * 0.08).max(2.0)
        };
        let plot = Bounds::new(
            point(px(plot_x as f32), px(plot_y as f32)),
            size(px(plot_w as f32), px(plot_h as f32)),
        );
        let x_axis = show_x_axis.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((plot_y + plot_h) as f32)),
                size(px(plot_w as f32), px(X_AXIS_HEIGHT as f32)),
            )
        });

        Some(Self {
            container: bounds,
            legend_rect,
            plot,
            x_axis,
            y_axis_width: axis_w,
            x_pad,
            u_min,
            u_max,
            x_axis_mode: style.x_axis_mode,
        })
    }

    #[inline]
    pub(super) fn plot_x0(&self) -> f64 {
        f32::from(self.plot.origin.x) as f64
    }

    #[inline]
    pub(super) fn plot_y0(&self) -> f64 {
        f32::from(self.plot.origin.y) as f64
    }

    #[inline]
    pub(super) fn plot_w(&self) -> f64 {
        f32::from(self.plot.size.width) as f64
    }

    #[inline]
    pub(super) fn plot_h(&self) -> f64 {
        f32::from(self.plot.size.height) as f64
    }

    #[inline]
    pub(super) fn map_u(&self, u: f64) -> f64 {
        let inner_x0 = self.plot_x0() + self.x_pad;
        let inner_w = (self.plot_w() - self.x_pad * 2.0).max(0.0);
        let span = self.u_max - self.u_min;
        if !span.is_finite() || span <= 0.0 || inner_w <= 0.0 {
            self.plot_x0() + self.plot_w() * 0.5
        } else {
            inner_x0 + ((u - self.u_min) / span) * inner_w
        }
    }

    #[inline]
    pub(super) fn slot_u(&self, slot_idx: usize, slot_x: f64) -> f64 {
        match self.x_axis_mode {
            TermXAxisMode::Categorical => slot_idx as f64,
            TermXAxisMode::Proportional => slot_x,
        }
    }

    #[inline]
    pub(super) fn map_x_ref(&self, ref_x: f64, slots: &[CanonicalSlot]) -> Option<f64> {
        if !ref_x.is_finite() || slots.is_empty() {
            return None;
        }
        match self.x_axis_mode {
            TermXAxisMode::Proportional => {
                if same_x(ref_x, self.u_min)
                    || same_x(ref_x, self.u_max)
                    || (ref_x >= self.u_min && ref_x <= self.u_max)
                {
                    Some(self.map_u(ref_x))
                } else {
                    None
                }
            }
            TermXAxisMode::Categorical => {
                if slots.len() == 1 {
                    return same_x(slots[0].x, ref_x).then(|| self.map_u(0.0));
                }
                let first_x = slots[0].x;
                let last_x = slots[slots.len() - 1].x;
                if same_x(ref_x, first_x) {
                    return Some(self.map_u(0.0));
                }
                if same_x(ref_x, last_x) {
                    return Some(self.map_u((slots.len() - 1) as f64));
                }
                if ref_x < first_x || ref_x > last_x {
                    return None;
                }
                for (i, pair) in slots.windows(2).enumerate() {
                    let x0 = pair[0].x;
                    let x1 = pair[1].x;
                    if same_x(ref_x, x0) {
                        return Some(self.map_u(i as f64));
                    }
                    if same_x(ref_x, x1) {
                        return Some(self.map_u((i + 1) as f64));
                    }
                    if ref_x <= x1 {
                        let dx = x1 - x0;
                        let frac = if dx > 0.0 && dx.is_finite() {
                            ((ref_x - x0) / dx).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        return Some(self.map_u(i as f64 + frac));
                    }
                }
                Some(self.map_u((slots.len() - 1) as f64))
            }
        }
    }

    #[inline]
    pub(super) fn contains_plot(&self, abs_x: f32, abs_y: f32) -> bool {
        let x0 = f32::from(self.plot.origin.x);
        let y0 = f32::from(self.plot.origin.y);
        let x1 = x0 + f32::from(self.plot.size.width);
        let y1 = y0 + f32::from(self.plot.size.height);
        abs_x >= x0 && abs_x <= x1 && abs_y >= y0 && abs_y <= y1
    }

    pub(super) fn nearest_slot(&self, abs_x: f32, slots: &[CanonicalSlot]) -> Option<usize> {
        if slots.is_empty() || !abs_x.is_finite() {
            return None;
        }
        let target = f64::from(abs_x);
        let mut best_idx = 0usize;
        let mut best_dist = f64::INFINITY;
        for (idx, slot) in slots.iter().enumerate() {
            let sx = self.map_u(self.slot_u(idx, slot.x));
            let dist = (sx - target).abs();
            if dist < best_dist {
                best_dist = dist;
                best_idx = idx;
            }
        }
        Some(best_idx)
    }
}

#[inline]
fn x_tolerance(a: f64, b: f64) -> f64 {
    1e-9 * a.abs().max(b.abs()).max(1.0)
}

#[inline]
fn same_x(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= x_tolerance(a, b)
}

/// Collects sorted, deduplicated canonical X slots across all visible series.
pub(super) fn collect_canonical_slots(series: &[TermSeries]) -> Vec<CanonicalSlot> {
    let mut raw: Vec<(f64, &str)> = Vec::new();
    for s in series {
        if !s.visible {
            continue;
        }
        for p in &s.points {
            if p.x.is_finite() && p.value.is_finite() {
                raw.push((p.x, p.label.as_str()));
            }
        }
    }
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut slots: Vec<CanonicalSlot> = Vec::with_capacity(raw.len());
    for (x, label) in raw {
        if let Some(last) = slots.last_mut()
            && same_x(last.x, x)
        {
            if last.label.is_empty() && !label.is_empty() {
                last.label = label.to_owned();
            }
        } else {
            let display = if label.is_empty() {
                format_axis_number(x)
            } else {
                label.to_owned()
            };
            slots.push(CanonicalSlot { x, label: display });
        }
    }
    slots
}

pub(super) fn slot_index_for_x(slots: &[CanonicalSlot], x: f64) -> Option<usize> {
    if slots.is_empty() || !x.is_finite() {
        return None;
    }
    let pos = slots.partition_point(|s| s.x < x);
    if pos < slots.len() && same_x(slots[pos].x, x) {
        return Some(pos);
    }
    if pos > 0 && same_x(slots[pos - 1].x, x) {
        return Some(pos - 1);
    }
    None
}

fn u_bounds(slots: &[CanonicalSlot], mode: TermXAxisMode) -> (f64, f64) {
    if slots.is_empty() {
        return (0.0, 0.0);
    }
    match mode {
        TermXAxisMode::Proportional => (slots[0].x, slots[slots.len() - 1].x),
        TermXAxisMode::Categorical => (0.0, (slots.len() - 1) as f64),
    }
}

/// Converts a series' points into sorted finite `(u, y)` knot runs (splitting on
/// non-finite values and deduplicating identical `x` values keeping the last).
fn prepare_series_runs(
    series: &TermSeries,
    slots: &[CanonicalSlot],
    mode: TermXAxisMode,
) -> (PolylineRuns, Polyline) {
    let mut ordered: Vec<(f64, f64)> = series
        .points
        .iter()
        .filter(|p| p.x.is_finite())
        .map(|p| (p.x, p.value))
        .collect();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut deduped: Vec<(f64, f64)> = Vec::with_capacity(ordered.len());
    for (x, y) in ordered {
        if let Some(last) = deduped.last_mut()
            && same_x(last.0, x)
        {
            *last = (x, y);
        } else {
            deduped.push((x, y));
        }
    }

    let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut markers: Vec<(f64, f64)> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    for (x, y) in deduped {
        if !y.is_finite() {
            if !cur.is_empty() {
                runs.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let u = match mode {
            TermXAxisMode::Proportional => x,
            TermXAxisMode::Categorical => {
                let Some(idx) = slot_index_for_x(slots, x) else {
                    continue;
                };
                idx as f64
            }
        };
        cur.push((u, y));
        markers.push((u, y));
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    (runs, markers)
}

fn sample_run(run: &[(f64, f64)], interpolation: CurveInterpolation) -> Vec<(f64, f64)> {
    if run.len() < 2 {
        return run.to_vec();
    }
    match interpolation {
        CurveInterpolation::MonotoneCubic => {
            let xs: Vec<f64> = run.iter().map(|&(u, _)| u).collect();
            let ys: Vec<f64> = run.iter().map(|&(_, y)| y).collect();
            sample_monotone_cubic(&xs, &ys, CURVE_SUBDIVISIONS)
        }
        CurveInterpolation::Linear => run.to_vec(),
    }
}

fn compute_y_bounds(
    sampled_all: &[Option<PolylineRuns>],
    padding_fraction: f64,
) -> Option<(f64, f64)> {
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for runs in sampled_all.iter().flatten() {
        for run in runs {
            for &(_, y) in run {
                if y.is_finite() {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
    }
    if !min_y.is_finite() || !max_y.is_finite() || min_y > max_y {
        return None;
    }
    let span = max_y - min_y;
    let (lo, hi) = if !span.is_finite() {
        return None;
    } else if span <= 1e-12 * max_y.abs().max(1.0) {
        let pad = max_y.abs().max(1.0) * padding_fraction.max(0.05);
        (min_y - pad, max_y + pad)
    } else {
        let pad = span * padding_fraction;
        (min_y - pad, max_y + pad)
    };
    (lo.is_finite() && hi.is_finite() && hi > lo && (hi - lo).is_finite()).then_some((lo, hi))
}

#[cfg(test)]
pub(super) fn find_value_at_slot(series: &TermSeries, target_x: f64) -> Option<f64> {
    let mut last: Option<(f64, f64)> = None;
    for p in &series.points {
        if same_x(p.x, target_x) {
            last = match last {
                Some((prev_x, _)) if p.x < prev_x => last,
                _ => Some((p.x, p.value)),
            };
        }
    }
    last.and_then(|(_, v)| v.is_finite().then_some(v))
}

fn format_value(value: f64, style: &TermStructureStyle, decimals: usize) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.value_formatter {
        return fmt(value);
    }
    format!("{value:.decimals$}")
}

fn format_axis_number(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if (value - value.round()).abs() <= 1e-6 * value.abs().max(1.0) {
        format!("{:.0}", value.round())
    } else if value.abs() >= 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn format_signed_delta(delta: f64, unit: &str, scale: f64) -> String {
    if !delta.is_finite() {
        return "—".to_owned();
    }
    let decimals = if scale >= 10.0 { 1 } else { 2 };
    let eps = 0.5 * 10.0_f64.powi(-(decimals as i32));
    let normalized = if delta.abs() < eps { 0.0 } else { delta };
    let sign = if normalized > 0.0 { "+" } else { "" };
    if unit.is_empty() {
        format!("{sign}{normalized:.decimals$}")
    } else {
        format!("{sign}{normalized:.decimals$} {unit}")
    }
}

fn estimate_y_axis_width(
    y_range: Option<(f64, f64)>,
    style: &TermStructureStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> f64 {
    let mut widest = Y_AXIS_MIN_WIDTH;
    let axis_hsla = color_to_hsla(style.axis_text_color);
    let mut measure = |label: &str| {
        let shaped = shape_text(
            window,
            label,
            style.label_font_size,
            axis_hsla,
            FontWeight::NORMAL,
            &style.font_family,
            text_cache,
        );
        widest = widest.max(f32::from(shaped.width) as f64 + 14.0);
    };
    if let Some((lo, hi)) = y_range {
        let ticks = nice_axis_ticks(lo, hi, 5);
        for tick in ticks {
            measure(&format_value(tick, style, 2));
        }
        measure(&format_value(lo, style, 2));
        measure(&format_value(hi, style, 2));
    }
    widest.clamp(Y_AXIS_MIN_WIDTH, Y_AXIS_MAX_WIDTH)
}

/// Evaluates a strictly increasing `(u, y)` polyline at `u` using cursor `idx`.
fn eval_polyline_sorted(run: &[(f64, f64)], u: f64, cursor: &mut usize) -> f64 {
    while *cursor + 2 < run.len() && run[*cursor + 1].0 < u {
        *cursor += 1;
    }
    let (u0, y0) = run[*cursor];
    let (u1, y1) = run[(*cursor + 1).min(run.len() - 1)];
    if same_x(u, u0) || (u1 - u0).abs() <= 1e-12 {
        return y0;
    }
    if same_x(u, u1) {
        return y1;
    }
    let t = ((u - u0) / (u1 - u0)).clamp(0.0, 1.0);
    y0 + (y1 - y0) * t
}

/// Evaluates pre-sampled finite polyline runs at `u` (falling back to exact
/// knot matching when a run contains a single point). Returns `None` when `u`
/// lies outside all runs or inside a non-finite gap.
pub(super) fn eval_series_runs_at_u(runs: &[Polyline], u: f64) -> Option<f64> {
    if !u.is_finite() {
        return None;
    }
    for run in runs {
        if run.is_empty() {
            continue;
        }
        if run.len() == 1 {
            let (u0, y0) = run[0];
            if same_x(u, u0) && y0.is_finite() {
                return Some(y0);
            }
            continue;
        }
        let u_lo = run[0].0;
        let u_hi = run[run.len() - 1].0;
        if same_x(u, u_lo) || same_x(u, u_hi) || (u >= u_lo && u <= u_hi) {
            let mut cursor = 0usize;
            let val = eval_polyline_sorted(run, u, &mut cursor);
            if val.is_finite() {
                return Some(val);
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) fn sample_series_at_slot_for_test(
    series: &[TermSeries],
    style: &TermStructureStyle,
    slot_idx: usize,
) -> Vec<Option<f64>> {
    let slots = collect_canonical_slots(series);
    let Some(slot) = slots.get(slot_idx) else {
        return Vec::new();
    };
    let u = match style.x_axis_mode {
        TermXAxisMode::Categorical => slot_idx as f64,
        TermXAxisMode::Proportional => slot.x,
    };
    series
        .iter()
        .map(|s| {
            if !s.visible {
                return None;
            }
            let (runs, _) = prepare_series_runs(s, &slots, style.x_axis_mode);
            let sampled: PolylineRuns = runs
                .iter()
                .map(|r| sample_run(r, style.interpolation))
                .collect();
            eval_series_runs_at_u(&sampled, u)
        })
        .collect()
}

fn flush_lobe(
    builder: &mut PathBuilder,
    upper: &mut Vec<(f64, f64)>,
    lower: &mut Vec<(f64, f64)>,
    has_poly: &mut bool,
) {
    if upper.len() < 2 {
        upper.clear();
        lower.clear();
        return;
    }
    builder.move_to(point(px(upper[0].0 as f32), px(upper[0].1 as f32)));
    for &(x, y) in &upper[1..] {
        builder.line_to(point(px(x as f32), px(y as f32)));
    }
    for &(x, y) in lower.iter().rev() {
        builder.line_to(point(px(x as f32), px(y as f32)));
    }
    builder.close();
    *has_poly = true;
    upper.clear();
    lower.clear();
}

/// Paints crossing-split shaded spread polygons between `primary_runs` and
/// `compare_runs`: `primary > compare` uses `palette.up`, `<` uses `palette.down`.
#[allow(clippy::too_many_arguments)]
fn paint_spread_fill(
    window: &mut Window,
    primary_runs: &[Vec<(f64, f64)>],
    compare_runs: &[Vec<(f64, f64)>],
    map_u: impl Fn(f64) -> f64,
    map_y: impl Fn(f64) -> f64,
    up_color: Color,
    down_color: Color,
    alpha: u8,
) {
    if alpha == 0 || primary_runs.is_empty() || compare_runs.is_empty() {
        return;
    }
    let mut up_builder = PathBuilder::fill();
    let mut down_builder = PathBuilder::fill();
    let mut has_up = false;
    let mut has_down = false;

    for p_run in primary_runs {
        if p_run.len() < 2 {
            continue;
        }
        let p_lo = p_run[0].0;
        let p_hi = p_run[p_run.len() - 1].0;
        for c_run in compare_runs {
            if c_run.len() < 2 {
                continue;
            }
            let lo = p_lo.max(c_run[0].0);
            let hi = p_hi.min(c_run[c_run.len() - 1].0);
            if !lo.is_finite() || !hi.is_finite() || hi <= lo {
                continue;
            }

            // Merge sorted abscissas from both polylines inside [lo, hi].
            let mut us: Vec<f64> = Vec::with_capacity(p_run.len() + c_run.len() + 2);
            us.push(lo);
            for &(u, _) in p_run {
                if u > lo && u < hi {
                    us.push(u);
                }
            }
            for &(u, _) in c_run {
                if u > lo && u < hi {
                    us.push(u);
                }
            }
            us.push(hi);
            us.sort_by(f64::total_cmp);
            us.dedup_by(|a, b| same_x(*a, *b));
            if us.len() < 2 {
                continue;
            }

            let mut p_cur = 0usize;
            let mut c_cur = 0usize;
            let samples: Vec<(f64, f64, f64)> = us
                .into_iter()
                .map(|u| {
                    let py = eval_polyline_sorted(p_run, u, &mut p_cur);
                    let cy = eval_polyline_sorted(c_run, u, &mut c_cur);
                    (u, py, cy)
                })
                .collect();

            let mut active_sign: i8 = 0;
            let mut upper: Vec<(f64, f64)> = Vec::new();
            let mut lower: Vec<(f64, f64)> = Vec::new();

            let flush_active = |sign: i8,
                                upper: &mut Vec<(f64, f64)>,
                                lower: &mut Vec<(f64, f64)>,
                                up_b: &mut PathBuilder,
                                dn_b: &mut PathBuilder,
                                hu: &mut bool,
                                hd: &mut bool| {
                if sign > 0 {
                    flush_lobe(up_b, upper, lower, hu);
                } else if sign < 0 {
                    flush_lobe(dn_b, upper, lower, hd);
                } else {
                    upper.clear();
                    lower.clear();
                }
            };

            for pair in samples.windows(2) {
                let (u0, p0, c0) = pair[0];
                let (u1, p1, c1) = pair[1];
                let d0 = p0 - c0;
                let d1 = p1 - c1;
                if !d0.is_finite() || !d1.is_finite() {
                    flush_active(
                        active_sign,
                        &mut upper,
                        &mut lower,
                        &mut up_builder,
                        &mut down_builder,
                        &mut has_up,
                        &mut has_down,
                    );
                    active_sign = 0;
                    continue;
                }
                let x0 = map_u(u0);
                let x1 = map_u(u1);
                let yp0 = map_y(p0);
                let yc0 = map_y(c0);
                let yp1 = map_y(p1);
                let yc1 = map_y(c1);
                if !x0.is_finite()
                    || !x1.is_finite()
                    || !yp0.is_finite()
                    || !yc0.is_finite()
                    || !yp1.is_finite()
                    || !yc1.is_finite()
                {
                    flush_active(
                        active_sign,
                        &mut upper,
                        &mut lower,
                        &mut up_builder,
                        &mut down_builder,
                        &mut has_up,
                        &mut has_down,
                    );
                    active_sign = 0;
                    continue;
                }

                let seg_sign = if d0 > 0.0 || (d0 == 0.0 && d1 > 0.0) {
                    1
                } else if d0 < 0.0 || (d0 == 0.0 && d1 < 0.0) {
                    -1
                } else {
                    0
                };
                if seg_sign == 0 {
                    flush_active(
                        active_sign,
                        &mut upper,
                        &mut lower,
                        &mut up_builder,
                        &mut down_builder,
                        &mut has_up,
                        &mut has_down,
                    );
                    active_sign = 0;
                    continue;
                }

                if active_sign != seg_sign {
                    flush_active(
                        active_sign,
                        &mut upper,
                        &mut lower,
                        &mut up_builder,
                        &mut down_builder,
                        &mut has_up,
                        &mut has_down,
                    );
                    active_sign = seg_sign;
                    upper.push((x0, yp0));
                    lower.push((x0, yc0));
                }

                if (d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0) {
                    let frac = (d0 / (d0 - d1)).clamp(0.0, 1.0);
                    let xc = x0 + (x1 - x0) * frac;
                    let yc = yp0 + (yp1 - yp0) * frac;
                    upper.push((xc, yc));
                    lower.push((xc, yc));
                    flush_active(
                        active_sign,
                        &mut upper,
                        &mut lower,
                        &mut up_builder,
                        &mut down_builder,
                        &mut has_up,
                        &mut has_down,
                    );
                    active_sign = if d1 > 0.0 { 1 } else { -1 };
                    upper.push((xc, yc));
                    lower.push((xc, yc));
                }

                upper.push((x1, yp1));
                lower.push((x1, yc1));
            }

            flush_active(
                active_sign,
                &mut upper,
                &mut lower,
                &mut up_builder,
                &mut down_builder,
                &mut has_up,
                &mut has_down,
            );
        }
    }

    if has_up && let Ok(path) = up_builder.build() {
        window.paint_path(path, color_to_hsla(up_color.with_alpha(alpha)));
    }
    if has_down && let Ok(path) = down_builder.build() {
        window.paint_path(path, color_to_hsla(down_color.with_alpha(alpha)));
    }
}

/// Paints a single-color translucent envelope band between `lower_runs` and
/// `upper_runs` (used for 30D / 52W historical min-max ranges).
#[allow(clippy::too_many_arguments)]
fn paint_band_fill(
    window: &mut Window,
    lower_runs: &[Vec<(f64, f64)>],
    upper_runs: &[Vec<(f64, f64)>],
    map_u: impl Fn(f64) -> f64,
    map_y: impl Fn(f64) -> f64,
    fill_color: Color,
) {
    if fill_color.a() == 0 || lower_runs.is_empty() || upper_runs.is_empty() {
        return;
    }
    let mut builder = PathBuilder::fill();
    let mut has_poly = false;

    for l_run in lower_runs {
        if l_run.len() < 2 {
            continue;
        }
        let l_lo = l_run[0].0;
        let l_hi = l_run[l_run.len() - 1].0;
        for u_run in upper_runs {
            if u_run.len() < 2 {
                continue;
            }
            let lo = l_lo.max(u_run[0].0);
            let hi = l_hi.min(u_run[u_run.len() - 1].0);
            if !lo.is_finite() || !hi.is_finite() || hi <= lo {
                continue;
            }

            let mut us: Vec<f64> = Vec::with_capacity(l_run.len() + u_run.len() + 2);
            us.push(lo);
            for &(u, _) in l_run {
                if u > lo && u < hi {
                    us.push(u);
                }
            }
            for &(u, _) in u_run {
                if u > lo && u < hi {
                    us.push(u);
                }
            }
            us.push(hi);
            us.sort_by(f64::total_cmp);
            us.dedup_by(|a, b| same_x(*a, *b));
            if us.len() < 2 {
                continue;
            }

            let mut l_cur = 0usize;
            let mut u_cur = 0usize;
            let mut upper: Vec<(f64, f64)> = Vec::with_capacity(us.len());
            let mut lower: Vec<(f64, f64)> = Vec::with_capacity(us.len());
            for u in us {
                let ly = eval_polyline_sorted(l_run, u, &mut l_cur);
                let uy = eval_polyline_sorted(u_run, u, &mut u_cur);
                let x = map_u(u);
                let y_hi = map_y(ly.max(uy));
                let y_lo = map_y(ly.min(uy));
                if x.is_finite() && y_hi.is_finite() && y_lo.is_finite() {
                    upper.push((x, y_hi));
                    lower.push((x, y_lo));
                } else {
                    flush_lobe(&mut builder, &mut upper, &mut lower, &mut has_poly);
                }
            }
            flush_lobe(&mut builder, &mut upper, &mut lower, &mut has_poly);
        }
    }

    if has_poly && let Ok(path) = builder.build() {
        window.paint_path(path, color_to_hsla(fill_color));
    }
}

fn paint_series_stroke(
    window: &mut Window,
    runs: &[Vec<(f64, f64)>],
    line: &gpui_klinechart::LineStyle,
    map_u: impl Fn(f64) -> f64,
    map_y: impl Fn(f64) -> f64,
) {
    let color = color_to_hsla(line.color);
    let width = line.width.max(0.5);
    let mut has_stroke = false;
    let mut builder = PathBuilder::stroke(px(width));
    if matches!(line.pattern, LinePattern::Dashed { .. }) {
        let mut span = 0.0_f64;
        for run in runs {
            for pair in run.windows(2) {
                let dx = map_u(pair[1].0) - map_u(pair[0].0);
                let dy = map_y(pair[1].1) - map_y(pair[0].1);
                if dx.is_finite() && dy.is_finite() {
                    span += dx.hypot(dy);
                }
            }
        }
        if let Some((dash, gap)) = resolve_dash_array(line.pattern, span) {
            builder = builder.dash_array(&[px(dash), px(gap)]);
        }
    }
    for run in runs {
        if run.len() < 2 {
            continue;
        }
        let mut started = false;
        for &(u, y) in run {
            let x = map_u(u);
            let py = map_y(y);
            if !x.is_finite() || !py.is_finite() {
                started = false;
                continue;
            }
            if !started {
                builder.move_to(point(px(x as f32), px(py as f32)));
                started = true;
            } else {
                builder.line_to(point(px(x as f32), px(py as f32)));
            }
            has_stroke = true;
        }
    }
    if has_stroke && let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn compute_legend_hits(
    window: &mut Window,
    rect: Bounds<Pixels>,
    series: &[TermSeries],
    style: &TermStructureStyle,
    text_cache: Option<&ChartRenderCache>,
) -> Vec<LegendChipHit> {
    let mut hits = Vec::with_capacity(series.len());
    let mut cursor_x = f32::from(rect.origin.x);
    let max_x = cursor_x + f32::from(rect.size.width);
    let y0 = f32::from(rect.origin.y);
    let font_size = (style.label_font_size - 0.5).max(9.5);
    let chip_h = (font_size * 1.65).max(20.0);
    let cy = y0 + (f32::from(rect.size.height) - chip_h) * 0.5;

    for s in series {
        let fg = if s.visible {
            style.legend_text_color
        } else {
            style.axis_text_color.with_alpha(150)
        };
        let shaped = shape_text(
            window,
            &s.name,
            font_size,
            color_to_hsla(fg),
            FontWeight::MEDIUM,
            &style.font_family,
            text_cache,
        );
        let chip_w = 10.0 + 12.0 + 6.0 + f32::from(shaped.width) + 8.0;
        if cursor_x + chip_w > max_x && !hits.is_empty() {
            break;
        }
        let chip_bounds = Bounds::new(point(px(cursor_x), px(cy)), size(px(chip_w), px(chip_h)));
        hits.push(LegendChipHit {
            series_id: s.id.clone(),
            bounds: chip_bounds,
        });
        cursor_x += chip_w + 6.0;
    }
    hits
}

fn paint_legend_strip(
    window: &mut Window,
    cx: &mut App,
    rect: Bounds<Pixels>,
    series: &[TermSeries],
    style: &TermStructureStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    let mut painted = 0usize;
    let mut cursor_x = f32::from(rect.origin.x);
    let max_x = cursor_x + f32::from(rect.size.width);
    let y0 = f32::from(rect.origin.y);
    let font_size = (style.label_font_size - 0.5).max(9.5);
    let chip_h = (font_size * 1.65).max(20.0);
    let cy = y0 + (f32::from(rect.size.height) - chip_h) * 0.5;

    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        for s in series {
            let fg = if s.visible {
                style.legend_text_color
            } else {
                style.axis_text_color.with_alpha(150)
            };
            let swatch = if s.visible {
                s.line.color
            } else {
                s.line.color.with_alpha(95)
            };
            let shaped = shape_text(
                window,
                &s.name,
                font_size,
                color_to_hsla(fg),
                FontWeight::MEDIUM,
                &style.font_family,
                text_cache,
            );
            let chip_w = 10.0 + 12.0 + 6.0 + f32::from(shaped.width) + 8.0;
            if cursor_x + chip_w > max_x && painted > 0 {
                break;
            }
            let chip_bounds =
                Bounds::new(point(px(cursor_x), px(cy)), size(px(chip_w), px(chip_h)));
            let chip_bg = if s.visible {
                style.grid_color.with_alpha(110)
            } else {
                style.grid_color.with_alpha(38)
            };
            let chip_border = if s.visible {
                s.line.color.with_alpha(120)
            } else {
                style.grid_color.with_alpha(110)
            };
            window.paint_quad(
                fill(chip_bounds, color_to_hsla(chip_bg))
                    .corner_radii(Corners::all(px(4.0)))
                    .border_color(color_to_hsla(chip_border))
                    .border_widths(Edges::all(px(1.0))),
            );
            // Swatch line segment.
            let swatch_line = make_line(swatch, 2.0, s.line.pattern);
            paint_horizontal_line(
                window,
                f64::from(cursor_x + 7.0),
                f64::from(cursor_x + 19.0),
                f64::from(cy + chip_h * 0.5),
                &swatch_line,
            );
            let text_y = cy + (chip_h - font_size * 1.25) * 0.5;
            let _ = shaped.paint(
                point(px(cursor_x + 25.0), px(text_y)),
                px(font_size * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            painted += 1;
            cursor_x += chip_w + 6.0;
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct TermRenderCacheKey {
    pub(super) data_revision: u64,
    pub(super) style_revision: u64,
    pub(super) bounds_key: [u32; 4],
}

pub(super) struct TermPreparedFrame {
    pub(super) sampled_runs: Vec<Option<PolylineRuns>>,
    pub(super) marker_pts: Vec<Option<Polyline>>,
    pub(super) y_range: Option<(f64, f64)>,
    pub(super) layout: Option<TermLayout>,
    pub(super) legend_hits: Vec<LegendChipHit>,
}

pub(super) struct TermRenderCache {
    pub(super) key: TermRenderCacheKey,
    pub(super) frame: TermPreparedFrame,
}

fn prepare_term_frame(
    series: &[TermSeries],
    style: &TermStructureStyle,
    slots: &[CanonicalSlot],
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> TermPreparedFrame {
    let (u_min, u_max) = u_bounds(slots, style.x_axis_mode);

    let mut sampled_runs: Vec<Option<PolylineRuns>> = Vec::with_capacity(series.len());
    let mut marker_pts: Vec<Option<Polyline>> = Vec::with_capacity(series.len());

    for s in series {
        if !s.visible {
            sampled_runs.push(None);
            marker_pts.push(None);
            continue;
        }
        let (runs, markers) = prepare_series_runs(s, slots, style.x_axis_mode);
        let sampled: Vec<Vec<(f64, f64)>> = runs
            .iter()
            .map(|r| sample_run(r, style.interpolation))
            .collect();
        sampled_runs.push(Some(sampled));
        marker_pts.push(Some(markers));
    }

    let y_range = compute_y_bounds(&sampled_runs, style.padding_fraction);
    let y_axis_w = estimate_y_axis_width(y_range, style, text_cache, window);
    let layout = TermLayout::compute(bounds, series, style, u_min, u_max, y_axis_w);
    let legend_hits = layout
        .and_then(|l| l.legend_rect)
        .map(|rect| compute_legend_hits(window, rect, series, style, text_cache))
        .unwrap_or_default();
    TermPreparedFrame {
        sampled_runs,
        marker_pts,
        y_range,
        layout,
        legend_hits,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ensure_term_frame(
    series: &[TermSeries],
    style: &TermStructureStyle,
    slots: &[CanonicalSlot],
    cache_cell: &std::cell::RefCell<Option<TermRenderCache>>,
    data_revision: u64,
    style_revision: u64,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> (Option<TermLayout>, Vec<LegendChipHit>) {
    if style.validate().is_err() {
        *cache_cell.borrow_mut() = None;
        return (None, Vec::new());
    }
    let bx0 = f32::from(bounds.origin.x) as f64;
    let by0 = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    if !bx0.is_finite()
        || !by0.is_finite()
        || !bw.is_finite()
        || !bh.is_finite()
        || bw <= 0.0
        || bh <= 0.0
    {
        *cache_cell.borrow_mut() = None;
        return (None, Vec::new());
    }

    let key = TermRenderCacheKey {
        data_revision,
        style_revision,
        bounds_key: bounds_cache_key(bounds),
    };
    let is_hit = {
        let borrow = cache_cell.borrow();
        borrow.as_ref().is_some_and(|entry| entry.key == key)
    };
    if !is_hit {
        #[cfg(test)]
        if let Some(counter) = rebuild_counter {
            counter.set(counter.get() + 1);
        }
        let frame = prepare_term_frame(series, style, slots, bounds, text_cache, window);
        *cache_cell.borrow_mut() = Some(TermRenderCache { key, frame });
    }
    let borrow = cache_cell.borrow();
    let entry = borrow.as_ref().expect("cache populated above");
    (entry.frame.layout, entry.frame.legend_hits.clone())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_term_structure_from_cache(
    series: &[TermSeries],
    style: &TermStructureStyle,
    hover: Option<&TermHoverInfo>,
    slots: &[CanonicalSlot],
    cache_cell: &std::cell::RefCell<Option<TermRenderCache>>,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let borrow = cache_cell.borrow();
    let Some(entry) = borrow.as_ref() else {
        return;
    };
    paint_term_structure_prepared(
        series,
        style,
        hover,
        slots,
        &entry.frame,
        bounds,
        text_cache,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_term_structure_cached(
    series: &[TermSeries],
    style: &TermStructureStyle,
    hover: Option<&TermHoverInfo>,
    cached_slots: Option<&[CanonicalSlot]>,
    render_cache: Option<(&std::cell::RefCell<Option<TermRenderCache>>, u64, u64)>,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let owned_slots;
    let slots = if let Some(s) = cached_slots {
        s
    } else {
        owned_slots = collect_canonical_slots(series);
        &owned_slots
    };

    if let Some((cache_cell, data_revision, style_revision)) = render_cache {
        let _ = ensure_term_frame(
            series,
            style,
            slots,
            cache_cell,
            data_revision,
            style_revision,
            text_cache,
            #[cfg(test)]
            rebuild_counter,
            bounds,
            window,
        );
        paint_term_structure_from_cache(
            series, style, hover, slots, cache_cell, text_cache, bounds, window, cx,
        );
        return;
    }

    if style.validate().is_err() {
        return;
    }
    let bx0 = f32::from(bounds.origin.x) as f64;
    let by0 = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    if !bx0.is_finite()
        || !by0.is_finite()
        || !bw.is_finite()
        || !bh.is_finite()
        || bw <= 0.0
        || bh <= 0.0
    {
        return;
    }

    let frame = prepare_term_frame(series, style, slots, bounds, text_cache, window);
    paint_term_structure_prepared(
        series, style, hover, slots, &frame, bounds, text_cache, window, cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_term_structure_prepared(
    series: &[TermSeries],
    style: &TermStructureStyle,
    hover: Option<&TermHoverInfo>,
    slots: &[CanonicalSlot],
    prepared: &TermPreparedFrame,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layout) = prepared.layout else {
        return;
    };
    let sampled_runs = &prepared.sampled_runs;
    let marker_pts = &prepared.marker_pts;
    let y_range = prepared.y_range;
    let u_min = layout.u_min;
    let u_max = layout.u_max;

    let grid_line = make_line(style.grid_color, 1.0, LinePattern::Solid);

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        // Background fill.
        window.paint_quad(fill(bounds, color_to_hsla(style.background)));

        // Optional clickable legend strip.
        if let Some(legend_rect) = layout.legend_rect {
            paint_legend_strip(window, cx, legend_rect, series, style, text_cache);
        }

        let plot = layout.plot;
        let px0 = layout.plot_x0();
        let py0 = layout.plot_y0();
        let pw = layout.plot_w();
        let ph = layout.plot_h();

        // Precompute proportional X ticks so vertical grid lines and bottom axis stay aligned.
        let prop_ticks = if style.x_axis_mode == TermXAxisMode::Proportional {
            if u_max > u_min {
                let max_ticks = (pw / 72.0).floor().clamp(2.0, 10.0) as usize;
                nice_axis_ticks(u_min, u_max, max_ticks)
            } else if !slots.is_empty() && u_min.is_finite() {
                vec![u_min]
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // Resolve active hover slot (if any) by matching X.
        let resolved_hover = hover.and_then(|h| {
            let idx = slots
                .get(h.slot_index)
                .filter(|s| same_x(s.x, h.x))
                .map(|_| h.slot_index)
                .or_else(|| slot_index_for_x(slots, h.x))?;
            Some((idx, &slots[idx], h.cursor_local))
        });

        window.with_content_mask(Some(ContentMask { bounds: plot }), |window| {
            // Vertical grid lines.
            if style.show_grid {
                match style.x_axis_mode {
                    TermXAxisMode::Proportional => {
                        for &t in &prop_ticks {
                            paint_vertical_line(window, layout.map_u(t), py0, py0 + ph, &grid_line);
                        }
                    }
                    TermXAxisMode::Categorical => {
                        for (idx, slot) in slots.iter().enumerate() {
                            let gx = layout.map_u(layout.slot_u(idx, slot.x));
                            paint_vertical_line(window, gx, py0, py0 + ph, &grid_line);
                        }
                    }
                }
            }

            if let Some((y_min, y_max)) = y_range {
                let y_span = y_max - y_min;
                let map_y = |v: f64| py0 + ((y_max - v) / y_span) * ph;

                // Horizontal grid lines.
                if style.show_grid {
                    for tick in nice_axis_ticks(y_min, y_max, 5) {
                        paint_horizontal_line(window, px0, px0 + pw, map_y(tick), &grid_line);
                    }
                }

                // Historical range envelope bands painted behind spread fills and series strokes.
                for band in &style.band_fills {
                    if band.lower_idx != band.upper_idx
                        && let (Some(Some(l_runs)), Some(Some(u_runs))) = (
                            sampled_runs.get(band.lower_idx),
                            sampled_runs.get(band.upper_idx),
                        )
                    {
                        paint_band_fill(
                            window,
                            l_runs,
                            u_runs,
                            |u| layout.map_u(u),
                            map_y,
                            band.fill_color,
                        );
                    }
                }

                // Crossing-split spread fill between two visible series.
                if let Some((p_idx, c_idx)) = style.spread_fill
                    && p_idx != c_idx
                    && let (Some(Some(p_runs)), Some(Some(c_runs))) =
                        (sampled_runs.get(p_idx), sampled_runs.get(c_idx))
                {
                    paint_spread_fill(
                        window,
                        p_runs,
                        c_runs,
                        |u| layout.map_u(u),
                        map_y,
                        style.palette.up,
                        style.palette.down,
                        style.spread_fill_alpha,
                    );
                }

                // Optional vertical reference line (e.g. ATM strike).
                if let Some(ref rx) = style.reference_x
                    && let Some(ref_px) = layout.map_x_ref(rx.x, slots)
                {
                    paint_vertical_line(window, ref_px, py0, py0 + ph, &rx.line);
                    if !rx.label.is_empty() {
                        paint_pill_badge(
                            window,
                            cx,
                            &rx.label,
                            ref_px as f32,
                            py0 as f32 + 6.0,
                            plot,
                            style.tooltip_bg,
                            rx.line.color.with_alpha(185),
                            rx.line.color,
                            (style.label_font_size - 1.0).max(9.0),
                            &style.font_family,
                            text_cache,
                        );
                    }
                }

                // Optional horizontal reference lines (e.g. 20D HV or policy target rate).
                for ry in &style.reference_y {
                    let ref_py = map_y(ry.y);
                    if ref_py.is_finite() && ref_py >= py0 && ref_py <= py0 + ph {
                        paint_horizontal_line(window, px0, px0 + pw, ref_py, &ry.line);
                        if !ry.label.is_empty() {
                            let badge_font = (style.label_font_size - 1.0).max(9.0);
                            paint_pill_badge(
                                window,
                                cx,
                                &ry.label,
                                (px0 + pw) as f32 - 44.0,
                                (ref_py as f32 - badge_font - 6.0).max(py0 as f32 + 2.0),
                                plot,
                                style.tooltip_bg,
                                ry.line.color.with_alpha(185),
                                ry.line.color,
                                badge_font,
                                &style.font_family,
                                text_cache,
                            );
                        }
                    }
                }

                // Paint secondary series first, first visible series last on top for crisp hierarchy.
                let top_idx = series.iter().position(|s| s.visible);
                let mut draw_order: Vec<usize> = (0..series.len())
                    .filter(|&i| series[i].visible && Some(i) != top_idx)
                    .collect();
                if let Some(first_vis) = top_idx {
                    draw_order.push(first_vis);
                }

                for idx in draw_order {
                    let s = &series[idx];
                    if let Some(Some(runs)) = sampled_runs.get(idx) {
                        paint_series_stroke(window, runs, &s.line, |u| layout.map_u(u), map_y);
                    }
                    if s.show_markers
                        && let Some(Some(markers)) = marker_pts.get(idx)
                    {
                        for &(u, y) in markers {
                            paint_dot(
                                window,
                                layout.map_u(u),
                                map_y(y),
                                MARKER_RADIUS,
                                s.line.color,
                                style.background,
                                1.5,
                            );
                        }
                    } else if let Some(Some(markers)) = marker_pts.get(idx)
                        && markers.len() == 1
                    {
                        let (u, y) = markers[0];
                        paint_dot(
                            window,
                            layout.map_u(u),
                            map_y(y),
                            MARKER_RADIUS,
                            s.line.color,
                            style.background,
                            1.5,
                        );
                    }
                }

                // Hover guide line & emphasized dots on each visible series (interpolating from cached runs).
                if let Some((slot_idx, slot, _)) = resolved_hover {
                    let hover_u = layout.slot_u(slot_idx, slot.x);
                    let hx = layout.map_u(hover_u);
                    let cross = make_line(
                        style.crosshair_color,
                        1.0,
                        LinePattern::Dashed {
                            dash: 3.0,
                            gap: 3.0,
                        },
                    );
                    paint_vertical_line(window, hx, py0, py0 + ph, &cross);
                    for (idx, s) in series.iter().enumerate() {
                        if !s.visible {
                            continue;
                        }
                        if let Some(Some(runs)) = sampled_runs.get(idx)
                            && let Some(val) = eval_series_runs_at_u(runs, hover_u)
                        {
                            paint_dot(
                                window,
                                hx,
                                map_y(val),
                                HOVER_MARKER_RADIUS,
                                s.line.color,
                                style.background,
                                1.5,
                            );
                        }
                    }
                }
            }

            // Crisp plot right & bottom dividers.
            paint_horizontal_line(window, px0, px0 + pw, py0 + ph - 0.5, &grid_line);
            paint_vertical_line(window, px0 + pw - 0.5, py0, py0 + ph, &grid_line);
        });

        // Right Y-axis labels.
        if layout.y_axis_width > 0.0
            && let Some((y_min, y_max)) = y_range
        {
            let axis_bounds = Bounds::new(
                point(px((px0 + pw) as f32), px(py0 as f32)),
                size(px(layout.y_axis_width as f32), px(ph as f32)),
            );
            let y_span = y_max - y_min;
            let map_y = |v: f64| py0 + ((y_max - v) / y_span) * ph;
            let axis_color = color_to_hsla(style.axis_text_color);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: axis_bounds,
                }),
                |window| {
                    for tick in nice_axis_ticks(y_min, y_max, 5) {
                        let gy = map_y(tick) as f32;
                        let min_y = py0 as f32 + 1.0;
                        let max_y = ((py0 + ph) as f32 - style.label_font_size * 1.25).max(min_y);
                        let ly = (gy - style.label_font_size * 0.6).clamp(min_y, max_y);
                        paint_text(
                            window,
                            cx,
                            &format_value(tick, style, 2),
                            ((px0 + pw + 7.0) as f32, ly),
                            TextAlign::Left,
                            None,
                            style.label_font_size,
                            axis_color,
                            FontWeight::NORMAL,
                            &style.font_family,
                            text_cache,
                        );
                    }
                },
            );
        }

        // Bottom X-axis labels (non-overlapping in both modes).
        if let Some(x_rect) = layout.x_axis {
            let axis_color = color_to_hsla(style.axis_text_color);
            let min_x = f32::from(x_rect.origin.x);
            let max_x = min_x + f32::from(x_rect.size.width);
            let ty = f32::from(x_rect.origin.y) + 5.0;
            window.with_content_mask(Some(ContentMask { bounds: x_rect }), |window| {
                let mut last_right = f32::NEG_INFINITY;
                let items: Vec<(f32, String)> = match style.x_axis_mode {
                    TermXAxisMode::Proportional => prop_ticks
                        .iter()
                        .map(|&t| (layout.map_u(t) as f32, format_axis_number(t)))
                        .collect(),
                    TermXAxisMode::Categorical => slots
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (layout.map_u(layout.slot_u(i, s.x)) as f32, s.label.clone()))
                        .collect(),
                };
                for (cx_px, label) in items {
                    let shaped = shape_text(
                        window,
                        &label,
                        style.label_font_size,
                        axis_color,
                        FontWeight::NORMAL,
                        &style.font_family,
                        text_cache,
                    );
                    let lw = f32::from(shaped.width);
                    let lx = (cx_px - lw * 0.5).clamp(min_x, (max_x - lw).max(min_x));
                    if lx < last_right + 8.0 {
                        continue;
                    }
                    let _ = shaped.paint(
                        point(px(lx), px(ty)),
                        px(style.label_font_size * 1.25),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    last_right = lx + lw;
                }

                // Active X pill badge when hovering.
                if let Some((slot_idx, slot, _)) = resolved_hover {
                    let hx = layout.map_u(layout.slot_u(slot_idx, slot.x)) as f32;
                    paint_pill_badge(
                        window,
                        cx,
                        &slot.label,
                        hx,
                        f32::from(x_rect.origin.y) + 2.0,
                        x_rect,
                        style.tooltip_bg,
                        style.crosshair_color,
                        style.legend_text_color,
                        (style.label_font_size - 0.5).max(9.0),
                        &style.font_family,
                        text_cache,
                    );
                }
            });
        }

        // Hover comparison tooltip card.
        if style.show_tooltip
            && let Some((slot_idx, slot, cursor_local)) = resolved_hover
        {
            let mut owned_lines: Vec<(String, Color, FontWeight)> =
                Vec::with_capacity(series.len() + 2);
            owned_lines.push((
                slot.label.clone(),
                style.legend_text_color,
                FontWeight::SEMIBOLD,
            ));

            let hover_u = layout.slot_u(slot_idx, slot.x);
            let mut base_val: Option<f64> = None;
            for (idx, s) in series.iter().enumerate() {
                if !s.visible {
                    continue;
                }
                let Some(Some(runs)) = sampled_runs.get(idx) else {
                    continue;
                };
                let Some(val) = eval_series_runs_at_u(runs, hover_u) else {
                    continue;
                };
                if base_val.is_none() {
                    base_val = Some(val);
                    owned_lines.push((
                        format!("{}: {}", s.name, format_value(val, style, 2)),
                        s.line.color,
                        FontWeight::MEDIUM,
                    ));
                } else if let Some(b_val) = base_val {
                    let delta = (val - b_val) * style.delta_scale;
                    let delta_str =
                        format_signed_delta(delta, &style.delta_unit, style.delta_scale);
                    owned_lines.push((
                        format!("{}: {}  ({delta_str})", s.name, format_value(val, style, 2)),
                        s.line.color,
                        FontWeight::NORMAL,
                    ));
                }
            }

            // Explicit envelope band range readouts when configured.
            for band in &style.band_fills {
                if band.lower_idx != band.upper_idx
                    && let (Some(ls), Some(us)) =
                        (series.get(band.lower_idx), series.get(band.upper_idx))
                    && ls.visible
                    && us.visible
                    && let (Some(Some(l_runs)), Some(Some(u_runs))) = (
                        sampled_runs.get(band.lower_idx),
                        sampled_runs.get(band.upper_idx),
                    )
                    && let (Some(lv), Some(uv)) = (
                        eval_series_runs_at_u(l_runs, hover_u),
                        eval_series_runs_at_u(u_runs, hover_u),
                    )
                {
                    let lo = lv.min(uv);
                    let hi = lv.max(uv);
                    let band_lbl = if band.label.is_empty() {
                        format!("{} – {}", ls.name, us.name)
                    } else {
                        band.label.clone()
                    };
                    owned_lines.push((
                        format!(
                            "{band_lbl}: {} – {}",
                            format_value(lo, style, 2),
                            format_value(hi, style, 2)
                        ),
                        style.axis_text_color,
                        FontWeight::NORMAL,
                    ));
                }
            }

            // Explicit spread readout when two series are compared via spread_fill.
            if let Some((p_idx, c_idx)) = style.spread_fill
                && p_idx != c_idx
                && let (Some(ps), Some(cs)) = (series.get(p_idx), series.get(c_idx))
                && ps.visible
                && cs.visible
                && let (Some(Some(p_runs)), Some(Some(c_runs))) =
                    (sampled_runs.get(p_idx), sampled_runs.get(c_idx))
                && let (Some(pv), Some(cv)) = (
                    eval_series_runs_at_u(p_runs, hover_u),
                    eval_series_runs_at_u(c_runs, hover_u),
                )
            {
                let spread_str = format_signed_delta(
                    (pv - cv) * style.delta_scale,
                    &style.delta_unit,
                    style.delta_scale,
                );
                owned_lines.push((
                    format!("Spread ({} − {}): {spread_str}", ps.name, cs.name),
                    style.palette.for_values(pv, cv),
                    FontWeight::MEDIUM,
                ));
            }

            if owned_lines.len() > 1 {
                let refs: Vec<(&str, Color, FontWeight)> = owned_lines
                    .iter()
                    .map(|(text, color, weight)| (text.as_str(), *color, *weight))
                    .collect();
                let anchor_x = layout.map_u(layout.slot_u(slot_idx, slot.x)) as f32;
                let anchor_y = f32::from(bounds.origin.y) + cursor_local.1;
                paint_tooltip_card(
                    window,
                    cx,
                    anchor_x,
                    anchor_y,
                    plot,
                    &refs,
                    style.tooltip_bg,
                    style.tooltip_border,
                    style.label_font_size,
                    &style.font_family,
                    text_cache,
                );
            }
        }
    });
}
