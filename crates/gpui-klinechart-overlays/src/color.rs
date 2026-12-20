//! Semantic color helpers shared across overlay primitives.

use gpui_kit::{Hsla, Rgba};

/// Converts one sRGB channel in `[0.0, 1.0]` to linear light (WCAG 2.1).
#[inline]
fn srgb_to_linear(channel: f64) -> f64 {
    let c = channel.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Alpha-composites `fg` over opaque-assumed `surface` in sRGB space and
/// returns the WCAG 2.1 relative luminance in `[0.0, 1.0]`.
fn composited_relative_luminance(fg: Hsla, surface: Hsla) -> f64 {
    let fg_rgba: Rgba = fg.into();
    let bg_rgba: Rgba = surface.into();
    let alpha = f64::from(fg_rgba.a).clamp(0.0, 1.0);
    let r = f64::from(fg_rgba.r) * alpha + f64::from(bg_rgba.r) * (1.0 - alpha);
    let g = f64::from(fg_rgba.g) * alpha + f64::from(bg_rgba.g) * (1.0 - alpha);
    let b = f64::from(fg_rgba.b) * alpha + f64::from(bg_rgba.b) * (1.0 - alpha);
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

/// Selects a high-contrast dark or light foreground color for text rendered
/// over `background` composited atop `surface`, using WCAG 2.1 relative
/// luminance and contrast ratio crossover (`sqrt(1.05 * 0.05) - 0.05 ≈ 0.1791`).
#[must_use]
pub fn contrasting_text_color_over(background: Hsla, surface: Hsla) -> Hsla {
    let luminance = composited_relative_luminance(background, surface);
    // Contrast crossover between near-black (L≈0.007) and near-white (L≈0.95)
    // is near the standard WCAG threshold ~0.1791.
    if luminance > 0.179_128_784_7 {
        Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.08,
            a: 1.0,
        }
    } else {
        Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.98,
            a: 1.0,
        }
    }
}

/// Selects a high-contrast dark or light foreground color for text rendered
/// over `background` (assuming a dark underlying surface when `background` is
/// translucent), using WCAG 2.1 relative luminance.
#[must_use]
pub fn contrasting_text_color(background: Hsla) -> Hsla {
    contrasting_text_color_over(
        background,
        Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.08,
            a: 1.0,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(r: f32, g: f32, b: f32, a: f32) -> Hsla {
        Rgba { r, g, b, a }.into()
    }

    #[test]
    fn contrasting_text_color_uses_wcag_linear_luminance_and_alpha_compositing() {
        let dark_surface = rgba(0.08, 0.08, 0.08, 1.0);
        let light_surface = rgba(0.96, 0.96, 0.96, 1.0);

        // Mid-gray sRGB (0.5, 0.5, 0.5) has linear luminance ~0.214 > 0.179,
        // so dark text provides higher WCAG contrast than white text.
        let mid_gray = rgba(0.5, 0.5, 0.5, 1.0);
        assert!(contrasting_text_color_over(mid_gray, dark_surface).l < 0.2);

        // Very translucent white over a dark surface stays dark -> light text.
        let faint_white = rgba(1.0, 1.0, 1.0, 0.05);
        assert!(contrasting_text_color_over(faint_white, dark_surface).l > 0.8);
        assert!(contrasting_text_color(faint_white).l > 0.8);

        // Very translucent dark over a light surface stays light -> dark text.
        let faint_black = rgba(0.0, 0.0, 0.0, 0.05);
        assert!(contrasting_text_color_over(faint_black, light_surface).l < 0.2);
    }
}
