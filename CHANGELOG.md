# Changelog

All notable changes to `gpui-klinechart` will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to Semantic Versioning (public APIs are not stable before
`1.0.0`).

## [0.4.0] - 2026-12-23

### Changed

- **Breaking (`gpui-klinechart-overlays`, `ShapeKind` struct-variant fields)**:
  Added optional/configurable fields with `#[cfg_attr(feature = "serde", serde(default))]`
  to existing `ShapeKind` variants (`TrendLine::show_stats`,
  `ParallelChannel::{show_midline, extend_left, extend_right}`,
  `RiskReward::{quantity, account_size}`, and `TextCallout::leader`). Existing
  `v0.3.0` persisted JSON deserializes cleanly with defaults (`ParallelChannel::show_midline`
  defaults to `false` on legacy JSON and `true` in `ShapeKind::parallel_channel()`).
  External Rust callers constructing or matching these variants without `..`
  must add the new fields.
- **`Shift` line snapping behavior (`gpui-klinechart-overlays`)**: `Shift`
  during 2-point line-like placement now snaps to **45° increments in screen
  pixel space** (and H/V dominant axis on body drag; circle lock on `Ellipse`)
  instead of the legacy 5%/2% price-ratio heuristic.
- **Double-click reset/fit timing (`gpui-klinechart`)**: built-in plot
  `fit_content()` and axis double-click resets now fire after
  `PointerEventKind::DoubleClick` dispatch on `MouseUp` (only if unconsumed and
  enabled via `HandleScaleOptions`) rather than prematurely inside `MouseDown`.
- **Internal modularization**: split `primitive.rs` (Layer-1 purity: moved
  `TextShapeCache` → `render/text.rs`, `PrimitivePaintContext` paint methods →
  `render/primitive_paint.rs`, `ValueAxisTagScratch`/PAVA → `runtime/axis_tags.rs`,
  `impl Primitive for Rc<RefCell<T>>` → `runtime/overlay.rs`), `time_axis.rs`,
  `chart.rs`, `chart_entity_tests.rs`, `runtime/tests.rs`, `legend.rs`,
  `trading/mod.rs`, `shapes/`, and `tests/overlays_rfc.rs`.

### Added

- **`gpui-klinechart` (architecture, perf & interaction feel)**:
  - Public opaque `ChartRenderCache` + `ChartFrame::with_cache` (reusing
    `RenderCache`, `TextShapeCache`, and stateless frame axis-width caches
    across frames).
  - Native **mirrored dual-axis** APIs (`try_ensure_pane_scale`,
    `try_remove_pane_scale`, `try_set_pane_left_scale_mirrored`,
    `is_pane_left_scale_mirrored`), `PaneAxis::with_left_value_format`
    (preserving SemVer `PaneAxis::with_left_scale(scale)`), left-axis crosshair
    value badge, `PrimitiveHitPass::LeftValueAxis`, and shared
    `(proj_h, bottom_inset)` projection helper.
  - `ChartError::CannotRemoveRightScale` and `ChartError::ValueScaleInUse`.
  - Granular `HandleScrollOptions` and `HandleScaleOptions` on `ChartOptions`
    (with `with_*` builders, validation, and `serde(default)`): dominant-axis
    trackpad lock, optional modifier-gated wheel zoom, drag-start deadzone
    (`3.0` px default), configurable kinetic damping, and per-region scale/reset
    toggles.
  - Symmetric exponential value-axis drag scaling, independent non-auto `Left`
    vertical plot pan, keyboard nav (`PageUp`/`PageDown`/`0`/`Alt+R`),
    `ExternalCapture` cursor flicker fix, `KLineChart::set_cursor_override`, and
    `ChartPointerEvent::{time_to_x, time_to_local_x, logical_to_x, logical_to_local_x}`.
  - `PrimitivePaintContext::value_format_fingerprint()` and metadata refresh
    (`scope`/`layer`/`is_hit_testable`) in `invalidate_primitives()`.
  - Kernel perf: selective `refit_auto_panes_for_primitives()` (tracking
    `had_primitive_autoscale` to clear stale bounds), cached `ResolvedCrosshair`,
    zero-alloc `format_*_into` scratch formatting, and GPU draw-call batching
    (`area`, dashed grids, `Diamond` markers, `baseline`, bordered/hollow
    candles, per-pane primitive context reuse).
  - Enforced Layer-1 purity (`paint_quad`/`paint_path`/`text_system(`/
    `with_content_mask` forbidden outside `#[cfg(test)]`) in
    `scripts/check-boundaries.py`.
  - Dev-only Criterion benchmark suites under `benches/` for
    `gpui-klinechart-core`, `gpui-klinechart-indicators`, `gpui-klinechart`, and
    `gpui-klinechart-charts`.
