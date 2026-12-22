//! Interactive crosshair-tracking action button overlay
//! (`CrosshairActionPrimitive`) rendered inside the right edge of a pane at the
//! active horizontal crosshair line.

use gpui_kit::{
    App, Bounds, ContentMask, Corners, CursorStyle, Edges, FontWeight, Pixels, Point, TextAlign,
    Window, fill, point, px, size,
};
use gpui_klinechart::{
    Color, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, validate_non_empty_id, validate_pane, validate_positive, validate_range,
};
use crate::stroke::bounds_contains;

const CROSSHAIR_ACTION_BUTTON_HIT: &str = "crosshair_action:button";
const DEFAULT_SIZE: f32 = 18.0;
const MIN_SIZE: f32 = 8.0;
const MAX_SIZE: f32 = 48.0;
const DEFAULT_RIGHT_MARGIN: f32 = 2.0;
const MAX_RIGHT_MARGIN: f32 = 64.0;
const MAX_FONT_SIZE: f32 = 48.0;
const DEFAULT_LABEL: &str = "+";

/// Visual appearance and layout configuration for [`CrosshairActionPrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct CrosshairActionStyle {
    /// Square button side length in logical pixels (`8.0..=48.0`).
    pub size: f32,
    /// Horizontal gap from the right edge of `plot_bounds()` in logical pixels (`0.0..=64.0`).
    pub right_margin: f32,
    /// Optional corner radius override in logical pixels (`None` inherits
    /// `ChartStyle::crosshair_label_corner_radius`; `Some` must be finite and `>= 0.0`).
    pub corner_radius: Option<f32>,
    /// Label rendered centered inside the action button (must not be empty or whitespace-only).
    pub label: String,
    /// Optional label font size in logical pixels (`None` derives from
    /// `(size * 0.72).clamp(9.0, 20.0)`; `Some` must be finite and `0.0 < font_size <= 48.0`).
    pub font_size: Option<f32>,
    /// Optional idle button fill color (`None` inherits
    /// `ChartStyle::crosshair_label_background`, falling back to `palette.border`).
    pub background: Option<Color>,
    /// Optional hovered button fill color (`None` falls back to `palette.up_candle`).
    pub hover_background: Option<Color>,
    /// Optional pinned/active button fill color used when
    /// `ctx.is_crosshair_pinned()` is `true` (`None` falls back to resolved `hover_background`).
    pub active_background: Option<Color>,
    /// Optional idle/hover label color (`None` inherits `ChartStyle::crosshair_label_text`
    /// when idle, or selects high-contrast text over `hover_background` while hovered).
    pub text_color: Option<Color>,
    /// Optional pinned/active label color (`None` uses
    /// [`contrasting_text_color_over`] against the resolved active background).
    pub active_text_color: Option<Color>,
    /// Optional 1px border color (`None` inherits `palette.border`).
    pub border_color: Option<Color>,
}

impl Default for CrosshairActionStyle {
    fn default() -> Self {
        Self {
            size: DEFAULT_SIZE,
            right_margin: DEFAULT_RIGHT_MARGIN,
            corner_radius: None,
            label: DEFAULT_LABEL.to_owned(),
            font_size: None,
            background: None,
            hover_background: None,
            active_background: None,
            text_color: None,
            active_text_color: None,
            border_color: None,
        }
    }
}

impl CrosshairActionStyle {
    /// Sets [`Self::size`] and returns `self`.
    #[must_use]
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Sets [`Self::right_margin`] and returns `self`.
    #[must_use]
    pub fn with_right_margin(mut self, right_margin: f32) -> Self {
        self.right_margin = right_margin;
        self
    }

