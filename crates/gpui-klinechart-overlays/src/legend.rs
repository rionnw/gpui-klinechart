//! Corner legend overlay primitive (`LegendPrimitive`) showing live or
//! crosshair-tracked OHLCV values and mounted series readouts per pane.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, CursorStyle, Edges, FontWeight, Hsla, Pixels, Point,
    ShapedLine, TextAlign, Window, fill, point, px, size,
};
use gpui_klinechart::core::{ValueConstraint, ValueSeries};
use gpui_klinechart::{
    Color, MainSeriesStyle, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope, SeriesId, ValueFormat,
};

use crate::error::{OverlayError, validate_pane, validate_positive, validate_range};
use crate::stroke::bounds_contains;

const MAX_LEGEND_FONT_SIZE: f32 = 64.0;
const MIN_PLOT_WIDTH: f64 = 24.0;
const MIN_PLOT_HEIGHT: f64 = 16.0;
const DEFAULT_OUTER_PAD_X: f32 = 8.0;
const DEFAULT_OUTER_PAD_Y: f32 = 6.0;
const DEFAULT_CORNER_RADIUS: f32 = 3.0;
const DEFAULT_FONT_SIZE: f32 = 11.5;
const DEFAULT_BACKGROUND_ALPHA: f32 = 0.72;
const ROW_PAD_X: f64 = 5.0;
const ROW_PAD_Y: f64 = 2.0;
const ROW_GAP: f64 = 4.0;
const ITEM_GAP: f64 = 10.0;
const LABEL_VAL_GAP: f64 = 3.5;
const SWATCH_SIZE: f64 = 6.0;
const SWATCH_GAP: f64 = 5.0;
const BTN_GAP: f64 = 3.0;
const DIM_ALPHA_FACTOR: f32 = 0.42;
const REMOVE_DIM_ALPHA_FACTOR: f32 = 0.72;
const LEGEND_TOGGLE_PREFIX: &str = "legend:toggle:";
const LEGEND_REMOVE_PREFIX: &str = "legend:remove:";

/// Corner placement for [`LegendPrimitive`] inside its target pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LegendAnchor {
    /// Top-left corner of the plot area.
    #[default]
    TopLeft,
    /// Top-right corner of the plot area.
    TopRight,
    /// Bottom-left corner of the plot area.
    BottomLeft,
    /// Bottom-right corner of the plot area.
    BottomRight,
}

/// Visual appearance and positioning configuration for [`LegendPrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct LegendStyle {
    /// Corner anchor inside the pane plot rectangle.
    pub anchor: LegendAnchor,
    /// Font size in logical pixels (`0.0 < font_size <= 64.0`).
    pub font_size: f32,
    /// Semi-transparent backdrop alpha (`0.0..=1.0`) when
    /// [`Self::background_color`] is `None`.
    pub background_alpha: f32,
    /// Optional explicit row backdrop fill (`None` uses `palette.panel_background`
    /// with [`Self::background_alpha`]).
    pub background_color: Option<Color>,
    /// Optional 1px border color drawn around each legend row (`None` disables border).
    pub border_color: Option<Color>,
    /// Optional primary text color override (`None` uses `palette.text`).
    pub text_color: Option<Color>,
    /// Optional muted label text color override (`None` uses `palette.muted_text`).
    pub muted_text_color: Option<Color>,
    /// Row corner radius in logical pixels (finite and `>= 0.0`).
    pub corner_radius: f32,
    /// Horizontal outer margin from the pane plot edge in logical pixels (finite and `>= 0.0`).
    pub padding_x: f32,
    /// Vertical outer margin from the pane plot edge in logical pixels (finite and `>= 0.0`).
    pub padding_y: f32,
}

impl Default for LegendStyle {
    fn default() -> Self {
        Self {
            anchor: LegendAnchor::TopLeft,
            font_size: DEFAULT_FONT_SIZE,
            background_alpha: DEFAULT_BACKGROUND_ALPHA,
            background_color: None,
            border_color: None,
            text_color: None,
            muted_text_color: None,
            corner_radius: DEFAULT_CORNER_RADIUS,
            padding_x: DEFAULT_OUTER_PAD_X,
            padding_y: DEFAULT_OUTER_PAD_Y,
        }
    }
}

