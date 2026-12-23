//! Internal chart runtime: data, homogeneous panes, mounted series, overlays,
//! styles, and interaction math used by [`crate::KLineChart`].

pub(crate) mod axis_tags;
pub(crate) mod crosshair;
pub(crate) mod overlay;
pub(crate) mod pane_layout;
pub(crate) mod pane_policy;
pub(crate) mod series;
mod viewport;

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use gpui_kit::{Bounds, CursorStyle, Pixels, Point};
use gpui_klinechart_core::{
    Bar, ChartModel, ChartModelError, LastUpdate, ValueConstraint, ValueScaleMode,
};

use self::axis_tags::ValueAxisTagScratch;
use self::crosshair::{CrosshairCacheKey, ResolvedCrosshair};
use self::overlay::PrimitiveEntry;
use self::series::ExternalSeriesEntry;
use crate::callbacks::CachedViewTimestamps;
use crate::error::ChartError;
use crate::interaction::PointerState;
use crate::layout::{
    DEFAULT_VALUE_AXIS_WIDTH, PaneRect, plot_area_for_dual_layout, time_axis_height,
};
use crate::options::{ChartOptions, PinnedCrosshair};
use crate::pane::{PaneAxis, PaneId, ValueScaleId, main_pane_is_non_negative};
use crate::primitive::RenderPalette;
use crate::style::{
    BarColorOverride, ChartStyle, ChartStyleOverrides, MainSeriesAppearance, MainSeriesStyle,
    ValueFormat, hash_value_format,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ViewTimestampsCacheKey {
    store_id: u64,
    is_scalar_main: bool,
    generation: u64,
    view_revision: u64,
    view_len: usize,
    first_ts: Option<i64>,
    last_ts: Option<i64>,
}

pub(crate) struct ChartRuntime {
    pub(crate) model: ChartModel,
    pub(crate) options: ChartOptions,
    pub(crate) style: ChartStyle,
    /// Homogeneous list of all chart panes in visual top-to-bottom order.
    ///
    /// Invariant: always contains exactly one [`PaneId::Main`] entry whose
    /// index is cached in `main_pane_slot`.
    pub(crate) panes: Vec<PaneAxis>,
    pub(crate) main_pane_slot: usize,
    pub(crate) main_series_appearance: MainSeriesAppearance,
    pub(crate) main_series_style: MainSeriesStyle,
    pub(crate) main_series_visible: bool,
    pub(crate) bar_colors: Vec<Option<BarColorOverride>>,
    pub(crate) last_price_subtitle: Option<String>,
    pub(crate) external_series: Vec<ExternalSeriesEntry>,
    pub(crate) next_series_id: u64,
    pub(crate) primitives: Vec<PrimitiveEntry>,
    pub(crate) next_primitive_id: u64,
    pub(crate) style_revision: u64,
    pub(crate) cached_palette: RenderPalette,
    pub(crate) bounds: Option<Bounds<Pixels>>,
    pub(crate) scale_factor: f64,
    pub(crate) pointer: PointerState,
    pub(crate) cursor_override: Option<CursorStyle>,
    pub(crate) pinned_crosshair: Option<PinnedCrosshair>,
    pub(crate) external_crosshair_timestamp: Option<i64>,
    pub(crate) temporary_magnet_active: bool,
    pub(crate) crosshair_cache_rev: u64,
    pub(crate) crosshair_cache: RefCell<Option<(CrosshairCacheKey, Option<ResolvedCrosshair>)>>,
    pub(crate) view_timestamps_cache:
        RefCell<Option<(ViewTimestampsCacheKey, CachedViewTimestamps)>>,
    pub(crate) clock_origin: Instant,
    pub(crate) value_padding: f64,
    pub(crate) value_axis_width: f64,
    pub(crate) axis_width_sig: Option<u64>,
    pub(crate) left_value_axis_width: f64,
    pub(crate) left_axis_width_sig: Option<u64>,
    pub(crate) fit_bounds: Vec<(f64, f64)>,
    pub(crate) fit_margins: Vec<(f64, f64)>,
    pub(crate) fit_rects: Vec<PaneRect>,
    pub(crate) fit_content_pending: bool,
    pub(crate) hit_rects_scratch: RefCell<Vec<PaneRect>>,
    pub(crate) hit_pane_bounds_scratch: RefCell<Vec<Bounds<Pixels>>>,
    pub(crate) hit_axis_tags_scratch: RefCell<ValueAxisTagScratch>,
}

impl ChartRuntime {
    pub(crate) fn new() -> Self {
        Self::with_options(ChartOptions::default())
    }

    pub(crate) fn with_options(options: ChartOptions) -> Self {
        let default_value_padding = options.default_value_padding;
        let style = ChartStyle::dark();
        let cached_palette = RenderPalette::from_style(&style);
        let mut model = ChartModel::default();
        let ts = model.time_scale_mut();
        let _ = ts.try_set_bar_spacing(options.default_bar_spacing);
        let _ = ts.try_set_right_offset(options.default_right_offset);
        let _ = ts.try_set_spacing_bounds(options.min_bar_spacing, options.max_bar_spacing);
        ts.set_edge_locking(options.fix_left_edge, options.fix_right_edge);
        ts.set_conflation_enabled(options.enable_conflation);
        Self {
            model,
            options,
            style,
            panes: vec![PaneAxis::default_main()],
            main_pane_slot: 0,
            main_series_appearance: MainSeriesAppearance::Candlestick,
            main_series_style: MainSeriesStyle::Candlestick,
            main_series_visible: true,
            bar_colors: Vec::new(),
            last_price_subtitle: None,
            external_series: Vec::new(),
            next_series_id: 1,
            primitives: Vec::new(),
            next_primitive_id: 1,
            style_revision: 0,
            cached_palette,
            bounds: None,
            scale_factor: 1.0,
            pointer: PointerState::new(),
            cursor_override: None,
            pinned_crosshair: None,
            external_crosshair_timestamp: None,
            temporary_magnet_active: false,
            crosshair_cache_rev: 0,
            crosshair_cache: RefCell::new(None),
            view_timestamps_cache: RefCell::new(None),
            clock_origin: Instant::now(),
            value_padding: default_value_padding,
            value_axis_width: DEFAULT_VALUE_AXIS_WIDTH,
            axis_width_sig: None,
            left_value_axis_width: DEFAULT_VALUE_AXIS_WIDTH,
            left_axis_width_sig: None,
            fit_bounds: Vec::new(),
            fit_margins: Vec::new(),
            fit_rects: Vec::new(),
            fit_content_pending: false,
            hit_rects_scratch: RefCell::new(Vec::new()),
            hit_pane_bounds_scratch: RefCell::new(Vec::new()),
            hit_axis_tags_scratch: RefCell::new(ValueAxisTagScratch::default()),
        }
    }

    #[inline]
    pub(crate) fn pane_slot(&self, pane: &PaneId) -> Option<usize> {
        if pane.is_main() {
            Some(self.main_pane_slot)
        } else {
            self.panes.iter().position(|axis| axis.id == *pane)
        }
    }

    #[inline]
    pub(crate) fn pane_by_id(&self, pane: &PaneId) -> Option<&PaneAxis> {
        self.pane_slot(pane).and_then(|slot| self.panes.get(slot))
    }

    #[inline]
    pub(crate) fn pane_by_id_mut(&mut self, pane: &PaneId) -> Option<&mut PaneAxis> {
        let slot = self.pane_slot(pane)?;
        self.panes.get_mut(slot)
    }

    pub(crate) fn elapsed_ms(&self) -> f64 {
        self.clock_origin.elapsed().as_secs_f64() * 1000.0
    }

    pub(crate) fn local_from_window(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let bounds = self.bounds?;
        let x = (f32::from(position.x) - f32::from(bounds.origin.x)) as f64;
        let y = (f32::from(position.y) - f32::from(bounds.origin.y)) as f64;
        Some((x, y))
    }

    pub(crate) fn has_left_value_axis(&self) -> bool {
        self.style.show_value_axis && self.panes.iter().any(PaneAxis::has_left_scale)
    }

    pub(crate) fn effective_left_axis_width(&self) -> f64 {
        if self.has_left_value_axis() {
            self.left_value_axis_width
        } else {
            0.0
        }
    }

    pub(crate) fn effective_value_axis_width(&self) -> f64 {
        if self.style.show_value_axis {
            self.value_axis_width
        } else {
            0.0
        }
    }

    pub(crate) fn effective_time_axis_height(&self) -> f64 {
        if self.style.show_time_axis {
            time_axis_height(self.style.small_font_size)
        } else {
            0.0
        }
    }

    pub(crate) fn plot_area(&self) -> Option<(f64, f64, f64, f64)> {
        let bounds = self.bounds?;
        let width = f32::from(bounds.size.width) as f64;
        let height = f32::from(bounds.size.height) as f64;
        plot_area_for_dual_layout(
            width,
            height,
            self.effective_left_axis_width(),
            self.effective_value_axis_width(),
            self.effective_time_axis_height(),
        )
    }

    pub(crate) fn point_in_bounds(&self, (x, y): (f64, f64)) -> bool {
        let Some(bounds) = self.bounds else {
            return false;
        };
        let width = f32::from(bounds.size.width) as f64;
        let height = f32::from(bounds.size.height) as f64;
        x >= 0.0 && x <= width && y >= 0.0 && y <= height
    }

    /// Computes a lightweight hash over every input that can change the
    /// quantized value-axis width so `prepaint` skips re-measurement on pure
    /// pointer moves and same-magnitude live ticks.
    pub(crate) fn axis_width_signature(&self) -> Option<u64> {
        let (_, _, _, stack_height) = self.plot_area()?;
        if self.panes.is_empty() {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        stack_height.to_bits().hash(&mut hasher);
        self.scale_factor.to_bits().hash(&mut hasher);
        self.style_revision.hash(&mut hasher);
        self.style.show_last_price_label.hash(&mut hasher);
        self.main_series_visible.hash(&mut hasher);
        if self.main_series_visible && self.style.show_last_price_label {
            match &self.last_price_subtitle {
                None => 0u8.hash(&mut hasher),
                Some(sub) => {
                    1u8.hash(&mut hasher);
                    for ch in sub.chars() {
                        (if ch.is_ascii_digit() { '8' } else { ch }).hash(&mut hasher);
                    }
                }
            }
        }
        (self.main_series_visible
            && main_pane_is_non_negative(&self.model, self.main_series_style))
        .hash(&mut hasher);
        self.panes.len().hash(&mut hasher);
        for axis in &self.panes {
            axis.id.is_main().hash(&mut hasher);
            axis.weight.to_bits().hash(&mut hasher);
            axis.all_non_negative.hash(&mut hasher);
            axis.has_histogram.hash(&mut hasher);
            axis.scale.is_inverted().hash(&mut hasher);
            std::mem::discriminant(&axis.scale.mode()).hash(&mut hasher);
            axis.scale.min().to_bits().hash(&mut hasher);
            axis.scale.max().to_bits().hash(&mut hasher);
            axis.scale.base().to_bits().hash(&mut hasher);
            hash_value_format(axis.value_format.as_ref(), &mut hasher);
        }
        let last_val = match self.main_series_style {
            MainSeriesStyle::Candlestick
            | MainSeriesStyle::HollowCandlestick
            | MainSeriesStyle::OhlcBar => self.model.view_last_bar().map(|bar| bar.close),
            MainSeriesStyle::Scalar(_) => self.model.view_last_scalar(),
        };
        let main_axis = &self.panes[self.main_pane_slot];
        match last_val {
            None => 0u8.hash(&mut hasher),
            Some(v) => {
                if self.style.value_formatter.is_some()
                    || matches!(
                        main_axis.value_format,
                        Some(ValueFormat::Compact { .. } | ValueFormat::Custom { .. })
                    )
                {
                    (1u8, v.to_bits()).hash(&mut hasher);
                } else {
                    let base = main_axis.scale.base();
                    let safe_base = if base.is_finite() && base > 0.0 {
                        base
                    } else {
                        1.0
                    };
                    let display_v = match main_axis.scale.mode() {
                        ValueScaleMode::Percentage => (v / safe_base - 1.0) * 100.0,
                        ValueScaleMode::IndexedTo100 => v / safe_base * 100.0,
                        ValueScaleMode::Linear | ValueScaleMode::Logarithmic | _ => v,
                    };
                    (
                        2u8,
                        display_v != 0.0 && display_v.is_sign_negative(),
                        magnitude_bucket(display_v),
                    )
                        .hash(&mut hasher);
                }
            }
        }
        Some(hasher.finish())
    }

    pub(crate) fn left_axis_width_signature(&self) -> Option<u64> {
        if !self.has_left_value_axis() {
            return None;
        }
        let (_, _, _, stack_height) = self.plot_area()?;
        let mut hasher = DefaultHasher::new();
        stack_height.to_bits().hash(&mut hasher);
        self.scale_factor.to_bits().hash(&mut hasher);
        self.style_revision.hash(&mut hasher);
        self.panes.len().hash(&mut hasher);
        for axis in &self.panes {
            axis.weight.to_bits().hash(&mut hasher);
            let Some(sec) = axis.secondary_scale(&ValueScaleId::Left) else {
                0u8.hash(&mut hasher);
                continue;
            };
            1u8.hash(&mut hasher);
            sec.all_non_negative.hash(&mut hasher);
            sec.has_histogram.hash(&mut hasher);
            sec.scale.is_inverted().hash(&mut hasher);
            std::mem::discriminant(&sec.scale.mode()).hash(&mut hasher);
            sec.scale.min().to_bits().hash(&mut hasher);
            sec.scale.max().to_bits().hash(&mut hasher);
            sec.scale.base().to_bits().hash(&mut hasher);
            hash_value_format(sec.value_format.as_ref(), &mut hasher);
        }
        Some(hasher.finish())
    }

    pub(crate) fn invalidate_axis_width_sigs(&mut self) {
        self.axis_width_sig = None;
        self.left_axis_width_sig = None;
        self.invalidate_crosshair_cache();
    }

    pub(crate) fn invalidate_crosshair_cache(&mut self) {
        self.crosshair_cache_rev = self.crosshair_cache_rev.wrapping_add(1);
        *self.crosshair_cache.borrow_mut() = None;
    }

    pub(crate) fn cached_view_timestamps(&self) -> CachedViewTimestamps {
        let view_len = self.model.view_len();
        let key = ViewTimestampsCacheKey {
            store_id: self.model.store().id(),
            is_scalar_main: self.model.is_scalar_main(),
            generation: self.model.primary_generation(),
            view_revision: self.model.view_revision(),
            view_len,
            first_ts: (view_len > 0)
                .then(|| self.model.view_timestamp(0))
                .flatten(),
            last_ts: (view_len > 0)
                .then(|| self.model.view_timestamp(view_len - 1))
                .flatten(),
        };
        let cached_hit = self
            .view_timestamps_cache
            .borrow()
            .as_ref()
            .filter(|(cached_key, _)| *cached_key == key)
            .map(|(_, cached)| Arc::clone(cached));
        if let Some(hit) = cached_hit {
            return hit;
        }
        let timestamps: Vec<i64> = if self.model.view_time_ranges().is_none() {
            self.model.primary_timestamps().to_vec()
        } else {
            (0..view_len)
                .filter_map(|i| self.model.view_timestamp(i))
                .collect()
        };
        let edge_steps = crate::layout::infer_view_edge_steps(&self.model);
        let arc = Arc::new((timestamps, edge_steps));
        *self.view_timestamps_cache.borrow_mut() = Some((key, Arc::clone(&arc)));
        arc
    }

    pub(crate) fn try_set_bars(
        &mut self,
        bars: &[Bar],
        padding_fraction: f64,
    ) -> Result<(), ChartError> {
        let plot_rect = self.bounds.and_then(|bounds| {
            let (plot_x, _, plot_w, _) = self.plot_area()?;
            Some((f32::from(bounds.origin.x) as f64 + plot_x, plot_w))
        });
        let main_slot = self.main_pane_slot;
        self.model
            .try_replace_bars_and_autoscale(
                bars,
                &mut self.panes[main_slot].scale,
                padding_fraction,
                plot_rect,
            )
            .map_err(|error| match error {
                ChartModelError::BarStorage(store) => ChartError::Store(store),
                other => ChartError::Model(other),
            })?;
        for axis in &mut self.panes {
            axis.auto_scale = true;
            for sec in &mut axis.extra_scales {
                sec.auto_scale = true;
            }
        }
        self.panes[main_slot].padding_fraction = None;
        self.value_padding = padding_fraction;
        self.bar_colors.clear();
        self.invalidate_axis_width_sigs();
        self.refresh_pane_policies();
        self.sync_external_series_alignments();
        if self.model.view_len() > 0 {
            let range = self.autoscale_bar_range();
            if !range.is_empty() {
                let _ = self.fit_auto_panes(&range, Some(padding_fraction));
            }
        }
        let _ = self.sync_mirrored_left_from_right(main_slot);
        Ok(())
    }

    pub(crate) fn try_upsert_last(&mut self, bar: Bar) -> Result<LastUpdate, ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let old_view_len = self.model.view_len();
        let old_strict = self.visible_strict_range();
        let old_range = self.visible_bar_range();
        let update = self.model.store_mut().try_upsert_last(bar)?;
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        if matches!(update, LastUpdate::Appended(_)) {
            let added_right = self.model.view_len().saturating_sub(old_view_len);
            self.reconcile_time_scale_after_append(old_view_len, added_right, old_strict);
            self.refit_after_tail_mutation(old_range, added_right > 0, None);
        } else {
            self.refit_after_tail_mutation(old_range, false, Some(bar.timestamp));
        }
        Ok(update)
    }

    pub(crate) fn try_append(&mut self, bar: Bar) -> Result<usize, ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let old_view_len = self.model.view_len();
        let old_strict = self.visible_strict_range();
        let old_range = self.visible_bar_range();
        let index = self.model.store_mut().try_append(bar)?;
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        let added_right = self.model.view_len().saturating_sub(old_view_len);
        self.reconcile_time_scale_after_append(old_view_len, added_right, old_strict);
        self.refit_after_tail_mutation(old_range, added_right > 0, None);
        Ok(index)
    }

    pub(crate) fn try_append_bars(&mut self, bars: &[Bar]) -> Result<(), ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let old_view_len = self.model.view_len();
        let old_strict = self.visible_strict_range();
        let old_range = self.visible_bar_range();
        self.model.store_mut().try_append_bars(bars)?;
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        let added_right = self.model.view_len().saturating_sub(old_view_len);
        self.reconcile_time_scale_after_append(old_view_len, added_right, old_strict);
        self.refit_after_tail_mutation(old_range, added_right > 0, None);
        Ok(())
    }

    pub(crate) fn try_prepend_bars(&mut self, bars: &[Bar]) -> Result<(), ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        self.model.store_mut().try_prepend_bars(bars)?;
        if !self.bar_colors.is_empty() && !bars.is_empty() {
            self.bar_colors
                .splice(0..0, std::iter::repeat_n(None, bars.len()));
        }
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        self.enforce_time_scale_bounds();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn is_main_series_visible(&self) -> bool {
        self.main_series_visible
    }

    pub(crate) fn set_main_series_visible(&mut self, visible: bool) -> bool {
        if self.main_series_visible == visible {
            return false;
        }
        self.main_series_visible = visible;
        self.axis_width_sig = None;
        self.invalidate_crosshair_cache();
        self.refresh_pane_policies();
        self.refit_auto_panes();
        true
    }

    pub(crate) fn bar_color(&self, source_index: usize) -> Option<BarColorOverride> {
        self.bar_colors.get(source_index).copied().flatten()
    }

    pub(crate) fn has_bar_colors(&self) -> bool {
        !self.bar_colors.is_empty()
    }

    pub(crate) fn clear_bars(&mut self) -> bool {
        let was_scalar = self.model.is_scalar_main();
        if !was_scalar && self.model.store().is_empty() && self.bar_colors.is_empty() {
            return false;
        }
        let plot_rect = self.bounds.and_then(|bounds| {
            let (plot_x, _, plot_w, _) = self.plot_area()?;
            Some((f32::from(bounds.origin.x) as f64 + plot_x, plot_w))
        });
        let main_slot = self.main_pane_slot;
        let _ = self.model.try_replace_bars_and_autoscale(
            &[],
            &mut self.panes[main_slot].scale,
            self.value_padding,
            plot_rect,
        );
        if was_scalar {
            self.main_series_appearance = MainSeriesAppearance::Candlestick;
            self.main_series_style = MainSeriesStyle::Candlestick;
            self.style_revision = self.style_revision.wrapping_add(1);
        }
        self.bar_colors.clear();
        self.invalidate_axis_width_sigs();
        self.refresh_pane_policies();
        self.sync_external_series_alignments();
        let _ = self.refit_auto_panes();
        true
    }

    pub(crate) fn try_set_bar_color_at(
        &mut self,
        source_index: usize,
        color: Option<BarColorOverride>,
    ) -> Result<bool, ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let len = self.model.store().len();
        if source_index >= len {
            return Err(ChartError::IndexOutOfBounds {
                index: source_index,
                len,
            });
        }
        Ok(set_sparse_override_at(
            &mut self.bar_colors,
            source_index,
            color,
        ))
    }

    pub(crate) fn try_set_bar_colors(
        &mut self,
        colors: Vec<Option<BarColorOverride>>,
    ) -> Result<(), ChartError> {
        if self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let len = self.model.store().len();
        if colors.len() > len {
            return Err(ChartError::IndexOutOfBounds {
                index: colors.len(),
                len,
            });
        }
        self.bar_colors = colors;
        Ok(())
    }

    pub(crate) fn clear_bar_colors(&mut self) -> bool {
        if self.bar_colors.is_empty() {
            return false;
        }
        self.bar_colors.clear();
        true
    }

    pub(crate) fn last_price_subtitle(&self) -> Option<&str> {
        self.last_price_subtitle.as_deref()
    }

    pub(crate) fn set_last_price_subtitle(&mut self, subtitle: Option<String>) -> bool {
        let normalized = subtitle.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        if self.last_price_subtitle == normalized {
            return false;
        }
        self.last_price_subtitle = normalized;
        true
    }

    pub(crate) fn try_set_options(&mut self, options: ChartOptions) -> Result<(), ChartError> {
        options.validate()?;
        self.options = options;
        let ts = self.model.time_scale_mut();
        let _ =
            ts.try_set_spacing_bounds(self.options.min_bar_spacing, self.options.max_bar_spacing);
        ts.set_edge_locking(self.options.fix_left_edge, self.options.fix_right_edge);
        ts.set_conflation_enabled(self.options.enable_conflation);
        self.invalidate_crosshair_cache();
        self.enforce_time_scale_bounds();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_style(&mut self, style: ChartStyle) -> Result<(), ChartError> {
        style.validate()?;
        let main_domain = self
            .model
            .main_series()
            .map_or(ValueConstraint::Any, |series| series.constraint());
        let next_main_series_style = self
            .main_series_appearance
            .try_resolve(&style, main_domain)?;
        let mut next_external_styles = Vec::with_capacity(self.external_series.len());
        for entry in &self.external_series {
            next_external_styles.push(
                entry
                    .appearance
                    .try_resolve(&style, entry.series.constraint())?,
            );
        }
        let old_plot_w = self.plot_area().map(|(_, _, w, _)| w);
        self.cached_palette = RenderPalette::from_style(&style);
        self.style = style;
        self.main_series_style = next_main_series_style;
        for (entry, resolved) in self.external_series.iter_mut().zip(next_external_styles) {
            entry.style = resolved;
        }
        self.style_revision = self.style_revision.wrapping_add(1);
        self.invalidate_axis_width_sigs();
        if self.bounds.is_some()
            && !self.fit_content_pending
            && let Some((_, _, new_plot_w, _)) = self.plot_area()
            && old_plot_w.is_none_or(|old_w| (new_plot_w - old_w).abs() > 1e-6)
        {
            let total = self.model.view_len();
            self.model.time_scale_mut().handle_resize(
                old_plot_w.unwrap_or(0.0),
                new_plot_w,
                total,
                self.options.lock_visible_time_range_on_resize,
            );
        }
        self.refresh_pane_policies();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_apply_style_overrides(
        &mut self,
        overrides: &ChartStyleOverrides,
    ) -> Result<(), ChartError> {
        let merged = self.style.try_with_overrides(overrides)?;
        self.try_set_style(merged)
    }
}

fn magnitude_bucket(x: f64) -> i32 {
    if !x.is_finite() {
        i32::MIN
    } else if x == 0.0 {
        i32::MIN + 1
    } else {
        x.abs().log10().floor() as i32
    }
}

pub(crate) fn set_sparse_override_at<T: Copy + PartialEq>(
    buf: &mut Vec<Option<T>>,
    index: usize,
    value: Option<T>,
) -> bool {
    let current = buf.get(index).copied().flatten();
    if current == value {
        return false;
    }
    if value.is_some() && index >= buf.len() {
        buf.resize(index + 1, None);
    }
    buf[index] = value;
    true
}

#[cfg(test)]
mod tests;
