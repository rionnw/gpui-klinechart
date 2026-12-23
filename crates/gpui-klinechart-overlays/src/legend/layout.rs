//! Layout computation, text shaping, row packing, and cache keys for
//! [`super::LegendPrimitive`].

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use gpui_kit::{Bounds, FontWeight, Hsla, Pixels, ShapedLine, Window, point, px, size};
use gpui_klinechart::core::{ValueConstraint, ValueSeries};
use gpui_klinechart::{MainSeriesStyle, PaneId, PrimitivePaintContext, SeriesId, ValueFormat};

use super::{LegendAnchor, LegendLayout, LegendPrimitive};

const MIN_PLOT_WIDTH: f64 = 24.0;
const MIN_PLOT_HEIGHT: f64 = 16.0;
pub(super) const ROW_PAD_X: f64 = 5.0;
pub(super) const ROW_PAD_Y: f64 = 2.0;
const ROW_GAP: f64 = 4.0;
const ITEM_GAP: f64 = 10.0;
const LABEL_VAL_GAP: f64 = 3.5;
pub(super) const SWATCH_SIZE: f64 = 6.0;
const SWATCH_GAP: f64 = 5.0;
const BTN_GAP: f64 = 3.0;
pub(super) const DIM_ALPHA_FACTOR: f32 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CachedLayoutKey {
    store_id: u64,
    generation: u64,
    revision: u64,
    view_revision: u64,
    view_len: usize,
    config_revision: u64,
    plot_bounds_bits: [u32; 4],
    anchor: LegendAnchor,
    layout: LegendLayout,
    crosshair_index: Option<usize>,
    main_series_visible: bool,
    pub(super) ohlc_primary: bool,
    meta_hash: u64,
}

#[derive(Clone, Default)]
pub(super) struct CachedLegendLayout {
    pub(super) key: Option<CachedLayoutKey>,
    pub(super) has_shaped: bool,
    pub(super) plan: Option<LegendLayoutPlan>,
    pub(super) hit_rects: Vec<(SeriesId, bool, Bounds<Pixels>)>,
}

impl std::fmt::Debug for CachedLegendLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedLegendLayout")
            .field("key", &self.key)
            .field("has_shaped", &self.has_shaped)
            .field("row_count", &self.plan.as_ref().map(|p| p.rows.len()))
            .field("hit_count", &self.hit_rects.len())
            .finish()
    }
}

impl CachedLegendLayout {
    pub(super) fn clear(&mut self) {
        self.key = None;
        self.has_shaped = false;
        self.plan = None;
        self.hit_rects.clear();
    }
}

#[derive(Clone)]
pub(super) struct LegendLayoutPlan {
    pub(super) line_h: f64,
    pub(super) rows: Vec<LegendRowPlan>,
}

#[derive(Clone)]
pub(super) struct LegendRowPlan {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) items: Vec<LegendItemPlan>,
}

#[derive(Clone)]
pub(super) struct LegendItemPlan {
    pub(super) dimmed: bool,
    pub(super) swatch: Option<Hsla>,
    pub(super) swatch_x: f64,
    pub(super) label: Option<ShapedLine>,
    pub(super) label_x: f64,
    pub(super) value: Option<ShapedLine>,
    pub(super) value_x: f64,
    pub(super) toggle_hit: Option<(SeriesId, Bounds<Pixels>)>,
    pub(super) remove_hit: Option<(SeriesId, Bounds<Pixels>)>,
}

pub(super) struct LegendItemSpec {
    series_id: Option<SeriesId>,
    dimmed: bool,
    swatch: Option<Hsla>,
    pub(super) label: Option<ShapedLine>,
    value: Option<ShapedLine>,
    has_label: bool,
    has_value: bool,
    toggle_w: f64,
    remove_w: f64,
    label_w: f64,
    value_w: f64,
    total_w: f64,
}

type PackedLegendGroup = (Vec<LegendItemSpec>, Vec<(Range<usize>, f64)>);

#[inline]
fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

#[inline]
fn hash_hsla(color: Hsla, hasher: &mut impl Hasher) {
    canonical_f32_bits(color.h).hash(hasher);
    canonical_f32_bits(color.s).hash(hasher);
    canonical_f32_bits(color.l).hash(hasher);
    canonical_f32_bits(color.a).hash(hasher);
}

