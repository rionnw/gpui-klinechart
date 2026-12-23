//! Canvas painting for a resolved [`super::layout::LegendLayoutPlan`].

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, Hsla, TextAlign, Window, fill, point, px,
    size,
};
use gpui_klinechart::PrimitivePaintContext;

use super::LegendPrimitive;
use super::layout::{DIM_ALPHA_FACTOR, LegendLayoutPlan, ROW_PAD_Y, SWATCH_SIZE};

const REMOVE_DIM_ALPHA_FACTOR: f32 = 0.72;

pub(super) fn paint_legend_plan(
    legend: &LegendPrimitive,
    plan: &LegendLayoutPlan,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let palette = ctx.palette();
    let font_size = legend.style.font_size;
    let text_color = legend
        .style
        .text_color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or(palette.text);
    let muted_color = legend
        .style
        .muted_text_color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or(palette.muted_text);
    let bg_color = if let Some(explicit) = legend.style.background_color {
        Some(ctx.resolve_color(explicit))
    } else if legend.style.background_alpha > 0.0 {
        Some(Hsla {
            a: legend.style.background_alpha,
            ..palette.panel_background
        })
    } else {
        legend.style.border_color.map(|_| Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 0.0,
        })
    };
    let border_color = legend.style.border_color.map(|c| ctx.resolve_color(c));
    let corner = Corners::all(px(legend.style.corner_radius));

    for row in &plan.rows {
        if let Some(bg) = bg_color {
            let mut quad = fill(row.bounds, bg).corner_radii(corner);
            if let Some(border) = border_color {
                quad = quad.border_color(border).border_widths(Edges::all(px(1.0)));
            }
            window.paint_quad(quad);
        }
        let text_y = f32::from(row.bounds.origin.y) as f64 + ROW_PAD_Y;
        let row_h = f32::from(row.bounds.size.height) as f64;
        window.with_content_mask(Some(ContentMask { bounds: row.bounds }), |window| {
            for item in &row.items {
                let dim_factor = if item.dimmed { DIM_ALPHA_FACTOR } else { 1.0 };
                if let Some((_, toggle_bounds)) = item.toggle_hit {
                    let glyph = if item.dimmed { "○" } else { "●" };
                    let mut glyph_color = item.swatch.unwrap_or(text_color);
                    glyph_color.a *= if item.dimmed {
                        REMOVE_DIM_ALPHA_FACTOR
                    } else {
                        1.0
                    };
                    let shaped =
                        ctx.shape_text(window, glyph, font_size, glyph_color, FontWeight::NORMAL);
                    let gx = f32::from(toggle_bounds.origin.x) as f64
                        + (f32::from(toggle_bounds.size.width) as f64
                            - f32::from(shaped.width) as f64)
                            * 0.5;
                    let gy = f32::from(toggle_bounds.origin.y) as f64 + (row_h - plan.line_h) * 0.5;
                    let _ = shaped.paint(
                        point(px(gx as f32), px(gy as f32)),
                        px(plan.line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                if let Some(swatch_color) = item.swatch {
                    let mut color = swatch_color;
                    color.a *= dim_factor;
                    let swatch_y = text_y + (plan.line_h - SWATCH_SIZE) * 0.5;
                    let swatch_bounds = Bounds::new(
                        point(px(item.swatch_x as f32), px(swatch_y as f32)),
                        size(px(SWATCH_SIZE as f32), px(SWATCH_SIZE as f32)),
                    );
                    window
                        .paint_quad(fill(swatch_bounds, color).corner_radii(Corners::all(px(1.5))));
                }
                if let Some(ref shaped) = item.label {
                    let _ = shaped.paint(
                        point(px(item.label_x as f32), px(text_y as f32)),
                        px(plan.line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                if let Some(ref shaped) = item.value {
                    let _ = shaped.paint(
                        point(px(item.value_x as f32), px(text_y as f32)),
                        px(plan.line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                if let Some((_, remove_bounds)) = item.remove_hit {
                    let mut color = muted_color;
                    if item.dimmed {
                        color.a *= REMOVE_DIM_ALPHA_FACTOR;
                    }
                    let shaped = ctx.shape_text(window, "×", font_size, color, FontWeight::MEDIUM);
                    let rx = f32::from(remove_bounds.origin.x) as f64
                        + (f32::from(remove_bounds.size.width) as f64
                            - f32::from(shaped.width) as f64)
                            * 0.5;
                    let ry = f32::from(remove_bounds.origin.y) as f64 + (row_h - plan.line_h) * 0.5;
                    let _ = shaped.paint(
                        point(px(rx as f32), px(ry as f32)),
                        px(plan.line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        });
    }
}
