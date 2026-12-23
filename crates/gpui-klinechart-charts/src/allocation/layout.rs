//! Pure layout geometry and polar/bar hit-testing for portfolio allocation
//! charts (`Donut` and diverging `ExposureBar`).

use std::f64::consts::{FRAC_PI_2, TAU};

use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use gpui_klinechart::{Color, TrendPalette};

use super::{AllocationItem, AllocationLayoutMode, AllocationStyle};

const START_ANGLE_F32: f32 = -(FRAC_PI_2 as f32);
const FULL_CIRCLE_EPS: f32 = 1e-4;
const MAX_EFFECTIVE_PAD_FRACTION: f32 = 0.25;
const MIN_BAR_PX: f32 = 1.5;

/// Computed geometric slice or bar entry inside an [`AllocationLayout`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AllocationSlice {
    /// Original index into the input `items` slice.
    pub index: usize,
    /// Identifier copied from the source [`AllocationItem`].
    pub id: String,
    /// Display label copied from the source [`AllocationItem`].
    pub label: String,
    /// Raw numeric value copied from the source [`AllocationItem`].
    pub value: f64,
    /// Share of [`AllocationLayout::gross_total`]: in `(0.0, 1.0]` for
    /// [`AllocationLayoutMode::Donut`], signed in `[-1.0, 1.0]` for
    /// [`AllocationLayoutMode::ExposureBar`].
    pub share: f64,
    /// Resolved fill color for this slice or bar.
    pub color: Color,
    /// Start angle in radians (clockwise from 12 o'clock, `-PI / 2`).
    pub start_angle: f32,
    /// End angle in radians (clockwise, strictly greater than `start_angle`
    /// in donut mode).
    pub end_angle: f32,
    /// Bar rectangle `(x, y, width, height)` in container coordinates when
    /// laid out in [`AllocationLayoutMode::ExposureBar`] mode.
    pub bar_rect: Option<(f32, f32, f32, f32)>,
}

/// Pure geometric layout produced by [`compute_allocation_layout`].
///
/// Coordinates (`center_x`, `center_y`, `zero_x`, `plot_bounds`, `legend_rows`,
/// and [`AllocationSlice::bar_rect`]) share the same coordinate space as the
/// `bounds` passed to [`compute_allocation_layout`].
///
/// Total conventions:
/// - `long_total`: sum of positive finite values (`>= 0.0`).
/// - `short_total`: signed sum of negative finite values (`<= 0.0`).
/// - `gross_total`: sum of absolute values (`long_total - short_total >= 0.0`).
/// - `net_total`: signed net sum (`long_total + short_total`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AllocationLayout {
    /// Active layout mode used to compute geometry.
    pub mode: AllocationLayoutMode,
    /// Donut center X coordinate in container space.
    pub center_x: f32,
    /// Donut center Y coordinate in container space.
    pub center_y: f32,
    /// Donut outer radius in logical pixels (`0.0` in bar mode or tiny bounds).
    pub outer_radius: f32,
    /// Donut inner cutout radius in logical pixels (`0.0` for solid pie).
    pub inner_radius: f32,
    /// Zero-axis X coordinate for diverging bars in container space.
    pub zero_x: f32,
    /// Bounds allocated to the main donut or bar plot area.
    pub plot_bounds: Bounds<Pixels>,
    /// Interactive row bounds paired with slice index into [`Self::slices`].
    pub legend_rows: Vec<(usize, Bounds<Pixels>)>,
    /// Positioned slices or bars in display order.
    pub slices: Vec<AllocationSlice>,
    /// Sum of absolute magnitudes of included items (`>= 0.0`).
    pub gross_total: f64,
    /// Signed sum of included items (`long_total + short_total`).
    pub net_total: f64,
    /// Sum of positive included items (`>= 0.0`).
    pub long_total: f64,
    /// Signed sum of negative included items (`<= 0.0`).
    pub short_total: f64,
}

