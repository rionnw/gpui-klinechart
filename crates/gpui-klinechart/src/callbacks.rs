//! Host callbacks for viewport, crosshair, pointer interception, click,
//! context-menu, and keyboard events.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{KeyDownEvent, Modifiers, MouseButton, Pixels, Point};
use gpui_klinechart_core::{Bar, TimeProjection, ValueProjection};

use crate::layout::timestamp_to_screen_x_in_slice;
use crate::options::CrosshairMode;
use crate::pane::PaneId;
use crate::primitive::{PrimitiveHit, PrimitiveId};

/// Host callback invoked when the horizontal time viewport changes.
///
/// Receives `(bar_spacing, right_offset)`. The callback may capture host state
/// such as timezone or viewport bookkeeping.
pub type ViewportCallback = Rc<dyn Fn(f64, f64)>;

/// Host callback invoked when the crosshair snapshot changes.
///
/// Receives `Some((pane, timestamp, value))` for the nearest visible bar on
/// the hovered pane, or `None` when the cursor leaves the plot value area.
pub type CrosshairCallback = Rc<dyn Fn(Option<(PaneId, i64, f64)>)>;

/// Logical chart region under a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChartHitRegion {
    /// Inside a pane's plot rectangle.
    Plot,
    /// Inside a pane's right vertical value axis.
    ValueAxis,
    /// Inside a pane's left vertical value axis.
    LeftValueAxis,
    /// Inside the bottom time axis (including any reserved marks band).
    TimeAxis,
    /// Near a horizontal separator between panes.
    Separator,
    /// Outside the interactive chart regions.
    Outside,
}

/// Kind of pointer or scroll event delivered to host callbacks.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PointerEventKind {
    /// Mouse button pressed inside the chart.
    Down,
    /// Pointer moved.
    Move,
    /// Mouse button released.
    Up,
    /// Edge-triggered notification emitted once when the pointer transitions
    /// from inside the chart bounds to outside.
    Leave,
    /// Synthesized left-button click (`drag_distance <= 3px`, `click_count == 1`).
    Click,
    /// Synthesized left-button double click (`drag_distance <= 3px`, `click_count >= 2`;
    /// mutually exclusive with `Click` on the second release).
    DoubleClick,
    /// Unconsumed right-button press opening a host context menu.
    ContextMenu,
    /// Scroll wheel event with logical-pixel deltas computed from
    /// `event.delta.pixel_delta(window.line_height())`.
    Scroll {
        /// Horizontal scroll delta in logical pixels.
        delta_x: f64,
        /// Vertical scroll delta in logical pixels.
        delta_y: f64,
    },
}

/// Action returned by [`PointerInterceptCallback`] to control built-in chart
/// interaction and synchronous repaint/refit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PointerAction {
    /// Continue built-in pan/zoom/scale and observer callbacks without forcing
    /// an extra repaint.
    #[default]
    Propagate,
    /// Suppress built-in interaction (entering external pointer capture when
    /// returned from `Down`) and immediately trigger repaint and auto-scale
    /// refit (`MouseMove` refits only panes with primitive autoscale
    /// contributions, including clearing stale ones; `Down`/`Up`/`KeyDown`
    /// perform full refits) in the same frame so hosts mutating
    /// `Rc<RefCell<Primitive>>` get zero-delay visual feedback.
    Consume,
    /// Continue built-in interaction while still immediately triggering
    /// repaint and auto-scale refit (`MouseMove` refits only panes with
    /// primitive autoscale contributions, including clearing stale ones;
    /// `Down`/`Up`/`KeyDown` perform full refits), for example when hover
    /// state inside a primitive changed.
    PropagateAndRepaint,
}

pub(crate) type CachedViewTimestamps = Arc<(Vec<i64>, (Option<i64>, Option<i64>))>;