impl LegendStyle {
    /// Sets [`Self::anchor`] and returns `self`.
    #[must_use]
    pub fn with_anchor(mut self, anchor: LegendAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// Sets [`Self::font_size`] and returns `self`.
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets [`Self::background_alpha`] and returns `self`.
    #[must_use]
    pub fn with_background_alpha(mut self, alpha: f32) -> Self {
        self.background_alpha = alpha;
        self
    }

    /// Sets [`Self::background_color`] and returns `self`.
    #[must_use]
    pub fn with_background_color(mut self, color: Color) -> Self {
        self.background_color = Some(color);
        self
    }

    /// Sets [`Self::border_color`] and returns `self`.
    #[must_use]
    pub fn with_border_color(mut self, color: Color) -> Self {
        self.border_color = Some(color);
        self
    }

    /// Sets [`Self::text_color`] and returns `self`.
    #[must_use]
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Sets [`Self::muted_text_color`] and returns `self`.
    #[must_use]
    pub fn with_muted_text_color(mut self, color: Color) -> Self {
        self.muted_text_color = Some(color);
        self
    }

    /// Sets [`Self::corner_radius`] and returns `self`.
    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Sets [`Self::padding_x`] and returns `self`.
    #[must_use]
    pub fn with_padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = padding_x;
        self
    }

    /// Sets [`Self::padding_y`] and returns `self`.
    #[must_use]
    pub fn with_padding_y(mut self, padding_y: f32) -> Self {
        self.padding_y = padding_y;
        self
    }

    /// Validates all numeric style fields.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if `font_size`, `background_alpha`,
    /// `corner_radius`, `padding_x`, or `padding_y` is non-finite or out of range.
    pub fn validate(&self) -> Result<(), OverlayError> {
        validate_positive("font_size", self.font_size)?;
        if self.font_size > MAX_LEGEND_FONT_SIZE {
            return Err(OverlayError::InvalidRange {
                field: "font_size",
                value: self.font_size,
                min: 0.0,
                max: MAX_LEGEND_FONT_SIZE,
            });
        }
        validate_range("background_alpha", self.background_alpha, 0.0, 1.0)?;
        validate_range("corner_radius", self.corner_radius, 0.0, f32::MAX)?;
        validate_range("padding_x", self.padding_x, 0.0, f32::MAX)?;
        validate_range("padding_y", self.padding_y, 0.0, f32::MAX)?;
        Ok(())
    }
}

/// Typed hit target decoded from a [`PrimitiveHit`] produced by an interactive
/// [`LegendPrimitive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LegendHit {
    /// Clicked the visibility toggle button (`●`/`○`) of a series item.
    ToggleSeries(SeriesId),
    /// Clicked the remove button (`×`) of a series item.
    RemoveSeries(SeriesId),
}

impl LegendHit {
    /// Parses a [`PrimitiveHit`] produced by [`LegendPrimitive`], reconstructing
    /// [`SeriesId`] via [`SeriesId::from_raw`].
    #[must_use]
    pub fn parse(hit: &PrimitiveHit) -> Option<Self> {
        Self::parse_with(hit, |raw| Some(SeriesId::from_raw(raw)))
    }

