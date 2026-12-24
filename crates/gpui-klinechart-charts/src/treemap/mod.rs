//! Squarified market and portfolio treemap chart.
//!
//! Exposes both Tier A stateless layout/painting ([`compute_treemap_layout`] +
//! [`paint_treemap`]) and Tier B interactive entity ([`TreemapChart`]) with
//! layout caching, hover tooltips, click callbacks, and sector drill-down
//! breadcrumbs.

mod layout;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, ContentMask, Context, Corners, Edges, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled as _, TextAlign,
    Window, canvas, div, fill, point, px, size,
};
use gpui_klinechart::{ChartRenderCache, Color, TrendPalette, ValueFormatter};

use crate::render_util::{
    color_to_hsla, format_compact_number, format_signed_pct, opt_arc_eq, paint_tooltip_card,
    shape_text,
};
use crate::{ChartsError, DivergingColorScale};

pub use layout::{TreemapLayout, TreemapNode, TreemapRect, TreemapTile, compute_treemap_layout};

const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
const DEFAULT_GROUP_HEADER_HEIGHT: f32 = 20.0;
const DEFAULT_GROUP_GAP: f32 = 3.0;
const DEFAULT_TILE_GAP: f32 = 1.5;
const DEFAULT_TILE_CORNER_RADIUS: f32 = 2.0;
const DEFAULT_HOVER_BORDER_WIDTH: f32 = 2.0;
const DEFAULT_LABEL_FONT_SIZE: f32 = 12.0;
const BREADCRUMB_HEIGHT: f32 = 28.0;

/// Visual styling and interaction configuration for [`TreemapChart`] and
/// [`paint_treemap`].
///
/// Formatter callbacks are `Arc`-shared and `Send + Sync`, so equality
/// compares them by pointer identity (`Arc::ptr_eq`) and `serde` skips them.
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct TreemapStyle {
    /// Continuous diverging color ramp used to fill leaf tiles.
    pub color_scale: DivergingColorScale,
    /// Outer background fill behind all groups and gaps.
    pub background: Color,
    /// Group container and header fill color.
    pub group_header_background: Color,
    /// Text color used in group headers and breadcrumb navigation.
    pub group_header_text_color: Color,
    /// Border color framing group containers and separating headers.
    pub group_border_color: Color,
    /// Border color drawn around the currently hovered tile.
    pub hover_border_color: Color,
    /// Background color for the hover tooltip card.
    pub tooltip_bg: Color,
    /// Border color for the hover tooltip card.
    pub tooltip_border: Color,
    /// Primary text color inside the hover tooltip card.
    pub tooltip_text_color: Color,
    /// Muted/secondary text color inside the hover tooltip card.
    pub tooltip_muted_text_color: Color,
    /// Text color used for inactive breadcrumb links and separators.
    pub breadcrumb_text_color: Color,
    /// Border width in logical pixels for the hovered tile highlight.
    pub hover_border_width: f32,
    /// Logical height reserved for each group header when room permits.
    pub group_header_height: f32,
    /// Logical gap separating adjacent groups and inset from group edges.
    pub group_gap: f32,
    /// Logical gap separating adjacent leaf tiles.
    pub tile_gap: f32,
    /// Corner radius in logical pixels applied to leaf tiles.
    pub tile_corner_radius: f32,
    /// Whether group headers are reserved and rendered.
    pub show_group_headers: bool,
    /// Whether hover tooltips are painted.
    pub show_tooltip: bool,
    /// Whether clicking a group header drills into that group in [`TreemapChart`].
    pub enable_drill_down: bool,
    /// Font family passed to GPUI text shaping.
    pub font_family: String,
    /// Base label font size in logical pixels (must be finite and positive).
    pub label_font_size: f32,
    /// Optional custom formatter for signed change values on tiles and tooltips.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub change_formatter: Option<ValueFormatter>,
    /// Optional custom formatter for weight values in tooltips.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub weight_formatter: Option<ValueFormatter>,
}

impl fmt::Debug for TreemapStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreemapStyle")
            .field("color_scale", &self.color_scale)
            .field("background", &self.background)
            .field("group_header_background", &self.group_header_background)
            .field("group_header_text_color", &self.group_header_text_color)
            .field("group_border_color", &self.group_border_color)
            .field("hover_border_color", &self.hover_border_color)
            .field("tooltip_bg", &self.tooltip_bg)
            .field("tooltip_border", &self.tooltip_border)
            .field("tooltip_text_color", &self.tooltip_text_color)
            .field("tooltip_muted_text_color", &self.tooltip_muted_text_color)
            .field("breadcrumb_text_color", &self.breadcrumb_text_color)
            .field("hover_border_width", &self.hover_border_width)
            .field("group_header_height", &self.group_header_height)
            .field("group_gap", &self.group_gap)
            .field("tile_gap", &self.tile_gap)
            .field("tile_corner_radius", &self.tile_corner_radius)
            .field("show_group_headers", &self.show_group_headers)
            .field("show_tooltip", &self.show_tooltip)
            .field("enable_drill_down", &self.enable_drill_down)
            .field("font_family", &self.font_family)
            .field("label_font_size", &self.label_font_size)
            .field(
                "change_formatter",
                &self.change_formatter.as_ref().map(|_| "<formatter>"),
            )
            .field(
                "weight_formatter",
                &self.weight_formatter.as_ref().map(|_| "<formatter>"),
            )
            .finish()
    }
}

impl PartialEq for TreemapStyle {
    fn eq(&self, other: &Self) -> bool {
        self.color_scale == other.color_scale
            && self.background == other.background
            && self.group_header_background == other.group_header_background
            && self.group_header_text_color == other.group_header_text_color
            && self.group_border_color == other.group_border_color
            && self.hover_border_color == other.hover_border_color
            && self.tooltip_bg == other.tooltip_bg
            && self.tooltip_border == other.tooltip_border
            && self.tooltip_text_color == other.tooltip_text_color
            && self.tooltip_muted_text_color == other.tooltip_muted_text_color
            && self.breadcrumb_text_color == other.breadcrumb_text_color
            && self.hover_border_width == other.hover_border_width
            && self.group_header_height == other.group_header_height
            && self.group_gap == other.group_gap
            && self.tile_gap == other.tile_gap
            && self.tile_corner_radius == other.tile_corner_radius
            && self.show_group_headers == other.show_group_headers
            && self.show_tooltip == other.show_tooltip
            && self.enable_drill_down == other.enable_drill_down
            && self.font_family == other.font_family
            && self.label_font_size == other.label_font_size
            && opt_arc_eq(&self.change_formatter, &other.change_formatter)
            && opt_arc_eq(&self.weight_formatter, &other.weight_formatter)
    }
}

