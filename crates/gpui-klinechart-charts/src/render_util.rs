//! Internal rendering, typography, tooltip, tick-generation, formatting, and
//! downsampling utilities shared across `gpui-klinechart-charts` modules.
#![allow(dead_code)]

use std::ops::Range;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, Hsla, PathBuilder, Pixels, ShapedLine,
    SharedString, TextAlign, TextRun, Window, fill, font, point, px, rgba, size,
};
use gpui_klinechart::{Color, LinePattern, LineStyle};

pub(crate) const MAX_DASH_SEGMENTS: f64 = 2_048.0;

#[inline]
pub(crate) fn color_to_hsla(color: Color) -> Hsla {
    Hsla::from(rgba(color.to_rgba_u32()))
}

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

pub(crate) fn paint_line_segment(
    window: &mut Window,
    p0: (f64, f64),
    p1: (f64, f64),
    line: &LineStyle,
) {
    if !p0.0.is_finite()
        || !p0.1.is_finite()
        || !p1.0.is_finite()
        || !p1.1.is_finite()
        || !(p0.0 as f32).is_finite()
        || !(p0.1 as f32).is_finite()
        || !(p1.0 as f32).is_finite()
        || !(p1.1 as f32).is_finite()
    {
        return;
    }
    let span = (p1.0 - p0.0).hypot(p1.1 - p0.1);
    if !span.is_finite() || span <= 0.0 {
        return;
    }
    let color = color_to_hsla(line.color);
    let mut builder = PathBuilder::stroke(px(line.width.max(0.5)));
    if matches!(line.pattern, LinePattern::Dashed { .. })
        && let Some((dash, gap)) = resolve_dash_array(line.pattern, span)
    {
        builder = builder.dash_array(&[px(dash), px(gap)]);
    }
    builder.move_to(point(px(p0.0 as f32), px(p0.1 as f32)));
    builder.line_to(point(px(p1.0 as f32), px(p1.1 as f32)));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

pub(crate) fn shape_text(
    window: &mut Window,
    text: &str,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
) -> ShapedLine {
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
        .shape_line(label, px(font_size.max(1.0)), &[run], None)
}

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
) {
    if text.is_empty() || !origin.0.is_finite() || !origin.1.is_finite() || font_size <= 0.0 {
        return;
    }
    let shaped = shape_text(window, text, font_size, color, weight, font_family);
    let _ = shaped.paint(
        point(px(origin.0), px(origin.1)),
        px(font_size * 1.25),
        align,
        align_width,
        window,
        cx,
    );
}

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
) {
    if lines.is_empty() || !anchor_x.is_finite() || !anchor_y.is_finite() || font_size <= 0.0 {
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

fn emit_run_verbatim(values: &[f64], run: Range<usize>, mut visit: impl FnMut(usize, f64)) {
    for (idx, &value) in values[run.clone()].iter().enumerate() {
        visit(run.start + idx, value);
    }
}

/// Zero-allocation overflow-safe Largest-Triangle-Three-Buckets (LTTB)
/// downsampling over a contiguous finite slice `values[run]`.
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
    use super::*;

    #[test]
    fn nice_axis_ticks_generates_clean_bounded_ticks() {
        let ticks = nice_axis_ticks(-10.0, 24.0, 5);
        assert!(!ticks.is_empty() && ticks.len() <= 9);
        assert!(ticks.windows(2).all(|w| w[0] < w[1]));
        assert!(nice_axis_ticks(5.0, 5.0, 5).is_empty());
        assert!(nice_axis_ticks(f64::NAN, 10.0, 5).is_empty());
        assert_eq!(nice_axis_ticks(0.0, 10.0, 1), vec![5.0]);
    }

    #[test]
    fn format_helpers_handle_signs_zero_and_magnitudes() {
        assert_eq!(format_signed_pct(2.345, true, 2), "+2.35%");
        assert_eq!(format_signed_pct(-0.0001, true, 2), "0.00%");
        assert_eq!(format_signed_pct(0.185, false, 1), "+18.5%");
        assert_eq!(format_signed_pct(f64::NAN, false, 2), "—");

        assert_eq!(format_compact_number(3_250_000_000_000.0), "3.25T");
        assert_eq!(format_compact_number(4_200_000_000.0), "4.20B");
        assert_eq!(format_compact_number(12_500_000.0), "12.50M");
        assert_eq!(format_compact_number(8_400.0), "8.40K");
        assert_eq!(format_compact_number(0.0), "0");
    }

    #[test]
    fn lttb_handles_huge_spike_when_endpoints_are_zero() {
        let values = [0.0, 0.0, 1e308, 0.0, 0.0];
        let mut picked = Vec::new();
        for_each_lttb_point(&values, 0..values.len(), 3, |idx, val| {
            picked.push((idx, val));
        });
        assert_eq!(picked, vec![(0, 0.0), (2, 1e308), (4, 0.0)]);
    }
}
