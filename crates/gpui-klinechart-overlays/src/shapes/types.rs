//! Public data structures, constants, validation, and style helpers for
//! [`ShapesPrimitive`](super::ShapesPrimitive).

use gpui_klinechart::{Color, LinePattern};

use crate::error::{
    OverlayError, ShapeId, validate_count, validate_finite, validate_line_pattern,
    validate_positive,
};

pub(super) const SHAPE_HIT_PREFIX: &str = "shape:";
pub(super) const HANDLE_RADIUS: f32 = 4.5;
pub(super) const HANDLE_HIT_RADIUS: f64 = 7.0;
pub(super) const MIN_HANDLE_RADIUS: f32 = 1.0;
pub(super) const MAX_HANDLE_RADIUS: f32 = 24.0;
pub(super) const MAX_SHAPE_FONT_SIZE: f32 = 64.0;
pub(super) const MAX_POLYLINE_POINTS: usize = 10_000;
pub(super) const MAX_VWAP_STD_DEV_BANDS: usize = 16;
pub(super) const DEFAULT_ARROW_HEAD_LENGTH: f32 = 10.0;
pub(super) const LINE_HIT_TOLERANCE: f64 = 6.0;
pub(super) const DEFAULT_AXIS_HIGHLIGHT_ALPHA: u8 = 56;
pub(super) const TIME_AXIS_TAG_GAP: f64 = 2.0;
pub(super) const RECT_DEFAULT_FILL_ALPHA: f32 = 0.18;
pub(super) const CHANNEL_DEFAULT_FILL_ALPHA: f32 = 0.14;
pub(super) const PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA: f32 = 0.16;
pub(super) const RISK_REWARD_DEFAULT_FILL_ALPHA: f32 = 0.18;
pub(super) const HIGHLIGHTER_MIN_WIDTH: f32 = 10.0;
pub(super) const HIGHLIGHTER_ALPHA: f32 = 0.32;
pub(super) const ELLIPSE_SEGMENTS: usize = 48;
pub(super) const MEASURE_ACCENT_HEX: u32 = 0x2962ff;
pub(super) const MEASURE_DEFAULT_FILL_ALPHA: f32 = 0.16;

pub(super) fn resolve_zone_fill_color(
    explicit: Option<Color>,
    fallback: Color,
    fill_alpha: Option<u8>,
    default_alpha: f32,
    multiply_default: bool,
) -> Color {
    match explicit {
        Some(c) => match fill_alpha {
            Some(a) => c.with_alpha(a),
            None => c,
        },
        None => {
            let alpha = match fill_alpha {
                Some(a) => a,
                None if multiply_default => (f32::from(fallback.a()) * default_alpha).round() as u8,
                None => (default_alpha * 255.0).round() as u8,
            };
            fallback.with_alpha(alpha)
        }
    }
}

/// Price input source for [`ShapeKind::AnchoredVwap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VwapPriceSource {
    /// Bar closing price (`close`).
    Close,
    /// Typical price (`(high + low + close) / 3`).
    #[default]
    Hlc3,
    /// Average bar price (`(open + high + low + close) / 4`).
    Ohlc4,
    /// Midpoint price (`(high + low) / 2`).
    Hl2,
}

impl VwapPriceSource {
    /// Computes the source price for a single bar from its OHLC values.
    #[must_use]
    pub const fn price_from_ohlc(self, open: f64, high: f64, low: f64, close: f64) -> f64 {
        match self {
            Self::Close => close,
            Self::Hlc3 => (high + low + close) / 3.0,
            Self::Ohlc4 => (open + high + low + close) * 0.25,
            Self::Hl2 => (high + low) * 0.5,
        }
    }
}

/// Ephemeral non-persisted `Shift+Click` quick measurement ruler overlay stored
/// on [`ShapesPrimitive`](super::ShapesPrimitive).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MeasureOverlay {
    /// Starting anchor of the measurement.
    pub start: ShapeAnchor,
    /// Ending anchor of the measurement.
    pub end: ShapeAnchor,
    /// `true` once locked by the second click; `false` while following the cursor.
    pub pinned: bool,
}

impl MeasureOverlay {
    /// Creates a new measurement overlay.
    #[must_use]
    pub const fn new(start: ShapeAnchor, end: ShapeAnchor, pinned: bool) -> Self {
        Self { start, end, pinned }
    }
}

/// Transient screen-space marquee selection rectangle in window logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarqueeSelection {
    /// Drag origin `(x, y)` in window coordinates.
    pub start: (f64, f64),
    /// Current cursor `(x, y)` in window coordinates.
    pub current: (f64, f64),
}

impl MarqueeSelection {
    /// Creates a new marquee selection rectangle.
    #[must_use]
    pub const fn new(start: (f64, f64), current: (f64, f64)) -> Self {
        Self { start, current }
    }

    /// Returns normalized `(left, top, right, bottom)` coordinates.
    #[must_use]
    pub fn normalized(self) -> (f64, f64, f64, f64) {
        (
            self.start.0.min(self.current.0),
            self.start.1.min(self.current.1),
            self.start.0.max(self.current.0),
            self.start.1.max(self.current.1),
        )
    }
}

/// Domain-anchored coordinate `(timestamp, price)` that survives panning,
/// zooming, resizing, and history prepends with zero drift.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShapeAnchor {
    /// Bar/timeline timestamp (Unix milliseconds).
    pub timestamp: i64,
    /// Raw price/value in the target pane's scale.
    pub price: f64,
}

impl ShapeAnchor {
    /// Creates a new domain anchor.
    #[must_use]
    pub const fn new(timestamp: i64, price: f64) -> Self {
        Self { timestamp, price }
    }

