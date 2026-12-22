//! Order lines, position cards, and execution markers (`TradingPrimitive`) and
//! optional order-drag/action helper (`TradingInteractionHelper`).

mod controller;

pub use controller::{TradingAction, TradingInteractionHelper};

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
    validate_range,
};
use crate::stroke::{bounds_contains, paint_horizontal_line};

const ORDER_HIT_PREFIX: &str = "trading:order:";
const POSITION_HIT_PREFIX: &str = "trading:pos:";
const EXECUTION_HIT_PREFIX: &str = "trading:exec:";

const LINE_HIT_TOLERANCE: f64 = 5.0;
const DEFAULT_CARD_HEIGHT: f32 = 20.0;
const MIN_CARD_HEIGHT: f32 = 4.0;
const MAX_CARD_HEIGHT: f32 = 96.0;
const DEFAULT_CARD_CORNER_RADIUS: f32 = 3.0;
const DEFAULT_CARD_MARGIN: f32 = 8.0;
const DEFAULT_BUTTON_WIDTH: f32 = 18.0;
const MAX_CARD_FONT_SIZE: f32 = 64.0;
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

/// Visual rendering style for inline order and position cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TradingCardStyle {
    /// Filled card background using the side/item color with contrasting text.
    #[default]
    Solid,
    /// Panel-background fill with colored border, accent dividers, and colored text.
    Outlined,
}

/// Horizontal alignment of inline order and position cards within the plot area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TradingCardAlign {
    /// Align cards to the left edge of the plot area offset by [`TradingStyle::card_margin`].
    Left,
    /// Center cards horizontally within the plot area.
    Center,
    /// Align cards to the right edge of the plot area offset by [`TradingStyle::card_margin`].
    #[default]
    Right,
}

/// Visual style configuration for [`TradingPrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct TradingStyle {
    /// Solid or outlined inline card rendering style.
    pub card_style: TradingCardStyle,
    /// Horizontal card alignment inside the plot area.
    pub card_align: TradingCardAlign,
    /// Inline card height in logical pixels (must be finite and within `4.0..=96.0`).
    pub card_height: f32,
    /// Inline card corner radius in logical pixels (must be finite and `>= 0.0`).
    pub card_corner_radius: f32,
    /// Optional card/button font size (`None` uses `(label_font_size - 1.0).max(9.0)`;
    /// if `Some`, must be finite and `0.0 < size <= 64.0`).
    pub card_font_size: Option<f32>,
    /// Horizontal margin from the plot edge for `Left`/`Right` aligned cards
    /// (must be finite and `>= 0.0`).
    pub card_margin: f32,
    /// Minimum width of each inline action button in logical pixels
    /// (must be finite and `> 0.0`).
    pub button_width: f32,
    /// Label displayed on the position reverse button (must not be empty or whitespace-only).
    pub reverse_label: String,
    /// Label displayed on the position close button (must not be empty or whitespace-only).
    pub close_label: String,
    /// Label displayed on the order cancel button (must not be empty or whitespace-only).
    pub cancel_label: String,
    /// Default visibility of right value-axis tags for orders and positions.
    pub show_axis_tags: bool,
    /// Optional override color for positive unrealized PnL text in position cards.
    pub pnl_positive_color: Option<Color>,
    /// Optional override color for negative unrealized PnL text in position cards.
    pub pnl_negative_color: Option<Color>,
    /// Default stroke width for working order lines (must be finite and `> 0.0`).
    pub order_line_width: f32,
    /// Default stroke pattern for working order lines.
    pub order_line_pattern: LinePattern,
    /// Default stroke width for open position lines (must be finite and `> 0.0`).
    pub position_line_width: f32,
    /// Default stroke pattern for open position lines.
    pub position_line_pattern: LinePattern,
    /// Execution triangle marker diameter in logical pixels (must be finite and `> 0.0`).
    pub execution_size: f32,
}

