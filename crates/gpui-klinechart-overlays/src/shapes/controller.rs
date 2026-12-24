//! Reusable 1/2/3/multi-click/freehand drawing creation, multi-selection,
//! marquee selection, clone-on-drag, nudge, Z-order, quick measure,
//! transactional undo/redo, and OHLC + indicator magnet snapping controller
//! for [`ShapesPrimitive`](super::ShapesPrimitive).

use std::collections::VecDeque;

use gpui_kit::{CursorStyle, KeyDownEvent, MouseButton};
use gpui_klinechart::core::{Bar, BarStore};
use gpui_klinechart::{ChartHitRegion, ChartPointerEvent, PointerAction, PointerEventKind};

use crate::error::{OverlayError, ShapeId, validate_finite};

use super::ShapesPrimitive;
use super::geometry::{
    constrain_body_delta_with_shift, constrain_ellipse_anchor_with_shift,
    constrain_line_anchor_with_shift, distance_point_to_segment, parallel_channel_offset,
    rdp_simplify_indices,
};
use super::types::{
    MAX_POLYLINE_POINTS, MarqueeSelection, MeasureOverlay, ShapeAnchor, ShapeEntity, ShapeHit,
    ShapeKind, ShapeStyle,
};

const MAX_HISTORY_LEN: usize = 100;
const DEFAULT_CALLOUT_TEXT: &str = "Text";
const DEFAULT_NUDGE_TIME_MS: i64 = 60_000;
const DEFAULT_NUDGE_PRICE_STEP: f64 = 0.01;
const MIN_MARQUEE_DRAG_PX: f64 = 3.0;
const BRUSH_MIN_SAMPLE_PX: f64 = 2.0;
const BRUSH_RDP_EPSILON_PX: f64 = 1.5;
const POLYLINE_CLOSE_RADIUS_PX: f64 = 10.0;

/// OHLC (and optional indicator) magnet snapping mode for [`ShapesInteractionHelper`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MagnetMode {
    /// Disable magnet snapping.
    #[default]
    Off,
    /// Snap to the nearest bar's closest candidate price only when it lies within
    /// `max_distance_px` vertical logical pixels of the cursor.
    Weak {
        /// Maximum vertical distance in logical pixels (must be finite and `> 0.0`).
        max_distance_px: f64,
    },
    /// Always snap to the nearest bar's closest candidate price.
    Strong,
}

/// Structured result emitted by [`ShapesInteractionHelper`] pointer and
/// keyboard outcome handlers for persistence, toolbar sync, and inline editing.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ShapeInteractionOutcome {
    /// Pointer action controlling chart pan/zoom and repaint.
    pub action: PointerAction,
    /// New active drawing tool if this event changed the tool.
    pub tool_changed_to: Option<DrawingTool>,
    /// Primary/last committed shape ID created or restored by this event.
    ///
    /// For multi-shape operations (batch duplicate, clone-on-drag, batch undo/redo),
    /// inspect [`Self::created_ids`] to receive every affected ID.
    pub created: Option<ShapeId>,
    /// Primary/last committed shape ID modified by this event.
    ///
    /// For multi-shape operations (multi-select drag, nudge, batch undo/redo),
    /// inspect [`Self::modified_ids`] to receive every affected ID.
    pub modified: Option<ShapeId>,
    /// Primary/last shape ID deleted or undone-from-add by this event.
    ///
    /// For multi-shape operations (multi-select delete, batch undo/redo),
    /// inspect [`Self::deleted_ids`] to receive every affected ID.
    pub deleted: Option<ShapeId>,
    /// All committed shape IDs created or restored by this event in operation order.
    pub created_ids: Vec<ShapeId>,
    /// All committed shape IDs modified by this event in operation order.
    pub modified_ids: Vec<ShapeId>,
    /// All shape IDs deleted or undone-from-add by this event in operation order.
    pub deleted_ids: Vec<ShapeId>,
    /// New primary selection state if `shapes.selected()` changed.
    pub selection_changed: Option<Option<ShapeId>>,
    /// Shape ID requesting inline text/price editing.
    pub text_edit_requested: Option<ShapeId>,
}

impl ShapeInteractionOutcome {
    /// Returns `true` when this event was handled (`action != PointerAction::Propagate`).
    #[must_use]
    pub fn handled(&self) -> bool {
        self.action != PointerAction::Propagate
    }
}

/// Interactive drawing tool mode managed by [`ShapesInteractionHelper`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DrawingTool {
    /// Select, drag handles/bodies, marquee multi-select, or `Shift+Click` quick measure.
    #[default]
    Select,
    /// 2-click straight trend segment.
    TrendLine,
    /// 2-click right-extending ray.
    Ray,
    /// 2-click bidirectionally extended line.
    ExtendedLine,
    /// 1-click infinite horizontal price line.
    HorizontalLine,
    /// 1-click right-extending horizontal ray.
    HorizontalRay,
    /// 1-click vertical timestamp line.
    VerticalLine,
    /// 1-click infinite horizontal + vertical cross line.
    CrossLine,
    /// 2-click axis-aligned rectangle.
    Rect,
    /// 2-click axis-aligned ellipse (hold `Shift` for circle).
    Ellipse,
    /// 3-click filled triangle.
    Triangle,
    /// 3-click parallel channel (base start, base end, parallel rail offset).
    ParallelChannel,
    /// 2-click Fibonacci retracement.
    FibRetracement,
    /// 3-click trend-based Fibonacci extension.
    FibExtension,
    /// 2-click price and date range measurement ruler.
    PriceDateRange,
    /// 2-click vertical price range ruler.
    PriceRange,
    /// 2-click horizontal date range ruler.
    DateRange,
    /// 2-click long risk/reward position box.
    LongPosition,
    /// 2-click short risk/reward position box.
    ShortPosition,
    /// 2-click directed arrow with a filled arrowhead at the second click.
    Arrow,
    /// Multi-click polygonal path.
    Polyline,
    /// 1-click cumulative Anchored VWAP line.
    AnchoredVwap,
    /// Freehand brush stroke (press-drag-release with RDP simplification).
    Brush,
    /// Freehand translucent highlighter stroke.
    Highlighter,
    /// 1-click anchored text callout box emitting `text_edit_requested`.
    TextCallout,
    /// 1-click eraser that deletes unlocked shapes on click (supports undo/redo).
    Eraser,
}

#[derive(Debug, Clone)]
enum PlacementStage {
    SecondAnchor {
        shape_id: ShapeId,
        tool: DrawingTool,
        start: ShapeAnchor,
    },
    ThirdAnchor {
        shape_id: ShapeId,
        tool: DrawingTool,
        start: ShapeAnchor,
        end: ShapeAnchor,
    },
    Polyline {
        shape_id: ShapeId,
        points: Vec<ShapeAnchor>,
        first_screen_px: Option<(f64, f64)>,
    },
    Brush {
        shape_id: ShapeId,
        points: Vec<ShapeAnchor>,
        screen_points: Vec<(f64, f64)>,
    },
}

impl PlacementStage {
    fn shape_id(&self) -> ShapeId {
        match self {
            Self::SecondAnchor { shape_id, .. }
            | Self::ThirdAnchor { shape_id, .. }
            | Self::Polyline { shape_id, .. }
            | Self::Brush { shape_id, .. } => *shape_id,
        }
    }
}

#[derive(Debug, Clone)]
enum ShapeCommand {
    Add {
        id: ShapeId,
        index: usize,
        entity: ShapeEntity,
    },
    Remove {
        id: ShapeId,
        index: usize,
        entity: ShapeEntity,
    },
    Modify {
        id: ShapeId,
        before: ShapeEntity,
        after: ShapeEntity,
    },
    Reorder {
        id: ShapeId,
        from_index: usize,
        to_index: usize,
    },
    Batch(Vec<ShapeCommand>),
}

fn nearest_bar_index(timestamp: i64, timestamps: &[i64]) -> usize {
    match timestamps.binary_search(&timestamp) {
        Ok(i) => i,
        Err(0) => 0,
        Err(i) if i >= timestamps.len() => timestamps.len() - 1,
        Err(i) => {
            let left_diff = timestamp.abs_diff(timestamps[i - 1]);
            let right_diff = timestamps[i].abs_diff(timestamp);
            if left_diff <= right_diff { i - 1 } else { i }
        }
    }
}

fn infer_bar_step_ms(store: &BarStore) -> Option<i64> {
    let ts = store.timestamps();
    if ts.len() < 2 {
        return None;
    }
    let mut best = i64::MAX;
    let start = ts.len().saturating_sub(17);
    for pair in ts[start..].windows(2) {
        let dt = pair[1].saturating_sub(pair[0]);
        if dt > 0 && dt < best {
            best = dt;
        }
    }
    (best < i64::MAX).then_some(best)
}

fn snap_timestamp_to_store(timestamp: i64, store: &BarStore) -> i64 {
    let timestamps = store.timestamps();
    if timestamps.is_empty() {
        return timestamp;
    }
    timestamps[nearest_bar_index(timestamp, timestamps)]
}

/// Computes an overflow-safe symmetric 1:2 default stop-loss anchor aligned to
/// `entry.timestamp`. Falls back to `entry.price` if the computed value is
/// non-finite.
pub(super) fn default_risk_reward_stop_loss(
    entry: ShapeAnchor,
    take_profit: ShapeAnchor,
) -> ShapeAnchor {
    let half_delta = take_profit.price * 0.5 - entry.price * 0.5;
    let candidate = entry.price - half_delta;
    let sl_price = if half_delta.is_finite() && candidate.is_finite() {
        candidate
    } else {
        entry.price
    };
    ShapeAnchor::new(entry.timestamp, sl_price)
}

/// Snaps `anchor` to the nearest bar timestamp in `store` and the closest of
/// that bar's OHLC prices (`open`, `high`, `low`, `close`).
#[must_use]
pub fn snap_anchor_to_store(anchor: ShapeAnchor, store: &BarStore) -> ShapeAnchor {
    snap_anchor_to_store_with_series(anchor, store, &[])
}

fn snap_anchor_to_store_with_series(
    anchor: ShapeAnchor,
    store: &BarStore,
    snap_series: &[&[Option<f64>]],
) -> ShapeAnchor {
    if store.is_empty() || !anchor.price.is_finite() {
        return anchor;
    }
    let timestamps = store.timestamps();
    let idx = nearest_bar_index(anchor.timestamp, timestamps);
    let bar_ts = timestamps[idx];
    let mut best_price = anchor.price;
    let mut best_dist = f64::INFINITY;
    for price in [
        store.opens()[idx],
        store.highs()[idx],
        store.lows()[idx],
        store.closes()[idx],
    ] {
        if price.is_finite() {
            let dist = (price - anchor.price).abs();
            if dist < best_dist {
                best_dist = dist;
                best_price = price;
            }
        }
    }
    for series in snap_series {
        if let Some(Some(price)) = series.get(idx)
            && price.is_finite()
        {
            let dist = (price - anchor.price).abs();
            if dist < best_dist {
                best_dist = dist;
                best_price = *price;
            }
        }
    }
    ShapeAnchor::new(bar_ts, best_price)
}

/// Snaps `anchor` to the nearest bar timestamp in `store` and the closest OHLC
/// price within `max_distance_px` vertical logical pixels according to
/// `price_to_y`.
#[must_use]
pub fn snap_anchor_to_store_weak(
    anchor: ShapeAnchor,
    store: &BarStore,
    max_distance_px: f64,
    price_to_y: impl Fn(f64) -> Option<f64>,
) -> ShapeAnchor {
    snap_anchor_to_store_weak_with_series(anchor, store, max_distance_px, &price_to_y, &[])
}