- **`gpui-klinechart-overlays` (perf & TradingView-grade drawing)**:
  - Perf: `BandFillPrimitive` and `ExtremesPrimitive` override
    `is_hit_testable() -> false`; layout/scan caches on `ExtremesPrimitive`,
    `LegendPrimitive` (including `value_format_fingerprint()`),
    `VolumeProfilePrimitive` (fixed historical range + excluded-tail +
    incremental tail upsert), and `MarksPrimitive`; batched Buy/Sell execution
    triangles in `TradingPrimitive`; `PathBuilder::dash_array` +
    `MAX_DASH_SEGMENTS` guard and `stroke::paint_polyline`.
  - TV-grade drawing ergonomics: true screen-space `Shift` constraints,
    ephemeral `Shift+Click` quick `MeasureOverlay` ruler (with value-axis tag
    collision avoidance), hover halo & semantic cursors, `desired_cursor()`,
    `Cmd/Ctrl` temporary magnet + `set_snap_to_indicators` /
    `handle_pointer_event_with_series`, multi-select (`Cmd/Ctrl+Click`, marquee
    box), `Alt+Drag`/`Cmd/Ctrl+Drag` clone-on-drag, `Cmd/Ctrl+D` duplicate
    (skipping locked/hidden), Arrow-key nudge, transactional `ShapeCommand::Batch`
    with Z-index-preserving Undo/Redo, Z-order helpers (`bring_to_front`,
    `send_to_back`, `move_forward`, `move_backward`), and
    `ShapesPrimitive::selected_screen_bounds`.
  - Upgraded tools: `TrendLine` stats badge, 8-handle `Rect` /
    `PriceDateRange`, `ParallelChannel` midline/extensions/midpoint offset
    handle, `RiskReward` independent right-edge width handle +
    `quantity`/`account_size` readout, `TextCallout` leader + multiline `\n`,
    `Polyline` `Alt+Click` vertex delete / `DoubleClick` segment insert /
    click-first-vertex close.
  - 7 new `ShapeKind` variants (8 new `DrawingTool` modes): `CrossLine`,
    `PriceRange`, `DateRange`, `AnchoredVwap` (`VwapPriceSource` + ±σ bands,
    weighted Welford), `Brush` (`Brush`/`Highlighter` with O(1) incremental
    append and iterative RDP simplification), `Ellipse`, and `Triangle`.
  - Zero-alloc `hit_test_shape_body` (inline scalar Welford mean for
    `AnchoredVwap`, `StackBuf` range formatting) and O(1) indexed
    `paint_value_axis` tag lookup.
  - Updated `intraday_timesharing` example to native mirrored dual-axis (with
    Dual/Single toggle) and `drawing_tools` workbench with all 26 tool modes.
