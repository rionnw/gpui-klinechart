//! Internal rendering, typography, tooltip, tick-generation, formatting, and
//! downsampling utilities shared across `gpui-klinechart-charts` modules.

#[cfg(any(feature = "sparkline", feature = "equity"))]
use std::ops::Range;
#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
use std::sync::Arc;

#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
use gpui_kit::PathBuilder;
#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
use gpui_kit::{
    App, ContentMask, Corners, Edges, FontWeight, Pixels, ShapedLine, SharedString, TextAlign,
    TextRun, font,
};
use gpui_kit::{Bounds, Hsla, Window, fill, point, px, rgba, size};
#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
use gpui_klinechart::ChartRenderCache;
use gpui_klinechart::Color;
#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
use gpui_klinechart::{LinePattern, LineStyle};

#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
pub(crate) const MAX_DASH_SEGMENTS: f64 = 2_048.0;

#[inline]
pub(crate) fn color_to_hsla(color: Color) -> Hsla {
    Hsla::from(rgba(color.to_rgba_u32()))
}

#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
#[inline]
pub(crate) fn opt_arc_eq<T: ?Sized>(left: &Option<Arc<T>>, right: &Option<Arc<T>>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(any(
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation"
))]
#[inline]
pub(crate) fn bounds_cache_key(bounds: Bounds<Pixels>) -> [u32; 4] {
    let norm = |p: Pixels| {
        let v = f32::from(p);
        if v == 0.0 {
            0.0_f32.to_bits()
        } else {
            v.to_bits()
        }
    };
    [
        norm(bounds.origin.x),
        norm(bounds.origin.y),
        norm(bounds.size.width),
        norm(bounds.size.height),
    ]
}

#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
#[inline]
pub(crate) fn make_line(color: Color, width: f32, pattern: LinePattern) -> LineStyle {
    let mut line = LineStyle::default();
    line.color = color;
    line.width = width;
    line.pattern = pattern;
    line
}

#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
pub(crate) fn resolve_dash_array(pattern: LinePattern, estimated_span: f64) -> Option<(f32, f32)> {
    let LinePattern::Dashed { dash, gap } = pattern else {
        return None;
    };
    if !dash.is_finite() || !gap.is_finite() {
        return None;
    }
    let dash_clamped = dash.max(1.0);
    let gap_clamped = gap.max(1.0);
    let step = f64::from(dash_clamped) + f64::from(gap_clamped);
    if !estimated_span.is_finite() || step <= 0.0 || (estimated_span / step) > MAX_DASH_SEGMENTS {
        return None;
    }
    Some((dash_clamped, gap_clamped))
}

#[cfg(any(
    feature = "sparkline",
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
pub(crate) fn paint_horizontal_line(
    window: &mut Window,
    x0: f64,
    x1: f64,
    y: f64,
    line: &LineStyle,
) {
    if !x0.is_finite() || !x1.is_finite() || !y.is_finite() {
        return;
    }
    let left = x0.min(x1);
    let width = (x1 - x0).abs();
    if width <= 0.0
        || !(left as f32).is_finite()
        || !((left + width) as f32).is_finite()
        || !(y as f32).is_finite()
        || !(width as f32).is_finite()
    {
        return;
    }
    let color = color_to_hsla(line.color);
    let paint_solid = |window: &mut Window| {
        let h = f64::from(line.width).max(0.5);
        window.paint_quad(fill(
            Bounds::new(
                point(px(left as f32), px((y - h * 0.5) as f32)),
                size(px(width as f32), px(h as f32)),
            ),
            color,
        ));
    };
    match line.pattern {
        LinePattern::Solid => paint_solid(window),
        LinePattern::Dashed { .. } => {
            if let Some((dash, gap)) = resolve_dash_array(line.pattern, width) {
                let mut builder = PathBuilder::stroke(px(line.width.max(0.5)));
                builder = builder.dash_array(&[px(dash), px(gap)]);
                builder.move_to(point(px(left as f32), px(y as f32)));
                builder.line_to(point(px((left + width) as f32), px(y as f32)));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            } else {
                paint_solid(window);
            }
        }
        _ => {}
    }
}

