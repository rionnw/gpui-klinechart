//! Trading overlay domain types, styles, validation, and hit decoding.

use gpui_klinechart::{Color, LinePattern, PrimitiveHit};

use crate::error::{
    OverlayError, validate_finite, validate_line_pattern, validate_non_empty_id, validate_positive,
    validate_range,
};

pub(super) const ORDER_HIT_PREFIX: &str = "trading:order:";
pub(super) const POSITION_HIT_PREFIX: &str = "trading:pos:";
pub(super) const EXECUTION_HIT_PREFIX: &str = "trading:exec:";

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

/// Visual style configuration for [`super::TradingPrimitive`].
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

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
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

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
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

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
        validate_non_empty_id("execution.id", &self.id)?;
        validate_finite("execution.price", self.price)?;
        Ok(())
    }
}

/// Typed hit target decoded from a [`PrimitiveHit`] produced by [`super::TradingPrimitive`].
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
    /// Parses a [`PrimitiveHit`] produced by [`super::TradingPrimitive`].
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

pub(super) fn pnl_override_color(pnl_text: &str, style: &TradingStyle) -> Option<Color> {
    let value = parse_signed_pnl(pnl_text)?;
    if value > 0.0 {
        style.pnl_positive_color
    } else if value < 0.0 {
        style.pnl_negative_color
    } else {
        None
    }
}
