//! Shared low-level stroke and shape painting helpers for overlay primitives.

#![allow(dead_code)]

use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, Window, fill, point,
    px, size,
};
use gpui_klinechart::{LinePattern, PrimitivePaintContext};

const MAX_DASH_SEGMENTS: usize = 2_048;

/// Clips a line segment `(x0, y0)-(x1, y1)` against axis-aligned rectangle
/// `[left, right] x [top, bottom]` using Liang-Barsky.
#[allow(clippy::too_many_arguments)]
pub(crate) fn clip_segment_to_rect(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !x0.is_finite()
        || !y0.is_finite()
        || !x1.is_finite()
        || !y1.is_finite()
        || !left.is_finite()
        || !top.is_finite()
        || !right.is_finite()
        || !bottom.is_finite()
        || right < left
        || bottom < top
    {
        return None;
    }
    let dx = x1 - x0;
    let dy = y1 - y0;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [
        (-dx, x0 - left),
        (dx, right - x0),
        (-dy, y0 - top),
        (dy, bottom - y0),
    ];
    for (p, q) in checks {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    let cx0 = x0 + t0 * dx;
    let cy0 = y0 + t0 * dy;
    let cx1 = x0 + t1 * dx;
    let cy1 = y0 + t1 * dy;
    (cx0.is_finite() && cy0.is_finite() && cx1.is_finite() && cy1.is_finite())
        .then_some((cx0, cy0, cx1, cy1))
}

/// Paints a solid or dashed straight line segment between `(x0, y0)` and `(x1, y1)`,
/// clipped to `clip` and with dashed iteration count strictly bounded.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_segment(
    window: &mut Window,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    width: f32,
    pattern: LinePattern,
    color: Hsla,
    clip: Bounds<Pixels>,
) {
    let pad = f64::from(width).max(1.0);
    let left = f32::from(clip.origin.x) as f64 - pad;
    let top = f32::from(clip.origin.y) as f64 - pad;
    let right = left + f32::from(clip.size.width) as f64 + pad * 2.0;
    let bottom = top + f32::from(clip.size.height) as f64 + pad * 2.0;
    let Some((x0, y0, x1, y1)) = clip_segment_to_rect(x0, y0, x1, y1, left, top, right, bottom)
    else {
        return;
    };
    let dx = x1 - x0;
    let dy = y1 - y0;
    let length = dx.hypot(dy);
    if !length.is_finite() || length <= 1e-6 {
        return;
    }
    let stroke_w = px(width.max(0.5));
    match pattern {
        LinePattern::Solid => {
            let mut builder = PathBuilder::stroke(stroke_w);
            builder.move_to(point(px(x0 as f32), px(y0 as f32)));
            builder.line_to(point(px(x1 as f32), px(y1 as f32)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        LinePattern::Dashed { dash, gap } => {
            let dash_len = f64::from(dash).max(1.0);
            let step = (dash_len + f64::from(gap).max(1.0)).max(2.0);
            if (length / step) > MAX_DASH_SEGMENTS as f64 {
                let mut builder = PathBuilder::stroke(stroke_w);
                builder.move_to(point(px(x0 as f32), px(y0 as f32)));
                builder.line_to(point(px(x1 as f32), px(y1 as f32)));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
                return;
            }
            let ux = dx / length;
            let uy = dy / length;
            let mut offset = 0.0_f64;
            let mut builder = PathBuilder::stroke(stroke_w);
            let mut has_segments = false;
            while offset < length {
                let seg_end = (offset + dash_len).min(length);
                let sx = x0 + ux * offset;
                let sy = y0 + uy * offset;
                let ex = x0 + ux * seg_end;
                let ey = y0 + uy * seg_end;
                builder.move_to(point(px(sx as f32), px(sy as f32)));
                builder.line_to(point(px(ex as f32), px(ey as f32)));
                has_segments = true;
                offset += step;
            }
            if has_segments && let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        _ => {}
    }
}

/// Paints a crisp horizontal solid or dashed line snapped to physical pixels.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_horizontal_line(
    window: &mut Window,
    x0: f64,
    x1: f64,
    y: f64,
    width: f32,
    pattern: LinePattern,
    color: Hsla,
    ctx: &PrimitivePaintContext<'_>,
) {
    if x1 <= x0 {
        return;
    }
    let snapped_y = ctx.snap(y);
    match pattern {
        LinePattern::Solid => {
            let h = f64::from(width).max(ctx.hairline());
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x0 as f32), px((snapped_y - h * 0.5) as f32)),
                    size(px((x1 - x0) as f32), px(h as f32)),
                ),
                color,
            ));
        }
        LinePattern::Dashed { dash, gap } => {
            paint_segment(
                window,
                x0,
                snapped_y,
                x1,
                snapped_y,
                width,
                LinePattern::Dashed { dash, gap },
                color,
                ctx.plot_bounds(),
            );
        }
        _ => {}
    }
}

