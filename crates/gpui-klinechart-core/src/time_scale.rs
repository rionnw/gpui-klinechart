//! Bar-index to horizontal coordinate mapping.
//!
//! A [`TimeScale`] owns display settings (`bar_spacing`, `right_offset`).
//! Plot bounds and the current bar count are supplied per frame through
//! [`TimeScale::projection`], which precomputes a [`TimeProjection`] for fast
//! per-bar conversions. Bars are evenly spaced; index `0` is the oldest bar and
//! index `total_bars - 1` is the newest, anchored near the right edge minus
//! `right_offset` empty slots.

use std::ops::Range;

use thiserror::Error;

/// Calendar/time granularity of the boundary crossed between adjacent bars.
///
/// Timestamps are Unix milliseconds (`i64`). Variants are ordered from lowest
/// to highest priority so renderers can prefer major boundaries when labels
/// compete for horizontal space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TimeTickWeight {
    /// Millisecond boundary within the same 10 ms bucket.
    Millisecond1,
    /// 10-millisecond boundary within the same 100 ms bucket.
    Millisecond10,
    /// 100-millisecond boundary within the same 500 ms bucket.
    Millisecond100,
    /// 500-millisecond boundary within the same second.
    Millisecond500,
    /// Second boundary within the same 5-second bucket.
    Second,
    /// 5-second boundary within the same 15-second bucket.
    Second5,
    /// 15-second boundary within the same 30-second bucket.
    Second15,
    /// 30-second boundary within the same minute.
    Second30,
    /// Minute boundary not divisible by 5 or 30.
    Minute1,
    /// Minute boundary divisible by 5.
    Minute5,
    /// Minute boundary at `:00` or `:30`.
    Minute30,
    /// Hour boundary not divisible by 3.
    Hour1,
    /// Hour boundary divisible by 3.
    Hour3,
    /// Hour boundary divisible by 6.
    Hour6,
    /// Hour boundary at `00:00` or `12:00`.
    Hour12,
    /// Calendar day boundary.
    Day,
    /// Calendar month boundary.
    Month,
    /// Calendar year boundary.
    Year,
}

impl TimeTickWeight {
    /// Classifies the highest calendar/time boundary crossed from `previous`
    /// to `current` (both Unix milliseconds).
    ///
    /// `tz_offset_seconds` is converted to milliseconds and added to both
    /// timestamps before calendar decomposition (for example `8 * 3600` for
    /// UTC+8). Returns `None` when timestamps are not strictly increasing.
    #[must_use]
    pub fn between(previous: i64, current: i64, tz_offset_seconds: i64) -> Option<Self> {
        if current <= previous {
            return None;
        }
        let tz_ms = i128::from(tz_offset_seconds) * 1_000;
        let prev_local = i128::from(previous) + tz_ms;
        let cur_local = i128::from(current) + tz_ms;
        let prev_day = prev_local.div_euclid(86_400_000);
        let cur_day = cur_local.div_euclid(86_400_000);
        if cur_day != prev_day {
            let (prev_year, prev_month, ..) = civil_time_parts(previous, tz_offset_seconds);
            let (year, month, ..) = civil_time_parts(current, tz_offset_seconds);
            return Some(if year != prev_year {
                Self::Year
            } else if month != prev_month {
                Self::Month
            } else {
                Self::Day
            });
        }
        let prev_ms = (prev_local - prev_day * 86_400_000) as u32;
        let cur_ms = (cur_local - cur_day * 86_400_000) as u32;
        if prev_ms / 43_200_000 != cur_ms / 43_200_000 {
            Some(Self::Hour12)
        } else if prev_ms / 21_600_000 != cur_ms / 21_600_000 {
            Some(Self::Hour6)
        } else if prev_ms / 10_800_000 != cur_ms / 10_800_000 {
            Some(Self::Hour3)
        } else if prev_ms / 3_600_000 != cur_ms / 3_600_000 {
            Some(Self::Hour1)
        } else if prev_ms / 1_800_000 != cur_ms / 1_800_000 {
            Some(Self::Minute30)
        } else if prev_ms / 300_000 != cur_ms / 300_000 {
            Some(Self::Minute5)
        } else if prev_ms / 60_000 != cur_ms / 60_000 {
            Some(Self::Minute1)
        } else if prev_ms / 30_000 != cur_ms / 30_000 {
            Some(Self::Second30)
        } else if prev_ms / 15_000 != cur_ms / 15_000 {
            Some(Self::Second15)
        } else if prev_ms / 5_000 != cur_ms / 5_000 {
            Some(Self::Second5)
        } else if prev_ms / 1_000 != cur_ms / 1_000 {
            Some(Self::Second)
        } else if prev_ms / 500 != cur_ms / 500 {
            Some(Self::Millisecond500)
        } else if prev_ms / 100 != cur_ms / 100 {
            Some(Self::Millisecond100)
        } else if prev_ms / 10 != cur_ms / 10 {
            Some(Self::Millisecond10)
        } else {
            Some(Self::Millisecond1)
        }
    }
}

