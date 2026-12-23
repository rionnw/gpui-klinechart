//! Pointer drag state and kinetic-scroll physics for the chart component.
//!
//! These pure state-machine helpers are kept separate from the GPUI component
//! shell and model/rendering wiring so pointer gesture timing and damping can be
//! tested deterministically with synthetic timestamps.

use gpui_kit::{CursorStyle, MouseButton};

/// Transient pointer, drag, hover, and kinetic-scroll state grouped out of
/// `ChartRuntime`.
#[derive(Debug, Clone)]
pub(crate) struct PointerState {
    pub(crate) cursor_local: Option<(f64, f64)>,
    pub(crate) hover_cursor: Option<CursorStyle>,
    pub(crate) was_inside_bounds: bool,
    pub(crate) press_origin: Option<(f64, f64, usize)>,
    pub(crate) drag: ActiveDrag,
    pub(crate) kinetic: KineticScroll,
}

impl PointerState {
    pub(crate) fn new() -> Self {
        Self {
            cursor_local: None,
            hover_cursor: None,
            was_inside_bounds: false,
            press_origin: None,
            drag: ActiveDrag::None,
            kinetic: KineticScroll::new(),
        }
    }

    pub(crate) fn reset_for_view_change(&mut self) {
        self.kinetic.reset();
        self.drag = ActiveDrag::None;
        self.cursor_local = None;
        self.hover_cursor = None;
        self.press_origin = None;
    }
}

/// Remembers the axis range and anchor when a drag starts so every move can
/// apply an absolute transform from the initial snapshot without drift.
/// Shared end-of-drag snapshot used by value-axis scaling and manual panning.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AxisDragSnapshot {
    pub(crate) start_y: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
}

/// Mutually exclusive primary-button drag modes with their drag-start state.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum ActiveDrag {
    #[default]
    None,
    PanTime {
        origin_x: f64,
        origin_y: f64,
        press_time_ms: f64,
        last_x: f64,
        pane: usize,
        engaged: bool,
        value_scroll: Option<AxisDragSnapshot>,
        left_value_scroll: Option<AxisDragSnapshot>,
    },
    ScaleValue {
        pane: usize,
        is_left: bool,
        snapshot: AxisDragSnapshot,
    },
    ScaleTime {
        start_x: f64,
        snapshot_spacing: f64,
        snapshot_offset: f64,
    },
    ResizePane {
        boundary: usize,
        start_y: f64,
        upper_weight: f64,
        lower_weight: f64,
    },
    /// Host interceptor consumed `Down`; subsequent `Move`/`Up`/`mouse_up_out`
    /// events route exclusively to `on_pointer_event` until release.
    ExternalCapture { button: MouseButton },
}

impl ActiveDrag {
    pub(crate) fn is_none(self) -> bool {
        matches!(self, Self::None)
    }
}

/// Samples recent plot-drag positions and turns release velocity into a
/// damped horizontal pan.
#[derive(Debug, Clone)]
pub(crate) struct KineticScroll {
    samples: [Option<(f64, f64)>; 4],
    active: bool,
    start_position: f64,
    start_time_ms: f64,
    last_position: f64,
    speed_px_per_ms: f64,
    duration_ms: f64,
    damping: f64,
}

impl KineticScroll {
    const MIN_SPEED: f64 = 0.2;
    const MAX_SPEED: f64 = 7.0;
    const DEFAULT_DAMPING: f64 = 0.997;
    const MIN_MOVE: f64 = 5.0;
    const MAX_START_DELAY_MS: f64 = 50.0;
    const EPSILON_DISTANCE: f64 = 1.0;