impl Default for TreemapStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl TreemapStyle {
    /// Creates a dark-surface treemap style preset.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            color_scale: DivergingColorScale::dark(TrendPalette::green_up_dark(), 3.0),
            background: Color::from_rgb_hex(0x0d1117),
            group_header_background: Color::from_rgb_hex(0x161c26),
            group_header_text_color: Color::from_rgb_hex(0xc9d1d9),
            group_border_color: Color::from_rgb_hex(0x2a3342),
            hover_border_color: Color::from_rgb_hex(0xf0f6fc),
            tooltip_bg: Color::rgba(0x13, 0x19, 0x24, 244),
            tooltip_border: Color::from_rgb_hex(0x334155),
            tooltip_text_color: Color::from_rgb_hex(0xf1f5f9),
            tooltip_muted_text_color: Color::from_rgb_hex(0x94a3b8),
            breadcrumb_text_color: Color::from_rgb_hex(0x8b98ab),
            hover_border_width: DEFAULT_HOVER_BORDER_WIDTH,
            group_header_height: DEFAULT_GROUP_HEADER_HEIGHT,
            group_gap: DEFAULT_GROUP_GAP,
            tile_gap: DEFAULT_TILE_GAP,
            tile_corner_radius: DEFAULT_TILE_CORNER_RADIUS,
            show_group_headers: true,
            show_tooltip: true,
            enable_drill_down: true,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            change_formatter: None,
            weight_formatter: None,
        }
    }

    /// Creates a light-surface treemap style preset.
    #[must_use]
    pub fn light() -> Self {
        Self {
            color_scale: DivergingColorScale::light(TrendPalette::green_up_light(), 3.0),
            background: Color::from_rgb_hex(0xf6f8fa),
            group_header_background: Color::from_rgb_hex(0xeef2f7),
            group_header_text_color: Color::from_rgb_hex(0x1f2328),
            group_border_color: Color::from_rgb_hex(0xcfd7e2),
            hover_border_color: Color::from_rgb_hex(0x111827),
            tooltip_bg: Color::rgba(0xff, 0xff, 0xff, 248),
            tooltip_border: Color::from_rgb_hex(0xcbd5e1),
            tooltip_text_color: Color::from_rgb_hex(0x0f172a),
            tooltip_muted_text_color: Color::from_rgb_hex(0x64748b),
            breadcrumb_text_color: Color::from_rgb_hex(0x656d76),
            hover_border_width: DEFAULT_HOVER_BORDER_WIDTH,
            group_header_height: DEFAULT_GROUP_HEADER_HEIGHT,
            group_gap: DEFAULT_GROUP_GAP,
            tile_gap: DEFAULT_TILE_GAP,
            tile_corner_radius: DEFAULT_TILE_CORNER_RADIUS,
            show_group_headers: true,
            show_tooltip: true,
            enable_drill_down: true,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            label_font_size: DEFAULT_LABEL_FONT_SIZE,
            change_formatter: None,
            weight_formatter: None,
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

    /// Sets [`Self::group_header_height`].
    #[must_use]
    pub const fn with_group_header_height(mut self, height: f32) -> Self {
        self.group_header_height = height;
        self
    }

    /// Sets [`Self::group_gap`] and [`Self::tile_gap`].
    #[must_use]
    pub const fn with_gaps(mut self, group_gap: f32, tile_gap: f32) -> Self {
        self.group_gap = group_gap;
        self.tile_gap = tile_gap;
        self
    }

    /// Sets [`Self::tile_corner_radius`].
    #[must_use]
    pub const fn with_tile_corner_radius(mut self, radius: f32) -> Self {
        self.tile_corner_radius = radius;
        self
    }

    /// Sets [`Self::show_group_headers`].
    #[must_use]
    pub const fn with_show_group_headers(mut self, show: bool) -> Self {
        self.show_group_headers = show;
        self
    }

    /// Sets [`Self::show_tooltip`].
    #[must_use]
    pub const fn with_show_tooltip(mut self, show: bool) -> Self {
        self.show_tooltip = show;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Sets [`Self::enable_drill_down`].
    #[must_use]
    pub const fn with_enable_drill_down(mut self, enable: bool) -> Self {
        self.enable_drill_down = enable;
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

    /// Sets [`Self::breadcrumb_text_color`].
    #[must_use]
    pub const fn with_breadcrumb_text_color(mut self, color: Color) -> Self {
        self.breadcrumb_text_color = color;
        self
    }

    /// Sets [`Self::change_formatter`].
    #[must_use]
    pub fn with_change_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.change_formatter = formatter;
        self
    }

    /// Sets [`Self::weight_formatter`].
    #[must_use]
    pub fn with_weight_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.weight_formatter = formatter;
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
        check_non_negative("hover_border_width", self.hover_border_width)?;
        check_non_negative("group_header_height", self.group_header_height)?;
        check_non_negative("group_gap", self.group_gap)?;
        check_non_negative("tile_gap", self.tile_gap)?;
        check_non_negative("tile_corner_radius", self.tile_corner_radius)?;
        if !self.label_font_size.is_finite() || self.label_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "label_font_size",
                value: self.label_font_size,
            });
        }
        Ok(())
    }
}

fn check_non_negative(field: &'static str, value: f32) -> Result<(), ChartsError> {
    if !value.is_finite() || value < 0.0 {
        return Err(ChartsError::InvalidNonNegativeValue { field, value });
    }
    Ok(())
}

fn format_change(tile_change: f64, style: &TreemapStyle) -> String {
    if let Some(fmt) = &style.change_formatter {
        fmt(tile_change)
    } else {
        format_signed_pct(tile_change, true, 2)
    }
}

fn format_weight(weight: f64, style: &TreemapStyle) -> String {
    if let Some(fmt) = &style.weight_formatter {
        fmt(weight)
    } else {
        format_compact_number(weight)
    }
}

/// Paints a precomputed [`TreemapLayout`] inside `container_bounds`.
///
/// Silently returns if `style.validate()` fails or `container_bounds` is empty
/// or non-finite. Every group header, leaf tile, and tooltip is masked inside
/// its own bounds so labels never bleed across adjacent tiles.
#[allow(clippy::too_many_arguments)]
pub fn paint_treemap(
    layout: &TreemapLayout,
    style: &TreemapStyle,
    hovered_index: Option<usize>,
    cursor_local: Option<(f32, f32)>,
    container_bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_treemap_with_cache(
        layout,
        style,
        hovered_index,
        cursor_local,
        container_bounds,
        None,
        window,
        cx,
    );
}

