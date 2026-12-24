#!/usr/bin/env python3
"""Capture reproducible README screenshots and animated GIFs via GPUI driver + ffmpeg.

Outputs assets into `assets/readme/` (repository root, never packaged into crates).
Reuses `DriverSession`, `build_examples`, and `cargo_target_dir` from
`scripts/verify-examples.py` with zero external Python dependencies.

Usage:
    python3 scripts/capture-readme-media.py
    python3 scripts/capture-readme-media.py --only hero,watchlist
    python3 scripts/capture-readme-media.py --skip-build
"""

from __future__ import annotations

import argparse
import importlib.util
import pathlib
import shutil
import subprocess
import sys
from typing import Any, Callable

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "assets" / "readme"
WORK_DIR = ROOT / "target" / "readme-media-frames"


def _load_verify_module() -> Any:
    verify_path = ROOT / "scripts" / "verify-examples.py"
    spec = importlib.util.spec_from_file_location("verify_examples", verify_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"failed to load {verify_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


ve = _load_verify_module()


def _pt(box: tuple[float, float, float, float], fx: float, fy: float) -> tuple[float, float]:
    x, y, w, h = box
    return (x + w * fx, y + h * fy)


def _lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def _ease_in_out(t: float) -> float:
    return t * t * (3.0 - 2.0 * t)


def _quote(text: str) -> str:
    return ve.quote_selector_value(text)


class FrameSeq:
    """Sequential PNG frame recorder with duplicate-frame hold helper."""

    def __init__(self, name: str, session: Any) -> None:
        self.name = name
        self.session = session
        self.dir = WORK_DIR / name
        if self.dir.exists():
            shutil.rmtree(self.dir)
        self.dir.mkdir(parents=True, exist_ok=True)
        self.index = 0
        self._last_path: pathlib.Path | None = None

    def snap(self, *, frames: int = 2, hold: int = 1) -> None:
        if frames > 0:
            self.session.frame(frames)
        first_path = self.dir / f"{self.index:04d}.png"
        self.session.send(f"screenshot {_quote(str(first_path))}")
        if not first_path.is_file():
            raise RuntimeError(f"missing captured frame: {first_path}")
        self._last_path = first_path
        self.index += 1
        for _ in range(hold - 1):
            dup_path = self.dir / f"{self.index:04d}.png"
            shutil.copy2(first_path, dup_path)
            self.index += 1

    def hold(self, count: int) -> None:
        if self._last_path is None:
            self.snap(hold=count)
            return
        for _ in range(count):
            dup_path = self.dir / f"{self.index:04d}.png"
            shutil.copy2(self._last_path, dup_path)
            self.index += 1


def encode_gif(
    frame_dir: pathlib.Path,
    out_path: pathlib.Path,
    *,
    width: int,
    fps: int,
    max_colors: int = 256,
) -> None:
    palette = frame_dir / "_palette.png"
    pattern = str(frame_dir / "%04d.png")
    scale_expr = f"scale='min(iw,{width})':-1:flags=lanczos"
    vf_pal = f"{scale_expr},palettegen=max_colors={max_colors}:stats_mode=full"
    vf_use = f"{scale_expr} [x]; [x][1:v] paletteuse=dither=sierra2_4a:diff_mode=rectangle"
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-framerate",
            str(fps),
            "-i",
            pattern,
            "-vf",
            vf_pal,
            str(palette),
        ],
        check=True,
    )
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-framerate",
            str(fps),
            "-i",
            pattern,
            "-i",
            str(palette),
            "-lavfi",
            vf_use,
            "-loop",
            "0",
            str(out_path),
        ],
        check=True,
    )
    palette.unlink(missing_ok=True)


