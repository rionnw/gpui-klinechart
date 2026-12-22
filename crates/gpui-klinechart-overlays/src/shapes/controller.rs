//! Reusable 1/2/3/multi-click drawing creation, selection, drag, undo/redo,
//! and OHLC magnet snapping controller for [`ShapesPrimitive`].

use std::collections::VecDeque;

use gpui_kit::{KeyDownEvent, MouseButton};
use gpui_klinechart::core::BarStore;
use gpui_klinechart::{ChartHitRegion, ChartPointerEvent, PointerAction, PointerEventKind};

use crate::error::{OverlayError, ShapeId, validate_finite};

use super::{
    MAX_POLYLINE_POINTS, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle, ShapesPrimitive,
};

const MAX_HISTORY_LEN: usize = 100;
const DEFAULT_CALLOUT_TEXT: &str = "Text";

/// OHLC magnet snapping mode for [`ShapesInteractionHelper`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MagnetMode {
    /// Disable OHLC magnet snapping.
    #[default]
    Off,
    /// Snap to the nearest bar's closest OHLC price only when it lies within
    /// `max_distance_px` vertical logical pixels of the cursor (price-pixel
    /// threshold; `VerticalLine` snaps timestamps only under [`Self::Strong`]).
    Weak {
        /// Maximum vertical distance in logical pixels (must be finite and `> 0.0`).
        max_distance_px: f64,
    },
    /// Always snap to the nearest bar's closest OHLC price.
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
    /// Committed shape ID created or restored by this event.
    pub created: Option<ShapeId>,
    /// Committed shape ID modified by this event.
    pub modified: Option<ShapeId>,
    /// Shape ID deleted or undone-from-add by this event.
    pub deleted: Option<ShapeId>,
    /// New selection state if `shapes.selected()` changed (reflects draft
    /// selection/deselection even when `created`/`deleted` are `None`).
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
    /// Select, drag handles/bodies, or click empty space to deselect.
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
    /// 2-click axis-aligned rectangle.
    Rect,
    /// 3-click parallel channel (base start, base end, parallel rail offset).
    ParallelChannel,
    /// 2-click Fibonacci retracement.
    FibRetracement,
    /// 3-click trend-based Fibonacci extension.
    FibExtension,
    /// 2-click price and date range measurement ruler.
    PriceDateRange,
    /// 2-click long risk/reward position box.
    ///
    /// Click 1 sets `entry`; click 2 sets right timestamp and `take_profit`
    /// with a symmetric default 1:2 `stop_loss = entry - (take_profit - entry) * 0.5`
    /// that can be adjusted immediately via handles.
    LongPosition,
    /// 2-click short risk/reward position box.
    ///
    /// Click 1 sets `entry`; click 2 sets right timestamp and `take_profit`
    /// with a symmetric default 1:2 `stop_loss = entry - (take_profit - entry) * 0.5`
    /// that can be adjusted immediately via handles.
    ShortPosition,
    /// 2-click directed arrow with a filled arrowhead at the second click.
    Arrow,
    /// Multi-click polygonal path.
    ///
    /// Each click appends a vertex; clicking the last vertex again (including
    /// a double-click), receiving [`PointerEventKind::DoubleClick`], or
    /// pressing `Enter` commits when at least two vertices exist; `Esc` cancels
    /// the draft.
    Polyline,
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
        start: ShapeAnchor,
        end: ShapeAnchor,
    },
    Polyline {
        shape_id: ShapeId,
        points: Vec<ShapeAnchor>,
    },
}

impl PlacementStage {
    fn shape_id(&self) -> ShapeId {
        match self {
            Self::SecondAnchor { shape_id, .. }
            | Self::ThirdAnchor { shape_id, .. }
            | Self::Polyline { shape_id, .. } => *shape_id,
        }
    }
}

