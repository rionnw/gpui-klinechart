//! Order lines, position cards, and execution markers (`TradingPrimitive`).

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::{
    App, Bounds, Corners, CursorStyle, FontWeight, Hsla, PathBuilder, Pixels, Point, TextAlign,
    Window, fill, point, px, size,
};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, Color, LinePattern, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass,
    PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, validate_finite, validate_line_pattern, validate_non_empty_id, validate_positive,
};
use crate::stroke::{bounds_contains, paint_horizontal_line};

const ORDER_HIT_PREFIX: &str = "trading:order:";
const POSITION_HIT_PREFIX: &str = "trading:pos:";
const EXECUTION_HIT_PREFIX: &str = "trading:exec:";

const CARD_HEIGHT: f64 = 20.0;
const BUTTON_WIDTH: f64 = 18.0;
const CARD_RIGHT_MARGIN: f64 = 8.0;
const LINE_HIT_TOLERANCE: f64 = 5.0;
const DEFAULT_EXEC_SIZE: f32 = 9.0;

/// Trade direction used for semantic default coloring (`Buy` -> `up_candle`,
/// `Sell` -> `down_candle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TradeSide {
    /// Buy / long direction.
    Buy,
    /// Sell / short direction.
    Sell,
}

/// Horizontal working order line with inline card and optional cancel button.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OrderLine {
    /// Unique non-empty host order identifier (may contain `:` characters).
    pub id: String,
    /// Order direction.
    pub side: TradeSide,
    /// Limit/stop order price (must be finite).
    pub price: f64,
    /// Quantity display text (e.g. `"0.5"`).
    pub quantity_text: String,
    /// Order label (e.g. `"LMT BUY"`).
    pub label: String,
    /// Optional explicit color; `None` resolves from `side` via `ctx.palette()`.
    pub color: Option<Color>,
    /// Whether dragging is advertised via cursor hint.
    pub draggable: bool,
    /// Whether the inline cancel (`x`) button is rendered and hit-testable.
    pub cancellable: bool,
}

impl OrderLine {
    fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("order.id", &self.id)?;
        validate_finite("order.price", self.price)?;
        Ok(())
    }
}

/// Horizontal open position entry line with PnL card and optional reverse/close buttons.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PositionLine {
    /// Unique non-empty host position identifier (may contain `:` characters).
    pub id: String,
    /// Position direction.
    pub side: TradeSide,
    /// Average entry price (must be finite).
    pub entry_price: f64,
    /// Position quantity display text.
    pub quantity_text: String,
    /// Unrealized PnL display text (e.g. `"+124.50"`).
    pub pnl_text: String,
    /// Optional explicit color; `None` resolves from `side` via `ctx.palette()`.
    pub color: Option<Color>,
    /// Whether the inline close (`x`) button is shown.
    pub closable: bool,
    /// Whether the inline reverse (`R`) button is shown.
    pub reversible: bool,
}

impl PositionLine {
    fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("position.id", &self.id)?;
        validate_finite("position.entry_price", self.entry_price)?;
        Ok(())
    }
}

/// Historical fill/execution arrow marker anchored at `(timestamp, price)`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ExecutionMark {
    /// Unique non-empty host execution identifier (may contain `:` characters).
    pub id: String,
    /// Execution timestamp.
    pub timestamp: i64,
    /// Fill direction.
    pub side: TradeSide,
    /// Fill price (must be finite).
    pub price: f64,
    /// Executed quantity display text.
    pub quantity_text: String,
    /// Optional explicit color; `None` resolves from `side` via `ctx.palette()`.
    pub color: Option<Color>,
}

impl ExecutionMark {
    fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("execution.id", &self.id)?;
        validate_finite("execution.price", self.price)?;
        Ok(())
    }
}