impl AllocationLayout {
    /// Hit-tests `point` against slices/bars first, falling back to legend rows.
    ///
    /// Returns the index into [`Self::slices`], if any.
    #[must_use]
    pub fn hit_test(&self, point: Point<Pixels>, hover_explode_px: f32) -> Option<usize> {
        self.slice_hit_test(point, hover_explode_px)
            .or_else(|| self.legend_hit_test(point))
    }

    /// Hit-tests `point` directly against donut wedges or exposure bars.
    ///
    /// Returns the index into [`Self::slices`], if any.
    #[must_use]
    pub fn slice_hit_test(&self, point: Point<Pixels>, hover_explode_px: f32) -> Option<usize> {
        let px = f32::from(point.x);
        let py = f32::from(point.y);
        if !px.is_finite() || !py.is_finite() || self.slices.is_empty() {
            return None;
        }
        match self.mode {
            AllocationLayoutMode::Donut => {
                if !self.outer_radius.is_finite()
                    || self.outer_radius <= 0.0
                    || !self.inner_radius.is_finite()
                    || !self.center_x.is_finite()
                    || !self.center_y.is_finite()
                {
                    return None;
                }
                let explode = if hover_explode_px.is_finite() {
                    hover_explode_px.max(0.0)
                } else {
                    0.0
                };
                let dx = px - self.center_x;
                let dy = py - self.center_y;
                let dist = dx.hypot(dy);
                if !dist.is_finite()
                    || dist < self.inner_radius
                    || dist > self.outer_radius + explode
                {
                    return None;
                }
                // Handle center hit on solid pie where `inner_radius == 0.0`.
                if dist <= f32::EPSILON {
                    return Some(0);
                }
                let angle = f64::from(dy.atan2(dx));
                for (slice_idx, slice) in self.slices.iter().enumerate() {
                    if angle_in_arc(
                        angle,
                        f64::from(slice.start_angle),
                        f64::from(slice.end_angle),
                    ) {
                        return Some(slice_idx);
                    }
                }
                None
            }
            AllocationLayoutMode::ExposureBar => {
                for (slice_idx, slice) in self.slices.iter().enumerate() {
                    if let Some((bx, by, bw, bh)) = slice.bar_rect
                        && bx.is_finite()
                        && by.is_finite()
                        && bw.is_finite()
                        && bh.is_finite()
                        && bw > 0.0
                        && bh > 0.0
                        && px >= bx
                        && px <= bx + bw
                        && py >= by
                        && py <= by + bh
                    {
                        return Some(slice_idx);
                    }
                }
                None
            }
        }
    }

    /// Hit-tests `point` against legend rows (donut mode) or full item rows
    /// (exposure bar mode).
    ///
    /// Returns the index into [`Self::slices`], if any.
    #[must_use]
    pub fn legend_hit_test(&self, point: Point<Pixels>) -> Option<usize> {
        let px = f32::from(point.x);
        let py = f32::from(point.y);
        if !px.is_finite() || !py.is_finite() {
            return None;
        }
        for &(slice_idx, bounds) in &self.legend_rows {
            let bx = f32::from(bounds.origin.x);
            let by = f32::from(bounds.origin.y);
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            if bx.is_finite()
                && by.is_finite()
                && bw.is_finite()
                && bh.is_finite()
                && bw > 0.0
                && bh > 0.0
                && px >= bx
                && px <= bx + bw
                && py >= by
                && py <= by + bh
            {
                return Some(slice_idx);
            }
        }
        None
    }

    pub(crate) fn empty(mode: AllocationLayoutMode, bounds: Bounds<Pixels>) -> Self {
        let ox = safe_coord(f32::from(bounds.origin.x));
        let oy = safe_coord(f32::from(bounds.origin.y));
        Self {
            mode,
            center_x: ox,
            center_y: oy,
            outer_radius: 0.0,
            inner_radius: 0.0,
            zero_x: ox,
            plot_bounds: Bounds::new(point(px(ox), px(oy)), size(px(0.0), px(0.0))),
            legend_rows: Vec::new(),
            slices: Vec::new(),
            gross_total: 0.0,
            net_total: 0.0,
            long_total: 0.0,
            short_total: 0.0,
        }
    }
}