impl Default for TradingStyle {
    fn default() -> Self {
        Self {
            card_style: TradingCardStyle::Solid,
            card_align: TradingCardAlign::Right,
            card_height: DEFAULT_CARD_HEIGHT,
            card_corner_radius: DEFAULT_CARD_CORNER_RADIUS,
            card_font_size: None,
            card_margin: DEFAULT_CARD_MARGIN,
            button_width: DEFAULT_BUTTON_WIDTH,
            reverse_label: "R".to_owned(),
            close_label: "x".to_owned(),
            cancel_label: "x".to_owned(),
            show_axis_tags: true,
            pnl_positive_color: None,
            pnl_negative_color: None,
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

impl TradingStyle {
    /// Sets [`Self::card_style`] and returns `self`.
    #[must_use]
    pub fn with_card_style(mut self, style: TradingCardStyle) -> Self {
        self.card_style = style;
        self
    }

    /// Sets [`Self::card_align`] and returns `self`.
    #[must_use]
    pub fn with_card_align(mut self, align: TradingCardAlign) -> Self {
        self.card_align = align;
        self
    }

    /// Sets [`Self::card_height`] and returns `self`.
    #[must_use]
    pub fn with_card_height(mut self, height: f32) -> Self {
        self.card_height = height;
        self
    }

    /// Sets [`Self::card_corner_radius`] and returns `self`.
    #[must_use]
    pub fn with_card_corner_radius(mut self, radius: f32) -> Self {
        self.card_corner_radius = radius;
        self
    }

    /// Sets [`Self::card_font_size`] and returns `self`.
    #[must_use]
    pub fn with_card_font_size(mut self, font_size: f32) -> Self {
        self.card_font_size = Some(font_size);
        self
    }

    /// Sets [`Self::card_margin`] and returns `self`.
    #[must_use]
    pub fn with_card_margin(mut self, margin: f32) -> Self {
        self.card_margin = margin;
        self
    }

    /// Sets [`Self::button_width`] and returns `self`.
    #[must_use]
    pub fn with_button_width(mut self, width: f32) -> Self {
        self.button_width = width;
        self
    }

    /// Sets [`Self::reverse_label`] and returns `self`.
    #[must_use]
    pub fn with_reverse_label(mut self, label: impl Into<String>) -> Self {
        self.reverse_label = label.into();
        self
    }

    /// Sets [`Self::close_label`] and returns `self`.
    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<String>) -> Self {
        self.close_label = label.into();
        self
    }

    /// Sets [`Self::cancel_label`] and returns `self`.
    #[must_use]
    pub fn with_cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = label.into();
        self
    }

    /// Sets [`Self::show_axis_tags`] and returns `self`.
    #[must_use]
    pub fn with_show_axis_tags(mut self, show: bool) -> Self {
        self.show_axis_tags = show;
        self
    }

    /// Sets [`Self::pnl_positive_color`] and returns `self`.
    #[must_use]
    pub fn with_pnl_positive_color(mut self, color: Color) -> Self {
        self.pnl_positive_color = Some(color);
        self
    }

    /// Sets [`Self::pnl_negative_color`] and returns `self`.
    #[must_use]
    pub fn with_pnl_negative_color(mut self, color: Color) -> Self {
        self.pnl_negative_color = Some(color);
        self
    }

    /// Sets [`Self::order_line_width`] and returns `self`.
    #[must_use]
    pub fn with_order_line_width(mut self, width: f32) -> Self {
        self.order_line_width = width;
        self
    }

    /// Sets [`Self::order_line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_order_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.order_line_pattern = pattern;
        self
    }

    /// Sets [`Self::position_line_width`] and returns `self`.
    #[must_use]
    pub fn with_position_line_width(mut self, width: f32) -> Self {
        self.position_line_width = width;
        self
    }

    /// Sets [`Self::position_line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_position_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.position_line_pattern = pattern;
        self
    }

    /// Sets [`Self::execution_size`] and returns `self`.
    #[must_use]
    pub fn with_execution_size(mut self, size: f32) -> Self {
        self.execution_size = size;
        self
    }

    /// Validates all numeric style fields, button labels, and dash patterns.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `card_height` is outside `4.0..=96.0`, any
    /// button label is empty or whitespace-only, or any dimension, font size,
    /// margin, width, execution size, or dash pattern is invalid.
    pub fn validate(&self) -> Result<(), OverlayError> {
        validate_range(
            "trading.card_height",
            self.card_height,
            MIN_CARD_HEIGHT,
            MAX_CARD_HEIGHT,
        )?;
        validate_range(
            "trading.card_corner_radius",
            self.card_corner_radius,
            0.0,
            f32::MAX,
        )?;
        if let Some(fs) = self.card_font_size {
            validate_positive("trading.card_font_size", fs)?;
            validate_range("trading.card_font_size", fs, 0.0, MAX_CARD_FONT_SIZE)?;
        }
        validate_range("trading.card_margin", self.card_margin, 0.0, f32::MAX)?;
        validate_positive("trading.button_width", self.button_width)?;
        validate_non_empty_id("trading.reverse_label", &self.reverse_label)?;
        validate_non_empty_id("trading.close_label", &self.close_label)?;
        validate_non_empty_id("trading.cancel_label", &self.cancel_label)?;
        validate_positive("trading.order_line_width", self.order_line_width)?;
        validate_line_pattern(self.order_line_pattern)?;
        validate_positive("trading.position_line_width", self.position_line_width)?;
        validate_line_pattern(self.position_line_pattern)?;
        validate_positive("trading.execution_size", self.execution_size)?;
        Ok(())
    }
}

