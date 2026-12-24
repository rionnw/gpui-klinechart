//! Layout geometry, reference-pill collision avoidance, curve rendering, and
//! stateless canvas painting for [`super::ReturnDistributionChart`].

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, PathBuilder, Pixels, TextAlign, Window,
    fill, point, px, size,
};
use gpui_klinechart::{ChartRenderCache, Color, LinePattern, LineStyle};

use super::stats::{compute_distribution, interp_curve_density};
use super::{
    DistributionData, DistributionHoverInfo, DistributionOverlayMode, HistogramBin,
    ReturnDistributionStyle,
};
use crate::render_util::{
    color_to_hsla, format_compact_number, format_signed_pct, make_line, nice_axis_ticks,
    paint_horizontal_line, paint_pill_badge, paint_text, paint_tooltip_card, paint_vertical_line,
    resolve_dash_array, shape_text,
};

const OUTER_PAD_LEFT: f64 = 12.0;
const OUTER_PAD_TOP: f64 = 8.0;
const OUTER_PAD_RIGHT: f64 = 6.0;
const OUTER_PAD_BOTTOM: f64 = 4.0;
const X_AXIS_HEIGHT: f64 = 24.0;
const Y_AXIS_MIN_WIDTH: f64 = 44.0;
const Y_AXIS_MAX_WIDTH: f64 = 74.0;
const MAX_PILL_ROWS: usize = 3;
const PILL_GAP_X: f32 = 4.0;
const PILL_GAP_Y: f32 = 3.0;
const PILL_PAD_X: f32 = 5.0;
const PILL_PAD_Y: f32 = 2.0;

/// Pre-resolved plot geometry cached on the interactive chart for hit-testing.
#[derive(Debug, Clone, Copy)]
pub(super) struct DistributionLayout {
    pub(super) header_rect: Option<Bounds<Pixels>>,
    pub(super) legend_rect: Option<Bounds<Pixels>>,
    pub(super) plot: Bounds<Pixels>,
    pub(super) bar_area_top: f64,
    pub(super) x_axis: Option<Bounds<Pixels>>,
    pub(super) y_axis_width: f64,
    pub(super) x_min: f64,
    pub(super) x_max: f64,
}

