//! Public chart interaction options and viewport/crosshair callbacks.

use gpui_klinechart_core::ChartModelError;

use crate::error::ChartError;
use crate::pane::PaneId;

pub(crate) const DEFAULT_BAR_SPACING: f64 = 6.0;

pub(crate) const DEFAULT_RIGHT_OFFSET: f64 = 5.0;
pub(crate) const MIN_BAR_SPACING: f64 = 0.005;

pub(crate) fn validate_padding(padding_fraction: f64) -> Result<(), ChartModelError> {
    if !padding_fraction.is_finite() || padding_fraction < 0.0 {
        return Err(ChartModelError::InvalidPadding {
            value: padding_fraction,
        });
    }
    Ok(())
}

/// Programmatically pinned crosshair specification.
///
/// When set on [`crate::KLineChart`] or [`crate::ChartFrame`], the pinned
/// crosshair takes precedence over both live cursor hover and synchronized
/// external crosshairs without firing crosshair-change callbacks or events.
/// If its target pane is removed or both `value` and `timestamp` fall outside
/// the visible plot range, rendering falls back to the live cursor or external
/// crosshair.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PinnedCrosshair {
    /// Target pane owning `value`.
    pub pane: PaneId,
    /// Optional vertical crosshair timestamp (`None` draws only the
    /// horizontal price crosshair and right-axis value badge).
    pub timestamp: Option<i64>,
    /// Raw un-transformed value in `pane`'s primary vertical scale (must be finite).
    pub value: f64,
}

impl PinnedCrosshair {
    /// Creates a pinned crosshair targeting `pane`, optional `timestamp`, and
    /// raw `value`.
    #[must_use]
    pub const fn new(pane: PaneId, timestamp: Option<i64>, value: f64) -> Self {
        Self {
            pane,
            timestamp,
            value,
        }
    }

    /// Creates a horizontal-only pinned crosshair at `value` in `pane`.
    #[must_use]
    pub const fn at_value(pane: PaneId, value: f64) -> Self {
        Self {
            pane,
            timestamp: None,
            value,
        }
    }
}

/// Crosshair visibility and vertical snapping policy matching Lightweight
/// Charts `CrosshairMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CrosshairMode {
    /// Free vertical crosshair line; horizontal snaps to the nearest bar center.
    #[default]
    Normal,
    /// Strong magnet: always snaps vertically to the nearest OHLC/series value
    /// on the hovered bar.
    Magnet,
    /// Weak magnet: snaps vertically when within 28 logical pixels of a value.
    MagnetWeak,
    /// Hides the crosshair and suppresses crosshair callbacks.
    Hidden,
}

impl CrosshairMode {
    /// Returns `true` when vertical magnet snapping is active.
    #[must_use]
    pub const fn is_magnet(self) -> bool {
        matches!(self, Self::Magnet | Self::MagnetWeak)
    }

    /// Resolves the effective mode while the temporary magnet modifier
    /// (platform secondary key: `Cmd` on macOS, `Ctrl` on Windows/Linux) is
    /// held (temporarily engages strong [`CrosshairMode::Magnet`] unless
    /// [`CrosshairMode::Hidden`]). Avoids macOS `Ctrl+Click` context-menu
    /// conflict.
    #[must_use]
    pub const fn resolve_with_temporary_magnet(self, held: bool) -> Self {
        if held && !matches!(self, Self::Hidden) {
            Self::Magnet
        } else {
            self
        }
    }
}

