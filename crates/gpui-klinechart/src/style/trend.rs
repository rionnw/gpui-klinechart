//! Semantic bullish/bearish/neutral trend color palette.

use super::Color;

/// Semantic color triplet for bullish (`up`), bearish (`down`), and flat
/// (`neutral`) market directions.
///
/// Use [`Self::green_up_dark`] / [`Self::green_up_light`] for Western
/// conventions and [`Self::red_up_dark`] / [`Self::red_up_light`] (or
/// [`Self::swapped`]) for Asian red-up/green-down conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct TrendPalette {
    /// Color for bullish, upward, positive, or buy direction.
    pub up: Color,
    /// Color for bearish, downward, negative, or sell direction.
    pub down: Color,
    /// Color for flat, unchanged, or zero direction.
    pub neutral: Color,
}

impl Default for TrendPalette {
    fn default() -> Self {
        Self::green_up_dark()
    }
}

impl TrendPalette {
    /// Creates a palette from explicit `up`, `down`, and `neutral` colors.
    #[must_use]
    pub const fn new(up: Color, down: Color, neutral: Color) -> Self {
        Self { up, down, neutral }
    }

    /// Dark-theme green-up / red-down palette matching [`super::ChartStyle::dark`].
    #[must_use]
    pub const fn green_up_dark() -> Self {
        Self::new(
            Color::from_rgb_hex(0x26a69a),
            Color::from_rgb_hex(0xef5350),
            Color::from_rgb_hex(0x8b98ab),
        )
    }

    /// Light-theme green-up / red-down palette matching [`super::ChartStyle::light`].
    #[must_use]
    pub const fn green_up_light() -> Self {
        Self::new(
            Color::from_rgb_hex(0x089981),
            Color::from_rgb_hex(0xf23645),
            Color::from_rgb_hex(0x656d76),
        )
    }

    /// Dark-theme red-up / green-down palette.
    #[must_use]
    pub const fn red_up_dark() -> Self {
        Self::green_up_dark().swapped()
    }

    /// Light-theme red-up / green-down palette.
    #[must_use]
    pub const fn red_up_light() -> Self {
        Self::green_up_light().swapped()
    }

    /// Returns a copy with `up` and `down` swapped and `neutral` preserved.
    #[must_use]
    pub const fn swapped(self) -> Self {
        Self::new(self.down, self.up, self.neutral)
    }

    /// Maps a numeric delta to `up` (`> 0`), `down` (`< 0`), or `neutral`
    /// (`0.0`, `-0.0`, or non-finite).
    #[must_use]
    pub fn for_change(self, delta: f64) -> Color {
        if !delta.is_finite() || delta == 0.0 {
            self.neutral
        } else if delta > 0.0 {
            self.up
        } else {
            self.down
        }
    }

    /// Compares `current` against `reference` directly (avoiding subtraction
    /// overflow at finite extremes), returning `neutral` if either value is
    /// non-finite or they are equal.
    #[must_use]
    pub fn for_values(self, current: f64, reference: f64) -> Color {
        if !current.is_finite() || !reference.is_finite() || current == reference {
            self.neutral
        } else if current > reference {
            self.up
        } else {
            self.down
        }
    }
}