- **`gpui-klinechart-charts`**:
  - Wired `gpui_klinechart::ChartRenderCache` across `render_util.rs` and all 5
    interactive chart entities (`TreemapChart`, `ReturnsHeatmapChart`,
    `DepthChart`, `EquityCurveChart`, `TermStructureChart`) plus root-exported
    `paint_treemap_with_cache`.
  - **3 new companion chart features** (9 companion charts total, default-on):
    - `payoff`: `OptionPayoffChart` + stateless `paint_option_payoff` /
      `paint_option_payoff_with_cache`, custom `PayoffLeg` (option/underlying),
      `PayoffEvalParams` (with uniform `iv_shock`), `PayoffPlotMetric`
      (`Pnl` / `Delta` / `Gamma` / `Vega` / `Theta` / `Rho` Y-axis switching),
      10 thin strategy constructors (`long_call`, `short_put`,
      `bull_call_spread`, `bear_put_spread`, `long_straddle`, `long_strangle`,
      `iron_condor`, `long_butterfly`, `covered_call`, `protective_put`),
      zero-dep European BSM `bsm_price_and_greeks` (5 portfolio Greeks incl.
      `rho`), batch `evaluate_payoff_scenarios` (`PayoffScenarioPoint`), exact
      analytical breakevens / finite-or-unlimited `PayoffLimit`, lognormal
      `±1σ/±2σ` expected-move bands, analytical PoP, `PayoffCurve` +
      `PayoffReferenceLine` host-injected curves, and cursor zoom / drag pan /
      double-click reset / legend toggles.
    - `term-structure`: added `TermBandFill` / `TermStructureStyle::with_band_fill`
      historical min–max envelope band shading and tooltip range readouts.
    - `allocation`: `AllocationChart` + pure `compute_allocation_layout` +
      `paint_allocation` / `paint_allocation_with_cache` supporting smooth
      Donut (center KPI, polar hover explode, legend) and diverging long/short
      `ExposureBar` layouts with `TrendPalette`.
    - `distribution`: `ReturnDistributionChart` + pure `compute_distribution`
      + `paint_return_distribution` / `paint_return_distribution_with_cache`
      / `paint_distribution_data` with Freedman–Diaconis/Sturges bins, sample
      moments (mean/median/std/skew/excess kurtosis/win rate), historical
      `VaR`/`CVaR` (`cvar <= var`), Normal PDF, Silverman-bandwidth Gaussian
      KDE, and collision-avoided reference pills.
  - Examples: `option_payoff`, `portfolio_allocation`, and `return_distribution`
    (plus README screenshots `option-payoff.png`,
    `portfolio-allocation.png`, `return-distribution.png`,
    `intraday-timesharing.png`).

### Fixed

- `LegendPrimitive` and `ExtremesPrimitive` now treat
  `MainSeriesStyle::HollowCandlestick` as OHLC (instead of close-only scalar).
- `stateless_frame_preview` now renders `TileKind::HollowCandles` with
  `MainSeriesStyle::HollowCandlestick`.
- Mirrored `Logarithmic` `Left` scales atomically reject non-positive manual
  ranges and avoid desyncing `auto_scale` on failed autoscale syncs.
- Degenerate/collinear `Triangle` hit-testing no longer hits the whole chart;
  diagonal corner resize cursors match standard `nwse`/`nesw` semantics;
  `invert_value_y` and `invert_time_x` guard close log spans, extreme `f64::MAX`,
  and `i128` overflow; multi-item drag deletion preserves pre-drag snapshots.
- `CrosshairActionPrimitive` now renders its default `"+"` button as a
  font-independent, geometrically centered vector `+` icon, and
  `TradingPrimitive` renders `"x"`/`"×"` close/cancel buttons as geometrically
  centered vector `×` icons instead of baseline-dependent text glyphs.
- `gpui-klinechart-charts`: `OptionPayoffChart` now enforces zero-quad parity
  on invalid `params`/`legs`, clears stale hover across zoom/pan/reset/legend
  toggles, omits hidden `Exp P&L` tooltip rows, and avoids clamping custom
  curves outside their X domain; `AllocationChart` clears `selected_id` when
  switching modes or updating items filters out the selected entry;
  `ReturnDistributionChart::try_set_style` clears hover cleanly once when data
  or layout changes; `ChartsError::InvalidRatio`/`InvalidCount` messages match
  actual bounds; `gpui-klinechart-charts` packages `LICENSE` and gates
  `[[bench]] charts_layout` with `required-features`.

## [0.3.0] - 2026-12-22

### Added