/// Horizontal working order line with inline card and optional cancel button.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
    /// Whether the inline cancel button is rendered and hit-testable.
    pub cancellable: bool,
    /// Optional per-order line stroke width override (must be finite and `> 0.0`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub line_width: Option<f32>,
    /// Optional per-order line stroke pattern override.
    #[cfg_attr(feature = "serde", serde(default))]
    pub line_pattern: Option<LinePattern>,
    /// Optional per-order value-axis tag visibility override (`None` inherits
    /// [`TradingStyle::show_axis_tags`]).
    #[cfg_attr(feature = "serde", serde(default))]
    pub show_axis_tag: Option<bool>,
}

impl Default for OrderLine {
    fn default() -> Self {
        Self::new("", TradeSide::Buy, 0.0)
    }
}

impl OrderLine {
    /// Creates a working order line with default styling and optional fields unset.
    #[must_use]
    pub fn new(id: impl Into<String>, side: TradeSide, price: f64) -> Self {
        Self {
            id: id.into(),
            side,
            price,
            quantity_text: String::new(),
            label: String::new(),
            color: None,
            draggable: false,
            cancellable: false,
            line_width: None,
            line_pattern: None,
            show_axis_tag: None,
        }
    }

    /// Sets [`Self::quantity_text`] and returns `self`.
    #[must_use]
    pub fn with_quantity_text(mut self, quantity_text: impl Into<String>) -> Self {
        self.quantity_text = quantity_text.into();
        self
    }

    /// Sets [`Self::label`] and returns `self`.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Sets [`Self::color`] and returns `self`.
    #[must_use]
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets [`Self::draggable`] and returns `self`.
    #[must_use]
    pub fn with_draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }

    /// Sets [`Self::cancellable`] and returns `self`.
    #[must_use]
    pub fn with_cancellable(mut self, cancellable: bool) -> Self {
        self.cancellable = cancellable;
        self
    }

    /// Sets [`Self::line_width`] and returns `self`.
    #[must_use]
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.line_width = Some(width);
        self
    }

    /// Sets [`Self::line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.line_pattern = Some(pattern);
        self
    }

    /// Sets [`Self::show_axis_tag`] and returns `self`.
    #[must_use]
    pub fn with_show_axis_tag(mut self, show: bool) -> Self {
        self.show_axis_tag = Some(show);
        self
    }

    fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("order.id", &self.id)?;
        validate_finite("order.price", self.price)?;
        if let Some(width) = self.line_width {
            validate_positive("order.line_width", width)?;
        }
        if let Some(pattern) = self.line_pattern {
            validate_line_pattern(pattern)?;
        }
        Ok(())
    }
}

/// Horizontal open position entry line with PnL card and optional reverse/close buttons.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
    /// Whether the inline close button is shown.
    pub closable: bool,
    /// Whether the inline reverse button is shown.
    pub reversible: bool,
    /// Optional per-position line stroke width override (must be finite and `> 0.0`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub line_width: Option<f32>,
    /// Optional per-position line stroke pattern override.
    #[cfg_attr(feature = "serde", serde(default))]
    pub line_pattern: Option<LinePattern>,
    /// Optional per-position value-axis tag visibility override (`None` inherits
    /// [`TradingStyle::show_axis_tags`]).
    #[cfg_attr(feature = "serde", serde(default))]
    pub show_axis_tag: Option<bool>,
}

impl Default for PositionLine {
    fn default() -> Self {
        Self::new("", TradeSide::Buy, 0.0)
    }
}

impl PositionLine {
    /// Creates an open position line with default styling and optional fields unset.
    #[must_use]
    pub fn new(id: impl Into<String>, side: TradeSide, entry_price: f64) -> Self {
        Self {
            id: id.into(),
            side,
            entry_price,
            quantity_text: String::new(),
            pnl_text: String::new(),
            color: None,
            closable: false,
            reversible: false,
            line_width: None,
            line_pattern: None,
            show_axis_tag: None,
        }
    }

    /// Sets [`Self::quantity_text`] and returns `self`.
    #[must_use]
    pub fn with_quantity_text(mut self, quantity_text: impl Into<String>) -> Self {
        self.quantity_text = quantity_text.into();
        self
    }

