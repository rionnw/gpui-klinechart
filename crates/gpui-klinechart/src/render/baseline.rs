//! Baseline series renderer: split-color line and dual gradient fills above
//! vs below a horizontal reference value.

use std::ops::Range;

use gpui_kit::{Hsla, PathBuilder, Window, linear_color_stop, linear_gradient, point, px};
use gpui_klinechart_core::ValueProjection;

use crate::style::{BaselineStyle, LinePattern};

use super::context::{RenderContext, ScalarSlice};
use super::line::{for_each_polyline_point, line_stroke_visible_range};

#[derive(Debug, Clone, Copy, PartialEq)]
enum BaselineRegion {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BaselineSegment {
    region: BaselineRegion,
    start: (f64, f64),
    end: (f64, f64),
}

/// Splits one screen-space segment `(p1, p2)` against `base_y` so
/// [`BaselineRegion::Top`] always represents values at or above `base_value`
/// even when the vertical projection is inverted.
fn split_baseline_segment(
    p1: (f64, f64),
    p2: (f64, f64),
    base_y: f64,
    inverted: bool,
) -> ([BaselineSegment; 2], usize) {
    let dummy = BaselineSegment {
        region: BaselineRegion::Top,
        start: p1,
        end: p2,
    };
    let sign = if inverted { -1.0 } else { 1.0 };
    let d1 = (p1.1 - base_y) * sign;
    let d2 = (p2.1 - base_y) * sign;
    // Strictly on opposite sides of base_y -> split at exact crossing point.
    if (d1 < 0.0 && d2 > 0.0) || (d1 > 0.0 && d2 < 0.0) {
        let denom = p2.1 - p1.1;
        let t = ((base_y - p1.1) / denom).clamp(0.0, 1.0);
        let cross_x = p1.0 + t * (p2.0 - p1.0);
        let cross = (cross_x, base_y);
        let (first_region, second_region) = if d1 < 0.0 {
            (BaselineRegion::Top, BaselineRegion::Bottom)
        } else {
            (BaselineRegion::Bottom, BaselineRegion::Top)
        };
        return (
            [
                BaselineSegment {
                    region: first_region,
                    start: p1,
                    end: cross,
                },
                BaselineSegment {
                    region: second_region,
                    start: cross,
                    end: p2,
                },
            ],
            2,
        );
    }
    let region = if d1 <= 0.0 && d2 <= 0.0 {
        BaselineRegion::Top
    } else {
        BaselineRegion::Bottom
    };
    (
        [
            BaselineSegment {
                region,
                start: p1,
                end: p2,
            },
            dummy,
        ],
        1,
    )
}

pub(super) fn paint_baseline_series(
    window: &mut Window,
    values: ScalarSlice<'_>,
    style: &BaselineStyle,
    colors: (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla),
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let (top_line, top_fill1, top_fill2, bottom_line, bottom_fill1, bottom_fill2) = colors;
    let Some(base_y) = projection.value_to_y(style.base_value) else {
        return;
    };
    if !base_y.is_finite() {
        return;
    }

    let stroke_visible = line_stroke_visible_range(visible, ctx.model.view_len());
    let mut top_stroke = PathBuilder::stroke(px(style.line_width));
    let mut bottom_stroke = PathBuilder::stroke(px(style.line_width));
    if let LinePattern::Dashed { dash, gap } = style.pattern {
        top_stroke = top_stroke.dash_array(&[px(dash), px(gap)]);
        bottom_stroke = bottom_stroke.dash_array(&[px(dash), px(gap)]);
    }
    let mut top_fill = PathBuilder::fill();
    let mut bottom_fill = PathBuilder::fill();
    let mut has_top_fill = false;
    let mut has_bottom_fill = false;
    let mut has_top_stroke = false;
    let mut has_bottom_stroke = false;

    let inverted = projection.is_inverted();
    let mut top_stroke_open = false;
    let mut bottom_stroke_open = false;
    let mut top_fill_open = false;
    let mut bottom_fill_open = false;
    let mut last_top_x = 0.0_f64;
    let mut last_bottom_x = 0.0_f64;
    let close_top_fill = |builder: &mut PathBuilder, open: &mut bool, last_x: f64| {
        if *open {
            builder.line_to(point(px(last_x as f32), px(base_y as f32)));
            builder.close();
            *open = false;
        }
    };
    let close_bottom_fill = |builder: &mut PathBuilder, open: &mut bool, last_x: f64| {
        if *open {
            builder.line_to(point(px(last_x as f32), px(base_y as f32)));
            builder.close();
            *open = false;
        }
    };
    let mut prev: Option<(f64, f64)> = None;
    for_each_polyline_point(values, projection, stroke_visible, ctx, |pt| match pt {
        Some(curr) => {
            if let Some(p1) = prev {
                let (segments, count) = split_baseline_segment(p1, curr, base_y, inverted);
                for seg in &segments[..count] {
                    let s = point(px(seg.start.0 as f32), px(seg.start.1 as f32));
                    let e = point(px(seg.end.0 as f32), px(seg.end.1 as f32));
                    let s_base = point(px(seg.start.0 as f32), px(base_y as f32));
                    match seg.region {
                        BaselineRegion::Top => {
                            if !top_stroke_open {
                                top_stroke.move_to(s);
                                top_stroke_open = true;
                            }
                            top_stroke.line_to(e);
                            bottom_stroke_open = false;
                            has_top_stroke = true;
                            close_bottom_fill(
                                &mut bottom_fill,
                                &mut bottom_fill_open,
                                last_bottom_x,
                            );
                            if !top_fill_open {
                                top_fill.move_to(s_base);
                                if (seg.start.1 - base_y).abs() > 0.0 {
                                    top_fill.line_to(s);
                                }
                                top_fill_open = true;
                            }
                            top_fill.line_to(e);
                            last_top_x = seg.end.0;
                            has_top_fill = true;
                        }
                        BaselineRegion::Bottom => {
                            if !bottom_stroke_open {
                                bottom_stroke.move_to(s);
                                bottom_stroke_open = true;
                            }
                            bottom_stroke.line_to(e);
                            top_stroke_open = false;
                            has_bottom_stroke = true;
                            close_top_fill(&mut top_fill, &mut top_fill_open, last_top_x);
                            if !bottom_fill_open {
                                bottom_fill.move_to(s_base);
                                if (seg.start.1 - base_y).abs() > 0.0 {
                                    bottom_fill.line_to(s);
                                }
                                bottom_fill_open = true;
                            }
                            bottom_fill.line_to(e);
                            last_bottom_x = seg.end.0;
                            has_bottom_fill = true;
                        }
                    }
                }
            }
            prev = Some(curr);
        }
        None => {
            prev = None;
            top_stroke_open = false;
            bottom_stroke_open = false;
            close_top_fill(&mut top_fill, &mut top_fill_open, last_top_x);
            close_bottom_fill(&mut bottom_fill, &mut bottom_fill_open, last_bottom_x);
        }
    });
    close_top_fill(&mut top_fill, &mut top_fill_open, last_top_x);
    close_bottom_fill(&mut bottom_fill, &mut bottom_fill_open, last_bottom_x);

    if has_top_fill && let Ok(path) = top_fill.build() {
        let (s0, s1) = if inverted {
            (top_fill2, top_fill1)
        } else {
            (top_fill1, top_fill2)
        };
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(s0, 0.0),
            linear_color_stop(s1, 1.0),
        );
        window.paint_path(path, gradient);
    }
    if has_bottom_fill && let Ok(path) = bottom_fill.build() {
        let (s0, s1) = if inverted {
            (bottom_fill2, bottom_fill1)
        } else {
            (bottom_fill1, bottom_fill2)
        };
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(s0, 0.0),
            linear_color_stop(s1, 1.0),
        );
        window.paint_path(path, gradient);
    }
    if has_top_stroke && let Ok(path) = top_stroke.build() {
        window.paint_path(path, top_line);
    }
    if has_bottom_stroke && let Ok(path) = bottom_stroke.build() {
        window.paint_path(path, bottom_line);
    }
}