impl DistributionLayout {
    fn compute(
        bounds: Bounds<Pixels>,
        style: &ReturnDistributionStyle,
        data: &DistributionData,
        y_axis_width: f64,
        ref_pill_rows: usize,
    ) -> Option<Self> {
        let x0 = f32::from(bounds.origin.x) as f64;
        let y0 = f32::from(bounds.origin.y) as f64;
        let total_w = f32::from(bounds.size.width) as f64;
        let total_h = f32::from(bounds.size.height) as f64;
        if !x0.is_finite()
            || !y0.is_finite()
            || !total_w.is_finite()
            || !total_h.is_finite()
            || total_w <= 24.0
            || total_h <= 24.0
        {
            return None;
        }

        let axis_w = if total_w < 160.0 {
            0.0
        } else {
            let max_axis_w = Y_AXIS_MAX_WIDTH.min(total_w * 0.30);
            let min_axis_w = Y_AXIS_MIN_WIDTH.min(max_axis_w);
            y_axis_width.clamp(min_axis_w, max_axis_w)
        };
        let pad_left = if total_w < 80.0 { 4.0 } else { OUTER_PAD_LEFT };
        let pad_right = if total_w < 80.0 { 4.0 } else { OUTER_PAD_RIGHT };
        let plot_x = x0 + pad_left;
        let plot_w = (total_w - pad_left - pad_right - axis_w).max(0.0);
        if plot_w <= 4.0 {
            return None;
        }

        let mut cursor_y = y0 + OUTER_PAD_TOP;
        let show_header = style.show_stats_header && total_h >= 120.0;
        let header_h = if show_header {
            (f64::from(style.font_size) * 2.1).clamp(24.0, 36.0)
        } else {
            0.0
        };
        let header_rect = show_header.then(|| {
            let r = Bounds::new(
                point(px(plot_x as f32), px(cursor_y as f32)),
                size(px((plot_w + axis_w) as f32), px(header_h as f32)),
            );
            cursor_y += header_h + 2.0;
            r
        });

        let show_legend = style.show_legend && total_h >= 100.0;
        let legend_h = if show_legend {
            (f64::from(style.small_font_size) * 1.9).clamp(18.0, 26.0)
        } else {
            0.0
        };
        let legend_rect = show_legend.then(|| {
            let r = Bounds::new(
                point(px(plot_x as f32), px(cursor_y as f32)),
                size(px((plot_w + axis_w) as f32), px(legend_h as f32)),
            );
            cursor_y += legend_h + 4.0;
            r
        });

        let show_x_axis = total_h >= 72.0;
        let x_axis_h = if show_x_axis { X_AXIS_HEIGHT } else { 0.0 };
        let plot_h = (y0 + total_h - OUTER_PAD_BOTTOM - x_axis_h - cursor_y).max(0.0);
        if plot_h <= 4.0 {
            return None;
        }

        let pill_fs = (style.small_font_size - 0.5).max(8.5);
        let pill_h = (pill_fs * 1.3).ceil() + PILL_PAD_Y * 2.0;
        let reserved_pill_h = if ref_pill_rows > 0 && plot_h >= 96.0 {
            (f64::from(pill_h) * ref_pill_rows as f64
                + f64::from(PILL_GAP_Y) * ref_pill_rows.saturating_sub(1) as f64
                + 8.0)
                .min(plot_h * 0.36)
        } else {
            6.0_f64.min(plot_h * 0.12)
        };
        let bar_area_top = cursor_y + reserved_pill_h;

        let plot = Bounds::new(
            point(px(plot_x as f32), px(cursor_y as f32)),
            size(px(plot_w as f32), px(plot_h as f32)),
        );
        let x_axis = show_x_axis.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((cursor_y + plot_h) as f32)),
                size(px(plot_w as f32), px(X_AXIS_HEIGHT as f32)),
            )
        });

        Some(Self {
            header_rect,
            legend_rect,
            plot,
            bar_area_top,
            x_axis,
            y_axis_width: axis_w,
            x_min: data.x_min,
            x_max: data.x_max,
        })
    }

    #[inline]
    pub(super) fn plot_x0(&self) -> f64 {
        f32::from(self.plot.origin.x) as f64
    }

    #[inline]
    pub(super) fn plot_y0(&self) -> f64 {
        f32::from(self.plot.origin.y) as f64
    }

    #[inline]
    pub(super) fn plot_w(&self) -> f64 {
        f32::from(self.plot.size.width) as f64
    }

    #[inline]
    pub(super) fn plot_h(&self) -> f64 {
        f32::from(self.plot.size.height) as f64
    }

    #[inline]
    pub(super) fn map_x(&self, v: f64) -> f64 {
        let span = self.x_max - self.x_min;
        if !span.is_finite() || span <= 0.0 {
            self.plot_x0() + self.plot_w() * 0.5
        } else {
            self.plot_x0() + ((v - self.x_min) / span) * self.plot_w()
        }
    }

    #[inline]
    pub(super) fn unmap_x(&self, abs_x: f32) -> f64 {
        let w = self.plot_w();
        let span = self.x_max - self.x_min;
        if w <= 0.0 || !span.is_finite() || span <= 0.0 {
            self.x_min
        } else {
            let ratio = ((f64::from(abs_x) - self.plot_x0()) / w).clamp(0.0, 1.0);
            self.x_min + ratio * span
        }
    }

    #[inline]
    pub(super) fn contains_plot(&self, abs_x: f32, abs_y: f32) -> bool {
        let x0 = f32::from(self.plot.origin.x);
        let y0 = f32::from(self.plot.origin.y);
        let x1 = x0 + f32::from(self.plot.size.width);
        let y1 = y0 + f32::from(self.plot.size.height);
        abs_x >= x0 && abs_x <= x1 && abs_y >= y0 && abs_y <= y1
    }

    pub(super) fn hit_bin(&self, abs_x: f32, bins: &[HistogramBin]) -> Option<usize> {
        if bins.is_empty() || !abs_x.is_finite() {
            return None;
        }
        let x_val = self.unmap_x(abs_x);
        let first_start = bins[0].start;
        let last_end = bins[bins.len() - 1].end;
        if x_val < first_start || x_val > last_end {
            return None;
        }
        for (idx, bin) in bins.iter().enumerate() {
            let is_last = idx + 1 == bins.len();
            if x_val >= bin.start && (x_val < bin.end || (is_last && x_val <= bin.end)) {
                return Some(idx);
            }
        }
        Some(bins.len() - 1)
    }
}

/// Builds a [`DistributionHoverInfo`] for bin `idx` using `data` and `style`.
pub(super) fn build_hover_info(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    bin_index: usize,
) -> Option<DistributionHoverInfo> {
    let bin = data.bins.get(bin_index)?;
    let mid = bin.start * 0.5 + bin.end * 0.5;
    let show_normal = matches!(
        style.overlay_mode,
        DistributionOverlayMode::Normal | DistributionOverlayMode::Both
    );
    let show_kde = matches!(
        style.overlay_mode,
        DistributionOverlayMode::Kde | DistributionOverlayMode::Both
    );
    let normal_density = if show_normal {
        interp_curve_density(&data.normal_curve, mid)
    } else {
        None
    };
    let kde_density = if show_kde {
        interp_curve_density(&data.kde_curve, mid)
    } else {
        None
    };
    Some(DistributionHoverInfo {
        bin_index,
        range_start: bin.start,
        range_end: bin.end,
        count: bin.count,
        frequency: bin.frequency,
        normal_density,
        kde_density,
    })
}

fn format_return_value(value: f64, style: &ReturnDistributionStyle, decimals: usize) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.value_formatter {
        return fmt(value);
    }
    format_signed_pct(value, style.input_is_percent, decimals)
}

fn format_density(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if value.abs() >= 100.0 || value.abs() < 0.01 && value != 0.0 {
        format_compact_number(value)
    } else {
        format!("{value:.1}")
    }
}

