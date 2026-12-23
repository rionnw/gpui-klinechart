//! Volume-by-price histogram overlay (`VolumeProfilePrimitive`) supporting
//! visible-range (VPVR), fixed timestamp range, and multi-session profiles.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{App, Bounds, ContentMask, Hsla, Window, fill, point, px, size};
use gpui_klinechart::core::{BarStore, ChartModel};
use gpui_klinechart::{
    Color, LinePattern, PaneId, Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

use crate::color::contrasting_text_color_over;
use crate::error::{
    OverlayError, validate_count, validate_line_pattern, validate_pane, validate_positive,
    validate_range,
};
use crate::stroke::{clamp_horizontal_span, paint_horizontal_line, visible_time_window};

const MIN_ROW_COUNT: usize = 1;
const MAX_ROW_COUNT: usize = 512;
const MIN_WIDTH_RATIO: f32 = 0.05;
const MAX_WIDTH_RATIO: f32 = 0.95;
const DEFAULT_POC_COLOR: Color = Color::rgb(0xf5, 0x9e, 0x0b);

/// Horizontal edge to which volume profile bars are anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VolumeProfilePlacement {
    /// Bars anchor to the right edge of the span and grow leftward.
    #[default]
    Right,
    /// Bars anchor to the left edge of the span and grow rightward.
    Left,
}

/// Time interval scope used to aggregate bars into volume-by-price bins.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VolumeProfileScope {
    /// Compute dynamically over the currently visible view bars (VPVR).
    #[default]
    VisibleRange,
    /// Compute over a fixed half-open timestamp interval `[start, end)`.
    Range {
        /// Inclusive start timestamp (Unix milliseconds).
        start: i64,
        /// Exclusive end timestamp (Unix milliseconds).
        end: i64,
    },
    /// Compute one independent profile per half-open session `[start, end)`.
    Sessions(Vec<(i64, i64)>),
}

/// Visual and calculation parameters for [`VolumeProfilePrimitive`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct VolumeProfileStyle {
    /// Number of equal-price-width histogram rows (`1..=512`).
    pub row_count: usize,
    /// Maximum histogram bar length as a fraction of the target span (`0.05..=0.95`).
    pub width_ratio: f32,
    /// Target percentage of total volume enclosed by the Value Area (`0.0..=100.0`).
    pub value_area_percent: f32,
    /// Split each row into bullish (`close >= open`) and bearish (`close < open`) segments.
    pub show_up_down_split: bool,
    /// Draw a horizontal line at the Point of Control (POC).
    pub show_poc_line: bool,
    /// Highlight Value Area rows with [`Self::value_area_alpha`] vs [`Self::outside_area_alpha`].
    pub show_value_area: bool,
    /// Draw horizontal boundary lines at Value Area High (VAH) and Low (VAL).
    pub show_value_area_lines: bool,
    /// Emit a right value-axis pill tag for the POC price (`VisibleRange` and `Range` scopes).
    ///
    /// For [`VolumeProfileScope::Range`], the tag remains shown whenever `poc_price` falls
    /// within the vertical plot bounds, even if the range is panned horizontally off-screen.
    pub show_poc_axis_tag: bool,
    /// Optional explicit bullish volume color (`None` uses `ctx.palette().up_candle`).
    pub up_color: Option<Color>,
    /// Optional explicit bearish volume color (`None` uses `ctx.palette().down_candle`).
    pub down_color: Option<Color>,
    /// Optional explicit POC line/tag color (`None` uses semantic amber `#f59e0b`).
    pub poc_color: Option<Color>,
    /// Optional explicit VAH/VAL boundary color (`None` uses `ctx.palette().muted_text`).
    pub value_area_line_color: Option<Color>,
    /// Stroke width for the POC line in logical pixels (must be finite and `> 0.0`).
    pub poc_line_width: f32,
    /// Stroke pattern for the POC line.
    pub poc_line_pattern: LinePattern,
    /// Stroke width for VAH/VAL boundary lines in logical pixels (must be finite and `> 0.0`).
    pub value_area_line_width: f32,
    /// Stroke pattern for VAH/VAL boundary lines.
    pub value_area_line_pattern: LinePattern,
    /// Opacity (`0..=255`) applied to rows inside the Value Area.
    pub value_area_alpha: u8,
    /// Opacity (`0..=255`) applied to rows outside the Value Area.
    pub outside_area_alpha: u8,
    /// Vertical gap in logical pixels between adjacent histogram rows (finite and `>= 0.0`).
    pub row_gap: f32,
}

impl Default for VolumeProfileStyle {
    fn default() -> Self {
        Self {
            row_count: 24,
            width_ratio: 0.30,
            value_area_percent: 70.0,
            show_up_down_split: true,
            show_poc_line: true,
            show_value_area: true,
            show_value_area_lines: true,
            show_poc_axis_tag: false,
            up_color: None,
            down_color: None,
            poc_color: None,
            value_area_line_color: None,
            poc_line_width: 1.5,
            poc_line_pattern: LinePattern::Solid,
            value_area_line_width: 1.0,
            value_area_line_pattern: LinePattern::Dashed {
                dash: 4.0,
                gap: 4.0,
            },
            value_area_alpha: 135,
            outside_area_alpha: 55,
            row_gap: 1.0,
        }
    }
}

impl VolumeProfileStyle {
    /// Sets [`Self::row_count`] and returns `self`.
    #[must_use]
    pub const fn with_row_count(mut self, count: usize) -> Self {
        self.row_count = count;
        self
    }

    /// Sets [`Self::width_ratio`] and returns `self`.
    #[must_use]
    pub const fn with_width_ratio(mut self, ratio: f32) -> Self {
        self.width_ratio = ratio;
        self
    }

    /// Sets [`Self::value_area_percent`] and returns `self`.
    #[must_use]
    pub const fn with_value_area_percent(mut self, percent: f32) -> Self {
        self.value_area_percent = percent;
        self
    }

    /// Sets [`Self::show_up_down_split`] and returns `self`.
    #[must_use]
    pub const fn with_show_up_down_split(mut self, show: bool) -> Self {
        self.show_up_down_split = show;
        self
    }

    /// Sets [`Self::show_poc_line`] and returns `self`.
    #[must_use]
    pub const fn with_show_poc_line(mut self, show: bool) -> Self {
        self.show_poc_line = show;
        self
    }

    /// Sets [`Self::show_value_area`] and returns `self`.
    #[must_use]
    pub const fn with_show_value_area(mut self, show: bool) -> Self {
        self.show_value_area = show;
        self
    }

    /// Sets [`Self::show_value_area_lines`] and returns `self`.
    #[must_use]
    pub const fn with_show_value_area_lines(mut self, show: bool) -> Self {
        self.show_value_area_lines = show;
        self
    }

    /// Sets [`Self::show_poc_axis_tag`] and returns `self`.
    #[must_use]
    pub const fn with_show_poc_axis_tag(mut self, show: bool) -> Self {
        self.show_poc_axis_tag = show;
        self
    }

    /// Sets [`Self::up_color`] and returns `self`.
    #[must_use]
    pub const fn with_up_color(mut self, color: Color) -> Self {
        self.up_color = Some(color);
        self
    }

    /// Sets [`Self::down_color`] and returns `self`.
    #[must_use]
    pub const fn with_down_color(mut self, color: Color) -> Self {
        self.down_color = Some(color);
        self
    }

    /// Sets [`Self::poc_color`] and returns `self`.
    #[must_use]
    pub const fn with_poc_color(mut self, color: Color) -> Self {
        self.poc_color = Some(color);
        self
    }

    /// Sets [`Self::value_area_line_color`] and returns `self`.
    #[must_use]
    pub const fn with_value_area_line_color(mut self, color: Color) -> Self {
        self.value_area_line_color = Some(color);
        self
    }

    /// Sets [`Self::poc_line_width`] and returns `self`.
    #[must_use]
    pub const fn with_poc_line_width(mut self, width: f32) -> Self {
        self.poc_line_width = width;
        self
    }