/// Granular scroll, drag, kinetic, and trackpad axis-lock options matching
/// Lightweight Charts `handleScroll` semantics.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct HandleScrollOptions {
    /// Enables horizontal panning from mouse wheel / trackpad horizontal delta
    /// inside the plot area (default `true`).
    pub mouse_wheel_pan: bool,
    /// Enables click-and-drag panning inside the plot area (default `true`).
    pub pressed_mouse_move: bool,
    /// Enables damped kinetic coasting after releasing a plot drag (default `true`).
    pub kinetic: bool,
    /// Per-millisecond velocity retention factor for kinetic coasting; must be
    /// finite and strictly inside `(0.0, 1.0)` (default `0.997`).
    pub kinetic_damping: f64,
    /// Minimum movement in logical pixels from the press origin before a plot
    /// drag begins shifting bars or recording kinetic samples; `0.0` disables
    /// (default `3.0`).
    pub drag_deadzone_px: f64,
    /// When both horizontal and vertical wheel deltas exceed `0.1px` inside the
    /// plot area, locks the event to the dominant axis (default `true`).
    pub dominant_axis_lock: bool,
}

impl Default for HandleScrollOptions {
    fn default() -> Self {
        Self {
            mouse_wheel_pan: true,
            pressed_mouse_move: true,
            kinetic: true,
            kinetic_damping: 0.997,
            drag_deadzone_px: 3.0,
            dominant_axis_lock: true,
        }
    }
}

impl HandleScrollOptions {
    /// Sets [`Self::mouse_wheel_pan`] and returns `self`.
    #[must_use]
    pub const fn with_mouse_wheel_pan(mut self, enabled: bool) -> Self {
        self.mouse_wheel_pan = enabled;
        self
    }

    /// Sets [`Self::pressed_mouse_move`] and returns `self`.
    #[must_use]
    pub const fn with_pressed_mouse_move(mut self, enabled: bool) -> Self {
        self.pressed_mouse_move = enabled;
        self
    }

    /// Sets [`Self::kinetic`] and returns `self`.
    #[must_use]
    pub const fn with_kinetic(mut self, enabled: bool) -> Self {
        self.kinetic = enabled;
        self
    }

    /// Sets [`Self::kinetic_damping`] and returns `self`.
    #[must_use]
    pub const fn with_kinetic_damping(mut self, damping: f64) -> Self {
        self.kinetic_damping = damping;
        self
    }

    /// Sets [`Self::drag_deadzone_px`] and returns `self`.
    #[must_use]
    pub const fn with_drag_deadzone_px(mut self, pixels: f64) -> Self {
        self.drag_deadzone_px = pixels;
        self
    }

    /// Sets [`Self::dominant_axis_lock`] and returns `self`.
    #[must_use]
    pub const fn with_dominant_axis_lock(mut self, enabled: bool) -> Self {
        self.dominant_axis_lock = enabled;
        self
    }
}

/// Granular scaling, axis-drag, double-click reset/fit, and separator-drag
/// options matching Lightweight Charts `handleScale` semantics.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct HandleScaleOptions {
    /// Enables time-axis zooming from vertical wheel delta inside the plot area
    /// (default `true`).
    pub mouse_wheel: bool,
    /// When `true`, plot wheel zooming requires the platform secondary modifier
    /// (`Cmd` on macOS, `Ctrl` on Windows/Linux) (default `false`).
    pub wheel_zoom_requires_modifier: bool,
    /// Enables dragging the bottom time axis to stretch/compress bar spacing
    /// (default `true`).
    pub axis_pressed_mouse_move_time: bool,
    /// Enables dragging a vertical value axis to stretch/compress its range
    /// (default `true`).
    pub axis_pressed_mouse_move_price: bool,
    /// Enables wheel zooming directly over the bottom time axis (default `true`).
    pub axis_wheel_time: bool,
    /// Enables wheel zooming directly over a vertical value axis (default `true`).
    pub axis_wheel_price: bool,
    /// Enables double-clicking the time axis to restore default spacing/offset
    /// (default `true`).
    pub axis_double_click_reset_time: bool,
    /// Enables double-clicking a vertical value axis to restore auto-scaling
    /// (default `true`).
    pub axis_double_click_reset_price: bool,
    /// Enables double-clicking the plot area to run `fit_content()` (default `true`).
    pub plot_double_click_fit: bool,
    /// Enables dragging horizontal pane separators to resize panes (default `true`).
    pub pane_separator_drag: bool,
}