#[cfg(test)]
mod tests {
    use super::{BaselineRegion, split_baseline_segment};

    #[test]
    fn split_baseline_segment_handles_above_below_and_crossings() {
        let (segs, count) = split_baseline_segment((0.0, 40.0), (10.0, 60.0), 100.0, false);
        assert_eq!(count, 1);
        assert_eq!(segs[0].region, BaselineRegion::Top);
        assert_eq!(segs[0].start, (0.0, 40.0));
        assert_eq!(segs[0].end, (10.0, 60.0));

        let (segs, count) = split_baseline_segment((0.0, 140.0), (10.0, 160.0), 100.0, false);
        assert_eq!(count, 1);
        assert_eq!(segs[0].region, BaselineRegion::Bottom);

        // Crossing downward from top (y=80) to bottom (y=120) hits x=5 at base_y=100.
        let (segs, count) = split_baseline_segment((0.0, 80.0), (10.0, 120.0), 100.0, false);
        assert_eq!(count, 2);
        assert_eq!(segs[0].region, BaselineRegion::Top);
        assert_eq!(segs[0].end, (5.0, 100.0));
        assert_eq!(segs[1].region, BaselineRegion::Bottom);
        assert_eq!(segs[1].start, (5.0, 100.0));
        assert_eq!(segs[1].end, (10.0, 120.0));

        // Crossing upward from bottom (y=130) to top (y=70) hits x=5 at base_y=100.
        let (segs, count) = split_baseline_segment((0.0, 130.0), (10.0, 70.0), 100.0, false);
        assert_eq!(count, 2);
        assert_eq!(segs[0].region, BaselineRegion::Bottom);
        assert_eq!(segs[0].end, (5.0, 100.0));
        assert_eq!(segs[1].region, BaselineRegion::Top);
        assert_eq!(segs[1].start, (5.0, 100.0));

        // Touching baseline on one endpoint does not create a degenerate extra split.
        let (segs, count) = split_baseline_segment((0.0, 100.0), (10.0, 120.0), 100.0, false);
        assert_eq!(count, 1);
        assert_eq!(segs[0].region, BaselineRegion::Bottom);
        let (segs, count) = split_baseline_segment((0.0, 100.0), (10.0, 80.0), 100.0, false);
        assert_eq!(count, 1);
        assert_eq!(segs[0].region, BaselineRegion::Top);

        // Inverted scale flips screen-Y polarity so y > base_y is BaselineRegion::Top.
        let (segs, count) = split_baseline_segment((0.0, 140.0), (10.0, 160.0), 100.0, true);
        assert_eq!(count, 1);
        assert_eq!(segs[0].region, BaselineRegion::Top);
        let (segs, count) = split_baseline_segment((0.0, 80.0), (10.0, 120.0), 100.0, true);
        assert_eq!(count, 2);
        assert_eq!(segs[0].region, BaselineRegion::Bottom);
        assert_eq!(segs[0].end, (5.0, 100.0));
        assert_eq!(segs[1].region, BaselineRegion::Top);
        assert_eq!(segs[1].start, (5.0, 100.0));
    }
}