#[cfg(any(
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
pub(crate) fn paint_vertical_line(window: &mut Window, x: f64, y0: f64, y1: f64, line: &LineStyle) {
    if !x.is_finite() || !y0.is_finite() || !y1.is_finite() {
        return;
    }
    let top = y0.min(y1);
    let height = (y1 - y0).abs();
    if height <= 0.0
        || !(x as f32).is_finite()
        || !(top as f32).is_finite()
        || !((top + height) as f32).is_finite()
        || !(height as f32).is_finite()
    {
        return;
    }
    let color = color_to_hsla(line.color);
    let paint_solid = |window: &mut Window| {
        let w = f64::from(line.width).max(0.5);
        window.paint_quad(fill(
            Bounds::new(
                point(px((x - w * 0.5) as f32), px(top as f32)),
                size(px(w as f32), px(height as f32)),
            ),
            color,
        ));
    };
    match line.pattern {
        LinePattern::Solid => paint_solid(window),
        LinePattern::Dashed { .. } => {
            if let Some((dash, gap)) = resolve_dash_array(line.pattern, height) {
                let mut builder = PathBuilder::stroke(px(line.width.max(0.5)));
                builder = builder.dash_array(&[px(dash), px(gap)]);
                builder.move_to(point(px(x as f32), px(top as f32)));
                builder.line_to(point(px(x as f32), px((top + height) as f32)));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            } else {
                paint_solid(window);
            }
        }
        _ => {}
    }
}

#[cfg(any(
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff"
))]
pub(crate) fn paint_dot(
    window: &mut Window,
    x: f64,
    y: f64,
    radius: f32,
    color: Color,
    ring: Color,
    ring_width: f32,
) {
    let xf = x as f32;
    let yf = y as f32;
    if !xf.is_finite()
        || !yf.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || !ring_width.is_finite()
        || ring_width < 0.0
    {
        return;
    }
    if ring_width > 0.0 {
        let outer_r = radius + ring_width;
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(xf - outer_r), px(yf - outer_r)),
                    size(px(outer_r * 2.0), px(outer_r * 2.0)),
                ),
                color_to_hsla(ring),
            )
            .corner_radii(Corners::all(px(outer_r))),
        );
    }
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(xf - radius), px(yf - radius)),
                size(px(radius * 2.0), px(radius * 2.0)),
            ),
            color_to_hsla(color),
        )
        .corner_radii(Corners::all(px(radius))),
    );
}

