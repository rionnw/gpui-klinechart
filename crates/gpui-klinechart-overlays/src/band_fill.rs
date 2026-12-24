//! Dual-series translucent cloud / band fill overlay (`BandFillPrimitive`).

use gpui_kit::{App, PathBuilder, Window, point, px};
use gpui_klinechart::{
    Color, PaneId, Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope, SeriesId,
};

use crate::error::{BandFillId, OverlayError, validate_pane};

const DEFAULT_FILL_ALPHA: u8 = 36;

/// Visual specification for filling the region between two mounted series on
/// the same pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandFillSpec {
    /// First mounted series (top boundary when `upper >= lower`).
    pub upper_series: SeriesId,
    /// Second mounted series (bottom boundary when `upper >= lower`).
    pub lower_series: SeriesId,
    /// Fill color when `upper >= lower`; `None` uses `ctx.palette().up_candle`
    /// at translucent alpha.
    pub upper_color: Option<Color>,
    /// Fill color when `upper < lower`; `None` uses `ctx.palette().down_candle`
    /// at translucent alpha.
    pub lower_color: Option<Color>,
    /// Whether this individual band is painted.
    pub visible: bool,
}

impl BandFillSpec {
    /// Creates a crossing-aware band using theme `up_candle` / `down_candle`
    /// translucent fills when colors are left as `None`.
    #[must_use]
    pub const fn new(upper_series: SeriesId, lower_series: SeriesId) -> Self {
        Self {
            upper_series,
            lower_series,
            upper_color: None,
            lower_color: None,
            visible: true,
        }
    }

    /// Creates a uniform-color band fill regardless of series crossing order.
    #[must_use]
    pub const fn uniform(upper_series: SeriesId, lower_series: SeriesId, color: Color) -> Self {
        Self {
            upper_series,
            lower_series,
            upper_color: Some(color),
            lower_color: Some(color),
            visible: true,
        }
    }
}

#[derive(Debug, Clone)]
struct BandFillEntry {
    id: BandFillId,
    spec: BandFillSpec,
}

/// Pane-scoped `BehindSeries` primitive painting crossing-aware filled bands
/// between pairs of mounted [`SeriesId`]s (e.g. Bollinger bands or cloud spans).
#[derive(Debug, Clone)]
pub struct BandFillPrimitive {
    pane: PaneId,
    visible: bool,
    next_id: u64,
    entries: Vec<BandFillEntry>,
}

impl Default for BandFillPrimitive {
    fn default() -> Self {
        Self::new()
    }
}

impl BandFillPrimitive {
    /// Creates an empty band fill overlay targeting [`PaneId::Main`].
    #[must_use]
    pub fn new() -> Self {
        Self::try_new(PaneId::Main).expect("main pane is always valid")
    }

    /// Creates an empty band fill overlay targeting `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::InvalidPaneId`] if `pane` is a blank subpane ID.
    pub fn try_new(pane: PaneId) -> Result<Self, OverlayError> {
        validate_pane(&pane)?;
        Ok(Self {
            pane,
            visible: true,
            next_id: 0,
            entries: Vec::new(),
        })
    }

    /// Returns the pane this primitive is mounted on.
    #[must_use]
    pub fn pane(&self) -> &PaneId {
        &self.pane
    }

    /// Returns whether all bands in this primitive are visible.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows or hides all bands owned by this primitive.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Registers a new band fill specification and returns its stable ID.
    pub fn add(&mut self, spec: BandFillSpec) -> BandFillId {
        let mut candidate = self.next_id;
        while self.entries.iter().any(|e| e.id.0 == candidate) {
            candidate = candidate.checked_add(1).unwrap_or(1);
        }
        let id = BandFillId(candidate);
        self.next_id = candidate.checked_add(1).unwrap_or(1);
        self.entries.push(BandFillEntry { id, spec });
        id
    }

    /// Replaces the specification for an existing band fill by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::BandFillNotFound`] if `id` is unknown.
    pub fn try_update(&mut self, id: BandFillId, spec: BandFillSpec) -> Result<(), OverlayError> {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return Err(OverlayError::BandFillNotFound { band_id: id });
        };
        entry.spec = spec;
        Ok(())
    }

    /// Toggles visibility of a single band fill by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::BandFillNotFound`] if `id` is unknown.
    pub fn try_set_band_visible(
        &mut self,
        id: BandFillId,
        visible: bool,
    ) -> Result<bool, OverlayError> {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return Err(OverlayError::BandFillNotFound { band_id: id });
        };
        if entry.spec.visible == visible {
            return Ok(false);
        }
        entry.spec.visible = visible;
        Ok(true)
    }

    /// Removes the band fill with `id`, returning its specification if present.
    pub fn remove(&mut self, id: BandFillId) -> Option<BandFillSpec> {
        let idx = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(idx).spec)
    }

    /// Removes all registered band fills.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Looks up a band fill specification by `id`.
    #[must_use]
    pub fn get(&self, id: BandFillId) -> Option<&BandFillSpec> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.spec)
    }

    /// Returns the number of registered bands.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no bands are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BandSample {
    x: f64,
    a_val: f64,
    b_val: f64,
    ya: f64,
    yb: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BandPiece {
    Quad {
        is_upper: bool,
        pts: [(f64, f64); 4],
    },
    Triangle {
        is_upper: bool,
        pts: [(f64, f64); 3],
    },
}