- **`gpui-klinechart` (kernel)**:
  - Shared `TrendPalette` (`up`, `down`, `neutral`, `#[non_exhaustive]`,
    optional `serde(default)`) with `green_up_dark()`, `green_up_light()`,
    `red_up_dark()`, `red_up_light()`, `swapped()`, `for_change()`, and
    overflow-safe `for_values()`. Re-exported from `style`, crate root, and
    `prelude`.
  - `TrendPalette` integration methods: `ChartStyle::with_trend_palette`,
    `ChartStyle::trend_palette`, `ChartStyleOverrides::with_trend_palette`
    (preserving existing `default_histogram` overrides),
    `HistogramStyle::with_trend_palette`,
    `HistogramStyleOverrides::with_trend_palette`, and
    `BaselineStyle::with_trend_palette` (preserving all 4 gradient stop alphas).
  - Configurable candlestick body width ratio `ChartStyle::candle_width_ratio`
    (default `0.64`, valid range `(0.0, 1.0]`) and
    `ChartStyleOverrides::with_candle_width_ratio`.
  - Read-only chart data queries on `KLineChart`: `bar_at_timestamp`,
    `bar_at_view_index`, `visible_bar_range`, and `visible_value_range`
    (sharing `ChartRuntime::main_series_raw_bounds` with `fit_primary_pane`).
  - Completed `ChartStyleOverrides` `with_*` builders for all 50 override
    fields.
  - Added `ChartError::InvalidTimeRange { from, to }` (overflow-safe, atomic
    rejection on `from > to`) and `ChartError::PaneHasPrimitives { pane,
    primitive_count }` (rejecting `try_remove_pane` while pane-scoped primitives
    remain attached).
- **`gpui-klinechart-charts` (new 5th workspace crate — 6 companion financial charts)**:
  - Standalone companion financial charts outside `KLineChart` (feature-gated
    with `default = ["sparkline", "treemap", "equity", "depth", "heatmap", "term-structure"]`
    and optional default-off `serde`).
  - Shared `ChartsError` (`thiserror`, `#[non_exhaustive]`, adding
    `InvalidNonNegativeValue`, `InvalidColorDomain`, and `InvalidRatio`) and
    `DivergingColorScale` (WCAG relative luminance contrast picker,
    overflow-safe domain normalization, `serde(default)`).
  - `sparkline` module: `SparklineStyle` (`area`, `area_for_change`, `line`,
    `line_for_change`, chainable builders including `with_fill_alpha` preserving
    existing RGB, `with_reference_line`, `with_total_slots`, `with_downsample`,
    `validate`), `SparklineDownsample` (default `Lttb { min_spacing_px: 2.5 }`,
    `MinMax { bucket_px }`, `None`), `paint_sparkline` (transparent background,
    alpha-0 vertical gradient fill, `ContentMask` clipping, clamped dashed
    strokes with segment cap, streaming zero-allocation LTTB / min-max
    downsampling aware of `total_slots` and `NaN` runs, `fitted_value_range`
    reuse, stroke inset), and stateless `Sparkline<T>` / `sparkline(...)`
    `IntoElement` wrapper.
  - `treemap` module: `TreemapNode`, `TreemapRect`, `TreemapTile`,
    `TreemapLayout`, `TreemapStyle`, `compute_treemap_layout` (Bruls–Huizing–van
    Wijk squarified layout with recursive group headers and overflow-safe
    weighting), `paint_treemap` (4-level LOD typography, `ContentMask`, edge-clamped
    tooltip), and interactive `TreemapChart` (hover highlight, click-to-drill-down
    with breadcrumbs, layout caching).
  - `equity` module: `EquityPoint`, `DrawdownSummary`, `PeriodMetrics`,
    `EquitySeriesRole`, `EquitySeries`, `EquityFillMode`, `EquityHoverState`,
    `EquitySelection`, `EquityCurveStyle`, pure helpers
    (`cumulative_returns_from_nav`, `underwater_drawdown`, `excess_returns` via
    `align_timestamps_to_base`, `compute_period_metrics`), `paint_equity_curve`
    (zero-baseline split gradient with exact crossing interpolation, linked
    underwater drawdown pane, max-DD shaded band, LTTB downsampling), and
    interactive `EquityCurveChart` (legend toggles, crosshair hover,
    outside-bounds drag-to-measure selection).
  - `depth` module: `DepthLevel`, `DepthValueMode`, `DepthSide`,
    `DepthCumulativePoint`, `DepthCurve`, `DepthStyle`, `DepthHoverInfo`,
    `compute_depth_curve` (duplicate aggregation, outward accumulation, spread &
    bps), `paint_depth_chart` (stepped bid/ask gradient curves, mid line, spread
    pill, mirror hover), and interactive `DepthChart`.
  - `heatmap` module: `MonthlyReturnCell`, `DailyReturnCell`,
    `ReturnsHeatmapData`, `HeatmapCellHit`, `HeatmapStyle`,
    `monthly_returns_from_daily` (timezone-aware compounding via
    `civil_time_parts`), `paint_returns_heatmap` (monthly grid + compounded YTD
    and GitHub-style daily calendar modes, diverging color bar), and interactive
    `ReturnsHeatmapChart`.
  - `term-structure` module: `TermPoint`, `TermSeries`, `TermXAxisMode`,
    `CurveInterpolation`, `TermReferenceX`, `TermHoverInfo`,
    `TermStructureStyle`, `sample_monotone_cubic` (Fritsch–Carlson zero-overshoot
    interpolation), `paint_term_structure` (categorical/proportional X axis,
    crossing-split spread fill, reference X marker), and interactive
    `TermStructureChart`.
  - Examples: `watchlist_sparklines`, `market_treemap`, `equity_curve`,
    `orderbook_depth`, `returns_heatmap`, and `term_structure`, plus external
    integration tests in `crates/gpui-klinechart-charts/tests/public_api.rs`.
