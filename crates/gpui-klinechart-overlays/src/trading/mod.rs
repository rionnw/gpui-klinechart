//! Order lines, position cards, and execution markers (`TradingPrimitive`) and
//! optional order-drag/action helper (`TradingInteractionHelper`).

mod controller;
mod paint;
mod types;

pub use controller::{TradingAction, TradingInteractionHelper};
pub use types::{
    ExecutionMark, OrderLine, PositionLine, TradeSide, TradingCardAlign, TradingCardStyle,
    TradingHit, TradingStyle,
};

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::{App, CursorStyle, Pixels, Point, Window};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, LinePattern, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{OverlayError, validate_line_pattern, validate_positive};
use crate::stroke::bounds_contains;

use paint::{
    layout_order_card, layout_position_card, paint_executions, paint_order, paint_position,
    should_show_axis_tag, side_color, visible_axis_y, visible_execution_range,
};
use types::{EXECUTION_HIT_PREFIX, ORDER_HIT_PREFIX, POSITION_HIT_PREFIX};

const LINE_HIT_TOLERANCE: f64 = 5.0;

/// Main-pane `AboveSeries` primitive for working orders, open positions, and
/// execution markers.
#[derive(Debug, Clone)]
pub struct TradingPrimitive {
    orders: Vec<OrderLine>,
    positions: Vec<PositionLine>,
    executions: Vec<ExecutionMark>,
    visible: bool,
    include_in_autoscale: bool,
    show_orders: bool,
    show_positions: bool,
    show_executions: bool,
    style: TradingStyle,
}

impl Default for TradingPrimitive {
    fn default() -> Self {
        Self {
            orders: Vec::new(),
            positions: Vec::new(),
            executions: Vec::new(),
            visible: true,
            include_in_autoscale: false,
            show_orders: true,
            show_positions: true,
            show_executions: true,
            style: TradingStyle::default(),
        }
    }
}

impl TradingPrimitive {
    /// Creates an empty trading primitive with autoscale contribution disabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether this trading overlay is visible across plot, axis tags,
    /// hit-testing, and autoscale.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all orders, positions, executions, tags, hits, and
    /// autoscale contributions owned by this primitive.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Configures whether order and position prices contribute to main-pane
    /// vertical autoscale.
    pub fn set_include_in_autoscale(&mut self, include: bool) {
        self.include_in_autoscale = include;
    }

    /// Returns whether working order lines are visible.
    #[must_use]
    pub fn shows_orders(&self) -> bool {
        self.show_orders
    }

    /// Shows or hides working order lines, cards, tags, and hits.
    pub fn set_show_orders(&mut self, show: bool) {
        self.show_orders = show;
    }

    /// Returns whether open position lines are visible.
    #[must_use]
    pub fn shows_positions(&self) -> bool {
        self.show_positions
    }

    /// Shows or hides open position lines, cards, tags, and hits.
    pub fn set_show_positions(&mut self, show: bool) {
        self.show_positions = show;
    }

    /// Returns whether execution markers are visible.
    #[must_use]
    pub fn shows_executions(&self) -> bool {
        self.show_executions
    }

    /// Shows or hides historical execution markers and hits.
    pub fn set_show_executions(&mut self, show: bool) {
        self.show_executions = show;
    }

    /// Returns the active visual style configuration.
    #[must_use]
    pub fn style(&self) -> &TradingStyle {
        &self.style
    }

    /// Atomically validates and replaces the active visual style.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field or dash pattern is invalid,
    /// leaving the previous style untouched.
    pub fn try_set_style(&mut self, style: TradingStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.style = style;
        Ok(())
    }

    /// Sets stroke width and pattern for working order lines.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `width` or dash lengths are invalid.
    pub fn try_set_order_line_style(
        &mut self,
        width: f32,
        pattern: LinePattern,
    ) -> Result<(), OverlayError> {
        validate_positive("trading.order_line_width", width)?;
        validate_line_pattern(pattern)?;
        self.style.order_line_width = width;
        self.style.order_line_pattern = pattern;
        Ok(())
    }

