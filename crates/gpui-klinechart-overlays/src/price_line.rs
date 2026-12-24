//! Horizontal price lines with right-axis tags (`PriceLinePrimitive`).

use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::{App, CursorStyle, Pixels, Point, Window};
use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{
    ChartStyle, Color, LinePattern, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass,
    PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, PriceLineId, validate_finite, validate_line_pattern, validate_pane,
    validate_positive, validate_range,
};
use crate::stroke::{bounds_contains, paint_horizontal_line, paint_pill_label};

const PRICE_LINE_HIT_PREFIX: &str = "price_line:";
const LINE_HIT_TOLERANCE: f64 = 5.0;
const MAX_LABEL_FONT_SIZE: f32 = 64.0;

/// Horizontal alignment of an inline [`PriceLineSpec::label`] pill inside the plot area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PriceLineLabelAlign {
    /// Place the label pill near the left edge of the plot area.
    #[default]
    Left,
    /// Center the label pill horizontally inside the plot area.
    Center,
    /// Place the label pill near the right edge of the plot area.
    Right,
}

/// Visual and behavioral specification for a horizontal price line.
///
/// # Examples
///
/// ```
/// use gpui_klinechart::Color;
/// use gpui_klinechart_overlays::PriceLineSpec;
///
/// let spec = PriceLineSpec::new(102.5)
///     .with_color(Color::from_rgb_hex(0x26a69a))
///     .with_label("Target")
///     .with_visible(true);
///
/// assert_eq!(spec.price, 102.5);
/// assert_eq!(spec.label.as_deref(), Some("Target"));
/// assert!(spec.visible);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PriceLineSpec {
    /// Horizontal value in the target pane's data space.
    pub price: f64,
    /// Optional explicit line/tag color; `None` falls back to `ctx.palette().text`.
    pub color: Option<Color>,
    /// Line stroke width in logical pixels (must be finite and `> 0`).
    pub width: f32,
    /// Solid or dashed stroke pattern.
    pub pattern: LinePattern,
    /// Optional inline title shown along the line according to [`Self::label_align`].
    pub label: Option<String>,
    /// Horizontal alignment of [`Self::label`] inside the plot area.
    #[cfg_attr(feature = "serde", serde(default))]
    pub label_align: PriceLineLabelAlign,
    /// Optional inline label font size (`None` uses `(label_font_size - 1.0).max(9.0)`;
    /// if `Some`, must be finite and `0.0 < size <= 64.0`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub label_font_size: Option<f32>,
    /// Whether to draw a right-axis price pill tag.
    pub show_axis_label: bool,
    /// Whether this price contributes to the pane's vertical autoscale.
    pub include_in_autoscale: bool,
    /// Whether this price line is currently visible across plot, axis, hit-test,
    /// and autoscale.
    pub visible: bool,
}

impl Default for PriceLineSpec {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl PriceLineSpec {
    /// Creates a default dashed visible price line at `price` with an axis label.
    #[must_use]
    pub fn new(price: f64) -> Self {
        Self {
            price,
            color: None,
            width: 1.0,
            pattern: LinePattern::Dashed {
                dash: 4.0,
                gap: 3.0,
            },
            label: None,
            label_align: PriceLineLabelAlign::Left,
            label_font_size: None,
            show_axis_label: true,
            include_in_autoscale: false,
            visible: true,
        }
    }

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

    /// Sets [`Self::label_align`] and returns `self`.
    #[must_use]
    pub fn with_label_align(mut self, align: PriceLineLabelAlign) -> Self {
        self.label_align = align;
        self
    }

    /// Sets [`Self::label_font_size`] and returns `self`.
    #[must_use]
    pub fn with_label_font_size(mut self, font_size: f32) -> Self {
        self.label_font_size = Some(font_size);
        self
    }

    /// Sets [`Self::show_axis_label`] and returns `self`.
    #[must_use]
    pub fn with_show_axis_label(mut self, show: bool) -> Self {
        self.show_axis_label = show;
        self
    }

    /// Sets [`Self::include_in_autoscale`] and returns `self`.
    #[must_use]
    pub fn with_include_in_autoscale(mut self, include: bool) -> Self {
        self.include_in_autoscale = include;
        self
    }

