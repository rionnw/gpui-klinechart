//! Corner legend overlay primitive (`LegendPrimitive`) showing live or
//! crosshair-tracked OHLCV values and mounted series readouts per pane.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, ShapedLine, TextAlign, Window, fill, point, px, size,
};
use gpui_klinechart::core::{ValueConstraint, ValueSeries};
use gpui_klinechart::{
    MainSeriesStyle, PaneId, Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
    SeriesId, ValueFormat,
};

use crate::error::{OverlayError, validate_pane, validate_positive, validate_range};

const MAX_LEGEND_FONT_SIZE: f32 = 64.0;
const MIN_PLOT_WIDTH: f64 = 24.0;
const MIN_PLOT_HEIGHT: f64 = 16.0;
const OUTER_PAD_X: f64 = 8.0;
const OUTER_PAD_Y: f64 = 6.0;
const ROW_PAD_X: f64 = 5.0;
const ROW_PAD_Y: f64 = 2.0;
const ROW_GAP: f64 = 4.0;
const ITEM_GAP: f64 = 10.0;
const LABEL_VAL_GAP: f64 = 3.5;
const SWATCH_SIZE: f64 = 6.0;
const SWATCH_GAP: f64 = 5.0;

/// Row arrangement for series items inside [`LegendPrimitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LegendLayout {
    /// Flows items horizontally and wraps onto additional rows when constrained.
    #[default]
    Inline,
    /// Places each series readout on its own row below the header/title.
    Stacked,
}

/// Pane-scoped `AboveSeries` legend primitive displaying OHLCV/scalar values
/// (on [`PaneId::Main`]) and mounted series readouts for the hovered crosshair
/// bar (falling back to the latest bar).
#[derive(Debug, Clone)]
pub struct LegendPrimitive {
    pane: PaneId,
    title: Option<String>,
    show_primary: bool,
    show_change: bool,
    show_volume: bool,
    show_series: bool,
    show_color_swatch: bool,
    layout: LegendLayout,
    font_size: f32,
    background_alpha: f32,
    visible: bool,
    series_labels: HashMap<SeriesId, String>,
    hidden_series: HashSet<SeriesId>,
}

