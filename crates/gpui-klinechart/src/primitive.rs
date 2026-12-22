//! Extensible read-only chart primitives (`Primitive`), Z-order layers,
//! mounting scopes, pre-resolved `RenderPalette`, and shared paint/hit context.
//!
//! All custom and official overlays (background bands, watermarks, price lines,
//! bar/timescale marks, drawing tools, and trading cards) build on [`Primitive`].

use std::borrow::{Borrow, Cow};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui_kit::{
    App, Bounds, ContentMask, CursorStyle, FontFeatures, FontWeight, Hsla, Pixels, Point,
    ShapedLine, SharedString, TextRun, Window, fill, font, point, px, rgba, size,
};
use gpui_klinechart_core::{
    ChartModel, TimeProjection, ValueConstraint, ValueProjection, ValueScaleMode, ValueSeries,
};

use crate::layout::pane_effective_height;
use crate::pane::{PaneId, SecondaryScaleAxis, SeriesId, ValueScaleId};
use crate::style::{
    ChartStyle, Color, MainSeriesStyle, SeriesStyle, ValueFormat, format_pane_label,
    format_time_label,
};

/// Opaque stable identifier assigned to each mounted [`Primitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PrimitiveId(u64);

impl PrimitiveId {
    #[must_use]
    pub(crate) const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PrimitiveId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

static TABULAR_NUMS_FEATURES: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));

type TextShapeTuple<'a> = (&'a str, u32, [u32; 4], u32, &'a str, bool);

trait TextShapeLookup {
    fn as_tuple(&self) -> TextShapeTuple<'_>;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextShapeKey {
    text: String,
    font_size_bits: u32,
    color_bits: [u32; 4],
    weight_bits: u32,
    font_family: String,
    tabular_nums: bool,
}

impl TextShapeLookup for TextShapeKey {
    fn as_tuple(&self) -> TextShapeTuple<'_> {
        (
            self.text.as_str(),
            self.font_size_bits,
            self.color_bits,
            self.weight_bits,
            self.font_family.as_str(),
            self.tabular_nums,
        )
    }
}

struct TextShapeQuery<'a> {
    text: &'a str,
    font_size_bits: u32,
    color_bits: [u32; 4],
    weight_bits: u32,
    font_family: &'a str,
    tabular_nums: bool,
}

impl TextShapeLookup for TextShapeQuery<'_> {
    fn as_tuple(&self) -> TextShapeTuple<'_> {
        (
            self.text,
            self.font_size_bits,
            self.color_bits,
            self.weight_bits,
            self.font_family,
            self.tabular_nums,
        )
    }
}

impl<'a> Borrow<dyn TextShapeLookup + 'a> for TextShapeKey {
    fn borrow(&self) -> &(dyn TextShapeLookup + 'a) {
        self
    }
}

impl PartialEq for dyn TextShapeLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_tuple() == other.as_tuple()
    }
}

impl Eq for dyn TextShapeLookup + '_ {}

impl Hash for dyn TextShapeLookup + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_tuple().hash(state);
    }
}

const TEXT_CACHE_GENERATION_CAP: usize = 512;

/// Bounded two-generation shaped-text cache keyed by label text, font
/// attributes, and color.
///
/// Uses a borrowed trait-object lookup key so cache hits perform zero `String`
/// heap allocations, and promotes hits from `previous` into `current` so hot
/// entries stay resident instead of suffering periodic full-cache clears.
#[derive(Default)]
pub(crate) struct TextShapeCache {
    current: HashMap<TextShapeKey, ShapedLine>,
    previous: HashMap<TextShapeKey, ShapedLine>,
}

impl TextShapeCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }

    #[cfg(test)]
    pub(crate) fn contains_in_current(
        &self,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> bool {
        let query = TextShapeQuery {
            text,
            font_size_bits: font_size.to_bits(),
            color_bits: [
                color.h.to_bits(),
                color.s.to_bits(),
                color.l.to_bits(),
                color.a.to_bits(),
            ],
            weight_bits: weight.0.to_bits(),
            font_family,
            tabular_nums,
        };
        self.current.contains_key(&query as &dyn TextShapeLookup)
    }

    fn insert_current(&mut self, key: TextShapeKey, line: ShapedLine) {
        if self.current.len() >= TEXT_CACHE_GENERATION_CAP {
            self.previous.clear();
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        self.current.insert(key, line);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape(
        &mut self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> ShapedLine {
        let font_size_bits = font_size.to_bits();
        let color_bits = [
            color.h.to_bits(),
            color.s.to_bits(),
            color.l.to_bits(),
            color.a.to_bits(),
        ];
        let weight_bits = weight.0.to_bits();
        let query = TextShapeQuery {
            text,
            font_size_bits,
            color_bits,
            weight_bits,
            font_family,
            tabular_nums,
        };
        if let Some(line) = self.current.get(&query as &dyn TextShapeLookup) {
            return line.clone();
        }
        if let Some((key, line)) = self.previous.remove_entry(&query as &dyn TextShapeLookup) {
            self.insert_current(key, line.clone());
            return line;
        }
        let line = shape_line_uncached(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        );
        self.insert_current(
            TextShapeKey {
                text: text.to_owned(),
                font_size_bits,
                color_bits,
                weight_bits,
                font_family: font_family.to_owned(),
                tabular_nums,
            },
            line.clone(),
        );
        line
    }
}

pub(crate) fn shape_line_uncached(
    window: &mut Window,
    text: &str,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
    tabular_nums: bool,
) -> ShapedLine {
    let label: SharedString = text.to_owned().into();
    let mut font = font(font_family);
    font.weight = weight;
    if tabular_nums {
        font.features = TABULAR_NUMS_FEATURES.clone();
    }
    let run = TextRun {
        len: label.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(label, px(font_size), &[run], None)
}

/// Z-order layer of a [`Primitive`] relative to grid lines and series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PrimitiveLayer {
    /// Painted behind grid lines and pane separators (for example session
    /// background bands).
    BehindGrid,
    /// Painted above grid lines and behind series (for example watermarks,
    /// zones, or channel fills).
    BehindSeries,
    /// Painted above series and below the crosshair (default; for example price
    /// lines, markers, shapes, and trading overlays).
    #[default]
    AboveSeries,
    /// Painted above the crosshair and axis badges (for example interactive
    /// crosshair action buttons or topmost HUD affordances).
    ///
    /// Stage 12 painting is clipped to `plot_bounds()` (pane-scoped) or
    /// `stack_bounds()` (`FullStack`), while `hit_test` runs before axis
    /// passes so controls near or straddling axis borders remain reachable.
    /// Clamp hit rects to `ctx.plot_bounds()` / `ctx.stack_bounds()` inside
    /// `hit_test` if strict visual-clip parity is desired.
    AboveCrosshair,
}

/// Mounting scope of a [`Primitive`].
///
/// Queried once at [`crate::KLineChart::try_add_primitive`] and cached inside
/// the runtime entry so render and hit-test loops never re-query or allocate.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrimitiveScope {
    /// Spans the entire vertical pane stack (all panes from stack top to stack
    /// bottom).
    FullStack,
    /// Bound to a single pane (`PaneId::Main` or `PaneId::Named(id)`).
    Pane(PaneId),
}

/// Identifies which stage/clip region is currently being hit-tested,
/// guaranteeing hit order strictly mirrors the 12-stage draw order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrimitiveHitPass {
    /// Plot area hit-testing (stages 6 → 4 → 2 in reverse).
    Plot,
    /// Right value axis hit-testing (stage 7 in reverse; pane-scoped only).
    ValueAxis,
    /// Bottom time axis hit-testing (stage 10 in reverse).
    TimeAxis,
}

/// Hit-test result returned by [`Primitive::hit_test`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PrimitiveHit {
    /// Primitive-defined hit part identifier (static parts avoid allocation via
    /// `Cow::Borrowed`).
    pub part_id: Cow<'static, str>,
    /// Optional cursor override displayed while hovering this hit target.
    pub cursor: Option<CursorStyle>,
}

