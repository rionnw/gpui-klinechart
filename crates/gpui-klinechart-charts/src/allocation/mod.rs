//! Portfolio and asset allocation chart (`Donut` and diverging
//! `ExposureBar`).
//!
//! Exposes both Tier A stateless layout/painting
//! ([`compute_allocation_layout`] + [`paint_allocation`] /
//! [`paint_allocation_with_cache`]) and Tier B interactive entity
//! ([`AllocationChart`]) with cached layout, bidirectional slice ↔ legend hover
//! highlighting, and click selection.

mod layout;
mod paint;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui_kit::{
    Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
};
use gpui_klinechart::{ChartRenderCache, Color, TrendPalette, ValueFormatter};

use crate::ChartsError;
use crate::render_util::{bounds_cache_key, color_to_hsla, opt_arc_eq};

pub use layout::{AllocationLayout, AllocationSlice, compute_allocation_layout};
use paint::paint_allocation_layout;
pub use paint::{paint_allocation, paint_allocation_with_cache};

const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
const DEFAULT_INNER_RADIUS_RATIO: f32 = 0.62;
const DEFAULT_PAD_ANGLE_RAD: f32 = 0.015;
const DEFAULT_HOVER_EXPLODE_PX: f32 = 6.0;
const DEFAULT_FONT_SIZE: f32 = 12.0;
const DEFAULT_SMALL_FONT_SIZE: f32 = 10.5;
const DEFAULT_CENTER_FONT_SIZE: f32 = 20.0;
const MAX_INNER_RADIUS_RATIO: f32 = 0.9;
const MAX_PAD_ANGLE_RAD: f32 = 0.25;

fn default_dark_palette() -> Vec<Color> {
    vec![
        Color::from_rgb_hex(0x3b82f6),
        Color::from_rgb_hex(0x22c55e),
        Color::from_rgb_hex(0xf59e0b),
        Color::from_rgb_hex(0x8b5cf6),
        Color::from_rgb_hex(0x06b6d4),
        Color::from_rgb_hex(0xf43f5e),
        Color::from_rgb_hex(0xeab308),
        Color::from_rgb_hex(0x64748b),
    ]
}

fn default_light_palette() -> Vec<Color> {
    vec![
        Color::from_rgb_hex(0x2563eb),
        Color::from_rgb_hex(0x16a34a),
        Color::from_rgb_hex(0xd97706),
        Color::from_rgb_hex(0x7c3aed),
        Color::from_rgb_hex(0x0891b2),
        Color::from_rgb_hex(0xe11d48),
        Color::from_rgb_hex(0xca8a04),
        Color::from_rgb_hex(0x475569),
    ]
}

/// Single portfolio holding or exposure bucket rendered by
/// [`AllocationChart`] and [`paint_allocation`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AllocationItem {
    /// Stable identifier used for click selection and host lookups.
    pub id: String,
    /// Display label shown in legends, rows, and tooltips.
    pub label: String,
    /// Numeric value (positive for holdings in donut mode; signed long/short
    /// exposure in exposure-bar mode).
    pub value: f64,
    /// Optional explicit color overriding the style palette or trend palette.
    pub color: Option<Color>,
    /// Optional secondary note shown inside hover tooltips.
    pub subtitle: Option<String>,
}

impl AllocationItem {
    /// Creates a new allocation entry with `id`, `label`, and `value`.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, value: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value,
            color: None,
            subtitle: None,
        }
    }

    /// Sets an explicit fill color override on this item.
    #[must_use]
    pub const fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets an optional subtitle displayed in hover tooltips.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

/// Visual layout mode for portfolio allocation rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AllocationLayoutMode {
    /// Circular donut (or solid pie when `inner_radius_ratio == 0.0`) with
    /// right or bottom legend.
    #[default]
    Donut,
    /// Horizontal diverging bar ladder with KPI summary strip and zero axis.
    ExposureBar,
}

/// Hover or selection payload emitted by [`AllocationChart`] callbacks.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AllocationHoverInfo {
    /// Index into [`AllocationLayout::slices`].
    pub slice_index: usize,
    /// Original index into the input `items` slice.
    pub item_index: usize,
    /// Identifier copied from the underlying [`AllocationItem`].
    pub id: String,
    /// Label copied from the underlying [`AllocationItem`].
    pub label: String,
    /// Numeric value copied from the underlying [`AllocationItem`].
    pub value: f64,
    /// Share of [`AllocationLayout::gross_total`] (signed in bar mode).
    pub share: f64,
    /// Optional subtitle copied from the underlying [`AllocationItem`].
    pub subtitle: Option<String>,
}

impl AllocationHoverInfo {
    fn from_slice(slice_index: usize, slice: &AllocationSlice, items: &[AllocationItem]) -> Self {
        Self {
            slice_index,
            item_index: slice.index,
            id: slice.id.clone(),
            label: slice.label.clone(),
            value: slice.value,
            share: slice.share,
            subtitle: items
                .get(slice.index)
                .and_then(|item| item.subtitle.clone()),
        }
    }
}

