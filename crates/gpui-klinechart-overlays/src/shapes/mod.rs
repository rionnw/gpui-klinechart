//! Interactive domain-anchored drawing tools (`ShapesPrimitive`) and optional
//! drag/selection state helper (`ShapesInteractionHelper`).

mod controller;
mod geometry;
mod paint;
#[cfg(test)]
mod tests;
mod types;

pub use controller::{
    DrawingTool, MagnetMode, ShapeInteractionOutcome, ShapesInteractionHelper,
    snap_anchor_to_store, snap_anchor_to_store_weak,
};
pub use geometry::{AnchoredVwapPoint, compute_anchored_vwap};
pub use types::{
    MarqueeSelection, MeasureOverlay, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle,
    VwapPriceSource,
};

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass,
    PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, ShapeId, validate_count, validate_finite, validate_pane, validate_range,
};
use crate::stroke::bounds_contains;

use geometry::{
    body_cursor, for_each_handle, handle_cursor, hit_test_shape_body, shape_screen_rect,
};
use paint::{
    apply_highlight_alpha, measure_accent_color, paint_handles, paint_hover_halo,
    paint_marquee_box, paint_measure_overlay, paint_shape, push_time_axis_pair, shape_accent_color,
};
use types::{
    DEFAULT_AXIS_HIGHLIGHT_ALPHA, HANDLE_HIT_RADIUS, HANDLE_RADIUS, MAX_HANDLE_RADIUS,
    MAX_POLYLINE_POINTS, MIN_HANDLE_RADIUS, SHAPE_HIT_PREFIX, ShapeRecord,
};

type ShapeVisibilityFilter = Arc<dyn Fn(ShapeId, &ShapeEntity) -> bool + Send + Sync>;

/// Pane-scoped `AboveSeries` primitive managing interactive drawing tools.
#[derive(Clone)]
pub struct ShapesPrimitive {
    pane: PaneId,
    visible: bool,
    visibility_filter: Option<ShapeVisibilityFilter>,
    next_id: u64,
    entries: Vec<ShapeRecord>,
    selected: Vec<ShapeId>,
    hovered: Option<(ShapeId, ShapeHit)>,
    measure_overlay: Option<MeasureOverlay>,
    marquee: Option<MarqueeSelection>,
    show_axis_labels: bool,
    show_axis_highlights: bool,
    axis_highlight_alpha: u8,
    handle_radius: f32,
    handle_fill_color: Option<Color>,
    handle_border_color: Option<Color>,
}

impl fmt::Debug for ShapesPrimitive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapesPrimitive")
            .field("pane", &self.pane)
            .field("visible", &self.visible)
            .field("has_visibility_filter", &self.visibility_filter.is_some())
            .field("next_id", &self.next_id)
            .field("entries", &self.entries)
            .field("selected", &self.selected)
            .field("hovered", &self.hovered)
            .field("measure_overlay", &self.measure_overlay)
            .field("marquee", &self.marquee)
            .field("show_axis_labels", &self.show_axis_labels)
            .field("show_axis_highlights", &self.show_axis_highlights)
            .field("axis_highlight_alpha", &self.axis_highlight_alpha)
            .field("handle_radius", &self.handle_radius)
            .field("handle_fill_color", &self.handle_fill_color)
            .field("handle_border_color", &self.handle_border_color)
            .finish()
    }
}

