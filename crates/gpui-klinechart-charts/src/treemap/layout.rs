//! Pure squarified treemap data structures and Bruls–Huizing–van Wijk (2000)
//! layout engine.

use super::TreemapStyle;

const MAX_TREEMAP_DEPTH: usize = 64;
const MIN_RECURSION_EXTENT: f32 = 2.0;

/// Hierarchical node in a treemap dataset.
///
/// Leaves represent individual assets or items sized by [`Self::weight`] and
/// colored by [`Self::change`]. Nodes with non-empty [`Self::children`] act as
/// groups (for example, market sectors or industries).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TreemapNode {
    /// Stable identifier used for drill-down paths and host lookups.
    pub id: String,
    /// Primary display label (for example, ticker symbol or sector name).
    pub label: String,
    /// Optional secondary display label (for example, company name).
    pub secondary_label: Option<String>,
    /// Positive area weight (for example, market capitalization or allocation).
    ///
    /// For groups, if `weight` is zero or non-finite during layout, the layout
    /// engine computes an effective weight from valid descendant weights.
    pub weight: f64,
    /// Signed change value mapped through the diverging color scale (default
    /// domain `[-3.0, 0.0, 3.0]` treats values as percentage points).
    pub change: f64,
    /// Optional child nodes; when non-empty this node is treated as a group.
    pub children: Vec<TreemapNode>,
}

impl TreemapNode {
    /// Creates a leaf node with the given identifier, label, weight, and change.
    #[must_use]
    pub fn leaf(id: impl Into<String>, label: impl Into<String>, weight: f64, change: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            secondary_label: None,
            weight,
            change,
            children: Vec::new(),
        }
    }

    /// Creates a group node from `children`.
    ///
    /// Automatically sums effective positive finite descendant weights and
    /// computes a weight-averaged finite `change` across children with positive
    /// finite effective weight (matching the layout engine's recursive rule),
    /// falling back to `0.0` when none qualify.
    #[must_use]
    pub fn group(
        id: impl Into<String>,
        label: impl Into<String>,
        children: Vec<TreemapNode>,
    ) -> Self {
        let mut node = Self {
            id: id.into(),
            label: label.into(),
            secondary_label: None,
            weight: 0.0,
            change: 0.0,
            children,
        };
        node.weight = effective_weight(&node, 0);
        node.change = weighted_change(&node, 0);
        node
    }

    /// Sets [`Self::secondary_label`].
    #[must_use]
    pub fn with_secondary_label(mut self, label: impl Into<String>) -> Self {
        self.secondary_label = Some(label.into());
        self
    }

    /// Overrides [`Self::weight`].
    #[must_use]
    pub const fn with_weight(mut self, weight: f64) -> Self {
        self.weight = weight;
        self
    }

    /// Overrides [`Self::change`].
    #[must_use]
    pub const fn with_change(mut self, change: f64) -> Self {
        self.change = change;
        self
    }

    /// Returns `true` when this node contains child nodes.
    #[must_use]
    pub fn is_group(&self) -> bool {
        !self.children.is_empty()
    }
}

/// Axis-aligned rectangle in logical pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TreemapRect {
    /// Left coordinate in logical pixels.
    pub x: f32,
    /// Top coordinate in logical pixels.
    pub y: f32,
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
}

impl TreemapRect {
    /// Creates a new rectangle from origin `(x, y)` and extent `(width, height)`.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when `(x, y)` falls inside `[self.x, self.x + self.width)`
    /// by `[self.y, self.y + self.height)`.
    ///
    /// Returns `false` for non-finite coordinates or non-positive extents.
    #[must_use]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !self.is_valid_positive() || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let x_end = self.x + self.width;
        let y_end = self.y + self.height;
        x_end.is_finite()
            && y_end.is_finite()
            && x >= self.x
            && x < x_end
            && y >= self.y
            && y < y_end
    }

    #[inline]
    pub(crate) fn is_valid_positive(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }
}