/// Typed hit target decoded from a [`PrimitiveHit`] produced by [`TradingPrimitive`].
///
/// Uses prefix + `rsplit_once(':')` decoding so host IDs containing `:` (such as
/// `"BINANCE:BTCUSDT:ord-42"`) always parse unambiguously.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradingHit<'a> {
    /// Clicked the cancel button on an [`OrderLine`].
    OrderCancel(&'a str),
    /// Clicked the body/card/axis tag of an [`OrderLine`].
    OrderBody(&'a str),
    /// Clicked the close button on a [`PositionLine`].
    PositionClose(&'a str),
    /// Clicked the reverse button on a [`PositionLine`].
    PositionReverse(&'a str),
    /// Clicked the body/card/axis tag of a [`PositionLine`].
    PositionBody(&'a str),
    /// Clicked an [`ExecutionMark`].
    Execution(&'a str),
}

impl<'a> TradingHit<'a> {
    /// Parses a [`PrimitiveHit`] produced by [`TradingPrimitive`].
    #[must_use]
    pub fn parse(hit: &'a PrimitiveHit) -> Option<Self> {
        if let Some(rest) = hit.part_id.strip_prefix(ORDER_HIT_PREFIX) {
            let (id, action) = rest.rsplit_once(':')?;
            return match action {
                "cancel" => Some(Self::OrderCancel(id)),
                "body" => Some(Self::OrderBody(id)),
                _ => None,
            };
        }
        if let Some(rest) = hit.part_id.strip_prefix(POSITION_HIT_PREFIX) {
            let (id, action) = rest.rsplit_once(':')?;
            return match action {
                "close" => Some(Self::PositionClose(id)),
                "reverse" => Some(Self::PositionReverse(id)),
                "body" => Some(Self::PositionBody(id)),
                _ => None,
            };
        }
        if let Some(id) = hit.part_id.strip_prefix(EXECUTION_HIT_PREFIX) {
            return Some(Self::Execution(id));
        }
        None
    }
}

/// Main-pane `AboveSeries` primitive for working orders, open positions, and
/// execution markers.
#[derive(Debug, Clone)]
pub struct TradingPrimitive {
    orders: Vec<OrderLine>,
    positions: Vec<PositionLine>,
    executions: Vec<ExecutionMark>,
    include_in_autoscale: bool,
    show_orders: bool,
    show_positions: bool,
    show_executions: bool,
    order_line_width: f32,
    order_line_pattern: LinePattern,
    position_line_width: f32,
    position_line_pattern: LinePattern,
    execution_size: f32,
}

impl Default for TradingPrimitive {
    fn default() -> Self {
        Self {
            orders: Vec::new(),
            positions: Vec::new(),
            executions: Vec::new(),
            include_in_autoscale: false,
            show_orders: true,
            show_positions: true,
            show_executions: true,
            order_line_width: 1.0,
            order_line_pattern: LinePattern::Dashed {
                dash: 4.0,
                gap: 3.0,
            },
            position_line_width: 1.5,
            position_line_pattern: LinePattern::Solid,
            execution_size: DEFAULT_EXEC_SIZE,
        }
    }
}

impl TradingPrimitive {
    /// Creates an empty trading primitive with autoscale contribution disabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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
        self.order_line_width = width;
        self.order_line_pattern = pattern;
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
        self.position_line_width = width;
        self.position_line_pattern = pattern;
        Ok(())
    }

    /// Sets the execution triangle marker diameter in logical pixels.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPositiveValue`] if `size` is invalid.
    pub fn try_set_execution_size(&mut self, size: f32) -> Result<(), OverlayError> {
        validate_positive("trading.execution_size", size)?;
        self.execution_size = size;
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

fn side_color(side: TradeSide, explicit: Option<Color>, ctx: &PrimitivePaintContext<'_>) -> Hsla {
    if let Some(c) = explicit {
        return ctx.resolve_color(c);
    }
    let palette = ctx.palette();
    match side {
        TradeSide::Buy => palette.up_candle,
        TradeSide::Sell => palette.down_candle,
    }
}

struct OrderCardLayout {
    card: Bounds<Pixels>,
    body: Bounds<Pixels>,
    cancel_btn: Option<Bounds<Pixels>>,
    text: String,
}

fn layout_order_card(
    order: &OrderLine,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> OrderCardLayout {
    let plot = ctx.plot_bounds();
    let plot_x1 = f32::from(plot.origin.x) as f64 + f32::from(plot.size.width) as f64;
    let font_size = (ctx.style().label_font_size - 1.0).max(9.0);
    let text = if order.quantity_text.is_empty() {
        order.label.clone()
    } else if order.label.is_empty() {
        order.quantity_text.clone()
    } else {
        format!("{} {}", order.label, order.quantity_text)
    };
    let body_w = ctx.measure_text_width(&text, font_size) + 12.0;
    let btn_w = if order.cancellable { BUTTON_WIDTH } else { 0.0 };
    let total_w = body_w + btn_w;
    let right = plot_x1 - CARD_RIGHT_MARGIN;
    let left = right - total_w;
    let top = ctx.snap(y) - CARD_HEIGHT * 0.5;
    let card = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(total_w as f32), px(CARD_HEIGHT as f32)),
    );
    let body = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(body_w as f32), px(CARD_HEIGHT as f32)),
    );
    let cancel_btn = order.cancellable.then(|| {
        Bounds::new(
            point(px((left + body_w) as f32), px(top as f32)),
            size(px(BUTTON_WIDTH as f32), px(CARD_HEIGHT as f32)),
        )
    });
    OrderCardLayout {
        card,
        body,
        cancel_btn,
        text,
    }
}

struct PositionCardLayout {
    card: Bounds<Pixels>,
    body: Bounds<Pixels>,
    reverse_btn: Option<Bounds<Pixels>>,
    close_btn: Option<Bounds<Pixels>>,
    text: String,
}

fn layout_position_card(
    pos: &PositionLine,
    y: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> PositionCardLayout {
    let plot = ctx.plot_bounds();
    let plot_x1 = f32::from(plot.origin.x) as f64 + f32::from(plot.size.width) as f64;
    let font_size = (ctx.style().label_font_size - 1.0).max(9.0);
    let text = if pos.pnl_text.is_empty() {
        pos.quantity_text.clone()
    } else if pos.quantity_text.is_empty() {
        pos.pnl_text.clone()
    } else {
        format!("{} | {}", pos.quantity_text, pos.pnl_text)
    };
    let body_w = ctx.measure_text_width(&text, font_size) + 12.0;
    let rev_w = if pos.reversible { BUTTON_WIDTH } else { 0.0 };
    let close_w = if pos.closable { BUTTON_WIDTH } else { 0.0 };
    let total_w = body_w + rev_w + close_w;
    let right = plot_x1 - CARD_RIGHT_MARGIN;
    let left = right - total_w;
    let top = ctx.snap(y) - CARD_HEIGHT * 0.5;
    let card = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(total_w as f32), px(CARD_HEIGHT as f32)),
    );
    let body = Bounds::new(
        point(px(left as f32), px(top as f32)),
        size(px(body_w as f32), px(CARD_HEIGHT as f32)),
    );
    let mut cursor_x = left + body_w;
    let reverse_btn = pos.reversible.then(|| {
        let b = Bounds::new(
            point(px(cursor_x as f32), px(top as f32)),
            size(px(BUTTON_WIDTH as f32), px(CARD_HEIGHT as f32)),
        );
        cursor_x += BUTTON_WIDTH;
        b
    });
    let close_btn = pos.closable.then(|| {
        Bounds::new(
            point(px(cursor_x as f32), px(top as f32)),
            size(px(BUTTON_WIDTH as f32), px(CARD_HEIGHT as f32)),
        )
    });
    PositionCardLayout {
        card,
        body,
        reverse_btn,
        close_btn,
        text,
    }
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

fn visible_execution_range(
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

fn visible_axis_y(price: f64, y0: f64, y1: f64, ctx: &PrimitivePaintContext<'_>) -> Option<f64> {
    let y = ctx.value_to_y(price)?;
    (y >= y0 && y <= y1).then_some(y)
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
        if !self.include_in_autoscale {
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
        if self.include_in_autoscale
            && ((self.show_orders && !self.orders.is_empty())
                || (self.show_positions && !self.positions.is_empty()))
        {
            let pad = CARD_HEIGHT * 0.5 + 2.0;
            (pad, pad)
        } else {
            (0.0, 0.0)
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        let plot = ctx.plot_bounds();
        let x0 = f32::from(plot.origin.x) as f64;
        let x1 = x0 + f32::from(plot.size.width) as f64;
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let font_size = (ctx.style().label_font_size - 1.0).max(9.0);

        // 1. Execution marks (below cards).
        if self.show_executions {
            let exec_range = visible_execution_range(&self.executions, ctx);
            let half = f64::from(self.execution_size) * 0.5;
            for exec in &self.executions[exec_range] {
                let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(exec.timestamp),
                    ctx.value_to_y(exec.price),
                ) else {
                    continue;
                };
                let color = side_color(exec.side, exec.color, ctx);
                let mut builder = PathBuilder::fill();
                match exec.side {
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
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            }
        }

        // 2. Position lines & cards.
        if self.show_positions {
            for pos in &self.positions {
                let Some(y) = ctx.value_to_y(pos.entry_price) else {
                    continue;
                };
                if y < y0 - CARD_HEIGHT || y > y1 + CARD_HEIGHT {
                    continue;
                }
                let bg = side_color(pos.side, pos.color, ctx);
                let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                paint_horizontal_line(
                    window,
                    x0,
                    x1,
                    y,
                    self.position_line_width,
                    self.position_line_pattern,
                    bg,
                    ctx,
                );

                let layout = layout_position_card(pos, y, ctx);
                window.paint_quad(fill(layout.card, bg).corner_radii(Corners::all(px(3.0))));
                paint_centered_label(
                    ctx,
                    window,
                    cx,
                    layout.body,
                    &layout.text,
                    font_size,
                    fg,
                    true,
                );
                if let Some(btn) = layout.reverse_btn {
                    let mut btn_bg = bg;
                    btn_bg.l = (btn_bg.l * 0.82).clamp(0.0, 1.0);
                    window.paint_quad(fill(btn, btn_bg));
                    paint_centered_label(ctx, window, cx, btn, "R", font_size, fg, true);
                }
                if let Some(btn) = layout.close_btn {
                    let mut btn_bg = bg;
                    btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                    window.paint_quad(fill(btn, btn_bg));
                    paint_centered_label(ctx, window, cx, btn, "x", font_size, fg, true);
                }
            }
        }

        // 3. Working order lines & cards (topmost).
        if self.show_orders {
            for order in &self.orders {
                let Some(y) = ctx.value_to_y(order.price) else {
                    continue;
                };
                if y < y0 - CARD_HEIGHT || y > y1 + CARD_HEIGHT {
                    continue;
                }
                let bg = side_color(order.side, order.color, ctx);
                let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                paint_horizontal_line(
                    window,
                    x0,
                    x1,
                    y,
                    self.order_line_width,
                    self.order_line_pattern,
                    bg,
                    ctx,
                );

                let layout = layout_order_card(order, y, ctx);
                window.paint_quad(fill(layout.card, bg).corner_radii(Corners::all(px(3.0))));
                paint_centered_label(
                    ctx,
                    window,
                    cx,
                    layout.body,
                    &layout.text,
                    font_size,
                    fg,
                    false,
                );
                if let Some(btn) = layout.cancel_btn {
                    let mut btn_bg = bg;
                    btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                    window.paint_quad(fill(btn, btn_bg));
                    paint_centered_label(ctx, window, cx, btn, "x", font_size, fg, true);
                }
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        if self.show_positions {
            for pos in &self.positions {
                if let Some(y) = visible_axis_y(pos.entry_price, y0, y1, ctx) {
                    out.push(y);
                }
            }
        }
        if self.show_orders {
            for order in &self.orders {
                if let Some(y) = visible_axis_y(order.price, y0, y1, ctx) {
                    out.push(y);
                }
            }
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let mut tag_idx = 0usize;

        if self.show_positions {
            for pos in &self.positions {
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
        let pt = (f32::from(point.x) as f64, f32::from(point.y) as f64);
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;

        match pass {
            PrimitiveHitPass::ValueAxis => {
                // Reverse paint order: orders first, then positions.
                let tag_count = ctx.resolved_value_axis_tag_count();
                let mut tag_idx = tag_count;
                if self.show_orders {
                    for order in self.orders.iter().rev() {
                        if let Some(y) = visible_axis_y(order.price, y0, y1, ctx) {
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
                        if let Some(y) = visible_axis_y(pos.entry_price, y0, y1, ctx) {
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
                        if y < y0 - CARD_HEIGHT || y > y1 + CARD_HEIGHT {
                            continue;
                        }
                        let layout = layout_order_card(order, y, ctx);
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
                        if y < y0 - CARD_HEIGHT || y > y1 + CARD_HEIGHT {
                            continue;
                        }
                        let layout = layout_position_card(pos, y, ctx);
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
                    let hit_r = f64::from(self.execution_size) * 0.5 + 4.0;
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
    use super::*;

    #[test]
    fn trading_validates_atomically_and_parses_colon_containing_ids() {
        let mut trading = TradingPrimitive::new();
        let order_id = "BINANCE:BTCUSDT:ord:1001";
        trading
            .try_upsert_order(OrderLine {
                id: order_id.to_owned(),
                side: TradeSide::Buy,
                price: 101.5,
                quantity_text: "0.25".to_owned(),
                label: "LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .unwrap();
        assert_eq!(trading.orders().len(), 1);

        // Duplicate order fails atomically without altering current orders.
        assert_eq!(
            trading.try_set_orders(vec![
                OrderLine {
                    id: "dup".to_owned(),
                    side: TradeSide::Buy,
                    price: 100.0,
                    quantity_text: "1".to_owned(),
                    label: "A".to_owned(),
                    color: None,
                    draggable: false,
                    cancellable: false,
                },
                OrderLine {
                    id: "dup".to_owned(),
                    side: TradeSide::Sell,
                    price: 102.0,
                    quantity_text: "1".to_owned(),
                    label: "B".to_owned(),
                    color: None,
                    draggable: false,
                    cancellable: false,
                },
            ]),
            Err(OverlayError::DuplicateId {
                id: "dup".to_owned(),
            })
        );
        assert_eq!(trading.orders()[0].id, order_id);

        // Empty id rejected.
        assert_eq!(
            trading.try_upsert_position(PositionLine {
                id: "   ".to_owned(),
                side: TradeSide::Buy,
                entry_price: 100.0,
                quantity_text: "1".to_owned(),
                pnl_text: "+5".to_owned(),
                color: None,
                closable: true,
                reversible: true,
            }),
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
}
