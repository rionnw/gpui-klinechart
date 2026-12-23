//! Pure layout calculation and canvas painting for the returns heatmap.

use std::collections::BTreeMap;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, Pixels, TextAlign, Window, fill, point,
    px, size,
};
use gpui_klinechart::ChartRenderCache;
use gpui_klinechart::Color;
use gpui_klinechart::core::civil_time_parts;

use crate::DivergingColorScale;
use crate::render_util::{
    color_to_hsla, format_signed_pct, paint_text, paint_tooltip_card, shape_text,
};

use super::{DailyReturnCell, HeatmapCellHit, HeatmapStyle, MonthlyReturnCell, ReturnsHeatmapData};

const MS_PER_DAY: i128 = 86_400_000;
const MAX_CALENDAR_WEEKS: i64 = 53;
const COLOR_BAR_HEIGHT: f32 = 28.0;
const COLOR_BAR_TOP_GAP: f32 = 6.0;
const COLOR_BAR_STEPS: usize = 48;
const MONTHLY_MAX_CELL_H: f32 = 52.0;
const DAILY_MAX_CELL_SIZE: f32 = 34.0;
const MIN_VALUE_LABEL_W: f32 = 44.0;
const MIN_VALUE_LABEL_H: f32 = 22.0;

const MONTH_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const WEEKDAY_SHORT: [(usize, &str); 3] = [(0, "Mon"), (2, "Wed"), (4, "Fri")];

const WEEKDAY_FULL: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

#[derive(Debug, Clone)]
pub(super) struct DrawCell {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) value: Option<f64>,
    pub(super) is_summary: bool,
}

#[derive(Debug, Clone)]
pub(super) struct TextLabel {
    pub(super) text: String,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) align: TextAlign,
    pub(super) weight: FontWeight,
}

#[derive(Debug, Clone)]
pub(super) struct DividerLine {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) height: f32,
}

#[derive(Debug, Clone)]
pub(super) struct HeatmapLayout {
    pub(super) cells: Vec<DrawCell>,
    pub(super) hits: Vec<HeatmapCellHit>,
    pub(super) labels: Vec<TextLabel>,
    pub(super) divider: Option<DividerLine>,
    pub(super) empty_message: Option<&'static str>,
    pub(super) color_bar_rect: Option<(f32, f32, f32, f32)>,
    pub(super) label_font_size: f32,
}

impl HeatmapLayout {
    fn empty(color_bar_rect: Option<(f32, f32, f32, f32)>, msg: &'static str, fs: f32) -> Self {
        Self {
            cells: Vec::new(),
            hits: Vec::new(),
            labels: Vec::new(),
            divider: None,
            empty_message: Some(msg),
            color_bar_rect,
            label_font_size: fs,
        }
    }

    pub(super) fn hit_test(&self, lx: f32, ly: f32) -> Option<usize> {
        if !lx.is_finite() || !ly.is_finite() {
            return None;
        }
        self.hits.iter().position(|hit| {
            lx >= hit.x && lx <= hit.x + hit.width && ly >= hit.y && ly <= hit.y + hit.height
        })
    }
}

