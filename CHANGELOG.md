# Changelog

All notable changes to `gpui-klinechart` will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to Semantic Versioning (public APIs are not stable before
`1.0.0`).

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
