//! External scalar series registry and incremental timestamp alignment.

use gpui_klinechart_core::{
    ChartModel, ChartModelError, LastUpdate, ValueConstraint, ValueScaleMode, ValueSeries,
    align_timestamps_to_base,
};

use crate::error::ChartError;
pub(crate) use crate::pane::SeriesId;
use crate::pane::{PaneAxis, PaneId, ValueScaleId};
use crate::primitive::{SeriesFrame, SeriesList};
use crate::style::{Color, MainSeriesAppearance, MainSeriesStyle, SeriesAppearance, SeriesStyle};

use super::ChartRuntime;

pub(crate) struct ExternalSeriesEntry {
    pub(crate) id: SeriesId,
    pub(crate) title: Option<String>,
    pub(crate) pane: PaneId,
    pub(crate) value_scale: ValueScaleId,
    pub(crate) series: ValueSeries,
    pub(crate) appearance: SeriesAppearance,
    pub(crate) style: SeriesStyle,
    pub(crate) point_colors: Vec<Option<Color>>,
    pub(crate) visible: bool,
    pub(crate) pane_slot: usize,
    pub(crate) index_map: Vec<Option<usize>>,
    /// `(is_scalar_main, base_generation, base_len, series_generation, series_len)` at last alignment.
    alignment_key: Option<(bool, u64, usize, u64, usize)>,
}

impl ExternalSeriesEntry {
    pub(crate) fn as_frame(&self) -> SeriesFrame<'_> {
        SeriesFrame {
            id: Some(self.id),
            title: self.title.as_deref(),
            pane: &self.pane,
            value_scale: &self.value_scale,
            constraint: self.series.constraint(),
            values: self.series.values(),
            index_map: &self.index_map,
            style: self.style,
            point_colors: &self.point_colors,
            visible: self.visible,
        }
    }

    /// Syncs `index_map` against `model.primary_timestamps()`, using an
    /// incremental tail update whenever both generations match and lengths only
    /// grew, and falling back to a full two-pointer rebuild on structural resets.
    pub(crate) fn sync_alignment(&mut self, model: &ChartModel) {
        let is_scalar = model.is_scalar_main();
        let base_ts = model.primary_timestamps();
        let base_gen = model.primary_generation();
        let base_len = base_ts.len();
        let series_ts = self.series.timestamps();
        let series_gen = self.series.generation();
        let series_len = series_ts.len();
        let next_key = (is_scalar, base_gen, base_len, series_gen, series_len);

        if self.alignment_key == Some(next_key) && self.index_map.len() == base_len {
            return;
        }

        if let Some((
            prev_is_scalar,
            prev_base_gen,
            prev_base_len,
            prev_series_gen,
            prev_series_len,
        )) = self.alignment_key
            && prev_is_scalar == is_scalar
            && prev_base_gen == base_gen
            && prev_series_gen == series_gen
            && base_len >= prev_base_len
            && series_len >= prev_series_len
            && self.index_map.len() == prev_base_len
        {
            if series_len == prev_series_len {
                if base_len > prev_base_len {
                    let first_new_base = base_ts[prev_base_len];
                    let start_series = series_ts.partition_point(|&ts| ts < first_new_base);
                    align_tail(
                        base_ts,
                        series_ts,
                        prev_base_len,
                        start_series,
                        &mut self.index_map,
                    );
                }
            } else {
                let first_new_series = series_ts[prev_series_len];
                let start_base =
                    if prev_base_len == 0 || first_new_series > base_ts[prev_base_len - 1] {
                        prev_base_len
                    } else {
                        base_ts.partition_point(|&ts| ts < first_new_series)
                    };
                self.index_map.truncate(start_base);
                align_tail(
                    base_ts,
                    series_ts,
                    start_base,
                    prev_series_len,
                    &mut self.index_map,
                );
            }
            self.alignment_key = Some(next_key);
            return;
        }

        align_timestamps_to_base(base_ts, series_ts, &mut self.index_map);
        self.alignment_key = Some(next_key);
    }
}

impl SeriesList for &[ExternalSeriesEntry] {
    fn len(&self) -> usize {
        <[ExternalSeriesEntry]>::len(self)
    }

    fn get_frame(&self, index: usize) -> Option<SeriesFrame<'_>> {
        self.get(index).map(ExternalSeriesEntry::as_frame)
    }
}