fn snap_anchor_to_store_weak_with_series(
    anchor: ShapeAnchor,
    store: &BarStore,
    max_distance_px: f64,
    price_to_y: &dyn Fn(f64) -> Option<f64>,
    snap_series: &[&[Option<f64>]],
) -> ShapeAnchor {
    if store.is_empty()
        || !anchor.price.is_finite()
        || !max_distance_px.is_finite()
        || max_distance_px <= 0.0
    {
        return anchor;
    }
    let Some(cursor_y) = price_to_y(anchor.price).filter(|y| y.is_finite()) else {
        return anchor;
    };
    let timestamps = store.timestamps();
    let idx = nearest_bar_index(anchor.timestamp, timestamps);
    let bar_ts = timestamps[idx];
    let mut best_price = None;
    let mut best_px_dist = f64::INFINITY;
    let mut consider = |price: f64| {
        if !price.is_finite() {
            return;
        }
        let Some(cand_y) = price_to_y(price).filter(|y| y.is_finite()) else {
            return;
        };
        let dist = (cand_y - cursor_y).abs();
        if dist <= max_distance_px && dist < best_px_dist {
            best_px_dist = dist;
            best_price = Some(price);
        }
    };
    for price in [
        store.opens()[idx],
        store.highs()[idx],
        store.lows()[idx],
        store.closes()[idx],
    ] {
        consider(price);
    }
    for series in snap_series {
        if let Some(Some(price)) = series.get(idx) {
            consider(*price);
        }
    }
    match best_price {
        Some(price) => ShapeAnchor::new(bar_ts, price),
        None => anchor,
    }
}

fn snap_anchor_to_bar(anchor: ShapeAnchor, bar: Bar) -> ShapeAnchor {
    if !anchor.price.is_finite() {
        return anchor;
    }
    let mut best_price = anchor.price;
    let mut best_dist = f64::INFINITY;
    for price in [bar.open, bar.high, bar.low, bar.close] {
        if price.is_finite() {
            let dist = (price - anchor.price).abs();
            if dist < best_dist {
                best_dist = dist;
                best_price = price;
            }
        }
    }
    ShapeAnchor::new(bar.timestamp, best_price)
}

fn snap_anchor_to_bar_weak(
    anchor: ShapeAnchor,
    bar: Bar,
    max_distance_px: f64,
    price_to_y: &dyn Fn(f64) -> Option<f64>,
) -> ShapeAnchor {
    if !anchor.price.is_finite() || !max_distance_px.is_finite() || max_distance_px <= 0.0 {
        return anchor;
    }
    let Some(cursor_y) = price_to_y(anchor.price).filter(|y| y.is_finite()) else {
        return anchor;
    };
    let mut best_price = None;
    let mut best_px_dist = f64::INFINITY;
    for price in [bar.open, bar.high, bar.low, bar.close] {
        if !price.is_finite() {
            continue;
        }
        let Some(cand_y) = price_to_y(price).filter(|y| y.is_finite()) else {
            continue;
        };
        let dist = (cand_y - cursor_y).abs();
        if dist <= max_distance_px && dist < best_px_dist {
            best_px_dist = dist;
            best_price = Some(price);
        }
    }
    match best_price {
        Some(price) => ShapeAnchor::new(bar.timestamp, price),
        None => anchor,
    }
}

fn maybe_snap_anchor(
    ts: i64,
    price: f64,
    store: Option<&BarStore>,
    fallback_bar: Option<Bar>,
    magnet_mode: MagnetMode,
    price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
    snap_series: &[&[Option<f64>]],
) -> ShapeAnchor {
    let raw = ShapeAnchor::new(ts, price);
    if let Some(store) = store {
        return match magnet_mode {
            MagnetMode::Off => raw,
            MagnetMode::Strong => snap_anchor_to_store_with_series(raw, store, snap_series),
            MagnetMode::Weak { max_distance_px } => {
                let Some(to_y) = price_to_y else {
                    return raw;
                };
                snap_anchor_to_store_weak_with_series(
                    raw,
                    store,
                    max_distance_px,
                    to_y,
                    snap_series,
                )
            }
        };
    }
    let Some(bar) = fallback_bar else {
        return raw;
    };
    match magnet_mode {
        MagnetMode::Off => raw,
        MagnetMode::Strong => snap_anchor_to_bar(raw, bar),
        MagnetMode::Weak { max_distance_px } => {
            let Some(to_y) = price_to_y else {
                return raw;
            };
            snap_anchor_to_bar_weak(raw, bar, max_distance_px, to_y)
        }
    }
}

fn targets_other_pane(event: &ChartPointerEvent, shapes: &ShapesPrimitive) -> bool {
    event.pane.is_some() && event.pane.as_ref() != Some(shapes.pane())
}

fn same_anchor(a: ShapeAnchor, b: ShapeAnchor) -> bool {
    a.timestamp == b.timestamp && (a.price - b.price).abs() <= 1e-12
}

#[derive(Debug, Clone)]
enum DragMode {
    Handle {
        shape_id: ShapeId,
        index: usize,
        initial_entity: ShapeEntity,
    },
    Body {
        origin_ts: i64,
        origin_price: f64,
        origin_screen: (f64, f64),
        initial_items: Vec<(ShapeId, ShapeEntity)>,
        /// When `true`, first drag movement clones `initial_items` and drags clones.
        clone_on_drag: bool,
        /// `true` once clones have been spawned for this drag.
        cloned_active: bool,
        /// Original selection before cloning so `Esc` can restore cleanly.
        pre_clone_selection: Vec<ShapeId>,
        /// When `true`, releasing without moving toggles `toggle_id` membership.
        toggle_on_click: Option<ShapeId>,
        moved: bool,
    },
    Marquee {
        start: (f64, f64),
        moved: bool,
    },
}

impl DragMode {
    fn targets_id(&self, id: ShapeId) -> bool {
        match self {
            Self::Handle { shape_id, .. } => *shape_id == id,
            Self::Body { initial_items, .. } => initial_items.iter().any(|(sid, _)| *sid == id),
            Self::Marquee { .. } => false,
        }
    }

    fn extract_initial(self, id: ShapeId) -> (Option<ShapeEntity>, Option<Self>) {
        match self {
            Self::Handle {
                shape_id,
                initial_entity,
                ..
            } if shape_id == id => (Some(initial_entity), None),
            Self::Body {
                origin_ts,
                origin_price,
                origin_screen,
                mut initial_items,
                clone_on_drag,
                cloned_active,
                pre_clone_selection,
                toggle_on_click,
                moved,
            } => {
                let pos = initial_items.iter().position(|(sid, _)| *sid == id);
                let extracted = pos.map(|i| initial_items.remove(i).1);
                let remaining = (!initial_items.is_empty()).then_some(Self::Body {
                    origin_ts,
                    origin_price,
                    origin_screen,
                    initial_items,
                    clone_on_drag,
                    cloned_active,
                    pre_clone_selection,
                    toggle_on_click,
                    moved,
                });
                (extracted, remaining)
            }
            other => (None, Some(other)),
        }
    }

    fn initial_entity_for(&self, id: ShapeId) -> Option<ShapeEntity> {
        match self {
            Self::Handle {
                shape_id,
                initial_entity,
                ..
            } if *shape_id == id => Some(initial_entity.clone()),
            Self::Body { initial_items, .. } => initial_items
                .iter()
                .find(|(sid, _)| *sid == id)
                .map(|(_, e)| e.clone()),
            _ => None,
        }
    }
}

/// Optional reusable interaction controller for [`ShapesPrimitive`].
#[derive(Debug, Clone)]
pub struct ShapesInteractionHelper {
    drag: Option<DragMode>,
    tool: DrawingTool,
    stay_in_drawing_mode: bool,
    magnet_mode: MagnetMode,
    snap_to_indicators: bool,
    nudge_price_step: Option<f64>,
    nudge_time_step_ms: Option<i64>,
    last_inferred_bar_step_ms: Option<i64>,
    default_callout_text: String,
    default_style: ShapeStyle,
    placement: Option<PlacementStage>,
    undo_stack: VecDeque<ShapeCommand>,
    redo_stack: VecDeque<ShapeCommand>,
}

impl Default for ShapesInteractionHelper {
    fn default() -> Self {
        Self {
            drag: None,
            tool: DrawingTool::Select,
            stay_in_drawing_mode: false,
            magnet_mode: MagnetMode::Off,
            snap_to_indicators: false,
            nudge_price_step: None,
            nudge_time_step_ms: None,
            last_inferred_bar_step_ms: None,
            default_callout_text: DEFAULT_CALLOUT_TEXT.to_owned(),
            default_style: ShapeStyle::default(),
            placement: None,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
        }
    }
}

impl ShapesInteractionHelper {
    /// Creates an idle shape interaction helper in [`DrawingTool::Select`] mode.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the preferred cursor override for `KLineChart::set_cursor_override`
    /// (`Some(CursorStyle::Crosshair)` when a drawing tool is armed, `None` in `Select`).
    #[must_use]
    pub fn desired_cursor(&self) -> Option<CursorStyle> {
        match self.tool {
            DrawingTool::Select => None,
            DrawingTool::Eraser => Some(CursorStyle::PointingHand),
            _ => Some(CursorStyle::Crosshair),
        }
    }

    /// Returns the active [`MagnetMode`].
    #[must_use]
    pub fn magnet_mode(&self) -> MagnetMode {
        self.magnet_mode
    }

    /// Atomically validates and sets the active [`MagnetMode`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if [`MagnetMode::Weak::max_distance_px`] is
    /// non-finite or `<= 0.0`, leaving the previous mode untouched.
    pub fn try_set_magnet_mode(&mut self, mode: MagnetMode) -> Result<(), OverlayError> {
        if let MagnetMode::Weak { max_distance_px } = mode {
            validate_finite("shapes.magnet.max_distance_px", max_distance_px)?;
            if max_distance_px <= 0.0 {
                return Err(OverlayError::InvalidPositiveValue {
                    field: "shapes.magnet.max_distance_px",
                    value: max_distance_px as f32,
                });
            }
        }
        self.magnet_mode = mode;
        Ok(())
    }

    /// Enables ([`MagnetMode::Strong`]) or disables ([`MagnetMode::Off`]) OHLC
    /// magnet snapping.
    pub fn set_magnet_enabled(&mut self, enabled: bool) {
        self.magnet_mode = if enabled {
            MagnetMode::Strong
        } else {
            MagnetMode::Off
        };
    }

    /// Returns whether OHLC magnet snapping is enabled (`Weak` or `Strong`).
    #[must_use]
    pub fn is_magnet_enabled(&self) -> bool {
        !matches!(self.magnet_mode, MagnetMode::Off)
    }

    /// Enables or disables snapping to overlay indicator values supplied via
    /// [`Self::handle_pointer_event_with_series`].
    pub fn set_snap_to_indicators(&mut self, enabled: bool) {
        self.snap_to_indicators = enabled;
    }

    /// Returns whether snapping to overlay indicator values is enabled.
    #[must_use]
    pub fn snap_to_indicators(&self) -> bool {
        self.snap_to_indicators
    }

    /// Returns the configured vertical arrow-key nudge step, if any.
    #[must_use]
    pub fn nudge_price_step(&self) -> Option<f64> {
        self.nudge_price_step
    }

    /// Atomically validates and sets the vertical arrow-key nudge step.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `step` is `Some` and non-finite or `<= 0.0`.
    pub fn try_set_nudge_price_step(&mut self, step: Option<f64>) -> Result<(), OverlayError> {
        if let Some(s) = step {
            validate_finite("shapes.nudge_price_step", s)?;
            if s <= 0.0 {
                return Err(OverlayError::InvalidPositiveValue {
                    field: "shapes.nudge_price_step",
                    value: s as f32,
                });
            }
        }
        self.nudge_price_step = step;
        Ok(())
    }

    /// Sets an explicit horizontal arrow-key nudge step in Unix milliseconds
    /// (`None` uses the latest inferred bar interval or `60_000` ms fallback).
    pub fn set_nudge_time_step_ms(&mut self, step_ms: Option<i64>) {
        self.nudge_time_step_ms = step_ms.filter(|&s| s > 0);
    }

    /// Returns the configured horizontal arrow-key nudge step in milliseconds.
    #[must_use]
    pub fn nudge_time_step_ms(&self) -> Option<i64> {
        self.nudge_time_step_ms
    }

    /// Returns the default text assigned to newly placed [`DrawingTool::TextCallout`] shapes.
    #[must_use]
    pub fn default_callout_text(&self) -> &str {
        &self.default_callout_text
    }

    /// Sets the default text assigned to newly placed [`DrawingTool::TextCallout`] shapes.
    pub fn set_default_callout_text(&mut self, text: impl Into<String>) {
        self.default_callout_text = text.into();
    }

