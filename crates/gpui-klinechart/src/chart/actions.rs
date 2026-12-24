//! GPUI keyboard actions and keybinding helpers for [`crate::KLineChart`].
//!
//! [`crate::KLineChart`] attaches [`KLINE_CHART_KEY_CONTEXT`] (`"KLineChart"`)
//! to its root element and handles every action declared in this module via
//! GPUI's `.on_action(...)` dispatch.
//!
//! Hosts can:
//! - Call [`bind_default_keybindings`] during app startup to register the
//!   standard navigation keymap through GPUI's keybinding system,
//! - Override any binding with custom `gpui_kit::KeyBinding` entries scoped to
//!   `Some(KLINE_CHART_KEY_CONTEXT)`, or
//! - Dispatch actions programmatically from toolbars, menus, or command
//!   palettes via `window.dispatch_action(Box::new(ZoomIn), cx)`.
//!
//! If a host registers no keybindings at all, [`crate::KLineChart`] continues
//! to handle the standard navigation keys in its fallback `on_key_down`
//! handler when [`crate::ChartOptions::enable_keyboard_navigation`] is `true`.

use gpui_kit::{App, KeyBinding};

/// GPUI key context string attached to [`crate::KLineChart`]'s root element.
pub const KLINE_CHART_KEY_CONTEXT: &str = "KLineChart";

gpui_kit::actions!(
    kline_chart,
    [
        /// Pans the viewport left (older bars) by [`crate::ChartOptions::keyboard_pan_bars`].
        PanLeft,
        /// Pans the viewport right (newer bars) by [`crate::ChartOptions::keyboard_pan_bars`].
        PanRight,
        /// Pans the viewport left (older bars) by one bar.
        PanLeftStep,
        /// Pans the viewport right (newer bars) by one bar.
        PanRightStep,
        /// Pans the viewport left by ~80% of the visible bar count.
        PageLeft,
        /// Pans the viewport right by ~80% of the visible bar count.
        PageRight,
        /// Zooms in horizontally by [`crate::ChartOptions::keyboard_zoom_factor`].
        ZoomIn,
        /// Zooms out horizontally by the inverse of [`crate::ChartOptions::keyboard_zoom_factor`].
        ZoomOut,
        /// Fits all visible bars and resets auto-scaled price axes.
        ResetView,
        /// Scrolls the viewport to the oldest available bar.
        ScrollToOldest,
        /// Scrolls the viewport back to the latest (realtime) bar.
        ScrollToRealtime,
    ]
);

/// Registers the default [`KLINE_CHART_KEY_CONTEXT`] keybindings in GPUI's
/// global keymap.
///
/// Calling this is optional: when omitted, [`crate::KLineChart`] still handles
/// the same keys in its fallback `on_key_down` listener. Calling this lets
/// downstream apps inspect, override, or rebind chart shortcuts through GPUI's
/// standard keybinding layer.
pub fn bind_default_keybindings(cx: &mut App) {
    let ctx = Some(KLINE_CHART_KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", PanLeft, ctx),
        KeyBinding::new("right", PanRight, ctx),
        KeyBinding::new("shift-left", PanLeftStep, ctx),
        KeyBinding::new("shift-right", PanRightStep, ctx),
        KeyBinding::new("pageup", PageLeft, ctx),
        KeyBinding::new("pagedown", PageRight, ctx),
        KeyBinding::new("+", ZoomIn, ctx),
        KeyBinding::new("=", ZoomIn, ctx),
        KeyBinding::new("-", ZoomOut, ctx),
        KeyBinding::new("0", ResetView, ctx),
        KeyBinding::new("alt-r", ResetView, ctx),
        KeyBinding::new("home", ScrollToOldest, ctx),
        KeyBinding::new("end", ScrollToRealtime, ctx),
    ]);
}