/// Computes pure donut or diverging exposure-bar layout geometry for `items`
/// inside `bounds`.
///
/// Non-finite and zero values are ignored safely (and negative values are
/// ignored in [`AllocationLayoutMode::Donut`] mode). Empty, degenerate, or
/// extreme finite magnitudes never panic or yield `NaN`/`Inf` coordinates.
#[must_use]
pub fn compute_allocation_layout(
    items: &[AllocationItem],
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
) -> AllocationLayout {
    match style.layout_mode {
        AllocationLayoutMode::Donut => compute_donut_layout(items, style, bounds),
        AllocationLayoutMode::ExposureBar => compute_exposure_bar_layout(items, style, bounds),
    }
}

#[derive(Clone, Copy)]
struct FilteredItem {
    orig_index: usize,
    value: f64,
}

fn compute_donut_layout(
    items: &[AllocationItem],
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
) -> AllocationLayout {
    let mut layout = AllocationLayout::empty(AllocationLayoutMode::Donut, bounds);
    let mut filtered: Vec<FilteredItem> = items
        .iter()
        .enumerate()
        .filter_map(|(orig_index, item)| {
            (item.value.is_finite() && item.value > 0.0).then_some(FilteredItem {
                orig_index,
                value: item.value,
            })
        })
        .collect();
    if filtered.is_empty() {
        return layout;
    }

    if style.sort_descending {
        filtered.sort_by(|a, b| {
            b.value
                .total_cmp(&a.value)
                .then_with(|| a.orig_index.cmp(&b.orig_index))
        });
    }

    let totals = compute_totals_and_shares(&filtered);
    layout.gross_total = totals.gross;
    layout.net_total = totals.net;
    layout.long_total = totals.long;
    layout.short_total = totals.short;

    let n = filtered.len();
    let pad_raw = if style.pad_angle_rad.is_finite() {
        style.pad_angle_rad.clamp(0.0, 0.25)
    } else {
        0.0
    };
    let effective_pad = if n > 1 {
        pad_raw.min((TAU as f32 * MAX_EFFECTIVE_PAD_FRACTION) / n as f32)
    } else {
        0.0
    };

    let mut cursor = 0.0_f64;
    let mut slices = Vec::with_capacity(n);
    for (pos, (entry, share)) in filtered.into_iter().zip(totals.shares).enumerate() {
        let item = &items[entry.orig_index];
        let raw_sweep = if n == 1 {
            TAU
        } else {
            (share.max(0.0) * TAU).max(0.0)
        };
        let half_pad = if n > 1 {
            (f64::from(effective_pad) * 0.5).min(raw_sweep * 0.3)
        } else {
            0.0
        };
        let start = f64::from(START_ANGLE_F32) + cursor + half_pad;
        let end = if n == 1 {
            f64::from(START_ANGLE_F32) + TAU
        } else {
            (f64::from(START_ANGLE_F32) + cursor + raw_sweep - half_pad).max(start + 1e-5)
        };
        cursor += raw_sweep;

        let color = item
            .color
            .unwrap_or_else(|| resolve_palette_color(&style.palette, pos, style.trend_palette));
        slices.push(AllocationSlice {
            index: entry.orig_index,
            id: item.id.clone(),
            label: item.label.clone(),
            value: entry.value,
            share: share.clamp(0.0, 1.0),
            color,
            start_angle: start as f32,
            end_angle: end as f32,
            bar_rect: None,
        });
    }
    layout.slices = slices;

    let Some((ox, oy, w, h)) = valid_bounds(bounds) else {
        return layout;
    };
    let pad = 14.0_f32.min(w.min(h) * 0.08);
    let ix = ox + pad;
    let iy = oy + pad;
    let iw = (w - pad * 2.0).max(0.0);
    let ih = (h - pad * 2.0).max(0.0);
    if iw <= 0.0 || ih <= 0.0 {
        return layout;
    }

    let font_size = safe_positive(style.font_size, 12.0);
    let small_font_size = safe_positive(style.small_font_size, 10.5);

    let (plot_rect, legend_rows) = if style.show_legend {
        layout_donut_with_legend(ix, iy, iw, ih, w, h, n, font_size, small_font_size)
    } else {
        ((ix, iy, iw, ih), Vec::new())
    };
    let (plot_x, plot_y, plot_w, plot_h) = plot_rect;
    layout.plot_bounds = Bounds::new(
        point(px(plot_x), px(plot_y)),
        size(px(plot_w.max(0.0)), px(plot_h.max(0.0))),
    );
    layout.legend_rows = legend_rows;

    let explode_margin = if style.hover_explode_px.is_finite() {
        style.hover_explode_px.max(0.0)
    } else {
        0.0
    };
    let ring_pad = 4.0_f32;
    let avail_r = (plot_w.min(plot_h) * 0.5) - explode_margin - ring_pad;
    let outer_radius = if avail_r.is_finite() {
        avail_r.max(0.0)
    } else {
        0.0
    };
    let ratio = if style.inner_radius_ratio.is_finite() {
        style.inner_radius_ratio.clamp(0.0, 0.9)
    } else {
        0.0
    };
    layout.outer_radius = outer_radius;
    layout.inner_radius = outer_radius * ratio;
    layout.center_x = plot_x + plot_w * 0.5;
    layout.center_y = plot_y + plot_h * 0.5;
    layout.zero_x = layout.center_x;
    layout
}

