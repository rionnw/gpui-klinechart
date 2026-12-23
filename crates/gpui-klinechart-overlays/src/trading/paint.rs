//! Layout and canvas painting helpers for [`super::TradingPrimitive`].

use std::ops::Range;

use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, Window, fill, point,
    px, size,
};
use gpui_klinechart::{Color, PrimitivePaintContext};

use crate::color::contrasting_text_color_over;
use crate::stroke::paint_horizontal_line;

use super::types::{
    ExecutionMark, OrderLine, PositionLine, TradeSide, TradingCardAlign, TradingCardStyle,
    TradingStyle, pnl_override_color,
};

pub(super) fn side_color(
    side: TradeSide,
    explicit: Option<Color>,
    ctx: &PrimitivePaintContext<'_>,
) -> Hsla {
    if let Some(c) = explicit {
        return ctx.resolve_color(c);
    }
    let palette = ctx.palette();
    match side {
        TradeSide::Buy => palette.up_candle,
        TradeSide::Sell => palette.down_candle,
    }
}

pub(super) fn should_show_axis_tag(style: &TradingStyle, override_flag: Option<bool>) -> bool {
    override_flag.unwrap_or(style.show_axis_tags)
}

pub(super) fn visible_axis_y(
    price: f64,
    y0: f64,
    y1: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> Option<f64> {
    let y = ctx.value_to_y(price)?;
    (y >= y0 && y <= y1).then_some(y)
}

fn resolved_card_font_size(style: &TradingStyle, ctx: &PrimitivePaintContext<'_>) -> f32 {
    style
        .card_font_size
        .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0))
}

