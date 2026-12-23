//! Reusable per-pane scratch buffer and isotonic (PAVA) overlap solver for
//! right-axis value tags.

/// Reusable per-pane scratch buffer and exact isotonic (PAVA) overlap solver
/// for right-axis value tags.
#[derive(Default)]
pub(crate) struct ValueAxisTagScratch {
    pub(crate) raw_ys: Vec<f64>,
    pub(crate) resolved_ys: Vec<f64>,
    pub(crate) ranges: Vec<(usize, usize)>,
    order: Vec<usize>,
    blocks: Vec<(usize, usize, f64)>,
}

impl ValueAxisTagScratch {
    /// Clears all working buffers while retaining heap capacity.
    pub(crate) fn clear(&mut self) {
        self.raw_ys.clear();
        self.resolved_ys.clear();
        self.ranges.clear();
        self.order.clear();
        self.blocks.clear();
    }

    /// Resolves vertical centers for all tags recorded in [`Self::raw_ys`]
    /// inside `[pane_top, pane_bottom]`, keeping them clear of
    /// `fixed_obstacle` (`(anchor_y, fixed_height)`, e.g. the built-in
    /// last-price badge) when present.
    pub(crate) fn resolve(
        &mut self,
        pane_top: f64,
        pane_bottom: f64,
        fixed_obstacle: Option<(f64, f64)>,
        badge_h: f64,
        gap: f64,
    ) {
        self.resolved_ys.clear();
        self.resolved_ys.extend_from_slice(&self.raw_ys);
        if self.raw_ys.is_empty()
            || !pane_top.is_finite()
            || !pane_bottom.is_finite()
            || pane_bottom <= pane_top
        {
            return;
        }
        let min_center = pane_top + badge_h * 0.5;
        let max_center = pane_bottom - badge_h * 0.5;
        self.order.clear();
        self.order.reserve(self.raw_ys.len());
        for (idx, &y) in self.raw_ys.iter().enumerate() {
            if y.is_finite() {
                self.order.push(idx);
            }
        }
        if self.order.is_empty() {
            return;
        }
        if min_center >= max_center {
            let mid = (pane_top + pane_bottom) * 0.5;
            for &idx in &self.order {
                self.resolved_ys[idx] = mid;
            }
            return;
        }
        let raw_ys = &self.raw_ys;
        self.order
            .sort_by(|a, b| raw_ys[*a].total_cmp(&raw_ys[*b]).then_with(|| a.cmp(b)));

        let spacing = (badge_h + gap).max(1.0);
        if let Some((anchor, fixed_h)) =
            fixed_obstacle.filter(|(v, h)| v.is_finite() && h.is_finite())
        {
            let anchor_clearance = (fixed_h.max(0.0) * 0.5 + badge_h * 0.5 + gap).max(spacing);
            let upper_max = (anchor - anchor_clearance).min(max_center);
            let lower_min = (anchor + anchor_clearance).max(min_center);
            let cap_above = if upper_max >= min_center {
                ((upper_max - min_center) / spacing).floor() as usize + 1
            } else {
                0
            };
            let cap_below = if max_center >= lower_min {
                ((max_center - lower_min) / spacing).floor() as usize + 1
            } else {
                0
            };
            if cap_above == 0 && cap_below == 0 {
                solve_pava_band(
                    &self.order,
                    &self.raw_ys,
                    min_center,
                    max_center,
                    spacing,
                    &mut self.blocks,
                    &mut self.resolved_ys,
                );
            } else {
                let m = self.order.len();
                let mut split = self.order.partition_point(|&idx| self.raw_ys[idx] < anchor);
                if m <= cap_above.saturating_add(cap_below) {
                    split = split.clamp(m.saturating_sub(cap_below), cap_above);
                } else if cap_above == 0 {
                    split = 0;
                } else if cap_below == 0 {
                    split = m;
                }
                if split > 0 {
                    solve_pava_band(
                        &self.order[..split],
                        &self.raw_ys,
                        min_center,
                        upper_max,
                        spacing,
                        &mut self.blocks,
                        &mut self.resolved_ys,
                    );
                }
                if split < m {
                    solve_pava_band(
                        &self.order[split..],
                        &self.raw_ys,
                        lower_min,
                        max_center,
                        spacing,
                        &mut self.blocks,
                        &mut self.resolved_ys,
                    );
                }
            }
        } else {
            solve_pava_band(
                &self.order,
                &self.raw_ys,
                min_center,
                max_center,
                spacing,
                &mut self.blocks,
                &mut self.resolved_ys,
            );
        }
    }
}