type LegendLayoutResult = ((f32, f32, f32, f32), Vec<(usize, Bounds<Pixels>)>);

#[allow(clippy::too_many_arguments)]
fn layout_donut_with_legend(
    ix: f32,
    iy: f32,
    iw: f32,
    ih: f32,
    total_w: f32,
    total_h: f32,
    slice_count: usize,
    font_size: f32,
    small_font_size: f32,
) -> LegendLayoutResult {
    let gap = 16.0_f32.min(iw.min(ih) * 0.05);
    let place_right = total_w >= total_h * 1.15 && total_w >= 360.0;

    if place_right {
        let max_legend_w = (iw - 120.0 - gap).max(0.0);
        if max_legend_w < 100.0 {
            return ((ix, iy, iw, ih), Vec::new());
        }
        let target_legend_w = (iw * 0.38).min(260.0).max(150.0_f32.min(max_legend_w));
        let legend_w = target_legend_w.min(max_legend_w);
        let plot_w = (iw - legend_w - gap).max(0.0);
        let legend_x = ix + plot_w + gap;

        let ideal_row_h = (font_size * 1.95).clamp(18.0, 28.0);
        let min_row_h = (small_font_size * 1.45).max(14.0);
        let row_h = if (slice_count as f32) * ideal_row_h <= ih {
            ideal_row_h
        } else {
            (ih / slice_count.max(1) as f32).clamp(min_row_h, ideal_row_h)
        };
        let visible_rows = ((ih / row_h).floor().max(0.0) as usize).min(slice_count);
        let total_legend_h = visible_rows as f32 * row_h;
        let start_y = iy + ((ih - total_legend_h) * 0.5).max(0.0);

        let mut rows = Vec::with_capacity(visible_rows);
        for idx in 0..visible_rows {
            let ry = start_y + idx as f32 * row_h;
            rows.push((
                idx,
                Bounds::new(point(px(legend_x), px(ry)), size(px(legend_w), px(row_h))),
            ));
        }
        return ((ix, iy, plot_w, ih), rows);
    }

    // Bottom legend when narrow/tall.
    if ih < 140.0 || iw < 120.0 {
        return ((ix, iy, iw, ih), Vec::new());
    }
    let cols = if iw >= 520.0 && slice_count >= 6 {
        3
    } else if iw >= 300.0 && slice_count >= 2 {
        2
    } else {
        1
    };
    let row_h = (font_size * 1.75).clamp(17.0, 24.0);
    let max_legend_h = (ih * 0.38).max(row_h);
    let needed_rows = slice_count.div_ceil(cols);
    let max_rows = (max_legend_h / row_h).floor().max(1.0) as usize;
    let visible_rows = needed_rows.min(max_rows);
    let legend_h = visible_rows as f32 * row_h;
    let plot_h = (ih - legend_h - gap).max(0.0);
    if plot_h < 40.0 {
        return ((ix, iy, iw, ih), Vec::new());
    }

    let col_gap = if cols > 1 { 12.0_f32 } else { 0.0 };
    let total_col_gaps = col_gap * (cols.saturating_sub(1) as f32);
    let col_w = ((iw - total_col_gaps) / cols as f32).max(0.0);
    let legend_y = iy + plot_h + gap;
    let max_items = (visible_rows * cols).min(slice_count);

    let mut rows = Vec::with_capacity(max_items);
    for idx in 0..max_items {
        let row = idx / cols;
        let col = idx % cols;
        let rx = ix + col as f32 * (col_w + col_gap);
        let ry = legend_y + row as f32 * row_h;
        rows.push((
            idx,
            Bounds::new(point(px(rx), px(ry)), size(px(col_w), px(row_h))),
        ));
    }
    ((ix, iy, iw, plot_h), rows)
}

