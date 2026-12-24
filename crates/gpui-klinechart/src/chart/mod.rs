//! GPUI chart component holding model, mounted series, primitives, styles, and repaint lifecycle.

pub mod actions;
mod api_data;
mod api_panes;
mod api_viewport;
mod events;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    App, Context, DispatchPhase, EventEmitter, FocusHandle, Focusable, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, OngoingScroll, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, canvas, div,
};

use crate::callbacks::{
    ChartEvent, CrosshairCallback, KeyCallback, PointerCallback, PointerInterceptCallback,
    ViewportCallback, ViewportChangeSource,
};
use crate::error::ChartError;
use crate::options::ChartOptions;
use crate::pane::PaneId;
use crate::render::{ChartRenderCache, paint_runtime};
use crate::runtime::ChartRuntime;

/// GPUI chart component backed by [`crate::core::ChartModel`] and explicit
/// [`crate::ChartStyle`] injection.
///
/// Mutating methods update the internal runtime and call `cx.notify()` so the
/// next frame repaints through `canvas` and [`crate::render::paint_chart`].
/// Painting is read-only and never mutates state inside callbacks.
pub struct KLineChart {
    state: Rc<RefCell<ChartRuntime>>,
    on_viewport_change: Option<ViewportCallback>,
    on_crosshair_change: Option<CrosshairCallback>,
    on_pointer_event: Option<PointerInterceptCallback>,
    on_click: Option<PointerCallback>,
    on_context_menu: Option<PointerCallback>,
    on_key_down: Option<KeyCallback>,
    last_viewport: Option<(f64, f64)>,
    last_crosshair: Option<Option<(PaneId, i64, f64)>>,
    pending_viewport_source: Rc<Cell<Option<ViewportChangeSource>>>,
    focus_handle: OnceCell<FocusHandle>,
    ongoing_scroll: OngoingScroll,
    render_cache: Rc<ChartRenderCache>,
    batch_depth: u32,
    batch_dirty: bool,
    batch_flush_listeners: bool,
}

impl EventEmitter<ChartEvent> for KLineChart {}

impl Focusable for KLineChart {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus_handle.get_or_init(|| cx.focus_handle()).clone()
    }
}

/// Construction, options & batching.
impl KLineChart {
    /// Creates an empty chart with the default dark style and default options.
    #[must_use]
    pub fn new() -> Self {
        let runtime = ChartRuntime::new();
        let last_viewport = Some(runtime.viewport_snapshot());
        Self {
            state: Rc::new(RefCell::new(runtime)),
            on_viewport_change: None,
            on_crosshair_change: None,
            on_pointer_event: None,
            on_click: None,
            on_context_menu: None,
            on_key_down: None,
            last_viewport,
            last_crosshair: Some(None),
            pending_viewport_source: Rc::new(Cell::new(None)),
            focus_handle: OnceCell::new(),
            ongoing_scroll: OngoingScroll::default(),
            render_cache: Rc::new(ChartRenderCache::new()),
            batch_depth: 0,
            batch_dirty: false,
            batch_flush_listeners: false,
        }
    }

    /// Creates an empty chart with validated custom interaction options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidOption`] for non-finite or out-of-range
    /// thresholds.
    pub fn try_with_options(options: ChartOptions) -> Result<Self, ChartError> {
        options.validate()?;
        let runtime = ChartRuntime::with_options(options);
        let last_viewport = Some(runtime.viewport_snapshot());
        Ok(Self {
            state: Rc::new(RefCell::new(runtime)),
            on_viewport_change: None,
            on_crosshair_change: None,
            on_pointer_event: None,
            on_click: None,
            on_context_menu: None,
            on_key_down: None,
            last_viewport,
            last_crosshair: Some(None),
            pending_viewport_source: Rc::new(Cell::new(None)),
            focus_handle: OnceCell::new(),
            ongoing_scroll: OngoingScroll::default(),
            render_cache: Rc::new(ChartRenderCache::new()),
            batch_depth: 0,
            batch_dirty: false,
            batch_flush_listeners: false,
        })
    }

    /// Copy of the current interaction options.
    #[must_use]
    pub fn options(&self) -> ChartOptions {
        self.state.borrow().options.clone()
    }