    /// Sets stroke width and pattern for open position lines.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `width` or dash lengths are invalid.
    pub fn try_set_position_line_style(
        &mut self,
        width: f32,
        pattern: LinePattern,
    ) -> Result<(), OverlayError> {
        validate_positive("trading.position_line_width", width)?;
        validate_line_pattern(pattern)?;
        self.style.position_line_width = width;
        self.style.position_line_pattern = pattern;
        Ok(())
    }

    /// Sets the execution triangle marker diameter in logical pixels.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPositiveValue`] if `size` is invalid.
    pub fn try_set_execution_size(&mut self, size: f32) -> Result<(), OverlayError> {
        validate_positive("trading.execution_size", size)?;
        self.style.execution_size = size;
        Ok(())
    }

    /// Atomically validates and replaces all working order lines.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] on empty/duplicate ID or non-finite price,
    /// leaving existing orders unchanged.
    pub fn try_set_orders(&mut self, orders: Vec<OrderLine>) -> Result<(), OverlayError> {
        let mut seen = HashSet::with_capacity(orders.len());
        for order in &orders {
            order.validate()?;
            if !seen.insert(order.id.as_str()) {
                return Err(OverlayError::DuplicateId {
                    id: order.id.clone(),
                });
            }
        }
        self.orders = orders;
        Ok(())
    }

    /// Validates and inserts or replaces a single order by `order.id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if validation fails, leaving existing orders intact.
    pub fn try_upsert_order(&mut self, order: OrderLine) -> Result<(), OverlayError> {
        order.validate()?;
        if let Some(existing) = self.orders.iter_mut().find(|o| o.id == order.id) {
            *existing = order;
        } else {
            self.orders.push(order);
        }
        Ok(())
    }

    /// Removes an order line by `id`.
    pub fn remove_order(&mut self, id: &str) -> Option<OrderLine> {
        let idx = self.orders.iter().position(|o| o.id == id)?;
        Some(self.orders.remove(idx))
    }

    /// Atomically validates and replaces all open position lines.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] on empty/duplicate ID or non-finite entry price,
    /// leaving existing positions unchanged.
    pub fn try_set_positions(&mut self, positions: Vec<PositionLine>) -> Result<(), OverlayError> {
        let mut seen = HashSet::with_capacity(positions.len());
        for pos in &positions {
            pos.validate()?;
            if !seen.insert(pos.id.as_str()) {
                return Err(OverlayError::DuplicateId { id: pos.id.clone() });
            }
        }
        self.positions = positions;
        Ok(())
    }

    /// Validates and inserts or replaces a single position by `position.id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if validation fails.
    pub fn try_upsert_position(&mut self, position: PositionLine) -> Result<(), OverlayError> {
        position.validate()?;
        if let Some(existing) = self.positions.iter_mut().find(|p| p.id == position.id) {
            *existing = position;
        } else {
            self.positions.push(position);
        }
        Ok(())
    }

    /// Removes a position line by `id`.
    pub fn remove_position(&mut self, id: &str) -> Option<PositionLine> {
        let idx = self.positions.iter().position(|p| p.id == id)?;
        Some(self.positions.remove(idx))
    }

    /// Atomically validates, sorts by timestamp, and replaces execution marks.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] on empty/duplicate ID or non-finite price.
    pub fn try_set_executions(
        &mut self,
        mut executions: Vec<ExecutionMark>,
    ) -> Result<(), OverlayError> {
        let mut seen = HashSet::with_capacity(executions.len());
        for exec in &executions {
            exec.validate()?;
            if !seen.insert(exec.id.as_str()) {
                return Err(OverlayError::DuplicateId {
                    id: exec.id.clone(),
                });
            }
        }
        executions.sort_by_key(|e| e.timestamp);
        self.executions = executions;
        Ok(())
    }

    /// Clears all orders, positions, and execution marks.
    pub fn clear(&mut self) {
        self.orders.clear();
        self.positions.clear();
        self.executions.clear();
    }

    /// Returns registered order lines.
    #[must_use]
    pub fn orders(&self) -> &[OrderLine] {
        &self.orders
    }

    /// Returns registered position lines.
    #[must_use]
    pub fn positions(&self) -> &[PositionLine] {
        &self.positions
    }