impl Default for LegendPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl LegendPrimitive {
    /// Creates a visible legend mounted on [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            pane: PaneId::Main,
            title: None,
            show_primary: true,
            show_change: true,
            show_volume: false,
            show_series: true,
            show_color_swatch: true,
            layout: LegendLayout::Inline,
            font_size: 11.5,
            background_alpha: 0.72,
            visible: true,
            series_labels: HashMap::new(),
            hidden_series: HashSet::new(),
        }
    }

    /// Creates a visible legend mounted on `pane`.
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

    /// Returns the pane this legend is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Sets or clears the optional header title (empty/whitespace normalizes to
    /// `None`).
    pub fn set_title(&mut self, title: Option<String>) {
        self.title = normalize_label(title);
    }

    /// Returns the configured header title, if any.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Enables or disables primary OHLC/scalar readouts on [`PaneId::Main`].
    pub fn set_show_primary(&mut self, show: bool) {
        self.show_primary = show;
    }

    /// Returns whether primary OHLC/scalar readouts are enabled.
    #[must_use]
    pub fn shows_primary(&self) -> bool {
        self.show_primary
    }

    /// Enables or disables bar-over-bar change/percentage display.
    pub fn set_show_change(&mut self, show: bool) {
        self.show_change = show;
    }

    /// Returns whether change/percentage display is enabled.
    #[must_use]
    pub fn shows_change(&self) -> bool {
        self.show_change
    }

    /// Enables or disables volume readout inside the primary bar legend.
    pub fn set_show_volume(&mut self, show: bool) {
        self.show_volume = show;
    }

    /// Returns whether volume readout is enabled.
    #[must_use]
    pub fn shows_volume(&self) -> bool {
        self.show_volume
    }

    /// Enables or disables mounted series readouts on this pane.
    pub fn set_show_series(&mut self, show: bool) {
        self.show_series = show;
    }

    /// Returns whether mounted series readouts are enabled.
    #[must_use]
    pub fn shows_series(&self) -> bool {
        self.show_series
    }

    /// Enables or disables colored square swatches next to series labels.
    pub fn set_show_color_swatch(&mut self, show: bool) {
        self.show_color_swatch = show;
    }

    /// Returns whether colored swatches are shown next to series labels.
    #[must_use]
    pub fn shows_color_swatch(&self) -> bool {
        self.show_color_swatch
    }

    /// Sets the series row layout ([`LegendLayout::Inline`] or [`LegendLayout::Stacked`]).
    pub fn set_layout(&mut self, layout: LegendLayout) {
        self.layout = layout;
    }

    /// Returns the active row layout.
    #[must_use]
    pub fn layout(&self) -> LegendLayout {
        self.layout
    }

    /// Sets the legend font size in logical pixels (`0 < font_size <= 64.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPositiveValue`] for non-finite or
    /// non-positive sizes, or [`OverlayError::InvalidRange`] when exceeding
    /// `64.0`, leaving the previous value unchanged.
    pub fn try_set_font_size(&mut self, font_size: f32) -> Result<(), OverlayError> {
        validate_positive("font_size", font_size)?;
        if font_size > MAX_LEGEND_FONT_SIZE {
            return Err(OverlayError::InvalidRange {
                field: "font_size",
                value: font_size,
                min: 0.0,
                max: MAX_LEGEND_FONT_SIZE,
            });
        }
        self.font_size = font_size;
        Ok(())
    }

    /// Returns the legend font size in logical pixels.
    #[must_use]
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Sets the semi-transparent row backdrop alpha (`0.0..=1.0`; `0.0` disables
    /// the backdrop quad).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidRange`] if `alpha` is outside `0.0..=1.0`
    /// or non-finite, leaving the previous value unchanged.
    pub fn try_set_background_alpha(&mut self, alpha: f32) -> Result<(), OverlayError> {
        validate_range("background_alpha", alpha, 0.0, 1.0)?;
        self.background_alpha = alpha;
        Ok(())
    }

    /// Returns the row backdrop alpha.
    #[must_use]
    pub fn background_alpha(&self) -> f32 {
        self.background_alpha
    }

    /// Toggles legend visibility.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns whether the legend is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Sets or clears an explicit display label override for mounted `series_id`
    /// (empty/whitespace clears the override).
    pub fn set_series_label(&mut self, series_id: SeriesId, label: Option<String>) {
        match normalize_label(label) {
            Some(text) => {
                self.series_labels.insert(series_id, text);
            }
            None => {
                self.series_labels.remove(&series_id);
            }
        }
    }

    /// Returns the explicit label override configured for `series_id`, if any.
    #[must_use]
    pub fn series_label(&self, series_id: SeriesId) -> Option<&str> {
        self.series_labels.get(&series_id).map(String::as_str)
    }

    /// Shows or hides a specific mounted `series_id` in this legend.
    pub fn set_series_hidden(&mut self, series_id: SeriesId, hidden: bool) {
        if hidden {
            self.hidden_series.insert(series_id);
        } else {
            self.hidden_series.remove(&series_id);
        }
    }

    /// Returns whether `series_id` is hidden from this legend.
    #[must_use]
    pub fn is_series_hidden(&self, series_id: SeriesId) -> bool {
        self.hidden_series.contains(&series_id)
    }
}

impl Primitive for LegendPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible {
            return;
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
            return;
        }

        let max_row_w = (plot_w - OUTER_PAD_X * 2.0).max(1.0);
        let max_content_w = (max_row_w - ROW_PAD_X * 2.0).max(1.0);
        let model = ctx.model();
        let palette = ctx.palette();
        let active_index = ctx
            .crosshair_index()
            .or_else(|| model.view_len().checked_sub(1));

        let mut primary_tokens: Vec<ShapedToken> = Vec::new();
        let mut has_primary_values = false;
        let mut series_tokens: Vec<ShapedToken> = Vec::new();

        if let Some(title) = self.title.as_deref() {
            primary_tokens.push(shape_token(
                ctx,
                window,
                None,
                Some((title, palette.text, FontWeight::BOLD)),
                None,
                self.font_size,
                palette.text,
            ));
        }

        if ctx.pane().is_some_and(PaneId::is_main)
            && ctx.is_main_series_visible()
            && self.show_primary
            && let Some(idx) = active_index
        {
            has_primary_values = self.collect_primary_tokens(
                ctx,
                window,
                idx,
                palette.muted_text,
                palette.text,
                palette.up_candle,
                palette.down_candle,
                &mut primary_tokens,
            );
        }

        if self.show_series {
            self.collect_series_tokens(
                ctx,
                window,
                active_index,
                palette.muted_text,
                palette.text,
                &mut series_tokens,
            );
        }

        if primary_tokens.is_empty() && series_tokens.is_empty() {
            return;
        }

        let line_h = f64::from(self.font_size) * 1.25;
        let row_h = line_h + ROW_PAD_Y * 2.0;
        let plot_bottom = plot_y + plot_h;
        let mut cur_y = plot_y + OUTER_PAD_Y;

        let separate_groups = !primary_tokens.is_empty()
            && !series_tokens.is_empty()
            && (has_primary_values || self.layout == LegendLayout::Stacked);

        if separate_groups {
            cur_y = self.paint_token_group(
                window,
                cx,
                &primary_tokens,
                plot_x + OUTER_PAD_X,
                cur_y,
                max_content_w,
                max_row_w,
                line_h,
                row_h,
                plot_bottom,
                false,
                palette.panel_background,
            );
            let _ = self.paint_token_group(
                window,
                cx,
                &series_tokens,
                plot_x + OUTER_PAD_X,
                cur_y,
                max_content_w,
                max_row_w,
                line_h,
                row_h,
                plot_bottom,
                self.layout == LegendLayout::Stacked,
                palette.panel_background,
            );
        } else {
            let mut combined = primary_tokens;
            combined.append(&mut series_tokens);
            let _ = self.paint_token_group(
                window,
                cx,
                &combined,
                plot_x + OUTER_PAD_X,
                cur_y,
                max_content_w,
                max_row_w,
                line_h,
                row_h,
                plot_bottom,
                self.layout == LegendLayout::Stacked,
                palette.panel_background,
            );
        }
    }
}