    pub(super) fn validate(&self, field: &'static str) -> Result<(), OverlayError> {
        validate_finite(field, self.price)
    }
}

/// Visual style shared across drawing shape kinds.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ShapeStyle {
    /// Optional explicit stroke color; `None` falls back to `ctx.palette().text`.
    pub color: Option<Color>,
    /// Stroke width in logical pixels (must be finite and `> 0`).
    pub width: f32,
    /// Solid or dashed stroke pattern.
    pub pattern: LinePattern,
    /// Optional inline text label.
    pub label: Option<String>,
    /// Optional label/callout font size in logical pixels (`0 < size <= 64.0`);
    /// `None` derives from `ChartStyle::label_font_size`.
    pub label_font_size: Option<f32>,
    /// Optional explicit label text color; `None` picks a contrasting or theme color.
    pub label_color: Option<Color>,
    /// Optional fill alpha override (`0..=255`); `None` uses each shape's default
    /// translucent opacity.
    pub fill_alpha: Option<u8>,
}

impl Default for ShapeStyle {
    fn default() -> Self {
        Self {
            color: None,
            width: 1.5,
            pattern: LinePattern::Solid,
            label: None,
            label_font_size: None,
            label_color: None,
            fill_alpha: None,
        }
    }
}

impl ShapeStyle {
    /// Sets [`Self::color`] and returns `self`.
    #[must_use]
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets [`Self::width`] and returns `self`.
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Sets [`Self::pattern`] and returns `self`.
    #[must_use]
    pub fn with_pattern(mut self, pattern: LinePattern) -> Self {
        self.pattern = pattern;
        self
    }

    /// Sets [`Self::label`] and returns `self`.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets [`Self::label_font_size`] and returns `self`.
    #[must_use]
    pub fn with_label_font_size(mut self, size: f32) -> Self {
        self.label_font_size = Some(size);
        self
    }

    /// Sets [`Self::label_color`] and returns `self`.
    #[must_use]
    pub fn with_label_color(mut self, color: Color) -> Self {
        self.label_color = Some(color);
        self
    }

    /// Sets [`Self::fill_alpha`] and returns `self`.
    #[must_use]
    pub fn with_fill_alpha(mut self, alpha: u8) -> Self {
        self.fill_alpha = Some(alpha);
        self
    }

    /// Validates stroke width, dash pattern, and optional label font size.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is non-finite or out of range.
    pub fn validate(&self) -> Result<(), OverlayError> {
        validate_positive("shape.width", self.width)?;
        validate_line_pattern(self.pattern)?;
        if let Some(fs) = self.label_font_size {
            validate_positive("shape.label_font_size", fs)?;
            if fs > MAX_SHAPE_FONT_SIZE {
                return Err(OverlayError::InvalidRange {
                    field: "shape.label_font_size",
                    value: fs,
                    min: 0.0,
                    max: MAX_SHAPE_FONT_SIZE,
                });
            }
        }
        Ok(())
    }
}