#[inline]
pub(super) fn local_day_index(timestamp_ms: i64, tz_offset_seconds: i64) -> i64 {
    let local = i128::from(timestamp_ms) + i128::from(tz_offset_seconds) * 1_000;
    local
        .div_euclid(MS_PER_DAY)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Converts a local day index since `1970-01-01` into a Monday-based weekday
/// index (`0 = Monday`, ..., `6 = Sunday`). `1970-01-01` was Thursday (`3`).
#[inline]
pub(super) fn weekday_mon0(day_index: i64) -> usize {
    (i128::from(day_index) + 3).rem_euclid(7) as usize
}

/// Computes compounded monthly return fractions `prod(1.0 + r) - 1.0` grouped
/// by `(year, month)` in the specified UTC offset.
pub(super) fn aggregate_monthly_from_daily(
    daily: &[DailyReturnCell],
    tz_offset_seconds: i64,
) -> Vec<MonthlyReturnCell> {
    let mut accum: BTreeMap<(i32, u8), (f64, usize, f64)> = BTreeMap::new();
    for cell in daily {
        if !cell.value.is_finite() {
            continue;
        }
        let growth = 1.0 + cell.value;
        let factor = if growth.is_finite() { growth } else { f64::NAN };
        let (year_i64, month_u32, _, _, _, _, _) =
            civil_time_parts(cell.timestamp, tz_offset_seconds);
        let Ok(year) = i32::try_from(year_i64) else {
            continue;
        };
        let Ok(month) = u8::try_from(month_u32) else {
            continue;
        };
        if !(1..=12).contains(&month) {
            continue;
        }
        accum
            .entry((year, month))
            .and_modify(|(prod, count, _)| {
                if prod.is_finite() && factor.is_finite() {
                    let next = *prod * factor;
                    *prod = if next.is_finite() { next } else { f64::NAN };
                } else {
                    *prod = f64::NAN;
                }
                *count += 1;
            })
            .or_insert((factor, 1, cell.value));
    }

    let mut out = Vec::with_capacity(accum.len());
    for ((year, month), (prod, count, single_val)) in accum {
        let value = if !prod.is_finite() {
            f64::NAN
        } else if count == 1 {
            single_val
        } else {
            prod - 1.0
        };
        if value.is_finite() {
            out.push(MonthlyReturnCell::new(year, month, value));
        }
    }
    out
}

pub(super) fn compute_heatmap_layout(
    data: &ReturnsHeatmapData,
    style: &HeatmapStyle,
    width: f32,
    height: f32,
) -> HeatmapLayout {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return HeatmapLayout::empty(None, "", style.label_font_size);
    }

    let pad_x = 14.0_f32.min(width * 0.04);
    let pad_top = 12.0_f32.min(height * 0.04);
    let pad_bottom = 10.0_f32.min(height * 0.04);

    let show_bar = style.show_color_bar && height >= 84.0 && width >= 140.0;
    let color_bar_rect = if show_bar {
        let bar_w = (width - pad_x * 2.0).clamp(80.0, 280.0);
        let bar_x = (width - bar_w) * 0.5;
        let bar_y = (height - pad_bottom - COLOR_BAR_HEIGHT).max(pad_top);
        Some((bar_x, bar_y, bar_w, COLOR_BAR_HEIGHT))
    } else {
        None
    };

    let reserved_bottom = if show_bar {
        pad_bottom + COLOR_BAR_HEIGHT + COLOR_BAR_TOP_GAP
    } else {
        pad_bottom
    };
    let area_x = pad_x;
    let area_y = pad_top;
    let area_w = (width - pad_x * 2.0).max(0.0);
    let area_h = (height - pad_top - reserved_bottom).max(0.0);

    match data {
        ReturnsHeatmapData::Monthly { cells } => {
            layout_monthly(cells, style, area_x, area_y, area_w, area_h, color_bar_rect)
        }
        ReturnsHeatmapData::DailyCalendar { cells } => {
            layout_daily(cells, style, area_x, area_y, area_w, area_h, color_bar_rect)
        }
    }
}