pub(super) fn build_cache_key(
    legend: &LegendPrimitive,
    ctx: &PrimitivePaintContext<'_>,
    config_revision: u64,
) -> CachedLayoutKey {
    let model = ctx.model();
    let store = model.store();
    let bounds = ctx.plot_bounds();
    let palette = ctx.palette();
    let active_index = ctx
        .crosshair_index()
        .or_else(|| model.view_len().checked_sub(1));

    let mut hasher = DefaultHasher::new();
    ctx.style().font_family.hash(&mut hasher);
    ctx.style().tabular_nums.hash(&mut hasher);
    ctx.value_format_fingerprint().hash(&mut hasher);
    hash_hsla(palette.panel_background, &mut hasher);
    hash_hsla(palette.text, &mut hasher);
    hash_hsla(palette.muted_text, &mut hasher);
    hash_hsla(palette.up_candle, &mut hasher);
    hash_hsla(palette.down_candle, &mut hasher);
    model.is_scalar_main().hash(&mut hasher);
    model
        .main_series()
        .map(ValueSeries::revision)
        .hash(&mut hasher);
    match ctx.main_series_style() {
        MainSeriesStyle::Candlestick => 0u8.hash(&mut hasher),
        MainSeriesStyle::HollowCandlestick => 1u8.hash(&mut hasher),
        MainSeriesStyle::OhlcBar => 2u8.hash(&mut hasher),
        MainSeriesStyle::Scalar(series_style) => {
            3u8.hash(&mut hasher);
            let current = active_index.and_then(|idx| scalar_main_value_at(model, idx));
            let bar_open_close = (!model.is_scalar_main())
                .then(|| {
                    active_index.and_then(|idx| model.view_bar(idx).map(|b| (b.open, b.close)))
                })
                .flatten();
            let constraint = model
                .main_series()
                .map_or(ValueConstraint::Any, ValueSeries::constraint);
            series_style
                .resolve_color_at(current, bar_open_close, constraint)
                .to_rgba_u32()
                .hash(&mut hasher);
        }
        _ => 4u8.hash(&mut hasher),
    }
    for s in ctx.pane_series() {
        s.id.hash(&mut hasher);
        s.visible.hash(&mut hasher);
        s.title.hash(&mut hasher);
        active_index
            .and_then(|idx| s.value_at(model, idx))
            .map(f64::to_bits)
            .hash(&mut hasher);
        s.resolved_color_at(model, active_index)
            .to_rgba_u32()
            .hash(&mut hasher);
    }

    CachedLayoutKey {
        store_id: store.id(),
        generation: store.generation(),
        revision: store.revision(),
        view_revision: model.view_revision(),
        view_len: model.view_len(),
        config_revision,
        plot_bounds_bits: [
            canonical_f32_bits(f32::from(bounds.origin.x)),
            canonical_f32_bits(f32::from(bounds.origin.y)),
            canonical_f32_bits(f32::from(bounds.size.width)),
            canonical_f32_bits(f32::from(bounds.size.height)),
        ],
        anchor: legend.style.anchor,
        layout: legend.layout,
        crosshair_index: ctx.crosshair_index(),
        main_series_visible: ctx.is_main_series_visible(),
        ohlc_primary: matches!(
            ctx.main_series_style(),
            MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar
        ),
        meta_hash: hasher.finish(),
    }
}

pub(super) fn clip_bounds_to_row(
    inner: Bounds<Pixels>,
    row: Bounds<Pixels>,
) -> Option<Bounds<Pixels>> {
    let x0 = f32::from(inner.origin.x).max(f32::from(row.origin.x));
    let y0 = f32::from(inner.origin.y).max(f32::from(row.origin.y));
    let x1 = (f32::from(inner.origin.x) + f32::from(inner.size.width))
        .min(f32::from(row.origin.x) + f32::from(row.size.width));
    let y1 = (f32::from(inner.origin.y) + f32::from(inner.size.height))
        .min(f32::from(row.origin.y) + f32::from(row.size.height));
    (x1 > x0 && y1 > y0).then(|| Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(y1 - y0))))
}