    /// Sets [`Self::poc_line_pattern`] and returns `self`.
    #[must_use]
    pub const fn with_poc_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.poc_line_pattern = pattern;
        self
    }

    /// Sets [`Self::value_area_line_width`] and returns `self`.
    #[must_use]
    pub const fn with_value_area_line_width(mut self, width: f32) -> Self {
        self.value_area_line_width = width;
        self
    }

    /// Sets [`Self::value_area_line_pattern`] and returns `self`.
    #[must_use]
    pub const fn with_value_area_line_pattern(mut self, pattern: LinePattern) -> Self {
        self.value_area_line_pattern = pattern;
        self
    }

    /// Sets [`Self::row_gap`] and returns `self`.
    #[must_use]
    pub const fn with_row_gap(mut self, gap: f32) -> Self {
        self.row_gap = gap;
        self
    }

    /// Validates all numeric style fields and line patterns.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any count, ratio, percentage, gap, line
    /// width, or dash pattern is invalid.
    pub fn validate(&self) -> Result<(), OverlayError> {
        validate_count(
            "volume_profile.row_count",
            self.row_count,
            MIN_ROW_COUNT,
            MAX_ROW_COUNT,
        )?;
        validate_range(
            "volume_profile.width_ratio",
            self.width_ratio,
            MIN_WIDTH_RATIO,
            MAX_WIDTH_RATIO,
        )?;
        validate_range(
            "volume_profile.value_area_percent",
            self.value_area_percent,
            0.0,
            100.0,
        )?;
        validate_positive("volume_profile.poc_line_width", self.poc_line_width)?;
        validate_line_pattern(self.poc_line_pattern)?;
        validate_positive(
            "volume_profile.value_area_line_width",
            self.value_area_line_width,
        )?;
        validate_line_pattern(self.value_area_line_pattern)?;
        validate_range("volume_profile.row_gap", self.row_gap, 0.0, f32::MAX)?;
        Ok(())
    }
}

/// One aggregated price bucket in a [`VolumeProfileSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VolumeProfileBin {
    /// Inclusive lower price edge of the bucket.
    pub low: f64,
    /// Upper price edge of the bucket.
    pub high: f64,
    /// Volume contributed by bullish bars (`close >= open`).
    pub up_volume: f64,
    /// Volume contributed by bearish bars (`close < open`).
    pub down_volume: f64,
}

impl VolumeProfileBin {
    /// Total volume (`up_volume + down_volume`) accumulated in this bin.
    #[must_use]
    pub fn total_volume(&self) -> f64 {
        self.up_volume + self.down_volume
    }

    /// Arithmetic midpoint price of this bin.
    #[must_use]
    pub fn mid_price(&self) -> f64 {
        (self.low + self.high) * 0.5
    }
}

/// Computed volume profile distribution, Point of Control, and Value Area.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VolumeProfileSnapshot {
    /// Lowest bar low included in the profile.
    pub min_price: f64,
    /// Highest bar high included in the profile.
    pub max_price: f64,
    /// Total volume across all bins.
    pub total_volume: f64,
    /// Maximum single-bin total volume.
    pub max_bin_volume: f64,
    /// Index into [`Self::bins`] of the Point of Control.
    pub poc_index: usize,
    /// Midpoint price of the POC bin.
    pub poc_price: f64,
    /// Lowest bin index belonging to the Value Area.
    pub value_area_low_index: usize,
    /// Highest bin index belonging to the Value Area.
    pub value_area_high_index: usize,
    /// Lower price edge of the Value Area (`bins[value_area_low_index].low`).
    pub value_area_low: f64,
    /// Upper price edge of the Value Area (`bins[value_area_high_index].high`).
    pub value_area_high: f64,
    /// Price-ordered bins from `min_price` to `max_price`.
    pub bins: Vec<VolumeProfileBin>,
}

/// Computes a volume profile snapshot over `source_range` in `store`.
///
/// Each bar's volume is distributed proportionally across every price bin
/// intersecting `[bar.low, bar.high]` (single bin when `high == low`), split
/// into `up_volume` (`close >= open`) and `down_volume` (`close < open`).
/// Returns `None` when `source_range` is empty, `row_count == 0`,
/// `value_area_percent` is non-finite, or total positive volume is zero.
#[must_use]
pub fn compute_volume_profile(
    store: &BarStore,
    source_range: Range<usize>,
    row_count: usize,
    value_area_percent: f32,
) -> Option<VolumeProfileSnapshot> {
    let clamped_end = source_range.end.min(store.len());
    if source_range.start >= clamped_end {
        return None;
    }
    compute_volume_profile_from_indices(
        store,
        |visit| {
            for idx in source_range.start..clamped_end {
                visit(idx);
            }
        },
        row_count,
        value_area_percent,
    )
}

fn compute_volume_profile_from_indices(
    store: &BarStore,
    mut for_each_source_index: impl FnMut(&mut dyn FnMut(usize)),
    row_count: usize,
    value_area_percent: f32,
) -> Option<VolumeProfileSnapshot> {
    if row_count == 0 || !value_area_percent.is_finite() {
        return None;
    }
    let opens = store.opens();
    let highs = store.highs();
    let lows = store.lows();
    let closes = store.closes();
    let volumes = store.volumes();

    let mut min_price = f64::INFINITY;
    let mut max_price = f64::NEG_INFINITY;
    let mut has_positive_volume = false;
    for_each_source_index(&mut |idx| {
        let vol = volumes[idx];
        let low = lows[idx];
        let high = highs[idx];
        let open = opens[idx];
        let close = closes[idx];
        if vol.is_finite()
            && vol > 0.0
            && low.is_finite()
            && high.is_finite()
            && open.is_finite()
            && close.is_finite()
        {
            min_price = min_price.min(low);
            max_price = max_price.max(high);
            has_positive_volume = true;
        }
    });
    if !has_positive_volume || !min_price.is_finite() || !max_price.is_finite() {
        return None;
    }

    let price_span = max_price - min_price;
    if !price_span.is_finite() {
        return None;
    }
    let mut bins = Vec::with_capacity(row_count);
    if price_span <= 0.0 {
        for _ in 0..row_count {
            bins.push(VolumeProfileBin {
                low: min_price,
                high: min_price,
                up_volume: 0.0,
                down_volume: 0.0,
            });
        }
        let mid_idx = row_count / 2;
        for_each_source_index(&mut |idx| {
            let vol = volumes[idx];
            let open = opens[idx];
            let close = closes[idx];
            if vol.is_finite() && vol > 0.0 && open.is_finite() && close.is_finite() {
                if close >= open {
                    bins[mid_idx].up_volume += vol;
                } else {
                    bins[mid_idx].down_volume += vol;
                }
            }
        });
    } else {
        let bin_height = price_span / row_count as f64;
        for k in 0..row_count {
            let lo = min_price + (k as f64) * bin_height;
            let hi = if k + 1 == row_count {
                max_price
            } else {
                min_price + ((k + 1) as f64) * bin_height
            };
            bins.push(VolumeProfileBin {
                low: lo,
                high: hi,
                up_volume: 0.0,
                down_volume: 0.0,
            });
        }

        for_each_source_index(&mut |idx| {
            let vol = volumes[idx];
            let low = lows[idx];
            let high = highs[idx];
            let open = opens[idx];
            let close = closes[idx];
            if !vol.is_finite()
                || vol <= 0.0
                || !low.is_finite()
                || !high.is_finite()
                || !open.is_finite()
                || !close.is_finite()
            {
                return;
            }
            let is_up = close >= open;
            if high <= low {
                let k = (((low - min_price) / bin_height).floor() as usize).min(row_count - 1);
                if is_up {
                    bins[k].up_volume += vol;
                } else {
                    bins[k].down_volume += vol;
                }
            } else {
                let bar_span = high - low;
                let first = (((low - min_price) / bin_height).floor() as usize).min(row_count - 1);
                let last = (((high - min_price) / bin_height).floor() as usize).min(row_count - 1);
                for bin in &mut bins[first..=last] {
                    let overlap = high.min(bin.high) - low.max(bin.low);
                    if overlap > 0.0 {
                        let share = vol * (overlap / bar_span);
                        if is_up {
                            bin.up_volume += share;
                        } else {
                            bin.down_volume += share;
                        }
                    }
                }
            }
        });
    }

    let mut total_volume = 0.0_f64;
    let mut max_bin_volume = 0.0_f64;
    for bin in &bins {
        let vol = bin.total_volume();
        total_volume += vol;
        if vol > max_bin_volume {
            max_bin_volume = vol;
        }
    }
    if total_volume <= 0.0 || max_bin_volume <= 0.0 || !total_volume.is_finite() {
        return None;
    }
    Some(finalize_volume_profile_bins(
        bins,
        min_price,
        max_price,
        total_volume,
        max_bin_volume,
        value_area_percent,
    ))
}