/// Geometry variant for a drawing shape in [`ShapesPrimitive`](super::ShapesPrimitive).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ShapeKind {
    /// Straight trend segment with optional left/right infinite ray extensions
    /// and optional inline stats badge.
    TrendLine {
        /// First anchor point.
        start: ShapeAnchor,
        /// Second anchor point.
        end: ShapeAnchor,
        /// Extend infinitely past `start`.
        extend_left: bool,
        /// Extend infinitely past `end`.
        extend_right: bool,
        /// Display price delta, percent change, bar count, and screen angle.
        #[cfg_attr(feature = "serde", serde(default))]
        show_stats: bool,
    },
    /// Horizontal ray starting at `anchor` and extending right to the plot edge.
    HorizontalRay {
        /// Origin anchor point.
        anchor: ShapeAnchor,
    },
    /// Infinite full-width horizontal reference line at `price`.
    HorizontalLine {
        /// Raw price/value in the target pane's scale.
        price: f64,
    },
    /// Full-height vertical reference line at `timestamp`.
    VerticalLine {
        /// Anchor timestamp.
        timestamp: i64,
    },
    /// Infinite horizontal + vertical crosshair reference intersecting at `anchor`.
    CrossLine {
        /// Intersection anchor point.
        anchor: ShapeAnchor,
    },
    /// Axis-aligned rectangle bounded by `start` and `end`.
    Rect {
        /// First corner anchor.
        start: ShapeAnchor,
        /// Opposite corner anchor.
        end: ShapeAnchor,
        /// Optional translucent fill color (`None` uses stroke color at 18% alpha).
        fill_color: Option<Color>,
        /// Optional explicit border color (`None` uses `style.color` / theme text).
        border_color: Option<Color>,
        /// Border stroke width in logical pixels (must be finite and `> 0`).
        border_width: f32,
    },
    /// Parallel channel defined by base segment `(start, end)` and vertical
    /// `offset_price` for the parallel rail.
    ParallelChannel {
        /// First base rail anchor.
        start: ShapeAnchor,
        /// Second base rail anchor.
        end: ShapeAnchor,
        /// Vertical price offset of the parallel rail relative to `(start, end)`.
        offset_price: f64,
        /// Optional channel interior fill (`None` uses stroke color at 14% alpha).
        fill_color: Option<Color>,
        /// Draw a dashed midline halfway between both rails.
        #[cfg_attr(feature = "serde", serde(default))]
        show_midline: bool,
        /// Extend channel rails and fill infinitely past `start`.
        #[cfg_attr(feature = "serde", serde(default))]
        extend_left: bool,
        /// Extend channel rails and fill infinitely past `end`.
        #[cfg_attr(feature = "serde", serde(default))]
        extend_right: bool,
    },
    /// Fibonacci retracement levels spanning `[start, end]`.
    FibRetracement {
        /// First anchor (level `1.0`).
        start: ShapeAnchor,
        /// Second anchor (level `0.0`).
        end: ShapeAnchor,
        /// Retracement ratios (e.g. `[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0]`).
        levels: Vec<f64>,
        /// Extend horizontal level lines to the right edge of the plot.
        extend_right: bool,
    },
    /// 3-point trend-based Fibonacci extension projected from `retracement`
    /// using the impulse span `end.price - start.price`.
    FibExtension {
        /// Impulse start anchor.
        start: ShapeAnchor,
        /// Impulse end anchor.
        end: ShapeAnchor,
        /// Retracement pivot anchor (level `0.0`).
        retracement: ShapeAnchor,
        /// Extension ratios (e.g. [`Self::DEFAULT_FIB_EXTENSION_LEVELS`]).
        levels: Vec<f64>,
        /// Extend horizontal level lines to the right edge of the plot.
        extend_right: bool,
    },
    /// Anchored callout text box with optional multiline text and pointer leader.
    TextCallout {
        /// Anchor coordinate of the callout box.
        anchor: ShapeAnchor,
        /// Displayed text content (supports `\n` line breaks).
        text: String,
        /// Optional explicit background fill (`None` uses `ctx.palette().panel_background`).
        fill_color: Option<Color>,
        /// Optional pointer leader tip anchor (handle `1`).
        #[cfg_attr(feature = "serde", serde(default))]
        leader: Option<ShapeAnchor>,
    },
    /// Price & date range measurement ruler displaying delta, percent change,
    /// bar count, and elapsed duration between two domain anchors.
    PriceDateRange {
        /// First corner anchor.
        start: ShapeAnchor,
        /// Opposite corner anchor.
        end: ShapeAnchor,
        /// Optional translucent fill color (`None` uses semantic up/down tint).
        fill_color: Option<Color>,
        /// Whether to display signed price delta.
        show_price_delta: bool,
        /// Whether to display percentage change relative to `start.price`.
        show_percent: bool,
        /// Whether to display elapsed bar count.
        show_bars: bool,
        /// Whether to display elapsed wall-clock duration.
        show_duration: bool,
    },
    /// Directional vertical price-range ruler displaying price delta and percent change.
    PriceRange {
        /// First corner anchor.
        start: ShapeAnchor,
        /// Opposite corner anchor.
        end: ShapeAnchor,
        /// Optional translucent fill color (`None` uses semantic up/down tint).
        fill_color: Option<Color>,
    },
    /// Directional horizontal date-range ruler displaying bar count, duration, and volume sum.
    DateRange {
        /// First corner anchor.
        start: ShapeAnchor,
        /// Opposite corner anchor.
        end: ShapeAnchor,
        /// Optional translucent fill color (`None` uses accent/blue tint).
        fill_color: Option<Color>,
    },
    /// Long or short risk/reward position sizing box displaying translucent
    /// profit/loss zones, entry line, and inline R:R ratio badge.
    RiskReward {
        /// Entry price and left timestamp anchor (handle `0`).
        entry: ShapeAnchor,
        /// Stop-loss price anchor (handle `1`).
        stop_loss: ShapeAnchor,
        /// Take-profit price anchor and right timestamp boundary (handle `2`).
        take_profit: ShapeAnchor,
        /// `true` for long positions, `false` for short positions.
        is_long: bool,
        /// Optional explicit profit zone fill (`None` uses theme `up_candle`).
        profit_fill_color: Option<Color>,
        /// Optional explicit loss zone fill (`None` uses theme `down_candle`).
        loss_fill_color: Option<Color>,
        /// Optional position quantity used for target/stop PnL readout.
        #[cfg_attr(feature = "serde", serde(default))]
        quantity: Option<f64>,
        /// Optional account equity used to display risk % of account.
        #[cfg_attr(feature = "serde", serde(default))]
        account_size: Option<f64>,
    },
    /// Directed straight segment with a filled triangular arrowhead at `end`.
    Arrow {
        /// Tail anchor point (handle `0`).
        start: ShapeAnchor,
        /// Tip anchor point where the arrowhead points (handle `1`).
        end: ShapeAnchor,
        /// Arrowhead length in logical pixels (must be finite and `> 0`).
        head_length: f32,
    },
    /// Multi-segment polygonal path connecting two or more domain anchors.
    Polyline {
        /// Ordered vertex anchors (must contain `2..=10_000` vertices).
        points: Vec<ShapeAnchor>,
        /// When `true`, connects the last vertex back to `points[0]`.
        closed: bool,
    },
    /// Cumulative Anchored VWAP line computed from `anchor_timestamp` onward,
    /// with optional symmetric `±kσ` standard-deviation bands.
    AnchoredVwap {
        /// Timestamp where cumulative VWAP accumulation begins (handle `0`).
        anchor_timestamp: i64,
        /// Bar price source used in the volume-weighted average.
        #[cfg_attr(feature = "serde", serde(default))]
        source: VwapPriceSource,
        /// Positive standard deviation multipliers (e.g. `[1.0, 2.0]`).
        #[cfg_attr(feature = "serde", serde(default))]
        std_dev_bands: Vec<f64>,
    },
    /// Freehand brush or translucent highlighter stroke.
    Brush {
        /// Ordered stroke anchors (must contain `2..=10_000` points).
        points: Vec<ShapeAnchor>,
        /// When `true`, paints a wide translucent highlighter stroke.
        #[cfg_attr(feature = "serde", serde(default))]
        highlighter: bool,
    },
    /// Axis-aligned ellipse inscribed in the bounding box of `start` and `end`.
    Ellipse {
        /// First bounding-box corner anchor.
        start: ShapeAnchor,
        /// Opposite bounding-box corner anchor.
        end: ShapeAnchor,
        /// Optional translucent fill color (`None` uses stroke color at 18% alpha).
        fill_color: Option<Color>,
        /// Optional explicit border color (`None` uses `style.color` / theme text).
        border_color: Option<Color>,
        /// Border stroke width in logical pixels (must be finite and `> 0`).
        border_width: f32,
    },
    /// Filled 3-vertex triangle.
    Triangle {
        /// First vertex anchor.
        a: ShapeAnchor,
        /// Second vertex anchor.
        b: ShapeAnchor,
        /// Third vertex anchor.
        c: ShapeAnchor,
        /// Optional translucent fill color (`None` uses stroke color at 18% alpha).
        fill_color: Option<Color>,
        /// Optional explicit border color (`None` uses `style.color` / theme text).
        border_color: Option<Color>,
        /// Border stroke width in logical pixels (must be finite and `> 0`).
        border_width: f32,
    },
}

