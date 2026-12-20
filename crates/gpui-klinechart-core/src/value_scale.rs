//! Value-to-coordinate mapping and scale modes.
//!
//! A [`ValueScale`] owns the visible value range and converts values to
//! vertical plot coordinates (and back). It does not store bars or pixel
//! bounds; callers pass `(top, height)` to each conversion so the same scale
//! can be reused across panes and resized viewports without reconfiguration.
//!
//! For hot loops (painting every visible bar), build a [`ValueProjection`]
//! once per frame/pane with [`ValueScale::projection`]; conversions then use
//! precomputed affine coefficients instead of recomputing transformed bounds
//! or dividing by the value range per bar.

use thiserror::Error;

/// How values are transformed before linear coordinate mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ValueScaleMode {
    /// Value is mapped linearly.
    #[default]
    Linear,
    /// Positive values are mapped logarithmically (`ln(value)`).
    Logarithmic,
    /// Value change is mapped in percentage points relative to [`ValueScale::base`].
    Percentage,
    /// Value is mapped as `value / base * 100`.
    IndexedTo100,
}

/// Errors returned by [`ValueScale`] configuration methods.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[non_exhaustive]
pub enum ValueScaleError {
    /// `min` or `max` is NaN or infinite.
    #[error("value range must be finite")]
    NonFiniteRange,
    /// `min` is greater than or equal to `max`.
    #[error("value range min {min} must be less than max {max}")]
    InvalidRange {
        /// Requested lower bound.
        min: f64,
        /// Requested upper bound.
        max: f64,
    },
    /// Logarithmic scales require strictly positive values.
    #[error("logarithmic scale requires positive values, got {value}")]
    NonPositiveValue {
        /// Invalid value bound.
        value: f64,
    },
    /// Percentage and indexed scales require a positive finite base.
    #[error("percentage and indexed scales require a positive finite base, got {base}")]
    InvalidBase {
        /// Invalid base value.
        base: f64,
    },
    /// The configured range cannot be represented by the selected mode
    /// (for example transformed bounds overflow to infinity).
    #[error("value range cannot be represented by the selected scale mode")]
    TransformOverflow,
}

/// Price range plus coordinate mapping for one vertical axis.
///
/// Internal range boundaries are kept in source value units; scale modes apply
/// a monotonic transform before mapping to plot coordinates. Transformed bounds
/// and affine coefficients are cached on every configuration change, so
/// conversions do not re-run logarithms or divisions for range bounds.
///
/// `top` and `height` are supplied to [`ValueScale::value_to_y`] /
/// [`ValueScale::y_to_value`]. For repeated conversions in a hot loop, create
/// a [`ValueProjection`] once per plot rectangle via [`ValueScale::projection`].
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{ValueScale, ValueScaleMode};
///
/// let scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).expect("valid range");
/// let y = scale.value_to_y(120.0, 10.0, 300.0).expect("finite coordinate");
/// assert!((y - 10.0).abs() < 1e-9);
/// assert!((scale.y_to_value(y, 10.0, 300.0).unwrap() - 120.0).abs() < 1e-9);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ValueScale {
    mode: ValueScaleMode,
    min: f64,
    max: f64,
    base: f64,
    inverted: bool,
    t_min: f64,
    t_max: f64,
    inv_span: f64,
    linear_scale: f64,
    linear_bias: f64,
}

#[derive(Debug, Clone, Copy)]
struct TransformCache {
    t_min: f64,
    t_max: f64,
    inv_span: f64,
    linear_scale: f64,
    linear_bias: f64,
}

impl ValueScale {
    /// Creates a scale with the given mode and visible value range.
    ///
    /// `base` defaults to `1.0`; set it with [`ValueScale::try_set_base`] for
    /// percentage / indexed modes.
    ///
    /// # Errors
    ///
    /// Returns [`ValueScaleError`] when the range is non-finite, not
    /// increasing, non-positive for logarithmic mode, or overflows the selected
    /// mode's transform.
    pub fn new(mode: ValueScaleMode, min: f64, max: f64) -> Result<Self, ValueScaleError> {
        validate_range(mode, min, max)?;
        let base = 1.0;
        let cache = transform_cache(mode, base, min, max)?;
        Ok(Self {
            mode,
            min,
            max,
            base,
            inverted: false,
            t_min: cache.t_min,
            t_max: cache.t_max,
            inv_span: cache.inv_span,
            linear_scale: cache.linear_scale,
            linear_bias: cache.linear_bias,
        })
    }

    /// Returns the scale mode.
    #[must_use]
    pub fn mode(&self) -> ValueScaleMode {
        self.mode
    }

    /// Switches the scale mode while preserving the raw value bounds.
    ///
    /// # Errors
    ///
    /// Returns [`ValueScaleError`] when the current range cannot be represented
    /// in the requested mode; the previous mode and cached transform are
    /// preserved.
    pub fn try_set_mode(&mut self, mode: ValueScaleMode) -> Result<(), ValueScaleError> {
        if self.mode == mode {
            return Ok(());
        }
        validate_range(mode, self.min, self.max)?;
        let cache = transform_cache(mode, self.base, self.min, self.max)?;
        self.mode = mode;
        self.apply_transform_cache(cache);
        Ok(())
    }

    /// Computes a new range by scaling `snapshot_min..snapshot_max` around its
    /// center by `factor`, in the scale's transformed coordinate space.
    ///
    /// Used by value-axis wheel zoom and drag scaling without mutating the
    /// scale so the caller can validate or apply the result atomically.
    #[must_use]
    pub fn scaled_range_around_center(
        &self,
        snapshot_min: f64,
        snapshot_max: f64,
        factor: f64,
    ) -> Option<(f64, f64)> {
        if !factor.is_finite()
            || factor <= 0.0
            || !snapshot_min.is_finite()
            || !snapshot_max.is_finite()
            || snapshot_max <= snapshot_min
        {
            return None;
        }
        match self.mode {
            ValueScaleMode::Logarithmic => {
                let log_min = snapshot_min.ln();
                let log_max = snapshot_max.ln();
                if !log_min.is_finite() || !log_max.is_finite() {
                    return None;
                }
                let center = 0.5 * (log_min + log_max);
                let half = ((log_max - log_min) * 0.5 * factor).clamp(1e-4, 6.0);
                let min = (center - half).exp();
                let max = (center + half).exp();
                (min.is_finite() && max.is_finite() && max > min).then_some((min, max))
            }
            ValueScaleMode::Linear | ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100 => {
                let center = 0.5 * (snapshot_min + snapshot_max);
                let half = (snapshot_max - snapshot_min) * 0.5;
                let max_half = (center.abs() * 50.0).max(1e12);
                let min_half = (center.abs() * 1e-6).max(1e-9);
                let next_half = (half * factor).clamp(min_half, max_half);
                let min = center - next_half;
                let max = center + next_half;
                (min.is_finite() && max.is_finite() && max > min).then_some((min, max))
            }
        }
    }

