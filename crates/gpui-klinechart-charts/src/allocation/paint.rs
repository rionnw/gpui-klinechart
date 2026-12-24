//! Stateless canvas painter for [`super::AllocationChart`],
//! [`super::paint_allocation`], and [`super::paint_allocation_with_cache`].

use std::f32::consts::PI;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, PathBuilder, Pixels, Point, TextAlign,
    Window, fill, point, px, size,
};
use gpui_klinechart::{ChartRenderCache, Color};

use super::layout::{AllocationLayout, AllocationSlice, compute_allocation_layout, is_full_circle};
use super::{AllocationItem, AllocationLayoutMode, AllocationStyle};
use crate::DivergingColorScale;
use crate::render_util::{
    color_to_hsla, format_compact_number, format_signed_pct, paint_text, paint_tooltip_card,
    shape_text,
};

const DIM_ALPHA_MULTIPLIER: f32 = 0.42;
const SELECTED_EXPLODE_FACTOR: f32 = 0.55;
const MIN_INLINE_LABEL_SWEEP_RAD: f32 = 0.35;
const MIN_INLINE_LABEL_THICKNESS_PX: f32 = 22.0;
const MIN_CENTER_KPI_INNER_RADIUS_PX: f32 = 24.0;

/// Paints a stateless portfolio allocation chart (`Donut` or `ExposureBar`)
/// inside `bounds`.
///
/// Validates `style` first: if validation fails, zero quads or paths are
/// painted. Non-finite or empty bounds are ignored safely.
pub fn paint_allocation(
    items: &[AllocationItem],
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_allocation_with_cache(items, style, bounds, None, window, cx);
}

