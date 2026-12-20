//! Interactive domain-anchored drawing tools (`ShapesPrimitive`) and optional
//! drag/selection state helper (`ShapesInteractionHelper`).

mod controller;
mod paint;
#[cfg(test)]
mod tests;

pub use controller::{DrawingTool, ShapesInteractionHelper};

use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::{App, Bounds, CursorStyle, Hsla, Pixels, Point, Window, fill, point, px, size};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, Color, LinePattern, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass,
    PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, ShapeId, validate_finite, validate_line_pattern, validate_pane, validate_positive,
};
use crate::stroke::bounds_contains;

use paint::{
    apply_highlight_alpha, extend_fib_price_bounds, hit_test_shape_body, paint_handles,
    paint_shape, push_time_axis_pair, shape_accent_color,
};

pub(super) const SHAPE_HIT_PREFIX: &str = "shape:";
pub(super) const HANDLE_RADIUS: f64 = 4.5;
pub(super) const HANDLE_HIT_RADIUS: f64 = 7.0;
pub(super) const LINE_HIT_TOLERANCE: f64 = 6.0;
pub(super) const DEFAULT_AXIS_HIGHLIGHT_ALPHA: u8 = 56;
pub(super) const TIME_AXIS_TAG_GAP: f64 = 2.0;

/// Domain-anchored coordinate `(timestamp, price)` that survives panning,
/// zooming, resizing, and history prepends with zero drift.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShapeAnchor {
    /// Bar/timeline timestamp.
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
pub struct ShapeStyle {
    /// Optional explicit stroke color; `None` falls back to `ctx.palette().text`.
    pub color: Option<Color>,
    /// Stroke width in logical pixels (must be finite and `> 0`).
    pub width: f32,
    /// Solid or dashed stroke pattern.
    pub pattern: LinePattern,
    /// Optional inline text label.
    pub label: Option<String>,
}