impl PrimitiveHit {
    /// Constructs a new [`PrimitiveHit`].
    #[must_use]
    pub fn new(part_id: impl Into<Cow<'static, str>>, cursor: Option<CursorStyle>) -> Self {
        Self {
            part_id: part_id.into(),
            cursor,
        }
    }
}

/// Pre-resolved GPUI `Hsla` semantic palette for the active frame.
///
/// Exposed on [`PrimitivePaintContext::palette`] so primitives whose optional
/// colors are `None` read theme colors with zero per-frame color conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RenderPalette {
    /// Whole-view background color.
    pub background: Hsla,
    /// Plot and axis panel background color.
    pub panel_background: Hsla,
    /// Grid line color.
    pub grid_line: Hsla,
    /// Axis separator and border color.
    pub border: Hsla,
    /// Primary text color.
    pub text: Hsla,
    /// Secondary/muted axis text color.
    pub muted_text: Hsla,
    /// Bullish candle color.
    pub up_candle: Hsla,
    /// Bearish candle color.
    pub down_candle: Hsla,
}

impl RenderPalette {
    /// Converts a [`ChartStyle`]'s core colors into [`Hsla`] once per style
    /// revision.
    #[must_use]
    pub fn from_style(style: &ChartStyle) -> Self {
        Self {
            background: color_to_hsla(style.background),
            panel_background: color_to_hsla(style.panel_background),
            grid_line: color_to_hsla(style.grid_line),
            border: color_to_hsla(style.border),
            text: color_to_hsla(style.text),
            muted_text: color_to_hsla(style.muted_text),
            up_candle: color_to_hsla(style.up_candle),
            down_candle: color_to_hsla(style.down_candle),
        }
    }
}

#[inline]
pub(crate) fn color_to_hsla(color: Color) -> Hsla {
    Hsla::from(rgba(color.to_rgba_u32()))
}

/// Borrowed read-only descriptor of one scalar series for stateless
/// [`crate::ChartFrame`] painting and [`PrimitivePaintContext::pane_series`].
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct SeriesFrame<'a> {
    /// Optional stable identifier when backed by a mounted runtime series.
    pub id: Option<SeriesId>,
    /// Optional human-readable title shown by legends and inspection overlays.
    pub title: Option<&'a str>,
    /// Target pane ([`PaneId::Main`] or [`PaneId::Named`]).
    pub pane: &'a PaneId,
    /// Target vertical scale within `pane` (defaults to [`ValueScaleId::Right`]).
    pub value_scale: &'a ValueScaleId,
    /// Value constraint for vertical scaling/clipping.
    pub constraint: ValueConstraint,
    /// Scalar point values indexed by the series's own timeline.
    pub values: &'a [Option<f64>],
    /// Alignment map from primary timeline index to series point index (built
    /// via [`gpui_klinechart_core::align_timestamps_to_base`]).
    pub index_map: &'a [Option<usize>],
    /// Resolved visual style.
    pub style: SeriesStyle,
    /// Optional per-point color overrides indexed by series point index.
    pub point_colors: &'a [Option<Color>],
    /// Whether the series is currently visible on canvas, legends, and autoscale.
    pub visible: bool,
}

impl<'a> SeriesFrame<'a> {
    /// Constructs a [`SeriesFrame`] from a [`ValueSeries`] and its
    /// caller-owned timestamp alignment map.
    #[must_use]
    pub fn from_aligned(
        pane: &'a PaneId,
        series: &'a ValueSeries,
        index_map: &'a [Option<usize>],
        style: SeriesStyle,
        point_colors: &'a [Option<Color>],
    ) -> Self {
        Self {
            id: None,
            title: None,
            pane,
            value_scale: &ValueScaleId::Right,
            constraint: series.constraint(),
            values: series.values(),
            index_map,
            style,
            point_colors,
            visible: true,
        }
    }

    /// Sets the visibility flag on this [`SeriesFrame`].
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Attaches an optional stable [`SeriesId`].
    #[must_use]
    pub const fn with_id(mut self, id: SeriesId) -> Self {
        self.id = Some(id);
        self
    }

    /// Attaches a human-readable series title.
    #[must_use]
    pub const fn with_title(mut self, title: &'a str) -> Self {
        self.title = Some(title);
        self
    }

    /// Targets a specific vertical value scale within [`Self::pane`].
    #[must_use]
    pub const fn with_value_scale(mut self, scale: &'a ValueScaleId) -> Self {
        self.value_scale = scale;
        self
    }

    /// Returns the series value aligned to `view_index` on `model`, or `None`
    /// when unmapped or warm-up.
    #[must_use]
    pub fn value_at(&self, model: &ChartModel, view_index: usize) -> Option<f64> {
        let source_index = model.view_source_index(view_index)?;
        let series_index = self.index_map.get(source_index).copied().flatten()?;
        self.values.get(series_index).copied().flatten()
    }

    /// Resolves the semantic display color of this series at `view_index`
    /// (honoring per-point histogram color overrides when present).
    #[must_use]
    pub fn resolved_color_at(&self, model: &ChartModel, view_index: Option<usize>) -> Color {
        let source_index = view_index.and_then(|vi| model.view_source_index(vi));
        let series_index = source_index.and_then(|src| self.index_map.get(src).copied().flatten());
        let value = series_index.and_then(|idx| self.values.get(idx).copied().flatten());
        if matches!(self.style, SeriesStyle::Histogram(_))
            && let Some(override_color) =
                series_index.and_then(|idx| self.point_colors.get(idx).copied().flatten())
        {
            return override_color;
        }
        let bar_open_close = (!model.is_scalar_main())
            .then(|| {
                source_index
                    .and_then(|src| model.store().get(src))
                    .map(|bar| (bar.open, bar.close))
            })
            .flatten();
        self.style
            .resolve_color_at(value, bar_open_close, self.constraint)
    }
}

/// Vertical gap (in logical pixels) kept between adjacent right-axis value
/// pills during overlap avoidance.
pub(crate) const VALUE_AXIS_TAG_GAP: f64 = 1.0;

/// Shared pixel height for both the built-in single-line last-price badge and
/// primitive value-axis tags.
#[inline]
pub(crate) fn value_axis_tag_height(label_font_size: f32) -> f64 {
    (f64::from(label_font_size) + 7.0).round().max(18.0)
}

/// Shared pixel height for the built-in last-price badge, expanding cleanly
/// when an optional subtitle/countdown row is active.
#[inline]
pub(crate) fn last_price_tag_height(
    label_font_size: f32,
    small_font_size: f32,
    has_subtitle: bool,
) -> f64 {
    if has_subtitle {
        (f64::from(label_font_size * 1.2) + f64::from(small_font_size * 1.15) + 7.0)
            .round()
            .max(30.0)
    } else {
        value_axis_tag_height(label_font_size)
    }
}