pub(super) fn collect_hit_rects(plan: &LegendLayoutPlan) -> Vec<(SeriesId, bool, Bounds<Pixels>)> {
    let mut hits = Vec::new();
    for row in &plan.rows {
        for item in &row.items {
            if let Some((series_id, toggle_bounds)) = item.toggle_hit
                && let Some(clipped) = clip_bounds_to_row(toggle_bounds, row.bounds)
            {
                hits.push((series_id, false, clipped));
            }
            if let Some((series_id, remove_bounds)) = item.remove_hit
                && let Some(clipped) = clip_bounds_to_row(remove_bounds, row.bounds)
            {
                hits.push((series_id, true, clipped));
            }
        }
    }
    hits
}

/// Computes legend row and interactive button geometry. Uses real shaped font
/// metrics when `window` is `Some` (during `paint_plot`), or a slightly
/// conservative deterministic estimate when `window` is `None` (headless
/// `hit_test` fallback before the first paint).
pub(super) fn compute_layout(
    legend: &LegendPrimitive,
    ctx: &PrimitivePaintContext<'_>,
    mut window: Option<&mut Window>,
) -> Option<LegendLayoutPlan> {
    if !legend.visible {
        return None;
    }
    let bounds = ctx.plot_bounds();
    let plot_x = f32::from(bounds.origin.x) as f64;
    let plot_y = f32::from(bounds.origin.y) as f64;
    let plot_w = f32::from(bounds.size.width) as f64;
    let plot_h = f32::from(bounds.size.height) as f64;
    if !plot_w.is_finite()
        || !plot_h.is_finite()
        || plot_w <= MIN_PLOT_WIDTH
        || plot_h <= MIN_PLOT_HEIGHT
    {
        return None;
    }

    let pad_x = f64::from(legend.style.padding_x);
    let pad_y = f64::from(legend.style.padding_y);
    let max_row_w = (plot_w - pad_x * 2.0).max(1.0);
    let max_content_w = (max_row_w - ROW_PAD_X * 2.0).max(1.0);
    let model = ctx.model();
    let palette = ctx.palette();
    let text_color = legend
        .style
        .text_color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or(palette.text);
    let muted_color = legend
        .style
        .muted_text_color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or(palette.muted_text);
    let active_index = ctx
        .crosshair_index()
        .or_else(|| model.view_len().checked_sub(1));

    let mut primary_items: Vec<LegendItemSpec> = Vec::new();
    let mut has_primary_values = false;
    let mut series_items: Vec<LegendItemSpec> = Vec::new();

    if let Some(title) = legend.title.as_deref() {
        primary_items.push(build_item_spec(
            ctx,
            window.as_deref_mut(),
            None,
            false,
            None,
            Some((title, text_color, FontWeight::BOLD)),
            None,
            legend.style.font_size,
            0.0,
            0.0,
        ));
    }

    if ctx.pane().is_some_and(PaneId::is_main)
        && ctx.is_main_series_visible()
        && legend.show_primary
        && let Some(idx) = active_index
    {
        has_primary_values = collect_primary_items(
            legend,
            ctx,
            window.as_deref_mut(),
            idx,
            muted_color,
            text_color,
            palette.up_candle,
            palette.down_candle,
            &mut primary_items,
        );
    }

    if legend.show_series {
        collect_series_items(
            legend,
            ctx,
            window,
            active_index,
            muted_color,
            text_color,
            &mut series_items,
        );
    }

    if primary_items.is_empty() && series_items.is_empty() {
        return None;
    }

    let line_h = f64::from(legend.style.font_size) * 1.25;
    let row_h = line_h + ROW_PAD_Y * 2.0;

    let separate_groups = !primary_items.is_empty()
        && !series_items.is_empty()
        && (has_primary_values || legend.layout == LegendLayout::Stacked);

    let mut packed_groups: Vec<PackedLegendGroup> = Vec::with_capacity(2);
    if separate_groups {
        let p_widths: Vec<f64> = primary_items.iter().map(|i| i.total_w).collect();
        let p_rows = pack_rows(&p_widths, max_content_w, ITEM_GAP, false);
        packed_groups.push((primary_items, p_rows));
        let s_widths: Vec<f64> = series_items.iter().map(|i| i.total_w).collect();
        let s_rows = pack_rows(
            &s_widths,
            max_content_w,
            ITEM_GAP,
            legend.layout == LegendLayout::Stacked,
        );
        packed_groups.push((series_items, s_rows));
    } else {
        let mut combined = primary_items;
        combined.append(&mut series_items);
        let widths: Vec<f64> = combined.iter().map(|i| i.total_w).collect();
        let rows = pack_rows(
            &widths,
            max_content_w,
            ITEM_GAP,
            legend.layout == LegendLayout::Stacked,
        );
        packed_groups.push((combined, rows));
    }

    let total_rows: usize = packed_groups.iter().map(|(_, r)| r.len()).sum();
    if total_rows == 0 {
        return None;
    }
    let total_h = total_rows as f64 * row_h + total_rows.saturating_sub(1) as f64 * ROW_GAP;
    let align_right = matches!(
        legend.style.anchor,
        LegendAnchor::TopRight | LegendAnchor::BottomRight
    );
    let align_bottom = matches!(
        legend.style.anchor,
        LegendAnchor::BottomLeft | LegendAnchor::BottomRight
    );
    let plot_bottom = plot_y + plot_h;
    let mut cur_y = if align_bottom {
        (plot_bottom - pad_y - total_h).max(plot_y + pad_y)
    } else {
        plot_y + pad_y
    };

    let mut layout_rows = Vec::with_capacity(total_rows);
    for (mut items, ranges) in packed_groups {
        for (range, content_w) in ranges {
            if cur_y >= plot_bottom - pad_y {
                break;
            }
            let bg_w = (content_w + ROW_PAD_X * 2.0).min(max_row_w);
            let row_x = if align_right {
                (plot_x + plot_w - pad_x - bg_w).max(plot_x + pad_x)
            } else {
                plot_x + pad_x
            };
            let row_bounds = Bounds::new(
                point(px(row_x as f32), px(cur_y as f32)),
                size(px(bg_w as f32), px(row_h as f32)),
            );
            let mut cur_x = row_x + ROW_PAD_X;
            let mut row_items = Vec::with_capacity(range.len());
            for spec in items.drain(..range.len()) {
                let start_x = cur_x;
                let mut x = start_x;
                let toggle_hit = if legend.interactive
                    && spec.toggle_w > 0.0
                    && let Some(series_id) = spec.series_id
                {
                    let b = Bounds::new(
                        point(px(x as f32), px(cur_y as f32)),
                        size(px(spec.toggle_w as f32), px(row_h as f32)),
                    );
                    x += spec.toggle_w + BTN_GAP;
                    Some((series_id, b))
                } else {
                    None
                };
                let swatch_x = x;
                if spec.swatch.is_some() {
                    x += SWATCH_SIZE + SWATCH_GAP;
                }
                let label_x = x;
                let has_label = spec.has_label;
                let has_value = spec.has_value;
                if has_label {
                    x += spec.label_w;
                    if has_value {
                        x += LABEL_VAL_GAP;
                    }
                }
                let value_x = x;
                if has_value {
                    x += spec.value_w;
                }
                let remove_hit = if legend.interactive
                    && spec.remove_w > 0.0
                    && let Some(series_id) = spec.series_id
                {
                    x += BTN_GAP;
                    let b = Bounds::new(
                        point(px(x as f32), px(cur_y as f32)),
                        size(px(spec.remove_w as f32), px(row_h as f32)),
                    );
                    Some((series_id, b))
                } else {
                    None
                };
                row_items.push(LegendItemPlan {
                    dimmed: spec.dimmed,
                    swatch: spec.swatch,
                    swatch_x,
                    label: spec.label,
                    label_x,
                    value: spec.value,
                    value_x,
                    toggle_hit,
                    remove_hit,
                });
                cur_x = start_x + spec.total_w + ITEM_GAP;
            }
            layout_rows.push(LegendRowPlan {
                bounds: row_bounds,
                items: row_items,
            });
            cur_y += row_h + ROW_GAP;
        }
    }

    (!layout_rows.is_empty()).then_some(LegendLayoutPlan {
        line_h,
        rows: layout_rows,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_primary_items(
    legend: &LegendPrimitive,
    ctx: &PrimitivePaintContext<'_>,
    mut window: Option<&mut Window>,
    idx: usize,
    muted: Hsla,
    text: Hsla,
    up: Hsla,
    down: Hsla,
    out: &mut Vec<LegendItemSpec>,
) -> bool {
    let model = ctx.model();
    let style = ctx.main_series_style();

    if !model.is_scalar_main()
        && matches!(
            style,
            MainSeriesStyle::Candlestick
                | MainSeriesStyle::HollowCandlestick
                | MainSeriesStyle::OhlcBar
        )
    {
        let Some(bar) = model.view_bar(idx) else {
            return false;
        };
        let color = if bar.close >= bar.open { up } else { down };
        for (label, value) in [
            ("O", bar.open),
            ("H", bar.high),
            ("L", bar.low),
            ("C", bar.close),
        ] {
            let value_text = ctx.format_raw_value(value);
            out.push(build_item_spec(
                ctx,
                window.as_deref_mut(),
                None,
                false,
                None,
                Some((label, muted, FontWeight::NORMAL)),
                Some((&value_text, color, FontWeight::MEDIUM)),
                legend.style.font_size,
                0.0,
                0.0,
            ));
        }
        if legend.show_change {
            let reference = if idx > 0 {
                model.view_bar(idx - 1).map_or(bar.open, |prev| prev.close)
            } else {
                bar.open
            };
            let delta = bar.close - reference;
            if let Some((chg_text, chg_color)) = format_change_token(
                delta,
                reference,
                |abs| ctx.format_raw_value(abs),
                up,
                down,
                muted,
            ) {
                out.push(build_item_spec(
                    ctx,
                    window.as_deref_mut(),
                    None,
                    false,
                    None,
                    None,
                    Some((&chg_text, chg_color, FontWeight::MEDIUM)),
                    legend.style.font_size,
                    0.0,
                    0.0,
                ));
            }
        }
        if legend.show_volume {
            let vol_text = ValueFormat::volume().format_value(bar.volume, 1.0);
            out.push(build_item_spec(
                ctx,
                window.as_deref_mut(),
                None,
                false,
                None,
                Some(("V", muted, FontWeight::NORMAL)),
                Some((&vol_text, color, FontWeight::MEDIUM)),
                legend.style.font_size,
                0.0,
                0.0,
            ));
        }
        return true;
    }

    let current = scalar_main_value_at(model, idx);
    let bar_open_close = (!model.is_scalar_main())
        .then(|| model.view_bar(idx).map(|bar| (bar.open, bar.close)))
        .flatten();
    let value_color = match style {
        MainSeriesStyle::Scalar(series_style) => {
            let constraint = model
                .main_series()
                .map_or(ValueConstraint::Any, ValueSeries::constraint);
            opaque_or_fallback(
                ctx.resolve_color(series_style.resolve_color_at(
                    current,
                    bar_open_close,
                    constraint,
                )),
                text,
            )
        }
        // Candlestick, OhlcBar, and any future non-exhaustive variants use primary text color.
        _ => text,
    };
    let value_text = current
        .filter(|v| v.is_finite())
        .map(|v| ctx.format_raw_value(v))
        .unwrap_or_else(|| "—".to_owned());
    out.push(build_item_spec(
        ctx,
        window.as_deref_mut(),
        None,
        false,
        None,
        None,
        Some((&value_text, value_color, FontWeight::MEDIUM)),
        legend.style.font_size,
        0.0,
        0.0,
    ));

    if legend.show_change
        && idx > 0
        && let (Some(curr), Some(prev)) = (
            current.filter(|v| v.is_finite()),
            scalar_main_value_at(model, idx - 1).filter(|v| v.is_finite()),
        )
        && let Some((chg_text, chg_color)) = format_change_token(
            curr - prev,
            prev,
            |abs| ctx.format_raw_value(abs),
            up,
            down,
            muted,
        )
    {
        out.push(build_item_spec(
            ctx,
            window.as_deref_mut(),
            None,
            false,
            None,
            None,
            Some((&chg_text, chg_color, FontWeight::MEDIUM)),
            legend.style.font_size,
            0.0,
            0.0,
        ));
    }

    if legend.show_volume
        && !model.is_scalar_main()
        && let Some(bar) = model.view_bar(idx)
    {
        let vol_text = ValueFormat::volume().format_value(bar.volume, 1.0);
        let vol_color = if bar.close >= bar.open { up } else { down };
        out.push(build_item_spec(
            ctx,
            window,
            None,
            false,
            None,
            Some(("V", muted, FontWeight::NORMAL)),
            Some((&vol_text, vol_color, FontWeight::MEDIUM)),
            legend.style.font_size,
            0.0,
            0.0,
        ));
    }
    true
}

fn collect_series_items(
    legend: &LegendPrimitive,
    ctx: &PrimitivePaintContext<'_>,
    mut window: Option<&mut Window>,
    active_index: Option<usize>,
    muted: Hsla,
    fallback_text: Hsla,
    out: &mut Vec<LegendItemSpec>,
) {
    let model = ctx.model();
    let btn_w = (f64::from(legend.style.font_size) * 1.35).max(15.0);
    for series in ctx.pane_series() {
        let is_hidden_in_legend = series
            .id
            .is_some_and(|id| legend.hidden_series.contains(&id));
        let dimmed = !series.visible || is_hidden_in_legend;
        if dimmed && !legend.interactive {
            continue;
        }
        let label = series
            .id
            .and_then(|id| legend.series_labels.get(&id).map(String::as_str))
            .or(series.title)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                series
                    .id
                    .map(|id| format!("Series #{id}"))
                    .unwrap_or_else(|| "Series".to_owned())
            });
        let series_color = opaque_or_fallback(
            ctx.resolve_color(series.resolved_color_at(model, active_index)),
            fallback_text,
        );
        let value_text = active_index
            .and_then(|idx| series.value_at(model, idx))
            .filter(|v| v.is_finite())
            .map(|v| ctx.format_raw_value(v))
            .unwrap_or_else(|| "—".to_owned());
        let swatch = legend.show_color_swatch.then_some(series_color);
        let (toggle_w, remove_w) = if legend.interactive && series.id.is_some() {
            (btn_w, btn_w)
        } else {
            (0.0, 0.0)
        };
        out.push(build_item_spec(
            ctx,
            window.as_deref_mut(),
            series.id,
            dimmed,
            swatch,
            Some((&label, muted, FontWeight::NORMAL)),
            Some((&value_text, series_color, FontWeight::MEDIUM)),
            legend.style.font_size,
            toggle_w,
            remove_w,
        ));
    }
}

fn measure_legend_text_fallback(
    ctx: &PrimitivePaintContext<'_>,
    text: &str,
    font_size: f32,
    weight: FontWeight,
) -> f64 {
    let base = ctx.measure_text_width(text, font_size);
    let weight_boost = if weight.0 >= FontWeight::BOLD.0 {
        1.08
    } else {
        1.0
    };
    let wide_extra = text
        .chars()
        .filter(|c| matches!(c, 'W' | 'M' | '%'))
        .count() as f64
        * f64::from(font_size)
        * 0.14;
    base * weight_boost + wide_extra
}

#[allow(clippy::too_many_arguments)]
fn build_item_spec(
    ctx: &PrimitivePaintContext<'_>,
    mut window: Option<&mut Window>,
    series_id: Option<SeriesId>,
    dimmed: bool,
    swatch: Option<Hsla>,
    label: Option<(&str, Hsla, FontWeight)>,
    value: Option<(&str, Hsla, FontWeight)>,
    font_size: f32,
    toggle_w: f64,
    remove_w: f64,
) -> LegendItemSpec {
    let dim_factor = if dimmed { DIM_ALPHA_FACTOR } else { 1.0 };
    let mut total_w = 0.0_f64;
    if toggle_w > 0.0 {
        total_w += toggle_w + BTN_GAP;
    }
    if swatch.is_some() {
        total_w += SWATCH_SIZE + SWATCH_GAP;
    }
    let has_label = label.is_some();
    let (shaped_label, label_w) = match label {
        Some((text, mut color, weight)) => {
            if let Some(win) = window.as_deref_mut() {
                color.a *= dim_factor;
                let shaped = ctx.shape_text(win, text, font_size, color, weight);
                let w = f32::from(shaped.width) as f64;
                (Some(shaped), w)
            } else {
                (
                    None,
                    measure_legend_text_fallback(ctx, text, font_size, weight),
                )
            }
        }
        None => (None, 0.0),
    };
    total_w += label_w;
    let has_value = value.is_some();
    let (shaped_value, value_w) = match value {
        Some((text, mut color, weight)) => {
            if let Some(win) = window {
                color.a *= dim_factor;
                let shaped = ctx.shape_text(win, text, font_size, color, weight);
                let w = f32::from(shaped.width) as f64;
                (Some(shaped), w)
            } else {
                (
                    None,
                    measure_legend_text_fallback(ctx, text, font_size, weight),
                )
            }
        }
        None => (None, 0.0),
    };
    if has_label && has_value {
        total_w += LABEL_VAL_GAP;
    }
    total_w += value_w;
    if remove_w > 0.0 {
        total_w += BTN_GAP + remove_w;
    }
    LegendItemSpec {
        series_id,
        dimmed,
        swatch,
        label: shaped_label,
        value: shaped_value,
        has_label,
        has_value,
        toggle_w,
        remove_w,
        label_w,
        value_w,
        total_w,
    }
}

pub(super) fn normalize_label(label: Option<String>) -> Option<String> {
    label.and_then(|raw| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn opaque_or_fallback(color: Hsla, fallback: Hsla) -> Hsla {
    if color.a > 0.0 {
        Hsla { a: 1.0, ..color }
    } else {
        fallback
    }
}

fn scalar_main_value_at(
    model: &gpui_klinechart::core::ChartModel,
    view_index: usize,
) -> Option<f64> {
    if let Some(series) = model.main_series() {
        let src = model.view_source_index(view_index)?;
        series.values().get(src).copied().flatten()
    } else {
        model.view_bar(view_index).map(|bar| bar.close)
    }
}

fn is_zero_display(text: &str) -> bool {
    !text.is_empty()
        && text.chars().any(|c| c == '0')
        && text
            .chars()
            .all(|c| matches!(c, '0' | '.' | ',' | ' ' | '%'))
}

pub(super) fn format_change_strings(
    delta: f64,
    reference: f64,
    fmt_abs: impl FnOnce(f64) -> String,
) -> Option<(String, i8)> {
    if !delta.is_finite() {
        return None;
    }
    let abs_text = fmt_abs(delta.abs());
    let abs_is_zero = is_zero_display(&abs_text);
    let delta_sign = if abs_is_zero || delta == 0.0 {
        ""
    } else if delta > 0.0 {
        "+"
    } else {
        "-"
    };
    let dir = if delta > 0.0 {
        1
    } else if delta < 0.0 {
        -1
    } else {
        0
    };
    if reference.is_finite() && reference.abs() > 1e-12 {
        let mut pct = (delta / reference) * 100.0;
        if pct.is_finite() {
            if pct.abs() < 0.005 {
                pct = 0.0;
            }
            let pct_sign = if pct > 0.0 {
                "+"
            } else if pct < 0.0 {
                "-"
            } else {
                ""
            };
            let pct_abs = pct.abs();
            let text = format!("{delta_sign}{abs_text} ({pct_sign}{pct_abs:.2}%)");
            return Some((text, dir));
        }
    }
    Some((format!("{delta_sign}{abs_text}"), dir))
}

fn format_change_token(
    delta: f64,
    reference: f64,
    fmt_abs: impl FnOnce(f64) -> String,
    up: Hsla,
    down: Hsla,
    muted: Hsla,
) -> Option<(String, Hsla)> {
    let (text, dir) = format_change_strings(delta, reference, fmt_abs)?;
    let color = match dir {
        1 => up,
        -1 => down,
        _ => muted,
    };
    Some((text, color))
}

/// Greedily packs token widths into rows of at most `max_width`, always placing
/// at least one token per row so narrow panes terminate cleanly.
pub(super) fn pack_rows(
    widths: &[f64],
    max_width: f64,
    gap: f64,
    stacked: bool,
) -> Vec<(Range<usize>, f64)> {
    if widths.is_empty() {
        return Vec::new();
    }
    if stacked {
        return widths
            .iter()
            .enumerate()
            .map(|(i, &w)| (i..i + 1, w.max(0.0)))
            .collect();
    }
    let mut rows = Vec::new();
    let mut start = 0usize;
    let mut row_w = 0.0_f64;
    for (i, &w) in widths.iter().enumerate() {
        let item_w = w.max(0.0);
        if i == start {
            row_w = item_w;
        } else if row_w + gap + item_w <= max_width {
            row_w += gap + item_w;
        } else {
            rows.push((start..i, row_w));
            start = i;
            row_w = item_w;
        }
    }
    rows.push((start..widths.len(), row_w));
    rows
}