- **Examples & tooling**:
  - `bar_replay` example in `gpui-klinechart-overlays` (pure host-side replay
    with `Play`/`Pause`, `Step +1`/`+5`, `1x`/`2x`/`4x`, `Reset`,
    `TrendPalette`, and `fit_content` framing).
  - `intraday_timesharing` example in `gpui-klinechart-overlays` (zero-kernel-change
    1m area time-sharing composition with `Vwap`, `Volume`, `PriceLinePrimitive`
    `"Prev Close"`, `LegendPrimitive`, and `Price / Chg %` toggle).
  - Red-Up / Green-Down `TrendPalette` toggle button in `full_kline.rs` (and
    automated verification step in `scripts/verify-examples.py`).
  - Visual README gallery (`assets/readme/` Hero GIF, 2 interactive GIFs, 9
    high-DPI PNGs) and reproducible capture script
    `scripts/capture-readme-media.py`.
  - Updated `scripts/check-boundaries.py`, `scripts/verify-examples.py` (26
    examples: 24 GUI + 2 CLI), `.github/workflows/ci.yml`, and
    `.github/workflows/release.yml` for the 5-crate workspace and 6-chart
    feature matrix.

### Fixed

- Suppressed the stray 1px bottom border in `paint_pane_separators` when
  `ChartStyle::show_time_axis` is `false`.
- Derived pane policies (`all_non_negative`, `has_histogram`, `baseline`) in
  stateless `ChartFrame` rendering via shared Layer 1 `compute_pane_policies`,
  matching stateful `KLineChart` behavior.
- Bounded stateless `ChartFrame` crosshair resolution to chart/axis bounds,
  included all pane weights in `left_axis_width_signature`, fell back to
  visible external series on `PaneId::Main` in `first_visible_positive_value`,
  unified blank `PaneId`/`ValueScaleId` validation across `try_*` APIs,
  cached `PrimitiveEntry::layer`, and unified render/hit-test
  `PrimitivePaintContext` construction.
- Resolved `gpui-klinechart-charts` audit findings: hidden-primary equity
  drawdown/selection/axis gating, single-point drag suppression, recursive
  `treemap` `effective_weight`/`weighted_change` (single-pass $O(N)$),
  validate-before-background in `depth`, interpolated `term_structure` hover
  values/spreads, explicit `TreemapStyle`/`HeatmapStyle` tooltip colors,
  revision-keyed hover caches, and shared `render_util` helper convergence.
- Upgraded GitHub Actions `actions/checkout` and `actions/setup-python` to `v7`
  (Node 24 compatibility).

## [0.2.0] - 2026-12-22

### Added

