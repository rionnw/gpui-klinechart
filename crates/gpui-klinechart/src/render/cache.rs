use std::cell::{Cell, RefCell};
use std::fmt;

use gpui_kit::{Bounds, FontWeight, Hsla, Pixels, ShapedLine, Window};

use crate::layout::PaneRect;
pub(crate) use crate::primitive::RenderPalette;
use crate::primitive::color_to_hsla as to_hsla;
use crate::style::{ChartStyle, MainSeriesStyle, SeriesStyle};

use super::context::{ResolvedExtraScale, ResolvedPane, SeriesSource};
use super::text::TextShapeCache;
use super::time_axis::TimeTickScratch;
use crate::runtime::axis_tags::ValueAxisTagScratch;

/// Opaque reusable render cache for stateless [`crate::ChartFrame`] painting
/// and [`crate::KLineChart`] rendering.
///
/// Retains shaped-text glyphs, cached stateless value-axis widths, and a
/// lazily allocated style-revision color/scratch buffer so repeated frames
/// avoid re-measuring unchanged text or reallocating scratch vectors. Hosts
/// that only call [`Self::shape_text`] (such as companion charts) pay zero
/// `RenderCache` / time-tick buffer allocation cost.
pub struct ChartRenderCache {
    render: RefCell<Option<Box<RenderCache>>>,
    text: RefCell<TextShapeCache>,
    frame_right_axis_width: Cell<Option<(u64, f64)>>,
    frame_left_axis_width: Cell<Option<(u64, f64)>>,
}

impl ChartRenderCache {
    /// Creates an empty cache with lazy internal buffer allocation.
    #[must_use]
    pub fn new() -> Self {
        Self {
            render: RefCell::new(None),
            text: RefCell::new(TextShapeCache::new()),
            frame_right_axis_width: Cell::new(None),
            frame_left_axis_width: Cell::new(None),
        }
    }

    /// Clears all cached style colors, scratch buffers, shaped-text entries,
    /// and measured stateless value-axis widths.
    pub fn clear(&self) {
        self.render.borrow_mut().take();
        self.text.borrow_mut().clear();
        self.frame_right_axis_width.set(None);
        self.frame_left_axis_width.set(None);
    }

    /// Shapes `text` through this cache's bounded two-generation glyph cache.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_text(
        &self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> ShapedLine {
        self.text.borrow_mut().shape(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        )
    }

    pub(crate) fn render_slot(&self) -> &RefCell<Option<Box<RenderCache>>> {
        &self.render
    }

    pub(crate) fn text_cache(&self) -> &RefCell<TextShapeCache> {
        &self.text
    }

    pub(crate) fn frame_right_axis_width(&self) -> &Cell<Option<(u64, f64)>> {
        &self.frame_right_axis_width
    }

    pub(crate) fn frame_left_axis_width(&self) -> &Cell<Option<(u64, f64)>> {
        &self.frame_left_axis_width
    }

    #[cfg(test)]
    pub(crate) fn has_render_cache(&self) -> bool {
        self.render.borrow().is_some()
    }

    #[cfg(test)]
    pub(crate) fn text_cache_len(&self) -> usize {
        self.text.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn text_cache_hits(&self) -> usize {
        self.text.borrow().hits()
    }

    #[cfg(test)]
    pub(crate) fn text_cache_misses(&self) -> usize {
        self.text.borrow().misses()
    }

    #[cfg(test)]
    pub(crate) fn cached_frame_right_axis_width(&self) -> Option<(u64, f64)> {
        self.frame_right_axis_width.get()
    }

    #[cfg(test)]
    pub(crate) fn cached_frame_left_axis_width(&self) -> Option<(u64, f64)> {
        self.frame_left_axis_width.get()
    }

    #[cfg(test)]
    pub(crate) fn time_tick_cache_stats(&self) -> (u64, u64) {
        let guard = self.render.borrow();
        let inner = guard.as_deref().expect("render cache initialized");
        (
            inner.time_ticks_scratch.cache_misses,
            inner.time_ticks_scratch.cache_hits,
        )
    }
}

impl Default for ChartRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ChartRenderCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has_render = self.render.try_borrow().map_or(true, |r| r.is_some());
        f.debug_struct("ChartRenderCache")
            .field("has_render_cache", &has_render)
            .field("frame_right_axis_width", &self.frame_right_axis_width.get())
            .field("frame_left_axis_width", &self.frame_left_axis_width.get())
            .finish_non_exhaustive()
    }
}

