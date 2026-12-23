use std::cell::RefCell;

use gpui_kit::{Bounds, FontWeight, Hsla, Pixels, Point, ShapedLine, Window};
use gpui_klinechart_core::{
    ChartModel, TimeProjection, ValueConstraint, ValueProjection, ValueScaleMode,
};

use crate::layout::PaneRect;
use crate::pane::{PaneAxis, PaneId, ValueScaleId};
pub use crate::primitive::SeriesFrame;
use crate::primitive::{Primitive, PrimitiveLayer, PrimitiveScope, RenderPalette, SeriesList};
use crate::runtime::crosshair::ResolvedCrosshair;
use crate::runtime::overlay::PrimitiveEntry;
use crate::runtime::series::ExternalSeriesEntry;
use crate::style::{BarColorOverride, ChartStyle, Color, MainSeriesStyle, SeriesStyle};

use super::cache::ResolvedSeriesColors;
use super::text::{TextShapeCache, shape_line_uncached};

pub(super) use crate::primitive::color_to_hsla as to_hsla;

/// Unified read-only scalar value access shared by pure scalar main series
/// (`Direct`), OHLC closes (`Dense`), and timestamp-aligned external
/// `ValueSeries` (`Aligned`).
#[derive(Clone, Copy)]
pub(super) enum ScalarSlice<'a> {
    Direct(&'a [Option<f64>]),
    Dense(&'a [f64]),
    Aligned {
        values: &'a [Option<f64>],
        index_map: &'a [Option<usize>],
    },
}

impl ScalarSlice<'_> {
    #[inline]
    pub(super) fn get_with_series_index(self, source_index: usize) -> Option<(usize, f64)> {
        match self {
            Self::Direct(values) => values
                .get(source_index)
                .copied()
                .flatten()
                .map(|value| (source_index, value)),
            Self::Dense(values) => values
                .get(source_index)
                .copied()
                .map(|value| (source_index, value)),
            Self::Aligned { values, index_map } => {
                let series_index = index_map.get(source_index).copied().flatten()?;
                let value = values.get(series_index).copied().flatten()?;
                Some((series_index, value))
            }
        }
    }

    #[inline]
    pub(super) fn get(self, source_index: usize) -> Option<f64> {
        self.get_with_series_index(source_index).map(|(_, v)| v)
    }
}

/// Borrowed read-only descriptor of one [`Primitive`] for stateless
/// [`crate::ChartFrame`] painting.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct PrimitiveFrame<'a> {
    /// Mounting scope (`FullStack` or `Pane(...)`).
    pub scope: &'a PrimitiveScope,
    /// Borrowed primitive implementation.
    pub primitive: &'a dyn Primitive,
}

impl<'a> PrimitiveFrame<'a> {
    /// Constructs a [`PrimitiveFrame`] from a mounting scope and primitive reference.
    #[must_use]
    pub const fn new(scope: &'a PrimitiveScope, primitive: &'a dyn Primitive) -> Self {
        Self { scope, primitive }
    }
}

/// Precomputed projection and tick metadata for one secondary (`Left` or
/// `Overlay`) scale in the current paint pass.
#[derive(Clone, Copy)]
pub(super) struct ResolvedExtraScale {
    pub(super) projection: Option<ValueProjection>,
    pub(super) proj_h: f64,
    pub(super) bottom_inset: f64,
    pub(super) value_step: f64,
}

/// Precomputed per-pane geometry, projection, and formatting metadata for one
/// paint pass. Eliminates repeated projection/step calculation and eliminates
/// all `if pane == 0` branches across renderers.
#[derive(Clone, Copy)]
pub(super) struct ResolvedPane {
    pub(super) rect: PaneRect,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) axis_bounds: Bounds<Pixels>,
    pub(super) left_axis_bounds: Option<Bounds<Pixels>>,
    pub(super) projection: Option<ValueProjection>,
    pub(super) proj_h: f64,
    pub(super) bottom_inset: f64,
    pub(super) scale_mode: ValueScaleMode,
    pub(super) scale_base: f64,
    pub(super) value_step: f64,
    pub(super) non_negative: bool,
    pub(super) is_primary: bool,
    pub(super) extra_scale_start: usize,
}