    /// Computes a new range by vertically panning `snapshot_min..snapshot_max`
    /// by `delta_y` logical pixels over a plot of `plot_height`.
    ///
    /// Used when dragging a pane whose scale is manually configured.
    #[must_use]
    pub fn panned_range_by_pixels(
        &self,
        snapshot_min: f64,
        snapshot_max: f64,
        delta_y: f64,
        plot_height: f64,
    ) -> Option<(f64, f64)> {
        if !delta_y.is_finite()
            || !plot_height.is_finite()
            || plot_height <= 0.0
            || !snapshot_min.is_finite()
            || !snapshot_max.is_finite()
            || snapshot_max <= snapshot_min
        {
            return None;
        }
        let pixels = (plot_height - 1.0).max(1.0);
        let signed_delta = if self.inverted { -delta_y } else { delta_y };
        match self.mode {
            ValueScaleMode::Logarithmic => {
                let log_min = snapshot_min.ln();
                let log_max = snapshot_max.ln();
                if !log_min.is_finite() || !log_max.is_finite() {
                    return None;
                }
                let shift = signed_delta * (log_max - log_min) / pixels;
                let min = (log_min + shift).exp();
                let max = (log_max + shift).exp();
                (min.is_finite() && max.is_finite() && max > min).then_some((min, max))
            }
            ValueScaleMode::Linear | ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100 => {
                let shift = signed_delta * (snapshot_max - snapshot_min) / pixels;
                let min = snapshot_min + shift;
                let max = snapshot_max + shift;
                (min.is_finite() && max.is_finite() && max > min).then_some((min, max))
            }
        }
    }

    /// Returns the lower value bound.
    #[must_use]
    pub fn min(&self) -> f64 {
        self.min
    }

    /// Returns the upper value bound.
    #[must_use]
    pub fn max(&self) -> f64 {
        self.max
    }

    /// Returns the reference base used by percentage and indexed modes.
    #[must_use]
    pub fn base(&self) -> f64 {
        self.base
    }

    /// Returns `true` when smaller values map toward the top edge of the plot.
    #[must_use]
    pub fn is_inverted(&self) -> bool {
        self.inverted
    }

    /// Inverts (or restores) the vertical coordinate direction.
    pub fn set_inverted(&mut self, inverted: bool) {
        self.inverted = inverted;
    }

    /// Updates the visible value range.
    ///
    /// # Errors
    ///
    /// Returns [`ValueScaleError`] on the same conditions as
    /// [`ValueScale::new`]; the previous range is preserved on error.
    pub fn try_set_range(&mut self, min: f64, max: f64) -> Result<(), ValueScaleError> {
        validate_range(self.mode, min, max)?;
        let cache = transform_cache(self.mode, self.base, min, max)?;
        self.min = min;
        self.max = max;
        self.apply_transform_cache(cache);
        Ok(())
    }

    /// Updates the reference base used by percentage and indexed modes.
    ///
    /// # Errors
    ///
    /// Returns [`ValueScaleError::InvalidBase`] when `base` is not finite and
    /// strictly positive, or [`ValueScaleError::TransformOverflow`] when the
    /// current range cannot be transformed with `base`; the previous base and
    /// cached transform are preserved on error.
    pub fn try_set_base(&mut self, base: f64) -> Result<(), ValueScaleError> {
        if !base.is_finite() || base <= 0.0 {
            return Err(ValueScaleError::InvalidBase { base });
        }
        let cache = transform_cache(self.mode, base, self.min, self.max)?;
        self.base = base;
        self.apply_transform_cache(cache);
        Ok(())
    }

    fn apply_transform_cache(&mut self, cache: TransformCache) {
        self.t_min = cache.t_min;
        self.t_max = cache.t_max;
        self.inv_span = cache.inv_span;
        self.linear_scale = cache.linear_scale;
        self.linear_bias = cache.linear_bias;
    }

    /// Creates a prevalidated projection for a plot rectangle starting at
    /// `top` with `height`.
    ///
    /// Returns `None` when the rectangle is non-finite or has non-positive
    /// height, or when the precomputed coefficients overflow.
    #[must_use]
    pub fn projection(&self, top: f64, height: f64) -> Option<ValueProjection> {
        if !top.is_finite() || !height.is_finite() || height <= 0.0 {
            return None;
        }
        let raw_scale = height * self.inv_span;
        if !raw_scale.is_finite() || raw_scale <= 0.0 {
            return None;
        }
        let (ref_t, signed_scale) = if self.inverted {
            (self.t_min, -raw_scale)
        } else {
            (self.t_max, raw_scale)
        };
        if !signed_scale.is_finite() || signed_scale == 0.0 {
            return None;
        }
        let y_slope = -self.linear_scale * signed_scale;
        let y_intercept = if self.mode == ValueScaleMode::Linear && self.min == 0.0 {
            if self.inverted { top } else { top + height }
        } else {
            (ref_t - self.linear_bias).mul_add(signed_scale, top)
        };
        if !y_slope.is_finite() || y_slope == 0.0 || !y_intercept.is_finite() {
            return None;
        }
        let inv_y_slope = 1.0 / y_slope;
        let y_to_value_intercept = -y_intercept * inv_y_slope;
        let inv_scale = 1.0 / signed_scale;
        if !inv_y_slope.is_finite() || !y_to_value_intercept.is_finite() || !inv_scale.is_finite() {
            return None;
        }
        Some(ValueProjection {
            mode: self.mode,
            inverted: self.inverted,
            top,
            scale: signed_scale,
            inv_scale,
            ref_t,
            y_slope,
            y_intercept,
            inv_y_slope,
            y_to_value_intercept,
        })
    }

    /// Maps `value` to a vertical coordinate inside a plot rectangle starting
    /// at `top` with `height`.
    ///
    /// Out-of-range finite values still map linearly (possibly outside the
    /// rectangle); non-finite values, invalid plots, or non-positive values on
    /// a logarithmic scale return `None`.
    ///
    /// For repeated conversions with the same plot rectangle, prefer
    /// [`ValueScale::projection`] once and call
    /// [`ValueProjection::value_to_y`] per value.
    #[must_use]
    pub fn value_to_y(&self, value: f64, top: f64, height: f64) -> Option<f64> {
        self.projection(top, height)?.value_to_y(value)
    }

    /// Maps a vertical coordinate inside a plot rectangle starting at `top`
    /// with `height` back to a value.
    ///
    /// Returns `None` for non-finite coordinates, invalid plots, or overflow.
    #[must_use]
    pub fn y_to_value(&self, y: f64, top: f64, height: f64) -> Option<f64> {
        self.projection(top, height)?.y_to_value(y)
    }

    /// Generates a sorted ascending list of human-friendly tick values within
    /// `[min, max]` for a plot rectangle of `height` logical pixels.
    ///
    /// Matches Lightweight Charts v5.3.0 `PriceTickSpanCalculator` / `PriceTickMarkBuilder`
    /// (ported from TradingView Lightweight Charts): selects the finest step
    /// across the three integral divider cycles (`[2, 2.5, 2]`,
    /// `[2, 2, 2.5]`, `[2.5, 2, 2]`) that keeps adjacent labels at least
    /// `min_mark_height` pixels apart, respects `min_move` (non-positive or
    /// non-finite values fall back to `0.01`), and omits ticks within
    /// `edge_margin` pixels of the top or bottom edge.
    ///
    /// Returns an empty vector when `height <= 0`, `min_mark_height <= 0`,
    /// `edge_margin < 0`, or any parameter is non-finite.
    #[must_use]
    pub fn ticks(
        &self,
        height: f64,
        min_mark_height: f64,
        min_move: f64,
        edge_margin: f64,
    ) -> Vec<f64> {
        self.ticks_with_edge_margins(height, min_mark_height, min_move, edge_margin, edge_margin)
    }

