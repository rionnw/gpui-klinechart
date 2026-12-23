# AGENTS.md

Guidance for coding agents working in `gpui-klinechart`.

## Project

Standalone, cross-platform GPUI K-line chart library in Rust (2024 edition).

- `gpui-klinechart-core`: pure model/math engine — `Bar`, columnar `BarStore`,
  `ValueSeries`, `ValueScale` / `TimeScale` projections, and `ChartModel`.
- `gpui-klinechart`: GPUI component layer and public styling — `KLineChart`
  component, `render::paint_chart`, `ChartStyle`, `ChartStyleOverrides`,
  `LineStyle`, `LineStyleOverrides`, `SeriesAppearance`, and `Primitive`.
- `gpui-klinechart-indicators`: pure `Send` incremental `Indicator`
  implementations (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`,
  `Vwap`, `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`, `StochRsi`,
  `Adx`, `ParabolicSar`, `KeltnerChannel`, `WilliamsR`), `DerivedIndicator`,
  `IndicatorManager`, and optional `chart`-gated `IndicatorOverlayController`.
- `gpui-klinechart-overlays`: official `Primitive` overlays built exclusively
  on `gpui-klinechart`'s public extension surface (`BackgroundBandsPrimitive`,
  `WatermarkPrimitive`, `LegendPrimitive`, `PriceLinePrimitive`,
  `MarksPrimitive`, `ExtremesPrimitive`, `BandFillPrimitive`,
  `VolumeProfilePrimitive`, `CrosshairActionPrimitive`, plus `ShapesPrimitive` /
  `DrawingTool` / `ShapesInteractionHelper` and `TradingPrimitive`).
- `gpui-klinechart-charts`: standalone companion financial charts outside
  `KLineChart` (feature-gated `sparkline`, `treemap`, `equity`, `depth`,
  `heatmap`, `term-structure`, `payoff`, `allocation`, `distribution`, shared
  `DivergingColorScale`; reuses `Color`, `LineStyle`, `TrendPalette`,
  `ValueFormatter`, `ChartRenderCache`, and `gpui_klinechart::core`).
- `crates/gpui-klinechart-core/examples/core_model_and_scales.rs`: zero-UI CLI
  walkthrough of `Bar`, columnar `BarStore` (`revision`/`generation` + atomic
  error semantics), `ValueSeries`, `align_timestamps_to_base`,
  `fitted_value_range`, `ValueScale`/`ValueProjection` (all 4 modes + base +
  invert), `TimeScale`/`TimeProjection`, `TimeTickWeight`/`civil_time_parts`,
  and `ChartModel` view-time filtering.
- `crates/gpui-klinechart/examples/single_kline.rs`: minimal gpui-kit kernel
  example rendering K-lines, series overlays, and incremental updates.
- `crates/gpui-klinechart/examples/series_and_subpanes.rs`: `ValueSeries`,
  `MainSeriesAppearance` switching, multi-series/pinned subpanes, and moving a
  series between panes at runtime.
- `crates/gpui-klinechart/examples/scales_and_chart_style.rs`: scale modes
  (`Linear`/`Logarithmic`/`Percentage`/`IndexedTo100`), explicit base, invert,
  padding, hollow candles with wick/border overrides, chrome visibility &
  `last_price_subtitle` countdown, `CrosshairMode`, custom value/time
  formatters, `ChartOptions`, programmatic zoom, and host coordinate queries.
- `crates/gpui-klinechart/examples/scalar_main_and_point_colors.rs`: pure
  scalar main series (`try_set_main_series` / upsert / prepend),
  `BarColorOverride`, per-point dynamic series coloring, `LineType::Step`, and
  `set_main_series_visible`.
- `crates/gpui-klinechart/examples/custom_primitive.rs`: canonical custom
  interactive `Primitive` (`PivotZonePrimitive`: `scope`, `layer`,
  `autoscale_info`/`autoscale_margins`, `paint_plot`, right-axis tag collision
  avoidance, plot/axis `hit_test`, and theme adaptation).
- `crates/gpui-klinechart/examples/stateless_frame_preview.rs`: read-only 2×2
  watchlist thumbnail grid rendered with `ChartFrame` + `paint_chart_frame`
  (Candlestick, Hollow Candles, Area, Baseline).
- `crates/gpui-klinechart-indicators/examples/headless_indicators.rs`: zero-UI
  (`--no-default-features`) background-thread example running all 19 built-in
  indicators plus `DerivedIndicator` and a custom incremental `Indicator`
  implementation.
- `crates/gpui-klinechart-indicators/examples/chart_indicators_gallery.rs`:
  interactive `IndicatorOverlayController` gallery (`--features chart`, zero
  overlays dep) toggling all 19 built-in indicators plus `DerivedIndicator`
  with live ticks and theme switching.
- `crates/gpui-klinechart-overlays/examples/full_kline.rs`: full 4-crate
  showcase combining indicators, 7 of the 11 overlay primitives, interactive
  shapes, trading lines, and dark/light theme switching.
- `crates/gpui-klinechart-overlays/examples/pane_legend.rs`: interactive
  multi-pane legend demo (`LegendPrimitive` / `LegendLayout`, live updates,
  crosshair tracking, series titles, scale modes, and pane reordering).
- `crates/gpui-klinechart-overlays/examples/multi_chart_sync.rs`: linked
  multi-timeframe workspace (`5m` / `15m` / `1h`) with bidirectional crosshair,
  legend, viewport time-range sync, host-side live aggregation, and theme sync.
- `crates/gpui-klinechart-overlays/examples/history_pagination.rs`: lazy
  left-edge `try_prepend_bars` pagination and `try_set_view_time_ranges`
  session filtering with `Vwap`, `Ema`, `Macd`, and `Kdj`.
- `crates/gpui-klinechart-overlays/examples/drawing_tools.rs`: interactive
  `ShapesPrimitive` + `ShapesInteractionHelper` workbench covering all 20
  `ShapeKind` variants, 26 `DrawingTool` modes (including `ExtendedLine`,
  `CrossLine`, `PriceRange`, `DateRange`, `AnchoredVwap`, `Brush`,
  `Highlighter`, `Ellipse`, `Triangle`), `Shift+Click` quick measure,
  multi-select, Z-order controls, Undo/Redo, `Magnet`, `Stay Drawing`, axis
  tags/highlights, `set_cursor_override`, `Esc`, and `Delete`.
- `crates/gpui-klinechart-overlays/examples/trading_orders.rs`: interactive
  `TradingPrimitive` (position Close/Reverse, draggable Limit/Stop orders,
  Cancel, `Esc` drag restore, executions, category toggles) and
  `PriceLinePrimitive` (`PriceLineSpec.visible` + right-axis tag collision
  avoidance), and `CrosshairActionPrimitive` (pin/unpin crosshair `+` button).
- `crates/gpui-klinechart-overlays/examples/annotations_and_bands.rs`:
  `BackgroundBandsPrimitive`, `WatermarkPrimitive` anchor cycling,
  `MarksPrimitive` (`BarMark`, `TimescaleMark`, hover tooltips, sub-toggles),
  `ExtremesPrimitive` (slanted high/low leaders), and `BandFillPrimitive`
  (`Boll` + `Ichimoku` Kumo cloud fills).
- `crates/gpui-klinechart-overlays/examples/volume_profile.rs`: dedicated VPVR
  example (`VolumeProfilePrimitive`: `VisibleRange`/`Range`/`Sessions`,
  `Left`/`Right`, row count, VA%, POC line + axis tag, `Linear`/`Logarithmic`
  + invert, live ticks, and `LegendPrimitive`).
- `crates/gpui-klinechart-overlays/examples/subsecond_ticks.rs`: focused
  sub-second (`500ms` / `100ms`) live tick stream with `100ms` tail upserts,
  uniform `HH:MM:SS.mmm` ticks/crosshair labels, live ms countdown subtitle,
  and `LegendPrimitive`.
- `crates/gpui-klinechart-overlays/examples/bar_replay.rs`: pure host-side bar
  replay workbench (`Play`/`Pause`, `Step +1`/`+5`, `1x`/`2x`/`4x`, `Reset`,
  `TrendPalette`, `fit_content`, indicators, and `LegendPrimitive`).
- `crates/gpui-klinechart-overlays/examples/intraday_timesharing.rs`: native
  mirrored dual-axis 1m intraday area time-sharing composition (`Right` = Price
  `Linear`, `Left` = `Chg %` `Percentage` anchored at `prev_close`, synced on
  zoom/pan/reset, with Dual/Single axis toggle, `Vwap`, `Volume`,
  `PriceLinePrimitive` `"Prev Close"`, `LegendPrimitive`, and deterministic
  `step-live`).
- `crates/gpui-klinechart-charts/examples/watchlist_sparklines.rs`: broker-style
  watchlist table using stateless `sparkline(...)` with alpha-0 transparent
  gradient blending across zebra and highlighted rows, `TrendPalette` Red-Up/
  Green-Up toggle, `reference_line`, `total_slots`, `NaN` gaps, and flat rows.
- `crates/gpui-klinechart-charts/examples/market_treemap.rs`: squarified
  market-cap treemap (`TreemapChart`, 4-level LOD labels, sector headers,
  click-to-drill-down with breadcrumbs, hover tooltip, theme/trend toggles).
- `crates/gpui-klinechart-charts/examples/equity_curve.rs`: quantitative
  backtest curve (`EquityCurveChart`, zero-baseline split fill, benchmark &
  excess alpha, linked underwater drawdown, max-DD band, drag-to-measure).
- `crates/gpui-klinechart-charts/examples/orderbook_depth.rs`: L2 order-book
  market depth (`DepthChart`, stepped bid/ask curves, Qty/Notional toggle,
  spread pill, equidistant mirror hover comparison).
- `crates/gpui-klinechart-charts/examples/returns_heatmap.rs`: 5-year returns
  heatmap (`ReturnsHeatmapChart`, monthly compounded grid + YTD and daily
  calendar modes, shared `DivergingColorScale`).
- `crates/gpui-klinechart-charts/examples/term_structure.rs`: yield curve,
  futures term structure, and options IV smile (`TermStructureChart`,
  Fritsch–Carlson monotone cubic spline, spread fill, `reference_x`).
- `crates/gpui-klinechart-charts/examples/option_payoff.rs`: multi-leg
  option payoff analyzer (`OptionPayoffChart`, custom legs, 10 strategy
  constructors, zero-dep BSM, `±1σ/±2σ` bands, host custom curves, reference
  lines, wheel zoom/pan/double-click reset, Greeks hover, `TrendPalette`).
- `crates/gpui-klinechart-charts/examples/portfolio_allocation.rs`: Donut and
  diverging long/short `ExposureBar` allocation (`AllocationChart`,
  `TrendPalette`, click selection).
- `crates/gpui-klinechart-charts/examples/return_distribution.rs`: return
  distribution histogram with Normal PDF, Silverman KDE, historical VaR/CVaR,
  Freedman–Diaconis/Sturges bins, and hover inspection (`ReturnDistributionChart`).

Keep documentation minimal and practical; do not add governance/process files
or long design docs unless explicitly requested.

## Structure gate — required before adding a new struct/type

Before introducing any new struct, enum, or trait, reason from first
principles in the response and make the necessity explicit:

1. **Core responsibility and invariant**: what single problem it owns, what
   data it stores, what invariants it guarantees, and what it must not do.
2. **Why it is needed now**: the recurring concept it models and why the need
   is structural, not just a local convenience for one call site.
3. **Alternatives without it and their costs**:
   - flat function parameters / existing structs,
   - enum, trait object, generic, closure, or configuration function,
   - delaying the abstraction until repeated real use cases exist.
4. **Decision**: only if the type is confirmed necessary, give its exact
   fields/methods, error semantics, dependency boundaries (core vs UI vs
   host), and performance impact.

Do not introduce wrappers or "universal" structs for a single current need.
Prefer reusing existing types and adding narrowly scoped data.

## Architecture and dependency boundaries

Enforced by `scripts/check-boundaries.py` (both 5-crate Cargo dependency
allowlists and the 4 internal downward layers inside `gpui-klinechart/src/`):

- `gpui-klinechart-core`: no GPUI/UI dependency. The only required normal/build
  dependency is `thiserror`; optional default-off `serde` is allowed.
- `gpui-klinechart`: required normal dependencies limited to `gpui-klinechart-core`,
  `gpui-kit` (never the `component` feature / `gpui-component`), and
  `thiserror`; optional default-off `serde` is allowed.
- `gpui-klinechart-indicators`: default normal/build dependencies limited to
  `gpui-klinechart-core` and `thiserror` (zero GPUI and zero `serde`); optional
  `chart` feature may additionally enable `gpui-klinechart` and `gpui-kit`.
- `gpui-klinechart-overlays`: required normal/build dependencies limited to
  `gpui-klinechart`, `gpui-kit`, and `thiserror` (no direct dependency on
  `gpui-klinechart-core`; reuses `gpui_klinechart::core`); optional default-off
  `serde` is allowed. Integration tests live under
  `crates/gpui-klinechart-overlays/tests/`.
- `gpui-klinechart-charts`: required normal/build dependencies limited to
  `gpui-klinechart`, `gpui-kit`, and `thiserror` (no direct dependency on
  `gpui-klinechart-core`; reuses `gpui_klinechart::core`); optional default-off
  `serde` is allowed.
- `gpui-kit` features must stay `default-features = false`; enable only the
  required engine feature (currently `gpui-pre`).
- Never import `gpui_component`.
- Non-goals: broker/order execution, market data transport, storage,
  terminal chrome, general UI widgets, or product-specific business logic.
- Price resampling/time-bucket aggregation is not a core/chart display
  responsibility; it belongs to the host/data layer. Do not re-add it to core.
- Display-index LOD bucketing (high-density conflation) is a UI render-layer
  optimization in `gpui-klinechart` (`render/conflation.rs`), not core model
  logic; core keeps pure calendar/math helpers such as `TimeTickWeight` and
  `civil_time_parts`.
- Built-in indicators compute in `gpui-klinechart-indicators` (pure `Send` math);
  base rendering, panes, crosshair/magnet, styles, and interaction stay in
  `gpui-klinechart`; optional rich overlays/legends live in
  `gpui-klinechart-overlays` or the host; custom indicators implement the
  public `Indicator` trait; host-specific analytics stay outside the library.

### Crate responsibility & internal layering

- **5-crate boundary rule**:
  - `gpui-klinechart-core`: pure single-timeline data & coordinate math (no UI,
    no pixel layout, no subpanes, no pointer state).
  - `gpui-klinechart`: multi-pane interactive chart kernel (canvas base, axes,
    6 base series renderers, crosshair & magnet snapping, `Primitive` extension
    slot, pointer/modifier routing, shared `TrendPalette`).
  - `gpui-klinechart-indicators`: pure `Send` indicator formulas + optional
    `chart` adapter.
  - `gpui-klinechart-overlays`: official optional `Primitive` plugins built
    solely on `gpui-klinechart`'s public API (`background`, `watermark`,
    `legend`, `price-line`, `marks`, `shapes`, `trading`, `extremes`,
    `band-fill`, `volume-profile`, `crosshair-action`).
  - `gpui-klinechart-charts`: standalone companion financial charts outside
    `KLineChart` (`sparkline`, `treemap`, `equity`, `depth`, `heatmap`,
    `term-structure`, `payoff`, `allocation`, `distribution`).
- **4 strictly downward internal layers inside `gpui-klinechart/src/`** (upper
  layers depend on lower layers only; `scripts/check-boundaries.py` also forbids
  `paint_quad`, `paint_path`, `text_system(`, and `with_content_mask` in Layer 1
  outside `#[cfg(test)]`):
  1. **Layer 1 — Public contracts & pure geometry**: `lib.rs`, `style/`
     (including `format.rs`), `options.rs`, `callbacks.rs`, `primitive.rs`
     (including `TextShaper` trait), `pane.rs`, `layout.rs`, `error.rs` (zero
     mutable caches, zero canvas painting).
  2. **Layer 2 — Stateful runtime / brain**: `runtime/` (`mod.rs`,
     `viewport.rs`, `crosshair.rs`, `series.rs`, `overlay.rs`, `axis_tags.rs`,
     `pane_layout.rs`, `pane_policy.rs`, plus pure drag/kinetic helpers in
     `interaction.rs`) — single source of truth for mutable state, hit-testing,
     PAVA tag collision solving, `impl Primitive for Rc<RefCell<T>>`, and
     crosshair/magnet resolution.
  3. **Layer 3 — Read-only canvas renderer**: `render/` (`mod.rs`, `frame.rs`,
     `context.rs`, `cache.rs` incl. public `ChartRenderCache`, `text.rs`,
     `primitive_paint.rs`, `conflation.rs`, `series.rs`,
     `candles/line/area/baseline/histogram.rs`, `axis.rs`, `crosshair.rs`,
     `time_axis/{mod,extrapolate,ticks,paint,tests}.rs`, `overlay.rs`, `draw.rs`)
     — strictly read-only, paints already-resolved state without re-implementing
     interaction/magnet math.
  4. **Layer 4 — GPUI component shell**: `chart/{mod,api_data,api_viewport,api_panes,events}.rs`,
     `chart_entity_tests/`, and `prelude.rs` — thin `Entity<KLineChart>` wrapper
     bridging GPUI events, focus/modifiers, `prepaint`/`paint`, and `cx.notify()`,
     plus convenience re-exports.

## Data and update model

- `BarStore` is columnar SoA (`timestamps/opens/highs/lows/closes/volumes`).
- All `timestamp: i64` values across all 5 crates are **Unix milliseconds (`i64`)** (no `TimeUnit` enum); `ChartStyle::time_zone_offset_seconds: i64` stays in seconds and is converted internally via `i128::from(tz_offset_seconds) * 1_000`.
- Fallible mutations are prefixed with `try_` and return `Result`:
  - `try_replace_all(&[Bar])`: atomic full replacement, reuses column capacity,
    bumps `revision` + `generation`.
  - `try_append(Bar)` / `try_append_bars(&[Bar])`: strict append only, bumps
    `revision` only.
  - `try_prepend(Bar)` / `try_prepend_bars(&[Bar])`: strict older history,
    bumps both counters.
  - `try_upsert_last(Bar) -> Result<LastUpdate, _>`: same timestamp replaces
    the tail, newer appends, older errors; bumps `revision` only.
- Non-fallible container operations keep standard names: `pop`, `truncate`,
  `clear`, `get`, `first`, `last`, `len`, `is_empty`, column slices, `iter`.
- `revision` changes on every visible mutation; `generation` changes only on
  structural resets (`try_replace_all`, `try_prepend*`, non-empty `clear`).
  Indicators/caches use `generation` for full rebuild and `revision` for O(1)
  tail updates.
- `ChartModel` combines `BarStore` + `TimeScale` (vertical `ValueScale` lives
  per-pane in `gpui-klinechart`'s `PaneAxis`); projections (`ValueProjection`,
  `TimeProjection`) are built once per frame/pane from current plot bounds and
  bar count. They are ephemeral: rebuild after resize, pane layout change, or
  scale mutation.
- Optional view time ranges (`&[(start, end)]`, half-open union) filter a
  derived view without copying or mutating source `BarStore` data. Projections,
  renderers, mounted series display, crosshairs, latest-price marks, and
  autoscale use view indices; indicators still compute on the full source store.
  Surface APIs distinguish source counts (`bar_count`) from view counts
  (`view_bar_count`).
- Background shading (`BackgroundBandsPrimitive`) is generic timestamp-range
  styling (`[start, end)`, color) implemented as a `Primitive` in
  `gpui-klinechart-overlays`; night-session or trading-calendar semantics
  belong to the host, never `gpui-klinechart-core`.

## Styling

- All styling is explicit data in `gpui-klinechart::style`; never read host or
  global themes inside the library or paint code.
- Colors are platform-independent `Color` values; convert to GPUI types at the
  rendering boundary, not in `gpui-klinechart-core`.
- K-line/background/axis colors come from `ChartStyle`; any line plot
  (indicator line, price line, custom polyline) uses `LineStyle` /
  `LineStyleOverrides` (color, width, solid/dashed pattern, point markers).
- Keep chart-level defaults (`ChartStyle`, `line_palette`, `default_line`)
  separate from per-series overrides (`SeriesAppearance`).

## Error handling

- Library public APIs return concrete error enums derived with `thiserror`.
- Do not expose `anyhow::Error` in library APIs; `anyhow` is at most for
  examples/apps/tests.
- Error messages: specific, lowercase, no trailing period, include offending
  values where useful.
- Failed mutations must not partially mutate state or bump counters.

## Performance

- Hot paths are per-bar coordinate conversion, indicator tail sync, and paint
  loops. Keep them O(1)/O(visible bars) with no per-frame allocations or full
  history scans unless a full rebuild is genuinely triggered.
- Linear/Percentage/Indexed price conversion should stay a single FMA per bar;
  logarithmic adds one `ln`/`exp`. Use `ValueProjection` / `TimeProjection`
  in loops rather than calling one-shot scale methods repeatedly.
- Paint must be read-only: never mutate stores/styles or recompute full
  indicators inside `canvas` paint callbacks. Mutate state in entity update,
  then call `cx.notify()`.
- Avoid per-frame `Vec` clones and repeated color conversions; parsed GPUI
  style caches should be keyed by style revision once a renderer exists.
- Headless entity interaction tests live in `src/chart_entity_tests.rs` and use
  the dev-only `gpui-kit` `test-support` feature (and `driver` for real-window
  example verification); keep both out of normal dependencies and never enable
  `component`.
- Performance smoke tests are `#[ignore]` and run in release:

```bash
cargo test --release -p gpui-klinechart-core --lib value_projection_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart-core --lib time_projection_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart-indicators --lib indicator_tail_and_rebuild_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart --lib entity_multi_pane_10k_bars_hover_and_hit_test_performance -- --ignored --nocapture
```

## Verification before finishing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test -p gpui-klinechart-indicators --no-default-features
cargo check -p gpui-klinechart-indicators --no-default-features --example headless_indicators
RUSTDOCFLAGS="-D warnings" cargo doc -p gpui-klinechart-indicators --no-default-features --no-deps
cargo test -p gpui-klinechart-overlays --no-default-features
for feat in background watermark legend price-line marks shapes trading extremes band-fill volume-profile crosshair-action serde; do
  cargo check -p gpui-klinechart-overlays --no-default-features --features "$feat"
done
cargo test -p gpui-klinechart-charts --no-default-features
for feat in sparkline treemap equity depth heatmap term-structure payoff allocation distribution serde; do
  cargo check -p gpui-klinechart-charts --no-default-features --features "$feat"
done
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
python3 scripts/check-boundaries.py
python3 scripts/verify-examples.py              # 8 core interactive GUI examples + GPU screenshots
python3 scripts/verify-examples.py --suite all  # all 26 examples (24 GUI + 2 CLI; screenshots skipped on Windows)
```

- Add unit tests for new behavior, error paths, and incremental-vs-rebuild
  parity where applicable.
- Keep work on feature branches; do not commit directly to `main` unless asked.
- Commit messages use Conventional Commits and DCO sign-off (`git commit -s`).