/// Positioned treemap tile (either a group frame/header or a leaf cell).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TreemapTile {
    /// Child-index path from the laid-out root slice (for example, `[1, 3]`).
    pub path: Vec<usize>,
    /// Identifier copied from the source [`TreemapNode`].
    pub id: String,
    /// Primary label copied from the source [`TreemapNode`].
    pub label: String,
    /// Optional secondary label copied from the source [`TreemapNode`].
    pub secondary_label: Option<String>,
    /// Immediate parent group label, or `None` for top-level tiles.
    pub group_label: Option<String>,
    /// Nesting depth (`0` at the top level of the current layout slice).
    pub depth: usize,
    /// Whether this tile represents a group container.
    pub is_group: bool,
    /// Outer rendered rectangle of this tile in layout-local coordinates.
    pub rect: TreemapRect,
    /// Optional group header rectangle when headers are enabled and room permits.
    pub header_rect: Option<TreemapRect>,
    /// Effective weight used during layout.
    pub weight: f64,
    /// Share of [`TreemapLayout::total_weight`] in `[0.0, 1.0]`.
    pub weight_share: f64,
    /// Signed change value copied from the source [`TreemapNode`].
    pub change: f64,
}

/// Output of [`compute_treemap_layout`], containing positioned group and leaf
/// tiles in paint order (parents before children).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TreemapLayout {
    /// Root layout rectangle passed to [`compute_treemap_layout`].
    pub bounds: TreemapRect,
    /// Sum of effective top-level weights included in the layout.
    pub total_weight: f64,
    /// Flattened tiles ordered parent-before-child.
    pub tiles: Vec<TreemapTile>,
}

impl TreemapLayout {
    /// Returns the index of the tile hit by `(x, y)` in layout-local
    /// coordinates.
    ///
    /// Prefers the deepest leaf tile containing `(x, y)`; otherwise returns the
    /// deepest group whose [`TreemapTile::header_rect`] contains `(x, y)`.
    #[must_use]
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let mut best_leaf: Option<(usize, usize)> = None;
        let mut best_header: Option<(usize, usize)> = None;
        for (idx, tile) in self.tiles.iter().enumerate() {
            if tile.is_group {
                if let Some(header) = tile.header_rect
                    && header.contains(x, y)
                {
                    let replace = match best_header {
                        Some((best_depth, _)) => tile.depth >= best_depth,
                        None => true,
                    };
                    if replace {
                        best_header = Some((tile.depth, idx));
                    }
                }
            } else if tile.rect.contains(x, y) {
                let replace = match best_leaf {
                    Some((best_depth, _)) => tile.depth >= best_depth,
                    None => true,
                };
                if replace {
                    best_leaf = Some((tile.depth, idx));
                }
            }
        }
        best_leaf.or(best_header).map(|(_, idx)| idx)
    }
}

/// Computes a hierarchical squarified treemap layout using the
/// Bruls–Huizing–van Wijk (2000) algorithm.
///
/// Non-positive, zero, and non-finite weights are skipped cleanly. If a group
/// node has `weight == 0.0` or a non-finite weight, its effective weight is the
/// sum of valid descendant weights.
#[must_use]
pub fn compute_treemap_layout(
    nodes: &[TreemapNode],
    bounds: TreemapRect,
    style: &TreemapStyle,
) -> TreemapLayout {
    if nodes.is_empty() || !bounds.is_valid_positive() {
        return TreemapLayout {
            bounds,
            total_weight: 0.0,
            tiles: Vec::new(),
        };
    }

    let params = LayoutParams {
        header_height: if style.show_group_headers && style.group_header_height.is_finite() {
            style.group_header_height.max(0.0)
        } else {
            0.0
        },
        group_gap: if style.group_gap.is_finite() {
            style.group_gap.max(0.0)
        } else {
            0.0
        },
        tile_gap: if style.tile_gap.is_finite() {
            style.tile_gap.max(0.0)
        } else {
            0.0
        },
    };

    let weighted = collect_weighted_siblings(nodes, 0);
    let total_weight = sum_weights_saturated(&weighted);
    if !total_weight.is_finite() || total_weight <= 0.0 {
        return TreemapLayout {
            bounds,
            total_weight: 0.0,
            tiles: Vec::new(),
        };
    }

    let mut tiles = Vec::with_capacity(nodes.len());
    let mut path = Vec::with_capacity(4);
    let ctx = LayoutContext {
        params,
        root_total_weight: total_weight,
    };
    layout_level(
        nodes, weighted, bounds, None, 0, &mut path, &ctx, &mut tiles,
    );

    TreemapLayout {
        bounds,
        total_weight,
        tiles,
    }
}

