//! Styling, crosshair, callback setters, and GPUI pointer/key/scroll handlers for [`KLineChart`].

use gpui_kit::base::OngoingScrollExt as _;
use gpui_kit::{
    App, Context, CursorStyle, KeyDownEvent, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, OngoingScroll, Pixels, ScrollDelta, ScrollEvent,
    Window, point, px,
};

use crate::callbacks::{
    ChartEvent, ChartPointerEvent, CrosshairCallback, KeyCallback, PointerAction, PointerCallback,
    PointerEventKind, PointerInterceptCallback, ViewportCallback,
};
use crate::error::ChartError;
use crate::interaction::ActiveDrag;
use crate::options::{CrosshairMode, PinnedCrosshair};
use crate::runtime::crosshair::mouse_up_out_temporary_magnet;
use crate::style::{ChartStyle, ChartStyleOverrides};

use super::KLineChart;
use super::actions::{
    PageLeft, PageRight, PanLeft, PanLeftStep, PanRight, PanRightStep, ResetView, ScrollToOldest,
    ScrollToRealtime, ZoomIn, ZoomOut,
};

#[inline]
fn is_magnet_modifier(modifiers: &Modifiers, cx: &App) -> bool {
    modifiers.secondary(cx)
}

/// Styling, crosshair & event callbacks.
impl KLineChart {
    /// Revision incremented whenever the effective style changes.
    #[must_use]
    pub fn style_revision(&self) -> u64 {
        self.state.borrow().style_revision
    }

    /// Copy of the current chart style.
    #[must_use]
    pub fn style(&self) -> ChartStyle {
        self.state.borrow().style.clone()
    }

    /// Provides scoped read-only access to the current [`ChartStyle`] without
    /// cloning.
    pub fn with_style<R>(&self, f: impl FnOnce(&ChartStyle) -> R) -> R {
        let state = self.state.borrow();
        f(&state.style)
    }