impl Default for ShapesPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapesPrimitive {
    /// Creates an empty shapes collection targeting [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self::try_new(PaneId::Main).expect("main pane is always valid")
    }

    /// Creates an empty shapes collection targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            visible: true,
            visibility_filter: None,
            next_id: 0,
            entries: Vec::new(),
            selected: Vec::new(),
            hovered: None,
            measure_overlay: None,
            marquee: None,
            show_axis_labels: false,
            show_axis_highlights: true,
            axis_highlight_alpha: DEFAULT_AXIS_HIGHLIGHT_ALPHA,
            handle_radius: HANDLE_RADIUS,
            handle_fill_color: None,
            handle_border_color: None,
        })
    }

    /// Returns whether this shapes overlay is visible across plot, axis tags,
    /// highlights, hit-testing, and autoscale.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all shapes, handles, tags, highlights, hits, and
    /// autoscale contributions owned by this primitive.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Installs or clears a read-only visibility predicate evaluated during
    /// painting, axis-tag collection, hit-testing, and autoscale without
    /// mutating each shape's [`ShapeEntity::visible`] flag.
    #[allow(clippy::type_complexity)]
    pub fn set_visibility_filter(
        &mut self,
        filter: Option<Arc<dyn Fn(ShapeId, &ShapeEntity) -> bool + Send + Sync>>,
    ) {
        self.visibility_filter = filter;
    }

    /// Returns `true` when a read-only visibility filter is currently installed.
    #[must_use]
    pub fn has_visibility_filter(&self) -> bool {
        self.visibility_filter.is_some()
    }

    /// Returns whether `id` exists and is effectively visible after combining
    /// [`Self::is_visible`], [`ShapeEntity::visible`], and any installed
    /// visibility filter.
    #[must_use]
    pub fn is_shape_effectively_visible(&self, id: ShapeId) -> bool {
        self.entries
            .iter()
            .find(|r| r.id == id)
            .is_some_and(|record| self.record_visible(record))
    }

    fn record_visible(&self, record: &ShapeRecord) -> bool {
        if !self.visible || !record.entity.visible {
            return false;
        }
        match self.visibility_filter {
            Some(ref filter) => filter(record.id, &record.entity),
            None => true,
        }
    }

    /// Returns the currently hovered `(ShapeId, ShapeHit)`, if any.
    #[must_use]
    pub fn hovered(&self) -> Option<(ShapeId, ShapeHit)> {
        self.hovered
    }

    /// Sets or clears the hovered shape target for halo rendering and handle pre-reveal.
    /// Returns `true` when hover state changed.
    pub fn set_hovered(&mut self, hovered: Option<(ShapeId, ShapeHit)>) -> bool {
        let filtered = hovered.filter(|(id, _)| self.entries.iter().any(|r| r.id == *id));
        if self.hovered != filtered {
            self.hovered = filtered;
            true
        } else {
            false
        }
    }

    /// Returns the active ephemeral `Shift+Click` quick measure overlay, if any.
    #[must_use]
    pub fn measure_overlay(&self) -> Option<MeasureOverlay> {
        self.measure_overlay
    }

    /// Sets or clears the ephemeral `Shift+Click` quick measure overlay.
    pub fn set_measure_overlay(&mut self, overlay: Option<MeasureOverlay>) {
        self.measure_overlay = overlay;
    }

    /// Returns the active transient marquee selection box, if any.
    #[must_use]
    pub fn marquee(&self) -> Option<MarqueeSelection> {
        self.marquee
    }

    /// Sets or clears the active transient marquee selection box.
    pub fn set_marquee(&mut self, marquee: Option<MarqueeSelection>) {
        self.marquee = marquee;
    }

    /// Atomically validates and sets the visual radius (in logical pixels,
    /// `1.0..=24.0`) of selection anchor handles.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidRange`] if `radius` is non-finite or
    /// outside `1.0..=24.0`, leaving the previous radius unchanged.
    pub fn try_set_handle_radius(&mut self, radius: f32) -> Result<(), OverlayError> {
        validate_range(
            "handle_radius",
            radius,
            MIN_HANDLE_RADIUS,
            MAX_HANDLE_RADIUS,
        )?;
        self.handle_radius = radius;
        Ok(())
    }

    /// Returns the selection handle radius in logical pixels.
    #[must_use]
    pub fn handle_radius(&self) -> f32 {
        self.handle_radius
    }

    /// Overrides the inner fill and outer border colors of selection handles
    /// (`None` uses the theme background and shape stroke color, respectively).
    pub fn set_handle_colors(&mut self, fill: Option<Color>, border: Option<Color>) {
        self.handle_fill_color = fill;
        self.handle_border_color = border;
    }

    /// Returns the configured selection handle inner fill color override, if any.
    #[must_use]
    pub fn handle_fill_color(&self) -> Option<Color> {
        self.handle_fill_color
    }

    /// Returns the configured selection handle outer border color override, if any.
    #[must_use]
    pub fn handle_border_color(&self) -> Option<Color> {
        self.handle_border_color
    }

    /// Returns whether right value-axis and bottom time-axis anchor pills are shown.
    #[must_use]
    pub fn shows_axis_labels(&self) -> bool {
        self.show_axis_labels
    }

    /// Shows or hides right value-axis and bottom time-axis anchor pills.
    pub fn set_show_axis_labels(&mut self, show: bool) {
        self.show_axis_labels = show;
    }

    /// Returns whether translucent range bands are painted on the value and
    /// time axes while a multi-anchor shape is selected or being drawn.
    #[must_use]
    pub fn shows_axis_highlights(&self) -> bool {
        self.show_axis_highlights
    }

    /// Shows or hides translucent range bands on the value and time axes.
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
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is invalid, leaving existing shapes
    /// and the current selection unchanged.
    pub fn try_add_selected(&mut self, entity: ShapeEntity) -> Result<ShapeId, OverlayError> {
        let id = self.try_add(entity)?;
        self.set_selected(Some(id));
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

    /// Atomically mutates an existing shape in place via a clone-validate-commit
    /// transaction.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::ShapeNotFound`] if `id` is unknown (without
    /// calling `f`), or a validation error if the mutated entity is invalid.
    pub fn try_mutate(
        &mut self,
        id: ShapeId,
        f: impl FnOnce(&mut ShapeEntity),
    ) -> Result<(), OverlayError> {
        let Some(idx) = self.entries.iter().position(|r| r.id == id) else {
            return Err(OverlayError::ShapeNotFound { shape_id: id });
        };
        let mut candidate = self.entries[idx].entity.clone();
        f(&mut candidate);
        candidate.validate()?;
        self.entries[idx].entity = candidate;
        Ok(())
    }

    /// Clones an existing shape under a fresh [`ShapeId`], leaving the original
    /// shape and current selection untouched.
    pub fn duplicate(&mut self, id: ShapeId) -> Option<ShapeId> {
        let entity = self.get(id)?.clone();
        self.try_add(entity).ok()
    }

    /// Moves `id` to the topmost draw position. Returns `(from_index, to_index)`
    /// if the shape moved.
    pub fn bring_to_front(&mut self, id: ShapeId) -> Option<(usize, usize)> {
        let from = self.entries.iter().position(|r| r.id == id)?;
        let to = self.entries.len() - 1;
        if from == to {
            return None;
        }
        let rec = self.entries.remove(from);
        self.entries.push(rec);
        Some((from, to))
    }

    /// Moves `id` to the bottommost draw position. Returns `(from_index, to_index)`
    /// if the shape moved.
    pub fn send_to_back(&mut self, id: ShapeId) -> Option<(usize, usize)> {
        let from = self.entries.iter().position(|r| r.id == id)?;
        if from == 0 {
            return None;
        }
        let rec = self.entries.remove(from);
        self.entries.insert(0, rec);
        Some((from, 0))
    }

    /// Moves `id` one slot forward (towards the top). Returns `(from_index, to_index)`
    /// if the shape moved.
    pub fn move_forward(&mut self, id: ShapeId) -> Option<(usize, usize)> {
        let from = self.entries.iter().position(|r| r.id == id)?;
        if from + 1 >= self.entries.len() {
            return None;
        }
        self.entries.swap(from, from + 1);
        Some((from, from + 1))
    }

    /// Moves `id` one slot backward (towards the back). Returns `(from_index, to_index)`
    /// if the shape moved.
    pub fn move_backward(&mut self, id: ShapeId) -> Option<(usize, usize)> {
        let from = self.entries.iter().position(|r| r.id == id)?;
        if from == 0 {
            return None;
        }
        self.entries.swap(from, from - 1);
        Some((from, from - 1))
    }

    pub(super) fn move_to_index(&mut self, id: ShapeId, target_index: usize) -> bool {
        let Some(from) = self.entries.iter().position(|r| r.id == id) else {
            return false;
        };
        let to = target_index.min(self.entries.len().saturating_sub(1));
        if from == to {
            return false;
        }
        let rec = self.entries.remove(from);
        self.entries.insert(to, rec);
        true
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
            }
            | ShapeKind::PriceRange {
                start: s, end: e, ..
            }
            | ShapeKind::DateRange {
                start: s, end: e, ..
            }
            | ShapeKind::Arrow {
                start: s, end: e, ..
            }
            | ShapeKind::Ellipse {
                start: s, end: e, ..
            } => {
                *s = start;
                *e = end;
            }
            ShapeKind::RiskReward {
                entry,
                stop_loss,
                take_profit,
                ..
            } => {
                *entry = start;
                *take_profit = end;
                *stop_loss = controller::default_risk_reward_stop_loss(start, end);
            }
            ShapeKind::Polyline { points, .. } | ShapeKind::Brush { points, .. } => {
                *points = vec![start, end];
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
            ShapeKind::Triangle { a, b, c, .. } => {
                *a = start;
                *b = end;
                *c = retracement;
            }
            ShapeKind::HorizontalRay { anchor }
            | ShapeKind::CrossLine { anchor }
            | ShapeKind::TextCallout { anchor, .. } => {
                *anchor = start;
            }
            ShapeKind::HorizontalLine { price } => {
                *price = start.price;
            }
            ShapeKind::VerticalLine { timestamp } => {
                *timestamp = start.timestamp;
            }
            ShapeKind::AnchoredVwap {
                anchor_timestamp, ..
            } => {
                *anchor_timestamp = start.timestamp;
            }
        }
        Ok(())
    }

    pub(super) fn try_update_polyline_draft(
        &mut self,
        id: ShapeId,
        points: Vec<ShapeAnchor>,
    ) -> Result<(), OverlayError> {
        validate_count("polyline.points", points.len(), 2, MAX_POLYLINE_POINTS)?;
        for pt in &points {
            pt.validate("polyline.point.price")?;
        }
        let Some(record) = self.entries.iter_mut().find(|r| r.id == id) else {
            return Err(OverlayError::ShapeNotFound { shape_id: id });
        };
        match &mut record.entity.kind {
            ShapeKind::Polyline { points: dst, .. } | ShapeKind::Brush { points: dst, .. } => {
                *dst = points;
            }
            _ => {}
        }
        Ok(())
    }

    /// Appends a single anchor to a `Brush` draft stroke in O(1) amortized time.
    pub(super) fn try_append_brush_draft_point(
        &mut self,
        id: ShapeId,
        anchor: ShapeAnchor,
    ) -> Result<(), OverlayError> {
        anchor.validate("brush.point.price")?;
        let Some(record) = self.entries.iter_mut().find(|r| r.id == id) else {
            return Err(OverlayError::ShapeNotFound { shape_id: id });
        };
        if let ShapeKind::Brush { points: dst, .. } = &mut record.entity.kind
            && dst.len() < MAX_POLYLINE_POINTS
        {
            dst.push(anchor);
        }
        Ok(())
    }

    /// Re-inserts `entity` under its exact previous `id` at `index` (clamped)
    /// so undo/redo preserves both stable [`ShapeId`] and exact Z-order.
    pub(super) fn restore_with_id_at(&mut self, id: ShapeId, index: usize, entity: ShapeEntity) {
        if let Some(record) = self.entries.iter_mut().find(|r| r.id == id) {
            record.entity = entity;
        } else {
            let insert_at = index.min(self.entries.len());
            self.entries.insert(insert_at, ShapeRecord { id, entity });
        }
        if self.next_id <= id.0 {
            self.next_id = id.0.saturating_add(1);
        }
    }

    pub(super) fn index_of(&self, id: ShapeId) -> Option<usize> {
        self.entries.iter().position(|r| r.id == id)
    }

    /// Removes the shape with `id`, clearing it from selection/hover if present.
    pub fn remove(&mut self, id: ShapeId) -> Option<ShapeEntity> {
        let idx = self.entries.iter().position(|r| r.id == id)?;
        self.selected.retain(|s| *s != id);
        if self.hovered.is_some_and(|(h, _)| h == id) {
            self.hovered = None;
        }
        Some(self.entries.remove(idx).entity)
    }

    /// Removes all shapes and clears selection, hover, marquee, and measure overlay.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.selected.clear();
        self.hovered = None;
        self.marquee = None;
        self.measure_overlay = None;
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

    /// Returns the primary (most recently selected) shape identifier, if any.
    #[must_use]
    pub fn selected(&self) -> Option<ShapeId> {
        self.selected.last().copied()
    }

    /// Returns all currently selected shape identifiers in selection order.
    #[must_use]
    pub fn selected_ids(&self) -> &[ShapeId] {
        &self.selected
    }

    /// Returns `true` when `id` is currently selected.
    #[must_use]
    pub fn is_selected(&self, id: ShapeId) -> bool {
        self.selected.contains(&id)
    }

    /// Sets or clears single selection (unknown IDs clear selection).
    pub fn set_selected(&mut self, selected: Option<ShapeId>) {
        self.selected.clear();
        if let Some(id) = selected
            && self.entries.iter().any(|r| r.id == id)
        {
            self.selected.push(id);
        }
    }

    /// Replaces the selection set with deduplicated existing IDs.
    pub fn set_selected_ids(&mut self, ids: &[ShapeId]) {
        self.selected.clear();
        for &id in ids {
            if self.entries.iter().any(|r| r.id == id) && !self.selected.contains(&id) {
                self.selected.push(id);
            }
        }
    }

    /// Toggles membership of `id` in the selection set. Returns `true` if `id`
    /// is now selected.
    pub fn toggle_selected(&mut self, id: ShapeId) -> bool {
        if let Some(pos) = self.selected.iter().position(|s| *s == id) {
            self.selected.remove(pos);
            false
        } else if self.entries.iter().any(|r| r.id == id) {
            self.selected.push(id);
            true
        } else {
            false
        }
    }

    /// Clears all selected shapes.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// Target pane of this shapes primitive.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Returns the union screen-space bounding box of the currently selected
    /// visible shape(s) in GPUI window coordinates (useful for positioning a
    /// host floating toolbar). Returns `None` before layout, when nothing is
    /// selected, or when no selected shape is visible/projectable.
    #[must_use]
    pub fn selected_screen_bounds(&self, chart: &KLineChart) -> Option<Bounds<Pixels>> {
        if !self.visible || self.selected.is_empty() {
            return None;
        }
        let metrics = chart.layout_metrics()?;
        let local_pane = metrics.pane_rect(&self.pane)?;
        let origin_x = f32::from(metrics.container_bounds.origin.x) as f64;
        let origin_y = f32::from(metrics.container_bounds.origin.y) as f64;
        let px0 = origin_x + f32::from(local_pane.origin.x) as f64;
        let py0 = origin_y + f32::from(local_pane.origin.y) as f64;
        let px1 = px0 + f32::from(local_pane.size.width) as f64;
        let py1 = py0 + f32::from(local_pane.size.height) as f64;

        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        chart.with_bar_store(|store| {
            for &id in &self.selected {
                let Some(record) = self.entries.iter().find(|r| r.id == id) else {
                    continue;
                };
                if !self.record_visible(record) {
                    continue;
                }
                if let Some((l, t, r, b)) = shape_screen_rect(
                    &record.entity.kind,
                    (px0, py0, px1, py1),
                    |ts| chart.time_to_x(ts),
                    |val| chart.value_to_y(&self.pane, val),
                    Some(store),
                ) {
                    min_x = min_x.min(l);
                    min_y = min_y.min(t);
                    max_x = max_x.max(r);
                    max_y = max_y.max(b);
                }
            }
        });

        if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
            return None;
        }
        let clamped_l = min_x.max(px0);
        let clamped_t = min_y.max(py0);
        let clamped_r = max_x.min(px1);
        let clamped_b = max_y.min(py1);
        if clamped_r < clamped_l || clamped_b < clamped_t {
            return None;
        }
        Some(Bounds::new(
            point(px(clamped_l as f32), px(clamped_t as f32)),
            size(
                px((clamped_r - clamped_l).max(1.0) as f32),
                px((clamped_b - clamped_t).max(1.0) as f32),
            ),
        ))
    }

    /// Selects all visible unlocked shapes enclosed inside `marquee` (window coords).
    pub(super) fn select_in_marquee(
        &mut self,
        marquee: MarqueeSelection,
        pane_rect: (f64, f64, f64, f64),
        time_to_x: impl Fn(i64) -> Option<f64>,
        value_to_y: impl Fn(f64) -> Option<f64>,
        store: Option<&gpui_klinechart::core::BarStore>,
    ) {
        let m = marquee.normalized();
        self.selected.clear();
        for record in &self.entries {
            if !self.record_visible(record) || record.entity.locked {
                continue;
            }
            if let Some(rect) = shape_screen_rect(
                &record.entity.kind,
                pane_rect,
                &time_to_x,
                &value_to_y,
                store,
            ) && geometry::rect_enclosed_or_intersects(rect, m)
            {
                self.selected.push(record.id);
            }
        }
    }

    fn collect_axis_tag_entries(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        out: &mut Vec<(Option<usize>, f64, f64)>,
    ) {
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let mut prices: [f64; 3] = [0.0; 3];
        if self.show_axis_labels {
            for (record_idx, record) in self.entries.iter().enumerate() {
                if !self.record_visible(record) {
                    continue;
                }
                let is_selected = self.is_selected(record.id);
                let count = match &record.entity.kind {
                    ShapeKind::HorizontalLine { price } => {
                        prices[0] = *price;
                        1
                    }
                    ShapeKind::HorizontalRay { anchor } | ShapeKind::CrossLine { anchor } => {
                        prices[0] = anchor.price;
                        1
                    }
                    ShapeKind::TrendLine { start, end, .. }
                    | ShapeKind::Rect { start, end, .. }
                    | ShapeKind::FibRetracement { start, end, .. }
                    | ShapeKind::PriceDateRange { start, end, .. }
                    | ShapeKind::PriceRange { start, end, .. }
                    | ShapeKind::DateRange { start, end, .. }
                    | ShapeKind::Arrow { start, end, .. }
                    | ShapeKind::Ellipse { start, end, .. }
                        if is_selected =>
                    {
                        prices[0] = start.price;
                        prices[1] = end.price;
                        2
                    }
                    ShapeKind::RiskReward {
                        entry,
                        stop_loss,
                        take_profit,
                        ..
                    } if is_selected => {
                        prices[0] = entry.price;
                        prices[1] = stop_loss.price;
                        prices[2] = take_profit.price;
                        3
                    }
                    ShapeKind::Triangle { a, b, c, .. } if is_selected => {
                        prices[0] = a.price;
                        prices[1] = b.price;
                        prices[2] = c.price;
                        3
                    }
                    ShapeKind::Polyline { .. } | ShapeKind::Brush { .. } if is_selected => {
                        if let Some((min_price, max_price)) = record.entity.kind.price_bounds() {
                            prices[0] = min_price;
                            prices[1] = max_price;
                            2
                        } else {
                            0
                        }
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
                        out.push((Some(record_idx), y, price));
                    }
                }
            }
        }
        if let Some(measure) = self.measure_overlay {
            let mut emitted_count = 0usize;
            let mut emitted = [0.0_f64; 2];
            for price in [measure.start.price, measure.end.price] {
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
                    out.push((None, y, price));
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
        let sel_id = self.selected()?;
        let record = self.entries.iter().find(|r| r.id == sel_id)?;
        if !self.record_visible(record) {
            return None;
        }
        let (lo_price, hi_price) = match &record.entity.kind {
            ShapeKind::HorizontalLine { .. }
            | ShapeKind::HorizontalRay { .. }
            | ShapeKind::CrossLine { .. }
            | ShapeKind::TextCallout { .. }
            | ShapeKind::VerticalLine { .. }
            | ShapeKind::AnchoredVwap { .. } => return None,
            kind => kind.price_bounds()?,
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
        let sel_id = self.selected()?;
        let record = self.entries.iter().find(|r| r.id == sel_id)?;
        if !self.record_visible(record) {
            return None;
        }
        let (ts_a, ts_b) = match &record.entity.kind {
            ShapeKind::HorizontalLine { .. }
            | ShapeKind::HorizontalRay { .. }
            | ShapeKind::CrossLine { .. }
            | ShapeKind::TextCallout { .. }
            | ShapeKind::VerticalLine { .. }
            | ShapeKind::AnchoredVwap { .. } => return None,
            kind => kind.time_bounds()?,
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
        out: &mut Vec<(usize, f64, String, Hsla)>,
    ) {
        let time = ctx.time_axis_bounds();
        let time_x = f32::from(time.origin.x) as f64;
        let time_w = f32::from(time.size.width) as f64;
        let time_h = f32::from(time.size.height) as f64;
        if time_w <= 0.0 || time_h <= 0.0 {
            return;
        }
        let time_right = time_x + time_w;
        for (record_idx, record) in self.entries.iter().enumerate() {
            if !self.record_visible(record) {
                continue;
            }
            let accent = shape_accent_color(&record.entity, ctx);
            let is_selected = self.is_selected(record.id);
            match &record.entity.kind {
                ShapeKind::VerticalLine { timestamp } => {
                    if let Some(x) = ctx.timestamp_to_x(*timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record_idx, x, ctx.format_time(*timestamp), accent));
                    }
                }
                ShapeKind::CrossLine { anchor } => {
                    if let Some(x) = ctx.timestamp_to_x(anchor.timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record_idx, x, ctx.format_time(anchor.timestamp), accent));
                    }
                }
                ShapeKind::AnchoredVwap {
                    anchor_timestamp, ..
                } if is_selected => {
                    if let Some(x) = ctx.timestamp_to_x(*anchor_timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record_idx, x, ctx.format_time(*anchor_timestamp), accent));
                    }
                }
                ShapeKind::HorizontalRay { anchor } | ShapeKind::TextCallout { anchor, .. }
                    if is_selected =>
                {
                    if let Some(x) = ctx.timestamp_to_x(anchor.timestamp)
                        && x >= time_x
                        && x <= time_right
                    {
                        out.push((record_idx, x, ctx.format_time(anchor.timestamp), accent));
                    }
                }
                kind if is_selected => {
                    if let Some((min_ts, max_ts)) = kind.time_bounds() {
                        push_time_axis_pair(
                            record_idx,
                            min_ts,
                            max_ts,
                            (time_x, time_right),
                            accent,
                            ctx,
                            out,
                        );
                    }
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
        if !self.visible {
            return None;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for record in &self.entries {
            if !self.record_visible(record) || !record.entity.include_in_autoscale {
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
        (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
    }

    fn autoscale_margins(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        if !self.visible {
            return (0.0, 0.0);
        }
        let mut top_px = 0.0_f64;
        let mut bottom_px = 0.0_f64;
        for record in &self.entries {
            if !self.record_visible(record) || !record.entity.include_in_autoscale {
                continue;
            }
            top_px = top_px.max(6.0);
            bottom_px = bottom_px.max(6.0);
            match &record.entity.kind {
                ShapeKind::TextCallout { text, .. } => {
                    let fs = record
                        .entity
                        .style
                        .label_font_size
                        .unwrap_or(style.label_font_size);
                    let line_count = text.split('\n').count().max(1);
                    let half = f64::from(fs * 1.25) * line_count as f64 * 0.5 + 4.0;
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
                        let card_fs = record
                            .entity
                            .style
                            .label_font_size
                            .unwrap_or_else(|| (style.label_font_size - 1.0).max(9.0));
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
        if !self.visible {
            return;
        }
        let hovered_id = self.hovered.map(|(id, _)| id);
        // Pass 1: hover halo behind hovered non-selected shape.
        if let Some(h_id) = hovered_id
            && !self.is_selected(h_id)
            && let Some(record) = self.entries.iter().find(|r| r.id == h_id)
            && self.record_visible(record)
        {
            paint_hover_halo(&record.entity, ctx, window);
        }
        // Pass 2: all visible shape bodies in draw order.
        for record in &self.entries {
            if !self.record_visible(record) {
                continue;
            }
            paint_shape(&record.entity, ctx, window, cx);
        }
        // Pass 3: hovered shape pre-revealed handles (subtle) + selected handles topmost.
        let mut handle_pts = Vec::with_capacity(8);
        if let Some(h_id) = hovered_id
            && !self.is_selected(h_id)
            && let Some(record) = self.entries.iter().find(|r| r.id == h_id)
            && self.record_visible(record)
            && !record.entity.locked
        {
            let mut border = shape_accent_color(&record.entity, ctx);
            border.a = (border.a * 0.65).clamp(0.0, 1.0);
            let fill_inner = ctx.palette().background;
            handle_pts.clear();
            for_each_handle(&record.entity.kind, ctx, |_, coords| {
                handle_pts.push(coords)
            });
            paint_handles(
                window,
                &handle_pts,
                (f64::from(self.handle_radius) - 0.5).max(2.5),
                border,
                fill_inner,
            );
        }
        for &sel_id in &self.selected {
            let Some(record) = self.entries.iter().find(|r| r.id == sel_id) else {
                continue;
            };
            if !self.record_visible(record) {
                continue;
            }
            let stroke_color = record
                .entity
                .style
                .color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(ctx.palette().text);
            let border = self
                .handle_border_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(stroke_color);
            let fill_inner = self
                .handle_fill_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(ctx.palette().background);
            handle_pts.clear();
            for_each_handle(&record.entity.kind, ctx, |_, coords| {
                handle_pts.push(coords)
            });
            paint_handles(
                window,
                &handle_pts,
                f64::from(self.handle_radius),
                border,
                fill_inner,
            );
        }
        // Pass 4: ephemeral Shift+Click measure overlay & marquee box.
        if let Some(measure) = self.measure_overlay {
            paint_measure_overlay(measure, ctx, window, cx);
        }
        if let Some(marquee) = self.marquee {
            paint_marquee_box(window, marquee, ctx);
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if !self.visible || (!self.show_axis_labels && self.measure_overlay.is_none()) {
            return;
        }
        let mut entries = Vec::new();
        self.collect_axis_tag_entries(ctx, &mut entries);
        for (_, raw_y, _) in entries {
            out.push(raw_y);
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        if self.show_axis_highlights
            && let Some((band_bounds, tint)) = self.selected_value_highlight_band(ctx)
        {
            window.paint_quad(fill(band_bounds, tint));
        }
        // Paint the translucent blue band behind the resolved measure pills.
        if let Some(measure) = self.measure_overlay
            && let (Some(y0), Some(y1)) = (
                ctx.value_to_y(measure.start.price),
                ctx.value_to_y(measure.end.price),
            )
        {
            let axis = ctx.value_axis_bounds();
            let ax = f32::from(axis.origin.x) as f64 + 1.0;
            let aw = (f32::from(axis.size.width) as f64 - 1.0).max(1.0);
            let ay0 = f32::from(axis.origin.y) as f64;
            let ay1 = ay0 + f32::from(axis.size.height) as f64;
            let accent = measure_accent_color(ctx);
            let top = y0.min(y1).max(ay0);
            let bot = y0.max(y1).min(ay1);
            if bot - top > 0.5 {
                let tint = apply_highlight_alpha(accent, self.axis_highlight_alpha.max(40));
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(ax as f32), px(top as f32)),
                        size(px(aw as f32), px((bot - top) as f32)),
                    ),
                    tint,
                ));
            }
        }
        if self.show_axis_labels || self.measure_overlay.is_some() {
            let mut entries = Vec::new();
            self.collect_axis_tag_entries(ctx, &mut entries);
            let measure_accent = measure_accent_color(ctx);
            for (idx, (record_opt, raw_y, price)) in entries.into_iter().enumerate() {
                let bg = match record_opt {
                    Some(record_idx) => shape_accent_color(&self.entries[record_idx].entity, ctx),
                    None => measure_accent,
                };
                let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                let resolved_y = ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y);
                let text = ctx.format_value(price);
                ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
            }
        }
    }

    fn paint_time_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        if self.show_axis_highlights
            && let Some((band_bounds, tint)) = self.selected_time_highlight_band(ctx)
        {
            window.paint_quad(fill(band_bounds, tint));
        }
        if self.show_axis_labels {
            let mut entries = Vec::new();
            self.collect_time_axis_tag_entries(ctx, &mut entries);
            let backdrop = ctx.palette().background;
            for (_, resolved_x, label, bg) in entries {
                let fg = contrasting_text_color_over(bg, backdrop);
                ctx.paint_time_axis_tag(resolved_x, &label, bg, fg, window, cx);
            }
        }
        if let Some(measure) = self.measure_overlay
            && let (Some(x0), Some(x1)) = (
                ctx.timestamp_to_x(measure.start.timestamp),
                ctx.timestamp_to_x(measure.end.timestamp),
            )
        {
            let time = ctx.time_axis_bounds();
            let tx = f32::from(time.origin.x) as f64;
            let ty = f32::from(time.origin.y) as f64;
            let tw = f32::from(time.size.width) as f64;
            let th = f32::from(time.size.height) as f64;
            if tw > 0.0 && th > 0.0 {
                let tr = tx + tw;
                let accent = measure_accent_color(ctx);
                let l = x0.min(x1).max(tx);
                let r = x0.max(x1).min(tr);
                if r - l > 0.5 {
                    let tint = apply_highlight_alpha(accent, self.axis_highlight_alpha.max(40));
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(l as f32), px(ty as f32)),
                            size(px((r - l) as f32), px(th as f32)),
                        ),
                        tint,
                    ));
                }
                let fg = contrasting_text_color_over(accent, ctx.palette().background);
                let mut pairs = Vec::with_capacity(2);
                push_time_axis_pair(
                    0,
                    measure.start.timestamp,
                    measure.end.timestamp,
                    (tx, tr),
                    accent,
                    ctx,
                    &mut pairs,
                );
                for (_, rx, label, bg) in pairs {
                    ctx.paint_time_axis_tag(rx, &label, bg, fg, window, cx);
                }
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
        if pass == PrimitiveHitPass::TimeAxis {
            if !self.show_axis_labels {
                return None;
            }
            let mut entries = Vec::new();
            self.collect_time_axis_tag_entries(ctx, &mut entries);
            for (record_idx, resolved_x, label, _) in entries.into_iter().rev() {
                if bounds_contains(ctx.time_axis_tag_bounds(resolved_x, &label), pt) {
                    let record = &self.entries[record_idx];
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", record.id.get())),
                        Some(body_cursor(&record.entity)),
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
            for (idx, (record_opt, raw_y, _)) in entries.into_iter().enumerate().rev() {
                let Some(record_idx) = record_opt else {
                    continue;
                };
                let resolved_y = if idx < tag_count {
                    ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y)
                } else {
                    raw_y
                };
                if bounds_contains(ctx.value_axis_tag_bounds(resolved_y), pt) {
                    let record = &self.entries[record_idx];
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", record.id.get())),
                        Some(body_cursor(&record.entity)),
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

        // Priority 1: handles of currently selected shape(s) (most recent first, zero-alloc).
        let hit_radius = f64::from(self.handle_radius).max(HANDLE_HIT_RADIUS);
        for &sel_id in self.selected.iter().rev() {
            let Some(record) = self.entries.iter().find(|r| r.id == sel_id) else {
                continue;
            };
            if !self.record_visible(record) {
                continue;
            }
            let mut hit_idx: Option<usize> = None;
            for_each_handle(&record.entity.kind, ctx, |idx, (hx, hy)| {
                if (pt.0 - hx).hypot(pt.1 - hy) <= hit_radius {
                    hit_idx = Some(idx);
                }
            });
            if let Some(idx) = hit_idx {
                return Some(PrimitiveHit::new(
                    Cow::Owned(format!(
                        "{SHAPE_HIT_PREFIX}{}:handle:{idx}",
                        record.id.get()
                    )),
                    Some(handle_cursor(&record.entity, idx, ctx)),
                ));
            }
        }

        // Priority 2: shape bodies in reverse draw order (zero-alloc).
        for record in self.entries.iter().rev() {
            if !self.record_visible(record) {
                continue;
            }
            if hit_test_shape_body(&record.entity, pt, ctx) {
                return Some(PrimitiveHit::new(
                    Cow::Owned(format!("{SHAPE_HIT_PREFIX}{}:body", record.id.get())),
                    Some(body_cursor(&record.entity)),
                ));
            }
        }
        None
    }
}