#[allow(clippy::too_many_arguments)]
fn accumulate_bar_into_bins(
    bins: &mut [VolumeProfileBin],
    min_price: f64,
    bin_height: f64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    vol: f64,
) {
    if !vol.is_finite()
        || vol <= 0.0
        || !low.is_finite()
        || !high.is_finite()
        || !open.is_finite()
        || !close.is_finite()
    {
        return;
    }
    let row_count = bins.len();
    let is_up = close >= open;
    if high <= low {
        let k = (((low - min_price) / bin_height).floor() as usize).min(row_count - 1);
        if is_up {
            bins[k].up_volume += vol;
        } else {
            bins[k].down_volume += vol;
        }
    } else {
        let bar_span = high - low;
        let first = (((low - min_price) / bin_height).floor() as usize).min(row_count - 1);
        let last = (((high - min_price) / bin_height).floor() as usize).min(row_count - 1);
        for bin in &mut bins[first..=last] {
            let overlap = high.min(bin.high) - low.max(bin.low);
            if overlap > 0.0 {
                let share = vol * (overlap / bar_span);
                if is_up {
                    bin.up_volume += share;
                } else {
                    bin.down_volume += share;
                }
            }
        }
    }
}

fn finalize_volume_profile_bins(
    bins: Vec<VolumeProfileBin>,
    min_price: f64,
    max_price: f64,
    total_volume: f64,
    max_bin_volume: f64,
    value_area_percent: f32,
) -> VolumeProfileSnapshot {
    let row_count = bins.len();
    // Tie-break POC to the bin closest to the middle index (then lower index).
    let mid_f = row_count.saturating_sub(1) as f64 * 0.5;
    let tie_eps = 1e-12 * max_bin_volume;
    let mut poc_index = 0usize;
    let mut best_dist = f64::INFINITY;
    for (idx, bin) in bins.iter().enumerate() {
        if (bin.total_volume() - max_bin_volume).abs() <= tie_eps {
            let dist = (idx as f64 - mid_f).abs();
            if dist < best_dist - 1e-12 {
                best_dist = dist;
                poc_index = idx;
            }
        }
    }

    // Expand Value Area outward from POC until accumulated volume >= target.
    let target = total_volume * (f64::from(value_area_percent.clamp(0.0, 100.0)) / 100.0);
    let mut lo = poc_index;
    let mut hi = poc_index;
    let mut acc = bins[poc_index].total_volume();
    while acc < target && (lo > 0 || hi + 1 < row_count) {
        let up_vol = if hi + 1 < row_count {
            bins[hi + 1].total_volume()
        } else {
            -1.0
        };
        let dn_vol = if lo > 0 {
            bins[lo - 1].total_volume()
        } else {
            -1.0
        };
        if up_vol > dn_vol {
            hi += 1;
            acc += up_vol;
        } else if dn_vol > up_vol {
            lo -= 1;
            acc += dn_vol;
        } else {
            if hi + 1 < row_count {
                hi += 1;
                acc += up_vol;
            }
            if acc < target && lo > 0 {
                lo -= 1;
                acc += dn_vol;
            }
        }
    }

    VolumeProfileSnapshot {
        min_price,
        max_price,
        total_volume,
        max_bin_volume,
        poc_index,
        poc_price: bins[poc_index].mid_price(),
        value_area_low_index: lo,
        value_area_high_index: hi,
        value_area_low: bins[lo].low,
        value_area_high: bins[hi].high,
        bins,
    }
}

fn finalize_from_bins(
    bins: Vec<VolumeProfileBin>,
    min_price: f64,
    max_price: f64,
    value_area_percent: f32,
) -> Option<VolumeProfileSnapshot> {
    let mut total_volume = 0.0_f64;
    let mut max_bin_volume = 0.0_f64;
    for bin in &bins {
        let vol = bin.total_volume();
        total_volume += vol;
        if vol > max_bin_volume {
            max_bin_volume = vol;
        }
    }
    if total_volume <= 0.0 || max_bin_volume <= 0.0 || !total_volume.is_finite() {
        return None;
    }
    Some(finalize_volume_profile_bins(
        bins,
        min_price,
        max_price,
        total_volume,
        max_bin_volume,
        value_area_percent,
    ))
}

fn build_empty_bins(
    min_price: f64,
    max_price: f64,
    row_count: usize,
) -> (Vec<VolumeProfileBin>, f64) {
    let price_span = max_price - min_price;
    let bin_height = price_span / row_count as f64;
    let mut bins = Vec::with_capacity(row_count);
    for k in 0..row_count {
        let lo = min_price + (k as f64) * bin_height;
        let hi = if k + 1 == row_count {
            max_price
        } else {
            min_price + ((k + 1) as f64) * bin_height
        };
        bins.push(VolumeProfileBin {
            low: lo,
            high: hi,
            up_volume: 0.0,
            down_volume: 0.0,
        });
    }
    (bins, bin_height)
}

#[inline]
fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    scope_tag: u8,
    store_id: u64,
    generation: u64,
    revision: u64,
    view_revision: u64,
    range_start: i64,
    range_end: i64,
    row_count: usize,
    va_pct_bits: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SessionCacheMeta {
    store_id: u64,
    generation: u64,
    view_revision: u64,
    row_count: usize,
    va_pct_bits: u32,
}

#[derive(Debug, Clone)]
struct VisibleTailBase {
    min_price: f64,
    max_price: f64,
    bin_height: f64,
    base_bins: Vec<VolumeProfileBin>,
}

#[derive(Debug, Clone, Default)]
struct VolumeProfileScratch {
    key: Option<CacheKey>,
    snapshot: Option<Rc<VolumeProfileSnapshot>>,
    last_store_len: usize,
    last_view_len: usize,
    last_tail_ts: Option<i64>,
    tail_base: Option<VisibleTailBase>,
    session_meta: Option<SessionCacheMeta>,
    session_last_revision: u64,
    session_last_len: usize,
    session_last_ts: Option<i64>,
    sessions: HashMap<(i64, i64), Option<Rc<VolumeProfileSnapshot>>>,
}

impl VolumeProfileScratch {
    fn clear(&mut self) {
        self.key = None;
        self.snapshot = None;
        self.last_store_len = 0;
        self.last_view_len = 0;
        self.last_tail_ts = None;
        self.tail_base = None;
        self.session_meta = None;
        self.session_last_revision = 0;
        self.session_last_len = 0;
        self.session_last_ts = None;
        self.sessions.clear();
    }
}

/// Pane-scoped overlay painting volume-by-price histograms, Point of Control
/// (POC), and Value Area (VAH/VAL) with scale-correct logarithmic and inverted
/// projection.
#[derive(Debug, Clone)]
pub struct VolumeProfilePrimitive {
    pane: PaneId,
    visible: bool,
    scope: VolumeProfileScope,
    session_prefix_max_end: Vec<i64>,
    placement: VolumeProfilePlacement,
    style: VolumeProfileStyle,
    layer: PrimitiveLayer,
    scratch: RefCell<VolumeProfileScratch>,
    #[cfg(test)]
    full_recompute_count: std::cell::Cell<usize>,
    #[cfg(test)]
    tail_update_count: std::cell::Cell<usize>,
}

