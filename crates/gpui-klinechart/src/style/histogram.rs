//! Histogram column style data.

use super::{Color, StyleError, TrendPalette};

/// How a histogram chooses each column's color when no per-point color override
/// is provided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum HistogramColorMode {
    /// Colors bars by value relative to [`HistogramStyle::baseline`]
    /// (`positive_color` above, `negative_color` below, `neutral_color` equal).
    #[default]
    ByBaseline,
    /// Colors bars by the matching K-line bar's direction (`close > open` uses
    /// `positive_color`, `close < open` uses `negative_color`, `close == open`
    /// uses `neutral_color`), falling back to [`Self::ByBaseline`] when no bar
    /// exists at that slot.
    ByBarDirection,
}

/// Resolved drawing style for a histogram plot (vertical columns around a
/// baseline).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct HistogramStyle {
    /// Bar color when value is above [`HistogramStyle::baseline`] (or bullish
    /// candle under [`HistogramColorMode::ByBarDirection`]).
    pub positive_color: Color,
    /// Bar color when value is below [`HistogramStyle::baseline`] (or bearish
    /// candle under [`HistogramColorMode::ByBarDirection`]).
    pub negative_color: Color,
    /// Bar color when value equals the baseline (or flat candle).
    pub neutral_color: Color,
    /// Baseline value the bars extend from; must be finite.
    pub baseline: f64,
    /// Fraction of the available bar slot occupied by a column; `(0, 1]`.
    pub width_ratio: f32,
    /// Column coloring strategy when no per-point override color is set.
    pub color_mode: HistogramColorMode,
}

impl Default for HistogramStyle {
    fn default() -> Self {
        Self {
            positive_color: Color::from_rgb_hex(0x26a69a),
            negative_color: Color::from_rgb_hex(0xef5350),
            neutral_color: Color::from_rgb_hex(0x8b98ab),
            baseline: 0.0,
            width_ratio: 0.64,
            color_mode: HistogramColorMode::ByBaseline,
        }
    }
}

impl HistogramStyle {
    /// Updates `positive_color`, `negative_color`, and `neutral_color` from
    /// `palette` and returns `self`.
    #[must_use]
    pub const fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.positive_color = palette.up;
        self.negative_color = palette.down;
        self.neutral_color = palette.neutral;
        self
    }

    /// Validates baseline and width ratio.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError::InvalidFiniteValue`] for a non-finite baseline or
    /// [`StyleError::InvalidWidthRatio`] when `width_ratio` is outside
    /// `(0, 1]`.
    pub fn validate(&self) -> Result<(), StyleError> {
        if !self.baseline.is_finite() {
            return Err(StyleError::InvalidFiniteValue {
                field: "histogram_baseline",
                value: self.baseline,
            });
        }
        if !self.width_ratio.is_finite() || self.width_ratio <= 0.0 || self.width_ratio > 1.0 {
            return Err(StyleError::InvalidWidthRatio {
                value: self.width_ratio,
            });
        }
        Ok(())
    }
}

/// Partial overrides for a [`HistogramStyle`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct HistogramStyleOverrides {
    /// Optional replacement positive bar color.
    pub positive_color: Option<Color>,
    /// Optional replacement negative bar color.
    pub negative_color: Option<Color>,
    /// Optional replacement neutral bar color.
    pub neutral_color: Option<Color>,
    /// Optional replacement baseline value.
    pub baseline: Option<f64>,
    /// Optional replacement bar slot width ratio.
    pub width_ratio: Option<f32>,
    /// Optional replacement column coloring strategy.
    pub color_mode: Option<HistogramColorMode>,
}

impl HistogramStyleOverrides {
    /// Sets [`Self::positive_color`] and returns `self`.
    #[must_use]
    pub const fn with_positive_color(mut self, color: Color) -> Self {
        self.positive_color = Some(color);
        self
    }

    /// Sets [`Self::negative_color`] and returns `self`.
    #[must_use]
    pub const fn with_negative_color(mut self, color: Color) -> Self {
        self.negative_color = Some(color);
        self
    }

    /// Sets [`Self::neutral_color`] and returns `self`.
    #[must_use]
    pub const fn with_neutral_color(mut self, color: Color) -> Self {
        self.neutral_color = Some(color);
        self
    }

    /// Sets `positive_color`, `negative_color`, and `neutral_color` from
    /// `palette`, leaving `baseline`, `width_ratio`, and `color_mode`
    /// untouched.
    #[must_use]
    pub const fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.positive_color = Some(palette.up);
        self.negative_color = Some(palette.down);
        self.neutral_color = Some(palette.neutral);
        self
    }

    /// Sets [`Self::baseline`] and returns `self`.
    #[must_use]
    pub const fn with_baseline(mut self, baseline: f64) -> Self {
        self.baseline = Some(baseline);
        self
    }

    /// Sets [`Self::width_ratio`] and returns `self`.
    #[must_use]
    pub const fn with_width_ratio(mut self, ratio: f32) -> Self {
        self.width_ratio = Some(ratio);
        self
    }

    /// Sets [`Self::color_mode`] and returns `self`.
    #[must_use]
    pub const fn with_color_mode(mut self, mode: HistogramColorMode) -> Self {
        self.color_mode = Some(mode);
        self
    }

    /// Applies these overrides to `base` and validates the merged result.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when the merged style is invalid.
    pub fn try_apply(&self, base: &HistogramStyle) -> Result<HistogramStyle, StyleError> {
        let mut style = *base;
        if let Some(value) = self.positive_color {
            style.positive_color = value;
        }
        if let Some(value) = self.negative_color {
            style.negative_color = value;
        }
        if let Some(value) = self.neutral_color {
            style.neutral_color = value;
        }
        if let Some(value) = self.baseline {
            style.baseline = value;
        }
        if let Some(value) = self.width_ratio {
            style.width_ratio = value;
        }
        if let Some(value) = self.color_mode {
            style.color_mode = value;
        }
        style.validate()?;
        Ok(style)
    }
}