#[derive(Clone, Copy)]
struct LayoutParams {
    header_height: f32,
    group_gap: f32,
    tile_gap: f32,
}

struct LayoutContext {
    params: LayoutParams,
    root_total_weight: f64,
}

#[derive(Clone, Copy)]
struct WeightedItem {
    index: usize,
    weight: f64,
    norm_weight: f64,
}

fn effective_weight_and_change(node: &TreemapNode, depth: usize) -> (f64, Option<f64>) {
    let explicit_positive = node.weight.is_finite() && node.weight > 0.0;
    if !node.is_group() || depth >= MAX_TREEMAP_DEPTH {
        let w = if explicit_positive { node.weight } else { 0.0 };
        let c = node.change.is_finite().then_some(node.change);
        return (w, c);
    }

    let mut sum = 0.0_f64;
    let mut any_positive = false;
    let mut max_weight = 0.0_f64;
    let mut max_abs_change = 0.0_f64;
    let mut children_wc = Vec::with_capacity(node.children.len());
    for child in &node.children {
        let (cw, cc) = effective_weight_and_change(child, depth + 1);
        if cw > 0.0 {
            any_positive = true;
            sum += cw;
            if cw.is_finite()
                && let Some(c) = cc
            {
                max_weight = max_weight.max(cw);
                max_abs_change = max_abs_change.max(c.abs());
                children_wc.push((cw, c));
            }
        }
    }

    let weight = if explicit_positive {
        node.weight
    } else if sum.is_finite() {
        sum
    } else if any_positive {
        f64::MAX
    } else {
        0.0
    };

    let change = if explicit_positive {
        node.change.is_finite().then_some(node.change)
    } else if children_wc.is_empty() || max_weight <= 0.0 {
        None
    } else if max_abs_change <= 0.0 {
        Some(0.0)
    } else {
        let change_scale = if max_abs_change > 1e150 {
            max_abs_change
        } else {
            1.0
        };
        let mut norm_weight_sum = 0.0_f64;
        let mut norm_weighted_change = 0.0_f64;
        for (cw, c) in children_wc {
            let nw = cw / max_weight;
            let nc = c / change_scale;
            norm_weight_sum += nw;
            norm_weighted_change += nw * nc;
        }
        if norm_weight_sum > 0.0 {
            let avg = (norm_weighted_change / norm_weight_sum) * change_scale;
            avg.is_finite().then_some(avg)
        } else {
            None
        }
    };

    (weight, change)
}

fn effective_weight(node: &TreemapNode, depth: usize) -> f64 {
    effective_weight_and_change(node, depth).0
}

fn weighted_change(node: &TreemapNode, depth: usize) -> f64 {
    // Force recursive aggregation over `node.children` regardless of `node.weight`
    // so `TreemapNode::group(...)` computes both weight and weighted change in one O(N) pass.
    if !node.is_group() || depth >= MAX_TREEMAP_DEPTH {
        return if node.change.is_finite() {
            node.change
        } else {
            0.0
        };
    }
    let mut max_weight = 0.0_f64;
    let mut max_abs_change = 0.0_f64;
    let mut children_wc = Vec::with_capacity(node.children.len());
    for child in &node.children {
        let (cw, cc) = effective_weight_and_change(child, depth + 1);
        if cw.is_finite()
            && cw > 0.0
            && let Some(c) = cc
        {
            max_weight = max_weight.max(cw);
            max_abs_change = max_abs_change.max(c.abs());
            children_wc.push((cw, c));
        }
    }
    if children_wc.is_empty() || max_weight <= 0.0 || max_abs_change <= 0.0 {
        return 0.0;
    }
    let change_scale = if max_abs_change > 1e150 {
        max_abs_change
    } else {
        1.0
    };
    let mut norm_weight_sum = 0.0_f64;
    let mut norm_weighted_change = 0.0_f64;
    for (cw, c) in children_wc {
        let nw = cw / max_weight;
        let nc = c / change_scale;
        norm_weight_sum += nw;
        norm_weighted_change += nw * nc;
    }
    if norm_weight_sum > 0.0 {
        let avg = (norm_weighted_change / norm_weight_sum) * change_scale;
        if avg.is_finite() { avg } else { 0.0 }
    } else {
        0.0
    }
}