impl Default for VolumeProfilePrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl VolumeProfilePrimitive {
    /// Creates a visible-range volume profile targeting [`PaneId::Main`] on
    /// [`VolumeProfilePlacement::Right`] behind series.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pane: PaneId::Main,
            visible: true,
            scope: VolumeProfileScope::VisibleRange,
            session_prefix_max_end: Vec::new(),
            placement: VolumeProfilePlacement::Right,
            style: VolumeProfileStyle::default(),
            layer: PrimitiveLayer::BehindSeries,
            scratch: RefCell::new(VolumeProfileScratch::default()),
            #[cfg(test)]
            full_recompute_count: std::cell::Cell::new(0),
            #[cfg(test)]
            tail_update_count: std::cell::Cell::new(0),
        }
    }

    /// Creates a volume profile targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            ..Self::new()
        })
    }

    /// Returns the pane this primitive is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Returns whether this volume profile overlay is visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides this volume profile histogram, boundary lines, and POC
    /// axis tag.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Returns the active aggregation scope.
    #[must_use]
    pub fn profile_scope(&self) -> &VolumeProfileScope {
        &self.scope
    }

    /// Atomically validates and replaces the active aggregation scope.
    ///
    /// `Sessions` intervals are sorted by `(start, end)` after validation so
    /// off-screen sessions can be culled with `O(log S)` binary search.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidBand`] if any fixed range or session does
    /// not satisfy `start < end`, leaving the previous scope untouched.
    pub fn try_set_profile_scope(&mut self, scope: VolumeProfileScope) -> Result<(), OverlayError> {
        let (normalized, prefix) = match scope {
            VolumeProfileScope::VisibleRange => (VolumeProfileScope::VisibleRange, Vec::new()),
            VolumeProfileScope::Range { start, end } => {
                if start >= end {
                    return Err(OverlayError::InvalidBand {
                        index: 0,
                        start,
                        end,
                    });
                }
                (VolumeProfileScope::Range { start, end }, Vec::new())
            }
            VolumeProfileScope::Sessions(mut sessions) => {
                for (index, &(start, end)) in sessions.iter().enumerate() {
                    if start >= end {
                        return Err(OverlayError::InvalidBand { index, start, end });
                    }
                }
                sessions.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let mut prefix = Vec::with_capacity(sessions.len());
                let mut running_end = i64::MIN;
                for &(_, end) in &sessions {
                    running_end = running_end.max(end);
                    prefix.push(running_end);
                }
                (VolumeProfileScope::Sessions(sessions), prefix)
            }
        };
        self.scope = normalized;
        self.session_prefix_max_end = prefix;
        self.scratch.borrow_mut().clear();
        Ok(())
    }

    /// Returns the horizontal anchor edge for profile bars.
    #[must_use]
    pub fn placement(&self) -> VolumeProfilePlacement {
        self.placement
    }

    /// Sets the horizontal anchor edge for profile bars.
    pub fn set_placement(&mut self, placement: VolumeProfilePlacement) {
        self.placement = placement;
    }

    /// Returns the active visual and calculation style.
    #[must_use]
    pub fn style(&self) -> &VolumeProfileStyle {
        &self.style
    }

    /// Atomically validates and replaces the active style.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] if any field is out of range, non-finite, or
    /// invalid, leaving the previous style untouched.
    pub fn try_set_style(&mut self, style: VolumeProfileStyle) -> Result<(), OverlayError> {
        style.validate()?;
        self.style = style;
        self.scratch.borrow_mut().clear();
        Ok(())
    }

    /// Returns the Z-order layer where this profile is painted.
    #[must_use]
    pub fn layer(&self) -> PrimitiveLayer {
        self.layer
    }

    /// Changes the Z-order layer where this profile is painted.
    pub fn set_layer(&mut self, layer: PrimitiveLayer) {
        self.layer = layer;
    }

    fn single_snapshot_for_model(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
    ) -> Option<Rc<VolumeProfileSnapshot>> {
        if model.is_scalar_main() {
            return None;
        }
        let store = model.store();
        let (scope_tag, range_start, range_end, view_range) = match &self.scope {
            VolumeProfileScope::VisibleRange => {
                if visible_range.is_empty() {
                    return None;
                }
                (
                    0u8,
                    visible_range.start as i64,
                    visible_range.end as i64,
                    visible_range,
                )
            }
            VolumeProfileScope::Range { start, end } => {
                let v0 = model.view_lower_bound_timestamp(*start);
                let v1 = model.view_lower_bound_timestamp(*end);
                if v0 >= v1 {
                    return None;
                }
                (1u8, *start, *end, v0..v1)
            }
            VolumeProfileScope::Sessions(_) => return None,
        };

        let store_len = store.len();
        let view_len = model.view_len();
        let curr_last_ts = store.timestamps().last().copied();
        let key = CacheKey {
            scope_tag,
            store_id: store.id(),
            generation: store.generation(),
            revision: store.revision(),
            view_revision: model.view_revision(),
            range_start,
            range_end,
            row_count: self.style.row_count,
            va_pct_bits: canonical_f32_bits(self.style.value_area_percent),
        };

        enum CacheDecision {
            Hit(Option<Rc<VolumeProfileSnapshot>>),
            TailUpdate(VisibleTailBase),
            Recompute,
        }

        let decision = {
            let scratch = self.scratch.borrow();
            if scratch.key == Some(key) {
                CacheDecision::Hit(scratch.snapshot.clone())
            } else if let Some(prev) = scratch.key
                && prev.scope_tag == key.scope_tag
                && prev.store_id == key.store_id
                && prev.generation == key.generation
                && prev.view_revision == key.view_revision
                && prev.range_start == key.range_start
                && prev.range_end == key.range_end
                && prev.row_count == key.row_count
                && prev.va_pct_bits == key.va_pct_bits
            {
                if scope_tag == 1
                    && store_len >= scratch.last_store_len
                    && view_len >= scratch.last_view_len
                    && scratch.last_tail_ts.is_some_and(|t| t >= range_end)
                    && curr_last_ts.is_some_and(|t| t >= range_end)
                {
                    // Fixed historical [start, end) range cannot be affected by a
                    // live tail upsert/append at timestamp >= end.
                    CacheDecision::Hit(scratch.snapshot.clone())
                } else if scope_tag == 0
                    && store_len >= scratch.last_store_len
                    && view_len >= scratch.last_view_len
                    && view_range.end < scratch.last_view_len
                    && view_range.end < view_len
                {
                    // Tail bar sits strictly past the visible window.
                    CacheDecision::Hit(scratch.snapshot.clone())
                } else if scope_tag == 0
                    && store_len >= scratch.last_store_len
                    && view_len == scratch.last_view_len
                    && view_range.end == view_len
                    && store_len > 0
                    && model
                        .view_source_index(view_len - 1)
                        .is_some_and(|last_view_src| last_view_src != store_len - 1)
                {
                    // Tail bar is excluded by view_time_ranges, so live tail
                    // upserts cannot affect any bar in the active view.
                    CacheDecision::Hit(scratch.snapshot.clone())
                } else if scope_tag == 0
                    && store_len == scratch.last_store_len
                    && view_len == scratch.last_view_len
                    && view_range.end == view_len
                    && let Some(tail_idx) = store_len.checked_sub(1)
                    && model.view_source_index(view_range.end - 1) == Some(tail_idx)
                    && let Some(ref base) = scratch.tail_base
                    && let Some(tail) = store.get(tail_idx)
                    && tail.open.is_finite()
                    && tail.high.is_finite()
                    && tail.low.is_finite()
                    && tail.close.is_finite()
                    && tail.volume.is_finite()
                    && tail.volume >= 0.0
                    && tail.low >= base.min_price
                    && tail.high <= base.max_price
                {
                    CacheDecision::TailUpdate(base.clone())
                } else {
                    CacheDecision::Recompute
                }
            } else {
                CacheDecision::Recompute
            }
        };

        match decision {
            CacheDecision::Hit(hit) => {
                let mut scratch = self.scratch.borrow_mut();
                scratch.key = Some(key);
                scratch.last_store_len = store_len;
                scratch.last_view_len = view_len;
                scratch.last_tail_ts = curr_last_ts;
                hit
            }
            CacheDecision::TailUpdate(base) => {
                #[cfg(test)]
                self.tail_update_count.set(self.tail_update_count.get() + 1);
                let mut bins = base.base_bins.clone();
                let tail = store.get(store_len - 1).expect("tail index valid");
                accumulate_bar_into_bins(
                    &mut bins,
                    base.min_price,
                    base.bin_height,
                    tail.open,
                    tail.high,
                    tail.low,
                    tail.close,
                    tail.volume,
                );
                let computed = finalize_from_bins(
                    bins,
                    base.min_price,
                    base.max_price,
                    self.style.value_area_percent,
                )
                .map(Rc::new);
                let mut scratch = self.scratch.borrow_mut();
                scratch.key = Some(key);
                scratch.snapshot.clone_from(&computed);
                scratch.last_store_len = store_len;
                scratch.last_view_len = view_len;
                scratch.last_tail_ts = curr_last_ts;
                computed
            }
            CacheDecision::Recompute => {
                #[cfg(test)]
                self.full_recompute_count
                    .set(self.full_recompute_count.get() + 1);
                let tail_src = (scope_tag == 0
                    && view_range.end == view_len
                    && view_range.len() >= 2
                    && store_len > 0
                    && model.view_source_index(view_range.end - 1) == Some(store_len - 1))
                .then_some(store_len - 1);
                let (computed, tail_base) = compute_volume_profile_for_view_with_tail_base(
                    model,
                    view_range,
                    self.style.row_count,
                    self.style.value_area_percent,
                    tail_src,
                );
                let computed = computed.map(Rc::new);
                let mut scratch = self.scratch.borrow_mut();
                scratch.key = Some(key);
                scratch.snapshot.clone_from(&computed);
                scratch.last_store_len = store_len;
                scratch.last_view_len = view_len;
                scratch.last_tail_ts = curr_last_ts;
                scratch.tail_base = tail_base;
                computed
            }
        }
    }

    fn single_snapshot_for_ctx(
        &self,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<Rc<VolumeProfileSnapshot>> {
        self.single_snapshot_for_model(ctx.model(), ctx.visible_range())
    }

    fn sync_session_cache(&self, model: &ChartModel) {
        let store = model.store();
        let meta = SessionCacheMeta {
            store_id: store.id(),
            generation: store.generation(),
            view_revision: model.view_revision(),
            row_count: self.style.row_count,
            va_pct_bits: canonical_f32_bits(self.style.value_area_percent),
        };
        let revision = store.revision();
        let len = store.len();
        let curr_last_ts = store.timestamps().last().copied();
        let mut scratch = self.scratch.borrow_mut();
        if scratch.session_meta != Some(meta) {
            scratch.sessions.clear();
            scratch.session_meta = Some(meta);
            scratch.session_last_revision = revision;
            scratch.session_last_len = len;
            scratch.session_last_ts = curr_last_ts;
            return;
        }
        if revision == scratch.session_last_revision {
            return;
        }
        let prev_len = scratch.session_last_len;
        let prev_last_ts = scratch.session_last_ts;
        if len < prev_len {
            scratch.sessions.clear();
        } else if let (Some(prev_ts), Some(curr_ts)) = (prev_last_ts, curr_last_ts) {
            let lo = prev_ts.min(curr_ts);
            let hi = prev_ts.max(curr_ts);
            scratch
                .sessions
                .retain(|&(s_start, s_end), _| !(s_start <= hi && s_end > lo));
        } else {
            scratch.sessions.clear();
        }
        scratch.session_last_revision = revision;
        scratch.session_last_len = len;
        scratch.session_last_ts = curr_last_ts;
    }

    fn session_snapshot_for_model(
        &self,
        model: &ChartModel,
        sess_start: i64,
        sess_end: i64,
    ) -> Option<Rc<VolumeProfileSnapshot>> {
        let cached = {
            let scratch = self.scratch.borrow();
            scratch.sessions.get(&(sess_start, sess_end)).cloned()
        };
        if let Some(hit) = cached {
            return hit;
        }
        let v0 = model.view_lower_bound_timestamp(sess_start);
        let v1 = model.view_lower_bound_timestamp(sess_end);
        let computed = if v0 < v1 {
            compute_volume_profile_for_view(
                model,
                v0..v1,
                self.style.row_count,
                self.style.value_area_percent,
            )
            .map(Rc::new)
        } else {
            None
        };
        let mut scratch = self.scratch.borrow_mut();
        scratch
            .sessions
            .insert((sess_start, sess_end), computed.clone());
        computed
    }

    fn poc_color(&self, ctx: &PrimitivePaintContext<'_>) -> Hsla {
        self.style
            .poc_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or_else(|| ctx.resolve_color(DEFAULT_POC_COLOR))
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_snapshot(
        &self,
        snapshot: &VolumeProfileSnapshot,
        span_left: f64,
        span_right: f64,
        ctx: &PrimitivePaintContext<'_>,
        window: &mut Window,
    ) {
        let span_width = span_right - span_left;
        if span_width <= 0.5 || snapshot.max_bin_volume <= 0.0 {
            return;
        }
        let max_bar_width = span_width * f64::from(self.style.width_ratio);
        if max_bar_width <= 0.0 {
            return;
        }

        let up_base = self
            .style
            .up_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(ctx.palette().up_candle);
        let down_base = self
            .style
            .down_color
            .map(|c| ctx.resolve_color(c))
            .unwrap_or(ctx.palette().down_candle);

        for (idx, bin) in snapshot.bins.iter().enumerate() {
            let total = bin.total_volume();
            if total <= 0.0 {
                continue;
            }
            let (Some(y_lo), Some(y_hi)) = (ctx.value_to_y(bin.low), ctx.value_to_y(bin.high))
            else {
                continue;
            };
            if !y_lo.is_finite() || !y_hi.is_finite() {
                continue;
            }
            let raw_top = y_lo.min(y_hi);
            let raw_bottom = y_lo.max(y_hi);
            let (top, bar_h) = if (raw_bottom - raw_top) <= 0.5 {
                (raw_top - 1.0, 2.0)
            } else {
                let gap = f64::from(self.style.row_gap).min((raw_bottom - raw_top) * 0.5);
                let h = (raw_bottom - raw_top - gap).max(1.0);
                (raw_top + gap * 0.5, h)
            };

            let bar_total_w = (total / snapshot.max_bin_volume) * max_bar_width;
            if bar_total_w <= 0.0 {
                continue;
            }
            let in_va = self.style.show_value_area
                && idx >= snapshot.value_area_low_index
                && idx <= snapshot.value_area_high_index;
            let alpha_scale = f32::from(if in_va {
                self.style.value_area_alpha
            } else {
                self.style.outside_area_alpha
            }) / 255.0;

            if self.style.show_up_down_split {
                let up_w = bar_total_w * (bin.up_volume / total);
                let down_w = (bar_total_w - up_w).max(0.0);
                let mut up_col = up_base;
                up_col.a = (up_col.a * alpha_scale).clamp(0.0, 1.0);
                let mut down_col = down_base;
                down_col.a = (down_col.a * alpha_scale).clamp(0.0, 1.0);
                let (up_x, down_x) = match self.placement {
                    VolumeProfilePlacement::Right => {
                        (span_right - up_w, span_right - up_w - down_w)
                    }
                    VolumeProfilePlacement::Left => (span_left, span_left + up_w),
                };
                if up_w > 0.25 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(up_x as f32), px(top as f32)),
                            size(px(up_w as f32), px(bar_h as f32)),
                        ),
                        up_col,
                    ));
                }
                if down_w > 0.25 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(down_x as f32), px(top as f32)),
                            size(px(down_w as f32), px(bar_h as f32)),
                        ),
                        down_col,
                    ));
                }
            } else {
                let mut col = up_base;
                col.a = (col.a * alpha_scale).clamp(0.0, 1.0);
                let x = match self.placement {
                    VolumeProfilePlacement::Right => span_right - bar_total_w,
                    VolumeProfilePlacement::Left => span_left,
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(x as f32), px(top as f32)),
                        size(px(bar_total_w as f32), px(bar_h as f32)),
                    ),
                    col,
                ));
            }
        }

        if self.style.show_value_area_lines {
            let va_color = self
                .style
                .value_area_line_color
                .map(|c| ctx.resolve_color(c))
                .unwrap_or(ctx.palette().muted_text);
            for price in [snapshot.value_area_high, snapshot.value_area_low] {
                if let Some(y) = ctx.value_to_y(price)
                    && y.is_finite()
                {
                    paint_horizontal_line(
                        window,
                        span_left,
                        span_right,
                        y,
                        self.style.value_area_line_width,
                        self.style.value_area_line_pattern,
                        va_color,
                        ctx,
                    );
                }
            }
        }

        if self.style.show_poc_line
            && let Some(poc_y) = ctx.value_to_y(snapshot.poc_price)
            && poc_y.is_finite()
        {
            paint_horizontal_line(
                window,
                span_left,
                span_right,
                poc_y,
                self.style.poc_line_width,
                self.style.poc_line_pattern,
                self.poc_color(ctx),
                ctx,
            );
        }
    }
}