/// Reusable per-pane scratch buffer and exact isotonic (PAVA) overlap solver
/// for right-axis value tags.
#[derive(Default)]
pub(crate) struct ValueAxisTagScratch {
    pub(crate) raw_ys: Vec<f64>,
    pub(crate) resolved_ys: Vec<f64>,
    pub(crate) ranges: Vec<(usize, usize)>,
    order: Vec<usize>,
    blocks: Vec<(usize, usize, f64)>,
}

impl ValueAxisTagScratch {
    /// Clears all working buffers while retaining heap capacity.
    pub(crate) fn clear(&mut self) {
        self.raw_ys.clear();
        self.resolved_ys.clear();
        self.ranges.clear();
        self.order.clear();
        self.blocks.clear();
    }

    /// Resolves vertical centers for all tags recorded in [`Self::raw_ys`]
    /// inside `[pane_top, pane_bottom]`, keeping them clear of
    /// `fixed_obstacle` (`(anchor_y, fixed_height)`, e.g. the built-in
    /// last-price badge) when present.
    pub(crate) fn resolve(
        &mut self,
        pane_top: f64,
        pane_bottom: f64,
        fixed_obstacle: Option<(f64, f64)>,
        badge_h: f64,
        gap: f64,
    ) {
        self.resolved_ys.clear();
        self.resolved_ys.extend_from_slice(&self.raw_ys);
        if self.raw_ys.is_empty()
            || !pane_top.is_finite()
            || !pane_bottom.is_finite()
            || pane_bottom <= pane_top
        {
            return;
        }
        let min_center = pane_top + badge_h * 0.5;
        let max_center = pane_bottom - badge_h * 0.5;
        self.order.clear();
        self.order.reserve(self.raw_ys.len());
        for (idx, &y) in self.raw_ys.iter().enumerate() {
            if y.is_finite() {
                self.order.push(idx);
            }
        }
        if self.order.is_empty() {
            return;
        }
        if min_center >= max_center {
            let mid = (pane_top + pane_bottom) * 0.5;
            for &idx in &self.order {
                self.resolved_ys[idx] = mid;
            }
            return;
        }
        let raw_ys = &self.raw_ys;
        self.order
            .sort_by(|a, b| raw_ys[*a].total_cmp(&raw_ys[*b]).then_with(|| a.cmp(b)));

        let spacing = (badge_h + gap).max(1.0);
        if let Some((anchor, fixed_h)) =
            fixed_obstacle.filter(|(v, h)| v.is_finite() && h.is_finite())
        {
            let anchor_clearance = (fixed_h.max(0.0) * 0.5 + badge_h * 0.5 + gap).max(spacing);
            let upper_max = (anchor - anchor_clearance).min(max_center);
            let lower_min = (anchor + anchor_clearance).max(min_center);
            let cap_above = if upper_max >= min_center {
                ((upper_max - min_center) / spacing).floor() as usize + 1
            } else {
                0
            };
            let cap_below = if max_center >= lower_min {
                ((max_center - lower_min) / spacing).floor() as usize + 1
            } else {
                0
            };
            if cap_above == 0 && cap_below == 0 {
                solve_pava_band(
                    &self.order,
                    &self.raw_ys,
                    min_center,
                    max_center,
                    spacing,
                    &mut self.blocks,
                    &mut self.resolved_ys,
                );
            } else {
                let m = self.order.len();
                let mut split = self.order.partition_point(|&idx| self.raw_ys[idx] < anchor);
                if m <= cap_above.saturating_add(cap_below) {
                    split = split.clamp(m.saturating_sub(cap_below), cap_above);
                } else if cap_above == 0 {
                    split = 0;
                } else if cap_below == 0 {
                    split = m;
                }
                if split > 0 {
                    solve_pava_band(
                        &self.order[..split],
                        &self.raw_ys,
                        min_center,
                        upper_max,
                        spacing,
                        &mut self.blocks,
                        &mut self.resolved_ys,
                    );
                }
                if split < m {
                    solve_pava_band(
                        &self.order[split..],
                        &self.raw_ys,
                        lower_min,
                        max_center,
                        spacing,
                        &mut self.blocks,
                        &mut self.resolved_ys,
                    );
                }
            }
        } else {
            solve_pava_band(
                &self.order,
                &self.raw_ys,
                min_center,
                max_center,
                spacing,
                &mut self.blocks,
                &mut self.resolved_ys,
            );
        }
    }
}

fn solve_pava_band(
    indices: &[usize],
    raw_ys: &[f64],
    lo: f64,
    hi: f64,
    spacing: f64,
    blocks: &mut Vec<(usize, usize, f64)>,
    resolved_ys: &mut [f64],
) {
    if indices.is_empty() {
        return;
    }
    if indices.len() == 1 {
        resolved_ys[indices[0]] = raw_ys[indices[0]].clamp(lo, hi);
        return;
    }
    let n = indices.len();
    let eff_s = spacing.min(((hi - lo) / (n - 1) as f64).max(0.0));
    let z_hi = (hi - (n - 1) as f64 * eff_s).max(lo);
    blocks.clear();
    for (i, &idx) in indices.iter().enumerate() {
        let target = raw_ys[idx] - i as f64 * eff_s;
        blocks.push((i, 1, target));
        while blocks.len() >= 2 {
            let b_len = blocks.len();
            let prev = blocks[b_len - 2];
            let curr = blocks[b_len - 1];
            if prev.2 * curr.1 as f64 > curr.2 * prev.1 as f64 {
                blocks.pop();
                blocks[b_len - 2].1 += curr.1;
                blocks[b_len - 2].2 += curr.2;
            } else {
                break;
            }
        }
    }
    for &(start, count, sum) in blocks.iter() {
        let z = (sum / count as f64).clamp(lo, z_hi);
        for (k, &idx) in indices[start..(start + count)].iter().enumerate() {
            resolved_ys[idx] = (z + (start + k) as f64 * eff_s).clamp(lo, hi);
        }
    }
}

/// Read-only indexed view over frame or runtime series descriptors so
/// `PrimitivePaintContext` never allocates a temporary `Vec<SeriesFrame>`.
pub(crate) trait SeriesList {
    #[allow(clippy::len_without_is_empty)]
    fn len(&self) -> usize;
    fn get_frame(&self, index: usize) -> Option<SeriesFrame<'_>>;
}

impl SeriesList for &[SeriesFrame<'_>] {
    fn len(&self) -> usize {
        <[SeriesFrame<'_>]>::len(self)
    }

    fn get_frame(&self, index: usize) -> Option<SeriesFrame<'_>> {
        self.get(index).copied()
    }
}