fn effective_button_width(
    label: &str,
    font_size: f32,
    min_width: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> f64 {
    let text_w = ctx.measure_text_width(label, font_size);
    f64::from(min_width).max(text_w + 8.0)
}

fn card_left_x(
    plot_x0: f64,
    plot_x1: f64,
    total_w: f64,
    align: TradingCardAlign,
    margin: f64,
) -> f64 {
    match align {
        TradingCardAlign::Left => plot_x0 + margin,
        TradingCardAlign::Center => ((plot_x0 + plot_x1 - total_w) * 0.5).max(plot_x0 + margin),
        _ => (plot_x1 - margin - total_w).max(plot_x0 + margin),
    }
}

fn pnl_text_color(
    pnl_text: &str,
    style: &TradingStyle,
    default_fg: Hsla,
    ctx: &PrimitivePaintContext<'_>,
) -> Hsla {
    pnl_override_color(pnl_text, style).map_or(default_fg, |c| ctx.resolve_color(c))
}

fn measure_joined_width(
    left: &str,
    sep: &str,
    right: &str,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> f64 {
    if left.is_empty() {
        ctx.measure_text_width(right, font_size)
    } else if right.is_empty() {
        ctx.measure_text_width(left, font_size)
    } else {
        ctx.measure_text_width(left, font_size)
            + ctx.measure_text_width(sep, font_size)
            + ctx.measure_text_width(right, font_size)
    }
}

fn right_edge_corners(is_rightmost: bool, radius: Pixels) -> Corners<Pixels> {
    let r = if is_rightmost { radius } else { px(0.0) };
    Corners {
        top_left: px(0.0),
        top_right: r,
        bottom_right: r,
        bottom_left: px(0.0),
    }
}

fn inset_bounds(bounds: Bounds<Pixels>, inset: f32) -> Bounds<Pixels> {
    let w = (f32::from(bounds.size.width) - inset * 2.0).max(0.0);
    let h = (f32::from(bounds.size.height) - inset * 2.0).max(0.0);
    Bounds::new(
        point(
            px(f32::from(bounds.origin.x) + inset),
            px(f32::from(bounds.origin.y) + inset),
        ),
        size(px(w), px(h)),
    )
}

fn paint_card_frame(
    window: &mut Window,
    card: Bounds<Pixels>,
    card_style: TradingCardStyle,
    accent: Hsla,
    panel_bg: Hsla,
    radius_px: f32,
) {
    let radius = px(radius_px);
    match card_style {
        TradingCardStyle::Outlined => {
            window.paint_quad(fill(card, accent).corner_radii(Corners::all(radius)));
            let inner = inset_bounds(card, 1.0);
            let inner_r = px((radius_px - 1.0).max(0.0));
            window.paint_quad(fill(inner, panel_bg).corner_radii(Corners::all(inner_r)));
        }
        _ => {
            window.paint_quad(fill(card, accent).corner_radii(Corners::all(radius)));
        }
    }
}

fn paint_button_divider(
    window: &mut Window,
    card: Bounds<Pixels>,
    btn: Bounds<Pixels>,
    radius_px: f32,
    accent: Hsla,
    hairline: f64,
) {
    let w = hairline.max(1.0) as f32;
    let x = f32::from(btn.origin.x);
    let card_x0 = f32::from(card.origin.x);
    let card_x1 = card_x0 + f32::from(card.size.width);
    let card_y0 = f32::from(card.origin.y);
    let card_h = f32::from(card.size.height);
    let r = radius_px.min(card_h * 0.5).max(0.0);
    let dist_edge = (x - card_x0).min(card_x1 - (x + w)).max(0.0);
    let corner_inset = if dist_edge < r {
        let dx = r - dist_edge;
        r - (r * r - dx * dx).max(0.0).sqrt()
    } else {
        0.0
    };
    let inset = corner_inset.max(1.0);
    let h = (card_h - inset * 2.0).max(0.0);
    if h <= 0.0 {
        return;
    }
    window.paint_quad(fill(
        Bounds::new(point(px(x), px(card_y0 + inset)), size(px(w), px(h))),
        accent,
    ));
}

pub(super) struct OrderCardLayout {
    pub(super) card: Bounds<Pixels>,
    pub(super) body: Bounds<Pixels>,
    pub(super) cancel_btn: Option<Bounds<Pixels>>,
    pub(super) font_size: f32,
}

pub(super) fn layout_order_card(
    order: &OrderLine,
    style: &TradingStyle,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> OrderCardLayout {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let card_h = f64::from(style.card_height);
    let margin = f64::from(style.card_margin);
    let font_size = resolved_card_font_size(style, ctx);
    let body_w =
        measure_joined_width(&order.label, " ", &order.quantity_text, font_size, ctx) + 12.0;
    let cancel_w = if order.cancellable {
        effective_button_width(&style.cancel_label, font_size, style.button_width, ctx)
    } else {
        0.0
    };
    let total_w = body_w + cancel_w;
    let left = card_left_x(plot_x0, plot_x1, total_w, style.card_align, margin);
    let top = ctx.snap(y) - card_h * 0.5;
    let card = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(total_w as f32), px(card_h as f32)),
    );
    let body = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(body_w as f32), px(card_h as f32)),
    );
    let cancel_btn = order.cancellable.then(|| {
        Bounds::new(
            point(px((left + body_w) as f32), px(top as f32)),
            size(px(cancel_w as f32), px(card_h as f32)),
        )
    });
    OrderCardLayout {
        card,
        body,
        cancel_btn,
        font_size,
    }
}

pub(super) struct PositionCardLayout {
    pub(super) card: Bounds<Pixels>,
    pub(super) body: Bounds<Pixels>,
    pub(super) reverse_btn: Option<Bounds<Pixels>>,
    pub(super) close_btn: Option<Bounds<Pixels>>,
    pub(super) font_size: f32,
}