    /// Returns `true` when at least one command can be undone.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` when at least one command can be redone.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Clears both undo and redo history stacks.
    pub fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Validates and appends `entity` to `shapes` and records an undoable addition.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `entity` is invalid.
    pub fn try_add_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        entity: ShapeEntity,
    ) -> Result<(ShapeId, ShapeInteractionOutcome), OverlayError> {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let id = shapes.try_add(entity.clone())?;
        let index = shapes
            .index_of(id)
            .unwrap_or(shapes.len().saturating_sub(1));
        self.record_command(ShapeCommand::Add { id, index, entity });
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            created: Some(id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Ok((id, outcome))
    }

    /// Atomically mutates an existing shape via `f` and records an undoable edit.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::ShapeNotFound`] if `id` is unknown, or a validation
    /// error if the mutated entity is invalid.
    pub fn try_mutate_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
        f: impl FnOnce(&mut ShapeEntity),
    ) -> Result<ShapeInteractionOutcome, OverlayError> {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let Some(before) = shapes.get(id).cloned() else {
            return shapes
                .try_mutate(id, f)
                .map(|()| ShapeInteractionOutcome::default());
        };
        if self.draft_shape_id() == Some(id) {
            shapes.try_mutate(id, f)?;
            return Ok(ShapeInteractionOutcome::default());
        }
        shapes.try_mutate(id, f)?;
        let Some(after) = shapes.get(id).cloned() else {
            return Ok(ShapeInteractionOutcome::default());
        };
        let drag_targeted_id = self.drag.as_ref().is_some_and(|d| d.targets_id(id));
        let mut outcome = if drag_targeted_id {
            let (extracted, remaining) = self
                .drag
                .take()
                .map(|d| d.extract_initial(id))
                .unwrap_or((None, None));
            self.drag = remaining;
            let effective_before = extracted.unwrap_or(before);
            let modified = if after != effective_before {
                self.record_command(ShapeCommand::Modify {
                    id,
                    before: effective_before,
                    after,
                });
                Some(id)
            } else {
                None
            };
            ShapeInteractionOutcome {
                action: PointerAction::Consume,
                modified,
                ..ShapeInteractionOutcome::default()
            }
        } else if after != before {
            self.record_command(ShapeCommand::Modify { id, before, after });
            ShapeInteractionOutcome {
                action: PointerAction::Consume,
                modified: Some(id),
                ..ShapeInteractionOutcome::default()
            }
        } else {
            return Ok(ShapeInteractionOutcome::default());
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Ok(outcome)
    }

    /// Removes `id` from `shapes` and records a Z-index-preserving undoable removal.
    pub fn remove_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<ShapeInteractionOutcome> {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        if self.draft_shape_id() == Some(id) {
            self.placement = None;
            shapes.remove(id);
            let mut outcome = ShapeInteractionOutcome {
                action: PointerAction::Consume,
                deleted: None,
                ..ShapeInteractionOutcome::default()
            };
            self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
            return Some(outcome);
        }
        let index = shapes.index_of(id)?;
        let initial_before_drag = if self.drag.as_ref().is_some_and(|d| d.targets_id(id)) {
            let (extracted, remaining) = self
                .drag
                .take()
                .map(|d| d.extract_initial(id))
                .unwrap_or((None, None));
            self.drag = remaining;
            extracted
        } else {
            None
        };
        let removed = shapes.remove(id)?;
        self.record_command(ShapeCommand::Remove {
            id,
            index,
            entity: initial_before_drag.unwrap_or(removed),
        });
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            deleted: Some(id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Some(outcome)
    }

    /// Clones an existing committed shape under a fresh [`ShapeId`] and records undo.
    pub fn duplicate_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<(ShapeId, ShapeInteractionOutcome)> {
        if self.draft_shape_id() == Some(id) {
            return None;
        }
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let new_id = shapes.duplicate(id)?;
        let index = shapes.index_of(new_id)?;
        let cloned = shapes.get(new_id)?.clone();
        self.record_command(ShapeCommand::Add {
            id: new_id,
            index,
            entity: cloned,
        });
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            created: Some(new_id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Some((new_id, outcome))
    }

    /// Brings `id` to the front of draw order and records an undoable reorder.
    pub fn bring_to_front_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<ShapeInteractionOutcome> {
        let (from_index, to_index) = shapes.bring_to_front(id)?;
        self.record_command(ShapeCommand::Reorder {
            id,
            from_index,
            to_index,
        });
        Some(ShapeInteractionOutcome {
            action: PointerAction::Consume,
            modified: Some(id),
            ..ShapeInteractionOutcome::default()
        })
    }

    /// Sends `id` to the back of draw order and records an undoable reorder.
    pub fn send_to_back_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<ShapeInteractionOutcome> {
        let (from_index, to_index) = shapes.send_to_back(id)?;
        self.record_command(ShapeCommand::Reorder {
            id,
            from_index,
            to_index,
        });
        Some(ShapeInteractionOutcome {
            action: PointerAction::Consume,
            modified: Some(id),
            ..ShapeInteractionOutcome::default()
        })
    }

    /// Moves `id` one slot forward in draw order and records an undoable reorder.
    pub fn move_forward_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<ShapeInteractionOutcome> {
        let (from_index, to_index) = shapes.move_forward(id)?;
        self.record_command(ShapeCommand::Reorder {
            id,
            from_index,
            to_index,
        });
        Some(ShapeInteractionOutcome {
            action: PointerAction::Consume,
            modified: Some(id),
            ..ShapeInteractionOutcome::default()
        })
    }

    /// Moves `id` one slot backward in draw order and records an undoable reorder.
    pub fn move_backward_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        id: ShapeId,
    ) -> Option<ShapeInteractionOutcome> {
        let (from_index, to_index) = shapes.move_backward(id)?;
        self.record_command(ShapeCommand::Reorder {
            id,
            from_index,
            to_index,
        });
        Some(ShapeInteractionOutcome {
            action: PointerAction::Consume,
            modified: Some(id),
            ..ShapeInteractionOutcome::default()
        })
    }

    /// Undoes the most recent committed shape mutation while preserving stable
    /// [`ShapeId`] references and exact Z-order.
    pub fn undo(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        self.undo_outcome_inner(shapes).handled()
    }

    fn apply_undo_cmd(
        &mut self,
        cmd: &ShapeCommand,
        shapes: &mut ShapesPrimitive,
        outcome: &mut ShapeInteractionOutcome,
    ) {
        match cmd {
            ShapeCommand::Add { id, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.targets_id(*id)) {
                    self.drag = None;
                }
                if shapes.remove(*id).is_some() {
                    outcome.deleted = Some(*id);
                    outcome.deleted_ids.push(*id);
                }
            }
            ShapeCommand::Remove { id, index, entity } => {
                shapes.restore_with_id_at(*id, *index, entity.clone());
                shapes.set_selected(Some(*id));
                outcome.created = Some(*id);
                outcome.created_ids.push(*id);
            }
            ShapeCommand::Modify { id, before, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.targets_id(*id)) {
                    self.drag = None;
                }
                if shapes.try_update(*id, before.clone()).is_ok() {
                    outcome.modified = Some(*id);
                    outcome.modified_ids.push(*id);
                }
            }
            ShapeCommand::Reorder { id, from_index, .. } => {
                if shapes.move_to_index(*id, *from_index) {
                    outcome.modified = Some(*id);
                    outcome.modified_ids.push(*id);
                }
            }
            ShapeCommand::Batch(cmds) => {
                let mut restored_ids = Vec::new();
                for sub in cmds.iter().rev() {
                    self.apply_undo_cmd(sub, shapes, outcome);
                    if let ShapeCommand::Remove { id, .. } = sub {
                        restored_ids.push(*id);
                    }
                }
                if !restored_ids.is_empty() {
                    restored_ids.reverse();
                    shapes.set_selected_ids(&restored_ids);
                }
            }
        }
    }

    fn apply_redo_cmd(
        &mut self,
        cmd: &ShapeCommand,
        shapes: &mut ShapesPrimitive,
        outcome: &mut ShapeInteractionOutcome,
    ) {
        match cmd {
            ShapeCommand::Add { id, index, entity } => {
                shapes.restore_with_id_at(*id, *index, entity.clone());
                shapes.set_selected(Some(*id));
                outcome.created = Some(*id);
                outcome.created_ids.push(*id);
            }
            ShapeCommand::Remove { id, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.targets_id(*id)) {
                    self.drag = None;
                }
                if shapes.remove(*id).is_some() {
                    outcome.deleted = Some(*id);
                    outcome.deleted_ids.push(*id);
                }
            }
            ShapeCommand::Modify { id, after, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.targets_id(*id)) {
                    self.drag = None;
                }
                if shapes.try_update(*id, after.clone()).is_ok() {
                    outcome.modified = Some(*id);
                    outcome.modified_ids.push(*id);
                }
            }
            ShapeCommand::Reorder { id, to_index, .. } => {
                if shapes.move_to_index(*id, *to_index) {
                    outcome.modified = Some(*id);
                    outcome.modified_ids.push(*id);
                }
            }
            ShapeCommand::Batch(cmds) => {
                let mut added_ids = Vec::new();
                for sub in cmds {
                    self.apply_redo_cmd(sub, shapes, outcome);
                    if let ShapeCommand::Add { id, .. } = sub {
                        added_ids.push(*id);
                    }
                }
                if !added_ids.is_empty() {
                    shapes.set_selected_ids(&added_ids);
                }
            }
        }
    }

    fn undo_outcome_inner(&mut self, shapes: &mut ShapesPrimitive) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        if self.is_placing() {
            return outcome;
        }
        let Some(cmd) = self.undo_stack.pop_back() else {
            return outcome;
        };
        self.apply_undo_cmd(&cmd, shapes, &mut outcome);
        self.redo_stack.push_back(cmd);
        outcome.action = PointerAction::Consume;
        outcome
    }

    /// Redoes the most recently undone shape mutation while preserving stable
    /// [`ShapeId`] references and exact Z-order.
    pub fn redo(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        self.redo_outcome_inner(shapes).handled()
    }

    fn redo_outcome_inner(&mut self, shapes: &mut ShapesPrimitive) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        if self.is_placing() {
            return outcome;
        }
        let Some(cmd) = self.redo_stack.pop_back() else {
            return outcome;
        };
        self.apply_redo_cmd(&cmd, shapes, &mut outcome);
        self.undo_stack.push_back(cmd);
        outcome.action = PointerAction::Consume;
        outcome
    }

    fn record_command(&mut self, cmd: ShapeCommand) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= MAX_HISTORY_LEN {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(cmd);
    }

    /// Returns the currently active [`DrawingTool`].
    #[must_use]
    pub fn tool(&self) -> DrawingTool {
        self.tool
    }

    /// Switches the active drawing tool, cleanly removing any unfinished draft
    /// shape and clearing any active drag.
    pub fn set_tool(&mut self, tool: DrawingTool, shapes: &mut ShapesPrimitive) {
        if let Some(stage) = self.placement.take() {
            shapes.remove(stage.shape_id());
        }
        if shapes.measure_overlay().is_some_and(|m| !m.pinned) {
            shapes.set_measure_overlay(None);
        }
        self.drag = None;
        self.tool = tool;
    }

    /// Returns whether the helper keeps the active drawing tool armed after committing.
    #[must_use]
    pub fn stay_in_drawing_mode(&self) -> bool {
        self.stay_in_drawing_mode
    }

    /// Configures whether committing a drawing keeps the tool active.
    pub fn set_stay_in_drawing_mode(&mut self, enabled: bool) {
        self.stay_in_drawing_mode = enabled;
    }

    /// Returns the default style applied to newly created shapes.
    #[must_use]
    pub fn default_style(&self) -> &ShapeStyle {
        &self.default_style
    }

    /// Atomically validates and replaces the default style applied to new shapes.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `style` is invalid.
    pub fn try_set_default_style(&mut self, style: ShapeStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.default_style = style;
        Ok(())
    }

    /// Returns `true` while a handle, body, or marquee drag is active.
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Returns `true` while a multi-click or freehand drawing placement is active.
    #[must_use]
    pub fn is_placing(&self) -> bool {
        self.placement.is_some()
    }

    /// Returns the draft [`ShapeId`] while a drawing is being placed.
    #[must_use]
    pub fn draft_shape_id(&self) -> Option<ShapeId> {
        self.placement.as_ref().map(PlacementStage::shape_id)
    }

    /// Cancels any active drag without rolling back already committed coordinates.
    pub fn cancel(&mut self) {
        self.drag = None;
    }

    /// Performs context-sensitive cancellation (typically bound to `Escape`):
    /// draft -> drag rollback (removing spawned clones) -> ephemeral measure ->
    /// marquee -> selection -> armed tool.
    pub fn cancel_active(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        if let Some(stage) = self.placement.take() {
            shapes.remove(stage.shape_id());
            self.tool = DrawingTool::Select;
            return true;
        }
        if let Some(drag) = self.drag.take() {
            match drag {
                DragMode::Handle {
                    shape_id,
                    initial_entity,
                    ..
                } => {
                    let _ = shapes.try_update(shape_id, initial_entity);
                }
                DragMode::Body {
                    initial_items,
                    cloned_active,
                    pre_clone_selection,
                    ..
                } => {
                    if cloned_active {
                        for (id, _) in initial_items {
                            shapes.remove(id);
                        }
                        shapes.set_selected_ids(&pre_clone_selection);
                    } else {
                        for (id, entity) in initial_items {
                            let _ = shapes.try_update(id, entity);
                        }
                    }
                }
                DragMode::Marquee { .. } => {
                    shapes.set_marquee(None);
                }
            }
            return true;
        }
        if shapes.measure_overlay().is_some() {
            shapes.set_measure_overlay(None);
            return true;
        }
        if shapes.marquee().is_some() {
            shapes.set_marquee(None);
            return true;
        }
        if shapes.selected().is_some() {
            shapes.clear_selection();
            return true;
        }
        if self.tool != DrawingTool::Select {
            self.tool = DrawingTool::Select;
            return true;
        }
        false
    }

    /// Processes a [`KeyDownEvent`] against `shapes`.
    pub fn handle_key_down(&mut self, event: &KeyDownEvent, shapes: &mut ShapesPrimitive) -> bool {
        self.handle_key_down_outcome(event, shapes).handled()
    }

    /// Processes a [`KeyDownEvent`] against `shapes` and returns a structured
    /// [`ShapeInteractionOutcome`].
    pub fn handle_key_down_outcome(
        &mut self,
        event: &KeyDownEvent,
        shapes: &mut ShapesPrimitive,
    ) -> ShapeInteractionOutcome {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let mut outcome =
            if (mods.platform || mods.control) && !mods.alt && key.eq_ignore_ascii_case("z") {
                if mods.shift {
                    self.redo_outcome_inner(shapes)
                } else {
                    self.undo_outcome_inner(shapes)
                }
            } else if mods.control && !mods.shift && !mods.alt && key.eq_ignore_ascii_case("y") {
                self.redo_outcome_inner(shapes)
            } else if (mods.platform || mods.control)
                && !mods.alt
                && !mods.shift
                && key.eq_ignore_ascii_case("d")
            {
                self.duplicate_selected(shapes)
            } else {
                match key {
                    "escape" => ShapeInteractionOutcome {
                        action: if self.cancel_active(shapes) {
                            PointerAction::Consume
                        } else {
                            PointerAction::Propagate
                        },
                        ..ShapeInteractionOutcome::default()
                    },
                    "enter" => {
                        let (handled, created) = self.commit_polyline_draft(shapes, false);
                        ShapeInteractionOutcome {
                            action: if handled {
                                PointerAction::Consume
                            } else {
                                PointerAction::Propagate
                            },
                            created,
                            ..ShapeInteractionOutcome::default()
                        }
                    }
                    "delete" | "backspace" => self.delete_selected(shapes),
                    "left" | "arrowleft" => self.nudge_selected(shapes, -1, 0),
                    "right" | "arrowright" => self.nudge_selected(shapes, 1, 0),
                    "up" | "arrowup" => self.nudge_selected(shapes, 0, 1),
                    "down" | "arrowdown" => self.nudge_selected(shapes, 0, -1),
                    _ => ShapeInteractionOutcome::default(),
                }
            };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        outcome
    }

    fn delete_selected(&mut self, shapes: &mut ShapesPrimitive) -> ShapeInteractionOutcome {
        let mut out = ShapeInteractionOutcome::default();
        if self.is_placing() {
            return out;
        }
        let ids: Vec<ShapeId> = shapes
            .selected_ids()
            .iter()
            .copied()
            .filter(|&id| {
                shapes.is_shape_effectively_visible(id) && shapes.get(id).is_some_and(|e| !e.locked)
            })
            .collect();
        if ids.is_empty() {
            return out;
        }
        let active_drag = if self
            .drag
            .as_ref()
            .is_some_and(|d| ids.iter().any(|&id| d.targets_id(id)))
        {
            self.drag.take()
        } else {
            None
        };
        let mut cmds = Vec::with_capacity(ids.len());
        let mut deleted_ids = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(index) = shapes.index_of(id) else {
                continue;
            };
            let initial_before_drag = active_drag.as_ref().and_then(|d| d.initial_entity_for(id));
            if let Some(removed) = shapes.remove(id) {
                let recorded = initial_before_drag.unwrap_or(removed);
                cmds.push(ShapeCommand::Remove {
                    id,
                    index,
                    entity: recorded,
                });
                deleted_ids.push(id);
            }
        }
        if !cmds.is_empty() {
            let cmd = if cmds.len() == 1 {
                cmds.pop().expect("len == 1")
            } else {
                ShapeCommand::Batch(cmds)
            };
            self.record_command(cmd);
            out.deleted = deleted_ids.last().copied();
            out.deleted_ids = deleted_ids;
            out.action = PointerAction::Consume;
        }
        out
    }

    fn duplicate_selected(&mut self, shapes: &mut ShapesPrimitive) -> ShapeInteractionOutcome {
        let mut out = ShapeInteractionOutcome::default();
        if self.is_placing() {
            return out;
        }
        let sources: Vec<ShapeId> = shapes
            .selected_ids()
            .iter()
            .copied()
            .filter(|&id| {
                shapes.is_shape_effectively_visible(id) && shapes.get(id).is_some_and(|e| !e.locked)
            })
            .collect();
        if sources.is_empty() {
            return out;
        }
        let dt = self
            .nudge_time_step_ms
            .or(self.last_inferred_bar_step_ms)
            .unwrap_or(DEFAULT_NUDGE_TIME_MS);
        let mut cmds = Vec::with_capacity(sources.len());
        let mut new_ids = Vec::with_capacity(sources.len());
        for src_id in sources {
            let Some(mut entity) = shapes.get(src_id).cloned() else {
                continue;
            };
            let dp = self.nudge_price_step.unwrap_or_else(|| {
                entity
                    .kind
                    .price_bounds()
                    .map(|(lo, hi)| ((hi - lo) * 0.05).max(DEFAULT_NUDGE_PRICE_STEP))
                    .unwrap_or(DEFAULT_NUDGE_PRICE_STEP)
            });
            apply_body_shift(&mut entity.kind, dt, dp);
            if let Ok(new_id) = shapes.try_add(entity.clone()) {
                let index = shapes
                    .index_of(new_id)
                    .unwrap_or(shapes.len().saturating_sub(1));
                cmds.push(ShapeCommand::Add {
                    id: new_id,
                    index,
                    entity,
                });
                new_ids.push(new_id);
            }
        }
        if !cmds.is_empty() {
            shapes.set_selected_ids(&new_ids);
            out.created = new_ids.last().copied();
            out.created_ids = new_ids;
            let cmd = if cmds.len() == 1 {
                cmds.pop().expect("len == 1")
            } else {
                ShapeCommand::Batch(cmds)
            };
            self.record_command(cmd);
            out.action = PointerAction::Consume;
        }
        out
    }

    fn nudge_selected(
        &mut self,
        shapes: &mut ShapesPrimitive,
        bars_dir: i64,
        price_dir: i64,
    ) -> ShapeInteractionOutcome {
        let mut out = ShapeInteractionOutcome::default();
        if self.is_placing() || self.is_dragging() {
            return out;
        }
        let ids: Vec<ShapeId> = shapes
            .selected_ids()
            .iter()
            .copied()
            .filter(|&id| {
                shapes.is_shape_effectively_visible(id) && shapes.get(id).is_some_and(|e| !e.locked)
            })
            .collect();
        if ids.is_empty() {
            return out;
        }
        let dt = bars_dir.saturating_mul(
            self.nudge_time_step_ms
                .or(self.last_inferred_bar_step_ms)
                .unwrap_or(DEFAULT_NUDGE_TIME_MS),
        );
        let dp = (price_dir as f64) * self.nudge_price_step.unwrap_or(DEFAULT_NUDGE_PRICE_STEP);
        let mut cmds = Vec::with_capacity(ids.len());
        let mut modified_ids = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(before) = shapes.get(id).cloned() else {
                continue;
            };
            let mut after = before.clone();
            apply_body_shift(&mut after.kind, dt, dp);
            if after != before && shapes.try_update(id, after.clone()).is_ok() {
                cmds.push(ShapeCommand::Modify { id, before, after });
                modified_ids.push(id);
            }
        }
        if !cmds.is_empty() {
            let cmd = if cmds.len() == 1 {
                cmds.pop().expect("len == 1")
            } else {
                ShapeCommand::Batch(cmds)
            };
            self.record_command(cmd);
            out.modified = modified_ids.last().copied();
            out.modified_ids = modified_ids;
            out.action = PointerAction::Consume;
        }
        out
    }

    fn finalize_outcome(
        &self,
        prev_tool: DrawingTool,
        prev_selected: Option<ShapeId>,
        shapes: &ShapesPrimitive,
        outcome: &mut ShapeInteractionOutcome,
    ) {
        if outcome.created_ids.is_empty()
            && let Some(id) = outcome.created
        {
            outcome.created_ids.push(id);
        }
        if outcome.modified_ids.is_empty()
            && let Some(id) = outcome.modified
        {
            outcome.modified_ids.push(id);
        }
        if outcome.deleted_ids.is_empty()
            && let Some(id) = outcome.deleted
        {
            outcome.deleted_ids.push(id);
        }
        if self.tool != prev_tool {
            outcome.tool_changed_to = Some(self.tool);
        }
        let next_selected = shapes.selected();
        if next_selected != prev_selected {
            outcome.selection_changed = Some(next_selected);
        }
    }

    fn commit_polyline_draft(
        &mut self,
        shapes: &mut ShapesPrimitive,
        close: bool,
    ) -> (bool, Option<ShapeId>) {
        let Some(PlacementStage::Polyline {
            shape_id, points, ..
        }) = self.placement.take()
        else {
            return (false, None);
        };
        if points.len() < 2 {
            shapes.remove(shape_id);
            self.tool = DrawingTool::Select;
            return (true, None);
        }
        if matches!(
            shapes.try_update_polyline_draft(shape_id, points),
            Err(OverlayError::ShapeNotFound { .. })
        ) {
            self.clear_stale_placement();
            return (false, None);
        }
        if close {
            let _ = shapes.try_mutate(shape_id, |entity| {
                if let ShapeKind::Polyline { closed, .. } = &mut entity.kind {
                    *closed = true;
                }
            });
        }
        let created = if let Some(final_entity) = shapes.get(shape_id).cloned() {
            let index = shapes
                .index_of(shape_id)
                .unwrap_or(shapes.len().saturating_sub(1));
            self.record_command(ShapeCommand::Add {
                id: shape_id,
                index,
                entity: final_entity,
            });
            Some(shape_id)
        } else {
            None
        };
        self.finish_commit();
        (true, created)
    }

    fn commit_brush_draft(&mut self, shapes: &mut ShapesPrimitive) -> Option<ShapeId> {
        let Some(PlacementStage::Brush {
            shape_id,
            points,
            screen_points,
        }) = self.placement.take()
        else {
            return None;
        };
        if points.len() < 2 {
            shapes.remove(shape_id);
            self.finish_commit();
            return None;
        }
        let indices = rdp_simplify_indices(&screen_points, BRUSH_RDP_EPSILON_PX);
        let simplified: Vec<ShapeAnchor> = indices.into_iter().map(|i| points[i]).collect();
        if simplified.len() < 2
            || shapes
                .try_update_polyline_draft(shape_id, simplified)
                .is_err()
        {
            shapes.remove(shape_id);
            self.finish_commit();
            return None;
        }
        let created = shapes.get(shape_id).cloned().map(|entity| {
            let index = shapes
                .index_of(shape_id)
                .unwrap_or(shapes.len().saturating_sub(1));
            self.record_command(ShapeCommand::Add {
                id: shape_id,
                index,
                entity,
            });
            shape_id
        });
        self.finish_commit();
        created
    }

    /// Processes a [`ChartPointerEvent`] against `shapes` and returns the [`PointerAction`].
    pub fn handle_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
    ) -> PointerAction {
        self.handle_pointer_event_with_series(event, shapes, None, None, &[])
            .action
    }

    /// Processes a [`ChartPointerEvent`] against `shapes`, snapping to OHLC bars in `store`.
    pub fn handle_pointer_event_with_store(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: &BarStore,
    ) -> PointerAction {
        self.handle_pointer_event_with_series(event, shapes, Some(store), None, &[])
            .action
    }

    /// Processes a [`ChartPointerEvent`] against `shapes` with optional OHLC snapping.
    pub fn handle_pointer_event_outcome(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
    ) -> ShapeInteractionOutcome {
        self.handle_pointer_event_with_series(event, shapes, store, price_to_y, &[])
    }

    /// Processes a [`ChartPointerEvent`] against `shapes`, supporting optional
    /// OHLC + indicator-series magnet snapping (`snap_series` is consulted when
    /// [`Self::snap_to_indicators`] is `true`), `Cmd/Ctrl` temporary magnet
    /// toggle, hover halos, `Shift+Click` quick measure, marquee selection,
    /// clone-on-drag, and freehand brush simplification.
    pub fn handle_pointer_event_with_series(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
        snap_series: &[&[Option<f64>]],
    ) -> ShapeInteractionOutcome {
        if let Some(step) = store
            .and_then(infer_bar_step_ms)
            .or_else(|| event.inferred_bar_step_ms())
        {
            self.last_inferred_bar_step_ms = Some(step);
        }
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();

        // Cmd/Ctrl temporarily toggles magnet directly inside the helper whenever
        // OHLC bar data is available (either via explicit `store` or `event.nearest_bar()`).
        let cmd_ctrl = event.modifiers.control || event.modifiers.platform;
        let has_ohlc = store.is_some() || event.nearest_bar().is_some();
        let effective_magnet = if cmd_ctrl && has_ohlc {
            match self.magnet_mode {
                MagnetMode::Off => MagnetMode::Strong,
                MagnetMode::Weak { .. } | MagnetMode::Strong => MagnetMode::Off,
            }
        } else {
            self.magnet_mode
        };
        let active_series: &[&[Option<f64>]] = if self.snap_to_indicators {
            snap_series
        } else {
            &[]
        };

        let event_price_to_y = |p: f64| event.value_to_y(p);
        let effective_price_to_y: Option<&dyn Fn(f64) -> Option<f64>> = price_to_y.or_else(|| {
            (matches!(effective_magnet, MagnetMode::Weak { .. })
                && event.region != ChartHitRegion::LeftValueAxis)
                .then_some(&event_price_to_y as &dyn Fn(f64) -> Option<f64>)
        });

        let mut outcome = if self.tool != DrawingTool::Select || self.placement.is_some() {
            self.handle_drawing_pointer_event(
                event,
                shapes,
                store,
                effective_magnet,
                effective_price_to_y,
                active_series,
            )
        } else {
            self.handle_select_pointer_event(
                event,
                shapes,
                store,
                effective_magnet,
                effective_price_to_y,
                active_series,
            )
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        outcome
    }

    fn handle_select_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        magnet_mode: MagnetMode,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
        snap_series: &[&[Option<f64>]],
    ) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        let wx = f32::from(event.window_position.x) as f64;
        let wy = f32::from(event.window_position.y) as f64;

        match event.kind {
            PointerEventKind::Leave => {
                if shapes.set_hovered(None) {
                    outcome.action = PointerAction::PropagateAndRepaint;
                }
            }
            PointerEventKind::DoubleClick => {
                if targets_other_pane(event, shapes) {
                    return outcome;
                }
                let parsed = event.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                if let Some(ShapeHit::Body(shape_id)) = parsed
                    && shapes.is_shape_effectively_visible(shape_id)
                    && let Some(before) = shapes.get(shape_id).cloned()
                    && !before.locked
                {
                    if let ShapeKind::Polyline { ref points, closed } = before.kind
                        && let (Some(ts), Some(price)) =
                            (event.timestamp, event.value.filter(|v| v.is_finite()))
                        && points.len() < MAX_POLYLINE_POINTS
                        && let Some(insert_idx) =
                            find_polyline_insert_index(points, closed, (wx, wy), event)
                    {
                        let mut after = before.clone();
                        if let ShapeKind::Polyline { points: dst, .. } = &mut after.kind {
                            let idx = insert_idx.min(dst.len());
                            dst.insert(idx, ShapeAnchor::new(ts, price));
                        }
                        if shapes.try_update(shape_id, after.clone()).is_ok() {
                            self.record_command(ShapeCommand::Modify {
                                id: shape_id,
                                before,
                                after,
                            });
                            outcome.action = PointerAction::Consume;
                            outcome.modified = Some(shape_id);
                            return outcome;
                        }
                    }
                    outcome.action = PointerAction::Consume;
                    outcome.text_edit_requested = Some(shape_id);
                }
            }
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                if targets_other_pane(event, shapes) {
                    return outcome;
                }
                // Ephemeral quick-measure point 2 pinning.
                if let Some(mut m) = shapes.measure_overlay()
                    && !m.pinned
                {
                    if let (Some(ts), Some(price)) =
                        (event.timestamp, event.value.filter(|v| v.is_finite()))
                    {
                        m.end = maybe_snap_anchor(
                            ts,
                            price,
                            store,
                            event.nearest_bar(),
                            magnet_mode,
                            price_to_y,
                            snap_series,
                        );
                    }
                    m.pinned = true;
                    shapes.set_measure_overlay(Some(m));
                    outcome.action = PointerAction::Consume;
                    return outcome;
                }
                // Clicking without Shift clears a pinned quick-measure ruler without touching Undo.
                let mut cleared_measure = false;
                if shapes.measure_overlay().is_some_and(|m| m.pinned) && !event.modifiers.shift {
                    shapes.set_measure_overlay(None);
                    cleared_measure = true;
                }

                let parsed = event.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                let cmd_ctrl = event.modifiers.control || event.modifiers.platform;
                let alt = event.modifiers.alt;

                // Start ephemeral Shift+Click quick measure on empty space.
                if parsed.is_none()
                    && event.modifiers.shift
                    && !cmd_ctrl
                    && event.pane.as_ref() == Some(shapes.pane())
                    && let (Some(ts), Some(price)) =
                        (event.timestamp, event.value.filter(|v| v.is_finite()))
                {
                    let anchor = maybe_snap_anchor(
                        ts,
                        price,
                        store,
                        event.nearest_bar(),
                        magnet_mode,
                        price_to_y,
                        snap_series,
                    );
                    shapes.set_measure_overlay(Some(MeasureOverlay::new(anchor, anchor, false)));
                    outcome.action = PointerAction::Consume;
                    return outcome;
                }

                outcome.action = match parsed {
                    Some(ShapeHit::Handle { shape_id, index }) => {
                        // Alt+Click deletes a vertex on Polyline when > 2 vertices remain.
                        if alt
                            && let Some(before) = shapes.get(shape_id).cloned()
                            && !before.locked
                            && let ShapeKind::Polyline { ref points, .. } = before.kind
                            && points.len() > 2
                            && index < points.len()
                        {
                            let mut after = before.clone();
                            if let ShapeKind::Polyline { points: dst, .. } = &mut after.kind {
                                dst.remove(index);
                            }
                            if shapes.try_update(shape_id, after.clone()).is_ok() {
                                self.record_command(ShapeCommand::Modify {
                                    id: shape_id,
                                    before,
                                    after,
                                });
                                outcome.modified = Some(shape_id);
                                outcome.action = PointerAction::Consume;
                                return outcome;
                            }
                        }
                        if cmd_ctrl {
                            shapes.toggle_selected(shape_id);
                            PointerAction::Consume
                        } else {
                            shapes.set_selected(Some(shape_id));
                            if let Some(entity) = shapes.get(shape_id).cloned()
                                && !entity.locked
                            {
                                self.drag = Some(DragMode::Handle {
                                    shape_id,
                                    index,
                                    initial_entity: entity,
                                });
                                PointerAction::Consume
                            } else {
                                PointerAction::PropagateAndRepaint
                            }
                        }
                    }
                    Some(ShapeHit::Body(shape_id)) => {
                        let already_selected = shapes.is_selected(shape_id);
                        if cmd_ctrl && !already_selected {
                            shapes.toggle_selected(shape_id);
                            PointerAction::Consume
                        } else {
                            if !already_selected && !cmd_ctrl {
                                shapes.set_selected(Some(shape_id));
                            }
                            let should_clone = alt || (cmd_ctrl && already_selected);
                            let toggle_on_click =
                                (cmd_ctrl && already_selected).then_some(shape_id);
                            if event.pane.as_ref() == Some(shapes.pane())
                                && let (Some(ts), Some(price)) =
                                    (event.timestamp, event.value.filter(|v| v.is_finite()))
                            {
                                let drag_ids: Vec<ShapeId> = if shapes.is_selected(shape_id) {
                                    shapes.selected_ids().to_vec()
                                } else {
                                    vec![shape_id]
                                };
                                let initial_items: Vec<(ShapeId, ShapeEntity)> = drag_ids
                                    .into_iter()
                                    .filter_map(|id| {
                                        let e = shapes.get(id)?.clone();
                                        (!e.locked).then_some((id, e))
                                    })
                                    .collect();
                                if !initial_items.is_empty() {
                                    let pre_clone_selection = shapes.selected_ids().to_vec();
                                    self.drag = Some(DragMode::Body {
                                        origin_ts: ts,
                                        origin_price: price,
                                        origin_screen: (wx, wy),
                                        initial_items,
                                        clone_on_drag: should_clone,
                                        cloned_active: false,
                                        pre_clone_selection,
                                        toggle_on_click,
                                        moved: false,
                                    });
                                    PointerAction::Consume
                                } else if let Some(tid) = toggle_on_click {
                                    shapes.toggle_selected(tid);
                                    PointerAction::Consume
                                } else {
                                    PointerAction::PropagateAndRepaint
                                }
                            } else if let Some(tid) = toggle_on_click {
                                shapes.toggle_selected(tid);
                                PointerAction::Consume
                            } else {
                                PointerAction::PropagateAndRepaint
                            }
                        }
                    }
                    None => {
                        if cmd_ctrl && event.pane.as_ref() == Some(shapes.pane()) {
                            self.drag = Some(DragMode::Marquee {
                                start: (wx, wy),
                                moved: false,
                            });
                            PointerAction::Consume
                        } else if shapes.selected().is_some() {
                            shapes.clear_selection();
                            PointerAction::PropagateAndRepaint
                        } else if cleared_measure {
                            PointerAction::PropagateAndRepaint
                        } else {
                            PointerAction::Propagate
                        }
                    }
                };
            }
            PointerEventKind::Move => {
                // Live preview for active unpinned quick measure overlay.
                if let Some(mut m) = shapes.measure_overlay()
                    && !m.pinned
                {
                    if event.pane.as_ref() == Some(shapes.pane())
                        && let (Some(ts), Some(price)) =
                            (event.timestamp, event.value.filter(|v| v.is_finite()))
                    {
                        m.end = maybe_snap_anchor(
                            ts,
                            price,
                            store,
                            event.nearest_bar(),
                            magnet_mode,
                            price_to_y,
                            snap_series,
                        );
                        shapes.set_measure_overlay(Some(m));
                    }
                    outcome.action = PointerAction::PropagateAndRepaint;
                    return outcome;
                }

                // Update hover state when idle.
                if self.drag.is_none() {
                    let next_hover = if targets_other_pane(event, shapes) {
                        None
                    } else {
                        event.hit.as_ref().and_then(|(_, hit)| {
                            let sh = ShapeHit::parse(hit)?;
                            let id = match sh {
                                ShapeHit::Body(id) | ShapeHit::Handle { shape_id: id, .. } => id,
                            };
                            Some((id, sh))
                        })
                    };
                    if shapes.set_hovered(next_hover) {
                        outcome.action = PointerAction::PropagateAndRepaint;
                    }
                    return outcome;
                }

                if let Some(DragMode::Marquee { start, moved }) = self.drag.as_mut() {
                    if (wx - start.0).hypot(wy - start.1) >= MIN_MARQUEE_DRAG_PX {
                        *moved = true;
                        shapes.set_marquee(Some(MarqueeSelection::new(*start, (wx, wy))));
                    }
                    outcome.action = PointerAction::Consume;
                    return outcome;
                }

                if event.pane.as_ref() != Some(shapes.pane()) {
                    outcome.action = PointerAction::Consume;
                    return outcome;
                }
                let (Some(ts), Some(price)) =
                    (event.timestamp, event.value.filter(|v| v.is_finite()))
                else {
                    outcome.action = PointerAction::Consume;
                    return outcome;
                };
                let shift = event.modifiers.shift;
                let drag = self.drag.take().expect("checked Some above");
                match drag {
                    DragMode::Handle {
                        shape_id,
                        index,
                        initial_entity,
                    } => {
                        let snapped = maybe_snap_anchor(
                            ts,
                            price,
                            store,
                            event.nearest_bar(),
                            magnet_mode,
                            price_to_y,
                            snap_series,
                        );
                        let mut updated = initial_entity.clone();
                        apply_handle_drag_with_event(
                            &mut updated.kind,
                            index,
                            snapped,
                            event,
                            shift,
                        );
                        if !matches!(
                            shapes.try_update(shape_id, updated),
                            Err(OverlayError::ShapeNotFound { .. })
                        ) {
                            self.drag = Some(DragMode::Handle {
                                shape_id,
                                index,
                                initial_entity,
                            });
                            outcome.action = PointerAction::Consume;
                        }
                    }
                    DragMode::Body {
                        origin_ts,
                        origin_price,
                        origin_screen,
                        mut initial_items,
                        clone_on_drag,
                        mut cloned_active,
                        pre_clone_selection,
                        toggle_on_click,
                        mut moved,
                    } => {
                        let dist = (wx - origin_screen.0).hypot(wy - origin_screen.1);
                        let domain_moved = ts != origin_ts || (price - origin_price).abs() > 1e-12;
                        let past_threshold = if clone_on_drag || toggle_on_click.is_some() {
                            dist >= MIN_MARQUEE_DRAG_PX
                        } else {
                            dist >= 1e-3 || domain_moved
                        };
                        if !moved && !past_threshold {
                            self.drag = Some(DragMode::Body {
                                origin_ts,
                                origin_price,
                                origin_screen,
                                initial_items,
                                clone_on_drag,
                                cloned_active,
                                pre_clone_selection,
                                toggle_on_click,
                                moved,
                            });
                            outcome.action = PointerAction::Consume;
                            return outcome;
                        }
                        moved = true;
                        if clone_on_drag && !cloned_active {
                            let mut cloned_items = Vec::with_capacity(initial_items.len());
                            let mut cloned_ids = Vec::with_capacity(initial_items.len());
                            for (_, orig) in &initial_items {
                                if let Ok(new_id) = shapes.try_add(orig.clone()) {
                                    cloned_items.push((new_id, orig.clone()));
                                    cloned_ids.push(new_id);
                                }
                            }
                            if !cloned_items.is_empty() {
                                shapes.set_selected_ids(&cloned_ids);
                                initial_items = cloned_items;
                                cloned_active = true;
                            }
                        }
                        let (dt, dp) = constrain_body_delta_with_shift(
                            origin_ts,
                            origin_price,
                            ts,
                            price,
                            event,
                            shift,
                        );
                        let mut alive = Vec::with_capacity(initial_items.len());
                        for (sid, initial) in initial_items {
                            let mut updated = initial.clone();
                            apply_body_shift(&mut updated.kind, dt, dp);
                            if !matches!(
                                shapes.try_update(sid, updated),
                                Err(OverlayError::ShapeNotFound { .. })
                            ) {
                                alive.push((sid, initial));
                            }
                        }
                        if !alive.is_empty() {
                            self.drag = Some(DragMode::Body {
                                origin_ts,
                                origin_price,
                                origin_screen,
                                initial_items: alive,
                                clone_on_drag,
                                cloned_active,
                                pre_clone_selection,
                                toggle_on_click,
                                moved,
                            });
                            outcome.action = PointerAction::Consume;
                        }
                    }
                    DragMode::Marquee { .. } => unreachable!(),
                }
            }
            PointerEventKind::Up => {
                if let Some(drag) = self.drag.take() {
                    match drag {
                        DragMode::Handle {
                            shape_id,
                            initial_entity,
                            ..
                        } => {
                            if let Some(after) = shapes.get(shape_id).cloned()
                                && after != initial_entity
                            {
                                self.record_command(ShapeCommand::Modify {
                                    id: shape_id,
                                    before: initial_entity,
                                    after,
                                });
                                outcome.modified = Some(shape_id);
                            }
                            outcome.action = PointerAction::Consume;
                        }
                        DragMode::Body {
                            initial_items,
                            cloned_active,
                            toggle_on_click,
                            moved,
                            ..
                        } => {
                            if !moved && let Some(tid) = toggle_on_click {
                                shapes.toggle_selected(tid);
                            } else if cloned_active {
                                let mut cmds = Vec::with_capacity(initial_items.len());
                                let mut created_ids = Vec::with_capacity(initial_items.len());
                                for (id, _) in initial_items {
                                    if let Some(entity) = shapes.get(id).cloned() {
                                        let index = shapes
                                            .index_of(id)
                                            .unwrap_or(shapes.len().saturating_sub(1));
                                        cmds.push(ShapeCommand::Add { id, index, entity });
                                        created_ids.push(id);
                                    }
                                }
                                if !cmds.is_empty() {
                                    let cmd = if cmds.len() == 1 {
                                        cmds.pop().expect("len == 1")
                                    } else {
                                        ShapeCommand::Batch(cmds)
                                    };
                                    self.record_command(cmd);
                                    outcome.created = created_ids.last().copied();
                                    outcome.created_ids = created_ids;
                                }
                            } else {
                                let mut cmds = Vec::with_capacity(initial_items.len());
                                let mut modified_ids = Vec::with_capacity(initial_items.len());
                                for (id, before) in initial_items {
                                    if let Some(after) = shapes.get(id).cloned()
                                        && after != before
                                    {
                                        cmds.push(ShapeCommand::Modify { id, before, after });
                                        modified_ids.push(id);
                                    }
                                }
                                if !cmds.is_empty() {
                                    let cmd = if cmds.len() == 1 {
                                        cmds.pop().expect("len == 1")
                                    } else {
                                        ShapeCommand::Batch(cmds)
                                    };
                                    self.record_command(cmd);
                                    outcome.modified = modified_ids.last().copied();
                                    outcome.modified_ids = modified_ids;
                                }
                            }
                            outcome.action = PointerAction::Consume;
                        }
                        DragMode::Marquee { start, moved } => {
                            shapes.set_marquee(None);
                            if moved {
                                let marquee = MarqueeSelection::new(start, (wx, wy));
                                // Pass huge bounds so infinite lines are not falsely enclosed inside the marquee box.
                                shapes.select_in_marquee(
                                    marquee,
                                    (-1e9, -1e9, 1e9, 1e9),
                                    |ts| event.time_to_x(ts),
                                    |val| event.value_to_y(val),
                                    store,
                                );
                            }
                            outcome.action = PointerAction::Consume;
                        }
                    }
                }
            }
            _ => {}
        }
        outcome
    }

    fn finish_commit(&mut self) {
        self.placement = None;
        if !self.stay_in_drawing_mode {
            self.tool = DrawingTool::Select;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_drawing_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        magnet_mode: MagnetMode,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
        snap_series: &[&[Option<f64>]],
    ) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        let wx = f32::from(event.window_position.x) as f64;
        let wy = f32::from(event.window_position.y) as f64;

        match event.kind {
            PointerEventKind::ContextMenu if self.placement.is_some() => {
                if let Some(stage) = self.placement.take() {
                    shapes.remove(stage.shape_id());
                }
                self.tool = DrawingTool::Select;
                outcome.action = PointerAction::Consume;
            }
            PointerEventKind::DoubleClick
                if matches!(self.placement, Some(PlacementStage::Polyline { .. })) =>
            {
                let (handled, created) = self.commit_polyline_draft(shapes, false);
                if handled {
                    outcome.action = PointerAction::Consume;
                    outcome.created = created;
                }
            }
            PointerEventKind::Up => {
                if matches!(self.placement, Some(PlacementStage::Brush { .. })) {
                    outcome.created = self.commit_brush_draft(shapes);
                    outcome.action = PointerAction::Consume;
                } else if self.placement.is_some() {
                    outcome.action = PointerAction::Consume;
                }
            }
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                let in_pane = event.pane.as_ref() == Some(shapes.pane());
                let valid_coords = event.timestamp.zip(event.value.filter(|v| v.is_finite()));
                let Some(stage) = self.placement.clone() else {
                    let tool = self.tool;
                    if tool == DrawingTool::Eraser {
                        if targets_other_pane(event, shapes) {
                            return outcome;
                        }
                        let target = event
                            .hit
                            .as_ref()
                            .and_then(|(_, hit)| match ShapeHit::parse(hit)? {
                                ShapeHit::Body(id) | ShapeHit::Handle { shape_id: id, .. } => {
                                    Some(id)
                                }
                            });
                        if let Some(id) = target
                            && shapes.is_shape_effectively_visible(id)
                            && shapes.get(id).is_some_and(|entity| !entity.locked)
                            && let Some(index) = shapes.index_of(id)
                            && let Some(removed) = shapes.remove(id)
                        {
                            self.record_command(ShapeCommand::Remove {
                                id,
                                index,
                                entity: removed,
                            });
                            self.finish_commit();
                            outcome.action = PointerAction::Consume;
                            outcome.deleted = Some(id);
                        }
                        return outcome;
                    }
                    if !in_pane {
                        return outcome;
                    }
                    if matches!(
                        tool,
                        DrawingTool::HorizontalLine
                            | DrawingTool::VerticalLine
                            | DrawingTool::HorizontalRay
                            | DrawingTool::CrossLine
                            | DrawingTool::AnchoredVwap
                            | DrawingTool::TextCallout
                    ) {
                        let kind = match tool {
                            DrawingTool::HorizontalLine => {
                                let Some(price) = event.value.filter(|v| v.is_finite()) else {
                                    return outcome;
                                };
                                let final_price = if let Some(ts) = event.timestamp {
                                    maybe_snap_anchor(
                                        ts,
                                        price,
                                        store,
                                        event.nearest_bar(),
                                        magnet_mode,
                                        price_to_y,
                                        snap_series,
                                    )
                                    .price
                                } else {
                                    price
                                };
                                ShapeKind::HorizontalLine { price: final_price }
                            }
                            DrawingTool::VerticalLine => {
                                let Some(timestamp) = event.timestamp else {
                                    return outcome;
                                };
                                let final_ts = if magnet_mode == MagnetMode::Strong {
                                    if let Some(store) = store {
                                        snap_timestamp_to_store(timestamp, store)
                                    } else if let Some(bar) = event.nearest_bar() {
                                        bar.timestamp
                                    } else {
                                        timestamp
                                    }
                                } else {
                                    timestamp
                                };
                                ShapeKind::VerticalLine {
                                    timestamp: final_ts,
                                }
                            }
                            DrawingTool::AnchoredVwap => {
                                let Some(timestamp) = event.timestamp else {
                                    return outcome;
                                };
                                let final_ts = if let Some(store) = store {
                                    snap_timestamp_to_store(timestamp, store)
                                } else if let Some(bar) = event.nearest_bar() {
                                    bar.timestamp
                                } else {
                                    timestamp
                                };
                                ShapeKind::anchored_vwap(final_ts)
                            }
                            DrawingTool::HorizontalRay => {
                                let Some((ts, price)) = valid_coords else {
                                    return outcome;
                                };
                                ShapeKind::HorizontalRay {
                                    anchor: maybe_snap_anchor(
                                        ts,
                                        price,
                                        store,
                                        event.nearest_bar(),
                                        magnet_mode,
                                        price_to_y,
                                        snap_series,
                                    ),
                                }
                            }
                            DrawingTool::CrossLine => {
                                let Some((ts, price)) = valid_coords else {
                                    return outcome;
                                };
                                ShapeKind::CrossLine {
                                    anchor: maybe_snap_anchor(
                                        ts,
                                        price,
                                        store,
                                        event.nearest_bar(),
                                        magnet_mode,
                                        price_to_y,
                                        snap_series,
                                    ),
                                }
                            }
                            DrawingTool::TextCallout => {
                                let Some((ts, price)) = valid_coords else {
                                    return outcome;
                                };
                                ShapeKind::TextCallout {
                                    anchor: maybe_snap_anchor(
                                        ts,
                                        price,
                                        store,
                                        event.nearest_bar(),
                                        magnet_mode,
                                        price_to_y,
                                        snap_series,
                                    ),
                                    text: self.default_callout_text.clone(),
                                    fill_color: None,
                                    leader: None,
                                }
                            }
                            _ => unreachable!(),
                        };
                        let request_edit = tool == DrawingTool::TextCallout;
                        return self.commit_one_click(kind, request_edit, shapes);
                    }
                    if tool == DrawingTool::Select {
                        return outcome;
                    }
                    let Some((ts, price)) = valid_coords else {
                        return outcome;
                    };
                    let start = maybe_snap_anchor(
                        ts,
                        price,
                        store,
                        event.nearest_bar(),
                        magnet_mode,
                        price_to_y,
                        snap_series,
                    );
                    let mut entity = ShapeEntity::new(draft_kind(tool, start, start, 0.0, start));
                    entity.style = self.default_style.clone();
                    if let Ok(shape_id) = shapes.try_add_selected(entity) {
                        self.placement = Some(match tool {
                            DrawingTool::Polyline => PlacementStage::Polyline {
                                shape_id,
                                points: vec![start],
                                first_screen_px: Some((wx, wy)),
                            },
                            DrawingTool::Brush | DrawingTool::Highlighter => {
                                PlacementStage::Brush {
                                    shape_id,
                                    points: vec![start],
                                    screen_points: vec![(wx, wy)],
                                }
                            }
                            _ => PlacementStage::SecondAnchor {
                                shape_id,
                                tool,
                                start,
                            },
                        });
                        outcome.action = PointerAction::Consume;
                    }
                    return outcome;
                };

                if !in_pane {
                    outcome.action = PointerAction::Consume;
                    return outcome;
                }
                let Some((ts, price)) = valid_coords else {
                    outcome.action = PointerAction::Consume;
                    return outcome;
                };
                let snapped = maybe_snap_anchor(
                    ts,
                    price,
                    store,
                    event.nearest_bar(),
                    magnet_mode,
                    price_to_y,
                    snap_series,
                );
                match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool,
                        start,
                    } => {
                        let end = constrain_tool_anchor(
                            tool,
                            start,
                            snapped,
                            event,
                            event.modifiers.shift,
                        );
                        if matches!(
                            shapes.try_update_draft_geometry(shape_id, start, end, 0.0, end),
                            Err(OverlayError::ShapeNotFound { .. })
                        ) {
                            self.clear_stale_placement();
                            return outcome;
                        }
                        if matches!(
                            tool,
                            DrawingTool::ParallelChannel
                                | DrawingTool::FibExtension
                                | DrawingTool::Triangle
                        ) {
                            self.placement = Some(PlacementStage::ThirdAnchor {
                                shape_id,
                                tool,
                                start,
                                end,
                            });
                            outcome.action = PointerAction::Consume;
                            return outcome;
                        }
                        if let Some(final_entity) = shapes.get(shape_id).cloned() {
                            let index = shapes
                                .index_of(shape_id)
                                .unwrap_or(shapes.len().saturating_sub(1));
                            self.record_command(ShapeCommand::Add {
                                id: shape_id,
                                index,
                                entity: final_entity,
                            });
                            outcome.created = Some(shape_id);
                        }
                        self.finish_commit();
                        outcome.action = PointerAction::Consume;
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        tool,
                        start,
                        end,
                    } => {
                        let offset_price = if tool == DrawingTool::ParallelChannel {
                            parallel_channel_offset(start, end, snapped.timestamp, snapped.price)
                        } else {
                            0.0
                        };
                        if matches!(
                            shapes.try_update_draft_geometry(
                                shape_id,
                                start,
                                end,
                                offset_price,
                                snapped,
                            ),
                            Err(OverlayError::ShapeNotFound { .. })
                        ) {
                            self.clear_stale_placement();
                            return outcome;
                        }
                        if let Some(final_entity) = shapes.get(shape_id).cloned() {
                            let index = shapes
                                .index_of(shape_id)
                                .unwrap_or(shapes.len().saturating_sub(1));
                            self.record_command(ShapeCommand::Add {
                                id: shape_id,
                                index,
                                entity: final_entity,
                            });
                            outcome.created = Some(shape_id);
                        }
                        self.finish_commit();
                        outcome.action = PointerAction::Consume;
                    }
                    PlacementStage::Polyline {
                        shape_id,
                        mut points,
                        first_screen_px,
                    } => {
                        // Clicking near vertex 0 when >= 3 vertices exist closes the polygon.
                        let projected_first = points.first().and_then(|p| {
                            event.time_to_x(p.timestamp).zip(event.value_to_y(p.price))
                        });
                        let close_near_first = points.len() >= 3
                            && (projected_first.or(first_screen_px).is_some_and(|(fx, fy)| {
                                (wx - fx).hypot(wy - fy) <= POLYLINE_CLOSE_RADIUS_PX
                            }) || points.first().is_some_and(|p| same_anchor(*p, snapped)));
                        if close_near_first {
                            self.placement = Some(PlacementStage::Polyline {
                                shape_id,
                                points,
                                first_screen_px,
                            });
                            let (_, created) = self.commit_polyline_draft(shapes, true);
                            outcome.action = PointerAction::Consume;
                            outcome.created = created;
                            return outcome;
                        }

                        let reference = points.last().copied().unwrap_or(snapped);
                        let next_pt = constrain_line_anchor_with_shift(
                            reference,
                            snapped,
                            event,
                            event.modifiers.shift,
                        );
                        let repeated_last = points
                            .last()
                            .is_some_and(|prev| same_anchor(*prev, next_pt));
                        if repeated_last && points.len() >= 2 {
                            self.placement = Some(PlacementStage::Polyline {
                                shape_id,
                                points,
                                first_screen_px,
                            });
                            let (_, created) = self.commit_polyline_draft(shapes, false);
                            outcome.action = PointerAction::Consume;
                            outcome.created = created;
                            return outcome;
                        }
                        if points.len() < MAX_POLYLINE_POINTS && !repeated_last {
                            points.push(next_pt);
                        }
                        let mut preview = points.clone();
                        if preview.len() < MAX_POLYLINE_POINTS {
                            preview.push(next_pt);
                        }
                        if matches!(
                            shapes.try_update_polyline_draft(shape_id, preview),
                            Err(OverlayError::ShapeNotFound { .. })
                        ) {
                            self.clear_stale_placement();
                            return outcome;
                        }
                        self.placement = Some(PlacementStage::Polyline {
                            shape_id,
                            points,
                            first_screen_px,
                        });
                        outcome.action = PointerAction::Consume;
                    }
                    PlacementStage::Brush { .. } => {
                        outcome.action = PointerAction::Consume;
                    }
                }
            }
            PointerEventKind::Move => {
                let Some(stage) = self.placement.clone() else {
                    return outcome;
                };
                if event.pane.as_ref() != Some(shapes.pane()) {
                    return outcome;
                }
                let (Some(ts), Some(price)) =
                    (event.timestamp, event.value.filter(|v| v.is_finite()))
                else {
                    return outcome;
                };
                let snapped = maybe_snap_anchor(
                    ts,
                    price,
                    store,
                    event.nearest_bar(),
                    magnet_mode,
                    price_to_y,
                    snap_series,
                );
                let update_res = match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool,
                        start,
                    } => {
                        let end = constrain_tool_anchor(
                            tool,
                            start,
                            snapped,
                            event,
                            event.modifiers.shift,
                        );
                        shapes.try_update_draft_geometry(shape_id, start, end, 0.0, end)
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        tool,
                        start,
                        end,
                    } => {
                        let offset_price = if tool == DrawingTool::ParallelChannel {
                            parallel_channel_offset(start, end, snapped.timestamp, snapped.price)
                        } else {
                            0.0
                        };
                        shapes.try_update_draft_geometry(
                            shape_id,
                            start,
                            end,
                            offset_price,
                            snapped,
                        )
                    }
                    PlacementStage::Polyline {
                        shape_id,
                        points,
                        first_screen_px: _,
                    } => {
                        let reference = points.last().copied().unwrap_or(snapped);
                        let cursor_pt = constrain_line_anchor_with_shift(
                            reference,
                            snapped,
                            event,
                            event.modifiers.shift,
                        );
                        let mut preview = points;
                        if preview.len() < MAX_POLYLINE_POINTS {
                            preview.push(cursor_pt);
                        } else if let Some(last) = preview.last_mut() {
                            *last = cursor_pt;
                        }
                        shapes.try_update_polyline_draft(shape_id, preview)
                    }
                    PlacementStage::Brush {
                        shape_id,
                        mut points,
                        mut screen_points,
                    } => {
                        let too_close = screen_points.last().is_some_and(|&(lx, ly)| {
                            (wx - lx).hypot(wy - ly) < BRUSH_MIN_SAMPLE_PX
                        });
                        if !too_close && points.len() < MAX_POLYLINE_POINTS {
                            let anchor = ShapeAnchor::new(ts, price);
                            let res = shapes.try_append_brush_draft_point(shape_id, anchor);
                            if res.is_ok() {
                                points.push(anchor);
                                screen_points.push((wx, wy));
                            }
                            self.placement = Some(PlacementStage::Brush {
                                shape_id,
                                points,
                                screen_points,
                            });
                            res
                        } else {
                            Ok(())
                        }
                    }
                };
                if matches!(update_res, Err(OverlayError::ShapeNotFound { .. })) {
                    self.clear_stale_placement();
                    return outcome;
                }
                outcome.action = PointerAction::PropagateAndRepaint;
            }
            _ => {}
        }
        outcome
    }

    fn commit_one_click(
        &mut self,
        kind: ShapeKind,
        request_edit: bool,
        shapes: &mut ShapesPrimitive,
    ) -> ShapeInteractionOutcome {
        let mut entity = ShapeEntity::new(kind);
        entity.style = self.default_style.clone();
        if let Ok(id) = shapes.try_add_selected(entity.clone()) {
            let index = shapes
                .index_of(id)
                .unwrap_or(shapes.len().saturating_sub(1));
            self.record_command(ShapeCommand::Add { id, index, entity });
            self.finish_commit();
            ShapeInteractionOutcome {
                action: PointerAction::Consume,
                created: Some(id),
                text_edit_requested: request_edit.then_some(id),
                ..ShapeInteractionOutcome::default()
            }
        } else {
            ShapeInteractionOutcome::default()
        }
    }

    fn clear_stale_placement(&mut self) {
        self.placement = None;
        self.tool = DrawingTool::Select;
    }
}