fn format_conf_pct(conf: f64) -> String {
    let pct = conf * 100.0;
    if (pct - pct.round()).abs() < 1e-6 {
        format!("{:.0}%", pct.round())
    } else {
        format!("{pct:.1}%")
    }
}

#[derive(Clone)]
struct ReferenceLineSpec {
    value: f64,
    label: String,
    line: LineStyle,
}

fn collect_reference_lines(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
) -> Vec<ReferenceLineSpec> {
    if data.stats.count == 0 {
        return Vec::new();
    }
    let mut refs = Vec::new();
    if style.show_mean {
        refs.push(ReferenceLineSpec {
            value: data.stats.mean,
            label: format!("Mean {}", format_return_value(data.stats.mean, style, 2)),
            line: style.mean_line,
        });
    }
    if style.show_median {
        refs.push(ReferenceLineSpec {
            value: data.stats.median,
            label: format!("Med {}", format_return_value(data.stats.median, style, 2)),
            line: style.median_line,
        });
    }
    if style.show_var_lines {
        for m in &data.stats.var_levels {
            let pct = format_conf_pct(m.confidence);
            refs.push(ReferenceLineSpec {
                value: m.var,
                label: format!("VaR {pct}"),
                line: style.var_line,
            });
        }
    }
    if style.show_cvar_lines {
        for m in &data.stats.var_levels {
            let pct = format_conf_pct(m.confidence);
            refs.push(ReferenceLineSpec {
                value: m.cvar,
                label: format!("CVaR {pct}"),
                line: style.cvar_line,
            });
        }
    }
    refs.retain(|r| r.value.is_finite() && r.value >= data.x_min && r.value <= data.x_max);
    refs
}

pub(super) struct PlacedPill {
    x_left: f32,
    y_top: f32,
    width: f32,
    #[allow(dead_code)]
    height: f32,
    label: String,
    color: Color,
}