impl ShapeKind {
    /// Standard Fibonacci retracement ratios.
    pub const DEFAULT_FIB_RETRACEMENT_LEVELS: &'static [f64] =
        &[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

    /// Standard 3-point trend-based Fibonacci extension ratios.
    pub const DEFAULT_FIB_EXTENSION_LEVELS: &'static [f64] = &[
        0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.272, 1.618, 2.618,
    ];

    /// Creates a plain straight [`ShapeKind::TrendLine`].
    #[must_use]
    pub const fn trend_line(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::TrendLine {
            start,
            end,
            extend_left: false,
            extend_right: false,
            show_stats: false,
        }
    }

    /// Creates a right-extending ray [`ShapeKind::TrendLine`].
    #[must_use]
    pub const fn ray(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::TrendLine {
            start,
            end,
            extend_left: false,
            extend_right: true,
            show_stats: false,
        }
    }

    /// Creates a bidirectionally extended [`ShapeKind::TrendLine`].
    #[must_use]
    pub const fn extended_line(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::TrendLine {
            start,
            end,
            extend_left: true,
            extend_right: true,
            show_stats: false,
        }
    }

    /// Creates a [`ShapeKind::ParallelChannel`] with default theme-derived fill.
    #[must_use]
    pub const fn parallel_channel(start: ShapeAnchor, end: ShapeAnchor, offset_price: f64) -> Self {
        Self::ParallelChannel {
            start,
            end,
            offset_price,
            fill_color: None,
            show_midline: true,
            extend_left: false,
            extend_right: false,
        }
    }

    /// Creates a [`ShapeKind::FibRetracement`] with [`Self::DEFAULT_FIB_RETRACEMENT_LEVELS`].
    #[must_use]
    pub fn fib_retracement(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::FibRetracement {
            start,
            end,
            levels: Self::DEFAULT_FIB_RETRACEMENT_LEVELS.to_vec(),
            extend_right: false,
        }
    }

    /// Creates a 3-point [`ShapeKind::FibExtension`] with [`Self::DEFAULT_FIB_EXTENSION_LEVELS`]
    /// extending right across the plot.
    #[must_use]
    pub fn fib_extension(start: ShapeAnchor, end: ShapeAnchor, retracement: ShapeAnchor) -> Self {
        Self::FibExtension {
            start,
            end,
            retracement,
            levels: Self::DEFAULT_FIB_EXTENSION_LEVELS.to_vec(),
            extend_right: true,
        }
    }

    /// Creates a [`ShapeKind::PriceDateRange`] ruler with all four metrics
    /// enabled and theme-derived translucent coloring.
    #[must_use]
    pub const fn price_date_range(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::PriceDateRange {
            start,
            end,
            fill_color: None,
            show_price_delta: true,
            show_percent: true,
            show_bars: true,
            show_duration: true,
        }
    }

    /// Creates a [`ShapeKind::PriceRange`] ruler with theme-derived fill.
    #[must_use]
    pub const fn price_range(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::PriceRange {
            start,
            end,
            fill_color: None,
        }
    }

    /// Creates a [`ShapeKind::DateRange`] ruler with theme-derived fill.
    #[must_use]
    pub const fn date_range(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::DateRange {
            start,
            end,
            fill_color: None,
        }
    }

    /// Creates a long [`ShapeKind::RiskReward`] position box with default
    /// theme-derived profit/loss fills.
    #[must_use]
    pub const fn long_position(
        entry: ShapeAnchor,
        stop_loss: ShapeAnchor,
        take_profit: ShapeAnchor,
    ) -> Self {
        Self::RiskReward {
            entry,
            stop_loss,
            take_profit,
            is_long: true,
            profit_fill_color: None,
            loss_fill_color: None,
            quantity: None,
            account_size: None,
        }
    }

    /// Creates a short [`ShapeKind::RiskReward`] position box with default
    /// theme-derived profit/loss fills.
    #[must_use]
    pub const fn short_position(
        entry: ShapeAnchor,
        stop_loss: ShapeAnchor,
        take_profit: ShapeAnchor,
    ) -> Self {
        Self::RiskReward {
            entry,
            stop_loss,
            take_profit,
            is_long: false,
            profit_fill_color: None,
            loss_fill_color: None,
            quantity: None,
            account_size: None,
        }
    }

    /// Creates a [`ShapeKind::Arrow`] with the default `10.0`px arrowhead length.
    #[must_use]
    pub const fn arrow(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::Arrow {
            start,
            end,
            head_length: DEFAULT_ARROW_HEAD_LENGTH,
        }
    }