fn compute_volume_profile_for_view(
    model: &ChartModel,
    view_range: Range<usize>,
    row_count: usize,
    value_area_percent: f32,
) -> Option<VolumeProfileSnapshot> {
    if view_range.is_empty() || model.is_scalar_main() {
        return None;
    }
    compute_volume_profile_from_indices(
        model.store(),
        |visit| {
            model.for_each_source_index_in_view(view_range.clone(), |_, src| visit(src));
        },
        row_count,
        value_area_percent,
    )
}

fn compute_volume_profile_for_view_with_tail_base(
    model: &ChartModel,
    view_range: Range<usize>,
    row_count: usize,
    value_area_percent: f32,
    tail_src: Option<usize>,
) -> (Option<VolumeProfileSnapshot>, Option<VisibleTailBase>) {
    let Some(tail_idx) = tail_src else {
        return (
            compute_volume_profile_for_view(model, view_range, row_count, value_area_percent),
            None,
        );
    };
    if row_count == 0 || !value_area_percent.is_finite() || view_range.is_empty() {
        return (None, None);
    }
    let store = model.store();
    let opens = store.opens();
    let highs = store.highs();
    let lows = store.lows();
    let closes = store.closes();
    let volumes = store.volumes();

    let mut base_min = f64::INFINITY;
    let mut base_max = f64::NEG_INFINITY;
    let mut has_base_positive_volume = false;
    model.for_each_source_index_in_view(view_range.clone(), |_, idx| {
        if idx == tail_idx {
            return;
        }
        let vol = volumes[idx];
        let low = lows[idx];
        let high = highs[idx];
        let open = opens[idx];
        let close = closes[idx];
        if vol.is_finite()
            && vol > 0.0
            && low.is_finite()
            && high.is_finite()
            && open.is_finite()
            && close.is_finite()
        {
            base_min = base_min.min(low);
            base_max = base_max.max(high);
            has_base_positive_volume = true;
        }
    });

    let tail_valid = volumes[tail_idx].is_finite()
        && volumes[tail_idx] >= 0.0
        && lows[tail_idx].is_finite()
        && highs[tail_idx].is_finite()
        && opens[tail_idx].is_finite()
        && closes[tail_idx].is_finite();
    let tail_fits_base = has_base_positive_volume
        && base_min.is_finite()
        && base_max.is_finite()
        && base_max > base_min
        && (base_max - base_min).is_finite()
        && tail_valid
        && lows[tail_idx] >= base_min
        && highs[tail_idx] <= base_max;

    if !tail_fits_base {
        return (
            compute_volume_profile_for_view(model, view_range, row_count, value_area_percent),
            None,
        );
    }

    let (mut base_bins, bin_height) = build_empty_bins(base_min, base_max, row_count);
    model.for_each_source_index_in_view(view_range, |_, idx| {
        if idx == tail_idx {
            return;
        }
        accumulate_bar_into_bins(
            &mut base_bins,
            base_min,
            bin_height,
            opens[idx],
            highs[idx],
            lows[idx],
            closes[idx],
            volumes[idx],
        );
    });
    let mut full_bins = base_bins.clone();
    accumulate_bar_into_bins(
        &mut full_bins,
        base_min,
        bin_height,
        opens[tail_idx],
        highs[tail_idx],
        lows[tail_idx],
        closes[tail_idx],
        volumes[tail_idx],
    );
    let snap = finalize_from_bins(full_bins, base_min, base_max, value_area_percent);
    let base = VisibleTailBase {
        min_price: base_min,
        max_price: base_max,
        bin_height,
        base_bins,
    };
    (snap, Some(base))
}