/// Zero-allocation borrowed view of external series shared between
/// `paint_runtime` and stateless `paint_chart_frame`.
#[derive(Clone, Copy)]
pub(super) enum SeriesSource<'a> {
    Runtime(&'a [ExternalSeriesEntry]),
    Frame(&'a [SeriesFrame<'a>]),
}

impl<'a> SeriesSource<'a> {
    pub(super) fn len(self) -> usize {
        match self {
            Self::Runtime(entries) => entries.len(),
            Self::Frame(frames) => frames.len(),
        }
    }

    pub(super) fn style_at(self, index: usize) -> Option<SeriesStyle> {
        match self {
            Self::Runtime(entries) => entries.get(index).map(|e| e.style),
            Self::Frame(frames) => frames.get(index).map(|f| f.style),
        }
    }

    pub(super) fn for_each_in_pane(
        self,
        pane_slot: usize,
        panes: &[PaneAxis],
        mut visit: impl FnMut(
            usize,
            &'a ValueScaleId,
            ValueConstraint,
            ScalarSlice<'a>,
            SeriesStyle,
            &'a [Option<Color>],
        ),
    ) {
        match self {
            Self::Runtime(entries) => {
                for (index, entry) in entries.iter().enumerate() {
                    if !entry.visible || entry.pane_slot != pane_slot {
                        continue;
                    }
                    let slice = ScalarSlice::Aligned {
                        values: entry.series.values(),
                        index_map: &entry.index_map,
                    };
                    visit(
                        index,
                        &entry.value_scale,
                        entry.series.constraint(),
                        slice,
                        entry.style,
                        &entry.point_colors,
                    );
                }
            }
            Self::Frame(frames) => {
                for (index, frame) in frames.iter().enumerate() {
                    if !frame.visible {
                        continue;
                    }
                    let slot = resolve_pane_slot(frame.pane, panes);
                    if slot != Some(pane_slot) {
                        continue;
                    }
                    let slice = ScalarSlice::Aligned {
                        values: frame.values,
                        index_map: frame.index_map,
                    };
                    visit(
                        index,
                        frame.value_scale,
                        frame.constraint,
                        slice,
                        frame.style,
                        frame.point_colors,
                    );
                }
            }
        }
    }
}

/// Zero-allocation borrowed view of primitives shared between `paint_runtime`
/// and stateless `paint_chart_frame`.
#[derive(Clone, Copy)]
pub(super) enum PrimitiveSource<'a> {
    Runtime(&'a [PrimitiveEntry]),
    Frame(&'a [PrimitiveFrame<'a>]),
}

impl<'a> PrimitiveSource<'a> {
    pub(super) fn is_empty(self) -> bool {
        match self {
            Self::Runtime(entries) => entries.is_empty(),
            Self::Frame(frames) => frames.is_empty(),
        }
    }