fn layout_monthly(
    cells: &[MonthlyReturnCell],
    style: &HeatmapStyle,
    area_x: f32,
    area_y: f32,
    area_w: f32,
    area_h: f32,
    color_bar_rect: Option<(f32, f32, f32, f32)>,
) -> HeatmapLayout {
    let mut by_ym: BTreeMap<(i32, u8), f64> = BTreeMap::new();
    for cell in cells {
        if (1..=12).contains(&cell.month) && cell.value.is_finite() {
            by_ym.insert((cell.year, cell.month), cell.value);
        }
    }
    if by_ym.is_empty() {
        return HeatmapLayout::empty(
            color_bar_rect,
            "No monthly return data",
            style.label_font_size,
        );
    }

    let mut years: Vec<i32> = by_ym.keys().map(|&(y, _)| y).collect();
    years.dedup();
    years.reverse(); // Newest year on top.

    let font_scale = (style.label_font_size * 0.92).clamp(9.0, 13.0) / (11.5 * 0.92);
    let show_year_labels = area_w >= 110.0;
    let year_col_w = if area_w >= 220.0 {
        (48.0 * font_scale).min(area_w * 0.45)
    } else if show_year_labels {
        (36.0 * font_scale).min(area_w * 0.45)
    } else {
        0.0
    };
    let show_headers = area_h >= 54.0 && area_w - year_col_w >= 120.0;
    let header_h = if show_headers { 22.0 } else { 0.0 };

    let grid_x = area_x + year_col_w;
    let grid_w = (area_w - year_col_w).max(0.0);
    let max_grid_h = (area_h - header_h).max(0.0);
    if grid_w <= 0.0 || max_grid_h <= 0.0 {
        return HeatmapLayout::empty(color_bar_rect, "", style.label_font_size);
    }

    let col_count = if style.show_ytd { 13 } else { 12 };
    let desired_gap = style.cell_gap.max(0.0);
    let desired_ytd_gap = if style.show_ytd {
        (desired_gap * 2.5)
            .max(8.0)
            .min((grid_w * 0.04).max(desired_gap))
    } else {
        0.0
    };
    let desired_total_gap_x = 11.0 * desired_gap + desired_ytd_gap;
    let gap_scale_x =
        if desired_total_gap_x > 0.0 && grid_w <= desired_total_gap_x + col_count as f32 {
            ((grid_w * 0.25) / desired_total_gap_x).clamp(0.0, 1.0)
        } else {
            1.0
        };
    let eff_gap_x = desired_gap * gap_scale_x;
    let eff_ytd_gap = desired_ytd_gap * gap_scale_x;
    let total_gap_x = 11.0 * eff_gap_x + eff_ytd_gap;
    let cell_w = ((grid_w - total_gap_x) / col_count as f32).max(0.0);

    let row_count = years.len();
    let desired_total_gap_y = row_count.saturating_sub(1) as f32 * desired_gap;
    let gap_scale_y =
        if desired_total_gap_y > 0.0 && max_grid_h <= desired_total_gap_y + row_count as f32 {
            ((max_grid_h * 0.25) / desired_total_gap_y).clamp(0.0, 1.0)
        } else {
            1.0
        };
    let eff_gap_y = desired_gap * gap_scale_y;
    let total_gap_y = row_count.saturating_sub(1) as f32 * eff_gap_y;
    let cell_h = ((max_grid_h - total_gap_y) / row_count as f32).clamp(0.0, MONTHLY_MAX_CELL_H);

    let actual_grid_h = row_count as f32 * cell_h + total_gap_y;
    let content_h = header_h + actual_grid_h;
    let start_y = area_y + ((area_h - content_h) * 0.5).max(0.0);
    let rows_y = start_y + header_h;

    let mut labels = Vec::new();
    let mut draw_cells = Vec::with_capacity(row_count * col_count);
    let mut hits = Vec::with_capacity(by_ym.len() + if style.show_ytd { row_count } else { 0 });

    if show_headers && cell_w >= 18.0 {
        for (m_idx, &name) in MONTH_SHORT.iter().enumerate() {
            let x = grid_x + m_idx as f32 * (cell_w + eff_gap_x);
            let text = if cell_w >= 28.0 {
                name.to_owned()
            } else {
                name.chars().next().unwrap_or(' ').to_string()
            };
            labels.push(TextLabel {
                text,
                x,
                y: start_y,
                width: cell_w,
                height: header_h,
                align: TextAlign::Center,
                weight: FontWeight::MEDIUM,
            });
        }
        if style.show_ytd {
            let ytd_x = grid_x + 11.0 * (cell_w + eff_gap_x) + cell_w + eff_ytd_gap;
            labels.push(TextLabel {
                text: if cell_w >= 28.0 {
                    "YTD".to_owned()
                } else {
                    "Y".to_owned()
                },
                x: ytd_x,
                y: start_y,
                width: cell_w,
                height: header_h,
                align: TextAlign::Center,
                weight: FontWeight::SEMIBOLD,
            });
        }
    }

    let divider = (style.show_ytd && eff_ytd_gap >= 6.0 && actual_grid_h > 0.0).then(|| {
        let month_right = grid_x + 11.0 * (cell_w + eff_gap_x) + cell_w;
        DividerLine {
            x: month_right + eff_ytd_gap * 0.5,
            y: rows_y,
            height: actual_grid_h,
        }
    });

    for (r_idx, &year) in years.iter().enumerate() {
        let y = rows_y + r_idx as f32 * (cell_h + eff_gap_y);
        if show_year_labels && cell_h >= 12.0 {
            labels.push(TextLabel {
                text: year.to_string(),
                x: area_x,
                y,
                width: (year_col_w - 8.0).max(0.0),
                height: cell_h,
                align: TextAlign::Right,
                weight: FontWeight::SEMIBOLD,
            });
        }

        let mut ytd_growth = 1.0_f64;
        let mut ytd_count = 0usize;
        let mut ytd_single = 0.0_f64;
        let mut ytd_overflow = false;

        for m in 1_u8..=12 {
            let x = grid_x + f32::from(m - 1) * (cell_w + eff_gap_x);
            let value = by_ym.get(&(year, m)).copied();
            if let Some(val) = value {
                if !ytd_overflow {
                    let factor = 1.0 + val;
                    if !factor.is_finite() {
                        ytd_overflow = true;
                    } else {
                        let next = ytd_growth * factor;
                        if next.is_finite() {
                            ytd_growth = next;
                            ytd_count += 1;
                            ytd_single = val;
                        } else {
                            ytd_overflow = true;
                        }
                    }
                }
                hits.push(HeatmapCellHit {
                    label: format!("{} {year}", MONTH_SHORT[usize::from(m - 1)]),
                    sub_label: Some(format!("{year}-{m:02}")),
                    value: val,
                    is_summary: false,
                    x,
                    y,
                    width: cell_w,
                    height: cell_h,
                });
            }

            draw_cells.push(DrawCell {
                x,
                y,
                width: cell_w,
                height: cell_h,
                value,
                is_summary: false,
            });
        }

        if style.show_ytd {
            let ytd_x = grid_x + 11.0 * (cell_w + eff_gap_x) + cell_w + eff_ytd_gap;
            let ytd_value = if ytd_overflow {
                None
            } else if ytd_count == 1 {
                Some(ytd_single)
            } else if ytd_count > 1 {
                let compounded = ytd_growth - 1.0;
                compounded.is_finite().then_some(compounded)
            } else {
                None
            };
            if let Some(val) = ytd_value {
                let month_word = if ytd_count == 1 { "month" } else { "months" };
                hits.push(HeatmapCellHit {
                    label: format!("{year} YTD"),
                    sub_label: Some(format!("{ytd_count} {month_word}")),
                    value: val,
                    is_summary: true,
                    x: ytd_x,
                    y,
                    width: cell_w,
                    height: cell_h,
                });
            }

            draw_cells.push(DrawCell {
                x: ytd_x,
                y,
                width: cell_w,
                height: cell_h,
                value: ytd_value,
                is_summary: true,
            });
        }
    }

    HeatmapLayout {
        cells: draw_cells,
        hits,
        labels,
        divider,
        empty_message: None,
        color_bar_rect,
        label_font_size: style.label_font_size,
    }
}