#[cfg(any(
    feature = "equity",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_pill_badge(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    center_x: f32,
    top_y: f32,
    clamp_bounds: Bounds<Pixels>,
    bg: Color,
    border: Color,
    fg: Color,
    font_size: f32,
    font_family: &str,
    text_cache: Option<&ChartRenderCache>,
) {
    if text.is_empty()
        || !center_x.is_finite()
        || !top_y.is_finite()
        || !font_size.is_finite()
        || font_size <= 0.0
    {
        return;
    }
    let shaped = shape_text(
        window,
        text,
        font_size,
        color_to_hsla(fg),
        FontWeight::MEDIUM,
        font_family,
        text_cache,
    );
    let pad_x = 6.0_f32;
    let pad_y = 2.0_f32;
    let line_h = (font_size * 1.3).ceil();
    let w = f32::from(shaped.width) + pad_x * 2.0;
    let h = line_h + pad_y * 2.0;
    let bx0 = f32::from(clamp_bounds.origin.x);
    let by0 = f32::from(clamp_bounds.origin.y);
    let bx1 = bx0 + f32::from(clamp_bounds.size.width);
    let by1 = by0 + f32::from(clamp_bounds.size.height);
    let tx = (center_x - w * 0.5).clamp(bx0 + 2.0, (bx1 - w - 2.0).max(bx0 + 2.0));
    let ty = top_y.clamp(by0 + 2.0, (by1 - h - 2.0).max(by0 + 2.0));
    let pill = Bounds::new(point(px(tx), px(ty)), size(px(w), px(h)));
    window.paint_quad(
        fill(pill, color_to_hsla(bg))
            .corner_radii(Corners::all(px(4.0)))
            .border_color(color_to_hsla(border))
            .border_widths(Edges::all(px(1.0))),
    );
    let _ = shaped.paint(
        point(px(tx + pad_x), px(ty + pad_y)),
        px(line_h),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn shape_text(
    window: &mut Window,
    text: &str,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
    text_cache: Option<&ChartRenderCache>,
) -> ShapedLine {
    let clamped_size = font_size.max(1.0);
    if let Some(cache) = text_cache {
        return cache.shape_text(
            window,
            text,
            clamped_size,
            color,
            weight,
            font_family,
            false,
        );
    }
    let label: SharedString = text.to_owned().into();
    let mut f = font(font_family.to_owned());
    f.weight = weight;
    let run = TextRun {
        len: label.len(),
        font: f,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(label, px(clamped_size), &[run], None)
}

#[cfg(any(
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_text(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    origin: (f32, f32),
    align: TextAlign,
    align_width: Option<Pixels>,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
    text_cache: Option<&ChartRenderCache>,
) {
    if text.is_empty()
        || !origin.0.is_finite()
        || !origin.1.is_finite()
        || !font_size.is_finite()
        || font_size <= 0.0
    {
        return;
    }
    let shaped = shape_text(
        window,
        text,
        font_size,
        color,
        weight,
        font_family,
        text_cache,
    );
    let _ = shaped.paint(
        point(px(origin.0), px(origin.1)),
        px(font_size * 1.25),
        align,
        align_width,
        window,
        cx,
    );
}

#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_tooltip_card(
    window: &mut Window,
    cx: &mut App,
    anchor_x: f32,
    anchor_y: f32,
    container_bounds: Bounds<Pixels>,
    lines: &[(&str, Color, FontWeight)],
    bg: Color,
    border: Color,
    font_size: f32,
    font_family: &str,
    text_cache: Option<&ChartRenderCache>,
) {
    if lines.is_empty()
        || !anchor_x.is_finite()
        || !anchor_y.is_finite()
        || !font_size.is_finite()
        || font_size <= 0.0
    {
        return;
    }
    let c_x0 = f32::from(container_bounds.origin.x);
    let c_y0 = f32::from(container_bounds.origin.y);
    let c_w = f32::from(container_bounds.size.width);
    let c_h = f32::from(container_bounds.size.height);
    if !c_x0.is_finite() || !c_y0.is_finite() || c_w <= 4.0 || c_h <= 4.0 {
        return;
    }

    let pad_x = 10.0_f32;
    let pad_y = 7.0_f32;
    let line_h = (font_size * 1.38).ceil();
    let mut max_text_w = 0.0_f32;
    let mut shaped_lines = Vec::with_capacity(lines.len());
    for &(text, color, weight) in lines {
        let shaped = shape_text(
            window,
            text,
            font_size,
            color_to_hsla(color),
            weight,
            font_family,
            text_cache,
        );
        max_text_w = max_text_w.max(f32::from(shaped.width));
        shaped_lines.push(shaped);
    }

    let card_w = (max_text_w + pad_x * 2.0).min((c_w - 8.0).max(20.0));
    let card_h = (line_h * shaped_lines.len() as f32 + pad_y * 2.0).min((c_h - 8.0).max(20.0));
    let gap = 12.0_f32;

    let mut tx = anchor_x + gap;
    if tx + card_w > c_x0 + c_w - 4.0 {
        tx = anchor_x - card_w - gap;
    }
    tx = tx.clamp(c_x0 + 4.0, (c_x0 + c_w - card_w - 4.0).max(c_x0 + 4.0));

    let mut ty = anchor_y + gap;
    if ty + card_h > c_y0 + c_h - 4.0 {
        ty = anchor_y - card_h - gap;
    }
    ty = ty.clamp(c_y0 + 4.0, (c_y0 + c_h - card_h - 4.0).max(c_y0 + 4.0));

    let card_bounds = Bounds::new(point(px(tx), px(ty)), size(px(card_w), px(card_h)));
    window.paint_quad(
        fill(card_bounds, color_to_hsla(bg))
            .corner_radii(Corners::all(px(5.0)))
            .border_color(color_to_hsla(border))
            .border_widths(Edges::all(px(1.0))),
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: card_bounds,
        }),
        |window| {
            for (i, shaped) in shaped_lines.into_iter().enumerate() {
                let ly = ty + pad_y + i as f32 * line_h;
                let _ = shaped.paint(
                    point(px(tx + pad_x), px(ly)),
                    px(line_h),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        },
    );
}

/// Computes nicely rounded 1/2/5 × 10^k tick positions spanning `[min, max]`.
#[cfg(any(
    feature = "equity",
    feature = "depth",
    feature = "term-structure",
    feature = "payoff",
    feature = "distribution"
))]
pub(crate) fn nice_axis_ticks(min: f64, max: f64, max_ticks: usize) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() || max <= min || max_ticks == 0 {
        return Vec::new();
    }
    let span = max - min;
    if !span.is_finite() || span <= 0.0 {
        return Vec::new();
    }
    if max_ticks == 1 {
        return vec![min + span * 0.5];
    }

    let raw_step = span / max_ticks.saturating_sub(1).max(1) as f64;
    let exp = raw_step.log10().floor();
    let pow10 = 10.0_f64.powf(exp);
    if !pow10.is_finite() || pow10 <= 0.0 {
        return vec![min, max];
    }
    let frac = raw_step / pow10;
    let nice_frac = if frac <= 1.0 {
        1.0
    } else if frac <= 2.0 {
        2.0
    } else if frac <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = nice_frac * pow10;
    if !step.is_finite() || step <= 0.0 {
        return vec![min, max];
    }

    let start = (min / step).ceil() * step;
    let mut ticks = Vec::with_capacity(max_ticks + 2);
    let eps = step * 1e-9;
    let mut v = start;
    let limit = max_ticks + 4;
    while v <= max + eps && ticks.len() < limit {
        if v >= min - eps {
            let normalized = if v.abs() < eps { 0.0 } else { v };
            ticks.push(normalized);
        }
        v += step;
    }
    if ticks.is_empty() {
        ticks.push(min + span * 0.5);
    }
    ticks
}