    pub(crate) fn new() -> Self {
        Self {
            samples: [None; 4],
            active: false,
            start_position: 0.0,
            start_time_ms: 0.0,
            last_position: 0.0,
            speed_px_per_ms: 0.0,
            duration_ms: 0.0,
            damping: Self::DEFAULT_DAMPING,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.samples = [None; 4];
        self.active = false;
        self.start_position = 0.0;
        self.start_time_ms = 0.0;
        self.last_position = 0.0;
        self.speed_px_per_ms = 0.0;
        self.duration_ms = 0.0;
    }

    pub(crate) fn add_position(&mut self, position: f64, time_ms: f64) {
        if !position.is_finite() || !time_ms.is_finite() {
            return;
        }
        if let Some((latest_position, latest_time)) = self.samples[0] {
            if (latest_time - time_ms).abs() < 1e-6 {
                self.samples[0] = Some((position, time_ms));
                return;
            }
            if (latest_position - position).abs() < Self::MIN_MOVE {
                return;
            }
        }
        self.samples[3] = self.samples[2];
        self.samples[2] = self.samples[1];
        self.samples[1] = self.samples[0];
        self.samples[0] = Some((position, time_ms));
    }

    pub(crate) fn begin(&mut self, position: f64, time_ms: f64, damping: f64) -> bool {
        if !position.is_finite() || !time_ms.is_finite() {
            return false;
        }
        let damping = if damping.is_finite() && damping > 0.0 && damping < 1.0 {
            damping
        } else {
            Self::DEFAULT_DAMPING
        };
        let Some((p1, t1)) = self.samples[0] else {
            return false;
        };
        let Some((p2, t2)) = self.samples[1] else {
            return false;
        };
        if time_ms - t1 > Self::MAX_START_DELAY_MS {
            return false;
        }
        let speed_at = |a: (f64, f64), b: (f64, f64)| -> f64 {
            let dt = a.1 - b.1;
            if dt.abs() < 1e-9 {
                return 0.0;
            }
            let speed = (a.0 - b.0) / dt;
            if !speed.is_finite() {
                return 0.0;
            }
            speed.signum() * speed.abs().min(Self::MAX_SPEED)
        };
        let speed1 = speed_at((p1, t1), (p2, t2));
        let dist1 = p1 - p2;
        let mut speeds = [speed1, 0.0, 0.0];
        let mut dists = [dist1, 0.0, 0.0];
        let mut count = 1usize;
        let mut total_dist = dist1;
        if let Some((p3, t3)) = self.samples[2] {
            let speed2 = speed_at((p2, t2), (p3, t3));
            if speed2.signum() == speed1.signum() {
                let dist2 = p2 - p3;
                speeds[count] = speed2;
                dists[count] = dist2;
                count += 1;
                total_dist += dist2;
                if let Some((p4, t4)) = self.samples[3] {
                    let speed3 = speed_at((p3, t3), (p4, t4));
                    if speed3.signum() == speed1.signum() {
                        let dist3 = p3 - p4;
                        speeds[count] = speed3;
                        dists[count] = dist3;
                        count += 1;
                        total_dist += dist3;
                    }
                }
            }
        }
        if total_dist.abs() < 1e-9 {
            return false;
        }
        let mut speed = 0.0;
        for index in 0..count {
            speed += (dists[index] / total_dist) * speeds[index];
        }
        if !speed.is_finite() || speed.abs() < Self::MIN_SPEED {
            return false;
        }
        let ln_damping = damping.ln();
        let helper = (Self::EPSILON_DISTANCE * ln_damping) / -speed.abs();
        if helper <= 0.0 {
            return false;
        }
        let duration = (helper.ln() / ln_damping).max(0.0);
        if duration <= 0.0 {
            return false;
        }
        self.active = true;
        self.start_position = position;
        self.start_time_ms = time_ms;
        self.last_position = position;
        self.speed_px_per_ms = speed;
        self.duration_ms = duration;
        self.damping = damping;
        true
    }

    pub(crate) fn step(&mut self, time_ms: f64) -> (f64, bool) {
        if !self.active {
            return (0.0, false);
        }
        let elapsed = (time_ms - self.start_time_ms).clamp(0.0, self.duration_ms);
        let position = self.start_position
            + self.speed_px_per_ms * (self.damping.powf(elapsed) - 1.0) / self.damping.ln();
        let delta = position - self.last_position;
        self.last_position = position;
        if elapsed >= self.duration_ms {
            self.active = false;
        }
        (delta, self.active)
    }
}

#[cfg(test)]
mod tests {
    use super::{ActiveDrag, KineticScroll};

    #[test]
    fn active_drag_defaults_to_none() {
        let drag = ActiveDrag::default();
        assert!(drag.is_none());
    }

    #[test]
    fn kinetic_scroll_clamps_speed_and_stops_at_duration() {
        let mut kinetic = KineticScroll::new();
        assert!(!kinetic.begin(100.0, 0.0, 0.997));
        kinetic.add_position(100.0, 0.0);
        kinetic.add_position(130.0, 10.0);
        assert!(kinetic.begin(130.0, 15.0, 0.997));
        let (delta, active) = kinetic.step(25.0);
        assert!(delta > 0.0);
        assert!(active);
        let (_, active) = kinetic.step(100_000.0);
        assert!(!active);
        kinetic.reset();
        assert_eq!(kinetic.step(100_000.0), (0.0, false));
    }

    #[test]
    fn kinetic_scroll_ignores_invalid_samples() {
        let mut kinetic = KineticScroll::new();
        kinetic.add_position(f64::NAN, 0.0);
        kinetic.add_position(10.0, f64::INFINITY);
        assert!(!kinetic.begin(f64::NAN, 0.0, 0.997));
        assert!(!kinetic.begin(0.0, 0.0, 0.997));
    }

    #[test]
    fn kinetic_scroll_respects_custom_damping() {
        let mut slow = KineticScroll::new();
        let mut fast = KineticScroll::new();
        for k in [&mut slow, &mut fast] {
            k.add_position(100.0, 0.0);
            k.add_position(140.0, 10.0);
        }
        assert!(slow.begin(140.0, 15.0, 0.99));
        assert!(fast.begin(140.0, 15.0, 0.998));
        let (d_slow, _) = slow.step(100.0);
        let (d_fast, _) = fast.step(100.0);
        assert!(d_fast > d_slow);
    }
}
