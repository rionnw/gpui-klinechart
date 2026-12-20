# gpui-klinechart

A standalone, embeddable **cross-platform GPUI K-line chart component library**
for Rust desktop applications. It is independent of any trading terminal,
broker integration, storage, or runtime.

> Early development (`0.2.0`): public APIs are not stable before `1.0.0`.

## Crates

- `gpui-klinechart-core`: framework-agnostic K-line engine — columnar bar
  storage, scalar `ValueSeries`, time/value projections, and view-time filtering.
  Only `thiserror` as a dependency; zero GPUI or UI framework imports.
- `gpui-klinechart`: cross-platform GPUI component, renderer, interaction,
  multi-pane `ValueSeries`, extensible `Primitive` overlays, and public
  `ChartStyle` / `ChartStyleOverrides` styling. Styling is injected explicitly
  by the host; no dependency on UI component libraries or host theme globals.
  Only `gpui-klinechart-core`, `gpui-kit` (without the `component` feature),
  and `thiserror` are allowed as normal dependencies.
- `gpui-klinechart-indicators`: pure `Send` incremental technical indicators
  (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`,
  `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`) and `IndicatorManager`
  with zero UI dependencies by default, plus an optional `chart` feature
  providing `IndicatorOverlayController` for syncing indicators onto `KLineChart`.
- `gpui-klinechart-overlays`: official `Primitive` overlays (`BackgroundBandsPrimitive`,
  `WatermarkPrimitive`, `LegendPrimitive`, `PriceLinePrimitive`, `MarksPrimitive`,
  `ExtremesPrimitive`, `BandFillPrimitive`, `VolumeProfilePrimitive`, plus
  interactive drawing shapes with `FibExtension` / `DrawingTool` /
  `ShapesInteractionHelper` and trading lines), gated by granular Cargo
  features and built solely on `gpui-klinechart`'s public extension API.

## Examples

### `gpui-klinechart-core` (zero UI)

```bash
cargo run -p gpui-klinechart-core --example core_model_and_scales       # BarStore, ValueSeries, scales, projections, view filtering
```

### `gpui-klinechart` (kernel component)

```bash
cargo run -p gpui-klinechart --example single_kline                      # Minimal K-lines, series overlays, incremental updates
cargo run -p gpui-klinechart --example series_and_subpanes               # ValueSeries, main presentation modes, pinned subpanes
cargo run -p gpui-klinechart --example scales_and_chart_style            # Scales, base/invert/padding, chrome, formatters, CrosshairMode, options
cargo run -p gpui-klinechart --example scalar_main_and_point_colors      # Scalar main series, BarColorOverride, point colors, Step line
cargo run -p gpui-klinechart --example custom_primitive                  # Custom interactive Primitive with autoscale, axis tag, and hit-test
cargo run -p gpui-klinechart --example stateless_frame_preview           # Read-only 2×2 grid via ChartFrame + paint_chart_frame
```

### `gpui-klinechart-indicators`

```bash
cargo run -p gpui-klinechart-indicators --no-default-features --example headless_indicators         # Zero-UI thread with all 14 indicators + custom Indicator
cargo run -p gpui-klinechart-indicators --features chart --example chart_indicators_gallery         # Interactive toggle gallery for all 14 built-in indicators
```

### `gpui-klinechart-overlays`

```bash
cargo run -p gpui-klinechart-overlays --example full_kline               # Full 4-crate showcase with indicators and core overlays
cargo run -p gpui-klinechart-overlays --example pane_legend              # Multi-pane LegendPrimitive, crosshair tracking, pane reordering
cargo run -p gpui-klinechart-overlays --example multi_chart_sync         # Linked 5m/15m/1h charts with crosshair, viewport, and theme sync
cargo run -p gpui-klinechart-overlays --example history_pagination       # Lazy left-edge try_prepend_bars and session time-range filtering
cargo run -p gpui-klinechart-overlays --example drawing_tools            # All 11 ShapeKinds, ShapesInteractionHelper, Stay Drawing, Esc/Delete
cargo run -p gpui-klinechart-overlays --example trading_orders           # TradingPrimitive (positions/orders/fills) + PriceLinePrimitive
cargo run -p gpui-klinechart-overlays --example annotations_and_bands    # BackgroundBands, Watermark, Marks, Extremes, and BandFill clouds
cargo run -p gpui-klinechart-overlays --example volume_profile           # VPVR (VisibleRange/Range/Sessions, Left/Right, POC tag, Log/invert)
cargo run -p gpui-klinechart-overlays --example subsecond_ticks          # 500ms/100ms live tick stream, HH:MM:SS.mmm axis, ms countdown
```

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test -p gpui-klinechart-indicators --no-default-features
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
python3 scripts/check-boundaries.py
```

## License

Apache-2.0 — see [`LICENSE`](LICENSE).
