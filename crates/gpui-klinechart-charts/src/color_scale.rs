//! Continuous diverging color scale shared by `treemap` and `heatmap`.

use gpui_klinechart::{Color, TrendPalette};

use crate::ChartsError;

const DEFAULT_DARK_NEUTRAL: Color = Color::from_rgb_hex(0x252b36);
const DEFAULT_LIGHT_NEUTRAL: Color = Color::from_rgb_hex(0xe6ebf2);
const DARK_TEXT_COLOR: Color = Color::from_rgb_hex(0x111827);
const LIGHT_TEXT_COLOR: Color = Color::from_rgb_hex(0xf3f6fa);

/// Maps signed financial values (such as percentage changes or period returns)
/// through a [`TrendPalette`] into a continuous diverging color ramp.
///
/// The invariant `min < center < max` with all three finite is enforced by
/// [`Self::validate`]. Non-finite inputs and values equal to [`Self::center`]
/// resolve to [`Self::neutral_background`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct DivergingColorScale {
    /// Semantic bullish/bearish color pair used for positive and negative ends.
    pub palette: TrendPalette,
    /// Neutral fill color used at [`Self::center`] and for non-finite values.
    pub neutral_background: Color,
    /// Lower saturation bound (strictly less than [`Self::center`]).
    pub min: f64,
    /// Neutral midpoint between bearish and bullish colors.
    pub center: f64,
    /// Upper saturation bound (strictly greater than [`Self::center`]).
    pub max: f64,
}

impl Default for DivergingColorScale {
    fn default() -> Self {
        Self::dark(TrendPalette::green_up_dark(), 3.0)
    }
}

impl DivergingColorScale {
    /// Creates a dark-surface diverging scale spanning `[-limit, +limit]`
    /// centered at `0.0`.
    #[must_use]
    pub fn dark(palette: TrendPalette, limit: f64) -> Self {
        let bound = sanitize_limit(limit);
        Self {
            palette,
            neutral_background: DEFAULT_DARK_NEUTRAL,
            min: -bound,
            center: 0.0,
            max: bound,
        }
    }

    /// Creates a light-surface diverging scale spanning `[-limit, +limit]`
    /// centered at `0.0`.
    #[must_use]
    pub fn light(palette: TrendPalette, limit: f64) -> Self {
        let bound = sanitize_limit(limit);
        Self {
            palette,
            neutral_background: DEFAULT_LIGHT_NEUTRAL,
            min: -bound,
            center: 0.0,
            max: bound,
        }
    }

    /// Sets an explicit `(min, center, max)` numeric domain.
    #[must_use]
    pub const fn with_domain(mut self, min: f64, center: f64, max: f64) -> Self {
        self.min = min;
        self.center = center;
        self.max = max;
        self
    }

    /// Sets the semantic [`TrendPalette`].
    #[must_use]
    pub const fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.palette = palette;
        self
    }

    /// Sets [`Self::neutral_background`].
    #[must_use]
    pub const fn with_neutral_background(mut self, color: Color) -> Self {
        self.neutral_background = color;
        self
    }

    /// Validates that `min`, `center`, and `max` are finite with
    /// `min < center < max`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError::InvalidColorDomain`] if the domain is non-finite
    /// or not strictly ordered.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.min.is_finite()
            || !self.center.is_finite()
            || !self.max.is_finite()
            || !(self.min < self.center && self.center < self.max)
        {
            return Err(ChartsError::InvalidColorDomain {
                min: self.min,
                center: self.center,
                max: self.max,
            });
        }
        Ok(())
    }

    /// Samples the diverging ramp at `value`, clamping outside `[min, max]`.
    ///
    /// Returns [`Self::neutral_background`] for non-finite values, values equal
    /// to [`Self::center`], or invalid domains.
    #[must_use]
    pub fn sample(&self, value: f64) -> Color {
        if !value.is_finite() || self.validate().is_err() || value == self.center {
            return self.neutral_background;
        }
        if value > self.center {
            let raw_t = normalized_span_ratio(value, self.center, self.max, self.center);
            let weight = 0.18 + 0.82 * raw_t.powf(0.85);
            lerp_color(self.neutral_background, self.palette.up, weight)
        } else {
            let raw_t = normalized_span_ratio(self.center, value, self.center, self.min);
            let weight = 0.18 + 0.82 * raw_t.powf(0.85);
            lerp_color(self.neutral_background, self.palette.down, weight)
        }
    }

    /// Picks a high-contrast foreground text color (`#f3f6fa` or `#111827`)
    /// from the sRGB relative luminance of `bg`.
    #[must_use]
    pub fn contrast_text_color(bg: Color) -> Color {
        if relative_luminance(bg) > 0.42 {
            DARK_TEXT_COLOR
        } else {
            LIGHT_TEXT_COLOR
        }
    }
}

/// Computes the WCAG sRGB relative luminance of `color` in `[0.0, 1.0]`.
#[inline]
pub(crate) fn relative_luminance(color: Color) -> f64 {
    0.2126 * srgb_channel_to_linear(color.r())
        + 0.7152 * srgb_channel_to_linear(color.g())
        + 0.0722 * srgb_channel_to_linear(color.b())
}

fn normalized_span_ratio(num_a: f64, num_b: f64, den_a: f64, den_b: f64) -> f64 {
    let num = num_a - num_b;
    let den = den_a - den_b;
    if num.is_finite() && den.is_finite() && den > 0.0 {
        return (num / den).clamp(0.0, 1.0);
    }
    let scale = num_a
        .abs()
        .max(num_b.abs())
        .max(den_a.abs())
        .max(den_b.abs());
    if scale.is_finite() && scale > 0.0 {
        let n_num = num_a / scale - num_b / scale;
        let n_den = den_a / scale - den_b / scale;
        if n_num.is_finite() && n_den.is_finite() && n_den > 0.0 {
            return (n_num / n_den).clamp(0.0, 1.0);
        }
    }
    0.0
}