    /// Sets [`Self::pnl_text`] and returns `self`.
    #[must_use]
    pub fn with_pnl_text(mut self, pnl_text: impl Into<String>) -> Self {
        self.pnl_text = pnl_text.into();
        self
    }

    /// Sets [`Self::color`] and returns `self`.
    #[must_use]
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets [`Self::closable`] and returns `self`.
    #[must_use]
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Sets [`Self::reversible`] and returns `self`.
    #[must_use]
    pub fn with_reversible(mut self, reversible: bool) -> Self {
        self.reversible = reversible;
        self
    }

    /// Sets [`Self::line_width`] and returns `self`.
    #[must_use]
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.line_width = Some(width);
        self
    }

    /// Sets [`Self::line_pattern`] and returns `self`.
    #[must_use]
    pub fn with_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.line_pattern = Some(pattern);
        self
    }

    /// Sets [`Self::show_axis_tag`] and returns `self`.
    #[must_use]
    pub fn with_show_axis_tag(mut self, show: bool) -> Self {
        self.show_axis_tag = Some(show);
        self
    }

    fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("position.id", &self.id)?;
        validate_finite("position.entry_price", self.entry_price)?;
        if let Some(width) = self.line_width {
            validate_positive("position.line_width", width)?;
        }
        if let Some(pattern) = self.line_pattern {
            validate_line_pattern(pattern)?;
        }
        Ok(())
    }
}

/// Historical fill/execution arrow marker anchored at `(timestamp, price)`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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

impl Default for ExecutionMark {
    fn default() -> Self {
        Self::new("", 0, TradeSide::Buy, 0.0)
    }
}

impl ExecutionMark {
    /// Creates an execution marker with empty quantity text and default side coloring.
    #[must_use]
    pub fn new(id: impl Into<String>, timestamp: i64, side: TradeSide, price: f64) -> Self {
        Self {
            id: id.into(),
            timestamp,
            side,
            price,
            quantity_text: String::new(),
            color: None,
        }
    }

    /// Sets [`Self::quantity_text`] and returns `self`.
    #[must_use]
    pub fn with_quantity_text(mut self, quantity_text: impl Into<String>) -> Self {
        self.quantity_text = quantity_text.into();
        self
    }

    /// Sets [`Self::color`] and returns `self`.
    #[must_use]
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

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

fn resolved_card_font_size(style: &TradingStyle, ctx: &PrimitivePaintContext<'_>) -> f32 {
    style
        .card_font_size
        .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0))
}

fn should_show_axis_tag(style: &TradingStyle, override_flag: Option<bool>) -> bool {
    override_flag.unwrap_or(style.show_axis_tags)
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

fn parse_signed_pnl(raw: &str) -> Option<f64> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let sign = if let Some(rest) = s.strip_prefix('+') {
        s = rest;
        1.0
    } else if let Some(rest) = s.strip_prefix('-').or_else(|| s.strip_prefix('\u{2212}')) {
        s = rest;
        -1.0
    } else {
        1.0
    };
    if let Some(rest) = s.strip_prefix(['$', '€', '£', '¥']) {
        s = rest;
    }
    if s.is_empty() {
        return None;
    }
    let mut buf = [0u8; 64];
    let mut len = 0usize;
    let mut seen_digit = false;
    let mut seen_dot = false;
    for b in s.bytes() {
        match b {
            b'0'..=b'9' => {
                if len >= buf.len() {
                    return None;
                }
                buf[len] = b;
                len += 1;
                seen_digit = true;
            }
            b'.' if !seen_dot => {
                if len >= buf.len() {
                    return None;
                }
                buf[len] = b;
                len += 1;
                seen_dot = true;
            }
            b',' if seen_digit && !seen_dot => {}
            _ => return None,
        }
    }
    if !seen_digit {
        return None;
    }
    let parsed = std::str::from_utf8(&buf[..len]).ok()?.parse::<f64>().ok()?;
    let signed = sign * parsed;
    signed.is_finite().then_some(signed)
}

