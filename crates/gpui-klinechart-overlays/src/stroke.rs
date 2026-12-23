//! Shared low-level stroke and shape painting helpers for overlay primitives.

#![allow(dead_code)]

use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, Window, fill, point,
    px, size,
};
use gpui_klinechart::{LinePattern, PrimitivePaintContext};

const MIN_DASH_LENGTH: f32 = 0.5;
const MAX_DASH_SEGMENTS: f64 = 2_048.0;

fn resolve_dash_array(pattern: LinePattern, estimated_span: f64) -> Option<(f32, f32)> {
    let LinePattern::Dashed { dash, gap } = pattern else {
        return None;
    };
    if !dash.is_finite() || !gap.is_finite() || dash <= 0.0 || gap <= 0.0 {
        return None;
    }
    let dash_clamped = dash.max(MIN_DASH_LENGTH);
    let gap_clamped = gap.max(MIN_DASH_LENGTH);
    let step = f64::from(dash_clamped) + f64::from(gap_clamped);
    if !estimated_span.is_finite() || step <= 0.0 || (estimated_span / step) > MAX_DASH_SEGMENTS {
        return None;
    }
    Some((dash_clamped, gap_clamped))
}

fn stroke_builder(width: f32, pattern: LinePattern, estimated_span: f64) -> Option<PathBuilder> {
    let stroke_w = px(width.max(0.5));
    match pattern {
        LinePattern::Solid => Some(PathBuilder::stroke(stroke_w)),
        LinePattern::Dashed { .. } => {
            let mut builder = PathBuilder::stroke(stroke_w);
            if let Some((dash, gap)) = resolve_dash_array(pattern, estimated_span) {
                builder = builder.dash_array(&[px(dash), px(gap)]);
            }
            Some(builder)
        }
        _ => None,
    }
}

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
/// clipped to `clip` using GPU-accelerated `PathBuilder::dash_array` for dashes.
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
    let length = (x1 - x0).hypot(y1 - y0);
    if !length.is_finite() || length <= 1e-6 {
        return;
    }
    let Some(mut builder) = stroke_builder(width, pattern, length) else {
        return;
    };
    builder.move_to(point(px(x0 as f32), px(y0 as f32)));
    builder.line_to(point(px(x1 as f32), px(y1 as f32)));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// Paints a clipped polyline as a single batched `PathBuilder::stroke` draw