fn collect_weighted_siblings(nodes: &[TreemapNode], depth: usize) -> Vec<WeightedItem> {
    let mut items = Vec::new();
    let mut max_w = 0.0_f64;
    for (index, node) in nodes.iter().enumerate() {
        let w = effective_weight(node, depth);
        if w.is_finite() && w > 0.0 {
            max_w = max_w.max(w);
            items.push(WeightedItem {
                index,
                weight: w,
                norm_weight: w,
            });
        }
    }
    if max_w > 0.0 {
        for item in &mut items {
            item.norm_weight = item.weight / max_w;
        }
    }
    // Sort descending by effective weight; preserve input order on exact ties.
    items.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.index.cmp(&b.index))
    });
    items
}

fn sum_weights_saturated(items: &[WeightedItem]) -> f64 {
    let mut sum = 0.0_f64;
    for item in items {
        sum += item.weight;
    }
    if sum.is_finite() {
        sum
    } else if !items.is_empty() {
        f64::MAX
    } else {
        0.0
    }
}

fn weight_share(weight: f64, root_total_weight: f64) -> f64 {
    if !weight.is_finite() || !root_total_weight.is_finite() || root_total_weight <= 0.0 {
        return 0.0;
    }
    let ratio = weight / root_total_weight;
    if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_level(
    nodes: &[TreemapNode],
    items: Vec<WeightedItem>,
    bounds: TreemapRect,
    group_label: Option<&str>,
    depth: usize,
    path: &mut Vec<usize>,
    ctx: &LayoutContext,
    out: &mut Vec<TreemapTile>,
) {
    if items.is_empty() || !bounds.is_valid_positive() {
        return;
    }

    let placed = squarify(&items, bounds);
    for (item, outer) in items.into_iter().zip(placed) {
        if !outer.is_valid_positive() {
            continue;
        }
        let node = &nodes[item.index];
        path.push(item.index);
        if node.is_group() {
            let g_inset = ctx.params.group_gap * 0.5;
            let group_rect = inset_rect_clamped(outer, g_inset);
            if group_rect.is_valid_positive() {
                let header_h = ctx.params.header_height;
                let has_header = header_h > 0.0
                    && group_rect.height >= header_h + MIN_RECURSION_EXTENT
                    && group_rect.width >= 4.0;
                let header_rect = has_header.then(|| {
                    TreemapRect::new(group_rect.x, group_rect.y, group_rect.width, header_h)
                });
                let inner_rect = compute_group_inner_rect(group_rect, header_rect, g_inset);

                let change = if !(node.weight.is_finite() && node.weight > 0.0) {
                    weighted_change(node, depth)
                } else {
                    node.change
                };
                out.push(TreemapTile {
                    path: path.clone(),
                    id: node.id.clone(),
                    label: node.label.clone(),
                    secondary_label: node.secondary_label.clone(),
                    group_label: group_label.map(str::to_owned),
                    depth,
                    is_group: true,
                    rect: group_rect,
                    header_rect,
                    weight: item.weight,
                    weight_share: weight_share(item.weight, ctx.root_total_weight),
                    change,
                });

                if depth < MAX_TREEMAP_DEPTH
                    && inner_rect.is_valid_positive()
                    && inner_rect.width >= MIN_RECURSION_EXTENT
                    && inner_rect.height >= MIN_RECURSION_EXTENT
                {
                    let children_weighted = collect_weighted_siblings(&node.children, depth + 1);
                    layout_level(
                        &node.children,
                        children_weighted,
                        inner_rect,
                        Some(&node.label),
                        depth + 1,
                        path,
                        ctx,
                        out,
                    );
                }
            }
        } else {
            let leaf_rect = inset_rect_clamped(outer, ctx.params.tile_gap * 0.5);
            if leaf_rect.is_valid_positive() {
                out.push(TreemapTile {
                    path: path.clone(),
                    id: node.id.clone(),
                    label: node.label.clone(),
                    secondary_label: node.secondary_label.clone(),
                    group_label: group_label.map(str::to_owned),
                    depth,
                    is_group: false,
                    rect: leaf_rect,
                    header_rect: None,
                    weight: item.weight,
                    weight_share: weight_share(item.weight, ctx.root_total_weight),
                    change: node.change,
                });
            }
        }
        path.pop();
    }
}

fn inset_rect_clamped(rect: TreemapRect, inset: f32) -> TreemapRect {
    if !rect.is_valid_positive() || !inset.is_finite() || inset <= 0.0 {
        return rect;
    }
    let ix = inset.min((rect.width - 0.5).max(0.0) * 0.5);
    let iy = inset.min((rect.height - 0.5).max(0.0) * 0.5);
    TreemapRect::new(
        rect.x + ix,
        rect.y + iy,
        (rect.width - ix * 2.0).max(0.0),
        (rect.height - iy * 2.0).max(0.0),
    )
}

fn compute_group_inner_rect(
    group_rect: TreemapRect,
    header_rect: Option<TreemapRect>,
    pad: f32,
) -> TreemapRect {
    if pad <= 0.0 {
        return match header_rect {
            Some(hdr) => TreemapRect::new(
                group_rect.x,
                hdr.y + hdr.height,
                group_rect.width,
                (group_rect.height - hdr.height).max(0.0),
            ),
            None => group_rect,
        };
    }
    let (top_y, avail_h) = match header_rect {
        Some(hdr) => (
            hdr.y + hdr.height,
            (group_rect.height - hdr.height).max(0.0),
        ),
        None => (group_rect.y, group_rect.height),
    };
    let ix = pad.min((group_rect.width - MIN_RECURSION_EXTENT).max(0.0) * 0.5);
    let iy = pad.min((avail_h - MIN_RECURSION_EXTENT).max(0.0) * 0.5);
    TreemapRect::new(
        group_rect.x + ix,
        top_y + iy,
        (group_rect.width - ix * 2.0).max(0.0),
        (avail_h - iy * 2.0).max(0.0),
    )
}

fn worst_aspect_ratio(
    items: &[WeightedItem],
    row_sum_norm: f64,
    area_per_norm: f64,
    short_side: f64,
) -> f64 {
    if items.is_empty()
        || row_sum_norm <= 0.0
        || area_per_norm <= 0.0
        || short_side <= 0.0
        || !row_sum_norm.is_finite()
        || !area_per_norm.is_finite()
    {
        return f64::INFINITY;
    }
    let s = row_sum_norm * area_per_norm;
    let side_len = s / short_side;
    let m_max = items[0].norm_weight;
    let m_min = items[items.len() - 1].norm_weight;
    if !s.is_finite()
        || !side_len.is_finite()
        || side_len <= 0.0
        || m_max <= 0.0
        || m_min <= 0.0
        || !m_max.is_finite()
        || !m_min.is_finite()
    {
        return f64::INFINITY;
    }
    let h_max = (m_max / row_sum_norm) * short_side;
    let h_min = (m_min / row_sum_norm) * short_side;
    if !h_max.is_finite() || h_min <= 0.0 || !h_min.is_finite() {
        return f64::INFINITY;
    }
    let a = h_max / side_len;
    let b = side_len / h_min;
    let worst = a.max(b);
    if worst.is_finite() {
        worst
    } else {
        f64::INFINITY
    }
}

/// Bruls–Huizing–van Wijk (2000) squarified treemap partitioning for items
/// already sorted in descending order of positive weight.
fn squarify(items: &[WeightedItem], bounds: TreemapRect) -> Vec<TreemapRect> {
    let mut rects = vec![TreemapRect::new(0.0, 0.0, 0.0, 0.0); items.len()];
    if items.is_empty() || !bounds.is_valid_positive() {
        return rects;
    }

    let mut remaining_norm: f64 = items.iter().map(|it| it.norm_weight).sum();
    if !remaining_norm.is_finite() || remaining_norm <= 0.0 {
        return rects;
    }

    let mut rx = f64::from(bounds.x);
    let mut ry = f64::from(bounds.y);
    let mut rw = f64::from(bounds.width);
    let mut rh = f64::from(bounds.height);
    let mut pos = 0_usize;

    while pos < items.len() && rw > 0.0 && rh > 0.0 && remaining_norm > 0.0 {
        let short_side = rw.min(rh);
        let area_per_norm = (rw * rh) / remaining_norm;
        if !area_per_norm.is_finite() || area_per_norm <= 0.0 {
            break;
        }

        let mut row_end = pos + 1;
        let mut row_sum = items[pos].norm_weight;
        let mut cur_worst =
            worst_aspect_ratio(&items[pos..row_end], row_sum, area_per_norm, short_side);

        while row_end < items.len() {
            let candidate_sum = row_sum + items[row_end].norm_weight;
            let candidate_worst = worst_aspect_ratio(
                &items[pos..=row_end],
                candidate_sum,
                area_per_norm,
                short_side,
            );
            if candidate_worst.is_finite() && candidate_worst <= cur_worst {
                row_sum = candidate_sum;
                cur_worst = candidate_worst;
                row_end += 1;
            } else {
                break;
            }
        }

        let is_last = row_end == items.len();
        let row = &items[pos..row_end];
        let row_fraction = (row_sum / remaining_norm).clamp(0.0, 1.0);

        if rw >= rh {
            let strip_w = if is_last {
                rw
            } else {
                (rw * row_fraction).clamp(0.0, rw)
            };
            let bottom_edge = ry + rh;
            let mut cur_y = ry;
            for (offset, item) in row.iter().enumerate() {
                let tile_h = if offset + 1 == row.len() {
                    (bottom_edge - cur_y).max(0.0)
                } else if row_sum > 0.0 {
                    (rh * (item.norm_weight / row_sum)).clamp(0.0, (bottom_edge - cur_y).max(0.0))
                } else {
                    0.0
                };
                rects[pos + offset] =
                    TreemapRect::new(rx as f32, cur_y as f32, strip_w as f32, tile_h as f32);
                cur_y += tile_h;
            }
            rx += strip_w;
            rw = (rw - strip_w).max(0.0);
        } else {
            let strip_h = if is_last {
                rh
            } else {
                (rh * row_fraction).clamp(0.0, rh)
            };
            let right_edge = rx + rw;
            let mut cur_x = rx;
            for (offset, item) in row.iter().enumerate() {
                let tile_w = if offset + 1 == row.len() {
                    (right_edge - cur_x).max(0.0)
                } else if row_sum > 0.0 {
                    (rw * (item.norm_weight / row_sum)).clamp(0.0, (right_edge - cur_x).max(0.0))
                } else {
                    0.0
                };
                rects[pos + offset] =
                    TreemapRect::new(cur_x as f32, ry as f32, tile_w as f32, strip_h as f32);
                cur_x += tile_w;
            }
            ry += strip_h;
            rh = (rh - strip_h).max(0.0);
        }

        remaining_norm = (remaining_norm - row_sum).max(0.0);
        pos = row_end;
    }

    rects
}

pub(crate) fn resolve_drill_slice<'a>(
    roots: &'a [TreemapNode],
    drill_path: &[String],
) -> &'a [TreemapNode] {
    let mut current = roots;
    for id in drill_path {
        if let Some(next) = current.iter().find(|n| n.id == *id && n.is_group()) {
            current = &next.children;
        } else {
            break;
        }
    }
    current
}