    /// Returns registered execution marks sorted by timestamp.
    #[must_use]
    pub fn executions(&self) -> &[ExecutionMark] {
        &self.executions
    }
}

impl Primitive for TradingPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(PaneId::Main)
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn autoscale_info(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        if !self.visible || !self.include_in_autoscale {
            return None;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        if self.show_orders {
            for order in &self.orders {
                lo = lo.min(order.price);
                hi = hi.max(order.price);
            }
        }
        if self.show_positions {
            for pos in &self.positions {
                lo = lo.min(pos.entry_price);
                hi = hi.max(pos.entry_price);
            }
        }
        if lo.is_finite() && hi.is_finite() {
            Some((lo, hi))
        } else {
            None
        }
    }

    fn autoscale_margins(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
        _style: &ChartStyle,
        _inverted: bool,
    ) -> (f64, f64) {
        if self.visible
            && self.include_in_autoscale
            && ((self.show_orders && !self.orders.is_empty())
                || (self.show_positions && !self.positions.is_empty()))
        {
            let pad = f64::from(self.style.card_height) * 0.5 + 2.0;
            (pad, pad)
        } else {
            (0.0, 0.0)
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let card_h = f64::from(self.style.card_height);

        // 1. Execution marks (below cards).
        if self.show_executions {
            paint_executions(&self.executions, self.style.execution_size, ctx, window);
        }

        // 2. Position lines & cards.
        if self.show_positions {
            for pos in &self.positions {
                let Some(y) = ctx.value_to_y(pos.entry_price) else {
                    continue;
                };
                if y < y0 - card_h || y > y1 + card_h {
                    continue;
                }
                paint_position(pos, &self.style, y, ctx, window, cx);
            }
        }

        // 3. Working order lines & cards (topmost).
        if self.show_orders {
            for order in &self.orders {
                let Some(y) = ctx.value_to_y(order.price) else {
                    continue;
                };
                if y < y0 - card_h || y > y1 + card_h {
                    continue;
                }
                paint_order(order, &self.style, y, ctx, window, cx);
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if !self.visible {
            return;
        }
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        if self.show_positions {
            for pos in &self.positions {
                if should_show_axis_tag(&self.style, pos.show_axis_tag)
                    && let Some(y) = visible_axis_y(pos.entry_price, y0, y1, ctx)
                {
                    out.push(y);
                }
            }
        }
        if self.show_orders {
            for order in &self.orders {
                if should_show_axis_tag(&self.style, order.show_axis_tag)
                    && let Some(y) = visible_axis_y(order.price, y0, y1, ctx)
                {
                    out.push(y);
                }
            }
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let mut tag_idx = 0usize;

        if self.show_positions {
            for pos in &self.positions {
                if !should_show_axis_tag(&self.style, pos.show_axis_tag) {
                    continue;
                }
                let Some(y) = visible_axis_y(pos.entry_price, y0, y1, ctx) else {
                    continue;
                };
                let resolved_y = ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y);
                tag_idx += 1;
                let bg = side_color(pos.side, pos.color, ctx);
                let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                let text = ctx.format_value(pos.entry_price);
                ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
            }
        }
        if self.show_orders {
            for order in &self.orders {
                if !should_show_axis_tag(&self.style, order.show_axis_tag) {
                    continue;
                }
                let Some(y) = visible_axis_y(order.price, y0, y1, ctx) else {
                    continue;
                };
                let resolved_y = ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y);
                tag_idx += 1;
                let bg = side_color(order.side, order.color, ctx);
                let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                let text = ctx.format_value(order.price);
                ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
            }
        }
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        if !self.visible {
            return None;
        }
        let pt = (f32::from(point.x) as f64, f32::from(point.y) as f64);
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let card_h = f64::from(self.style.card_height);

        match pass {
            PrimitiveHitPass::ValueAxis => {
                // Reverse paint order: orders first, then positions.
                let tag_count = ctx.resolved_value_axis_tag_count();
                let mut tag_idx = tag_count;
                if self.show_orders {
                    for order in self.orders.iter().rev() {
                        if should_show_axis_tag(&self.style, order.show_axis_tag)
                            && let Some(y) = visible_axis_y(order.price, y0, y1, ctx)
                        {
                            let resolved_y = if tag_count > 0 {
                                tag_idx = tag_idx.saturating_sub(1);
                                ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y)
                            } else {
                                y
                            };
                            if bounds_contains(ctx.value_axis_tag_bounds(resolved_y), pt) {
                                let cursor = if order.draggable {
                                    CursorStyle::ResizeUpDown
                                } else {
                                    CursorStyle::PointingHand
                                };
                                return Some(PrimitiveHit::new(
                                    Cow::Owned(format!("{ORDER_HIT_PREFIX}{}:body", order.id)),
                                    Some(cursor),
                                ));
                            }
                        }
                    }
                }
                if self.show_positions {
                    for pos in self.positions.iter().rev() {
                        if should_show_axis_tag(&self.style, pos.show_axis_tag)
                            && let Some(y) = visible_axis_y(pos.entry_price, y0, y1, ctx)
                        {
                            let resolved_y = if tag_count > 0 {
                                tag_idx = tag_idx.saturating_sub(1);
                                ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y)
                            } else {
                                y
                            };
                            if bounds_contains(ctx.value_axis_tag_bounds(resolved_y), pt) {
                                return Some(PrimitiveHit::new(
                                    Cow::Owned(format!("{POSITION_HIT_PREFIX}{}:body", pos.id)),
                                    Some(CursorStyle::PointingHand),
                                ));
                            }
                        }
                    }
                }
                None
            }
            PrimitiveHitPass::Plot => {
                if !bounds_contains(plot, pt) {
                    return None;
                }
                // Reverse paint order: orders -> positions -> executions; buttons before body.
                if self.show_orders {
                    for order in self.orders.iter().rev() {
                        let Some(y) = ctx.value_to_y(order.price) else {
                            continue;
                        };
                        if y < y0 - card_h || y > y1 + card_h {
                            continue;
                        }
                        let layout = layout_order_card(order, &self.style, y, ctx);
                        if let Some(btn) = layout.cancel_btn
                            && bounds_contains(btn, pt)
                        {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{ORDER_HIT_PREFIX}{}:cancel", order.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                        if bounds_contains(layout.body, pt)
                            || (y >= y0 && y <= y1 && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE)
                        {
                            let cursor = if order.draggable {
                                CursorStyle::ResizeUpDown
                            } else {
                                CursorStyle::PointingHand
                            };
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{ORDER_HIT_PREFIX}{}:body", order.id)),
                                Some(cursor),
                            ));
                        }
                    }
                }

                if self.show_positions {
                    for pos in self.positions.iter().rev() {
                        let Some(y) = ctx.value_to_y(pos.entry_price) else {
                            continue;
                        };
                        if y < y0 - card_h || y > y1 + card_h {
                            continue;
                        }
                        let layout = layout_position_card(pos, &self.style, y, ctx);
                        if let Some(btn) = layout.close_btn
                            && bounds_contains(btn, pt)
                        {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{POSITION_HIT_PREFIX}{}:close", pos.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                        if let Some(btn) = layout.reverse_btn
                            && bounds_contains(btn, pt)
                        {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{POSITION_HIT_PREFIX}{}:reverse", pos.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                        if bounds_contains(layout.body, pt)
                            || (y >= y0 && y <= y1 && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE)
                        {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{POSITION_HIT_PREFIX}{}:body", pos.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                    }
                }

                if self.show_executions {
                    let exec_range = visible_execution_range(&self.executions, ctx);
                    let hit_r = f64::from(self.style.execution_size) * 0.5 + 4.0;
                    for exec in self.executions[exec_range].iter().rev() {
                        if let (Some(x), Some(y)) = (
                            ctx.timestamp_to_x(exec.timestamp),
                            ctx.value_to_y(exec.price),
                        ) && (pt.0 - x).hypot(pt.1 - y) <= hit_r
                        {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{EXECUTION_HIT_PREFIX}{}", exec.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                    }
                }
                None
            }
            // TimeAxis and any future hit passes are not hit-testable for trading overlays.
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::types::pnl_override_color;
    use super::*;
    use gpui_klinechart::Color;

    #[test]
    fn trading_validates_atomically_and_parses_colon_containing_ids() {
        let mut trading = TradingPrimitive::new();
        let order_id = "BINANCE:BTCUSDT:ord:1001";
        trading
            .try_upsert_order(
                OrderLine::new(order_id, TradeSide::Buy, 101.5)
                    .with_quantity_text("0.25")
                    .with_label("LMT")
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .unwrap();
        assert_eq!(trading.orders().len(), 1);

        // Duplicate order fails atomically without altering current orders.
        assert_eq!(
            trading.try_set_orders(vec![
                OrderLine::new("dup", TradeSide::Buy, 100.0)
                    .with_quantity_text("1")
                    .with_label("A"),
                OrderLine::new("dup", TradeSide::Sell, 102.0)
                    .with_quantity_text("1")
                    .with_label("B"),
            ]),
            Err(OverlayError::DuplicateId {
                id: "dup".to_owned(),
            })
        );
        assert_eq!(trading.orders()[0].id, order_id);

        // Empty id rejected.
        assert_eq!(
            trading.try_upsert_position(
                PositionLine::new("   ", TradeSide::Buy, 100.0)
                    .with_quantity_text("1")
                    .with_pnl_text("+5")
                    .with_closable(true)
                    .with_reversible(true)
            ),
            Err(OverlayError::EmptyId {
                field: "position.id",
            })
        );

        // Collision-free hit parsing with `:` inside IDs.
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(
                format!("trading:order:{order_id}:cancel"),
                None
            )),
            Some(TradingHit::OrderCancel(order_id))
        );
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(
                format!("trading:order:{order_id}:body"),
                None
            )),
            Some(TradingHit::OrderBody(order_id))
        );
        let pos_id = "ACCT:1:POS:BTC";
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(
                format!("trading:pos:{pos_id}:close"),
                None
            )),
            Some(TradingHit::PositionClose(pos_id))
        );
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(
                format!("trading:pos:{pos_id}:reverse"),
                None
            )),
            Some(TradingHit::PositionReverse(pos_id))
        );
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(
                format!("trading:pos:{pos_id}:body"),
                None
            )),
            Some(TradingHit::PositionBody(pos_id))
        );
        let exec_id = "FILL:2026:99";
        assert_eq!(
            TradingHit::parse(&PrimitiveHit::new(format!("trading:exec:{exec_id}"), None)),
            Some(TradingHit::Execution(exec_id))
        );

        // Category toggles gate autoscale; style setters validate inputs.
        assert!(trading.shows_orders() && trading.shows_positions() && trading.shows_executions());
        trading.set_include_in_autoscale(true);
        let model = ChartModel::default();
        assert_eq!(trading.autoscale_info(&model, 0..10), Some((101.5, 101.5)));
        trading.set_show_orders(false);
        assert_eq!(trading.autoscale_info(&model, 0..10), None);
        trading.set_show_positions(false);
        trading.set_show_executions(false);
        assert!(!trading.shows_positions() && !trading.shows_executions());
        assert!(
            trading
                .try_set_order_line_style(0.0, LinePattern::Solid)
                .is_err()
        );
        assert!(
            trading
                .try_set_position_line_style(
                    1.5,
                    LinePattern::Dashed {
                        dash: 0.0,
                        gap: 2.0
                    }
                )
                .is_err()
        );
        assert!(trading.try_set_execution_size(-2.0).is_err());
        trading
            .try_set_order_line_style(2.0, LinePattern::Solid)
            .unwrap();
        trading
            .try_set_position_line_style(
                2.5,
                LinePattern::Dashed {
                    dash: 6.0,
                    gap: 3.0,
                },
            )
            .unwrap();
        trading.try_set_execution_size(12.0).unwrap();
    }

    #[test]
    fn pnl_color_classification_handles_signs_numbers_currencies_and_invalid_inputs() {
        let pos = Color::from_rgb_hex(0x22c55e);
        let neg = Color::from_rgb_hex(0xf43f5e);
        let style = TradingStyle::default()
            .with_pnl_positive_color(pos)
            .with_pnl_negative_color(neg);

        assert_eq!(pnl_override_color("+120.50", &style), Some(pos));
        assert_eq!(pnl_override_color("45.50", &style), Some(pos));
        assert_eq!(pnl_override_color("1,234.50", &style), Some(pos));
        assert_eq!(pnl_override_color("$100", &style), Some(pos));
        assert_eq!(pnl_override_color("+$100.50", &style), Some(pos));
        assert_eq!(pnl_override_color("€50.25", &style), Some(pos));
        assert_eq!(pnl_override_color("£12", &style), Some(pos));
        assert_eq!(pnl_override_color("¥1000", &style), Some(pos));
        assert_eq!(pnl_override_color("-30.25", &style), Some(neg));
        assert_eq!(pnl_override_color(" -0.01", &style), Some(neg));
        assert_eq!(pnl_override_color("-$1,234.50", &style), Some(neg));
        assert_eq!(pnl_override_color("−12.50", &style), Some(neg));
        assert_eq!(pnl_override_color("−$5", &style), Some(neg));

        assert_eq!(pnl_override_color("0.00", &style), None);
        assert_eq!(pnl_override_color("+0.00", &style), None);
        assert_eq!(pnl_override_color("-0.00", &style), None);
        assert_eq!(pnl_override_color("−0.00", &style), None);
        assert_eq!(pnl_override_color("", &style), None);
        assert_eq!(pnl_override_color("   ", &style), None);
        assert_eq!(pnl_override_color("N/A", &style), None);
        assert_eq!(pnl_override_color("+N/A", &style), None);
        assert_eq!(pnl_override_color("+abc", &style), None);
        assert_eq!(pnl_override_color("-abc", &style), None);
        assert_eq!(pnl_override_color("+", &style), None);
        assert_eq!(pnl_override_color("-", &style), None);
        assert_eq!(pnl_override_color("--10", &style), None);
        assert_eq!(pnl_override_color("$", &style), None);
        assert_eq!(pnl_override_color("inf", &style), None);
        assert_eq!(pnl_override_color("-inf", &style), None);
        assert_eq!(pnl_override_color("NaN", &style), None);
        assert_eq!(pnl_override_color(",100", &style), None);
        assert_eq!(pnl_override_color("1.2,3", &style), None);

        let unset = TradingStyle::default();
        assert_eq!(pnl_override_color("+10", &unset), None);
        assert_eq!(pnl_override_color("-10", &unset), None);
    }

    #[gpui_kit::test]
    fn trading_batches_default_executions_and_preserves_custom_colors(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, IntoElement, Render, Styled as _, canvas, px, size};
        use gpui_klinechart::core::{Bar, ValueScale, ValueScaleMode};
        use gpui_klinechart::{ChartFrame, PaneAxis, PrimitiveFrame, paint_chart_frame};

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[
                Bar::new(1_000, 100.0, 105.0, 95.0, 102.0, 10.0).unwrap(),
                Bar::new(2_000, 102.0, 108.0, 99.0, 104.0, 12.0).unwrap(),
                Bar::new(3_000, 104.0, 110.0, 101.0, 106.0, 14.0).unwrap(),
            ])
            .unwrap();
        let mut trading = TradingPrimitive::new();
        trading
            .try_set_executions(vec![
                ExecutionMark::new("b1", 1_000, TradeSide::Buy, 98.0),
                ExecutionMark::new("b2", 2_000, TradeSide::Buy, 100.0),
                ExecutionMark::new("s1", 2_000, TradeSide::Sell, 107.0),
                ExecutionMark::new("c1", 3_000, TradeSide::Buy, 102.0)
                    .with_color(Color::from_rgb_hex(0xf59e0b)),
            ])
            .unwrap();

        struct Host {
            model: ChartModel,
            trading: TradingPrimitive,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let model = self.model.clone();
                let trading = self.trading.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 115.0).unwrap();
                        let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                        let style = ChartStyle::dark();
                        let scope = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frame = PrimitiveFrame::new(&scope, &trading);
                        let frame = ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                            .with_primitives(std::slice::from_ref(&prim_frame));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full()
            }
        }

        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                model,
                trading,
            })
            .into();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}
