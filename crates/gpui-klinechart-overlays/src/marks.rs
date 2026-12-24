//! Bar markers and time-axis event badges (`MarksPrimitive`).

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Corners, CursorStyle, FontWeight, Hsla, PathBuilder, Pixels, Point, TextAlign,
    Window, fill, point, px, size,
};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, Color, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, validate_finite, validate_non_empty_id, validate_pane, validate_positive,
    validate_range,
};

const BAR_MARK_HIT_PREFIX: &str = "mark:bar:";
const TIMESCALE_MARK_HIT_PREFIX: &str = "mark:time:";
const DEFAULT_TIMESCALE_BUBBLE_RADIUS: f32 = 9.0;
const MIN_TIMESCALE_BUBBLE_RADIUS: f32 = 4.0;
const MAX_TIMESCALE_BUBBLE_RADIUS: f32 = 32.0;
const TIMESCALE_BUBBLE_BOTTOM_PAD: f64 = 12.0;
const TIMESCALE_CLUSTER_MIN_GAP: f64 = 26.0;
const MAX_TOOLTIP_FONT_SIZE: f32 = 64.0;
const TOOLTIP_PAD_X: f64 = 8.0;
const TOOLTIP_PAD_Y: f64 = 5.0;
const TOOLTIP_GAP: f64 = 8.0;
const TOOLTIP_EDGE_PAD: f64 = 4.0;

/// Vertical anchor for a [`BarMark`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MarkPosition {
    /// Offset above the bar's high price (or scalar value).
    AboveBar,
    /// Offset below the bar's low price (or scalar value).
    BelowBar,
    /// Centered at the bar's close price (or scalar value).
    InBar,
    /// Anchored at an explicit price/value.
    AtPrice(f64),
}

/// Geometric shape painted for a [`BarMark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MarkShape {
    /// Solid circle.
    Circle,
    /// Solid square.
    Square,
    /// Solid 45-degree diamond.
    Diamond,
    /// Upward-pointing triangle.
    ArrowUp,
    /// Downward-pointing triangle.
    ArrowDown,
}

/// Marker anchored to a bar timestamp inside a pane's plot area.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BarMark {
    /// Non-empty unique identifier within this [`MarksPrimitive`].
    pub id: String,
    /// Anchor timestamp.
    pub timestamp: i64,
    /// Vertical anchor mode.
    pub position: MarkPosition,
    /// Marker glyph shape.
    pub shape: MarkShape,
    /// Optional explicit color; `None` resolves semantically from `position`/`shape`.
    pub color: Option<Color>,
    /// Glyph diameter in logical pixels (must be finite and `> 0`).
    pub size: f32,
    /// Optional short label rendered next to the glyph.
    pub text: Option<String>,
    /// Optional hover tooltip text for host consumption.
    pub tooltip: Option<String>,
}

/// Circular event badge painted along the bottom strip inside the target
/// pane's plot area (matching Lightweight Charts).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TimescaleMark {
    /// Non-empty unique identifier within this [`MarksPrimitive`].
    pub id: String,
    /// Anchor timestamp.
    pub timestamp: i64,
    /// Short 1–2 character badge label (e.g. `"E"`, `"D"`).
    pub label: String,
    /// Optional explicit badge color; `None` falls back to `ctx.palette().text`.
    pub color: Option<Color>,
    /// Optional hover tooltip text for host consumption.
    pub tooltip: Option<String>,
    /// Higher-priority marks surface first when nearby marks cluster together.
    pub priority: u8,
}