#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
pub(crate) fn format_signed_pct(value: f64, input_is_percent: bool, decimals: usize) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let pct = if input_is_percent {
        value
    } else {
        value * 100.0
    };
    let threshold = 0.5 * 10.0_f64.powi(-(decimals.min(10) as i32));
    let normalized = if pct.abs() < threshold { 0.0 } else { pct };
    if normalized > 0.0 {
        format!("+{normalized:.decimals$}%")
    } else {
        format!("{normalized:.decimals$}%")
    }
}

#[cfg(any(
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
pub(crate) fn format_compact_number(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let abs = value.abs();
    let sign = if value < 0.0 { "-" } else { "" };
    if abs >= 1e12 {
        format!("{sign}{:.2}T", abs / 1e12)
    } else if abs >= 1e9 {
        format!("{sign}{:.2}B", abs / 1e9)
    } else if abs >= 1e6 {
        format!("{sign}{:.2}M", abs / 1e6)
    } else if abs >= 1e3 {
        format!("{sign}{:.2}K", abs / 1e3)
    } else if abs >= 100.0 {
        format!("{sign}{abs:.0}")
    } else if abs >= 1.0 {
        format!("{sign}{abs:.2}")
    } else if abs == 0.0 {
        "0".to_owned()
    } else {
        format!("{sign}{abs:.4}")
    }
}