fn visible_session_start(prefix_max_end: &[i64], vis_lo_ts: i64) -> usize {
    prefix_max_end.partition_point(|&max_end| max_end <= vis_lo_ts)
}

impl Primitive for VolumeProfilePrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        self.layer
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, _cx: &mut App) {
        if !self.visible {
            return;
        }
        let model = ctx.model();
        let visible = ctx.visible_range();
        if model.is_scalar_main() || visible.is_empty() {
            return;
        }
        let plot = ctx.plot_bounds();
        let plot_x = f32::from(plot.origin.x) as f64;
        let plot_right = plot_x + f32::from(plot.size.width) as f64;
        if plot_right <= plot_x {
            return;
        }

        match &self.scope {
            VolumeProfileScope::VisibleRange => {
                let Some(snapshot) = self.single_snapshot_for_ctx(ctx) else {
                    return;
                };
                window.with_content_mask(Some(ContentMask { bounds: plot }), |window| {
                    self.paint_snapshot(&snapshot, plot_x, plot_right, ctx, window);
                });
            }
            VolumeProfileScope::Range { start, end } => {
                let (Some(left), Some(right)) =
                    (ctx.timestamp_to_x(*start), ctx.timestamp_to_x(*end))
                else {
                    return;
                };
                if clamp_horizontal_span(left, right, plot_x, plot_right).is_none() {
                    return;
                }
                let Some(snapshot) = self.single_snapshot_for_ctx(ctx) else {
                    return;
                };
                let raw_lo = left.min(right);
                let raw_hi = left.max(right);
                window.with_content_mask(Some(ContentMask { bounds: plot }), |window| {
                    self.paint_snapshot(&snapshot, raw_lo, raw_hi, ctx, window);
                });
            }
            VolumeProfileScope::Sessions(sessions) => {
                if sessions.is_empty() {
                    return;
                }
                let Some(first_ts) = model.view_timestamp(visible.start) else {
                    return;
                };
                let Some(last_ts) = model.view_timestamp(visible.end - 1) else {
                    return;
                };
                self.sync_session_cache(model);
                let (vis_lo_ts, vis_hi_ts) =
                    visible_time_window(ctx, plot_x, plot_right).unwrap_or((first_ts, last_ts));
                let start_idx = visible_session_start(&self.session_prefix_max_end, vis_lo_ts);
                window.with_content_mask(Some(ContentMask { bounds: plot }), |window| {
                    for &(sess_start, sess_end) in &sessions[start_idx..] {
                        if sess_start > vis_hi_ts {
                            break;
                        }
                        if sess_end <= vis_lo_ts {
                            continue;
                        }
                        let (Some(left), Some(right)) =
                            (ctx.timestamp_to_x(sess_start), ctx.timestamp_to_x(sess_end))
                        else {
                            continue;
                        };
                        if clamp_horizontal_span(left, right, plot_x, plot_right).is_none() {
                            continue;
                        }
                        if let Some(snapshot) =
                            self.session_snapshot_for_model(model, sess_start, sess_end)
                        {
                            self.paint_snapshot(
                                &snapshot,
                                left.min(right),
                                left.max(right),
                                ctx,
                                window,
                            );
                        }
                    }
                });
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if !self.visible || !self.style.show_poc_axis_tag {
            return;
        }
        let Some(snapshot) = self.single_snapshot_for_ctx(ctx) else {
            return;
        };
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        if let Some(y) = ctx.value_to_y(snapshot.poc_price)
            && y >= y0
            && y <= y1
        {
            out.push(y);
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        if !self.visible || !self.style.show_poc_axis_tag {
            return;
        }
        let Some(snapshot) = self.single_snapshot_for_ctx(ctx) else {
            return;
        };
        let plot = ctx.plot_bounds();
        let y0 = f32::from(plot.origin.y) as f64;
        let y1 = y0 + f32::from(plot.size.height) as f64;
        let Some(raw_y) = ctx.value_to_y(snapshot.poc_price) else {
            return;
        };
        if raw_y < y0 || raw_y > y1 {
            return;
        }
        let resolved_y = ctx.resolved_value_axis_tag_y(0).unwrap_or(raw_y);
        let bg = self.poc_color(ctx);
        let fg = contrasting_text_color_over(bg, ctx.palette().panel_background);
        let text = ctx.format_value(snapshot.poc_price);
        ctx.paint_value_axis_tag(resolved_y, &text, bg, fg, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui_klinechart::core::{Bar, BarStore};

    use super::*;

    fn bar(ts: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Bar {
        Bar::new(ts, open, high, low, close, volume).unwrap()
    }

    #[test]
    fn volume_profile_flat_bar_zero_volume_and_proportional_split() {
        // Empty and zero-volume stores return None.
        let empty = BarStore::new();
        assert!(compute_volume_profile(&empty, 0..0, 10, 70.0).is_none());

        let mut zero_vol = BarStore::new();
        zero_vol
            .try_append(bar(0, 100.0, 105.0, 95.0, 102.0, 0.0))
            .unwrap();
        assert!(compute_volume_profile(&zero_vol, 0..1, 10, 70.0).is_none());

        // Flat bar puts all volume in the middle bin without dividing by zero.
        let mut flat = BarStore::new();
        flat.try_append(bar(0, 100.0, 100.0, 100.0, 100.0, 50.0))
            .unwrap();
        let snap = compute_volume_profile(&flat, 0..1, 5, 70.0).unwrap();
        assert_eq!(snap.bins.len(), 5);
        assert_eq!(snap.poc_index, 2);
        assert_eq!(snap.poc_price, 100.0);
        assert_eq!(snap.bins[2].up_volume, 50.0);
        assert_eq!(snap.bins[2].down_volume, 0.0);
        assert_eq!(snap.value_area_low, 100.0);
        assert_eq!(snap.value_area_high, 100.0);

        // Proportional overlap split across 4 bins of height 10 over [100, 140]:
        // Bar 1 (up): [105, 125], vol=100 -> 25% in [100,110], 50% in [110,120], 25% in [120,130]
        // Bar 2 (down): [100, 140], vol=40 -> 10 in each of the 4 bins.
        let mut store = BarStore::new();
        store
            .try_append(bar(0, 110.0, 125.0, 105.0, 120.0, 100.0))
            .unwrap();
        store
            .try_append(bar(60_000, 130.0, 140.0, 100.0, 110.0, 40.0))
            .unwrap();
        let snap = compute_volume_profile(&store, 0..2, 4, 70.0).unwrap();
        assert!((snap.total_volume - 140.0).abs() < 1e-9);
        assert!((snap.bins[0].up_volume - 25.0).abs() < 1e-9);
        assert!((snap.bins[0].down_volume - 10.0).abs() < 1e-9);
        assert!((snap.bins[1].up_volume - 50.0).abs() < 1e-9);
        assert!((snap.bins[1].down_volume - 10.0).abs() < 1e-9);
        assert!((snap.bins[2].up_volume - 25.0).abs() < 1e-9);
        assert!((snap.bins[2].down_volume - 10.0).abs() < 1e-9);
        assert!((snap.bins[3].up_volume - 0.0).abs() < 1e-9);
        assert!((snap.bins[3].down_volume - 10.0).abs() < 1e-9);
        assert_eq!(snap.poc_index, 1);
        assert!((snap.poc_price - 115.0).abs() < 1e-9);
    }

    #[test]
    fn volume_profile_poc_tie_break_and_value_area_percent_edges() {
        // Symmetric 4-bin profile: bars create equal volume at bins 0..=3 -> tie breaks toward middle.
        let mut store = BarStore::new();
        store
            .try_append(bar(0, 100.0, 140.0, 100.0, 140.0, 100.0))
            .unwrap();
        let snap_0 = compute_volume_profile(&store, 0..1, 4, 0.0).unwrap();
        assert_eq!(snap_0.poc_index, 1); // dist 0.5 beats 1.5; lower index wins tie between 1 and 2
        assert_eq!(snap_0.value_area_low_index, 1);
        assert_eq!(snap_0.value_area_high_index, 1);

        let snap_100 = compute_volume_profile(&store, 0..1, 4, 100.0).unwrap();
        assert_eq!(snap_100.value_area_low_index, 0);
        assert_eq!(snap_100.value_area_high_index, 3);

        // Asymmetric 5-bin profile: [10, 10, 100, 40, 10] over [0, 50]
        // Total = 170; 70% target = 119 -> POC (idx 2, 100) + idx 3 (40) = 140 >= 119 -> VA=[2, 3].
        let mut asym = BarStore::new();
        asym.try_append(bar(0, 0.0, 50.0, 0.0, 50.0, 50.0)).unwrap();
        asym.try_append(bar(1, 20.0, 30.0, 20.0, 30.0, 90.0))
            .unwrap();
        asym.try_append(bar(2, 30.0, 40.0, 30.0, 40.0, 30.0))
            .unwrap();
        let snap_70 = compute_volume_profile(&asym, 0..3, 5, 70.0).unwrap();
        assert_eq!(snap_70.poc_index, 2);
        assert_eq!(snap_70.value_area_low_index, 2);
        assert_eq!(snap_70.value_area_high_index, 3);
        assert!((snap_70.value_area_low - 20.0).abs() < 1e-9);
        assert!((snap_70.value_area_high - 40.0).abs() < 1e-9);
    }

    #[test]
    fn volume_profile_validation_is_atomic_and_sessions_sort_and_cull() {
        assert_eq!(
            VolumeProfilePrimitive::try_new(PaneId::named("  ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "  ".to_owned(),
            }
        );

        let mut vp = VolumeProfilePrimitive::new();
        let orig_style = vp.style().clone();

        let mut bad_rows = orig_style.clone();
        bad_rows.row_count = 0;
        assert!(matches!(
            vp.try_set_style(bad_rows),
            Err(OverlayError::InvalidCount {
                field: "volume_profile.row_count",
                value: 0,
                min: 1,
                max: 512,
            })
        ));
        assert_eq!(vp.style(), &orig_style);

        let mut bad_rows_hi = orig_style.clone();
        bad_rows_hi.row_count = 513;
        assert!(matches!(
            vp.try_set_style(bad_rows_hi),
            Err(OverlayError::InvalidCount {
                field: "volume_profile.row_count",
                value: 513,
                ..
            })
        ));
        assert_eq!(vp.style(), &orig_style);

        let mut bad_width = orig_style.clone();
        bad_width.width_ratio = 0.99;
        assert!(matches!(
            vp.try_set_style(bad_width),
            Err(OverlayError::InvalidRange {
                field: "volume_profile.width_ratio",
                ..
            })
        ));
        assert_eq!(vp.style(), &orig_style);

        let mut bad_va = orig_style.clone();
        bad_va.value_area_percent = 101.0;
        assert!(matches!(
            vp.try_set_style(bad_va),
            Err(OverlayError::InvalidRange {
                field: "volume_profile.value_area_percent",
                ..
            })
        ));
        assert_eq!(vp.style(), &orig_style);

        let mut bad_gap = orig_style.clone();
        bad_gap.row_gap = -0.5;
        assert!(matches!(
            vp.try_set_style(bad_gap),
            Err(OverlayError::InvalidRange {
                field: "volume_profile.row_gap",
                ..
            })
        ));
        assert_eq!(vp.style(), &orig_style);

        // Invalid range/session fails atomically.
        assert!(matches!(
            vp.try_set_profile_scope(VolumeProfileScope::Range {
                start: 100,
                end: 100
            }),
            Err(OverlayError::InvalidBand {
                index: 0,
                start: 100,
                end: 100,
            })
        ));
        assert_eq!(vp.profile_scope(), &VolumeProfileScope::VisibleRange);

        vp.try_set_profile_scope(VolumeProfileScope::Sessions(vec![
            (300, 500),
            (0, 100),
            (100, 250),
        ]))
        .unwrap();
        assert_eq!(
            vp.profile_scope(),
            &VolumeProfileScope::Sessions(vec![(0, 100), (100, 250), (300, 500)])
        );
        assert_eq!(vp.session_prefix_max_end, vec![100, 250, 500]);
        assert_eq!(visible_session_start(&vp.session_prefix_max_end, 100), 1);
        assert_eq!(visible_session_start(&vp.session_prefix_max_end, 260), 2);
        assert_eq!(visible_session_start(&vp.session_prefix_max_end, 600), 3);

        // Invalid subsequent session preserves previous sorted sessions.
        assert!(matches!(
            vp.try_set_profile_scope(VolumeProfileScope::Sessions(vec![(0, 50), (80, 70)])),
            Err(OverlayError::InvalidBand {
                index: 1,
                start: 80,
                end: 70,
            })
        ));
        assert_eq!(
            vp.profile_scope(),
            &VolumeProfileScope::Sessions(vec![(0, 100), (100, 250), (300, 500)])
        );
    }

    #[test]
    fn volume_profile_sessions_cache_reuses_historical_sessions_on_hover_and_live_tick() {
        let mut model = ChartModel::default();
        let bars = vec![
            bar(0, 100.0, 105.0, 95.0, 102.0, 100.0),
            bar(50, 102.0, 106.0, 98.0, 104.0, 120.0),
            bar(100, 104.0, 108.0, 101.0, 106.0, 150.0),
            bar(150, 106.0, 110.0, 103.0, 109.0, 200.0),
        ];
        model.store_mut().try_replace_all(&bars).unwrap();

        let mut vp = VolumeProfilePrimitive::new();
        vp.try_set_profile_scope(VolumeProfileScope::Sessions(vec![(0, 100), (100, 250)]))
            .unwrap();

        vp.sync_session_cache(&model);
        let s0_a = vp.session_snapshot_for_model(&model, 0, 100).unwrap();
        let s1_a = vp.session_snapshot_for_model(&model, 100, 250).unwrap();

        // Crosshair hover (unchanged revision) reuses both Rc allocations directly.
        vp.sync_session_cache(&model);
        let s0_hover = vp.session_snapshot_for_model(&model, 0, 100).unwrap();
        let s1_hover = vp.session_snapshot_for_model(&model, 100, 250).unwrap();
        assert!(Rc::ptr_eq(&s0_a, &s0_hover));
        assert!(Rc::ptr_eq(&s1_a, &s1_hover));

        // Live tick updating the tail bar in session [100, 250) invalidates ONLY session 2.
        model
            .store_mut()
            .try_upsert_last(bar(150, 106.0, 112.0, 103.0, 111.0, 450.0))
            .unwrap();
        vp.sync_session_cache(&model);
        let s0_tick = vp.session_snapshot_for_model(&model, 0, 100).unwrap();
        let s1_tick = vp.session_snapshot_for_model(&model, 100, 250).unwrap();
        assert!(
            Rc::ptr_eq(&s0_a, &s0_tick),
            "historical session must stay cached on live tail tick"
        );
        assert!(
            !Rc::ptr_eq(&s1_a, &s1_tick),
            "active session must recompute on live tail tick"
        );
        assert!((s1_tick.total_volume - 600.0).abs() < 1e-9);
        assert_eq!(canonical_f32_bits(-0.0), canonical_f32_bits(0.0));
    }

    #[test]
    fn volume_profile_range_skips_recompute_on_live_tail_and_updates_on_prepend_or_inside_range() {
        let mut model = ChartModel::default();
        let bars = vec![
            bar(100, 100.0, 110.0, 95.0, 105.0, 100.0),
            bar(200, 105.0, 112.0, 98.0, 108.0, 150.0),
            bar(300, 108.0, 115.0, 102.0, 111.0, 200.0),
            bar(400, 111.0, 116.0, 106.0, 114.0, 250.0),
        ];
        model.store_mut().try_replace_all(&bars).unwrap();

        let mut vp = VolumeProfilePrimitive::new();
        vp.try_set_profile_scope(VolumeProfileScope::Range {
            start: 100,
            end: 300,
        })
        .unwrap();

        let snap0 = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        assert!((snap0.total_volume - 250.0).abs() < 1e-9);

        // Live tail tick strictly past `end` (400 > 300) must skip recompute.
        model
            .store_mut()
            .try_upsert_last(bar(400, 111.0, 120.0, 106.0, 118.0, 900.0))
            .unwrap();
        let snap1 = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        assert!(Rc::ptr_eq(&snap0, &snap1));

        // Prepending older history bumps generation and forces recompute.
        model
            .store_mut()
            .try_prepend(bar(50, 98.0, 104.0, 94.0, 101.0, 80.0))
            .unwrap();
        let snap2 = vp.single_snapshot_for_model(&model, 0..5).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 2);
        assert!(!Rc::ptr_eq(&snap0, &snap2));

        // When tail bar sits inside [start, end), live tail upsert must recompute.
        vp.try_set_profile_scope(VolumeProfileScope::Range {
            start: 100,
            end: 500,
        })
        .unwrap();
        let snap3 = vp.single_snapshot_for_model(&model, 0..5).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 3);
        model
            .store_mut()
            .try_upsert_last(bar(400, 111.0, 122.0, 106.0, 120.0, 1_100.0))
            .unwrap();
        let snap4 = vp.single_snapshot_for_model(&model, 0..5).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 4);
        assert!((snap4.total_volume - snap3.total_volume - 200.0).abs() < 1e-9);
    }

    #[test]
    fn volume_profile_visible_range_skips_outside_tail_and_updates_tail_incrementally() {
        let mut model = ChartModel::default();
        let bars = vec![
            bar(100, 100.0, 120.0, 90.0, 110.0, 100.0),
            bar(200, 110.0, 125.0, 95.0, 115.0, 150.0),
            bar(300, 115.0, 118.0, 100.0, 112.0, 200.0),
            bar(400, 112.0, 116.0, 104.0, 114.0, 250.0),
        ];
        model.store_mut().try_replace_all(&bars).unwrap();

        let vp = VolumeProfilePrimitive::new();

        // When tail bar (index 3) is outside visible range 0..3, tail tick skips recompute.
        let hist0 = vp.single_snapshot_for_model(&model, 0..3).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        model
            .store_mut()
            .try_upsert_last(bar(400, 112.0, 130.0, 104.0, 128.0, 500.0))
            .unwrap();
        let hist1 = vp.single_snapshot_for_model(&model, 0..3).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        assert!(Rc::ptr_eq(&hist0, &hist1));

        // When tail bar is inside visible range 0..4: first compute has high=130 > base_max=125
        // so tail_base is not built; after bringing tail back inside base [90, 125], subsequent
        // live tail upserts use the incremental tail update path with exact parity.
        let _ = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 2);
        model
            .store_mut()
            .try_upsert_last(bar(400, 112.0, 120.0, 102.0, 118.0, 700.0))
            .unwrap();
        let full_base = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 3);
        assert_eq!(vp.tail_update_count.get(), 0);
        model
            .store_mut()
            .try_upsert_last(bar(400, 112.0, 122.0, 101.0, 121.0, 750.0))
            .unwrap();
        let inc1 = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 3);
        assert_eq!(vp.tail_update_count.get(), 1);
        let expected = compute_volume_profile(model.store(), 0..4, 24, 70.0).unwrap();
        assert!((inc1.total_volume - expected.total_volume).abs() < 1e-9);
        assert_eq!(inc1.poc_index, expected.poc_index);
        assert_eq!(inc1.value_area_low_index, expected.value_area_low_index);
        assert_eq!(inc1.value_area_high_index, expected.value_area_high_index);
        assert!(!Rc::ptr_eq(&full_base, &inc1));

        // Expanding tail bar past base high (125 -> 160) falls back cleanly to full recompute.
        model
            .store_mut()
            .try_upsert_last(bar(400, 112.0, 160.0, 102.0, 155.0, 900.0))
            .unwrap();
        let fallback = vp.single_snapshot_for_model(&model, 0..4).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 4);
        assert!((fallback.max_price - 160.0).abs() < 1e-9);
    }

    #[test]
    fn volume_profile_visible_range_skips_tail_excluded_by_view_time_ranges() {
        let mut model = ChartModel::default();
        let bars = vec![
            bar(100, 100.0, 110.0, 95.0, 105.0, 100.0),
            bar(200, 105.0, 115.0, 98.0, 108.0, 150.0),
            bar(300, 108.0, 118.0, 102.0, 112.0, 200.0),
            bar(400, 112.0, 120.0, 106.0, 115.0, 250.0),
        ];
        model.store_mut().try_replace_all(&bars).unwrap();
        model.try_set_view_time_ranges(&[(100, 350)]).unwrap();
        assert_eq!(model.view_len(), 3);

        let vp = VolumeProfilePrimitive::new();
        let snap0 = vp.single_snapshot_for_model(&model, 0..3).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        assert!((snap0.total_volume - 450.0).abs() < 1e-9);

        // Live tail upsert on excluded bar (ts=400 >= 350) must skip recompute.
        model
            .store_mut()
            .try_upsert_last(bar(400, 112.0, 130.0, 106.0, 128.0, 900.0))
            .unwrap();
        let snap1 = vp.single_snapshot_for_model(&model, 0..3).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 1);
        assert!(Rc::ptr_eq(&snap0, &snap1));

        // Appending a bar outside the view range bumps ChartModel::view_revision()
        // when the view cache rebuilds, triggering one recompute with unchanged volume.
        model
            .store_mut()
            .try_append(bar(500, 128.0, 135.0, 120.0, 132.0, 400.0))
            .unwrap();
        assert_eq!(model.view_len(), 3);
        let snap2 = vp.single_snapshot_for_model(&model, 0..3).unwrap();
        assert_eq!(vp.full_recompute_count.get(), 2);
        assert!((snap2.total_volume - 450.0).abs() < 1e-9);
    }
}