/// Typed hit target decoded from a [`PrimitiveHit`] produced by [`MarksPrimitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkHit<'a> {
    /// Hit a [`BarMark`] by its `id`.
    Bar(&'a str),
    /// Hit a [`TimescaleMark`] by its `id`.
    Timescale(&'a str),
}

impl<'a> MarkHit<'a> {
    /// Parses a [`PrimitiveHit`] produced by [`MarksPrimitive`].
    #[must_use]
    pub fn parse(hit: &'a PrimitiveHit) -> Option<Self> {
        if let Some(id) = hit.part_id.strip_prefix(BAR_MARK_HIT_PREFIX) {
            return Some(Self::Bar(id));
        }
        if let Some(id) = hit.part_id.strip_prefix(TIMESCALE_MARK_HIT_PREFIX) {
            return Some(Self::Timescale(id));
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimescaleClustersKey {
    store_id: u64,
    generation: u64,
    revision: u64,
    view_revision: u64,
    view_len: usize,
    visible_start: usize,
    visible_end: usize,
    first_x_bits: Option<u64>,
    last_x_bits: Option<u64>,
    plot_bounds_bits: [u32; 4],
    marks_revision: u64,
    radius_bits: u64,
}

#[derive(Debug, Clone)]
struct CachedTimescaleCluster {
    primary_idx: usize,
    anchor_x: f64,
    cy: f64,
    member_indices: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
struct CachedTimescaleClusters {
    key: Option<TimescaleClustersKey>,
    clusters: Rc<[CachedTimescaleCluster]>,
}

/// Pane-scoped `AboveSeries` primitive for bar markers and in-plot bottom
/// event bubbles.
#[derive(Debug, Clone)]
pub struct MarksPrimitive {
    pane: PaneId,
    visible: bool,
    bar_marks: Vec<BarMark>,
    timescale_marks: Vec<TimescaleMark>,
    marks_revision: u64,
    hovered_timescale_id: Option<String>,
    hovered_bar_id: Option<String>,
    show_bar_marks: bool,
    show_timescale_marks: bool,
    show_tooltips: bool,
    tooltip_font_size: Option<f32>,
    tooltip_background: Option<Color>,
    tooltip_border: Option<Color>,
    tooltip_text: Option<Color>,
    timescale_bubble_radius: f32,
    bar_mark_font_size: Option<f32>,
    bar_mark_text_color: Option<Color>,
    cached_clusters: RefCell<CachedTimescaleClusters>,
    #[cfg(test)]
    cluster_build_count: std::cell::Cell<usize>,
}

impl Default for MarksPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl MarksPrimitive {
    /// Creates an empty marks primitive targeting [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self::try_new(PaneId::Main).expect("main pane is always valid")
    }

    /// Creates an empty marks primitive targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            visible: true,
            bar_marks: Vec::new(),
            timescale_marks: Vec::new(),
            marks_revision: 0,
            hovered_timescale_id: None,
            hovered_bar_id: None,
            show_bar_marks: true,
            show_timescale_marks: true,
            show_tooltips: true,
            tooltip_font_size: None,
            tooltip_background: None,
            tooltip_border: None,
            tooltip_text: None,
            timescale_bubble_radius: DEFAULT_TIMESCALE_BUBBLE_RADIUS,
            bar_mark_font_size: None,
            bar_mark_text_color: None,
            cached_clusters: RefCell::new(CachedTimescaleClusters::default()),
            #[cfg(test)]
            cluster_build_count: std::cell::Cell::new(0),
        })
    }

    /// Atomically validates, sorts by timestamp, and replaces all bar marks.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] on empty/duplicate `id`, non-finite `AtPrice`,
    /// or non-positive `size`, without modifying existing marks.
    pub fn try_set_bar_marks(&mut self, mut marks: Vec<BarMark>) -> Result<(), OverlayError> {
        let mut seen = HashSet::with_capacity(marks.len());
        for mark in &marks {
            validate_non_empty_id("bar_mark.id", &mark.id)?;
            if !seen.insert(mark.id.as_str()) {
                return Err(OverlayError::DuplicateId {
                    id: mark.id.clone(),
                });
            }
            if let MarkPosition::AtPrice(price) = mark.position {
                validate_finite("bar_mark.position", price)?;
            }
            validate_positive("bar_mark.size", mark.size)?;
        }
        marks.sort_by_key(|m| m.timestamp);
        self.bar_marks = marks;
        Ok(())
    }

    /// Atomically validates, sorts by timestamp, and replaces all timescale marks.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] on empty or duplicate `id`, without modifying
    /// existing marks.
    pub fn try_set_timescale_marks(
        &mut self,
        mut marks: Vec<TimescaleMark>,
    ) -> Result<(), OverlayError> {
        let mut seen = HashSet::with_capacity(marks.len());
        for mark in &marks {
            validate_non_empty_id("timescale_mark.id", &mark.id)?;
            if !seen.insert(mark.id.as_str()) {
                return Err(OverlayError::DuplicateId {
                    id: mark.id.clone(),
                });
            }
        }
        marks.sort_by_key(|m| m.timestamp);
        self.timescale_marks = marks;
        self.marks_revision = self.marks_revision.wrapping_add(1);
        self.cached_clusters.borrow_mut().key = None;
        Ok(())
    }

    /// Sets the currently hovered timescale mark id so its bubble highlights
    /// and shows a vertical dashed guide line inside the plot.
    pub fn set_hovered_timescale_mark(&mut self, id: Option<String>) {
        self.hovered_timescale_id = id;
    }

    /// Returns the currently hovered timescale mark id, if any.
    #[must_use]
    pub fn hovered_timescale_mark(&self) -> Option<&str> {
        self.hovered_timescale_id.as_deref()
    }

    /// Sets the currently hovered bar mark id for hover tooltip display.
    pub fn set_hovered_bar_mark(&mut self, id: Option<String>) {
        self.hovered_bar_id = id;
    }

    /// Returns the currently hovered bar mark id, if any.
    #[must_use]
    pub fn hovered_bar_mark(&self) -> Option<&str> {
        self.hovered_bar_id.as_deref()
    }

    /// Returns whether this marks primitive is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all bar marks, timescale marks, tooltips, hits, and
    /// autoscale margins owned by this primitive.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns whether bar marks are painted and hit-testable.
    #[must_use]
    pub fn shows_bar_marks(&self) -> bool {
        self.show_bar_marks
    }

    /// Shows or hides bar marks.
    pub fn set_show_bar_marks(&mut self, show: bool) {
        self.show_bar_marks = show;
    }

    /// Returns whether timescale event badges are painted and hit-testable.
    #[must_use]
    pub fn shows_timescale_marks(&self) -> bool {
        self.show_timescale_marks
    }

    /// Shows or hides timescale event badges.
    pub fn set_show_timescale_marks(&mut self, show: bool) {
        self.show_timescale_marks = show;
    }

    /// Returns whether hover tooltip cards are displayed for marks carrying
    /// `tooltip: Some(...)`.
    #[must_use]
    pub fn shows_tooltips(&self) -> bool {
        self.show_tooltips
    }

    /// Shows or hides hover tooltip cards.
    pub fn set_show_tooltips(&mut self, show: bool) {
        self.show_tooltips = show;
    }

    /// Sets or clears the tooltip font size (`0 < size <= 64.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if the provided size is invalid.
    pub fn try_set_tooltip_font_size(
        &mut self,
        font_size: Option<f32>,
    ) -> Result<(), OverlayError> {
        if let Some(fs) = font_size {
            validate_positive("marks.tooltip_font_size", fs)?;
            validate_range("marks.tooltip_font_size", fs, 0.0, MAX_TOOLTIP_FONT_SIZE)?;
        }
        self.tooltip_font_size = font_size;
        Ok(())
    }

    /// Sets optional explicit tooltip colors (`None` uses active chart theme).
    pub fn set_tooltip_colors(
        &mut self,
        background: Option<Color>,
        border: Option<Color>,
        text: Option<Color>,
    ) {
        self.tooltip_background = background;
        self.tooltip_border = border;
        self.tooltip_text = text;
    }

    /// Returns the radius of timescale event bubbles in logical pixels.
    #[must_use]
    pub fn timescale_bubble_radius(&self) -> f32 {
        self.timescale_bubble_radius
    }

    /// Sets the radius of timescale event bubbles in logical pixels (`4.0..=32.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidRange`] if `radius` is non-finite or
    /// outside `4.0..=32.0`, leaving state unchanged.
    pub fn try_set_timescale_bubble_radius(&mut self, radius: f32) -> Result<(), OverlayError> {
        validate_range(
            "marks.timescale_bubble_radius",
            radius,
            MIN_TIMESCALE_BUBBLE_RADIUS,
            MAX_TIMESCALE_BUBBLE_RADIUS,
        )?;
        self.timescale_bubble_radius = radius;
        Ok(())
    }

    /// Returns the explicit bar mark label font size override, if set.
    #[must_use]
    pub fn bar_mark_font_size(&self) -> Option<f32> {
        self.bar_mark_font_size
    }

    /// Sets or clears the bar mark label font size (`0 < size <= 64.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if the provided size is non-positive,
    /// non-finite, or exceeds `64.0`, leaving state unchanged.
    pub fn try_set_bar_mark_font_size(
        &mut self,
        font_size: Option<f32>,
    ) -> Result<(), OverlayError> {
        if let Some(fs) = font_size {
            validate_positive("marks.bar_mark_font_size", fs)?;
            validate_range("marks.bar_mark_font_size", fs, 0.0, MAX_TOOLTIP_FONT_SIZE)?;
        }
        self.bar_mark_font_size = font_size;
        Ok(())
    }

    /// Returns the explicit bar mark label text color override, if set.
    #[must_use]
    pub fn bar_mark_text_color(&self) -> Option<Color> {
        self.bar_mark_text_color
    }

    /// Sets or clears the bar mark label text color (`None` matches the mark glyph color).
    pub fn set_bar_mark_text_color(&mut self, color: Option<Color>) {
        self.bar_mark_text_color = color;
    }

    /// Clears both bar marks and timescale marks.
    pub fn clear(&mut self) {
        self.bar_marks.clear();
        self.timescale_marks.clear();
        self.marks_revision = self.marks_revision.wrapping_add(1);
        self.cached_clusters.borrow_mut().key = None;
        self.hovered_timescale_id = None;
        self.hovered_bar_id = None;
    }

    /// Returns registered bar marks sorted by timestamp.
    #[must_use]
    pub fn bar_marks(&self) -> &[BarMark] {
        &self.bar_marks
    }

    /// Returns registered timescale marks sorted by timestamp.
    #[must_use]
    pub fn timescale_marks(&self) -> &[TimescaleMark] {
        &self.timescale_marks
    }

    /// Returns all [`TimescaleMark`]s grouped into the most recently painted
    /// cluster containing `mark_id` (ordered by descending priority, then
    /// descending timestamp), together with the cluster bubble's window-space
    /// center `(anchor_x, anchor_y)`.
    ///
    /// Useful when a host receives [`MarkHit::Timescale`] on click or hover
    /// and wants to anchor a custom interactive popover listing every event
    /// merged into that bubble.
    #[must_use]
    pub fn timescale_cluster_for(
        &self,
        mark_id: &str,
    ) -> Option<(Vec<&TimescaleMark>, (f64, f64))> {
        let cache = self.cached_clusters.borrow();
        for cluster in cache.clusters.iter() {
            let contains = cluster.member_indices.iter().any(|&idx| {
                self.timescale_marks
                    .get(idx)
                    .is_some_and(|m| m.id == mark_id)
            });
            if contains {
                let mut members: Vec<&TimescaleMark> = cluster
                    .member_indices
                    .iter()
                    .filter_map(|&idx| self.timescale_marks.get(idx))
                    .collect();
                members.sort_by(|a, b| {
                    b.priority
                        .cmp(&a.priority)
                        .then_with(|| b.timestamp.cmp(&a.timestamp))
                });
                return Some((members, (cluster.anchor_x, cluster.cy)));
            }
        }
        None
    }
}

fn bar_mark_color(mark: &BarMark, ctx: &PrimitivePaintContext<'_>) -> Hsla {
    if let Some(color) = mark.color {
        return ctx.resolve_color(color);
    }
    let palette = ctx.palette();
    match (mark.position, mark.shape) {
        (MarkPosition::BelowBar, _) | (_, MarkShape::ArrowUp) => palette.up_candle,
        (MarkPosition::AboveBar, _) | (_, MarkShape::ArrowDown) => palette.down_candle,
        _ => palette.text,
    }
}

fn bar_mark_center(mark: &BarMark, ctx: &PrimitivePaintContext<'_>) -> Option<(f64, f64)> {
    let x = ctx.timestamp_to_x(mark.timestamp)?;
    let offset = f64::from(mark.size) * 0.5 + 8.0;
    let model = ctx.model();
    let y = match mark.position {
        MarkPosition::AtPrice(price) => ctx.value_to_y(price)?,
        MarkPosition::AboveBar | MarkPosition::BelowBar | MarkPosition::InBar => {
            let view_idx = model.view_lower_bound_timestamp(mark.timestamp);
            let anchor_price = if let Some(bar) = model.view_bar(view_idx) {
                match mark.position {
                    MarkPosition::AboveBar => bar.high,
                    MarkPosition::BelowBar => bar.low,
                    MarkPosition::InBar => bar.close,
                    MarkPosition::AtPrice(p) => p,
                }
            } else {
                let src = model.view_source_index(view_idx)?;
                model.main_series()?.values().get(src).copied().flatten()?
            };
            let base_y = ctx.value_to_y(anchor_price)?;
            match mark.position {
                MarkPosition::AboveBar => base_y - offset,
                MarkPosition::BelowBar => base_y + offset,
                MarkPosition::InBar => base_y,
                MarkPosition::AtPrice(_) => base_y,
            }
        }
    };
    Some((x, y))
}

fn visible_slice_range<T>(
    sorted: &[T],
    ctx: &PrimitivePaintContext<'_>,
    ts_of: impl Fn(&T) -> i64,
) -> std::ops::Range<usize> {
    if sorted.is_empty() {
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
    let lo = sorted.partition_point(|item| ts_of(item) < first_ts);
    let hi = sorted.partition_point(|item| ts_of(item) <= last_ts);
    lo..hi
}

fn timescale_bubble_metrics(radius: f64) -> (f64, f64) {
    let bottom_pad = TIMESCALE_BUBBLE_BOTTOM_PAD.max(radius + 3.0);
    let cluster_gap = TIMESCALE_CLUSTER_MIN_GAP.max(radius * 2.0 + 8.0);
    (bottom_pad, cluster_gap)
}

fn timescale_bubble_font_size(radius: f32) -> f32 {
    (radius * (9.5 / DEFAULT_TIMESCALE_BUBBLE_RADIUS)).clamp(7.0, 22.0)
}

/// Projects and clusters timescale marks in screen space inside the target
/// pane's bottom strip, clustering same-bar/nearby marks into compact stacks.
fn visible_timescale_clusters(
    marks: &[TimescaleMark],
    radius: f64,
    ctx: &PrimitivePaintContext<'_>,
) -> Vec<CachedTimescaleCluster> {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_w = f32::from(plot.size.width) as f64;
    let plot_h = f32::from(plot.size.height) as f64;
    let (bottom_pad, cluster_gap) = timescale_bubble_metrics(radius);
    if plot_w <= 0.0 || plot_h < (bottom_pad + radius + 11.0).max(32.0) || marks.is_empty() {
        return Vec::new();
    }
    let plot_x1 = plot_x0 + plot_w;
    let min_x = plot_x0 - radius - cluster_gap;
    let max_x = plot_x1 + radius + cluster_gap;
    let cy = plot_y0 + plot_h - bottom_pad;

    // Extend timestamp slice slightly past visible edges so clusters near the
    // viewport boundary do not pop while panning.
    let visible = ctx.visible_range();
    let range = if visible.is_empty() {
        0..0
    } else {
        let model = ctx.model();
        match (
            model.view_timestamp(visible.start),
            model.view_timestamp(visible.end - 1),
        ) {
            (Some(first_ts), Some(last_ts)) => {
                let pad = (last_ts.saturating_sub(first_ts) / 2).max(1_000);
                let lo_ts = first_ts.saturating_sub(pad);
                let hi_ts = last_ts.saturating_add(pad);
                let lo = marks.partition_point(|m| m.timestamp < lo_ts);
                let hi = marks.partition_point(|m| m.timestamp <= hi_ts);
                lo..hi
            }
            _ => 0..0,
        }
    };

    let mut projected: Vec<(f64, usize)> = Vec::new();
    for idx in range {
        let Some(x) = ctx.timestamp_to_x(marks[idx].timestamp) else {
            continue;
        };
        if x.is_finite() && x >= min_x && x <= max_x {
            projected.push((x, idx));
        }
    }
    if projected.is_empty() {
        return Vec::new();
    }
    projected.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| marks[b.1].timestamp.cmp(&marks[a.1].timestamp))
    });

    let mut clusters: Vec<CachedTimescaleCluster> = Vec::new();
    for (x, idx) in projected {
        if let Some(last) = clusters.last_mut()
            && (x - last.anchor_x).abs() < cluster_gap
        {
            let cur_best = &marks[last.primary_idx];
            let cand = &marks[idx];
            if cand.priority > cur_best.priority
                || (cand.priority == cur_best.priority && cand.timestamp > cur_best.timestamp)
            {
                last.primary_idx = idx;
            }
            last.member_indices.push(idx);
            continue;
        }
        clusters.push(CachedTimescaleCluster {
            primary_idx: idx,
            anchor_x: x,
            cy,
            member_indices: vec![idx],
        });
    }
    clusters
}