/// call (using `dash_array` for dashed patterns), preserving dash phase across
/// connected in-bounds segments.
pub(crate) fn paint_polyline(
    window: &mut Window,
    points: &[(f64, f64)],
    width: f32,
    pattern: LinePattern,
    color: Hsla,
    clip: Bounds<Pixels>,
) {
    if points.len() < 2 {
        return;
    }
    let pad = f64::from(width).max(1.0);
    let left = f32::from(clip.origin.x) as f64 - pad;
    let top = f32::from(clip.origin.y) as f64 - pad;
    let right = left + f32::from(clip.size.width) as f64 + pad * 2.0;
    let bottom = top + f32::from(clip.size.height) as f64 + pad * 2.0;
    let mut total_span = 0.0_f64;
    if matches!(pattern, LinePattern::Dashed { .. }) {
        for pair in points.windows(2) {
            let (ax, ay) = pair[0];
            let (bx, by) = pair[1];
            if let Some((x0, y0, x1, y1)) =
                clip_segment_to_rect(ax, ay, bx, by, left, top, right, bottom)
            {
                let len = (x1 - x0).hypot(y1 - y0);
                if len.is_finite() {
                    total_span += len;
                }
            }
        }
    }
    let Some(mut builder) = stroke_builder(width, pattern, total_span) else {
        return;
    };
    let mut prev_end: Option<(f64, f64)> = None;
    let mut has_segments = false;
    for pair in points.windows(2) {
        let (ax, ay) = pair[0];
        let (bx, by) = pair[1];
        let Some((x0, y0, x1, y1)) = clip_segment_to_rect(ax, ay, bx, by, left, top, right, bottom)
        else {
            prev_end = None;
            continue;
        };
        if (x1 - x0).hypot(y1 - y0) <= 1e-6 {
            continue;
        }
        let connected = prev_end.is_some_and(|(px0, py0)| (px0 - x0).hypot(py0 - y0) <= 1e-6);
        if !connected {
            builder.move_to(point(px(x0 as f32), px(y0 as f32)));
        }
        builder.line_to(point(px(x1 as f32), px(y1 as f32)));
        prev_end = Some((x1, y1));
        has_segments = true;
    }
    if has_segments && let Ok(path) = builder.build() {
        window.paint_path(path, color);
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
    use super::{
        clip_segment_to_rect, paint_polyline, paint_segment, resolve_dash_array, stroke_builder,
    };
    use gpui_kit::{Bounds, hsla, point, px, size};
    use gpui_klinechart::LinePattern;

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
        // Stroke builder accepts solid, dashed, and falls back cleanly on non-finite or excessive dashes.
        assert!(stroke_builder(1.5, LinePattern::Solid, 100.0).is_some());
        assert!(
            stroke_builder(
                1.5,
                LinePattern::Dashed {
                    dash: 4.0,
                    gap: 3.0
                },
                100.0,
            )
            .is_some()
        );
        assert!(
            stroke_builder(
                1.5,
                LinePattern::Dashed {
                    dash: f32::NAN,
                    gap: 2.0
                },
                100.0,
            )
            .is_some()
        );
        assert_eq!(
            resolve_dash_array(
                LinePattern::Dashed {
                    dash: 0.5,
                    gap: 0.5
                },
                10_000.0,
            ),
            None
        );
        assert_eq!(
            resolve_dash_array(
                LinePattern::Dashed {
                    dash: 4.0,
                    gap: 3.0
                },
                100.0,
            ),
            Some((4.0, 3.0))
        );
    }

    #[gpui_kit::test]
    fn paint_segment_and_polyline_handle_dashed_tiny_and_non_finite_inputs(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, IntoElement, Render, Styled as _, Window, canvas};

        struct Host;
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                canvas(
                    |_, _, _| (),
                    |bounds, (), window, _| {
                        let color = hsla(0.5, 0.8, 0.5, 1.0);
                        let clip = Bounds::new(bounds.origin, size(px(200.0), px(120.0)));
                        // Zero-length, tiny, non-finite, and dashed segments must all be safe.
                        paint_segment(
                            window,
                            10.0,
                            10.0,
                            10.0,
                            10.0,
                            1.0,
                            LinePattern::Solid,
                            color,
                            clip,
                        );
                        paint_segment(
                            window,
                            f64::NAN,
                            0.0,
                            10.0,
                            10.0,
                            1.0,
                            LinePattern::Dashed {
                                dash: 4.0,
                                gap: 2.0,
                            },
                            color,
                            clip,
                        );
                        paint_segment(
                            window,
                            0.0,
                            20.0,
                            180.0,
                            20.0,
                            1.5,
                            LinePattern::Dashed {
                                dash: 0.5,
                                gap: 2.0,
                            },
                            color,
                            clip,
                        );
                        paint_polyline(
                            window,
                            &[
                                (-20.0, 30.0),
                                (40.0, 50.0),
                                (80.0, 40.0),
                                (f64::NAN, 0.0),
                                (120.0, 70.0),
                                (240.0, 90.0),
                            ],
                            1.5,
                            LinePattern::Dashed {
                                dash: 5.0,
                                gap: 3.0,
                            },
                            color,
                            clip,
                        );
                        let _ = point(px(0.0), px(0.0));
                    },
                )
                .size_full()
            }
        }

        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(240.0), px(160.0)), |_, _| Host)
            .into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
    }
}