def encode_png(src_path: pathlib.Path, out_path: pathlib.Path, *, max_width: int = 2400) -> None:
    """Keep native 2x Retina sharpness (downscale only if wider than `max_width`)."""
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            str(src_path),
            "-vf",
            f"scale='min(iw,{max_width})':-1:flags=lanczos",
            "-pred",
            "mixed",
            "-compression_level",
            "9",
            str(out_path),
        ],
        check=True,
    )


def _capture_png(
    name: str,
    session: Any,
    out_name: str,
    *,
    max_width: int = 2400,
    prepare: Callable[[Any], None] | None = None,
) -> None:
    raw_dir = WORK_DIR / name
    if raw_dir.exists():
        shutil.rmtree(raw_dir)
    raw_dir.mkdir(parents=True, exist_ok=True)
    if prepare is not None:
        prepare(session)
    session.frame(3)
    raw_png = raw_dir / "raw.png"
    session.send(f"screenshot {_quote(str(raw_png))}")
    encode_png(raw_png, OUT_DIR / out_name, max_width=max_width)


def capture_hero(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 760), timeout_s=30.0) as session:
        box = session.find_bounds("chart-host")
        seq = FrameSeq("hero", session)
        seq.snap(frames=3, hold=8)

        # Smooth crosshair sweep across main plot (updates legend & axis badges)
        for i in range(1, 13):
            t = _ease_in_out(i / 12.0)
            session.move_xy(*_pt(box, _lerp(0.24, 0.72, t), _lerp(0.36, 0.28, t)))
            seq.snap(frames=2)
        seq.hold(4)

        # Smooth zoom-in scroll
        for _ in range(4):
            session.scroll_xy(*_pt(box, 0.56, 0.34), 0.0, -28.0)
            seq.snap(frames=2)
        seq.hold(4)

        # Switch TrendPalette to Red Up
        session.click_id("toggle-trend")
        seq.snap(frames=3, hold=10)

        # Switch Theme to Light (keeps Red Up)
        session.click_id("toggle-theme")
        seq.snap(frames=3, hold=10)

        # Reset back to Dark + Green Up for a smooth loop
        session.click_id("toggle-theme")
        session.click_id("toggle-trend")
        seq.snap(frames=3, hold=4)

    encode_gif(WORK_DIR / "hero", OUT_DIR / "hero-showcase.gif", width=1440, fps=12, max_colors=256)


def capture_drawing_tools(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1260, 760), timeout_s=30.0) as session:
        box = session.find_bounds("chart-host")
        seq = FrameSeq("drawing", session)
        seq.snap(frames=3, hold=10)

        # Draw a clean TrendLine on the upper-left swing with live axis tinting + magnet snap
        session.click_id("t-trend")
        p1 = _pt(box, 0.19, 0.42)
        p2_end = _pt(box, 0.35, 0.24)
        session.move_xy(*p1)
        seq.snap(frames=2, hold=2)
        session.click_xy(*p1, mods=ve.SECONDARY_MOD)
        for i in range(1, 9):
            t = _ease_in_out(i / 8.0)
            session.move_xy(_lerp(p1[0], p2_end[0], t), _lerp(p1[1], p2_end[1], t))
            seq.snap(frames=2)
        session.click_xy(*p2_end, mods=ve.SECONDARY_MOD)
        seq.snap(frames=2, hold=6)

        # Draw a clean consolidation Rect in the open upper-right sky above the R:R & AVWAP
        session.click_id("t-rect")
        r1 = _pt(box, 0.62, 0.16)
        r2_end = _pt(box, 0.78, 0.36)
        session.move_xy(*r1)
        session.click_xy(*r1)
        for i in range(1, 7):
            t = _ease_in_out(i / 6.0)
            session.move_xy(_lerp(r1[0], r2_end[0], t), _lerp(r1[1], r2_end[1], t))
            seq.snap(frames=2)
        session.click_xy(*r2_end)
        seq.snap(frames=2, hold=6)

        # Undo, Redo, then preview Light theme
        session.click_id("undo")
        seq.snap(frames=2, hold=5)
        session.click_id("redo")
        seq.snap(frames=2, hold=5)
        session.click_id("theme")
        seq.snap(frames=3, hold=8)

    encode_gif(WORK_DIR / "drawing", OUT_DIR / "drawing-tools.gif", width=1280, fps=12, max_colors=256)