- **`gpui-klinechart` (kernel)**:
  - Multi-value scales per pane (`ValueScaleId::{Right, Left, Overlay}`) with
    symmetric `*_for` scale configuration and coordinate projection APIs.
  - Built-in keyboard navigation (`ChartOptions::{enable_keyboard_navigation,
    keyboard_pan_bars, keyboard_zoom_factor}`).
  - Post-layout geometry snapshot (`ChartLayoutMetrics`,
    `KLineChart::layout_metrics()`) and chart-local coordinate queries
    (`window_to_local`, `local_to_window`, `time_to_local_x`,
    `logical_to_local_x`, `local_x_to_logical`, `local_x_to_time`,
    `value_to_local_y(_for)`, `local_y_to_value(_for)`, `pane_at_local_y`).
  - Native GPUI `EventEmitter<ChartEvent>` (`ViewportChanged`,
    `CrosshairChanged`, `Clicked`, `DoubleClicked`, `ContextMenu`,
    `PointerLeft`, and opt-in `PointerMoved` gated by
    `ChartOptions::emit_pointer_move_events`, default `false`) alongside legacy
    single-slot callback setters.
  - `ChartPointerEvent::{local_position, value_to_y, value_to_local_y}` reusing
    the already-built `ValueProjection` (window Y and chart-local Y).
  - `PinnedCrosshair` (`try_set_pinned_crosshair`, `clear_pinned_crosshair`,
    `pinned_crosshair`, `ChartFrame::with_pinned_crosshair`) supporting full
    `(pane, Some(timestamp), value)` and value-only `(pane, None, value)` pins.
  - `TimeZoneOffsetResolver` (`ChartStyle` / `ChartStyleOverrides`,
    `#[serde(skip)]`) for dynamic DST-aware timezone boundary selection and
    label formatting with ABA-safe `Weak`-keyed tick caching.
  - `MainSeriesStyle::HollowCandlestick` /
    `MainSeriesAppearance::HollowCandlestick` (independent of
    `ChartStyle::hollow_up_candles`).
  - `ChartStyle::tabular_nums` (`tnum=1`, default `true`, with
    `ChartStyleOverrides::with_tabular_nums`) threaded through `TextShapeCache`
    and axis width measurement, plus expanded grid, pane separator, crosshair,
    and last-price style controls.
  - `PrimitiveLayer::AboveCrosshair` (Stage 12 painting after crosshair,
    topmost hit-testing) and read-only crosshair/cursor getters on
    `PrimitivePaintContext` (`crosshair_pane`, `crosshair_y`,
    `crosshair_value`, `is_crosshair_pinned`, `cursor_position`).
  - `KLineChart::pane_weight(&PaneId)` read-only accessor.
- **`gpui-klinechart-indicators`**:
  - 5 new pure `Send` incremental indicators (`Adx`, `KeltnerChannel`,
    `ParabolicSar`, `StochRsi`, `WilliamsR`) — 19 built-in indicators total.
  - `DerivedIndicator` and `SmoothingMethod` (`try_sma_series`,
    `try_ema_series`) for indicator-on-indicator smoothing.
  - `IndicatorOverlayController::indicator_id_for_series`.
- **`gpui-klinechart-overlays`**:
  - `TradingStyle`, `TradingCardStyle`, `TradingCardAlign`,
    `TradingInteractionHelper`, and `TradingAction` (order drag/snap/rollback
    and button action dispatch).
  - `LegendStyle`, `LegendAnchor`, and interactive `LegendHit::parse` (with
    `tabular_nums`-aware hit caching).
  - New `ShapeKind` / `DrawingTool` variants (`RiskReward` / `LongPosition` /
    `ShortPosition`, `Arrow`, `Polyline`, `TextCallout`, `Eraser`), Undo/Redo
    history, 4 external recorded edit methods (`try_add_recorded`,
    `try_mutate_recorded`, `remove_recorded`, `duplicate_recorded`),
    `ShapeInteractionOutcome` (`handle_pointer_event_outcome`,
    `handle_key_down_outcome`), tiered `MagnetMode::{Off, Weak, Strong}` with
    `snap_anchor_to_store_weak` and automatic `event.value_to_y` fallback
    (excluding `LeftValueAxis`), atomic `try_mutate`, `duplicate`, read-only
    `set_visibility_filter`, and `ShapeKind` / `ShapeEntity` metadata
    (`supports_fill`, `supports_fill_alpha`, `supports_label`,
    `effective_fill_color`).
  - New default-on `crosshair-action` feature (`CrosshairActionPrimitive`,
    `CrosshairActionStyle`, `CrosshairActionHit`) operating on
    `PrimitiveLayer::AboveCrosshair`.
  - Consistent `is_visible()` / `set_visible(bool)` parity across all 11
    official overlays.
  - Expanded `VolumeProfileStyle`, `PriceLineSpec`, and `ShapeStyle` overrides.

### Fixed