impl Default for HandleScaleOptions {
    fn default() -> Self {
        Self {
            mouse_wheel: true,
            wheel_zoom_requires_modifier: false,
            axis_pressed_mouse_move_time: true,
            axis_pressed_mouse_move_price: true,
            axis_wheel_time: true,
            axis_wheel_price: true,
            axis_double_click_reset_time: true,
            axis_double_click_reset_price: true,
            plot_double_click_fit: true,
            pane_separator_drag: true,
        }
    }
}

impl HandleScaleOptions {
    /// Sets [`Self::mouse_wheel`] and returns `self`.
    #[must_use]
    pub const fn with_mouse_wheel(mut self, enabled: bool) -> Self {
        self.mouse_wheel = enabled;
        self
    }

    /// Sets [`Self::wheel_zoom_requires_modifier`] and returns `self`.
    #[must_use]
    pub const fn with_wheel_zoom_requires_modifier(mut self, required: bool) -> Self {
        self.wheel_zoom_requires_modifier = required;
        self
    }

    /// Sets [`Self::axis_pressed_mouse_move_time`] and returns `self`.
    #[must_use]
    pub const fn with_axis_pressed_mouse_move_time(mut self, enabled: bool) -> Self {
        self.axis_pressed_mouse_move_time = enabled;
        self
    }

    /// Sets [`Self::axis_pressed_mouse_move_price`] and returns `self`.
    #[must_use]
    pub const fn with_axis_pressed_mouse_move_price(mut self, enabled: bool) -> Self {
        self.axis_pressed_mouse_move_price = enabled;
        self
    }

    /// Sets [`Self::axis_wheel_time`] and returns `self`.
    #[must_use]
    pub const fn with_axis_wheel_time(mut self, enabled: bool) -> Self {
        self.axis_wheel_time = enabled;
        self
    }

    /// Sets [`Self::axis_wheel_price`] and returns `self`.
    #[must_use]
    pub const fn with_axis_wheel_price(mut self, enabled: bool) -> Self {
        self.axis_wheel_price = enabled;
        self
    }

    /// Sets [`Self::axis_double_click_reset_time`] and returns `self`.
    #[must_use]
    pub const fn with_axis_double_click_reset_time(mut self, enabled: bool) -> Self {
        self.axis_double_click_reset_time = enabled;
        self
    }

    /// Sets [`Self::axis_double_click_reset_price`] and returns `self`.
    #[must_use]
    pub const fn with_axis_double_click_reset_price(mut self, enabled: bool) -> Self {
        self.axis_double_click_reset_price = enabled;
        self
    }

    /// Sets [`Self::plot_double_click_fit`] and returns `self`.
    #[must_use]
    pub const fn with_plot_double_click_fit(mut self, enabled: bool) -> Self {
        self.plot_double_click_fit = enabled;
        self
    }

    /// Sets [`Self::pane_separator_drag`] and returns `self`.
    #[must_use]
    pub const fn with_pane_separator_drag(mut self, enabled: bool) -> Self {
        self.pane_separator_drag = enabled;
        self
    }
}