impl LegendPrimitive {
    #[allow(clippy::too_many_arguments)]
    fn collect_primary_tokens(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        window: &mut Window,
        idx: usize,
        muted: Hsla,
        text: Hsla,
        up: Hsla,
        down: Hsla,
        out: &mut Vec<ShapedToken>,
    ) -> bool {
        let model = ctx.model();
        let style = ctx.main_series_style();

        if !model.is_scalar_main()
            && matches!(
                style,
                MainSeriesStyle::Candlestick | MainSeriesStyle::OhlcBar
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
                out.push(shape_token(
                    ctx,
                    window,
                    None,
                    Some((label, muted, FontWeight::NORMAL)),
                    Some((&value_text, color, FontWeight::MEDIUM)),
                    self.font_size,
                    text,
                ));
            }
            if self.show_change {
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
                    out.push(shape_token(
                        ctx,
                        window,
                        None,
                        None,
                        Some((&chg_text, chg_color, FontWeight::MEDIUM)),
                        self.font_size,
                        text,
                    ));
                }
            }
            if self.show_volume {
                let vol_text = ValueFormat::volume().format_value(bar.volume, 1.0);
                out.push(shape_token(
                    ctx,
                    window,
                    None,
                    Some(("V", muted, FontWeight::NORMAL)),
                    Some((&vol_text, color, FontWeight::MEDIUM)),
                    self.font_size,
                    text,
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
        out.push(shape_token(
            ctx,
            window,
            None,
            None,
            Some((&value_text, value_color, FontWeight::MEDIUM)),
            self.font_size,
            text,
        ));

        if self.show_change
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
            out.push(shape_token(
                ctx,
                window,
                None,
                None,
                Some((&chg_text, chg_color, FontWeight::MEDIUM)),
                self.font_size,
                text,
            ));
        }

        if self.show_volume
            && !model.is_scalar_main()
            && let Some(bar) = model.view_bar(idx)
        {
            let vol_text = ValueFormat::volume().format_value(bar.volume, 1.0);
            let vol_color = if bar.close >= bar.open { up } else { down };
            out.push(shape_token(
                ctx,
                window,
                None,
                Some(("V", muted, FontWeight::NORMAL)),
                Some((&vol_text, vol_color, FontWeight::MEDIUM)),
                self.font_size,
                text,
            ));
        }
        true
    }

    fn collect_series_tokens(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        window: &mut Window,
        active_index: Option<usize>,
        muted: Hsla,
        fallback_text: Hsla,
        out: &mut Vec<ShapedToken>,
    ) {
        let model = ctx.model();
        for series in ctx.pane_series() {
            if !series.visible {
                continue;
            }
            if let Some(id) = series.id
                && self.hidden_series.contains(&id)
            {
                continue;
            }
            let label = series
                .id
                .and_then(|id| self.series_labels.get(&id).map(String::as_str))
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
            let swatch = self.show_color_swatch.then_some(series_color);
            out.push(shape_token(
                ctx,
                window,
                swatch,
                Some((&label, muted, FontWeight::NORMAL)),
                Some((&value_text, series_color, FontWeight::MEDIUM)),
                self.font_size,
                fallback_text,
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_token_group(
        &self,
        window: &mut Window,
        cx: &mut App,
        tokens: &[ShapedToken],
        origin_x: f64,
        mut cur_y: f64,
        max_content_w: f64,
        max_row_w: f64,
        line_h: f64,
        row_h: f64,
        plot_bottom: f64,
        stacked: bool,
        panel_bg: Hsla,
    ) -> f64 {
        let widths: Vec<f64> = tokens.iter().map(|t| t.width).collect();
        let rows = pack_rows(&widths, max_content_w, ITEM_GAP, stacked);
        for (range, content_w) in rows {
            if cur_y >= plot_bottom - OUTER_PAD_Y {
                break;
            }
            if self.background_alpha > 0.0 {
                let bg_w = (content_w + ROW_PAD_X * 2.0).min(max_row_w);
                let mut bg = panel_bg;
                bg.a = self.background_alpha;
                let row_bounds = Bounds::new(
                    point(px(origin_x as f32), px(cur_y as f32)),
                    size(px(bg_w as f32), px(row_h as f32)),
                );
                window.paint_quad(fill(row_bounds, bg).corner_radii(Corners::all(px(3.0))));
            }
            let mut cur_x = origin_x + ROW_PAD_X;
            let text_y = cur_y + ROW_PAD_Y;
            for token in &tokens[range] {
                let token_start_x = cur_x;
                if let Some(swatch_color) = token.swatch {
                    let swatch_y = text_y + (line_h - SWATCH_SIZE) * 0.5;
                    let swatch_bounds = Bounds::new(
                        point(px(cur_x as f32), px(swatch_y as f32)),
                        size(px(SWATCH_SIZE as f32), px(SWATCH_SIZE as f32)),
                    );
                    window.paint_quad(
                        fill(swatch_bounds, swatch_color).corner_radii(Corners::all(px(1.5))),
                    );
                    cur_x += SWATCH_SIZE + SWATCH_GAP;
                }
                if let Some(ref label) = token.label {
                    let _ = label.paint(
                        point(px(cur_x as f32), px(text_y as f32)),
                        px(line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    cur_x += f32::from(label.width) as f64;
                    if token.value.is_some() {
                        cur_x += LABEL_VAL_GAP;
                    }
                }
                if let Some(ref value) = token.value {
                    let _ = value.paint(
                        point(px(cur_x as f32), px(text_y as f32)),
                        px(line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                cur_x = token_start_x + token.width + ITEM_GAP;
            }
            cur_y += row_h + ROW_GAP;
        }
        cur_y
    }
}

struct ShapedToken {
    swatch: Option<Hsla>,
    label: Option<ShapedLine>,
    value: Option<ShapedLine>,
    width: f64,
}

/// Maps ASCII digits to `'8'` and `'-'` to `'+'` so proportional-font value
/// slots keep steady width across live tick updates and share a single width
/// template entry in `TextShapeCache`.
fn normalize_value_template(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_ascii_digit() {
                '8'
            } else if ch == '-' {
                '+'
            } else {
                ch
            }
        })
        .collect()
}

fn shape_token(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    swatch: Option<Hsla>,
    label: Option<(&str, Hsla, FontWeight)>,
    value: Option<(&str, Hsla, FontWeight)>,
    font_size: f32,
    canonical_color: Hsla,
) -> ShapedToken {
    let mut width = 0.0_f64;
    if swatch.is_some() {
        width += SWATCH_SIZE + SWATCH_GAP;
    }
    let shaped_label = label.map(|(text, color, weight)| {
        let shaped = ctx.shape_text(window, text, font_size, color, weight);
        width += f32::from(shaped.width) as f64;
        shaped
    });
    let shaped_value = value.map(|(text, color, weight)| {
        if shaped_label.is_some() {
            width += LABEL_VAL_GAP;
        }
        let shaped = ctx.shape_text(window, text, font_size, color, weight);
        let actual_w = f32::from(shaped.width) as f64;
        let template = normalize_value_template(text);
        let reserved_w = if template != text {
            let template_w = f32::from(
                ctx.shape_text(window, &template, font_size, canonical_color, weight)
                    .width,
            ) as f64;
            actual_w.max(template_w)
        } else {
            actual_w
        };
        width += reserved_w;
        shaped
    });
    ShapedToken {
        swatch,
        label: shaped_label,
        value: shaped_value,
        width,
    }
}

fn normalize_label(label: Option<String>) -> Option<String> {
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

fn format_change_strings(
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
fn pack_rows(widths: &[f64], max_width: f64, gap: f64, stacked: bool) -> Vec<(Range<usize>, f64)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legend_validation_and_overrides_are_atomic() {
        assert_eq!(
            LegendPrimitive::try_new(PaneId::named("  ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "  ".to_owned(),
            }
        );

        let mut legend = LegendPrimitive::try_new(PaneId::named("rsi")).unwrap();
        assert_eq!(legend.pane(), &PaneId::named("rsi"));
        assert_eq!(legend.scope(), PrimitiveScope::Pane(PaneId::named("rsi")));
        assert_eq!(legend.layer(), PrimitiveLayer::AboveSeries);

        legend.set_title(Some("  RSI Panel  ".to_owned()));
        assert_eq!(legend.title(), Some("RSI Panel"));
        legend.set_title(Some("   ".to_owned()));
        assert_eq!(legend.title(), None);

        assert_eq!(legend.font_size(), 11.5);
        assert_eq!(
            legend.try_set_font_size(0.0),
            Err(OverlayError::InvalidPositiveValue {
                field: "font_size",
                value: 0.0,
            })
        );
        assert_eq!(
            legend.try_set_font_size(80.0),
            Err(OverlayError::InvalidRange {
                field: "font_size",
                value: 80.0,
                min: 0.0,
                max: MAX_LEGEND_FONT_SIZE,
            })
        );
        assert_eq!(legend.font_size(), 11.5);
        legend.try_set_font_size(13.0).unwrap();
        assert_eq!(legend.font_size(), 13.0);

        assert_eq!(legend.background_alpha(), 0.72);
        assert_eq!(
            legend.try_set_background_alpha(1.2),
            Err(OverlayError::InvalidRange {
                field: "background_alpha",
                value: 1.2,
                min: 0.0,
                max: 1.0,
            })
        );
        assert!(matches!(
            legend.try_set_background_alpha(f32::NAN),
            Err(OverlayError::InvalidRange {
                field: "background_alpha",
                value,
                min: 0.0,
                max: 1.0,
            }) if value.is_nan()
        ));
        assert_eq!(legend.background_alpha(), 0.72);
        legend.try_set_background_alpha(0.0).unwrap();
        assert_eq!(legend.background_alpha(), 0.0);

        assert_eq!(legend.layout(), LegendLayout::Inline);
        legend.set_layout(LegendLayout::Stacked);
        assert_eq!(legend.layout(), LegendLayout::Stacked);
        assert!(legend.is_visible());
        legend.set_visible(false);
        assert!(!legend.is_visible());
    }

    #[test]
    fn pack_rows_handles_inline_stacked_narrow_and_empty() {
        assert!(pack_rows(&[], 100.0, 10.0, false).is_empty());
        assert_eq!(
            pack_rows(&[30.0, 40.0, 50.0], 90.0, 10.0, false),
            vec![(0..2, 80.0), (2..3, 50.0)]
        );
        assert_eq!(
            pack_rows(&[30.0, 40.0, 50.0], 90.0, 10.0, true),
            vec![(0..1, 30.0), (1..2, 40.0), (2..3, 50.0)]
        );
        // Ultra-narrow pane still makes forward progress (one token per row).
        assert_eq!(
            pack_rows(&[80.0, 60.0], 10.0, 10.0, false),
            vec![(0..1, 80.0), (1..2, 60.0)]
        );
    }

    #[test]
    fn format_change_normalizes_negative_zero_and_zero_reference() {
        let fmt = |v: f64| format!("{v:.2}");
        assert_eq!(
            format_change_strings(2.5, 100.0, fmt),
            Some(("+2.50 (+2.50%)".to_owned(), 1))
        );
        assert_eq!(
            format_change_strings(-1.25, 100.0, fmt),
            Some(("-1.25 (-1.25%)".to_owned(), -1))
        );
        assert_eq!(
            format_change_strings(0.0, 100.0, fmt),
            Some(("0.00 (0.00%)".to_owned(), 0))
        );
        // Tiny negative delta that rounds to 0.00 must never render "-0.00 (-0.00%)".
        assert_eq!(
            format_change_strings(-0.0001, 100.0, fmt),
            Some(("0.00 (0.00%)".to_owned(), -1))
        );
        // Zero reference omits percentage division.
        assert_eq!(
            format_change_strings(3.0, 0.0, fmt),
            Some(("+3.00".to_owned(), 1))
        );
        // Non-finite delta returns None.
        assert_eq!(format_change_strings(f64::NAN, 100.0, fmt), None);
    }

    #[test]
    fn normalize_value_template_stabilizes_digits_and_signs() {
        assert_eq!(normalize_value_template("104.11"), "888.88");
        assert_eq!(normalize_value_template("104.88"), "888.88");
        assert_eq!(normalize_value_template("-1.25 (-1.25%)"), "+8.88 (+8.88%)");
        assert_eq!(normalize_value_template("1.25K"), "8.88K");
        assert_eq!(normalize_value_template("$104.20"), "$888.88");
        assert_eq!(normalize_value_template("—"), "—");
    }
}