/// Pre-resolved static `Hsla` colors for one series (external or main scalar).
///
/// Per-point overrides (`point_colors`) are intentionally NOT cached here so
/// bulk point-color updates stay O(visible bars) instead of triggering an
/// O(total points) rebuild.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ResolvedSeriesColors {
    Line(Hsla, Hsla),
    Area {
        top: Hsla,
        bottom: Hsla,
        line: Hsla,
        point: Hsla,
    },
    Baseline {
        top_line: Hsla,
        top_fill1: Hsla,
        top_fill2: Hsla,
        bottom_line: Hsla,
        bottom_fill1: Hsla,
        bottom_fill2: Hsla,
    },
    Histogram(Hsla, Hsla, Hsla),
}

impl ResolvedSeriesColors {
    pub(super) fn from_style(style: SeriesStyle) -> Self {
        match style {
            SeriesStyle::Line(line) => {
                Self::Line(to_hsla(line.color), to_hsla(line.resolved_point_color()))
            }
            SeriesStyle::Area(area) => Self::Area {
                top: to_hsla(area.top_color),
                bottom: to_hsla(area.bottom_color),
                line: to_hsla(area.line.color),
                point: to_hsla(area.line.resolved_point_color()),
            },
            SeriesStyle::Baseline(base) => Self::Baseline {
                top_line: to_hsla(base.top_line_color),
                top_fill1: to_hsla(base.top_fill_color1),
                top_fill2: to_hsla(base.top_fill_color2),
                bottom_line: to_hsla(base.bottom_line_color),
                bottom_fill1: to_hsla(base.bottom_fill_color1),
                bottom_fill2: to_hsla(base.bottom_fill_color2),
            },
            SeriesStyle::Histogram(hist) => Self::Histogram(
                to_hsla(hist.positive_color),
                to_hsla(hist.negative_color),
                to_hsla(hist.neutral_color),
            ),
        }
    }
}

/// Style-revision keyed render cache and reusable frame scratch buffers owned
/// by the chart component shell.
#[derive(Default)]
pub(crate) struct RenderCache {
    pub(super) style_revision: Option<u64>,
    pub(super) palette: Option<RenderPalette>,
    pub(super) up_wick: Hsla,
    pub(super) down_wick: Hsla,
    pub(super) up_border: Option<Hsla>,
    pub(super) down_border: Option<Hsla>,
    pub(super) pane_separator_color: Hsla,
    pub(super) flat_candle: Option<Hsla>,
    pub(super) crosshair_color: Hsla,
    pub(super) crosshair_label_background: Hsla,
    pub(super) crosshair_label_text: Hsla,
    pub(super) last_price_line_color: Option<Hsla>,
    pub(super) main_series_colors: Option<ResolvedSeriesColors>,
    pub(super) series_colors: Vec<ResolvedSeriesColors>,
    pub(super) rects_scratch: Vec<PaneRect>,
    pub(super) resolved_panes_scratch: Vec<ResolvedPane>,
    pub(super) resolved_extra_scales_scratch: Vec<ResolvedExtraScale>,
    pub(super) pane_bounds_scratch: Vec<Bounds<Pixels>>,
    pub(super) value_ticks_scratch: Vec<f64>,
    pub(super) axis_tags_scratch: ValueAxisTagScratch,
    pub(super) label_scratch: String,
    #[cfg(test)]
    pub(crate) time_ticks_scratch: TimeTickScratch,
    #[cfg(not(test))]
    pub(super) time_ticks_scratch: TimeTickScratch,
}