/// Public interaction and behavior thresholds for [`crate::KLineChart`].
///
/// Time-scale defaults and clamping switches align with
/// Lightweight Charts v5.3.0 semantics. Layout constants and styling remain
/// owned by the renderer/style contract; this groups tunable interaction and
/// viewport rules without reading host globals.
///
/// # Examples
///
/// ```
/// use gpui_klinechart::prelude::*;
///
/// let options = ChartOptions::default()
///     .with_crosshair_mode(CrosshairMode::Magnet)
///     .with_fix_right_edge(true)
///     .with_default_bar_spacing(8.0);
///
/// assert_eq!(options.crosshair_mode, CrosshairMode::Magnet);
/// assert!(options.fix_right_edge);
/// assert_eq!(options.default_bar_spacing, 8.0);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ChartOptions {
    /// Value-axis padding fraction used by the initial automatic fit.
    pub default_value_padding: f64,
    /// Bar spacing restored by double-clicking the time axis (default `6.0`).
    pub default_bar_spacing: f64,
    /// Right offset in bar slots restored on reset/fit/realtime (default `5.0`).
    pub default_right_offset: f64,
    /// Smallest bar spacing allowed by zoom/drag clamping (default `0.005`).
    pub min_bar_spacing: f64,
    /// Largest bar spacing allowed by zoom/drag clamping; `0.0` uses dynamic
    /// `plot_width * 0.5` (default `0.0`).
    pub max_bar_spacing: f64,
    /// Locks the left scroll edge to the oldest bar (no leading blank space).
    pub fix_left_edge: bool,
    /// Locks the right scroll edge to the newest bar (`max_right_offset = 0`).
    pub fix_right_edge: bool,
    /// Keeps the visible time range constant when the chart width changes.
    pub lock_visible_time_range_on_resize: bool,
    /// Keeps the rightmost bar pinned while zooming instead of anchoring the
    /// cursor position.
    pub right_bar_stays_on_scroll: bool,
    /// Shifts the visible range forward when a new bar arrives while the latest
    /// bar is visible; when `false` or scrolled into history, keeps the
    /// currently viewed bars pinned.
    pub shift_visible_range_on_new_bar: bool,
    /// Enables high-density LOD conflation and sets the minimum bar-spacing
    /// floor (`1e-4` when enabled, `0.1` when disabled).
    pub enable_conflation: bool,
    /// Wheel/trackpad pixel delta per zoom step on the time axis.
    pub time_axis_wheel_step_px: f64,
    /// Fractional bar-spacing change per wheel zoom step.
    pub time_zoom_step_fraction: f64,
    /// Horizontal drag pixels that produce one e-fold time-axis stretch.
    pub time_drag_scale_px: f64,
    /// Value-axis zoom exponent per wheel pixel.
    pub value_wheel_zoom_per_pixel: f64,
    /// Maximum wheel delta magnitude applied per value-axis zoom event.
    pub value_wheel_max_pixels: f64,
    /// Base crosshair visibility and magnet snapping mode (default
    /// [`CrosshairMode::Normal`]).
    pub crosshair_mode: CrosshairMode,
    /// Enables built-in keyboard navigation (`Left`/`Right` pan, `Shift` for
    /// single-bar pan, `+`/`=`/`-` zoom, `Home`/`End` scroll) when the chart
    /// is focused and no host `on_key_down` callback consumes the event
    /// (default `true`).
    pub enable_keyboard_navigation: bool,
    /// Number of bars panned per `Left`/`Right` arrow keypress (default `5.0`,
    /// finite and strictly positive).
    pub keyboard_pan_bars: f64,
    /// Multiplicative zoom factor applied on `+`/`=` (and its reciprocal on
    /// `-`, default `1.2`, finite and strictly greater than `1.0`).
    pub keyboard_zoom_factor: f64,
    /// When `true`, emits [`crate::ChartEvent::PointerMoved`] on unconsumed
    /// pointer moves inside the chart bounds while no built-in drag or external
    /// capture is active (default `false`).
    pub emit_pointer_move_events: bool,
    /// Granular scroll, drag, kinetic, and dominant-axis-lock interaction
    /// controls.
    pub handle_scroll: HandleScrollOptions,
    /// Granular scaling, axis-drag, double-click, and separator-drag controls.
    pub handle_scale: HandleScaleOptions,
}

impl Default for ChartOptions {
    fn default() -> Self {
        Self {
            default_value_padding: 0.07,
            default_bar_spacing: DEFAULT_BAR_SPACING,
            default_right_offset: DEFAULT_RIGHT_OFFSET,
            min_bar_spacing: MIN_BAR_SPACING,
            max_bar_spacing: 0.0,
            fix_left_edge: false,
            fix_right_edge: false,
            lock_visible_time_range_on_resize: false,
            right_bar_stays_on_scroll: false,
            shift_visible_range_on_new_bar: true,
            enable_conflation: true,
            time_axis_wheel_step_px: 38.0,
            time_zoom_step_fraction: 0.1,
            time_drag_scale_px: 220.0,
            value_wheel_zoom_per_pixel: 0.0045,
            value_wheel_max_pixels: 120.0,
            crosshair_mode: CrosshairMode::Normal,
            enable_keyboard_navigation: true,
            keyboard_pan_bars: 5.0,
            keyboard_zoom_factor: 1.2,
            emit_pointer_move_events: false,
            handle_scroll: HandleScrollOptions::default(),
            handle_scale: HandleScaleOptions::default(),
        }
    }
}