fn compute_exposure_bar_layout(
    items: &[AllocationItem],
    style: &AllocationStyle,
    bounds: Bounds<Pixels>,
) -> AllocationLayout {
    let mut layout = AllocationLayout::empty(AllocationLayoutMode::ExposureBar, bounds);
    let mut filtered: Vec<FilteredItem> = items
        .iter()
        .enumerate()
        .filter_map(|(orig_index, item)| {
            (item.value.is_finite() && item.value != 0.0).then_some(FilteredItem {
                orig_index,
                value: item.value,
            })
        })
        .collect();
    if filtered.is_empty() {
        return layout;
    }

    if style.sort_descending {
        filtered.sort_by(|a, b| {
            b.value
                .total_cmp(&a.value)
                .then_with(|| a.orig_index.cmp(&b.orig_index))
        });
    }

    let totals = compute_totals_and_shares(&filtered);
    layout.gross_total = totals.gross;
    layout.net_total = totals.net;
    layout.long_total = totals.long;
    layout.short_total = totals.short;

    let n = filtered.len();
    let mut slices = Vec::with_capacity(n);
    for (entry, share) in filtered.iter().zip(totals.shares) {
        let item = &items[entry.orig_index];
        let color = item
            .color
            .unwrap_or_else(|| style.trend_palette.for_values(entry.value, 0.0));
        slices.push(AllocationSlice {
            index: entry.orig_index,
            id: item.id.clone(),
            label: item.label.clone(),
            value: entry.value,
            share: share.clamp(-1.0, 1.0),
            color,
            start_angle: 0.0,
            end_angle: 0.0,
            bar_rect: None,
        });
    }

    let Some((ox, oy, w, h)) = valid_bounds(bounds) else {
        layout.slices = slices;
        return layout;
    };

    let pad_x = 14.0_f32.min(w * 0.06);
    let pad_y = 12.0_f32.min(h * 0.06);
    let ix = ox + pad_x;
    let iy = oy + pad_y;
    let iw = (w - pad_x * 2.0).max(0.0);
    let ih = (h - pad_y * 2.0).max(0.0);
    if iw <= 0.0 || ih <= 0.0 {
        layout.slices = slices;
        return layout;
    }

    let font_size = safe_positive(style.font_size, 12.0);
    let kpi_h = if ih >= 110.0 {
        (font_size * 2.8).clamp(32.0, 44.0)
    } else {
        0.0
    };
    let bars_y = iy + kpi_h;
    let bars_h = (ih - kpi_h).max(0.0);
    if bars_h <= 0.0 {
        layout.slices = slices;
        return layout;
    }

    let label_w = if iw >= 260.0 {
        let max_lw = (iw * 0.34).max(80.0);
        (iw * 0.28).clamp(80.0_f32.min(max_lw), max_lw.min(180.0))
    } else if iw >= 140.0 {
        (iw * 0.30).max(36.0)
    } else {
        0.0
    };
    let value_w = if iw >= 320.0 {
        let max_vw = (iw * 0.28).max(84.0);
        (iw * 0.22).clamp(84.0_f32.min(max_vw), max_vw.min(148.0))
    } else if iw >= 180.0 {
        (iw * 0.24).max(48.0)
    } else {
        0.0
    };
    let left_gap = if label_w > 0.0 { 10.0_f32 } else { 0.0 };
    let right_gap = if value_w > 0.0 { 10.0_f32 } else { 0.0 };
    let bar_x0 = ix + label_w + left_gap;
    let bar_area_w = (iw - label_w - left_gap - value_w - right_gap).max(0.0);

    layout.plot_bounds = Bounds::new(
        point(px(bar_x0), px(bars_y)),
        size(px(bar_area_w), px(bars_h)),
    );

    let mut max_pos = 0.0_f64;
    let mut max_neg = 0.0_f64;
    for entry in &filtered {
        if entry.value > 0.0 {
            max_pos = max_pos.max(entry.value);
        } else {
            max_neg = max_neg.max(entry.value.abs());
        }
    }
    let scale = max_pos.max(max_neg);
    let (pos_norm, neg_norm) = if scale > 0.0 && scale.is_finite() {
        (max_pos / scale, max_neg / scale)
    } else {
        (0.0, 0.0)
    };
    let span_norm = pos_norm + neg_norm;
    let zero_x = if span_norm > 0.0 {
        let frac = (neg_norm / span_norm).clamp(0.0, 1.0) as f32;
        bar_x0 + bar_area_w * frac
    } else {
        bar_x0
    };
    layout.zero_x = zero_x;

    let raw_pitch = bars_h / n as f32;
    let row_pitch = raw_pitch.min(38.0);
    let bar_gap = (row_pitch * 0.24)
        .clamp(1.0, 8.0)
        .min((row_pitch - 1.0).max(0.0));
    let bar_h = (row_pitch - bar_gap).max(1.0);
    let total_rows_h = row_pitch * n as f32;
    let start_y = bars_y + ((bars_h - total_rows_h) * 0.5).max(0.0);

    let mut legend_rows = Vec::with_capacity(n);
    for (idx, (entry, slice)) in filtered.iter().zip(slices.iter_mut()).enumerate() {
        let row_y = start_y + idx as f32 * row_pitch;
        let bar_y = row_y + (row_pitch - bar_h) * 0.5;
        if bar_area_w > 0.0 && span_norm > 0.0 && scale > 0.0 {
            let norm_mag = (entry.value.abs() / scale) / span_norm;
            let raw_bw = bar_area_w * (norm_mag as f32);
            if entry.value > 0.0 {
                let avail = (bar_x0 + bar_area_w - zero_x).max(0.0);
                let bw = raw_bw.max(MIN_BAR_PX.min(avail)).min(avail);
                slice.bar_rect = Some((zero_x, bar_y, bw, bar_h));
            } else {
                let avail = (zero_x - bar_x0).max(0.0);
                let bw = raw_bw.max(MIN_BAR_PX.min(avail)).min(avail);
                slice.bar_rect = Some((zero_x - bw, bar_y, bw, bar_h));
            }
        }
        legend_rows.push((
            idx,
            Bounds::new(point(px(ix), px(row_y)), size(px(iw), px(row_pitch))),
        ));
    }

    layout.slices = slices;
    layout.legend_rows = legend_rows;
    layout
}