    /// Parses a [`PrimitiveHit`] produced by [`LegendPrimitive`], resolving the
    /// numeric series identifier via `resolve`.
    #[must_use]
    pub fn parse_with(
        hit: &PrimitiveHit,
        resolve: impl FnOnce(u64) -> Option<SeriesId>,
    ) -> Option<Self> {
        if let Some(raw) = hit.part_id.strip_prefix(LEGEND_TOGGLE_PREFIX) {
            let id = raw.parse::<u64>().ok()?;
            return resolve(id).map(Self::ToggleSeries);
        }
        if let Some(raw) = hit.part_id.strip_prefix(LEGEND_REMOVE_PREFIX) {
            let id = raw.parse::<u64>().ok()?;
            return resolve(id).map(Self::RemoveSeries);
        }
        None
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CachedHitKey {
    plot_bounds_bits: [u32; 4],
    font_size_bits: u32,
    padding_x_bits: u32,
    padding_y_bits: u32,
    anchor: LegendAnchor,
    layout: LegendLayout,
    crosshair_index: Option<usize>,
    main_series_visible: bool,
    ohlc_primary: bool,
    meta_hash: u64,
}

fn clip_bounds_to_row(inner: Bounds<Pixels>, row: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let x0 = f32::from(inner.origin.x).max(f32::from(row.origin.x));
    let y0 = f32::from(inner.origin.y).max(f32::from(row.origin.y));
    let x1 = (f32::from(inner.origin.x) + f32::from(inner.size.width))
        .min(f32::from(row.origin.x) + f32::from(row.size.width));
    let y1 = (f32::from(inner.origin.y) + f32::from(inner.size.height))
        .min(f32::from(row.origin.y) + f32::from(row.size.height));
    (x1 > x0 && y1 > y0).then(|| Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(y1 - y0))))
}

#[derive(Debug, Clone, Default)]
struct CachedLegendHits {
    key: Option<CachedHitKey>,
    rects: Vec<(SeriesId, bool, Bounds<Pixels>)>,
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
    style: LegendStyle,
    interactive: bool,
    visible: bool,
    series_labels: HashMap<SeriesId, String>,
    hidden_series: HashSet<SeriesId>,
    cached_hits: std::cell::RefCell<CachedLegendHits>,
}