    /// Generates tick values into caller-owned `out` with independent top and
    /// bottom edge margins in pixels (for example `bottom_edge_margin = 0.0`
    /// when a non-negative pane already reserves its own bottom inset so `0.0`
    /// remains visible), reusing `out`'s allocation.
    ///
    /// `out` is cleared unconditionally before populating and remains empty
    /// when `height <= 0`, `min_mark_height <= 0`, either margin is negative,
    /// or any parameter is non-finite.
    pub fn ticks_with_edge_margins_into(
        &self,
        height: f64,
        min_mark_height: f64,
        min_move: f64,
        top_edge_margin: f64,
        bottom_edge_margin: f64,
        out: &mut Vec<f64>,
    ) {
        out.clear();
        if !height.is_finite()
            || height <= 0.0
            || !min_mark_height.is_finite()
            || min_mark_height <= 0.0
            || !top_edge_margin.is_finite()
            || top_edge_margin < 0.0
            || !bottom_edge_margin.is_finite()
            || bottom_edge_margin < 0.0
        {
            return;
        }
        let Some(projection) = self.projection(0.0, height) else {
            return;
        };
        let min_coord = top_edge_margin;
        let max_coord = height - bottom_edge_margin;
        if min_coord > max_coord {
            return;
        }

        let (low, high) = self.tick_domain_bounds();
        if !low.is_finite() || !high.is_finite() || high <= low {
            return;
        }

        let eff_min_move = sanitize_min_move(min_move);
        let base = base_from_min_move(eff_min_move);
        let (frac_buf, frac_len) = fractional_dividers_for_base(base);
        let fractional_dividers = &frac_buf[..frac_len];
        let height_clamped = height.max(1.0);

        let mut span = compute_tick_span(
            high,
            low,
            (high - low) * min_mark_height / height_clamped,
            eff_min_move,
            base,
            fractional_dividers,
        );
        if !span.is_finite() || span <= 0.0 {
            return;
        }

        let mut modulo = high % span;
        if modulo < 0.0 {
            modulo += span;
        }
        let mut logical = high - modulo;
        let mut prev_coord: Option<f64> = None;
        let est_cap = ((height / min_mark_height).ceil() as usize + 2).min(64);
        out.reserve(est_cap);
        let mut guard = 0usize;

        while logical >= low - span * 1e-6 && guard < MAX_TICK_ITERATIONS {
            guard += 1;
            if self.mode == ValueScaleMode::Logarithmic && logical <= 0.0 {
                break;
            }
            let value = if self.mode == ValueScaleMode::Logarithmic {
                Some(logical)
            } else {
                self.inverse_transformed(logical)
            };
            if let Some(mut value) = value {
                let value_span = self.logical_span_to_value_step(span);
                if value.abs() < value_span * 1e-12 {
                    value = 0.0;
                }
                if let Some(coord) = projection.value_to_y(value) {
                    let fits_prev =
                        prev_coord.is_none_or(|pc| (coord - pc).abs() >= min_mark_height);
                    if fits_prev && coord >= min_coord && coord <= max_coord {
                        out.push(value);
                        prev_coord = Some(coord);
                        if self.mode == ValueScaleMode::Logarithmic && logical > low {
                            let next_span = compute_tick_span(
                                logical,
                                low,
                                (logical - low) * min_mark_height / height_clamped,
                                eff_min_move,
                                base,
                                fractional_dividers,
                            );
                            if next_span.is_finite() && next_span > 0.0 {
                                span = next_span;
                            }
                        }
                    }
                }
            }
            let next_logical = logical - span;
            if !next_logical.is_finite() || next_logical >= logical {
                break;
            }
            logical = next_logical;
        }

        out.reverse();
    }

    /// Generates tick values with independent top and bottom edge margins in
    /// pixels (see [`Self::ticks_with_edge_margins_into`] to reuse a caller
    /// buffer).
    #[must_use]
    pub fn ticks_with_edge_margins(
        &self,
        height: f64,
        min_mark_height: f64,
        min_move: f64,
        top_edge_margin: f64,
        bottom_edge_margin: f64,
    ) -> Vec<f64> {
        let mut ticks = Vec::new();
        self.ticks_with_edge_margins_into(
            height,
            min_mark_height,
            min_move,
            top_edge_margin,
            bottom_edge_margin,
            &mut ticks,
        );
        ticks
    }

    /// Returns the nominal tick step in raw value units for `height`,
    /// `min_mark_height`, and `min_move` without allocating a tick list.
    #[must_use]
    pub fn tick_step(&self, height: f64, min_mark_height: f64, min_move: f64) -> f64 {
        if !height.is_finite()
            || height <= 0.0
            || !min_mark_height.is_finite()
            || min_mark_height <= 0.0
        {
            return 0.01;
        }
        let (low, high) = self.tick_domain_bounds();
        if !low.is_finite() || !high.is_finite() || high <= low {
            return 0.01;
        }
        let eff_min_move = sanitize_min_move(min_move);
        let base = base_from_min_move(eff_min_move);
        let (frac_buf, frac_len) = fractional_dividers_for_base(base);
        let fractional_dividers = &frac_buf[..frac_len];
        let height_clamped = height.max(1.0);
        let span = compute_tick_span(
            high,
            low,
            (high - low) * min_mark_height / height_clamped,
            eff_min_move,
            base,
            fractional_dividers,
        );
        let step = self.logical_span_to_value_step(span);
        if step.is_finite() && step > 0.0 {
            step
        } else {
            0.01
        }
    }

    fn tick_domain_bounds(&self) -> (f64, f64) {
        if self.mode == ValueScaleMode::Logarithmic {
            (self.min, self.max)
        } else {
            (self.t_min, self.t_max)
        }
    }

    fn logical_span_to_value_step(&self, span: f64) -> f64 {
        if self.mode == ValueScaleMode::Logarithmic {
            span
        } else if self.linear_scale.is_finite() && self.linear_scale > 0.0 {
            span / self.linear_scale
        } else {
            span
        }
    }

    fn inverse_transformed(&self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        let raw = match self.mode {
            ValueScaleMode::Linear | ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100 => {
                (value - self.linear_bias) / self.linear_scale
            }
            ValueScaleMode::Logarithmic => value.exp(),
        };
        raw.is_finite().then_some(raw)
    }
}