fn find_polyline_insert_index(
    points: &[ShapeAnchor],
    closed: bool,
    pt: (f64, f64),
    event: &ChartPointerEvent,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (idx, pair) in points.windows(2).enumerate() {
        if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            event.time_to_x(pair[0].timestamp),
            event.value_to_y(pair[0].price),
            event.time_to_x(pair[1].timestamp),
            event.value_to_y(pair[1].price),
        ) {
            let d = distance_point_to_segment(pt, (x0, y0), (x1, y1));
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((idx + 1, d));
            }
        }
    }
    if closed
        && points.len() >= 3
        && let (Some(first), Some(last)) = (points.first(), points.last())
        && let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            event.time_to_x(last.timestamp),
            event.value_to_y(last.price),
            event.time_to_x(first.timestamp),
            event.value_to_y(first.price),
        )
    {
        let d = distance_point_to_segment(pt, (x0, y0), (x1, y1));
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((points.len(), d));
        }
    }
    best.and_then(|(idx, d)| (d <= 8.0).then_some(idx))
}

fn draft_kind(
    tool: DrawingTool,
    start: ShapeAnchor,
    end: ShapeAnchor,
    offset_price: f64,
    retracement: ShapeAnchor,
) -> ShapeKind {
    match tool {
        DrawingTool::TrendLine | DrawingTool::Select | DrawingTool::Eraser => {
            ShapeKind::trend_line(start, end)
        }
        DrawingTool::Ray => ShapeKind::ray(start, end),
        DrawingTool::ExtendedLine => ShapeKind::extended_line(start, end),
        DrawingTool::HorizontalLine => ShapeKind::HorizontalLine { price: start.price },
        DrawingTool::HorizontalRay => ShapeKind::HorizontalRay { anchor: start },
        DrawingTool::VerticalLine => ShapeKind::VerticalLine {
            timestamp: start.timestamp,
        },
        DrawingTool::CrossLine => ShapeKind::CrossLine { anchor: start },
        DrawingTool::AnchoredVwap => ShapeKind::anchored_vwap(start.timestamp),
        DrawingTool::TextCallout => ShapeKind::TextCallout {
            anchor: start,
            text: DEFAULT_CALLOUT_TEXT.to_owned(),
            fill_color: None,
            leader: None,
        },
        DrawingTool::Rect => ShapeKind::Rect {
            start,
            end,
            fill_color: None,
            border_color: None,
            border_width: 1.5,
        },
        DrawingTool::Ellipse => ShapeKind::ellipse(start, end),
        DrawingTool::Triangle => ShapeKind::triangle(start, end, retracement),
        DrawingTool::ParallelChannel => ShapeKind::parallel_channel(start, end, offset_price),
        DrawingTool::FibRetracement => ShapeKind::fib_retracement(start, end),
        DrawingTool::FibExtension => ShapeKind::fib_extension(start, end, retracement),
        DrawingTool::PriceDateRange => ShapeKind::price_date_range(start, end),
        DrawingTool::PriceRange => ShapeKind::price_range(start, end),
        DrawingTool::DateRange => ShapeKind::date_range(start, end),
        DrawingTool::LongPosition => {
            let sl = default_risk_reward_stop_loss(start, end);
            ShapeKind::long_position(start, sl, end)
        }
        DrawingTool::ShortPosition => {
            let sl = default_risk_reward_stop_loss(start, end);
            ShapeKind::short_position(start, sl, end)
        }
        DrawingTool::Arrow => ShapeKind::arrow(start, end),
        DrawingTool::Polyline => ShapeKind::polyline(vec![start, end]),
        DrawingTool::Brush => ShapeKind::Brush {
            points: vec![start, end],
            highlighter: false,
        },
        DrawingTool::Highlighter => ShapeKind::Brush {
            points: vec![start, end],
            highlighter: true,
        },
    }
}