/// Visual styling and layout configuration for [`AllocationChart`] and
/// [`paint_allocation`].
///
/// Formatter callbacks are `Arc`-shared and `Send + Sync`, so equality
/// compares them by pointer identity (`Arc::ptr_eq`) and `serde` skips them.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct AllocationStyle {
    /// Active layout geometry (`Donut` or `ExposureBar`).
    pub layout_mode: AllocationLayoutMode,
    /// Ratio of inner cutout radius to outer radius in `[0.0, 0.9)`.
    /// Setting `0.0` renders a solid pie chart.
    pub inner_radius_ratio: f32,
    /// Angular gap between adjacent donut slices in radians (`[0.0, 0.25]`).
    pub pad_angle_rad: f32,
    /// Radial offset in logical pixels applied to hovered donut slices (`>= 0.0`).
    pub hover_explode_px: f32,
    /// Sorts slices descending by value when `true`.
    pub sort_descending: bool,
    /// Optional custom center KPI title shown in donut mode when not hovering.
    pub center_title: Option<String>,
    /// Optional custom center KPI subtitle shown in donut mode when not hovering.
    pub center_subtitle: Option<String>,
    /// Whether the legend is rendered alongside or beneath the donut.
    pub show_legend: bool,
    /// Whether inline percentage labels are painted inside large donut slices.
    pub show_slice_labels: bool,
    /// Chart background fill color.
    pub background: Color,
    /// Divider and hairline border color.
    pub border: Color,
    /// Primary label text color.
    pub text: Color,
    /// Secondary/muted text color.
    pub muted_text: Color,
    /// Vertical zero-line color in [`AllocationLayoutMode::ExposureBar`] mode.
    pub zero_line: Color,
    /// Categorical slice palette cycled when an item has no explicit `color`.
    pub palette: Vec<Color>,
    /// Semantic up/down/neutral palette used for long/short exposure bars and KPIs.
    pub trend_palette: TrendPalette,
    /// Hover tooltip background fill color.
    pub tooltip_background: Color,
    /// Hover tooltip border color.
    pub tooltip_border: Color,
    /// Hover tooltip primary text color.
    pub tooltip_text: Color,
    /// Hover tooltip secondary/muted text color.
    pub tooltip_muted_text: Color,
    /// Base font size in logical pixels (`> 0.0`).
    pub font_size: f32,
    /// Secondary/legend/tooltip font size in logical pixels (`> 0.0`).
    pub small_font_size: f32,
    /// Primary KPI font size inside the donut cutout (`> 0.0`).
    pub center_font_size: f32,
    /// Font family passed to GPUI text shaping.
    pub font_family: String,
    /// Optional custom value formatter for totals, annotations, and tooltips.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub value_formatter: Option<ValueFormatter>,
}

impl fmt::Debug for AllocationStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AllocationStyle")
            .field("layout_mode", &self.layout_mode)
            .field("inner_radius_ratio", &self.inner_radius_ratio)
            .field("pad_angle_rad", &self.pad_angle_rad)
            .field("hover_explode_px", &self.hover_explode_px)
            .field("sort_descending", &self.sort_descending)
            .field("center_title", &self.center_title)
            .field("center_subtitle", &self.center_subtitle)
            .field("show_legend", &self.show_legend)
            .field("show_slice_labels", &self.show_slice_labels)
            .field("background", &self.background)
            .field("border", &self.border)
            .field("text", &self.text)
            .field("muted_text", &self.muted_text)
            .field("zero_line", &self.zero_line)
            .field("palette", &self.palette)
            .field("trend_palette", &self.trend_palette)
            .field("tooltip_background", &self.tooltip_background)
            .field("tooltip_border", &self.tooltip_border)
            .field("tooltip_text", &self.tooltip_text)
            .field("tooltip_muted_text", &self.tooltip_muted_text)
            .field("font_size", &self.font_size)
            .field("small_font_size", &self.small_font_size)
            .field("center_font_size", &self.center_font_size)
            .field("font_family", &self.font_family)
            .field(
                "value_formatter",
                &self.value_formatter.as_ref().map(|_| "<formatter>"),
            )
            .finish()
    }
}

impl PartialEq for AllocationStyle {
    fn eq(&self, other: &Self) -> bool {
        self.layout_mode == other.layout_mode
            && self.inner_radius_ratio == other.inner_radius_ratio
            && self.pad_angle_rad == other.pad_angle_rad
            && self.hover_explode_px == other.hover_explode_px
            && self.sort_descending == other.sort_descending
            && self.center_title == other.center_title
            && self.center_subtitle == other.center_subtitle
            && self.show_legend == other.show_legend
            && self.show_slice_labels == other.show_slice_labels
            && self.background == other.background
            && self.border == other.border
            && self.text == other.text
            && self.muted_text == other.muted_text
            && self.zero_line == other.zero_line
            && self.palette == other.palette
            && self.trend_palette == other.trend_palette
            && self.tooltip_background == other.tooltip_background
            && self.tooltip_border == other.tooltip_border
            && self.tooltip_text == other.tooltip_text
            && self.tooltip_muted_text == other.tooltip_muted_text
            && self.font_size == other.font_size
            && self.small_font_size == other.small_font_size
            && self.center_font_size == other.center_font_size
            && self.font_family == other.font_family
            && opt_arc_eq(&self.value_formatter, &other.value_formatter)
    }
}