fn align_tail(
    base_ts: &[i64],
    series_ts: &[i64],
    start_base: usize,
    start_series: usize,
    out: &mut Vec<Option<usize>>,
) {
    out.reserve(base_ts.len().saturating_sub(out.len()));
    let mut j = start_series;
    for &bt in &base_ts[start_base..] {
        while j < series_ts.len() && series_ts[j] < bt {
            j += 1;
        }
        if j < series_ts.len() && series_ts[j] == bt {
            out.push(Some(j));
            j += 1;
        } else {
            out.push(None);
        }
    }
}

impl ChartRuntime {
    pub(crate) fn sync_external_series_alignments(&mut self) {
        let model = &self.model;
        for entry in &mut self.external_series {
            entry.sync_alignment(model);
        }
    }

    pub(crate) fn main_series_style(&self) -> MainSeriesStyle {
        self.main_series_style
    }

    pub(crate) fn is_main_series_scalar(&self) -> bool {
        self.model.is_scalar_main()
    }

    pub(crate) fn has_series(&self, id: SeriesId) -> bool {
        self.external_series.iter().any(|e| e.id == id)
    }

    pub(crate) fn is_series_visible(&self, id: SeriesId) -> Option<bool> {
        self.external_series
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.visible)
    }

    pub(crate) fn try_set_series_visible(
        &mut self,
        id: SeriesId,
        visible: bool,
    ) -> Result<bool, ChartError> {
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        if entry.visible == visible {
            return Ok(false);
        }
        entry.visible = visible;
        self.invalidate_axis_width_sigs();
        self.refresh_pane_policies();
        self.refit_auto_panes();
        Ok(true)
    }

    pub(crate) fn try_set_main_series_style(
        &mut self,
        appearance: impl Into<MainSeriesAppearance>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        if self.model.is_scalar_main()
            && matches!(
                appearance,
                MainSeriesAppearance::Candlestick
                    | MainSeriesAppearance::HollowCandlestick
                    | MainSeriesAppearance::OhlcBar
            )
        {
            return Err(ChartError::MainSeriesRequiresBars);
        }
        let domain = self
            .model
            .main_series()
            .map_or(ValueConstraint::Any, ValueSeries::constraint);
        let resolved = appearance.try_resolve(&self.style, domain)?;
        self.main_series_appearance = appearance;
        self.main_series_style = resolved;
        self.style_revision = self.style_revision.wrapping_add(1);
        self.refresh_pane_policies();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_main_series(
        &mut self,
        series: ValueSeries,
        appearance: impl Into<SeriesAppearance>,
        padding_fraction: f64,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        let style = appearance.try_resolve(&self.style, series.constraint())?;
        let main_slot = self.main_pane_slot;
        let baseline = match style {
            SeriesStyle::Histogram(hist) => Some(hist.baseline),
            _ if series.constraint() == ValueConstraint::NonNegative
                && self.panes[main_slot].scale.mode() == ValueScaleMode::Linear =>
            {
                Some(0.0)
            }
            _ => None,
        };
        let plot_rect = self.bounds.and_then(|bounds| {
            let (plot_x, _, plot_w, _) = self.plot_area()?;
            Some((f32::from(bounds.origin.x) as f64 + plot_x, plot_w))
        });
        self.model
            .try_replace_main_series_and_autoscale(
                series,
                &mut self.panes[main_slot].scale,
                padding_fraction,
                baseline,
                plot_rect,
            )
            .map_err(|error| match error {
                ChartModelError::BarStorage(store) => ChartError::Store(store),
                other => ChartError::Model(other),
            })?;
        self.main_series_appearance = MainSeriesAppearance::Scalar(appearance);
        self.main_series_style = MainSeriesStyle::Scalar(style);
        for axis in &mut self.panes {
            axis.auto_scale = true;
            for sec in &mut axis.extra_scales {
                sec.auto_scale = true;
            }
        }
        self.panes[main_slot].padding_fraction = None;
        self.value_padding = padding_fraction;
        self.bar_colors.clear();
        self.style_revision = self.style_revision.wrapping_add(1);
        self.invalidate_axis_width_sigs();
        self.refresh_pane_policies();
        self.sync_external_series_alignments();
        let range = self.autoscale_bar_range();
        if !range.is_empty() {
            let _ = self.fit_auto_panes(&range, Some(padding_fraction));
        }
        let _ = self.sync_mirrored_left_from_right(main_slot);
        Ok(())
    }

    pub(crate) fn try_upsert_main_series_last(
        &mut self,
        timestamp: i64,
        value: Option<f64>,
    ) -> Result<LastUpdate, ChartError> {
        if !self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesNotScalar);
        }
        let old_view_len = self.model.view_len();
        let old_strict = self.visible_strict_range();
        let old_range = self.visible_bar_range();
        let update = self
            .model
            .main_series_mut()
            .ok_or(ChartError::MainSeriesNotScalar)?
            .try_upsert_last(timestamp, value)?;
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        if matches!(update, LastUpdate::Appended(_)) {
            let added_right = self.model.view_len().saturating_sub(old_view_len);
            self.reconcile_time_scale_after_append(old_view_len, added_right, old_strict);
            self.refit_after_tail_mutation(old_range, added_right > 0, None);
        } else {
            self.refit_after_tail_mutation(old_range, false, Some(timestamp));
        }
        Ok(update)
    }

    pub(crate) fn try_prepend_main_series_points(
        &mut self,
        points: &[(i64, Option<f64>)],
    ) -> Result<(), ChartError> {
        if !self.model.is_scalar_main() {
            return Err(ChartError::MainSeriesNotScalar);
        }
        self.model
            .main_series_mut()
            .ok_or(ChartError::MainSeriesNotScalar)?
            .try_prepend_points(points)?;
        self.sync_external_series_alignments();
        self.invalidate_crosshair_cache();
        self.enforce_time_scale_bounds();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn series_ids(&self) -> Vec<SeriesId> {
        self.external_series.iter().map(|e| e.id).collect()
    }

    pub(crate) fn series_style(&self, id: SeriesId) -> Option<SeriesStyle> {
        self.external_series
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.style)
    }

    pub(crate) fn try_set_series_point_color_at(
        &mut self,
        id: SeriesId,
        series_index: usize,
        color: Option<Color>,
    ) -> Result<bool, ChartError> {
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        let len = entry.series.len();
        if series_index >= len {
            return Err(ChartError::IndexOutOfBounds {
                index: series_index,
                len,
            });
        }
        Ok(super::set_sparse_override_at(
            &mut entry.point_colors,
            series_index,
            color,
        ))
    }

    pub(crate) fn try_clear_series_point_colors(
        &mut self,
        id: SeriesId,
    ) -> Result<bool, ChartError> {
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        if entry.point_colors.is_empty() {
            return Ok(false);
        }
        entry.point_colors.clear();
        Ok(true)
    }

    pub(crate) fn series_count(&self) -> usize {
        self.external_series.len()
    }

    pub(crate) fn try_add_series(
        &mut self,
        series: ValueSeries,
        pane: PaneId,
        appearance: impl Into<SeriesAppearance>,
    ) -> Result<SeriesId, ChartError> {
        self.try_add_series_on_scale(pane, ValueScaleId::Right, series, appearance)
    }

    pub(crate) fn try_add_series_on_scale(
        &mut self,
        pane: PaneId,
        scale: ValueScaleId,
        series: ValueSeries,
        appearance: impl Into<SeriesAppearance>,
    ) -> Result<SeriesId, ChartError> {
        let appearance = appearance.into();
        Self::validate_pane(&pane)?;
        PaneAxis::validate_scale_id(&scale)?;
        let style = appearance.try_resolve(&self.style, series.constraint())?;

        let id = SeriesId::new(self.next_series_id);
        self.next_series_id = self.next_series_id.wrapping_add(1);
        let mut entry = ExternalSeriesEntry {
            id,
            title: None,
            pane,
            value_scale: scale,
            series,
            appearance,
            style,
            point_colors: Vec::new(),
            visible: true,
            pane_slot: self.main_pane_slot,
            index_map: Vec::new(),
            alignment_key: None,
        };
        entry.sync_alignment(&self.model);
        self.external_series.push(entry);
        self.style_revision = self.style_revision.wrapping_add(1);
        self.invalidate_axis_width_sigs();
        self.sync_panes();
        self.refit_auto_panes();
        Ok(id)
    }

    pub(crate) fn try_replace_series_points(
        &mut self,
        id: SeriesId,
        points: &[(i64, Option<f64>)],
    ) -> Result<(), ChartError> {
        let Some(index) = self.external_series.iter().position(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        self.external_series[index].series.try_replace_all(points)?;
        self.external_series[index].point_colors.clear();
        self.external_series[index].sync_alignment(&self.model);
        self.invalidate_crosshair_cache();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_upsert_series_last(
        &mut self,
        id: SeriesId,
        timestamp: i64,
        value: Option<f64>,
    ) -> Result<LastUpdate, ChartError> {
        let Some(index) = self.external_series.iter().position(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        let update = self.external_series[index]
            .series
            .try_upsert_last(timestamp, value)?;
        self.external_series[index].sync_alignment(&self.model);
        self.invalidate_crosshair_cache();
        let pane_slot = self.external_series[index].pane_slot;
        let scale_id = self.external_series[index].value_scale.clone();
        let visible = self.external_series[index].visible;
        let is_auto = self.is_pane_scale_auto_enabled(pane_slot, &scale_id);
        if visible && is_auto {
            let range = self.autoscale_bar_range();
            let view_len = self.model.view_len();
            let view_idx = self.model.view_lower_bound_timestamp(timestamp);
            let point_in_view = view_idx < view_len
                && self.model.view_timestamp(view_idx) == Some(timestamp)
                && range.contains(&view_idx);
            if !range.is_empty() && point_in_view {
                let padding = self.pane_scale_padding(pane_slot, &scale_id);
                let _ = self.fit_pane_scale(pane_slot, &scale_id, padding);
            }
        }
        Ok(update)
    }

    pub(crate) fn try_set_series_point_colors(
        &mut self,
        id: SeriesId,
        colors: Vec<Option<Color>>,
    ) -> Result<(), ChartError> {
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        let len = entry.series.len();
        if colors.len() > len {
            return Err(ChartError::IndexOutOfBounds {
                index: colors.len(),
                len,
            });
        }
        entry.point_colors = colors;
        Ok(())
    }

    pub(crate) fn try_set_series_style(
        &mut self,
        id: SeriesId,
        appearance: impl Into<SeriesAppearance>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        let Some(index) = self.external_series.iter().position(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        let style =
            appearance.try_resolve(&self.style, self.external_series[index].series.constraint())?;
        self.external_series[index].appearance = appearance;
        self.external_series[index].style = style;
        self.style_revision = self.style_revision.wrapping_add(1);
        self.refresh_pane_policies();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn series_title(&self, id: SeriesId) -> Option<&str> {
        self.external_series
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.title.as_deref())
    }

    pub(crate) fn try_set_series_title(
        &mut self,
        id: SeriesId,
        title: Option<String>,
    ) -> Result<bool, ChartError> {
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        let normalized = title.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        if entry.title == normalized {
            return Ok(false);
        }
        entry.title = normalized;
        Ok(true)
    }

    pub(crate) fn series_pane(&self, id: SeriesId) -> Option<PaneId> {
        self.external_series
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.pane.clone())
    }

    pub(crate) fn series_scale(&self, id: SeriesId) -> Option<&ValueScaleId> {
        self.external_series
            .iter()
            .find(|e| e.id == id)
            .map(|e| &e.value_scale)
    }

    pub(crate) fn try_set_series_pane(
        &mut self,
        id: SeriesId,
        pane: PaneId,
    ) -> Result<(), ChartError> {
        Self::validate_pane(&pane)?;
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        entry.pane = pane;
        self.invalidate_axis_width_sigs();
        self.sync_panes();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_series_scale(
        &mut self,
        id: SeriesId,
        scale: ValueScaleId,
    ) -> Result<(), ChartError> {
        PaneAxis::validate_scale_id(&scale)?;
        let Some(entry) = self.external_series.iter_mut().find(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        if entry.value_scale == scale {
            return Ok(());
        }
        entry.value_scale = scale;
        self.invalidate_axis_width_sigs();
        self.sync_panes();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_remove_series(&mut self, id: SeriesId) -> Result<(), ChartError> {
        let Some(index) = self.external_series.iter().position(|e| e.id == id) else {
            return Err(ChartError::SeriesNotFound { series_id: id });
        };
        self.external_series.remove(index);
        self.invalidate_axis_width_sigs();
        self.sync_panes();
        self.style_revision = self.style_revision.wrapping_add(1);
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn clear_series(&mut self) -> bool {
        if self.external_series.is_empty() {
            return false;
        }
        self.external_series.clear();
        self.invalidate_axis_width_sigs();
        self.sync_panes();
        self.style_revision = self.style_revision.wrapping_add(1);
        self.refit_auto_panes();
        true
    }
}