const fn supports_axis_lock_tool(tool: DrawingTool) -> bool {
    matches!(
        tool,
        DrawingTool::TrendLine
            | DrawingTool::Ray
            | DrawingTool::ExtendedLine
            | DrawingTool::ParallelChannel
            | DrawingTool::Arrow
            | DrawingTool::Polyline
    )
}

fn constrain_tool_anchor(
    tool: DrawingTool,
    start: ShapeAnchor,
    snapped: ShapeAnchor,
    event: &ChartPointerEvent,
    shift: bool,
) -> ShapeAnchor {
    if tool == DrawingTool::Ellipse {
        constrain_ellipse_anchor_with_shift(start, snapped, event, shift)
    } else {
        constrain_line_anchor_with_shift(
            start,
            snapped,
            event,
            shift && supports_axis_lock_tool(tool),
        )
    }
}

fn constrain_fallback_shift(
    reference: ShapeAnchor,
    ts: i64,
    price: f64,
    shift: bool,
) -> ShapeAnchor {
    if !shift {
        return ShapeAnchor::new(ts, price);
    }
    let rel_dp = (price - reference.price).abs() / reference.price.abs().max(1.0);
    if rel_dp <= 0.05 {
        ShapeAnchor::new(ts, reference.price)
    } else {
        ShapeAnchor::new(reference.timestamp, price)
    }
}