/// Read-only frame context passed to [`Primitive`] paint and hit-test methods.
///
/// Built through a single shared constructor for both rendering and hit-testing
/// so drawn geometry and hit geometry stay identical.
#[derive(Clone, Copy)]
pub struct PrimitivePaintContext<'a> {
    model: &'a ChartModel,
    time_projection: Option<&'a TimeProjection>,
    value_projection: &'a ValueProjection,
    style: &'a ChartStyle,
    palette: RenderPalette,
    pane: Option<&'a PaneId>,
    plot_bounds: Bounds<Pixels>,
    stack_bounds: Bounds<Pixels>,
    pane_bounds: &'a [Bounds<Pixels>],
    value_axis_bounds: Bounds<Pixels>,
    left_value_axis_bounds: Option<Bounds<Pixels>>,
    extra_scales: &'a [SecondaryScaleAxis],
    pane_rect_top: f64,
    pane_rect_height: f64,
    time_axis_bounds: Bounds<Pixels>,
    visible_range: (usize, usize),
    scale_factor: f64,
    hairline: f64,
    value_mode: ValueScaleMode,
    value_base: f64,
    value_step: f64,
    value_format: Option<&'a ValueFormat>,
    text_cache: Option<&'a RefCell<TextShapeCache>>,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    crosshair_index: Option<usize>,
    crosshair_pane: Option<&'a PaneId>,
    crosshair_y: Option<f64>,
    crosshair_value: Option<f64>,
    crosshair_pinned: bool,
    cursor_position: Option<Point<Pixels>>,
    series: &'a dyn SeriesList,
    resolved_axis_tag_ys: &'a [f64],
}

pub(crate) struct PrimitiveContextSpec<'a> {
    pub(crate) model: &'a ChartModel,
    pub(crate) time_projection: Option<&'a TimeProjection>,
    pub(crate) value_projection: &'a ValueProjection,
    pub(crate) style: &'a ChartStyle,
    pub(crate) palette: RenderPalette,
    pub(crate) pane: Option<&'a PaneId>,
    pub(crate) plot_bounds: Bounds<Pixels>,
    pub(crate) stack_bounds: Bounds<Pixels>,
    pub(crate) pane_bounds: &'a [Bounds<Pixels>],
    pub(crate) value_axis_bounds: Bounds<Pixels>,
    pub(crate) left_value_axis_bounds: Option<Bounds<Pixels>>,
    pub(crate) extra_scales: &'a [SecondaryScaleAxis],
    pub(crate) pane_rect_top: f64,
    pub(crate) pane_rect_height: f64,
    pub(crate) time_axis_bounds: Bounds<Pixels>,
    pub(crate) visible_range: Range<usize>,
    pub(crate) scale_factor: f64,
    pub(crate) hairline: f64,
    pub(crate) value_mode: ValueScaleMode,
    pub(crate) value_base: f64,
    pub(crate) value_step: f64,
    pub(crate) value_format: Option<&'a ValueFormat>,
    pub(crate) text_cache: Option<&'a RefCell<TextShapeCache>>,
    pub(crate) main_series_style: MainSeriesStyle,
    pub(crate) main_series_visible: bool,
    pub(crate) crosshair_index: Option<usize>,
    pub(crate) crosshair_pane: Option<&'a PaneId>,
    pub(crate) crosshair_y: Option<f64>,
    pub(crate) crosshair_value: Option<f64>,
    pub(crate) crosshair_pinned: bool,
    pub(crate) cursor_position: Option<Point<Pixels>>,
    pub(crate) series: &'a dyn SeriesList,
    pub(crate) resolved_axis_tag_ys: &'a [f64],
}

impl<'a> PrimitivePaintContext<'a> {
    pub(crate) fn from_spec(spec: PrimitiveContextSpec<'a>) -> Self {
        Self {
            model: spec.model,
            time_projection: spec.time_projection,
            value_projection: spec.value_projection,
            style: spec.style,
            palette: spec.palette,
            pane: spec.pane,
            plot_bounds: spec.plot_bounds,
            stack_bounds: spec.stack_bounds,
            pane_bounds: spec.pane_bounds,
            value_axis_bounds: spec.value_axis_bounds,
            left_value_axis_bounds: spec.left_value_axis_bounds,
            extra_scales: spec.extra_scales,
            pane_rect_top: spec.pane_rect_top,
            pane_rect_height: spec.pane_rect_height,
            time_axis_bounds: spec.time_axis_bounds,
            visible_range: (spec.visible_range.start, spec.visible_range.end),
            scale_factor: spec.scale_factor,
            hairline: spec.hairline,
            value_mode: spec.value_mode,
            value_base: spec.value_base,
            value_step: spec.value_step,
            value_format: spec.value_format,
            text_cache: spec.text_cache,
            main_series_style: spec.main_series_style,
            main_series_visible: spec.main_series_visible,
            crosshair_index: spec.crosshair_index,
            crosshair_pane: spec.crosshair_pane,
            crosshair_y: spec.crosshair_y,
            crosshair_value: spec.crosshair_value,
            crosshair_pinned: spec.crosshair_pinned,
            cursor_position: spec.cursor_position,
            series: spec.series,
            resolved_axis_tag_ys: spec.resolved_axis_tag_ys,
        }
    }

    pub(crate) fn with_resolved_axis_tag_ys(mut self, resolved_axis_tag_ys: &'a [f64]) -> Self {
        self.resolved_axis_tag_ys = resolved_axis_tag_ys;
        self
    }

    /// Returns the overlap-resolved vertical center for this primitive's
    /// `index`-th value-axis tag, matching the order emitted by
    /// [`Primitive::collect_value_axis_tags`].
    #[must_use]
    pub fn resolved_value_axis_tag_y(&self, index: usize) -> Option<f64> {
        self.resolved_axis_tag_ys.get(index).copied()
    }

    /// Returns the number of overlap-resolved value-axis tag centers supplied
    /// to this primitive for the current pass.
    #[must_use]
    pub fn resolved_value_axis_tag_count(&self) -> usize {
        self.resolved_axis_tag_ys.len()
    }

