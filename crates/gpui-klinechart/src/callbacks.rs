//! Host callbacks for viewport, crosshair, pointer interception, click,
//! context-menu, and keyboard events.

use std::rc::Rc;

use gpui_kit::{KeyDownEvent, Modifiers, MouseButton, Pixels, Point};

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
    /// returned from `Down`) and immediately trigger auto-scale refit and
    /// `cx.notify()` in the same frame so hosts mutating `Rc<RefCell<Primitive>>`
    /// get zero-delay visual feedback.
    Consume,
    /// Continue built-in interaction while still immediately triggering
    /// auto-scale refit and `cx.notify()` (for example when hover state inside
    /// a primitive changed).
    PropagateAndRepaint,
}

/// Pointer, click, context-menu, or scroll event in chart domain coordinates.
///
/// This is a library-emitted output event constructed by [`crate::KLineChart`]
/// and passed to host callbacks.
#[derive(Debug, Clone)]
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
    /// Edge-triggered notification emitted once when the pointer transitions
    /// from inside the chart bounds to outside.
    PointerLeft,
}