fn apply_handle_drag_with_event(
    kind: &mut ShapeKind,
    index: usize,
    snapped: ShapeAnchor,
    event: &ChartPointerEvent,
    shift: bool,
) {
    let ts = snapped.timestamp;
    let price = snapped.price;
    match kind {
        ShapeKind::TrendLine { start, end, .. } | ShapeKind::Arrow { start, end, .. } => {
            if index == 0 {
                *start = constrain_line_anchor_with_shift(*end, snapped, event, shift);
            } else if index == 1 {
                *end = constrain_line_anchor_with_shift(*start, snapped, event, shift);
            }
        }
        ShapeKind::Ellipse { start, end, .. } => match index {
            0 => *start = constrain_ellipse_anchor_with_shift(*end, snapped, event, shift),
            1 => *end = constrain_ellipse_anchor_with_shift(*start, snapped, event, shift),
            2 => {
                let opp = ShapeAnchor::new(end.timestamp, start.price);
                let c = constrain_ellipse_anchor_with_shift(opp, snapped, event, shift);
                start.timestamp = c.timestamp;
                end.price = c.price;
            }
            3 => {
                let opp = ShapeAnchor::new(start.timestamp, end.price);
                let c = constrain_ellipse_anchor_with_shift(opp, snapped, event, shift);
                end.timestamp = c.timestamp;
                start.price = c.price;
            }
            4 => start.price = price,
            5 => end.price = price,
            6 => start.timestamp = ts,
            7 => end.timestamp = ts,
            _ => {}
        },
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            ..
        } => match index {
            0 => *start = constrain_line_anchor_with_shift(*end, snapped, event, shift),
            1 => *end = constrain_line_anchor_with_shift(*start, snapped, event, shift),
            2 => *offset_price = parallel_channel_offset(*start, *end, ts, price),
            _ => {}
        },
        ShapeKind::Polyline { points, .. } => {
            if index < points.len() {
                let reference = if index > 0 {
                    Some(points[index - 1])
                } else {
                    points.get(1).copied()
                };
                points[index] = match reference {
                    Some(ref_pt) => constrain_line_anchor_with_shift(ref_pt, snapped, event, shift),
                    None => snapped,
                };
            }
        }
        _ => apply_handle_drag(kind, index, ts, price, shift),
    }
}