impl ChartOptions {
    /// Sets [`Self::default_value_padding`] and returns `self`.
    #[must_use]
    pub const fn with_default_value_padding(mut self, value: f64) -> Self {
        self.default_value_padding = value;
        self
    }

    /// Sets [`Self::default_bar_spacing`] and returns `self`.
    #[must_use]
    pub const fn with_default_bar_spacing(mut self, value: f64) -> Self {
        self.default_bar_spacing = value;
        self
    }

    /// Sets [`Self::default_right_offset`] and returns `self`.
    #[must_use]
    pub const fn with_default_right_offset(mut self, value: f64) -> Self {
        self.default_right_offset = value;
        self
    }

    /// Sets [`Self::min_bar_spacing`] and returns `self`.
    #[must_use]
    pub const fn with_min_bar_spacing(mut self, value: f64) -> Self {
        self.min_bar_spacing = value;
        self
    }

    /// Sets [`Self::max_bar_spacing`] and returns `self`.
    #[must_use]
    pub const fn with_max_bar_spacing(mut self, value: f64) -> Self {
        self.max_bar_spacing = value;
        self
    }

    /// Sets [`Self::fix_left_edge`] and returns `self`.
    #[must_use]
    pub const fn with_fix_left_edge(mut self, enabled: bool) -> Self {
        self.fix_left_edge = enabled;
        self
    }

    /// Sets [`Self::fix_right_edge`] and returns `self`.
    #[must_use]
    pub const fn with_fix_right_edge(mut self, enabled: bool) -> Self {
        self.fix_right_edge = enabled;
        self
    }

    /// Sets [`Self::lock_visible_time_range_on_resize`] and returns `self`.
    #[must_use]
    pub const fn with_lock_visible_time_range_on_resize(mut self, enabled: bool) -> Self {
        self.lock_visible_time_range_on_resize = enabled;
        self
    }

    /// Sets [`Self::right_bar_stays_on_scroll`] and returns `self`.
    #[must_use]
    pub const fn with_right_bar_stays_on_scroll(mut self, enabled: bool) -> Self {
        self.right_bar_stays_on_scroll = enabled;
        self
    }

    /// Sets [`Self::shift_visible_range_on_new_bar`] and returns `self`.
    #[must_use]
    pub const fn with_shift_visible_range_on_new_bar(mut self, enabled: bool) -> Self {
        self.shift_visible_range_on_new_bar = enabled;
        self
    }

    /// Sets [`Self::enable_conflation`] and returns `self`.
    #[must_use]
    pub const fn with_enable_conflation(mut self, enabled: bool) -> Self {
        self.enable_conflation = enabled;
        self
    }

    /// Sets [`Self::crosshair_mode`] and returns `self`.
    #[must_use]
    pub const fn with_crosshair_mode(mut self, mode: CrosshairMode) -> Self {
        self.crosshair_mode = mode;
        self
    }

    /// Sets [`Self::enable_keyboard_navigation`] and returns `self`.
    #[must_use]
    pub const fn with_enable_keyboard_navigation(mut self, enabled: bool) -> Self {
        self.enable_keyboard_navigation = enabled;
        self
    }

    /// Sets [`Self::keyboard_pan_bars`] and returns `self`.
    #[must_use]
    pub const fn with_keyboard_pan_bars(mut self, bars: f64) -> Self {
        self.keyboard_pan_bars = bars;
        self
    }