/// Precomputed value-to-coordinate transform for one plot rectangle.
///
/// Construct once per frame/pane with [`ValueScale::projection`] and reuse for
/// every visible bar. For [`ValueScaleMode::Linear`],
/// [`ValueScaleMode::Percentage`], and [`ValueScaleMode::IndexedTo100`],
/// [`ValueProjection::value_to_y`] and [`ValueProjection::y_to_value`] each
/// execute a single fused multiply-add (plus finite checks).
/// [`ValueScaleMode::Logarithmic`] adds one `ln` / `exp` per call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueProjection {
    mode: ValueScaleMode,
    inverted: bool,
    top: f64,
    scale: f64,
    inv_scale: f64,
    ref_t: f64,
    y_slope: f64,
    y_intercept: f64,
    inv_y_slope: f64,
    y_to_value_intercept: f64,
}

impl ValueProjection {
    /// Returns `true` when smaller values map toward the top edge of the plot.
    #[must_use]
    pub fn is_inverted(&self) -> bool {
        self.inverted
    }

    /// Maps one value to its vertical coordinate.
    ///
    /// Returns `None` for non-finite values or non-positive values on a
    /// logarithmic scale.
    #[must_use]
    pub fn value_to_y(&self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        let y = if self.mode == ValueScaleMode::Logarithmic {
            if value <= 0.0 {
                return None;
            }
            (self.ref_t - value.ln()).mul_add(self.scale, self.top)
        } else {
            value.mul_add(self.y_slope, self.y_intercept)
        };
        y.is_finite().then_some(y)
    }

    /// Maps one vertical coordinate back to a value.
    ///
    /// Returns `None` for non-finite coordinates or overflow.
    #[must_use]
    pub fn y_to_value(&self, y: f64) -> Option<f64> {
        if !y.is_finite() {
            return None;
        }
        let value = if self.mode == ValueScaleMode::Logarithmic {
            (y - self.top).mul_add(-self.inv_scale, self.ref_t).exp()
        } else {
            y.mul_add(self.inv_y_slope, self.y_to_value_intercept)
        };
        value.is_finite().then_some(value)
    }
}

fn validate_range(mode: ValueScaleMode, min: f64, max: f64) -> Result<(), ValueScaleError> {
    if !min.is_finite() || !max.is_finite() {
        return Err(ValueScaleError::NonFiniteRange);
    }
    if min >= max {
        return Err(ValueScaleError::InvalidRange { min, max });
    }
    if mode == ValueScaleMode::Logarithmic && min <= 0.0 {
        return Err(ValueScaleError::NonPositiveValue { value: min });
    }
    Ok(())
}

fn transform_cache(
    mode: ValueScaleMode,
    base: f64,
    min: f64,
    max: f64,
) -> Result<TransformCache, ValueScaleError> {
    let (linear_scale, linear_bias) = match mode {
        ValueScaleMode::Percentage => (100.0 / base, -100.0),
        ValueScaleMode::IndexedTo100 => (100.0 / base, 0.0),
        ValueScaleMode::Linear | ValueScaleMode::Logarithmic => (1.0, 0.0),
    };
    let (t_min, t_max) = if mode == ValueScaleMode::Logarithmic {
        (min.ln(), max.ln())
    } else {
        (
            min.mul_add(linear_scale, linear_bias),
            max.mul_add(linear_scale, linear_bias),
        )
    };
    let span = t_max - t_min;
    let inv_span = 1.0 / span;
    if !linear_scale.is_finite()
        || !linear_bias.is_finite()
        || !t_min.is_finite()
        || !t_max.is_finite()
        || !span.is_finite()
        || span <= 0.0
        || !inv_span.is_finite()
        || inv_span <= 0.0
    {
        return Err(ValueScaleError::TransformOverflow);
    }
    Ok(TransformCache {
        t_min,
        t_max,
        inv_span,
        linear_scale,
        linear_bias,
    })
}

const TICK_SPAN_EPSILON: f64 = 1e-14;
const MAX_TICK_ITERATIONS: usize = 512;

#[inline]
fn greater_or_equal(x1: f64, x2: f64, eps: f64) -> bool {
    (x2 - x1) <= eps
}

#[inline]
fn approx_equal(x1: f64, x2: f64, eps: f64) -> bool {
    (x1 - x2).abs() < eps
}

fn is_base_decimal(mut value: i64) -> bool {
    if value < 0 {
        return false;
    }
    if value == 0 {
        return true;
    }
    while value > 1 {
        if value % 10 != 0 {
            return false;
        }
        value /= 10;
    }
    true
}

fn sanitize_min_move(min_move: f64) -> f64 {
    if min_move.is_finite() && min_move > 0.0 {
        min_move
    } else {
        0.01
    }
}

fn base_from_min_move(min_move: f64) -> i64 {
    if min_move > 0.0 && min_move < 1.0 {
        (1.0 / min_move).round().clamp(1.0, 1_000_000_000.0) as i64
    } else {
        1
    }
}

const INTEGRAL_DIVIDER_CYCLES: [[f64; 3]; 3] = [[2.0, 2.5, 2.0], [2.0, 2.0, 2.5], [2.5, 2.0, 2.0]];

fn fractional_dividers_for_base(base: i64) -> ([f64; 64], usize) {
    let mut dividers = [0.0; 64];
    let mut len = 0usize;
    if is_base_decimal(base) {
        dividers[0] = 2.0;
        dividers[1] = 2.5;
        dividers[2] = 2.0;
        len = 3;
    } else {
        let mut rest = base.max(1);
        while rest != 1 && len < 62 {
            if rest % 2 == 0 {
                dividers[len] = 2.0;
                len += 1;
                rest /= 2;
            } else if rest % 5 == 0 {
                dividers[len] = 2.0;
                dividers[len + 1] = 2.5;
                len += 2;
                rest /= 5;
            } else {
                break;
            }
        }
    }
    (dividers, len)
}

fn tick_span_for_cycle(
    high: f64,
    low: f64,
    max_tick_span: f64,
    base: i64,
    integral_dividers: [f64; 3],
    fractional_dividers: &[f64],
) -> f64 {
    let min_movement = 1.0 / (base as f64);
    let diff = (high - low).max(1e-15);
    let exp = diff.log10().ceil().clamp(0.0, 308.0);
    let mut span = 10.0_f64.powf(exp);
    let mut index = 0usize;
    let mut c = integral_dividers[0];

    loop {
        let larger_min = greater_or_equal(span, min_movement, TICK_SPAN_EPSILON)
            && span > min_movement + TICK_SPAN_EPSILON;
        let larger_max = greater_or_equal(span, max_tick_span * c, TICK_SPAN_EPSILON);
        let larger_one = greater_or_equal(span, 1.0, TICK_SPAN_EPSILON);
        if !(larger_min && larger_max && larger_one) {
            break;
        }
        let next = span / c;
        if !next.is_finite() || next <= 0.0 || next >= span {
            break;
        }
        span = next;
        index += 1;
        c = integral_dividers[index % integral_dividers.len()];
    }

    if span <= min_movement + TICK_SPAN_EPSILON {
        span = min_movement;
    }
    span = span.max(1.0);

    if !fractional_dividers.is_empty() && approx_equal(span, 1.0, TICK_SPAN_EPSILON) {
        index = 0;
        c = fractional_dividers[0];
        while greater_or_equal(span, max_tick_span * c, TICK_SPAN_EPSILON)
            && span > min_movement + TICK_SPAN_EPSILON
        {
            let next = span / c;
            if !next.is_finite() || next <= 0.0 || next >= span {
                break;
            }
            span = next;
            index += 1;
            c = fractional_dividers[index % fractional_dividers.len()];
        }
    }
    span.max(1e-12)
}