pub(super) fn layout_position_card(
    pos: &PositionLine,
    style: &TradingStyle,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> PositionCardLayout {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let card_h = f64::from(style.card_height);
    let margin = f64::from(style.card_margin);
    let font_size = resolved_card_font_size(style, ctx);
    let body_w =
        measure_joined_width(&pos.quantity_text, " | ", &pos.pnl_text, font_size, ctx) + 12.0;
    let rev_w = if pos.reversible {
        effective_button_width(&style.reverse_label, font_size, style.button_width, ctx)
    } else {
        0.0
    };
    let close_w = if pos.closable {
        effective_button_width(&style.close_label, font_size, style.button_width, ctx)
    } else {
        0.0
    };
    let total_w = body_w + rev_w + close_w;
    let left = card_left_x(plot_x0, plot_x1, total_w, style.card_align, margin);
    let top = ctx.snap(y) - card_h * 0.5;
    let card = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(total_w as f32), px(card_h as f32)),
    );
    let body = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(body_w as f32), px(card_h as f32)),
    );
    let mut cursor_x = left + body_w;
    let reverse_btn = pos.reversible.then(|| {
        let b = Bounds::new(
            point(px(cursor_x as f32), px(top as f32)),
            size(px(rev_w as f32), px(card_h as f32)),
        );
        cursor_x += rev_w;
        b
    });
    let close_btn = pos.closable.then(|| {
        Bounds::new(
            point(px(cursor_x as f32), px(top as f32)),
            size(px(close_w as f32), px(card_h as f32)),
        )
    });
    PositionCardLayout {
        card,
        body,
        reverse_btn,
        close_btn,
        font_size,
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_joined_centered_label(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    left: &str,
    sep: &str,
    right: &str,
    font_size: f32,
    left_fg: Hsla,
    right_fg: Hsla,
    bold: bool,
) {
    if right.is_empty() {
        paint_centered_label(ctx, window, cx, bounds, left, font_size, left_fg, bold);
        return;
    }
    if left.is_empty() {
        paint_centered_label(ctx, window, cx, bounds, right, font_size, right_fg, bold);
        return;
    }
    let weight = if bold {
        FontWeight::BOLD
    } else {
        FontWeight::MEDIUM
    };
    let shaped_left = ctx.shape_text(window, left, font_size, left_fg, weight);
    let shaped_sep = ctx.shape_text(window, sep, font_size, left_fg, weight);
    let shaped_right = ctx.shape_text(window, right, font_size, right_fg, weight);
    let left_w = f32::from(shaped_left.width) as f64;
    let sep_w = f32::from(shaped_sep.width) as f64;
    let total_w = left_w + sep_w + f32::from(shaped_right.width) as f64;
    let line_h = f64::from(font_size * 1.25);
    let bx = f32::from(bounds.origin.x) as f64;
    let by = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    let start_x = bx + (bw - total_w) * 0.5;
    let text_y = by + (bh - line_h) * 0.5;
    let _ = shaped_left.paint(
        point(px(start_x as f32), px(text_y as f32)),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    let _ = shaped_sep.paint(
        point(px((start_x + left_w) as f32), px(text_y as f32)),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
    let _ = shaped_right.paint(
        point(px((start_x + left_w + sep_w) as f32), px(text_y as f32)),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_centered_label(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    text: &str,
    font_size: f32,
    fg: Hsla,
    bold: bool,
) {
    if text.is_empty() {
        return;
    }
    let weight = if bold {
        FontWeight::BOLD
    } else {
        FontWeight::MEDIUM
    };
    let shaped = ctx.shape_text(window, text, font_size, fg, weight);
    let text_w = f32::from(shaped.width) as f64;
    let line_h = f64::from(font_size * 1.25);
    let bx = f32::from(bounds.origin.x) as f64;
    let by = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    let _ = shaped.paint(
        point(
            px((bx + (bw - text_w) * 0.5) as f32),
            px((by + (bh - line_h) * 0.5) as f32),
        ),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

pub(super) fn visible_execution_range(
    executions: &[ExecutionMark],
    ctx: &PrimitivePaintContext<'_>,
) -> Range<usize> {
    if executions.is_empty() {
        return 0..0;
    }
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let Some((first_ts, last_ts)) =
        crate::stroke::visible_time_window(ctx, plot_x0 - 24.0, plot_x1 + 24.0)
    else {
        return 0..0;
    };
    let lo = executions.partition_point(|e| e.timestamp < first_ts);
    let hi = executions.partition_point(|e| e.timestamp <= last_ts);
    lo..hi
}

fn push_execution_triangle(builder: &mut PathBuilder, side: TradeSide, x: f64, y: f64, half: f64) {
    match side {
        TradeSide::Buy => {
            builder.move_to(point(px(x as f32), px((y - half) as f32)));
            builder.line_to(point(px((x + half) as f32), px((y + half) as f32)));
            builder.line_to(point(px((x - half) as f32), px((y + half) as f32)));
        }
        TradeSide::Sell => {
            builder.move_to(point(px(x as f32), px((y + half) as f32)));
            builder.line_to(point(px((x + half) as f32), px((y - half) as f32)));
            builder.line_to(point(px((x - half) as f32), px((y - half) as f32)));
        }
    }
    builder.close();
}

/// Batches default-colored execution triangles into two `PathBuilder::fill()`
/// calls (one Buy, one Sell) while preserving explicit per-execution colors.
pub(super) fn paint_executions(
    executions: &[ExecutionMark],
    exec_size: f32,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
) {
    let exec_range = visible_execution_range(executions, ctx);
    if exec_range.is_empty() {
        return;
    }
    let half = f64::from(exec_size) * 0.5;
    let mut buy_builder = PathBuilder::fill();
    let mut sell_builder = PathBuilder::fill();
    let mut has_buy = false;
    let mut has_sell = false;
    let mut custom: Vec<(TradeSide, f64, f64, Color)> = Vec::new();

    for exec in &executions[exec_range] {
        let (Some(x), Some(y)) = (
            ctx.timestamp_to_x(exec.timestamp),
            ctx.value_to_y(exec.price),
        ) else {
            continue;
        };
        if let Some(color) = exec.color {
            custom.push((exec.side, x, y, color));
            continue;
        }
        match exec.side {
            TradeSide::Buy => {
                push_execution_triangle(&mut buy_builder, TradeSide::Buy, x, y, half);
                has_buy = true;
            }
            TradeSide::Sell => {
                push_execution_triangle(&mut sell_builder, TradeSide::Sell, x, y, half);
                has_sell = true;
            }
        }
    }

    if has_buy && let Ok(path) = buy_builder.build() {
        window.paint_path(path, ctx.palette().up_candle);
    }
    if has_sell && let Ok(path) = sell_builder.build() {
        window.paint_path(path, ctx.palette().down_candle);
    }
    for (side, x, y, color) in custom {
        let mut builder = PathBuilder::fill();
        push_execution_triangle(&mut builder, side, x, y, half);
        if let Ok(path) = builder.build() {
            window.paint_path(path, ctx.resolve_color(color));
        }
    }
}

pub(super) fn paint_position(
    pos: &PositionLine,
    style: &TradingStyle,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let plot = ctx.plot_bounds();
    let x0 = f32::from(plot.origin.x) as f64;
    let x1 = x0 + f32::from(plot.size.width) as f64;
    let panel_bg = ctx.palette().panel_background;
    let radius = px(style.card_corner_radius);
    let accent = side_color(pos.side, pos.color, ctx);
    let fg = match style.card_style {
        TradingCardStyle::Outlined => accent,
        _ => contrasting_text_color_over(accent, panel_bg),
    };
    let pnl_fg = pnl_text_color(&pos.pnl_text, style, fg, ctx);
    let line_width = pos.line_width.unwrap_or(style.position_line_width);
    let line_pattern = pos.line_pattern.unwrap_or(style.position_line_pattern);
    paint_horizontal_line(window, x0, x1, y, line_width, line_pattern, accent, ctx);

    let layout = layout_position_card(pos, style, y, ctx);
    paint_card_frame(
        window,
        layout.card,
        style.card_style,
        accent,
        panel_bg,
        style.card_corner_radius,
    );
    paint_joined_centered_label(
        ctx,
        window,
        cx,
        layout.body,
        &pos.quantity_text,
        " | ",
        &pos.pnl_text,
        layout.font_size,
        fg,
        pnl_fg,
        true,
    );
    if let Some(btn) = layout.reverse_btn {
        match style.card_style {
            TradingCardStyle::Outlined => {
                paint_button_divider(
                    window,
                    layout.card,
                    btn,
                    style.card_corner_radius,
                    accent,
                    ctx.hairline(),
                );
            }
            _ => {
                let mut btn_bg = accent;
                btn_bg.l = (btn_bg.l * 0.82).clamp(0.0, 1.0);
                window.paint_quad(
                    fill(btn, btn_bg)
                        .corner_radii(right_edge_corners(layout.close_btn.is_none(), radius)),
                );
            }
        }
        paint_centered_label(
            ctx,
            window,
            cx,
            btn,
            &style.reverse_label,
            layout.font_size,
            fg,
            true,
        );
    }
    if let Some(btn) = layout.close_btn {
        match style.card_style {
            TradingCardStyle::Outlined => {
                paint_button_divider(
                    window,
                    layout.card,
                    btn,
                    style.card_corner_radius,
                    accent,
                    ctx.hairline(),
                );
            }
            _ => {
                let mut btn_bg = accent;
                btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                window.paint_quad(fill(btn, btn_bg).corner_radii(right_edge_corners(true, radius)));
            }
        }
        paint_button_glyph(
            ctx,
            window,
            cx,
            btn,
            &style.close_label,
            layout.font_size,
            fg,
            true,
        );
    }
}

pub(super) fn paint_order(
    order: &OrderLine,
    style: &TradingStyle,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let plot = ctx.plot_bounds();
    let x0 = f32::from(plot.origin.x) as f64;
    let x1 = x0 + f32::from(plot.size.width) as f64;
    let panel_bg = ctx.palette().panel_background;
    let radius = px(style.card_corner_radius);
    let accent = side_color(order.side, order.color, ctx);
    let fg = match style.card_style {
        TradingCardStyle::Outlined => accent,
        _ => contrasting_text_color_over(accent, panel_bg),
    };
    let line_width = order.line_width.unwrap_or(style.order_line_width);
    let line_pattern = order.line_pattern.unwrap_or(style.order_line_pattern);
    paint_horizontal_line(window, x0, x1, y, line_width, line_pattern, accent, ctx);

    let layout = layout_order_card(order, style, y, ctx);
    paint_card_frame(
        window,
        layout.card,
        style.card_style,
        accent,
        panel_bg,
        style.card_corner_radius,
    );
    paint_joined_centered_label(
        ctx,
        window,
        cx,
        layout.body,
        &order.label,
        " ",
        &order.quantity_text,
        layout.font_size,
        fg,
        fg,
        false,
    );
    if let Some(btn) = layout.cancel_btn {
        match style.card_style {
            TradingCardStyle::Outlined => {
                paint_button_divider(
                    window,
                    layout.card,
                    btn,
                    style.card_corner_radius,
                    accent,
                    ctx.hairline(),
                );
            }
            _ => {
                let mut btn_bg = accent;
                btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                window.paint_quad(fill(btn, btn_bg).corner_radii(right_edge_corners(true, radius)));
            }
        }
        paint_button_glyph(
            ctx,
            window,
            cx,
            btn,
            &style.cancel_label,
            layout.font_size,
            fg,
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_button_glyph(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    label: &str,
    font_size: f32,
    fg: Hsla,
    bold: bool,
) {
    if matches!(label.trim(), "x" | "X" | "×") {
        paint_close_icon(window, bounds, fg);
    } else {
        paint_centered_label(ctx, window, cx, bounds, label, font_size, fg, bold);
    }
}

/// Paints a font-independent, geometrically centered `×` icon inside `bounds`.
fn paint_close_icon(window: &mut Window, bounds: Bounds<Pixels>, color: Hsla) {
    let bx = f32::from(bounds.origin.x);
    let by = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let inner = (bw.min(bh) - 4.0).max(4.0);
    let span = (inner * 0.50).clamp(5.0, 14.0);
    let half = span * 0.5;
    let thickness = (span * 0.17).clamp(1.25, 2.0);
    let cx = bx + bw * 0.5;
    let cy = by + bh * 0.5;

    let mut builder = PathBuilder::stroke(px(thickness));
    builder.move_to(point(px(cx - half), px(cy - half)));
    builder.line_to(point(px(cx + half), px(cy + half)));
    builder.move_to(point(px(cx + half), px(cy - half)));
    builder.line_to(point(px(cx - half), px(cy + half)));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}