    /// Provides scoped read-only access to the current [`ChartOptions`] without
    /// cloning.
    pub fn with_options<R>(&self, f: impl FnOnce(&ChartOptions) -> R) -> R {
        let state = self.state.borrow();
        f(&state.options)
    }

    /// Replaces interaction thresholds after validation and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidOption`] without mutating state when an
    /// option is invalid.
    pub fn try_set_options(
        &mut self,
        options: ChartOptions,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_options(options))
    }

    /// Returns the focus handle tracked by this chart's root element, creating
    /// it lazily if needed.
    ///
    /// Also implemented via [`gpui_kit::Focusable`].
    #[must_use]
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus_handle.get_or_init(|| cx.focus_handle()).clone()
    }

    /// Groups multiple chart mutations into a single listener-flush and repaint
    /// cycle. Supports nested batches; if no mutation inside the batch altered
    /// state, no repaint is scheduled.
    pub fn batch<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> R {
        self.batch_depth = self.batch_depth.saturating_add(1);
        let result = f(self, cx);
        self.batch_depth = self.batch_depth.saturating_sub(1);
        if self.batch_depth == 0 && self.batch_dirty {
            self.batch_dirty = false;
            let flush = std::mem::take(&mut self.batch_flush_listeners);
            if flush {
                self.flush_listeners(cx);
            }
            cx.notify();
        }
        result
    }

    fn mark_dirty(&mut self, cx: &mut Context<Self>, flush_listeners: bool) {
        if self.batch_depth > 0 {
            self.batch_dirty = true;
            self.batch_flush_listeners |= flush_listeners;
            return;
        }
        if flush_listeners {
            self.flush_listeners(cx);
        }
        cx.notify();
    }

    fn mutate_result<T>(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut ChartRuntime) -> Result<T, ChartError>,
    ) -> Result<T, ChartError> {
        let result = mutate(&mut self.state.borrow_mut());
        if result.is_ok() {
            self.mark_dirty(cx, true);
        }
        result
    }

    pub(super) fn notify_after_change(&mut self, cx: &mut Context<Self>) {
        self.mark_dirty(cx, true);
    }

    pub(super) fn notify_after_user_change(&mut self, cx: &mut Context<Self>) {
        self.pending_viewport_source
            .set(Some(ViewportChangeSource::User));
        self.mark_dirty(cx, true);
    }

    fn flush_listeners(&mut self, cx: &mut Context<Self>) {
        let (viewport, crosshair) = {
            let state = self.state.borrow();
            (state.viewport_snapshot(), state.crosshair_snapshot())
        };
        let source = self
            .pending_viewport_source
            .take()
            .unwrap_or(ViewportChangeSource::Programmatic);
        if self.last_viewport != Some(viewport) {
            self.last_viewport = Some(viewport);
            if let Some(callback) = self.on_viewport_change.clone() {
                callback(viewport.0, viewport.1);
            }
            cx.emit(ChartEvent::ViewportChanged {
                bar_spacing: viewport.0,
                right_offset: viewport.1,
                source,
            });
        }
        if self.last_crosshair != Some(crosshair.clone()) {
            self.last_crosshair = Some(crosshair.clone());
            if let Some(callback) = self.on_crosshair_change.clone() {
                callback(crosshair.clone());
            }
            cx.emit(ChartEvent::CrosshairChanged(crosshair));
        }
    }
}