impl Default for AllocationStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl AllocationStyle {
    /// Creates a dark-surface allocation chart style preset.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            layout_mode: AllocationLayoutMode::Donut,
            inner_radius_ratio: DEFAULT_INNER_RADIUS_RATIO,
            pad_angle_rad: DEFAULT_PAD_ANGLE_RAD,
            hover_explode_px: DEFAULT_HOVER_EXPLODE_PX,
            sort_descending: true,
            center_title: None,
            center_subtitle: None,
            show_legend: true,
            show_slice_labels: true,
            background: Color::from_rgb_hex(0x0d1117),
            border: Color::from_rgb_hex(0x2a3342),
            text: Color::from_rgb_hex(0xe6edf3),
            muted_text: Color::from_rgb_hex(0x8b98ab),
            zero_line: Color::from_rgb_hex(0x475569),
            palette: default_dark_palette(),
            trend_palette: TrendPalette::green_up_dark(),
            tooltip_background: Color::rgba(0x13, 0x19, 0x24, 244),
            tooltip_border: Color::from_rgb_hex(0x334155),
            tooltip_text: Color::from_rgb_hex(0xf1f5f9),
            tooltip_muted_text: Color::from_rgb_hex(0x94a3b8),
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            center_font_size: DEFAULT_CENTER_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            value_formatter: None,
        }
    }

    /// Creates a light-surface allocation chart style preset.
    #[must_use]
    pub fn light() -> Self {
        Self {
            layout_mode: AllocationLayoutMode::Donut,
            inner_radius_ratio: DEFAULT_INNER_RADIUS_RATIO,
            pad_angle_rad: DEFAULT_PAD_ANGLE_RAD,
            hover_explode_px: DEFAULT_HOVER_EXPLODE_PX,
            sort_descending: true,
            center_title: None,
            center_subtitle: None,
            show_legend: true,
            show_slice_labels: true,
            background: Color::from_rgb_hex(0xffffff),
            border: Color::from_rgb_hex(0xd8dee4),
            text: Color::from_rgb_hex(0x1f2328),
            muted_text: Color::from_rgb_hex(0x656d76),
            zero_line: Color::from_rgb_hex(0x94a3b8),
            palette: default_light_palette(),
            trend_palette: TrendPalette::green_up_light(),
            tooltip_background: Color::rgba(0xff, 0xff, 0xff, 248),
            tooltip_border: Color::from_rgb_hex(0xcbd5e1),
            tooltip_text: Color::from_rgb_hex(0x0f172a),
            tooltip_muted_text: Color::from_rgb_hex(0x64748b),
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            center_font_size: DEFAULT_CENTER_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            value_formatter: None,
        }
    }

    /// Sets [`Self::layout_mode`].
    #[must_use]
    pub const fn with_layout_mode(mut self, mode: AllocationLayoutMode) -> Self {
        self.layout_mode = mode;
        self
    }

    /// Sets [`Self::inner_radius_ratio`].
    #[must_use]
    pub const fn with_inner_radius_ratio(mut self, ratio: f32) -> Self {
        self.inner_radius_ratio = ratio;
        self
    }

    /// Sets [`Self::pad_angle_rad`].
    #[must_use]
    pub const fn with_pad_angle_rad(mut self, pad_angle_rad: f32) -> Self {
        self.pad_angle_rad = pad_angle_rad;
        self
    }

    /// Sets [`Self::hover_explode_px`].
    #[must_use]
    pub const fn with_hover_explode_px(mut self, explode_px: f32) -> Self {
        self.hover_explode_px = explode_px;
        self
    }

    /// Sets [`Self::sort_descending`].
    #[must_use]
    pub const fn with_sort_descending(mut self, sort_descending: bool) -> Self {
        self.sort_descending = sort_descending;
        self
    }

    /// Sets [`Self::center_title`].
    #[must_use]
    pub fn with_center_title(mut self, title: impl Into<String>) -> Self {
        self.center_title = Some(title.into());
        self
    }

    /// Sets [`Self::center_subtitle`].
    #[must_use]
    pub fn with_center_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.center_subtitle = Some(subtitle.into());
        self
    }

    /// Sets [`Self::show_legend`].
    #[must_use]
    pub const fn with_show_legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }

    /// Sets [`Self::show_slice_labels`].
    #[must_use]
    pub const fn with_show_slice_labels(mut self, show: bool) -> Self {
        self.show_slice_labels = show;
        self
    }

    /// Sets [`Self::background`].
    #[must_use]
    pub const fn with_background(mut self, color: Color) -> Self {
        self.background = color;
        self
    }

    /// Sets [`Self::border`].
    #[must_use]
    pub const fn with_border(mut self, color: Color) -> Self {
        self.border = color;
        self
    }

    /// Sets [`Self::text`] and [`Self::muted_text`].
    #[must_use]
    pub const fn with_text_colors(mut self, text: Color, muted_text: Color) -> Self {
        self.text = text;
        self.muted_text = muted_text;
        self
    }

    /// Sets [`Self::zero_line`].
    #[must_use]
    pub const fn with_zero_line(mut self, color: Color) -> Self {
        self.zero_line = color;
        self
    }

    /// Sets [`Self::palette`].
    #[must_use]
    pub fn with_palette(mut self, palette: Vec<Color>) -> Self {
        self.palette = palette;
        self
    }

    /// Sets [`Self::trend_palette`].
    #[must_use]
    pub const fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.trend_palette = palette;
        self
    }

    /// Sets tooltip background, border, primary text, and muted text colors.
    #[must_use]
    pub const fn with_tooltip_colors(
        mut self,
        background: Color,
        border: Color,
        text: Color,
        muted_text: Color,
    ) -> Self {
        self.tooltip_background = background;
        self.tooltip_border = border;
        self.tooltip_text = text;
        self.tooltip_muted_text = muted_text;
        self
    }

    /// Sets [`Self::font_size`], [`Self::small_font_size`], and [`Self::center_font_size`].
    #[must_use]
    pub const fn with_font_sizes(
        mut self,
        font_size: f32,
        small_font_size: f32,
        center_font_size: f32,
    ) -> Self {
        self.font_size = font_size;
        self.small_font_size = small_font_size;
        self.center_font_size = center_font_size;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Sets [`Self::value_formatter`].
    #[must_use]
    pub fn with_value_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.value_formatter = formatter;
        self
    }

    /// Validates numeric radii, padding angles, explode offset, and font sizes.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidRatio`] when `inner_radius_ratio` is not
    /// finite in `[0.0, 0.9)` or `pad_angle_rad` is not finite in `[0.0, 0.25]`,
    /// [`ChartsError::InvalidNonNegativeValue`] when `hover_explode_px` is
    /// negative or non-finite, or [`ChartsError::InvalidPositiveValue`] when
    /// any font size is non-positive or non-finite.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.inner_radius_ratio.is_finite()
            || self.inner_radius_ratio < 0.0
            || self.inner_radius_ratio >= MAX_INNER_RADIUS_RATIO
        {
            return Err(ChartsError::InvalidRatio {
                field: "inner_radius_ratio",
                value: self.inner_radius_ratio,
            });
        }
        if !self.pad_angle_rad.is_finite()
            || self.pad_angle_rad < 0.0
            || self.pad_angle_rad > MAX_PAD_ANGLE_RAD
        {
            return Err(ChartsError::InvalidRatio {
                field: "pad_angle_rad",
                value: self.pad_angle_rad,
            });
        }
        if !self.hover_explode_px.is_finite() || self.hover_explode_px < 0.0 {
            return Err(ChartsError::InvalidNonNegativeValue {
                field: "hover_explode_px",
                value: self.hover_explode_px,
            });
        }
        check_positive("font_size", self.font_size)?;
        check_positive("small_font_size", self.small_font_size)?;
        check_positive("center_font_size", self.center_font_size)?;
        Ok(())
    }

    fn affects_layout(&self, other: &Self) -> bool {
        self.layout_mode != other.layout_mode
            || self.inner_radius_ratio != other.inner_radius_ratio
            || self.pad_angle_rad != other.pad_angle_rad
            || self.hover_explode_px != other.hover_explode_px
            || self.sort_descending != other.sort_descending
            || self.show_legend != other.show_legend
            || self.palette != other.palette
            || self.trend_palette != other.trend_palette
            || self.font_size != other.font_size
            || self.small_font_size != other.small_font_size
    }
}