    /// Borrowed chart model for reading timestamps, bars, or scalar values.
    #[must_use]
    pub fn model(&self) -> &'a ChartModel {
        self.model
    }

    /// Active presentation style for the primary pane series.
    #[must_use]
    pub fn main_series_style(&self) -> MainSeriesStyle {
        self.main_series_style
    }

    /// Whether the primary pane series is currently visible.
    #[must_use]
    pub fn is_main_series_visible(&self) -> bool {
        self.main_series_visible
    }

    /// View index of the active local or externally synchronized crosshair bar,
    /// or `None` when inactive/hidden/over an axis.
    #[must_use]
    pub fn crosshair_index(&self) -> Option<usize> {
        self.crosshair_index
    }

    /// Pane owning the active horizontal crosshair line, or `None` when no
    /// horizontal crosshair is active.
    #[must_use]
    pub fn crosshair_pane(&self) -> Option<&'a PaneId> {
        self.crosshair_pane
    }

    /// Window-space vertical coordinate of the active horizontal crosshair line.
    ///
    /// Scoped to this primitive's pane for pane-scoped primitives (or any
    /// active pane for [`PrimitiveScope::FullStack`]).
    #[must_use]
    pub fn crosshair_y(&self) -> Option<f64> {
        self.crosshair_y
    }

    /// Raw un-transformed value of the active horizontal crosshair line.
    ///
    /// Scoped identically to [`Self::crosshair_y`].
    #[must_use]
    pub fn crosshair_value(&self) -> Option<f64> {
        self.crosshair_value
    }

    /// Returns `true` when the active crosshair was resolved from
    /// [`crate::PinnedCrosshair`].
    #[must_use]
    pub fn is_crosshair_pinned(&self) -> bool {
        self.crosshair_pinned
    }

    /// Live pointer position in window coordinates when inside the chart
    /// bounds, or `None` otherwise.
    #[must_use]
    pub fn cursor_position(&self) -> Option<Point<Pixels>> {
        self.cursor_position
    }

    /// Iterates mounted external series belonging to THIS pane (or all series
    /// for [`PrimitiveScope::FullStack`]) in registration order.
    pub fn pane_series(&self) -> impl Iterator<Item = SeriesFrame<'a>> + '_ {
        let target_pane = self.pane;
        let len = self.series.len();
        (0..len).filter_map(move |index| {
            let frame = self.series.get_frame(index)?;
            target_pane
                .is_none_or(|pane| frame.pane == pane)
                .then_some(frame)
        })
    }

    /// Active visual chart style.
    #[must_use]
    pub fn style(&self) -> &'a ChartStyle {
        self.style
    }

    /// Pre-resolved `Hsla` semantic palette for the active frame.
    #[must_use]
    pub fn palette(&self) -> RenderPalette {
        self.palette
    }

    /// Converts a platform-independent [`Color`] into GPUI [`Hsla`].
    #[must_use]
    pub fn resolve_color(&self, color: Color) -> Hsla {
        color_to_hsla(color)
    }

    /// Target pane for pane-scoped primitives, or `None` for
    /// [`PrimitiveScope::FullStack`].
    #[must_use]
    pub fn pane(&self) -> Option<&'a PaneId> {
        self.pane
    }

    /// Window bounds of the target pane's plot area (or [`Self::stack_bounds`]
    /// when `FullStack`).
    #[must_use]
    pub fn plot_bounds(&self) -> Bounds<Pixels> {
        self.plot_bounds
    }

    /// Window bounds of the full vertical plot stack across all panes.
    #[must_use]
    pub fn stack_bounds(&self) -> Bounds<Pixels> {
        self.stack_bounds
    }

    /// Window plot bounds for every pane in visual top-to-bottom stack order.
    #[must_use]
    pub fn pane_bounds(&self) -> &'a [Bounds<Pixels>] {
        self.pane_bounds
    }

    /// Window bounds of the target pane's right value axis (or full right axis
    /// strip when `FullStack`).
    #[must_use]
    pub fn value_axis_bounds(&self) -> Bounds<Pixels> {
        self.value_axis_bounds
    }

    /// Window bounds of the target pane's optional left value axis (or full
    /// left axis strip when `FullStack`), or `None` when inactive.
    #[must_use]
    pub fn left_value_axis_bounds(&self) -> Option<Bounds<Pixels>> {
        self.left_value_axis_bounds
    }

    /// Window bounds of the bottom time axis.
    #[must_use]
    pub fn time_axis_bounds(&self) -> Bounds<Pixels> {
        self.time_axis_bounds
    }

    /// Currently visible view-index range.
    #[must_use]
    pub fn visible_range(&self) -> Range<usize> {
        self.visible_range.0..self.visible_range.1
    }

    /// Active window HiDPI scale factor (`>= 1.0`).
    #[must_use]
    pub fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    /// Width of one physical device pixel in logical coordinates.
    #[must_use]
    pub fn hairline(&self) -> f64 {
        self.hairline
    }

    /// Snaps a logical coordinate to the nearest physical pixel boundary.
    #[must_use]
    pub fn snap(&self, coord: f64) -> f64 {
        (coord * self.scale_factor).round() / self.scale_factor
    }

    /// Projects a timestamp onto the horizontal plot coordinate in window space.
    #[must_use]
    pub fn timestamp_to_x(&self, timestamp: i64) -> Option<f64> {
        let time_projection = self.time_projection?;
        timestamp_to_screen_x(self.model, time_projection, timestamp)
    }

    /// Projects a view index onto its horizontal bar center in window space.
    #[must_use]
    pub fn index_to_x(&self, view_index: usize) -> Option<f64> {
        self.time_projection?.bar_center_x(view_index)
    }

    /// Projects a continuous logical bar index onto horizontal window space.
    #[must_use]
    pub fn logical_to_x(&self, logical_index: f64) -> Option<f64> {
        self.time_projection?.logical_to_x(logical_index)
    }

    /// Converts a continuous logical bar index to an exact, interpolated, or
    /// edge-extrapolated Unix millisecond timestamp.
    #[must_use]
    pub fn logical_to_timestamp(&self, logical_index: f64) -> Option<i64> {
        logical_to_timestamp(self.model, logical_index)
    }

    /// Converts a window-space horizontal coordinate to a continuous logical
    /// bar index.
    #[must_use]
    pub fn x_to_logical(&self, x: f64) -> Option<f64> {
        self.time_projection?.x_to_logical(x)
    }

    /// Projects a value onto vertical window space using THIS pane's
    /// projection (or the main pane projection for `FullStack`).
    #[must_use]
    pub fn value_to_y(&self, value: f64) -> Option<f64> {
        self.value_projection.value_to_y(value)
    }

    /// Returns `true` when THIS pane's vertical value scale is inverted
    /// (smaller values map toward the top edge).
    #[must_use]
    pub fn is_value_scale_inverted(&self) -> bool {
        self.value_projection.is_inverted()
    }

    /// Converts a vertical window coordinate to a raw value in THIS pane's
    /// scale.
    #[must_use]
    pub fn y_to_value(&self, y: f64) -> Option<f64> {
        self.value_projection.y_to_value(y)
    }

    fn projection_for_scale(&self, scale: &ValueScaleId) -> Option<ValueProjection> {
        if scale.is_right() {
            return Some(*self.value_projection);
        }
        let sec = self.extra_scales.iter().find(|sec| sec.id == *scale)?;
        let (proj_h, _) = pane_effective_height(
            self.pane_rect_height,
            sec.all_non_negative,
            sec.scale.is_inverted(),
            sec.scale.mode(),
            sec.scale.min(),
            self.style.label_font_size,
        );
        sec.scale.projection(self.pane_rect_top, proj_h)
    }

    /// Projects a value onto vertical window space using `scale` on THIS pane
    /// (falling back to `None` when `scale` is not registered).
    #[must_use]
    pub fn value_to_y_on(&self, scale: &ValueScaleId, value: f64) -> Option<f64> {
        self.projection_for_scale(scale)?.value_to_y(value)
    }

    /// Converts a vertical window coordinate to a raw value in `scale` on THIS
    /// pane (falling back to `None` when `scale` is not registered).
    #[must_use]
    pub fn y_to_value_on(&self, scale: &ValueScaleId, y: f64) -> Option<f64> {
        self.projection_for_scale(scale)?.y_to_value(y)
    }

    /// Formats a value using THIS pane's active [`ValueFormat`] and
    /// [`ValueScaleMode`].
    #[must_use]
    pub fn format_value(&self, value: f64) -> String {
        format_pane_label(
            value,
            self.value_step,
            self.value_mode,
            self.value_base,
            self.style.value_min_move,
            self.value_format,
            self.style.value_formatter.as_ref(),
        )
    }

    /// Formats a raw un-transformed value using THIS pane's active
    /// [`ValueFormat`] and [`ChartStyle::value_formatter`] (ignoring
    /// `Percentage` / `IndexedTo100` axis scaling so OHLCV and indicator
    /// legends keep raw domain units).
    #[must_use]
    pub fn format_raw_value(&self, value: f64) -> String {
        format_pane_label(
            value,
            self.value_step,
            ValueScaleMode::Linear,
            self.value_base,
            self.style.value_min_move,
            self.value_format,
            self.style.value_formatter.as_ref(),
        )
    }

    /// Formats a timestamp using [`ChartStyle::time_formatter`],
    /// [`ChartStyle::time_zone_offset_resolver`], and
    /// [`ChartStyle::time_zone_offset_seconds`].
    #[must_use]
    pub fn format_time(&self, timestamp: i64) -> String {
        format_time_label(timestamp, self.style)
    }

    /// Deterministic text width estimate usable in both `paint_*` and
    /// `hit_test` without requiring a GPUI `Window`.
    #[must_use]
    pub fn measure_text_width(&self, text: &str, font_size: f32) -> f64 {
        let fs = f64::from(font_size.max(1.0));
        let mut width = 0.0_f64;
        for ch in text.chars() {
            width += if ch.is_ascii() {
                if ch.is_ascii_whitespace()
                    || matches!(ch, '.' | ',' | ':' | ';' | '!' | '|' | 'i' | 'l' | 'I')
                {
                    fs * 0.38
                } else {
                    fs * 0.62
                }
            } else {
                fs * 1.0
            };
        }
        width
    }

    /// Deterministic right-axis value pill bounds centered vertically at `y`.
    ///
    /// Shared by [`Self::paint_value_axis_tag`] and value-axis hit-testing so
    /// painted badges and hit zones cannot drift.
    #[must_use]
    pub fn value_axis_tag_bounds(&self, y: f64) -> Bounds<Pixels> {
        let axis_x = f32::from(self.value_axis_bounds.origin.x) as f64;
        let axis_w = f32::from(self.value_axis_bounds.size.width) as f64;
        let badge_x = axis_x + 1.0;
        let badge_w = (axis_w - 1.0).max(1.0);
        let badge_h = value_axis_tag_height(self.style.label_font_size);
        let badge_y = self.snap(y) - badge_h * 0.5;
        Bounds::new(
            point(px(badge_x as f32), px(badge_y as f32)),
            size(px(badge_w as f32), px(badge_h as f32)),
        )
    }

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
        let font_size = self.style.label_font_size;
        let badge_y = f32::from(bounds.origin.y) as f64;
        let badge_h = f32::from(bounds.size.height) as f64;
        let line_height = f64::from(font_size * 1.25);
        let text_y = badge_y + (badge_h - line_height) * 0.5;
        let text_x = f32::from(bounds.origin.x) + 6.0;
        let shaped = self.shape_text(window, label, font_size, text_color, FontWeight::BOLD);
        let _ = shaped.paint(
            point(px(text_x), px(text_y as f32)),
            px(font_size * 1.25),
            gpui_kit::TextAlign::Left,
            None,
            window,
            cx,
        );
        bounds
    }

    /// Deterministic bottom time-axis pill bounds centered horizontally at `x`.
    ///
    /// Shared by [`Self::paint_time_axis_tag`] and time-axis hit-testing so
    /// painted badges and hit zones cannot drift.
    #[must_use]
    pub fn time_axis_tag_bounds(&self, x: f64, label: &str) -> Bounds<Pixels> {
        let small_font = self.style.small_font_size;
        let text_w = self.measure_text_width(label, small_font);
        let badge_w = (text_w + 14.0).max(46.0);
        let time_x = f32::from(self.time_axis_bounds.origin.x) as f64;
        let time_y = f32::from(self.time_axis_bounds.origin.y) as f64;
        let time_w = f32::from(self.time_axis_bounds.size.width) as f64;
        let time_h = f32::from(self.time_axis_bounds.size.height) as f64;
        let badge_h = (time_h - 4.0).clamp(18.0, 22.0).min(time_h.max(1.0));
        let max_x = (time_x + time_w - badge_w).max(time_x);
        let badge_x = (x - badge_w * 0.5).clamp(time_x, max_x);
        let badge_y = time_y + (time_h - badge_h) * 0.5;
        Bounds::new(
            point(px(badge_x as f32), px(badge_y as f32)),
            size(px(badge_w as f32), px(badge_h as f32)),
        )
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
        let small_font = self.style.small_font_size;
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
                gpui_kit::TextAlign::Left,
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
        let font_family = &self.style.font_family;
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

/// Unified read-only extension point for custom and official chart overlays.
pub trait Primitive {
    /// Mounting scope queried once during [`crate::KLineChart::try_add_primitive`]
    /// and cached in the runtime entry.
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(PaneId::Main)
    }

    /// Z-order layer relative to grid lines and series.
    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::AboveSeries
    }

    /// Optional raw `(min, max)` data bounds contributed to auto-scaling of the
    /// primitive's target pane. Ignored for [`PrimitiveScope::FullStack`].
    fn autoscale_info(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        None
    }

    /// Optional visual pixel clearance `(top_px, bottom_px)` reserved near the
    /// top and bottom edges of the target pane during auto-scaling so callouts,
    /// bar marks, and event badges painted beyond data extremes are not clipped
    /// by the pane bounds.
    ///
    /// Values are logical pixels in visual screen space (`top_px` near the top
    /// edge, `bottom_px` near the bottom edge). Non-finite or non-positive
    /// values are ignored. Ignored for [`PrimitiveScope::FullStack`].
    fn autoscale_margins(
        &self,
        _model: &ChartModel,
        _visible_range: Range<usize>,
        _style: &ChartStyle,
        _inverted: bool,
    ) -> (f64, f64) {
        (0.0, 0.0)
    }

    /// Paints inside `ctx.plot_bounds()` under the active `ContentMask`.
    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App);

    /// Appends the desired raw vertical centers (in window coordinates) of any
    /// right-axis value pills drawn by this primitive so the chart can resolve
    /// overlaps against sibling primitives and the built-in last-price badge.
    ///
    /// Emit centers in the exact same order consumed in
    /// [`Self::paint_value_axis`] via
    /// [`PrimitivePaintContext::resolved_value_axis_tag_y`].
    fn collect_value_axis_tags(&self, _ctx: &PrimitivePaintContext<'_>, _out: &mut Vec<f64>) {}

    /// Optional paint pass over the target pane's right value axis. Called once
    /// per pane-scoped primitive; not called for [`PrimitiveScope::FullStack`].
    fn paint_value_axis(
        &self,
        _ctx: &PrimitivePaintContext<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    /// Optional paint pass over the bottom time axis. Called once per primitive.
    fn paint_time_axis(
        &self,
        _ctx: &PrimitivePaintContext<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    /// Whether this primitive participates in pointer hit-testing.
    ///
    /// Defaults to `true` so custom primitives remain interactive without
    /// overriding. Purely decorative or readout overlays (such as background
    /// bands, watermarks, and corner legends) can return `false` to skip
    /// hit-test geometry setup and traversal on every pointer move.
    fn is_hit_testable(&self) -> bool {
        true
    }

    /// Hit-tests `point` (window coordinates) for `pass`.
    ///
    /// [`PrimitiveScope::FullStack`] primitives are invoked only for
    /// [`PrimitiveHitPass::Plot`] and [`PrimitiveHitPass::TimeAxis`].
    fn hit_test(
        &self,
        _point: Point<Pixels>,
        _pass: PrimitiveHitPass,
        _ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        None
    }
}

/// Projects any `timestamp` onto a horizontal window coordinate using the
/// active view timeline: exact match -> bar center, interior -> linear
/// interpolation, exterior -> linear extrapolation from the nearest edge pair.
pub(crate) fn timestamp_to_screen_x(
    model: &ChartModel,
    time_projection: &TimeProjection,
    timestamp: i64,
) -> Option<f64> {
    let len = model.view_len();
    if len == 0 {
        return None;
    }
    let lb = model.view_lower_bound_timestamp(timestamp);
    if lb < len && model.view_timestamp(lb) == Some(timestamp) {
        return time_projection.bar_center_x(lb);
    }
    if lb > 0 && lb < len {
        let t0 = model.view_timestamp(lb - 1)?;
        let t1 = model.view_timestamp(lb)?;
        let dt = (t1 as i128 - t0 as i128) as f64;
        if dt > 0.0 {
            let frac = (timestamp as i128 - t0 as i128) as f64 / dt;
            return time_projection.logical_to_x((lb - 1) as f64 + frac);
        }
        return time_projection.bar_center_x(lb);
    }
    if len < 2 {
        return None;
    }
    if lb == 0 {
        let t0 = model.view_timestamp(0)?;
        let step = crate::layout::infer_view_edge_steps(model).0?;
        let offset = (timestamp as i128 - t0 as i128) as f64 / step as f64;
        return time_projection.logical_to_x(offset);
    }
    let last = len - 1;
    let t1 = model.view_timestamp(last)?;
    let step = crate::layout::infer_view_edge_steps(model).1?;
    let offset = (timestamp as i128 - t1 as i128) as f64 / step as f64;
    time_projection.logical_to_x(last as f64 + offset)
}

impl<T: Primitive> Primitive for Rc<RefCell<T>> {
    fn scope(&self) -> PrimitiveScope {
        match self.try_borrow() {
            Ok(inner) => inner.scope(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during scope()"
                );
                PrimitiveScope::Pane(PaneId::Main)
            }
        }
    }

    fn layer(&self) -> PrimitiveLayer {
        match self.try_borrow() {
            Ok(inner) => inner.layer(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during layer()"
                );
                PrimitiveLayer::AboveSeries
            }
        }
    }

    fn is_hit_testable(&self) -> bool {
        match self.try_borrow() {
            Ok(inner) => inner.is_hit_testable(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during is_hit_testable()"
                );
                false
            }
        }
    }

    fn autoscale_info(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        match self.try_borrow() {
            Ok(inner) => inner.autoscale_info(model, visible_range),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during autoscale_info()"
                );
                None
            }
        }
    }

    fn autoscale_margins(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        match self.try_borrow() {
            Ok(inner) => inner.autoscale_margins(model, visible_range, style, inverted),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during autoscale_margins()"
                );
                (0.0, 0.0)
            }
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_plot(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_plot()"
                );
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        match self.try_borrow() {
            Ok(inner) => inner.collect_value_axis_tags(ctx, out),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during collect_value_axis_tags()"
                );
            }
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_value_axis(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_value_axis()"
                );
            }
        }
    }

    fn paint_time_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_time_axis(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_time_axis()"
                );
            }
        }
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        match self.try_borrow() {
            Ok(inner) => inner.hit_test(point, pass, ctx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during hit_test()"
                );
                None
            }
        }
    }
}

