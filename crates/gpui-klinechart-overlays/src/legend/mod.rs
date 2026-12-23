//! Corner legend overlay primitive (`LegendPrimitive`) showing live or
//! crosshair-tracked OHLCV values and mounted series readouts per pane.

mod layout;
mod paint;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use gpui_kit::{App, CursorStyle, Pixels, Point, Window};
use gpui_klinechart::{
    Color, PaneId, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope, SeriesId,
};

use crate::error::{OverlayError, validate_pane, validate_positive, validate_range};
use crate::stroke::bounds_contains;

use layout::{CachedLayoutKey, CachedLegendLayout, collect_hit_rects, normalize_label};
use paint::paint_legend_plan;

const MAX_LEGEND_FONT_SIZE: f32 = 64.0;
const DEFAULT_OUTER_PAD_X: f32 = 8.0;
const DEFAULT_OUTER_PAD_Y: f32 = 6.0;
const DEFAULT_CORNER_RADIUS: f32 = 3.0;
const DEFAULT_FONT_SIZE: f32 = 11.5;
const DEFAULT_BACKGROUND_ALPHA: f32 = 0.72;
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

/// Pane-scoped `AboveSeries` legend primitive displaying OHLCV/scalar values
/// (on [`PaneId::Main`]) and mounted series readouts for the hovered crosshair
/// bar (falling back to the latest bar).
#[derive(Debug, Clone)]
pub struct LegendPrimitive {
    pub(super) pane: PaneId,
    pub(super) title: Option<String>,
    pub(super) show_primary: bool,
    pub(super) show_change: bool,
    pub(super) show_volume: bool,
    pub(super) show_series: bool,
    pub(super) show_color_swatch: bool,
    pub(super) layout: LegendLayout,
    pub(super) style: LegendStyle,
    pub(super) interactive: bool,
    pub(super) visible: bool,
    pub(super) series_labels: HashMap<SeriesId, String>,
    pub(super) hidden_series: HashSet<SeriesId>,
    config_revision: u64,
    cached_layout: RefCell<CachedLegendLayout>,
    #[cfg(test)]
    layout_compute_count: std::cell::Cell<usize>,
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
            config_revision: 0,
            cached_layout: RefCell::new(CachedLegendLayout::default()),
            #[cfg(test)]
            layout_compute_count: std::cell::Cell::new(0),
        }
    }

    fn invalidate_cache(&mut self) {
        self.config_revision = self.config_revision.wrapping_add(1);
        self.cached_layout.borrow_mut().clear();
    }

    fn cache_key(&self, ctx: &PrimitivePaintContext<'_>) -> CachedLayoutKey {
        layout::build_cache_key(self, ctx, self.config_revision)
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
        self.invalidate_cache();
    }

    /// Returns the configured header title, if any.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Enables or disables primary OHLC/scalar readouts on [`PaneId::Main`].
    pub fn set_show_primary(&mut self, show: bool) {
        self.show_primary = show;
        self.invalidate_cache();
    }

    /// Returns whether primary OHLC/scalar readouts are enabled.
    #[must_use]
    pub fn shows_primary(&self) -> bool {
        self.show_primary
    }

    /// Enables or disables bar-over-bar change/percentage display.
    pub fn set_show_change(&mut self, show: bool) {
        self.show_change = show;
        self.invalidate_cache();
    }

    /// Returns whether change/percentage display is enabled.
    #[must_use]
    pub fn shows_change(&self) -> bool {
        self.show_change
    }

    /// Enables or disables volume readout inside the primary bar legend.
    pub fn set_show_volume(&mut self, show: bool) {
        self.show_volume = show;
        self.invalidate_cache();
    }

    /// Returns whether volume readout is enabled.
    #[must_use]
    pub fn shows_volume(&self) -> bool {
        self.show_volume
    }

    /// Enables or disables mounted series readouts on this pane.
    pub fn set_show_series(&mut self, show: bool) {
        self.show_series = show;
        self.invalidate_cache();
    }

    /// Returns whether mounted series readouts are enabled.
    #[must_use]
    pub fn shows_series(&self) -> bool {
        self.show_series
    }

    /// Enables or disables colored square swatches next to series labels.
    pub fn set_show_color_swatch(&mut self, show: bool) {
        self.show_color_swatch = show;
        self.invalidate_cache();
    }

    /// Returns whether colored swatches are shown next to series labels.
    #[must_use]
    pub fn shows_color_swatch(&self) -> bool {
        self.show_color_swatch
    }

    /// Sets the series row layout ([`LegendLayout::Inline`] or [`LegendLayout::Stacked`]).
    pub fn set_layout(&mut self, layout: LegendLayout) {
        self.layout = layout;
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        self.invalidate_cache();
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
        if !self.visible {
            return;
        }
        let key = self.cache_key(ctx);
        let cache_hit = {
            let cache = self.cached_layout.borrow();
            cache.key == Some(key) && cache.has_shaped
        };
        if !cache_hit {
            #[cfg(test)]
            self.layout_compute_count
                .set(self.layout_compute_count.get() + 1);
            let plan = layout::compute_layout(self, ctx, Some(window));
            let hit_rects = if self.interactive {
                plan.as_ref().map(collect_hit_rects).unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut cache = self.cached_layout.borrow_mut();
            cache.key = Some(key);
            cache.has_shaped = true;
            cache.plan = plan;
            cache.hit_rects = hit_rects;
        }

        let cache = self.cached_layout.borrow();
        let Some(ref plan) = cache.plan else {
            return;
        };
        paint_legend_plan(self, plan, ctx, window, cx);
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
        let cache_hit = {
            let cache = self.cached_layout.borrow();
            cache.key == Some(key)
        };
        if !cache_hit {
            #[cfg(test)]
            self.layout_compute_count
                .set(self.layout_compute_count.get() + 1);
            let plan = layout::compute_layout(self, ctx, None);
            let hit_rects = plan.as_ref().map(collect_hit_rects).unwrap_or_default();
            let mut cache = self.cached_layout.borrow_mut();
            cache.key = Some(key);
            cache.has_shaped = false;
            cache.plan = None;
            cache.hit_rects = hit_rects;
        }

        let cache = self.cached_layout.borrow();
        let hit = cache
            .hit_rects
            .iter()
            .find(|(_, _, bounds)| bounds_contains(*bounds, pt))
            .map(|&(series_id, is_remove, _)| (series_id, is_remove));
        hit.map(|(series_id, is_remove)| {
            let prefix = if is_remove {
                LEGEND_REMOVE_PREFIX
            } else {
                LEGEND_TOGGLE_PREFIX
            };
            PrimitiveHit::new(
                Cow::Owned(format!("{prefix}{}", series_id.get())),
                Some(CursorStyle::PointingHand),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{px, size};
    use layout::{format_change_strings, pack_rows};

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
        use std::rc::Rc;

        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, Window};
        use gpui_klinechart::core::Bar;
        use gpui_klinechart::{ChartStyle, KLineChart, Primitive, PrimitivePaintContext};

        struct Probe {
            legend: LegendPrimitive,
            keys: Rc<RefCell<Vec<CachedLayoutKey>>>,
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
                layout::collect_primary_items(
                    &self.inner,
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

    #[gpui_kit::test]
    fn vertical_mouse_move_within_same_bar_reuses_cached_layout(cx: &mut gpui_kit::TestAppContext) {
        use std::rc::Rc;

        use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
        use gpui_kit::{AppContext as _, Window, point};
        use gpui_klinechart::KLineChart;
        use gpui_klinechart::core::Bar;

        struct SharedLegend(Rc<RefCell<LegendPrimitive>>);
        impl Primitive for SharedLegend {
            fn scope(&self) -> PrimitiveScope {
                self.0.borrow().scope()
            }
            fn layer(&self) -> PrimitiveLayer {
                self.0.borrow().layer()
            }
            fn is_hit_testable(&self) -> bool {
                self.0.borrow().is_hit_testable()
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                window: &mut Window,
                cx: &mut App,
            ) {
                self.0.borrow().paint_plot(ctx, window, cx);
            }
            fn hit_test(
                &self,
                pt: Point<Pixels>,
                pass: PrimitiveHitPass,
                ctx: &PrimitivePaintContext<'_>,
            ) -> Option<PrimitiveHit> {
                self.0.borrow().hit_test(pt, pass, ctx)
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
                use gpui_kit::test::TestSupportExt as _;
                use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
                div()
                    .id("legend-cache-host")
                    .test_support()
                    .size_full()
                    .child(self.chart.clone())
            }
        }

        let bars: Vec<Bar> = (0..30)
            .map(|i| {
                Bar::new(
                    1_700_000_000_000 + i * 60_000,
                    100.0 + i as f64,
                    105.0 + i as f64,
                    98.0 + i as f64,
                    102.0 + i as f64,
                    50.0,
                )
                .unwrap()
            })
            .collect();
        let mut legend = LegendPrimitive::new();
        legend.set_interactive(true);
        let legend = Rc::new(RefCell::new(legend));
        let wrapped = SharedLegend(Rc::clone(&legend));
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                c.try_add_primitive(Box::new(wrapped), cx).unwrap();
            });
            chart
        });
        let w_chart = chart.clone();
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(800.0), px(400.0)), move |_, _| Host {
                chart: w_chart,
            })
            .into();

        // Initial paint computes layout once.
        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        assert_eq!(legend.borrow().layout_compute_count.get(), 1);

        // Move mouse onto bar at x=300, y=120 -> may compute once for new crosshair bar.
        win.update(cx, |_, window, cx| {
            window.pointer_move(point(px(300.0), px(120.0)), None, cx);
            window.render_frame(cx);
        })
        .unwrap();
        let count_at_bar = legend.borrow().layout_compute_count.get();
        assert!(count_at_bar >= 1);

        // Vertical mouse moves within the exact same x (same crosshair bar) must
        // reuse the cached layout & hit rects without recomputing!
        win.update(cx, |_, window, cx| {
            window.pointer_move(point(px(300.0), px(200.0)), None, cx);
            window.render_frame(cx);
            window.pointer_move(point(px(300.0), px(260.0)), None, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(
            legend.borrow().layout_compute_count.get(),
            count_at_bar,
            "vertical mouse moves on the same bar must reuse cached legend layout"
        );
    }

    #[gpui_kit::test]
    fn value_format_changes_invalidate_legend_layout_cache(cx: &mut gpui_kit::TestAppContext) {
        use std::rc::Rc;

        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, Window};
        use gpui_klinechart::core::{Bar, ValueSeries};
        use gpui_klinechart::{ChartStyle, KLineChart, ValueFormat, ValueScaleId};

        struct SharedLegend(Rc<RefCell<LegendPrimitive>>);
        impl Primitive for SharedLegend {
            fn scope(&self) -> PrimitiveScope {
                self.0.borrow().scope()
            }
            fn layer(&self) -> PrimitiveLayer {
                self.0.borrow().layer()
            }
            fn is_hit_testable(&self) -> bool {
                self.0.borrow().is_hit_testable()
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                window: &mut Window,
                cx: &mut App,
            ) {
                self.0.borrow().paint_plot(ctx, window, cx);
            }
            fn hit_test(
                &self,
                pt: Point<Pixels>,
                pass: PrimitiveHitPass,
                ctx: &PrimitivePaintContext<'_>,
            ) -> Option<PrimitiveHit> {
                self.0.borrow().hit_test(pt, pass, ctx)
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
                let ts = 1_700_000_000_000 + i * 60_000;
                Bar::new(ts, 100.1234, 102.5, 99.25, 101.5678, 50.0).unwrap()
            })
            .collect();
        let mut series = ValueSeries::new();
        let points: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
        series.try_replace_all(&points).unwrap();

        let mut legend = LegendPrimitive::new();
        legend.set_interactive(true);
        let legend = Rc::new(RefCell::new(legend));
        let wrapped = SharedLegend(Rc::clone(&legend));
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                let sid = c
                    .try_add_series(
                        series,
                        PaneId::Main,
                        gpui_klinechart::SeriesStyle::Line(gpui_klinechart::LineStyle::default()),
                        cx,
                    )
                    .unwrap();
                legend
                    .borrow_mut()
                    .set_series_label(sid, Some("Close".to_owned()));
                c.try_add_primitive(Box::new(wrapped), cx).unwrap();
            });
            chart
        });
        let w_chart = chart.clone();
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(800.0), px(400.0)), move |_, _| Host {
                chart: w_chart,
            })
            .into();

        // Snapshot formatted value + remove-button hit rect helper.
        let snapshot = |legend: &LegendPrimitive| {
            let cache = legend.cached_layout.borrow();
            let texts: Vec<String> = cache
                .plan
                .as_ref()
                .map(|p| {
                    p.rows
                        .iter()
                        .flat_map(|r| r.items.iter())
                        .filter_map(|it| it.value.as_ref().map(|v| v.text.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let remove_rect = cache
                .hit_rects
                .iter()
                .find(|(_, is_remove, _)| *is_remove)
                .map(|(_, _, b)| *b);
            (texts, remove_rect)
        };

        win.update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap();
        let c0 = legend.borrow().layout_compute_count.get();
        let (texts0, hit0) = snapshot(&legend.borrow());
        assert!(c0 >= 1);
        assert!(hit0.is_some());

        // 1. Changing pane ValueFormat invalidates cache, updates formatted text, and shifts hit rect.
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                c.try_set_pane_value_format(&PaneId::Main, Some(ValueFormat::price(4, 0.0001)), cx)
                    .unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();
        let c1 = legend.borrow().layout_compute_count.get();
        let (texts1, hit1) = snapshot(&legend.borrow());
        assert!(c1 > c0, "pane ValueFormat change must invalidate cache");
        assert!(
            texts1.iter().any(|t| t == "101.5678"),
            "expected 4-decimal close text, got {texts1:?}"
        );
        assert_ne!(texts1, texts0);
        assert_ne!(
            hit1, hit0,
            "wider formatted text must shift remove hit rect"
        );

        // 2. Changing style.value_min_move invalidates cache.
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                c.try_set_pane_value_format(&PaneId::Main, None, cx)
                    .unwrap();
                let mut style = ChartStyle::dark();
                style.value_min_move = 0.001;
                c.try_set_style(style, cx).unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();
        let c2 = legend.borrow().layout_compute_count.get();
        assert!(c2 > c1, "style.value_min_move change must invalidate cache");

        // 3. Changing vertical zoom (value range -> value_step) invalidates cache.
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                c.try_set_pane_scale_range_for(
                    &PaneId::Main,
                    &ValueScaleId::Right,
                    60.0,
                    260.0,
                    cx,
                )
                .unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();
        let c3 = legend.borrow().layout_compute_count.get();
        assert!(
            c3 > c2,
            "vertical zoom (value_step change) must invalidate cache"
        );
    }
}
