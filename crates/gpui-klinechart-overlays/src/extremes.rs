//! Visible-range high/low extreme price callout overlay (`ExtremesPrimitive`).

use std::cell::RefCell;
use std::ops::Range;

use gpui_kit::{App, Bounds, FontWeight, Hsla, Pixels, TextAlign, Window, point, px};
use gpui_klinechart::core::{ChartModel, ValueSeries};
use gpui_klinechart::{
    ChartStyle, Color, LinePattern, MainSeriesStyle, PaneId, Primitive, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope,
};

use crate::error::{OverlayError, validate_pane, validate_positive, validate_range};

const MAX_EXTREME_FONT_SIZE: f32 = 64.0;
const MAX_STEM_LENGTH: f64 = 120.0;
const DEFAULT_STEM_LENGTH: f64 = 14.0;
const DEFAULT_STEM_WIDTH: f32 = 1.25;
const MAX_STEM_WIDTH: f32 = 16.0;
const STEM_START_GAP: f64 = 2.0;
const MIN_STEM_RISE: f64 = 7.0;
const MAX_STEM_RISE: f64 = 14.0;
const LABEL_GAP: f64 = 3.0;
const EDGE_PAD: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExtremesCacheKey {
    store_id: u64,
    generation: u64,
    revision: u64,
    view_revision: u64,
    view_len: usize,
    visible_start: usize,
    visible_end: usize,
    first_ts: Option<i64>,
    last_ts: Option<i64>,
    is_scalar_main: bool,
    main_series_revision: Option<u64>,
    main_style_discriminant: u8,
    main_series_visible: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct CachedExtremes {
    key: Option<ExtremesCacheKey>,
    high: Option<VisibleExtreme>,
    low: Option<VisibleExtreme>,
}

/// Pane-scoped `AboveSeries` primitive annotating the highest and lowest
/// values currently visible on screen with an outward slanted leader line and
/// formatted price label.
#[derive(Debug, Clone)]
pub struct ExtremesPrimitive {
    pane: PaneId,
    visible: bool,
    show_high: bool,
    show_low: bool,
    high_color: Option<Color>,
    low_color: Option<Color>,
    font_size: Option<f32>,
    stem_length: f64,
    stem_width: f32,
    cached_extremes: RefCell<CachedExtremes>,
    #[cfg(test)]
    scan_count: std::cell::Cell<usize>,
}

impl PartialEq for ExtremesPrimitive {
    fn eq(&self, other: &Self) -> bool {
        self.pane == other.pane
            && self.visible == other.visible
            && self.show_high == other.show_high
            && self.show_low == other.show_low
            && self.high_color == other.high_color
            && self.low_color == other.low_color
            && self.font_size == other.font_size
            && self.stem_length == other.stem_length
            && self.stem_width == other.stem_width
    }
}

impl Default for ExtremesPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtremesPrimitive {
    /// Creates visible high/low markers targeting [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            pane: PaneId::Main,
            visible: true,
            show_high: true,
            show_low: true,
            high_color: None,
            low_color: None,
            font_size: None,
            stem_length: DEFAULT_STEM_LENGTH,
            stem_width: DEFAULT_STEM_WIDTH,
            cached_extremes: RefCell::new(CachedExtremes::default()),
            #[cfg(test)]
            scan_count: std::cell::Cell::new(0),
        }
    }

    /// Creates visible high/low markers targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            ..Self::new()
        })
    }

    /// Returns the pane this primitive is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Returns whether extreme markers are enabled.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides both high and low extreme markers.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns whether the visible high marker is enabled.
    #[must_use]
    pub fn shows_high(&self) -> bool {
        self.show_high
    }

    /// Shows or hides the visible high marker.
    pub fn set_show_high(&mut self, show: bool) {
        self.show_high = show;
    }

    /// Returns whether the visible low marker is enabled.
    #[must_use]
    pub fn shows_low(&self) -> bool {
        self.show_low
    }

    /// Shows or hides the visible low marker.
    pub fn set_show_low(&mut self, show: bool) {
        self.show_low = show;
    }

    /// Returns the explicit high marker color, if set.
    #[must_use]
    pub fn high_color(&self) -> Option<Color> {
        self.high_color
    }

    /// Sets or clears the high marker color (`None` uses `ctx.palette().text`).
    pub fn set_high_color(&mut self, color: Option<Color>) {
        self.high_color = color;
    }

    /// Returns the explicit low marker color, if set.
    #[must_use]
    pub fn low_color(&self) -> Option<Color> {
        self.low_color
    }

    /// Sets or clears the low marker color (`None` uses `ctx.palette().text`).
    pub fn set_low_color(&mut self, color: Option<Color>) {
        self.low_color = color;
    }

    /// Returns the explicit label font size override, if set.
    #[must_use]
    pub fn font_size(&self) -> Option<f32> {
        self.font_size
    }

    /// Sets or clears the label font size (`0 < size <= 64.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if the provided size is non-positive,
    /// non-finite, or exceeds `64.0`, leaving state unchanged.
    pub fn try_set_font_size(&mut self, font_size: Option<f32>) -> Result<(), OverlayError> {
        if let Some(fs) = font_size {
            validate_positive("extremes.font_size", fs)?;
            validate_range("extremes.font_size", fs, 0.0, MAX_EXTREME_FONT_SIZE)?;
        }
        self.font_size = font_size;
        Ok(())
    }

    /// Returns the horizontal run length of the slanted leader stem in logical pixels.
    #[must_use]
    pub fn stem_length(&self) -> f64 {
        self.stem_length
    }

    /// Sets the horizontal run length of the slanted leader stem in logical pixels (`0.0..=120.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidRange`] if `length` is non-finite or
    /// outside `0.0..=120.0`, leaving state unchanged.
    pub fn try_set_stem_length(&mut self, length: f64) -> Result<(), OverlayError> {
        if !length.is_finite() || !(0.0..=MAX_STEM_LENGTH).contains(&length) {
            return Err(OverlayError::InvalidRange {
                field: "extremes.stem_length",
                value: length as f32,
                min: 0.0,
                max: MAX_STEM_LENGTH as f32,
            });
        }
        self.stem_length = length;
        Ok(())
    }

    /// Returns the stroke width of the slanted leader stem in logical pixels.
    #[must_use]
    pub fn stem_width(&self) -> f32 {
        self.stem_width
    }

    /// Sets the stroke width of the slanted leader stem in logical pixels (`0.0 < width <= 16.0`).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `width` is non-positive, non-finite, or
    /// exceeds `16.0`, leaving state unchanged.
    pub fn try_set_stem_width(&mut self, width: f32) -> Result<(), OverlayError> {
        validate_positive("extremes.stem_width", width)?;
        validate_range("extremes.stem_width", width, 0.0, MAX_STEM_WIDTH)?;
        self.stem_width = width;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct VisibleExtreme {
    view_index: usize,
    value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ExtremeLayout {
    stem_x0: f64,
    stem_y0: f64,
    stem_x1: f64,
    stem_y1: f64,
    text_x: f64,
    text_y: f64,
}

/// Returns `(line_h, tip_offset_y, total_clearance)` for a slanted extreme
/// callout. Shared by both layout painting and `autoscale_margins`.
fn extreme_vertical_metrics(stem_len: f64, font_size: f32) -> (f64, f64, f64) {
    let line_h = f64::from(font_size * 1.25);
    let base_rise = if stem_len > 0.0 {
        (stem_len * 0.5).clamp(MIN_STEM_RISE, MAX_STEM_RISE)
    } else {
        0.0
    };
    let tip_offset_y = (STEM_START_GAP + base_rise).max(STEM_START_GAP + line_h * 0.5);
    let total_clearance = tip_offset_y + line_h * 0.5 + EDGE_PAD;
    (line_h, tip_offset_y, total_clearance)
}

fn find_visible_extremes(
    ctx: &PrimitivePaintContext<'_>,
) -> (Option<VisibleExtreme>, Option<VisibleExtreme>) {
    let visible = ctx.visible_range();
    if visible.is_empty() {
        return (None, None);
    }
    let model = ctx.model();
    let mut high: Option<VisibleExtreme> = None;
    let mut low: Option<VisibleExtreme> = None;
    let mut consider_high = |view_index: usize, value: f64| {
        if value.is_finite() && high.is_none_or(|cur| value > cur.value) {
            high = Some(VisibleExtreme { view_index, value });
        }
    };
    let mut consider_low = |view_index: usize, value: f64| {
        if value.is_finite() && low.is_none_or(|cur| value < cur.value) {
            low = Some(VisibleExtreme { view_index, value });
        }
    };

    if ctx.pane().is_some_and(PaneId::is_main) {
        if !ctx.is_main_series_visible() {
            return (None, None);
        }
        match ctx.main_series_style() {
            MainSeriesStyle::Candlestick
            | MainSeriesStyle::HollowCandlestick
            | MainSeriesStyle::OhlcBar
                if !model.is_scalar_main() =>
            {
                for view_index in visible {
                    if let Some(bar) = model.view_bar(view_index) {
                        consider_high(view_index, bar.high);
                        consider_low(view_index, bar.low);
                    }
                }
            }
            _ => {
                for view_index in visible {
                    let val = if let Some(series) = model.main_series() {
                        model
                            .view_source_index(view_index)
                            .and_then(|src| series.values().get(src).copied().flatten())
                    } else {
                        model.view_bar(view_index).map(|b| b.close)
                    };
                    if let Some(v) = val {
                        consider_high(view_index, v);
                        consider_low(view_index, v);
                    }
                }
            }
        }
    } else {
        for series in ctx.pane_series() {
            if !series.visible {
                continue;
            }
            for view_index in visible.clone() {
                if let Some(v) = series.value_at(model, view_index) {
                    consider_high(view_index, v);
                    consider_low(view_index, v);
                }
            }
        }
    }
    (high, low)
}

#[allow(clippy::too_many_arguments)]
fn layout_extreme_marker(
    anchor_x: f64,
    anchor_y: f64,
    direction: f64,
    stem_len: f64,
    tip_offset_y: f64,
    text_w: f64,
    line_h: f64,
    plot: Bounds<Pixels>,
) -> ExtremeLayout {
    let x0 = f32::from(plot.origin.x) as f64;
    let y0 = f32::from(plot.origin.y) as f64;
    let x1 = x0 + f32::from(plot.size.width) as f64;
    let y1 = y0 + f32::from(plot.size.height) as f64;

    let gap = if stem_len > 0.0 { LABEL_GAP } else { 4.0 };
    let fits_right = anchor_x + stem_len + gap + text_w <= x1 - EDGE_PAD;
    let (raw_x0, raw_x1, raw_text_x) = if fits_right {
        (anchor_x, anchor_x + stem_len, anchor_x + stem_len + gap)
    } else {
        (
            anchor_x,
            anchor_x - stem_len,
            anchor_x - stem_len - gap - text_w,
        )
    };
    let raw_start_y = anchor_y + direction * STEM_START_GAP;
    let raw_tip_y = anchor_y + direction * tip_offset_y;
    let raw_text_y = raw_tip_y - line_h * 0.5;
    let max_text_x = (x1 - EDGE_PAD - text_w).max(x0 + EDGE_PAD);
    let max_text_y = (y1 - EDGE_PAD - line_h).max(y0 + EDGE_PAD);
    let text_y = raw_text_y.clamp(y0 + EDGE_PAD, max_text_y);
    ExtremeLayout {
        stem_x0: raw_x0.clamp(x0, x1),
        stem_y0: raw_start_y.clamp(y0, y1),
        stem_x1: raw_x1.clamp(x0, x1),
        stem_y1: (text_y + line_h * 0.5).clamp(y0, y1),
        text_x: raw_text_x.clamp(x0 + EDGE_PAD, max_text_x),
        text_y,
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_extreme_marker(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    extreme: VisibleExtreme,
    direction: f64,
    color: Hsla,
    font_size: f32,
    stem_len: f64,
    stem_width: f32,
) {
    let plot = ctx.plot_bounds();
    let y0 = f32::from(plot.origin.y) as f64;
    let y1 = y0 + f32::from(plot.size.height) as f64;
    let (Some(anchor_x), Some(anchor_y)) = (
        ctx.index_to_x(extreme.view_index),
        ctx.value_to_y(extreme.value),
    ) else {
        return;
    };
    if anchor_y < y0 - 1.0 || anchor_y > y1 + 1.0 {
        return;
    }
    let label = ctx.format_value(extreme.value);
    let shaped = ctx.shape_text(window, &label, font_size, color, FontWeight::MEDIUM);
    let text_w = f32::from(shaped.width) as f64;
    let (line_h, tip_offset_y, _) = extreme_vertical_metrics(stem_len, font_size);
    let layout = layout_extreme_marker(
        anchor_x,
        anchor_y,
        direction,
        stem_len,
        tip_offset_y,
        text_w,
        line_h,
        plot,
    );
    if stem_len > 0.0
        && (layout.stem_x1 - layout.stem_x0).hypot(layout.stem_y1 - layout.stem_y0) > 0.5
    {
        crate::stroke::paint_segment(
            window,
            layout.stem_x0,
            layout.stem_y0,
            layout.stem_x1,
            layout.stem_y1,
            stem_width.max(ctx.hairline() as f32),
            LinePattern::Solid,
            color,
            plot,
        );
    }
    let _ = shaped.paint(
        point(px(layout.text_x as f32), px(layout.text_y as f32)),
        px(line_h as f32),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn main_style_discriminant(style: MainSeriesStyle) -> u8 {
    match style {
        MainSeriesStyle::Candlestick => 0,
        MainSeriesStyle::HollowCandlestick => 1,
        MainSeriesStyle::OhlcBar => 2,
        MainSeriesStyle::Scalar(_) => 3,
        _ => 4,
    }
}

impl ExtremesPrimitive {
    fn visible_extremes_cached(
        &self,
        ctx: &PrimitivePaintContext<'_>,
    ) -> (Option<VisibleExtreme>, Option<VisibleExtreme>) {
        // Non-main panes read external `SeriesFrame` slices that do not carry a
        // mutation revision, so bypass caching there to avoid stale extremes.
        if !ctx.pane().is_some_and(PaneId::is_main) {
            #[cfg(test)]
            self.scan_count.set(self.scan_count.get() + 1);
            return find_visible_extremes(ctx);
        }
        let model = ctx.model();
        let store = model.store();
        let visible = ctx.visible_range();
        let (first_ts, last_ts) = if visible.is_empty() {
            (None, None)
        } else {
            (
                model.view_timestamp(visible.start),
                model.view_timestamp(visible.end - 1),
            )
        };
        let key = ExtremesCacheKey {
            store_id: store.id(),
            generation: store.generation(),
            revision: store.revision(),
            view_revision: model.view_revision(),
            view_len: model.view_len(),
            visible_start: visible.start,
            visible_end: visible.end,
            first_ts,
            last_ts,
            is_scalar_main: model.is_scalar_main(),
            main_series_revision: model.main_series().map(ValueSeries::revision),
            main_style_discriminant: main_style_discriminant(ctx.main_series_style()),
            main_series_visible: ctx.is_main_series_visible(),
        };
        {
            let cache = self.cached_extremes.borrow();
            if cache.key == Some(key) {
                return (cache.high, cache.low);
            }
        }
        #[cfg(test)]
        self.scan_count.set(self.scan_count.get() + 1);
        let (high, low) = find_visible_extremes(ctx);
        let mut cache = self.cached_extremes.borrow_mut();
        cache.key = Some(key);
        cache.high = high;
        cache.low = low;
        (high, low)
    }
}

impl Primitive for ExtremesPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn autoscale_margins(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        let _ = model;
        if !self.visible || (!self.show_high && !self.show_low) || visible_range.is_empty() {
            return (0.0, 0.0);
        }
        let font_size = self
            .font_size
            .unwrap_or_else(|| (style.label_font_size - 1.0).max(9.0));
        let clearance = extreme_vertical_metrics(self.stem_length, font_size)
            .2
            .ceil()
            + 1.0;
        let high_c = if self.show_high { clearance } else { 0.0 };
        let low_c = if self.show_low { clearance } else { 0.0 };
        if inverted {
            (low_c, high_c)
        } else {
            (high_c, low_c)
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible || (!self.show_high && !self.show_low) {
            return;
        }
        let (high, low) = self.visible_extremes_cached(ctx);
        let default_color = ctx.palette().text;
        let font_size = self
            .font_size
            .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0));
        let inverted = ctx.is_value_scale_inverted();
        let high_dir = if inverted { 1.0 } else { -1.0 };
        let low_dir = -high_dir;
        if self.show_high
            && let Some(ext) = high
        {
            let color = self
                .high_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(default_color);
            paint_extreme_marker(
                ctx,
                window,
                cx,
                ext,
                high_dir,
                color,
                font_size,
                self.stem_length,
                self.stem_width,
            );
        }
        if self.show_low
            && let Some(ext) = low
        {
            let color = self
                .low_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(default_color);
            paint_extreme_marker(
                ctx,
                window,
                cx,
                ext,
                low_dir,
                color,
                font_size,
                self.stem_length,
                self.stem_width,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    #[test]
    fn extremes_validation_and_auto_flip_geometry() {
        assert_eq!(
            ExtremesPrimitive::try_new(PaneId::named("  ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "  ".to_owned(),
            }
        );
        let mut ext = ExtremesPrimitive::new();
        assert!(ext.is_visible() && ext.shows_high() && ext.shows_low());
        assert!(ext.try_set_font_size(Some(0.0)).is_err());
        assert!(ext.try_set_font_size(Some(96.0)).is_err());
        ext.try_set_font_size(Some(11.0)).unwrap();
        assert_eq!(ext.font_size(), Some(11.0));
        assert!(ext.try_set_stem_length(-1.0).is_err());
        assert!(ext.try_set_stem_length(f64::NAN).is_err());
        ext.try_set_stem_length(20.0).unwrap();
        assert_eq!(ext.stem_length(), 20.0);

        let plot = Bounds::new(point(px(10.0), px(20.0)), size(px(200.0), px(100.0)));
        let (line_h, tip_offset_y, total_clearance) = extreme_vertical_metrics(14.0, 11.0);
        assert!(total_clearance > tip_offset_y + line_h * 0.5);

        // High marker slants upward strictly above anchor_y when fitting right.
        let high_right =
            layout_extreme_marker(40.0, 60.0, -1.0, 14.0, tip_offset_y, 40.0, line_h, plot);
        assert_eq!(high_right.stem_x0, 40.0);
        assert!(high_right.stem_x1 > high_right.stem_x0);
        assert!(high_right.stem_y1 < high_right.stem_y0);
        assert!(high_right.stem_y0 < 60.0);
        assert!(high_right.text_x >= high_right.stem_x1);
        assert!(high_right.text_y + line_h < 60.0);

        // Low marker slants downward strictly below anchor_y.
        let low_right =
            layout_extreme_marker(40.0, 60.0, 1.0, 14.0, tip_offset_y, 40.0, line_h, plot);
        assert_eq!(low_right.stem_x0, 40.0);
        assert!(low_right.stem_x1 > low_right.stem_x0);
        assert!(low_right.stem_y1 > low_right.stem_y0);
        assert!(low_right.stem_y0 > 60.0);
        assert!(low_right.text_y > 60.0);

        // Auto-flip left keeps oriented diagonal (stem_x0 == anchor, stem_x1 < stem_x0)
        // and still slants outward in direction.
        let high_left =
            layout_extreme_marker(195.0, 60.0, -1.0, 14.0, tip_offset_y, 40.0, line_h, plot);
        assert_eq!(high_left.stem_x0, 195.0);
        assert!(high_left.stem_x1 < high_left.stem_x0);
        assert!(high_left.stem_y1 < high_left.stem_y0);
        assert!(high_left.text_x + 40.0 <= 210.0);

        // Edge clamping keeps text inside plot bounds and attaches stem tip to label center.
        let clamped_top =
            layout_extreme_marker(195.0, 21.0, -1.0, 14.0, tip_offset_y, 40.0, line_h, plot);
        assert!(clamped_top.text_y >= 22.0);
        assert!(clamped_top.text_y + line_h <= 118.0);
        assert!((clamped_top.stem_y1 - (clamped_top.text_y + line_h * 0.5)).abs() < 1e-9);

        // Zero stem length still clears anchor_y vertically.
        let (_, zero_tip, _) = extreme_vertical_metrics(0.0, 11.0);
        let zero_high = layout_extreme_marker(40.0, 60.0, -1.0, 0.0, zero_tip, 40.0, line_h, plot);
        assert!(zero_high.text_y + line_h < 60.0);
        let zero_low = layout_extreme_marker(40.0, 60.0, 1.0, 0.0, zero_tip, 40.0, line_h, plot);
        assert!(zero_low.text_y > 60.0);
    }

    #[test]
    fn extremes_autoscale_margins_respect_flags_visibility_and_inversion() {
        let model = ChartModel::default();
        let style = ChartStyle::dark();
        let mut ext = ExtremesPrimitive::new();
        let expected =
            extreme_vertical_metrics(DEFAULT_STEM_LENGTH, (style.label_font_size - 1.0).max(9.0))
                .2
                .ceil()
                + 1.0;

        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, false),
            (expected, expected)
        );
        assert_eq!(
            ext.autoscale_margins(&model, 0..0, &style, false),
            (0.0, 0.0)
        );

        ext.set_show_low(false);
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, false),
            (expected, 0.0)
        );
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, true),
            (0.0, expected)
        );

        ext.set_show_low(true);
        ext.set_show_high(false);
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, false),
            (0.0, expected)
        );
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, true),
            (expected, 0.0)
        );

        ext.set_visible(false);
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, false),
            (0.0, 0.0)
        );
    }

    #[gpui_kit::test]
    fn extremes_uses_bar_high_low_for_hollow_candlestick(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Context, IntoElement, Render, Styled as _, canvas};
        use gpui_klinechart::core::{Bar, ValueScale, ValueScaleMode};
        use gpui_klinechart::{
            ChartFrame, MainSeriesStyle, PaneAxis, PrimitiveFrame, paint_chart_frame,
        };
        use std::cell::RefCell;
        use std::rc::Rc;

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[
                Bar::new(1_000, 100.0, 125.0, 80.0, 105.0, 10.0).unwrap(),
                Bar::new(2_000, 105.0, 112.0, 98.0, 108.0, 12.0).unwrap(),
            ])
            .unwrap();
        let captured = Rc::new(RefCell::new(None));
        let cap_probe = captured.clone();

        type ExtremesCapture = Rc<RefCell<Option<(Option<f64>, Option<f64>)>>>;
        struct Probe(ExtremesCapture);
        impl Primitive for Probe {
            fn scope(&self) -> PrimitiveScope {
                PrimitiveScope::Pane(PaneId::Main)
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut App,
            ) {
                let (hi, lo) = find_visible_extremes(ctx);
                *self.0.borrow_mut() = Some((hi.map(|v| v.value), lo.map(|v| v.value)));
            }
        }

        struct Host {
            model: ChartModel,
            probe: Rc<Probe>,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let model = self.model.clone();
                let probe = self.probe.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let scale = ValueScale::new(ValueScaleMode::Linear, 70.0, 130.0).unwrap();
                        let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                        let style = ChartStyle::dark();
                        let scope = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frame = PrimitiveFrame::new(&scope, probe.as_ref());
                        let frame = ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                            .with_main_series_style(MainSeriesStyle::HollowCandlestick)
                            .with_primitives(std::slice::from_ref(&prim_frame));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full()
            }
        }

        let probe = Rc::new(Probe(cap_probe));
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                model,
                probe,
            })
            .into();
        win.update(cx, |_, window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.render_frame(cx);
        })
        .unwrap();

        assert_eq!(*captured.borrow(), Some((Some(125.0), Some(80.0))));
    }

    #[gpui_kit::test]
    fn extremes_caches_visible_scan_and_invalidates_on_data_view_or_style_change(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, IntoElement, Render, Styled as _, canvas};
        use gpui_klinechart::core::{Bar, ValueScale, ValueScaleMode};
        use gpui_klinechart::{
            ChartFrame, MainSeriesStyle, PaneAxis, PrimitiveFrame, SeriesStyle, paint_chart_frame,
        };
        use std::rc::Rc;

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[
                Bar::new(1_000, 100.0, 120.0, 90.0, 105.0, 10.0).unwrap(),
                Bar::new(2_000, 105.0, 115.0, 95.0, 110.0, 10.0).unwrap(),
            ])
            .unwrap();
        let state = Rc::new(RefCell::new((model, MainSeriesStyle::Candlestick)));
        let ext = Rc::new(ExtremesPrimitive::new());
        assert!(!ext.is_hit_testable());

        struct Host {
            state: Rc<RefCell<(ChartModel, MainSeriesStyle)>>,
            ext: Rc<ExtremesPrimitive>,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let state = self.state.clone();
                let ext = self.ext.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let guard = state.borrow();
                        let scale = ValueScale::new(ValueScaleMode::Linear, 80.0, 150.0).unwrap();
                        let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                        let style = ChartStyle::dark();
                        let scope = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frame = PrimitiveFrame::new(&scope, ext.as_ref());
                        let frame = ChartFrame::new(&guard.0, std::slice::from_ref(&axis), &style)
                            .with_main_series_style(guard.1)
                            .with_primitives(std::slice::from_ref(&prim_frame));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full()
            }
        }

        let w_state = state.clone();
        let w_ext = ext.clone();
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                state: w_state,
                ext: w_ext,
            })
            .into();

        // First paint scans once.
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(ext.scan_count.get(), 1);

        // Repeated frame (e.g. hover move) reuses cached extremes without rescanning.
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(ext.scan_count.get(), 1);

        // Tail bar upsert invalidates cache via revision.
        state
            .borrow_mut()
            .0
            .store_mut()
            .try_upsert_last(Bar::new(2_000, 105.0, 140.0, 95.0, 130.0, 15.0).unwrap())
            .unwrap();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(ext.scan_count.get(), 2);
        assert_eq!(
            ext.cached_extremes.borrow().high.map(|v| v.value),
            Some(140.0)
        );

        // Switching main series style invalidates cache.
        state.borrow_mut().1 =
            MainSeriesStyle::Scalar(SeriesStyle::Line(gpui_klinechart::LineStyle::default()));
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(ext.scan_count.get(), 3);
        assert_eq!(
            ext.cached_extremes.borrow().high.map(|v| v.value),
            Some(130.0)
        );

        // Changing view time ranges invalidates cache.
        state
            .borrow_mut()
            .0
            .try_set_view_time_ranges(&[(1_000, 1_500)])
            .unwrap();
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(ext.scan_count.get(), 4);
        assert_eq!(
            ext.cached_extremes.borrow().high.map(|v| v.value),
            Some(105.0)
        );
    }
}