fn layout_daily(
    cells: &[DailyReturnCell],
    style: &HeatmapStyle,
    area_x: f32,
    area_y: f32,
    area_w: f32,
    area_h: f32,
    color_bar_rect: Option<(f32, f32, f32, f32)>,
) -> HeatmapLayout {
    let mut by_day: BTreeMap<i64, (f64, usize, f64)> = BTreeMap::new();
    for cell in cells {
        if !cell.value.is_finite() {
            continue;
        }
        let growth = 1.0 + cell.value;
        let factor = if growth.is_finite() { growth } else { f64::NAN };
        let day = local_day_index(cell.timestamp, style.time_zone_offset_seconds);
        by_day
            .entry(day)
            .and_modify(|(prod, count, _)| {
                if prod.is_finite() && factor.is_finite() {
                    let next = *prod * factor;
                    *prod = if next.is_finite() { next } else { f64::NAN };
                } else {
                    *prod = f64::NAN;
                }
                *count += 1;
            })
            .or_insert((factor, 1, cell.value));
    }
    if by_day.is_empty() {
        return HeatmapLayout::empty(
            color_bar_rect,
            "No daily return data",
            style.label_font_size,
        );
    }

    let min_day = *by_day.keys().next().unwrap_or(&0);
    let max_day = *by_day.keys().last().unwrap_or(&0);
    let data_start_monday = min_day.saturating_sub(weekday_mon0(min_day) as i64);
    let end_week_monday = max_day.saturating_sub(weekday_mon0(max_day) as i64);
    let earliest_monday = end_week_monday.saturating_sub((MAX_CALENDAR_WEEKS - 1) * 7);
    let start_monday = data_start_monday.max(earliest_monday);
    let week_count = ((end_week_monday.saturating_sub(start_monday) / 7) + 1)
        .clamp(1, MAX_CALENDAR_WEEKS) as usize;

    let font_scale = (style.label_font_size * 0.92).clamp(9.0, 13.0) / (11.5 * 0.92);
    let show_weekday_labels = area_w >= 140.0;
    let weekday_col_w = if show_weekday_labels {
        (32.0 * font_scale).min(area_w * 0.35)
    } else {
        0.0
    };
    let show_month_labels = area_h >= 64.0;
    let header_h = if show_month_labels { 20.0 } else { 0.0 };

    let avail_w = (area_w - weekday_col_w).max(0.0);
    let avail_h = (area_h - header_h).max(0.0);
    if avail_w <= 0.0 || avail_h <= 0.0 {
        return HeatmapLayout::empty(color_bar_rect, "", style.label_font_size);
    }

    let desired_gap = style.cell_gap.max(0.0);
    let total_gap_x_raw = week_count.saturating_sub(1) as f32 * desired_gap;
    let total_gap_y_raw = 6.0 * desired_gap;
    let scale_x = if total_gap_x_raw > 0.0 && avail_w <= total_gap_x_raw + week_count as f32 {
        ((avail_w * 0.25) / total_gap_x_raw).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let scale_y = if total_gap_y_raw > 0.0 && avail_h <= total_gap_y_raw + 7.0 {
        ((avail_h * 0.25) / total_gap_y_raw).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eff_gap = desired_gap * scale_x.min(scale_y);
    let total_gap_x = week_count.saturating_sub(1) as f32 * eff_gap;
    let total_gap_y = 6.0 * eff_gap;

    let raw_cell_w = ((avail_w - total_gap_x) / week_count as f32).max(0.0);
    let raw_cell_h = ((avail_h - total_gap_y) / 7.0).max(0.0);
    let cell_size = raw_cell_w.min(raw_cell_h).clamp(0.0, DAILY_MAX_CELL_SIZE);

    let actual_grid_w = week_count as f32 * cell_size + total_gap_x;
    let actual_grid_h = 7.0 * cell_size + total_gap_y;
    let content_w = weekday_col_w + actual_grid_w;
    let content_h = header_h + actual_grid_h;

    let start_x = area_x + ((area_w - content_w) * 0.5).max(0.0);
    let grid_x = start_x + weekday_col_w;
    let start_y = area_y + ((area_h - content_h) * 0.5).max(0.0);
    let rows_y = start_y + header_h;

    let mut labels = Vec::new();
    let mut draw_cells = Vec::with_capacity(week_count * 7);
    let mut hits = Vec::with_capacity(by_day.len());

    if show_weekday_labels && cell_size >= 8.0 {
        for &(row, name) in &WEEKDAY_SHORT {
            let y = rows_y + row as f32 * (cell_size + eff_gap);
            labels.push(TextLabel {
                text: name.to_owned(),
                x: start_x,
                y: y - 2.0,
                width: (weekday_col_w - 6.0).max(0.0),
                height: (cell_size + 4.0).max(12.0),
                align: TextAlign::Right,
                weight: FontWeight::NORMAL,
            });
        }
    }

    let mut last_label_right = f32::NEG_INFINITY;
    for w in 0..week_count {
        let week_monday = start_monday.saturating_add((w as i64) * 7);
        let x = grid_x + w as f32 * (cell_size + eff_gap);

        if show_month_labels {
            let mut month_label: Option<(i64, u32)> = None;
            if w == 0 {
                let (yr, mo, dom, _, _, _, _) = civil_time_parts(day_to_ms(week_monday), 0);
                // Avoid crowding a late-month label right against the next month's column.
                if dom <= 20 || week_count == 1 {
                    month_label = Some((yr, mo));
                }
            } else {
                for offset in 0..7_i64 {
                    let day = week_monday.saturating_add(offset);
                    if day > max_day {
                        break;
                    }
                    let (yr, mo, dom, _, _, _, _) = civil_time_parts(day_to_ms(day), 0);
                    if dom == 1 {
                        month_label = Some((yr, mo));
                        break;
                    }
                }
            }
            if let Some((yr, mo)) = month_label
                && (1..=12).contains(&mo)
                && x >= last_label_right + 8.0
            {
                let short = MONTH_SHORT[(mo - 1) as usize];
                let text = if mo == 1 {
                    let yy = yr.rem_euclid(100);
                    format!("{short} '{yy:02}")
                } else {
                    short.to_owned()
                };
                let est_w: f32 = if mo == 1 {
                    46.0 * font_scale
                } else {
                    28.0 * font_scale
                };
                labels.push(TextLabel {
                    text,
                    x,
                    y: start_y,
                    width: (grid_x + actual_grid_w - x).clamp(0.0, est_w),
                    height: header_h,
                    align: TextAlign::Left,
                    weight: FontWeight::MEDIUM,
                });
                last_label_right = x + est_w;
            }
        }

        for (dow, &weekday_name) in WEEKDAY_FULL.iter().enumerate() {
            let day = week_monday.saturating_add(dow as i64);
            if day > max_day {
                continue;
            }
            let y = rows_y + dow as f32 * (cell_size + eff_gap);
            let value = by_day.get(&day).and_then(|&(prod, count, single_val)| {
                let v = if !prod.is_finite() {
                    f64::NAN
                } else if count == 1 {
                    single_val
                } else {
                    prod - 1.0
                };
                v.is_finite().then_some(v)
            });

            if let Some(val) = value {
                let (yr, mo, dom, _, _, _, _) = civil_time_parts(day_to_ms(day), 0);
                hits.push(HeatmapCellHit {
                    label: format!("{yr:04}-{mo:02}-{dom:02}"),
                    sub_label: Some(weekday_name.to_owned()),
                    value: val,
                    is_summary: false,
                    x,
                    y,
                    width: cell_size,
                    height: cell_size,
                });
            }

            draw_cells.push(DrawCell {
                x,
                y,
                width: cell_size,
                height: cell_size,
                value,
                is_summary: false,
            });
        }
    }

    HeatmapLayout {
        cells: draw_cells,
        hits,
        labels,
        divider: None,
        empty_message: None,
        color_bar_rect,
        label_font_size: style.label_font_size,
    }
}

#[inline]
fn day_to_ms(day: i64) -> i64 {
    (i128::from(day) * MS_PER_DAY).clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

pub(super) fn format_heatmap_value(value: f64, style: &HeatmapStyle, decimals: usize) -> String {
    if let Some(fmt) = &style.value_formatter {
        return fmt(value);
    }
    if !value.is_finite() {
        return "—".to_owned();
    }
    if style.as_percentage {
        format_signed_pct(value, false, decimals)
    } else {
        let threshold = 0.5 * 10.0_f64.powi(-(decimals.min(10) as i32));
        let normalized = if value.abs() < threshold { 0.0 } else { value };
        if normalized > 0.0 {
            format!("+{normalized:.decimals$}")
        } else {
            format!("{normalized:.decimals$}")
        }
    }
}

pub(super) fn is_dark_color(color: Color) -> bool {
    let luma = 0.2126 * f32::from(color.r())
        + 0.7152 * f32::from(color.g())
        + 0.0722 * f32::from(color.b());
    luma < 128.0
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_layout(
    layout: &HeatmapLayout,
    style: &HeatmapStyle,
    hovered_cell: Option<&HeatmapCellHit>,
    cursor_local: Option<(f32, f32)>,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let cw = f32::from(bounds.size.width);
    let ch = f32::from(bounds.size.height);
    if !ox.is_finite()
        || !oy.is_finite()
        || !cw.is_finite()
        || !ch.is_finite()
        || cw <= 0.0
        || ch <= 0.0
    {
        return;
    }

    window.paint_quad(fill(bounds, color_to_hsla(style.background)));

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let header_hsla = color_to_hsla(style.header_text_color);
        let dark = is_dark_color(style.background);
        let empty_fill = color_to_hsla(style.color_scale.neutral_background).opacity(if dark {
            0.36
        } else {
            0.55
        });
        let summary_border = color_to_hsla(style.header_text_color).opacity(0.28);

        if let Some(msg) = layout.empty_message {
            if !msg.is_empty() && cw >= 120.0 && ch >= 40.0 {
                let fs = layout.label_font_size.clamp(10.0, 14.0);
                let text_y = oy + ((ch - fs * 1.25) * 0.5).max(0.0);
                paint_text(
                    window,
                    cx,
                    msg,
                    (ox, text_y),
                    TextAlign::Center,
                    Some(px(cw)),
                    fs,
                    header_hsla.opacity(0.72),
                    FontWeight::NORMAL,
                    &style.font_family,
                    text_cache,
                );
            }
            if let Some(bar_rect) = layout.color_bar_rect {
                paint_color_bar(ox, oy, bar_rect, style, text_cache, window, cx);
            }
            return;
        }

        // Paint axis/header labels.
        let label_fs = (style.label_font_size * 0.92).clamp(9.0, 13.0);
        for lbl in &layout.labels {
            if lbl.width <= 0.0 || lbl.height <= 0.0 {
                continue;
            }
            let lbl_bounds = Bounds::new(
                point(px(ox + lbl.x), px(oy + lbl.y)),
                size(px(lbl.width), px(lbl.height)),
            );
            let line_h = label_fs * 1.25;
            let ty = oy + lbl.y + ((lbl.height - line_h) * 0.5).max(0.0);
            window.with_content_mask(Some(ContentMask { bounds: lbl_bounds }), |window| {
                paint_text(
                    window,
                    cx,
                    &lbl.text,
                    (ox + lbl.x, ty),
                    lbl.align,
                    Some(px(lbl.width)),
                    label_fs,
                    header_hsla,
                    lbl.weight,
                    &style.font_family,
                    text_cache,
                );
            });
        }

        // Subtle separator before YTD column.
        if let Some(div) = &layout.divider {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(ox + div.x - 0.5), px(oy + div.y)),
                    size(px(1.0), px(div.height)),
                ),
                header_hsla.opacity(0.18),
            ));
        }

        // Paint heatmap cells, each clipped to its own content mask.
        let value_fs_base = (style.label_font_size * 0.92).clamp(9.0, 13.0);
        for cell in &layout.cells {
            if cell.width <= 0.0 || cell.height <= 0.0 {
                continue;
            }
            let cell_bounds = Bounds::new(
                point(px(ox + cell.x), px(oy + cell.y)),
                size(px(cell.width), px(cell.height)),
            );
            let radius = style
                .cell_corner_radius
                .max(0.0)
                .min(cell.width.min(cell.height) * 0.5);

            window.with_content_mask(
                Some(ContentMask {
                    bounds: cell_bounds,
                }),
                |window| {
                    let bg_color = cell.value.map(|v| style.color_scale.sample(v));
                    let fill_hsla = bg_color.map_or(empty_fill, color_to_hsla);
                    let mut quad =
                        fill(cell_bounds, fill_hsla).corner_radii(Corners::all(px(radius)));
                    if cell.is_summary {
                        quad = quad
                            .border_color(summary_border)
                            .border_widths(Edges::all(px(1.0)));
                    }
                    window.paint_quad(quad);

                    if style.show_cell_values
                        && cell.width >= MIN_VALUE_LABEL_W
                        && cell.height >= MIN_VALUE_LABEL_H
                        && let (Some(val), Some(bg)) = (cell.value, bg_color)
                    {
                        let text = format_heatmap_value(val, style, 1);
                        let fg = color_to_hsla(DivergingColorScale::contrast_text_color(bg));
                        let fs = value_fs_base.min(cell.height * 0.48).clamp(8.5, 13.0);
                        let line_h = fs * 1.25;
                        let ty = oy + cell.y + ((cell.height - line_h) * 0.5).max(0.0);
                        let weight = if cell.is_summary {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        };
                        paint_text(
                            window,
                            cx,
                            &text,
                            (ox + cell.x + 2.0, ty),
                            TextAlign::Center,
                            Some(px((cell.width - 4.0).max(1.0))),
                            fs,
                            fg,
                            weight,
                            &style.font_family,
                            text_cache,
                        );
                    }
                },
            );
        }

        // Bottom diverging color-bar legend strip.
        if let Some(bar_rect) = layout.color_bar_rect {
            paint_color_bar(ox, oy, bar_rect, style, text_cache, window, cx);
        }

        // Hover highlight border.
        if let Some(hit) = hovered_cell
            && hit.x.is_finite()
            && hit.y.is_finite()
            && hit.width.is_finite()
            && hit.height.is_finite()
            && hit.width > 0.0
            && hit.height > 0.0
        {
            let h_bounds = Bounds::new(
                point(px(ox + hit.x), px(oy + hit.y)),
                size(px(hit.width), px(hit.height)),
            );
            let radius = style
                .cell_corner_radius
                .max(0.0)
                .min(hit.width.min(hit.height) * 0.5);
            window.paint_quad(
                fill(h_bounds, color_to_hsla(Color::rgba(0, 0, 0, 0)))
                    .corner_radii(Corners::all(px(radius)))
                    .border_color(color_to_hsla(style.hover_border_color))
                    .border_widths(Edges::all(px(2.0))),
            );
        }

        // Edge-clamped hover tooltip card.
        if style.show_tooltip
            && let Some(hit) = hovered_cell
            && hit.width > 0.0
            && hit.height > 0.0
        {
            let (anchor_x, anchor_y) = match cursor_local {
                Some((lx, ly)) if lx.is_finite() && ly.is_finite() => (ox + lx, oy + ly),
                _ => (ox + hit.x + hit.width * 0.5, oy + hit.y + hit.height * 0.5),
            };
            paint_cell_tooltip(
                hit, anchor_x, anchor_y, bounds, style, text_cache, window, cx,
            );
        }
    });
}