pub(super) fn apply_handle_drag(
    kind: &mut ShapeKind,
    index: usize,
    ts: i64,
    price: f64,
    shift: bool,
) {
    match kind {
        ShapeKind::TrendLine { start, end, .. } | ShapeKind::Arrow { start, end, .. } => {
            if index == 0 {
                *start = constrain_fallback_shift(*end, ts, price, shift);
            } else if index == 1 {
                *end = constrain_fallback_shift(*start, ts, price, shift);
            }
        }
        ShapeKind::Rect { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::Ellipse { start, end, .. } => match index {
            0 => *start = ShapeAnchor::new(ts, price),
            1 => *end = ShapeAnchor::new(ts, price),
            2 => {
                start.timestamp = ts;
                end.price = price;
            }
            3 => {
                end.timestamp = ts;
                start.price = price;
            }
            4 => start.price = price,
            5 => end.price = price,
            6 => start.timestamp = ts,
            7 => end.timestamp = ts,
            _ => {}
        },
        ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceRange { start, end, .. }
        | ShapeKind::DateRange { start, end, .. } => {
            if index == 0 {
                *start = ShapeAnchor::new(ts, price);
            } else if index == 1 {
                *end = ShapeAnchor::new(ts, price);
            }
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            ..
        } => match index {
            0 => {
                *entry = ShapeAnchor::new(ts, price);
                stop_loss.timestamp = entry.timestamp;
            }
            1 => {
                stop_loss.timestamp = entry.timestamp;
                stop_loss.price = price;
            }
            2 => *take_profit = ShapeAnchor::new(ts, price),
            3 => take_profit.timestamp = ts,
            _ => {}
        },
        ShapeKind::Polyline { points, .. } => {
            if index < points.len() {
                let reference = if index > 0 {
                    Some(points[index - 1])
                } else {
                    points.get(1).copied()
                };
                points[index] = match reference {
                    Some(ref_pt) => constrain_fallback_shift(ref_pt, ts, price, shift),
                    None => ShapeAnchor::new(ts, price),
                };
            }
        }
        ShapeKind::Brush { points, .. } => {
            if index == 0
                && let Some(first) = points.first_mut()
            {
                *first = ShapeAnchor::new(ts, price);
            } else if index == 1
                && let Some(last) = points.last_mut()
            {
                *last = ShapeAnchor::new(ts, price);
            }
        }
        ShapeKind::HorizontalRay { anchor } | ShapeKind::CrossLine { anchor } => {
            if index == 0 {
                *anchor = ShapeAnchor::new(ts, price);
            }
        }
        ShapeKind::TextCallout { anchor, leader, .. } => match index {
            0 => *anchor = ShapeAnchor::new(ts, price),
            1 => *leader = Some(ShapeAnchor::new(ts, price)),
            _ => {}
        },
        ShapeKind::HorizontalLine { price: line_price } => {
            if index == 0 {
                *line_price = price;
            }
        }
        ShapeKind::VerticalLine { timestamp }
        | ShapeKind::AnchoredVwap {
            anchor_timestamp: timestamp,
            ..
        } => {
            if index == 0 {
                *timestamp = ts;
            }
        }
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            ..
        } => match index {
            0 => *start = constrain_fallback_shift(*end, ts, price, shift),
            1 => *end = constrain_fallback_shift(*start, ts, price, shift),
            2 => *offset_price = parallel_channel_offset(*start, *end, ts, price),
            _ => {}
        },
        ShapeKind::FibExtension {
            start,
            end,
            retracement,
            ..
        } => match index {
            0 => *start = ShapeAnchor::new(ts, price),
            1 => *end = ShapeAnchor::new(ts, price),
            2 => *retracement = ShapeAnchor::new(ts, price),
            _ => {}
        },
        ShapeKind::Triangle { a, b, c, .. } => match index {
            0 => *a = ShapeAnchor::new(ts, price),
            1 => *b = ShapeAnchor::new(ts, price),
            2 => *c = ShapeAnchor::new(ts, price),
            _ => {}
        },
    }
}