/// Splits one screen-space span between two series into non-overlapping upper
/// (`a >= b`) and lower (`a < b`) pieces, splitting strictly opposite signs at
/// the linear screen crossing so inverted scales and crossovers never bow-tie.
fn split_band_segment(s0: BandSample, s1: BandSample) -> ([BandPiece; 2], usize) {
    let d0 = s0.a_val - s0.b_val;
    let d1 = s1.a_val - s1.b_val;
    let dy0 = s0.ya - s0.yb;
    let dy1 = s1.ya - s1.yb;
    let dummy = BandPiece::Triangle {
        is_upper: true,
        pts: [(0.0, 0.0); 3],
    };

    if (d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0) {
        let denom = dy0 - dy1;
        let t = if denom.abs() > 1e-12 {
            (dy0 / denom).clamp(0.0, 1.0)
        } else {
            (d0 / (d0 - d1)).clamp(0.0, 1.0)
        };
        let xc = s0.x + t * (s1.x - s0.x);
        let yc = s0.ya + t * (s1.ya - s0.ya);
        let first_upper = d0 > 0.0;
        return (
            [
                BandPiece::Triangle {
                    is_upper: first_upper,
                    pts: [(s0.x, s0.ya), (xc, yc), (s0.x, s0.yb)],
                },
                BandPiece::Triangle {
                    is_upper: !first_upper,
                    pts: [(xc, yc), (s1.x, s1.ya), (s1.x, s1.yb)],
                },
            ],
            2,
        );
    }

    let is_upper = d0 >= 0.0 && d1 >= 0.0;
    (
        [
            BandPiece::Quad {
                is_upper,
                pts: [(s0.x, s0.ya), (s1.x, s1.ya), (s1.x, s1.yb), (s0.x, s0.yb)],
            },
            dummy,
        ],
        1,
    )
}

fn push_piece(
    piece: BandPiece,
    upper_builder: &mut PathBuilder,
    lower_builder: &mut PathBuilder,
    has_upper: &mut bool,
    has_lower: &mut bool,
) {
    let (is_upper, pts): (bool, &[(f64, f64)]) = match piece {
        BandPiece::Quad { is_upper, ref pts } => (is_upper, pts.as_slice()),
        BandPiece::Triangle { is_upper, ref pts } => (is_upper, pts.as_slice()),
    };
    let builder = if is_upper {
        *has_upper = true;
        upper_builder
    } else {
        *has_lower = true;
        lower_builder
    };
    builder.move_to(point(px(pts[0].0 as f32), px(pts[0].1 as f32)));
    for &(x, y) in &pts[1..] {
        builder.line_to(point(px(x as f32), px(y as f32)));
    }
    builder.close();
}