/// Paints a small pill tag inside the plot area (e.g. price line title badge).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_pill_label(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    x: f64,
    y: f64,
    text: &str,
    font_size: f32,
    bg: Hsla,
    fg: Hsla,
) -> Bounds<Pixels> {
    let text_w = ctx.measure_text_width(text, font_size);
    let pad_x = 6.0_f64;
    let pad_y = 2.0_f64;
    let line_h = f64::from(font_size * 1.25);
    let box_w = text_w + pad_x * 2.0;
    let box_h = line_h + pad_y * 2.0;
    let bounds = Bounds::new(
        point(px(x as f32), px(y as f32)),
        size(px(box_w as f32), px(box_h as f32)),
    );
    window.paint_quad(fill(bounds, bg).corner_radii(Corners::all(px(3.0))));
    let shaped = ctx.shape_text(window, text, font_size, fg, FontWeight::MEDIUM);
    let _ = shaped.paint(
        point(px((x + pad_x) as f32), px((y + pad_y) as f32)),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    bounds
}

/// Returns `true` when `point` falls inside `bounds`.
#[must_use]
pub(crate) fn bounds_contains(bounds: Bounds<Pixels>, pt: (f64, f64)) -> bool {
    let x0 = f32::from(bounds.origin.x) as f64;
    let y0 = f32::from(bounds.origin.y) as f64;
    let x1 = x0 + f32::from(bounds.size.width) as f64;
    let y1 = y0 + f32::from(bounds.size.height) as f64;
    pt.0 >= x0 && pt.0 <= x1 && pt.1 >= y0 && pt.1 <= y1
}

/// Returns the continuous visible timestamp window `[lo, hi]` matching
/// `[x_left, x_right]` (including whitespace outside first/last bar).
pub(crate) fn visible_time_window(
    ctx: &PrimitivePaintContext<'_>,
    x_left: f64,
    x_right: f64,
) -> Option<(i64, i64)> {
    let lo_l = ctx.x_to_logical(x_left)?;
    let hi_l = ctx.x_to_logical(x_right)?;
    let t0 = ctx.logical_to_timestamp(lo_l)?;
    let t1 = ctx.logical_to_timestamp(hi_l)?;
    Some((t0.min(t1), t0.max(t1)))
}

/// Projects and clamps a continuous horizontal span `[start_x, end_x]` to `[plot_x, plot_right]`.
pub(crate) fn clamp_horizontal_span(
    start_x: f64,
    end_x: f64,
    plot_x: f64,
    plot_right: f64,
) -> Option<(f64, f64)> {
    if !start_x.is_finite() || !end_x.is_finite() || plot_right <= plot_x {
        return None;
    }
    let lo = start_x.min(end_x).max(plot_x);
    let hi = start_x.max(end_x).min(plot_right);
    (hi > lo).then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::{MAX_DASH_SEGMENTS, clip_segment_to_rect};

    #[test]
    fn clip_segment_handles_inside_outside_partial_and_extreme_coords() {
        // Completely inside.
        assert_eq!(
            clip_segment_to_rect(10.0, 20.0, 80.0, 60.0, 0.0, 0.0, 100.0, 100.0),
            Some((10.0, 20.0, 80.0, 60.0))
        );
        // Completely outside.
        assert_eq!(
            clip_segment_to_rect(-50.0, 10.0, -10.0, 90.0, 0.0, 0.0, 100.0, 100.0),
            None
        );
        // Diagonal crossing through rect with huge off-screen endpoints.
        let clipped = clip_segment_to_rect(-1e9, -1e9, 1e9, 1e9, 0.0, 0.0, 100.0, 100.0).unwrap();
        assert!((clipped.0 - 0.0).abs() < 1e-6);
        assert!((clipped.1 - 0.0).abs() < 1e-6);
        assert!((clipped.2 - 100.0).abs() < 1e-6);
        assert!((clipped.3 - 100.0).abs() < 1e-6);
        // Non-finite rejected.
        assert_eq!(
            clip_segment_to_rect(f64::NAN, 0.0, 10.0, 10.0, 0.0, 0.0, 100.0, 100.0),
            None
        );
        // Clipped extreme segment dash cap check.
        let huge_clip = clip_segment_to_rect(0.0, 0.0, 1e6, 0.0, 0.0, 0.0, 1e6, 10.0).unwrap();
        let len = (huge_clip.2 - huge_clip.0).hypot(huge_clip.3 - huge_clip.1);
        assert!(len / 2.0 > MAX_DASH_SEGMENTS as f64);
    }
}
