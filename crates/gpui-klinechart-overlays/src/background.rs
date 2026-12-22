//! Full-stack timestamp-range background shading (`BackgroundBandsPrimitive`).

use std::ops::Range;

use gpui_kit::{App, Bounds, Window, fill, point, px, size};
use gpui_klinechart::{Color, Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope};

use crate::error::OverlayError;

/// A generic half-open timestamp interval `[start, end)` shaded behind the
/// chart grid across all panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BackgroundBand {
    /// Inclusive start timestamp.
    pub start: i64,
    /// Exclusive end timestamp (must satisfy `start < end`).
    pub end: i64,
    /// Fill color applied across the full plot stack.
    pub color: Color,
}

impl BackgroundBand {
    /// Creates a new background band over `[start, end)`.
    #[must_use]
    pub const fn new(start: i64, end: i64, color: Color) -> Self {
        Self { start, end, color }
    }
}

/// Full-stack `BehindGrid` primitive that shades timestamp intervals with
/// `O(log N)` visible-range pruning while preserving input paint order.
#[derive(Debug, Clone)]
pub struct BackgroundBandsPrimitive {
    visible: bool,
    bands: Vec<BackgroundBand>,
    prefix_max_end: Vec<i64>,
    suffix_min_start: Vec<i64>,
}

impl Default for BackgroundBandsPrimitive {
    fn default() -> Self {
        Self {
            visible: true,
            bands: Vec::new(),
            prefix_max_end: Vec::new(),
            suffix_min_start: Vec::new(),
        }
    }
}

impl BackgroundBandsPrimitive {
    /// Creates an empty background bands primitive.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether background bands are visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all background bands.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Atomically validates and replaces all background bands.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidBand`] if any band does not satisfy
    /// `start < end`, leaving existing bands untouched.
    pub fn try_set_bands(&mut self, bands: &[BackgroundBand]) -> Result<(), OverlayError> {
        for (index, band) in bands.iter().enumerate() {
            if band.start >= band.end {
                return Err(OverlayError::InvalidBand {
                    index,
                    start: band.start,
                    end: band.end,
                });
            }
        }
        let (prefix, suffix) = build_band_indices(bands);
        self.bands.clear();
        self.bands.extend_from_slice(bands);
        self.prefix_max_end = prefix;
        self.suffix_min_start = suffix;
        Ok(())
    }

    /// Removes all background bands.
    pub fn clear(&mut self) {
        self.bands.clear();
        self.prefix_max_end.clear();
        self.suffix_min_start.clear();
    }

    /// Returns all registered bands in paint order.
    #[must_use]
    pub fn bands(&self) -> &[BackgroundBand] {
        &self.bands
    }

    /// Returns the number of registered bands.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bands.len()
    }

    /// Returns `true` when no bands are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }
}

fn build_band_indices(bands: &[BackgroundBand]) -> (Vec<i64>, Vec<i64>) {
    let mut prefix = Vec::with_capacity(bands.len());
    let mut running_end = i64::MIN;
    for band in bands {
        running_end = running_end.max(band.end);
        prefix.push(running_end);
    }
    let mut suffix = vec![i64::MAX; bands.len()];
    let mut running_start = i64::MAX;
    for (index, band) in bands.iter().enumerate().rev() {
        running_start = running_start.min(band.start);
        suffix[index] = running_start;
    }
    (prefix, suffix)
}

fn visible_band_range(
    first_timestamp: i64,
    last_timestamp: i64,
    band_count: usize,
    prefix: &[i64],
    suffix: &[i64],
) -> Range<usize> {
    if prefix.len() != band_count || suffix.len() != band_count {
        return 0..band_count;
    }
    let start = prefix.partition_point(|&max_end| max_end <= first_timestamp);
    let end = suffix.partition_point(|&min_start| min_start <= last_timestamp);
    start..end.max(start).min(band_count)
}

impl Primitive for BackgroundBandsPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::FullStack
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::BehindGrid
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, _cx: &mut App) {
        let visible = ctx.visible_range();
        if !self.visible || visible.is_empty() || self.bands.is_empty() {
            return;
        }
        let model = ctx.model();
        let Some(first_timestamp) = model.view_timestamp(visible.start) else {
            return;
        };
        let Some(last_timestamp) = model.view_timestamp(visible.end - 1) else {
            return;
        };
        let stack = ctx.stack_bounds();
        let plot_x = f32::from(stack.origin.x) as f64;
        let plot_y = f32::from(stack.origin.y) as f64;
        let plot_right = plot_x + f32::from(stack.size.width) as f64;
        let stack_height = (f32::from(stack.size.height) as f64).max(0.0);
        let (vis_lo_ts, vis_hi_ts) = crate::stroke::visible_time_window(ctx, plot_x, plot_right)
            .unwrap_or((first_timestamp, last_timestamp));

        let index_range = visible_band_range(
            vis_lo_ts,
            vis_hi_ts,
            self.bands.len(),
            &self.prefix_max_end,
            &self.suffix_min_start,
        );
        for band in &self.bands[index_range] {
            if band.end <= vis_lo_ts || band.start >= vis_hi_ts {
                continue;
            }
            let Some(left) = ctx.timestamp_to_x(band.start) else {
                continue;
            };
            let Some(right) = ctx.timestamp_to_x(band.end) else {
                continue;
            };
            let Some((lo_x, hi_x)) =
                crate::stroke::clamp_horizontal_span(left, right, plot_x, plot_right)
            else {
                continue;
            };
            let x0 = ctx.snap(lo_x);
            let x1 = ctx.snap(hi_x);
            if x1 <= x0 {
                continue;
            }
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x0 as f32), px(plot_y as f32)),
                    size(px((x1 - x0) as f32), px(stack_height as f32)),
                ),
                ctx.resolve_color(band.color),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_bands_validate_atomically_and_prune_order_preservingly() {
        let mut prim = BackgroundBandsPrimitive::new();
        let valid = [
            BackgroundBand::new(100, 200, Color::rgb(1, 1, 1)),
            BackgroundBand::new(0, 50, Color::rgb(2, 2, 2)),
            BackgroundBand::new(60, 80, Color::rgb(3, 3, 3)),
        ];
        prim.try_set_bands(&valid).unwrap();
        assert_eq!(prim.len(), 3);

        // Invalid band must fail atomically without modifying existing bands.
        let invalid = [
            BackgroundBand::new(0, 10, Color::rgb(1, 1, 1)),
            BackgroundBand::new(20, 20, Color::rgb(2, 2, 2)),
        ];
        assert_eq!(
            prim.try_set_bands(&invalid),
            Err(OverlayError::InvalidBand {
                index: 1,
                start: 20,
                end: 20,
            })
        );
        assert_eq!(prim.bands(), &valid);

        let (prefix, suffix) = build_band_indices(&valid);
        assert_eq!(visible_band_range(500, 600, 3, &prefix, &suffix), 3..3);
        assert_eq!(visible_band_range(-100, -50, 3, &prefix, &suffix), 0..0);
        assert_eq!(visible_band_range(75, 120, 3, &prefix, &suffix), 0..3);

        prim.clear();
        assert!(prim.is_empty());

        // Continuous sub-bar span strictly between two consecutive bars retains positive width.
        let (x0, x1) = crate::stroke::clamp_horizontal_span(12.5, 17.5, 0.0, 100.0).unwrap();
        assert!(x1 > x0);
        assert_eq!((x0, x1), (12.5, 17.5));
    }
}