impl Default for ShapeStyle {
    fn default() -> Self {
        Self {
            color: None,
            width: 1.5,
            pattern: LinePattern::Solid,
            label: None,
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

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
        validate_positive("shape.width", self.width)?;
        validate_line_pattern(self.pattern)?;
        Ok(())
    }
}

/// Geometry variant for a drawing shape in [`ShapesPrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ShapeKind {
    /// Straight trend segment with optional left/right infinite ray extensions.
    TrendLine {
        /// First anchor point.
        start: ShapeAnchor,
        /// Second anchor point.
        end: ShapeAnchor,
        /// Extend infinitely past `start`.
        extend_left: bool,
        /// Extend infinitely past `end`.
        extend_right: bool,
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
    /// Anchored callout text box.
    TextCallout {
        /// Anchor coordinate of the callout box.
        anchor: ShapeAnchor,
        /// Displayed text content.
        text: String,
        /// Optional explicit background fill (`None` uses `ctx.palette().panel_background`).
        fill_color: Option<Color>,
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
}

impl ShapeKind {
    /// Standard Fibonacci retracement ratios.
    pub const DEFAULT_FIB_RETRACEMENT_LEVELS: &'static [f64] =
        &[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

    /// Standard 3-point trend-based Fibonacci extension ratios.
    pub const DEFAULT_FIB_EXTENSION_LEVELS: &'static [f64] = &[
        0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.272, 1.618, 2.618,
    ];

    /// Creates a right-extending ray [`ShapeKind::TrendLine`].
    #[must_use]
    pub const fn ray(start: ShapeAnchor, end: ShapeAnchor) -> Self {
        Self::TrendLine {
            start,
            end,
            extend_left: false,
            extend_right: true,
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
            Self::TextCallout { anchor, .. } => {
                anchor.validate("text_callout.anchor.price")?;
            }
            Self::PriceDateRange { start, end, .. } => {
                start.validate("price_date_range.start.price")?;
                end.validate("price_date_range.end.price")?;
            }
        }
        Ok(())
    }

    fn price_bounds(&self) -> Option<(f64, f64)> {
        match self {
            Self::TrendLine { start, end, .. }
            | Self::Rect { start, end, .. }
            | Self::PriceDateRange { start, end, .. } => {
                Some((start.price.min(end.price), start.price.max(end.price)))
            }
            Self::HorizontalRay { anchor } | Self::TextCallout { anchor, .. } => {
                Some((anchor.price, anchor.price))
            }
            Self::HorizontalLine { price } => Some((*price, *price)),
            Self::VerticalLine { .. } => None,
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
            } => extend_fib_price_bounds(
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
            } => extend_fib_price_bounds(
                &[start.price, end.price, retracement.price],
                retracement.price,
                end.price - start.price,
                levels,
            ),
        }
    }

    fn handle_points(&self, ctx: &PrimitivePaintContext<'_>) -> Vec<(f64, f64)> {
        let mut pts = Vec::with_capacity(3);
        let plot = ctx.plot_bounds();
        let mid_x = f32::from(plot.origin.x) as f64 + f32::from(plot.size.width) as f64 * 0.5;
        let mid_y = f32::from(plot.origin.y) as f64 + f32::from(plot.size.height) as f64 * 0.5;
        match self {
            Self::TrendLine { start, end, .. }
            | Self::Rect { start, end, .. }
            | Self::FibRetracement { start, end, .. }
            | Self::PriceDateRange { start, end, .. } => {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(start.timestamp),
                    ctx.value_to_y(start.price),
                ) {
                    pts.push((x, y));
                }
                if let (Some(x), Some(y)) =
                    (ctx.timestamp_to_x(end.timestamp), ctx.value_to_y(end.price))
                {
                    pts.push((x, y));
                }
            }
            Self::HorizontalRay { anchor } | Self::TextCallout { anchor, .. } => {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(anchor.timestamp),
                    ctx.value_to_y(anchor.price),
                ) {
                    pts.push((x, y));
                }
            }
            Self::HorizontalLine { price } => {
                if let Some(y) = ctx.value_to_y(*price) {
                    pts.push((mid_x, y));
                }
            }
            Self::VerticalLine { timestamp } => {
                if let Some(x) = ctx.timestamp_to_x(*timestamp) {
                    pts.push((x, mid_y));
                }
            }
            Self::ParallelChannel {
                start,
                end,
                offset_price,
                ..
            } => {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(start.timestamp),
                    ctx.value_to_y(start.price),
                ) {
                    pts.push((x, y));
                }
                if let (Some(x), Some(y)) =
                    (ctx.timestamp_to_x(end.timestamp), ctx.value_to_y(end.price))
                {
                    pts.push((x, y));
                }
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(start.timestamp),
                    ctx.value_to_y(start.price + *offset_price),
                ) {
                    pts.push((x, y));
                }
            }
            Self::FibExtension {
                start,
                end,
                retracement,
                ..
            } => {
                for anchor in [start, end, retracement] {
                    if let (Some(x), Some(y)) = (
                        ctx.timestamp_to_x(anchor.timestamp),
                        ctx.value_to_y(anchor.price),
                    ) {
                        pts.push((x, y));
                    }
                }
            }
        }
        pts
    }
}

/// Complete shape record stored in [`ShapesPrimitive`].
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
    /// When `true`, [`ShapesInteractionHelper`] rejects drags on this shape.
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

    pub(super) fn validate(&self) -> Result<(), OverlayError> {
        self.kind.validate()?;
        self.style.validate()?;
        Ok(())
    }
}