- Temporary magnet uses the platform secondary modifier (`Cmd` on macOS,
  `Ctrl` on Windows/Linux) to avoid macOS `Ctrl+Click` context-menu conflicts;
  `Shift` axis locking is scoped cleanly to line tools.
- Left-button `DoubleClick` delivery during `ActiveDrag::ExternalCapture` and
  single edge-triggered `PointerLeft` emission on normal-drag-out / implicit
  release.
- Midnight DST spring-forward and fall-back boundary parity in the `> 4096`-bar
  fast time-axis scan.
- Cross-pane `ShapeId` isolation on `Eraser`, `DoubleClick`, and `Select` hits;
  effective-visibility gating on `Delete`, `DoubleClick`, and `Eraser`.
- `TradingInteractionHelper` mid-drag visibility/draggable cancellation and
  rollback; `pane_legend` series removal lookup via `indicator_id_for_series`.
- Automated real-window E2E & GPU screenshot verification harness
  (`scripts/verify-examples.py`), refactored `multi_chart_sync`
  (`EventEmitter<ChartEvent>`) and `trading_orders`
  (`TradingInteractionHelper` + `CrosshairActionPrimitive`) examples.

## [0.1.0] - 2026-12-20

### Added

- **4-crate workspace architecture** with enforced dependency and internal
  layer boundaries (`scripts/check-boundaries.py`):
  - `gpui-klinechart-core`: columnar SoA `BarStore` (`revision`/`generation`
    counters and atomic `try_*` mutations), Unix-millisecond timestamps (`i64`),
    scalar `ValueSeries`, `ValueScale` / `TimeScale` projections (`Linear`,
    `Logarithmic`, `Percentage`, `IndexedTo100`), `TimeTickWeight` /
    `civil_time_parts`, and `ChartModel` view-time filtering.
  - `gpui-klinechart`: multi-pane `KLineChart` kernel component (no
    `gpui-component` dependency; uses `gpui-kit ~1.0` with
    `features = ["gpui-pre"]`), 6 base series renderers, high-density LOD
    conflation, crosshair & magnet snapping, `Primitive` extension slot,
    stateless `ChartFrame` / `paint_chart_frame`, and explicit `ChartStyle` /
    `ChartStyleOverrides` theming.
  - `gpui-klinechart-indicators`: 14 pure `Send` incremental indicators (`Sma`,
    `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`, `SuperTrend`,
    `Ichimoku`, `Cci`, `Obv`, `Donchian`), `IndicatorManager`, and optional
    `chart`-gated `IndicatorOverlayController`.
  - `gpui-klinechart-overlays`: 10 feature-gated official `Primitive` overlays
    (`background`, `watermark`, `legend`, `price-line`, `marks`, `shapes` with
    10 `ShapeKind` variants / `DrawingTool` / `ShapesInteractionHelper`,
    `trading`, `extremes`, `band-fill`, and `volume-profile`).
- `Arc`-shared `Send + Sync` `TimeFormatter` and `ValueFormatter` callbacks so
  `ChartStyle` and `ChartStyleOverrides` implement `Clone + Send + Sync`.
- `gpui_klinechart::prelude` for common imports.
- Chainable `with_*` builder methods on `ChartOptions`, `ChartStyleOverrides`,
  `LineStyleOverrides`, `HistogramStyleOverrides`, `PriceLineSpec`,
  `ShapeStyle`, `ShapeEntity`, and `VolumeProfileStyle`.
- Optional default-off `serde` feature across `gpui-klinechart-core`,
  `gpui-klinechart`, and `gpui-klinechart-overlays` (validating OHLCV invariants
  on `Bar` deserialization and skipping formatter closures).
- 18 focused examples spanning all 4 crates, plus overlay integration tests
  under `crates/gpui-klinechart-overlays/tests/`.
- Release readiness: `rust-version = "1.88"` language floor on zero-UI crates
  (`gpui-klinechart-core`, `gpui-klinechart-indicators`; omitted on GPUI crates
  because `gpui 0.3.0` tracks current stable Rust; CI validated on `stable` /
  `rustc 1.100.1`), `missing_docs` lint, `[package.metadata.docs.rs]` with
  `cfg_attr(docsrs, feature(doc_cfg))`, compiling doctests, and expanded CI
  feature-matrix/docs checks.