/// Decomposes Unix millisecond `timestamp` into local calendar/time components.
///
/// Returns `(year, month, day_of_month, hour, minute, second, millisecond)`
/// after adding `tz_offset_seconds * 1_000` (for example `8 * 3600` for UTC+8).
/// Months are `1..=12`, days are `1..=31`, and milliseconds are `0..=999`; all
/// fields divide safely across the full `i64` range.
#[must_use]
pub fn civil_time_parts(
    timestamp: i64,
    tz_offset_seconds: i64,
) -> (i64, u32, u32, u32, u32, u32, u32) {
    let local = i128::from(timestamp) + i128::from(tz_offset_seconds) * 1_000;
    let days = local
        .div_euclid(86_400_000)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    let ms_of_day = local.rem_euclid(86_400_000) as u32;
    let secs = ms_of_day / 1_000;
    let millis = ms_of_day % 1_000;
    let (year, month, day) = civil_from_days(days);
    (
        year,
        month,
        day,
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60,
        millis,
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = if z >= 0 { z } else { z.saturating_sub(146_096) } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year_base = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year_base + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

/// Errors returned by [`TimeScale`] configuration methods.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[non_exhaustive]
pub enum TimeScaleError {
    /// `bar_spacing` is NaN, infinite, or not strictly positive.
    #[error("bar spacing must be positive and finite, got {value}")]
    InvalidBarSpacing {
        /// Rejected spacing value.
        value: f64,
    },
    /// `right_offset` is NaN or infinite.
    #[error("right offset must be finite, got {value}")]
    InvalidRightOffset {
        /// Rejected offset value.
        value: f64,
    },
    /// A zoom factor is NaN, infinite, or not strictly positive.
    #[error("zoom factor must be positive and finite, got {factor}")]
    InvalidZoomFactor {
        /// Rejected zoom factor.
        factor: f64,
    },
    /// An anchor coordinate cannot be mapped to a finite logical position.
    #[error("time axis anchor must be finite and projectable, got {anchor_x}")]
    InvalidAnchor {
        /// Rejected anchor coordinate.
        anchor_x: f64,
    },
}

/// Horizontal time-axis configuration shared by one or more panes.
///
/// `bar_spacing` is the distance between adjacent bar centers in logical
/// pixels. `right_offset` is the scroll offset in bar slots from the right
/// edge: positive reserves empty slots after the newest bar (future
/// whitespace), negative scrolls into history so older bars become visible.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::TimeScale;
///
/// let scale = TimeScale::new(10.0).expect("positive spacing");
/// let projection = scale
///     .projection(0.0, 500.0, 100)
///     .expect("non-empty plot");
/// let range = projection.visible_range();
/// assert_eq!(range, 50..100);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct TimeScale {
    bar_spacing: f64,
    right_offset: f64,
    min_bar_spacing: f64,
    max_bar_spacing: f64,
    fix_left_edge: bool,
    fix_right_edge: bool,
    enable_conflation: bool,
}

impl TimeScale {
    /// Minimum number of bars kept visible at either scroll edge when the edge
    /// is not locked (matches Lightweight Charts v5.3.0).
    pub const MIN_VISIBLE_BARS_COUNT: f64 = 2.0;

    /// Creates a time scale with `bar_spacing` logical pixels between bars and
    /// zero right offset.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidBarSpacing`] when `bar_spacing` is not
    /// finite and strictly positive.
    pub fn new(bar_spacing: f64) -> Result<Self, TimeScaleError> {
        if !bar_spacing.is_finite() || bar_spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing { value: bar_spacing });
        }
        Ok(Self {
            bar_spacing,
            right_offset: 0.0,
            min_bar_spacing: 0.005,
            max_bar_spacing: 0.0,
            fix_left_edge: false,
            fix_right_edge: false,
            enable_conflation: true,
        })
    }

    /// Returns the configured minimum bar spacing before viewport clamping.
    #[must_use]
    pub fn min_bar_spacing(&self) -> f64 {
        self.min_bar_spacing
    }

    /// Returns the configured maximum bar spacing (`0.0` means `width * 0.5`).
    #[must_use]
    pub fn max_bar_spacing(&self) -> f64 {
        self.max_bar_spacing
    }

    /// Whether the left scroll boundary is locked to the earliest bar.
    #[must_use]
    pub fn fix_left_edge(&self) -> bool {
        self.fix_left_edge
    }

    /// Whether the right scroll boundary is locked to the newest bar.
    #[must_use]
    pub fn fix_right_edge(&self) -> bool {
        self.fix_right_edge
    }

    /// Whether high-density conflation is enabled when computing the minimum
    /// spacing floor (`1e-4` when enabled, `0.1` when disabled).
    #[must_use]
    pub fn conflation_enabled(&self) -> bool {
        self.enable_conflation
    }

    /// Updates the configured minimum and maximum bar spacing bounds.
    ///
    /// `max_bar_spacing == 0.0` means dynamic `width * 0.5` (matching
    /// Lightweight Charts v5.3.0).
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidBarSpacing`] when `min_bar_spacing` is
    /// not finite and strictly positive, when `max_bar_spacing` is non-finite
    /// or negative, or when a positive `max_bar_spacing` is less than
    /// `min_bar_spacing`.
    pub fn try_set_spacing_bounds(
        &mut self,
        min_bar_spacing: f64,
        max_bar_spacing: f64,
    ) -> Result<(), TimeScaleError> {
        if !min_bar_spacing.is_finite() || min_bar_spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing {
                value: min_bar_spacing,
            });
        }
        if !max_bar_spacing.is_finite()
            || max_bar_spacing < 0.0
            || (max_bar_spacing > 0.0 && max_bar_spacing < min_bar_spacing)
        {
            return Err(TimeScaleError::InvalidBarSpacing {
                value: max_bar_spacing,
            });
        }
        self.min_bar_spacing = min_bar_spacing;
        self.max_bar_spacing = max_bar_spacing;
        Ok(())
    }

    /// Configures left/right edge locking (`fix_left_edge`, `fix_right_edge`).
    pub fn set_edge_locking(&mut self, fix_left_edge: bool, fix_right_edge: bool) {
        self.fix_left_edge = fix_left_edge;
        self.fix_right_edge = fix_right_edge;
    }

    /// Configures whether conflation is enabled for spacing floor calculation.
    pub fn set_conflation_enabled(&mut self, enabled: bool) {
        self.enable_conflation = enabled;
    }

    /// Returns the effective minimum bar spacing for `width` and `total_bars`,
    /// matching Lightweight Charts v5.3.0 `min_bar_spacing`.
    #[must_use]
    pub fn effective_min_bar_spacing(&self, width: f64, total_bars: usize) -> f64 {
        if self.fix_left_edge
            && self.fix_right_edge
            && total_bars > 0
            && width.is_finite()
            && width > 0.0
        {
            return width / (total_bars as f64);
        }
        let floor = if self.enable_conflation { 1e-4 } else { 0.1 };
        self.min_bar_spacing.max(floor)
    }

    /// Returns the effective maximum bar spacing for `width` and `total_bars`,
    /// matching Lightweight Charts v5.3.0 `max_bar_spacing`.
    #[must_use]
    pub fn effective_max_bar_spacing(&self, width: f64, total_bars: usize) -> f64 {
        let min_s = self.effective_min_bar_spacing(width, total_bars);
        if self.max_bar_spacing > 0.0 {
            self.max_bar_spacing.max(min_s)
        } else if width.is_finite() && width > 0.0 {
            (width * 0.5).max(min_s)
        } else {
            500.0_f64.max(min_s)
        }
    }

    /// Clamps `bar_spacing` in place to `[effective_min, effective_max]`.
    pub fn correct_bar_spacing(&mut self, width: f64, total_bars: usize) {
        let min_s = self.effective_min_bar_spacing(width, total_bars);
        let max_s = self.effective_max_bar_spacing(width, total_bars).max(min_s);
        self.bar_spacing = self.bar_spacing.clamp(min_s, max_s);
    }

    /// Computes dynamic `(min_right_offset, max_right_offset)` bounds for
    /// `width` and `total_bars`, matching Lightweight Charts v5.3.0.
    #[must_use]
    pub fn right_offset_bounds(&self, width: f64, total_bars: usize) -> Option<(f64, f64)> {
        if total_bars == 0 || !width.is_finite() || width <= 0.0 {
            return None;
        }
        let base = (total_bars - 1) as f64;
        let visible_slots = width / self.bar_spacing;
        if !visible_slots.is_finite() || visible_slots <= 0.0 {
            return None;
        }
        let min_visible = Self::MIN_VISIBLE_BARS_COUNT
            .min(total_bars as f64)
            .min(visible_slots);
        let bars_est = if self.fix_left_edge {
            visible_slots
        } else {
            min_visible
        };
        let min_ro = -base - 1.0 + bars_est;
        let max_ro = if self.fix_right_edge {
            0.0
        } else {
            visible_slots - min_visible
        };
        (min_ro.is_finite() && max_ro.is_finite()).then_some((min_ro, max_ro))
    }

    /// Clamps `right_offset` in place using Lightweight Charts v5.3.0 `correct_offset`
    /// ordering (applies `min_right_offset`, then `max_right_offset`).
    pub fn correct_offset(&mut self, width: f64, total_bars: usize) {
        if let Some((min_ro, max_ro)) = self.right_offset_bounds(width, total_bars) {
            if self.right_offset < min_ro {
                self.right_offset = min_ro;
            }
            if self.right_offset > max_ro {
                self.right_offset = max_ro;
            }
        } else if self.fix_right_edge && self.right_offset > 0.0 {
            self.right_offset = 0.0;
        }
    }

    /// Returns the continuous visible logical index range `(from, to)` for
    /// `width` and `total_bars`, matching LWC `visible_logical_range`.
    #[must_use]
    pub fn visible_logical_range(&self, width: f64, total_bars: usize) -> Option<(f64, f64)> {
        if total_bars == 0 || !width.is_finite() || width <= 0.0 {
            return None;
        }
        let base = (total_bars - 1) as f64;
        let bars_len = width / self.bar_spacing;
        let right_border = self.right_offset + base;
        let left_border = right_border - bars_len + 1.0;
        (left_border.is_finite() && right_border.is_finite()).then_some((left_border, right_border))
    }

    const VISIBLE_EDGE_EPSILON: f64 = 1e-9;

    /// Returns the integer strict visible index range `(left, right)` matching
    /// LWC `visible_strict_range`.
    #[must_use]
    pub fn visible_strict_range(&self, width: f64, total_bars: usize) -> Option<(i64, i64)> {
        let (from, to) = self.visible_logical_range(width, total_bars)?;
        Some((
            (from + Self::VISIBLE_EDGE_EPSILON).floor() as i64,
            (to - Self::VISIBLE_EDGE_EPSILON).ceil() as i64,
        ))
    }

    /// Enforces `fix_left_edge` after data updates when the visible left index
    /// falls below `0`, matching Lightweight Charts v5.3.0 `do_fix_left_edge`.
    pub fn do_fix_left_edge(&mut self, width: f64, total_bars: usize) {
        if !self.fix_left_edge || total_bars == 0 {
            return;
        }
        if let Some((left, _)) = self.visible_strict_range(width, total_bars)
            && left < 0
        {
            self.right_offset = self.right_offset - (left as f64) - 1.0;
            self.correct_offset(width, total_bars);
        }
        self.correct_bar_spacing(width, total_bars);
    }

    /// Updates `bar_spacing` and `right_offset` to fit logical range `[from, to]`
    /// into `width`, matching Lightweight Charts v5.3.0 `set_logical_range`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidBarSpacing`] when `from`/`to`/`width`
    /// are invalid or `to < from`.
    pub fn try_set_logical_range(
        &mut self,
        from: f64,
        to: f64,
        width: f64,
        total_bars: usize,
    ) -> Result<(), TimeScaleError> {
        if !width.is_finite() || width <= 0.0 || !from.is_finite() || !to.is_finite() || to < from {
            return Err(TimeScaleError::InvalidBarSpacing { value: to - from });
        }
        if total_bars == 0 {
            return Ok(());
        }
        // Lightweight Charts `LogicalRange::count()` is inclusive: `to - from + 1`.
        let len = (to - from + 1.0).max(1.0);
        let next_spacing = width / len;
        if !next_spacing.is_finite() || next_spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing {
                value: next_spacing,
            });
        }
        let base = (total_bars - 1) as f64;
        self.bar_spacing = next_spacing;
        self.correct_bar_spacing(width, total_bars);
        self.right_offset = to - base;
        self.correct_offset(width, total_bars);
        Ok(())
    }

    /// Applies viewport resize semantics matching Lightweight Charts v5.3.0 `set_width`.
    pub fn handle_resize(
        &mut self,
        old_width: f64,
        new_width: f64,
        total_bars: usize,
        lock_visible_time_range_on_resize: bool,
    ) {
        if !new_width.is_finite() || new_width <= 0.0 {
            return;
        }
        if old_width.is_finite() && (old_width - new_width).abs() < 1e-6 {
            return;
        }
        let prev_range = if old_width.is_finite() && old_width > 0.0 {
            self.visible_logical_range(old_width, total_bars)
        } else {
            None
        };
        if lock_visible_time_range_on_resize && old_width.is_finite() && old_width > 0.0 {
            let scaled = self.bar_spacing * new_width / old_width;
            if scaled.is_finite() && scaled > 0.0 {
                self.bar_spacing = scaled;
            }
        }
        if self.fix_left_edge
            && let Some((prev_from, _)) = prev_range
            && prev_from <= 0.0
        {
            let delta = old_width - new_width;
            let next = self.right_offset - (delta / self.bar_spacing).round();
            if next.is_finite() {
                self.right_offset = next;
            }
        }
        self.correct_bar_spacing(new_width, total_bars);
        self.correct_offset(new_width, total_bars);
    }

    /// Returns the distance between adjacent bar centers in logical pixels.
    #[must_use]
    pub fn bar_spacing(&self) -> f64 {
        self.bar_spacing
    }

    /// Returns the scroll offset in bar slots relative to the right edge.
    #[must_use]
    pub fn right_offset(&self) -> f64 {
        self.right_offset
    }

    /// Updates the distance between adjacent bar centers.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidBarSpacing`] and preserves the previous
    /// value when `bar_spacing` is not finite and strictly positive.
    pub fn try_set_bar_spacing(&mut self, bar_spacing: f64) -> Result<(), TimeScaleError> {
        if !bar_spacing.is_finite() || bar_spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing { value: bar_spacing });
        }
        self.bar_spacing = bar_spacing;
        Ok(())
    }

    /// Updates the scroll offset in bar slots relative to the right edge.
    ///
    /// Positive values add future whitespace to the right; negative values
    /// scroll into history.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidRightOffset`] and preserves the
    /// previous value when `right_offset` is not finite.
    pub fn try_set_right_offset(&mut self, right_offset: f64) -> Result<(), TimeScaleError> {
        if !right_offset.is_finite() {
            return Err(TimeScaleError::InvalidRightOffset {
                value: right_offset,
            });
        }
        self.right_offset = right_offset;
        Ok(())
    }

    /// Multiplies `bar_spacing` by `factor`.
    ///
    /// `factor > 1` zooms in (wider bars), `0 < factor < 1` zooms out. The
    /// previous spacing is preserved on error.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidZoomFactor`] when `factor` is not finite
    /// and strictly positive, or [`TimeScaleError::InvalidBarSpacing`] when the
    /// resulting spacing overflows.
    pub fn try_zoom_by(&mut self, factor: f64) -> Result<(), TimeScaleError> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(TimeScaleError::InvalidZoomFactor { factor });
        }
        let next = self.bar_spacing * factor;
        if !next.is_finite() || next <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing { value: next });
        }
        self.bar_spacing = next;
        Ok(())
    }

    /// Sets `bar_spacing` while keeping the logical bar position under
    /// `anchor_x` fixed, adjusting `right_offset` as needed.
    ///
    /// `plot_left`, `plot_width`, and `total_bars` describe the same viewport
    /// used by [`TimeScale::projection`]. When no projection is available the
    /// spacing is still updated and `right_offset` is left unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`TimeScaleError::InvalidBarSpacing`] when `bar_spacing` is not
    /// finite and strictly positive. The previous state is preserved on error.
    pub fn try_set_bar_spacing_around(
        &mut self,
        anchor_x: f64,
        bar_spacing: f64,
        plot_left: f64,
        plot_width: f64,
        total_bars: usize,
    ) -> Result<(), TimeScaleError> {
        if !bar_spacing.is_finite() || bar_spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing { value: bar_spacing });
        }
        if !anchor_x.is_finite() {
            return Err(TimeScaleError::InvalidAnchor { anchor_x });
        }
        let Some(before) = self.projection(plot_left, plot_width, total_bars) else {
            // No viewport to anchor against (empty store / invalid plot): still
            // apply the requested spacing without touching the offset.
            self.bar_spacing = bar_spacing;
            return Ok(());
        };
        let Some(logical_before) = before.x_to_logical(anchor_x) else {
            return Err(TimeScaleError::InvalidAnchor { anchor_x });
        };
        let mut candidate = self.clone();
        candidate.bar_spacing = bar_spacing;
        let Some(after) = candidate.projection(plot_left, plot_width, total_bars) else {
            return Err(TimeScaleError::InvalidAnchor { anchor_x });
        };
        let Some(logical_after) = after.x_to_logical(anchor_x) else {
            return Err(TimeScaleError::InvalidAnchor { anchor_x });
        };
        let next_offset = self.right_offset + (logical_before - logical_after);
        if !next_offset.is_finite() {
            return Err(TimeScaleError::InvalidRightOffset { value: next_offset });
        }
        candidate.right_offset = next_offset;
        *self = candidate;
        Ok(())
    }

    /// Builds a per-frame horizontal projection for a plot rectangle and bar
    /// count.
    ///
    /// `total_bars` must be non-zero; `plot_width` must be finite and strictly
    /// positive. Returns `None` for invalid inputs or non-finite intermediate
    /// values.
    #[must_use]
    pub fn projection(
        &self,
        plot_left: f64,
        plot_width: f64,
        total_bars: usize,
    ) -> Option<TimeProjection> {
        if total_bars == 0 || !plot_left.is_finite() || !plot_width.is_finite() || plot_width <= 0.0
        {
            return None;
        }
        let plot_right = plot_left + plot_width;
        let last_center_x = plot_right - (self.right_offset + 0.5) * self.bar_spacing;
        let last_index = (total_bars - 1) as f64;
        let x_intercept = last_center_x - last_index * self.bar_spacing;
        let inv_spacing = 1.0 / self.bar_spacing;
        let to_logical_intercept = -x_intercept * inv_spacing;
        if !plot_right.is_finite()
            || !last_center_x.is_finite()
            || !x_intercept.is_finite()
            || !inv_spacing.is_finite()
            || !to_logical_intercept.is_finite()
        {
            return None;
        }
        Some(TimeProjection {
            plot_left,
            plot_width,
            total_bars,
            bar_spacing: self.bar_spacing,
            x_intercept,
            inv_spacing,
            to_logical_intercept,
        })
    }
}