#[cfg(any(feature = "sparkline", feature = "equity"))]
fn emit_run_verbatim(values: &[f64], run: Range<usize>, mut visit: impl FnMut(usize, f64)) {
    for (idx, &value) in values[run.clone()].iter().enumerate() {
        visit(run.start + idx, value);
    }
}

/// Zero-allocation overflow-safe Largest-Triangle-Three-Buckets (LTTB)
/// downsampling over a contiguous finite slice `values[run]`.
#[cfg(any(feature = "sparkline", feature = "equity"))]
pub(crate) fn for_each_lttb_point(
    values: &[f64],
    run: Range<usize>,
    target: usize,
    mut visit: impl FnMut(usize, f64),
) {
    let run_len = run.len();
    if run_len <= target {
        emit_run_verbatim(values, run, visit);
        return;
    }
    if target <= 2 {
        visit(run.start, values[run.start]);
        visit(run.end - 1, values[run.end - 1]);
        return;
    }

    let first_val = values[run.start];
    visit(run.start, first_val);
    let mut prev_x = 0.0_f64;
    let mut prev_y = first_val;

    let buckets = target - 2;
    let bucket_size = (run_len - 2) as f64 / buckets as f64;
    let last_offset = run_len - 1;

    for b in 0..buckets {
        let cur_start = 1 + (b as f64 * bucket_size).floor() as usize;
        let cur_end = (1 + ((b + 1) as f64 * bucket_size).floor() as usize)
            .min(last_offset)
            .max(cur_start + 1);

        let (avg_x, avg_y) = if b + 1 == buckets {
            (last_offset as f64, values[run.end - 1])
        } else {
            let next_start = cur_end;
            let next_end = (1 + ((b + 2) as f64 * bucket_size).floor() as usize)
                .min(last_offset)
                .max(next_start + 1);
            let mut mean_x = 0.0_f64;
            let mut mean_y = 0.0_f64;
            for (n, offset) in (next_start..next_end).enumerate() {
                let c = (n + 1) as f64;
                let keep = (c - 1.0) / c;
                mean_x = mean_x * keep + (offset as f64) / c;
                // Divide each term before summing so finite extremes (e.g. f64::MAX) cannot overflow.
                mean_y = mean_y * keep + values[run.start + offset] / c;
            }
            (mean_x, mean_y)
        };

        let mut max_abs = prev_y.abs().max(avg_y.abs());
        for offset in cur_start..cur_end {
            max_abs = max_abs.max(values[run.start + offset].abs());
        }
        let inv_scale = if max_abs > 1e150 { 1.0 / max_abs } else { 1.0 };
        let py_s = prev_y * inv_scale;
        let ay_s = avg_y * inv_scale;
        let dx_pa = prev_x - avg_x;
        let dy_ap = ay_s - py_s;

        let mut best_offset = cur_start;
        let mut best_val = values[run.start + cur_start];
        let mut best_area = -1.0_f64;
        for offset in cur_start..cur_end {
            let val = values[run.start + offset];
            let x = offset as f64;
            let area = (dx_pa * (val * inv_scale - py_s) - (prev_x - x) * dy_ap).abs();
            if area > best_area {
                best_area = area;
                best_offset = offset;
                best_val = val;
            }
        }
        visit(run.start + best_offset, best_val);
        prev_x = best_offset as f64;
        prev_y = best_val;
    }

    visit(run.end - 1, values[run.end - 1]);
}

#[cfg(test)]
mod tests {
    #[cfg(any(feature = "equity", feature = "depth", feature = "term-structure"))]
    #[test]
    fn nice_axis_ticks_generates_clean_bounded_ticks() {
        let ticks = super::nice_axis_ticks(-10.0, 24.0, 5);
        assert!(!ticks.is_empty() && ticks.len() <= 9);
        assert!(ticks.windows(2).all(|w| w[0] < w[1]));
        assert!(super::nice_axis_ticks(5.0, 5.0, 5).is_empty());
        assert!(super::nice_axis_ticks(f64::NAN, 10.0, 5).is_empty());
        assert_eq!(super::nice_axis_ticks(0.0, 10.0, 1), vec![5.0]);
    }

