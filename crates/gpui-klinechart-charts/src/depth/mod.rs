//! Order-book market depth chart.
//!
//! Provides two rendering tiers:
//! - Tier A ([`paint_depth_chart`]): stateless read-only canvas painter for
//!   custom hosts or snapshot panels.
//! - Tier B ([`DepthChart`]): interactive GPUI entity with mirrored bid/ask
//!   crosshair inspection, hover/click callbacks, and cached [`DepthCurve`]
//!   computation.

mod paint;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    App, Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
};
use gpui_klinechart::{ChartRenderCache, Color, TrendPalette, ValueFormatter};

use self::paint::{DepthLayout, paint_depth_with_layout};
use crate::ChartsError;
use crate::render_util::{bounds_cache_key, opt_arc_eq};

const DEFAULT_LINE_WIDTH: f32 = 1.8;
const DEFAULT_FILL_TOP_ALPHA: u8 = 88;
const DEFAULT_FILL_BOTTOM_ALPHA: u8 = 14;
const DEFAULT_LABEL_FONT_SIZE: f32 = 11.0;

/// Single price level in an L2 order-book snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DepthLevel {
    /// Price of the resting order-book level (must be finite and `> 0.0` to be included).
    pub price: f64,
    /// Aggregated base quantity resting at `price` (must be finite and `> 0.0` to be included).
    pub quantity: f64,
}

impl DepthLevel {
    /// Creates a new [`DepthLevel`].
    #[must_use]
    pub const fn new(price: f64, quantity: f64) -> Self {
        Self { price, quantity }
    }
}

/// Cumulative metric plotted along the vertical depth axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DepthValueMode {
    /// Accumulates base asset quantity (`sum(quantity)`).
    #[default]
    Quantity,
    /// Accumulates quote notional value (`sum(price * quantity)`).
    Notional,
}

/// Side of the order book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DepthSide {
    /// Buy orders resting below (or at) best bid.
    Bid,
    /// Sell orders resting above (or at) best ask.
    Ask,
}

/// Aggregated cumulative point along either side of a [`DepthCurve`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DepthCumulativePoint {
    /// Resting price level.
    pub price: f64,
    /// Summed base quantity resting at this exact price level.
    pub level_quantity: f64,
    /// Cumulative base quantity from the top of book outward through `price`.
    pub cumulative_quantity: f64,
    /// Cumulative quote notional (`sum(price * quantity)`) outward through `price`.
    pub cumulative_notional: f64,
    /// Active vertical value matching [`DepthCurve::mode`].
    pub cumulative_value: f64,
}

/// Precomputed bid/ask cumulative step curves and top-of-book summary metrics.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DepthCurve {
    /// Vertical accumulation mode used to populate `cumulative_value` and `max_cumulative`.
    pub mode: DepthValueMode,
    /// Bid levels sorted in **ascending** price order (highest cumulative depth on the left).
    pub bids: Vec<DepthCumulativePoint>,
    /// Ask levels sorted in **ascending** price order (highest cumulative depth on the right).
    pub asks: Vec<DepthCumulativePoint>,
    /// Highest valid bid price, if any bid levels remain after filtering.
    pub best_bid: Option<f64>,
    /// Lowest valid ask price, if any ask levels remain after filtering.
    pub best_ask: Option<f64>,
    /// Mid-price (`best_bid + (best_ask - best_bid) * 0.5`) when both sides are present.
    pub mid_price: Option<f64>,
    /// Inside spread (`best_ask - best_bid`), negative for crossed books.
    pub spread: Option<f64>,
    /// Inside spread expressed in basis points (`spread / mid_price * 10_000.0`).
    pub spread_bps: Option<f64>,
    /// Maximum finite cumulative value across both sides (`0.0` when empty).
    pub max_cumulative: f64,
}

/// Aggregates raw L2 bid/ask slices into an ordered [`DepthCurve`].
///
/// Invalid levels (non-finite or `<= 0.0` price/quantity) are filtered out,
/// duplicate prices are summed, bids are accumulated descending from `best_bid`
/// outward and returned in ascending price order for left-to-right painting,
/// and asks are accumulated ascending from `best_ask` outward.
#[must_use]
pub fn compute_depth_curve(
    bids: &[DepthLevel],
    asks: &[DepthLevel],
    mode: DepthValueMode,
) -> DepthCurve {
    let bid_agg = aggregate_levels(bids);
    let ask_agg = aggregate_levels(asks);

    let mut bid_points = Vec::with_capacity(bid_agg.len());
    let mut cum_qty = 0.0_f64;
    let mut cum_notional = 0.0_f64;
    for &(price, qty) in bid_agg.iter().rev() {
        let next_qty = cum_qty + qty;
        let level_notional = price * qty;
        let next_notional = cum_notional + level_notional;
        match mode {
            DepthValueMode::Quantity => {
                if !next_qty.is_finite() {
                    break;
                }
                cum_qty = next_qty;
                cum_notional = if level_notional.is_finite() && next_notional.is_finite() {
                    next_notional
                } else {
                    f64::NAN
                };
            }
            DepthValueMode::Notional => {
                if !next_qty.is_finite()
                    || !level_notional.is_finite()
                    || !next_notional.is_finite()
                {
                    break;
                }
                cum_qty = next_qty;
                cum_notional = next_notional;
            }
        }
        let cumulative_value = match mode {
            DepthValueMode::Quantity => cum_qty,
            DepthValueMode::Notional => cum_notional,
        };
        bid_points.push(DepthCumulativePoint {
            price,
            level_quantity: qty,
            cumulative_quantity: cum_qty,
            cumulative_notional: cum_notional,
            cumulative_value,
        });
    }
    bid_points.reverse();

    let mut ask_points = Vec::with_capacity(ask_agg.len());
    let mut cum_qty = 0.0_f64;
    let mut cum_notional = 0.0_f64;
    for &(price, qty) in &ask_agg {
        let next_qty = cum_qty + qty;
        let level_notional = price * qty;
        let next_notional = cum_notional + level_notional;
        match mode {
            DepthValueMode::Quantity => {
                if !next_qty.is_finite() {
                    break;
                }
                cum_qty = next_qty;
                cum_notional = if level_notional.is_finite() && next_notional.is_finite() {
                    next_notional
                } else {
                    f64::NAN
                };
            }
            DepthValueMode::Notional => {
                if !next_qty.is_finite()
                    || !level_notional.is_finite()
                    || !next_notional.is_finite()
                {
                    break;
                }
                cum_qty = next_qty;
                cum_notional = next_notional;
            }
        }
        let cumulative_value = match mode {
            DepthValueMode::Quantity => cum_qty,
            DepthValueMode::Notional => cum_notional,
        };
        ask_points.push(DepthCumulativePoint {
            price,
            level_quantity: qty,
            cumulative_quantity: cum_qty,
            cumulative_notional: cum_notional,
            cumulative_value,
        });
    }

    let best_bid = bid_points.last().map(|p| p.price);
    let best_ask = ask_points.first().map(|p| p.price);
    let (mid_price, spread, spread_bps) = match (best_bid, best_ask) {
        (Some(bb), Some(ba)) => {
            let spread = ba - bb;
            let mid = bb + spread * 0.5;
            let mid_opt = mid.is_finite().then_some(mid);
            let spread_opt = spread.is_finite().then_some(spread);
            let bps_opt = match (spread_opt, mid_opt) {
                (Some(sp), Some(m)) if m > 0.0 => {
                    let bps = sp / m * 10_000.0;
                    bps.is_finite().then_some(bps)
                }
                _ => None,
            };
            (mid_opt, spread_opt, bps_opt)
        }
        _ => (None, None, None),
    };

    let mut max_cumulative = 0.0_f64;
    for p in bid_points.iter().chain(ask_points.iter()) {
        if p.cumulative_value.is_finite() && p.cumulative_value > max_cumulative {
            max_cumulative = p.cumulative_value;
        }
    }

    DepthCurve {
        mode,
        bids: bid_points,
        asks: ask_points,
        best_bid,
        best_ask,
        mid_price,
        spread,
        spread_bps,
        max_cumulative,
    }
}