/// Precomputed horizontal mapping for one plot rectangle.
///
/// Construct once per frame/pane with [`TimeScale::projection`] and reuse for
/// every visible bar. Bar coordinates reduce to a single multiply + add
/// (`x = index * bar_spacing + x_intercept`); visible-range calculation is
/// O(1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeProjection {
    plot_left: f64,
    plot_width: f64,
    total_bars: usize,
    bar_spacing: f64,
    x_intercept: f64,
    inv_spacing: f64,
    to_logical_intercept: f64,
}

impl TimeProjection {
    /// Left edge of the plot rectangle.
    #[must_use]
    pub fn plot_left(&self) -> f64 {
        self.plot_left
    }

    /// Width of the plot rectangle.
    #[must_use]
    pub fn plot_width(&self) -> f64 {
        self.plot_width
    }

    /// Number of bars in the store.
    #[must_use]
    pub fn total_bars(&self) -> usize {
        self.total_bars
    }

    /// Distance between adjacent bar centers in logical pixels.
    #[must_use]
    pub fn bar_spacing(&self) -> f64 {
        self.bar_spacing
    }

    /// Maps one stored bar index to its center x coordinate.
    ///
    /// Returns `None` when `index >= total_bars`.
    #[must_use]
    pub fn bar_center_x(&self, index: usize) -> Option<f64> {
        if index >= self.total_bars {
            return None;
        }
        Some((index as f64).mul_add(self.bar_spacing, self.x_intercept))
    }

