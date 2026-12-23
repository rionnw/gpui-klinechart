//! Read-only GPUI canvas renderer for a pre-resolved crosshair and its axis
//! badges. All magnet snapping and coordinate resolution lives in
//! `runtime::crosshair`.

use gpui_kit::{App, Bounds, Corners, FontWeight, TextAlign, Window, fill, point, px, size};
use gpui_klinechart_core::ValueProjection;

use crate::pane::SecondaryScaleAxis;
use crate::runtime::crosshair::ResolvedCrosshair;
use crate::style::{ChartStyle, format_pane_label_into, format_time_label_into};

use super::axis::{centered_text_y, paint_left_value_tag, paint_value_tag};
use super::context::RenderContext;
use super::draw::paint_styled_line;

pub(super) fn paint_crosshair(
    window: &mut Window,
    cx: &mut App,
    resolved: Option<ResolvedCrosshair>,
    label_buf: &mut String,
    ctx: &RenderContext<'_>,
) {
    let Some(resolved) = resolved else {
        return;
    };
    let show_vertical = ctx.style.show_crosshair_vertical;
    let show_horizontal = ctx.style.show_crosshair_horizontal;
    if !show_vertical && !show_horizontal {
        return;
    }
    let layout = ctx.layout;
    let line_color = ctx.crosshair_color;
    let sx = ctx.snap(resolved.x);
    let badge_bg = ctx.crosshair_label_background;
    let badge_fg = ctx.crosshair_label_text;
    let badge_radius = ctx.style.crosshair_label_corner_radius;

    if show_vertical && resolved.in_plot_x {
        paint_styled_line(
            window,
            (sx, layout.plot_y),
            (sx, ctx.stack_bottom),
            ctx.style.crosshair_width,
            ctx.style.crosshair_pattern,
            line_color,
            ctx.hairline,
        );
    }

    if show_horizontal && resolved.show_horizontal {
        let sy = ctx.snap(resolved.y);
        paint_styled_line(
            window,
            (layout.plot_x, sy),
            (layout.plot_right, sy),
            ctx.style.crosshair_width,
            ctx.style.crosshair_pattern,
            line_color,
            ctx.hairline,
        );

        if ctx.style.show_value_axis
            && let Some(pane) = ctx.panes.get(resolved.pane_index)
            && let Some(axis) = ctx.pane_axes.get(resolved.pane_index)
        {
            if layout.axis_w > 0.0
                && let Some(value) = resolved.value
            {
                format_pane_label_into(
                    label_buf,
                    value,
                    pane.value_step,
                    pane.scale_mode,
                    pane.scale_base,
                    ctx.style.value_min_move,
                    axis.value_format.as_ref(),
                    ctx.style.value_formatter.as_ref(),
                );
                paint_value_tag(
                    window,
                    cx,
                    label_buf,
                    sy,
                    pane.axis_bounds,
                    badge_bg,
                    badge_fg,
                    badge_radius,
                    ctx,
                );
            }
            if layout.left_axis_w > 0.0
                && let Some(left_bounds) = pane.left_axis_bounds
                && let Some((sec_idx, sec)) = axis
                    .extra_scales
                    .iter()
                    .enumerate()
                    .find(|(_, sec)| sec.id.is_left())
                && let Some(extra) = ctx.extra_scales.get(pane.extra_scale_start + sec_idx)
                && let Some(ref left_proj) = extra.projection
                && left_crosshair_value_label_into(
                    label_buf,
                    sec,
                    left_proj,
                    extra.value_step,
                    axis.scale.is_inverted(),
                    resolved.value,
                    sy,
                    ctx.style,
                )
            {
                paint_left_value_tag(
                    window,
                    cx,
                    label_buf,
                    sy,
                    left_bounds,
                    badge_bg,
                    badge_fg,
                    badge_radius,
                    ctx,
                );
            }
        }
    }

    let time_h = f32::from(ctx.time_axis_bounds.size.height) as f64;
    if !show_vertical || !resolved.in_plot_x || !ctx.style.show_time_axis || time_h <= 0.0 {
        return;
    }
    if let Some(timestamp) = resolved.timestamp {
        format_time_label_into(label_buf, timestamp, ctx.style);
        let small_font = ctx.style.small_font_size;
        let shaped = ctx.shape_label(
            window,
            label_buf,
            small_font,
            badge_fg,
            FontWeight::NORMAL,
            &ctx.style.font_family,
        );
        let text_w = f32::from(shaped.width) as f64;
        let badge_w = (text_w + 14.0).max(46.0);
        let badge_h = (time_h - 4.0).clamp(18.0, 22.0);
        let Some(badge_x) =
            crosshair_time_badge_x(resolved.x, badge_w, layout.plot_x, layout.plot_right)
        else {
            return;
        };
        let badge_y = ctx.stack_bottom + (time_h - badge_h) * 0.5;
        let mut quad = fill(
            Bounds::new(
                point(px(badge_x as f32), px(badge_y as f32)),
                size(px(badge_w as f32), px(badge_h as f32)),
            ),
            badge_bg,
        );
        if badge_radius > 0.0 {
            quad.corner_radii = Corners::all(px(badge_radius));
        }
        window.paint_quad(quad);
        let text_y = centered_text_y(badge_y, badge_h, small_font);
        let text_x = badge_x + (badge_w - text_w) * 0.5;
        let _ = shaped.paint(
            point(px(text_x as f32), px(text_y as f32)),
            px(small_font * 1.25),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

/// Formats the left-axis crosshair badge label using `sec`'s own scale mode,
/// base, inversion, and `value_format`.
///
/// When `sec` is mirrored to the right axis with matching inversion, reuses
/// `right_value` directly to avoid snapping roundtrip drift (e.g. `-0.00%`).
#[allow(clippy::too_many_arguments)]
fn left_crosshair_value_label_into(
    out: &mut String,
    sec: &SecondaryScaleAxis,
    left_proj: &ValueProjection,
    value_step: f64,
    right_inverted: bool,
    right_value: Option<f64>,
    y: f64,
    style: &ChartStyle,
) -> bool {
    let Some(left_value) = (if sec.mirrored_to_right && sec.scale.is_inverted() == right_inverted {
        right_value.or_else(|| left_proj.y_to_value(y))
    } else {
        left_proj.y_to_value(y)
    }) else {
        return false;
    };
    format_pane_label_into(
        out,
        left_value,
        value_step,
        sec.scale.mode(),
        sec.scale.base(),
        style.value_min_move,
        sec.value_format.as_ref(),
        style.value_formatter.as_ref(),
    );
    true
}

#[cfg(test)]
fn left_crosshair_value_label(
    sec: &SecondaryScaleAxis,
    left_proj: &ValueProjection,
    value_step: f64,
    right_inverted: bool,
    right_value: Option<f64>,
    y: f64,
    style: &ChartStyle,
) -> Option<String> {
    let mut out = String::new();
    left_crosshair_value_label_into(
        &mut out,
        sec,
        left_proj,
        value_step,
        right_inverted,
        right_value,
        y,
        style,
    )
    .then_some(out)
}

/// Computes the clamped left edge of the crosshair time badge, returning `None`
/// when the plot area is narrower than the badge so `f64::clamp` can never
/// panic on inverted bounds.
fn crosshair_time_badge_x(
    resolved_x: f64,
    badge_w: f64,
    plot_x: f64,
    plot_right: f64,
) -> Option<f64> {
    let max_x = plot_right - badge_w;
    if !resolved_x.is_finite() || !badge_w.is_finite() || max_x < plot_x {
        return None;
    }
    Some((resolved_x - badge_w * 0.5).clamp(plot_x, max_x))
}

#[cfg(test)]
mod tests {
    use super::{crosshair_time_badge_x, left_crosshair_value_label};
    use crate::pane::{SecondaryScaleAxis, ValueScaleId};
    use crate::style::{ChartStyle, ValueFormat};
    use gpui_klinechart_core::{ValueScale, ValueScaleMode};

    #[test]
    fn time_badge_x_skips_narrow_plot_instead_of_panicking() {
        assert_eq!(crosshair_time_badge_x(100.0, 60.0, 0.0, 40.0), None);
        assert_eq!(crosshair_time_badge_x(50.0, 60.0, 10.0, 70.0), Some(10.0));
        assert_eq!(crosshair_time_badge_x(10.0, 60.0, 10.0, 210.0), Some(10.0));
        assert_eq!(
            crosshair_time_badge_x(210.0, 60.0, 10.0, 210.0),
            Some(150.0)
        );
        assert_eq!(crosshair_time_badge_x(110.0, 60.0, 10.0, 210.0), Some(80.0));
        assert_eq!(crosshair_time_badge_x(f64::NAN, 60.0, 0.0, 200.0), None);
    }

    #[test]
    fn left_crosshair_value_label_formats_mode_base_inverted_and_value_format() {
        let style = ChartStyle::dark();

        // Mirrored Percentage anchored at 100.0 uses right_value directly.
        let mut pct_scale = ValueScale::new(ValueScaleMode::Percentage, 90.0, 110.0).unwrap();
        pct_scale.try_set_base(100.0).unwrap();
        let mut mirrored = SecondaryScaleAxis::new(ValueScaleId::Left, pct_scale);
        mirrored.mirrored_to_right = true;
        let proj = mirrored.scale.projection(0.0, 200.0).unwrap();
        assert_eq!(
            left_crosshair_value_label(&mirrored, &proj, 2.0, false, Some(105.0), 100.0, &style),
            Some("5.00%".to_owned())
        );

        // Inverted mirrored Left resolves from y through Left's inverted projection.
        mirrored.scale.set_inverted(true);
        let inv_proj = mirrored.scale.projection(0.0, 200.0).unwrap();
        // At top (y = 0) of an inverted [90, 110] scale, raw value is 90 -> -10.00%.
        assert_eq!(
            left_crosshair_value_label(&mirrored, &inv_proj, 2.0, false, Some(110.0), 0.0, &style),
            Some("-10.00%".to_owned())
        );

        // Independent Left scale ignores right_value and applies its own ValueFormat.
        let ind_scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 1000.0).unwrap();
        let mut ind = SecondaryScaleAxis::new(ValueScaleId::Left, ind_scale);
        ind.value_format = Some(ValueFormat::volume());
        let ind_proj = ind.scale.projection(0.0, 200.0).unwrap();
        // At y = 100 (midpoint), value is 500.
        assert_eq!(
            left_crosshair_value_label(&ind, &ind_proj, 100.0, false, Some(105.0), 100.0, &style),
            Some("500".to_owned())
        );
    }
}