fn aggregate_levels(levels: &[DepthLevel]) -> Vec<(f64, f64)> {
    let mut valid: Vec<(f64, f64)> = levels
        .iter()
        .filter(|l| {
            l.price.is_finite() && l.price > 0.0 && l.quantity.is_finite() && l.quantity > 0.0
        })
        .map(|l| (l.price, l.quantity))
        .collect();
    if valid.is_empty() {
        return valid;
    }
    valid.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(valid.len());
    let mut overflow_price: Option<f64> = None;
    for (price, qty) in valid {
        if overflow_price == Some(price) {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && last.0 == price
        {
            let summed = last.1 + qty;
            if summed.is_finite() && summed > 0.0 {
                last.1 = summed;
            } else {
                merged.pop();
                overflow_price = Some(price);
            }
        } else {
            merged.push((price, qty));
        }
    }
    merged
}

/// Visual styling and behavior options for [`paint_depth_chart`] and [`DepthChart`].
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct DepthStyle {
    /// Bid (`up`) / ask (`down`) semantic color palette.
    pub palette: TrendPalette,
    /// Cumulative metric plotted on the vertical axis.
    pub value_mode: DepthValueMode,
    /// Chart canvas background color.
    pub background: Color,
    /// Grid and axis divider color.
    pub grid_color: Color,
    /// Axis tick label text color.
    pub axis_text_color: Color,
    /// Dashed vertical mid-price line color.
    pub mid_line_color: Color,
    /// Spread pill badge background fill.
    pub spread_bg: Color,
    /// Spread pill badge and primary tooltip text color.
    pub spread_text_color: Color,
    /// Crosshair guide line color.
    pub crosshair_color: Color,
    /// Hover tooltip background fill.
    pub tooltip_bg: Color,
    /// Hover tooltip border color.
    pub tooltip_border: Color,
    /// Step-curve stroke thickness in logical pixels (must be finite and `> 0.0`).
    pub line_width: f32,
    /// Top alpha (`0..=255`) for the vertical area gradient under each step curve.
    pub fill_top_alpha: u8,
    /// Bottom alpha (`0..=255`) for the vertical area gradient near the baseline.
    pub fill_bottom_alpha: u8,
    /// Whether to draw the dashed vertical mid-price line.
    pub show_mid_line: bool,
    /// Whether to draw the top spread pill badge.
    pub show_spread: bool,
    /// Whether hovering one side also highlights the equidistant price on the opposite side.
    pub mirror_hover: bool,
    /// Whether to draw subtle horizontal and vertical grid lines.
    pub show_grid: bool,
    /// Whether to display the hover tooltip card.
    pub show_tooltip: bool,
    /// Font family used for axis labels, spread pill, and tooltip text.
    pub font_family: String,
    /// Axis and tooltip font size in logical pixels (must be finite and `> 0.0`).
    pub label_font_size: f32,
    /// Optional custom formatter for price ticks, spread delta, and hover prices.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub price_formatter: Option<ValueFormatter>,
    /// Optional custom formatter for cumulative volume/notional ticks and hover readouts.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub volume_formatter: Option<ValueFormatter>,
}

impl std::fmt::Debug for DepthStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DepthStyle")
            .field("palette", &self.palette)
            .field("value_mode", &self.value_mode)
            .field("background", &self.background)
            .field("grid_color", &self.grid_color)
            .field("axis_text_color", &self.axis_text_color)
            .field("mid_line_color", &self.mid_line_color)
            .field("spread_bg", &self.spread_bg)
            .field("spread_text_color", &self.spread_text_color)
            .field("crosshair_color", &self.crosshair_color)
            .field("tooltip_bg", &self.tooltip_bg)
            .field("tooltip_border", &self.tooltip_border)
            .field("line_width", &self.line_width)
            .field("fill_top_alpha", &self.fill_top_alpha)
            .field("fill_bottom_alpha", &self.fill_bottom_alpha)
            .field("show_mid_line", &self.show_mid_line)
            .field("show_spread", &self.show_spread)
            .field("mirror_hover", &self.mirror_hover)
            .field("show_grid", &self.show_grid)
            .field("show_tooltip", &self.show_tooltip)
            .field("font_family", &self.font_family)
            .field("label_font_size", &self.label_font_size)
            .field(
                "price_formatter",
                &self.price_formatter.as_ref().map(|_| "<fn>"),
            )
            .field(
                "volume_formatter",
                &self.volume_formatter.as_ref().map(|_| "<fn>"),
            )
            .finish()
    }
}