fn solve_pava_band(
    indices: &[usize],
    raw_ys: &[f64],
    lo: f64,
    hi: f64,
    spacing: f64,
    blocks: &mut Vec<(usize, usize, f64)>,
    resolved_ys: &mut [f64],
) {
    if indices.is_empty() {
        return;
    }
    if indices.len() == 1 {
        resolved_ys[indices[0]] = raw_ys[indices[0]].clamp(lo, hi);
        return;
    }
    let n = indices.len();
    let eff_s = spacing.min(((hi - lo) / (n - 1) as f64).max(0.0));
    let z_hi = (hi - (n - 1) as f64 * eff_s).max(lo);
    blocks.clear();
    for (i, &idx) in indices.iter().enumerate() {
        let target = raw_ys[idx] - i as f64 * eff_s;
        blocks.push((i, 1, target));
        while blocks.len() >= 2 {
            let b_len = blocks.len();
            let prev = blocks[b_len - 2];
            let curr = blocks[b_len - 1];
            if prev.2 * curr.1 as f64 > curr.2 * prev.1 as f64 {
                blocks.pop();
                blocks[b_len - 2].1 += curr.1;
                blocks[b_len - 2].2 += curr.2;
            } else {
                break;
            }
        }
    }
    for &(start, count, sum) in blocks.iter() {
        let z = (sum / count as f64).clamp(lo, z_hi);
        for (k, &idx) in indices[start..(start + count)].iter().enumerate() {
            resolved_ys[idx] = (z + (start + k) as f64 * eff_s).clamp(lo, hi);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ValueAxisTagScratch;
    use crate::primitive::{last_price_tag_height, value_axis_tag_height};

    #[test]
    fn value_axis_tag_solver_preserves_spaced_tags_and_clamps_pane_edges() {
        let mut scratch = ValueAxisTagScratch::default();
        scratch.raw_ys.extend_from_slice(&[2.0, 100.0, 198.0]);
        scratch.resolve(0.0, 200.0, None, 20.0, 1.0);
        assert_eq!(scratch.resolved_ys, vec![10.0, 100.0, 190.0]);
    }

    #[test]
    fn value_axis_tag_solver_separates_clustered_and_identical_tags_monotonically() {
        let mut scratch = ValueAxisTagScratch::default();
        scratch.raw_ys.extend_from_slice(&[100.0, 100.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert_eq!(scratch.resolved_ys.len(), 3);
        // Spacing is 20.0 centered symmetrically around 100.0.
        assert!((scratch.resolved_ys[0] - 80.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[1] - 100.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[2] - 120.0).abs() < 1e-9);

        // Out-of-order inputs preserve monotone vertical order by raw_y.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[106.0, 96.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert!(scratch.resolved_ys[1] + 20.0 - 1e-9 <= scratch.resolved_ys[2]);
        assert!(scratch.resolved_ys[2] + 20.0 - 1e-9 <= scratch.resolved_ys[0]);
    }

    #[test]
    fn value_axis_tag_solver_avoids_fixed_last_price_spills_at_edges_and_handles_degenerate_inputs()
    {
        let mut scratch = ValueAxisTagScratch::default();

        // 1. Tags equal to / near fixed last-price anchor stay clear of anchor by >= 20px.
        scratch
            .raw_ys
            .extend_from_slice(&[95.0, 100.0, 100.0, 104.0]);
        scratch.resolve(0.0, 300.0, Some((100.0, 19.0)), 19.0, 1.0);
        for &y in &scratch.resolved_ys {
            assert!(
                (y - 100.0).abs() >= 20.0 - 1e-9,
                "expected tag {y} clear of anchor 100.0"
            );
        }
        let mut sorted = scratch.resolved_ys.clone();
        sorted.sort_by(f64::total_cmp);
        for pair in sorted.windows(2) {
            assert!(pair[1] - pair[0] >= 20.0 - 1e-9, "overlap in {sorted:?}");
        }

        // 2. Anchor near top edge spills tags below when cap_above == 0.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[10.0, 12.0]);
        scratch.resolve(0.0, 200.0, Some((10.0, 19.0)), 19.0, 1.0);
        assert!(scratch.resolved_ys.iter().all(|&y| y >= 30.0 - 1e-9));
        assert!(scratch.resolved_ys[1] - scratch.resolved_ys[0] >= 20.0 - 1e-9);

        // 3. Anchor near bottom edge spills tags above when cap_below == 0.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[190.0, 188.0]);
        scratch.resolve(0.0, 200.0, Some((190.0, 19.0)), 19.0, 1.0);
        assert!(scratch.resolved_ys.iter().all(|&y| y <= 170.0 + 1e-9));
        assert!(scratch.resolved_ys[0] - scratch.resolved_ys[1] >= 20.0 - 1e-9);

        // 4. Overcrowded pane compresses gracefully inside [min_center, max_center].
        scratch.clear();
        scratch
            .raw_ys
            .extend_from_slice(&[20.0, 25.0, 30.0, 35.0, 40.0]);
        scratch.resolve(0.0, 60.0, None, 19.0, 1.0);
        for &y in &scratch.resolved_ys {
            assert!((9.5 - 1e-9..=50.5 + 1e-9).contains(&y));
        }
        assert!(scratch.resolved_ys.windows(2).all(|w| w[0] < w[1]));

        // 5. Collapsed pane shorter than one badge centers finite tags without NaN.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[2.0, 6.0]);
        scratch.resolve(0.0, 8.0, Some((4.0, 19.0)), 19.0, 1.0);
        assert_eq!(scratch.resolved_ys, vec![4.0, 4.0]);

        // 6. Non-finite entries pass through untouched without poisoning finite tags.
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[f64::NAN, 100.0, 100.0]);
        scratch.resolve(0.0, 300.0, None, 19.0, 1.0);
        assert!(scratch.resolved_ys[0].is_nan());
        assert!((scratch.resolved_ys[1] - 90.0).abs() < 1e-9);
        assert!((scratch.resolved_ys[2] - 110.0).abs() < 1e-9);

        // 7. Taller fixed last-price obstacle (2-line subtitle pill) enforces full half-height clearance.
        let fixed_h = last_price_tag_height(12.0, 11.5, true);
        assert!(fixed_h > value_axis_tag_height(12.0));
        scratch.clear();
        scratch.raw_ys.extend_from_slice(&[98.0, 102.0]);
        scratch.resolve(0.0, 300.0, Some((100.0, fixed_h)), 19.0, 1.0);
        let min_clearance = fixed_h * 0.5 + 19.0 * 0.5 + 1.0;
        for &y in &scratch.resolved_ys {
            assert!(
                (y - 100.0).abs() >= min_clearance - 1e-9,
                "expected tag {y} clear of 2-line anchor by {min_clearance}"
            );
        }
    }
}