impl RenderCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(super) fn sync(
        &mut self,
        style_revision: u64,
        style: &ChartStyle,
        main_series_style: MainSeriesStyle,
        external_series: SeriesSource<'_>,
    ) {
        let next_main_colors = match main_series_style {
            MainSeriesStyle::Scalar(s) => Some(ResolvedSeriesColors::from_style(s)),
            MainSeriesStyle::Candlestick
            | MainSeriesStyle::HollowCandlestick
            | MainSeriesStyle::OhlcBar => None,
        };
        if self.style_revision == Some(style_revision)
            && self.palette.is_some()
            && self.main_series_colors == next_main_colors
            && self.series_colors.len() == external_series.len()
        {
            return;
        }
        let palette = RenderPalette::from_style(style);
        self.up_wick = style.up_wick.map(to_hsla).unwrap_or(palette.up_candle);
        self.down_wick = style.down_wick.map(to_hsla).unwrap_or(palette.down_candle);
        self.up_border = style.up_border.map(to_hsla);
        self.down_border = style.down_border.map(to_hsla);
        self.pane_separator_color = style
            .pane_separator_color
            .map(to_hsla)
            .unwrap_or(palette.border);
        self.flat_candle = style.flat_candle.map(to_hsla);
        self.crosshair_color = to_hsla(
            style
                .crosshair_color
                .unwrap_or_else(|| style.muted_text.with_alpha(160)),
        );
        self.crosshair_label_background = style
            .crosshair_label_background
            .map(to_hsla)
            .unwrap_or(palette.border);
        self.crosshair_label_text = style
            .crosshair_label_text
            .map(to_hsla)
            .unwrap_or(palette.text);
        self.last_price_line_color = style.last_price_line_color.map(to_hsla);
        self.palette = Some(palette);
        self.style_revision = Some(style_revision);
        self.main_series_colors = next_main_colors;
        self.series_colors.clear();
        let len = external_series.len();
        self.series_colors.reserve(len);
        for index in 0..len {
            if let Some(series_style) = external_series.style_at(index) {
                self.series_colors
                    .push(ResolvedSeriesColors::from_style(series_style));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RenderCache;
    use crate::render::context::SeriesSource;
    use crate::style::ChartStyle;

    #[test]
    fn render_cache_rebuilds_colors_only_when_revision_changes() {
        use super::ResolvedSeriesColors;
        use crate::style::{AreaStyle, BaselineStyle, MainSeriesStyle, SeriesStyle};

        let mut cache = RenderCache::new();
        let dark = ChartStyle::dark();
        let empty = SeriesSource::Frame(&[]);
        cache.sync(0, &dark, MainSeriesStyle::Candlestick, empty);
        let dark_palette = cache.palette.unwrap();
        assert!(cache.main_series_colors.is_none());
        cache.sync(0, &dark, MainSeriesStyle::Candlestick, empty);
        assert_eq!(cache.palette.unwrap(), dark_palette);

        let area = MainSeriesStyle::Scalar(SeriesStyle::Area(AreaStyle::default()));
        cache.sync(0, &dark, area, empty);
        assert!(matches!(
            cache.main_series_colors,
            Some(ResolvedSeriesColors::Area { .. })
        ));

        let baseline = MainSeriesStyle::Scalar(SeriesStyle::Baseline(BaselineStyle::default()));
        cache.sync(0, &dark, baseline, empty);
        assert!(matches!(
            cache.main_series_colors,
            Some(ResolvedSeriesColors::Baseline { .. })
        ));

        let light = ChartStyle::light();
        cache.sync(1, &light, MainSeriesStyle::Candlestick, empty);
        assert_ne!(cache.palette.unwrap(), dark_palette);
        assert!(cache.main_series_colors.is_none());
    }
}
