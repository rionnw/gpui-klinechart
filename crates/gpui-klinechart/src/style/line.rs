//! Line and point-marker style data.

use super::{Color, StyleError, check_positive};

/// Line segment interpolation mode for line and area series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LineType {
    /// Connects consecutive points with straight diagonal segments (default).
    #[default]
    Simple,
    /// Connects consecutive points with horizontal-then-vertical steps.
    Step,
}

/// Dash/stroke pattern for a line.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LinePattern {
    /// Continuous stroke.
    #[default]
    Solid,
    /// Dashed stroke with lengths in logical pixels.
    Dashed {
        /// Dash length in logical pixels; must be finite and positive.
        dash: f32,
        /// Gap length in logical pixels; must be finite and positive.
        gap: f32,
    },
}

/// Shape used when a [`LineStyle`] displays data-point markers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PointShape {
    /// Circular marker.
    #[default]
    Circle,
    /// Axis-aligned square marker.
    Square,
    /// Rotated square (diamond) marker.
    Diamond,
}

/// Resolved drawing style for any line plot (indicator line, MA/EMA, price
/// line, custom polyline).
///
/// The same structure can be used standalone or as the default line style
/// inside [`crate::style::ChartStyle`]. Color alpha lives in [`Color`] itself.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct LineStyle {
    /// Stroke/marker base color.
    pub color: Color,
    /// Stroke width in logical pixels; must be finite and positive.
    pub width: f32,
    /// Stroke pattern.
    pub pattern: LinePattern,
    /// Segment interpolation mode (`Simple` straight lines or `Step`).
    pub line_type: LineType,
    /// Whether to draw per-point markers.
    pub show_points: bool,
    /// Marker radius in logical pixels; must be finite and positive.
    pub point_radius: f32,
    /// Marker shape.
    pub point_shape: PointShape,
    /// Optional marker color; `None` uses [`LineStyle::color`].
    pub point_color: Option<Color>,
}

impl Default for LineStyle {
    fn default() -> Self {
        Self {
            color: Color::from_rgb_hex(0x58a6ff),
            width: 1.5,
            pattern: LinePattern::Solid,
            line_type: LineType::Simple,
            show_points: false,
            point_radius: 3.0,
            point_shape: PointShape::Circle,
            point_color: None,
        }
    }
}

impl LineStyle {
    /// Creates a solid line style with the given color and width.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] when `width` is not finite and positive.
    pub fn new(color: Color, width: f32) -> Result<Self, StyleError> {
        let style = Self {
            color,
            width,
            ..Self::default()
        };
        style.validate()?;
        Ok(style)
    }

    /// Validates width, dash lengths, and point radius.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError::InvalidPositiveValue`] for non-finite/non-positive
    /// numeric fields.
    pub fn validate(&self) -> Result<(), StyleError> {
        check_positive("line_width", self.width)?;
        check_positive("line_point_radius", self.point_radius)?;
        if let LinePattern::Dashed { dash, gap } = self.pattern {
            check_positive("line_dash", dash)?;
            check_positive("line_gap", gap)?;
        }
        Ok(())
    }

    /// Resolves the marker color (`point_color` or fallback to `color`).
    #[must_use]
    pub fn resolved_point_color(&self) -> Color {
        self.point_color.unwrap_or(self.color)
    }
}

/// Partial overrides for a [`LineStyle`].
///
/// `None` keeps the base field; `Some(value)` replaces it. Use
/// [`LineStyleOverrides::try_apply`] to merge and validate.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct LineStyleOverrides {
    /// Optional replacement stroke/marker color.
    pub color: Option<Color>,
    /// Optional replacement stroke width in logical pixels.
    pub width: Option<f32>,
    /// Optional replacement dash/solid pattern.
    pub pattern: Option<LinePattern>,
    /// Optional replacement segment interpolation mode.
    pub line_type: Option<LineType>,
    /// Optional replacement marker visibility.
    pub show_points: Option<bool>,
    /// Optional replacement marker radius in logical pixels.
    pub point_radius: Option<f32>,
    /// Optional replacement marker shape.
    pub point_shape: Option<PointShape>,
    /// Optional replacement marker color.
    ///
    /// `None` keeps the base field; `Some(None)` clears the custom marker
    /// color so it falls back to the line color; `Some(Some(color))` sets it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "super::double_option"
        )
    )]
    pub point_color: Option<Option<Color>>,
}

impl LineStyleOverrides {
    /// Sets [`Self::color`] and returns `self`.
    #[must_use]
    pub const fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets [`Self::width`] and returns `self`.
    #[must_use]
    pub const fn with_width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Sets [`Self::pattern`] and returns `self`.
    #[must_use]
    pub const fn with_pattern(mut self, pattern: LinePattern) -> Self {
        self.pattern = Some(pattern);
        self
    }

    /// Sets [`Self::line_type`] and returns `self`.
    #[must_use]
    pub const fn with_line_type(mut self, line_type: LineType) -> Self {
        self.line_type = Some(line_type);
        self
    }

    /// Sets [`Self::show_points`] and returns `self`.
    #[must_use]
    pub const fn with_show_points(mut self, show: bool) -> Self {
        self.show_points = Some(show);
        self
    }

    /// Sets [`Self::point_radius`] and returns `self`.
    #[must_use]
    pub const fn with_point_radius(mut self, radius: f32) -> Self {
        self.point_radius = Some(radius);
        self
    }

    /// Sets [`Self::point_shape`] and returns `self`.
    #[must_use]
    pub const fn with_point_shape(mut self, shape: PointShape) -> Self {
        self.point_shape = Some(shape);
        self
    }

    /// Sets [`Self::point_color`] (`Some(c)` sets a custom marker color; `None`
    /// clears it back to the line color) and returns `self`.
    #[must_use]
    pub const fn with_point_color(mut self, color: Option<Color>) -> Self {
        self.point_color = Some(color);
        self
    }

    /// Applies these overrides to `base` and validates the result.
    ///
    /// # Errors
    ///
    /// Returns [`StyleError`] if the merged line style is invalid.
    pub fn try_apply(&self, base: &LineStyle) -> Result<LineStyle, StyleError> {
        let mut style = *base;
        if let Some(value) = self.color {
            style.color = value;
        }
        if let Some(value) = self.width {
            style.width = value;
        }
        if let Some(value) = self.pattern {
            style.pattern = value;
        }
        if let Some(value) = self.line_type {
            style.line_type = value;
        }
        if let Some(value) = self.show_points {
            style.show_points = value;
        }
        if let Some(value) = self.point_radius {
            style.point_radius = value;
        }
        if let Some(value) = self.point_shape {
            style.point_shape = value;
        }
        if let Some(value) = self.point_color {
            style.point_color = value;
        }
        style.validate()?;
        Ok(style)
    }
}