fn add_f64_offset_i64(base: i64, offset: f64) -> i64 {
    if !offset.is_finite() {
        return if offset.is_sign_positive() {
            i64::MAX
        } else if offset.is_sign_negative() {
            i64::MIN
        } else {
            base
        };
    }
    let rounded = offset.round();
    let delta = if rounded >= i128::MAX as f64 {
        i128::MAX
    } else if rounded <= i128::MIN as f64 {
        i128::MIN
    } else {
        rounded as i128
    };
    i128::from(base)
        .saturating_add(delta)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

pub(crate) fn logical_to_timestamp(model: &ChartModel, logical_index: f64) -> Option<i64> {
    let len = model.view_len();
    if len == 0 || !logical_index.is_finite() {
        return None;
    }
    if len == 1 || logical_index == 0.0 {
        return model.view_timestamp(0);
    }
    if logical_index < 0.0 {
        let t0 = model.view_timestamp(0)?;
        let step = crate::layout::infer_view_edge_steps(model).0?;
        return Some(add_f64_offset_i64(t0, logical_index * step as f64));
    }
    let last = len - 1;
    if logical_index == last as f64 {
        return model.view_timestamp(last);
    }
    if logical_index > last as f64 {
        let t1 = model.view_timestamp(last)?;
        let step = crate::layout::infer_view_edge_steps(model).1?;
        return Some(add_f64_offset_i64(
            t1,
            (logical_index - last as f64) * step as f64,
        ));
    }
    let lo = logical_index.floor() as usize;
    let hi = (lo + 1).min(last);
    let frac = logical_index - lo as f64;
    let t0 = model.view_timestamp(lo)?;
    let t1 = model.view_timestamp(hi)?;
    let dt = (t1 as i128 - t0 as i128) as f64;
    Some(add_f64_offset_i64(t0, frac * dt))
}

#[cfg(test)]
mod tests {
    use std::borrow::Borrow;
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hash, Hasher};

    use super::{TextShapeKey, TextShapeLookup, TextShapeQuery};

    fn hash_lookup(k: &dyn TextShapeLookup) -> u64 {
        let mut h = DefaultHasher::new();
        k.hash(&mut h);
        h.finish()
    }

    #[test]
    fn text_shape_borrowed_lookup_matches_owned_key() {
        let owned = TextShapeKey {
            text: "100.50".to_owned(),
            font_size_bits: 12.0_f32.to_bits(),
            color_bits: [1, 2, 3, 4],
            weight_bits: 400.0_f32.to_bits(),
            font_family: ".SystemUIFont".to_owned(),
            tabular_nums: true,
        };
        let query = TextShapeQuery {
            text: "100.50",
            font_size_bits: 12.0_f32.to_bits(),
            color_bits: [1, 2, 3, 4],
            weight_bits: 400.0_f32.to_bits(),
            font_family: ".SystemUIFont",
            tabular_nums: true,
        };
        let owned_ref: &dyn TextShapeLookup = owned.borrow();
        let query_ref: &dyn TextShapeLookup = &query;
        assert!(owned_ref == query_ref);
        assert_eq!(hash_lookup(owned_ref), hash_lookup(query_ref));

        let non_tabular_query = TextShapeQuery {
            tabular_nums: false,
            ..query
        };
        let non_tabular_ref: &dyn TextShapeLookup = &non_tabular_query;
        assert!(owned_ref != non_tabular_ref);

        let mut map = HashMap::new();
        map.insert(owned, 42usize);
        assert_eq!(map.get(query_ref), Some(&42));
        assert_eq!(map.get(non_tabular_ref), None);
    }

    #[test]
    fn value_axis_tag_solver_preserves_spaced_tags_and_clamps_pane_edges() {
        let mut scratch = super::ValueAxisTagScratch::default();
        scratch.raw_ys.extend_from_slice(&[2.0, 100.0, 198.0]);
        scratch.resolve(0.0, 200.0, None, 20.0, 1.0);
        assert_eq!(scratch.resolved_ys, vec![10.0, 100.0, 190.0]);
    }

    #[test]
    fn value_axis_tag_solver_separates_clustered_and_identical_tags_monotonically() {
        let mut scratch = super::ValueAxisTagScratch::default();
        scratch.raw_ys.extend_from_slice(&[100.0, 100.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert_eq!(scratch.resolved_ys.len(), 3);
        // Spacing is 20.0 centered symmetrically around 100.0.
        assert!((scratch.resolved_ys[0] - 80.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[1] - 100.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[2] - 120.0).abs() < 1e-9);

        // Out-of-order inputs preserve monotone vertical order by raw_y.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[106.0, 96.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert!(scratch.resolved_ys[1] + 20.0 - 1e-9 <= scratch.resolved_ys[2]);
        assert!(scratch.resolved_ys[2] + 20.0 - 1e-9 <= scratch.resolved_ys[0]);
    }

    #[test]
    fn value_axis_tag_solver_avoids_fixed_last_price_spills_at_edges_and_handles_degenerate_inputs()
    {
        let mut scratch = super::ValueAxisTagScratch::default();

        // 1. Tags equal to / near fixed last-price anchor stay clear of anchor by >= 20px.
        scratch
            .raw_ys
            .extend_from_slice(&[95.0, 100.0, 100.0, 104.0]);
        scratch.resolve(0.0, 300.0, Some((100.0, 19.0)), 19.0, 1.0);
        for &y in &scratch.resolved_ys {
            assert!(
                (y - 100.0).abs() >= 20.0 - 1e-9,
                "expected tag {y} clear of anchor 100.0"
            );
        }
        let mut sorted = scratch.resolved_ys.clone();
        sorted.sort_by(f64::total_cmp);
        for pair in sorted.windows(2) {
            assert!(pair[1] - pair[0] >= 20.0 - 1e-9, "overlap in {sorted:?}");
        }

        // 2. Anchor near top edge spills tags below when cap_above == 0.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[10.0, 12.0]);
        scratch.resolve(0.0, 200.0, Some((10.0, 19.0)), 19.0, 1.0);
        assert!(scratch.resolved_ys.iter().all(|&y| y >= 30.0 - 1e-9));
        assert!(scratch.resolved_ys[1] - scratch.resolved_ys[0] >= 20.0 - 1e-9);

        // 3. Anchor near bottom edge spills tags above when cap_below == 0.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[190.0, 188.0]);
        scratch.resolve(0.0, 200.0, Some((190.0, 19.0)), 19.0, 1.0);
        assert!(scratch.resolved_ys.iter().all(|&y| y <= 170.0 + 1e-9));
        assert!(scratch.resolved_ys[0] - scratch.resolved_ys[1] >= 20.0 - 1e-9);

        // 4. Overcrowded pane compresses gracefully inside [min_center, max_center].
        scratch.clear();
        scratch
            .raw_ys
            .extend_from_slice(&[20.0, 25.0, 30.0, 35.0, 40.0]);
        scratch.resolve(0.0, 60.0, None, 19.0, 1.0);
        for &y in &scratch.resolved_ys {
            assert!((9.5 - 1e-9..=50.5 + 1e-9).contains(&y));
        }
        assert!(scratch.resolved_ys.windows(2).all(|w| w[0] < w[1]));

        // 5. Collapsed pane shorter than one badge centers finite tags without NaN.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[2.0, 6.0]);
        scratch.resolve(0.0, 8.0, Some((4.0, 19.0)), 19.0, 1.0);
        assert_eq!(scratch.resolved_ys, vec![4.0, 4.0]);

        // 6. Non-finite entries pass through untouched without poisoning finite tags.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[f64::NAN, 100.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert!(scratch.resolved_ys[0].is_nan());
        assert!((scratch.resolved_ys[1] - 90.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[2] - 110.0).abs() < 1e-9);

        // 7. Taller fixed last-price obstacle (2-line subtitle pill) enforces full half-height clearance.
        let fixed_h = super::last_price_tag_height(12.0, 11.5, true);
        assert!(fixed_h > super::value_axis_tag_height(12.0));
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[98.0, 102.0]);
        scratch.resolve(0.0, 300.0, Some((100.0, fixed_h)), 19.0, 1.0);
        let min_clearance = fixed_h * 0.5 + 19.0 * 0.5 + 1.0;
        for &y in &scratch.resolved_ys {
            assert!(
                (y - 100.0).abs() >= min_clearance - 1e-9,
                "expected tag {y} clear of 2-line anchor by {min_clearance}"
            );
        }
    }

    #[test]
    fn logical_to_timestamp_handles_full_i64_span_without_saturation_bias() {
        use gpui_klinechart_core::{Bar, ChartModel, TimeScale};

        let mut model = ChartModel::new(TimeScale::new(10.0).unwrap());
        let bars = [
            Bar::new(i64::MIN, 1.0, 1.0, 1.0, 1.0, 1.0).unwrap(),
            Bar::new(i64::MAX, 2.0, 2.0, 2.0, 2.0, 1.0).unwrap(),
        ];
        model.store_mut().try_replace_all(&bars).unwrap();
        assert_eq!(super::logical_to_timestamp(&model, 0.0), Some(i64::MIN));
        assert_eq!(super::logical_to_timestamp(&model, 1.0), Some(i64::MAX));
        assert_eq!(super::logical_to_timestamp(&model, 0.5), Some(0));
        // Span exceeds i64::MAX, so infer_view_edge_steps returns None rather than
        // extrapolating with a saturated step.
        assert_eq!(super::logical_to_timestamp(&model, -10.0), None);
        assert_eq!(super::logical_to_timestamp(&model, 10.0), None);

        // Edge extrapolation with valid steps clamps cleanly to i64 bounds.
        let mut near_min = ChartModel::new(TimeScale::new(10.0).unwrap());
        near_min
            .store_mut()
            .try_replace_all(&[
                Bar::new(i64::MIN, 1.0, 1.0, 1.0, 1.0, 1.0).unwrap(),
                Bar::new(i64::MIN + 1_000, 2.0, 2.0, 2.0, 2.0, 1.0).unwrap(),
            ])
            .unwrap();
        assert_eq!(
            super::logical_to_timestamp(&near_min, -10.0),
            Some(i64::MIN)
        );

        let mut near_max = ChartModel::new(TimeScale::new(10.0).unwrap());
        near_max
            .store_mut()
            .try_replace_all(&[
                Bar::new(i64::MAX - 1_000, 1.0, 1.0, 1.0, 1.0, 1.0).unwrap(),
                Bar::new(i64::MAX, 2.0, 2.0, 2.0, 2.0, 1.0).unwrap(),
            ])
            .unwrap();
        assert_eq!(super::logical_to_timestamp(&near_max, 10.0), Some(i64::MAX));

        assert_eq!(super::add_f64_offset_i64(i64::MIN, -1e100), i64::MIN);
        assert_eq!(super::add_f64_offset_i64(i64::MAX, 1e100), i64::MAX);
    }

    #[test]
    fn series_frame_remains_copy_and_defaults_to_right_scale() {
        use super::SeriesFrame;
        use crate::pane::{PaneId, ValueScaleId};
        use crate::style::{LineStyle, SeriesStyle};
        use gpui_klinechart_core::ValueSeries;

        const fn assert_copy<T: Copy>() {}
        assert_copy::<SeriesFrame<'_>>();

        let mut series = ValueSeries::new();
        series.try_replace_all(&[(0, Some(1.0))]).unwrap();
        let pane = PaneId::Main;
        let idx = [Some(0)];
        let colors = [None];
        let style = SeriesStyle::Line(LineStyle::default());
        let frame = SeriesFrame::from_aligned(&pane, &series, &idx, style, &colors);
        let copied = frame;
        assert_eq!(copied.value_scale, &ValueScaleId::Right);
        let left_frame = frame.with_value_scale(&ValueScaleId::Left);
        assert_eq!(left_frame.value_scale, &ValueScaleId::Left);
    }
}