    /// Sets [`Self::corner_radius`] and returns `self`.
    #[must_use]
    pub fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = Some(corner_radius);
        self
    }

    /// Sets [`Self::label`] and returns `self`.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Sets [`Self::font_size`] and returns `self`.
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// Sets [`Self::background`] and returns `self`.
    #[must_use]
    pub fn with_background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    /// Sets [`Self::hover_background`] and returns `self`.
    #[must_use]
    pub fn with_hover_background(mut self, color: Color) -> Self {
        self.hover_background = Some(color);
        self
    }

    /// Sets [`Self::active_background`] and returns `self`.
    #[must_use]
    pub fn with_active_background(mut self, color: Color) -> Self {
        self.active_background = Some(color);
        self
    }

    /// Sets [`Self::text_color`] and returns `self`.
    #[must_use]
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Sets [`Self::active_text_color`] and returns `self`.
    #[must_use]
    pub fn with_active_text_color(mut self, color: Color) -> Self {
        self.active_text_color = Some(color);
        self
    }

    /// Sets [`Self::border_color`] and returns `self`.
    #[must_use]
    pub fn with_border_color(mut self, color: Color) -> Self {
        self.border_color = Some(color);
        self
    }

    /// Validates all numeric and text style fields.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `size`, `right_margin`, `corner_radius`,
    /// `font_size`, or `label` is invalid.
    pub fn validate(&self) -> Result<(), OverlayError> {
        validate_range("crosshair_action.size", self.size, MIN_SIZE, MAX_SIZE)?;
        validate_range(
            "crosshair_action.right_margin",
            self.right_margin,
            0.0,
            MAX_RIGHT_MARGIN,
        )?;
        if let Some(radius) = self.corner_radius {
            validate_range("crosshair_action.corner_radius", radius, 0.0, f32::MAX)?;
        }
        validate_non_empty_id("crosshair_action.label", &self.label)?;
        if let Some(fs) = self.font_size {
            validate_positive("crosshair_action.font_size", fs)?;
            if fs > MAX_FONT_SIZE {
                return Err(OverlayError::InvalidRange {
                    field: "crosshair_action.font_size",
                    value: fs,
                    min: 0.0,
                    max: MAX_FONT_SIZE,
                });
            }
        }
        Ok(())
    }
}

/// Typed hit target decoded from a [`PrimitiveHit`] emitted by
/// [`CrosshairActionPrimitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CrosshairActionHit {
    /// Clicked or hovered the crosshair action button.
    Button,
}

impl CrosshairActionHit {
    /// Parses a [`PrimitiveHit`] produced by [`CrosshairActionPrimitive`].
    #[must_use]
    pub fn parse(hit: &PrimitiveHit) -> Option<Self> {
        (hit.part_id.as_ref() == CROSSHAIR_ACTION_BUTTON_HIT).then_some(Self::Button)
    }
}

/// Pane-scoped `AboveCrosshair` action button (`+` by default) anchored near
/// the right edge of `plot_bounds()` at the active horizontal crosshair line.
///
/// Hosts handle clicks via `KLineChart::set_on_pointer_event` by matching
/// [`CrosshairActionHit::parse`] (for example to pin the crosshair, create an
/// alert, or open a quick-order menu at `event.value`).
#[derive(Debug, Clone)]
pub struct CrosshairActionPrimitive {
    pane: PaneId,
    visible: bool,
    style: CrosshairActionStyle,
}