fn pnl_override_color(pnl_text: &str, style: &TradingStyle) -> Option<Color> {
    let value = parse_signed_pnl(pnl_text)?;
    if value > 0.0 {
        style.pnl_positive_color
    } else if value < 0.0 {
        style.pnl_negative_color
    } else {
        None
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

struct OrderCardLayout {
    card: Bounds<Pixels>,
    body: Bounds<Pixels>,
    cancel_btn: Option<Bounds<Pixels>>,
    font_size: f32,
}

fn layout_order_card(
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

struct PositionCardLayout {
    card: Bounds<Pixels>,
    body: Bounds<Pixels>,
    reverse_btn: Option<Bounds<Pixels>>,
    close_btn: Option<Bounds<Pixels>>,
    font_size: f32,
}

fn layout_position_card(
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
        let x0 = f32::from(plot.origin.x) as f64;
        let x1 = x0 + f32::from(plot.size.width) as f64;
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let card_h = f64::from(self.style.card_height);
        let radius = px(self.style.card_corner_radius);
        let panel_bg = ctx.palette().panel_background;

        // 1. Execution marks (below cards).
        if self.show_executions {
            let exec_range = visible_execution_range(&self.executions, ctx);
            let half = f64::from(self.style.execution_size) * 0.5;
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
                if y < y0 - card_h || y > y1 + card_h {
                    continue;
                }
                let accent = side_color(pos.side, pos.color, ctx);
                let fg = match self.style.card_style {
                    TradingCardStyle::Outlined => accent,
                    _ => contrasting_text_color_over(accent, panel_bg),
                };
                let pnl_fg = pnl_text_color(&pos.pnl_text, &self.style, fg, ctx);
                let line_width = pos.line_width.unwrap_or(self.style.position_line_width);
                let line_pattern = pos.line_pattern.unwrap_or(self.style.position_line_pattern);
                paint_horizontal_line(window, x0, x1, y, line_width, line_pattern, accent, ctx);

                let layout = layout_position_card(pos, &self.style, y, ctx);
                paint_card_frame(
                    window,
                    layout.card,
                    self.style.card_style,
                    accent,
                    panel_bg,
                    self.style.card_corner_radius,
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
                    match self.style.card_style {
                        TradingCardStyle::Outlined => {
                            paint_button_divider(
                                window,
                                layout.card,
                                btn,
                                self.style.card_corner_radius,
                                accent,
                                ctx.hairline(),
                            );
                        }
                        _ => {
                            let mut btn_bg = accent;
                            btn_bg.l = (btn_bg.l * 0.82).clamp(0.0, 1.0);
                            window.paint_quad(fill(btn, btn_bg).corner_radii(right_edge_corners(
                                layout.close_btn.is_none(),
                                radius,
                            )));
                        }
                    }
                    paint_centered_label(
                        ctx,
                        window,
                        cx,
                        btn,
                        &self.style.reverse_label,
                        layout.font_size,
                        fg,
                        true,
                    );
                }
                if let Some(btn) = layout.close_btn {
                    match self.style.card_style {
                        TradingCardStyle::Outlined => {
                            paint_button_divider(
                                window,
                                layout.card,
                                btn,
                                self.style.card_corner_radius,
                                accent,
                                ctx.hairline(),
                            );
                        }
                        _ => {
                            let mut btn_bg = accent;
                            btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                            window.paint_quad(
                                fill(btn, btn_bg).corner_radii(right_edge_corners(true, radius)),
                            );
                        }
                    }
                    paint_centered_label(
                        ctx,
                        window,
                        cx,
                        btn,
                        &self.style.close_label,
                        layout.font_size,
                        fg,
                        true,
                    );
                }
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
                let accent = side_color(order.side, order.color, ctx);
                let fg = match self.style.card_style {
                    TradingCardStyle::Outlined => accent,
                    _ => contrasting_text_color_over(accent, panel_bg),
                };
                let line_width = order.line_width.unwrap_or(self.style.order_line_width);
                let line_pattern = order.line_pattern.unwrap_or(self.style.order_line_pattern);
                paint_horizontal_line(window, x0, x1, y, line_width, line_pattern, accent, ctx);

                let layout = layout_order_card(order, &self.style, y, ctx);
                paint_card_frame(
                    window,
                    layout.card,
                    self.style.card_style,
                    accent,
                    panel_bg,
                    self.style.card_corner_radius,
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
                    match self.style.card_style {
                        TradingCardStyle::Outlined => {
                            paint_button_divider(
                                window,
                                layout.card,
                                btn,
                                self.style.card_corner_radius,
                                accent,
                                ctx.hairline(),
                            );
                        }
                        _ => {
                            let mut btn_bg = accent;
                            btn_bg.l = (btn_bg.l * 0.72).clamp(0.0, 1.0);
                            window.paint_quad(
                                fill(btn, btn_bg).corner_radii(right_edge_corners(true, radius)),
                            );
                        }
                    }
                    paint_centered_label(
                        ctx,
                        window,
                        cx,
                        btn,
                        &self.style.cancel_label,
                        layout.font_size,
                        fg,
                        true,
                    );
                }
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
    use super::*;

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
}