    #[cfg(any(feature = "treemap", feature = "equity", feature = "depth"))]
    #[test]
    fn format_helpers_handle_signs_zero_and_magnitudes() {
        assert_eq!(super::format_signed_pct(2.345, true, 2), "+2.35%");
        assert_eq!(super::format_signed_pct(-0.0001, true, 2), "0.00%");
        assert_eq!(super::format_signed_pct(0.185, false, 1), "+18.5%");
        assert_eq!(super::format_signed_pct(f64::NAN, false, 2), "—");

        assert_eq!(super::format_compact_number(3_250_000_000_000.0), "3.25T");
        assert_eq!(super::format_compact_number(4_200_000_000.0), "4.20B");
        assert_eq!(super::format_compact_number(12_500_000.0), "12.50M");
        assert_eq!(super::format_compact_number(8_400.0), "8.40K");
        assert_eq!(super::format_compact_number(0.0), "0");
    }

    #[cfg(any(feature = "sparkline", feature = "equity"))]
    #[test]
    fn lttb_handles_huge_spike_when_endpoints_are_zero() {
        let values = [0.0, 0.0, 1e308, 0.0, 0.0];
        let mut picked = Vec::new();
        super::for_each_lttb_point(&values, 0..values.len(), 3, |idx, val| {
            picked.push((idx, val));
        });
        assert_eq!(picked, vec![(0, 0.0), (2, 1e308), (4, 0.0)]);
    }

    #[cfg(any(
        feature = "treemap",
        feature = "equity",
        feature = "depth",
        feature = "heatmap",
        feature = "term-structure"
    ))]
    #[gpui_kit::test]
    fn shape_text_reuses_chart_render_cache_and_matches_uncached(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{
            Context, FontWeight, IntoElement, Render, Styled as _, Window, canvas, px, size,
        };
        use gpui_klinechart::ChartRenderCache;
        use std::cell::RefCell;
        use std::rc::Rc;

        let results = Rc::new(RefCell::new(None));
        let cap = Rc::clone(&results);

        type WidthCapture = Rc<RefCell<Option<[f32; 4]>>>;
        struct Host(WidthCapture);
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let cap = Rc::clone(&self.0);
                canvas(
                    |_, _, _| (),
                    move |_, (), window, _| {
                        let cache = ChartRenderCache::new();
                        let fg = super::color_to_hsla(gpui_klinechart::Color::rgb(220, 224, 232));
                        let uncached = super::shape_text(
                            window,
                            "AAPL +2.45%",
                            12.0,
                            fg,
                            FontWeight::SEMIBOLD,
                            ".SystemUIFont",
                            None,
                        );
                        let first = super::shape_text(
                            window,
                            "AAPL +2.45%",
                            12.0,
                            fg,
                            FontWeight::SEMIBOLD,
                            ".SystemUIFont",
                            Some(&cache),
                        );
                        let second = super::shape_text(
                            window,
                            "AAPL +2.45%",
                            12.0,
                            fg,
                            FontWeight::SEMIBOLD,
                            ".SystemUIFont",
                            Some(&cache),
                        );
                        cache.clear();
                        let after_clear = super::shape_text(
                            window,
                            "AAPL +2.45%",
                            12.0,
                            fg,
                            FontWeight::SEMIBOLD,
                            ".SystemUIFont",
                            Some(&cache),
                        );
                        *cap.borrow_mut() = Some([
                            f32::from(uncached.width),
                            f32::from(first.width),
                            f32::from(second.width),
                            f32::from(after_clear.width),
                        ]);
                    },
                )
                .size_full()
            }
        }

        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(200.0), px(100.0)), move |_, _| Host(cap))
            .into();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        let [w_uncached, w_first, w_second, w_cleared] = results.borrow().unwrap();
        assert_eq!(w_uncached, w_first);
        assert_eq!(w_first, w_second);
        assert_eq!(w_second, w_cleared);
    }
}
