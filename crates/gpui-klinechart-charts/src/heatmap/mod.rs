//! Monthly and daily calendar returns heatmap chart.
//!
//! Provides two rendering tiers:
//! - Tier A ([`paint_returns_heatmap`]): stateless read-only canvas painter
//!   for snapshot grids or custom hosts.
//! - Tier B ([`ReturnsHeatmapChart`]): interactive GPUI entity caching hit
//!   rectangles across hover moves with tooltips, hover callbacks, and click
//!   callbacks.

mod paint;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
};
use gpui_klinechart::{ChartRenderCache, Color, TrendPalette, ValueFormatter};

use self::paint::{
    HeatmapLayout, aggregate_monthly_from_daily, compute_heatmap_layout, paint_layout,
};
use crate::render_util::opt_arc_eq;
use crate::{ChartsError, DivergingColorScale};

const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
const DEFAULT_CELL_GAP: f32 = 3.0;
const DEFAULT_CELL_CORNER_RADIUS: f32 = 3.0;
const DEFAULT_LABEL_FONT_SIZE: f32 = 11.5;
const DEFAULT_MONTHLY_LIMIT: f64 = 0.08;

/// Single monthly return observation used in [`ReturnsHeatmapData::Monthly`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MonthlyReturnCell {
    /// Calendar year (e.g. `2025`).
    pub year: i32,
    /// Calendar month in `1..=12` (`1 = Jan`, `12 = Dec`).
    pub month: u8,
    /// Return value (fractional by default, e.g. `0.025` for `+2.5%`).
    pub value: f64,
}

impl MonthlyReturnCell {
    /// Creates a new [`MonthlyReturnCell`].
    #[must_use]
    pub const fn new(year: i32, month: u8, value: f64) -> Self {
        Self { year, month, value }
    }
}

/// Single daily return observation used in [`ReturnsHeatmapData::DailyCalendar`]
/// and [`monthly_returns_from_daily`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DailyReturnCell {
    /// Unix timestamp in milliseconds.
    pub timestamp: i64,
    /// Return value (fractional by default, e.g. `0.012` for `+1.2%`).
    pub value: f64,
}

impl DailyReturnCell {
    /// Creates a new [`DailyReturnCell`].
    #[must_use]
    pub const fn new(timestamp: i64, value: f64) -> Self {
        Self { timestamp, value }
    }
}

/// Dataset displayed by [`paint_returns_heatmap`] and [`ReturnsHeatmapChart`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ReturnsHeatmapData {
    /// Year-by-month matrix (`Jan..Dec`) with optional compounded `YTD` column.
    Monthly {
        /// Monthly return entries (invalid months and non-finite values are skipped).
        cells: Vec<MonthlyReturnCell>,
    },
    /// GitHub-style weekly calendar grid spanning up to the latest 53 weeks.
    DailyCalendar {
        /// Daily return entries in Unix milliseconds (non-finite values are skipped).
        cells: Vec<DailyReturnCell>,
    },
}

/// Compounds daily fractional returns into sorted `(year, month)` cells using
/// `prod(1.0 + r) - 1.0`.
///
/// Entries are assigned to calendar months via
/// [`gpui_klinechart::core::civil_time_parts`] with `tz_offset_seconds`.
/// Non-finite entries and entries whose growth factor overflows are skipped.
/// Multiple entries falling in the same day or month compound cleanly together.
#[must_use]
pub fn monthly_returns_from_daily(
    daily: &[DailyReturnCell],
    tz_offset_seconds: i64,
) -> Vec<MonthlyReturnCell> {
    aggregate_monthly_from_daily(daily, tz_offset_seconds)
}

/// Resolved cell hit rectangle and display metadata returned by hover/click
/// callbacks and [`ReturnsHeatmapChart::hovered_cell`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct HeatmapCellHit {
    /// Primary cell label (e.g. `"Mar 2025"`, `"2025 YTD"`, or `"2025-03-14"`).
    pub label: String,
    /// Optional secondary descriptor (e.g. `"2025-03"`, `"12 months"`, or `"Friday"`).
    pub sub_label: Option<String>,
    /// Finite cell value (return fraction by default).
    pub value: f64,
    /// `true` for compounded summary columns such as `YTD`.
    pub is_summary: bool,
    /// Left edge of the cell in element-local logical pixels.
    pub x: f32,
    /// Top edge of the cell in element-local logical pixels.
    pub y: f32,
    /// Cell width in logical pixels.
    pub width: f32,
    /// Cell height in logical pixels.
    pub height: f32,
}

/// Visual, layout, and interaction configuration for [`ReturnsHeatmapChart`]
/// and [`paint_returns_heatmap`].
///
/// Formatters are `Arc`-shared and `Send + Sync`, so equality compares them by
/// pointer identity (`Arc::ptr_eq`) and `serde` skips them.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct HeatmapStyle {
    /// Continuous diverging color scale mapping cell values to fill colors.
    pub color_scale: DivergingColorScale,
    /// Canvas background color painted behind the grid and chrome.
    pub background: Color,
    /// Foreground color used for year, month, weekday, and legend labels.
    pub header_text_color: Color,
    /// Outline color drawn around the hovered cell.
    pub hover_border_color: Color,
    /// Background color for the hover tooltip card.
    pub tooltip_bg: Color,
    /// Border color for the hover tooltip card.
    pub tooltip_border: Color,
    /// Primary text color inside the hover tooltip card.
    pub tooltip_text_color: Color,
    /// Muted/secondary text color inside the hover tooltip card.
    pub tooltip_muted_text_color: Color,
    /// Gap in logical pixels between adjacent cells.
    pub cell_gap: f32,
    /// Corner radius in logical pixels applied to rendered cells.
    pub cell_corner_radius: f32,
    /// Whether numeric return labels are drawn inside cells large enough to fit them.
    pub show_cell_values: bool,
    /// Whether the compounded `YTD` summary column is appended in monthly mode.
    pub show_ytd: bool,
    /// Whether the diverging gradient color-bar legend is drawn below the grid.
    pub show_color_bar: bool,
    /// Whether hover tooltips are rendered for the active cell.
    pub show_tooltip: bool,
    /// Whether values are formatted as percentages (`true`: `0.025` -> `"+2.5%"`).
    pub as_percentage: bool,
    /// Fixed UTC offset in seconds used to bucket daily calendar timestamps.
    pub time_zone_offset_seconds: i64,
    /// Font family passed to GPUI text shaping.
    pub font_family: String,
    /// Base font size in logical pixels (must be finite and strictly positive).
    pub label_font_size: f32,
    /// Optional custom value formatter for cell labels, color bar, and tooltips.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
}