impl Primitive for BandFillPrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::BehindSeries
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, _cx: &mut App) {
        if !self.visible || self.entries.is_empty() {
            return;
        }
        let visible = ctx.visible_range();
        let model = ctx.model();
        let view_len = model.view_len();
        if visible.is_empty() || view_len == 0 {
            return;
        }
        let range = visible.start.saturating_sub(1)..(visible.end + 1).min(view_len);
        let default_alpha = f32::from(DEFAULT_FILL_ALPHA) / 255.0;

        for entry in &self.entries {
            if !entry.spec.visible || entry.spec.upper_series == entry.spec.lower_series {
                continue;
            }
            let mut upper_frame = None;
            let mut lower_frame = None;
            for frame in ctx.pane_series() {
                if frame.id == Some(entry.spec.upper_series) {
                    upper_frame = Some(frame);
                } else if frame.id == Some(entry.spec.lower_series) {
                    lower_frame = Some(frame);
                }
            }
            let (Some(upper), Some(lower)) = (upper_frame, lower_frame) else {
                continue;
            };
            if !upper.visible || !lower.visible {
                continue;
            }

            let mut upper_builder = PathBuilder::fill();
            let mut lower_builder = PathBuilder::fill();
            let mut has_upper = false;
            let mut has_lower = false;
            let mut prev: Option<BandSample> = None;

            for view_index in range.clone() {
                let (Some(a_val), Some(b_val)) = (
                    upper.value_at(model, view_index),
                    lower.value_at(model, view_index),
                ) else {
                    prev = None;
                    continue;
                };
                if !a_val.is_finite() || !b_val.is_finite() {
                    prev = None;
                    continue;
                }
                let (Some(x), Some(ya), Some(yb)) = (
                    ctx.index_to_x(view_index),
                    ctx.value_to_y(a_val),
                    ctx.value_to_y(b_val),
                ) else {
                    prev = None;
                    continue;
                };
                if !x.is_finite() || !ya.is_finite() || !yb.is_finite() {
                    prev = None;
                    continue;
                }
                let curr = BandSample {
                    x,
                    a_val,
                    b_val,
                    ya,
                    yb,
                };
                if let Some(p) = prev {
                    let (pieces, count) = split_band_segment(p, curr);
                    for &piece in &pieces[..count] {
                        push_piece(
                            piece,
                            &mut upper_builder,
                            &mut lower_builder,
                            &mut has_upper,
                            &mut has_lower,
                        );
                    }
                }
                prev = Some(curr);
            }

            if has_upper && let Ok(path) = upper_builder.build() {
                let color = entry
                    .spec
                    .upper_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or_else(|| {
                        let mut c = ctx.palette().up_candle;
                        c.a = default_alpha;
                        c
                    });
                window.paint_path(path, color);
            }
            if has_lower && let Ok(path) = lower_builder.build() {
                let color = entry
                    .spec
                    .lower_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or_else(|| {
                        let mut c = ctx.palette().down_candle;
                        c.a = default_alpha;
                        c
                    });
                window.paint_path(path, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_fill_crud_and_crossing_split_math() {
        assert_eq!(
            BandFillPrimitive::try_new(PaneId::named("   ")).unwrap_err(),
            OverlayError::InvalidPaneId {
                pane_id: "   ".to_owned(),
            }
        );
        let mut bands = BandFillPrimitive::try_new(PaneId::Main).unwrap();
        assert!(bands.is_empty());
        assert!(bands.is_visible());
        bands.set_visible(false);
        assert!(!bands.is_visible());
        assert!(matches!(
            bands.try_set_band_visible(BandFillId(99), true),
            Err(OverlayError::BandFillNotFound {
                band_id: BandFillId(99)
            })
        ));

        // Same side produces 1 quad.
        let s0 = BandSample {
            x: 0.0,
            a_val: 110.0,
            b_val: 100.0,
            ya: 40.0,
            yb: 60.0,
        };
        let s1_same = BandSample {
            x: 10.0,
            a_val: 112.0,
            b_val: 102.0,
            ya: 36.0,
            yb: 56.0,
        };
        let (pieces, count) = split_band_segment(s0, s1_same);
        assert_eq!(count, 1);
        assert!(matches!(pieces[0], BandPiece::Quad { is_upper: true, .. }));

        // Crossover splits strictly at screen midpoint (x=5, y=50) into 2 triangles.
        let s_cross_0 = BandSample {
            x: 0.0,
            a_val: 110.0,
            b_val: 100.0,
            ya: 40.0,
            yb: 60.0,
        };
        let s_cross_1 = BandSample {
            x: 10.0,
            a_val: 90.0,
            b_val: 100.0,
            ya: 60.0,
            yb: 40.0,
        };
        let (pieces, count) = split_band_segment(s_cross_0, s_cross_1);
        assert_eq!(count, 2);
        match (pieces[0], pieces[1]) {
            (
                BandPiece::Triangle {
                    is_upper: true,
                    pts: p0,
                },
                BandPiece::Triangle {
                    is_upper: false,
                    pts: p1,
                },
            ) => {
                assert!((p0[1].0 - 5.0).abs() < 1e-9);
                assert!((p0[1].1 - 50.0).abs() < 1e-9);
                assert_eq!(p0[1], p1[0]);
            }
            other => panic!("unexpected split pieces: {other:?}"),
        }

        // Inverted screen Y still classifies upper vs lower by raw value sign.
        let s_inv_0 = BandSample {
            x: 0.0,
            a_val: 110.0,
            b_val: 100.0,
            ya: 80.0,
            yb: 20.0,
        };
        let s_inv_1 = BandSample {
            x: 10.0,
            a_val: 90.0,
            b_val: 100.0,
            ya: 20.0,
            yb: 80.0,
        };
        let (inv_pieces, inv_count) = split_band_segment(s_inv_0, s_inv_1);
        assert_eq!(inv_count, 2);
        assert!(matches!(
            inv_pieces[0],
            BandPiece::Triangle { is_upper: true, .. }
        ));
        assert!(matches!(
            inv_pieces[1],
            BandPiece::Triangle {
                is_upper: false,
                ..
            }
        ));
    }
}