/// Assigns collision-free horizontal positions and staggered vertical rows for
/// reference-line top pills so closely spaced `VaR`/`CVaR` labels never overlap.
fn place_reference_pills(
    refs: &[ReferenceLineSpec],
    layout: &DistributionLayout,
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> Vec<PlacedPill> {
    if refs.is_empty() {
        return Vec::new();
    }
    let bx0 = f32::from(layout.plot.origin.x);
    let bx1 = bx0 + f32::from(layout.plot.size.width);
    let by0 = f32::from(layout.plot.origin.y) + 2.0;
    let pill_fs = (style.small_font_size - 0.5).max(8.5);
    let line_h = (pill_fs * 1.3).ceil();
    let pill_h = line_h + PILL_PAD_Y * 2.0;

    let mut measured: Vec<(f32, f32, &ReferenceLineSpec)> = refs
        .iter()
        .map(|spec| {
            let shaped = shape_text(
                window,
                &spec.label,
                pill_fs,
                color_to_hsla(spec.line.color),
                FontWeight::MEDIUM,
                &style.font_family,
                text_cache,
            );
            let w = f32::from(shaped.width) + PILL_PAD_X * 2.0;
            let cx_px = layout.map_x(spec.value) as f32;
            (cx_px, w, spec)
        })
        .collect();

    measured.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut row_right = [f32::NEG_INFINITY; MAX_PILL_ROWS];
    let mut placed = Vec::with_capacity(measured.len());

    for (cx_px, w, spec) in measured {
        let min_x = bx0 + 2.0;
        let max_x = (bx1 - w - 2.0).max(min_x);
        let desired_x = (cx_px - w * 0.5).clamp(min_x, max_x);

        let mut chosen_row = None;
        for (row, &last_r) in row_right.iter().enumerate() {
            if last_r + PILL_GAP_X <= desired_x {
                chosen_row = Some((row, desired_x));
                break;
            }
        }
        let (row, tx) = if let Some(found) = chosen_row {
            found
        } else {
            // Fall back to the least-occupied row and shift right cleanly.
            let mut best_row = 0usize;
            let mut min_r = row_right[0];
            for (row, &r) in row_right.iter().enumerate().skip(1) {
                if r < min_r {
                    min_r = r;
                    best_row = row;
                }
            }
            let shifted_x = (min_r + PILL_GAP_X).clamp(min_x, max_x);
            (best_row, shifted_x)
        };

        row_right[row] = tx + w;
        let ty = by0 + row as f32 * (pill_h + PILL_GAP_Y);
        placed.push(PlacedPill {
            x_left: tx,
            y_top: ty,
            width: w,
            height: pill_h,
            label: spec.label.clone(),
            color: spec.line.color,
        });
    }
    placed
}

fn estimate_y_axis_width(
    max_density: f64,
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> f64 {
    let mut widest = Y_AXIS_MIN_WIDTH;
    if !max_density.is_finite() || max_density <= 0.0 {
        return widest;
    }
    let axis_hsla = color_to_hsla(style.axis_text);
    for tick in nice_axis_ticks(0.0, max_density * 1.08, 5) {
        let lbl = format_density(tick);
        let shaped = shape_text(
            window,
            &lbl,
            style.small_font_size,
            axis_hsla,
            FontWeight::NORMAL,
            &style.font_family,
            text_cache,
        );
        widest = widest.max(f32::from(shaped.width) as f64 + 12.0);
    }
    widest.clamp(Y_AXIS_MIN_WIDTH, Y_AXIS_MAX_WIDTH)
}

fn paint_density_curve(
    window: &mut Window,
    curve: &[(f64, f64)],
    line: &LineStyle,
    map_x: impl Fn(f64) -> f64,
    map_y: impl Fn(f64) -> f64,
) {
    if curve.len() < 2 {
        return;
    }
    let color = color_to_hsla(line.color);
    let width = line.width.max(0.5);
    let mut builder = PathBuilder::stroke(px(width));
    if matches!(line.pattern, LinePattern::Dashed { .. }) {
        let mut span = 0.0_f64;
        for pair in curve.windows(2) {
            let dx = map_x(pair[1].0) - map_x(pair[0].0);
            let dy = map_y(pair[1].1) - map_y(pair[0].1);
            if dx.is_finite() && dy.is_finite() {
                span += dx.hypot(dy);
            }
        }
        if let Some((dash, gap)) = resolve_dash_array(line.pattern, span) {
            builder = builder.dash_array(&[px(dash), px(gap)]);
        }
    }

    let mut started = false;
    let mut has_stroke = false;
    for &(xv, yv) in curve {
        if !xv.is_finite() || !yv.is_finite() {
            started = false;
            continue;
        }
        let x = map_x(xv);
        let y = map_y(yv);
        if !x.is_finite() || !y.is_finite() {
            started = false;
            continue;
        }
        if !started {
            builder.move_to(point(px(x as f32), px(y as f32)));
            started = true;
        } else {
            builder.line_to(point(px(x as f32), px(y as f32)));
            has_stroke = true;
        }
    }
    if has_stroke && let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_stats_header(
    window: &mut Window,
    cx: &mut App,
    rect: Bounds<Pixels>,
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    let s = &data.stats;
    let mut items: Vec<(String, String, Color)> = vec![
        ("N".to_owned(), format!("{}", s.count), style.text),
        (
            "Mean".to_owned(),
            format_return_value(s.mean, style, 2),
            if s.mean >= 0.0 {
                style.positive_bar_color.with_alpha(255)
            } else {
                style.tail_loss_bar_color.with_alpha(255)
            },
        ),
        (
            "Std".to_owned(),
            format_return_value(s.std_dev, style, 2).replace('+', ""),
            style.text,
        ),
        ("Skew".to_owned(), format!("{:+.2}", s.skewness), style.text),
        (
            "Kurt".to_owned(),
            format!("{:+.2}", s.excess_kurtosis),
            style.text,
        ),
        (
            "Win".to_owned(),
            format!("{:.1}%", s.win_rate * 100.0),
            style.text,
        ),
    ];
    if let Some(primary) = s.var_levels.first() {
        let pct = format_conf_pct(primary.confidence);
        items.push((
            format!("VaR {pct}"),
            format_return_value(primary.var, style, 2),
            style.var_line.color,
        ));
        items.push((
            format!("CVaR {pct}"),
            format_return_value(primary.cvar, style, 2),
            style.cvar_line.color,
        ));
    }

    let x0 = f32::from(rect.origin.x);
    let max_x = x0 + f32::from(rect.size.width);
    let y0 = f32::from(rect.origin.y);
    let h = f32::from(rect.size.height);
    let fs_label = (style.small_font_size - 0.5).max(8.5);
    let fs_val = style.font_size.max(9.5);
    let ty_label = y0 + (h - fs_label * 1.25) * 0.5;
    let ty_val = y0 + (h - fs_val * 1.25) * 0.5;

    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        let mut cursor_x = x0;
        for (idx, (lbl, val, val_color)) in items.iter().enumerate() {
            let l_shaped = shape_text(
                window,
                lbl,
                fs_label,
                color_to_hsla(style.muted_text),
                FontWeight::NORMAL,
                &style.font_family,
                text_cache,
            );
            let v_shaped = shape_text(
                window,
                val,
                fs_val,
                color_to_hsla(*val_color),
                FontWeight::SEMIBOLD,
                &style.font_family,
                text_cache,
            );
            let item_w = f32::from(l_shaped.width) + 5.0 + f32::from(v_shaped.width);
            if cursor_x + item_w > max_x && idx > 0 {
                break;
            }
            let _ = l_shaped.paint(
                point(px(cursor_x), px(ty_label)),
                px(fs_label * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            cursor_x += f32::from(l_shaped.width) + 5.0;
            let _ = v_shaped.paint(
                point(px(cursor_x), px(ty_val)),
                px(fs_val * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            cursor_x += f32::from(v_shaped.width) + 14.0;
        }
        let divider = make_line(style.grid, 1.0, LinePattern::Solid);
        paint_horizontal_line(
            window,
            f64::from(x0),
            f64::from(max_x),
            f64::from(y0 + h - 0.5),
            &divider,
        );
    });
}

fn paint_legend_strip(
    window: &mut Window,
    cx: &mut App,
    rect: Bounds<Pixels>,
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    enum Swatch {
        Box(Color),
        Line(LineStyle),
    }

    let mut entries: Vec<(&str, Swatch)> = vec![
        ("Gain", Swatch::Box(style.positive_bar_color)),
        ("Loss", Swatch::Box(style.negative_bar_color)),
        ("Tail Loss", Swatch::Box(style.tail_loss_bar_color)),
    ];
    if matches!(
        style.overlay_mode,
        DistributionOverlayMode::Normal | DistributionOverlayMode::Both
    ) {
        entries.push(("Normal", Swatch::Line(style.normal_line)));
    }
    if matches!(
        style.overlay_mode,
        DistributionOverlayMode::Kde | DistributionOverlayMode::Both
    ) {
        entries.push(("KDE", Swatch::Line(style.kde_line)));
    }
    if style.show_mean {
        entries.push(("Mean", Swatch::Line(style.mean_line)));
    }
    if style.show_median {
        entries.push(("Median", Swatch::Line(style.median_line)));
    }
    if style.show_var_lines {
        entries.push(("VaR", Swatch::Line(style.var_line)));
    }
    if style.show_cvar_lines {
        entries.push(("CVaR", Swatch::Line(style.cvar_line)));
    }

    let x0 = f32::from(rect.origin.x);
    let max_x = x0 + f32::from(rect.size.width);
    let y0 = f32::from(rect.origin.y);
    let h = f32::from(rect.size.height);
    let fs = (style.small_font_size - 0.2).max(8.5);
    let mid_y = f64::from(y0 + h * 0.5);
    let ty = y0 + (h - fs * 1.25) * 0.5;

    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        let mut cursor_x = x0;
        for (idx, (label, swatch)) in entries.into_iter().enumerate() {
            let shaped = shape_text(
                window,
                label,
                fs,
                color_to_hsla(style.muted_text),
                FontWeight::NORMAL,
                &style.font_family,
                text_cache,
            );
            let sw_w = match swatch {
                Swatch::Box(_) => 10.0_f32,
                Swatch::Line(_) => 14.0_f32,
            };
            let item_w = sw_w + 5.0 + f32::from(shaped.width);
            if cursor_x + item_w > max_x && idx > 0 {
                break;
            }
            match swatch {
                Swatch::Box(col) => {
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px(cursor_x), px(y0 + (h - 9.0) * 0.5)),
                                size(px(9.0), px(9.0)),
                            ),
                            color_to_hsla(col),
                        )
                        .corner_radii(Corners::all(px(2.0))),
                    );
                }
                Swatch::Line(mut line) => {
                    line.width = 2.0;
                    paint_horizontal_line(
                        window,
                        f64::from(cursor_x),
                        f64::from(cursor_x + sw_w),
                        mid_y,
                        &line,
                    );
                }
            }
            let _ = shaped.paint(
                point(px(cursor_x + sw_w + 5.0), px(ty)),
                px(fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            cursor_x += item_w + 12.0;
        }
    });
}

/// Stateless read-only painter computing [`DistributionData`] from `returns`
/// and painting the histogram, density curves, reference lines, and header.
///
/// Silently returns without painting any quads when `style` fails validation
/// or when `bounds` is empty or non-finite.
pub fn paint_return_distribution(
    returns: &[f64],
    style: &ReturnDistributionStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_return_distribution_with_cache(returns, style, None, bounds, window, cx);
}

/// Stateless read-only painter accepting an optional shared
/// [`ChartRenderCache`] for shaped typography reuse.
///
/// Silently returns without painting any quads when `style` fails validation
/// or when `bounds` is empty or non-finite.
pub fn paint_return_distribution_with_cache(
    returns: &[f64],
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    let Ok(data) = compute_distribution(returns, style.bin_count, &style.confidence_levels) else {
        return;
    };
    let _ = paint_distribution_internal(&data, style, None, None, text_cache, bounds, window, cx);
}

/// Stateless read-only painter for precomputed [`DistributionData`].
///
/// Silently returns without painting any quads when `style` fails validation
/// or when `bounds` is empty or non-finite.
pub fn paint_distribution_data(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    let _ = paint_distribution_internal(data, style, None, None, None, bounds, window, cx);
}

pub(super) struct PreparedDistribution {
    pub(super) layout: DistributionLayout,
    pub(super) placed_pills: Vec<PlacedPill>,
}

pub(super) fn prepare_distribution_layout(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> Option<PreparedDistribution> {
    // Always validate style first so invalid styles paint zero quads.
    if style.validate().is_err() {
        return None;
    }

    let bx0 = f32::from(bounds.origin.x) as f64;
    let by0 = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    if !bx0.is_finite()
        || !by0.is_finite()
        || !bw.is_finite()
        || !bh.is_finite()
        || bw <= 0.0
        || bh <= 0.0
    {
        return None;
    }

    let refs = collect_reference_lines(data, style);
    let y_axis_w = estimate_y_axis_width(data.max_density, style, text_cache, window);
    // Initial layout pass to determine plot width for pill collision packing.
    let probe_layout = DistributionLayout::compute(bounds, style, data, y_axis_w, 1)?;
    let placed_pills = place_reference_pills(&refs, &probe_layout, style, text_cache, window);
    let pill_rows = if placed_pills.is_empty() {
        0
    } else {
        let pill_fs = (style.small_font_size - 0.5).max(8.5);
        let pill_h = (pill_fs * 1.3).ceil() + PILL_PAD_Y * 2.0;
        let base_y = f32::from(probe_layout.plot.origin.y) + 2.0;
        let max_row = placed_pills
            .iter()
            .map(|p| {
                ((p.y_top - base_y) / (pill_h + PILL_GAP_Y))
                    .round()
                    .max(0.0) as usize
            })
            .max()
            .unwrap_or(0);
        (max_row + 1).min(MAX_PILL_ROWS)
    };
    let layout = DistributionLayout::compute(bounds, style, data, y_axis_w, pill_rows)?;
    Some(PreparedDistribution {
        layout,
        placed_pills,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_distribution_internal(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    hovered_bin: Option<usize>,
    hover_cursor: Option<(f32, f32)>,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<DistributionLayout> {
    let prepared = prepare_distribution_layout(data, style, text_cache, bounds, window)?;
    let layout = prepared.layout;
    paint_distribution_with_layout(
        data,
        style,
        hovered_bin,
        hover_cursor,
        &prepared,
        text_cache,
        bounds,
        window,
        cx,
    );
    Some(layout)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_distribution_with_layout(
    data: &DistributionData,
    style: &ReturnDistributionStyle,
    hovered_bin: Option<usize>,
    hover_cursor: Option<(f32, f32)>,
    prepared: &PreparedDistribution,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = &prepared.layout;
    let placed_pills = &prepared.placed_pills;
    let refs = collect_reference_lines(data, style);

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, color_to_hsla(style.background)));

        if let Some(header_rect) = layout.header_rect {
            paint_stats_header(window, cx, header_rect, data, style, text_cache);
        }
        if let Some(legend_rect) = layout.legend_rect {
            paint_legend_strip(window, cx, legend_rect, style, text_cache);
        }

        let plot = layout.plot;
        let px0 = layout.plot_x0();
        let py0 = layout.plot_y0();
        let pw = layout.plot_w();
        let ph = layout.plot_h();
        let plot_bottom = py0 + ph;

        if data.stats.count == 0 || data.bins.is_empty() {
            let msg = "No return observations";
            let shaped = shape_text(
                window,
                msg,
                style.font_size,
                color_to_hsla(style.muted_text),
                FontWeight::MEDIUM,
                &style.font_family,
                text_cache,
            );
            let tx = px0 as f32 + (pw as f32 - f32::from(shaped.width)) * 0.5;
            let ty = py0 as f32 + (ph as f32 - style.font_size * 1.25) * 0.5;
            let _ = shaped.paint(
                point(px(tx), px(ty)),
                px(style.font_size * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            return;
        }

        let y_max = (data.max_density * 1.08).max(1e-9);
        let usable_h = (plot_bottom - layout.bar_area_top).max(1.0);
        let map_y = |d: f64| {
            let clamped = if d.is_finite() { d.max(0.0) } else { 0.0 };
            plot_bottom - (clamped / y_max) * usable_h
        };

        let grid_line = make_line(style.grid, 1.0, LinePattern::Solid);
        let x_ticks = {
            let max_ticks = (pw / 76.0).floor().clamp(2.0, 9.0) as usize;
            nice_axis_ticks(data.x_min, data.x_max, max_ticks)
        };
        let y_ticks = nice_axis_ticks(0.0, y_max, 5);

        window.with_content_mask(Some(ContentMask { bounds: plot }), |window| {
            // Grid lines.
            if style.show_grid {
                for &yt in &y_ticks {
                    paint_horizontal_line(window, px0, px0 + pw, map_y(yt), &grid_line);
                }
                for &xt in &x_ticks {
                    paint_vertical_line(window, layout.map_x(xt), py0, plot_bottom, &grid_line);
                }
            }

            // Dashed zero return line.
            if style.show_zero_line && 0.0 >= data.x_min && 0.0 <= data.x_max {
                paint_vertical_line(
                    window,
                    layout.map_x(0.0),
                    py0,
                    plot_bottom,
                    &style.zero_line,
                );
            }

            // Histogram bars.
            for (idx, bin) in data.bins.iter().enumerate() {
                if bin.count == 0 {
                    continue;
                }
                let x_left = layout.map_x(bin.start);
                let x_right = layout.map_x(bin.end);
                let raw_w = (x_right - x_left).abs();
                let gap = if raw_w > 6.0 {
                    1.5
                } else if raw_w > 2.5 {
                    0.5
                } else {
                    0.0
                };
                let bar_w = (raw_w - gap).max(1.0);
                let bar_x = x_left.min(x_right) + gap * 0.5;
                let bar_top = map_y(bin.density).clamp(py0, plot_bottom);
                let bar_h = (plot_bottom - bar_top).max(1.0);

                let mid = bin.start * 0.5 + bin.end * 0.5;
                let mut color = if bin.is_tail_loss {
                    style.tail_loss_bar_color
                } else if mid > 0.0 {
                    style.positive_bar_color
                } else {
                    style.negative_bar_color
                };
                let is_hovered = hovered_bin == Some(idx);
                if is_hovered {
                    color = color.with_alpha(255);
                }

                let bar_bounds = Bounds::new(
                    point(px(bar_x as f32), px(bar_top as f32)),
                    size(px(bar_w as f32), px(bar_h as f32)),
                );
                let mut quad = fill(bar_bounds, color_to_hsla(color));
                if bar_w >= 4.0 {
                    quad = quad.corner_radii(Corners {
                        top_left: px(2.0),
                        top_right: px(2.0),
                        bottom_left: px(0.0),
                        bottom_right: px(0.0),
                    });
                }
                if is_hovered {
                    quad = quad
                        .border_color(color_to_hsla(style.text))
                        .border_widths(Edges::all(px(1.5)));
                }
                window.paint_quad(quad);
            }

            // Smooth density overlay curves.
            if matches!(
                style.overlay_mode,
                DistributionOverlayMode::Normal | DistributionOverlayMode::Both
            ) {
                paint_density_curve(
                    window,
                    &data.normal_curve,
                    &style.normal_line,
                    |x| layout.map_x(x),
                    map_y,
                );
            }
            if matches!(
                style.overlay_mode,
                DistributionOverlayMode::Kde | DistributionOverlayMode::Both
            ) {
                paint_density_curve(
                    window,
                    &data.kde_curve,
                    &style.kde_line,
                    |x| layout.map_x(x),
                    map_y,
                );
            }

            // Vertical reference lines (Mean, Median, VaR, CVaR).
            for spec in &refs {
                paint_vertical_line(
                    window,
                    layout.map_x(spec.value),
                    py0,
                    plot_bottom,
                    &spec.line,
                );
            }

            // Collision-free top pills for vertical reference lines.
            if ph >= 96.0 {
                let pill_fs = (style.small_font_size - 0.5).max(8.5);
                for pill in placed_pills {
                    paint_pill_badge(
                        window,
                        cx,
                        &pill.label,
                        pill.x_left + pill.width * 0.5,
                        pill.y_top,
                        plot,
                        style.tooltip_background,
                        pill.color.with_alpha(190),
                        pill.color,
                        pill_fs,
                        &style.font_family,
                        text_cache,
                    );
                }
            }

            // Crisp plot baseline and right divider.
            paint_horizontal_line(window, px0, px0 + pw, plot_bottom - 0.5, &grid_line);
            paint_vertical_line(window, px0 + pw - 0.5, py0, plot_bottom, &grid_line);
        });

        // Right density Y-axis labels.
        if layout.y_axis_width > 0.0 {
            let axis_rect = Bounds::new(
                point(px((px0 + pw) as f32), px(py0 as f32)),
                size(px(layout.y_axis_width as f32), px(ph as f32)),
            );
            let axis_color = color_to_hsla(style.axis_text);
            let min_y = py0 as f32 + 1.0;
            let max_y = (plot_bottom as f32 - style.small_font_size * 1.25).max(min_y);
            window.with_content_mask(Some(ContentMask { bounds: axis_rect }), |window| {
                for &yt in &y_ticks {
                    let gy = map_y(yt) as f32;
                    let ly = (gy - style.small_font_size * 0.6).clamp(min_y, max_y);
                    paint_text(
                        window,
                        cx,
                        &format_density(yt),
                        ((px0 + pw + 6.0) as f32, ly),
                        TextAlign::Left,
                        None,
                        style.small_font_size,
                        axis_color,
                        FontWeight::NORMAL,
                        &style.font_family,
                        text_cache,
                    );
                }
            });
        }

        // Bottom return X-axis labels (non-overlapping).
        if let Some(x_rect) = layout.x_axis {
            let axis_color = color_to_hsla(style.axis_text);
            let min_x = f32::from(x_rect.origin.x);
            let max_x = min_x + f32::from(x_rect.size.width);
            let ty = f32::from(x_rect.origin.y) + 5.0;
            window.with_content_mask(Some(ContentMask { bounds: x_rect }), |window| {
                let mut last_right = f32::NEG_INFINITY;
                for &xt in &x_ticks {
                    let label = format_return_value(xt, style, 1);
                    let shaped = shape_text(
                        window,
                        &label,
                        style.small_font_size,
                        axis_color,
                        FontWeight::NORMAL,
                        &style.font_family,
                        text_cache,
                    );
                    let lw = f32::from(shaped.width);
                    let lx =
                        (layout.map_x(xt) as f32 - lw * 0.5).clamp(min_x, (max_x - lw).max(min_x));
                    if lx < last_right + 8.0 {
                        continue;
                    }
                    let _ = shaped.paint(
                        point(px(lx), px(ty)),
                        px(style.small_font_size * 1.25),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    last_right = lx + lw;
                }
            });
        }

        // Hover tooltip card.
        if let Some(idx) = hovered_bin
            && let Some(info) = build_hover_info(data, style, idx)
            && let Some(bin) = data.bins.get(idx)
        {
            let tag = if bin.is_tail_loss {
                "  (Tail Loss)"
            } else {
                ""
            };
            let range_str = format!(
                "[{}, {}]{tag}",
                format_return_value(info.range_start, style, 2),
                format_return_value(info.range_end, style, 2)
            );
            let mut owned_lines: Vec<(String, Color, FontWeight)> = vec![
                (
                    range_str,
                    if bin.is_tail_loss {
                        style.tail_loss_bar_color.with_alpha(255)
                    } else {
                        style.tooltip_text
                    },
                    FontWeight::SEMIBOLD,
                ),
                (
                    format!("Count: {}", info.count),
                    style.tooltip_text,
                    FontWeight::NORMAL,
                ),
                (
                    format!("Share: {:.2}%", info.frequency * 100.0),
                    style.tooltip_text,
                    FontWeight::NORMAL,
                ),
            ];
            if let Some(nd) = info.normal_density {
                owned_lines.push((
                    format!("Normal Density: {}", format_density(nd)),
                    style.normal_line.color,
                    FontWeight::MEDIUM,
                ));
            }
            if let Some(kd) = info.kde_density {
                owned_lines.push((
                    format!("KDE Density: {}", format_density(kd)),
                    style.kde_line.color,
                    FontWeight::MEDIUM,
                ));
            }
            let refs_slice: Vec<(&str, Color, FontWeight)> = owned_lines
                .iter()
                .map(|(text, color, weight)| (text.as_str(), *color, *weight))
                .collect();

            let (anchor_x, anchor_y) = if let Some((cx_l, cy_l)) = hover_cursor {
                (
                    f32::from(bounds.origin.x) + cx_l,
                    f32::from(bounds.origin.y) + cy_l,
                )
            } else {
                let mid_x = layout.map_x(bin.start * 0.5 + bin.end * 0.5) as f32;
                let top_y = map_y(bin.density).clamp(py0, plot_bottom) as f32;
                (mid_x, top_y)
            };
            paint_tooltip_card(
                window,
                cx,
                anchor_x,
                anchor_y,
                plot,
                &refs_slice,
                style.tooltip_background,
                style.tooltip_border,
                style.small_font_size,
                &style.font_family,
                text_cache,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Styled as _;

    #[test]
    fn narrow_bounds_disable_y_axis_without_panicking() {
        let style = ReturnDistributionStyle::dark();
        let data = compute_distribution(&[-0.02, -0.01, 0.0, 0.01, 0.02], None, &[0.95, 0.99])
            .expect("stats");
        for w in [40.0_f32, 80.0, 120.0, 159.0, 160.0, 220.0] {
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(w), px(180.0)));
            let layout =
                DistributionLayout::compute(bounds, &style, &data, 56.0, 2).expect("valid layout");
            if f64::from(w) < 160.0 {
                assert_eq!(layout.y_axis_width, 0.0, "width={w}");
            } else {
                assert!(layout.y_axis_width >= Y_AXIS_MIN_WIDTH, "width={w}");
            }
        }
    }

    #[test]
    fn place_reference_pills_staggers_overlapping_var_cvar_labels() {
        use gpui_kit::{AppContext as _, IntoElement, Render, TestAppContext, div};

        struct EmptyView;
        impl Render for EmptyView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                div().size_full()
            }
        }

        let mut cx = TestAppContext::single();
        let window = cx.open_window(size(px(480.0), px(280.0)), |_w, _cx| EmptyView);
        cx.update_window(window.into(), |_, window, _| {
            let style = ReturnDistributionStyle::dark();
            let data = compute_distribution(
                &[-0.05, -0.045, -0.04, -0.02, -0.01, 0.0, 0.01, 0.02, 0.03],
                None,
                &[0.95, 0.99],
            )
            .expect("stats");
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(460.0), px(260.0)));
            let layout =
                DistributionLayout::compute(bounds, &style, &data, 48.0, 2).expect("layout");
            let refs = collect_reference_lines(&data, &style);
            let pills = place_reference_pills(&refs, &layout, &style, None, window);
            assert_eq!(pills.len(), refs.len());
            // Verify no two pills overlap in 2D space.
            for i in 0..pills.len() {
                for j in (i + 1)..pills.len() {
                    let a = &pills[i];
                    let b = &pills[j];
                    let overlap_x = a.x_left < b.x_left + b.width && b.x_left < a.x_left + a.width;
                    let overlap_y = a.y_top < b.y_top + b.height && b.y_top < a.y_top + a.height;
                    assert!(
                        !(overlap_x && overlap_y),
                        "pills '{}' and '{}' overlapped",
                        a.label,
                        b.label
                    );
                }
            }
        })
        .expect("collision test");
    }
}