fn check_positive(field: &'static str, value: f32) -> Result<(), ChartsError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(ChartsError::InvalidPositiveValue { field, value });
    }
    Ok(())
}

fn is_item_renderable(item: &AllocationItem, mode: AllocationLayoutMode) -> bool {
    if !item.value.is_finite() {
        return false;
    }
    match mode {
        AllocationLayoutMode::Donut => item.value > 0.0,
        AllocationLayoutMode::ExposureBar => item.value != 0.0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutCacheKey {
    data_revision: u64,
    layout_revision: u64,
    bounds_key: [u32; 4],
}

struct CachedLayout {
    key: LayoutCacheKey,
    layout: AllocationLayout,
}

struct AllocationSharedState {
    items: Vec<AllocationItem>,
    style: AllocationStyle,
    data_revision: u64,
    layout_revision: u64,
    cache: Option<CachedLayout>,
    hovered_slice: Option<usize>,
    cursor_pos: Option<Point<Pixels>>,
    selected_id: Option<String>,
    #[cfg(test)]
    layout_compute_count: usize,
}

impl AllocationSharedState {
    fn ensure_layout(&mut self, bounds: Bounds<Pixels>) -> bool {
        let key = LayoutCacheKey {
            data_revision: self.data_revision,
            layout_revision: self.layout_revision,
            bounds_key: bounds_cache_key(bounds),
        };
        if self.cache.as_ref().is_some_and(|entry| entry.key == key) {
            return false;
        }
        let computed = compute_allocation_layout(&self.items, &self.style, bounds);
        #[cfg(test)]
        {
            self.layout_compute_count += 1;
        }
        let prev = self.cache.replace(CachedLayout {
            key,
            layout: computed,
        });
        let mut hover_invalidated = false;
        if let Some(idx) = self.hovered_slice {
            let same_slice = match (
                prev.as_ref().and_then(|c| c.layout.slices.get(idx)),
                self.cache.as_ref().and_then(|c| c.layout.slices.get(idx)),
            ) {
                (Some(old), Some(new)) => old.id == new.id && old.index == new.index,
                _ => false,
            };
            if !same_slice {
                self.hovered_slice = None;
                self.cursor_pos = None;
                hover_invalidated = true;
            }
        }
        hover_invalidated
    }

    fn selected_slice_index(&self) -> Option<usize> {
        let id = self.selected_id.as_deref()?;
        self.cache
            .as_ref()?
            .layout
            .slices
            .iter()
            .position(|slice| slice.id == id)
    }

    fn hit_test_window(&self, position: Point<Pixels>) -> Option<(usize, AllocationHoverInfo)> {
        let entry = self.cache.as_ref()?;
        let idx = entry
            .layout
            .hit_test(position, self.style.hover_explode_px)?;
        let slice = entry.layout.slices.get(idx)?;
        Some((
            idx,
            AllocationHoverInfo::from_slice(idx, slice, &self.items),
        ))
    }

    fn clear_hover(&mut self) -> bool {
        let changed = self.hovered_slice.is_some() || self.cursor_pos.is_some();
        self.hovered_slice = None;
        self.cursor_pos = None;
        changed
    }
}

type HoverCallback = Box<dyn Fn(Option<&AllocationHoverInfo>)>;
type SelectCallback = Box<dyn Fn(Option<&AllocationHoverInfo>)>;

/// Interactive GPUI portfolio allocation chart supporting both `Donut` and
/// diverging `ExposureBar` layouts with cached geometry, bidirectional
/// slice ↔ legend hover highlighting, and click selection.
pub struct AllocationChart {
    state: Rc<RefCell<AllocationSharedState>>,
    text_cache: Rc<ChartRenderCache>,
    on_hover: Option<HoverCallback>,
    on_select: Option<SelectCallback>,
    hovered_snapshot: Option<AllocationHoverInfo>,
    selected_id_snapshot: Option<String>,
}

/// Native GPUI events emitted by [`AllocationChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AllocationEvent {
    /// The hovered slice or legend row changed (`None` when leaving).
    HoverChanged(Option<AllocationHoverInfo>),
    /// The selected slice changed via click or [`AllocationChart::set_selected`].
    SelectionChanged(Option<AllocationHoverInfo>),
}

impl EventEmitter<AllocationEvent> for AllocationChart {}

impl AllocationChart {
    /// Creates a new interactive allocation chart after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`AllocationStyle::validate`] fails.
    pub fn try_new(
        items: Vec<AllocationItem>,
        style: AllocationStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(items, style, cx))
    }

    /// Creates a new interactive allocation chart from `items` and `style`.
    ///
    /// Accepts any `style` without calling [`AllocationStyle::validate`]; if
    /// invalid, painting is a silent no-op (painting zero quads) until a valid
    /// style is applied via [`Self::try_set_style`].
    #[must_use]
    pub fn new(
        items: Vec<AllocationItem>,
        style: AllocationStyle,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            state: Rc::new(RefCell::new(AllocationSharedState {
                items,
                style,
                data_revision: 1,
                layout_revision: 1,
                cache: None,
                hovered_slice: None,
                cursor_pos: None,
                selected_id: None,
                #[cfg(test)]
                layout_compute_count: 0,
            })),
            text_cache: Rc::new(ChartRenderCache::new()),
            on_hover: None,
            on_select: None,
            hovered_snapshot: None,
            selected_id_snapshot: None,
        }
    }

    /// Replaces the dataset, invalidates cached layout, clears hover state,
    /// clears selection if the selected id no longer exists, and schedules a
    /// repaint.
    pub fn set_items(&mut self, items: Vec<AllocationItem>, cx: &mut Context<Self>) {
        let (hover_cleared, selection_cleared) = {
            let mut state = self.state.borrow_mut();
            state.items = items;
            state.data_revision = state.data_revision.wrapping_add(1);
            state.cache = None;
            let hover_cleared = state.clear_hover();
            let mode = state.style.layout_mode;
            let selection_cleared = if let Some(sel) = state.selected_id.as_deref() {
                let exists = state
                    .items
                    .iter()
                    .any(|item| item.id == sel && is_item_renderable(item, mode));
                if !exists {
                    state.selected_id = None;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            (hover_cleared, selection_cleared)
        };
        if hover_cleared && self.hovered_snapshot.take().is_some() {
            self.fire_hover(None, cx);
        }
        if selection_cleared {
            self.selected_id_snapshot = None;
            self.fire_select(None, cx);
        }
        cx.notify();
    }

    /// Validates and applies a new [`AllocationStyle`] atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `style.validate()` fails.
    pub fn try_set_style(
        &mut self,
        style: AllocationStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let (hover_cleared, selection_cleared) = {
            let mut state = self.state.borrow_mut();
            let layout_changed = state.style.affects_layout(&style);
            state.style = style;
            let hover_cleared = if layout_changed {
                state.layout_revision = state.layout_revision.wrapping_add(1);
                state.cache = None;
                state.clear_hover()
            } else {
                false
            };
            let mode = state.style.layout_mode;
            let selection_cleared = if let Some(sel) = state.selected_id.as_deref() {
                let renderable = state
                    .items
                    .iter()
                    .any(|item| item.id == sel && is_item_renderable(item, mode));
                if !renderable {
                    state.selected_id = None;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            (hover_cleared, selection_cleared)
        };
        if hover_cleared && self.hovered_snapshot.take().is_some() {
            self.fire_hover(None, cx);
        }
        if selection_cleared {
            self.selected_id_snapshot = None;
            self.fire_select(None, cx);
        }
        cx.notify();
        Ok(())
    }

    /// Returns a cloned snapshot of the current [`AllocationItem`] list.
    #[must_use]
    pub fn items(&self) -> Vec<AllocationItem> {
        self.state.borrow().items.clone()
    }

    /// Returns a cloned snapshot of the active [`AllocationStyle`].
    #[must_use]
    pub fn style(&self) -> AllocationStyle {
        self.state.borrow().style.clone()
    }

    /// Returns the currently hovered [`AllocationHoverInfo`], if any.
    #[must_use]
    pub fn hovered(&self) -> Option<&AllocationHoverInfo> {
        self.hovered_snapshot.as_ref()
    }

    /// Returns the currently selected item identifier, if any.
    #[must_use]
    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id_snapshot.as_deref()
    }

    /// Programmatically sets or clears the selected item identifier and emits
    /// `on_select` when selection changes.
    pub fn set_selected(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let (changed, info) = {
            let mut state = self.state.borrow_mut();
            if state.selected_id == id {
                (false, None)
            } else {
                state.selected_id = id.clone();
                let info = id.as_deref().and_then(|target| {
                    if let Some(entry) = &state.cache
                        && let Some((slice_idx, slice)) = entry
                            .layout
                            .slices
                            .iter()
                            .enumerate()
                            .find(|(_, s)| s.id == target)
                    {
                        return Some(AllocationHoverInfo::from_slice(
                            slice_idx,
                            slice,
                            &state.items,
                        ));
                    }
                    state
                        .items
                        .iter()
                        .enumerate()
                        .find(|(_, item)| item.id == target)
                        .map(|(item_index, item)| AllocationHoverInfo {
                            slice_index: item_index,
                            item_index,
                            id: item.id.clone(),
                            label: item.label.clone(),
                            value: item.value,
                            share: 0.0,
                            subtitle: item.subtitle.clone(),
                        })
                });
                (true, info)
            }
        };
        if !changed {
            return;
        }
        self.selected_id_snapshot = id;
        self.fire_select(info.as_ref(), cx);
        cx.notify();
    }

    /// Registers a callback invoked whenever hover state changes.
    pub fn on_hover(
        &mut self,
        callback: impl Fn(Option<&AllocationHoverInfo>) + 'static,
    ) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback invoked whenever selection changes via click or
    /// [`Self::set_selected`].
    pub fn on_select(
        &mut self,
        callback: impl Fn(Option<&AllocationHoverInfo>) + 'static,
    ) -> &mut Self {
        self.on_select = Some(Box::new(callback));
        self
    }

    fn fire_hover(&self, info: Option<&AllocationHoverInfo>, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_hover {
            cb(info);
        }
        cx.emit(AllocationEvent::HoverChanged(info.cloned()));
    }

    fn fire_select(&self, info: Option<&AllocationHoverInfo>, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_select {
            cb(info);
        }
        cx.emit(AllocationEvent::SelectionChanged(info.cloned()));
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (index_changed, should_notify, new_info) = {
            let mut state = self.state.borrow_mut();
            match state.hit_test_window(event.position) {
                Some((idx, info)) => {
                    let prev_idx = state.hovered_slice;
                    let prev_pos = state.cursor_pos;
                    state.hovered_slice = Some(idx);
                    state.cursor_pos = Some(event.position);
                    let idx_changed = prev_idx != Some(idx);
                    let moved = prev_pos != Some(event.position);
                    (idx_changed, idx_changed || moved, Some(info))
                }
                None => {
                    let cleared = state.clear_hover();
                    (cleared, cleared, None)
                }
            }
        };

        if index_changed {
            self.hovered_snapshot = new_info;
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
        if self.state.borrow_mut().clear_hover() {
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
        let (next_id, next_info, changed) = {
            let mut state = self.state.borrow_mut();
            match state.hit_test_window(event.position) {
                Some((_, info)) => {
                    if state.selected_id.as_deref() == Some(info.id.as_str()) {
                        state.selected_id = None;
                        (None, None, true)
                    } else {
                        let id = info.id.clone();
                        state.selected_id = Some(id.clone());
                        (Some(id), Some(info), true)
                    }
                }
                None => {
                    if state.selected_id.take().is_some() {
                        (None, None, true)
                    } else {
                        (None, None, false)
                    }
                }
            }
        };

        if changed {
            self.selected_id_snapshot = next_id;
            self.fire_select(next_info.as_ref(), cx);
            cx.notify();
        }
    }
}

impl Render for AllocationChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (style_valid, bg) = {
            let state = self.state.borrow();
            (state.style.validate().is_ok(), state.style.background)
        };

        let state_prepaint = self.state.clone();
        let state_paint = self.state.clone();
        let text_cache = Rc::clone(&self.text_cache);
        let weak_for_sync = cx.entity().downgrade();

        let mut root = div()
            .id(("allocation-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_boundary))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move));

        if style_valid {
            root = root.bg(color_to_hsla(bg));
        }

        root.child(
            canvas(
                move |bounds, _window, cx| {
                    let hover_invalidated = state_prepaint.borrow_mut().ensure_layout(bounds);
                    if hover_invalidated {
                        let weak = weak_for_sync.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |chart, cx| {
                                if chart.state.borrow().hovered_slice.is_none()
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
                        let selected_slice = state.selected_slice_index();
                        paint_allocation_layout(
                            &state.items,
                            &entry.layout,
                            &state.style,
                            state.hovered_slice,
                            selected_slice,
                            state.cursor_pos,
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

    fn sample_portfolio() -> Vec<AllocationItem> {
        vec![
            AllocationItem::new("eq", "Equities", 480_000.0).with_subtitle("Global large cap"),
            AllocationItem::new("fi", "Fixed Income", 240_000.0).with_subtitle("Treasuries & IG"),
            AllocationItem::new("re", "Real Estate", 120_000.0).with_subtitle("Core REITs"),
            AllocationItem::new("cash", "Cash", 80_000.0).with_subtitle("T-Bills"),
            AllocationItem::new("cmd", "Commodities", 80_000.0).with_subtitle("Gold & Energy"),
        ]
    }

    fn sample_exposure() -> Vec<AllocationItem> {
        vec![
            AllocationItem::new("tech", "US Tech", 320_000.0).with_subtitle("Long growth"),
            AllocationItem::new("hc", "Healthcare", 180_000.0).with_subtitle("Defensive long"),
            AllocationItem::new("spy_h", "Index Hedge", -210_000.0).with_subtitle("Short ES"),
            AllocationItem::new("en_s", "Energy Short", -90_000.0).with_subtitle("Short crude"),
        ]
    }

    #[test]
    fn style_validation_enforces_bounds() {
        assert!(AllocationStyle::dark().validate().is_ok());
        assert!(AllocationStyle::light().validate().is_ok());
        assert!(
            AllocationStyle::dark()
                .with_inner_radius_ratio(0.0)
                .validate()
                .is_ok()
        );
        assert!(
            AllocationStyle::dark()
                .with_inner_radius_ratio(0.9)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_inner_radius_ratio(-0.1)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_inner_radius_ratio(f32::NAN)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_pad_angle_rad(0.25)
                .validate()
                .is_ok()
        );
        assert!(
            AllocationStyle::dark()
                .with_pad_angle_rad(0.26)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_pad_angle_rad(-0.01)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_hover_explode_px(-1.0)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_font_sizes(0.0, 10.0, 18.0)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_font_sizes(12.0, f32::INFINITY, 18.0)
                .validate()
                .is_err()
        );
        assert!(
            AllocationStyle::dark()
                .with_font_sizes(12.0, 10.0, -4.0)
                .validate()
                .is_err()
        );
    }

    #[test]
    fn donut_layout_shares_angles_and_legend_placement() {
        let items = vec![
            AllocationItem::new("small", "Small", 10.0),
            AllocationItem::new("big", "Big", 60.0),
            AllocationItem::new("mid", "Mid", 30.0),
            AllocationItem::new("zero", "Zero", 0.0),
            AllocationItem::new("neg", "Negative", -25.0),
            AllocationItem::new("nan", "NaN", f64::NAN),
        ];
        let style = AllocationStyle::dark().with_pad_angle_rad(0.02);

        // Wide bounds place legend to the right without overlapping donut plot bounds.
        let wide = Bounds::new(point(px(0.0), px(0.0)), size(px(640.0), px(360.0)));
        let layout = compute_allocation_layout(&items, &style, wide);
        assert_eq!(layout.slices.len(), 3);
        assert_eq!(layout.slices[0].id, "big");
        assert_eq!(layout.slices[0].index, 1);
        assert_eq!(layout.slices[1].id, "mid");
        assert_eq!(layout.slices[2].id, "small");
        assert!((layout.gross_total - 100.0).abs() < 1e-9);
        assert!((layout.long_total - 100.0).abs() < 1e-9);
        assert_eq!(layout.short_total, 0.0);
        assert!((layout.net_total - 100.0).abs() < 1e-9);
        let share_sum: f64 = layout.slices.iter().map(|s| s.share).sum();
        assert!((share_sum - 1.0).abs() < 1e-9);
        assert_eq!(layout.legend_rows.len(), 3);
        let plot_right = f32::from(layout.plot_bounds.origin.x + layout.plot_bounds.size.width);
        let legend_left = f32::from(layout.legend_rows[0].1.origin.x);
        assert!(legend_left >= plot_right);

        // Tall bounds place legend cleanly beneath the donut plot bounds.
        let tall = Bounds::new(point(px(0.0), px(0.0)), size(px(300.0), px(480.0)));
        let tall_layout = compute_allocation_layout(&items, &style, tall);
        assert_eq!(tall_layout.legend_rows.len(), 3);
        let plot_bottom =
            f32::from(tall_layout.plot_bounds.origin.y + tall_layout.plot_bounds.size.height);
        let legend_top = f32::from(tall_layout.legend_rows[0].1.origin.y);
        assert!(legend_top >= plot_bottom);

        // Solid pie when inner_radius_ratio == 0.0.
        let pie =
            compute_allocation_layout(&items, &style.clone().with_inner_radius_ratio(0.0), wide);
        assert_eq!(pie.inner_radius, 0.0);
        assert!(pie.outer_radius > 0.0);
    }

    #[test]
    fn polar_hit_test_handles_wraparound_and_explode() {
        let items = vec![
            AllocationItem::new("a", "A", 50.0),
            AllocationItem::new("b", "B", 50.0),
        ];
        let style = AllocationStyle::dark()
            .with_show_legend(false)
            .with_pad_angle_rad(0.0)
            .with_hover_explode_px(8.0);
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(400.0)));
        let layout = compute_allocation_layout(&items, &style, bounds);

        let mid_r = (layout.inner_radius + layout.outer_radius) * 0.5;
        // Right side (angle 0) is inside first slice [-PI/2, PI/2].
        let hit_right =
            layout.slice_hit_test(point(px(layout.center_x + mid_r), px(layout.center_y)), 8.0);
        assert_eq!(hit_right, Some(0));

        // Left side (angle PI / -PI wraparound) is inside second slice [PI/2, 3*PI/2].
        let hit_left =
            layout.slice_hit_test(point(px(layout.center_x - mid_r), px(layout.center_y)), 8.0);
        assert_eq!(hit_left, Some(1));

        // Top-right just past outer_radius fits within hover_explode_px.
        let explode_r = layout.outer_radius + 4.0;
        let hit_exploded = layout.slice_hit_test(
            point(px(layout.center_x + explode_r), px(layout.center_y)),
            8.0,
        );
        assert_eq!(hit_exploded, Some(0));

        // Inside inner hole returns None.
        let hit_hole = layout.slice_hit_test(point(px(layout.center_x), px(layout.center_y)), 8.0);
        assert_eq!(hit_hole, None);

        // NaN point returns None.
        assert_eq!(layout.hit_test(point(px(f32::NAN), px(10.0)), 8.0), None);
    }

    #[test]
    fn exposure_bar_layout_totals_and_zero_anchor() {
        let style = AllocationStyle::dark().with_layout_mode(AllocationLayoutMode::ExposureBar);
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(640.0), px(320.0)));

        // Mixed long/short centers zero_x proportionally.
        let mixed = compute_allocation_layout(&sample_exposure(), &style, bounds);
        assert_eq!(mixed.slices.len(), 4);
        assert!((mixed.long_total - 500_000.0).abs() < 1e-9);
        assert!((mixed.short_total - (-300_000.0)).abs() < 1e-9);
        assert!((mixed.gross_total - 800_000.0).abs() < 1e-9);
        assert!((mixed.net_total - 200_000.0).abs() < 1e-9);
        let plot_left = f32::from(mixed.plot_bounds.origin.x);
        let plot_right = plot_left + f32::from(mixed.plot_bounds.size.width);
        assert!(mixed.zero_x > plot_left && mixed.zero_x < plot_right);
        assert_eq!(mixed.slices[0].id, "tech");
        assert!(mixed.slices[0].bar_rect.unwrap().0 >= mixed.zero_x - 0.01);
        assert_eq!(mixed.slices[3].id, "spy_h");
        assert!(
            mixed.slices[3].bar_rect.unwrap().0 + mixed.slices[3].bar_rect.unwrap().2
                <= mixed.zero_x + 0.01
        );

        // All positive anchors zero_x at left edge.
        let all_pos = compute_allocation_layout(
            &[
                AllocationItem::new("a", "A", 100.0),
                AllocationItem::new("b", "B", 50.0),
            ],
            &style,
            bounds,
        );
        assert!((all_pos.zero_x - f32::from(all_pos.plot_bounds.origin.x)).abs() < 1e-4);

        // All negative anchors zero_x at right edge.
        let all_neg = compute_allocation_layout(
            &[
                AllocationItem::new("a", "A", -100.0),
                AllocationItem::new("b", "B", -50.0),
            ],
            &style,
            bounds,
        );
        let neg_right = f32::from(all_neg.plot_bounds.origin.x + all_neg.plot_bounds.size.width);
        assert!((all_neg.zero_x - neg_right).abs() < 1e-4);
    }

    #[test]
    fn degenerate_and_extreme_values_do_not_panic_or_produce_nan() {
        let style = AllocationStyle::dark();
        let tiny = Bounds::new(point(px(0.0), px(0.0)), size(px(10.0), px(10.0)));
        let normal = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(300.0)));

        assert!(
            compute_allocation_layout(&[], &style, normal)
                .slices
                .is_empty()
        );
        let all_bad = vec![
            AllocationItem::new("z", "Zero", 0.0),
            AllocationItem::new("n", "NaN", f64::NAN),
            AllocationItem::new("i", "Inf", f64::INFINITY),
        ];
        assert!(
            compute_allocation_layout(&all_bad, &style, normal)
                .slices
                .is_empty()
        );

        let single = vec![AllocationItem::new("only", "Only", 42.0)];
        let single_layout = compute_allocation_layout(&single, &style, normal);
        assert_eq!(single_layout.slices.len(), 1);
        assert!((single_layout.slices[0].share - 1.0).abs() < 1e-9);

        let huge = vec![
            AllocationItem::new("h1", "H1", f64::MAX * 0.4),
            AllocationItem::new("h2", "H2", f64::MAX * 0.4),
        ];
        let huge_layout = compute_allocation_layout(&huge, &style, normal);
        assert_eq!(huge_layout.slices.len(), 2);
        assert!(huge_layout.gross_total.is_finite());
        assert!((huge_layout.slices[0].share - 0.5).abs() < 1e-9);
        assert!((huge_layout.slices[1].share - 0.5).abs() < 1e-9);

        // Very narrow/short bounds never panic.
        let _ = compute_allocation_layout(&sample_portfolio(), &style, tiny);
        let _ = compute_allocation_layout(
            &sample_exposure(),
            &style.with_layout_mode(AllocationLayoutMode::ExposureBar),
            tiny,
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_item_and_style() {
        use std::sync::Arc;

        let item = AllocationItem::new("eq", "Equities", 100.0)
            .with_color(Color::from_rgb_hex(0x3b82f6))
            .with_subtitle("Global");
        let item_json = serde_json::to_string(&item).unwrap();
        let decoded_item: AllocationItem = serde_json::from_str(&item_json).unwrap();
        assert_eq!(decoded_item, item);

        let style = AllocationStyle::light()
            .with_layout_mode(AllocationLayoutMode::ExposureBar)
            .with_inner_radius_ratio(0.5)
            .with_center_title("NAV")
            .with_value_formatter(Some(Arc::new(|v| format!("${v:.0}"))));
        let json = serde_json::to_string(&style).unwrap();
        let decoded: AllocationStyle = serde_json::from_str(&json).unwrap();
        assert!(decoded.value_formatter.is_none());
        assert_eq!(decoded.layout_mode, AllocationLayoutMode::ExposureBar);
        assert_eq!(decoded.inner_radius_ratio, 0.5);
        assert_eq!(decoded.center_title.as_deref(), Some("NAV"));
        assert_eq!(decoded.background, style.background);

        let default_style: AllocationStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(default_style, AllocationStyle::default());
    }

    struct ChartHost {
        chart: Entity<AllocationChart>,
    }

    impl Render for ChartHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn headless_entity_hover_caches_layout_and_handles_selection(cx: &mut TestAppContext) {
        let hover_log = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
        let select_log = Rc::new(RefCell::new(Vec::<Option<String>>::new()));

        let chart = cx.update(|cx| {
            let h = hover_log.clone();
            let s = select_log.clone();
            cx.new(|cx| {
                let mut chart =
                    AllocationChart::new(sample_portfolio(), AllocationStyle::dark(), cx);
                chart
                    .on_hover(move |info| h.borrow_mut().push(info.map(|i| i.id.clone())))
                    .on_select(move |info| s.borrow_mut().push(info.map(|i| i.id.clone())));
                chart
            })
        });

        let win_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(480.0)), move |_, _| ChartHost {
            chart: win_chart,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial draw");

        let (initial_computes, slice_pt, legend_pt) = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let layout = &state.cache.as_ref().unwrap().layout;
            let mid_r = (layout.inner_radius + layout.outer_radius) * 0.5;
            let s0 = &layout.slices[0];
            let mid_a = (s0.start_angle + s0.end_angle) * 0.5;
            let row1 = layout.legend_rows[1].1;
            (
                state.layout_compute_count,
                point(
                    px(layout.center_x + mid_r * mid_a.cos()),
                    px(layout.center_y + mid_r * mid_a.sin()),
                ),
                point(
                    row1.origin.x + row1.size.width * 0.5,
                    row1.origin.y + row1.size.height * 0.5,
                ),
            )
        });
        assert_eq!(initial_computes, 1);

        // Hover slice 0 and click to select it.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: slice_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: MouseButton::Left,
                    position: slice_pt,
                    modifiers: gpui_kit::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover and select slice");

        // Hovering legend row 1 updates hover without recomputing layout.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: legend_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover legend row");

        let (computes_after_hover, hovered_id, selected_id) = chart.read_with(cx, |c, _| {
            (
                c.state.borrow().layout_compute_count,
                c.hovered().map(|h| h.id.clone()),
                c.selected_id().map(str::to_owned),
            )
        });
        assert_eq!(computes_after_hover, 1, "hover must never recompute layout");
        assert_eq!(hovered_id.as_deref(), Some("fi"));
        assert_eq!(selected_id.as_deref(), Some("eq"));
        assert_eq!(*select_log.borrow(), vec![Some("eq".to_owned())]);

        // Invalid style leaves state unchanged.
        let prev_style = chart.read_with(cx, |c, _| c.style());
        let err = chart.update(cx, |c, cx| {
            c.try_set_style(AllocationStyle::dark().with_inner_radius_ratio(0.95), cx)
        });
        assert!(err.is_err());
        assert_eq!(chart.read_with(cx, |c, _| c.style()), prev_style);

        // Replacing items without "eq" clears selection cleanly.
        chart.update(cx, |c, cx| {
            c.set_items(vec![AllocationItem::new("btc", "Bitcoin", 100.0)], cx);
        });
        assert_eq!(
            chart.read_with(cx, |c, _| c.selected_id().map(str::to_owned)),
            None
        );

        // Switching to ExposureBar renders cleanly.
        chart.update(cx, |c, cx| {
            c.set_items(sample_exposure(), cx);
            c.try_set_style(
                AllocationStyle::light().with_layout_mode(AllocationLayoutMode::ExposureBar),
                cx,
            )
            .unwrap();
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw exposure bar");

        // Selecting a short (negative) item in ExposureBar, then switching to
        // Donut must clear selection because negative items are not renderable in Donut.
        chart.update(cx, |c, cx| {
            c.set_selected(Some("spy_h".to_owned()), cx);
        });
        assert_eq!(
            chart.read_with(cx, |c, _| c.selected_id().map(str::to_owned)),
            Some("spy_h".to_owned())
        );
        chart.update(cx, |c, cx| {
            c.try_set_style(
                AllocationStyle::light().with_layout_mode(AllocationLayoutMode::Donut),
                cx,
            )
            .unwrap();
        });
        assert_eq!(
            chart.read_with(cx, |c, _| c.selected_id().map(str::to_owned)),
            None
        );

        // Updating items so the selected item becomes 0.0 also clears selection.
        chart.update(cx, |c, cx| {
            c.set_selected(Some("tech".to_owned()), cx);
        });
        assert_eq!(
            chart.read_with(cx, |c, _| c.selected_id().map(str::to_owned)),
            Some("tech".to_owned())
        );
        chart.update(cx, |c, cx| {
            c.set_items(vec![AllocationItem::new("tech", "US Tech", 0.0)], cx);
        });
        assert_eq!(
            chart.read_with(cx, |c, _| c.selected_id().map(str::to_owned)),
            None
        );
        assert!(!hover_log.borrow().is_empty());
    }
}