/// Variant of [`paint_allocation`] reusing a caller-owned [`ChartRenderCache`]
/// for shaped labels and tooltip text across frames.
pub fn paint_allocation_with_cache(
    items: &[AllocationItem],
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    if !is_valid_paint_bounds(bounds) {
        return;
    }
    let layout = compute_allocation_layout(items, style, bounds);
    paint_allocation_layout(
        items, &layout, style, None, None, None, bounds, text_cache, window, cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_allocation_layout(
    items: &[AllocationItem],
    layout: &AllocationLayout,
    style: &AllocationStyle,
    hovered_slice: Option<usize>,
    selected_slice: Option<usize>,
    cursor_pos: Option<Point<Pixels>>,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() || !is_valid_paint_bounds(bounds) {
        return;
    }

    window.paint_quad(fill(bounds, color_to_hsla(style.background)));

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        if layout.slices.is_empty() {
            paint_empty_state(bounds, style, text_cache, window, cx);
            return;
        }

        match layout.mode {
            AllocationLayoutMode::Donut => {
                paint_donut(
                    layout,
                    style,
                    hovered_slice,
                    selected_slice,
                    text_cache,
                    window,
                    cx,
                );
            }
            AllocationLayoutMode::ExposureBar => {
                paint_exposure_bars(
                    layout,
                    style,
                    bounds,
                    hovered_slice,
                    selected_slice,
                    text_cache,
                    window,
                    cx,
                );
            }
        }

        if let Some(slice_idx) = hovered_slice
            && let Some(slice) = layout.slices.get(slice_idx)
        {
            let (anchor_x, anchor_y) = tooltip_anchor(layout, slice, cursor_pos);
            let subtitle = items
                .get(slice.index)
                .and_then(|item| item.subtitle.as_deref())
                .filter(|s| !s.is_empty());
            paint_slice_tooltip(
                slice,
                subtitle,
                layout.mode,
                anchor_x,
                anchor_y,
                bounds,
                style,
                text_cache,
                window,
                cx,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_donut(
    layout: &AllocationLayout,
    style: &AllocationStyle,
    hovered_slice: Option<usize>,
    selected_slice: Option<usize>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let focused = hovered_slice.or(selected_slice);
    let explode_base = style.hover_explode_px.max(0.0);

    if layout.outer_radius > 0.0 {
        for (slice_idx, slice) in layout.slices.iter().enumerate() {
            let is_hovered = hovered_slice == Some(slice_idx);
            let is_selected = selected_slice == Some(slice_idx);
            let explode = if is_hovered {
                explode_base
            } else if is_selected {
                explode_base * SELECTED_EXPLODE_FACTOR
            } else {
                0.0
            };

            let mid_angle = (slice.start_angle + slice.end_angle) * 0.5;
            let offset_x = if explode > 0.0 && !is_full_circle(slice.start_angle, slice.end_angle) {
                mid_angle.cos() * explode
            } else {
                0.0
            };
            let offset_y = if explode > 0.0 && !is_full_circle(slice.start_angle, slice.end_angle) {
                mid_angle.sin() * explode
            } else {
                0.0
            };

            let mut hsla = color_to_hsla(slice.color);
            if focused.is_some() && !is_hovered && !is_selected {
                hsla = hsla.opacity(DIM_ALPHA_MULTIPLIER);
            }
            paint_wedge(
                layout.center_x + offset_x,
                layout.center_y + offset_y,
                layout.inner_radius,
                layout.outer_radius,
                slice.start_angle,
                slice.end_angle,
                hsla,
                window,
            );

            let sweep = slice.end_angle - slice.start_angle;
            let thickness = layout.outer_radius - layout.inner_radius;
            if style.show_slice_labels
                && sweep >= MIN_INLINE_LABEL_SWEEP_RAD
                && thickness >= MIN_INLINE_LABEL_THICKNESS_PX
            {
                let label_r = if layout.inner_radius <= 0.5 {
                    layout.outer_radius * 0.62
                } else {
                    (layout.inner_radius + layout.outer_radius) * 0.5
                };
                let pct_text = format!("{:.0}%", slice.share * 100.0);
                let label_fg = color_to_hsla(DivergingColorScale::contrast_text_color(slice.color));
                let label_fg = if focused.is_some() && !is_hovered && !is_selected {
                    label_fg.opacity(DIM_ALPHA_MULTIPLIER.max(0.55))
                } else {
                    label_fg
                };
                let label_fs = style.small_font_size.min(thickness * 0.42).max(9.0);
                let shaped = shape_text(
                    window,
                    &pct_text,
                    label_fs,
                    label_fg,
                    FontWeight::SEMIBOLD,
                    &style.font_family,
                    text_cache,
                );
                let chord_w = if is_full_circle(slice.start_angle, slice.end_angle) {
                    layout.outer_radius * 1.4
                } else {
                    2.0 * label_r * (sweep.min(PI) * 0.5).sin()
                };
                let text_w = f32::from(shaped.width);
                if text_w <= chord_w * 0.9 {
                    let lx = layout.center_x + offset_x + label_r * mid_angle.cos() - text_w * 0.5;
                    let ly = layout.center_y + offset_y + label_r * mid_angle.sin()
                        - (label_fs * 1.25) * 0.5;
                    let _ = shaped.paint(
                        point(px(lx), px(ly)),
                        px(label_fs * 1.25),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        }

        if layout.inner_radius >= MIN_CENTER_KPI_INNER_RADIUS_PX {
            paint_donut_center_kpi(layout, style, hovered_slice, text_cache, window, cx);
        }
    }

    if style.show_legend && !layout.legend_rows.is_empty() {
        paint_donut_legend(
            layout,
            style,
            hovered_slice,
            selected_slice,
            text_cache,
            window,
            cx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_donut_center_kpi(
    layout: &AllocationLayout,
    style: &AllocationStyle,
    hovered_slice: Option<usize>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let max_w = (layout.inner_radius * 2.0 * 0.80).max(16.0);
    let max_h = (layout.inner_radius * 2.0 * 0.72).max(16.0);

    let (title, subtitle) = if let Some(idx) = hovered_slice
        && let Some(slice) = layout.slices.get(idx)
    {
        (
            format!("{:.1}%", slice.share * 100.0),
            format!("{} · {}", slice.label, format_value(slice.value, style)),
        )
    } else {
        let t = style
            .center_title
            .clone()
            .unwrap_or_else(|| format_value(layout.gross_total, style));
        let s = style
            .center_subtitle
            .clone()
            .unwrap_or_else(|| format!("{} holdings", layout.slices.len()));
        (t, s)
    };

    let primary_fg = color_to_hsla(style.text);
    let muted_fg = color_to_hsla(style.muted_text);

    // Measure at desired center font size, then shrink cleanly to stay inside inner diameter.
    let mut title_fs = style
        .center_font_size
        .min(layout.inner_radius * 0.42)
        .max(9.0);
    let probe = shape_text(
        window,
        &title,
        title_fs,
        primary_fg,
        FontWeight::BOLD,
        &style.font_family,
        text_cache,
    );
    let probe_w = f32::from(probe.width);
    let shaped_title = if probe_w > max_w && probe_w > 0.0 {
        title_fs = (title_fs * (max_w / probe_w)).max(8.5);
        shape_text(
            window,
            &title,
            title_fs,
            primary_fg,
            FontWeight::BOLD,
            &style.font_family,
            text_cache,
        )
    } else {
        probe
    };
    let title_lh = (title_fs * 1.2).ceil();

    let sub_fs = style.small_font_size.min(title_fs * 0.72).max(8.5);
    let sub_lh = (sub_fs * 1.25).ceil();
    let show_sub = !subtitle.is_empty() && (title_lh + sub_lh + 2.0 <= max_h);
    let total_h = if show_sub {
        title_lh + sub_lh + 2.0
    } else {
        title_lh
    };

    let kpi_bounds = Bounds::new(
        point(
            px(layout.center_x - max_w * 0.5),
            px(layout.center_y - max_h * 0.5),
        ),
        size(px(max_w), px(max_h)),
    );
    let top_y = layout.center_y - total_h * 0.5;
    window.with_content_mask(Some(ContentMask { bounds: kpi_bounds }), |window| {
        let tx = layout.center_x - f32::from(shaped_title.width).min(max_w) * 0.5;
        let _ = shaped_title.paint(
            point(px(tx), px(top_y)),
            px(title_lh),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if show_sub {
            let shaped_sub = shape_text(
                window,
                &subtitle,
                sub_fs,
                muted_fg,
                FontWeight::NORMAL,
                &style.font_family,
                text_cache,
            );
            let sub_w = f32::from(shaped_sub.width);
            let sx = if sub_w <= max_w {
                layout.center_x - sub_w * 0.5
            } else {
                layout.center_x - max_w * 0.5
            };
            let _ = shaped_sub.paint(
                point(px(sx), px(top_y + title_lh + 2.0)),
                px(sub_lh),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_donut_legend(
    layout: &AllocationLayout,
    style: &AllocationStyle,
    hovered_slice: Option<usize>,
    selected_slice: Option<usize>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let focused = hovered_slice.or(selected_slice);
    let fs = style.small_font_size.max(9.0);
    let swatch_size = (fs * 0.85).clamp(7.0, 10.0);

    for &(slice_idx, row_bounds) in &layout.legend_rows {
        let Some(slice) = layout.slices.get(slice_idx) else {
            continue;
        };
        let rx = f32::from(row_bounds.origin.x);
        let ry = f32::from(row_bounds.origin.y);
        let rw = f32::from(row_bounds.size.width);
        let rh = f32::from(row_bounds.size.height);
        if rw <= 8.0 || rh <= 6.0 {
            continue;
        }

        let is_hovered = hovered_slice == Some(slice_idx);
        let is_selected = selected_slice == Some(slice_idx);
        if is_hovered || is_selected {
            let highlight_bg =
                color_to_hsla(slice.color).opacity(if is_selected { 0.16 } else { 0.11 });
            let mut quad = fill(row_bounds, highlight_bg).corner_radii(Corners::all(px(4.0)));
            if is_selected {
                quad = quad
                    .border_color(color_to_hsla(slice.color).opacity(0.65))
                    .border_widths(Edges::all(px(1.0)));
            }
            window.paint_quad(quad);
        }

        let dim = if focused.is_some() && !is_hovered && !is_selected {
            0.55
        } else {
            1.0
        };
        let pad_x = 6.0_f32;
        let swatch_x = rx + pad_x;
        let swatch_y = ry + (rh - swatch_size) * 0.5;
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(swatch_x), px(swatch_y)),
                    size(px(swatch_size), px(swatch_size)),
                ),
                color_to_hsla(slice.color).opacity(dim),
            )
            .corner_radii(Corners::all(px(2.0))),
        );

        let val_str = if rw >= 190.0 {
            format!(
                "{} · {:.1}%",
                format_value(slice.value, style),
                slice.share * 100.0
            )
        } else {
            format!("{:.1}%", slice.share * 100.0)
        };
        let val_color = color_to_hsla(style.muted_text).opacity(dim);
        let shaped_val = shape_text(
            window,
            &val_str,
            fs,
            val_color,
            FontWeight::MEDIUM,
            &style.font_family,
            text_cache,
        );
        let val_w = f32::from(shaped_val.width);
        let text_y = ry + ((rh - fs * 1.25) * 0.5).max(0.0);
        let val_x = (rx + rw - pad_x - val_w).max(swatch_x + swatch_size + 6.0);
        let _ = shaped_val.paint(
            point(px(val_x), px(text_y)),
            px(fs * 1.25),
            TextAlign::Left,
            None,
            window,
            cx,
        );

        let label_x = swatch_x + swatch_size + 7.0;
        let label_max_w = (val_x - label_x - 6.0).max(0.0);
        if label_max_w > 6.0 {
            let label_color = color_to_hsla(style.text).opacity(dim);
            let weight = if is_hovered || is_selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            window.with_content_mask(
                Some(ContentMask {
                    bounds: Bounds::new(point(px(label_x), px(ry)), size(px(label_max_w), px(rh))),
                }),
                |window| {
                    paint_text(
                        window,
                        cx,
                        &slice.label,
                        (label_x, text_y),
                        TextAlign::Left,
                        None,
                        fs,
                        label_color,
                        weight,
                        &style.font_family,
                        text_cache,
                    );
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_exposure_bars(
    layout: &AllocationLayout,
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
    hovered_slice: Option<usize>,
    selected_slice: Option<usize>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let bx = f32::from(bounds.origin.x);
    let by = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let pad_x = 14.0_f32.min(bw * 0.06);
    let pad_y = 12.0_f32.min(bh * 0.06);
    let ix = bx + pad_x;
    let iy = by + pad_y;
    let iw = (bw - pad_x * 2.0).max(0.0);
    let ih = (bh - pad_y * 2.0).max(0.0);

    // Header KPI strip (`Gross`, `Long`, `Short`, `Net`).
    if ih >= 110.0 && iw >= 160.0 {
        let kpi_h = (style.font_size * 2.8).clamp(32.0, 44.0);
        let kpis = [
            ("Gross", format_value(layout.gross_total, style), style.text),
            (
                "Long",
                format_value(layout.long_total, style),
                style.trend_palette.up,
            ),
            (
                "Short",
                format_value(layout.short_total, style),
                style.trend_palette.down,
            ),
            (
                "Net",
                format_value(layout.net_total, style),
                style.trend_palette.for_values(layout.net_total, 0.0),
            ),
        ];
        let col_w = iw / kpis.len() as f32;
        let lbl_fs = style.small_font_size.max(9.0);
        let val_fs = (style.font_size * 1.05).max(10.0);
        for (i, (label, value, color)) in kpis.iter().enumerate() {
            let kx = ix + i as f32 * col_w;
            paint_text(
                window,
                cx,
                label,
                (kx, iy),
                TextAlign::Left,
                None,
                lbl_fs,
                color_to_hsla(style.muted_text),
                FontWeight::NORMAL,
                &style.font_family,
                text_cache,
            );
            paint_text(
                window,
                cx,
                value,
                (kx, iy + lbl_fs * 1.25),
                TextAlign::Left,
                None,
                val_fs,
                color_to_hsla(*color),
                FontWeight::SEMIBOLD,
                &style.font_family,
                text_cache,
            );
        }
        window.paint_quad(fill(
            Bounds::new(point(px(ix), px(iy + kpi_h - 6.0)), size(px(iw), px(1.0))),
            color_to_hsla(style.border),
        ));
    }

    let focused = hovered_slice.or(selected_slice);
    let plot_x = f32::from(layout.plot_bounds.origin.x);
    let plot_y = f32::from(layout.plot_bounds.origin.y);
    let plot_w = f32::from(layout.plot_bounds.size.width);
    let plot_h = f32::from(layout.plot_bounds.size.height);

    let fs = style.small_font_size.max(9.0);
    for &(slice_idx, row_bounds) in &layout.legend_rows {
        let Some(slice) = layout.slices.get(slice_idx) else {
            continue;
        };
        let rx = f32::from(row_bounds.origin.x);
        let ry = f32::from(row_bounds.origin.y);
        let rw = f32::from(row_bounds.size.width);
        let rh = f32::from(row_bounds.size.height);

        let is_hovered = hovered_slice == Some(slice_idx);
        let is_selected = selected_slice == Some(slice_idx);
        if is_hovered || is_selected {
            let hl = color_to_hsla(slice.color).opacity(if is_selected { 0.14 } else { 0.09 });
            let mut quad = fill(row_bounds, hl).corner_radii(Corners::all(px(3.0)));
            if is_selected {
                quad = quad
                    .border_color(color_to_hsla(slice.color).opacity(0.55))
                    .border_widths(Edges::all(px(1.0)));
            }
            window.paint_quad(quad);
        }

        let dim = if focused.is_some() && !is_hovered && !is_selected {
            DIM_ALPHA_MULTIPLIER.max(0.45)
        } else {
            1.0
        };
        let text_y = ry + ((rh - fs * 1.25) * 0.5).max(0.0);

        // Left label column.
        let label_end = plot_x - 10.0;
        let label_w = (label_end - rx).max(0.0);
        if label_w > 12.0 && rh >= 10.0 {
            let weight = if is_hovered || is_selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            window.with_content_mask(
                Some(ContentMask {
                    bounds: Bounds::new(
                        point(px(rx + 4.0), px(ry)),
                        size(px((label_w - 4.0).max(0.0)), px(rh)),
                    ),
                }),
                |window| {
                    paint_text(
                        window,
                        cx,
                        &slice.label,
                        (rx + 4.0, text_y),
                        TextAlign::Left,
                        None,
                        fs,
                        color_to_hsla(style.text).opacity(dim),
                        weight,
                        &style.font_family,
                        text_cache,
                    );
                },
            );
        }

        // Diverging bar quad with rounded outer corner.
        if let Some((bar_x, bar_y, bar_w, bar_h)) = slice.bar_rect
            && bar_w > 0.0
            && bar_h > 0.0
        {
            let r = 3.0_f32.min(bar_h * 0.35).min(bar_w * 0.5);
            let corners = if slice.value >= 0.0 {
                Corners {
                    top_left: px(0.0),
                    top_right: px(r),
                    bottom_right: px(r),
                    bottom_left: px(0.0),
                }
            } else {
                Corners {
                    top_left: px(r),
                    top_right: px(0.0),
                    bottom_right: px(0.0),
                    bottom_left: px(r),
                }
            };
            let mut quad = fill(
                Bounds::new(point(px(bar_x), px(bar_y)), size(px(bar_w), px(bar_h))),
                color_to_hsla(slice.color).opacity(dim),
            )
            .corner_radii(corners);
            if is_selected {
                quad = quad
                    .border_color(color_to_hsla(style.text).opacity(0.65))
                    .border_widths(Edges::all(px(1.0)));
            }
            window.paint_quad(quad);
        }

        // Right signed value & share annotation.
        let right_x = plot_x + plot_w + 10.0;
        let right_w = (rx + rw - right_x).max(0.0);
        if right_w > 24.0 && rh >= 10.0 {
            let signed_val = format_signed_value(slice.value, style);
            let annotation = if right_w >= 110.0 {
                format!(
                    "{signed_val} ({})",
                    format_signed_pct(slice.share, false, 1)
                )
            } else {
                format_signed_pct(slice.share, false, 1)
            };
            let shaped = shape_text(
                window,
                &annotation,
                fs,
                color_to_hsla(slice.color).opacity(dim),
                FontWeight::MEDIUM,
                &style.font_family,
                text_cache,
            );
            let ax = (rx + rw - 4.0 - f32::from(shaped.width)).max(right_x);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: Bounds::new(point(px(right_x), px(ry)), size(px(right_w), px(rh))),
                }),
                |window| {
                    let _ = shaped.paint(
                        point(px(ax), px(text_y)),
                        px(fs * 1.25),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                },
            );
        }
    }

    // Vertical zero axis painted cleanly over bar origins.
    if plot_w > 0.0 && plot_h > 0.0 && layout.zero_x.is_finite() {
        window.paint_quad(fill(
            Bounds::new(
                point(px(layout.zero_x - 0.5), px(plot_y)),
                size(px(1.0), px(plot_h)),
            ),
            color_to_hsla(style.zero_line),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_wedge(
    cx: f32,
    cy: f32,
    inner_r: f32,
    outer_r: f32,
    start_angle: f32,
    end_angle: f32,
    color: gpui_kit::Hsla,
    window: &mut Window,
) {
    if !cx.is_finite()
        || !cy.is_finite()
        || !outer_r.is_finite()
        || outer_r <= 0.0
        || !start_angle.is_finite()
        || !end_angle.is_finite()
        || end_angle <= start_angle
    {
        return;
    }

    // Split full-circle rings into two halves so tessellators never see a
    // self-touching 360-degree seam.
    if is_full_circle(start_angle, end_angle) {
        let mid = start_angle + PI;
        paint_single_wedge(cx, cy, inner_r, outer_r, start_angle, mid, color, window);
        paint_single_wedge(cx, cy, inner_r, outer_r, mid, end_angle, color, window);
    } else {
        paint_single_wedge(
            cx,
            cy,
            inner_r,
            outer_r,
            start_angle,
            end_angle,
            color,
            window,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_single_wedge(
    cx: f32,
    cy: f32,
    inner_r: f32,
    outer_r: f32,
    start_angle: f32,
    end_angle: f32,
    color: gpui_kit::Hsla,
    window: &mut Window,
) {
    let sweep = end_angle - start_angle;
    if sweep <= 0.0 || !outer_r.is_finite() || outer_r <= 0.0 {
        return;
    }
    let outer_start = point(
        px(cx + outer_r * start_angle.cos()),
        px(cy + outer_r * start_angle.sin()),
    );
    let outer_end = point(
        px(cx + outer_r * end_angle.cos()),
        px(cy + outer_r * end_angle.sin()),
    );
    let large_arc = sweep > PI;
    let mut builder = PathBuilder::fill();

    let solid_pie = !inner_r.is_finite() || inner_r <= 0.5;
    if solid_pie {
        builder.move_to(point(px(cx), px(cy)));
        builder.line_to(outer_start);
        builder.arc_to(
            point(px(outer_r), px(outer_r)),
            px(0.0),
            large_arc,
            true,
            outer_end,
        );
    } else {
        let inner_end = point(
            px(cx + inner_r * end_angle.cos()),
            px(cy + inner_r * end_angle.sin()),
        );
        let inner_start = point(
            px(cx + inner_r * start_angle.cos()),
            px(cy + inner_r * start_angle.sin()),
        );
        builder.move_to(outer_start);
        builder.arc_to(
            point(px(outer_r), px(outer_r)),
            px(0.0),
            large_arc,
            true,
            outer_end,
        );
        builder.line_to(inner_end);
        builder.arc_to(
            point(px(inner_r), px(inner_r)),
            px(0.0),
            large_arc,
            false,
            inner_start,
        );
    }
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn tooltip_anchor(
    layout: &AllocationLayout,
    slice: &AllocationSlice,
    cursor_pos: Option<Point<Pixels>>,
) -> (f32, f32) {
    if let Some(pos) = cursor_pos {
        let px = f32::from(pos.x);
        let py = f32::from(pos.y);
        if px.is_finite() && py.is_finite() {
            return (px, py);
        }
    }
    if let Some((bx, by, bw, bh)) = slice.bar_rect {
        return (bx + bw * 0.5, by + bh * 0.5);
    }
    let mid = (slice.start_angle + slice.end_angle) * 0.5;
    let r = (layout.inner_radius + layout.outer_radius) * 0.5;
    (
        layout.center_x + r * mid.cos(),
        layout.center_y + r * mid.sin(),
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_slice_tooltip(
    slice: &AllocationSlice,
    subtitle: Option<&str>,
    mode: AllocationLayoutMode,
    anchor_x: f32,
    anchor_y: f32,
    container_bounds: Bounds<Pixels>,
    style: &AllocationStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let val_line = match mode {
        AllocationLayoutMode::Donut => format!("Value: {}", format_value(slice.value, style)),
        AllocationLayoutMode::ExposureBar => {
            format!("Exposure: {}", format_signed_value(slice.value, style))
        }
    };
    let share_line = match mode {
        AllocationLayoutMode::Donut => format!("Share: {:.2}%", slice.share * 100.0),
        AllocationLayoutMode::ExposureBar => {
            format!("Gross share: {}", format_signed_pct(slice.share, false, 2))
        }
    };
    let mut lines: Vec<(&str, Color, FontWeight)> = Vec::with_capacity(4);
    lines.push((&slice.label, style.tooltip_text, FontWeight::SEMIBOLD));
    if let Some(sub) = subtitle {
        lines.push((sub, style.tooltip_muted_text, FontWeight::NORMAL));
    }
    lines.push((&val_line, style.tooltip_text, FontWeight::MEDIUM));
    lines.push((&share_line, style.tooltip_muted_text, FontWeight::NORMAL));

    paint_tooltip_card(
        window,
        cx,
        anchor_x,
        anchor_y,
        container_bounds,
        &lines,
        style.tooltip_background,
        style.tooltip_border,
        style.small_font_size.clamp(10.0, 12.5),
        &style.font_family,
        text_cache,
    );
}

fn paint_empty_state(
    bounds: Bounds<Pixels>,
    style: &AllocationStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 80.0 || h < 40.0 {
        return;
    }
    let fs = style.font_size.max(10.0);
    let shaped = shape_text(
        window,
        "No allocation data",
        fs,
        color_to_hsla(style.muted_text),
        FontWeight::NORMAL,
        &style.font_family,
        text_cache,
    );
    let tx = f32::from(bounds.origin.x) + (w - f32::from(shaped.width)) * 0.5;
    let ty = f32::from(bounds.origin.y) + (h - fs * 1.25) * 0.5;
    let _ = shaped.paint(
        point(px(tx), px(ty)),
        px(fs * 1.25),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn format_value(value: f64, style: &AllocationStyle) -> String {
    if let Some(fmt) = &style.value_formatter {
        fmt(value)
    } else {
        format_compact_number(value)
    }
}

fn format_signed_value(value: f64, style: &AllocationStyle) -> String {
    if let Some(fmt) = &style.value_formatter {
        fmt(value)
    } else if value.is_finite() && value > 0.0 {
        format!("+{}", format_compact_number(value))
    } else {
        format_compact_number(value)
    }
}

fn is_valid_paint_bounds(bounds: Bounds<Pixels>) -> bool {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    ox.is_finite() && oy.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}