struct TotalsAndShares {
    gross: f64,
    net: f64,
    long: f64,
    short: f64,
    shares: Vec<f64>,
}

fn compute_totals_and_shares(items: &[FilteredItem]) -> TotalsAndShares {
    let mut max_abs = 0.0_f64;
    for item in items {
        max_abs = max_abs.max(item.value.abs());
    }
    if max_abs <= 0.0 || !max_abs.is_finite() {
        return TotalsAndShares {
            gross: 0.0,
            net: 0.0,
            long: 0.0,
            short: 0.0,
            shares: vec![0.0; items.len()],
        };
    }

    let mut long_raw = 0.0_f64;
    let mut short_raw = 0.0_f64;
    let mut pos_scaled = 0.0_f64;
    let mut neg_scaled = 0.0_f64;
    for item in items {
        let scaled = item.value / max_abs;
        if item.value > 0.0 {
            long_raw += item.value;
            pos_scaled += scaled;
        } else {
            short_raw += item.value;
            neg_scaled += scaled; // negative
        }
    }

    let gross_scaled = pos_scaled - neg_scaled;
    let net_scaled = pos_scaled + neg_scaled;

    let long = if long_raw.is_finite() {
        long_raw
    } else if pos_scaled > 0.0 {
        (pos_scaled * max_abs).min(f64::MAX)
    } else {
        0.0
    };
    let short = if short_raw.is_finite() {
        short_raw
    } else if neg_scaled < 0.0 {
        (neg_scaled * max_abs).max(-f64::MAX)
    } else {
        0.0
    };

    let gross_raw = long_raw - short_raw;
    let gross = if gross_raw.is_finite() {
        gross_raw
    } else {
        let candidate = gross_scaled * max_abs;
        if candidate.is_finite() {
            candidate
        } else {
            f64::MAX
        }
    };
    let net_raw = long_raw + short_raw;
    let net = if net_raw.is_finite() {
        net_raw
    } else {
        let candidate = net_scaled * max_abs;
        if candidate.is_finite() {
            candidate
        } else if net_scaled > 0.0 {
            f64::MAX
        } else {
            -f64::MAX
        }
    };

    let shares = items
        .iter()
        .map(|item| {
            if gross_scaled > 0.0 {
                let s = (item.value / max_abs) / gross_scaled;
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            } else {
                0.0
            }
        })
        .collect();

    TotalsAndShares {
        gross,
        net,
        long,
        short,
        shares,
    }
}

pub(crate) fn angle_in_arc(angle: f64, start: f64, end: f64) -> bool {
    if !angle.is_finite() || !start.is_finite() || !end.is_finite() || end <= start {
        return false;
    }
    let sweep = end - start;
    if sweep >= TAU - f64::from(FULL_CIRCLE_EPS) {
        return true;
    }
    let delta = (angle - start).rem_euclid(TAU);
    delta >= 0.0 && delta <= sweep
}

pub(crate) fn is_full_circle(start: f32, end: f32) -> bool {
    (end - start) >= (TAU as f32 - FULL_CIRCLE_EPS)
}

pub(crate) fn resolve_palette_color(palette: &[Color], index: usize, trend: TrendPalette) -> Color {
    if palette.is_empty() {
        trend.up
    } else {
        palette[index % palette.len()]
    }
}

fn valid_bounds(bounds: Bounds<Pixels>) -> Option<(f32, f32, f32, f32)> {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if !ox.is_finite()
        || !oy.is_finite()
        || !w.is_finite()
        || !h.is_finite()
        || w <= 0.0
        || h <= 0.0
    {
        return None;
    }
    Some((ox, oy, w, h))
}

fn safe_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn safe_positive(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}