    /// Maps a continuous logical index (e.g. fractional positions or
    /// whitespace beyond either end) to x.
    ///
    /// Returns `None` for non-finite indices or overflowing results.
    #[must_use]
    pub fn logical_to_x(&self, logical_index: f64) -> Option<f64> {
        if !logical_index.is_finite() {
            return None;
        }
        let x = logical_index.mul_add(self.bar_spacing, self.x_intercept);
        x.is_finite().then_some(x)
    }

    /// Maps an x coordinate to a continuous logical index.
    ///
    /// Returns `None` for non-finite coordinates or overflow.
    #[must_use]
    pub fn x_to_logical(&self, x: f64) -> Option<f64> {
        if !x.is_finite() {
            return None;
        }
        let logical = x.mul_add(self.inv_spacing, self.to_logical_intercept);
        logical.is_finite().then_some(logical)
    }

    /// Returns the stored bar index nearest to `x`, or `None` when the nearest
    /// index falls outside `0..total_bars` or `x` is non-finite.
    #[must_use]
    pub fn x_to_nearest_index(&self, x: f64) -> Option<usize> {
        let logical = self.x_to_logical(x)?;
        let nearest = logical.round();
        if nearest < 0.0 || nearest >= self.total_bars as f64 {
            return None;
        }
        Some(nearest as usize)
    }