/// Typed hit target decoded from a [`PrimitiveHit`] produced by [`ShapesPrimitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeHit {
    /// Hit an anchor handle (`0`, `1`, or `2`) of a selected shape.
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
    /// Parses a [`PrimitiveHit`] produced by [`ShapesPrimitive`].
    #[must_use]
    pub fn parse(hit: &PrimitiveHit) -> Option<Self> {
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
struct ShapeRecord {
    id: ShapeId,
    entity: ShapeEntity,
}

/// Pane-scoped `AboveSeries` primitive managing interactive drawing tools.
#[derive(Debug, Clone)]
pub struct ShapesPrimitive {
    pane: PaneId,
    next_id: u64,
    entries: Vec<ShapeRecord>,
    selected: Option<ShapeId>,
    show_axis_labels: bool,
    show_axis_highlights: bool,
    axis_highlight_alpha: u8,
}

impl ShapesPrimitive {
    /// Creates an empty shapes collection targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            next_id: 0,
            entries: Vec::new(),
            selected: None,
            show_axis_labels: false,
            show_axis_highlights: true,
            axis_highlight_alpha: DEFAULT_AXIS_HIGHLIGHT_ALPHA,
        })
    }

    /// Returns whether right value-axis and bottom time-axis anchor pills are
    /// shown for horizontal/vertical lines, rays, and the selected shape's
    /// anchors.
    #[must_use]
    pub fn shows_axis_labels(&self) -> bool {
        self.show_axis_labels
    }

    /// Shows or hides right value-axis and bottom time-axis anchor pills for
    /// horizontal/vertical lines, rays, and selected shape anchors
    /// (value-axis pills participate in overlap avoidance).
    pub fn set_show_axis_labels(&mut self, show: bool) {
        self.show_axis_labels = show;
    }

    /// Returns whether translucent range bands are painted on the value and
    /// time axes while a multi-anchor shape is selected or being drawn.
    #[must_use]
    pub fn shows_axis_highlights(&self) -> bool {
        self.show_axis_highlights
    }

    /// Shows or hides translucent range bands on the value and time axes for
    /// the selected (or active draft) multi-anchor shape.
    pub fn set_show_axis_highlights(&mut self, show: bool) {
        self.show_axis_highlights = show;
    }

    /// Returns the alpha (`0..=255`) applied to axis range highlight bands.
    #[must_use]
    pub fn axis_highlight_alpha(&self) -> u8 {
        self.axis_highlight_alpha
    }

    /// Sets the alpha (`0..=255`) applied to axis range highlight bands.
    pub fn set_axis_highlight_alpha(&mut self, alpha: u8) {
        self.axis_highlight_alpha = alpha;
    }

    /// Validates and appends a shape, returning its stable [`ShapeId`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is invalid, without mutating state.
    pub fn try_add(&mut self, entity: ShapeEntity) -> Result<ShapeId, OverlayError> {
        entity.validate()?;
        let mut candidate = self.next_id;
        while self.entries.iter().any(|r| r.id.0 == candidate) {
            candidate = candidate.checked_add(1).unwrap_or(1);
        }
        let id = ShapeId(candidate);
        self.next_id = candidate.checked_add(1).unwrap_or(1);
        self.entries.push(ShapeRecord { id, entity });
        Ok(id)
    }

    /// Validates and appends a shape, selects it atomically, and returns its
    /// stable [`ShapeId`].
    ///
    /// Useful inside `Rc<RefCell<ShapesPrimitive>>` pointer callbacks to avoid
    /// overlapping `borrow_mut()` guards when adding and selecting a new shape.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is invalid, leaving existing shapes
    /// and the current selection unchanged.
    pub fn try_add_selected(&mut self, entity: ShapeEntity) -> Result<ShapeId, OverlayError> {
        let id = self.try_add(entity)?;
        self.selected = Some(id);
        Ok(id)
    }

    /// Atomically validates and replaces an existing shape by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::ShapeNotFound`] if `id` is unknown, or a
    /// validation error if `entity` is invalid.
    pub fn try_update(&mut self, id: ShapeId, entity: ShapeEntity) -> Result<(), OverlayError> {
        entity.validate()?;
        let Some(record) = self.entries.iter_mut().find(|r| r.id == id) else {
            return Err(OverlayError::ShapeNotFound { shape_id: id });
        };
        record.entity = entity;
        Ok(())
    }

    pub(super) fn try_update_draft_geometry(
        &mut self,
        id: ShapeId,
        start: ShapeAnchor,
        end: ShapeAnchor,
        offset_price: f64,
        retracement: ShapeAnchor,
    ) -> Result<(), OverlayError> {
        validate_finite("draft.start.price", start.price)?;
        validate_finite("draft.end.price", end.price)?;
        validate_finite("draft.offset_price", offset_price)?;
        validate_finite("draft.retracement.price", retracement.price)?;
        let Some(record) = self.entries.iter_mut().find(|r| r.id == id) else {
            return Err(OverlayError::ShapeNotFound { shape_id: id });
        };
        match &mut record.entity.kind {
            ShapeKind::TrendLine {
                start: s, end: e, ..
            }
            | ShapeKind::Rect {
                start: s, end: e, ..
            }
            | ShapeKind::FibRetracement {
                start: s, end: e, ..
            }
            | ShapeKind::PriceDateRange {
                start: s, end: e, ..
            } => {
                *s = start;
                *e = end;
            }
            ShapeKind::ParallelChannel {
                start: s,
                end: e,
                offset_price: off,
                ..
            } => {
                *s = start;
                *e = end;
                *off = offset_price;
            }
            ShapeKind::FibExtension {
                start: s,
                end: e,
                retracement: r,
                ..
            } => {
                *s = start;
                *e = end;
                *r = retracement;
            }
            ShapeKind::HorizontalRay { anchor } | ShapeKind::TextCallout { anchor, .. } => {
                *anchor = start;
            }
            ShapeKind::HorizontalLine { price } => {
                *price = start.price;
            }
            ShapeKind::VerticalLine { timestamp } => {
                *timestamp = start.timestamp;
            }
        }
        Ok(())
    }

    /// Removes the shape with `id`, clearing selection if it was selected.
    pub fn remove(&mut self, id: ShapeId) -> Option<ShapeEntity> {
        let idx = self.entries.iter().position(|r| r.id == id)?;
        if self.selected == Some(id) {
            self.selected = None;
        }
        Some(self.entries.remove(idx).entity)
    }

    /// Removes all shapes and clears selection.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.selected = None;
    }

    /// Looks up a shape by `id`.
    #[must_use]
    pub fn get(&self, id: ShapeId) -> Option<&ShapeEntity> {
        self.entries.iter().find(|r| r.id == id).map(|r| &r.entity)
    }

    /// Returns all registered shape identifiers in draw order.
    #[must_use]
    pub fn ids(&self) -> Vec<ShapeId> {
        self.entries.iter().map(|r| r.id).collect()
    }

    /// Returns the number of registered shapes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no shapes are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the currently selected shape identifier, if any.
    #[must_use]
    pub fn selected(&self) -> Option<ShapeId> {
        self.selected
    }

    /// Sets or clears the selected shape identifier (unknown IDs clear selection).
    pub fn set_selected(&mut self, selected: Option<ShapeId>) {
        self.selected = selected.filter(|id| self.entries.iter().any(|r| r.id == *id));
    }

    /// Target pane of this shapes primitive.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    fn collect_axis_tag_entries(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        out: &mut Vec<(ShapeId, f64, f64)>,
    ) {
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let mut prices: [f64; 3] = [0.0; 3];
        for record in &self.entries {
            if !record.entity.visible {
                continue;
            }
            let is_selected = self.selected == Some(record.id);
            let count = match &record.entity.kind {
                ShapeKind::HorizontalLine { price } => {
                    prices[0] = *price;
                    1
                }
                ShapeKind::HorizontalRay { anchor } => {
                    prices[0] = anchor.price;
                    1
                }
                ShapeKind::TrendLine { start, end, .. }
                | ShapeKind::Rect { start, end, .. }
                | ShapeKind::FibRetracement { start, end, .. }
                | ShapeKind::PriceDateRange { start, end, .. }
                    if is_selected =>
                {
                    prices[0] = start.price;
                    prices[1] = end.price;
                    2
                }
                ShapeKind::ParallelChannel {
                    start,
                    end,
                    offset_price,
                    ..
                } if is_selected => {
                    prices[0] = start.price;
                    prices[1] = end.price;
                    prices[2] = start.price + *offset_price;
                    3
                }
                ShapeKind::FibExtension {
                    start,
                    end,
                    retracement,
                    ..
                } if is_selected => {
                    prices[0] = start.price;
                    prices[1] = end.price;
                    prices[2] = retracement.price;
                    3
                }
                ShapeKind::TextCallout { anchor, .. } if is_selected => {
                    prices[0] = anchor.price;
                    1
                }
                _ => 0,
            };
            let mut emitted_count = 0usize;
            let mut emitted: [f64; 3] = [0.0; 3];
            for &price in &prices[..count] {
                if !price.is_finite() {
                    continue;
                }
                if emitted[..emitted_count]
                    .iter()
                    .any(|prev| (prev - price).abs() <= 1e-9)
                {
                    continue;
                }
                if let Some(y) = ctx.value_to_y(price)
                    && y >= y0
                    && y <= y1
                {
                    emitted[emitted_count] = price;
                    emitted_count += 1;
                    out.push((record.id, y, price));
                }
            }
        }
    }

    fn selected_value_highlight_band(
        &self,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<(Bounds<Pixels>, Hsla)> {
        if !self.show_axis_highlights || self.axis_highlight_alpha == 0 {
            return None;
        }
        let sel_id = self.selected?;
        let record = self.entries.iter().find(|r| r.id == sel_id)?;
        if !record.entity.visible {
            return None;
        }
        let (lo_price, hi_price) = match &record.entity.kind {
            ShapeKind::TrendLine { start, end, .. }
            | ShapeKind::Rect { start, end, .. }
            | ShapeKind::FibRetracement { start, end, .. }
            | ShapeKind::PriceDateRange { start, end, .. } => {
                (start.price.min(end.price), start.price.max(end.price))
            }
            ShapeKind::ParallelChannel { .. } => record.entity.kind.price_bounds()?,
            ShapeKind::FibExtension {
                start,
                end,
                retracement,
                ..
            } => (
                start.price.min(end.price).min(retracement.price),
                start.price.max(end.price).max(retracement.price),
            ),
            ShapeKind::HorizontalLine { .. }
            | ShapeKind::HorizontalRay { .. }
            | ShapeKind::TextCallout { .. }
            | ShapeKind::VerticalLine { .. } => return None,
        };
        let y_a = ctx.value_to_y(lo_price)?;
        let y_b = ctx.value_to_y(hi_price)?;
        let axis = ctx.value_axis_bounds();
        let axis_x = f32::from(axis.origin.x) as f64 + 1.0;
        let axis_w = (f32::from(axis.size.width) as f64 - 1.0).max(1.0);
        let axis_y0 = f32::from(axis.origin.y) as f64;
        let axis_y1 = axis_y0 + f32::from(axis.size.height) as f64;
        let band_top = y_a.min(y_b).max(axis_y0);
        let band_bottom = y_a.max(y_b).min(axis_y1);
        if band_bottom - band_top <= 0.5 {
            return None;
        }
        let tint = apply_highlight_alpha(
            shape_accent_color(&record.entity, ctx),
            self.axis_highlight_alpha,
        );
        Some((
            Bounds::new(
                point(px(axis_x as f32), px(band_top as f32)),
                size(px(axis_w as f32), px((band_bottom - band_top) as f32)),
            ),
            tint,
        ))
    }

    fn selected_time_highlight_band(
        &self,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<(Bounds<Pixels>, Hsla)> {
        if !self.show_axis_highlights || self.axis_highlight_alpha == 0 {
            return None;
        }
        let sel_id = self.selected?;
        let record = self.entries.iter().find(|r| r.id == sel_id)?;
        if !record.entity.visible {
            return None;
        }
        let (ts_a, ts_b) = match &record.entity.kind {
            ShapeKind::TrendLine { start, end, .. }
            | ShapeKind::Rect { start, end, .. }
            | ShapeKind::ParallelChannel { start, end, .. }
            | ShapeKind::FibRetracement { start, end, .. }
            | ShapeKind::PriceDateRange { start, end, .. } => (start.timestamp, end.timestamp),
            ShapeKind::FibExtension {
                start,
                end,
                retracement,
                ..
            } => (
                start
                    .timestamp
                    .min(end.timestamp)
                    .min(retracement.timestamp),
                start
                    .timestamp
                    .max(end.timestamp)
                    .max(retracement.timestamp),
            ),
            ShapeKind::HorizontalLine { .. }
            | ShapeKind::HorizontalRay { .. }
            | ShapeKind::TextCallout { .. }
            | ShapeKind::VerticalLine { .. } => return None,
        };
        let x_a = ctx.timestamp_to_x(ts_a)?;
        let x_b = ctx.timestamp_to_x(ts_b)?;
        let time = ctx.time_axis_bounds();
        let time_x = f32::from(time.origin.x) as f64;
        let time_y = f32::from(time.origin.y) as f64;
        let time_w = f32::from(time.size.width) as f64;
        let time_h = f32::from(time.size.height) as f64;
        if time_w <= 0.0 || time_h <= 0.0 {
            return None;
        }
        let band_left = x_a.min(x_b).max(time_x);
        let band_right = x_a.max(x_b).min(time_x + time_w);
        if band_right - band_left <= 0.5 {
            return None;
        }
        let tint = apply_highlight_alpha(
            shape_accent_color(&record.entity, ctx),
            self.axis_highlight_alpha,
        );
        Some((
            Bounds::new(
                point(px(band_left as f32), px(time_y as f32)),
                size(px((band_right - band_left) as f32), px(time_h as f32)),
            ),
            tint,
        ))
    }

    fn collect_time_axis_tag_entries(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        out: &mut Vec<(ShapeId, f64, String, Hsla)>,
    ) {
        let time = ctx.time_axis_bounds();
        let time_x = f32::from(time.origin.x) as f64;
        let time_w = f32::from(time.size.width) as f64;
        let time_h = f32::from(time.size.height) as f64;
        if time_w <= 0.0 || time_h <= 0.0 {
            return;
        }
        let time_right = time_x + time_w;
        for record in &self.entries {
            if !record.entity.visible {
                continue;
            }
            let accent = shape_accent_color(&record.entity, ctx);
            let is_selected = self.selected == Some(record.id);
            match &record.entity.kind {
                ShapeKind::VerticalLine { timestamp } => {
                    if let Some(x) = ctx.timestamp_to_x(*timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record.id, x, ctx.format_time(*timestamp), accent));
                    }
                }
                ShapeKind::HorizontalRay { anchor } | ShapeKind::TextCallout { anchor, .. }
                    if is_selected =>
                {
                    if let Some(x) = ctx.timestamp_to_x(anchor.timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record.id, x, ctx.format_time(anchor.timestamp), accent));
                    }
                }
                ShapeKind::TrendLine { start, end, .. }
                | ShapeKind::Rect { start, end, .. }
                | ShapeKind::ParallelChannel { start, end, .. }
                | ShapeKind::FibRetracement { start, end, .. }
                | ShapeKind::PriceDateRange { start, end, .. }
                    if is_selected =>
                {
                    push_time_axis_pair(
                        record.id,
                        start.timestamp,
                        end.timestamp,
                        (time_x, time_right),
                        accent,
                        ctx,
                        out,
                    );
                }
                ShapeKind::FibExtension {
                    start,
                    end,
                    retracement,
                    ..
                } if is_selected => {
                    let min_ts = start
                        .timestamp
                        .min(end.timestamp)
                        .min(retracement.timestamp);
                    let max_ts = start
                        .timestamp
                        .max(end.timestamp)
                        .max(retracement.timestamp);
                    push_time_axis_pair(
                        record.id,
                        min_ts,
                        max_ts,
                        (time_x, time_right),
                        accent,
                        ctx,
                        out,
                    );
                }
                _ => {}
            }
        }
    }
}