def capture_trading_orders(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 760), timeout_s=30.0) as session:
        box = session.find_bounds("chart-host")
        seq = FrameSeq("trading", session)
        seq.snap(frames=3, hold=8)

        # Switch to outlined card style so inline cards stand out clearly
        session.click_id("card-style")
        session.click_id("card-align")
        session.click_id("card-align")
        seq.snap(frames=2, hold=6)

        # Hover across the plot to showcase crosshair `+` quick-pin button
        tp_start = _pt(box, 0.46, 0.275)
        for i in range(1, 6):
            t = _ease_in_out(i / 5.0)
            session.move_xy(*_pt(box, _lerp(0.28, 0.46, t), _lerp(0.42, 0.275, t)))
            seq.snap(frames=2)
        seq.hold(3)

        # Drag TP LMT order smoothly downward, then press Esc to restore
        tp_end = _pt(box, 0.46, 0.44)
        session.down_xy(*tp_start)
        for i in range(1, 10):
            t = _ease_in_out(i / 9.0)
            session.move_xy(_lerp(tp_start[0], tp_end[0], t), _lerp(tp_start[1], tp_end[1], t))
            seq.snap(frames=2)
        seq.hold(4)
        session.key("escape")
        session.up_xy(*tp_end)
        seq.snap(frames=2, hold=6)

        # Add a Buy Limit order and preview light theme
        session.click_id("add-buy")
        seq.snap(frames=2, hold=6)
        session.click_id("theme")
        seq.snap(frames=3, hold=8)

    encode_gif(WORK_DIR / "trading", OUT_DIR / "trading-orders.gif", width=1280, fps=12, max_colors=256)


def capture_multi_chart_sync(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1280, 800), timeout_s=30.0) as session:
        box = session.find_bounds("chart-host")

        def prep(s: Any) -> None:
            s.click_id("toggle-live")
            s.move_xy(*_pt(box, 0.48, 0.28))

        _capture_png("multi_chart_sync", session, "multi-chart-sync.png", prepare=prep)


def capture_volume_profile(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 760), timeout_s=30.0) as session:
        def prep(s: Any) -> None:
            s.click_id("play")

        _capture_png("volume_profile", session, "volume-profile.png", prepare=prep)


def capture_watchlist_sparklines(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1040, 620), timeout_s=30.0) as session:
        session.find_bounds("watchlist-host")
        _capture_png("watchlist_sparklines", session, "watchlist-sparklines.png")


def capture_annotations_and_bands(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 760), timeout_s=30.0) as session:
        _capture_png("annotations_and_bands", session, "annotations-and-bands.png")


def capture_market_treemap(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 740), timeout_s=30.0) as session:
        session.find_bounds("treemap-chart-host")
        _capture_png("market_treemap", session, "market-treemap.png")


def capture_equity_curve(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 740), timeout_s=30.0) as session:
        session.find_bounds("toggle-theme")
        _capture_png("equity_curve", session, "equity-curve.png")


def capture_orderbook_depth(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 720), timeout_s=30.0) as session:
        session.find_bounds("toggle-theme")
        _capture_png("orderbook_depth", session, "orderbook-depth.png")


def capture_returns_heatmap(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 620), timeout_s=30.0) as session:
        session.find_bounds("heatmap-chart-host")
        _capture_png("returns_heatmap", session, "returns-heatmap.png")


def capture_term_structure(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 720), timeout_s=30.0) as session:
        session.find_bounds("toggle-theme")
        _capture_png("term_structure", session, "term-structure.png")