fn paint_color_bar(
    ox: f32,
    oy: f32,
    rect: (f32, f32, f32, f32),
    style: &HeatmapStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let (rx, ry, rw, rh) = rect;
    let bar_h = 8.0_f32.min(rh * 0.4);
    let bar_y = ry + 1.0;
    let min_v = style.color_scale.min;
    let center_v = style.color_scale.center;
    let max_v = style.color_scale.max;
    let span = max_v - min_v;
    if !span.is_finite() || span <= 0.0 {
        return;
    }

    let bar_bounds = Bounds::new(point(px(ox + rx), px(oy + bar_y)), size(px(rw), px(bar_h)));
    window.with_content_mask(Some(ContentMask { bounds: bar_bounds }), |window| {
        let step_w = rw / COLOR_BAR_STEPS as f32;
        for i in 0..COLOR_BAR_STEPS {
            let t = (i as f32 + 0.5) / COLOR_BAR_STEPS as f32;
            let value = min_v + span * f64::from(t);
            let color = color_to_hsla(style.color_scale.sample(value));
            let sx = ox + rx + i as f32 * step_w;
            window.paint_quad(fill(
                Bounds::new(
                    point(px(sx), px(oy + bar_y)),
                    size(px(step_w + 0.6), px(bar_h)),
                ),
                color,
            ));
        }
    });

    let border = color_to_hsla(style.header_text_color).opacity(0.24);
    window.paint_quad(
        fill(bar_bounds, color_to_hsla(Color::rgba(0, 0, 0, 0)))
            .corner_radii(Corners::all(px(2.0)))
            .border_color(border)
            .border_widths(Edges::all(px(1.0))),
    );

    let label_fs = (style.label_font_size * 0.85).clamp(8.5, 11.0);
    let text_y = oy + bar_y + bar_h + 3.0;
    let label_color = color_to_hsla(style.header_text_color).opacity(0.82);

    let min_lbl = format_heatmap_value(min_v, style, 1);
    let center_lbl = format_heatmap_value(center_v, style, 1);
    let max_lbl = format_heatmap_value(max_v, style, 1);

    let min_shaped = shape_text(
        window,
        &min_lbl,
        label_fs,
        label_color,
        FontWeight::NORMAL,
        &style.font_family,
        text_cache,
    );
    let max_shaped = shape_text(
        window,
        &max_lbl,
        label_fs,
        label_color,
        FontWeight::NORMAL,
        &style.font_family,
        text_cache,
    );
    let center_shaped = shape_text(
        window,
        &center_lbl,
        label_fs,
        label_color,
        FontWeight::NORMAL,
        &style.font_family,
        text_cache,
    );
    let min_w = f32::from(min_shaped.width);
    let max_w = f32::from(max_shaped.width);
    let center_w = f32::from(center_shaped.width);

    let bar_text_h = (label_fs * 1.35).max(0.0);
    let label_clip = Bounds::new(
        point(px(ox + rx), px(text_y)),
        size(px(rw.max(0.0)), px(bar_text_h)),
    );
    window.with_content_mask(Some(ContentMask { bounds: label_clip }), |window| {
        if min_w <= rw {
            let _ = min_shaped.paint(
                point(px(ox + rx), px(text_y)),
                px(label_fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if min_w + max_w + 4.0 <= rw {
            let _ = max_shaped.paint(
                point(px(ox + rx + rw - max_w), px(text_y)),
                px(label_fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        let center_frac = ((center_v - min_v) / span).clamp(0.0, 1.0) as f32;
        let center_x = rx + rw * center_frac - center_w * 0.5;
        if center_x > rx + min_w + 8.0 && center_x + center_w < rx + rw - max_w - 8.0 {
            let _ = center_shaped.paint(
                point(px(ox + center_x), px(text_y)),
                px(label_fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_cell_tooltip(
    hit: &HeatmapCellHit,
    anchor_x: f32,
    anchor_y: f32,
    container_bounds: Bounds<Pixels>,
    style: &HeatmapStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let primary_text = style.tooltip_text_color;
    let muted_text = style.tooltip_muted_text_color;
    let val_str = format_heatmap_value(hit.value, style, 2);
    let val_color = if hit.value.is_finite() && hit.value != style.color_scale.center {
        style
            .color_scale
            .palette
            .for_values(hit.value, style.color_scale.center)
    } else {
        muted_text
    };

    let mut lines: Vec<(&str, Color, FontWeight)> = Vec::with_capacity(3);
    lines.push((&hit.label, primary_text, FontWeight::SEMIBOLD));
    if let Some(sub) = hit.sub_label.as_deref()
        && !sub.is_empty()
    {
        lines.push((sub, muted_text, FontWeight::NORMAL));
    }
    lines.push((&val_str, val_color, FontWeight::SEMIBOLD));

    paint_tooltip_card(
        window,
        cx,
        anchor_x,
        anchor_y,
        container_bounds,
        &lines,
        style.tooltip_bg,
        style.tooltip_border,
        style.label_font_size.clamp(10.0, 12.5),
        &style.font_family,
        text_cache,
    );
}