    /// Creates an open [`ShapeKind::Polyline`] connecting `points`.
    #[must_use]
    pub fn polyline(points: Vec<ShapeAnchor>) -> Self {
        Self::Polyline {
            points,
            closed: false,
        }
    }

    /// Creates a [`ShapeKind::AnchoredVwap`] using `Hlc3` source and no deviation bands.
    #[must_use]
    pub fn anchored_vwap(anchor_timestamp: i64) -> Self {
        Self::AnchoredVwap {
            anchor_timestamp,
            source: VwapPriceSource::Hlc3,
            std_dev_bands: Vec::new(),
        }
    }

    /// Creates an [`ShapeKind::Ellipse`] with default styling.
    #[must_use]
    pub const fn ellipse(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::Ellipse {
            start,
            end,
            fill_color: None,
            border_color: None,
            border_width: 1.5,
        }
    }

    /// Creates a [`ShapeKind::Triangle`] with default styling.
    #[must_use]
    pub const fn triangle(a: ShapeAnchor, b: ShapeAnchor, c: ShapeAnchor) -> Self {
        Self::Triangle {
            a,
            b,
            c,
            fill_color: None,
            border_color: None,
            border_width: 1.5,
        }
    }

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
        match self {
            Self::TrendLine { start, end, .. } => {
                start.validate("trend_line.start.price")?;
                end.validate("trend_line.end.price")?;
            }
            Self::HorizontalRay { anchor } => {
                anchor.validate("horizontal_ray.anchor.price")?;
            }
            Self::HorizontalLine { price } => {
                validate_finite("horizontal_line.price", *price)?;
            }
            Self::VerticalLine { .. } => {}
            Self::CrossLine { anchor } => {
                anchor.validate("cross_line.anchor.price")?;
            }
            Self::Rect {
                start,
                end,
                border_width,
                ..
            } => {
                start.validate("rect.start.price")?;
                end.validate("rect.end.price")?;
                validate_positive("rect.border_width", *border_width)?;
            }
            Self::ParallelChannel {
                start,
                end,
                offset_price,
                ..
            } => {
                start.validate("parallel_channel.start.price")?;
                end.validate("parallel_channel.end.price")?;
                validate_finite("parallel_channel.offset_price", *offset_price)?;
            }
            Self::FibRetracement {
                start, end, levels, ..
            } => {
                start.validate("fib.start.price")?;
                end.validate("fib.end.price")?;
                for &lvl in levels {
                    validate_finite("fib.level", lvl)?;
                }
            }
            Self::FibExtension {
                start,
                end,
                retracement,
                levels,
                ..
            } => {
                start.validate("fib_ext.start.price")?;
                end.validate("fib_ext.end.price")?;
                retracement.validate("fib_ext.retracement.price")?;
                for &lvl in levels {
                    validate_finite("fib_ext.level", lvl)?;
                }
            }
            Self::TextCallout { anchor, leader, .. } => {
                anchor.validate("text_callout.anchor.price")?;
                if let Some(l) = leader {
                    l.validate("text_callout.leader.price")?;
                }
            }
            Self::PriceDateRange { start, end, .. } => {
                start.validate("price_date_range.start.price")?;
                end.validate("price_date_range.end.price")?;
            }
            Self::PriceRange { start, end, .. } => {
                start.validate("price_range.start.price")?;
                end.validate("price_range.end.price")?;
            }
            Self::DateRange { start, end, .. } => {
                start.validate("date_range.start.price")?;
                end.validate("date_range.end.price")?;
            }
            Self::RiskReward {
                entry,
                stop_loss,
                take_profit,
                quantity,
                account_size,
                ..
            } => {
                entry.validate("risk_reward.entry.price")?;
                stop_loss.validate("risk_reward.stop_loss.price")?;
                take_profit.validate("risk_reward.take_profit.price")?;
                if let Some(qty) = quantity {
                    validate_finite("risk_reward.quantity", *qty)?;
                    if *qty <= 0.0 {
                        return Err(OverlayError::InvalidPositiveValue {
                            field: "risk_reward.quantity",
                            value: *qty as f32,
                        });
                    }
                }
                if let Some(acct) = account_size {
                    validate_finite("risk_reward.account_size", *acct)?;
                    if *acct <= 0.0 {
                        return Err(OverlayError::InvalidPositiveValue {
                            field: "risk_reward.account_size",
                            value: *acct as f32,
                        });
                    }
                }
            }
            Self::Arrow {
                start,
                end,
                head_length,
            } => {
                start.validate("arrow.start.price")?;
                end.validate("arrow.end.price")?;
                validate_positive("arrow.head_length", *head_length)?;
            }
            Self::Polyline { points, .. } => {
                validate_count("polyline.points", points.len(), 2, MAX_POLYLINE_POINTS)?;
                for pt in points {
                    pt.validate("polyline.point.price")?;
                }
            }
            Self::AnchoredVwap { std_dev_bands, .. } => {
                validate_count(
                    "anchored_vwap.std_dev_bands",
                    std_dev_bands.len(),
                    0,
                    MAX_VWAP_STD_DEV_BANDS,
                )?;
                for &k in std_dev_bands {
                    validate_finite("anchored_vwap.std_dev_band", k)?;
                    if k <= 0.0 {
                        return Err(OverlayError::InvalidPositiveValue {
                            field: "anchored_vwap.std_dev_band",
                            value: k as f32,
                        });
                    }
                }
            }
            Self::Brush { points, .. } => {
                validate_count("brush.points", points.len(), 2, MAX_POLYLINE_POINTS)?;
                for pt in points {
                    pt.validate("brush.point.price")?;
                }
            }
            Self::Ellipse {
                start,
                end,
                border_width,
                ..
            } => {
                start.validate("ellipse.start.price")?;
                end.validate("ellipse.end.price")?;
                validate_positive("ellipse.border_width", *border_width)?;
            }
            Self::Triangle {
                a,
                b,
                c,
                border_width,
                ..
            } => {
                a.validate("triangle.a.price")?;
                b.validate("triangle.b.price")?;
                c.validate("triangle.c.price")?;
                validate_positive("triangle.border_width", *border_width)?;
            }
        }
        Ok(())
    }

    /// Returns `true` when this variant supports an explicit `fill_color` via
    /// [`ShapeEntity::fill_color`] and [`ShapeEntity::set_fill_color`].
    #[must_use]
    pub fn supports_fill(&self) -> bool {
        matches!(
            self,
            Self::Rect { .. }
                | Self::ParallelChannel { .. }
                | Self::TextCallout { .. }
                | Self::PriceDateRange { .. }
                | Self::PriceRange { .. }
                | Self::DateRange { .. }
                | Self::Ellipse { .. }
                | Self::Triangle { .. }
        )
    }

    /// Returns `true` when this variant applies [`ShapeStyle::fill_alpha`]
    /// during rendering.
    ///
    /// Note that [`Self::TextCallout`] uses an opaque background fill by
    /// default and ignores [`ShapeStyle::fill_alpha`].
    #[must_use]
    pub fn supports_fill_alpha(&self) -> bool {
        matches!(
            self,
            Self::Rect { .. }
                | Self::ParallelChannel { .. }
                | Self::FibRetracement { .. }
                | Self::FibExtension { .. }
                | Self::PriceDateRange { .. }
                | Self::PriceRange { .. }
                | Self::DateRange { .. }
                | Self::RiskReward { .. }
                | Self::Ellipse { .. }
                | Self::Triangle { .. }
        )
    }

    /// Returns `true` when the renderer displays this shape's label text
    /// ([`ShapeEntity::label_text`]).
    #[must_use]
    pub fn supports_label(&self) -> bool {
        !matches!(
            self,
            Self::FibRetracement { .. }
                | Self::FibExtension { .. }
                | Self::PriceDateRange { .. }
                | Self::PriceRange { .. }
                | Self::DateRange { .. }
        )
    }

    /// Returns the raw `(min, max)` price span covered by this shape, if any.
    #[must_use]
    pub fn price_bounds(&self) -> Option<(f64, f64)> {
        match self {
            Self::TrendLine { start, end, .. }
            | Self::Rect { start, end, .. }
            | Self::PriceDateRange { start, end, .. }
            | Self::PriceRange { start, end, .. }
            | Self::DateRange { start, end, .. }
            | Self::Arrow { start, end, .. }
            | Self::Ellipse { start, end, .. } => {
                Some((start.price.min(end.price), start.price.max(end.price)))
            }
            Self::HorizontalRay { anchor } | Self::CrossLine { anchor } => {
                Some((anchor.price, anchor.price))
            }
            Self::TextCallout { anchor, leader, .. } => match leader {
                Some(l) => Some((anchor.price.min(l.price), anchor.price.max(l.price))),
                None => Some((anchor.price, anchor.price)),
            },
            Self::HorizontalLine { price } => Some((*price, *price)),
            Self::VerticalLine { .. } | Self::AnchoredVwap { .. } => None,
            Self::ParallelChannel {
                start,
                end,
                offset_price,
                ..
            } => {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for p in [
                    start.price,
                    end.price,
                    start.price + offset_price,
                    end.price + offset_price,
                ] {
                    if p.is_finite() {
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
            Self::FibRetracement {
                start, end, levels, ..
            } => super::geometry::extend_fib_price_bounds(
                &[start.price, end.price],
                end.price,
                start.price - end.price,
                levels,
            ),
            Self::FibExtension {
                start,
                end,
                retracement,
                levels,
                ..
            } => super::geometry::extend_fib_price_bounds(
                &[start.price, end.price, retracement.price],
                retracement.price,
                end.price - start.price,
                levels,
            ),
            Self::RiskReward {
                entry,
                stop_loss,
                take_profit,
                ..
            } => {
                let lo = entry.price.min(stop_loss.price).min(take_profit.price);
                let hi = entry.price.max(stop_loss.price).max(take_profit.price);
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
            Self::Triangle { a, b, c, .. } => {
                let lo = a.price.min(b.price).min(c.price);
                let hi = a.price.max(b.price).max(c.price);
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
            Self::Polyline { points, .. } | Self::Brush { points, .. } => {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for pt in points {
                    if pt.price.is_finite() {
                        lo = lo.min(pt.price);
                        hi = hi.max(pt.price);
                    }
                }
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
        }
    }

    /// Returns the inclusive `(min, max)` timestamp span covered by this shape, if any.
    #[must_use]
    pub fn time_bounds(&self) -> Option<(i64, i64)> {
        match self {
            Self::HorizontalLine { .. } => None,
            Self::VerticalLine { timestamp } => Some((*timestamp, *timestamp)),
            Self::AnchoredVwap {
                anchor_timestamp, ..
            } => Some((*anchor_timestamp, *anchor_timestamp)),
            Self::HorizontalRay { anchor } | Self::CrossLine { anchor } => {
                Some((anchor.timestamp, anchor.timestamp))
            }
            Self::TextCallout { anchor, leader, .. } => match leader {
                Some(l) => Some((
                    anchor.timestamp.min(l.timestamp),
                    anchor.timestamp.max(l.timestamp),
                )),
                None => Some((anchor.timestamp, anchor.timestamp)),
            },
            Self::TrendLine { start, end, .. }
            | Self::Rect { start, end, .. }
            | Self::ParallelChannel { start, end, .. }
            | Self::FibRetracement { start, end, .. }
            | Self::PriceDateRange { start, end, .. }
            | Self::PriceRange { start, end, .. }
            | Self::DateRange { start, end, .. }
            | Self::Arrow { start, end, .. }
            | Self::Ellipse { start, end, .. } => Some((
                start.timestamp.min(end.timestamp),
                start.timestamp.max(end.timestamp),
            )),
            Self::FibExtension {
                start,
                end,
                retracement,
                ..
            } => Some((
                start
                    .timestamp
                    .min(end.timestamp)
                    .min(retracement.timestamp),
                start
                    .timestamp
                    .max(end.timestamp)
                    .max(retracement.timestamp),
            )),
            Self::RiskReward {
                entry, take_profit, ..
            } => Some((
                entry.timestamp.min(take_profit.timestamp),
                entry.timestamp.max(take_profit.timestamp),
            )),
            Self::Triangle { a, b, c, .. } => Some((
                a.timestamp.min(b.timestamp).min(c.timestamp),
                a.timestamp.max(b.timestamp).max(c.timestamp),
            )),
            Self::Polyline { points, .. } | Self::Brush { points, .. } => {
                let first = points.first()?;
                let mut lo = first.timestamp;
                let mut hi = first.timestamp;
                for pt in &points[1..] {
                    lo = lo.min(pt.timestamp);
                    hi = hi.max(pt.timestamp);
                }
                Some((lo, hi))
            }
        }
    }
}

/// Complete shape record stored in [`ShapesPrimitive`](super::ShapesPrimitive).
///
/// # Examples
///
/// ```
/// use gpui_klinechart::Color;
/// use gpui_klinechart_overlays::{ShapeEntity, ShapeKind, ShapeStyle};
///
/// let shape = ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 })
///     .with_style(
///         ShapeStyle::default()
///             .with_color(Color::from_rgb_hex(0x58a6ff))
///             .with_label("Support"),
///     );
///
/// assert!(shape.visible);
/// assert_eq!(shape.style.label.as_deref(), Some("Support"));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShapeEntity {
    /// Geometry definition.
    pub kind: ShapeKind,
    /// Visual style.
    pub style: ShapeStyle,
    /// When `true`, [`ShapesInteractionHelper`](super::ShapesInteractionHelper)
    /// rejects drags and deletions on this shape.
    pub locked: bool,
    /// Whether this shape is painted and hit-testable.
    pub visible: bool,
    /// Whether this shape's price bounds contribute to pane autoscale.
    pub include_in_autoscale: bool,
}

impl ShapeEntity {
    /// Creates a visible, unlocked shape with default styling.
    #[must_use]
    pub fn new(kind: ShapeKind) -> Self {
        Self {
            kind,
            style: ShapeStyle::default(),
            locked: false,
            visible: true,
            include_in_autoscale: false,
        }
    }

    /// Sets [`Self::style`] and returns `self`.
    #[must_use]
    pub fn with_style(mut self, style: ShapeStyle) -> Self {
        self.style = style;
        self
    }

    /// Sets [`Self::locked`] and returns `self`.
    #[must_use]
    pub fn with_locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// Sets [`Self::visible`] and returns `self`.
    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets [`Self::include_in_autoscale`] and returns `self`.
    #[must_use]
    pub fn with_include_in_autoscale(mut self, include: bool) -> Self {
        self.include_in_autoscale = include;
        self
    }

    /// Returns `true` when this shape supports an explicit `fill_color` via
    /// [`Self::fill_color`] and [`Self::set_fill_color`].
    #[must_use]
    pub fn supports_fill(&self) -> bool {
        self.kind.supports_fill()
    }

    /// Returns `true` when this shape applies [`ShapeStyle::fill_alpha`] during
    /// rendering.
    #[must_use]
    pub fn supports_fill_alpha(&self) -> bool {
        self.kind.supports_fill_alpha()
    }

    /// Returns `true` when the renderer displays this shape's label text.
    #[must_use]
    pub fn supports_label(&self) -> bool {
        self.kind.supports_label()
    }

    /// Returns the effective fill color rendered for fill-bearing shape kinds
    /// under `style`, matching the renderer's fallback and `fill_alpha` rules.
    #[must_use]
    pub fn effective_fill_color(&self, style: &gpui_klinechart::ChartStyle) -> Option<Color> {
        match &self.kind {
            ShapeKind::Rect { fill_color, .. }
            | ShapeKind::Ellipse { fill_color, .. }
            | ShapeKind::Triangle { fill_color, .. } => {
                let fallback = self.style.color.unwrap_or(style.text);
                Some(resolve_zone_fill_color(
                    *fill_color,
                    fallback,
                    self.style.fill_alpha,
                    RECT_DEFAULT_FILL_ALPHA,
                    true,
                ))
            }
            ShapeKind::ParallelChannel { fill_color, .. } => {
                let fallback = self.style.color.unwrap_or(style.text);
                Some(resolve_zone_fill_color(
                    *fill_color,
                    fallback,
                    self.style.fill_alpha,
                    CHANNEL_DEFAULT_FILL_ALPHA,
                    true,
                ))
            }
            ShapeKind::TextCallout { fill_color, .. } => {
                Some(fill_color.unwrap_or(style.panel_background))
            }
            ShapeKind::PriceDateRange {
                start,
                end,
                fill_color,
                ..
            }
            | ShapeKind::PriceRange {
                start,
                end,
                fill_color,
            } => {
                let fallback = self.style.color.unwrap_or(if end.price >= start.price {
                    style.up_candle
                } else {
                    style.down_candle
                });
                Some(resolve_zone_fill_color(
                    *fill_color,
                    fallback,
                    self.style.fill_alpha,
                    PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA,
                    false,
                ))
            }
            ShapeKind::DateRange { fill_color, .. } => {
                let fallback = self
                    .style
                    .color
                    .unwrap_or_else(|| Color::from_rgb_hex(MEASURE_ACCENT_HEX));
                Some(resolve_zone_fill_color(
                    *fill_color,
                    fallback,
                    self.style.fill_alpha,
                    PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA,
                    false,
                ))
            }
            _ => None,
        }
    }

    /// Returns the explicit fill color for fill-bearing shape kinds, or `None`
    /// if unset or not applicable.
    #[must_use]
    pub fn fill_color(&self) -> Option<Color> {
        match &self.kind {
            ShapeKind::Rect { fill_color, .. }
            | ShapeKind::ParallelChannel { fill_color, .. }
            | ShapeKind::TextCallout { fill_color, .. }
            | ShapeKind::PriceDateRange { fill_color, .. }
            | ShapeKind::PriceRange { fill_color, .. }
            | ShapeKind::DateRange { fill_color, .. }
            | ShapeKind::Ellipse { fill_color, .. }
            | ShapeKind::Triangle { fill_color, .. } => *fill_color,
            _ => None,
        }
    }

    /// Sets the explicit fill color for fill-bearing shape kinds, returning
    /// `true` if the variant supports a fill color.
    pub fn set_fill_color(&mut self, color: Option<Color>) -> bool {
        match &mut self.kind {
            ShapeKind::Rect { fill_color, .. }
            | ShapeKind::ParallelChannel { fill_color, .. }
            | ShapeKind::TextCallout { fill_color, .. }
            | ShapeKind::PriceDateRange { fill_color, .. }
            | ShapeKind::PriceRange { fill_color, .. }
            | ShapeKind::DateRange { fill_color, .. }
            | ShapeKind::Ellipse { fill_color, .. }
            | ShapeKind::Triangle { fill_color, .. } => {
                *fill_color = color;
                true
            }
            _ => false,
        }
    }

    /// Returns the displayed text for this shape (`TextCallout::text` or
    /// `style.label` for all other variants).
    #[must_use]
    pub fn label_text(&self) -> Option<&str> {
        match &self.kind {
            ShapeKind::TextCallout { text, .. } => Some(text.as_str()),
            _ => self.style.label.as_deref(),
        }
    }

    /// Sets the displayed text for this shape (`TextCallout::text` using `""`
    /// for `None`, or `style.label` for all other variants).
    pub fn set_label_text(&mut self, text: Option<String>) {
        match &mut self.kind {
            ShapeKind::TextCallout { text: dst, .. } => *dst = text.unwrap_or_default(),
            _ => self.style.label = text,
        }
    }

    /// Returns the price level for horizontal shape variants
    /// (`HorizontalLine` and `HorizontalRay`), or `None` otherwise.
    #[must_use]
    pub fn horizontal_price(&self) -> Option<f64> {
        match &self.kind {
            ShapeKind::HorizontalLine { price } => Some(*price),
            ShapeKind::HorizontalRay { anchor } => Some(anchor.price),
            _ => None,
        }
    }

    /// Updates the price level for horizontal shape variants (`HorizontalLine`
    /// and `HorizontalRay`), returning `false` without mutating if `price` is
    /// non-finite or the shape is not horizontal.
    pub fn set_horizontal_price(&mut self, price: f64) -> bool {
        if !price.is_finite() {
            return false;
        }
        match &mut self.kind {
            ShapeKind::HorizontalLine { price: dst } => {
                *dst = price;
                true
            }
            ShapeKind::HorizontalRay { anchor } => {
                anchor.price = price;
                true
            }
            _ => false,
        }
    }

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
        self.kind.validate()?;
        self.style.validate()?;
        Ok(())
    }
}

/// Typed hit target decoded from a [`gpui_klinechart::PrimitiveHit`] produced
/// by [`ShapesPrimitive`](super::ShapesPrimitive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeHit {
    /// Hit an anchor/resize handle of a selected shape.
    Handle {
        /// Target shape identifier.
        shape_id: ShapeId,
        /// Zero-based handle index.
        index: usize,
    },
    /// Hit the body of a shape.
    Body(ShapeId),
}

impl ShapeHit {
    /// Parses a [`gpui_klinechart::PrimitiveHit`] produced by
    /// [`ShapesPrimitive`](super::ShapesPrimitive).
    #[must_use]
    pub fn parse(hit: &gpui_klinechart::PrimitiveHit) -> Option<Self> {
        let rest = hit.part_id.strip_prefix(SHAPE_HIT_PREFIX)?;
        let (id_str, suffix) = rest.rsplit_once(':')?;
        if suffix == "body" {
            let id = id_str.parse::<u64>().ok()?;
            return Some(Self::Body(ShapeId(id)));
        }
        let (id_part, handle_tag) = id_str.rsplit_once(':')?;
        if handle_tag == "handle" {
            let id = id_part.parse::<u64>().ok()?;
            let index = suffix.parse::<usize>().ok()?;
            return Some(Self::Handle {
                shape_id: ShapeId(id),
                index,
            });
        }
        None
    }
}

#[derive(Debug, Clone)]
pub(super) struct ShapeRecord {
    pub(super) id: ShapeId,
    pub(super) entity: ShapeEntity,
}