impl Default for KLineChart {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for KLineChart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kinetic_active = {
            let mut state = self.state.borrow_mut();
            let now = state.elapsed_ms();
            state.step_kinetic(now)
        };
        if kinetic_active {
            self.pending_viewport_source
                .set(Some(ViewportChangeSource::User));
            let entity_id = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(entity_id));
        }
        self.flush_listeners(cx);
        let cursor = self.state.borrow().cursor_style();
        let state_prepaint = self.state.clone();
        let state_paint = self.state.clone();
        let render_cache_prepaint = self.render_cache.clone();
        let render_cache_paint = self.render_cache.clone();
        let pending_viewport_source_prepaint = self.pending_viewport_source.clone();
        let entity_id = cx.entity_id();
        let weak_chart = cx.entity().downgrade();
        let focus_handle = self.focus_handle(cx);
        div()
            .id(("kline-chart", cx.entity_id()))
            .key_context(actions::KLINE_CHART_KEY_CONTEXT)
            .track_focus(&focus_handle)
            .cursor(cursor)
            .size_full()
            .on_action(cx.listener(Self::on_action_pan_left))
            .on_action(cx.listener(Self::on_action_pan_right))
            .on_action(cx.listener(Self::on_action_pan_left_step))
            .on_action(cx.listener(Self::on_action_pan_right_step))
            .on_action(cx.listener(Self::on_action_page_left))
            .on_action(cx.listener(Self::on_action_page_right))
            .on_action(cx.listener(Self::on_action_zoom_in))
            .on_action(cx.listener(Self::on_action_zoom_out))
            .on_action(cx.listener(Self::on_action_reset_view))
            .on_action(cx.listener(Self::on_action_scroll_to_oldest))
            .on_action(cx.listener(Self::on_action_scroll_to_realtime))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_hover(cx.listener(Self::on_hover))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::end_drag))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::end_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_drag_out))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::end_drag_out))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::end_drag_out))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        let mut state = state_prepaint.borrow_mut();
                        let before = state.viewport_snapshot();
                        let had_pending_fit = state.fit_content_pending;
                        let next_sf = f64::from(window.scale_factor().max(1.0));
                        let sf_changed = (state.scale_factor - next_sf).abs() > 1e-6;
                        state.scale_factor = next_sf;
                        state.set_bounds(bounds);
                        if sf_changed && state.options.enable_conflation {
                            let _ = state.refit_auto_panes();
                        }
                        if state.has_left_value_axis() && state.pointer.drag.is_none() {
                            let sig = state.left_axis_width_signature();
                            if sig != state.left_axis_width_sig {
                                let had_prev = state.left_axis_width_sig.is_some();
                                let measured = crate::render::measure_runtime_left_value_axis_width(
                                    &state,
                                    render_cache_prepaint.text_cache(),
                                    window,
                                );
                                let target = if had_prev {
                                    crate::layout::stabilize_value_axis_width(
                                        state.left_value_axis_width,
                                        measured,
                                    )
                                } else {
                                    measured
                                };
                                state.set_left_value_axis_width(target);
                                state.left_axis_width_sig = state.left_axis_width_signature();
                            }
                        }
                        if state.style.show_value_axis && state.pointer.drag.is_none() {
                            let sig = state.axis_width_signature();
                            if sig != state.axis_width_sig {
                                let had_prev = state.axis_width_sig.is_some();
                                let measured = crate::render::measure_runtime_value_axis_width(
                                    &state,
                                    render_cache_prepaint.text_cache(),
                                    window,
                                );
                                let target = if had_prev {
                                    crate::layout::stabilize_value_axis_width(
                                        state.value_axis_width,
                                        measured,
                                    )
                                } else {
                                    measured
                                };
                                state.set_value_axis_width(target);
                                state.axis_width_sig = state.axis_width_signature();
                            }
                        }
                        if state.viewport_snapshot() != before {
                            let src = if had_pending_fit {
                                ViewportChangeSource::Programmatic
                            } else {
                                ViewportChangeSource::Resize
                            };
                            pending_viewport_source_prepaint.set(Some(src));
                            // `cx.notify()` invoked synchronously during draw/prepaint is wiped by
                            // GPUI's `Window::draw` (`dirty_views.clear()`), so schedule on the
                            // next frame to flush viewport listeners and repaint cleanly.
                            window.on_next_frame(move |_, cx| cx.notify(entity_id));
                        }
                        drop(state);
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| {
                        let weak_for_move = weak_chart.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let hitbox_hovered = hitbox.is_hovered_at(event.position, window);
                                let _ = weak_for_move.update(cx, |chart, cx| {
                                    chart.on_mouse_move(event, hitbox_hovered, window, cx);
                                });
                            }
                        });
                        let state = state_paint.borrow();
                        paint_runtime(&state, &render_cache_paint, bounds, window, cx);
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
#[path = "../chart_entity_tests/mod.rs"]
mod entity_tests;