    /// Replaces the complete chart style, validates it, invalidates style
    /// revision, re-resolves line styles, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Style`] and preserves the previous style when
    /// validation fails.
    pub fn try_set_style(
        &mut self,
        style: ChartStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_style(style))
    }

    /// Applies partial [`ChartStyleOverrides`] on top of the current style and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::Style`] and preserves the previous style when
    /// validation fails.
    pub fn try_apply_style_overrides(
        &mut self,
        overrides: &ChartStyleOverrides,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_apply_style_overrides(overrides))
    }

    /// Configured base crosshair mode (before temporary platform secondary-key
    /// magnet: `Cmd` on macOS, `Ctrl` on Windows/Linux).
    #[must_use]
    pub fn crosshair_mode(&self) -> CrosshairMode {
        self.state.borrow().crosshair_mode()
    }

    /// Effective crosshair mode after applying temporary platform secondary-key
    /// magnet (`Cmd` on macOS, `Ctrl` on Windows/Linux).
    #[must_use]
    pub fn effective_crosshair_mode(&self) -> CrosshairMode {
        self.state.borrow().effective_crosshair_mode()
    }

    /// Whether temporary platform secondary-key magnet snapping (`Cmd` on
    /// macOS, `Ctrl` on Windows/Linux) is currently engaged.
    #[must_use]
    pub fn temporary_magnet_active(&self) -> bool {
        self.state.borrow().temporary_magnet_active()
    }

    /// Sets or clears an explicit cursor override applied over empty plot
    /// regions (and during external pointer capture when no primitive hover
    /// cursor is active). Axis resize and pane separator cursors stay intact.
    pub fn set_cursor_override(&mut self, cursor: Option<CursorStyle>, cx: &mut Context<Self>) {
        if self.state.borrow_mut().set_cursor_override(cursor) {
            cx.notify();
        }
    }

    /// Updates the base crosshair mode, notifies crosshair listeners, and
    /// repaints when changed.
    pub fn set_crosshair_mode(&mut self, mode: CrosshairMode, cx: &mut Context<Self>) {
        let changed = self.state.borrow_mut().set_crosshair_mode(mode);
        if changed {
            self.notify_after_change(cx);
        }
    }

    /// Timestamp currently driving the synchronized external crosshair overlay,
    /// or `None` when cleared.
    #[must_use]
    pub fn external_crosshair(&self) -> Option<i64> {
        self.state.borrow().external_crosshair()
    }

    /// Sets or clears the synchronized external crosshair timestamp for linked
    /// multi-chart views.
    ///
    /// When no local cursor is active inside this chart, the renderer draws a
    /// vertical guide line and time badge at the containing bar (unless
    /// [`CrosshairMode::Hidden`]). Never invokes `on_crosshair_change` so
    /// linked charts cannot trigger feedback loops.
    pub fn set_external_crosshair(&mut self, timestamp: Option<i64>, cx: &mut Context<Self>) {
        if self.state.borrow_mut().set_external_crosshair(timestamp) {
            self.mark_dirty(cx, false);
        }
    }

    /// Current programmatically pinned crosshair specification, if any.
    #[must_use]
    pub fn pinned_crosshair(&self) -> Option<PinnedCrosshair> {
        self.state.borrow().pinned_crosshair()
    }

    /// Sets or clears a programmatically pinned crosshair that takes precedence
    /// over both live cursor hover and synchronized external crosshairs.
    ///
    /// If the target pane is removed or both `value` and `timestamp` fall
    /// outside the visible plot range, rendering falls back to the live cursor
    /// or external crosshair. Never invokes `on_crosshair_change` or emits
    /// [`ChartEvent::CrosshairChanged`].
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::InvalidOption`] when `value` is non-finite without
    /// mutating state.
    pub fn try_set_pinned_crosshair(
        &mut self,
        pinned: Option<PinnedCrosshair>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let changed = self.state.borrow_mut().try_set_pinned_crosshair(pinned)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(())
    }

    /// Clears the programmatically pinned crosshair and restores live tracking.
    /// Returns `true` when a pinned crosshair was previously active.
    pub fn clear_pinned_crosshair(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self
            .state
            .borrow_mut()
            .try_set_pinned_crosshair(None)
            .expect("clearing pinned crosshair is infallible");
        if changed {
            self.mark_dirty(cx, false);
        }
        changed
    }

    /// Installs or clears the horizontal viewport change callback.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. The callback runs after pointer/wheel
    /// panning, zooming, layout fits, and programmatic view mutations that
    /// change `(bar_spacing, right_offset)`.
    pub fn set_on_viewport_change(&mut self, callback: Option<ViewportCallback>) {
        if callback.is_some() && self.batch_depth == 0 {
            self.last_viewport = Some(self.state.borrow().viewport_snapshot());
        }
        self.on_viewport_change = callback;
    }

    /// Installs or clears the crosshair change callback.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. The callback receives `None` when the
    /// cursor leaves the plot area.
    pub fn set_on_crosshair_change(&mut self, callback: Option<CrosshairCallback>) {
        if callback.is_some() && self.batch_depth == 0 {
            self.last_crosshair = Some(self.state.borrow().crosshair_snapshot());
        }
        self.on_crosshair_change = callback;
    }

    /// Installs or clears the primary pointer/scroll interceptor invoked before
    /// built-in chart pan/zoom/scale and observer callbacks.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. Returning [`PointerAction::Consume`] on
    /// `Down` enters external pointer capture until the matching `Up` /
    /// `mouse_up_out` event; returning [`PointerAction::Consume`] or
    /// [`PointerAction::PropagateAndRepaint`] triggers an immediate repaint and
    /// auto-scale refit (`MouseMove` refits only panes with primitive autoscale
    /// contributions, including clearing stale ones; `Down`/`Up`/`KeyDown`
    /// perform full refits) in the same frame.
    pub fn set_on_pointer_event(&mut self, callback: Option<PointerInterceptCallback>) {
        self.on_pointer_event = callback;
    }

    /// Installs or clears the read-only observer invoked on unconsumed
    /// left-button `Click` / `DoubleClick` events.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener.
    pub fn set_on_click(&mut self, callback: Option<PointerCallback>) {
        self.on_click = callback;
    }

    /// Installs or clears the read-only observer invoked on unconsumed
    /// right-button `ContextMenu` events.
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener.
    pub fn set_on_context_menu(&mut self, callback: Option<PointerCallback>) {
        self.on_context_menu = callback;
    }

    /// Installs or clears the keyboard callback invoked when this chart holds
    /// focus and receives a [`gpui_kit::KeyDownEvent`].
    ///
    /// This is a single-slot setter: installing a new callback overwrites any
    /// previously registered listener. Returning `true` stops propagation,
    /// refreshes auto-scaled panes, and repaints in the same frame. When unset
    /// or returning `false`, built-in keyboard navigation runs if
    /// [`crate::ChartOptions::enable_keyboard_navigation`] is `true` and no
    /// Ctrl/Cmd/Alt modifier is held.
    pub fn set_on_key_down(&mut self, callback: Option<KeyCallback>) {
        self.on_key_down = callback;
    }

    fn dispatch_pointer_intercept(&self, event: &ChartPointerEvent) -> PointerAction {
        match &self.on_pointer_event {
            Some(cb) => cb(event),
            None => PointerAction::Propagate,
        }
    }

    pub(super) fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let allow = is_magnet_modifier(&event.modifiers, cx)
                && (state.pointer.cursor_local.is_some() || !state.pointer.drag.is_none());
            state.set_temporary_magnet(allow)
        };
        if changed {
            self.notify_after_change(cx);
        }
    }

    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(callback) = self.on_key_down.clone()
            && callback(event)
        {
            cx.stop_propagation();
            let _ = self.state.borrow_mut().refit_auto_panes();
            self.notify_after_change(cx);
            return;
        }
        let modifiers = &event.keystroke.modifiers;
        if modifiers.control || modifiers.platform {
            return;
        }
        let handled = self.state.borrow_mut().handle_key_navigation(
            event.keystroke.key.as_str(),
            modifiers.shift,
            modifiers.alt,
        );
        if handled {
            cx.stop_propagation();
            self.notify_after_user_change(cx);
        }
    }

    fn run_nav_action(
        &mut self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut crate::runtime::ChartRuntime),
    ) {
        let enabled = {
            let mut state = self.state.borrow_mut();
            if !state.options.enable_keyboard_navigation {
                false
            } else {
                action(&mut state);
                true
            }
        };
        if enabled {
            self.notify_after_user_change(cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn on_action_pan_left(
        &mut self,
        _: &PanLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let bars = state.options.keyboard_pan_bars;
            let _ = state.pan_by_bars(-bars);
        });
    }

    pub(super) fn on_action_pan_right(
        &mut self,
        _: &PanRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let bars = state.options.keyboard_pan_bars;
            let _ = state.pan_by_bars(bars);
        });
    }

    pub(super) fn on_action_pan_left_step(
        &mut self,
        _: &PanLeftStep,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let _ = state.pan_by_bars(-1.0);
        });
    }

    pub(super) fn on_action_pan_right_step(
        &mut self,
        _: &PanRightStep,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let _ = state.pan_by_bars(1.0);
        });
    }

    pub(super) fn on_action_page_left(
        &mut self,
        _: &PageLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let page = state
                .visible_logical_range()
                .map(|(from, to)| ((to - from).abs() * 0.8).max(1.0))
                .unwrap_or(state.options.keyboard_pan_bars);
            let _ = state.pan_by_bars(-page);
        });
    }

    pub(super) fn on_action_page_right(
        &mut self,
        _: &PageRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let page = state
                .visible_logical_range()
                .map(|(from, to)| ((to - from).abs() * 0.8).max(1.0))
                .unwrap_or(state.options.keyboard_pan_bars);
            let _ = state.pan_by_bars(page);
        });
    }

    pub(super) fn on_action_zoom_in(
        &mut self,
        _: &ZoomIn,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let factor = state.options.keyboard_zoom_factor;
            let _ = state.try_zoom_by(factor, None);
        });
    }

    pub(super) fn on_action_zoom_out(
        &mut self,
        _: &ZoomOut,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let factor = 1.0 / state.options.keyboard_zoom_factor;
            let _ = state.try_zoom_by(factor, None);
        });
    }

    pub(super) fn on_action_reset_view(
        &mut self,
        _: &ResetView,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            state.fit_content();
        });
    }

    pub(super) fn on_action_scroll_to_oldest(
        &mut self,
        _: &ScrollToOldest,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            let _ = state.scroll_to_oldest();
        });
    }

    pub(super) fn on_action_scroll_to_realtime(
        &mut self,
        _: &ScrollToRealtime,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_nav_action(cx, |state| {
            state.scroll_to_realtime();
        });
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fh = self.focus_handle(cx);
        window.focus(&fh, cx);
        let shift_changed = self
            .state
            .borrow_mut()
            .set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx));
        let (local, pointer_event) = {
            let state = self.state.borrow();
            let Some(local) = state.local_from_window(event.position) else {
                drop(state);
                if shift_changed {
                    self.notify_after_change(cx);
                }
                return;
            };
            if !state.point_in_bounds(local) {
                drop(state);
                if shift_changed {
                    self.notify_after_change(cx);
                }
                return;
            }
            let hit = state.hit_test_primitives(event.position);
            let kind = if event.button == MouseButton::Right {
                PointerEventKind::ContextMenu
            } else {
                PointerEventKind::Down
            };
            let pe = state.build_pointer_event(
                kind,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            );
            (local, pe)
        };

        let action = self.dispatch_pointer_intercept(&pointer_event);
        if action == PointerAction::Consume {
            let mut state = self.state.borrow_mut();
            if event.button != MouseButton::Right {
                state.pointer.drag = ActiveDrag::ExternalCapture {
                    button: event.button,
                };
                state.pointer.press_origin = (event.button == MouseButton::Left).then_some((
                    local.0,
                    local.1,
                    event.click_count,
                ));
                state.pointer.was_inside_bounds = true;
            }
            state.pointer.cursor_local = Some(local);
            state.pointer.hover_cursor = pointer_event.hit.as_ref().and_then(|(_, h)| h.cursor);
            let _ = state.refit_auto_panes();
            drop(state);
            self.notify_after_change(cx);
            return;
        }

        let mut force_notify = shift_changed;
        if action == PointerAction::PropagateAndRepaint {
            let _ = self.state.borrow_mut().refit_auto_panes();
            force_notify = true;
        }

        if event.button == MouseButton::Right {
            if let Some(cb) = &self.on_context_menu {
                cb(&pointer_event);
            }
            cx.emit(ChartEvent::ContextMenu(pointer_event));
            if force_notify {
                self.notify_after_change(cx);
            }
            return;
        }

        if event.button != MouseButton::Left {
            if force_notify {
                self.notify_after_change(cx);
            }
            return;
        }

        let changed = {
            let mut state = self.state.borrow_mut();
            state.pointer.was_inside_bounds = true;
            state.pointer.press_origin = Some((local.0, local.1, event.click_count));
            let now = state.elapsed_ms();
            state.begin_pointer_press(local, event.click_count, now)
        };
        if changed || force_notify {
            self.notify_after_user_change(cx);
        }
    }

    pub(super) fn on_hover(&mut self, hovered: &bool, window: &mut Window, cx: &mut Context<Self>) {
        if *hovered {
            return;
        }
        let (changed, was_inside, leave_event) = {
            let mut state = self.state.borrow_mut();
            if !state.pointer.drag.is_none() {
                return;
            }
            let was_inside = state.pointer.was_inside_bounds;
            let mut changed = was_inside;
            state.pointer.was_inside_bounds = false;
            if state.pointer.cursor_local.take().is_some() {
                changed = true;
            }
            if state.pointer.hover_cursor.take().is_some() {
                changed = true;
            }
            changed |= state.set_temporary_magnet(false);
            let pe = (was_inside && self.on_pointer_event.is_some()).then(|| {
                state.build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    window.modifiers(),
                    window.mouse_position(),
                    None,
                )
            });
            (changed, was_inside, pe)
        };
        let mut repaint = changed;
        if let Some(leave_event) = leave_event {
            let action = self.dispatch_pointer_intercept(&leave_event);
            if action != PointerAction::Propagate {
                let _ = self.state.borrow_mut().refit_auto_panes();
                repaint = true;
            }
        }
        if was_inside {
            cx.emit(ChartEvent::PointerLeft);
        }
        if repaint {
            self.notify_after_change(cx);
        }
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hitbox_hovered: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (local, is_inside, was_inside, drag_snapshot, pre_shift_changed, hit) = {
            let mut state = self.state.borrow_mut();
            let Some(local) = state.local_from_window(event.position) else {
                return;
            };
            let is_inside = hitbox_hovered && state.point_in_bounds(local);
            let drag = state.pointer.drag;
            let (pre_shift_changed, hit) = if is_inside
                && (drag.is_none() || matches!(drag, ActiveDrag::ExternalCapture { .. }))
            {
                let shift_changed =
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx));
                (shift_changed, state.hit_test_primitives(event.position))
            } else {
                (false, None)
            };
            (
                local,
                is_inside,
                state.pointer.was_inside_bounds,
                drag,
                pre_shift_changed,
                hit,
            )
        };

        // External pointer capture routes Move/implicit-Up exclusively to on_pointer_event.
        if let ActiveDrag::ExternalCapture { button } = drag_snapshot {
            let released = event.pressed_button != Some(button);
            let (shift_changed, pe) = {
                let mut state = self.state.borrow_mut();
                state.pointer.was_inside_bounds = is_inside;
                state.pointer.cursor_local = is_inside.then_some(local);
                state.pointer.hover_cursor = hit.as_ref().and_then(|(_, h)| h.cursor);
                let next_magnet = if released && !is_inside {
                    false
                } else {
                    is_magnet_modifier(&event.modifiers, cx)
                };
                let shift_changed = pre_shift_changed | state.set_temporary_magnet(next_magnet);
                if released {
                    state.pointer.drag = ActiveDrag::None;
                    state.pointer.press_origin = None;
                }
                let pe = state.build_pointer_event(
                    if released {
                        PointerEventKind::Up
                    } else {
                        PointerEventKind::Move
                    },
                    Some(button),
                    event.modifiers,
                    event.position,
                    hit,
                );
                (shift_changed, pe)
            };
            let action = self.dispatch_pointer_intercept(&pe);
            if released && !is_inside {
                if self.on_pointer_event.is_some() {
                    let leave_event = self.state.borrow().build_pointer_event(
                        PointerEventKind::Leave,
                        None,
                        event.modifiers,
                        event.position,
                        None,
                    );
                    let _ = self.dispatch_pointer_intercept(&leave_event);
                }
                cx.emit(ChartEvent::PointerLeft);
            }
            if released || shift_changed || action != PointerAction::Propagate {
                let mut state = self.state.borrow_mut();
                if released {
                    let _ = state.refit_auto_panes();
                } else if action == PointerAction::Consume {
                    let _ = state.refit_auto_panes_for_primitives();
                }
                drop(state);
                self.notify_after_change(cx);
            }
            return;
        }

        // Edge-triggered Leave when moving from inside bounds to outside with no active drag.
        if was_inside && !is_inside && drag_snapshot.is_none() {
            let leave_event = {
                let mut state = self.state.borrow_mut();
                state.pointer.was_inside_bounds = false;
                state.pointer.cursor_local = None;
                state.set_temporary_magnet(false);
                state.pointer.hover_cursor = None;
                state.build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                )
            };
            let action = self.dispatch_pointer_intercept(&leave_event);
            if action != PointerAction::Propagate {
                let _ = self.state.borrow_mut().refit_auto_panes();
            }
            cx.emit(ChartEvent::PointerLeft);
            self.notify_after_change(cx);
            return;
        }

        // Stay cleared while remaining outside bounds (or under an `.occlude()` sibling)
        // with no active drag so subsequent move events do not resurrect the crosshair.
        if !is_inside && drag_snapshot.is_none() {
            let changed = {
                let mut state = self.state.borrow_mut();
                let mut changed = state.pointer.was_inside_bounds;
                state.pointer.was_inside_bounds = false;
                if state.pointer.cursor_local.take().is_some() {
                    changed = true;
                }
                if state.pointer.hover_cursor.take().is_some() {
                    changed = true;
                }
                changed |= state.set_temporary_magnet(false);
                changed
            };
            if changed {
                self.notify_after_change(cx);
            }
            return;
        }

        let new_hover = hit.as_ref().and_then(|(_, h)| h.cursor);
        let (hover_changed, shift_changed, emit_move_events, move_event, move_hit) = {
            let mut state = self.state.borrow_mut();
            if drag_snapshot.is_none() || is_inside {
                state.pointer.was_inside_bounds = is_inside;
            }
            let hover_changed = state.pointer.hover_cursor != new_hover;
            state.pointer.hover_cursor = new_hover;
            let shift_changed = pre_shift_changed
                | if is_inside || !drag_snapshot.is_none() {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                } else {
                    false
                };
            let emit_move_events =
                state.options.emit_pointer_move_events && is_inside && drag_snapshot.is_none();
            let need_intercept =
                self.on_pointer_event.is_some() && (is_inside || !drag_snapshot.is_none());
            let (pe, move_hit) = if need_intercept {
                let move_hit = emit_move_events.then(|| hit.clone()).flatten();
                let pe = state.build_pointer_event(
                    PointerEventKind::Move,
                    event.pressed_button,
                    event.modifiers,
                    event.position,
                    hit,
                );
                (Some(pe), move_hit)
            } else {
                (None, hit)
            };
            (hover_changed, shift_changed, emit_move_events, pe, move_hit)
        };

        let mut force_notify = hover_changed || shift_changed;
        let mut refitted_by_intercept = false;
        if let Some(ref pe) = move_event {
            match self.dispatch_pointer_intercept(pe) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes_for_primitives();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    force_notify = true;
                    refitted_by_intercept =
                        self.state.borrow_mut().refit_auto_panes_for_primitives();
                }
                PointerAction::Propagate => {}
            }
        }

        let (changed, implicit_leave, pointer_moved_event) = {
            let mut state = self.state.borrow_mut();
            let now = state.elapsed_ms();
            let mut changed = false;
            let mut implicit_leave = false;
            if !state.pointer.drag.is_none() && event.pressed_button != Some(MouseButton::Left) {
                let _ = state.pointer_release(Some(local.0), now, cx.reduce_motion());
                changed = true;
                if !is_inside && state.pointer.was_inside_bounds {
                    state.pointer.was_inside_bounds = false;
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.set_temporary_magnet(false);
                    implicit_leave = true;
                }
            }
            if !implicit_leave {
                changed |= state.pointer_move(local, now);
            }
            let pointer_moved_event =
                if !implicit_leave && emit_move_events && state.pointer.drag.is_none() {
                    if !refitted_by_intercept && let Some(pe) = move_event {
                        Some(pe)
                    } else {
                        Some(state.build_pointer_event(
                            PointerEventKind::Move,
                            event.pressed_button,
                            event.modifiers,
                            event.position,
                            move_hit,
                        ))
                    }
                } else {
                    None
                };
            (changed, implicit_leave, pointer_moved_event)
        };
        if let Some(pe) = pointer_moved_event {
            cx.emit(ChartEvent::PointerMoved(pe));
        }
        if implicit_leave {
            if self.on_pointer_event.is_some() {
                let leave_event = self.state.borrow().build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                );
                let action = self.dispatch_pointer_intercept(&leave_event);
                if action != PointerAction::Propagate {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                }
            }
            cx.emit(ChartEvent::PointerLeft);
        }
        if changed || force_notify {
            self.notify_after_user_change(cx);
        }
    }

    fn handle_mouse_up(&mut self, event: &MouseUpEvent, out: bool, cx: &mut Context<Self>) {
        let (was_external, was_dragging, shift_changed, click_kind, hit, was_inside) = {
            let mut state = self.state.borrow_mut();
            let local = state.local_from_window(event.position);
            let now = state.elapsed_ms();
            let was_inside = state.pointer.was_inside_bounds;
            if matches!(
                state.pointer.drag,
                ActiveDrag::ExternalCapture { button } if button == event.button
            ) {
                state.pointer.drag = ActiveDrag::None;
                let press_origin = if event.button == MouseButton::Left {
                    state.pointer.press_origin.take()
                } else {
                    None
                };
                let double_click = !out
                    && event.button == MouseButton::Left
                    && matches!(
                        (press_origin, local),
                        (Some((ox, oy, count)), Some((lx, ly)))
                            if count >= 2 && (lx - ox).hypot(ly - oy) <= 3.0
                    );
                let shift_changed = if out {
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.pointer.was_inside_bounds = false;
                    mouse_up_out_temporary_magnet(true)
                        .is_some_and(|next| state.set_temporary_magnet(next))
                } else {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                };
                let hit = if out {
                    None
                } else {
                    state.hit_test_primitives(event.position)
                };
                (
                    true,
                    false,
                    shift_changed,
                    double_click.then_some(PointerEventKind::DoubleClick),
                    hit,
                    was_inside,
                )
            } else {
                let has_active_drag = !state.pointer.drag.is_none();
                let was_dragging = match state.pointer.drag {
                    ActiveDrag::None => false,
                    ActiveDrag::PanTime { engaged, .. } => engaged,
                    _ => true,
                };
                if event.button == MouseButton::Left && has_active_drag {
                    let _ = state.pointer_release(local.map(|l| l.0), now, cx.reduce_motion());
                }
                let press_origin = if event.button == MouseButton::Left {
                    state.pointer.press_origin.take()
                } else {
                    None
                };
                let click_kind = if !out
                    && event.button == MouseButton::Left
                    && let (Some((ox, oy, count)), Some((lx, ly))) = (press_origin, local)
                    && (lx - ox).hypot(ly - oy) <= 3.0
                {
                    Some(if count >= 2 {
                        PointerEventKind::DoubleClick
                    } else {
                        PointerEventKind::Click
                    })
                } else {
                    None
                };
                let shift_changed = if out {
                    state.pointer.cursor_local = None;
                    state.pointer.hover_cursor = None;
                    state.pointer.was_inside_bounds = false;
                    mouse_up_out_temporary_magnet(was_dragging)
                        .is_some_and(|next| state.set_temporary_magnet(next))
                } else {
                    state.set_temporary_magnet(is_magnet_modifier(&event.modifiers, cx))
                };
                let hit = if out {
                    None
                } else {
                    state.hit_test_primitives(event.position)
                };
                (
                    false,
                    was_dragging,
                    shift_changed,
                    click_kind,
                    hit,
                    was_inside,
                )
            }
        };

        if was_external {
            let mut up_event = self.state.borrow().build_pointer_event(
                PointerEventKind::Up,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            );
            let _ = self.dispatch_pointer_intercept(&up_event);
            if click_kind == Some(PointerEventKind::DoubleClick) {
                up_event.kind = PointerEventKind::DoubleClick;
                let _ = self.dispatch_pointer_intercept(&up_event);
            }
            if out {
                if self.on_pointer_event.is_some() {
                    let leave_event = self.state.borrow().build_pointer_event(
                        PointerEventKind::Leave,
                        None,
                        event.modifiers,
                        event.position,
                        None,
                    );
                    let _ = self.dispatch_pointer_intercept(&leave_event);
                }
                cx.emit(ChartEvent::PointerLeft);
            }
            let _ = self.state.borrow_mut().refit_auto_panes();
            self.notify_after_change(cx);
            return;
        }

        let mut force_notify = was_dragging || out || shift_changed;
        let up_event = if self.on_pointer_event.is_some() || click_kind.is_some() {
            Some(self.state.borrow().build_pointer_event(
                PointerEventKind::Up,
                Some(event.button),
                event.modifiers,
                event.position,
                hit,
            ))
        } else {
            None
        };

        let mut up_consumed = false;
        if let Some(ref pe) = up_event {
            match self.dispatch_pointer_intercept(pe) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                    up_consumed = true;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
        }

        if let (false, Some(kind), Some(mut click_event)) = (up_consumed, click_kind, up_event) {
            click_event.kind = kind;
            let click_action = self.dispatch_pointer_intercept(&click_event);
            match click_action {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
            if let Some(cb) = &self.on_click {
                cb(&click_event);
            }
            match kind {
                PointerEventKind::DoubleClick => {
                    cx.emit(ChartEvent::DoubleClicked(click_event));
                    let mut state = self.state.borrow_mut();
                    if let Some(local) = state.local_from_window(event.position)
                        && state.handle_double_click(local)
                    {
                        force_notify = true;
                    }
                }
                PointerEventKind::Click => cx.emit(ChartEvent::Clicked(click_event)),
                _ => {}
            }
        }

        if out && was_inside {
            if self.on_pointer_event.is_some() {
                let leave_event = self.state.borrow().build_pointer_event(
                    PointerEventKind::Leave,
                    None,
                    event.modifiers,
                    event.position,
                    None,
                );
                let action = self.dispatch_pointer_intercept(&leave_event);
                if action != PointerAction::Propagate {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                }
            }
            cx.emit(ChartEvent::PointerLeft);
        }

        if force_notify {
            self.notify_after_user_change(cx);
        }
    }

    pub(super) fn end_drag(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_mouse_up(event, false, cx);
    }

    pub(super) fn end_drag_out(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_mouse_up(event, true, cx);
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut dx, mut dy) = scroll_delta_pixels(event.delta, window.line_height());
        let zoom_modifier_held = is_magnet_modifier(&event.modifiers, cx);
        let mut force_notify = {
            let mut state = self.state.borrow_mut();
            let allow = zoom_modifier_held
                && (state.pointer.cursor_local.is_some() || !state.pointer.drag.is_none());
            state.set_temporary_magnet(allow)
        };
        if self.on_pointer_event.is_some() {
            let scroll_event = {
                let state = self.state.borrow();
                let hit = state.hit_test_primitives(event.position);
                state.build_pointer_event(
                    PointerEventKind::Scroll {
                        delta_x: dx,
                        delta_y: dy,
                    },
                    None,
                    event.modifiers,
                    event.position,
                    hit,
                )
            };
            match self.dispatch_pointer_intercept(&scroll_event) {
                PointerAction::Consume => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    self.notify_after_change(cx);
                    return;
                }
                PointerAction::PropagateAndRepaint => {
                    let _ = self.state.borrow_mut().refit_auto_panes();
                    force_notify = true;
                }
                PointerAction::Propagate => {}
            }
        }
        let lock_plot_trackpad = matches!(event.delta, ScrollDelta::Pixels(_)) && {
            let state = self.state.borrow();
            state.options.handle_scroll.dominant_axis_lock
                && state
                    .local_from_window(event.position)
                    .is_some_and(|local| {
                        state.point_in_bounds(local)
                            && !state.point_in_time_axis(local)
                            && state.left_axis_pane_at(local).is_none()
                            && !state.point_in_left_axis_strip(local)
                            && state.axis_pane_at(local).is_none()
                    })
        };
        if lock_plot_trackpad {
            let mut locked = point(px(dx as f32), px(dy as f32));
            self.ongoing_scroll
                .lock_axis(&mut locked, event.touch_phase);
            dx = f64::from(f32::from(locked.x));
            dy = f64::from(f32::from(locked.y));
        } else {
            self.ongoing_scroll = OngoingScroll::default();
        }
        let changed = {
            let mut state = self.state.borrow_mut();
            let local = state.local_from_window(event.position);
            state.scroll_wheel(local, dx, dy, zoom_modifier_held)
        };
        if changed || force_notify {
            self.notify_after_user_change(cx);
        }
    }
}

/// Normalizes `ScrollDelta` into logical pixels, calibrating discrete wheel
/// notches (`ScrollDelta::Lines` on Windows/Linux) so high line heights do not
/// overshoot zoom while leaving trackpad pixel deltas untouched.
pub(super) fn scroll_delta_pixels(delta: ScrollDelta, line_height: Pixels) -> (f64, f64) {
    match delta {
        ScrollDelta::Pixels(pixels) => {
            let dx = f32::from(pixels.x) as f64;
            let dy = f32::from(pixels.y) as f64;
            (
                if dx.is_finite() { dx } else { 0.0 },
                if dy.is_finite() { dy } else { 0.0 },
            )
        }
        ScrollDelta::Lines(lines) => {
            let raw_line_h = f32::from(line_height) as f64;
            let line_px = if raw_line_h.is_finite() {
                raw_line_h.clamp(16.0, 20.0)
            } else {
                18.0
            };
            let dx = lines.x as f64 * line_px;
            let dy = lines.y as f64 * line_px;
            (
                if dx.is_finite() {
                    dx.clamp(-120.0, 120.0)
                } else {
                    0.0
                },
                if dy.is_finite() {
                    dy.clamp(-120.0, 120.0)
                } else {
                    0.0
                },
            )
        }
    }
}