fn sanitize_limit(limit: f64) -> f64 {
    if limit.is_finite() && limit != 0.0 {
        limit.abs()
    } else {
        1.0
    }
}

fn lerp_color(a: Color, b: Color, t: f64) -> Color {
    let clamped = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        let fx = f64::from(x);
        let fy = f64::from(y);
        (fx + (fy - fx) * clamped).round().clamp(0.0, 255.0) as u8
    };
    Color::rgba(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn srgb_channel_to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_checks_domain_ordering_and_finiteness() {
        assert!(DivergingColorScale::default().validate().is_ok());
        assert!(
            DivergingColorScale::dark(TrendPalette::green_up_dark(), 5.0)
                .validate()
                .is_ok()
        );
        assert!(
            DivergingColorScale::default()
                .with_domain(0.0, 0.0, 1.0)
                .validate()
                .is_err()
        );
        assert!(
            DivergingColorScale::default()
                .with_domain(-1.0, 2.0, 1.0)
                .validate()
                .is_err()
        );
        assert!(
            DivergingColorScale::default()
                .with_domain(f64::NAN, 0.0, 1.0)
                .validate()
                .is_err()
        );
        assert!(
            DivergingColorScale::default()
                .with_domain(-1.0, 0.0, f64::INFINITY)
                .validate()
                .is_err()
        );
    }

    #[test]
    fn sample_handles_center_clamping_non_finite_and_symmetry() {
        let palette = TrendPalette::green_up_dark();
        let scale = DivergingColorScale::dark(palette, 4.0);
        assert_eq!(scale.sample(0.0), scale.neutral_background);
        assert_eq!(scale.sample(f64::NAN), scale.neutral_background);
        assert_eq!(scale.sample(f64::INFINITY), scale.neutral_background);
        assert_eq!(scale.sample(f64::NEG_INFINITY), scale.neutral_background);

        assert_eq!(scale.sample(4.0), palette.up);
        assert_eq!(scale.sample(100.0), palette.up);
        assert_eq!(scale.sample(-4.0), palette.down);
        assert_eq!(scale.sample(-100.0), palette.down);

        // Positive and negative extremes map distinctly toward up and down.
        let pos_mid = scale.sample(2.0);
        let neg_mid = scale.sample(-2.0);
        assert_ne!(pos_mid, scale.neutral_background);
        assert_ne!(neg_mid, scale.neutral_background);
        assert_ne!(pos_mid, neg_mid);
        // Stronger values are closer to full palette.up than weak positive values.
        let pos_small = scale.sample(0.1);
        let dist = |c1: Color, c2: Color| -> i32 {
            (i32::from(c1.r()) - i32::from(c2.r())).abs()
                + (i32::from(c1.g()) - i32::from(c2.g())).abs()
                + (i32::from(c1.b()) - i32::from(c2.b())).abs()
        };
        assert!(dist(pos_mid, palette.up) < dist(pos_small, palette.up));
    }

    #[test]
    fn contrast_text_selects_dark_or_light_foreground() {
        assert_eq!(
            DivergingColorScale::contrast_text_color(Color::from_rgb_hex(0xffffff)),
            DARK_TEXT_COLOR
        );
        assert_eq!(
            DivergingColorScale::contrast_text_color(Color::from_rgb_hex(0x0f172a)),
            LIGHT_TEXT_COLOR
        );
        assert_eq!(
            DivergingColorScale::contrast_text_color(Color::from_rgb_hex(0xe6ebf2)),
            DARK_TEXT_COLOR
        );
    }

    #[test]
    fn invalid_limit_sanitizes_to_positive_unit_domain() {
        let scale = DivergingColorScale::light(TrendPalette::red_up_light(), f64::NAN);
        assert_eq!((scale.min, scale.center, scale.max), (-1.0, 0.0, 1.0));
        assert!(scale.validate().is_ok());
    }

    #[test]
    fn sample_handles_overflowing_finite_domains_and_luminance() {
        let palette = TrendPalette::green_up_dark();
        let sym = DivergingColorScale::dark(palette, 1.0).with_domain(-f64::MAX, 0.0, f64::MAX);
        assert_eq!(sym.sample(f64::MAX), palette.up);
        assert_eq!(sym.sample(-f64::MAX), palette.down);
        assert_eq!(sym.sample(0.0), sym.neutral_background);

        let asym = DivergingColorScale::dark(palette, 1.0).with_domain(-1e308, 1e308, f64::MAX);
        assert_eq!(asym.sample(f64::MAX), palette.up);
        assert_eq!(asym.sample(-1e308), palette.down);
        let mid = asym.sample(0.0);
        assert_ne!(mid, asym.neutral_background);
        assert_ne!(mid, palette.down);

        assert!(relative_luminance(Color::from_rgb_hex(0xffffff)) > 0.99);
        assert!(relative_luminance(Color::from_rgb_hex(0x000000)) < 0.01);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_and_default() {
        let scale = DivergingColorScale::light(TrendPalette::red_up_light(), 5.0)
            .with_domain(-6.0, 0.5, 8.0)
            .with_neutral_background(Color::from_rgb_hex(0xccddee));
        let json = serde_json::to_string(&scale).unwrap();
        let decoded: DivergingColorScale = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, scale);

        let default_decoded: DivergingColorScale = serde_json::from_str("{}").unwrap();
        assert_eq!(default_decoded, DivergingColorScale::default());
    }
}