    /// Returns the half-open range of stored bar indices whose slots intersect
    /// the plot rectangle.
    ///
    /// An empty range is returned when all bars are scrolled outside the plot.
    #[must_use]
    pub fn visible_range(&self) -> Range<usize> {
        let plot_right = self.plot_left + self.plot_width;
        let Some(left_logical) = self.x_to_logical(self.plot_left) else {
            return 0..0;
        };
        let Some(right_logical) = self.x_to_logical(plot_right) else {
            return 0..0;
        };
        let n = self.total_bars as f64;
        // A bar `i` occupies logical `[i - 0.5, i + 0.5]`. Include every bar
        // whose slot intersects the plot, clamped to stored bars.
        let eps = TimeScale::VISIBLE_EDGE_EPSILON;
        let start = ((left_logical - 0.5 + eps).floor() + 1.0).clamp(0.0, n) as usize;
        let end = (right_logical + 0.5 - eps).ceil().clamp(0.0, n) as usize;
        start..end.max(start)
    }
}

#[cfg(test)]
mod tests {
    use super::{TimeScale, TimeScaleError};

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn validates_initial_configuration() {
        let scale = TimeScale::new(10.0).unwrap();
        assert_eq!(scale.bar_spacing(), 10.0);
        assert_eq!(scale.right_offset(), 0.0);

        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                TimeScale::new(bad),
                Err(TimeScaleError::InvalidBarSpacing { .. })
            ));
        }
    }

    #[test]
    fn setters_reject_invalid_values_and_preserve_old_state() {
        let mut scale = TimeScale::new(10.0).unwrap();
        assert_eq!(
            scale.try_set_bar_spacing(0.0),
            Err(TimeScaleError::InvalidBarSpacing { value: 0.0 })
        );
        assert!(matches!(
            scale.try_set_right_offset(f64::NAN),
            Err(TimeScaleError::InvalidRightOffset { .. })
        ));
        assert!(matches!(
            scale.try_set_right_offset(f64::INFINITY),
            Err(TimeScaleError::InvalidRightOffset { .. })
        ));
        assert_eq!(scale.bar_spacing(), 10.0);
        assert_eq!(scale.right_offset(), 0.0);

        scale.try_set_bar_spacing(12.5).unwrap();
        scale.try_set_right_offset(3.0).unwrap();
        assert_eq!(scale.bar_spacing(), 12.5);
        assert_eq!(scale.right_offset(), 3.0);
        scale.try_set_right_offset(-3.0).unwrap();
        assert_eq!(scale.right_offset(), -3.0);
    }

    #[test]
    fn zoom_applies_factor_and_preserves_state_on_error() {
        let mut scale = TimeScale::new(10.0).unwrap();
        scale.try_zoom_by(2.0).unwrap();
        assert_close(scale.bar_spacing(), 20.0);
        scale.try_zoom_by(0.25).unwrap();
        assert_close(scale.bar_spacing(), 5.0);

        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                scale.try_zoom_by(bad),
                Err(TimeScaleError::InvalidZoomFactor { .. })
            ));
        }
        assert!(matches!(
            scale.try_zoom_by(f64::MAX),
            Err(TimeScaleError::InvalidBarSpacing { .. })
        ));
        assert_close(scale.bar_spacing(), 5.0);
    }

    #[test]
    fn anchored_spacing_keeps_logical_index_at_anchor() {
        let mut scale = TimeScale::new(10.0).unwrap();
        let anchor_x = 320.0;
        let logical_before = scale
            .projection(20.0, 500.0, 100)
            .unwrap()
            .x_to_logical(anchor_x)
            .unwrap();
        scale
            .try_set_bar_spacing_around(anchor_x, 20.0, 20.0, 500.0, 100)
            .unwrap();
        assert_close(scale.bar_spacing(), 20.0);
        let logical_after = scale
            .projection(20.0, 500.0, 100)
            .unwrap()
            .x_to_logical(anchor_x)
            .unwrap();
        assert_close(logical_after, logical_before);

        let offset_before = scale.right_offset();
        assert_eq!(
            scale.try_set_bar_spacing_around(anchor_x, 0.0, 20.0, 500.0, 100),
            Err(TimeScaleError::InvalidBarSpacing { value: 0.0 })
        );
        assert_close(scale.bar_spacing(), 20.0);
        assert_close(scale.right_offset(), offset_before);
        assert!(matches!(
            scale.try_set_bar_spacing_around(f64::NAN, 15.0, 20.0, 500.0, 100),
            Err(TimeScaleError::InvalidAnchor { anchor_x }) if anchor_x.is_nan()
        ));
        assert_close(scale.bar_spacing(), 20.0);
        assert_close(scale.right_offset(), offset_before);
    }

    #[test]
    fn projection_rejects_invalid_plot_or_empty_store() {
        let scale = TimeScale::new(10.0).unwrap();
        assert!(scale.projection(0.0, 500.0, 0).is_none());
        assert!(scale.projection(0.0, 0.0, 10).is_none());
        assert!(scale.projection(0.0, -1.0, 10).is_none());
        assert!(scale.projection(f64::NAN, 500.0, 10).is_none());
        assert!(scale.projection(0.0, f64::INFINITY, 10).is_none());
    }

    #[test]
    fn anchors_latest_bar_at_right_edge_without_offset() {
        let scale = TimeScale::new(10.0).unwrap();
        let projection = scale.projection(20.0, 500.0, 100).unwrap();
        // Plot right edge is 520; newest bar center sits half a slot inside.
        assert_close(projection.bar_center_x(99).unwrap(), 515.0);
        assert_close(projection.bar_center_x(98).unwrap(), 505.0);
        assert_close(projection.bar_center_x(0).unwrap(), -475.0);
        assert_eq!(projection.bar_center_x(100), None);

        assert_close(projection.logical_to_x(99.0).unwrap(), 515.0);
        assert_close(projection.x_to_logical(515.0).unwrap(), 99.0);
        assert_close(projection.x_to_logical(20.0).unwrap(), 49.5);
    }

    #[test]
    fn visible_range_covers_bars_intersecting_plot() {
        let scale = TimeScale::new(10.0).unwrap();
        let projection = scale.projection(20.0, 500.0, 100).unwrap();
        assert_eq!(projection.visible_range(), 50..100);
        assert_eq!(projection.visible_range().len(), 50);

        let mut shifted = scale.clone();
        shifted.try_set_right_offset(2.0).unwrap();
        let shifted_projection = shifted.projection(20.0, 500.0, 100).unwrap();
        // Two empty slots on the right push two bars out on the left.
        assert_eq!(shifted_projection.visible_range(), 52..100);
    }

    #[test]
    fn visible_range_includes_all_bars_when_they_fit() {
        let scale = TimeScale::new(10.0).unwrap();
        let projection = scale.projection(0.0, 500.0, 3).unwrap();
        assert_eq!(projection.visible_range(), 0..3);
        assert_close(projection.bar_center_x(0).unwrap(), 475.0);
        assert_close(projection.bar_center_x(2).unwrap(), 495.0);
    }

    #[test]
    fn visible_range_is_empty_when_bars_scroll_off_screen() {
        let mut scale = TimeScale::new(100.0).unwrap();
        scale.try_set_right_offset(10.0).unwrap();
        let projection = scale.projection(0.0, 100.0, 3).unwrap();
        assert_eq!(projection.visible_range(), 3..3);
        assert!(projection.visible_range().is_empty());
    }

    #[test]
    fn negative_right_offset_scrolls_into_history() {
        let mut scale = TimeScale::new(10.0).unwrap();
        scale.try_set_right_offset(-10.0).unwrap();
        let projection = scale.projection(0.0, 500.0, 100).unwrap();
        assert_eq!(projection.visible_range(), 40..90);
        assert_eq!(projection.logical_to_x(99.0), Some(595.0));
    }

    #[test]
    fn x_to_nearest_index_handles_hits_and_out_of_range() {
        let scale = TimeScale::new(10.0).unwrap();
        let projection = scale.projection(20.0, 500.0, 100).unwrap();
        assert_eq!(projection.x_to_nearest_index(515.0), Some(99));
        assert_eq!(projection.x_to_nearest_index(510.0), Some(99));
        assert_eq!(projection.x_to_nearest_index(505.0), Some(98));
        assert_eq!(projection.x_to_nearest_index(20.0), Some(50));
        assert_eq!(projection.x_to_nearest_index(-480.0), None);
        assert_eq!(projection.x_to_nearest_index(3100.0), None);
        assert_eq!(projection.x_to_nearest_index(f64::NAN), None);
    }

    #[test]
    fn logical_conversion_rejects_non_finite_inputs() {
        let scale = TimeScale::new(10.0).unwrap();
        let projection = scale.projection(0.0, 500.0, 10).unwrap();
        assert_eq!(projection.logical_to_x(f64::NAN), None);
        assert_eq!(projection.logical_to_x(f64::INFINITY), None);
        assert_eq!(projection.x_to_logical(f64::NAN), None);
        assert_eq!(projection.x_to_logical(f64::INFINITY), None);
    }

    #[test]
    fn error_messages_are_specific() {
        assert_eq!(
            TimeScaleError::InvalidBarSpacing { value: 0.0 }.to_string(),
            "bar spacing must be positive and finite, got 0"
        );
        assert_eq!(
            TimeScaleError::InvalidRightOffset { value: -1.0 }.to_string(),
            "right offset must be finite, got -1"
        );
        assert_eq!(
            TimeScaleError::InvalidZoomFactor { factor: 0.0 }.to_string(),
            "zoom factor must be positive and finite, got 0"
        );
        assert_eq!(
            TimeScaleError::InvalidAnchor { anchor_x: 1.5 }.to_string(),
            "time axis anchor must be finite and projectable, got 1.5"
        );
    }

    #[test]
    fn time_tick_weight_classifies_calendar_and_divisible_boundaries() {
        use super::TimeTickWeight;

        let year_boundary = 1_767_225_600_000_i64; // 2026-01-01 00:00:00.000 UTC
        assert_eq!(
            TimeTickWeight::between(year_boundary - 1, year_boundary, 0),
            Some(TimeTickWeight::Year)
        );
        let month_boundary = 1_764_547_200_000_i64; // 2025-12-01 00:00:00.000 UTC
        assert_eq!(
            TimeTickWeight::between(month_boundary - 1, month_boundary, 0),
            Some(TimeTickWeight::Month)
        );
        let day_boundary = year_boundary + 86_400_000; // 2026-01-02 00:00:00.000 UTC
        assert_eq!(
            TimeTickWeight::between(day_boundary - 1, day_boundary, 0),
            Some(TimeTickWeight::Day)
        );

        let hour = |hour: i64| year_boundary + hour * 3_600_000;
        assert_eq!(
            TimeTickWeight::between(hour(1) - 1, hour(1), 0),
            Some(TimeTickWeight::Hour1)
        );
        assert_eq!(
            TimeTickWeight::between(hour(3) - 1, hour(3), 0),
            Some(TimeTickWeight::Hour3)
        );
        assert_eq!(
            TimeTickWeight::between(hour(6) - 1, hour(6), 0),
            Some(TimeTickWeight::Hour6)
        );
        assert_eq!(
            TimeTickWeight::between(hour(12) - 1, hour(12), 0),
            Some(TimeTickWeight::Hour12)
        );
        assert_eq!(
            TimeTickWeight::between(hour(15) - 1, hour(15), 0),
            Some(TimeTickWeight::Hour3)
        );
        assert_eq!(
            TimeTickWeight::between(hour(18) - 1, hour(18), 0),
            Some(TimeTickWeight::Hour6)
        );

        let minute = |minute: i64| hour(2) + minute * 60_000;
        assert_eq!(
            TimeTickWeight::between(minute(30) - 1, minute(30), 0),
            Some(TimeTickWeight::Minute30)
        );
        assert_eq!(
            TimeTickWeight::between(minute(35) - 1, minute(35), 0),
            Some(TimeTickWeight::Minute5)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) - 1, minute(36), 0),
            Some(TimeTickWeight::Minute1)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 29_999, minute(36) + 30_000, 0),
            Some(TimeTickWeight::Second30)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 14_999, minute(36) + 15_000, 0),
            Some(TimeTickWeight::Second15)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 4_999, minute(36) + 5_000, 0),
            Some(TimeTickWeight::Second5)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 999, minute(36) + 1_000, 0),
            Some(TimeTickWeight::Second)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 499, minute(36) + 500, 0),
            Some(TimeTickWeight::Millisecond500)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 99, minute(36) + 100, 0),
            Some(TimeTickWeight::Millisecond100)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36) + 9, minute(36) + 10, 0),
            Some(TimeTickWeight::Millisecond10)
        );
        assert_eq!(
            TimeTickWeight::between(minute(36), minute(36) + 1, 0),
            Some(TimeTickWeight::Millisecond1)
        );
        assert_eq!(TimeTickWeight::between(minute(36), minute(36), 0), None);
        assert_eq!(TimeTickWeight::between(minute(36) + 1, minute(36), 0), None);

        // 2025-12-31 16:00:00.000 UTC is 2026-01-01 00:00:00.000 at UTC+8.
        let offset = 8 * 3_600;
        let local_year_boundary = year_boundary - 8 * 3_600_000;
        assert_eq!(
            TimeTickWeight::between(local_year_boundary - 1, local_year_boundary, offset),
            Some(TimeTickWeight::Year)
        );
        assert_eq!(
            TimeTickWeight::between(local_year_boundary - 1, local_year_boundary, 0),
            Some(TimeTickWeight::Hour1)
        );
        assert!(TimeTickWeight::Millisecond1 < TimeTickWeight::Millisecond10);
        assert!(TimeTickWeight::Millisecond10 < TimeTickWeight::Millisecond100);
        assert!(TimeTickWeight::Millisecond100 < TimeTickWeight::Millisecond500);
        assert!(TimeTickWeight::Millisecond500 < TimeTickWeight::Second);
        assert!(TimeTickWeight::Second < TimeTickWeight::Second5);
        assert!(TimeTickWeight::Second5 < TimeTickWeight::Second15);
        assert!(TimeTickWeight::Second15 < TimeTickWeight::Second30);
        assert!(TimeTickWeight::Second30 < TimeTickWeight::Minute1);
        assert!(TimeTickWeight::Minute30 < TimeTickWeight::Hour1);
        assert!(TimeTickWeight::Hour12 < TimeTickWeight::Day);
        assert!(TimeTickWeight::Month < TimeTickWeight::Year);
    }

    #[test]
    fn five_and_one_minute_bar_steps_align_to_expected_boundaries() {
        use super::TimeTickWeight;

        let base = 1_767_225_600_000_i64 + 10 * 3_600_000; // 2026-01-01 10:00 UTC
        let five_minute = [base, base + 300_000, base + 600_000, base + 900_000];
        assert_eq!(
            TimeTickWeight::between(five_minute[0], five_minute[1], 0),
            Some(TimeTickWeight::Minute5)
        );
        assert_eq!(
            TimeTickWeight::between(base + 25 * 60_000, base + 30 * 60_000, 0),
            Some(TimeTickWeight::Minute30)
        );
        assert_eq!(
            TimeTickWeight::between(base + 35 * 60_000, base + 40 * 60_000, 0),
            Some(TimeTickWeight::Minute5)
        );
        assert_eq!(
            TimeTickWeight::between(base + 36 * 60_000, base + 37 * 60_000, 0),
            Some(TimeTickWeight::Minute1)
        );
        assert_eq!(
            TimeTickWeight::between(base + 59 * 60_000, base + 60 * 60_000, 0),
            Some(TimeTickWeight::Hour1)
        );
        let day_crossing = 1_767_225_600_000_i64 - 60_000;
        assert_eq!(
            TimeTickWeight::between(day_crossing, 1_767_225_600_000_i64, 0),
            Some(TimeTickWeight::Year)
        );
    }

    #[test]
    fn time_tick_weight_detects_highest_boundary_crossed_across_gaps() {
        use super::TimeTickWeight;

        let day_start = 1_767_225_600_000_i64; // 2026-01-01 00:00:00.000 UTC
        // 11:30 -> 13:00 crosses 12:00.
        assert_eq!(
            TimeTickWeight::between(
                day_start + 11 * 3_600_000 + 30 * 60_000,
                day_start + 13 * 3_600_000,
                0
            ),
            Some(TimeTickWeight::Hour12)
        );
        // 09:25 -> 09:35 crosses 09:30.
        assert_eq!(
            TimeTickWeight::between(
                day_start + 9 * 3_600_000 + 25 * 60_000,
                day_start + 9 * 3_600_000 + 35 * 60_000,
                0
            ),
            Some(TimeTickWeight::Minute30)
        );
    }

    #[test]
    fn civil_time_parts_reports_calendar_fields_and_offset() {
        use super::civil_time_parts;

        let timestamp = 1_767_225_600_000_i64 + 13 * 3_600_000 + 5 * 60_000 + 9_000 + 427; // 2026-01-01 13:05:09.427 UTC
        assert_eq!(civil_time_parts(timestamp, 0), (2026, 1, 1, 13, 5, 9, 427));
        assert_eq!(
            civil_time_parts(1_767_225_600_000_i64 + 18 * 3_600_000, 8 * 3_600),
            (2026, 1, 2, 2, 0, 0, 0)
        );
        assert_eq!(civil_time_parts(0, 0), (1970, 1, 1, 0, 0, 0, 0));
        assert_eq!(civil_time_parts(-1, 0), (1969, 12, 31, 23, 59, 59, 999));
        // Overflow safety at extreme i64 boundaries.
        let min_parts = civil_time_parts(i64::MIN, i64::MIN);
        assert!((1..=12).contains(&min_parts.1) && min_parts.6 < 1_000);
        let max_parts = civil_time_parts(i64::MAX, i64::MAX);
        assert!((1..=12).contains(&max_parts.1) && max_parts.6 < 1_000);
    }

    #[test]
    #[ignore = "performance smoke test; run in release with --ignored --nocapture"]
    fn time_projection_hot_path_performance() {
        use std::hint::black_box;
        use std::time::Instant;

        let scale = TimeScale::new(11.0).unwrap();
        let projection = scale.projection(0.0, 1200.0, 100_000).unwrap();
        let indices: Vec<usize> = (98_000..98_110).collect();

        let mut acc = 0.0;
        for _ in 0..4 {
            for &index in &indices {
                acc += projection.bar_center_x(index).unwrap();
            }
        }

        let iterations = 20_000usize;
        let start = Instant::now();
        for _ in 0..iterations {
            for &index in &indices {
                acc += projection.bar_center_x(black_box(index)).unwrap();
            }
        }
        let elapsed = start.elapsed();
        let ops = (iterations * indices.len()) as f64;
        let ns_per_op = elapsed.as_nanos() as f64 / ops;
        let million_ops_per_sec = ops / elapsed.as_secs_f64() / 1_000_000.0;
        black_box(acc);
        eprintln!(
            "time projection bar_center_x: {ns_per_op:.2} ns/op ({million_ops_per_sec:.1} M ops/s)"
        );
        assert!(
            ns_per_op < 50.0,
            "time projection hot path regressed to {ns_per_op:.2} ns/op"
        );
    }

    #[test]
    fn spacing_and_dynamic_offset_bounds_parity() {
        let mut scale = TimeScale::new(6.0).unwrap();
        assert_eq!(scale.min_bar_spacing(), 0.005);
        assert_eq!(scale.max_bar_spacing(), 0.0);
        assert!(!scale.fix_left_edge());
        assert!(!scale.fix_right_edge());
        assert!(scale.conflation_enabled());

        // Conflation floor: 1e-4 when enabled, 0.1 when disabled.
        scale.try_set_spacing_bounds(0.0005, 0.0).unwrap();
        assert_close(scale.effective_min_bar_spacing(800.0, 100), 0.0005);
        scale.set_conflation_enabled(false);
        assert_close(scale.effective_min_bar_spacing(800.0, 100), 0.1);
        scale.set_conflation_enabled(true);

        // Max spacing: 0 => width * 0.5, width = 0 => 500.0, explicit > 0 => explicit.
        assert_close(scale.effective_max_bar_spacing(800.0, 100), 400.0);
        assert_close(scale.effective_max_bar_spacing(0.0, 100), 500.0);
        scale.try_set_spacing_bounds(0.005, 80.0).unwrap();
        assert_close(scale.effective_max_bar_spacing(800.0, 100), 80.0);
        scale.try_set_spacing_bounds(0.005, 0.0).unwrap();

        // Double edge lock sets min_bar_spacing = width / total_bars.
        scale.set_edge_locking(true, true);
        assert_close(scale.effective_min_bar_spacing(800.0, 100), 8.0);
        scale.correct_bar_spacing(800.0, 100);
        assert_close(scale.bar_spacing(), 8.0);

        // Dynamic right_offset bounds with width = 100, bar_spacing = 10, total = 20 (base = 19).
        scale.set_edge_locking(false, false);
        scale.try_set_bar_spacing(10.0).unwrap();
        let (min_ro, max_ro) = scale.right_offset_bounds(100.0, 20).unwrap();
        assert_close(min_ro, -18.0);
        assert_close(max_ro, 8.0);

        // fix_left_edge pins bar 0 to left edge; fix_right_edge caps max_ro at 0.
        scale.set_edge_locking(true, false);
        let (min_ro, max_ro) = scale.right_offset_bounds(100.0, 20).unwrap();
        assert_close(min_ro, -10.0);
        assert_close(max_ro, 8.0);

        scale.set_edge_locking(false, true);
        let (min_ro, max_ro) = scale.right_offset_bounds(100.0, 20).unwrap();
        assert_close(min_ro, -18.0);
        assert_close(max_ro, 0.0);

        // When total_bars < MIN_VISIBLE_BARS_COUNT (e.g. 1 bar), never panics.
        scale.set_edge_locking(false, false);
        let (min_ro, max_ro) = scale.right_offset_bounds(100.0, 1).unwrap();
        assert_close(min_ro, 0.0);
        assert_close(max_ro, 9.0);
    }

    #[test]
    fn logical_range_and_resize_parity() {
        let mut scale = TimeScale::new(10.0).unwrap();
        // 20 bars, width = 100, spacing = 10, offset = 0 => logical [10, 19].
        let (from, to) = scale.visible_logical_range(100.0, 20).unwrap();
        assert_close(from, 10.0);
        assert_close(to, 19.0);
        assert_eq!(scale.visible_strict_range(100.0, 20), Some((10, 19)));

        // set_logical_range([5, 15]) => inclusive len = 11, spacing = 100/11,
        // right_offset = 15 - 19 = -4 => visible logical range [5, 15].
        scale.try_set_logical_range(5.0, 15.0, 100.0, 20).unwrap();
        assert_close(scale.bar_spacing(), 100.0 / 11.0);
        assert_close(scale.right_offset(), -4.0);
        let (from_after, to_after) = scale.visible_logical_range(100.0, 20).unwrap();
        assert_close(from_after, 5.0);
        assert_close(to_after, 15.0);

        // Resize with lock_visible_time_range_on_resize doubles spacing when width doubles.
        scale.handle_resize(100.0, 200.0, 20, true);
        assert_close(scale.bar_spacing(), 200.0 / 11.0);
        assert_close(scale.right_offset(), -4.0);
        let (from_resized, to_resized) = scale.visible_logical_range(200.0, 20).unwrap();
        assert_close(from_resized, 5.0);
        assert_close(to_resized, 15.0);

        // Resize with fix_left_edge pinned to bar 0 preserves left edge.
        scale.set_edge_locking(true, false);
        scale.try_set_bar_spacing(10.0).unwrap();
        scale.try_set_right_offset(-10.0).unwrap();
        scale.handle_resize(100.0, 150.0, 20, false);
        let (from_after, _) = scale.visible_logical_range(150.0, 20).unwrap();
        assert_close(from_after, 0.0);
    }

    #[test]
    fn visible_ranges_stay_at_two_bars_at_exact_offset_bounds() {
        let total = 50usize;
        let width = 736.0;
        let plot_left = 17.5;
        for spacing in [6.0, 7.3, 11.3, 19.7] {
            let mut scale = TimeScale::new(spacing).unwrap();
            let (min_ro, max_ro) = scale.right_offset_bounds(width, total).unwrap();

            // Leftmost history edge (min_ro): bars 0 and 1 only.
            scale.try_set_right_offset(min_ro).unwrap();
            scale.correct_offset(width, total);
            let proj = scale.projection(plot_left, width, total).unwrap();
            assert_eq!(proj.visible_range(), 0..2, "spacing={spacing} min_ro");
            let strict = scale.visible_strict_range(width, total).unwrap();
            assert_eq!(strict.1.min((total - 1) as i64), 1, "spacing={spacing}");
            assert_eq!(strict.0.max(0), 0, "spacing={spacing}");

            // Rightmost edge (max_ro): bars (total - 2) and (total - 1) only.
            scale.try_set_right_offset(max_ro).unwrap();
            scale.correct_offset(width, total);
            let proj = scale.projection(plot_left, width, total).unwrap();
            assert_eq!(
                proj.visible_range(),
                (total - 2)..total,
                "spacing={spacing} max_ro"
            );
            let strict = scale.visible_strict_range(width, total).unwrap();
            assert_eq!(strict.0.max(0) as usize, total - 2, "spacing={spacing}");
            assert_eq!(
                strict.1.min((total - 1) as i64) as usize,
                total - 1,
                "spacing={spacing}"
            );
        }
    }
}
