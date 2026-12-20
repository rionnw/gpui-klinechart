//! Platform-independent colors and generic background-region styling.

/// RGBA color in 8-bit channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Color {
    /// Creates an opaque RGB color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// Creates an RGBA color.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `0xRRGGBB` into an opaque color.
    #[must_use]
    pub const fn from_rgb_hex(hex: u32) -> Self {
        Self::rgba(
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
            255,
        )
    }

    /// Parses `0xRRGGBBAA` into an RGBA color.
    #[must_use]
    pub const fn from_rgba_hex(hex: u32) -> Self {
        Self::rgba(
            ((hex >> 24) & 0xFF) as u8,
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
        )
    }

    /// Red channel.
    #[must_use]
    pub const fn r(self) -> u8 {
        self.r
    }

    /// Green channel.
    #[must_use]
    pub const fn g(self) -> u8 {
        self.g
    }

    /// Blue channel.
    #[must_use]
    pub const fn b(self) -> u8 {
        self.b
    }

    /// Alpha channel.
    #[must_use]
    pub const fn a(self) -> u8 {
        self.a
    }

    /// Returns a copy with a replaced alpha channel.
    #[must_use]
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self { a: alpha, ..self }
    }

    /// Encodes as `0xRRGGBBAA` (GPUI's `rgba(...)` input format).
    #[must_use]
    pub const fn to_rgba_u32(self) -> u32 {
        ((self.r as u32) << 24) | ((self.g as u32) << 16) | ((self.b as u32) << 8) | (self.a as u32)
    }
}