pub(super) fn apply_body_shift(kind: &mut ShapeKind, dt: i64, dp: f64) {
    match kind {
        ShapeKind::TrendLine { start, end, .. }
        | ShapeKind::Rect { start, end, .. }
        | ShapeKind::ParallelChannel { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::PriceRange { start, end, .. }
        | ShapeKind::DateRange { start, end, .. }
        | ShapeKind::Arrow { start, end, .. }
        | ShapeKind::Ellipse { start, end, .. } => {
            start.timestamp = start.timestamp.saturating_add(dt);
            start.price += dp;
            end.timestamp = end.timestamp.saturating_add(dt);
            end.price += dp;
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            ..
        } => {
            entry.timestamp = entry.timestamp.saturating_add(dt);
            entry.price += dp;
            stop_loss.timestamp = stop_loss.timestamp.saturating_add(dt);
            stop_loss.price += dp;
            take_profit.timestamp = take_profit.timestamp.saturating_add(dt);
            take_profit.price += dp;
        }
        ShapeKind::Polyline { points, .. } | ShapeKind::Brush { points, .. } => {
            for pt in points {
                pt.timestamp = pt.timestamp.saturating_add(dt);
                pt.price += dp;
            }
        }
        ShapeKind::FibExtension {
            start,
            end,
            retracement,
            ..
        } => {
            start.timestamp = start.timestamp.saturating_add(dt);
            start.price += dp;
            end.timestamp = end.timestamp.saturating_add(dt);
            end.price += dp;
            retracement.timestamp = retracement.timestamp.saturating_add(dt);
            retracement.price += dp;
        }
        ShapeKind::Triangle { a, b, c, .. } => {
            for pt in [a, b, c] {
                pt.timestamp = pt.timestamp.saturating_add(dt);
                pt.price += dp;
            }
        }
        ShapeKind::HorizontalRay { anchor } | ShapeKind::CrossLine { anchor } => {
            anchor.timestamp = anchor.timestamp.saturating_add(dt);
            anchor.price += dp;
        }
        ShapeKind::TextCallout { anchor, leader, .. } => {
            anchor.timestamp = anchor.timestamp.saturating_add(dt);
            anchor.price += dp;
            if let Some(l) = leader {
                l.timestamp = l.timestamp.saturating_add(dt);
                l.price += dp;
            }
        }
        ShapeKind::HorizontalLine { price } => {
            *price += dp;
        }
        ShapeKind::VerticalLine { timestamp }
        | ShapeKind::AnchoredVwap {
            anchor_timestamp: timestamp,
            ..
        } => {
            *timestamp = timestamp.saturating_add(dt);
        }
    }
}