impl fmt::Debug for HeatmapStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeatmapStyle")
            .field("color_scale", &self.color_scale)
            .field("background", &self.background)
            .field("header_text_color", &self.header_text_color)
            .field("hover_border_color", &self.hover_border_color)
            .field("tooltip_bg", &self.tooltip_bg)
            .field("tooltip_border", &self.tooltip_border)
            .field("tooltip_text_color", &self.tooltip_text_color)
            .field("tooltip_muted_text_color", &self.tooltip_muted_text_color)
            .field("cell_gap", &self.cell_gap)
            .field("cell_corner_radius", &self.cell_corner_radius)
            .field("show_cell_values", &self.show_cell_values)
            .field("show_ytd", &self.show_ytd)
            .field("show_color_bar", &self.show_color_bar)
            .field("show_tooltip", &self.show_tooltip)
            .field("as_percentage", &self.as_percentage)
            .field("time_zone_offset_seconds", &self.time_zone_offset_seconds)
            .field("font_family", &self.font_family)
            .field("label_font_size", &self.label_font_size)
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<formatter>"),
            )
            .finish()
    }
}

impl PartialEq for HeatmapStyle {
    fn eq(&self, other: &Self) -> bool {
        self.color_scale == other.color_scale
            && self.background == other.background
            && self.header_text_color == other.header_text_color
            && self.hover_border_color == other.hover_border_color
            && self.tooltip_bg == other.tooltip_bg
            && self.tooltip_border == other.tooltip_border
            && self.tooltip_text_color == other.tooltip_text_color
            && self.tooltip_muted_text_color == other.tooltip_muted_text_color
            && self.cell_gap == other.cell_gap
            && self.cell_corner_radius == other.cell_corner_radius
            && self.show_cell_values == other.show_cell_values
            && self.show_ytd == other.show_ytd
            && self.show_color_bar == other.show_color_bar
            && self.show_tooltip == other.show_tooltip
            && self.as_percentage == other.as_percentage
            && self.time_zone_offset_seconds == other.time_zone_offset_seconds
            && self.font_family == other.font_family
            && self.label_font_size == other.label_font_size
            && opt_arc_eq(&self.value_formatter, &other.value_formatter)
    }
}