impl Primitive for ShapesPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn autoscale_info(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for record in &self.entries {
            if !record.entity.visible || !record.entity.include_in_autoscale {
                continue;
            }
            if let Some((a, b)) = record.entity.kind.price_bounds()
                && a.is_finite()
                && b.is_finite()
            {
                lo = lo.min(a);
                hi = hi.max(b);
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
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        let mut top_px = 0.0_f64;
        let mut bottom_px = 0.0_f64;
        for record in &self.entries {
            if !record.entity.visible || !record.entity.include_in_autoscale {
                continue;
            }
            top_px = top_px.max(6.0);
            bottom_px = bottom_px.max(6.0);
            match &record.entity.kind {
                ShapeKind::TextCallout { .. } => {
                    let half = f64::from(style.label_font_size * 1.25) * 0.5 + 4.0;
                    top_px = top_px.max(half);
                    bottom_px = bottom_px.max(half);
                }
                ShapeKind::PriceDateRange {
                    start,
                    end,
                    show_price_delta,
                    show_percent,
                    show_bars,
                    show_duration,
                    ..
                } => {
                    let line_count = usize::from(*show_price_delta || *show_percent)
                        + usize::from(*show_bars || *show_duration);
                    if line_count > 0 {
                        let card_fs = (style.label_font_size - 1.0).max(9.0);
                        let card_h = f64::from(card_fs * 1.25) * line_count as f64 + 8.0;
                        let overhang = (card_h + 10.0).ceil();
                        let place_below = if inverted {
                            end.price >= start.price
                        } else {
                            end.price <= start.price
                        };
                        if place_below {
                            bottom_px = bottom_px.max(overhang);
                        } else {
                            top_px = top_px.max(overhang);
                        }
                    }
                }
                _ => {}
            }
        }
        (top_px.ceil(), bottom_px.ceil())
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        // Pass 1: paint all visible shape bodies in insertion order.
        for record in &self.entries {
            if !record.entity.visible {
                continue;
            }
            paint_shape(&record.entity, ctx, window, cx);
        }
        // Pass 2: paint selected shape handles topmost so hit_test priority matches visibility.
        if let Some(sel_id) = self.selected
            && let Some(record) = self.entries.iter().find(|r| r.id == sel_id)
            && record.entity.visible
        {
            let stroke_color = record
                .entity
                .style
                .color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(ctx.palette().text);
            let handles = record.entity.kind.handle_points(ctx);
            paint_handles(window, &handles, stroke_color, ctx.palette().background);
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if !self.show_axis_labels {
            return;
        }
        let mut entries = Vec::new();
        self.collect_axis_tag_entries(ctx, &mut entries);
        for (_, raw_y, _) in entries {
            out.push(raw_y);
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.show_axis_highlights && !self.show_axis_labels {
            return;
        }
        if let Some((band_bounds, tint)) = self.selected_value_highlight_band(ctx) {
            window.paint_quad(fill(band_bounds, tint));
        }
        if !self.show_axis_labels {
            return;
        }
        let mut entries = Vec::new();
        self.collect_axis_tag_entries(ctx, &mut entries);
        for (idx, (shape_id, raw_y, price)) in entries.into_iter().enumerate() {
            let Some(record) = self.entries.iter().find(|r| r.id == shape_id) else {
                continue;
            };
            let bg = shape_accent_color(&record.entity, ctx);
            let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
            let resolved_y = ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y);
            let text = ctx.format_value(price);
            ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
        }
    }

    fn paint_time_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.show_axis_highlights && !self.show_axis_labels {
            return;
        }
        if let Some((band_bounds, tint)) = self.selected_time_highlight_band(ctx) {
            window.paint_quad(fill(band_bounds, tint));
        }
        if !self.show_axis_labels {
            return;
        }
        let mut entries = Vec::new();
        self.collect_time_axis_tag_entries(ctx, &mut entries);
        let backdrop = ctx.palette().background;
        for (_, resolved_x, label, bg) in entries {
            let fg = contrasting_text_color_over(bg, backdrop);
            ctx.paint_time_axis_tag(resolved_x, &label, bg, fg, window, cx);
        }
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        let pt = (f32::from(point.x) as f64, f32::from(point.y) as f64);
        if pass == PrimitiveHitPass::TimeAxis {
            if !self.show_axis_labels {
                return None;
            }
            let mut entries = Vec::new();
            self.collect_time_axis_tag_entries(ctx, &mut entries);
            for (shape_id, resolved_x, label, _) in entries.into_iter().rev() {
                if bounds_contains(ctx.time_axis_tag_bounds(resolved_x, &label), pt) {
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", shape_id.get())),
                        Some(CursorStyle::PointingHand),
                    ));
                }
            }
            return None;
        }
        if pass == PrimitiveHitPass::ValueAxis {
            if !self.show_axis_labels {
                return None;
            }
            let mut entries = Vec::new();
            self.collect_axis_tag_entries(ctx, &mut entries);
            let tag_count = ctx.resolved_value_axis_tag_count();
            for (idx, (shape_id, raw_y, _)) in entries.into_iter().enumerate().rev() {
                let resolved_y = if idx < tag_count {
                    ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y)
                } else {
                    raw_y
                };
                if bounds_contains(ctx.value_axis_tag_bounds(resolved_y), pt) {
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", shape_id.get())),
                        Some(CursorStyle::PointingHand),
                    ));
                }
            }
            return None;
        }
        if pass != PrimitiveHitPass::Plot {
            return None;
        }
        if !bounds_contains(ctx.plot_bounds(), pt) {
            return None;
        }

        // Priority 1: handles of the currently selected shape.
        if let Some(sel_id) = self.selected
            && let Some(record) = self.entries.iter().find(|r| r.id == sel_id)
            && record.entity.visible
        {
            for (idx, (hx, hy)) in record
                .entity
                .kind
                .handle_points(ctx)
                .into_iter()
                .enumerate()
                .rev()
            {
                if (pt.0 - hx).hypot(pt.1 - hy) <= HANDLE_HIT_RADIUS {
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!(
                            "{SHAPE_HIT_PREFIX}{}:handle:{idx}",
                            record.id.get()
                        )),
                        Some(CursorStyle::PointingHand),
                    ));
                }
            }
        }

        // Priority 2: shape bodies in reverse draw order.
        for record in self.entries.iter().rev() {
            if !record.entity.visible {
                continue;
            }
            if hit_test_shape_body(&record.entity, pt, ctx) {
                return Some(PrimitiveHit::new(
                    Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", record.id.get())),
                    Some(CursorStyle::PointingHand),
                ));
            }
        }
        None
    }
}
