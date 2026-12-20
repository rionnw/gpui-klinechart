//! Reusable 1/2/3/multi-click drawing creation, selection, drag, undo/redo,
//! and OHLC magnet snapping controller for [`ShapesPrimitive`].

use std::collections::VecDeque;

use gpui_kit::{KeyDownEvent, MouseButton};
use gpui_klinechart::core::BarStore;
use gpui_klinechart::{ChartPointerEvent, PointerAction, PointerEventKind};

use crate::error::{OverlayError, ShapeId};

use super::{
    MAX_POLYLINE_POINTS, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle, ShapesPrimitive,
};

const MAX_HISTORY_LEN: usize = 100;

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

fn maybe_snap_anchor(
    ts: i64,
    price: f64,
    store: Option<&BarStore>,
    magnet_enabled: bool,
) -> ShapeAnchor {
    let raw = ShapeAnchor::new(ts, price);
    if magnet_enabled && let Some(store) = store {
        snap_anchor_to_store(raw, store)
    } else {
        raw
    }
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
#[derive(Debug, Default, Clone)]
pub struct ShapesInteractionHelper {
    drag: Option<DragMode>,
    tool: DrawingTool,
    stay_in_drawing_mode: bool,
    magnet_enabled: bool,
    default_style: ShapeStyle,
    placement: Option<PlacementStage>,
    undo_stack: VecDeque<ShapeCommand>,
    redo_stack: VecDeque<ShapeCommand>,
}

impl ShapesInteractionHelper {
    /// Creates an idle shape interaction helper in [`DrawingTool::Select`] mode.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables or disables OHLC magnet snapping when using
    /// [`Self::handle_pointer_event_with_store`].
    pub fn set_magnet_enabled(&mut self, enabled: bool) {
        self.magnet_enabled = enabled;
    }

    /// Returns whether OHLC magnet snapping is enabled.
    #[must_use]
    pub fn is_magnet_enabled(&self) -> bool {
        self.magnet_enabled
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

    /// Undoes the most recent committed shape mutation while preserving stable
    /// [`ShapeId`] references. Returns `false` while a multi-click draft is in
    /// progress or when the undo stack is empty.
    pub fn undo(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        if self.is_placing() {
            return false;
        }
        let Some(cmd) = self.undo_stack.pop_back() else {
            return false;
        };
        match &cmd {
            ShapeCommand::Add(id, _) => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                shapes.remove(*id);
            }
            ShapeCommand::Remove(id, entity) => {
                shapes.restore_with_id(*id, entity.clone());
                shapes.set_selected(Some(*id));
            }
            ShapeCommand::Modify { id, before, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                let _ = shapes.try_update(*id, before.clone());
            }
        }
        self.redo_stack.push_back(cmd);
        true
    }

    /// Redoes the most recently undone shape mutation while preserving stable
    /// [`ShapeId`] references. Returns `false` while a multi-click draft is in
    /// progress or when the redo stack is empty.
    pub fn redo(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        if self.is_placing() {
            return false;
        }
        let Some(cmd) = self.redo_stack.pop_back() else {
            return false;
        };
        match &cmd {
            ShapeCommand::Add(id, entity) => {
                shapes.restore_with_id(*id, entity.clone());
                shapes.set_selected(Some(*id));
            }
            ShapeCommand::Remove(id, _) => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                shapes.remove(*id);
            }
            ShapeCommand::Modify { id, after, .. } => {
                if self.drag.as_ref().is_some_and(|d| d.shape_id() == *id) {
                    self.drag = None;
                }
                let _ = shapes.try_update(*id, after.clone());
            }
        }
        self.undo_stack.push_back(cmd);
        true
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
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if (mods.platform || mods.control) && !mods.alt && key.eq_ignore_ascii_case("z") {
            return if mods.shift {
                self.redo(shapes)
            } else {
                self.undo(shapes)
            };
        }
        if mods.control && !mods.shift && !mods.alt && key.eq_ignore_ascii_case("y") {
            return self.redo(shapes);
        }
        match key {
            "escape" => self.cancel_active(shapes),
            "enter" => self.commit_polyline_draft(shapes),
            "delete" | "backspace" => {
                if self.is_placing() {
                    return false;
                }
                let Some(id) = shapes.selected() else {
                    return false;
                };
                if shapes.get(id).is_some_and(|entity| !entity.locked) {
                    let initial_before_drag =
                        if self.drag.as_ref().is_some_and(|d| d.shape_id() == id) {
                            self.drag.take().map(DragMode::into_initial_entity)
                        } else {
                            None
                        };
                    if let Some(removed) = shapes.remove(id) {
                        let recorded = initial_before_drag.unwrap_or(removed);
                        self.record_command(ShapeCommand::Remove(id, recorded));
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn commit_polyline_draft(&mut self, shapes: &mut ShapesPrimitive) -> bool {
        let Some(PlacementStage::Polyline { shape_id, points }) = self.placement.take() else {
            return false;
        };
        if points.len() < 2 {
            shapes.remove(shape_id);
            self.tool = DrawingTool::Select;
            return true;
        }
        if matches!(
            shapes.try_update_polyline_draft(shape_id, points),
            Err(OverlayError::ShapeNotFound { .. })
        ) {
            self.clear_stale_placement();
            return false;
        }
        if let Some(final_entity) = shapes.get(shape_id).cloned() {
            self.record_command(ShapeCommand::Add(shape_id, final_entity));
        }
        self.finish_commit();
        true
    }

    /// Processes a [`ChartPointerEvent`] against `shapes` and returns the
    /// appropriate [`PointerAction`].
    pub fn handle_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
    ) -> PointerAction {
        self.handle_pointer_event_inner(event, shapes, None)
    }

    /// Processes a [`ChartPointerEvent`] against `shapes`, snapping placement
    /// and handle coordinates to OHLC bars in `store` when
    /// [`Self::is_magnet_enabled`] is `true`.
    pub fn handle_pointer_event_with_store(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: &BarStore,
    ) -> PointerAction {
        self.handle_pointer_event_inner(event, shapes, Some(store))
    }

    fn handle_pointer_event_inner(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
        store: Option<&BarStore>,
    ) -> PointerAction {
        if self.tool != DrawingTool::Select || self.placement.is_some() {
            return self.handle_drawing_pointer_event(event, shapes, store);
        }

        match event.kind {
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                let parsed = event.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                match parsed {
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
                            return PointerAction::Consume;
                        }
                        PointerAction::PropagateAndRepaint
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
                            return PointerAction::Consume;
                        }
                        PointerAction::PropagateAndRepaint
                    }
                    None => {
                        if shapes.selected().is_some() {
                            shapes.set_selected(None);
                            PointerAction::PropagateAndRepaint
                        } else {
                            PointerAction::Propagate
                        }
                    }
                }
            }
            PointerEventKind::Move => {
                let Some(ref drag) = self.drag else {
                    return PointerAction::Propagate;
                };
                if event.pane.as_ref() != Some(shapes.pane()) {
                    return PointerAction::Consume;
                }
                let (Some(ts), Some(price)) =
                    (event.timestamp, event.value.filter(|v| v.is_finite()))
                else {
                    return PointerAction::Consume;
                };
                let shift = event.modifiers.shift;
                let update_res = match drag {
                    DragMode::Handle {
                        shape_id,
                        index,
                        initial_entity,
                    } => {
                        let snapped = maybe_snap_anchor(ts, price, store, self.magnet_enabled);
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
                    return PointerAction::Propagate;
                }
                PointerAction::Consume
            }
            PointerEventKind::Up => {
                if let Some(drag) = self.drag.take() {
                    let id = drag.shape_id();
                    let before = drag.into_initial_entity();
                    if let Some(after) = shapes.get(id).cloned()
                        && after != before
                    {
                        self.record_command(ShapeCommand::Modify { id, before, after });
                    }
                    PointerAction::Consume
                } else {
                    PointerAction::Propagate
                }
            }
            _ => PointerAction::Propagate,
        }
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
    ) -> PointerAction {
        match event.kind {
            PointerEventKind::ContextMenu if self.placement.is_some() => {
                if let Some(stage) = self.placement.take() {
                    shapes.remove(stage.shape_id());
                }
                self.tool = DrawingTool::Select;
                PointerAction::Consume
            }
            PointerEventKind::DoubleClick
                if matches!(self.placement, Some(PlacementStage::Polyline { .. })) =>
            {
                if self.commit_polyline_draft(shapes) {
                    PointerAction::Consume
                } else {
                    PointerAction::Propagate
                }
            }
            PointerEventKind::Up if self.placement.is_some() => PointerAction::Consume,
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                let in_pane = event.pane.as_ref() == Some(shapes.pane());
                let valid_coords = event.timestamp.zip(event.value.filter(|v| v.is_finite()));
                let Some(stage) = self.placement.clone() else {
                    if !in_pane {
                        return PointerAction::Propagate;
                    }
                    let tool = self.tool;
                    if matches!(
                        tool,
                        DrawingTool::HorizontalLine
                            | DrawingTool::VerticalLine
                            | DrawingTool::HorizontalRay
                    ) {
                        let kind = match tool {
                            DrawingTool::HorizontalLine => {
                                let Some(price) = event.value.filter(|v| v.is_finite()) else {
                                    return PointerAction::Propagate;
                                };
                                let final_price = if let Some(ts) = event.timestamp {
                                    maybe_snap_anchor(ts, price, store, self.magnet_enabled).price
                                } else {
                                    price
                                };
                                ShapeKind::HorizontalLine { price: final_price }
                            }
                            DrawingTool::VerticalLine => {
                                let Some(timestamp) = event.timestamp else {
                                    return PointerAction::Propagate;
                                };
                                let final_ts = if self.magnet_enabled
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
                                    return PointerAction::Propagate;
                                };
                                ShapeKind::HorizontalRay {
                                    anchor: maybe_snap_anchor(
                                        ts,
                                        price,
                                        store,
                                        self.magnet_enabled,
                                    ),
                                }
                            }
                            _ => unreachable!(),
                        };
                        return self.commit_one_click(kind, shapes);
                    }
                    if tool == DrawingTool::Select {
                        return PointerAction::Propagate;
                    }
                    let Some((ts, price)) = valid_coords else {
                        return PointerAction::Propagate;
                    };
                    let start = maybe_snap_anchor(ts, price, store, self.magnet_enabled);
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
                        return PointerAction::Consume;
                    }
                    return PointerAction::Propagate;
                };

                if !in_pane {
                    return PointerAction::Consume;
                }
                let Some((ts, price)) = valid_coords else {
                    return PointerAction::Consume;
                };
                let snapped = maybe_snap_anchor(ts, price, store, self.magnet_enabled);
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
                            return PointerAction::Propagate;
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
                            return PointerAction::Consume;
                        }
                        if let Some(final_entity) = shapes.get(shape_id).cloned() {
                            self.record_command(ShapeCommand::Add(shape_id, final_entity));
                        }
                        self.finish_commit();
                        PointerAction::Consume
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
                            return PointerAction::Propagate;
                        }
                        if let Some(final_entity) = shapes.get(shape_id).cloned() {
                            self.record_command(ShapeCommand::Add(shape_id, final_entity));
                        }
                        self.finish_commit();
                        PointerAction::Consume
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
                            self.commit_polyline_draft(shapes);
                            return PointerAction::Consume;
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
                            return PointerAction::Propagate;
                        }
                        self.placement = Some(PlacementStage::Polyline { shape_id, points });
                        PointerAction::Consume
                    }
                }
            }
            PointerEventKind::Move => {
                let Some(stage) = self.placement.clone() else {
                    return PointerAction::Propagate;
                };
                if event.pane.as_ref() != Some(shapes.pane()) {
                    return PointerAction::Propagate;
                }
                let (Some(ts), Some(price)) =
                    (event.timestamp, event.value.filter(|v| v.is_finite()))
                else {
                    return PointerAction::Propagate;
                };
                let snapped = maybe_snap_anchor(ts, price, store, self.magnet_enabled);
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
                    return PointerAction::Propagate;
                }
                PointerAction::PropagateAndRepaint
            }
            _ => PointerAction::Propagate,
        }
    }

    fn commit_one_click(&mut self, kind: ShapeKind, shapes: &mut ShapesPrimitive) -> PointerAction {
        let mut entity = ShapeEntity::new(kind);
        entity.style = self.default_style.clone();
        if let Ok(id) = shapes.try_add_selected(entity.clone()) {
            self.record_command(ShapeCommand::Add(id, entity));
            self.finish_commit();
            PointerAction::Consume
        } else {
            PointerAction::Propagate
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
        DrawingTool::TrendLine | DrawingTool::Select => ShapeKind::TrendLine {
            start,
            end,
            extend_left: false,
            extend_right: false,
        },
        DrawingTool::Ray => ShapeKind::ray(start, end),
        DrawingTool::ExtendedLine => ShapeKind::extended_line(start, end),
        DrawingTool::HorizontalLine => ShapeKind::HorizontalLine { price: start.price },
        DrawingTool::HorizontalRay => ShapeKind::HorizontalRay { anchor: start },
        DrawingTool::VerticalLine => ShapeKind::VerticalLine {
            timestamp: start.timestamp,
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