fn compute_tick_span(
    high: f64,
    low: f64,
    max_tick_span: f64,
    min_move: f64,
    base: i64,
    fractional_dividers: &[f64],
) -> f64 {
    if !max_tick_span.is_finite() || max_tick_span <= 0.0 {
        return 0.0;
    }
    let mut span = f64::INFINITY;
    for integral_dividers in INTEGRAL_DIVIDER_CYCLES {
        span = span.min(tick_span_for_cycle(
            high,
            low,
            max_tick_span,
            base,
            integral_dividers,
            fractional_dividers,
        ));
    }
    if min_move > 1.0 {
        span = (span / min_move).ceil().max(1.0) * min_move;
    }
    span.max(1e-12)
}

#[cfg(test)]
mod tests {
    use super::{ValueScale, ValueScaleError, ValueScaleMode};

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-7,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn linear_maps_prices_to_plot_coordinates_and_back() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
        assert_eq!(scale.mode(), ValueScaleMode::Linear);
        assert_eq!(scale.min(), 90.0);
        assert_eq!(scale.max(), 120.0);
        assert_eq!(scale.base(), 1.0);

        let top = 100.0;
        let height = 300.0;
        assert_close(scale.value_to_y(120.0, top, height).unwrap(), 100.0);
        assert_close(scale.value_to_y(90.0, top, height).unwrap(), 400.0);
        assert_close(scale.value_to_y(105.0, top, height).unwrap(), 250.0);

