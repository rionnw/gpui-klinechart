//! Background symbol/timeframe watermark (`WatermarkPrimitive`).

use gpui_kit::{App, FontWeight, TextAlign, Window, point, px};
use gpui_klinechart::{
    Color, PaneId, Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::error::{OverlayError, validate_pane, validate_positive};

/// A single styled line rendered by [`WatermarkPrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WatermarkLine {
    /// Text content of the line.
    pub text: String,
    /// Font size in logical pixels (must be finite and `> 0`).
    pub font_size: f32,
    /// Optional explicit color; `None` falls back to `ctx.palette().muted_text`
    /// at `0.25` alpha.
    pub color: Option<Color>,
    /// Whether to render using bold font weight.
    pub bold: bool,
}

impl WatermarkLine {
    /// Creates a watermark line with default theme-derived color.
    #[must_use]
    pub fn new(text: impl Into<String>, font_size: f32) -> Self {
        Self {
            text: text.into(),
            font_size,
            color: None,
            bold: true,
        }
    }
}

/// Alignment anchor for [`WatermarkPrimitive`] inside the main pane plot area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WatermarkAnchor {
    /// Centered horizontally and vertically.
    #[default]
    Center,
    /// Pinned near the top-left corner with padding.
    TopLeft,
    /// Pinned near the bottom-right corner with padding.
    BottomRight,
}

const MAX_WATERMARK_FONT_SIZE: f32 = 512.0;

/// Pane-scoped `BehindSeries` watermark primitive (defaults to the main pane).
#[derive(Debug, Clone)]
pub struct WatermarkPrimitive {
    pane: PaneId,
    lines: Vec<WatermarkLine>,
    anchor: WatermarkAnchor,
    visible: bool,
}

impl Default for WatermarkPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl WatermarkPrimitive {
    /// Creates an empty visible watermark centered in the main pane.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pane: PaneId::Main,
            lines: Vec::new(),
            anchor: WatermarkAnchor::Center,
            visible: true,
        }
    }

    /// Creates an empty visible watermark mounted on `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane id.
    pub fn try_new_in_pane(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            lines: Vec::new(),
            anchor: WatermarkAnchor::Center,
            visible: true,
        })
    }

    /// Returns the pane this watermark is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Atomically validates and replaces watermark lines.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPositiveValue`] if any line has a
    /// non-positive, non-finite, or excessively large `font_size` (`> 512.0`),
    /// leaving existing lines unchanged.
    pub fn try_set_lines(&mut self, lines: Vec<WatermarkLine>) -> Result<(), OverlayError> {
        for line in &lines {
            validate_positive("font_size", line.font_size)?;
            if line.font_size > MAX_WATERMARK_FONT_SIZE
                || !(f64::from(line.font_size) * 1.25).is_finite()
            {
                return Err(OverlayError::InvalidPositiveValue {
                    field: "font_size",
                    value: line.font_size,
                });
            }
        }
        self.lines = lines;
        Ok(())
    }

    /// Sets the anchor position inside the main pane.
    pub fn set_anchor(&mut self, anchor: WatermarkAnchor) {
        self.anchor = anchor;
    }

    /// Returns the active anchor position.
    #[must_use]
    pub fn anchor(&self) -> WatermarkAnchor {
        self.anchor
    }

    /// Toggles watermark visibility.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns whether the watermark is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Returns configured watermark lines.
    #[must_use]
    pub fn lines(&self) -> &[WatermarkLine] {
        &self.lines
    }
}

impl Primitive for WatermarkPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::BehindSeries
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible || self.lines.is_empty() {
            return;
        }
        let bounds = ctx.plot_bounds();
        let plot_x = f32::from(bounds.origin.x) as f64;
        let plot_y = f32::from(bounds.origin.y) as f64;
        let plot_w = f32::from(bounds.size.width) as f64;
        let plot_h = f32::from(bounds.size.height) as f64;
        if plot_w <= 0.0 || plot_h <= 0.0 {
            return;
        }

        let line_gap = 6.0_f64;
        let mut total_h = 0.0_f64;
        for (idx, line) in self.lines.iter().enumerate() {
            total_h += f64::from(line.font_size) * 1.25;
            if idx + 1 < self.lines.len() {
                total_h += line_gap;
            }
        }

        let pad = 20.0_f64;
        let mut cur_y = match self.anchor {
            WatermarkAnchor::Center => plot_y + (plot_h - total_h) * 0.5,
            WatermarkAnchor::TopLeft => plot_y + pad,
            WatermarkAnchor::BottomRight => plot_y + plot_h - pad - total_h,
        };

        let mut default_color = ctx.palette().muted_text;
        default_color.a *= 0.25;

        for line in &self.lines {
            let line_h = f64::from(line.font_size) * 1.25;
            if !line.text.is_empty() {
                let color = line
                    .color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or(default_color);
                let weight = if line.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                };
                let shaped = ctx.shape_text(window, &line.text, line.font_size, color, weight);
                let text_w = f32::from(shaped.width) as f64;
                let x = match self.anchor {
                    WatermarkAnchor::Center => plot_x + (plot_w - text_w) * 0.5,
                    WatermarkAnchor::TopLeft => plot_x + pad,
                    WatermarkAnchor::BottomRight => plot_x + plot_w - pad - text_w,
                };
                let _ = shaped.paint(
                    point(px(x as f32), px(cur_y as f32)),
                    px(line_h as f32),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            cur_y += line_h + line_gap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watermark_validates_font_size_atomically() {
        let mut wm = WatermarkPrimitive::new();
        wm.try_set_lines(vec![WatermarkLine::new("BTCUSDT", 36.0)])
            .unwrap();
        assert_eq!(wm.lines().len(), 1);

        assert_eq!(
            wm.try_set_lines(vec![
                WatermarkLine::new("OK", 24.0),
                WatermarkLine::new("BAD", 0.0),
            ]),
            Err(OverlayError::InvalidPositiveValue {
                field: "font_size",
                value: 0.0,
            })
        );
        assert_eq!(wm.lines().len(), 1);
        assert_eq!(wm.lines()[0].text, "BTCUSDT");

        // Overflowing font_size is rejected atomically.
        assert_eq!(
            wm.try_set_lines(vec![WatermarkLine::new("HUGE", f32::MAX)]),
            Err(OverlayError::InvalidPositiveValue {
                field: "font_size",
                value: f32::MAX,
            })
        );
        assert_eq!(wm.lines()[0].text, "BTCUSDT");

        // Subpane watermark validates pane id and exposes scope.
        assert_eq!(
            WatermarkPrimitive::try_new_in_pane(PaneId::named("  ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "  ".to_owned(),
            }
        );
        let sub_wm = WatermarkPrimitive::try_new_in_pane(PaneId::named("rsi")).unwrap();
        assert_eq!(sub_wm.pane(), &PaneId::named("rsi"));
        assert_eq!(sub_wm.scope(), PrimitiveScope::Pane(PaneId::named("rsi")));
    }
}