/// Variant of [`paint_treemap`] reusing a caller-owned [`ChartRenderCache`]
/// for shaped tile and tooltip text across frames.
#[allow(clippy::too_many_arguments)]
pub fn paint_treemap_with_cache(
    layout: &TreemapLayout,
    style: &TreemapStyle,
    hovered_index: Option<usize>,
    cursor_local: Option<(f32, f32)>,
    container_bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() {
        return;
    }
    let ox = f32::from(container_bounds.origin.x);
    let oy = f32::from(container_bounds.origin.y);
    let cw = f32::from(container_bounds.size.width);
    let ch = f32::from(container_bounds.size.height);
    if !ox.is_finite()
        || !oy.is_finite()
        || !cw.is_finite()
        || !ch.is_finite()
        || cw <= 0.0
        || ch <= 0.0
    {
        return;
    }

    window.paint_quad(fill(container_bounds, color_to_hsla(style.background)));

    window.with_content_mask(
        Some(ContentMask {
            bounds: container_bounds,
        }),
        |window| {
            let group_bg = color_to_hsla(style.group_header_background);
            let group_border = color_to_hsla(style.group_border_color);
            let group_text = color_to_hsla(style.group_header_text_color);
            let group_radius = style.tile_corner_radius.min(3.0);

            for tile in &layout.tiles {
                if !tile.rect.is_valid_positive() {
                    continue;
                }
                let tile_bounds = Bounds::new(
                    point(px(ox + tile.rect.x), px(oy + tile.rect.y)),
                    size(px(tile.rect.width), px(tile.rect.height)),
                );
                if tile.is_group {
                    let radius = group_radius.min(tile.rect.width.min(tile.rect.height) * 0.5);
                    window.paint_quad(
                        fill(tile_bounds, group_bg)
                            .corner_radii(Corners::all(px(radius)))
                            .border_color(group_border)
                            .border_widths(Edges::all(px(1.0))),
                    );
                    if let Some(hdr) = tile.header_rect
                        && hdr.is_valid_positive()
                    {
                        let hdr_bounds = Bounds::new(
                            point(px(ox + hdr.x), px(oy + hdr.y)),
                            size(px(hdr.width), px(hdr.height)),
                        );
                        // Divider separating the group header from nested children.
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + hdr.x), px(oy + hdr.y + hdr.height - 1.0)),
                                size(px(hdr.width), px(1.0)),
                            ),
                            group_border,
                        ));
                        let hdr_fs =
                            (style.label_font_size * 0.85).clamp(9.0, (hdr.height - 4.0).max(9.0));
                        let hdr_lh = hdr_fs * 1.2;
                        let text_y = oy + hdr.y + ((hdr.height - hdr_lh) * 0.5).max(0.0);
                        window.with_content_mask(
                            Some(ContentMask { bounds: hdr_bounds }),
                            |window| {
                                let title_pad_x = 6.0_f32;
                                let center = style.color_scale.center;
                                let shaped_chg = if hdr.width >= 108.0 {
                                    let chg = format_change(tile.change, style);
                                    let chg_color =
                                        if tile.change.is_finite() && tile.change > center {
                                            color_to_hsla(style.color_scale.palette.up)
                                        } else if tile.change.is_finite() && tile.change < center {
                                            color_to_hsla(style.color_scale.palette.down)
                                        } else {
                                            group_text.opacity(0.75)
                                        };
                                    Some(shape_text(
                                        window,
                                        &chg,
                                        hdr_fs * 0.94,
                                        chg_color,
                                        FontWeight::MEDIUM,
                                        &style.font_family,
                                        text_cache,
                                    ))
                                } else {
                                    None
                                };
                                let reserved_chg_w = shaped_chg
                                    .as_ref()
                                    .map_or(0.0, |s| f32::from(s.width) + 6.0);
                                let title_max_w =
                                    (hdr.width - title_pad_x * 2.0 - reserved_chg_w).max(0.0);
                                let shaped_title = shape_text(
                                    window,
                                    &tile.label,
                                    hdr_fs,
                                    group_text,
                                    FontWeight::SEMIBOLD,
                                    &style.font_family,
                                    text_cache,
                                );
                                window.with_content_mask(
                                    Some(ContentMask {
                                        bounds: Bounds::new(
                                            point(px(ox + hdr.x + title_pad_x), px(oy + hdr.y)),
                                            size(px(title_max_w), px(hdr.height)),
                                        ),
                                    }),
                                    |window| {
                                        let _ = shaped_title.paint(
                                            point(px(ox + hdr.x + title_pad_x), px(text_y)),
                                            px(hdr_lh),
                                            TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    },
                                );

                                if let Some(shaped_chg) = shaped_chg {
                                    let chg_x = (ox + hdr.x + hdr.width
                                        - title_pad_x
                                        - f32::from(shaped_chg.width))
                                    .max(ox + hdr.x + title_pad_x);
                                    let _ = shaped_chg.paint(
                                        point(px(chg_x), px(text_y)),
                                        px(hdr_lh),
                                        TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                }
                            },
                        );
                    }
                } else {
                    paint_leaf_tile(tile, tile_bounds, style, text_cache, window, cx);
                }
            }

            if let Some(idx) = hovered_index
                && let Some(tile) = layout.tiles.get(idx)
                && tile.rect.is_valid_positive()
                && style.hover_border_width > 0.0
            {
                let h_bounds = Bounds::new(
                    point(px(ox + tile.rect.x), px(oy + tile.rect.y)),
                    size(px(tile.rect.width), px(tile.rect.height)),
                );
                let base_radius = if tile.is_group {
                    style.tile_corner_radius.min(3.0)
                } else {
                    style.tile_corner_radius
                };
                let radius = base_radius.min(tile.rect.width.min(tile.rect.height) * 0.5);
                window.paint_quad(
                    fill(h_bounds, color_to_hsla(Color::rgba(0, 0, 0, 0)))
                        .corner_radii(Corners::all(px(radius)))
                        .border_color(color_to_hsla(style.hover_border_color))
                        .border_widths(Edges::all(px(style.hover_border_width))),
                );
            }

            if style.show_tooltip
                && let Some(idx) = hovered_index
                && let Some(tile) = layout.tiles.get(idx)
            {
                let (anchor_x, anchor_y) = match cursor_local {
                    Some((lx, ly)) if lx.is_finite() && ly.is_finite() => (ox + lx, oy + ly),
                    _ => (
                        ox + tile.rect.x + tile.rect.width * 0.5,
                        oy + tile.rect.y + tile.rect.height * 0.5,
                    ),
                };
                paint_tile_tooltip(
                    tile,
                    anchor_x,
                    anchor_y,
                    container_bounds,
                    style,
                    text_cache,
                    window,
                    cx,
                );
            }
        },
    );
}