#[inline]
fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

#[inline]
fn canonical_f64_bits(value: f64) -> u64 {
    if value == 0.0 {
        0.0_f64.to_bits()
    } else {
        value.to_bits()
    }
}

impl MarksPrimitive {
    fn timescale_clusters_cached(
        &self,
        radius: f64,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Rc<[CachedTimescaleCluster]> {
        let model = ctx.model();
        let store = model.store();
        let visible = ctx.visible_range();
        let plot = ctx.plot_bounds();
        let (first_x_bits, last_x_bits) = if visible.is_empty() {
            (None, None)
        } else {
            (
                ctx.index_to_x(visible.start).map(canonical_f64_bits),
                ctx.index_to_x(visible.end - 1).map(canonical_f64_bits),
            )
        };
        let key = TimescaleClustersKey {
            store_id: store.id(),
            generation: store.generation(),
            revision: store.revision(),
            view_revision: model.view_revision(),
            view_len: model.view_len(),
            visible_start: visible.start,
            visible_end: visible.end,
            first_x_bits,
            last_x_bits,
            plot_bounds_bits: [
                canonical_f32_bits(f32::from(plot.origin.x)),
                canonical_f32_bits(f32::from(plot.origin.y)),
                canonical_f32_bits(f32::from(plot.size.width)),
                canonical_f32_bits(f32::from(plot.size.height)),
            ],
            marks_revision: self.marks_revision,
            radius_bits: canonical_f64_bits(radius),
        };
        {
            let cache = self.cached_clusters.borrow();
            if cache.key == Some(key) {
                return Rc::clone(&cache.clusters);
            }
        }
        #[cfg(test)]
        self.cluster_build_count
            .set(self.cluster_build_count.get() + 1);
        let built: Rc<[CachedTimescaleCluster]> = Rc::from(visible_timescale_clusters(
            &self.timescale_marks,
            radius,
            ctx,
        ));
        let mut cache = self.cached_clusters.borrow_mut();
        cache.key = Some(key);
        cache.clusters = Rc::clone(&built);
        built
    }
}

fn paint_mark_glyph(
    window: &mut Window,
    cx: f64,
    cy: f64,
    size_px: f32,
    shape: MarkShape,
    color: Hsla,
) {
    let half = f64::from(size_px) * 0.5;
    match shape {
        MarkShape::Circle => {
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(px((cx - half) as f32), px((cy - half) as f32)),
                        size(px(size_px), px(size_px)),
                    ),
                    color,
                )
                .corner_radii(Corners::all(px(size_px * 0.5))),
            );
        }
        MarkShape::Square => {
            window.paint_quad(fill(
                Bounds::new(
                    point(px((cx - half) as f32), px((cy - half) as f32)),
                    size(px(size_px), px(size_px)),
                ),
                color,
            ));
        }
        MarkShape::Diamond => {
            let mut builder = PathBuilder::fill();
            builder.move_to(point(px(cx as f32), px((cy - half) as f32)));
            builder.line_to(point(px((cx + half) as f32), px(cy as f32)));
            builder.line_to(point(px(cx as f32), px((cy + half) as f32)));
            builder.line_to(point(px((cx - half) as f32), px(cy as f32)));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        MarkShape::ArrowUp => {
            let mut builder = PathBuilder::fill();
            builder.move_to(point(px(cx as f32), px((cy - half) as f32)));
            builder.line_to(point(px((cx + half) as f32), px((cy + half) as f32)));
            builder.line_to(point(px((cx - half) as f32), px((cy + half) as f32)));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        MarkShape::ArrowDown => {
            let mut builder = PathBuilder::fill();
            builder.move_to(point(px(cx as f32), px((cy + half) as f32)));
            builder.line_to(point(px((cx + half) as f32), px((cy - half) as f32)));
            builder.line_to(point(px((cx - half) as f32), px((cy - half) as f32)));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

impl Primitive for MarksPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn autoscale_margins(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        if !self.visible
            || visible_range.is_empty()
            || (!self.show_bar_marks && !self.show_timescale_marks)
        {
            return (0.0, 0.0);
        }
        let (Some(first_ts), Some(last_ts)) = (
            model.view_timestamp(visible_range.start),
            model.view_timestamp(visible_range.end - 1),
        ) else {
            return (0.0, 0.0);
        };
        let mut top_px = 0.0_f64;
        let mut bottom_px = 0.0_f64;
        if self.show_bar_marks && !self.bar_marks.is_empty() && !inverted {
            let lo = self.bar_marks.partition_point(|m| m.timestamp < first_ts);
            let hi = self.bar_marks.partition_point(|m| m.timestamp <= last_ts);
            let font_size = self
                .bar_mark_font_size
                .unwrap_or_else(|| (style.label_font_size - 1.0).max(9.0));
            let line_h = f64::from(font_size * 1.25);
            for mark in &self.bar_marks[lo..hi] {
                let has_text = mark.text.as_deref().is_some_and(|t| !t.is_empty());
                let need = f64::from(mark.size) + 10.0 + if has_text { line_h + 2.0 } else { 0.0 };
                match mark.position {
                    MarkPosition::AboveBar => top_px = top_px.max(need),
                    MarkPosition::BelowBar => bottom_px = bottom_px.max(need),
                    MarkPosition::InBar | MarkPosition::AtPrice(_) => {}
                }
            }
        }
        if self.show_timescale_marks && !self.timescale_marks.is_empty() {
            let lo = self
                .timescale_marks
                .partition_point(|m| m.timestamp < first_ts);
            let hi = self
                .timescale_marks
                .partition_point(|m| m.timestamp <= last_ts);
            if lo < hi {
                let radius = f64::from(self.timescale_bubble_radius);
                let (bottom_pad, _) = timescale_bubble_metrics(radius);
                bottom_px = bottom_px.max(bottom_pad + radius + 4.0);
            }
        }
        (top_px.ceil(), bottom_px.ceil())
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
        }
        let mut active_tooltip: Option<(f64, f64, f64, &str)> = None;

        if self.show_bar_marks {
            let range = visible_slice_range(&self.bar_marks, ctx, |m| m.timestamp);
            if !range.is_empty() {
                let font_size = self
                    .bar_mark_font_size
                    .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0));
                let line_h = f64::from(font_size * 1.25);
                let text_color_override = self.bar_mark_text_color.map(|c| ctx.resolve_color(c));

                for mark in &self.bar_marks[range] {
                    let Some((x, y)) = bar_mark_center(mark, ctx) else {
                        continue;
                    };
                    let color = bar_mark_color(mark, ctx);
                    paint_mark_glyph(window, x, y, mark.size, mark.shape, color);
                    if let Some(ref text) = mark.text
                        && !text.is_empty()
                    {
                        let fg = text_color_override.unwrap_or(color);
                        let shaped =
                            ctx.shape_text(window, text, font_size, fg, FontWeight::MEDIUM);
                        let text_w = f32::from(shaped.width) as f64;
                        let text_y = match mark.position {
                            MarkPosition::AboveBar => y - f64::from(mark.size) * 0.5 - line_h - 2.0,
                            _ => y + f64::from(mark.size) * 0.5 + 2.0,
                        };
                        let _ = shaped.paint(
                            point(px((x - text_w * 0.5) as f32), px(text_y as f32)),
                            px(line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    if self.show_tooltips
                        && self.hovered_bar_id.as_deref() == Some(mark.id.as_str())
                        && let Some(tip) = mark.tooltip.as_deref()
                        && !tip.trim().is_empty()
                    {
                        active_tooltip = Some((x, y, f64::from(mark.size) * 0.5, tip));
                    }
                }
            }
        }

        if self.show_timescale_marks {
            let radius = f64::from(self.timescale_bubble_radius);
            let clusters = self.timescale_clusters_cached(radius, ctx);
            if !clusters.is_empty() {
                let plot = ctx.plot_bounds();
                let plot_x0 = f32::from(plot.origin.x) as f64;
                let plot_y0 = f32::from(plot.origin.y) as f64;
                let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
                let default_color = ctx.palette().text;
                let d = self.timescale_bubble_radius * 2.0;
                let font_size = timescale_bubble_font_size(self.timescale_bubble_radius);
                let line_h = f64::from(font_size * 1.25);

                for cluster in clusters.iter() {
                    let idx = cluster.primary_idx;
                    let bx = cluster.anchor_x;
                    let by = cluster.cy;
                    if bx < plot_x0 - radius || bx > plot_x1 + radius {
                        continue;
                    }
                    let mark = &self.timescale_marks[idx];
                    let is_hovered = self.hovered_timescale_id.as_deref() == Some(mark.id.as_str());
                    let base_color = mark
                        .color
                        .map(|c| ctx.resolve_color(c))
                        .unwrap_or(default_color);
                    if is_hovered {
                        let mut guide_color = base_color;
                        guide_color.a *= 0.75;
                        let y_end = by - radius;
                        if y_end > plot_y0 {
                            let sx = ctx.snap(bx);
                            let stroke_w = ctx.hairline().max(1.0) as f32;
                            let mut builder =
                                PathBuilder::stroke(px(stroke_w)).dash_array(&[px(4.0), px(4.0)]);
                            builder.move_to(point(px(sx as f32), px(plot_y0 as f32)));
                            builder.line_to(point(px(sx as f32), px(y_end as f32)));
                            if let Ok(path) = builder.build() {
                                window.paint_path(path, guide_color);
                            }
                        }
                        if self.show_tooltips
                            && let Some(tip) = mark.tooltip.as_deref()
                            && !tip.trim().is_empty()
                        {
                            active_tooltip = Some((bx, by, radius, tip));
                        }
                    }
                    let mut bg = base_color;
                    if !is_hovered {
                        bg.a *= 0.86;
                    }
                    let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px((bx - radius) as f32), px((by - radius) as f32)),
                                size(px(d), px(d)),
                            ),
                            bg,
                        )
                        .corner_radii(Corners::all(px(self.timescale_bubble_radius))),
                    );
                    if !mark.label.is_empty() {
                        let shaped =
                            ctx.shape_text(window, &mark.label, font_size, fg, FontWeight::BOLD);
                        let text_w = f32::from(shaped.width) as f64;
                        let _ = shaped.paint(
                            point(
                                px((bx - text_w * 0.5) as f32),
                                px((by - line_h * 0.5) as f32),
                            ),
                            px(line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        if self.show_tooltips
            && let Some((ax, ay, radius, tip)) = active_tooltip
        {
            self.paint_tooltip(ctx, window, cx, ax, ay, radius, tip);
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
        match pass {
            PrimitiveHitPass::Plot => {
                if self.show_timescale_marks {
                    let radius = f64::from(self.timescale_bubble_radius);
                    let clusters = self.timescale_clusters_cached(radius, ctx);
                    for cluster in clusters.iter().rev() {
                        let idx = cluster.primary_idx;
                        let bx = cluster.anchor_x;
                        let by = cluster.cy;
                        if (pt.0 - bx).hypot(pt.1 - by) <= radius + 4.0 {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!(
                                    "{TIMESCALE_MARK_HIT_PREFIX}{}",
                                    self.timescale_marks[idx].id
                                )),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                    }
                }
                if self.show_bar_marks {
                    let range = visible_slice_range(&self.bar_marks, ctx, |m| m.timestamp);
                    for mark in self.bar_marks[range].iter().rev() {
                        let Some((x, y)) = bar_mark_center(mark, ctx) else {
                            continue;
                        };
                        let radius = f64::from(mark.size) * 0.5 + 4.0;
                        if (pt.0 - x).hypot(pt.1 - y) <= radius {
                            return Some(PrimitiveHit::new(
                                Cow::Owned(format!("{BAR_MARK_HIT_PREFIX}{}", mark.id)),
                                Some(CursorStyle::PointingHand),
                            ));
                        }
                    }
                }
                None
            }
            // TimeAxis, ValueAxis, and any future hit passes are not hit-testable for marks.
            _ => None,
        }
    }
}

fn layout_tooltip_bounds(
    anchor_x: f64,
    anchor_y: f64,
    anchor_radius: f64,
    box_w: f64,
    box_h: f64,
    plot: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let x0 = f32::from(plot.origin.x) as f64;
    let y0 = f32::from(plot.origin.y) as f64;
    let x1 = x0 + f32::from(plot.size.width) as f64;
    let y1 = y0 + f32::from(plot.size.height) as f64;
    let max_x = (x1 - TOOLTIP_EDGE_PAD - box_w).max(x0 + TOOLTIP_EDGE_PAD);
    let max_y = (y1 - TOOLTIP_EDGE_PAD - box_h).max(y0 + TOOLTIP_EDGE_PAD);
    let x = (anchor_x - box_w * 0.5).clamp(x0 + TOOLTIP_EDGE_PAD, max_x);
    let above_y = anchor_y - anchor_radius - TOOLTIP_GAP - box_h;
    let y = if above_y >= y0 + TOOLTIP_EDGE_PAD {
        above_y
    } else {
        (anchor_y + anchor_radius + TOOLTIP_GAP).clamp(y0 + TOOLTIP_EDGE_PAD, max_y)
    };
    Bounds::new(
        point(px(x as f32), px(y as f32)),
        size(px(box_w as f32), px(box_h as f32)),
    )
}

impl MarksPrimitive {
    #[allow(clippy::too_many_arguments)]
    fn paint_tooltip(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        window: &mut Window,
        cx: &mut App,
        anchor_x: f64,
        anchor_y: f64,
        anchor_radius: f64,
        tip: &str,
    ) {
        let font_size = self
            .tooltip_font_size
            .unwrap_or_else(|| (ctx.style().label_font_size - 0.5).max(9.5));
        let line_h = f64::from(font_size * 1.3);
        let palette = ctx.palette();
        let bg = self
            .tooltip_background
            .map(|c| ctx.resolve_color(c))
            .unwrap_or_else(|| {
                let mut c = palette.panel_background;
                c.a = 0.96;
                c
            });
        let border = self
            .tooltip_border
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.border);
        let fg = self
            .tooltip_text
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.text);

        let lines: Vec<_> = tip
            .lines()
            .map(|line| ctx.shape_text(window, line, font_size, fg, FontWeight::NORMAL))
            .collect();
        if lines.is_empty() {
            return;
        }
        let max_line_w = lines
            .iter()
            .map(|s| f32::from(s.width) as f64)
            .fold(0.0_f64, f64::max);
        let box_w = max_line_w + TOOLTIP_PAD_X * 2.0;
        let box_h = line_h * lines.len() as f64 + TOOLTIP_PAD_Y * 2.0;
        let bounds = layout_tooltip_bounds(
            anchor_x,
            anchor_y,
            anchor_radius,
            box_w,
            box_h,
            ctx.plot_bounds(),
        );
        let outer = Bounds::new(
            point(
                px(f32::from(bounds.origin.x) - 1.0),
                px(f32::from(bounds.origin.y) - 1.0),
            ),
            size(
                px(f32::from(bounds.size.width) + 2.0),
                px(f32::from(bounds.size.height) + 2.0),
            ),
        );
        window.paint_quad(fill(outer, border).corner_radii(Corners::all(px(5.0))));
        window.paint_quad(fill(bounds, bg).corner_radii(Corners::all(px(4.0))));

        let tx = f32::from(bounds.origin.x) as f64 + TOOLTIP_PAD_X;
        let mut ty = f32::from(bounds.origin.y) as f64 + TOOLTIP_PAD_Y;
        for shaped in &lines {
            let _ = shaped.paint(
                point(px(tx as f32), px(ty as f32)),
                px(line_h as f32),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            ty += line_h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_validate_atomically_sort_by_timestamp_and_parse_hits() {
        let mut marks = MarksPrimitive::try_new(PaneId::Main).unwrap();

        marks
            .try_set_bar_marks(vec![
                BarMark {
                    id: "b2".to_owned(),
                    timestamp: 200,
                    position: MarkPosition::AboveBar,
                    shape: MarkShape::ArrowDown,
                    color: None,
                    size: 10.0,
                    text: Some("S".to_owned()),
                    tooltip: None,
                },
                BarMark {
                    id: "b1".to_owned(),
                    timestamp: 100,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 10.0,
                    text: Some("B".to_owned()),
                    tooltip: None,
                },
            ])
            .unwrap();
        assert_eq!(marks.bar_marks()[0].id, "b1");
        assert_eq!(marks.bar_marks()[1].id, "b2");

        // Duplicate id fails atomically.
        assert_eq!(
            marks.try_set_bar_marks(vec![
                BarMark {
                    id: "dup".to_owned(),
                    timestamp: 10,
                    position: MarkPosition::InBar,
                    shape: MarkShape::Circle,
                    color: None,
                    size: 8.0,
                    text: None,
                    tooltip: None,
                },
                BarMark {
                    id: "dup".to_owned(),
                    timestamp: 20,
                    position: MarkPosition::InBar,
                    shape: MarkShape::Circle,
                    color: None,
                    size: 8.0,
                    text: None,
                    tooltip: None,
                },
            ]),
            Err(OverlayError::DuplicateId {
                id: "dup".to_owned(),
            })
        );
        assert_eq!(marks.bar_marks().len(), 2);

        marks
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "div:q4".to_owned(),
                    timestamp: 150,
                    label: "D".to_owned(),
                    color: None,
                    tooltip: Some("Dividend".to_owned()),
                    priority: 1,
                },
                TimescaleMark {
                    id: "earn:q4".to_owned(),
                    timestamp: 150,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: Some("Earnings".to_owned()),
                    priority: 5,
                },
            ])
            .unwrap();
        assert_eq!(marks.timescale_marks().len(), 2);
        marks.set_hovered_timescale_mark(Some("earn:q4".to_owned()));

        // Hit parsing works even with `:` inside mark IDs.
        assert_eq!(
            MarkHit::parse(&PrimitiveHit::new("mark:bar:b1", None)),
            Some(MarkHit::Bar("b1"))
        );
        assert_eq!(
            MarkHit::parse(&PrimitiveHit::new("mark:time:earn:q4", None)),
            Some(MarkHit::Timescale("earn:q4"))
        );
        assert_eq!(MarkHit::parse(&PrimitiveHit::new("other", None)), None);

        // Sub-toggles, hovered bar mark, tooltip validation, and clamping.
        assert!(marks.shows_bar_marks() && marks.shows_timescale_marks() && marks.shows_tooltips());
        marks.set_show_bar_marks(false);
        marks.set_show_timescale_marks(false);
        marks.set_show_tooltips(false);
        assert!(
            !marks.shows_bar_marks() && !marks.shows_timescale_marks() && !marks.shows_tooltips()
        );
        marks.set_hovered_bar_mark(Some("b1".to_owned()));
        assert_eq!(marks.hovered_bar_mark(), Some("b1"));
        assert_eq!(marks.hovered_timescale_mark(), Some("earn:q4"));
        assert!(marks.try_set_tooltip_font_size(Some(0.0)).is_err());
        assert!(marks.try_set_tooltip_font_size(Some(99.0)).is_err());
        marks.try_set_tooltip_font_size(Some(11.0)).unwrap();
        marks.clear();
        assert_eq!(marks.hovered_bar_mark(), None);
        assert_eq!(marks.hovered_timescale_mark(), None);

        let plot = Bounds::new(point(px(10.0), px(20.0)), size(px(200.0), px(120.0)));
        let top_right = layout_tooltip_bounds(205.0, 26.0, 6.0, 80.0, 30.0, plot);
        assert!(f32::from(top_right.origin.x) >= 14.0);
        assert!(f32::from(top_right.origin.x + top_right.size.width) <= 206.0);
        assert!(f32::from(top_right.origin.y) >= 24.0);
        assert!(f32::from(top_right.origin.y + top_right.size.height) <= 136.0);

        // Cluster gap and bubble font size scale cleanly with radius.
        assert_eq!(timescale_bubble_metrics(9.0), (12.0, 26.0));
        assert_eq!(timescale_bubble_metrics(18.0), (21.0, 44.0));
        assert!((timescale_bubble_font_size(9.0) - 9.5).abs() < 1e-6);
        assert_eq!(timescale_bubble_font_size(5.0), 7.0);
        assert!((timescale_bubble_font_size(18.0) - 19.0).abs() < 1e-6);
        assert_eq!(timescale_bubble_font_size(32.0), 22.0);
    }

    #[gpui_kit::test]
    fn marks_caches_timescale_clusters_across_paint_and_hit_test(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, IntoElement, Render, Styled as _, canvas};
        use gpui_klinechart::core::{Bar, ValueScale, ValueScaleMode};
        use gpui_klinechart::{ChartFrame, PaneAxis, PrimitiveFrame, paint_chart_frame};

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[
                Bar::new(1_000, 100.0, 105.0, 95.0, 102.0, 10.0).unwrap(),
                Bar::new(2_000, 102.0, 108.0, 99.0, 104.0, 12.0).unwrap(),
            ])
            .unwrap();
        let mut marks = MarksPrimitive::try_new(PaneId::Main).unwrap();
        marks
            .try_set_timescale_marks(vec![TimescaleMark {
                id: "ev1".to_owned(),
                timestamp: 1_000,
                label: "E".to_owned(),
                color: None,
                tooltip: Some("Earnings".to_owned()),
                priority: 1,
            }])
            .unwrap();
        marks.set_hovered_timescale_mark(Some("ev1".to_owned()));
        let marks = Rc::new(RefCell::new(marks));

        struct Probe(Rc<RefCell<MarksPrimitive>>);
        impl Primitive for Probe {
            fn scope(&self) -> PrimitiveScope {
                self.0.borrow().scope()
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                window: &mut Window,
                cx: &mut App,
            ) {
                let m = self.0.borrow();
                m.paint_plot(ctx, window, cx);
                // Re-query hit_test inside the same frame geometry — must hit cache.
                let _ = m.hit_test(point(px(10.0), px(10.0)), PrimitiveHitPass::Plot, ctx);
            }
        }

        struct Host {
            model: Rc<ChartModel>,
            probe: Rc<Probe>,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let model = Rc::clone(&self.model);
                let probe = self.probe.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 115.0).unwrap();
                        let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                        let style = ChartStyle::dark();
                        let scope = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frame = PrimitiveFrame::new(&scope, probe.as_ref());
                        let frame = ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                            .with_primitives(std::slice::from_ref(&prim_frame));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full()
            }
        }

        let model = Rc::new(model);
        let probe = Rc::new(Probe(Rc::clone(&marks)));
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                model,
                probe,
            })
            .into();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(marks.borrow().cluster_build_count.get(), 1);

        // Second frame with identical geometry reuses cached clusters.
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(marks.borrow().cluster_build_count.get(), 1);

        // Updating timescale marks bumps marks_revision and invalidates cache.
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "ev2".to_owned(),
                    timestamp: 2_000,
                    label: "D".to_owned(),
                    color: None,
                    tooltip: None,
                    priority: 1,
                },
                TimescaleMark {
                    id: "ev3".to_owned(),
                    timestamp: 2_000,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: None,
                    priority: 5,
                },
            ])
            .unwrap();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(marks.borrow().cluster_build_count.get(), 2);

        // Cluster lookup returns all marks merged into the bubble, sorted by priority desc.
        let marks_ref = marks.borrow();
        let (members, (ax, ay)) = marks_ref
            .timescale_cluster_for("ev3")
            .expect("cluster must exist after paint");
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].id, "ev3");
        assert_eq!(members[1].id, "ev2");
        assert!(ax.is_finite() && ay.is_finite());
        assert!(marks_ref.timescale_cluster_for("ev2").is_some());
        assert!(marks_ref.timescale_cluster_for("missing").is_none());
    }
}