        for price in [90.0, 97.5, 105.0, 111.1, 120.0] {
            let y = scale.value_to_y(price, top, height).unwrap();
            assert_close(scale.y_to_value(y, top, height).unwrap(), price);
        }
        // Out-of-range finite prices still map outside the plot.
        assert_close(scale.value_to_y(150.0, top, height).unwrap(), -200.0);
    }

    #[test]
    fn rejects_invalid_ranges_and_preserves_old_state() {
        assert_eq!(
            ValueScale::new(ValueScaleMode::Linear, f64::NAN, 10.0).unwrap_err(),
            ValueScaleError::NonFiniteRange
        );
        assert_eq!(
            ValueScale::new(ValueScaleMode::Linear, 10.0, f64::INFINITY).unwrap_err(),
            ValueScaleError::NonFiniteRange
        );
        assert_eq!(
            ValueScale::new(ValueScaleMode::Linear, 10.0, 10.0).unwrap_err(),
            ValueScaleError::InvalidRange {
                min: 10.0,
                max: 10.0,
            }
        );
        assert_eq!(
            ValueScale::new(ValueScaleMode::Logarithmic, 0.0, 10.0).unwrap_err(),
            ValueScaleError::NonPositiveValue { value: 0.0 }
        );

        let mut scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
        assert_eq!(
            scale.try_set_range(120.0, 90.0),
            Err(ValueScaleError::InvalidRange {
                min: 120.0,
                max: 90.0,
            })
        );
        assert_eq!(scale.min(), 90.0);
        assert_eq!(scale.max(), 120.0);
        scale.try_set_range(80.0, 130.0).unwrap();
        assert_eq!(scale.min(), 80.0);
        assert_eq!(scale.max(), 130.0);
    }

    #[test]
    fn logarithmic_scale_maps_multiplicative_midpoint() {
        let scale = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 1000.0).unwrap();
        let top = 20.0;
        let height = 400.0;
        assert_close(scale.value_to_y(10.0, top, height).unwrap(), top + height);
        assert_close(scale.value_to_y(1000.0, top, height).unwrap(), top);
        // 100 is the geometric midpoint between 10 and 1000.
        assert_close(
            scale.value_to_y(100.0, top, height).unwrap(),
            top + height * 0.5,
        );

        for price in [10.0, 31.6, 100.0, 316.2, 1000.0] {
            let y = scale.value_to_y(price, top, height).unwrap();
            assert_close(scale.y_to_value(y, top, height).unwrap(), price);
        }
        assert_eq!(scale.value_to_y(0.0, top, height), None);
        assert_eq!(scale.value_to_y(-5.0, top, height), None);
    }

    #[test]
    fn percentage_scale_uses_base_reference() {
        let mut scale = ValueScale::new(ValueScaleMode::Percentage, 80.0, 120.0).unwrap();
        assert_eq!(scale.base(), 1.0);
        scale.try_set_base(100.0).unwrap();
        assert_eq!(scale.base(), 100.0);

        let top = 0.0;
        let height = 400.0;
        // Range is -20%..+20%; +10% sits 25% down from the top.
        assert_close(scale.value_to_y(120.0, top, height).unwrap(), 0.0);
        assert_close(scale.value_to_y(80.0, top, height).unwrap(), 400.0);
        assert_close(scale.value_to_y(110.0, top, height).unwrap(), 100.0);
        assert_close(scale.y_to_value(100.0, top, height).unwrap(), 110.0);
        assert_close(
            scale
                .y_to_value(scale.value_to_y(92.5, top, height).unwrap(), top, height)
                .unwrap(),
            92.5,
        );
    }

    #[test]
    fn indexed_scale_maps_price_ratio_times_100() {
        let mut scale = ValueScale::new(ValueScaleMode::IndexedTo100, 50.0, 150.0).unwrap();
        scale.try_set_base(100.0).unwrap();

        let top = 10.0;
        let height = 200.0;
        // Transformed range is 50..150.
        assert_close(scale.value_to_y(150.0, top, height).unwrap(), top);
        assert_close(scale.value_to_y(50.0, top, height).unwrap(), top + height);
        assert_close(
            scale.value_to_y(100.0, top, height).unwrap(),
            top + height * 0.5,
        );
        assert_close(scale.y_to_value(110.0, top, height).unwrap(), 100.0);
    }

    #[test]
    fn rejects_invalid_bases() {
        let mut scale = ValueScale::new(ValueScaleMode::Percentage, 90.0, 110.0).unwrap();
        for bad in [0.0, -1.0, f64::INFINITY] {
            assert_eq!(
                scale.try_set_base(bad),
                Err(ValueScaleError::InvalidBase { base: bad })
            );
        }
        assert!(matches!(
            scale.try_set_base(f64::NAN),
            Err(ValueScaleError::InvalidBase { base }) if base.is_nan()
        ));
        assert_eq!(scale.base(), 1.0);
    }

    #[test]
    fn coordinate_helpers_reject_non_finite_inputs() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        assert_eq!(scale.value_to_y(f64::NAN, 0.0, 100.0), None);
        assert_eq!(scale.value_to_y(50.0, 0.0, 0.0), None);
        assert_eq!(scale.value_to_y(50.0, 0.0, f64::NAN), None);
        assert_eq!(scale.y_to_value(f64::NAN, 0.0, 100.0), None);
        assert_eq!(scale.y_to_value(50.0, 0.0, -1.0), None);
        assert_eq!(scale.y_to_value(50.0, f64::INFINITY, 100.0), None);
    }

    #[test]
    fn ticks_for_linear_range_scale_with_height_and_lwc_dividers() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 98.3, 104.7).unwrap();
        // At 300px with 36px mark height, LWC picks step 1.0 (6 ticks) instead
        // of jumping to 2.0 (only 3 ticks).
        let ticks_300 = scale.ticks(300.0, 36.0, 0.01, 0.0);
        assert_eq!(ticks_300, vec![99.0, 100.0, 101.0, 102.0, 103.0, 104.0]);

        // At 600px, density doubles cleanly to step 0.5.
        let ticks_600 = scale.ticks(600.0, 36.0, 0.01, 0.0);
        assert!(ticks_600.len() > ticks_300.len());
        assert_close(ticks_600[1] - ticks_600[0], 0.5);

        // At 170px on 0..100, the [2.0, 2.0, 2.5] divider selects step 25.0
        // rather than stalling at 50.0.
        let hundred = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        assert_eq!(
            hundred.ticks(170.0, 36.0, 0.01, 0.0),
            vec![0.0, 25.0, 50.0, 75.0, 100.0]
        );

        // Invalid dimensions and margins return empty lists.
        assert!(scale.ticks(0.0, 36.0, 0.01, 0.0).is_empty());
        assert!(scale.ticks(-10.0, 36.0, 0.01, 0.0).is_empty());
        assert!(scale.ticks(300.0, 0.0, 0.01, 0.0).is_empty());
        assert!(scale.ticks(300.0, 36.0, 0.01, -1.0).is_empty());
        assert!(scale.ticks(10.0, 36.0, 0.01, 6.0).is_empty());
        assert!(scale.ticks(f64::NAN, 36.0, 0.01, 0.0).is_empty());
    }

    #[test]
    fn ticks_enforce_min_mark_height_edge_margin_and_min_move() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        let height = 400.0;
        let mark_height = 36.0;
        let edge_margin = 6.0;
        let ticks = scale.ticks(height, mark_height, 0.01, edge_margin);
        let projection = scale.projection(0.0, height).unwrap();
        assert!(ticks.len() >= 5);
        for &tick in &ticks {
            let y = projection.value_to_y(tick).unwrap();
            assert!(
                y >= edge_margin - 1e-9 && y <= height - edge_margin + 1e-9,
                "tick {tick} at y={y} violated edge_margin={edge_margin}"
            );
        }
        for pair in ticks.windows(2) {
            let y0 = projection.value_to_y(pair[0]).unwrap();
            let y1 = projection.value_to_y(pair[1]).unwrap();
            assert!(
                (y0 - y1).abs() >= mark_height - 1e-9,
                "adjacent ticks {:?} only {:.2}px apart (< {mark_height})",
                pair,
                (y0 - y1).abs()
            );
        }

        // Non-decimal base (min_move = 0.25 -> base = 4) produces quarter steps.
        let quarter = ValueScale::new(ValueScaleMode::Linear, 100.0, 102.0).unwrap();
        let quarter_ticks = quarter.ticks(320.0, 36.0, 0.25, 0.0);
        assert_eq!(
            quarter_ticks,
            vec![
                100.0, 100.25, 100.5, 100.75, 101.0, 101.25, 101.5, 101.75, 102.0
            ]
        );

        // min_move > 1.0 snaps step up to integer multiples of min_move.
        let coarse = ValueScale::new(ValueScaleMode::Linear, 0.0, 50.0).unwrap();
        let coarse_ticks = coarse.ticks(400.0, 36.0, 5.0, 0.0);
        assert_eq!(
            coarse_ticks,
            vec![
                0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0
            ]
        );

        // Non-positive min_move falls back to 0.01, matching Lightweight Charts v5.3.0.
        let reference = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        assert_eq!(
            reference.ticks(400.0, 36.0, 0.0, 0.0),
            reference.ticks(400.0, 36.0, 0.01, 0.0)
        );

        // An explicit sub-cent min_move lets small price ranges produce ticks.
        let crypto = ValueScale::new(ValueScaleMode::Linear, 0.00012, 0.00018).unwrap();
        let crypto_ticks = crypto.ticks(300.0, 36.0, 0.00001, 0.0);
        assert!(crypto_ticks.len() >= 2);
        assert!(crypto_ticks.windows(2).all(|pair| pair[1] > pair[0]));
    }

    #[test]
    fn ticks_with_asymmetric_edge_margins_keep_zero_tick_for_non_negative_scale() {
        for height in [111.0, 117.0, 120.0, 160.0] {
            let int_scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
            let int_ticks = int_scale.ticks_with_edge_margins(height, 36.0, 1.0, 6.0, 0.0);
            assert!(
                int_ticks.contains(&0.0),
                "height={height}: expected 0.0 tick with bottom_edge_margin=0.0, got {int_ticks:?}"
            );
            assert!(
                int_ticks.iter().all(|&t| t >= 0.0),
                "height={height}: expected no negative ticks, got {int_ticks:?}"
            );

            let frac_scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 0.4).unwrap();
            let frac_ticks = frac_scale.ticks_with_edge_margins(height, 36.0, 0.001, 6.0, 0.0);
            assert!(
                frac_ticks.contains(&0.0),
                "height={height}: expected 0.0 tick on fractional scale, got {frac_ticks:?}"
            );
            assert!(
                frac_ticks.iter().all(|&t| t >= 0.0),
                "height={height}: expected no negative ticks on fractional scale, got {frac_ticks:?}"
            );
        }
    }

    #[test]
    fn ticks_for_transformed_scales_convert_back_to_prices() {
        let mut percentage = ValueScale::new(ValueScaleMode::Percentage, 90.0, 110.0).unwrap();
        percentage.try_set_base(100.0).unwrap();
        // At 180px (max_tick_span = 4%), the [2.5, 2.0, 2.0] divider selects 4% steps.
        let pct_ticks_4 = percentage.ticks(180.0, 36.0, 0.01, 0.0);
        assert_eq!(pct_ticks_4.len(), 5);
        for (tick, expected) in pct_ticks_4.iter().zip([92.0, 96.0, 100.0, 104.0, 108.0]) {
            assert_close(*tick, expected);
        }
        // At 160px (max_tick_span = 4.5%), it steps up to 5%.
        let pct_ticks_5 = percentage.ticks(160.0, 36.0, 0.01, 0.0);
        assert_eq!(pct_ticks_5.len(), 5);
        for (tick, expected) in pct_ticks_5.iter().zip([90.0, 95.0, 100.0, 105.0, 110.0]) {
            assert_close(*tick, expected);
        }

        let mut indexed = ValueScale::new(ValueScaleMode::IndexedTo100, 80.0, 120.0).unwrap();
        indexed.try_set_base(100.0).unwrap();
        let idx_ticks = indexed.ticks(160.0, 36.0, 0.01, 0.0);
        assert_eq!(idx_ticks.len(), 5);
        for (tick, expected) in idx_ticks.iter().zip([80.0, 90.0, 100.0, 110.0, 120.0]) {
            assert_close(*tick, expected);
        }
    }

    #[test]
    fn ticks_for_logarithmic_wide_and_narrow_ranges() {
        let wide = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 1000.0).unwrap();
        let height = 300.0;
        let mark_height = 36.0;
        let wide_ticks = wide.ticks(height, mark_height, 0.01, 0.0);
        assert!(wide_ticks.len() >= 5, "got {:?}", wide_ticks);
        assert!(wide_ticks.windows(2).all(|pair| pair[0] < pair[1]));
        let projection = wide.projection(0.0, height).unwrap();
        for pair in wide_ticks.windows(2) {
            let y0 = projection.value_to_y(pair[0]).unwrap();
            let y1 = projection.value_to_y(pair[1]).unwrap();
            assert!((y0 - y1).abs() >= mark_height - 1e-9);
        }

        let narrow = ValueScale::new(ValueScaleMode::Logarithmic, 90.0, 120.0).unwrap();
        let narrow_ticks = narrow.ticks(240.0, 36.0, 0.01, 0.0);
        assert!(narrow_ticks.len() >= 5, "got {:?}", narrow_ticks);
        assert!(narrow_ticks.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn projection_matches_direct_conversion_for_all_modes() {
        let configs = [
            (ValueScaleMode::Linear, 90.0, 120.0, 1.0),
            (ValueScaleMode::Logarithmic, 10.0, 1000.0, 1.0),
            (ValueScaleMode::Percentage, 80.0, 120.0, 100.0),
            (ValueScaleMode::IndexedTo100, 80.0, 120.0, 100.0),
        ];
        let top = 12.5;
        let height = 400.0;
        for (mode, min, max, base) in configs {
            let mut scale = ValueScale::new(mode, min, max).unwrap();
            scale.try_set_base(base).unwrap();
            let projection = scale.projection(top, height).unwrap();
            let prices = [min, (min + max) * 0.5, max];
            for price in prices {
                let direct_y = scale.value_to_y(price, top, height).unwrap();
                let fast_y = projection.value_to_y(price).unwrap();
                assert_close(fast_y, direct_y);
                let fast_price = projection.y_to_value(fast_y).unwrap();
                assert_close(fast_price, price);
                assert_close(scale.y_to_value(fast_y, top, height).unwrap(), price);
            }
        }
    }

    #[test]
    fn try_set_mode_validates_and_preserves_state_on_error() {
        let mut scale = ValueScale::new(ValueScaleMode::Linear, 10.0, 100.0).unwrap();
        scale.try_set_mode(ValueScaleMode::Logarithmic).unwrap();
        assert_eq!(scale.mode(), ValueScaleMode::Logarithmic);
        assert_eq!((scale.min(), scale.max()), (10.0, 100.0));
        // Percentage is valid for a positive range.
        let mut percent = ValueScale::new(ValueScaleMode::Linear, 90.0, 110.0).unwrap();
        percent.try_set_mode(ValueScaleMode::Percentage).unwrap();
        assert_eq!(percent.mode(), ValueScaleMode::Percentage);

        let mut log = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 20.0).unwrap();
        let failed = log.try_set_mode(ValueScaleMode::Linear);
        assert!(failed.is_ok());
        assert_eq!(log.mode(), ValueScaleMode::Linear);

        let mut negative = ValueScale::new(ValueScaleMode::Linear, -10.0, 100.0).unwrap();
        let before = negative.clone();
        assert_eq!(
            negative.try_set_mode(ValueScaleMode::Logarithmic),
            Err(ValueScaleError::NonPositiveValue { value: -10.0 })
        );
        assert_eq!(negative, before);
    }

    #[test]
    fn scaled_and_panned_ranges_support_all_modes() {
        let linear = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
        let (min, max) = linear.scaled_range_around_center(90.0, 120.0, 0.5).unwrap();
        assert_close(min, 97.5);
        assert_close(max, 112.5);
        let (min, max) = linear
            .panned_range_by_pixels(90.0, 120.0, 10.0, 100.0)
            .unwrap();
        assert_close(min, 90.0 + 30.0 * 10.0 / 99.0);
        assert_close(max, 120.0 + 30.0 * 10.0 / 99.0);

        let log = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 1000.0).unwrap();
        let (min, max) = log.scaled_range_around_center(10.0, 1000.0, 0.5).unwrap();
        assert_close(min * max, 10.0 * 1000.0);

        for mode in [ValueScaleMode::Percentage, ValueScaleMode::IndexedTo100] {
            let scale = ValueScale::new(mode, 80.0, 120.0).unwrap();
            assert!(scale.scaled_range_around_center(80.0, 120.0, 0.5).is_some());
            assert!(
                scale
                    .panned_range_by_pixels(80.0, 120.0, 5.0, 100.0)
                    .is_some()
            );
        }
        assert!(
            linear
                .scaled_range_around_center(90.0, 120.0, 0.0)
                .is_none()
        );
        assert!(
            log.panned_range_by_pixels(10.0, 1000.0, f64::NAN, 100.0)
                .is_none()
        );
    }

    #[test]
    fn extreme_log_ticks_are_bounded_and_finite() {
        let scale = ValueScale::new(ValueScaleMode::Logarithmic, 1e-300, 1e300).unwrap();
        let ticks = scale.ticks(300.0, 36.0, 0.01, 0.0);
        assert!(ticks.len() <= 12, "got {} ticks", ticks.len());
        assert!(ticks.iter().all(|tick| tick.is_finite()));
        let tiny = ValueScale::new(ValueScaleMode::Linear, 0.0, 1e-20).unwrap();
        let ticks = tiny.ticks(300.0, 36.0, 0.0, 0.0);
        assert!(!ticks.is_empty());
        assert!(ticks.iter().all(|tick| tick.is_finite()));
    }

    #[test]
    fn projection_rejects_invalid_plots_and_inputs() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        assert!(scale.projection(0.0, 0.0).is_none());
        assert!(scale.projection(0.0, -5.0).is_none());
        assert!(scale.projection(f64::NAN, 100.0).is_none());
        assert!(scale.projection(0.0, f64::INFINITY).is_none());

        let projection = scale.projection(0.0, 100.0).unwrap();
        assert_eq!(projection.value_to_y(f64::NAN), None);
        assert_eq!(projection.y_to_value(f64::NAN), None);

        let log = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 1000.0).unwrap();
        let log_projection = log.projection(0.0, 100.0).unwrap();
        assert_eq!(log_projection.value_to_y(0.0), None);
        assert_eq!(log_projection.value_to_y(-1.0), None);
    }

    #[test]
    fn rejects_ranges_that_overflow_the_transform() {
        assert_eq!(
            ValueScale::new(ValueScaleMode::Linear, -1.0e308, 1.0e308).unwrap_err(),
            ValueScaleError::TransformOverflow
        );
        let mut percentage = ValueScale::new(ValueScaleMode::Percentage, 90.0, 110.0).unwrap();
        assert_eq!(
            percentage.try_set_base(1.0e-308),
            Err(ValueScaleError::TransformOverflow)
        );
        assert_eq!(percentage.base(), 1.0);
        assert_eq!(percentage.min(), 90.0);
        assert_eq!(percentage.max(), 110.0);
        assert!(percentage.value_to_y(100.0, 0.0, 100.0).is_some());
    }

    #[test]
    #[ignore = "performance smoke test; run in release with --ignored --nocapture"]
    fn value_projection_hot_path_performance() {
        use std::hint::black_box;
        use std::time::Instant;

        let scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
        let projection = scale.projection(0.0, 500.0).unwrap();
        let values: Vec<f64> = (0..1024).map(|i| 90.0 + i as f64 * 30.0 / 1024.0).collect();

        let mut acc = 0.0;
        for _ in 0..4 {
            for &value in &values {
                acc += projection.value_to_y(value).unwrap();
            }
        }

        let iterations = 20_000usize;
        let start = Instant::now();
        for _ in 0..iterations {
            for &value in &values {
                acc += projection.value_to_y(black_box(value)).unwrap();
            }
        }
        let elapsed = start.elapsed();
        let ops = (iterations * values.len()) as f64;
        let ns_per_op = elapsed.as_nanos() as f64 / ops;
        let million_ops_per_sec = ops / elapsed.as_secs_f64() / 1_000_000.0;
        black_box(acc);
        eprintln!(
            "linear value projection: {ns_per_op:.2} ns/op ({million_ops_per_sec:.1} M ops/s)"
        );
        assert!(
            ns_per_op < 50.0,
            "linear projection hot path regressed to {ns_per_op:.2} ns/op"
        );
    }

    #[test]
    fn error_messages_are_specific() {
        assert_eq!(
            ValueScaleError::NonFiniteRange.to_string(),
            "value range must be finite"
        );
        assert_eq!(
            ValueScaleError::InvalidRange { min: 2.0, max: 1.0 }.to_string(),
            "value range min 2 must be less than max 1"
        );
        assert_eq!(
            ValueScaleError::NonPositiveValue { value: -1.0 }.to_string(),
            "logarithmic scale requires positive values, got -1"
        );
        assert_eq!(
            ValueScaleError::InvalidBase { base: 0.0 }.to_string(),
            "percentage and indexed scales require a positive finite base, got 0"
        );
        assert_eq!(
            ValueScaleError::TransformOverflow.to_string(),
            "value range cannot be represented by the selected scale mode"
        );
    }
    #[test]
    fn tick_step_matches_tick_spacing_without_allocation() {
        for (mode, min, max) in [
            (ValueScaleMode::Linear, 0.0, 100.0),
            (ValueScaleMode::Percentage, 90.0, 120.0),
            (ValueScaleMode::IndexedTo100, 90.0, 120.0),
        ] {
            let scale = ValueScale::new(mode, min, max).unwrap();
            let ticks = scale.ticks(300.0, 36.0, 0.01, 0.0);
            assert!(ticks.len() >= 2);
            let expected = (ticks[1] - ticks[0]).abs();
            let actual = scale.tick_step(300.0, 36.0, 0.01);
            assert!(
                (actual - expected).abs() <= expected.abs() * 1e-9,
                "{mode:?}: step {actual} != expected {expected}"
            );
        }
        let log = ValueScale::new(ValueScaleMode::Logarithmic, 1.0, 10_000.0).unwrap();
        assert!(
            log.tick_step(300.0, 36.0, 0.01) > 0.0 && log.tick_step(300.0, 36.0, 0.01).is_finite()
        );
        assert!(log.tick_step(0.0, 36.0, 0.01) > 0.0);
        // Wide log ranges use the full domain span (no synthetic min*10 clamp).
        let log_wide = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 1000.0).unwrap();
        assert_close(log_wide.tick_step(300.0, 36.0, 0.01), 200.0);
    }

    #[test]
    fn ticks_with_edge_margins_into_matches_allocating_and_reuses_capacity() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 10.0, 120.0).unwrap();
        let expected = scale.ticks_with_edge_margins(300.0, 36.0, 0.01, 10.0, 6.0);
        let mut buf = vec![999.0; 12];
        let cap_before = buf.capacity();
        scale.ticks_with_edge_margins_into(300.0, 36.0, 0.01, 10.0, 6.0, &mut buf);
        assert_eq!(buf, expected);
        assert!(buf.capacity() >= cap_before);
        let cap_after_first = buf.capacity();

        // Invalid height clears stale values without shrinking capacity.
        scale.ticks_with_edge_margins_into(0.0, 36.0, 0.01, 10.0, 6.0, &mut buf);
        assert!(buf.is_empty());
        assert_eq!(buf.capacity(), cap_after_first);

        let log_scale = ValueScale::new(ValueScaleMode::Logarithmic, 1.0, 1000.0).unwrap();
        let expected_log = log_scale.ticks_with_edge_margins(300.0, 36.0, 0.01, 8.0, 8.0);
        log_scale.ticks_with_edge_margins_into(300.0, 36.0, 0.01, 8.0, 8.0, &mut buf);
        assert_eq!(buf, expected_log);
    }

    #[test]
    fn inverted_scale_maps_roundtrips_pans_and_emits_ticks_for_all_modes() {
        let top = 20.0;
        let height = 300.0;
        for (mode, min, max, base) in [
            (ValueScaleMode::Linear, 0.0, 100.0, 1.0),
            (ValueScaleMode::Linear, 50.0, 150.0, 1.0),
            (ValueScaleMode::Logarithmic, 10.0, 1000.0, 1.0),
            (ValueScaleMode::Percentage, 80.0, 120.0, 100.0),
            (ValueScaleMode::IndexedTo100, 80.0, 120.0, 100.0),
        ] {
            let mut scale = ValueScale::new(mode, min, max).unwrap();
            scale.try_set_base(base).unwrap();
            assert!(!scale.is_inverted());
            scale.set_inverted(true);
            assert!(scale.is_inverted());

            let proj = scale.projection(top, height).unwrap();
            assert!(proj.is_inverted());
            // Smaller value sits at the top edge when inverted.
            assert_close(proj.value_to_y(min).unwrap(), top);
            assert_close(proj.value_to_y(max).unwrap(), top + height);
            let mid = if mode == ValueScaleMode::Logarithmic {
                (min * max).sqrt()
            } else {
                0.5 * (min + max)
            };
            assert_close(proj.value_to_y(mid).unwrap(), top + height * 0.5);
            assert_close(proj.y_to_value(top).unwrap(), min);
            assert_close(proj.y_to_value(top + height).unwrap(), max);
            assert_close(proj.y_to_value(top + height * 0.5).unwrap(), mid);

            // Panning downward (+delta_y) shifts inverted range downward (smaller values).
            let (p_min, p_max) = scale
                .panned_range_by_pixels(min, max, 50.0, height)
                .unwrap();
            assert!(
                p_min < min && p_max < max,
                "{mode:?}: expected downward pan shift, got ({p_min}, {p_max}) from ({min}, {max})"
            );

            let mut ticks = Vec::new();
            scale.ticks_with_edge_margins_into(height, 36.0, 0.01, 6.0, 6.0, &mut ticks);
            assert!(ticks.len() >= 2, "{mode:?}: expected ticks, got {ticks:?}");
        }
    }
}