    pub(super) fn for_each_fullstack(self, mut visit: impl FnMut(&'a dyn Primitive)) {
        match self {
            Self::Runtime(entries) => {
                for entry in entries {
                    if entry.visible && entry.scope == PrimitiveScope::FullStack {
                        visit(entry.primitive.as_ref());
                    }
                }
            }
            Self::Frame(frames) => {
                for frame in frames {
                    if *frame.scope == PrimitiveScope::FullStack {
                        visit(frame.primitive);
                    }
                }
            }
        }
    }

    pub(super) fn for_each_fullstack_in_layer(
        self,
        layer: PrimitiveLayer,
        mut visit: impl FnMut(&'a dyn Primitive),
    ) {
        match self {
            Self::Runtime(entries) => {
                for entry in entries {
                    if entry.visible
                        && entry.scope == PrimitiveScope::FullStack
                        && entry.layer == layer
                    {
                        visit(entry.primitive.as_ref());
                    }
                }
            }
            Self::Frame(frames) => {
                for frame in frames {
                    if *frame.scope == PrimitiveScope::FullStack && frame.primitive.layer() == layer
                    {
                        visit(frame.primitive);
                    }
                }
            }
        }
    }

    pub(super) fn for_each_in_pane(
        self,
        pane_slot: usize,
        panes: &[PaneAxis],
        mut visit: impl FnMut(&'a dyn Primitive),
    ) {
        match self {
            Self::Runtime(entries) => {
                for entry in entries {
                    if entry.visible
                        && entry.pane_slot == Some(pane_slot)
                        && matches!(entry.scope, PrimitiveScope::Pane(_))
                    {
                        visit(entry.primitive.as_ref());
                    }
                }
            }
            Self::Frame(frames) => {
                for frame in frames {
                    if let PrimitiveScope::Pane(pane) = frame.scope
                        && resolve_pane_slot(pane, panes) == Some(pane_slot)
                    {
                        visit(frame.primitive);
                    }
                }
            }
        }
    }

    pub(super) fn for_each_in_pane_layer(
        self,
        pane_slot: usize,
        panes: &[PaneAxis],
        layer: PrimitiveLayer,
        mut visit: impl FnMut(&'a dyn Primitive),
    ) {
        match self {
            Self::Runtime(entries) => {
                for entry in entries {
                    if entry.visible
                        && entry.pane_slot == Some(pane_slot)
                        && entry.layer == layer
                        && matches!(entry.scope, PrimitiveScope::Pane(_))
                    {
                        visit(entry.primitive.as_ref());
                    }
                }
            }
            Self::Frame(frames) => {
                for frame in frames {
                    if let PrimitiveScope::Pane(pane) = frame.scope
                        && resolve_pane_slot(pane, panes) == Some(pane_slot)
                        && frame.primitive.layer() == layer
                    {
                        visit(frame.primitive);
                    }
                }
            }
        }
    }
}

fn resolve_pane_slot(pane: &PaneId, panes: &[PaneAxis]) -> Option<usize> {
    panes.iter().position(|axis| axis.id == *pane)
}

/// Pixel rectangle reserved for the full vertical plot stack plus its right
/// value axis.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlotLayout {
    pub(super) x0: f64,
    pub(super) plot_x: f64,
    pub(super) plot_y: f64,
    pub(super) plot_w: f64,
    pub(super) plot_right: f64,
    pub(super) left_axis_w: f64,
    pub(super) axis_w: f64,
}

/// Shared read-only state for one chart paint pass.
#[derive(Clone, Copy)]
pub(super) struct RenderContext<'a> {
    pub(super) model: &'a ChartModel,
    pub(super) main_series_colors: Option<ResolvedSeriesColors>,
    pub(super) series_colors: Option<&'a [ResolvedSeriesColors]>,
    pub(super) pane_axes: &'a [PaneAxis],
    pub(super) panes: &'a [ResolvedPane],
    pub(super) extra_scales: &'a [ResolvedExtraScale],
    pub(super) main_pane_slot: Option<usize>,
    pub(super) pane_bounds: &'a [Bounds<Pixels>],
    pub(super) stack_bounds: Bounds<Pixels>,
    pub(super) time_axis_bounds: Bounds<Pixels>,
    pub(super) text_cache: Option<&'a RefCell<TextShapeCache>>,
    pub(super) time_projection: Option<&'a TimeProjection>,
    pub(super) style: &'a ChartStyle,
    pub(super) palette: RenderPalette,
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
    pub(super) layout: PlotLayout,
    pub(super) stack_bottom: f64,
    pub(super) sf: f64,
    pub(super) hairline: f64,
    pub(super) main_series_style: MainSeriesStyle,
    pub(super) main_series_visible: bool,
    pub(super) bar_colors: &'a [Option<BarColorOverride>],
    pub(super) last_price_subtitle: Option<&'a str>,
    pub(super) external_series: SeriesSource<'a>,
    pub(super) primitives: PrimitiveSource<'a>,
    pub(super) primitive_series: &'a dyn SeriesList,
    pub(super) resolved_crosshair: Option<ResolvedCrosshair>,
    pub(super) crosshair_pinned: bool,
    pub(super) cursor_position: Option<Point<Pixels>>,
    pub(super) enable_conflation: bool,
}

impl RenderContext<'_> {
    pub(super) fn snap(&self, value: f64) -> f64 {
        (value * self.sf).round() / self.sf
    }

    pub(super) fn conflation_step(&self) -> usize {
        if self.enable_conflation
            && let Some(time_projection) = self.time_projection
        {
            super::conflation::conflation_step(time_projection.bar_spacing(), self.sf)
        } else {
            1
        }
    }

    pub(super) fn shape_label(
        &self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
    ) -> ShapedLine {
        let tabular_nums = self.style.tabular_nums;
        if let Some(cache) = self.text_cache {
            cache.borrow_mut().shape(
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