    /// Sets [`Self::keyboard_zoom_factor`] and returns `self`.
    #[must_use]
    pub const fn with_keyboard_zoom_factor(mut self, factor: f64) -> Self {
        self.keyboard_zoom_factor = factor;
        self
    }

    /// Sets [`Self::emit_pointer_move_events`] and returns `self`.
    #[must_use]
    pub const fn with_emit_pointer_move_events(mut self, enabled: bool) -> Self {
        self.emit_pointer_move_events = enabled;
        self
    }

    /// Sets [`Self::handle_scroll`] and returns `self`.
    #[must_use]
    pub const fn with_handle_scroll(mut self, options: HandleScrollOptions) -> Self {
        self.handle_scroll = options;
        self
    }

    /// Sets [`Self::handle_scale`] and returns `self`.
    #[must_use]
    pub const fn with_handle_scale(mut self, options: HandleScaleOptions) -> Self {
        self.handle_scale = options;
        self
    }

    /// Validates finite, non-negative or strictly positive thresholds.
    pub(crate) fn validate(&self) -> Result<(), ChartError> {
        if !self.default_right_offset.is_finite() {
            return Err(ChartError::InvalidOption {
                field: "default_right_offset",
                value: self.default_right_offset,
            });
        }
        for (field, value) in [
            ("default_value_padding", self.default_value_padding),
            ("max_bar_spacing", self.max_bar_spacing),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(ChartError::InvalidOption { field, value });
            }
        }
        for (field, value) in [
            ("default_bar_spacing", self.default_bar_spacing),
            ("min_bar_spacing", self.min_bar_spacing),
            ("time_axis_wheel_step_px", self.time_axis_wheel_step_px),
            ("time_zoom_step_fraction", self.time_zoom_step_fraction),
            ("time_drag_scale_px", self.time_drag_scale_px),
            (
                "value_wheel_zoom_per_pixel",
                self.value_wheel_zoom_per_pixel,
            ),
            ("value_wheel_max_pixels", self.value_wheel_max_pixels),
            ("keyboard_pan_bars", self.keyboard_pan_bars),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(ChartError::InvalidOption { field, value });
            }
        }
        if !self.keyboard_zoom_factor.is_finite() || self.keyboard_zoom_factor <= 1.0 {
            return Err(ChartError::InvalidOption {
                field: "keyboard_zoom_factor",
                value: self.keyboard_zoom_factor,
            });
        }
        if self.default_bar_spacing < self.min_bar_spacing {
            return Err(ChartError::InvalidOption {
                field: "default_bar_spacing",
                value: self.default_bar_spacing,
            });
        }
        if self.max_bar_spacing > 0.0 && self.max_bar_spacing < self.min_bar_spacing {
            return Err(ChartError::InvalidOption {
                field: "max_bar_spacing",
                value: self.max_bar_spacing,
            });
        }
        if self.max_bar_spacing > 0.0 && self.default_bar_spacing > self.max_bar_spacing {
            return Err(ChartError::InvalidOption {
                field: "default_bar_spacing",
                value: self.default_bar_spacing,
            });
        }
        if self.time_zoom_step_fraction >= 1.0 {
            return Err(ChartError::InvalidOption {
                field: "time_zoom_step_fraction",
                value: self.time_zoom_step_fraction,
            });
        }
        if !self.handle_scroll.kinetic_damping.is_finite()
            || self.handle_scroll.kinetic_damping <= 0.0
            || self.handle_scroll.kinetic_damping >= 1.0
        {
            return Err(ChartError::InvalidOption {
                field: "handle_scroll.kinetic_damping",
                value: self.handle_scroll.kinetic_damping,
            });
        }
        if !self.handle_scroll.drag_deadzone_px.is_finite()
            || self.handle_scroll.drag_deadzone_px < 0.0
        {
            return Err(ChartError::InvalidOption {
                field: "handle_scroll.drag_deadzone_px",
                value: self.handle_scroll.drag_deadzone_px,
            });
        }
        Ok(())
    }
}