fn paint_leaf_tile(
    tile: &TreemapTile,
    tile_bounds: Bounds<Pixels>,
    style: &TreemapStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let w = tile.rect.width;
    let h = tile.rect.height;
    let bg_color = style.color_scale.sample(tile.change);
    let radius = style.tile_corner_radius.min(w.min(h) * 0.5);
    window.paint_quad(
        fill(tile_bounds, color_to_hsla(bg_color)).corner_radii(Corners::all(px(radius))),
    );

    // 4-level LOD typography.
    let lod = if w >= 76.0 && h >= 54.0 {
        3
    } else if w >= 46.0 && h >= 32.0 {
        2
    } else if w >= 30.0 && h >= 16.0 {
        1
    } else {
        0
    };
    if lod == 0 {
        return;
    }

    let fg = color_to_hsla(DivergingColorScale::contrast_text_color(bg_color));
    let fg_muted = fg.opacity(0.86);
    let max_fs = (style.label_font_size * 1.8).clamp(9.0, 22.0);
    let label_fs = (w.min(h * 1.4) * 0.17).clamp(9.0, 22.0).min(max_fs);
    let change_fs = (label_fs * 0.78).clamp(9.0, 16.0);
    let sec_fs = (label_fs * 0.66).clamp(9.0, 13.0);

    let pad_x = 3.0_f32.min(w * 0.08);
    let inner_w = (w - pad_x * 2.0).max(1.0);
    let ox = f32::from(tile_bounds.origin.x);
    let oy = f32::from(tile_bounds.origin.y);

    window.with_content_mask(
        Some(ContentMask {
            bounds: tile_bounds,
        }),
        |window| {
            let shaped_label = shape_text(
                window,
                &tile.label,
                label_fs,
                fg,
                FontWeight::BOLD,
                &style.font_family,
                text_cache,
            );
            let label_lh = (label_fs * 1.2).ceil();

            let shaped_change = if lod >= 2 {
                let change_str = format_change(tile.change, style);
                Some((
                    shape_text(
                        window,
                        &change_str,
                        change_fs,
                        fg_muted,
                        FontWeight::MEDIUM,
                        &style.font_family,
                        text_cache,
                    ),
                    (change_fs * 1.22).ceil(),
                ))
            } else {
                None
            };

            let shaped_sec = if lod >= 3
                && let Some(sec) = tile.secondary_label.as_deref()
                && !sec.is_empty()
            {
                let sec_lh = (sec_fs * 1.22).ceil();
                let used_h = label_lh + shaped_change.as_ref().map_or(0.0, |(_, lh)| *lh);
                if used_h + sec_lh + 6.0 <= h {
                    Some((
                        shape_text(
                            window,
                            sec,
                            sec_fs,
                            fg.opacity(0.76),
                            FontWeight::NORMAL,
                            &style.font_family,
                            text_cache,
                        ),
                        sec_lh,
                    ))
                } else {
                    None
                }
            } else {
                None
            };

            let total_h = label_lh
                + shaped_change.as_ref().map_or(0.0, |(_, lh)| *lh)
                + shaped_sec.as_ref().map_or(0.0, |(_, lh)| *lh);
            let mut y = oy + ((h - total_h) * 0.5).max(1.0);

            let _ = shaped_label.paint(
                point(px(ox + pad_x), px(y)),
                px(label_lh),
                TextAlign::Center,
                Some(px(inner_w)),
                window,
                cx,
            );
            y += label_lh;

            if let Some((chg, chg_lh)) = shaped_change {
                let _ = chg.paint(
                    point(px(ox + pad_x), px(y)),
                    px(chg_lh),
                    TextAlign::Center,
                    Some(px(inner_w)),
                    window,
                    cx,
                );
                y += chg_lh;
            }

            if let Some((sec, sec_lh)) = shaped_sec {
                let _ = sec.paint(
                    point(px(ox + pad_x), px(y)),
                    px(sec_lh),
                    TextAlign::Center,
                    Some(px(inner_w)),
                    window,
                    cx,
                );
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_tile_tooltip(
    tile: &TreemapTile,
    anchor_x: f32,
    anchor_y: f32,
    container_bounds: Bounds<Pixels>,
    style: &TreemapStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let bg = style.tooltip_bg;
    let border = style.tooltip_border;
    let primary_text = style.tooltip_text_color;
    let muted_text = style.tooltip_muted_text_color;

    let title_line = match tile.secondary_label.as_deref() {
        Some(sec) if !sec.is_empty() => format!("{} · {sec}", tile.label),
        _ => tile.label.clone(),
    };
    let change_line = format_change(tile.change, style);
    let weight_line = format!(
        "{} ({:.1}%)",
        format_weight(tile.weight, style),
        tile.weight_share * 100.0
    );
    let center = style.color_scale.center;
    let change_color = if tile.change.is_finite() && tile.change > center {
        style.color_scale.palette.up
    } else if tile.change.is_finite() && tile.change < center {
        style.color_scale.palette.down
    } else {
        muted_text
    };

    let mut lines: Vec<(&str, Color, FontWeight)> = Vec::with_capacity(5);
    if let Some(group) = tile.group_label.as_deref() {
        lines.push((group, muted_text, FontWeight::NORMAL));
    }
    lines.push((&title_line, primary_text, FontWeight::SEMIBOLD));
    lines.push((&change_line, change_color, FontWeight::SEMIBOLD));
    lines.push((&weight_line, muted_text, FontWeight::NORMAL));
    if tile.is_group && style.enable_drill_down {
        lines.push(("Click header to drill in", muted_text, FontWeight::NORMAL));
    }

    paint_tooltip_card(
        window,
        cx,
        anchor_x,
        anchor_y,
        container_bounds,
        &lines,
        bg,
        border,
        style.label_font_size.clamp(10.0, 12.5),
        &style.font_family,
        text_cache,
    );
}

#[derive(Clone, PartialEq, Eq)]
struct LayoutCacheKey {
    data_revision: u64,
    style_revision: u64,
    drill_path: Vec<String>,
    width_q: u32,
    height_q: u32,
}

struct CachedLayout {
    key: LayoutCacheKey,
    layout: TreemapLayout,
}

struct TreemapSharedState {
    nodes: Vec<TreemapNode>,
    style: TreemapStyle,
    data_revision: u64,
    style_revision: u64,
    drill_path: Vec<String>,
    cache: Option<CachedLayout>,
    last_bounds: Option<Bounds<Pixels>>,
    hovered_index: Option<usize>,
    cursor_local: Option<(f32, f32)>,
}

impl TreemapSharedState {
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
            drill_path: self.drill_path.clone(),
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
        let slice = layout::resolve_drill_slice(&self.nodes, &self.drill_path);
        let layout_bounds = TreemapRect::new(0.0, 0.0, w.max(0.0), h.max(0.0));
        let computed = compute_treemap_layout(slice, layout_bounds, &self.style);
        let prev_cache = self.cache.replace(CachedLayout {
            key,
            layout: computed,
        });
        let mut hover_invalidated = false;
        if let Some(idx) = self.hovered_index {
            let same_tile = match (
                prev_cache.as_ref().and_then(|c| c.layout.tiles.get(idx)),
                self.cache.as_ref().and_then(|c| c.layout.tiles.get(idx)),
            ) {
                (Some(prev), Some(next)) => prev.path == next.path && prev.id == next.id,
                _ => false,
            };
            if !same_tile {
                self.hovered_index = None;
                self.cursor_local = None;
                hover_invalidated = true;
            }
        }
        hover_invalidated
    }

    fn hit_test_window(
        &self,
        position: gpui_kit::Point<Pixels>,
    ) -> Option<(usize, (f32, f32), TreemapTile)> {
        let bounds = self.last_bounds?;
        let lx = f32::from(position.x - bounds.origin.x);
        let ly = f32::from(position.y - bounds.origin.y);
        if !lx.is_finite() || !ly.is_finite() {
            return None;
        }
        let entry = self.cache.as_ref()?;
        let idx = entry.layout.hit_test(lx, ly)?;
        let tile = entry.layout.tiles.get(idx)?.clone();
        Some((idx, (lx, ly), tile))
    }

    fn clear_hover(&mut self) -> bool {
        let changed = self.hovered_index.is_some() || self.cursor_local.is_some();
        self.hovered_index = None;
        self.cursor_local = None;
        changed
    }
}

type HoverCallback = Box<dyn Fn(Option<&TreemapTile>)>;
type ClickCallback = Box<dyn Fn(&TreemapTile)>;

/// Native GPUI events emitted by [`TreemapChart`] via [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TreemapEvent {
    /// The hovered tile changed (`None` when the pointer leaves or layout resets).
    HoverChanged(Option<TreemapTile>),
    /// A leaf tile or group header was clicked.
    Clicked(TreemapTile),
    /// The active drill-down group path changed.
    DrillDownChanged(Vec<String>),
}

/// Interactive GPUI treemap entity with cached layout, hover tooltips, click
/// callbacks, and hierarchical drill-down breadcrumbs.
pub struct TreemapChart {
    state: Rc<RefCell<TreemapSharedState>>,
    text_cache: Rc<ChartRenderCache>,
    on_hover: Option<HoverCallback>,
    on_click: Option<ClickCallback>,
    // Mirror of the currently hovered tile so `hovered_tile(&self)` can return
    // `Option<&TreemapTile>` without exposing an internal `RefCell` borrow.
    hovered_snapshot: Option<TreemapTile>,
}

impl EventEmitter<TreemapEvent> for TreemapChart {}

impl TreemapChart {
    /// Creates a new interactive treemap entity after validating `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if [`TreemapStyle::validate`] fails.
    pub fn try_new(
        nodes: Vec<TreemapNode>,
        style: TreemapStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        style.validate()?;
        Ok(Self::new(nodes, style, cx))
    }

    /// Creates a new interactive treemap entity from `nodes` and `style`.
    ///
    /// Accepts any `style` without calling [`TreemapStyle::validate`]; if
    /// invalid, painting is a silent no-op without painting a background until
    /// a valid style is applied via [`Self::try_set_style`].
    #[must_use]
    pub fn new(nodes: Vec<TreemapNode>, style: TreemapStyle, _cx: &mut Context<Self>) -> Self {
        Self {
            state: Rc::new(RefCell::new(TreemapSharedState {
                nodes,
                style,
                data_revision: 1,
                style_revision: 1,
                drill_path: Vec::new(),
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

    /// Replaces the dataset, validates the active drill path, clears hover
    /// state, and schedules a repaint.
    pub fn set_nodes(&mut self, nodes: Vec<TreemapNode>, cx: &mut Context<Self>) {
        let hover_changed = {
            let mut state = self.state.borrow_mut();
            state.nodes = nodes;
            state.data_revision = state.data_revision.wrapping_add(1);
            let mut path = std::mem::take(&mut state.drill_path);
            layout::sanitize_drill_path(&state.nodes, &mut path);
            state.drill_path = path;
            state.cache = None;
            state.clear_hover()
        };
        if hover_changed {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        cx.notify();
    }

    /// Validates and applies a new [`TreemapStyle`] atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `style.validate()` fails.
    pub fn try_set_style(
        &mut self,
        style: TreemapStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let hover_cleared = {
            let mut state = self.state.borrow_mut();
            let layout_changed = state.style.show_group_headers != style.show_group_headers
                || state.style.group_header_height != style.group_header_height
                || state.style.group_gap != style.group_gap
                || state.style.tile_gap != style.tile_gap;
            state.style = style;
            state.style_revision = state.style_revision.wrapping_add(1);
            if layout_changed {
                state.cache = None;
                state.clear_hover()
            } else {
                false
            }
        };
        if hover_cleared && self.hovered_snapshot.take().is_some() {
            self.fire_hover(None, cx);
        }
        cx.notify();
        Ok(())
    }

    /// Returns a cloned snapshot of the active [`TreemapStyle`].
    #[must_use]
    pub fn style(&self) -> TreemapStyle {
        self.state.borrow().style.clone()
    }

    /// Returns a cloned snapshot of the root [`TreemapNode`] slice.
    #[must_use]
    pub fn nodes(&self) -> Vec<TreemapNode> {
        self.state.borrow().nodes.clone()
    }

    /// Returns a cloned snapshot of the current drill-down path of group ids.
    #[must_use]
    pub fn drill_path(&self) -> Vec<String> {
        self.state.borrow().drill_path.clone()
    }

    /// Returns the currently hovered [`TreemapTile`], if any.
    #[must_use]
    pub fn hovered_tile(&self) -> Option<&TreemapTile> {
        self.hovered_snapshot.as_ref()
    }

    /// Drills into the direct child group matching `id` under the current drill
    /// path. Returns `true` when navigation occurred.
    pub fn drill_into(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let (entered, had_hover) = {
            let mut state = self.state.borrow_mut();
            let found = {
                let slice = layout::resolve_drill_slice(&state.nodes, &state.drill_path);
                slice.iter().any(|n| n.id == id && n.is_group())
            };
            if !found {
                (false, false)
            } else {
                state.drill_path.push(id.to_owned());
                let had_hover = state.clear_hover();
                (true, had_hover)
            }
        };
        if !entered {
            return false;
        }
        if had_hover {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        let path = self.state.borrow().drill_path.clone();
        cx.emit(TreemapEvent::DrillDownChanged(path));
        cx.notify();
        true
    }

    /// Pops one level from the drill-down path. Returns `true` when navigation
    /// occurred.
    pub fn drill_up(&mut self, cx: &mut Context<Self>) -> bool {
        let (popped, had_hover) = {
            let mut state = self.state.borrow_mut();
            if state.drill_path.pop().is_none() {
                (false, false)
            } else {
                (true, state.clear_hover())
            }
        };
        if !popped {
            return false;
        }
        if had_hover {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        let path = self.state.borrow().drill_path.clone();
        cx.emit(TreemapEvent::DrillDownChanged(path));
        cx.notify();
        true
    }

    /// Resets the drill-down path back to the root dataset.
    pub fn reset_drill(&mut self, cx: &mut Context<Self>) {
        self.truncate_drill(0, cx);
    }

    /// Registers a callback fired whenever the hovered tile changes.
    pub fn on_hover(&mut self, callback: impl Fn(Option<&TreemapTile>) + 'static) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Registers a callback fired when a leaf tile or group header is clicked.
    ///
    /// Clicking a tile notifies entity observers so hosts reading state updated
    /// by the callback refresh immediately.
    pub fn on_click(&mut self, callback: impl Fn(&TreemapTile) + 'static) -> &mut Self {
        self.on_click = Some(Box::new(callback));
        self
    }

    fn truncate_drill(&mut self, len: usize, cx: &mut Context<Self>) {
        let (changed, had_hover) = {
            let mut state = self.state.borrow_mut();
            if state.drill_path.len() <= len {
                (false, false)
            } else {
                state.drill_path.truncate(len);
                (true, state.clear_hover())
            }
        };
        if !changed {
            return;
        }
        if had_hover {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        let path = self.state.borrow().drill_path.clone();
        cx.emit(TreemapEvent::DrillDownChanged(path));
        cx.notify();
    }

    fn fire_hover(&self, tile: Option<&TreemapTile>, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_hover {
            cb(tile);
        }
        cx.emit(TreemapEvent::HoverChanged(tile.cloned()));
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (index_changed, should_notify, new_tile) = {
            let mut state = self.state.borrow_mut();
            let hit = state.hit_test_window(event.position);
            let show_tooltip = state.style.show_tooltip;
            match hit {
                Some((idx, local, tile)) => {
                    let prev_idx = state.hovered_index;
                    let prev_cursor = state.cursor_local;
                    state.hovered_index = Some(idx);
                    state.cursor_local = Some(local);
                    let idx_changed = prev_idx != Some(idx);
                    let cursor_moved = prev_cursor != Some(local);
                    (
                        idx_changed,
                        idx_changed || (show_tooltip && cursor_moved),
                        Some(tile),
                    )
                }
                None => {
                    let cleared = state.clear_hover();
                    (cleared, cleared, None)
                }
            }
        };

        if index_changed {
            self.hovered_snapshot = new_tile;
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
        let (clicked_tile, drilled_ids) = {
            let state = self.state.borrow();
            let Some((_, _, tile)) = state.hit_test_window(event.position) else {
                return;
            };
            let drill_ids = if tile.is_group && state.style.enable_drill_down {
                let slice = layout::resolve_drill_slice(&state.nodes, &state.drill_path);
                layout::resolve_node_ids_for_tile_path(slice, &tile.path)
            } else {
                Vec::new()
            };
            (tile, drill_ids)
        };

        let mut hover_cleared = false;
        let drilled = !drilled_ids.is_empty();
        if drilled {
            let mut state = self.state.borrow_mut();
            state.drill_path.extend(drilled_ids);
            hover_cleared = state.clear_hover();
        }
        if hover_cleared {
            self.hovered_snapshot = None;
            self.fire_hover(None, cx);
        }
        if drilled {
            let path = self.state.borrow().drill_path.clone();
            cx.emit(TreemapEvent::DrillDownChanged(path));
        }
        if let Some(cb) = &self.on_click {
            cb(&clicked_tile);
        }
        cx.emit(TreemapEvent::Clicked(clicked_tile));
        cx.notify();
    }

    fn render_breadcrumbs(
        &self,
        labels: &[String],
        bg: Color,
        border: Color,
        text: Color,
        muted: Color,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(10.0))
            .h(px(BREADCRUMB_HEIGHT))
            .w_full()
            .overflow_hidden()
            .bg(color_to_hsla(bg))
            .border_b_1()
            .border_color(color_to_hsla(border))
            .text_size(px(11.5))
            .child(
                div()
                    .id("treemap-crumb-root")
                    .cursor_pointer()
                    .text_color(color_to_hsla(muted))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|chart, _: &MouseDownEvent, _, cx| {
                            chart.reset_drill(cx);
                        }),
                    )
                    .child("All"),
            );

        for (i, label) in labels.iter().enumerate() {
            let is_last = i + 1 == labels.len();
            bar = bar.child(div().text_color(color_to_hsla(muted)).child("/"));
            if is_last {
                bar = bar.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color_to_hsla(text))
                        .child(label.clone()),
                );
            } else {
                let target_len = i + 1;
                bar = bar.child(
                    div()
                        .id(("treemap-crumb", i))
                        .cursor_pointer()
                        .text_color(color_to_hsla(muted))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |chart, _: &MouseDownEvent, _, cx| {
                                chart.truncate_drill(target_len, cx);
                            }),
                        )
                        .child(label.clone()),
                );
            }
        }
        bar
    }
}

impl Render for TreemapChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (style_valid, crumb_labels, bg, hdr_bg, border, text_color, muted_color) = {
            let state = self.state.borrow();
            let labels = layout::resolve_breadcrumb_labels(&state.nodes, &state.drill_path);
            (
                state.style.validate().is_ok(),
                labels,
                state.style.background,
                state.style.group_header_background,
                state.style.group_border_color,
                state.style.group_header_text_color,
                state.style.breadcrumb_text_color,
            )
        };

        let state_prepaint = self.state.clone();
        let state_paint = self.state.clone();
        let text_cache = Rc::clone(&self.text_cache);
        let weak_for_sync = cx.entity().downgrade();

        let mut root = div()
            .id(("treemap-chart", cx.entity_id()))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden();

        if style_valid {
            root = root.bg(color_to_hsla(bg));
            if !crumb_labels.is_empty() {
                root = root.child(self.render_breadcrumbs(
                    &crumb_labels,
                    hdr_bg,
                    border,
                    text_color,
                    muted_color,
                    cx,
                ));
            }
        }

        root.child(
            div()
                .id(("treemap-canvas", cx.entity_id()))
                .flex_1()
                .w_full()
                .min_h_0()
                .on_hover(cx.listener(Self::handle_hover_boundary))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
                .on_mouse_move(cx.listener(Self::handle_mouse_move))
                .child(
                    canvas(
                        move |bounds, _window, cx| {
                            let hover_invalidated =
                                state_prepaint.borrow_mut().ensure_layout(bounds);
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
                                paint_treemap_with_cache(
                                    &entry.layout,
                                    &state.style,
                                    state.hovered_index,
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
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Entity, InputEvent as _, TestAppContext};

    fn sample_tree() -> Vec<TreemapNode> {
        vec![
            TreemapNode::group(
                "tech",
                "Technology",
                vec![
                    TreemapNode::leaf("AAPL", "AAPL", 300.0, 1.5).with_secondary_label("Apple"),
                    TreemapNode::leaf("MSFT", "MSFT", 250.0, -0.8)
                        .with_secondary_label("Microsoft"),
                    TreemapNode::leaf("NVDA", "NVDA", 200.0, 3.2).with_secondary_label("NVIDIA"),
                ],
            ),
            TreemapNode::group(
                "fin",
                "Financials",
                vec![
                    TreemapNode::leaf("JPM", "JPM", 150.0, 0.4),
                    TreemapNode::leaf("BAC", "BAC", 100.0, -1.9),
                ],
            ),
        ]
    }

    #[test]
    fn group_auto_computes_weight_and_weighted_change() {
        let g = TreemapNode::group(
            "g",
            "Group",
            vec![
                TreemapNode::leaf("a", "A", 100.0, 2.0),
                TreemapNode::leaf("b", "B", 300.0, -2.0),
                TreemapNode::leaf("bad", "BAD", f64::NAN, 100.0),
                TreemapNode::leaf("neg", "NEG", -50.0, 50.0),
                TreemapNode::leaf("nan_chg", "NAN", 50.0, f64::NAN),
            ],
        );
        assert!(g.is_group());
        assert!((g.weight - 450.0).abs() < 1e-9);
        // Weighted change across valid (weight, change) pairs: (100*2 + 300*-2) / 400 = -1.0.
        assert!((g.change - (-1.0)).abs() < 1e-9);

        let empty_group = TreemapNode::group("e", "Empty", vec![]);
        assert!(!empty_group.is_group());
        assert_eq!(empty_group.weight, 0.0);
        assert_eq!(empty_group.change, 0.0);
    }

    #[test]
    fn squarified_layout_conserves_area_and_keeps_good_aspect_ratios() {
        let nodes = vec![
            TreemapNode::leaf("a", "A", 6.0, 1.0),
            TreemapNode::leaf("b", "B", 6.0, -1.0),
            TreemapNode::leaf("c", "C", 4.0, 2.0),
            TreemapNode::leaf("d", "D", 3.0, -2.0),
            TreemapNode::leaf("e", "E", 2.0, 0.0),
            TreemapNode::leaf("f", "F", 2.0, 0.5),
            TreemapNode::leaf("g", "G", 1.0, -0.5),
        ];
        let bounds = TreemapRect::new(0.0, 0.0, 600.0, 400.0);
        let style = TreemapStyle::dark()
            .with_gaps(0.0, 0.0)
            .with_show_group_headers(false);
        let layout = compute_treemap_layout(&nodes, bounds, &style);

        assert_eq!(layout.tiles.len(), nodes.len());
        assert!((layout.total_weight - 24.0).abs() < 1e-9);

        let total_area: f64 = layout
            .tiles
            .iter()
            .map(|t| f64::from(t.rect.width) * f64::from(t.rect.height))
            .sum();
        assert!((total_area - 240_000.0).abs() < 1.0, "area={total_area}");

        let share_sum: f64 = layout.tiles.iter().map(|t| t.weight_share).sum();
        assert!((share_sum - 1.0).abs() < 1e-9);

        // Textbook Bruls-Huizing-van Wijk [6,6,4,3,2,2,1] on 6x4 finishes with
        // tile `g` at 60x166.67 (25/9 ~= 2.78) and mean ratio well below 2.0.
        let mut ratio_sum = 0.0_f64;
        for tile in &layout.tiles {
            let ratio =
                (tile.rect.width / tile.rect.height).max(tile.rect.height / tile.rect.width);
            assert!(ratio < 2.8, "tile {} aspect ratio {ratio}", tile.id);
            ratio_sum += f64::from(ratio);
        }
        assert!(ratio_sum / (layout.tiles.len() as f64) < 2.0);
    }

    #[test]
    fn group_headers_and_recursion_compute_nested_weight_when_group_weight_zero() {
        let mut tech = TreemapNode::group(
            "tech",
            "Technology",
            vec![
                TreemapNode::leaf("a", "A", 100.0, 2.0),
                TreemapNode::leaf("b", "B", 100.0, -1.0),
            ],
        )
        .with_weight(0.0); // Force recursive descendant sum in layout.
        tech.children.push(TreemapNode::group(
            "sub",
            "Sub",
            vec![TreemapNode::leaf("c", "C", 50.0, 0.5)],
        ));

        let style = TreemapStyle::dark()
            .with_group_header_height(20.0)
            .with_gaps(2.0, 1.0);
        let bounds = TreemapRect::new(0.0, 0.0, 400.0, 300.0);
        let layout = compute_treemap_layout(&[tech], bounds, &style);

        assert!((layout.total_weight - 250.0).abs() < 1e-9);
        let tech_tile = layout.tiles.iter().find(|t| t.id == "tech").unwrap();
        assert!(tech_tile.is_group);
        let hdr = tech_tile.header_rect.expect("group header should exist");
        assert_eq!(hdr.height, 20.0);
        assert_eq!(layout.hit_test(hdr.x + 4.0, hdr.y + 4.0), Some(0));

        let leaf_a = layout.tiles.iter().find(|t| t.id == "a").unwrap();
        assert_eq!(leaf_a.group_label.as_deref(), Some("Technology"));
        assert!(leaf_a.rect.y >= hdr.y + hdr.height);
        let hit_a = layout
            .hit_test(
                leaf_a.rect.x + leaf_a.rect.width * 0.5,
                leaf_a.rect.y + leaf_a.rect.height * 0.5,
            )
            .unwrap();
        assert_eq!(layout.tiles[hit_a].id, "a");
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let style = TreemapStyle::dark();
        let bounds = TreemapRect::new(0.0, 0.0, 200.0, 150.0);

        assert!(compute_treemap_layout(&[], bounds, &style).tiles.is_empty());
        assert!(
            compute_treemap_layout(
                &sample_tree(),
                TreemapRect::new(0.0, 0.0, 0.0, 100.0),
                &style
            )
            .tiles
            .is_empty()
        );
        assert!(
            compute_treemap_layout(
                &sample_tree(),
                TreemapRect::new(f32::NAN, 0.0, 100.0, 100.0),
                &style
            )
            .tiles
            .is_empty()
        );

        let bad_nodes = vec![
            TreemapNode::leaf("zero", "Z", 0.0, 1.0),
            TreemapNode::leaf("neg", "N", -10.0, -1.0),
            TreemapNode::leaf("nan", "NaN", f64::NAN, f64::NAN),
            TreemapNode::leaf("inf", "Inf", f64::INFINITY, f64::NEG_INFINITY),
        ];
        assert!(
            compute_treemap_layout(&bad_nodes, bounds, &style)
                .tiles
                .is_empty()
        );

        // Deeply nested chain beyond MAX_TREEMAP_DEPTH does not overflow stack.
        let mut node = TreemapNode::leaf("leaf", "L", 10.0, 1.0);
        for i in 0..80 {
            node = TreemapNode::group(format!("g{i}"), format!("G{i}"), vec![node]);
        }
        let deep_layout =
            compute_treemap_layout(&[node], TreemapRect::new(0.0, 0.0, 800.0, 600.0), &style);
        assert!(!deep_layout.tiles.is_empty());

        // Tiny bounds cleanly suppress headers and recursion without negative extents.
        let tiny =
            compute_treemap_layout(&sample_tree(), TreemapRect::new(0.0, 0.0, 3.0, 3.0), &style);
        for tile in &tiny.tiles {
            assert!(tile.rect.width >= 0.0 && tile.rect.height >= 0.0);
        }
        // Huge finite weights do not produce NaN or panic.
        let huge = vec![
            TreemapNode::leaf("h1", "H1", f64::MAX * 0.4, 2.0),
            TreemapNode::leaf("h2", "H2", f64::MAX * 0.4, -2.0),
        ];
        let huge_layout = compute_treemap_layout(&huge, bounds, &style);
        assert_eq!(huge_layout.tiles.len(), 2);
        assert!(huge_layout.hit_test(f32::NAN, 10.0).is_none());
    }

    #[test]
    fn style_validate_checks_fields() {
        assert!(TreemapStyle::dark().validate().is_ok());
        assert!(TreemapStyle::light().validate().is_ok());
        assert!(
            TreemapStyle::dark()
                .with_color_domain(0.0, 0.0, 1.0)
                .validate()
                .is_err()
        );
        assert!(
            TreemapStyle::dark()
                .with_group_header_height(-1.0)
                .validate()
                .is_err()
        );
        assert!(
            TreemapStyle::dark()
                .with_gaps(-0.5, 0.0)
                .validate()
                .is_err()
        );
        assert!(
            TreemapStyle::dark()
                .with_gaps(0.0, f32::NAN)
                .validate()
                .is_err()
        );
        assert!(
            TreemapStyle::dark()
                .with_tile_corner_radius(-1.0)
                .validate()
                .is_err()
        );

        let mut bad_font = TreemapStyle::dark();
        bad_font.label_font_size = 0.0;
        assert!(bad_font.validate().is_err());

        let mut bad_border = TreemapStyle::dark();
        bad_border.hover_border_width = -1.0;
        assert!(bad_border.validate().is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_data_and_style() {
        use std::sync::Arc;

        let tree = sample_tree();
        let json = serde_json::to_string(&tree).unwrap();
        let decoded: Vec<TreemapNode> = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, tree);

        let rect = TreemapRect::new(10.0, 20.0, 300.0, 200.0);
        assert_eq!(
            serde_json::from_str::<TreemapRect>(&serde_json::to_string(&rect).unwrap()).unwrap(),
            rect
        );

        let style = TreemapStyle::light()
            .with_color_domain(-5.0, 0.0, 5.0)
            .with_gaps(4.0, 2.0)
            .with_show_group_headers(false)
            .with_tooltip_colors(
                Color::rgba(0x11, 0x22, 0x33, 240),
                Color::from_rgb_hex(0x445566),
                Color::from_rgb_hex(0xeef2f7),
                Color::from_rgb_hex(0x99aabb),
            )
            .with_breadcrumb_text_color(Color::from_rgb_hex(0x778899))
            .with_change_formatter(Some(Arc::new(|v| format!("{v:.1}%"))));
        let sjson = serde_json::to_string(&style).unwrap();
        let sdecoded: TreemapStyle = serde_json::from_str(&sjson).unwrap();
        assert!(sdecoded.change_formatter.is_none());
        assert_eq!(sdecoded.color_scale, style.color_scale);
        assert_eq!(sdecoded.tooltip_bg, style.tooltip_bg);
        assert_eq!(sdecoded.tooltip_border, style.tooltip_border);
        assert_eq!(sdecoded.tooltip_text_color, style.tooltip_text_color);
        assert_eq!(
            sdecoded.tooltip_muted_text_color,
            style.tooltip_muted_text_color
        );
        assert_eq!(sdecoded.breadcrumb_text_color, style.breadcrumb_text_color);
        assert_eq!(sdecoded.group_gap, 4.0);
        assert_eq!(sdecoded.tile_gap, 2.0);
        assert!(!sdecoded.show_group_headers);

        let default_style: TreemapStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(default_style, TreemapStyle::default());
    }

    struct ChartHost {
        chart: Entity<TreemapChart>,
    }

    impl Render for ChartHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn headless_entity_render_hover_and_drill_down(cx: &mut TestAppContext) {
        let hover_events = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
        let click_events = Rc::new(RefCell::new(Vec::<String>::new()));

        let chart = cx.update(|cx| {
            let hover_log = hover_events.clone();
            let click_log = click_events.clone();
            cx.new(|cx| {
                let mut chart = TreemapChart::new(sample_tree(), TreemapStyle::dark(), cx);
                chart
                    .on_hover(move |tile| {
                        hover_log.borrow_mut().push(tile.map(|t| t.id.clone()));
                    })
                    .on_click(move |tile| {
                        click_log.borrow_mut().push(tile.id.clone());
                    });
                chart
            })
        });

        let win_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(500.0)), move |_, _| ChartHost {
            chart: win_chart,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial draw");

        // Locate the Technology header and hover + click to drill down.
        let (hdr_pt, leaf_pt) = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let layout = &state.cache.as_ref().unwrap().layout;
            let tech = layout.tiles.iter().find(|t| t.id == "tech").unwrap();
            let hdr = tech.header_rect.unwrap();
            let aapl = layout.tiles.iter().find(|t| t.id == "AAPL").unwrap();
            (
                point(px(hdr.x + 12.0), px(hdr.y + hdr.height * 0.5)),
                point(
                    px(aapl.rect.x + aapl.rect.width * 0.5),
                    px(aapl.rect.y + aapl.rect.height * 0.5),
                ),
            )
        });

        // Hover leaf first.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: leaf_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("draw with tooltip");
        assert_eq!(
            chart.read_with(cx, |c, _| c.hovered_tile().map(|t| t.id.clone())),
            Some("AAPL".to_owned())
        );

        // Hover header and click to drill into Technology.
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: hdr_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: MouseButton::Left,
                    position: hdr_pt,
                    modifiers: gpui_kit::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("draw drilled view");

        assert_eq!(
            chart.read_with(cx, |c, _| c.drill_path()),
            vec!["tech".to_owned()]
        );
        assert!(click_events.borrow().contains(&"tech".to_owned()));
        assert!(!hover_events.borrow().is_empty());

        // Invalid style mutation must fail without altering current style.
        let prev_style = chart.read_with(cx, |c, _| c.style());
        let err = chart.update(cx, |c, cx| {
            c.try_set_style(TreemapStyle::dark().with_gaps(-2.0, 0.0), cx)
        });
        assert!(err.is_err());
        assert_eq!(chart.read_with(cx, |c, _| c.style()), prev_style);

        // Replacing nodes without "tech" clears invalid drill path cleanly.
        chart.update(cx, |c, cx| {
            c.set_nodes(vec![TreemapNode::leaf("SPY", "SPY", 500.0, 0.5)], cx);
        });
        assert!(chart.read_with(cx, |c, _| c.drill_path().is_empty()));
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw replaced root");
    }

    #[gpui_kit::test]
    fn style_and_layout_rebuild_hover_invariants(cx: &mut TestAppContext) {
        let hover_events = Rc::new(RefCell::new(Vec::<Option<String>>::new()));
        let chart = cx.update(|cx| {
            let hover_log = hover_events.clone();
            cx.new(|cx| {
                let mut chart = TreemapChart::new(sample_tree(), TreemapStyle::dark(), cx);
                chart.on_hover(move |tile| {
                    hover_log.borrow_mut().push(tile.map(|t| t.id.clone()));
                });
                chart
            })
        });

        let win_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(500.0)), move |_, _| ChartHost {
            chart: win_chart,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("initial draw");

        let leaf_pt = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let layout = &state.cache.as_ref().unwrap().layout;
            let aapl = layout.tiles.iter().find(|t| t.id == "AAPL").unwrap();
            point(
                px(aapl.rect.x + aapl.rect.width * 0.5),
                px(aapl.rect.y + aapl.rect.height * 0.5),
            )
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: leaf_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover draw");
        assert!(chart.read_with(cx, |c, _| c.hovered_tile().is_some()));

        // Non-layout style update preserves hover and emits no None callback.
        hover_events.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            let mut style = c.style();
            style.hover_border_color = Color::from_rgb_hex(0xffaa00);
            c.try_set_style(style, cx).unwrap();
        });
        assert!(chart.read_with(cx, |c, _| c.hovered_tile().is_some()));
        assert!(hover_events.borrow().is_empty());

        // Layout-affecting style update clears hover and emits on_hover(None).
        chart.update(cx, |c, cx| {
            let style = c.style().with_show_group_headers(false);
            c.try_set_style(style, cx).unwrap();
        });
        assert!(chart.read_with(cx, |c, _| c.hovered_tile().is_none()));
        assert_eq!(*hover_events.borrow(), vec![None]);

        // Layout rebuild that invalidates hovered tile clears highlight, snapshot, and fires None.
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("redraw without headers");
        let leaf_pt2 = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let layout = &state.cache.as_ref().unwrap().layout;
            let aapl = layout.tiles.iter().find(|t| t.id == "AAPL").unwrap();
            point(
                px(aapl.rect.x + aapl.rect.width * 0.5),
                px(aapl.rect.y + aapl.rect.height * 0.5),
            )
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: leaf_pt2,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover before resize");
        hover_events.borrow_mut().clear();

        // Simulate resize to zero bounds so recomputed layout has no tiles.
        let invalidated = chart.read_with(cx, |c, _| {
            let mut state = c.state.borrow_mut();
            state.ensure_layout(Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(0.0))))
        });
        assert!(invalidated);
        assert!(chart.read_with(cx, |c, _| c.state.borrow().hovered_index.is_none()));

        // Reset hover back and test deferred sync through canvas prepaint on zero-size draw.
        chart.update(cx, |c, cx| {
            let mut style = c.style();
            style.group_gap = 4.0;
            c.try_set_style(style, cx).unwrap();
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw with updated gap");
        let group_hdr_style = chart.read_with(cx, |c, _| {
            c.style()
                .with_show_group_headers(true)
                .with_group_header_height(20.0)
        });
        chart.update(cx, |c, cx| {
            c.try_set_style(group_hdr_style, cx).unwrap();
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw with headers");
        let hdr_pt = chart.read_with(cx, |c, _| {
            let state = c.state.borrow();
            let layout = &state.cache.as_ref().unwrap().layout;
            let tech = layout.tiles.iter().find(|t| t.id == "tech").unwrap();
            let hdr = tech.header_rect.unwrap();
            point(px(hdr.x + 8.0), px(hdr.y + 8.0))
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: hdr_pt,
                    pressed_button: None,
                    modifiers: gpui_kit::Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            let _ = window.draw(cx);
        })
        .expect("hover header");
        assert!(chart.read_with(cx, |c, _| c.hovered_tile().is_some()));
        hover_events.borrow_mut().clear();

        // Force rebuild where index 0 changes identity by replacing layout tile in cache and bumping bounds width.
        chart.read_with(cx, |c, _| {
            let mut state = c.state.borrow_mut();
            let cache = state.cache.as_mut().unwrap();
            cache.layout.tiles[0].id = "different".to_owned();
            cache.key.width_q = cache.key.width_q.saturating_add(1);
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw with changed tile identity");
        assert!(chart.read_with(cx, |c, _| c.state.borrow().hovered_index.is_none()));
        assert!(chart.read_with(cx, |c, _| c.hovered_tile().is_none()));
        assert_eq!(*hover_events.borrow(), vec![None]);
    }

    #[test]
    fn group_change_normalization_and_extreme_weight_ratios() {
        let g = TreemapNode::group(
            "max",
            "Max",
            vec![
                TreemapNode::leaf("a", "A", 1.0, f64::MAX),
                TreemapNode::leaf("b", "B", 1.0, f64::MAX),
            ],
        );
        assert!(g.change.is_finite());
        assert_eq!(g.change, f64::MAX);

        let extreme = vec![
            TreemapNode::leaf("huge", "Huge", 1.0, 1.0),
            TreemapNode::leaf("tiny1", "T1", 1e-315, -1.0),
            TreemapNode::leaf("tiny2", "T2", 1e-316, 0.5),
        ];
        let layout = compute_treemap_layout(
            &extreme,
            TreemapRect::new(0.0, 0.0, 400.0, 300.0),
            &TreemapStyle::dark(),
        );
        assert!(!layout.tiles.is_empty());
        for tile in &layout.tiles {
            assert!(tile.rect.x.is_finite() && tile.rect.y.is_finite());
            assert!(tile.rect.width >= 0.0 && tile.rect.height >= 0.0);
        }
    }

    #[test]
    fn nested_zero_weight_subgroups_match_group_weight_share_and_area() {
        let sub_inner = TreemapNode::group(
            "inner",
            "Inner",
            vec![
                TreemapNode::leaf("c", "C", 100.0, 4.0),
                TreemapNode::leaf("d", "D", 100.0, 2.0),
            ],
        )
        .with_weight(0.0);
        let sub_nan = TreemapNode::group(
            "nan_grp",
            "NaN",
            vec![TreemapNode::leaf("n", "N", 100.0, f64::NAN)],
        )
        .with_weight(0.0);
        let root = TreemapNode::group(
            "root",
            "Root",
            vec![TreemapNode::leaf("a", "A", 100.0, -2.0), sub_inner, sub_nan],
        );
        assert!((root.weight - 400.0).abs() < 1e-9);
        // Weighted change across valid finite descendants: (100*-2 + 100*4 + 100*2) / 300 = 4/3.
        assert!((root.change - (4.0 / 3.0)).abs() < 1e-9);

        let zero_root = root.clone().with_weight(0.0);
        let style = TreemapStyle::dark()
            .with_gaps(0.0, 0.0)
            .with_show_group_headers(false);
        let bounds = TreemapRect::new(0.0, 0.0, 400.0, 200.0);
        let layout = compute_treemap_layout(&[zero_root], bounds, &style);
        assert!((layout.total_weight - 400.0).abs() < 1e-9);

        let total_area = f64::from(bounds.width) * f64::from(bounds.height);
        let leaf_share_sum: f64 = layout
            .tiles
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| t.weight_share)
            .sum();
        assert!((leaf_share_sum - 1.0).abs() < 1e-9);

        for tile in &layout.tiles {
            let area = f64::from(tile.rect.width) * f64::from(tile.rect.height);
            let area_share = area / total_area;
            assert!(
                (area_share - tile.weight_share).abs() < 1e-5,
                "tile {}: area_share={area_share}, weight_share={}",
                tile.id,
                tile.weight_share
            );
        }
        let inner_tile = layout.tiles.iter().find(|t| t.id == "inner").unwrap();
        assert!((inner_tile.weight - 200.0).abs() < 1e-9);
        assert!((inner_tile.weight_share - 0.5).abs() < 1e-9);
        assert!((inner_tile.change - 3.0).abs() < 1e-9);

        // Deep chain of zero-weight groups must finish in O(N) time instead of 2^depth.
        let mut chain = TreemapNode::leaf("tip", "Tip", 1.0, 3.0);
        for d in 0..32 {
            chain =
                TreemapNode::group(format!("g{d}"), format!("G{d}"), vec![chain]).with_weight(0.0);
        }
        let deep_layout =
            compute_treemap_layout(&[chain], TreemapRect::new(0.0, 0.0, 200.0, 200.0), &style);
        assert!((deep_layout.total_weight - 1.0).abs() < 1e-9);
        assert_eq!(deep_layout.tiles[0].change, 3.0);
    }
}