    /// Sets [`Self::visible`] and returns `self`.
    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    fn validate(&self) -> Result<(), OverlayError> {
        validate_finite("price", self.price)?;
        validate_positive("width", self.width)?;
        validate_line_pattern(self.pattern)?;
        if let Some(fs) = self.label_font_size {
            validate_positive("label_font_size", fs)?;
            validate_range("label_font_size", fs, 0.0, MAX_LABEL_FONT_SIZE)?;
        }
        Ok(())
    }
}

/// Typed hit parser for [`PriceLinePrimitive`].
pub struct PriceLineHit;

impl PriceLineHit {
    /// Parses a [`PrimitiveHit`] produced by [`PriceLinePrimitive`].
    #[must_use]
    pub fn parse(hit: &PrimitiveHit) -> Option<PriceLineId> {
        let raw = hit.part_id.strip_prefix(PRICE_LINE_HIT_PREFIX)?;
        let id = raw.parse::<u64>().ok()?;
        Some(PriceLineId(id))
    }
}

#[derive(Debug, Clone)]
struct PriceLineEntry {
    id: PriceLineId,
    spec: PriceLineSpec,
}

/// Pane-scoped `AboveSeries` primitive managing horizontal price lines and
/// right-axis tags.
#[derive(Debug, Clone)]
pub struct PriceLinePrimitive {
    pane: PaneId,
    visible: bool,
    next_id: u64,
    entries: Vec<PriceLineEntry>,
}

impl Default for PriceLinePrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl PriceLinePrimitive {
    /// Creates an empty price line collection targeting [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self::try_new(PaneId::Main).expect("main pane is always valid")
    }

    /// Creates a new price line collection targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            visible: true,
            next_id: 0,
            entries: Vec::new(),
        })
    }

    /// Returns whether this price line primitive is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all price lines, labels, axis tags, hits, and autoscale
    /// contributions owned by this primitive.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Validates and appends a new price line, returning its stable [`PriceLineId`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is invalid, without mutating state.
    pub fn try_add(&mut self, spec: PriceLineSpec) -> Result<PriceLineId, OverlayError> {
        spec.validate()?;
        let mut candidate = self.next_id;
        while self.entries.iter().any(|e| e.id.0 == candidate) {
            candidate = candidate.checked_add(1).unwrap_or(1);
        }
        let id = PriceLineId(candidate);
        self.next_id = candidate.checked_add(1).unwrap_or(1);
        self.entries.push(PriceLineEntry { id, spec });
        Ok(id)
    }

    /// Atomically validates and replaces an existing price line by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::PriceLineNotFound`] if `id` is unknown, or a
    /// validation error if `spec` is invalid.
    pub fn try_update(&mut self, id: PriceLineId, spec: PriceLineSpec) -> Result<(), OverlayError> {
        spec.validate()?;
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return Err(OverlayError::PriceLineNotFound { line_id: id });
        };
        entry.spec = spec;
        Ok(())
    }

    /// Toggles visibility of an existing price line by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::PriceLineNotFound`] if `id` is unknown.
    pub fn try_set_visible(
        &mut self,
        id: PriceLineId,
        visible: bool,
    ) -> Result<bool, OverlayError> {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return Err(OverlayError::PriceLineNotFound { line_id: id });
        };
        if entry.spec.visible == visible {
            return Ok(false);
        }
        entry.spec.visible = visible;
        Ok(true)
    }

    /// Removes the price line with `id`, returning its specification if present.
    pub fn remove(&mut self, id: PriceLineId) -> Option<PriceLineSpec> {
        let index = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(index).spec)
    }

    /// Removes all price lines.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Looks up a price line specification by `id`.
    #[must_use]
    pub fn get(&self, id: PriceLineId) -> Option<&PriceLineSpec> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.spec)
    }

    /// Returns the number of registered price lines.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no price lines are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn visible_axis_y(price: f64, y0: f64, y1: f64, ctx: &PrimitivePaintContext<'_>) -> Option<f64> {
    let y = ctx.value_to_y(price)?;
    (y >= y0 && y <= y1).then_some(y)
}

