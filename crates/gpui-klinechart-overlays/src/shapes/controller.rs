//! Reusable 1/2/3-click drawing creation, selection, and drag interaction
//! controller for [`ShapesPrimitive`].

use gpui_kit::{KeyDownEvent, MouseButton};
use gpui_klinechart::{ChartPointerEvent, PointerAction, PointerEventKind};

use crate::error::{OverlayError, ShapeId};

use super::{ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle, ShapesPrimitive};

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
}

#[derive(Debug, Clone, Copy)]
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
}

impl PlacementStage {
    fn shape_id(self) -> ShapeId {
        match self {
            Self::SecondAnchor { shape_id, .. } | Self::ThirdAnchor { shape_id, .. } => shape_id,
        }
    }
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
/// Handles 1-click, 2-click, and 3-click drawing creation across all
/// [`DrawingTool`] variants, selection toggling, anchor handle dragging (with
/// `Shift` horizontal/vertical constraint), whole-shape translation dragging,
/// `locked` enforcement, `stay_in_drawing_mode`, and keyboard shortcuts (`Esc`
/// cancel/rollback/deselect, `Delete`/`Backspace` removal). Mount inside
/// `KLineChart::set_on_pointer_event` and `set_on_key_down` for zero-delay
/// single-frame feedback.
#[derive(Debug, Default, Clone)]
pub struct ShapesInteractionHelper {
    drag: Option<DragMode>,
    tool: DrawingTool,
    stay_in_drawing_mode: bool,
    default_style: ShapeStyle,
    placement: Option<PlacementStage>,
}

impl ShapesInteractionHelper {
    /// Creates an idle shape interaction helper in [`DrawingTool::Select`] mode.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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
        self.placement.map(PlacementStage::shape_id)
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
    /// key was handled (`Escape` cancels/rolls back/deselects; `Delete` or
    /// `Backspace` removes the selected unlocked shape when not placing).
    pub fn handle_key_down(&mut self, event: &KeyDownEvent, shapes: &mut ShapesPrimitive) -> bool {
        match event.keystroke.key.as_str() {
            "escape" => self.cancel_active(shapes),
            "delete" | "backspace" => {
                if self.is_placing() {
                    return false;
                }
                let Some(id) = shapes.selected() else {
                    return false;
                };
                if shapes.get(id).is_some_and(|entity| !entity.locked) {
                    if self.drag.as_ref().is_some_and(|d| d.shape_id() == id) {
                        self.drag = None;
                    }
                    shapes.remove(id);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Processes a [`ChartPointerEvent`] against `shapes` and returns the
    /// appropriate [`PointerAction`].
    pub fn handle_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        shapes: &mut ShapesPrimitive,
    ) -> PointerAction {
        if self.tool != DrawingTool::Select || self.placement.is_some() {
            return self.handle_drawing_pointer_event(event, shapes);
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
                let (Some(ts), Some(price)) = (event.timestamp, event.value) else {
                    return PointerAction::Consume;
                };
                let shift = event.modifiers.shift;
                let update_res = match drag {
                    DragMode::Handle {
                        shape_id,
                        index,
                        initial_entity,
                    } => {
                        let mut updated = initial_entity.clone();
                        apply_handle_drag(&mut updated.kind, *index, ts, price, shift);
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
                if self.drag.take().is_some() {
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
    ) -> PointerAction {
        match event.kind {
            PointerEventKind::ContextMenu if self.placement.is_some() => {
                if let Some(stage) = self.placement.take() {
                    shapes.remove(stage.shape_id());
                }
                self.tool = DrawingTool::Select;
                PointerAction::Consume
            }
            PointerEventKind::Up if self.placement.is_some() => PointerAction::Consume,
            PointerEventKind::Down if event.button == Some(MouseButton::Left) => {
                let in_pane = event.pane.as_ref() == Some(shapes.pane());
                let valid_coords = event.timestamp.zip(event.value.filter(|v| v.is_finite()));
                let Some(stage) = self.placement else {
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
                                ShapeKind::HorizontalLine { price }
                            }
                            DrawingTool::VerticalLine => {
                                let Some(timestamp) = event.timestamp else {
                                    return PointerAction::Propagate;
                                };
                                ShapeKind::VerticalLine { timestamp }
                            }
                            DrawingTool::HorizontalRay => {
                                let Some((ts, price)) = valid_coords else {
                                    return PointerAction::Propagate;
                                };
                                ShapeKind::HorizontalRay {
                                    anchor: ShapeAnchor::new(ts, price),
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
                    let start = ShapeAnchor::new(ts, price);
                    let mut entity = ShapeEntity::new(draft_kind(tool, start, start, 0.0, start));
                    entity.style = self.default_style.clone();
                    if let Ok(shape_id) = shapes.try_add_selected(entity) {
                        self.placement = Some(PlacementStage::SecondAnchor {
                            shape_id,
                            tool,
                            start,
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
                match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool,
                        start,
                    } => {
                        let end =
                            constrain_anchor_with_shift(start, ts, price, event.modifiers.shift);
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
                        self.finish_commit();
                        PointerAction::Consume
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        start,
                        end,
                    } => {
                        let offset_price = parallel_channel_offset(start, end, ts, price);
                        let retracement = ShapeAnchor::new(ts, price);
                        if matches!(
                            shapes.try_update_draft_geometry(
                                shape_id,
                                start,
                                end,
                                offset_price,
                                retracement,
                            ),
                            Err(OverlayError::ShapeNotFound { .. })
                        ) {
                            self.clear_stale_placement();
                            return PointerAction::Propagate;
                        }
                        self.finish_commit();
                        PointerAction::Consume
                    }
                }
            }
            PointerEventKind::Move => {
                let Some(stage) = self.placement else {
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
                let update_res = match stage {
                    PlacementStage::SecondAnchor {
                        shape_id,
                        tool: _,
                        start,
                    } => {
                        let end =
                            constrain_anchor_with_shift(start, ts, price, event.modifiers.shift);
                        shapes.try_update_draft_geometry(shape_id, start, end, 0.0, end)
                    }
                    PlacementStage::ThirdAnchor {
                        shape_id,
                        start,
                        end,
                    } => {
                        let offset_price = parallel_channel_offset(start, end, ts, price);
                        let retracement = ShapeAnchor::new(ts, price);
                        shapes.try_update_draft_geometry(
                            shape_id,
                            start,
                            end,
                            offset_price,
                            retracement,
                        )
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
        if shapes.try_add_selected(entity).is_ok() {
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
    }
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
        ShapeKind::TrendLine { start, end, .. }
        | ShapeKind::Rect { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. } => {
            if index == 0 {
                *start = constrain_anchor_with_shift(*end, ts, price, shift);
            } else if index == 1 {
                *end = constrain_anchor_with_shift(*start, ts, price, shift);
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
            0 => *start = constrain_anchor_with_shift(*end, ts, price, shift),
            1 => *end = constrain_anchor_with_shift(*start, ts, price, shift),
            2 => *retracement = constrain_anchor_with_shift(*end, ts, price, shift),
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
        | ShapeKind::PriceDateRange { start, end, .. } => {
            start.timestamp = start.timestamp.saturating_add(dt);
            start.price += dp;
            end.timestamp = end.timestamp.saturating_add(dt);
            end.price += dp;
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