#[derive(Debug, Clone)]
enum ShapeCommand {
    Add(ShapeId, ShapeEntity),
    Remove(ShapeId, ShapeEntity),
    Modify {
        id: ShapeId,
        before: ShapeEntity,
        after: ShapeEntity,
    },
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
///
/// Returns `anchor` unchanged when `store` is empty or `anchor.price` is
/// non-finite.
#[must_use]
pub fn snap_anchor_to_store(anchor: ShapeAnchor, store: &BarStore) -> ShapeAnchor {
    if store.is_empty() || !anchor.price.is_finite() {
        return anchor;
    }
    let timestamps = store.timestamps();
    let idx = nearest_bar_index(anchor.timestamp, timestamps);
    let bar_ts = timestamps[idx];
    let candidates = [
        store.opens()[idx],
        store.highs()[idx],
        store.lows()[idx],
        store.closes()[idx],
    ];
    let mut best_price = anchor.price;
    let mut best_dist = f64::INFINITY;
    for price in candidates {
        if price.is_finite() {
            let dist = (price - anchor.price).abs();
            if dist < best_dist {
                best_dist = dist;
                best_price = price;
            }
        }
    }
    ShapeAnchor::new(bar_ts, best_price)
}

/// Snaps `anchor` to the nearest bar timestamp in `store` and the closest OHLC
/// price within `max_distance_px` vertical logical pixels according to
/// `price_to_y`.
///
/// Returns `anchor` unchanged when `store` is empty, `anchor.price` or
/// `max_distance_px` is invalid, `price_to_y` returns `None` or a non-finite
/// coordinate, or no OHLC candidate lies within `max_distance_px` pixels.
#[must_use]
pub fn snap_anchor_to_store_weak(
    anchor: ShapeAnchor,
    store: &BarStore,
    max_distance_px: f64,
    price_to_y: impl Fn(f64) -> Option<f64>,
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
    let candidates = [
        store.opens()[idx],
        store.highs()[idx],
        store.lows()[idx],
        store.closes()[idx],
    ];
    let mut best_price = None;
    let mut best_px_dist = f64::INFINITY;
    for price in candidates {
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
        Some(price) => ShapeAnchor::new(bar_ts, price),
        None => anchor,
    }
}

fn maybe_snap_anchor(
    ts: i64,
    price: f64,
    store: Option<&BarStore>,
    magnet_mode: MagnetMode,
    price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
) -> ShapeAnchor {
    let raw = ShapeAnchor::new(ts, price);
    let Some(store) = store else {
        return raw;
    };
    match magnet_mode {
        MagnetMode::Off => raw,
        MagnetMode::Strong => snap_anchor_to_store(raw, store),
        MagnetMode::Weak { max_distance_px } => {
            let Some(to_y) = price_to_y else {
                return raw;
            };
            snap_anchor_to_store_weak(raw, store, max_distance_px, to_y)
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
        shape_id: ShapeId,
        origin_ts: i64,
        origin_price: f64,
        initial_entity: ShapeEntity,
    },
}

impl DragMode {
    fn shape_id(&self) -> ShapeId {
        match self {
            Self::Handle { shape_id, .. } | Self::Body { shape_id, .. } => *shape_id,
        }
    }

    fn into_initial_entity(self) -> ShapeEntity {
        match self {
            Self::Handle { initial_entity, .. } | Self::Body { initial_entity, .. } => {
                initial_entity
            }
        }
    }
}

/// Optional reusable interaction controller for [`ShapesPrimitive`].
///
/// Handles 1-click, 2-click, 3-click, and multi-click (`Polyline`) drawing
/// creation across all [`DrawingTool`] variants, selection toggling, anchor
/// handle dragging (with `Shift` horizontal/vertical constraint on line-like
/// tools, pairing cleanly with `KLineChart`'s platform secondary-key temporary
/// magnet: `Cmd` on macOS, `Ctrl` on Windows/Linux — avoiding the macOS
/// `Ctrl+Click` context-menu conflict),
/// whole-shape translation dragging, `locked` enforcement,
/// `stay_in_drawing_mode`, bounded undo/redo history (`Cmd+Z`/`Ctrl+Z`,
/// `Cmd+Shift+Z`/`Ctrl+Shift+Z`/`Ctrl+Y`), optional OHLC magnet snapping, and
/// keyboard shortcuts (`Esc` cancel/rollback/deselect, `Enter` polyline commit,
/// `Delete`/`Backspace` removal). Mount inside `KLineChart::set_on_pointer_event`
/// and `set_on_key_down` for zero-delay single-frame feedback.
#[derive(Debug, Clone)]
pub struct ShapesInteractionHelper {
    drag: Option<DragMode>,
    tool: DrawingTool,
    stay_in_drawing_mode: bool,
    magnet_mode: MagnetMode,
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
    /// magnet snapping when using [`Self::handle_pointer_event_with_store`] or
    /// [`Self::handle_pointer_event_outcome`].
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

    /// Returns the default text assigned to newly placed
    /// [`DrawingTool::TextCallout`] shapes.
    #[must_use]
    pub fn default_callout_text(&self) -> &str {
        &self.default_callout_text
    }

    /// Sets the default text assigned to newly placed
    /// [`DrawingTool::TextCallout`] shapes.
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

    /// Validates and appends `entity` to `shapes` (without changing selection)
    /// and records an undoable addition in history.
    ///
    /// Mirrors [`ShapesPrimitive::try_add`] semantics: does not alter
    /// `shapes.selected()` and does not restrict `entity.locked`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `entity` is invalid, leaving `shapes` and
    /// undo/redo history untouched.
    pub fn try_add_recorded(
        &mut self,
        shapes: &mut ShapesPrimitive,
        entity: ShapeEntity,
    ) -> Result<(ShapeId, ShapeInteractionOutcome), OverlayError> {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let id = shapes.try_add(entity.clone())?;
        self.record_command(ShapeCommand::Add(id, entity));
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            created: Some(id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Ok((id, outcome))
    }

    /// Atomically mutates an existing shape via `f` and records an undoable
    /// modification when the committed entity differs from its pre-edit state.
    ///
    /// Mirrors [`ShapesPrimitive::try_mutate`] semantics: applies
    /// programmatically regardless of `entity.locked` and does not alter
    /// `shapes.selected()`.
    ///
    /// - If `id` is the active uncommitted draft ([`Self::draft_shape_id`]),
    ///   `shapes.try_mutate(id, f)?` runs without pushing to undo history or
    ///   clearing redo history, returning [`ShapeInteractionOutcome::default`].
    /// - If `id` is currently being dragged, the drag is cleared on success and
    ///   the pre-drag snapshot is used as the undo target; if the mutated
    ///   entity matches the pre-drag snapshot, no history entry is pushed and
    ///   [`PointerAction::Consume`] is returned with `modified: None`.
    /// - Otherwise, if `f` leaves the entity unchanged, no history entry is
    ///   pushed, redo history is preserved, and
    ///   [`ShapeInteractionOutcome::default`] is returned.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::ShapeNotFound`] if `id` is unknown (without
    /// calling `f`), or a validation error if the mutated entity is invalid,
    /// leaving `shapes`, active drags, and undo/redo history untouched.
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
        let drag_targeted_id = self.drag.as_ref().is_some_and(|d| d.shape_id() == id);
        let mut outcome = if drag_targeted_id {
            let effective_before = self
                .drag
                .take()
                .map(DragMode::into_initial_entity)
                .unwrap_or(before);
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

    /// Removes `id` from `shapes` and records an undoable removal for committed
    /// shapes.
    ///
    /// Mirrors [`ShapesPrimitive::remove`] semantics: operates programmatically
    /// regardless of `entity.locked` and clears selection only if `id` was
    /// selected (reported in [`ShapeInteractionOutcome::selection_changed`]).
    ///
    /// - If `id` is the active uncommitted draft ([`Self::draft_shape_id`]),
    ///   placement is cleared, the draft is removed without recording an undo
    ///   entry, and `Some(outcome)` is returned with `deleted: None`.
    /// - If `id` is currently being dragged, the drag is cleared and the
    ///   pre-drag snapshot is recorded as the undo target.
    /// - Returns `None` if `id` is unknown (and not the active draft).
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
        shapes.get(id)?;
        let initial_before_drag = if self.drag.as_ref().is_some_and(|d| d.shape_id() == id) {
            self.drag.take().map(DragMode::into_initial_entity)
        } else {
            None
        };
        let removed = shapes.remove(id)?;
        self.record_command(ShapeCommand::Remove(
            id,
            initial_before_drag.unwrap_or(removed),
        ));
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            deleted: Some(id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Some(outcome)
    }

    /// Clones an existing committed shape under a fresh [`ShapeId`] (without
    /// changing selection) and records an undoable addition in history.
    ///
    /// Mirrors [`ShapesPrimitive::duplicate`] semantics: operates
    /// programmatically regardless of `entity.locked`. Returns `None` if `id`
    /// is unknown or refers to the active uncommitted draft
    /// ([`Self::draft_shape_id`]).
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
        let cloned = shapes.get(new_id)?.clone();
        self.record_command(ShapeCommand::Add(new_id, cloned));
        let mut outcome = ShapeInteractionOutcome {
            action: PointerAction::Consume,
            created: Some(new_id),
            ..ShapeInteractionOutcome::default()
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        Some((new_id, outcome))
    }

    /// Undoes the most recent committed shape mutation while preserving stable
    /// [`ShapeId`] references. Returns `false` while a multi-click draft is in
    /// progress or when the undo stack is empty.
    pub fn undo(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        self.undo_outcome_inner(shapes).handled()
    }

    fn undo_outcome_inner(&mut self, shapes: &mut ShapesPrimitive) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        if self.is_placing() {
            return outcome;
        }
        let Some(cmd) = self.undo_stack.pop_back() else {
            return outcome;
        };
        match &cmd {
            ShapeCommand::Add(id, _) => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                if shapes.remove(*id).is_some() {
                    outcome.deleted = Some(*id);
                }
            }
            ShapeCommand::Remove(id, entity) => {
                shapes.restore_with_id(*id, entity.clone());
                shapes.set_selected(Some(*id));
                outcome.created = Some(*id);
            }
            ShapeCommand::Modify { id, before, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                if shapes.try_update(*id, before.clone()).is_ok() {
                    outcome.modified = Some(*id);
                }
            }
        }
        self.redo_stack.push_back(cmd);
        outcome.action = PointerAction::Consume;
        outcome
    }

    /// Redoes the most recently undone shape mutation while preserving stable
    /// [`ShapeId`] references. Returns `false` while a multi-click draft is in
    /// progress or when the redo stack is empty.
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
        match &cmd {
            ShapeCommand::Add(id, entity) => {
                shapes.restore_with_id(*id, entity.clone());
                shapes.set_selected(Some(*id));
                outcome.created = Some(*id);
            }
            ShapeCommand::Remove(id, _) => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                if shapes.remove(*id).is_some() {
                    outcome.deleted = Some(*id);
                }
            }
            ShapeCommand::Modify { id, after, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                if shapes.try_update(*id, after.clone()).is_ok() {
                    outcome.modified = Some(*id);
                }
            }
        }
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
    /// shape and clearing any active drag **without** rolling back already
    /// dragged coordinates (call [`Self::cancel_active`] first to roll back).
    pub fn set_tool(&mut self, tool: DrawingTool, shapes: &mut ShapesPrimitive) {
        if let Some(stage) = self.placement.take() {
            shapes.remove(stage.shape_id());
        }
        self.drag = None;
        self.tool = tool;
    }

    /// Returns whether the helper keeps the active drawing tool armed after
    /// committing a shape.
    #[must_use]
    pub fn stay_in_drawing_mode(&self) -> bool {
        self.stay_in_drawing_mode
    }

    /// Configures whether committing a drawing keeps the tool active (`true`)
    /// or automatically returns to [`DrawingTool::Select`] (`false`, default).
    pub fn set_stay_in_drawing_mode(&mut self, enabled: bool) {
        self.stay_in_drawing_mode = enabled;
    }

    /// Returns the default style applied to newly created shapes.
    #[must_use]
    pub fn default_style(&self) -> &ShapeStyle {
        &self.default_style
    }

    /// Atomically validates and replaces the default style applied to newly
    /// created shapes.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `style` has an invalid width or dash
    /// pattern, leaving the previous default style unchanged.
    pub fn try_set_default_style(&mut self, style: ShapeStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.default_style = style;
        Ok(())
    }

    /// Returns `true` while a handle or body drag is active.
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Returns `true` while a multi-click drawing placement is in progress.
    #[must_use]
    pub fn is_placing(&self) -> bool {
        self.placement.is_some()
    }

    /// Returns the draft [`ShapeId`] while a multi-click drawing is being placed.
    #[must_use]
    pub fn draft_shape_id(&self) -> Option<ShapeId> {
        self.placement.as_ref().map(PlacementStage::shape_id)
    }

    /// Cancels any active drag without rolling back already committed coordinates.
    pub fn cancel(&mut self) {
        self.drag = None;
    }

    /// Performs context-sensitive cancellation (typically bound to `Escape`):
    ///
    /// 1. If placing a draft: removes the draft shape and resets tool to
    ///    [`DrawingTool::Select`].
    /// 2. Else if dragging: restores the shape's `initial_entity` snapshot and
    ///    clears the drag.
    /// 3. Else if a shape is selected: clears selection.
    /// 4. Else if `tool != DrawingTool::Select`: resets tool to
    ///    [`DrawingTool::Select`].
    ///
    /// Returns `true` if any state changed.
    pub fn cancel_active(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        if let Some(stage) = self.placement.take() {
            shapes.remove(stage.shape_id());
            self.tool = DrawingTool::Select;
            return true;
        }
        if let Some(drag) = self.drag.take() {
            let id = drag.shape_id();
            let _ = shapes.try_update(id, drag.into_initial_entity());
            return true;
        }
        if shapes.selected().is_some() {
            shapes.set_selected(None);
            return true;
        }
        if self.tool != DrawingTool::Select {
            self.tool = DrawingTool::Select;
            return true;
        }
        false
    }

    /// Processes a [`KeyDownEvent`] against `shapes`, returning `true` when the
    /// key was handled (`Escape` cancels/rolls back/deselects; `Enter` commits
    /// an active [`DrawingTool::Polyline`] draft; `Cmd/Ctrl+Z` undoes;
    /// `Cmd/Ctrl+Shift+Z` or `Ctrl+Y` redoes; `Delete`/`Backspace` removes the
    /// selected unlocked shape when not placing).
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
                        let (handled, created) = self.commit_polyline_draft(shapes);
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
                    "delete" | "backspace" => {
                        let mut out = ShapeInteractionOutcome::default();
                        if !self.is_placing()
                            && let Some(id) = shapes.selected()
                            && shapes.is_shape_effectively_visible(id)
                            && shapes.get(id).is_some_and(|entity| !entity.locked)
                        {
                            let initial_before_drag =
                                if self.drag.as_ref().is_some_and(|d| d.shape_id() == id) {
                                    self.drag.take().map(DragMode::into_initial_entity)
                                } else {
                                    None
                                };
                            if let Some(removed) = shapes.remove(id) {
                                let recorded = initial_before_drag.unwrap_or(removed);
                                self.record_command(ShapeCommand::Remove(id, recorded));
                                out.deleted = Some(id);
                            }
                            out.action = PointerAction::Consume;
                        }
                        out
                    }
                    _ => ShapeInteractionOutcome::default(),
                }
            };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        outcome
    }

    fn finalize_outcome(
        &self,
        prev_tool: DrawingTool,
        prev_selected: Option<ShapeId>,
        shapes: &ShapesPrimitive,
        outcome: &mut ShapeInteractionOutcome,
    ) {
        if self.tool != prev_tool {
            outcome.tool_changed_to = Some(self.tool);
        }
        let next_selected = shapes.selected();
        if next_selected != prev_selected {
            outcome.selection_changed = Some(next_selected);
        }
    }

    fn commit_polyline_draft(&mut self, shapes: &mut ShapesPrimitive) -> (bool, Option<ShapeId>) {
        let Some(PlacementStage::Polyline { shape_id, points }) = self.placement.take() else {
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
        let created = if let Some(final_entity) = shapes.get(shape_id).cloned() {
            self.record_command(ShapeCommand::Add(shape_id, final_entity));
            Some(shape_id)
        } else {
            None
        };
        self.finish_commit();
        (true, created)
    }

    /// Processes a [`ChartPointerEvent`] against `shapes` and returns the
    /// appropriate [`PointerAction`].
    pub fn handle_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
    ) -> PointerAction {
        self.handle_pointer_event_outcome(event, shapes, None, None)
            .action
    }

    /// Processes a [`ChartPointerEvent`] against `shapes`, snapping placement
    /// and handle coordinates to OHLC bars in `store` when
    /// [`Self::is_magnet_enabled`] is `true` ([`MagnetMode::Weak`]
    /// automatically falls back to `event.value_to_y` outside
    /// [`ChartHitRegion::LeftValueAxis`] when no explicit `price_to_y` is
    /// supplied, and safely skips snapping when `event.value_to_y` returns
    /// `None`).
    pub fn handle_pointer_event_with_store(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: &BarStore,
    ) -> PointerAction {
        self.handle_pointer_event_outcome(event, shapes, Some(store), None)
            .action
    }

    /// Processes a [`ChartPointerEvent`] against `shapes`, optionally using
    /// `store` and `price_to_y` for [`MagnetMode::Weak`] /
    /// [`MagnetMode::Strong`] snapping, and returns a structured
    /// [`ShapeInteractionOutcome`].
    pub fn handle_pointer_event_outcome(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
    ) -> ShapeInteractionOutcome {
        let prev_tool = self.tool;
        let prev_selected = shapes.selected();
        let event_price_to_y = |p: f64| event.value_to_y(p);
        let effective_price_to_y: Option<&dyn Fn(f64) -> Option<f64>> = price_to_y.or_else(|| {
            (matches!(self.magnet_mode, MagnetMode::Weak { .. })
                && event.region != ChartHitRegion::LeftValueAxis)
                .then_some(&event_price_to_y as &dyn Fn(f64) -> Option<f64>)
        });
        let mut outcome = if self.tool != DrawingTool::Select || self.placement.is_some() {
            self.handle_drawing_pointer_event(event, shapes, store, effective_price_to_y)
        } else {
            self.handle_select_pointer_event(event, shapes, store, effective_price_to_y)
        };
        self.finalize_outcome(prev_tool, prev_selected, shapes, &mut outcome);
        outcome
    }

    fn handle_select_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
    ) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
        match event.kind {
            PointerEventKind::DoubleClick => {
                if targets_other_pane(event, shapes) {
                    return outcome;
                }
                let parsed = event.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                if let Some(ShapeHit::Body(shape_id)) = parsed
                    && shapes.is_shape_effectively_visible(shape_id)
                    && shapes.get(shape_id).is_some_and(|e| !e.locked)
                {
                    outcome.action = PointerAction::Consume;
                    outcome.text_edit_requested = Some(shape_id);
                }
            }
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                if targets_other_pane(event, shapes) {
                    return outcome;
                }
                let parsed = event.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                outcome.action = match parsed {
                    Some(ShapeHit::Handle { shape_id, index }) => {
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
                    Some(ShapeHit::Body(shape_id)) => {
                        shapes.set_selected(Some(shape_id));
                        if event.pane.as_ref() == Some(shapes.pane())
                            && let (Some(entity), Some(ts), Some(price)) =
                                (shapes.get(shape_id).cloned(), event.timestamp, event.value)
                            && !entity.locked
                        {
                            self.drag = Some(DragMode::Body {
                                shape_id,
                                origin_ts: ts,
                                origin_price: price,
                                initial_entity: entity,
                            });
                            PointerAction::Consume
                        } else {
                            PointerAction::PropagateAndRepaint
                        }
                    }
                    None => {
                        if shapes.selected().is_some() {
                            shapes.set_selected(None);
                            PointerAction::PropagateAndRepaint
                        } else {
                            PointerAction::Propagate
                        }
                    }
                };
            }
            PointerEventKind::Move => {
                let Some(ref drag) = self.drag else {
                    return outcome;
                };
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
                let update_res = match drag {
                    DragMode::Handle {
                        shape_id,
                        index,
                        initial_entity,
                    } => {
                        let snapped =
                            maybe_snap_anchor(ts, price, store, self.magnet_mode, price_to_y);
                        let mut updated = initial_entity.clone();
                        apply_handle_drag(
                            &mut updated.kind,
                            *index,
                            snapped.timestamp,
                            snapped.price,
                            shift,
                        );
                        shapes.try_update(*shape_id, updated)
                    }
                    DragMode::Body {
                        shape_id,
                        origin_ts,
                        origin_price,
                        initial_entity,
                    } => {
                        let mut dt = ts.saturating_sub(*origin_ts);
                        let mut dp = price - *origin_price;
                        if shift {
                            // Snap body translation to dominant axis (time vs price).
                            let price_scale = origin_price.abs().max(1.0);
                            if (dp.abs() / price_scale) > 0.02 {
                                dt = 0;
                            } else {
                                dp = 0.0;
                            }
                        }
                        let mut updated = initial_entity.clone();
                        apply_body_shift(&mut updated.kind, dt, dp);
                        shapes.try_update(*shape_id, updated)
                    }
                };
                if matches!(update_res, Err(OverlayError::ShapeNotFound { .. })) {
                    self.drag = None;
                    return outcome;
                }
                outcome.action = PointerAction::Consume;
            }
            PointerEventKind::Up => {
                if let Some(drag) = self.drag.take() {
                    let id = drag.shape_id();
                    let before = drag.into_initial_entity();
                    if let Some(after) = shapes.get(id).cloned()
                        && after != before
                    {
                        self.record_command(ShapeCommand::Modify { id, before, after });
                        outcome.modified = Some(id);
                    }
                    outcome.action = PointerAction::Consume;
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

    fn handle_drawing_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
        price_to_y: Option<&dyn Fn(f64) -> Option<f64>>,
    ) -> ShapeInteractionOutcome {
        let mut outcome = ShapeInteractionOutcome::default();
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
                let (handled, created) = self.commit_polyline_draft(shapes);
                if handled {
                    outcome.action = PointerAction::Consume;
                    outcome.created = created;
                }
            }
            PointerEventKind::Up if self.placement.is_some() => {
                outcome.action = PointerAction::Consume;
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
                            && let Some(removed) = shapes.remove(id)
                        {
                            self.record_command(ShapeCommand::Remove(id, removed));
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
                                        self.magnet_mode,
                                        price_to_y,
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
                                let final_ts = if self.magnet_mode == MagnetMode::Strong
                                    && let Some(store) = store
                                {
                                    snap_timestamp_to_store(timestamp, store)
                                } else {
                                    timestamp
                                };
                                ShapeKind::VerticalLine {
                                    timestamp: final_ts,
                                }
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
                                        self.magnet_mode,
                                        price_to_y,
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
                                        self.magnet_mode,
                                        price_to_y,
                                    ),
                                    text: self.default_callout_text.clone(),
                                    fill_color: None,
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
                    let start = maybe_snap_anchor(ts, price, store, self.magnet_mode, price_to_y);
                    let mut entity = ShapeEntity::new(draft_kind(tool, start, start, 0.0, start));
                    entity.style = self.default_style.clone();
                    if let Ok(shape_id) = shapes.try_add_selected(entity) {
                        self.placement = Some(if tool == DrawingTool::Polyline {
                            PlacementStage::Polyline {
                                shape_id,
                                points: vec![start],
                            }
                        } else {
                            PlacementStage::SecondAnchor {
                                shape_id,
                                tool,
                                start,
                            }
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
                let snapped = maybe_snap_anchor(ts, price, store, self.magnet_mode, price_to_y);
                match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool,
                        start,
                    } => {
                        let end = constrain_anchor_with_shift(
                            start,
                            snapped.timestamp,
                            snapped.price,
                            event.modifiers.shift && supports_axis_lock_tool(tool),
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
                            DrawingTool::ParallelChannel | DrawingTool::FibExtension
                        ) {
                            self.placement = Some(PlacementStage::ThirdAnchor {
                                shape_id,
                                start,
                                end,
                            });
                            outcome.action = PointerAction::Consume;
                            return outcome;
                        }
                        if let Some(final_entity) = shapes.get(shape_id).cloned() {
                            self.record_command(ShapeCommand::Add(shape_id, final_entity));
                            outcome.created = Some(shape_id);
                        }
                        self.finish_commit();
                        outcome.action = PointerAction::Consume;
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        start,
                        end,
                    } => {
                        let offset_price =
                            parallel_channel_offset(start, end, snapped.timestamp, snapped.price);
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
                            self.record_command(ShapeCommand::Add(shape_id, final_entity));
                            outcome.created = Some(shape_id);
                        }
                        self.finish_commit();
                        outcome.action = PointerAction::Consume;
                    }
                    PlacementStage::Polyline {
                        shape_id,
                        mut points,
                    } => {
                        let reference = points.last().copied().unwrap_or(snapped);
                        let next_pt = constrain_anchor_with_shift(
                            reference,
                            snapped.timestamp,
                            snapped.price,
                            event.modifiers.shift,
                        );
                        let repeated_last = points
                            .last()
                            .is_some_and(|prev| same_anchor(*prev, next_pt));
                        if repeated_last && points.len() >= 2 {
                            self.placement = Some(PlacementStage::Polyline { shape_id, points });
                            let (_, created) = self.commit_polyline_draft(shapes);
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
                        self.placement = Some(PlacementStage::Polyline { shape_id, points });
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
                let snapped = maybe_snap_anchor(ts, price, store, self.magnet_mode, price_to_y);
                let update_res = match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool,
                        start,
                    } => {
                        let end = constrain_anchor_with_shift(
                            start,
                            snapped.timestamp,
                            snapped.price,
                            event.modifiers.shift && supports_axis_lock_tool(tool),
                        );
                        shapes.try_update_draft_geometry(shape_id, start, end, 0.0, end)
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        start,
                        end,
                    } => {
                        let offset_price =
                            parallel_channel_offset(start, end, snapped.timestamp, snapped.price);
                        shapes.try_update_draft_geometry(
                            shape_id,
                            start,
                            end,
                            offset_price,
                            snapped,
                        )
                    }
                    PlacementStage::Polyline { shape_id, points } => {
                        let reference = points.last().copied().unwrap_or(snapped);
                        let cursor_pt = constrain_anchor_with_shift(
                            reference,
                            snapped.timestamp,
                            snapped.price,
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
            self.record_command(ShapeCommand::Add(id, entity));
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

pub(super) fn parallel_channel_offset(
    start: ShapeAnchor,
    end: ShapeAnchor,
    ts: i64,
    price: f64,
) -> f64 {
    if end.timestamp == start.timestamp {
        return price - start.price;
    }
    let num = (i128::from(ts) - i128::from(start.timestamp)) as f64;
    let den = (i128::from(end.timestamp) - i128::from(start.timestamp)) as f64;
    let t = num / den;
    let base_price = start.price + (end.price - start.price) * t;
    let offset = price - base_price;
    if offset.is_finite() {
        offset
    } else {
        price - start.price
    }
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
            ShapeKind::TrendLine {
                start,
                end,
                extend_left: false,
                extend_right: false,
            }
        }
        DrawingTool::Ray => ShapeKind::ray(start, end),
        DrawingTool::ExtendedLine => ShapeKind::extended_line(start, end),
        DrawingTool::HorizontalLine => ShapeKind::HorizontalLine { price: start.price },
        DrawingTool::HorizontalRay => ShapeKind::HorizontalRay { anchor: start },
        DrawingTool::VerticalLine => ShapeKind::VerticalLine {
            timestamp: start.timestamp,
        },
        DrawingTool::TextCallout => ShapeKind::TextCallout {
            anchor: start,
            text: DEFAULT_CALLOUT_TEXT.to_owned(),
            fill_color: None,
        },
        DrawingTool::Rect => ShapeKind::Rect {
            start,
            end,
            fill_color: None,
            border_color: None,
            border_width: 1.5,
        },
        DrawingTool::ParallelChannel => ShapeKind::parallel_channel(start, end, offset_price),
        DrawingTool::FibRetracement => ShapeKind::fib_retracement(start, end),
        DrawingTool::FibExtension => ShapeKind::fib_extension(start, end, retracement),
        DrawingTool::PriceDateRange => ShapeKind::price_date_range(start, end),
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

fn constrain_anchor_with_shift(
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
                *start = constrain_anchor_with_shift(*end, ts, price, shift);
            } else if index == 1 {
                *end = constrain_anchor_with_shift(*start, ts, price, shift);
            }
        }
        ShapeKind::Rect { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. } => {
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
                    Some(ref_pt) => constrain_anchor_with_shift(ref_pt, ts, price, shift),
                    None => ShapeAnchor::new(ts, price),
                };
            }
        }
        ShapeKind::HorizontalRay { anchor } | ShapeKind::TextCallout { anchor, .. } => {
            if index == 0 {
                *anchor = ShapeAnchor::new(ts, price);
            }
        }
        ShapeKind::HorizontalLine { price: line_price } => {
            if index == 0 {
                *line_price = price;
            }
        }
        ShapeKind::VerticalLine { timestamp } => {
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
            0 => *start = constrain_anchor_with_shift(*end, ts, price, shift),
            1 => *end = constrain_anchor_with_shift(*start, ts, price, shift),
            2 => *offset_price = price - start.price,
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
    }
}

pub(super) fn apply_body_shift(kind: &mut ShapeKind, dt: i64, dp: f64) {
    match kind {
        ShapeKind::TrendLine { start, end, .. }
        | ShapeKind::Rect { start, end, .. }
        | ShapeKind::ParallelChannel { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::Arrow { start, end, .. } => {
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
        ShapeKind::Polyline { points, .. } => {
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
        ShapeKind::HorizontalRay { anchor } | ShapeKind::TextCallout { anchor, .. } => {
            anchor.timestamp = anchor.timestamp.saturating_add(dt);
            anchor.price += dp;
        }
        ShapeKind::HorizontalLine { price } => {
            *price += dp;
        }
        ShapeKind::VerticalLine { timestamp } => {
            *timestamp = timestamp.saturating_add(dt);
        }
    }
}