impl Default for CrosshairActionPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl CrosshairActionPrimitive {
    /// Creates a visible crosshair action button mounted on [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            pane: PaneId::Main,
            visible: true,
            style: CrosshairActionStyle::default(),
        }
    }

    /// Creates a visible crosshair action button mounted on `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank named pane id.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            ..Self::new()
        })
    }

    /// Returns the pane this action button is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Returns whether the action button is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides the action button.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns the active [`CrosshairActionStyle`].
    #[must_use]
    pub fn style(&self) -> &CrosshairActionStyle {
        &self.style
    }

    /// Atomically validates and replaces [`CrosshairActionStyle`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field in `style` is invalid, leaving the
    /// previous style unchanged.
    pub fn try_set_style(&mut self, style: CrosshairActionStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.style = style;
        Ok(())
    }

    fn button_rect(&self, ctx: &PrimitivePaintContext<'_>) -> Option<Bounds<Pixels>> {
        if !self.visible {
            return None;
        }
        let cy = ctx.crosshair_y().filter(|y| y.is_finite())?;
        let _value = ctx.crosshair_value().filter(|v| v.is_finite())?;
        let bounds = ctx.plot_bounds();
        let left = f32::from(bounds.origin.x) as f64;
        let top = f32::from(bounds.origin.y) as f64;
        let width = f32::from(bounds.size.width) as f64;
        let height = f32::from(bounds.size.height) as f64;
        let sz = f64::from(self.style.size);
        let margin = f64::from(self.style.right_margin);
        if !left.is_finite()
            || !top.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || !sz.is_finite()
            || !margin.is_finite()
            || sz <= 0.0
            || margin < 0.0
            || height < sz
            || width < sz + margin
        {
            return None;
        }
        let x = left + width - margin - sz;
        let y = (cy - sz * 0.5).clamp(top, top + height - sz);
        Some(Bounds::new(
            point(px(x as f32), px(y as f32)),
            size(px(sz as f32), px(sz as f32)),
        ))
    }
}

impl Primitive for CrosshairActionPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveCrosshair
    }

    fn is_hit_testable(&self) -> bool {
        true
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        let Some(rect) = self.button_rect(ctx) else {
            return;
        };
        let hovered = ctx
            .cursor_position()
            .is_some_and(|p| bounds_contains(rect, (f32::from(p.x) as f64, f32::from(p.y) as f64)));
        let active = ctx.is_crosshair_pinned();
        let palette = ctx.palette();
        let chart_style = ctx.style();
        let hover_bg = self
            .style
            .hover_background
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.up_candle);
        let bg = if active {
            self.style
                .active_background
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(hover_bg)
        } else if hovered {
            hover_bg
        } else {
            self.style
                .background
                .or(chart_style.crosshair_label_background)
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(palette.border)
        };
        let fg = if active {
            self.style
                .active_text_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or_else(|| contrasting_text_color_over(bg, palette.panel_background))
        } else if hovered {
            self.style
                .text_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or_else(|| contrasting_text_color_over(bg, palette.panel_background))
        } else {
            self.style
                .text_color
                .map(|c| ctx.resolve_color(c))
                .or_else(|| {
                    self.style
                        .background
                        .is_some()
                        .then(|| contrasting_text_color_over(bg, palette.panel_background))
                })
                .or_else(|| {
                    chart_style
                        .crosshair_label_text
                        .map(|c| ctx.resolve_color(c))
                })
                .unwrap_or(palette.text)
        };
        let border = self
            .style
            .border_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.border);
        let corner_radius = self
            .style
            .corner_radius
            .unwrap_or(chart_style.crosshair_label_corner_radius)
            .max(0.0);

        window.paint_quad(
            fill(rect, bg)
                .corner_radii(Corners::all(px(corner_radius)))
                .border_color(border)
                .border_widths(Edges::all(px(1.0))),
        );

        let font_size = self
            .style
            .font_size
            .unwrap_or_else(|| (self.style.size * 0.72).clamp(9.0, 20.0));
        let line_h = f64::from(font_size * 1.15);
        let shaped = ctx.shape_text(window, &self.style.label, font_size, fg, FontWeight::MEDIUM);
        let tx = f32::from(rect.origin.x) as f64
            + (f32::from(rect.size.width) as f64 - f32::from(shaped.width) as f64) * 0.5;
        let ty =
            f32::from(rect.origin.y) as f64 + (f32::from(rect.size.height) as f64 - line_h) * 0.5;
        window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
            let _ = shaped.paint(
                point(px(tx as f32), px(ty as f32)),
                px(line_h as f32),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        if !self.visible || pass != PrimitiveHitPass::Plot {
            return None;
        }
        let rect = self.button_rect(ctx)?;
        let pt = (f32::from(point.x) as f64, f32::from(point.y) as f64);
        bounds_contains(rect, pt).then(|| {
            PrimitiveHit::new(CROSSHAIR_ACTION_BUTTON_HIT, Some(CursorStyle::PointingHand))
        })
    }
}