/// Pointer, click, context-menu, or scroll event in chart domain coordinates.
///
/// This is a library-emitted output event constructed by [`crate::KLineChart`]
/// and passed to host callbacks.
#[derive(Clone)]
#[non_exhaustive]
pub struct ChartPointerEvent {
    /// Event kind.
    pub kind: PointerEventKind,
    /// Mouse button associated with press/release/click/context-menu events.
    pub button: Option<MouseButton>,
    /// Active keyboard modifiers (Shift, Control, Alt, Platform).
    pub modifiers: Modifiers,
    /// Chart region under `window_position`.
    pub region: ChartHitRegion,
    /// Target pane for [`ChartHitRegion::Plot`], [`ChartHitRegion::ValueAxis`],
    /// and [`ChartHitRegion::LeftValueAxis`] (`O(1)` clone via `Arc<str>`);
    /// `None` for other regions.
    pub pane: Option<PaneId>,
    /// Pointer position in GPUI window coordinates.
    pub window_position: Point<Pixels>,
    /// Pointer position in chart-local coordinates relative to the container
    /// origin, or `None` before layout.
    pub local_position: Option<Point<Pixels>>,
    /// Continuous logical bar index at `window_position.x`, if a time
    /// projection exists.
    pub logical_index: Option<f64>,
    /// Interpolated or exact bar timestamp corresponding to `logical_index`.
    pub timestamp: Option<i64>,
    /// Raw un-transformed value in `pane`'s vertical scale (`None` outside
    /// value panes).
    pub value: Option<f64>,
    /// Topmost mounted [`crate::Primitive`] hit under `window_position`, if any.
    pub hit: Option<(PrimitiveId, PrimitiveHit)>,
    pub(crate) value_projection: Option<ValueProjection>,
    pub(crate) container_origin_y: Option<f64>,
    pub(crate) time_projection: Option<TimeProjection>,
    pub(crate) container_origin_x: Option<f64>,
    pub(crate) view_timestamps: Option<CachedViewTimestamps>,
    pub(crate) nearest_bar: Option<Bar>,
    pub(crate) inferred_bar_step_ms: Option<i64>,
    pub(crate) effective_crosshair_mode: CrosshairMode,
}

impl fmt::Debug for ChartPointerEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChartPointerEvent")
            .field("kind", &self.kind)
            .field("button", &self.button)
            .field("modifiers", &self.modifiers)
            .field("region", &self.region)
            .field("pane", &self.pane)
            .field("window_position", &self.window_position)
            .field("local_position", &self.local_position)
            .field("logical_index", &self.logical_index)
            .field("timestamp", &self.timestamp)
            .field("value", &self.value)
            .field("hit", &self.hit)
            .finish()
    }
}

impl ChartPointerEvent {
    /// Projects `value` onto window-space vertical coordinates using the target
    /// pane's active scale projection, matching [`Self::window_position`] and
    /// [`crate::KLineChart::value_to_y`].
    ///
    /// On [`ChartHitRegion::LeftValueAxis`], the projection uses the pane's
    /// [`crate::ValueScaleId::Left`] scale; on [`ChartHitRegion::Plot`] and
    /// [`ChartHitRegion::ValueAxis`], it uses the pane's primary
    /// [`crate::ValueScaleId::Right`] scale. Returns `None` outside value
    /// panes, before layout, or when `value` cannot be projected.
    #[must_use]
    pub fn value_to_y(&self, value: f64) -> Option<f64> {
        self.value_projection?.value_to_y(value)
    }

    /// Projects `value` onto chart-local vertical coordinates relative to the
    /// container origin, matching [`Self::local_position`] and
    /// [`crate::KLineChart::value_to_local_y`].
    ///
    /// On [`ChartHitRegion::LeftValueAxis`], the projection uses the pane's
    /// [`crate::ValueScaleId::Left`] scale; on [`ChartHitRegion::Plot`] and
    /// [`ChartHitRegion::ValueAxis`], it uses the pane's primary
    /// [`crate::ValueScaleId::Right`] scale. Returns `None` outside value
    /// panes, before layout, or when `value` cannot be projected.
    #[must_use]
    pub fn value_to_local_y(&self, value: f64) -> Option<f64> {
        Some(self.value_projection?.value_to_y(value)? - self.container_origin_y?)
    }

    /// Projects a continuous logical bar index onto window-space horizontal
    /// coordinates matching [`Self::window_position`] and
    /// [`crate::KLineChart::logical_to_x`].
    #[must_use]
    pub fn logical_to_x(&self, logical_index: f64) -> Option<f64> {
        self.time_projection?.logical_to_x(logical_index)
    }

    /// Projects a continuous logical bar index onto chart-local horizontal
    /// coordinates matching [`Self::local_position`] and
    /// [`crate::KLineChart::logical_to_local_x`].
    #[must_use]
    pub fn logical_to_local_x(&self, logical_index: f64) -> Option<f64> {
        Some(self.time_projection?.logical_to_x(logical_index)? - self.container_origin_x?)
    }

    /// Projects `timestamp` onto window-space horizontal coordinates using the
    /// active view timeline captured when this event was created (exact match,
    /// interior linear interpolation, or edge extrapolation).
    #[must_use]
    pub fn time_to_x(&self, timestamp: i64) -> Option<f64> {
        let proj = self.time_projection.as_ref()?;
        let (timestamps, edge_steps) = self.view_timestamps.as_deref()?;
        timestamp_to_screen_x_in_slice(timestamps.as_slice(), *edge_steps, proj, timestamp)
    }