impl Default for LegendPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl LegendPrimitive {
    /// Creates a visible, passive legend mounted on [`PaneId::Main`].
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
            style: LegendStyle::default(),
            interactive: false,
            visible: true,
            series_labels: HashMap::new(),
            hidden_series: HashSet::new(),
            cached_hits: std::cell::RefCell::new(CachedLegendHits::default()),
        }
    }

    fn invalidate_cached_hits(&self) {
        let mut cache = self.cached_hits.borrow_mut();
        cache.key = None;
        cache.rects.clear();
    }

    fn cache_key(&self, ctx: &PrimitivePaintContext<'_>) -> CachedHitKey {
        use std::hash::{Hash, Hasher};

        let bounds = ctx.plot_bounds();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ctx.style().font_family.hash(&mut hasher);
        ctx.style().tabular_nums.hash(&mut hasher);
        for s in ctx.pane_series() {
            s.id.hash(&mut hasher);
            s.visible.hash(&mut hasher);
            s.title.hash(&mut hasher);
        }
        CachedHitKey {
            plot_bounds_bits: [
                f32::from(bounds.origin.x).to_bits(),
                f32::from(bounds.origin.y).to_bits(),
                f32::from(bounds.size.width).to_bits(),
                f32::from(bounds.size.height).to_bits(),
            ],
            font_size_bits: self.style.font_size.to_bits(),
            padding_x_bits: self.style.padding_x.to_bits(),
            padding_y_bits: self.style.padding_y.to_bits(),
            anchor: self.style.anchor,
            layout: self.layout,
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
        self.invalidate_cached_hits();
    }

    /// Returns the configured header title, if any.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Enables or disables primary OHLC/scalar readouts on [`PaneId::Main`].
    pub fn set_show_primary(&mut self, show: bool) {
        self.show_primary = show;
        self.invalidate_cached_hits();
    }

    /// Returns whether primary OHLC/scalar readouts are enabled.
    #[must_use]
    pub fn shows_primary(&self) -> bool {
        self.show_primary
    }

    /// Enables or disables bar-over-bar change/percentage display.
    pub fn set_show_change(&mut self, show: bool) {
        self.show_change = show;
        self.invalidate_cached_hits();
    }

    /// Returns whether change/percentage display is enabled.
    #[must_use]
    pub fn shows_change(&self) -> bool {
        self.show_change
    }

    /// Enables or disables volume readout inside the primary bar legend.
    pub fn set_show_volume(&mut self, show: bool) {
        self.show_volume = show;
        self.invalidate_cached_hits();
    }

    /// Returns whether volume readout is enabled.
    #[must_use]
    pub fn shows_volume(&self) -> bool {
        self.show_volume
    }

    /// Enables or disables mounted series readouts on this pane.
    pub fn set_show_series(&mut self, show: bool) {
        self.show_series = show;
        self.invalidate_cached_hits();
    }

    /// Returns whether mounted series readouts are enabled.
    #[must_use]
    pub fn shows_series(&self) -> bool {
        self.show_series
    }

    /// Enables or disables colored square swatches next to series labels.
    pub fn set_show_color_swatch(&mut self, show: bool) {
        self.show_color_swatch = show;
        self.invalidate_cached_hits();
    }

    /// Returns whether colored swatches are shown next to series labels.
    #[must_use]
    pub fn shows_color_swatch(&self) -> bool {
        self.show_color_swatch
    }

    /// Sets the series row layout ([`LegendLayout::Inline`] or [`LegendLayout::Stacked`]).
    pub fn set_layout(&mut self, layout: LegendLayout) {
        self.layout = layout;
        self.invalidate_cached_hits();
    }

    /// Returns the active row layout.
    #[must_use]
    pub fn layout(&self) -> LegendLayout {
        self.layout
    }

    /// Returns the active [`LegendStyle`].
    #[must_use]
    pub fn style(&self) -> &LegendStyle {
        &self.style
    }

    /// Atomically validates and replaces [`LegendStyle`].
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field in `style` is invalid, leaving the
    /// previous style unchanged.
    pub fn try_set_style(&mut self, style: LegendStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.style = style;
        self.invalidate_cached_hits();
        Ok(())
    }

    /// Enables or disables interactive toggle (`●`/`○`) and remove (`×`)
    /// buttons on series items with a [`SeriesId`].
    ///
    /// Defaults to `false` so passive legends never intercept plot clicks.
    /// `KLineChart` caches [`Primitive::is_hit_testable`] at mount time and
    /// refreshes it on [`gpui_klinechart::KLineChart::invalidate_primitives`],
    /// so call `invalidate_primitives` after changing this flag on a mounted
    /// legend.
    ///
    /// When `true`, hidden series remain rendered dimmed so users can click
    /// toggle to show them again.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
        self.invalidate_cached_hits();
    }

    /// Returns whether interactive series toggle/remove controls are enabled.
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.interactive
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
        self.style.font_size = font_size;
        self.invalidate_cached_hits();
        Ok(())
    }

    /// Returns the legend font size in logical pixels.
    #[must_use]
    pub fn font_size(&self) -> f32 {
        self.style.font_size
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
        self.style.background_alpha = alpha;
        Ok(())
    }

    /// Returns the row backdrop alpha.
    #[must_use]
    pub fn background_alpha(&self) -> f32 {
        self.style.background_alpha
    }

    /// Toggles legend visibility.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.invalidate_cached_hits();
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
        self.invalidate_cached_hits();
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
        self.invalidate_cached_hits();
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
        self.interactive
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        self.invalidate_cached_hits();
        let Some(plan) = self.compute_layout(ctx, Some(window)) else {
            return;
        };
        let palette = ctx.palette();
        let font_size = self.style.font_size;
        let text_color = self
            .style
            .text_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.text);
        let muted_color = self
            .style
            .muted_text_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.muted_text);
        let bg_color = if let Some(explicit) = self.style.background_color {
            Some(ctx.resolve_color(explicit))
        } else if self.style.background_alpha > 0.0 {
            Some(Hsla {
                a: self.style.background_alpha,
                ..palette.panel_background
            })
        } else {
            self.style.border_color.map(|_| Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.0,
                a: 0.0,
            })
        };
        let border_color = self.style.border_color.map(|c| ctx.resolve_color(c));
        let corner = Corners::all(px(self.style.corner_radius));
        let mut next_hits: Vec<(SeriesId, bool, Bounds<Pixels>)> = Vec::new();

        for row in plan.rows {
            if let Some(bg) = bg_color {
                let mut quad = fill(row.bounds, bg).corner_radii(corner);
                if let Some(border) = border_color {
                    quad = quad.border_color(border).border_widths(Edges::all(px(1.0)));
                }
                window.paint_quad(quad);
            }
            let text_y = f32::from(row.bounds.origin.y) as f64 + ROW_PAD_Y;
            let row_h = f32::from(row.bounds.size.height) as f64;
            window.with_content_mask(Some(ContentMask { bounds: row.bounds }), |window| {
                for item in row.items {
                    let dim_factor = if item.dimmed { DIM_ALPHA_FACTOR } else { 1.0 };
                    if let Some((series_id, toggle_bounds)) = item.toggle_hit {
                        if let Some(clipped) = clip_bounds_to_row(toggle_bounds, row.bounds) {
                            next_hits.push((series_id, false, clipped));
                        }
                        let glyph = if item.dimmed { "○" } else { "●" };
                        let mut glyph_color = item.swatch.unwrap_or(text_color);
                        glyph_color.a *= if item.dimmed {
                            REMOVE_DIM_ALPHA_FACTOR
                        } else {
                            1.0
                        };
                        let shaped = ctx.shape_text(
                            window,
                            glyph,
                            font_size,
                            glyph_color,
                            FontWeight::NORMAL,
                        );
                        let gx = f32::from(toggle_bounds.origin.x) as f64
                            + (f32::from(toggle_bounds.size.width) as f64
                                - f32::from(shaped.width) as f64)
                                * 0.5;
                        let gy =
                            f32::from(toggle_bounds.origin.y) as f64 + (row_h - plan.line_h) * 0.5;
                        let _ = shaped.paint(
                            point(px(gx as f32), px(gy as f32)),
                            px(plan.line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    if let Some(swatch_color) = item.swatch {
                        let mut color = swatch_color;
                        color.a *= dim_factor;
                        let swatch_y = text_y + (plan.line_h - SWATCH_SIZE) * 0.5;
                        let swatch_bounds = Bounds::new(
                            point(px(item.swatch_x as f32), px(swatch_y as f32)),
                            size(px(SWATCH_SIZE as f32), px(SWATCH_SIZE as f32)),
                        );
                        window.paint_quad(
                            fill(swatch_bounds, color).corner_radii(Corners::all(px(1.5))),
                        );
                    }
                    if let Some(shaped) = item.label {
                        let _ = shaped.paint(
                            point(px(item.label_x as f32), px(text_y as f32)),
                            px(plan.line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    if let Some(shaped) = item.value {
                        let _ = shaped.paint(
                            point(px(item.value_x as f32), px(text_y as f32)),
                            px(plan.line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                    if let Some((series_id, remove_bounds)) = item.remove_hit {
                        if let Some(clipped) = clip_bounds_to_row(remove_bounds, row.bounds) {
                            next_hits.push((series_id, true, clipped));
                        }
                        let mut color = muted_color;
                        if item.dimmed {
                            color.a *= REMOVE_DIM_ALPHA_FACTOR;
                        }
                        let shaped =
                            ctx.shape_text(window, "×", font_size, color, FontWeight::MEDIUM);
                        let rx = f32::from(remove_bounds.origin.x) as f64
                            + (f32::from(remove_bounds.size.width) as f64
                                - f32::from(shaped.width) as f64)
                                * 0.5;
                        let ry =
                            f32::from(remove_bounds.origin.y) as f64 + (row_h - plan.line_h) * 0.5;
                        let _ = shaped.paint(
                            point(px(rx as f32), px(ry as f32)),
                            px(plan.line_h as f32),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            });
        }

        if self.interactive {
            let key = self.cache_key(ctx);
            let mut cache = self.cached_hits.borrow_mut();
            cache.key = Some(key);
            cache.rects = next_hits;
        }
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        if !self.visible || !self.interactive || pass != PrimitiveHitPass::Plot {
            return None;
        }
        let pt = (f32::from(point.x) as f64, f32::from(point.y) as f64);
        if !bounds_contains(ctx.plot_bounds(), pt) {
            return None;
        }
        if !ctx.pane_series().any(|s| s.id.is_some()) {
            return None;
        }

        let key = self.cache_key(ctx);
        let cached_match: Option<Option<(SeriesId, bool)>> = {
            let cache = self.cached_hits.borrow();
            if cache.key == Some(key) {
                Some(
                    cache
                        .rects
                        .iter()
                        .find(|(_, _, bounds)| bounds_contains(*bounds, pt))
                        .map(|&(series_id, is_remove, _)| (series_id, is_remove)),
                )
            } else {
                None
            }
        };
        if let Some(hit) = cached_match {
            return hit.map(|(series_id, is_remove)| {
                let prefix = if is_remove {
                    LEGEND_REMOVE_PREFIX
                } else {
                    LEGEND_TOGGLE_PREFIX
                };
                PrimitiveHit::new(
                    Cow::Owned(format!("{prefix}{}", series_id.get())),
                    Some(CursorStyle::PointingHand),
                )
            });
        }

        // Fallback for headless hit-testing before the first paint pass.
        let plan = self.compute_layout(ctx, None)?;
        for row in plan.rows {
            if !bounds_contains(row.bounds, pt) {
                continue;
            }
            for item in row.items {
                if let Some((series_id, bounds)) = item.toggle_hit
                    && bounds_contains(bounds, pt)
                {
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{LEGEND_TOGGLE_PREFIX}{}", series_id.get())),
                        Some(CursorStyle::PointingHand),
                    ));
                }
                if let Some((series_id, bounds)) = item.remove_hit
                    && bounds_contains(bounds, pt)
                {
                    return Some(PrimitiveHit::new(
                        Cow::Owned(format!("{LEGEND_REMOVE_PREFIX}{}", series_id.get())),
                        Some(CursorStyle::PointingHand),
                    ));
                }
            }
        }
        None
    }
}

impl LegendPrimitive {
    /// Computes legend row and interactive button geometry. Uses real shaped
    /// font metrics when `window` is `Some` (during `paint_plot`), or a
    /// slightly conservative deterministic estimate when `window` is `None`
    /// (headless `hit_test` fallback before the first paint).
    fn compute_layout(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        mut window: Option<&mut Window>,
    ) -> Option<LegendLayoutPlan> {
        if !self.visible {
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

        let pad_x = f64::from(self.style.padding_x);
        let pad_y = f64::from(self.style.padding_y);
        let max_row_w = (plot_w - pad_x * 2.0).max(1.0);
        let max_content_w = (max_row_w - ROW_PAD_X * 2.0).max(1.0);
        let model = ctx.model();
        let palette = ctx.palette();
        let text_color = self
            .style
            .text_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(palette.text);
        let muted_color = self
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

        if let Some(title) = self.title.as_deref() {
            primary_items.push(build_item_spec(
                ctx,
                window.as_deref_mut(),
                None,
                false,
                None,
                Some((title, text_color, FontWeight::BOLD)),
                None,
                self.style.font_size,
                0.0,
                0.0,
            ));
        }

        if ctx.pane().is_some_and(PaneId::is_main)
            && ctx.is_main_series_visible()
            && self.show_primary
            && let Some(idx) = active_index
        {
            has_primary_values = self.collect_primary_items(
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

        if self.show_series {
            self.collect_series_items(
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

        let line_h = f64::from(self.style.font_size) * 1.25;
        let row_h = line_h + ROW_PAD_Y * 2.0;

        let separate_groups = !primary_items.is_empty()
            && !series_items.is_empty()
            && (has_primary_values || self.layout == LegendLayout::Stacked);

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
                self.layout == LegendLayout::Stacked,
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
                self.layout == LegendLayout::Stacked,
            );
            packed_groups.push((combined, rows));
        }

        let total_rows: usize = packed_groups.iter().map(|(_, r)| r.len()).sum();
        if total_rows == 0 {
            return None;
        }
        let total_h = total_rows as f64 * row_h + total_rows.saturating_sub(1) as f64 * ROW_GAP;
        let align_right = matches!(
            self.style.anchor,
            LegendAnchor::TopRight | LegendAnchor::BottomRight
        );
        let align_bottom = matches!(
            self.style.anchor,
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
                    let toggle_hit = if self.interactive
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
                    let remove_hit = if self.interactive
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
    fn collect_primary_items(
        &self,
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
                    self.style.font_size,
                    0.0,
                    0.0,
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
                    out.push(build_item_spec(
                        ctx,
                        window.as_deref_mut(),
                        None,
                        false,
                        None,
                        None,
                        Some((&chg_text, chg_color, FontWeight::MEDIUM)),
                        self.style.font_size,
                        0.0,
                        0.0,
                    ));
                }
            }
            if self.show_volume {
                let vol_text = ValueFormat::volume().format_value(bar.volume, 1.0);
                out.push(build_item_spec(
                    ctx,
                    window.as_deref_mut(),
                    None,
                    false,
                    None,
                    Some(("V", muted, FontWeight::NORMAL)),
                    Some((&vol_text, color, FontWeight::MEDIUM)),
                    self.style.font_size,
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
            self.style.font_size,
            0.0,
            0.0,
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
            out.push(build_item_spec(
                ctx,
                window.as_deref_mut(),
                None,
                false,
                None,
                None,
                Some((&chg_text, chg_color, FontWeight::MEDIUM)),
                self.style.font_size,
                0.0,
                0.0,
            ));
        }

        if self.show_volume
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
                self.style.font_size,
                0.0,
                0.0,
            ));
        }
        true
    }

    fn collect_series_items(
        &self,
        ctx: &PrimitivePaintContext<'_>,
        mut window: Option<&mut Window>,
        active_index: Option<usize>,
        muted: Hsla,
        fallback_text: Hsla,
        out: &mut Vec<LegendItemSpec>,
    ) {
        let model = ctx.model();
        let btn_w = (f64::from(self.style.font_size) * 1.35).max(15.0);
        for series in ctx.pane_series() {
            let is_hidden_in_legend = series.id.is_some_and(|id| self.hidden_series.contains(&id));
            let dimmed = !series.visible || is_hidden_in_legend;
            if dimmed && !self.interactive {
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
            let (toggle_w, remove_w) = if self.interactive && series.id.is_some() {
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
                self.style.font_size,
                toggle_w,
                remove_w,
            ));
        }
    }
}

type PackedLegendGroup = (Vec<LegendItemSpec>, Vec<(Range<usize>, f64)>);

struct LegendLayoutPlan {
    line_h: f64,
    rows: Vec<LegendRowPlan>,
}

struct LegendRowPlan {
    bounds: Bounds<Pixels>,
    items: Vec<LegendItemPlan>,
}

struct LegendItemPlan {
    dimmed: bool,
    swatch: Option<Hsla>,
    swatch_x: f64,
    label: Option<ShapedLine>,
    label_x: f64,
    value: Option<ShapedLine>,
    value_x: f64,
    toggle_hit: Option<(SeriesId, Bounds<Pixels>)>,
    remove_hit: Option<(SeriesId, Bounds<Pixels>)>,
}

struct LegendItemSpec {
    series_id: Option<SeriesId>,
    dimmed: bool,
    swatch: Option<Hsla>,
    label: Option<ShapedLine>,
    value: Option<ShapedLine>,
    has_label: bool,
    has_value: bool,
    toggle_w: f64,
    remove_w: f64,
    label_w: f64,
    value_w: f64,
    total_w: f64,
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

    #[gpui_kit::test]
    fn cache_key_hashes_tabular_nums(cx: &mut gpui_kit::TestAppContext) {
        use std::cell::RefCell;
        use std::rc::Rc;

        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, Window, px, size};
        use gpui_klinechart::core::Bar;
        use gpui_klinechart::{ChartStyle, KLineChart, Primitive, PrimitivePaintContext};

        struct Probe {
            legend: LegendPrimitive,
            keys: Rc<RefCell<Vec<CachedHitKey>>>,
        }

        impl Primitive for Probe {
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut gpui_kit::App,
            ) {
                self.keys.borrow_mut().push(self.legend.cache_key(ctx));
            }
        }

        struct Host {
            chart: gpui_kit::Entity<KLineChart>,
        }

        impl gpui_kit::Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                use gpui_kit::{ParentElement as _, Styled as _, div};
                div().size_full().child(self.chart.clone())
            }
        }

        let bars: Vec<Bar> = (0..10)
            .map(|i| {
                Bar::new(
                    1_700_000_000_000 + i * 60_000,
                    100.0,
                    102.0,
                    99.0,
                    101.0,
                    10.0,
                )
                .unwrap()
            })
            .collect();
        let keys = Rc::new(RefCell::new(Vec::new()));
        let probe = Probe {
            legend: LegendPrimitive::new(),
            keys: keys.clone(),
        };
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                c.try_add_primitive(Box::new(probe), cx).unwrap();
                let mut style = ChartStyle::dark();
                style.tabular_nums = true;
                c.try_set_style(style, cx).unwrap();
            });
            chart
        });
        let w_chart = chart.clone();
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                chart: w_chart,
            })
            .into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                let mut style = ChartStyle::dark();
                style.tabular_nums = false;
                c.try_set_style(style, cx).unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();
        let captured = keys.borrow();
        assert!(captured.len() >= 2, "expected at least two paint frames");
        assert_ne!(
            captured[0],
            *captured.last().unwrap(),
            "toggling tabular_nums must change LegendPrimitive::cache_key"
        );
    }

    #[gpui_kit::test]
    fn hollow_candlestick_displays_ohlc_and_sets_ohlc_cache_key(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, IntoElement, Render, Styled as _, canvas};
        use gpui_klinechart::core::{Bar, ChartModel};
        use gpui_klinechart::{
            ChartFrame, ChartStyle, MainSeriesStyle, PaneAxis, PaneId, Primitive,
            PrimitivePaintContext, PrimitiveScope, paint_chart_frame,
        };
        use std::cell::RefCell;
        use std::rc::Rc;

        struct Probe {
            inner: LegendPrimitive,
            ohlc_key: Rc<RefCell<Option<bool>>>,
            labels: Rc<RefCell<Vec<String>>>,
        }
        impl Primitive for Probe {
            fn scope(&self) -> PrimitiveScope {
                self.inner.scope()
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                window: &mut Window,
                _cx: &mut App,
            ) {
                let key = self.inner.cache_key(ctx);
                *self.ohlc_key.borrow_mut() = Some(key.ohlc_primary);
                let mut items = Vec::new();
                let muted = ctx.palette().muted_text;
                let text = ctx.palette().text;
                let up = ctx.palette().up_candle;
                let down = ctx.palette().down_candle;
                self.inner.collect_primary_items(
                    ctx,
                    Some(window),
                    0,
                    muted,
                    text,
                    up,
                    down,
                    &mut items,
                );
                *self.labels.borrow_mut() = items
                    .into_iter()
                    .filter_map(|item| item.label.map(|s| s.text.to_string()))
                    .collect();
            }
        }

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_replace_all(&[Bar::new(1_000, 100.0, 110.0, 95.0, 105.0, 500.0).unwrap()])
            .unwrap();
        let ohlc_key = Rc::new(RefCell::new(None));
        let labels = Rc::new(RefCell::new(Vec::new()));
        let probe = Rc::new(Probe {
            inner: LegendPrimitive::new(),
            ohlc_key: ohlc_key.clone(),
            labels: labels.clone(),
        });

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
                        let scale = gpui_klinechart::core::ValueScale::new(
                            gpui_klinechart::core::ValueScaleMode::Linear,
                            90.0,
                            120.0,
                        )
                        .unwrap();
                        let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                        let style = ChartStyle::dark();
                        let scope = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frame =
                            gpui_klinechart::PrimitiveFrame::new(&scope, probe.as_ref());
                        let frame = ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                            .with_main_series_style(MainSeriesStyle::HollowCandlestick)
                            .with_primitives(std::slice::from_ref(&prim_frame));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full()
            }
        }

        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
                model,
                probe,
            })
            .into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();

        assert_eq!(*ohlc_key.borrow(), Some(true));
        let got = labels.borrow().clone();
        assert!(
            ["O", "H", "L", "C"]
                .iter()
                .all(|lbl| got.iter().any(|g| g == lbl)),
            "expected O/H/L/C labels for HollowCandlestick, got {got:?}"
        );
    }
}