impl Default for HeatmapStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl HeatmapStyle {
    /// Creates a dark-surface heatmap preset with a `±8%` diverging scale.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            color_scale: DivergingColorScale::dark(
                TrendPalette::green_up_dark(),
                DEFAULT_MONTHLY_LIMIT,
            ),
            background: Color::from_rgb_hex(0x0d1117),
            header_text_color: Color::from_rgb_hex(0x9aa6b8),
            hover_border_color: Color::from_rgb_hex(0xf0f6fc),
            tooltip_bg: Color::rgba(0x13, 0x19, 0x24, 244),
            tooltip_border: Color::from_rgb_hex(0x334155),
            tooltip_text_color: Color::from_rgb_hex(0xf1f5f9),
            tooltip_muted_text_color: Color::from_rgb_hex(0x94a3b8),
            cell_gap: DEFAULT_CELL_GAP,
            cell_corner_radius: DEFAULT_CELL_CORNER_RADIUS,
            show_cell_values: true,
            show_ytd: true,
            show_color_bar: true,
            show_tooltip: true,
            as_percentage: true,
            time_zone_offset_seconds: 0,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            value_formatter: None,
        }
    }

    /// Creates a light-surface heatmap preset with a `±8%` diverging scale.
    #[must_use]
    pub fn light() -> Self {
        Self {
            color_scale: DivergingColorScale::light(
                TrendPalette::green_up_light(),
                DEFAULT_MONTHLY_LIMIT,
            ),
            background: Color::from_rgb_hex(0xf6f8fa),
            header_text_color: Color::from_rgb_hex(0x57606a),
            hover_border_color: Color::from_rgb_hex(0x111827),
            tooltip_bg: Color::rgba(0xff, 0xff, 0xff, 248),
            tooltip_border: Color::from_rgb_hex(0xcbd5e1),
            tooltip_text_color: Color::from_rgb_hex(0x0f172a),
            tooltip_muted_text_color: Color::from_rgb_hex(0x64748b),
            cell_gap: DEFAULT_CELL_GAP,
            cell_corner_radius: DEFAULT_CELL_CORNER_RADIUS,
            show_cell_values: true,
            show_ytd: true,
            show_color_bar: true,
            show_tooltip: true,
            as_percentage: true,
            time_zone_offset_seconds: 0,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            value_formatter: None,
        }
    }

    /// Updates [`DivergingColorScale::palette`] on [`Self::color_scale`].
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.color_scale = self.color_scale.with_trend_palette(palette);
        self
    }

    /// Sets the diverging color domain `(min, center, max)`.
    #[must_use]
    pub fn with_color_domain(mut self, min: f64, center: f64, max: f64) -> Self {
        self.color_scale = self.color_scale.with_domain(min, center, max);
        self
    }

    /// Sets [`Self::cell_gap`].
    #[must_use]
    pub const fn with_cell_gap(mut self, gap: f32) -> Self {
        self.cell_gap = gap;
        self
    }

    /// Sets [`Self::cell_corner_radius`].
    #[must_use]
    pub const fn with_cell_corner_radius(mut self, radius: f32) -> Self {
        self.cell_corner_radius = radius;
        self
    }

    /// Sets [`Self::show_cell_values`].
    #[must_use]
    pub const fn with_show_cell_values(mut self, show: bool) -> Self {
        self.show_cell_values = show;
        self
    }

    /// Sets [`Self::show_ytd`].
    #[must_use]
    pub const fn with_show_ytd(mut self, show: bool) -> Self {
        self.show_ytd = show;
        self
    }

    /// Sets [`Self::show_color_bar`].
    #[must_use]
    pub const fn with_show_color_bar(mut self, show: bool) -> Self {
        self.show_color_bar = show;
        self
    }

    /// Sets [`Self::show_tooltip`].
    #[must_use]
    pub const fn with_show_tooltip(mut self, show: bool) -> Self {
        self.show_tooltip = show;
        self
    }

    /// Sets [`Self::as_percentage`].
    #[must_use]
    pub const fn with_as_percentage(mut self, as_percentage: bool) -> Self {
        self.as_percentage = as_percentage;
        self
    }

    /// Sets [`Self::time_zone_offset_seconds`].
    #[must_use]
    pub const fn with_time_zone_offset_seconds(mut self, offset_seconds: i64) -> Self {
        self.time_zone_offset_seconds = offset_seconds;
        self
    }

    /// Sets tooltip background, border, primary text, and muted text colors.
    #[must_use]
    pub const fn with_tooltip_colors(
        mut self,
        bg: Color,
        border: Color,
        text: Color,
        muted_text: Color,
    ) -> Self {
        self.tooltip_bg = bg;
        self.tooltip_border = border;
        self.tooltip_text_color = text;
        self.tooltip_muted_text_color = muted_text;
        self
    }

    /// Sets [`Self::value_formatter`].
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = formatter;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Validates color domain and numeric layout fields.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidColorDomain`],
    /// [`ChartsError::InvalidNonNegativeValue`], or
    /// [`ChartsError::InvalidPositiveValue`] when any field is invalid.
    pub fn validate(&self) -> Result<(), ChartsError> {
        self.color_scale.validate()?;
        if !self.cell_gap.is_finite() || self.cell_gap < 0.0 {
            return Err(ChartsError::InvalidNonNegativeValue {
                field: "cell_gap",
                value: self.cell_gap,
            });
        }
        if !self.cell_corner_radius.is_finite() || self.cell_corner_radius < 0.0 {
            return Err(ChartsError::InvalidNonNegativeValue {
                field: "cell_corner_radius",
                value: self.cell_corner_radius,
            });
        }
        if !self.label_font_size.is_finite() || self.label_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "label_font_size",
                value: self.label_font_size,
            });
        }
        Ok(())
    }
}

/// Stateless read-only painter for monthly and daily calendar returns heatmaps.
///
/// Silently returns if `style.validate()` fails or `bounds` is empty or
/// non-finite. Every cell, header label, color bar, and tooltip is clipped to
/// its bounds via `ContentMask`.
#[allow(clippy::too_many_arguments)]
pub fn paint_returns_heatmap(
    data: &ReturnsHeatmapData,
    style: &HeatmapStyle,
    hovered_cell: Option<&HeatmapCellHit>,
    cursor_local: Option<(f32, f32)>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return;
    }
    let layout = compute_heatmap_layout(data, style, width, height);
    paint_layout(
        &layout,
        style,
        hovered_cell,
        cursor_local,
        bounds,
        None,
        window,
        cx,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutCacheKey {
    data_revision: u64,
    style_revision: u64,
    width_q: u32,
    height_q: u32,
}

struct CachedLayout {
    key: LayoutCacheKey,
    layout: HeatmapLayout,
}

struct HeatmapSharedState {
    data: ReturnsHeatmapData,
    style: HeatmapStyle,
    data_revision: u64,
    style_revision: u64,
    cache: Option<CachedLayout>,
    last_bounds: Option<Bounds<Pixels>>,
    hovered_index: Option<usize>,
    cursor_local: Option<(f32, f32)>,
}

impl HeatmapSharedState {
    fn ensure_layout(&mut self, bounds: Bounds<Pixels>) -> bool {
        self.last_bounds = Some(bounds);
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let width_q = if w.is_finite() && w > 0.0 {
            (w * 2.0).round() as u32
        } else {
            0
        };
        let height_q = if h.is_finite() && h > 0.0 {
            (h * 2.0).round() as u32
        } else {
            0
        };
        let key = LayoutCacheKey {
            data_revision: self.data_revision,
            style_revision: self.style_revision,
            width_q,
            height_q,
        };
        let cache_hit = match &self.cache {
            Some(entry) => entry.key == key,
            None => false,
        };
        if cache_hit {
            return false;
        }
        let had_hover = self.hovered_index.is_some() || self.cursor_local.is_some();
        let prev_size = self
            .cache
            .as_ref()
            .map(|entry| (entry.key.width_q, entry.key.height_q));
        let layout = compute_heatmap_layout(&self.data, &self.style, w.max(0.0), h.max(0.0));
        self.cache = Some(CachedLayout { key, layout });
        let resized = prev_size.is_some_and(|s| s != (width_q, height_q));
        if resized && had_hover {
            self.hovered_index = None;
            self.cursor_local = None;
            return true;
        }
        if let Some(idx) = self.hovered_index {
            let still_valid = match &self.cache {
                Some(entry) => idx < entry.layout.hits.len(),
                None => false,
            };
            if !still_valid {
                self.hovered_index = None;
                self.cursor_local = None;
                return true;
            }
        }
        false
    }

    fn hit_test_window(
        &self,
        position: gpui_kit::Point<Pixels>,
    ) -> Option<(usize, (f32, f32), HeatmapCellHit)> {
        let bounds = self.last_bounds?;
        let lx = f32::from(position.x - bounds.origin.x);
        let ly = f32::from(position.y - bounds.origin.y);
        if !lx.is_finite() || !ly.is_finite() {
            return None;
        }
        let entry = self.cache.as_ref()?;
        let idx = entry.layout.hit_test(lx, ly)?;
        let hit = entry.layout.hits.get(idx)?.clone();
        Some((idx, (lx, ly), hit))
    }

    fn clear_hover(&mut self) -> bool {
        let changed = self.hovered_index.is_some() || self.cursor_local.is_some();
        self.hovered_index = None;
        self.cursor_local = None;
        changed
    }
}

type HoverCallback = Box<dyn Fn(Option<&HeatmapCellHit>)>;
type ClickCallback = Box<dyn Fn(&HeatmapCellHit)>;

/// Native GPUI events emitted by [`ReturnsHeatmapChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ReturnsHeatmapEvent {
    /// The hovered cell changed (`None` when leaving the grid or resetting layout).
    HoverChanged(Option<HeatmapCellHit>),
    /// A populated cell was clicked.
    Clicked(HeatmapCellHit),
}

