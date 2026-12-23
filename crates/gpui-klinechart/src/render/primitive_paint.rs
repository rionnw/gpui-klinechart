//! Canvas painting methods on [`PrimitivePaintContext`].
//!
//! Kept in Layer 3 (`render/`) so `primitive.rs` stays strictly free of GPUI
//! canvas painting and text-system calls while preserving the full public
//! [`PrimitivePaintContext`] API surface.

use gpui_kit::{
    App, Bounds, ContentMask, FontWeight, Hsla, Pixels, ShapedLine, TextAlign, Window, fill, point,
    px,
};

use crate::primitive::PrimitivePaintContext;

use super::text::shape_line_uncached;

impl PrimitivePaintContext<'_> {
    /// Paints a right-axis value pill using the exact geometry returned by
    /// [`Self::value_axis_tag_bounds`] and matching the built-in last-price
    /// badge style.
    pub fn paint_value_axis_tag(
        &self,
        y: f64,
        label: &str,
        background: Hsla,
        text_color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> Bounds<Pixels> {
        let bounds = self.value_axis_tag_bounds(y);
        window.paint_quad(fill(bounds, background));
        let font_size = self.style().label_font_size;
        let badge_y = f32::from(bounds.origin.y) as f64;
        let badge_h = f32::from(bounds.size.height) as f64;
        let line_height = f64::from(font_size * 1.25);
        let text_y = badge_y + (badge_h - line_height) * 0.5;
        let text_x = f32::from(bounds.origin.x) + 6.0;
        let shaped = self.shape_text(window, label, font_size, text_color, FontWeight::BOLD);
        let _ = shaped.paint(
            point(px(text_x), px(text_y as f32)),
            px(font_size * 1.25),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        bounds
    }

    /// Paints a bottom time-axis timestamp pill using the exact geometry
    /// returned by [`Self::time_axis_tag_bounds`] so painted pills and
    /// hit-testing zones stay identical.
    pub fn paint_time_axis_tag(
        &self,
        x: f64,
        label: &str,
        background: Hsla,
        text_color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> Bounds<Pixels> {
        let bounds = self.time_axis_tag_bounds(x, label);
        window.paint_quad(fill(bounds, background));
        let small_font = self.style().small_font_size;
        let shaped = self.shape_text(window, label, small_font, text_color, FontWeight::BOLD);
        let badge_x = f32::from(bounds.origin.x) as f64;
        let badge_y = f32::from(bounds.origin.y) as f64;
        let badge_w = f32::from(bounds.size.width) as f64;
        let badge_h = f32::from(bounds.size.height) as f64;
        let line_height = f64::from(small_font * 1.25);
        let text_x = badge_x + (badge_w - f32::from(shaped.width) as f64) * 0.5;
        let text_y = badge_y + (badge_h - line_height) * 0.5;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let _ = shaped.paint(
                point(px(text_x as f32), px(text_y as f32)),
                px(small_font * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
        bounds
    }

    /// Shapes `text` using the chart's bounded text-shape cache when present.
    pub fn shape_text(
        &self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
    ) -> ShapedLine {
        let style = self.style();
        let font_family = &style.font_family;
        let tabular_nums = style.tabular_nums;
        if let Some(shaper) = self.text_shaper() {
            shaper.shape_text(
                window,
                text,
                font_size,
                color,
                weight,
                font_family,
                tabular_nums,
            )
        } else {
            shape_line_uncached(
                window,
                text,
                font_size,
                color,
                weight,
                font_family,
                tabular_nums,
            )
        }
    }
}