impl PartialEq for DepthStyle {
    fn eq(&self, other: &Self) -> bool {
        self.palette == other.palette
            && self.value_mode == other.value_mode
            && self.background == other.background
            && self.grid_color == other.grid_color
            && self.axis_text_color == other.axis_text_color
            && self.mid_line_color == other.mid_line_color
            && self.spread_bg == other.spread_bg
            && self.spread_text_color == other.spread_text_color
            && self.crosshair_color == other.crosshair_color
            && self.tooltip_bg == other.tooltip_bg
            && self.tooltip_border == other.tooltip_border
            && self.line_width == other.line_width
            && self.fill_top_alpha == other.fill_top_alpha
            && self.fill_bottom_alpha == other.fill_bottom_alpha
            && self.show_mid_line == other.show_mid_line
            && self.show_spread == other.show_spread
            && self.mirror_hover == other.mirror_hover
            && self.show_grid == other.show_grid
            && self.show_tooltip == other.show_tooltip
            && self.font_family == other.font_family
            && self.label_font_size == other.label_font_size
            && opt_arc_eq(&self.price_formatter, &other.price_formatter)
            && opt_arc_eq(&self.volume_formatter, &other.volume_formatter)
    }
}

impl Default for DepthStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl DepthStyle {
    /// Built-in dark theme matching `gpui-klinechart`'s dark palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            palette: TrendPalette::green_up_dark(),
            value_mode: DepthValueMode::Quantity,
            background: Color::from_rgb_hex(0x0d1117),
            grid_color: Color::from_rgb_hex(0x1c2636),
            axis_text_color: Color::from_rgb_hex(0x8b98ab),
            mid_line_color: Color::from_rgb_hex(0x6e7f96),
            spread_bg: Color::rgba(0x1f, 0x29, 0x37, 232),
            spread_text_color: Color::from_rgb_hex(0xe6edf3),
            crosshair_color: Color::from_rgb_hex(0x8b98ab),
            tooltip_bg: Color::rgba(0x13, 0x19, 0x22, 242),
            tooltip_border: Color::from_rgb_hex(0x2a3648),
            line_width: DEFAULT_LINE_WIDTH,
            fill_top_alpha: DEFAULT_FILL_TOP_ALPHA,
            fill_bottom_alpha: DEFAULT_FILL_BOTTOM_ALPHA,
            show_mid_line: true,
            show_spread: true,
            mirror_hover: true,
            show_grid: true,
            show_tooltip: true,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            price_formatter: None,
            volume_formatter: None,
        }
    }

    /// Built-in light theme matching `gpui-klinechart`'s light palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            palette: TrendPalette::green_up_light(),
            value_mode: DepthValueMode::Quantity,
            background: Color::from_rgb_hex(0xffffff),
            grid_color: Color::from_rgb_hex(0xeaeef2),
            axis_text_color: Color::from_rgb_hex(0x656d76),
            mid_line_color: Color::from_rgb_hex(0x8c959f),
            spread_bg: Color::rgba(0xf0, 0xf3, 0xf6, 240),
            spread_text_color: Color::from_rgb_hex(0x1f2328),
            crosshair_color: Color::from_rgb_hex(0x57606a),
            tooltip_bg: Color::rgba(0xff, 0xff, 0xff, 246),
            tooltip_border: Color::from_rgb_hex(0xd0d7de),
            line_width: DEFAULT_LINE_WIDTH,
            fill_top_alpha: 78,
            fill_bottom_alpha: 12,
            show_mid_line: true,
            show_spread: true,
            mirror_hover: true,
            show_grid: true,
            show_tooltip: true,
            font_family: ".SystemUIFont".to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            price_formatter: None,
            volume_formatter: None,
        }
    }

    /// Sets [`Self::palette`].
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.palette = palette;
        self
    }

    /// Sets [`Self::value_mode`].
    #[must_use]
    pub fn with_value_mode(mut self, mode: DepthValueMode) -> Self {
        self.value_mode = mode;
        self
    }

    /// Sets [`Self::line_width`].
    #[must_use]
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.line_width = width;
        self
    }

    /// Sets [`Self::fill_top_alpha`] and [`Self::fill_bottom_alpha`].
    #[must_use]
    pub fn with_fill_alpha(mut self, top: u8, bottom: u8) -> Self {
        self.fill_top_alpha = top;
        self.fill_bottom_alpha = bottom;
        self
    }

    /// Sets [`Self::show_mid_line`].
    #[must_use]
    pub fn with_show_mid_line(mut self, show: bool) -> Self {
        self.show_mid_line = show;
        self
    }

    /// Sets [`Self::show_spread`].
    #[must_use]
    pub fn with_show_spread(mut self, show: bool) -> Self {
        self.show_spread = show;
        self
    }

    /// Sets [`Self::mirror_hover`].
    #[must_use]
    pub fn with_mirror_hover(mut self, mirror: bool) -> Self {
        self.mirror_hover = mirror;
        self
    }

    /// Sets [`Self::show_grid`].
    #[must_use]
    pub fn with_show_grid(mut self, show: bool) -> Self {
        self.show_grid = show;
        self
    }

    /// Sets [`Self::show_tooltip`].
    #[must_use]
    pub fn with_show_tooltip(mut self, show: bool) -> Self {
        self.show_tooltip = show;
        self
    }

    /// Sets [`Self::price_formatter`].
    #[must_use]
    pub fn with_price_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.price_formatter = formatter;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Sets [`Self::volume_formatter`].
    #[must_use]
    pub fn with_volume_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.volume_formatter = formatter;
        self
    }

    /// Validates numeric style dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidPositiveValue`] when `line_width` or
    /// `label_font_size` is non-finite or non-positive.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.line_width.is_finite() || self.line_width <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "line_width",
                value: self.line_width,
            });
        }
        if !self.label_font_size.is_finite() || self.label_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "label_font_size",
                value: self.label_font_size,
            });
        }
        Ok(())
    }
}