/// Interactive GPUI returns heatmap entity with cached hit rectangles, hover
/// highlighting, edge-clamped tooltips, and hover/click callbacks.
pub struct ReturnsHeatmapChart {
    state: Rc<RefCell<HeatmapSharedState>>,
    text_cache: Rc<ChartRenderCache>,
    on_hover: Option<HoverCallback>,
    on_click: Option<ClickCallback>,
    // Mirror of the currently hovered hit so `hovered_cell(&self)` returns
    // `Option<&HeatmapCellHit>` without exposing an internal `RefCell` borrow.
    hovered_snapshot: Option<HeatmapCellHit>,
}

impl EventEmitter<ReturnsHeatmapEvent> for ReturnsHeatmapChart {}

impl ReturnsHeatmapChart {
    /// Creates a new interactive returns heatmap entity after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`HeatmapStyle::validate`] fails.
    pub fn try_new(
        data: ReturnsHeatmapData,
        style: HeatmapStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(data, style, cx))
    }

    /// Creates a new interactive returns heatmap entity from `data` and `style`.
    ///
    /// Accepts any `style` without calling [`HeatmapStyle::validate`]; if
    /// invalid, painting is a silent no-op without painting a background until
    /// a valid style is applied via [`Self::try_set_style`].
    #[must_use]
    pub fn new(data: ReturnsHeatmapData, style: HeatmapStyle, _cx: &mut Context<Self>) -> Self {
        Self {
            state: Rc::new(RefCell::new(HeatmapSharedState {
                data,
                style,
                data_revision: 1,
                style_revision: 1,
                cache: None,
                last_bounds: None,
                hovered_index: None,
                cursor_local: None,
            })),
            text_cache: Rc::new(ChartRenderCache::new()),
            on_hover: None,
            on_click: None,
            hovered_snapshot: None,
        }
    }

    /// Replaces the heatmap dataset, invalidates cached layout, clears active
    /// hover state, and schedules a repaint.
    pub fn set_data(&mut self, data: ReturnsHeatmapData, cx: &mut Context<Self>) {
        let hover_changed = {
            let mut state = self.state.borrow_mut();
            state.data = data;
            state.data_revision = state.data_revision.wrapping_add(1);
            state.cache = None;
            state.clear_hover()
        };
        if hover_changed {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        cx.notify();
    }

    /// Validates and applies a new [`HeatmapStyle`] atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `style.validate()` fails.
    pub fn try_set_style(
        &mut self,
        style: HeatmapStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let hover_changed = {
            let mut state = self.state.borrow_mut();
            state.style = style;
            state.style_revision = state.style_revision.wrapping_add(1);
            state.cache = None;
            state.clear_hover()
        };
        if hover_changed {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        cx.notify();
        Ok(())
    }

    /// Returns a cloned snapshot of the active [`HeatmapStyle`].
    #[must_use]
    pub fn style(&self) -> HeatmapStyle {
        self.state.borrow().style.clone()
    }

    /// Returns a cloned snapshot of the active [`ReturnsHeatmapData`].
    #[must_use]
    pub fn data(&self) -> ReturnsHeatmapData {
        self.state.borrow().data.clone()
    }

    /// Returns the currently hovered cell hit, if any.
    #[must_use]
    pub fn hovered_cell(&self) -> Option<&HeatmapCellHit> {
        self.hovered_snapshot.as_ref()
    }

    /// Registers a callback fired whenever the hovered cell changes.
    pub fn on_hover(&mut self, callback: impl Fn(Option<&HeatmapCellHit>) + 'static) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback fired when a populated cell is clicked.
    pub fn on_click(&mut self, callback: impl Fn(&HeatmapCellHit) + 'static) -> &mut Self {
        self.on_click = Some(Box::new(callback));
        self
    }

    fn fire_hover(&self, hit: Option<&HeatmapCellHit>, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_hover {
            cb(hit);
        }
        cx.emit(ReturnsHeatmapEvent::HoverChanged(hit.cloned()));
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (index_changed, should_notify, new_hit) = {
            let mut state = self.state.borrow_mut();
            let hit = state.hit_test_window(event.position);
            let show_tooltip = state.style.show_tooltip;
            match hit {
                Some((idx, local, cell_hit)) => {
                    let prev_idx = state.hovered_index;
                    let prev_cursor = state.cursor_local;
                    state.hovered_index = Some(idx);
                    state.cursor_local = Some(local);
                    let idx_changed = prev_idx != Some(idx);
                    let cursor_moved = prev_cursor != Some(local);
                    (
                        idx_changed,
                        idx_changed || (show_tooltip && cursor_moved),
                        Some(cell_hit),
                    )
                }
                None => {
                    let cleared = state.clear_hover();
                    (cleared, cleared, None)
                }
            }
        };

        if index_changed {
            self.hovered_snapshot = new_hit;
            let snapshot_ref = self.hovered_snapshot.clone();
            self.fire_hover(snapshot_ref.as_ref(), cx);
        }
        if should_notify {
            cx.notify();
        }
    }

    fn handle_hover_boundary(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *hovered {
            return;
        }
        let cleared = self.state.borrow_mut().clear_hover();
        if cleared {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
            cx.notify();
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hit = {
            let state = self.state.borrow();
            state.hit_test_window(event.position).map(|(_, _, h)| h)
        };
        if let Some(cell_hit) = hit {
            if let Some(cb) = &self.on_click {
                cb(&cell_hit);
            }
            cx.emit(ReturnsHeatmapEvent::Clicked(cell_hit));
            cx.notify();
        }
    }
}

impl Render for ReturnsHeatmapChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state_prepaint = self.state.clone();
        let state_paint = self.state.clone();
        let text_cache = Rc::clone(&self.text_cache);
        let weak_for_sync = cx.entity().downgrade();

        div()
            .id(("returns-heatmap-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_boundary))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        let hover_invalidated = state_prepaint.borrow_mut().ensure_layout(bounds);
                        if hover_invalidated {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    if chart.state.borrow().hovered_index.is_none()
                                        && chart.hovered_snapshot.take().is_some()
                                    {
                                        chart.fire_hover(None, cx);
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    move |bounds, (), window, cx| {
                        let state = state_paint.borrow();
                        if let Some(entry) = &state.cache {
                            let hovered = state
                                .hovered_index
                                .and_then(|idx| entry.layout.hits.get(idx));
                            paint_layout(
                                &entry.layout,
                                &state.style,
                                hovered,
                                state.cursor_local,
                                bounds,
                                Some(text_cache.as_ref()),
                                window,
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Entity, InputEvent as _, TestAppContext, point, px, size};
    use gpui_klinechart::core::civil_time_parts;

    fn utc_ms(year: i64, month: u32, day: u32, hour: u32) -> i64 {
        let y = year - i64::from(month <= 2);
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = i64::from(month);
        let mp = m + if m > 2 { -3 } else { 9 };
        let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        days * 86_400_000 + i64::from(hour) * 3_600_000
    }

    #[test]
    fn monthly_returns_from_daily_compounds_and_respects_timezone() {
        let daily = vec![
            // 2025-01-31 20:00 UTC -> Jan in UTC, Feb 1 04:00 in UTC+8!
            DailyReturnCell::new(utc_ms(2025, 1, 31, 20), 0.10),
            // Two entries in Jan 2025 UTC (same day compounds cleanly).
            DailyReturnCell::new(utc_ms(2025, 1, 15, 12), 0.05),
            DailyReturnCell::new(utc_ms(2025, 1, 15, 16), -0.02),
            // Non-finite entries skipped safely.
            DailyReturnCell::new(utc_ms(2025, 1, 20, 12), f64::NAN),
            DailyReturnCell::new(utc_ms(2025, 1, 21, 12), f64::INFINITY),
            DailyReturnCell::new(utc_ms(2025, 2, 10, 12), -0.04),
            DailyReturnCell::new(utc_ms(2024, 12, 31, 12), 0.03),
        ];

        // UTC: 2024-12 (+3%), 2025-01 ((1.05)*(0.98)*(1.10)-1), 2025-02 (-4%).
        let utc = monthly_returns_from_daily(&daily, 0);
        assert_eq!(utc.len(), 3);
        assert_eq!((utc[0].year, utc[0].month), (2024, 12));
        assert!((utc[0].value - 0.03).abs() < 1e-12);
        assert_eq!((utc[1].year, utc[1].month), (2025, 1));
        let expected_jan = 1.05 * 0.98 * 1.10 - 1.0;
        assert!((utc[1].value - expected_jan).abs() < 1e-12);
        assert_eq!((utc[2].year, utc[2].month), (2025, 2));
        assert!((utc[2].value - (-0.04)).abs() < 1e-12);

        // UTC+8: 2025-01-31 20:00 UTC moves into 2025-02!
        let utc8 = monthly_returns_from_daily(&daily, 8 * 3600);
        assert_eq!(utc8.len(), 3);
        let expected_jan_8 = 1.05 * 0.98 - 1.0;
        let expected_feb_8 = 1.10 * 0.96 - 1.0;
        assert!((utc8[1].value - expected_jan_8).abs() < 1e-12);
        assert!((utc8[2].value - expected_feb_8).abs() < 1e-12);

        assert!(monthly_returns_from_daily(&[], 0).is_empty());
        assert!(
            monthly_returns_from_daily(&[DailyReturnCell::new(utc_ms(2025, 1, 1, 0), f64::MAX)], 0)
                .len()
                == 1
        );
    }

    #[test]
    fn monthly_layout_sorts_years_desc_and_compounds_ytd() {
        let data = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2024, 1, 0.10),
                MonthlyReturnCell::new(2024, 2, -0.05),
                MonthlyReturnCell::new(2025, 1, 0.04),
                // Invalid months & non-finite values ignored safely.
                MonthlyReturnCell::new(2025, 0, 0.99),
                MonthlyReturnCell::new(2025, 13, 0.99),
                MonthlyReturnCell::new(2025, 3, f64::NAN),
                MonthlyReturnCell::new(2025, 4, f64::NEG_INFINITY),
            ],
        };
        let style = HeatmapStyle::dark().with_show_ytd(true);
        let layout = compute_heatmap_layout(&data, &style, 960.0, 320.0);
        assert!(layout.empty_message.is_none());

        // Top row is 2025 (newest first).
        let ytd_2025 = layout
            .hits
            .iter()
            .find(|h| h.label == "2025 YTD")
            .expect("2025 YTD cell");
        let ytd_2024 = layout
            .hits
            .iter()
            .find(|h| h.label == "2024 YTD")
            .expect("2024 YTD cell");
        assert!(ytd_2025.is_summary && ytd_2024.is_summary);
        assert!(ytd_2025.y < ytd_2024.y);
        assert!((ytd_2025.value - 0.04).abs() < 1e-12);
        assert!((ytd_2024.value - (1.10 * 0.95 - 1.0)).abs() < 1e-12);

        // Invalid months produced no hit.
        assert_eq!(layout.hits.len(), 5); // 3 valid months + 2 YTDs

        // Turning off YTD drops summary cells.
        let no_ytd = compute_heatmap_layout(&data, &style.with_show_ytd(false), 960.0, 320.0);
        assert_eq!(no_ytd.hits.len(), 3);
        assert!(no_ytd.hits.iter().all(|h| !h.is_summary));
    }

    #[test]
    fn daily_calendar_weekday_alignment_and_bounds() {
        let thursday = utc_ms(1970, 1, 1, 0);
        assert_eq!(paint::weekday_mon0(paint::local_day_index(thursday, 0)), 3);
        let monday = utc_ms(2025, 1, 6, 12); // Verified Monday
        assert_eq!(paint::weekday_mon0(paint::local_day_index(monday, 0)), 0);
        let sunday = utc_ms(2025, 1, 12, 12); // Verified Sunday
        assert_eq!(paint::weekday_mon0(paint::local_day_index(sunday, 0)), 6);

        // Pre-epoch date alignment check.
        let pre_epoch_sun = utc_ms(1969, 12, 28, 0);
        assert_eq!(
            paint::weekday_mon0(paint::local_day_index(pre_epoch_sun, 0)),
            6
        );

        let data = ReturnsHeatmapData::DailyCalendar {
            cells: vec![
                DailyReturnCell::new(monday, 0.015),
                DailyReturnCell::new(sunday, -0.02),
                DailyReturnCell::new(utc_ms(2025, 1, 8, 12), f64::NAN),
            ],
        };
        let style = HeatmapStyle::dark();
        let layout = compute_heatmap_layout(&data, &style, 800.0, 260.0);
        assert_eq!(layout.hits.len(), 2);
        let mon_hit = layout
            .hits
            .iter()
            .find(|h| h.label == "2025-01-06")
            .expect("monday cell");
        let sun_hit = layout
            .hits
            .iter()
            .find(|h| h.label == "2025-01-12")
            .expect("sunday cell");
        assert_eq!(mon_hit.sub_label.as_deref(), Some("Monday"));
        assert_eq!(sun_hit.sub_label.as_deref(), Some("Sunday"));
        assert_eq!(mon_hit.x, sun_hit.x);
        assert!(mon_hit.y < sun_hit.y);

        // Confirm civil_time_parts agrees with utc_ms helper.
        let (yr, mo, dom, _, _, _, _) = civil_time_parts(monday, 0);
        assert_eq!((yr, mo, dom), (2025, 1, 6));
    }

    #[test]
    fn empty_invalid_single_cell_and_tiny_bounds_never_panic() {
        let style = HeatmapStyle::dark();
        let empty_monthly = ReturnsHeatmapData::Monthly { cells: Vec::new() };
        let empty_daily = ReturnsHeatmapData::DailyCalendar { cells: Vec::new() };
        let invalid_monthly = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2025, 0, 0.1),
                MonthlyReturnCell::new(2025, 13, 0.1),
                MonthlyReturnCell::new(2025, 5, f64::NAN),
            ],
        };
        let single_monthly = ReturnsHeatmapData::Monthly {
            cells: vec![MonthlyReturnCell::new(2025, 6, 0.02)],
        };
        let single_daily = ReturnsHeatmapData::DailyCalendar {
            cells: vec![DailyReturnCell::new(utc_ms(2025, 6, 10, 12), -0.01)],
        };

        for data in [
            &empty_monthly,
            &empty_daily,
            &invalid_monthly,
            &single_monthly,
            &single_daily,
        ] {
            for (w, h) in [
                (0.0, 0.0),
                (-10.0, 50.0),
                (f32::NAN, 100.0),
                (8.0, 8.0),
                (40.0, 30.0),
                (800.0, 400.0),
            ] {
                let layout = compute_heatmap_layout(data, &style, w, h);
                for cell in &layout.cells {
                    assert!(cell.width >= 0.0 && cell.height >= 0.0);
                    assert!(cell.x.is_finite() && cell.y.is_finite());
                }
            }
        }
        assert!(
            compute_heatmap_layout(&invalid_monthly, &style, 400.0, 200.0)
                .empty_message
                .is_some()
        );
    }

    #[test]
    fn style_validate_checks_all_constraints() {
        assert!(HeatmapStyle::dark().validate().is_ok());
        assert!(HeatmapStyle::light().validate().is_ok());
        assert!(
            HeatmapStyle::dark()
                .with_color_domain(0.0, 0.0, 0.1)
                .validate()
                .is_err()
        );
        assert!(HeatmapStyle::dark().with_cell_gap(-0.5).validate().is_err());
        assert!(
            HeatmapStyle::dark()
                .with_cell_gap(f32::NAN)
                .validate()
                .is_err()
        );
        assert!(
            HeatmapStyle::dark()
                .with_cell_corner_radius(-1.0)
                .validate()
                .is_err()
        );

        let mut bad_font = HeatmapStyle::dark();
        bad_font.label_font_size = 0.0;
        assert!(bad_font.validate().is_err());

        let mut inf_font = HeatmapStyle::dark();
        inf_font.label_font_size = f32::INFINITY;
        assert!(inf_font.validate().is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_data_and_style() {
        use std::sync::Arc;

        let monthly = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2024, 12, 0.032),
                MonthlyReturnCell::new(2025, 1, -0.015),
            ],
        };
        let m_json = serde_json::to_string(&monthly).unwrap();
        assert_eq!(
            serde_json::from_str::<ReturnsHeatmapData>(&m_json).unwrap(),
            monthly
        );

        let daily = ReturnsHeatmapData::DailyCalendar {
            cells: vec![DailyReturnCell::new(utc_ms(2025, 3, 14, 12), 0.008)],
        };
        let d_json = serde_json::to_string(&daily).unwrap();
        assert_eq!(
            serde_json::from_str::<ReturnsHeatmapData>(&d_json).unwrap(),
            daily
        );

        let style = HeatmapStyle::light()
            .with_color_domain(-0.10, 0.0, 0.12)
            .with_tooltip_colors(
                Color::rgba(0x10, 0x18, 0x28, 240),
                Color::from_rgb_hex(0x334155),
                Color::from_rgb_hex(0xf8fafc),
                Color::from_rgb_hex(0x94a3b8),
            )
            .with_cell_gap(4.0)
            .with_cell_corner_radius(2.0)
            .with_show_cell_values(false)
            .with_show_ytd(false)
            .with_show_color_bar(false)
            .with_show_tooltip(false)
            .with_as_percentage(false)
            .with_time_zone_offset_seconds(8 * 3600)
            .with_value_formatter(Some(Arc::new(|v| format!("{v:.2}"))));
        let s_json = serde_json::to_string(&style).unwrap();
        let decoded: HeatmapStyle = serde_json::from_str(&s_json).unwrap();
        assert!(decoded.value_formatter.is_none());
        assert_eq!(decoded.color_scale, style.color_scale);
        assert_eq!(decoded.tooltip_bg, style.tooltip_bg);
        assert_eq!(decoded.tooltip_border, style.tooltip_border);
        assert_eq!(decoded.tooltip_text_color, style.tooltip_text_color);
        assert_eq!(
            decoded.tooltip_muted_text_color,
            style.tooltip_muted_text_color
        );
        assert_eq!(decoded.cell_gap, 4.0);
        assert_eq!(decoded.cell_corner_radius, 2.0);
        assert!(!decoded.show_cell_values);
        assert!(!decoded.show_ytd);
        assert!(!decoded.show_color_bar);
        assert!(!decoded.show_tooltip);
        assert!(!decoded.as_percentage);
        assert_eq!(decoded.time_zone_offset_seconds, 8 * 3600);

        let default_decoded: HeatmapStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(default_decoded, HeatmapStyle::default());
    }

    struct HeatmapHost {
        chart: Entity<ReturnsHeatmapChart>,
    }

    impl Render for HeatmapHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn headless_entity_render_hover_click_and_mode_switch(cx: &mut TestAppContext) {
        let hover_log = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
        let click_log = Rc::new(RefCell::new(Vec::<String>::new()));

        let monthly = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2024, 1, 0.03),
                MonthlyReturnCell::new(2024, 2, -0.02),
                MonthlyReturnCell::new(2025, 1, 0.05),
            ],
        };

        let chart = cx.update(|cx| {
            let h_log = hover_log.clone();
            let c_log = click_log.clone();
            cx.new(|cx| {
                let mut chart = ReturnsHeatmapChart::new(monthly, HeatmapStyle::dark(), cx);
                chart
                    .on_hover(move |hit| {
                        h_log.borrow_mut().push(hit.map(|h| h.label.clone()));
                    })
                    .on_click(move |hit| {
                        c_log.borrow_mut().push(hit.label.clone());
                    });
                chart
            })
        });

        let win_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(360.0)), move |_, _| HeatmapHost {
            chart: win_chart,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial monthly draw");

        let hit_pt = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let hit = state
                .cache
                .as_ref()
                .unwrap()
                .layout
                .hits
                .iter()
                .find(|h| h.label == "Jan 2025")
                .unwrap();
            point(px(hit.x + hit.width * 0.5), px(hit.y + hit.height * 0.5))
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: hit_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: MouseButton::Left,
                    position: hit_pt,
                    modifiers: gpui_kit::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("monthly hover and click");

        assert_eq!(
            chart.read_with(cx, |c, _| c.hovered_cell().map(|h| h.label.clone())),
            Some("Jan 2025".to_owned())
        );
        assert!(click_log.borrow().contains(&"Jan 2025".to_owned()));
        assert!(!hover_log.borrow().is_empty());

        // Atomic validation rejects invalid style without mutating state.
        let prev = chart.read_with(cx, |c, _| c.style());
        let err = chart.update(cx, |c, cx| {
            c.try_set_style(HeatmapStyle::dark().with_cell_gap(-1.0), cx)
        });
        assert!(err.is_err());
        assert_eq!(chart.read_with(cx, |c, _| c.style()), prev);

        // Switch to DailyCalendar mode: hover clears and daily cells render cleanly.
        let daily_data = ReturnsHeatmapData::DailyCalendar {
            cells: (0..40)
                .map(|i| {
                    DailyReturnCell::new(
                        utc_ms(2025, 1, 6, 12) + i * 86_400_000,
                        0.005 * ((i % 5) as f64 - 2.0),
                    )
                })
                .collect(),
        };
        chart.update(cx, |c, cx| {
            c.set_data(daily_data, cx);
        });
        assert!(chart.read_with(cx, |c, _| c.hovered_cell().is_none()));
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("daily calendar draw");

        let daily_pt = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let hit = state.cache.as_ref().unwrap().layout.hits.first().unwrap();
            point(px(hit.x + hit.width * 0.5), px(hit.y + hit.height * 0.5))
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: daily_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("daily hover draw");
        assert_eq!(
            chart.read_with(cx, |c, _| c.hovered_cell().map(|h| h.label.clone())),
            Some("2025-01-06".to_owned())
        );

        // Moving to an empty region clears hover.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: point(px(2.0), px(2.0)),
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("clear hover draw");
        assert!(chart.read_with(cx, |c, _| c.hovered_cell().is_none()));
    }

    #[test]
    fn explicit_tooltip_colors_and_compounding_overflow_poisons_cell() {
        let style = HeatmapStyle::light().with_tooltip_colors(
            Color::rgba(0x13, 0x19, 0x24, 244),
            Color::from_rgb_hex(0x334155),
            Color::from_rgb_hex(0xf1f5f9),
            Color::from_rgb_hex(0x94a3b8),
        );
        assert_eq!(style.tooltip_text_color, Color::from_rgb_hex(0xf1f5f9));
        assert_eq!(
            style.tooltip_muted_text_color,
            Color::from_rgb_hex(0x94a3b8)
        );
        assert_eq!(
            HeatmapStyle::dark().tooltip_text_color,
            Color::from_rgb_hex(0xf1f5f9)
        );
        assert_eq!(
            HeatmapStyle::light().tooltip_text_color,
            Color::from_rgb_hex(0x0f172a)
        );

        // Overflowing interior factor poisons monthly and YTD compounding instead of silently dropping it.
        let daily_overflow = vec![
            DailyReturnCell::new(utc_ms(2025, 1, 2, 12), 0.5),
            DailyReturnCell::new(utc_ms(2025, 1, 3, 12), f64::MAX),
            DailyReturnCell::new(utc_ms(2025, 1, 4, 12), 0.2),
        ];
        assert!(monthly_returns_from_daily(&daily_overflow, 0).is_empty());

        let monthly_overflow = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2025, 1, 0.5),
                MonthlyReturnCell::new(2025, 2, f64::MAX),
                MonthlyReturnCell::new(2025, 3, 0.2),
            ],
        };
        let layout = compute_heatmap_layout(&monthly_overflow, &HeatmapStyle::dark(), 960.0, 320.0);
        assert!(layout.hits.iter().all(|h| !h.is_summary));
    }

    #[gpui_kit::test]
    fn headless_click_notifies_and_resize_clears_stale_hover(cx: &mut TestAppContext) {
        let monthly = ReturnsHeatmapData::Monthly {
            cells: vec![
                MonthlyReturnCell::new(2025, 1, 0.04),
                MonthlyReturnCell::new(2025, 2, -0.02),
            ],
        };
        let hover_log = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
        let click_count = Rc::new(std::cell::Cell::new(0usize));
        let notify_count = Rc::new(std::cell::Cell::new(0usize));

        let chart = cx.update(|cx| {
            let h_log = hover_log.clone();
            let c_cnt = click_count.clone();
            let n_cnt = notify_count.clone();
            let entity = cx.new(|cx| {
                let mut chart = ReturnsHeatmapChart::new(monthly, HeatmapStyle::dark(), cx);
                chart
                    .on_hover(move |hit| h_log.borrow_mut().push(hit.map(|h| h.label.clone())))
                    .on_click(move |_| c_cnt.set(c_cnt.get() + 1));
                chart
            });
            cx.observe(&entity, move |_, _| {
                n_cnt.set(n_cnt.get() + 1);
            })
            .detach();
            entity
        });

        let win_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(320.0)), move |_, _| HeatmapHost {
            chart: win_chart,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial draw");

        let hit_pt = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let hit = state
                .cache
                .as_ref()
                .unwrap()
                .layout
                .hits
                .iter()
                .find(|h| h.label == "Jan 2025")
                .unwrap();
            point(px(hit.x + hit.width * 0.5), px(hit.y + hit.height * 0.5))
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: hit_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover draw");
        assert!(chart.read_with(cx, |c, _| c.hovered_cell().is_some()));

        let before_click = notify_count.get();
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: MouseButton::Left,
                    position: hit_pt,
                    modifiers: gpui_kit::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("click event");
        assert_eq!(click_count.get(), 1);
        assert!(
            notify_count.get() > before_click,
            "on_click must call cx.notify()"
        );

        // Resizing invalidates cached hover geometry and clears hovered_snapshot via cx.defer.
        let cleared = chart.read_with(cx, |c, _| {
            c.state.borrow_mut().ensure_layout(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(500.0), px(220.0)),
            ))
        });
        assert!(cleared);
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("resize draw");
        assert!(chart.read_with(cx, |c, _| c.state.borrow().hovered_index.is_none()));
    }
}