fn label_pill_x(plot_x0: f64, plot_x1: f64, box_w: f64, align: PriceLineLabelAlign) -> f64 {
    let edge_pad = 6.0_f64;
    match align {
        PriceLineLabelAlign::Center => ((plot_x0 + plot_x1 - box_w) * 0.5).max(plot_x0 + edge_pad),
        PriceLineLabelAlign::Right => (plot_x1 - edge_pad - box_w).max(plot_x0 + edge_pad),
        _ => plot_x0 + edge_pad,
    }
}

impl Primitive for PriceLinePrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible || self.entries.is_empty() {
            return;
        }
        let plot = ctx.plot_bounds();
        let x0 = f32::from(plot.origin.x) as f64;
        let x1 = x0 + f32::from(plot.size.width) as f64;
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let default_color = ctx.palette().text;
        let default_font_size = (ctx.style().label_font_size - 1.0).max(9.0);

        for entry in &self.entries {
            if !entry.spec.visible {
                continue;
            }
            let font_size = entry.spec.label_font_size.unwrap_or(default_font_size);
            let cull_pad = (f64::from(font_size * 1.25) + 8.0).max(20.0);
            let Some(y) = ctx.value_to_y(entry.spec.price) else {
                continue;
            };
            if y < y0 - cull_pad || y > y1 + cull_pad {
                continue;
            }
            let color = entry
                .spec
                .color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(default_color);
            paint_horizontal_line(
                window,
                x0,
                x1,
                y,
                entry.spec.width,
                entry.spec.pattern,
                color,
                ctx,
            );
            if let Some(ref label) = entry.spec.label
                && !label.is_empty()
            {
                let box_w = ctx.measure_text_width(label, font_size) + 12.0;
                let tag_x = label_pill_x(x0, x1, box_w, entry.spec.label_align);
                let fg = contrasting_text_color_over(color, ctx.palette().panel_background);
                let line_h = f64::from(font_size * 1.25) + 4.0;
                let tag_y = (ctx.snap(y) - line_h - 2.0).max(y0 + 2.0);
                paint_pill_label(ctx, window, cx, tag_x, tag_y, label, font_size, color, fg);
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if !self.visible || self.entries.is_empty() {
            return;
        }
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        for entry in &self.entries {
            if entry.spec.visible
                && entry.spec.show_axis_label
                && let Some(y) = visible_axis_y(entry.spec.price, y0, y1, ctx)
            {
                out.push(y);
            }
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible || self.entries.is_empty() {
            return;
        }
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let default_color = ctx.palette().text;
        let mut tag_idx = 0usize;

        for entry in &self.entries {
            if !entry.spec.visible || !entry.spec.show_axis_label {
                continue;
            }
            let Some(y) = visible_axis_y(entry.spec.price, y0, y1, ctx) else {
                continue;
            };
            let resolved_y = ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y);
            tag_idx += 1;
            let bg = entry
                .spec
                .color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(default_color);
            let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
            let text = ctx.format_value(entry.spec.price);
            ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
        }
    }

    fn autoscale_info(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        if !self.visible {
            return None;
        }
        let mut min_p = f64::INFINITY;
        let mut max_p = f64::NEG_INFINITY;
        for entry in &self.entries {
            if entry.spec.visible && entry.spec.include_in_autoscale && entry.spec.price.is_finite()
            {
                min_p = min_p.min(entry.spec.price);
                max_p = max_p.max(entry.spec.price);
            }
        }
        if min_p.is_finite() && max_p.is_finite() {
            Some((min_p, max_p))
        } else {
            None
        }
    }

    fn autoscale_margins(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
        style: &ChartStyle,
        _inverted: bool,
    ) -> (f64, f64) {
        if !self.visible {
            return (0.0, 0.0);
        }
        let default_font_size = (style.label_font_size - 1.0).max(9.0);
        let max_font_size = self
            .entries
            .iter()
            .filter(|entry| {
                entry.spec.visible
                    && entry.spec.include_in_autoscale
                    && entry.spec.price.is_finite()
                    && entry.spec.label.as_deref().is_some_and(|l| !l.is_empty())
            })
            .map(|entry| entry.spec.label_font_size.unwrap_or(default_font_size))
            .fold(0.0_f32, f32::max);
        if max_font_size > 0.0 {
            ((f64::from(max_font_size * 1.25) + 8.0).ceil(), 0.0)
        } else {
            (0.0, 0.0)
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
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;

        match pass {
            PrimitiveHitPass::ValueAxis => {
                let tag_count = ctx.resolved_value_axis_tag_count();
                let mut tag_idx = tag_count;
                for entry in self.entries.iter().rev() {
                    if !entry.spec.visible || !entry.spec.show_axis_label {
                        continue;
                    }
                    let Some(y) = visible_axis_y(entry.spec.price, y0, y1, ctx) else {
                        continue;
                    };
                    let resolved_y = if tag_count > 0 {
                        tag_idx = tag_idx.saturating_sub(1);
                        ctx.resolved_value_axis_tag_y(tag_idx).unwrap_or(y)
                    } else {
                        y
                    };
                    if bounds_contains(ctx.value_axis_tag_bounds(resolved_y), pt) {
                        return Some(PrimitiveHit::new(
                            Cow::Owned(format!("{PRICE_LINE_HIT_PREFIX}{}", entry.id.get())),
                            Some(CursorStyle::PointingHand),
                        ));
                    }
                }
                None
            }
            PrimitiveHitPass::Plot => {
                if !bounds_contains(plot, pt) {
                    return None;
                }
                for entry in self.entries.iter().rev() {
                    if !entry.spec.visible {
                        continue;
                    }
                    let Some(y) = ctx.value_to_y(entry.spec.price) else {
                        continue;
                    };
                    if y < y0 || y > y1 {
                        continue;
                    }
                    if (pt.1 - y).abs() <= LINE_HIT_TOLERANCE {
                        return Some(PrimitiveHit::new(
                            Cow::Owned(format!("{PRICE_LINE_HIT_PREFIX}{}", entry.id.get())),
                            Some(CursorStyle::PointingHand),
                        ));
                    }
                }
                None
            }
            // TimeAxis and any future hit passes are not hit-testable for price lines.
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_line_crud_validation_autoscale_and_hit_parse() {
        assert_eq!(
            PriceLinePrimitive::try_new(PaneId::named("  ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "  ".to_owned(),
            }
        );
        let mut lines = PriceLinePrimitive::try_new(PaneId::Main).unwrap();
        let mut spec = PriceLineSpec::new(105.5);
        spec.include_in_autoscale = true;
        let id = lines.try_add(spec.clone()).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines.get(id), Some(&spec));

        // Update missing ID fails with PriceLineNotFound.
        let missing = PriceLineId(999);
        assert_eq!(
            lines.try_update(missing, PriceLineSpec::new(110.0)),
            Err(OverlayError::PriceLineNotFound { line_id: missing })
        );

        // Invalid spec fails atomically without modifying existing entry.
        assert!(matches!(
            lines.try_update(id, PriceLineSpec::new(f64::NAN)),
            Err(OverlayError::InvalidFiniteValue { field: "price", value }) if value.is_nan()
        ));
        assert_eq!(lines.get(id).unwrap().price, 105.5);

        // Autoscale reflects include_in_autoscale entries and respects visible.
        let model = ChartModel::default();
        assert_eq!(lines.autoscale_info(&model, 0..10), Some((105.5, 105.5)));
        assert!(lines.try_set_visible(id, false).unwrap());
        assert!(!lines.try_set_visible(id, false).unwrap());
        assert_eq!(lines.autoscale_info(&model, 0..10), None);
        assert_eq!(
            lines.try_set_visible(missing, true),
            Err(OverlayError::PriceLineNotFound { line_id: missing })
        );
        assert!(lines.try_set_visible(id, true).unwrap());

        // Hit parser decodes id cleanly.
        let hit = PrimitiveHit::new(Cow::Owned(format!("price_line:{}", id.get())), None);
        assert_eq!(PriceLineHit::parse(&hit), Some(id));
        assert_eq!(
            PriceLineHit::parse(&PrimitiveHit::new("other:1", None)),
            None
        );

        assert!(lines.remove(id).is_some());
        assert!(lines.is_empty());
    }
}