/// Resolved hover state for a point on the bid or ask cumulative curve.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DepthHoverInfo {
    /// Side of the book under the cursor.
    pub side: DepthSide,
    /// Price represented by the active hover marker.
    pub price: f64,
    /// Signed percentage offset from `mid_price` (e.g. `-0.42` for `-0.42%`).
    pub delta_pct: Option<f64>,
    /// Cumulative base quantity from the best price on `side` through `price`.
    pub cumulative_quantity: f64,
    /// Cumulative quote notional from the best price on `side` through `price`.
    pub cumulative_notional: f64,
    /// Opposite-side mirror price equidistant from `mid_price`, when enabled and available.
    pub mirror_price: Option<f64>,
    /// Cumulative depth (in active `value_mode`) at `mirror_price`, when available.
    pub mirror_cumulative: Option<f64>,
    /// Cursor position relative to the chart container's top-left corner in logical pixels.
    pub cursor_local: (f32, f32),
}

/// Stateless read-only painter rendering a precomputed [`DepthCurve`] inside `bounds`.
///
/// Invalid styles, empty curves, one-sided books, crossed books, and tiny bounds
/// return cleanly without panicking. All drawing is masked to `bounds`.
pub fn paint_depth_chart(
    curve: &DepthCurve,
    style: &DepthStyle,
    hover: Option<&DepthHoverInfo>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = if style.validate().is_ok() {
        DepthLayout::compute(curve, style, bounds, None, window)
    } else {
        None
    };
    paint_depth_with_layout(
        curve,
        style,
        hover,
        layout.as_ref(),
        bounds,
        None,
        window,
        cx,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DepthLayoutCacheKey {
    curve_revision: u64,
    style_revision: u64,
    bounds_key: [u32; 4],
}

struct DepthLayoutCache {
    key: DepthLayoutCacheKey,
    layout: Option<DepthLayout>,
}

type DepthHoverCallback = Box<dyn Fn(Option<&DepthHoverInfo>)>;
type DepthClickCallback = Box<dyn Fn(&DepthHoverInfo)>;

/// Interactive order-book market depth chart entity.
///
/// Recomputes its cached [`DepthCurve`] only when the order book changes or
/// [`DepthStyle::value_mode`] toggles, and caches resolved plot layout
/// (including Y-axis tick measurement) across hover sweeps and repaints.
pub struct DepthChart {
    raw_bids: Vec<DepthLevel>,
    raw_asks: Vec<DepthLevel>,
    curve: Arc<DepthCurve>,
    style: Arc<DepthStyle>,
    curve_revision: u64,
    style_revision: u64,
    hovered: Option<DepthHoverInfo>,
    last_abs_pos: Option<(f32, f32)>,
    last_layout: Rc<Cell<Option<DepthLayout>>>,
    cache: Rc<RefCell<Option<DepthLayoutCache>>>,
    text_cache: Rc<ChartRenderCache>,
    #[cfg(test)]
    layout_rebuild_count: Rc<Cell<usize>>,
    on_hover: Option<DepthHoverCallback>,
    on_click: Option<DepthClickCallback>,
}

/// Native GPUI events emitted by [`DepthChart`] via [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DepthChartEvent {
    /// The hovered depth readout changed (`None` when leaving the plot).
    HoverChanged(Option<DepthHoverInfo>),
    /// A depth price point inside the plot was clicked.
    Clicked(DepthHoverInfo),
}

impl EventEmitter<DepthChartEvent> for DepthChart {}

impl DepthChart {
    /// Creates a new [`DepthChart`] entity after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`DepthStyle::validate`] fails.
    pub fn try_new(
        bids: Vec<DepthLevel>,
        asks: Vec<DepthLevel>,
        style: DepthStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(bids, asks, style, cx))
    }

    /// Creates a new [`DepthChart`] entity from L2 bid/ask snapshots and `style`.
    ///
    /// Accepts any `style` without calling [`DepthStyle::validate`]; if
    /// invalid, painting is a silent no-op without painting a background until
    /// a valid style is applied via [`Self::try_set_style`].
    #[must_use]
    pub fn new(
        bids: Vec<DepthLevel>,
        asks: Vec<DepthLevel>,
        style: DepthStyle,
        _cx: &mut Context<Self>,
    ) -> Self {
        let curve = Arc::new(compute_depth_curve(&bids, &asks, style.value_mode));
        Self {
            raw_bids: bids,
            raw_asks: asks,
            curve,
            style: Arc::new(style),
            curve_revision: 1,
            style_revision: 1,
            hovered: None,
            last_abs_pos: None,
            last_layout: Rc::new(Cell::new(None)),
            cache: Rc::new(RefCell::new(None)),
            text_cache: Rc::new(ChartRenderCache::new()),
            #[cfg(test)]
            layout_rebuild_count: Rc::new(Cell::new(0)),
            on_hover: None,
            on_click: None,
        }
    }

    /// Replaces the resting order book snapshot and recomputes the cached [`DepthCurve`].
    pub fn set_order_book(
        &mut self,
        bids: Vec<DepthLevel>,
        asks: Vec<DepthLevel>,
        cx: &mut Context<Self>,
    ) {
        self.raw_bids = bids;
        self.raw_asks = asks;
        self.curve = Arc::new(compute_depth_curve(
            &self.raw_bids,
            &self.raw_asks,
            self.style.value_mode,
        ));
        self.curve_revision = self.curve_revision.wrapping_add(1);
        self.last_abs_pos = None;
        self.last_layout.set(None);
        self.cache.borrow_mut().take();
        if self.hovered.take().is_some() {
            self.fire_hover(cx);
        }
        cx.notify();
    }

    /// Validates and applies a new [`DepthStyle`] atomically.
    ///
    /// Recomputes [`DepthCurve`] only if [`DepthStyle::value_mode`] changed.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `style.validate()` fails.
    pub fn try_set_style(
        &mut self,
        style: DepthStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let mode_changed = style.value_mode != self.style.value_mode;
        let layout_changed = style.show_spread != self.style.show_spread
            || style.label_font_size != self.style.label_font_size
            || style.font_family != self.style.font_family
            || !opt_arc_eq(&style.volume_formatter, &self.style.volume_formatter);
        self.style = Arc::new(style);
        self.style_revision = self.style_revision.wrapping_add(1);
        if mode_changed {
            self.curve = Arc::new(compute_depth_curve(
                &self.raw_bids,
                &self.raw_asks,
                self.style.value_mode,
            ));
            self.curve_revision = self.curve_revision.wrapping_add(1);
        }
        if layout_changed {
            self.last_abs_pos = None;
            self.last_layout.set(None);
            self.cache.borrow_mut().take();
            if self.hovered.take().is_some() {
                self.fire_hover(cx);
            }
        } else {
            self.refresh_hover_if_active(cx);
        }
        cx.notify();
        Ok(())
    }

    /// Returns a reference to the active [`DepthStyle`].
    #[must_use]
    pub fn style(&self) -> &DepthStyle {
        &self.style
    }

    /// Returns the cached precomputed [`DepthCurve`].
    #[must_use]
    pub fn curve(&self) -> &DepthCurve {
        &self.curve
    }

    /// Returns the currently hovered depth readout, if any.
    #[must_use]
    pub fn hovered(&self) -> Option<&DepthHoverInfo> {
        self.hovered.as_ref()
    }

    /// Registers a callback invoked whenever the hover readout changes.
    pub fn on_hover(&mut self, callback: impl Fn(Option<&DepthHoverInfo>) + 'static) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback invoked when the user clicks inside the plot region.
    pub fn on_click(&mut self, callback: impl Fn(&DepthHoverInfo) + 'static) -> &mut Self {
        self.on_click = Some(Box::new(callback));
        self
    }

    fn refresh_hover_if_active(&mut self, cx: &mut Context<Self>) {
        let prev = self.hovered;
        let next = match (self.last_abs_pos, self.last_layout.get()) {
            (Some((ax, ay)), Some(layout)) if layout.contains_plot(ax, ay) => {
                layout.resolve_hover(&self.curve, self.style.mirror_hover, ax, ay)
            }
            _ => None,
        };
        if prev != next {
            self.hovered = next;
            self.fire_hover(cx);
        }
    }

    fn fire_hover(&self, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_hover {
            cb(self.hovered.as_ref());
        }
        cx.emit(DepthChartEvent::HoverChanged(self.hovered));
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if !layout.contains_plot(abs_x, abs_y) {
            self.last_abs_pos = None;
            if self.hovered.take().is_some() {
                self.fire_hover(cx);
                cx.notify();
            }
            return;
        }

        self.last_abs_pos = Some((abs_x, abs_y));
        let next = layout.resolve_hover(&self.curve, self.style.mirror_hover, abs_x, abs_y);
        if self.hovered != next {
            self.hovered = next;
            self.fire_hover(cx);
            cx.notify();
        }
    }

    fn handle_hover_boundary(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered {
            self.last_abs_pos = None;
            if self.hovered.take().is_some() {
                self.fire_hover(cx);
                cx.notify();
            }
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if !layout.contains_plot(abs_x, abs_y) {
            return;
        }
        if let Some(info) = layout.resolve_hover(&self.curve, self.style.mirror_hover, abs_x, abs_y)
        {
            if let Some(cb) = &self.on_click {
                cb(&info);
            }
            cx.emit(DepthChartEvent::Clicked(info));
            cx.notify();
        }
    }
}

impl Render for DepthChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let curve_prepaint = Arc::clone(&self.curve);
        let curve_paint = Arc::clone(&self.curve);
        let style_prepaint = Arc::clone(&self.style);
        let style_paint = Arc::clone(&self.style);
        let curve_revision = self.curve_revision;
        let style_revision = self.style_revision;
        let hover = self.hovered;
        let layout_prepaint = Rc::clone(&self.last_layout);
        let cache_prepaint = Rc::clone(&self.cache);
        let text_cache_prepaint = Rc::clone(&self.text_cache);
        let text_cache_paint = Rc::clone(&self.text_cache);
        #[cfg(test)]
        let rebuild_counter = Rc::clone(&self.layout_rebuild_count);
        let weak_for_sync = cx.entity().downgrade();

        div()
            .id(("depth-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_boundary))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let prev = layout_prepaint.get();
                        let key = DepthLayoutCacheKey {
                            curve_revision,
                            style_revision,
                            bounds_key: bounds_cache_key(bounds),
                        };
                        let cached_layout = {
                            let borrow = cache_prepaint.borrow();
                            borrow
                                .as_ref()
                                .filter(|entry| entry.key == key)
                                .map(|entry| entry.layout)
                        };
                        let layout = match cached_layout {
                            Some(hit) => hit,
                            None => {
                                let computed = if style_prepaint.validate().is_ok() {
                                    #[cfg(test)]
                                    rebuild_counter.set(rebuild_counter.get() + 1);
                                    DepthLayout::compute(
                                        &curve_prepaint,
                                        &style_prepaint,
                                        bounds,
                                        Some(text_cache_prepaint.as_ref()),
                                        window,
                                    )
                                } else {
                                    None
                                };
                                *cache_prepaint.borrow_mut() = Some(DepthLayoutCache {
                                    key,
                                    layout: computed,
                                });
                                computed
                            }
                        };
                        layout_prepaint.set(layout);
                        let geom_changed = match (prev, layout) {
                            (Some(a), Some(b)) => {
                                a.container != b.container
                                    || (a.plot_left - b.plot_left).abs() > 0.5
                                    || (a.plot_top - b.plot_top).abs() > 0.5
                                    || (a.plot_right - b.plot_right).abs() > 0.5
                                    || (a.plot_bottom - b.plot_bottom).abs() > 0.5
                            }
                            (Some(_), None) => true,
                            _ => false,
                        };
                        if geom_changed {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    chart.last_abs_pos = None;
                                    if chart.hovered.take().is_some() {
                                        chart.fire_hover(cx);
                                        cx.notify();
                                    }
                                });
                            });
                        }
                        layout
                    },
                    move |bounds, layout, window, cx| {
                        paint_depth_with_layout(
                            &curve_paint,
                            &style_paint,
                            hover.as_ref(),
                            layout.as_ref(),
                            bounds,
                            Some(text_cache_paint.as_ref()),
                            window,
                            cx,
                        );
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Entity, InputEvent as _, TestAppContext, point, px, size};
    use std::cell::RefCell;

    fn sample_book() -> (Vec<DepthLevel>, Vec<DepthLevel>) {
        let bids = vec![
            DepthLevel::new(98.0, 10.0),
            DepthLevel::new(99.0, 5.0),
            DepthLevel::new(100.0, 3.0),
        ];
        let asks = vec![
            DepthLevel::new(101.0, 4.0),
            DepthLevel::new(102.0, 6.0),
            DepthLevel::new(103.0, 10.0),
        ];
        (bids, asks)
    }

    #[test]
    fn compute_aggregates_duplicates_sorts_ascending_and_accumulates_outward() {
        let bids = vec![
            DepthLevel::new(99.0, 2.0),
            DepthLevel::new(100.0, 3.0),
            DepthLevel::new(99.0, 3.0),
            DepthLevel::new(98.0, 10.0),
        ];
        let asks = vec![
            DepthLevel::new(103.0, 5.0),
            DepthLevel::new(101.0, 4.0),
            DepthLevel::new(103.0, 5.0),
            DepthLevel::new(102.0, 6.0),
        ];

        let qty_curve = compute_depth_curve(&bids, &asks, DepthValueMode::Quantity);
        assert_eq!(qty_curve.bids.len(), 3);
        assert_eq!(qty_curve.asks.len(), 3);
        assert!(qty_curve.bids.windows(2).all(|w| w[0].price < w[1].price));
        assert!(qty_curve.asks.windows(2).all(|w| w[0].price < w[1].price));

        // Bids accumulate from best_bid (100.0) downward, returned ascending [98, 99, 100].
        assert_eq!(qty_curve.bids[2].price, 100.0);
        assert!((qty_curve.bids[2].cumulative_quantity - 3.0).abs() < 1e-12);
        assert_eq!(qty_curve.bids[1].price, 99.0);
        assert!((qty_curve.bids[1].level_quantity - 5.0).abs() < 1e-12);
        assert!((qty_curve.bids[1].cumulative_quantity - 8.0).abs() < 1e-12);
        assert_eq!(qty_curve.bids[0].price, 98.0);
        assert!((qty_curve.bids[0].cumulative_quantity - 18.0).abs() < 1e-12);
        assert!((qty_curve.bids[0].cumulative_notional - (300.0 + 495.0 + 980.0)).abs() < 1e-12);
        assert!((qty_curve.bids[0].cumulative_value - 18.0).abs() < 1e-12);

        // Asks accumulate from best_ask (101.0) upward.
        assert_eq!(qty_curve.asks[0].price, 101.0);
        assert!((qty_curve.asks[0].cumulative_quantity - 4.0).abs() < 1e-12);
        assert_eq!(qty_curve.asks[2].price, 103.0);
        assert!((qty_curve.asks[2].level_quantity - 10.0).abs() < 1e-12);
        assert!((qty_curve.asks[2].cumulative_quantity - 20.0).abs() < 1e-12);
        assert!((qty_curve.asks[2].cumulative_notional - (404.0 + 612.0 + 1030.0)).abs() < 1e-12);

        assert_eq!(qty_curve.best_bid, Some(100.0));
        assert_eq!(qty_curve.best_ask, Some(101.0));
        assert_eq!(qty_curve.mid_price, Some(100.5));
        assert_eq!(qty_curve.spread, Some(1.0));
        assert!((qty_curve.spread_bps.unwrap() - (1.0 / 100.5 * 10_000.0)).abs() < 1e-9);
        assert!((qty_curve.max_cumulative - 20.0).abs() < 1e-12);

        // Notional mode switches cumulative_value and max_cumulative.
        let not_curve = compute_depth_curve(&bids, &asks, DepthValueMode::Notional);
        assert!((not_curve.asks[2].cumulative_value - 2046.0).abs() < 1e-12);
        assert!((not_curve.max_cumulative - 2046.0).abs() < 1e-12);
    }

    #[test]
    fn compute_filters_invalid_and_handles_empty_one_sided_and_crossed_books() {
        let empty = compute_depth_curve(&[], &[], DepthValueMode::Quantity);
        assert!(empty.bids.is_empty() && empty.asks.is_empty());
        assert_eq!(empty.best_bid, None);
        assert_eq!(empty.best_ask, None);
        assert_eq!(empty.mid_price, None);
        assert_eq!(empty.spread, None);
        assert_eq!(empty.spread_bps, None);
        assert_eq!(empty.max_cumulative, 0.0);

        let dirty = vec![
            DepthLevel::new(f64::NAN, 5.0),
            DepthLevel::new(100.0, f64::INFINITY),
            DepthLevel::new(-10.0, 5.0),
            DepthLevel::new(0.0, 5.0),
            DepthLevel::new(100.0, 0.0),
            DepthLevel::new(100.0, -2.0),
            DepthLevel::new(99.5, 4.0),
        ];
        let bid_only = compute_depth_curve(&dirty, &[], DepthValueMode::Quantity);
        assert_eq!(bid_only.bids.len(), 1);
        assert_eq!(bid_only.best_bid, Some(99.5));
        assert_eq!(bid_only.best_ask, None);
        assert_eq!(bid_only.mid_price, None);
        assert_eq!(bid_only.spread, None);
        assert_eq!(bid_only.spread_bps, None);
        assert!((bid_only.max_cumulative - 4.0).abs() < 1e-12);

        let ask_only = compute_depth_curve(&[], &dirty, DepthValueMode::Quantity);
        assert_eq!(ask_only.asks.len(), 1);
        assert_eq!(ask_only.best_bid, None);
        assert_eq!(ask_only.best_ask, Some(99.5));
        assert_eq!(ask_only.mid_price, None);

        // Crossed book: best_bid (102) > best_ask (100) yields negative spread.
        let crossed = compute_depth_curve(
            &[DepthLevel::new(102.0, 3.0)],
            &[DepthLevel::new(100.0, 4.0)],
            DepthValueMode::Quantity,
        );
        assert_eq!(crossed.mid_price, Some(101.0));
        assert_eq!(crossed.spread, Some(-2.0));
        assert!((crossed.spread_bps.unwrap() - (-2.0 / 101.0 * 10_000.0)).abs() < 1e-9);
    }

    #[test]
    fn compute_breaks_on_active_overflow_and_guards_notional_and_duplicates() {
        // Active quantity overflow must stop outward accumulation instead of skipping interior level.
        let bids = vec![
            DepthLevel::new(98.0, 5.0),
            DepthLevel::new(99.0, f64::MAX),
            DepthLevel::new(100.0, 1e307),
        ];
        let qty_curve = compute_depth_curve(&bids, &[], DepthValueMode::Quantity);
        assert_eq!(qty_curve.bids.len(), 1);
        assert_eq!(qty_curve.bids[0].price, 100.0);

        // In Quantity mode, notional overflow marks cumulative_notional NaN without dropping valid qty levels.
        let huge_notional_bids = vec![DepthLevel::new(1e200, 1e200), DepthLevel::new(2e200, 1e200)];
        let qty_huge = compute_depth_curve(&huge_notional_bids, &[], DepthValueMode::Quantity);
        assert_eq!(qty_huge.bids.len(), 2);
        assert!(qty_huge.bids.iter().all(|p| p.cumulative_notional.is_nan()));
        assert!(
            qty_huge
                .bids
                .iter()
                .all(|p| p.cumulative_quantity.is_finite())
        );

        // In Notional mode, notional overflow breaks immediately.
        let not_huge = compute_depth_curve(&huge_notional_bids, &[], DepthValueMode::Notional);
        assert!(not_huge.bids.is_empty());

        // Duplicate price whose summed quantity overflows removes that price instead of keeping half.
        let dup_overflow = vec![
            DepthLevel::new(99.0, 4.0),
            DepthLevel::new(100.0, f64::MAX),
            DepthLevel::new(100.0, f64::MAX),
            DepthLevel::new(100.0, 1.0),
        ];
        let dup_curve = compute_depth_curve(&dup_overflow, &[], DepthValueMode::Quantity);
        assert_eq!(dup_curve.bids.len(), 1);
        assert_eq!(dup_curve.bids[0].price, 99.0);
    }

    #[test]
    fn format_fixed_and_tooltip_volume_formatter_mode_parity() {
        assert_eq!(paint::format_fixed_with_commas(-0.0000001, 2), "0.00");
        assert_eq!(paint::format_fixed_with_commas(-0.0, 4), "0.0000");
        assert_eq!(paint::format_fixed_with_commas(-1234.5, 2), "-1,234.50");

        let style = DepthStyle::dark()
            .with_value_mode(DepthValueMode::Notional)
            .with_volume_formatter(Some(Arc::new(|v| format!("USD:{v:.0}"))));
        let hover = DepthHoverInfo {
            side: DepthSide::Bid,
            price: 100.0,
            delta_pct: Some(-0.5),
            cumulative_quantity: 12.5,
            cumulative_notional: 1_250.0,
            mirror_price: None,
            mirror_cumulative: None,
            cursor_local: (40.0, 40.0),
        };
        let (q_qty, n_qty) =
            paint::format_tooltip_metrics(&hover, DepthValueMode::Quantity, &style);
        assert_eq!(q_qty, "USD:12");
        assert_eq!(n_qty, "1.25K");
        let (q_not, n_not) =
            paint::format_tooltip_metrics(&hover, DepthValueMode::Notional, &style);
        assert_eq!(q_not, "12.50");
        assert_eq!(n_not, "USD:1250");
    }

    #[test]
    fn style_validate_and_partial_eq() {
        assert!(DepthStyle::dark().validate().is_ok());
        assert!(DepthStyle::light().validate().is_ok());
        assert!(DepthStyle::dark().with_line_width(0.0).validate().is_err());
        assert!(DepthStyle::dark().with_line_width(-1.5).validate().is_err());
        assert!(
            DepthStyle::dark()
                .with_line_width(f32::NAN)
                .validate()
                .is_err()
        );
        let mut bad_font = DepthStyle::dark();
        bad_font.label_font_size = 0.0;
        assert!(bad_font.validate().is_err());

        let fmt: ValueFormatter = Arc::new(|v| format!("{v:.2}"));
        let s1 = DepthStyle::dark().with_price_formatter(Some(Arc::clone(&fmt)));
        let s2 = DepthStyle::dark().with_price_formatter(Some(fmt));
        let s3 = DepthStyle::dark();
        assert_eq!(s1, s2);
        assert_ne!(s1, s3);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_data_and_style() {
        let (bids, asks) = sample_book();
        let curve = compute_depth_curve(&bids, &asks, DepthValueMode::Notional);
        let c_json = serde_json::to_string(&curve).expect("serialize curve");
        assert_eq!(
            serde_json::from_str::<DepthCurve>(&c_json).expect("deserialize curve"),
            curve
        );

        let level = DepthLevel::new(64_250.5, 1.25);
        let l_json = serde_json::to_string(&level).expect("serialize level");
        assert_eq!(serde_json::from_str::<DepthLevel>(&l_json).unwrap(), level);

        let style = DepthStyle::light()
            .with_value_mode(DepthValueMode::Notional)
            .with_mirror_hover(false)
            .with_fill_alpha(100, 10)
            .with_price_formatter(Some(Arc::new(|v| format!("${v:.2}"))))
            .with_volume_formatter(Some(Arc::new(|v| format!("{v:.1}"))));
        let s_json = serde_json::to_string(&style).expect("serialize style");
        let decoded: DepthStyle = serde_json::from_str(&s_json).expect("deserialize style");
        let mut expected = style.clone();
        expected.price_formatter = None;
        expected.volume_formatter = None;
        assert_eq!(decoded, expected);

        let default_style: DepthStyle = serde_json::from_str("{}").expect("default style");
        assert_eq!(default_style, DepthStyle::default());
    }

    struct StatelessSmokeView {
        cases: Vec<(f32, f32, DepthCurve, DepthStyle)>,
    }

    impl Render for StatelessSmokeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().flex().flex_col().size_full();
            for (w, h, curve, style) in self.cases.iter().cloned() {
                root = root.child(
                    div().w(px(w)).h(px(h)).child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                paint_depth_chart(&curve, &style, None, bounds, window, cx);
                            },
                        )
                        .size_full(),
                    ),
                );
            }
            root
        }
    }

    #[gpui_kit::test]
    fn headless_stateless_paint_handles_edge_cases(cx: &mut TestAppContext) {
        let (bids, asks) = sample_book();
        let cases = vec![
            (
                360.0,
                180.0,
                compute_depth_curve(&[], &[], DepthValueMode::Quantity),
                DepthStyle::dark(),
            ),
            (
                360.0,
                180.0,
                compute_depth_curve(&bids[..1], &[], DepthValueMode::Quantity),
                DepthStyle::dark(),
            ),
            (
                360.0,
                180.0,
                compute_depth_curve(&[], &asks[..1], DepthValueMode::Quantity),
                DepthStyle::light(),
            ),
            (
                360.0,
                180.0,
                compute_depth_curve(
                    &[DepthLevel::new(102.0, 5.0)],
                    &[DepthLevel::new(100.0, 4.0)],
                    DepthValueMode::Notional,
                ),
                DepthStyle::dark(),
            ),
            // Tiny / zero bounds and invalid style must not panic.
            (
                10.0,
                10.0,
                compute_depth_curve(&bids, &asks, DepthValueMode::Quantity),
                DepthStyle::dark(),
            ),
            (
                0.0,
                0.0,
                compute_depth_curve(&bids, &asks, DepthValueMode::Quantity),
                DepthStyle::dark(),
            ),
            (
                360.0,
                180.0,
                compute_depth_curve(&bids, &asks, DepthValueMode::Quantity),
                DepthStyle::dark().with_line_width(-2.0),
            ),
            // Narrow bounds and oversized font must clip/clamp without panicking.
            (
                140.0,
                120.0,
                compute_depth_curve(&bids, &asks, DepthValueMode::Quantity),
                {
                    let mut large = DepthStyle::dark();
                    large.label_font_size = 24.0;
                    large
                },
            ),
        ];
        let window = cx.open_window(size(px(400.0), px(900.0)), |_w, _cx| StatelessSmokeView {
            cases,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw stateless depth smoke");
    }

    struct HostView {
        chart: Entity<DepthChart>,
    }

    impl Render for HostView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn headless_entity_hover_mirror_click_and_mode_switch(cx: &mut TestAppContext) {
        let (bids, asks) = sample_book();
        let hover_log = Rc::new(RefCell::new(Vec::<Option<DepthHoverInfo>>::new()));
        let hover_cb = Rc::clone(&hover_log);
        let click_log = Rc::new(RefCell::new(Vec::<DepthHoverInfo>::new()));
        let click_cb = Rc::clone(&click_log);

        let slot: Rc<RefCell<Option<Entity<DepthChart>>>> = Rc::new(RefCell::new(None));
        let slot_init = Rc::clone(&slot);

        let window = cx.open_window(size(px(800.0), px(420.0)), |_w, cx| {
            let chart = cx.new(|cx| {
                let mut c = DepthChart::new(bids, asks, DepthStyle::dark(), cx);
                c.on_hover(move |info| hover_cb.borrow_mut().push(info.copied()));
                c.on_click(move |info| click_cb.borrow_mut().push(*info));
                c
            });
            *slot_init.borrow_mut() = Some(chart.clone());
            HostView { chart }
        });

        let chart = slot.borrow().clone().expect("chart entity");
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial draw");
        let builds_after_init = chart.read_with(cx, |c, _| c.layout_rebuild_count.get());
        assert_eq!(builds_after_init, 1);

        // Hover on the left (bid) side and verify mirror point lands on the ask side.
        let bid_pt = point(px(180.0), px(200.0));
        let bid_pt_2 = point(px(210.0), px(200.0));
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: bid_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: bid_pt_2,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: bid_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: MouseButton::Left,
                    position: bid_pt,
                    modifiers: gpui_kit::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover bid side");
        assert_eq!(
            chart.read_with(cx, |c, _| c.layout_rebuild_count.get()),
            builds_after_init,
            "repeated hover moves must reuse cached DepthLayout"
        );

        let hovered = chart
            .read_with(cx, |c, _| c.hovered().copied())
            .expect("hovered readout");
        assert_eq!(hovered.side, DepthSide::Bid);
        let mid = chart
            .read_with(cx, |c, _| c.curve().mid_price)
            .expect("mid price");
        let mirror_price = hovered.mirror_price.expect("mirror price");
        assert!(hovered.mirror_cumulative.is_some());
        assert!(((hovered.price + mirror_price) * 0.5 - mid).abs() < 1e-6);
        assert!(hovered.delta_pct.unwrap() < 0.0);
        assert_eq!(click_log.borrow().len(), 1);
        assert!(!hover_log.borrow().is_empty());

        // Switching to Notional mode recomputes curve and preserves valid hover; invalid style fails atomically.
        chart.update(cx, |c, cx| {
            assert!(
                c.try_set_style(DepthStyle::dark().with_line_width(0.0), cx)
                    .is_err()
            );
            assert_eq!(c.style().value_mode, DepthValueMode::Quantity);

            c.try_set_style(
                DepthStyle::dark()
                    .with_value_mode(DepthValueMode::Notional)
                    .with_mirror_hover(false),
                cx,
            )
            .expect("switch to notional");
            assert_eq!(c.curve().mode, DepthValueMode::Notional);
            assert!(c.hovered().unwrap().mirror_price.is_none());
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw notional mode");
    }

    #[gpui_kit::test]
    fn occluded_overlay_clears_hover_and_suppresses_mouse_move(cx: &mut TestAppContext) {
        struct OccludeHost {
            chart: Entity<DepthChart>,
        }

        impl Render for OccludeHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .relative()
                    .size_full()
                    .child(self.chart.clone())
                    .child(
                        div()
                            .id("occlude-cover")
                            .occlude()
                            .absolute()
                            .top_0()
                            .right_0()
                            .w(px(320.0))
                            .h_full(),
                    )
            }
        }

        let hover_log = Rc::new(RefCell::new(Vec::<bool>::new()));
        let hover_cb = Rc::clone(&hover_log);
        let chart = cx.new(|cx| {
            let (bids, asks) = sample_book();
            let mut c = DepthChart::new(bids, asks, DepthStyle::dark(), cx);
            c.on_hover(move |info| hover_cb.borrow_mut().push(info.is_some()));
            c
        });
        let win_chart = chart.clone();
        let window = cx.open_window(size(px(640.0), px(360.0)), move |_, _| OccludeHost {
            chart: win_chart,
        });

        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            // Move into unoccluded left half (bid side).
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: point(px(140.0), px(180.0)),
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover unoccluded left");
        assert!(chart.read_with(cx, |c, _| c.hovered().is_some()));

        // Move onto occluded right sibling -> on_hover(&false) clears hover.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: point(px(480.0), px(180.0)),
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover occluded right");
        assert!(
            chart.read_with(cx, |c, _| c.hovered().is_none()),
            "hover must clear when cursor moves onto an .occlude() sibling"
        );
        assert_eq!(hover_log.borrow().last().copied(), Some(false));
    }
}
