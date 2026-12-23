use gpui_klinechart_core::ChartModel;

use crate::options::{CrosshairMode, PinnedCrosshair};
use crate::pane::PaneAxis;
use crate::style::{BarColorOverride, ChartStyle, MainSeriesStyle};

use super::cache::ChartRenderCache;
use super::context::{PrimitiveFrame, SeriesFrame};

/// Borrowed read-only inputs for one stateless chart paint pass.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct ChartFrame<'a> {
    /// Primary timeline model and horizontal time scale.
    pub model: &'a ChartModel,
    /// Homogeneous vertical pane axes in visual top-to-bottom order.
    pub panes: &'a [PaneAxis],
    /// Visual chart style.
    pub style: &'a ChartStyle,
    /// Optional local pointer position relative to the chart bounds origin.
    pub cursor_local: Option<(f64, f64)>,
    pub(super) pinned_crosshair: Option<&'a PinnedCrosshair>,
    pub(super) external_crosshair_timestamp: Option<i64>,
    pub(super) cache: Option<&'a ChartRenderCache>,
    pub(super) style_revision: u64,
    pub(super) main_series_style: MainSeriesStyle,
    pub(super) main_series_visible: bool,
    pub(super) bar_colors: &'a [Option<BarColorOverride>],
    pub(super) last_price_subtitle: Option<&'a str>,
    pub(super) external_series: &'a [SeriesFrame<'a>],
    pub(super) primitives: &'a [PrimitiveFrame<'a>],
    pub(super) enable_conflation: bool,
    pub(super) value_axis_width: Option<f64>,
    pub(super) left_value_axis_width: Option<f64>,
    pub(super) crosshair_mode: CrosshairMode,
}

impl<'a> ChartFrame<'a> {
    /// Creates a minimal frame with explicit pane axes and no external series,
    /// primitives, or crosshair.
    #[must_use]
    pub fn new(model: &'a ChartModel, panes: &'a [PaneAxis], style: &'a ChartStyle) -> Self {
        Self {
            model,
            panes,
            style,
            cursor_local: None,
            pinned_crosshair: None,
            external_crosshair_timestamp: None,
            cache: None,
            style_revision: 0,
            main_series_style: MainSeriesStyle::Candlestick,
            main_series_visible: true,
            bar_colors: &[],
            last_price_subtitle: None,
            external_series: &[],
            primitives: &[],
            enable_conflation: true,
            value_axis_width: None,
            left_value_axis_width: None,
            crosshair_mode: CrosshairMode::Normal,
        }
    }

    /// Attaches a reusable [`ChartRenderCache`] keyed by `style_revision` so
    /// repeated stateless frames reuse shaped text, resolved style colors, and
    /// measured value-axis widths.
    ///
    /// Increment `style_revision` whenever `style` or any
    /// [`crate::SeriesFrame::style`] changes (or call
    /// [`ChartRenderCache::clear`]). Prefer one [`ChartRenderCache`] per
    /// chart or series configuration so sibling frames with different series
    /// styles do not thrash cached resolved colors.
    #[must_use]
    pub fn with_cache(mut self, cache: &'a ChartRenderCache, style_revision: u64) -> Self {
        self.cache = Some(cache);
        self.style_revision = style_revision;
        self
    }

    /// Enables or disables high-density LOD conflation for this frame.
    #[must_use]
    pub fn with_conflation(mut self, enabled: bool) -> Self {
        self.enable_conflation = enabled;
        self
    }

    /// Sets the presentation mode for the main pane series.
    #[must_use]
    pub fn with_main_series_style(mut self, style: MainSeriesStyle) -> Self {
        self.main_series_style = style;
        self
    }

    /// Shows or hides the main pane primary series and its last-price marker.
    #[must_use]
    pub const fn with_main_series_visible(mut self, visible: bool) -> Self {
        self.main_series_visible = visible;
        self
    }

    /// Sets optional per-bar color overrides indexed by source bar index.
    #[must_use]
    pub fn with_bar_colors(mut self, colors: &'a [Option<BarColorOverride>]) -> Self {
        self.bar_colors = colors;
        self
    }

    /// Sets an optional second-line subtitle (e.g. bar countdown) rendered
    /// inside the right-axis latest-price pill.
    #[must_use]
    pub fn with_last_price_subtitle(mut self, subtitle: Option<&'a str>) -> Self {
        self.last_price_subtitle = subtitle.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        });
        self
    }

    /// Sets borrowed external scalar series aligned for this frame.
    #[must_use]
    pub fn with_series(mut self, series: &'a [SeriesFrame<'a>]) -> Self {
        self.external_series = series;
        self
    }

    /// Sets borrowed [`crate::Primitive`] overlays for this frame.
    #[must_use]
    pub fn with_primitives(mut self, primitives: &'a [PrimitiveFrame<'a>]) -> Self {
        self.primitives = primitives;
        self
    }

    /// Sets an optional local cursor position relative to the chart bounds
    /// origin.
    #[must_use]
    pub fn with_cursor(mut self, cursor_local: Option<(f64, f64)>) -> Self {
        self.cursor_local = cursor_local;
        self
    }

    /// Sets an optional programmatically pinned crosshair (takes precedence
    /// over both live cursor hover and synchronized external crosshairs; falls
    /// back to live cursor or external crosshair if the target pane is removed
    /// or both `value` and `timestamp` fall outside the visible plot range).
    #[must_use]
    pub fn with_pinned_crosshair(mut self, pinned: Option<&'a PinnedCrosshair>) -> Self {
        self.pinned_crosshair = pinned;
        self
    }

    /// Sets an optional externally synchronized crosshair timestamp (vertical
    /// line and time badge only; ignored when a local cursor is active).
    #[must_use]
    pub fn with_external_crosshair(mut self, timestamp: Option<i64>) -> Self {
        self.external_crosshair_timestamp = timestamp;
        self
    }

    /// Sets the crosshair visibility and vertical magnet snapping mode.
    #[must_use]
    pub fn with_crosshair_mode(mut self, mode: CrosshairMode) -> Self {
        self.crosshair_mode = mode;
        self
    }

    /// Sets a pre-measured right value-axis width to avoid re-measuring inside
    /// `paint`.
    #[must_use]
    pub(crate) fn with_value_axis_width(mut self, width: f64) -> Self {
        self.value_axis_width = Some(width);
        self
    }

    /// Sets a pre-measured left value-axis width to avoid re-measuring inside
    /// `paint`.
    #[must_use]
    pub(crate) fn with_left_value_axis_width(mut self, width: f64) -> Self {
        self.left_value_axis_width = Some(width);
        self
    }
}