    /// Projects `timestamp` onto chart-local horizontal coordinates relative
    /// to the container origin, matching [`Self::local_position`] and
    /// [`crate::KLineChart::time_to_local_x`].
    #[must_use]
    pub fn time_to_local_x(&self, timestamp: i64) -> Option<f64> {
        Some(self.time_to_x(timestamp)? - self.container_origin_x?)
    }

    /// Returns the nearest visible view [`Bar`] under this pointer event's
    /// horizontal position, or `None` when the chart is empty, before layout,
    /// or in pure scalar main-series mode.
    ///
    /// Allows overlays and drawing helpers (such as magnet snapping) to inspect
    /// OHLC prices directly from the event without mirroring a duplicate
    /// `BarStore`.
    #[must_use]
    pub const fn nearest_bar(&self) -> Option<Bar> {
        self.nearest_bar
    }

    /// Returns the inferred bar interval step in Unix milliseconds derived from
    /// the active view timeline, if at least two bars are present.
    #[must_use]
    pub const fn inferred_bar_step_ms(&self) -> Option<i64> {
        self.inferred_bar_step_ms
    }

    /// Returns the effective [`CrosshairMode`] active when this event was
    /// generated (after applying any temporary platform secondary-key magnet).
    #[must_use]
    pub const fn effective_crosshair_mode(&self) -> CrosshairMode {
        self.effective_crosshair_mode
    }
}

/// Primary pointer/scroll interceptor invoked before built-in chart pan/zoom
/// and before observer callbacks.
pub type PointerInterceptCallback = Rc<dyn Fn(&ChartPointerEvent) -> PointerAction>;

/// Read-only observer callback for unconsumed click and context-menu events.
pub type PointerCallback = Rc<dyn Fn(&ChartPointerEvent)>;

/// Keyboard callback invoked when the focused chart receives a
/// [`gpui_kit::KeyDownEvent`].
///
/// Return `true` when the key was handled to stop GPUI event propagation,
/// refresh auto-scaled panes, and trigger a same-frame repaint (for example
/// after mutating an `Rc<RefCell<Primitive>>`). Return `false` to let the
/// event propagate without repainting.
pub type KeyCallback = Rc<dyn Fn(&KeyDownEvent) -> bool>;

/// Origin of a horizontal viewport change emitted in
/// [`ChartEvent::ViewportChanged`].
///
/// Hosts implementing multi-chart viewport sync or viewport persistence can
/// filter on [`Self::User`] to ignore echoed programmatic updates and layout
/// resizes without external recursion-depth counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ViewportChangeSource {
    /// Initiated by direct user input (drag pan, wheel zoom, double-click
    /// reset, keyboard navigation, or kinetic coasting).
    User,
    /// Initiated by a host programmatic API call (`try_set_logical_range`,
    /// `try_set_visible_time_range`, `fit_content`, `try_set_bars`, etc.).
    Programmatic,
    /// Caused by container layout or resize during prepaint.
    Resize,
}

/// Native GPUI events emitted by [`crate::KLineChart`] via
/// [`gpui_kit::EventEmitter`].
///
/// Events are emitted alongside the legacy single-slot callback setters
/// (`set_on_viewport_change`, `set_on_crosshair_change`, `set_on_click`,
/// `set_on_context_menu`, `set_on_pointer_event`).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ChartEvent {
    /// The horizontal time viewport changed to `(bar_spacing, right_offset)`.
    ViewportChanged {
        /// Horizontal distance between adjacent bar centers in logical pixels.
        bar_spacing: f64,
        /// Right offset in bar slots past the latest bar.
        right_offset: f64,
        /// Origin of this viewport change.
        source: ViewportChangeSource,
    },
    /// The local crosshair snapshot changed (never emitted by
    /// `set_external_crosshair` or `try_set_pinned_crosshair`).
    CrosshairChanged(Option<(PaneId, i64, f64)>),
    /// Unconsumed left-button single click (`drag_distance <= 3px`, `click_count == 1`).
    Clicked(ChartPointerEvent),
    /// Unconsumed left-button double click (`drag_distance <= 3px`, `click_count >= 2`).
    DoubleClicked(ChartPointerEvent),
    /// Unconsumed right-button press opening a host context menu.
    ContextMenu(ChartPointerEvent),
    /// Unconsumed pointer move inside chart bounds while no built-in drag or
    /// external capture is active (emitted only when
    /// [`crate::ChartOptions::emit_pointer_move_events`] is `true`).
    PointerMoved(ChartPointerEvent),
    /// Edge-triggered notification emitted once when the pointer transitions
    /// from inside the chart bounds to outside.
    PointerLeft,
}