def capture_option_payoff(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1200, 740), timeout_s=30.0) as session:
        box = session.find_bounds("payoff-chart-host")

        def prep(s: Any) -> None:
            s.click_id("preset-bull-call")
            s.move_xy(box[0] + box[2] * 0.42, box[1] + box[3] * 0.56)

        _capture_png("option_payoff", session, "option-payoff.png", prepare=prep)


def capture_portfolio_allocation(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1180, 700), timeout_s=30.0) as session:
        session.find_bounds("toggle-theme")
        _capture_png("portfolio_allocation", session, "portfolio-allocation.png")


def capture_return_distribution(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1180, 720), timeout_s=30.0) as session:
        box = session.find_bounds("distribution-chart-host")

        def prep(s: Any) -> None:
            s.move_xy(box[0] + box[2] * 0.45, box[1] + box[3] * 0.62)

        _capture_png("return_distribution", session, "return-distribution.png", prepare=prep)


def capture_intraday_timesharing(binary: pathlib.Path) -> None:
    with ve.DriverSession(binary, (1180, 720), timeout_s=30.0) as session:
        session.find_bounds("chart-host")
        _capture_png("intraday_timesharing", session, "intraday-timesharing.png")


TASKS: list[tuple[str, str, Callable[[pathlib.Path], None]]] = [
    ("hero", "full_kline", capture_hero),
    ("drawing", "drawing_tools", capture_drawing_tools),
    ("trading", "trading_orders", capture_trading_orders),
    ("multi_chart_sync", "multi_chart_sync", capture_multi_chart_sync),
    ("volume_profile", "volume_profile", capture_volume_profile),
    ("watchlist", "watchlist_sparklines", capture_watchlist_sparklines),
    ("annotations", "annotations_and_bands", capture_annotations_and_bands),
    ("treemap", "market_treemap", capture_market_treemap),
    ("equity", "equity_curve", capture_equity_curve),
    ("depth", "orderbook_depth", capture_orderbook_depth),
    ("heatmap", "returns_heatmap", capture_returns_heatmap),
    ("term_structure", "term_structure", capture_term_structure),
    ("option_payoff", "option_payoff", capture_option_payoff),
    ("portfolio_allocation", "portfolio_allocation", capture_portfolio_allocation),
    ("return_distribution", "return_distribution", capture_return_distribution),
    ("intraday_timesharing", "intraday_timesharing", capture_intraday_timesharing),
]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Capture README screenshots and GIFs.")
    parser.add_argument("--only", default=None, help="comma-separated asset keys to capture")
    parser.add_argument("--skip-build", action="store_true", help="skip cargo build")
    args = parser.parse_args(argv)

    if shutil.which("ffmpeg") is None:
        print("[error] ffmpeg not found in PATH", file=sys.stderr)
        return 1

    selected = TASKS
    if args.only:
        wanted = {item.strip() for item in args.only.split(",") if item.strip()}
        selected = [t for t in TASKS if t[0] in wanted]
        unknown = wanted - {t[0] for t in TASKS}
        if unknown:
            print(f"[error] unknown target(s): {sorted(unknown)}", file=sys.stderr)
            return 1

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    WORK_DIR.mkdir(parents=True, exist_ok=True)

    if not args.skip_build:
        specs = [ve.SPEC_BY_NAME[example] for _, example, _ in selected]
        ve.build_examples(specs)

    examples_dir = ve.cargo_target_dir() / "debug" / "examples"
    for key, example, fn in selected:
        binary = examples_dir / f"{example}{ve.EXE_SUFFIX}"
        print(f"[capture] {key} ({example})...", flush=True)
        fn(binary)

    total = 0
    print("\n[assets/readme]")
    for path in sorted(OUT_DIR.iterdir()):
        if path.is_file():
            sz = path.stat().st_size
            total += sz
            print(f"  {path.name:28s} {sz / 1024:8.1f} KB")
    print(f"  {'TOTAL':28s} {total / (1024 * 1024):8.2f} MB")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