pub(crate) fn sanitize_drill_path(roots: &[TreemapNode], drill_path: &mut Vec<String>) {
    let mut current = roots;
    let mut valid_len = 0_usize;
    for id in drill_path.iter() {
        if let Some(next) = current.iter().find(|n| n.id == *id && n.is_group()) {
            current = &next.children;
            valid_len += 1;
        } else {
            break;
        }
    }
    drill_path.truncate(valid_len);
}

pub(crate) fn resolve_node_ids_for_tile_path(
    slice: &[TreemapNode],
    tile_path: &[usize],
) -> Vec<String> {
    let mut ids = Vec::with_capacity(tile_path.len());
    let mut current = slice;
    for &idx in tile_path {
        let Some(node) = current.get(idx) else {
            break;
        };
        if !node.is_group() {
            break;
        }
        ids.push(node.id.clone());
        current = &node.children;
    }
    ids
}

pub(crate) fn resolve_breadcrumb_labels(
    roots: &[TreemapNode],
    drill_path: &[String],
) -> Vec<String> {
    let mut labels = Vec::with_capacity(drill_path.len());
    let mut current = roots;
    for id in drill_path {
        if let Some(next) = current.iter().find(|n| n.id == *id && n.is_group()) {
            labels.push(next.label.clone());
            current = &next.children;
        } else {
            break;
        }
    }
    labels
}
