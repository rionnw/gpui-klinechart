#!/usr/bin/env python3
"""Automated real-window E2E & GPU screenshot verifier for gpui-klinechart examples.

Uses `gpui-kit`'s built-in `driver` feature (`GPUI_KIT_DRIVER=stdin`) with zero
external Python dependencies (standard library only).

Examples:
    python3 scripts/verify-examples.py
    python3 scripts/verify-examples.py --suite all
    python3 scripts/verify-examples.py --only drawing_tools,pane_legend
    python3 scripts/verify-examples.py --suite core --baseline-dir tests/golden
    python3 scripts/verify-examples.py --suite core --baseline-dir tests/golden --update-baselines

Note:
    `--baseline-dir` golden comparisons are deterministic on static examples
    (e.g. `drawing_tools`, `trading_orders`, `scales_and_chart_style`,
    `annotations_and_bands`, `series_and_subpanes`, `scalar_main_and_point_colors`,
    `custom_primitive`, `stateless_frame_preview`, `history_pagination`).
    Live-ticking examples (`pane_legend`, `full_kline`, `single_kline`,
    `volume_profile`, `subsecond_ticks`, `multi_chart_sync`,
    `chart_indicators_gallery`) can drift across runs unless paused/seeded statically.
"""

from __future__ import annotations

import argparse
import collections
import dataclasses
import json
import os
import pathlib
import queue
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
import zlib
from typing import Any, Callable

ROOT = pathlib.Path(__file__).resolve().parent.parent
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
PANIC_PATTERNS = (
    "panicked at",
    "RefCell already borrowed",
    "already mutably borrowed",
    "fatal runtime error",
    "panic in a function that cannot unwind",
)
SECONDARY_MOD = "cmd" if sys.platform == "darwin" else "ctrl"
EXE_SUFFIX = ".exe" if sys.platform == "win32" else ""
MAX_PNG_UNCOMPRESSED_BYTES = 128 * 1024 * 1024


class VerifyError(RuntimeError):
    """Raised when a driver command, screenshot assertion, or example run fails."""


@dataclasses.dataclass(frozen=True)
class ExampleSpec:
    name: str
    package: str
    kind: str  # "gui" or "cli"
    tier: str  # "core" or "extra"
    build_args: tuple[str, ...] = ()
    run: Callable[[DriverSession, ShotRecorder], None] | None = None


@dataclasses.dataclass
class DecodedImage:
    width: int
    height: int
    channels: int
    pixels: bytes  # Row-major unfiltered 8-bit RGB or RGBA bytes


@dataclasses.dataclass
class ExampleResult:
    name: str
    package: str
    kind: str
    passed: bool
    duration_s: float
    screenshots: list[str]
    notes: list[str]
    error: str | None = None


def parse_size(raw: str) -> tuple[int, int]:
    match = re.fullmatch(r"\s*(\d+)[xX](\d+)\s*", raw)
    if match is None:
        raise argparse.ArgumentTypeError(f"invalid --size {raw!r}; expected WxH (e.g. 1280x800)")
    w, h = int(match.group(1)), int(match.group(2))
    if w < 100 or h < 100:
        raise argparse.ArgumentTypeError(f"--size {raw!r} must be at least 100x100")
    return w, h


def paeth_predictor(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_png(path: pathlib.Path) -> DecodedImage:
    """Decode an 8-bit non-interlaced RGB/RGBA PNG using Python stdlib only."""
    data = path.read_bytes()
    if len(data) < 8 or data[:8] != PNG_SIGNATURE:
        raise VerifyError(f"{path}: invalid PNG signature")

    offset = 8
    width = height = bit_depth = color_type = compression = filter_method = interlace = -1
    saw_ihdr = False
    saw_idat = False
    idat_finished = False
    saw_iend = False
    idat_parts: list[bytes] = []

    while offset + 8 <= len(data):
        length, chunk_type = struct.unpack_from(">I4s", data, offset)
        offset += 8
        chunk_end = offset + length
        crc_end = chunk_end + 4
        if crc_end > len(data):
            raise VerifyError(f"{path}: truncated PNG chunk {chunk_type!r}")
        chunk_data = data[offset:chunk_end]
        (expected_crc,) = struct.unpack_from(">I", data, chunk_end)
        actual_crc = zlib.crc32(chunk_data, zlib.crc32(chunk_type)) & 0xFFFFFFFF
        if actual_crc != expected_crc:
            raise VerifyError(
                f"{path}: CRC mismatch in chunk {chunk_type!r} "
                f"(got {actual_crc:#010x}, expected {expected_crc:#010x})"
            )
        offset = crc_end

        if not saw_ihdr and chunk_type != b"IHDR":
            raise VerifyError(f"{path}: first PNG chunk must be IHDR, got {chunk_type!r}")
        if chunk_type == b"IHDR":
            if saw_ihdr or length != 13:
                raise VerifyError(f"{path}: invalid or duplicate IHDR (length={length})")
            (
                width,
                height,
                bit_depth,
                color_type,
                compression,
                filter_method,
                interlace,
            ) = struct.unpack(">IIBBBBB", chunk_data)
            saw_ihdr = True
        elif chunk_type == b"IDAT":
            if idat_finished:
                raise VerifyError(f"{path}: non-contiguous IDAT chunk")
            saw_idat = True
            idat_parts.append(chunk_data)
        elif chunk_type == b"IEND":
            if length != 0:
                raise VerifyError(f"{path}: invalid IEND length {length}")
            saw_iend = True
            if offset != len(data):
                raise VerifyError(f"{path}: trailing bytes after IEND ({len(data) - offset})")
            break
        elif saw_idat:
            idat_finished = True

    if not saw_ihdr or not saw_iend or not idat_parts:
        raise VerifyError(f"{path}: incomplete PNG structure")
    if width <= 0 or height <= 0:
        raise VerifyError(f"{path}: invalid PNG dimensions {width}x{height}")
    if bit_depth != 8 or color_type not in (2, 6):
        raise VerifyError(
            f"{path}: unsupported PNG format (bit_depth={bit_depth}, color_type={color_type})"
        )
    if compression != 0 or filter_method != 0 or interlace != 0:
        raise VerifyError(
            f"{path}: unsupported PNG encoding "
            f"(compression={compression}, filter={filter_method}, interlace={interlace})"
        )

    channels = 3 if color_type == 2 else 4
    stride = width * channels
    expected_len = height * (1 + stride)
    if expected_len > MAX_PNG_UNCOMPRESSED_BYTES:
        raise VerifyError(
            f"{path}: PNG uncompressed size {expected_len} exceeds limit "
            f"{MAX_PNG_UNCOMPRESSED_BYTES}"
        )
    try:
        raw = zlib.decompress(b"".join(idat_parts))
    except zlib.error as exc:
        raise VerifyError(f"{path}: failed to decompress IDAT: {exc}") from exc
    if len(raw) != expected_len:
        raise VerifyError(
            f"{path}: unexpected decompressed size {len(raw)} (expected {expected_len})"
        )

    pixels = bytearray(height * stride)
    prev = bytearray(stride)
    pos = 0
    for y in range(height):
        flt = raw[pos]
        pos += 1
        src = raw[pos : pos + stride]
        pos += stride
        row = bytearray(stride)
        if flt == 0:  # None
            row[:] = src
        elif flt == 1:  # Sub
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                row[i] = (src[i] + left) & 0xFF
        elif flt == 2:  # Up
            for i in range(stride):
                row[i] = (src[i] + prev[i]) & 0xFF
        elif flt == 3:  # Average
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                up = prev[i]
                row[i] = (src[i] + ((left + up) >> 1)) & 0xFF
        elif flt == 4:  # Paeth
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                up = prev[i]
                up_left = prev[i - channels] if i >= channels else 0
                row[i] = (src[i] + paeth_predictor(left, up, up_left)) & 0xFF
        else:
            raise VerifyError(f"{path}: unknown PNG filter type {flt} at row {y}")
        dst_off = y * stride
        pixels[dst_off : dst_off + stride] = row
        prev = row

    return DecodedImage(width=width, height=height, channels=channels, pixels=bytes(pixels))


def _sample_grid(width: int, height: int, max_w: int = 320, max_h: int = 200) -> tuple[range, range]:
    step_x = max(1, (width + max_w - 1) // max_w)
    step_y = max(1, (height + max_h - 1) // max_h)
    return range(0, width, step_x), range(0, height, step_y)


def verify_image_non_blank(
    img: DecodedImage,
    label: str,
    min_width: int,
    min_height: int,
    min_non_dominant_ratio: float = 0.015,
) -> float:
    if img.width < min_width or img.height < min_height:
        raise VerifyError(
            f"{label}: image size {img.width}x{img.height} is smaller than expected "
            f"{min_width}x{min_height}"
        )
    xs, ys = _sample_grid(img.width, img.height, max_w=240, max_h=150)
    counts: collections.Counter[tuple[int, ...]] = collections.Counter()
    ch = img.channels
    stride = img.width * ch
    pix = img.pixels
    total = 0
    for y in ys:
        row_off = y * stride
        for x in xs:
            off = row_off + x * ch
            # Quantize to 5-bit bins per RGB channel so subtle gradients count as variety
            color = (pix[off] >> 3, pix[off + 1] >> 3, pix[off + 2] >> 3)
            counts[color] += 1
            total += 1
    if total == 0:
        raise VerifyError(f"{label}: image has zero sampled pixels")
    dominant = counts.most_common(1)[0][1]
    non_dominant_ratio = (total - dominant) / total
    if non_dominant_ratio < min_non_dominant_ratio:
        raise VerifyError(
            f"{label}: screenshot looks blank/flat "
            f"(non-dominant pixel ratio {non_dominant_ratio:.4f} < {min_non_dominant_ratio:.4f})"
        )
    return non_dominant_ratio


def compute_diff_ratio(
    a: DecodedImage,
    b: DecodedImage,
    channel_tolerance: int = 4,
    max_w: int = 320,
    max_h: int = 200,
) -> float:
    if (a.width, a.height, a.channels) != (b.width, b.height, b.channels):
        raise VerifyError(
            f"image dimension/channel mismatch: "
            f"{a.width}x{a.height}x{a.channels} vs {b.width}x{b.height}x{b.channels}"
        )
    if a.pixels == b.pixels:
        return 0.0
    xs, ys = _sample_grid(a.width, a.height, max_w=max_w, max_h=max_h)
    ch = a.channels
    stride = a.width * ch
    pa, pb = a.pixels, b.pixels
    diff = 0
    total = 0
    for y in ys:
        row_off = y * stride
        for x in xs:
            off = row_off + x * ch
            total += 1
            for c in range(ch):
                if abs(pa[off + c] - pb[off + c]) > channel_tolerance:
                    diff += 1
                    break
    return diff / total if total else 0.0


def quote_selector_value(value: str) -> str:
    if "\r" in value or "\n" in value:
        raise VerifyError(f"driver argument must not contain newlines: {value!r}")
    if not value or re.search(r"[\s(),\"']", value):
        escaped = (
            value.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t")
        )
        return f'"{escaped}"'
    return value


class DriverSession:
    """Line-by-line JSON client for `gpui-kit` `GPUI_KIT_DRIVER=stdin`."""

    def __init__(
        self,
        binary: pathlib.Path,
        window_size: tuple[int, int],
        timeout_s: float,
    ) -> None:
        self.binary = binary
        self.window_size = window_size
        self.timeout_s = timeout_s
        self._stdout_q: queue.Queue[str | None] = queue.Queue()
        self._stderr_lines: collections.deque[str] = collections.deque(maxlen=400)
        self._panic_lines: list[str] = []
        self._stderr_lock = threading.Lock()
        self._proc: subprocess.Popen[str] | None = None
        self._threads: list[threading.Thread] = []

    def __enter__(self) -> DriverSession:
        env = os.environ.copy()
        env["GPUI_KIT_DRIVER"] = "stdin"
        env["GPUI_KIT_DRIVER_SIZE"] = f"{self.window_size[0]}x{self.window_size[1]}"
        self._proc = subprocess.Popen(
            [str(self.binary)],
            cwd=ROOT,
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        try:
            t_out = threading.Thread(target=self._read_stdout, daemon=True)
            t_err = threading.Thread(target=self._read_stderr, daemon=True)
            t_out.start()
            t_err.start()
            self._threads = [t_out, t_err]
            # Wait for the initial window and first settled frame.
            reply = self.send("windows")
            if not reply.get("windows"):
                raise VerifyError(f"no window opened for {self.binary.name}")
            self.send("frame 2")
            return self
        except BaseException:
            self._cleanup(graceful=False)
            raise

    def _cleanup(self, *, graceful: bool) -> None:
        proc = self._proc
        if proc is None:
            return
        try:
            if proc.stdin is not None:
                if graceful and proc.poll() is None:
                    try:
                        proc.stdin.write("quit\n")
                        proc.stdin.flush()
                    except OSError:
                        pass
                try:
                    proc.stdin.close()
                except OSError:
                    pass
            if proc.poll() is None:
                if graceful:
                    try:
                        proc.wait(timeout=3.0)
                    except subprocess.TimeoutExpired:
                        self._force_stop(proc)
                    except BaseException:
                        self._force_stop(proc)
                        raise
                else:
                    self._force_stop(proc)
        finally:
            for t in self._threads:
                t.join(timeout=1.0)
            all_stopped = all(not t.is_alive() for t in self._threads)
            if all_stopped:
                for stream in (proc.stdout, proc.stderr):
                    if stream is not None:
                        try:
                            stream.close()
                        except OSError:
                            pass

    @staticmethod
    def _force_stop(proc: subprocess.Popen[str]) -> None:
        if proc.poll() is not None:
            return
        try:
            proc.terminate()
            proc.wait(timeout=2.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=2.0)
        except BaseException:
            proc.kill()
            proc.wait(timeout=2.0)

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        proc = self._proc
        if proc is None:
            return
        self._cleanup(graceful=(exc_type is None))
        if exc_type is None:
            stderr_text = self.stderr_text()
            if proc.returncode != 0:
                raise VerifyError(
                    f"{self.binary.name} exited with code {proc.returncode}\n"
                    f"stderr:\n{stderr_text}"
                )
            panics = self.panic_lines()
            if panics:
                raise VerifyError(
                    f"{self.binary.name} reported panic in stderr ({panics[0]!r}):\n"
                    f"{stderr_text}"
                )

    def _read_stdout(self) -> None:
        assert self._proc is not None and self._proc.stdout is not None
        try:
            for line in self._proc.stdout:
                self._stdout_q.put(line)
        finally:
            self._stdout_q.put(None)

    def _read_stderr(self) -> None:
        assert self._proc is not None and self._proc.stderr is not None
        for line in self._proc.stderr:
            stripped = line.rstrip("\n")
            with self._stderr_lock:
                self._stderr_lines.append(stripped)
                if len(self._panic_lines) < 20 and any(p in stripped for p in PANIC_PATTERNS):
                    self._panic_lines.append(stripped)

    def stderr_text(self) -> str:
        with self._stderr_lock:
            return "\n".join(self._stderr_lines)

    def panic_lines(self) -> list[str]:
        with self._stderr_lock:
            return list(self._panic_lines)

    def send(self, command: str) -> dict[str, Any]:
        proc = self._proc
        if proc is None or proc.stdin is None:
            raise VerifyError(f"driver session not started for command: {command}")
        try:
            proc.stdin.write(command + "\n")
            proc.stdin.flush()
        except OSError as exc:
            raise VerifyError(
                f"failed writing {command!r} to {self.binary.name}: {exc}\n"
                f"stderr:\n{self.stderr_text()}"
            ) from exc

        try:
            raw = self._stdout_q.get(timeout=self.timeout_s)
        except queue.Empty as exc:
            raise VerifyError(
                f"timed out after {self.timeout_s:.1f}s waiting for reply to {command!r}\n"
                f"stderr:\n{self.stderr_text()}"
            ) from exc

        if raw is None:
            code = proc.poll()
            raise VerifyError(
                f"{self.binary.name} closed stdout (exit={code}) during {command!r}\n"
                f"stderr:\n{self.stderr_text()}"
            )

        line = raw.strip()
        try:
            reply = json.loads(line)
        except json.JSONDecodeError as exc:
            raise VerifyError(
                f"invalid JSON reply to {command!r}: {line!r}\n"
                f"stderr:\n{self.stderr_text()}"
            ) from exc
        if not isinstance(reply, dict) or reply.get("ok") is not True:
            raise VerifyError(
                f"driver command failed: {command!r} -> {reply!r}\n"
                f"stderr:\n{self.stderr_text()}"
            )
        return reply

    def click_id(self, element_id: str, *, mods: str | None = None, count: int = 1) -> None:
        parts = [f"click id:{quote_selector_value(element_id)}"]
        if count > 1:
            parts.append(f"count={count}")
        if mods:
            parts.append(f"mods={mods}")
        self.send(" ".join(parts))

    def click_xy(self, x: float, y: float, *, mods: str | None = None, count: int = 1) -> None:
        parts = [f"click {x:.1f} {y:.1f}"]
        if count > 1:
            parts.append(f"count={count}")
        if mods:
            parts.append(f"mods={mods}")
        self.send(" ".join(parts))

    def move_xy(self, x: float, y: float) -> None:
        self.send(f"move {x:.1f} {y:.1f}")

    def down_xy(self, x: float, y: float, *, mods: str | None = None) -> None:
        parts = [f"down {x:.1f} {y:.1f}"]
        if mods:
            parts.append(f"mods={mods}")
        self.send(" ".join(parts))

    def up_xy(self, x: float, y: float, *, mods: str | None = None) -> None:
        parts = [f"up {x:.1f} {y:.1f}"]
        if mods:
            parts.append(f"mods={mods}")
        self.send(" ".join(parts))

    def drag_xy(
        self,
        x0: float,
        y0: float,
        x1: float,
        y1: float,
        *,
        steps: int = 10,
        mods: str | None = None,
    ) -> None:
        parts = [f"drag {x0:.1f} {y0:.1f} {x1:.1f} {y1:.1f} steps={steps}"]
        if mods:
            parts.append(f"mods={mods}")
        self.send(" ".join(parts))

    def scroll_xy(self, x: float, y: float, dx: float, dy: float, *, unit: str = "pixel") -> None:
        self.send(f"scroll {x:.1f} {y:.1f} {dx:.1f} {dy:.1f} {unit}")

    def key(self, *keys: str) -> None:
        self.send("key " + " ".join(keys))

    def frame(self, count: int = 2) -> None:
        self.send(f"frame {count}")

    def find_bounds(self, element_id: str) -> tuple[float, float, float, float]:
        reply = self.send(f"find id:{quote_selector_value(element_id)}")
        count = reply.get("count", 0)
        elements = reply.get("elements") or []
        if count < 1 or not elements:
            raise VerifyError(f"element id:{element_id!r} not found")
        bounds = elements[0].get("bounds") or {}
        x = float(bounds.get("x", 0.0))
        y = float(bounds.get("y", 0.0))
        w = float(bounds.get("width", 0.0))
        h = float(bounds.get("height", 0.0))
        if w <= 1.0 or h <= 1.0:
            raise VerifyError(f"element id:{element_id!r} has degenerate bounds: {bounds}")
        return (x, y, w, h)


class ShotRecorder:
    """Captures, validates, and optionally golden-compares PNG screenshots."""

    def __init__(
        self,
        example_name: str,
        out_dir: pathlib.Path,
        window_size: tuple[int, int],
        enabled: bool,
        baseline_dir: pathlib.Path | None,
        update_baselines: bool,
        max_diff_ratio: float,
        channel_tolerance: int,
    ) -> None:
        self.example_name = example_name
        self.example_dir = out_dir / example_name
        self.window_size = window_size
        self.enabled = enabled
        self.baseline_dir = baseline_dir / example_name if baseline_dir else None
        self.update_baselines = update_baselines
        self.max_diff_ratio = max_diff_ratio
        self.channel_tolerance = channel_tolerance
        self.paths: list[str] = []
        self.notes: list[str] = []
        self._images: dict[str, DecodedImage] = {}

    def capture(self, session: DriverSession, filename: str) -> None:
        if not self.enabled:
            return
        session.frame(2)
        target = self.example_dir / filename
        target.parent.mkdir(parents=True, exist_ok=True)
        session.send(f"screenshot {quote_selector_value(str(target))}")
        if not target.is_file():
            raise VerifyError(f"screenshot file missing after capture: {target}")
        img = decode_png(target)
        ratio = verify_image_non_blank(
            img,
            label=f"{self.example_name}/{filename}",
            min_width=self.window_size[0],
            min_height=self.window_size[1],
        )
        self._images[filename] = img
        self.paths.append(str(target))
        self.notes.append(f"{filename}: {img.width}x{img.height} non-dom={ratio:.3f}")
        self._check_baseline(filename, target, img)

    def assert_changed(
        self,
        before_name: str,
        after_name: str,
        *,
        min_diff_ratio: float = 0.0,
        require_any_diff: bool = True,
    ) -> None:
        if not self.enabled:
            return
        img_a = self._images[before_name]
        img_b = self._images[after_name]
        diff_ratio = compute_diff_ratio(
            img_a, img_b, channel_tolerance=self.channel_tolerance
        )
        if require_any_diff and diff_ratio == 0.0 and img_a.pixels == img_b.pixels:
            raise VerifyError(
                f"{self.example_name}: expected visual change between {before_name} and {after_name}"
            )
        if require_any_diff and min_diff_ratio == 0.0 and diff_ratio == 0.0:
            raise VerifyError(
                f"{self.example_name}: only sub-tolerance pixel noise between {before_name} and {after_name}"
            )
        if diff_ratio < min_diff_ratio:
            raise VerifyError(
                f"{self.example_name}: visual change {before_name} -> {after_name} too small "
                f"({diff_ratio:.4f} < {min_diff_ratio:.4f})"
            )
        self.notes.append(f"diff {before_name}->{after_name}: {diff_ratio:.4f}")

    def _check_baseline(
        self, filename: str, actual_path: pathlib.Path, actual_img: DecodedImage
    ) -> None:
        if self.baseline_dir is None:
            return
        baseline_path = self.baseline_dir / filename
        if self.update_baselines:
            baseline_path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(actual_path, baseline_path)
            self.notes.append(f"baseline updated: {baseline_path}")
            return
        if not baseline_path.is_file():
            raise VerifyError(
                f"{self.example_name}/{filename}: missing baseline {baseline_path} "
                "(pass --update-baselines to create)"
            )
        expected_img = decode_png(baseline_path)
        diff_ratio = compute_diff_ratio(
            expected_img,
            actual_img,
            channel_tolerance=self.channel_tolerance,
        )
        if diff_ratio > self.max_diff_ratio:
            raise VerifyError(
                f"{self.example_name}/{filename}: baseline diff {diff_ratio:.4f} exceeds "
                f"--max-diff-ratio {self.max_diff_ratio:.4f}"
            )
        self.notes.append(f"baseline ok ({filename}): diff={diff_ratio:.4f}")


def _pt(bounds: tuple[float, float, float, float], fx: float, fy: float) -> tuple[float, float]:
    x, y, w, h = bounds
    return (x + w * fx, y + h * fy)


# ---------------------------------------------------------------------------
# Tier 1: Core flagship interactive scenarios
# ---------------------------------------------------------------------------

def run_drawing_tools(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    # 2-click TrendLine with platform secondary magnet (Cmd on macOS, Ctrl elsewhere).
    session.click_id("t-trend")
    p1 = _pt(box, 0.25, 0.62)
    p2 = _pt(box, 0.58, 0.28)
    session.move_xy(*p1)
    session.click_xy(*p1, mods=SECONDARY_MOD)
    session.move_xy(*p2)
    session.click_xy(*p2, mods=SECONDARY_MOD)
    shots.capture(session, "02_trend_magnet.png")
    shots.assert_changed("01_initial.png", "02_trend_magnet.png", require_any_diff=True)

    # Rect with Shift (must stay 2D, not panic or lock flat).
    session.click_id("t-rect")
    r1 = _pt(box, 0.30, 0.32)
    r2 = _pt(box, 0.48, 0.56)
    session.click_xy(*r1)
    session.move_xy(*r2)
    session.click_xy(*r2, mods="shift")

    # Long R:R + Arrow + 3-point Polyline committed with Enter.
    session.click_id("t-long")
    session.click_xy(*_pt(box, 0.62, 0.55))
    session.click_xy(*_pt(box, 0.78, 0.30))

    session.click_id("t-arrow")
    session.click_xy(*_pt(box, 0.18, 0.40))
    session.click_xy(*_pt(box, 0.32, 0.22))

    session.click_id("t-poly")
    session.click_xy(*_pt(box, 0.22, 0.72))
    session.click_xy(*_pt(box, 0.34, 0.66))
    session.click_xy(*_pt(box, 0.44, 0.74))
    session.key("enter")

    # Toggle toolbar controls, undo/redo, keyboard shortcuts, and assert pre-theme state change.
    for btn_id in ("style", "magnet", "tags", "tint", "stay", "undo", "redo"):
        session.click_id(btn_id)
    session.key("secondary-z")
    session.key("escape")
    shots.capture(session, "03_shapes_edited.png")
    shots.assert_changed("02_trend_magnet.png", "03_shapes_edited.png", min_diff_ratio=0.01)

    session.click_id("theme")
    shots.capture(session, "04_light_styled.png")
    shots.assert_changed("03_shapes_edited.png", "04_light_styled.png", min_diff_ratio=0.20)

    session.click_id("clear")
    shots.capture(session, "05_cleared.png")
    shots.assert_changed("04_light_styled.png", "05_cleared.png", min_diff_ratio=0.01)
    session.click_id("reseed")
    shots.capture(session, "06_reseeded.png")
    shots.assert_changed("05_cleared.png", "06_reseeded.png", min_diff_ratio=0.01)


def run_pane_legend(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    # Click SMA(10)'s leading toggle dot (x≈18) and EMA(20)'s leading toggle /
    # SMA(10) remove area (x≈137) on row 1 (y≈37.5); both hide/remove cleanly
    # and assert visual change before any theme flip.
    row1_y = box[1] + 37.5
    session.move_xy(box[0] + 18.0, row1_y)
    session.click_xy(box[0] + 18.0, row1_y)
    session.click_xy(box[0] + 137.0, row1_y)

    for btn_id in (
        "toggle-layout",
        "cycle-anchor",
        "cycle-anchor",
        "toggle-style",
        "toggle-interactive",
        "toggle-main-style",
        "toggle-scale-mode",
        "toggle-crosshair",
        "toggle-volume-pane",
    ):
        session.click_id(btn_id)

    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)

    session.click_id("toggle-theme")
    shots.capture(session, "03_light_toggled.png")
    shots.assert_changed("02_interacted.png", "03_light_toggled.png", min_diff_ratio=0.20)


def run_trading_orders(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    for btn_id in ("card-style", "card-align", "card-align", "pnl-colors", "axis-tags"):
        session.click_id(btn_id)
    shots.capture(session, "02_outlined_custom.png")
    shots.assert_changed("01_initial.png", "02_outlined_custom.png", min_diff_ratio=0.01)

    # Drag TP LMT order card (centered alignment: x≈0.46, y≈0.275) and capture mid-drag
    # before pressing Esc to verify both live vertical drag and Escape restore.
    tp_start = _pt(box, 0.46, 0.275)
    tp_mid = _pt(box, 0.46, 0.42)
    session.down_xy(*tp_start)
    session.move_xy(*tp_mid)
    shots.capture(session, "03_dragging.png")
    shots.assert_changed("02_outlined_custom.png", "03_dragging.png", min_diff_ratio=0.002)
    session.key("escape")
    session.up_xy(*tp_mid)
    shots.capture(session, "04_esc_restored.png")
    shots.assert_changed("03_dragging.png", "04_esc_restored.png", min_diff_ratio=0.002)

    session.click_id("add-buy")
    session.click_id("add-sell")
    for btn_id in ("tog-ord", "tog-pos", "tog-exec", "tog-alert"):
        session.click_id(btn_id)
    shots.capture(session, "05_hidden.png")
    shots.assert_changed("04_esc_restored.png", "05_hidden.png", min_diff_ratio=0.01)
    for btn_id in ("tog-ord", "tog-pos", "tog-exec", "tog-alert"):
        session.click_id(btn_id)

    session.click_id("theme")
    shots.capture(session, "06_light.png")
    shots.assert_changed("04_esc_restored.png", "06_light.png", min_diff_ratio=0.20)
    session.click_id("reset")


def run_scales_and_chart_style(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    for btn_id in (
        "scale-mode",
        "scale-mode",
        "scale-base",
        "invert",
        "padding",
        "hollow",
        "chrome",
        "xhair-labels",
        "formatters",
        "countdown",
        "crosshair-mode",
        "options",
        "zoom-in",
        "zoom-out",
        "reset-zoom",
    ):
        session.click_id(btn_id)

    session.click_xy(*_pt(box, 0.50, 0.50))
    session.key("left")
    session.key("right")
    session.key("home")
    session.key("end")
    session.scroll_xy(*_pt(box, 0.50, 0.50), 0.0, -40.0)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)

    session.click_id("theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_volume_profile(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    session.click_id("play")  # Pause live ticks for deterministic interactions
    for btn_id in (
        "scope",
        "side",
        "rows",
        "va",
        "poc",
        "line-styles",
        "log",
        "invert",
    ):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)
    session.click_id("poc")
    session.click_id("theme")
    shots.capture(session, "03_styled_light.png")
    shots.assert_changed("02_interacted.png", "03_styled_light.png", min_diff_ratio=0.20)


def run_annotations_and_bands(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    for btn_id in (
        "wm",
        "bubble-r",
        "stem-w",
        "pl-align",
        "bg",
        "bm",
        "ev",
        "tt",
        "ext",
        "hi",
        "lo",
        "fills",
        "boll",
        "kumo",
    ):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)
    session.click_id("theme")
    shots.capture(session, "03_toggled_light.png")
    shots.assert_changed("02_interacted.png", "03_toggled_light.png", min_diff_ratio=0.20)


def run_full_kline(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")
    session.drag_xy(*_pt(box, 0.55, 0.35), *_pt(box, 0.35, 0.35), steps=8)
    session.scroll_xy(*_pt(box, 0.50, 0.35), 0.0, -32.0)
    shots.capture(session, "02_panned.png")
    shots.assert_changed("01_initial.png", "02_panned.png", min_diff_ratio=0.02)
    session.click_id("toggle-trend")
    shots.capture(session, "03_red_up.png")
    shots.assert_changed("02_panned.png", "03_red_up.png", min_diff_ratio=0.005)
    session.click_id("toggle-theme")
    shots.capture(session, "04_light.png")
    shots.assert_changed("03_red_up.png", "04_light.png", min_diff_ratio=0.20)


# ---------------------------------------------------------------------------
# Tier 2: Remaining GUI examples
# ---------------------------------------------------------------------------

def run_series_and_subpanes(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    for btn_id in ("cycle-mode", "toggle-osc", "move-sma", "cycle-scale"):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.025)
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_single_kline(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")
    session.click_id("toggle-range")
    session.click_id("toggle-night")
    shots.capture(session, "02_toggled.png")
    shots.assert_changed("01_initial.png", "02_toggled.png", min_diff_ratio=0.05)
    session.move_xy(*_pt(box, 0.50, 0.50))


def run_scalar_main_and_point_colors(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    for btn_id in (
        "scalar-main",
        "prepend-scalar",
        "main-vis",
        "bar-colors",
        "step-line",
        "push-tick",
    ):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)
    session.click_id("theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_custom_primitive(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")
    session.click_id("toggle-hl")
    session.move_xy(*_pt(box, 0.45, 0.45))
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.01)
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_stateless_frame_preview(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    session.click_id("toggle-theme")
    shots.capture(session, "02_light.png")
    shots.assert_changed("01_initial.png", "02_light.png", min_diff_ratio=0.20)


def run_chart_indicators_gallery(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    session.click_id("play-pause")
    for chip_id in ("BOLL(20,2)", "MACD", "RSI(14)", "ADX(14)"):
        session.click_id(chip_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.05)
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_multi_chart_sync(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")
    session.click_id("toggle-live")
    session.move_xy(*_pt(box, 0.40, 0.25))
    for btn_id in (
        "toggle-crosshair-sync",
        "toggle-viewport-sync",
        "toggle-crosshair-mode",
        "toggle-volume-pane",
        "scroll-realtime",
    ):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.01)
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_history_pagination(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    for btn_id in ("toggle-auto-load", "load-older", "cycle-filter"):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.02)
    session.click_id("reset")
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_subsecond_ticks(session: DriverSession, shots: ShotRecorder) -> None:
    shots.capture(session, "01_initial.png")
    for btn_id in ("play-pause", "tf-100ms"):
        session.click_id(btn_id)
    shots.capture(session, "02_interacted.png")
    shots.assert_changed("01_initial.png", "02_interacted.png", min_diff_ratio=0.01)
    session.click_id("tf-500ms")
    session.click_id("toggle-theme")
    shots.capture(session, "03_light.png")
    shots.assert_changed("02_interacted.png", "03_light.png", min_diff_ratio=0.20)


def run_watchlist_sparklines(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("watchlist-host")
    shots.capture(session, "01_initial.png")

    session.click_id("toggle-sample")
    shots.capture(session, "02_minmax.png")
    shots.assert_changed("01_initial.png", "02_minmax.png", require_any_diff=True)

    session.click_id("toggle-trend")
    shots.capture(session, "03_green_up.png")
    shots.assert_changed("02_minmax.png", "03_green_up.png", min_diff_ratio=0.005)

    session.click_id("toggle-ref")
    session.click_id("toggle-intraday")
    shots.capture(session, "04_toggled_options.png")
    shots.assert_changed("03_green_up.png", "04_toggled_options.png", min_diff_ratio=0.002)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_toggled_options.png", "05_light.png", min_diff_ratio=0.20)


def run_bar_replay(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    session.click_id("replay-step1")
    session.click_id("replay-step5")
    shots.capture(session, "02_stepped.png")
    shots.assert_changed("01_initial.png", "02_stepped.png", min_diff_ratio=0.005)

    session.click_id("toggle-trend")
    shots.capture(session, "03_red_up.png")
    shots.assert_changed("02_stepped.png", "03_red_up.png", min_diff_ratio=0.002)

    session.click_id("replay-reset")
    shots.capture(session, "04_reset.png")
    shots.assert_changed("03_red_up.png", "04_reset.png", min_diff_ratio=0.005)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_reset.png", "05_light.png", min_diff_ratio=0.20)


def run_market_treemap(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("treemap-chart-host")
    shots.capture(session, "01_initial.png")

    session.move_xy(box[0] + box[2] * 0.25, box[1] + box[3] * 0.35)
    shots.capture(session, "02_hover.png")
    shots.assert_changed("01_initial.png", "02_hover.png", require_any_diff=True)

    session.click_id("toggle-trend")
    shots.capture(session, "03_trend.png")
    shots.assert_changed("02_hover.png", "03_trend.png", min_diff_ratio=0.05)

    session.click_id("toggle-headers")
    shots.capture(session, "04_no_headers.png")
    shots.assert_changed("03_trend.png", "04_no_headers.png", min_diff_ratio=0.005)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_no_headers.png", "05_light.png", min_diff_ratio=0.05)


def run_equity_curve(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.click_id("range-1y")
    shots.capture(session, "02_range_1y.png")
    shots.assert_changed("01_initial.png", "02_range_1y.png", min_diff_ratio=0.002)

    session.click_id("toggle-fill")
    shots.capture(session, "03_fill.png")
    shots.assert_changed("02_range_1y.png", "03_fill.png", min_diff_ratio=0.002)

    session.click_id("toggle-drawdown")
    shots.capture(session, "04_no_dd.png")
    shots.assert_changed("03_fill.png", "04_no_dd.png", min_diff_ratio=0.005)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_no_dd.png", "05_light.png", min_diff_ratio=0.20)


def run_orderbook_depth(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.click_id("toggle-mode")
    shots.capture(session, "02_notional.png")
    shots.assert_changed("01_initial.png", "02_notional.png", min_diff_ratio=0.002)

    session.click_id("toggle-trend")
    shots.capture(session, "03_trend.png")
    shots.assert_changed("02_notional.png", "03_trend.png", min_diff_ratio=0.01)

    session.click_id("toggle-mirror")
    shots.capture(session, "04_mirror.png")
    shots.assert_changed("03_trend.png", "04_mirror.png", require_any_diff=True)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_mirror.png", "05_light.png", min_diff_ratio=0.20)


def run_returns_heatmap(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("heatmap-chart-host")
    shots.capture(session, "01_initial.png")

    session.move_xy(box[0] + box[2] * 0.40, box[1] + box[3] * 0.40)
    shots.capture(session, "02_hover.png")
    shots.assert_changed("01_initial.png", "02_hover.png", require_any_diff=True)

    session.click_id("toggle-ytd")
    shots.capture(session, "03_no_ytd.png")
    shots.assert_changed("02_hover.png", "03_no_ytd.png", min_diff_ratio=0.005)

    session.click_id("toggle-mode")
    shots.capture(session, "04_daily_calendar.png")
    shots.assert_changed("03_no_ytd.png", "04_daily_calendar.png", min_diff_ratio=0.05)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_daily_calendar.png", "05_light.png", min_diff_ratio=0.20)


def run_term_structure(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.click_id("preset-futures")
    shots.capture(session, "02_futures.png")
    shots.assert_changed("01_initial.png", "02_futures.png", min_diff_ratio=0.005)

    session.click_id("preset-iv")
    shots.capture(session, "03_iv_smile.png")
    shots.assert_changed("02_futures.png", "03_iv_smile.png", min_diff_ratio=0.005)

    session.click_id("toggle-interp")
    shots.capture(session, "04_linear.png")
    shots.assert_changed("03_iv_smile.png", "04_linear.png", require_any_diff=True)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_linear.png", "05_light.png", min_diff_ratio=0.20)


def run_intraday_timesharing(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("chart-host")
    shots.capture(session, "01_initial.png")

    session.click_id("toggle-scale")
    shots.capture(session, "02_pct_scale.png")
    shots.assert_changed("01_initial.png", "02_pct_scale.png", min_diff_ratio=0.002)

    session.click_id("toggle-vwap")
    shots.capture(session, "03_no_vwap.png")
    shots.assert_changed("02_pct_scale.png", "03_no_vwap.png", min_diff_ratio=0.001)

    session.click_id("step-live")
    shots.capture(session, "04_stepped.png")
    shots.assert_changed("03_no_vwap.png", "04_stepped.png", require_any_diff=True)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_stepped.png", "05_light.png", min_diff_ratio=0.20)


def run_option_payoff(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("payoff-chart-host")
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.move_xy(box[0] + box[2] * 0.48, box[1] + box[3] * 0.55)
    shots.capture(session, "02_hover.png")
    shots.assert_changed("01_initial.png", "02_hover.png", require_any_diff=True)

    session.click_id("preset-bull-call")
    shots.capture(session, "03_bull_call.png")
    shots.assert_changed("02_hover.png", "03_bull_call.png", min_diff_ratio=0.005)

    session.click_id("toggle-custom-curve")
    shots.capture(session, "04_custom_curve.png")
    shots.assert_changed("03_bull_call.png", "04_custom_curve.png", min_diff_ratio=0.002)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_custom_curve.png", "05_light.png", min_diff_ratio=0.20)


def run_portfolio_allocation(session: DriverSession, shots: ShotRecorder) -> None:
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.click_id("toggle-mode")
    shots.capture(session, "02_exposure_bar.png")
    shots.assert_changed("01_initial.png", "02_exposure_bar.png", min_diff_ratio=0.01)

    session.click_id("preset-exposure")
    shots.capture(session, "03_exposure_preset.png")
    shots.assert_changed("02_exposure_bar.png", "03_exposure_preset.png", min_diff_ratio=0.005)

    session.click_id("toggle-trend")
    shots.capture(session, "04_trend.png")
    shots.assert_changed("03_exposure_preset.png", "04_trend.png", min_diff_ratio=0.005)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_trend.png", "05_light.png", min_diff_ratio=0.20)


def run_return_distribution(session: DriverSession, shots: ShotRecorder) -> None:
    box = session.find_bounds("distribution-chart-host")
    session.find_bounds("toggle-theme")
    shots.capture(session, "01_initial.png")

    session.move_xy(box[0] + box[2] * 0.45, box[1] + box[3] * 0.55)
    shots.capture(session, "02_hover.png")
    shots.assert_changed("01_initial.png", "02_hover.png", require_any_diff=True)

    session.click_id("toggle-overlay")
    shots.capture(session, "03_kde_only.png")
    shots.assert_changed("02_hover.png", "03_kde_only.png", min_diff_ratio=0.005)

    session.click_id("preset-trend")
    shots.capture(session, "04_pos_skew.png")
    shots.assert_changed("03_kde_only.png", "04_pos_skew.png", min_diff_ratio=0.005)

    session.click_id("toggle-theme")
    shots.capture(session, "05_light.png")
    shots.assert_changed("04_pos_skew.png", "05_light.png", min_diff_ratio=0.20)


EXAMPLE_SPECS: tuple[ExampleSpec, ...] = (
    # Core (Tier 1)
    ExampleSpec("drawing_tools", "gpui-klinechart-overlays", "gui", "core", run=run_drawing_tools),
    ExampleSpec("pane_legend", "gpui-klinechart-overlays", "gui", "core", run=run_pane_legend),
    ExampleSpec("trading_orders", "gpui-klinechart-overlays", "gui", "core", run=run_trading_orders),
    ExampleSpec(
        "scales_and_chart_style",
        "gpui-klinechart",
        "gui",
        "core",
        run=run_scales_and_chart_style,
    ),
    ExampleSpec("volume_profile", "gpui-klinechart-overlays", "gui", "core", run=run_volume_profile),
    ExampleSpec(
        "annotations_and_bands",
        "gpui-klinechart-overlays",
        "gui",
        "core",
        run=run_annotations_and_bands,
    ),
    ExampleSpec("full_kline", "gpui-klinechart-overlays", "gui", "core", run=run_full_kline),
    ExampleSpec(
        "watchlist_sparklines",
        "gpui-klinechart-charts",
        "gui",
        "core",
        run=run_watchlist_sparklines,
    ),
    # Extra GUI (Tier 2)
    ExampleSpec(
        "series_and_subpanes",
        "gpui-klinechart",
        "gui",
        "extra",
        run=run_series_and_subpanes,
    ),
    ExampleSpec("single_kline", "gpui-klinechart", "gui", "extra", run=run_single_kline),
    ExampleSpec(
        "scalar_main_and_point_colors",
        "gpui-klinechart",
        "gui",
        "extra",
        run=run_scalar_main_and_point_colors,
    ),
    ExampleSpec(
        "custom_primitive", "gpui-klinechart", "gui", "extra", run=run_custom_primitive
    ),
    ExampleSpec(
        "stateless_frame_preview",
        "gpui-klinechart",
        "gui",
        "extra",
        run=run_stateless_frame_preview,
    ),
    ExampleSpec(
        "chart_indicators_gallery",
        "gpui-klinechart-indicators",
        "gui",
        "extra",
        build_args=("--features", "chart"),
        run=run_chart_indicators_gallery,
    ),
    ExampleSpec(
        "multi_chart_sync", "gpui-klinechart-overlays", "gui", "extra", run=run_multi_chart_sync
    ),
    ExampleSpec(
        "history_pagination",
        "gpui-klinechart-overlays",
        "gui",
        "extra",
        run=run_history_pagination,
    ),
    ExampleSpec(
        "subsecond_ticks", "gpui-klinechart-overlays", "gui", "extra", run=run_subsecond_ticks
    ),
    ExampleSpec(
        "bar_replay", "gpui-klinechart-overlays", "gui", "extra", run=run_bar_replay
    ),
    ExampleSpec(
        "intraday_timesharing",
        "gpui-klinechart-overlays",
        "gui",
        "extra",
        run=run_intraday_timesharing,
    ),
    ExampleSpec(
        "market_treemap",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_market_treemap,
    ),
    ExampleSpec(
        "equity_curve",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_equity_curve,
    ),
    ExampleSpec(
        "orderbook_depth",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_orderbook_depth,
    ),
    ExampleSpec(
        "returns_heatmap",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_returns_heatmap,
    ),
    ExampleSpec(
        "term_structure",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_term_structure,
    ),
    ExampleSpec(
        "option_payoff",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_option_payoff,
    ),
    ExampleSpec(
        "portfolio_allocation",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_portfolio_allocation,
    ),
    ExampleSpec(
        "return_distribution",
        "gpui-klinechart-charts",
        "gui",
        "extra",
        run=run_return_distribution,
    ),
    # CLI (Tier 2)
    ExampleSpec("core_model_and_scales", "gpui-klinechart-core", "cli", "extra"),
    ExampleSpec(
        "headless_indicators",
        "gpui-klinechart-indicators",
        "cli",
        "extra",
        build_args=("--no-default-features",),
    ),
)
SPEC_BY_NAME = {spec.name: spec for spec in EXAMPLE_SPECS}


def cargo_target_dir() -> pathlib.Path:
    out = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        text=True,
    )
    return pathlib.Path(json.loads(out)["target_directory"])


def build_examples(specs: list[ExampleSpec]) -> None:
    grouped: dict[tuple[str, tuple[str, ...]], list[str]] = collections.defaultdict(list)
    for spec in specs:
        grouped[(spec.package, spec.build_args)].append(spec.name)
    for (pkg, extra_args), names in grouped.items():
        cmd = ["cargo", "build", "-p", pkg, *extra_args]
        for name in names:
            cmd.extend(["--example", name])
        print(f"[build] {' '.join(cmd)}", flush=True)
        subprocess.run(cmd, cwd=ROOT, check=True)


def run_cli_example(spec: ExampleSpec, binary: pathlib.Path, timeout_s: float) -> ExampleResult:
    started = time.monotonic()
    try:
        proc = subprocess.run(
            [str(binary)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout_s,
        )
        duration = time.monotonic() - started
        if proc.returncode != 0:
            raise VerifyError(f"exited with code {proc.returncode}\nstderr:\n{proc.stderr}")
        if not proc.stdout.strip():
            raise VerifyError("produced empty stdout")
        for pattern in PANIC_PATTERNS:
            if pattern in proc.stderr:
                raise VerifyError(f"reported {pattern!r} in stderr:\n{proc.stderr}")
        return ExampleResult(
            name=spec.name,
            package=spec.package,
            kind=spec.kind,
            passed=True,
            duration_s=duration,
            screenshots=[],
            notes=[f"stdout={len(proc.stdout.splitlines())} lines"],
        )
    except Exception as exc:
        return ExampleResult(
            name=spec.name,
            package=spec.package,
            kind=spec.kind,
            passed=False,
            duration_s=time.monotonic() - started,
            screenshots=[],
            notes=[],
            error=str(exc),
        )


def run_gui_example(
    spec: ExampleSpec,
    binary: pathlib.Path,
    args: argparse.Namespace,
    window_size: tuple[int, int],
    screenshots_enabled: bool,
) -> ExampleResult:
    assert spec.run is not None
    started = time.monotonic()
    shots = ShotRecorder(
        example_name=spec.name,
        out_dir=pathlib.Path(args.out_dir),
        window_size=window_size,
        enabled=screenshots_enabled,
        baseline_dir=pathlib.Path(args.baseline_dir) if args.baseline_dir else None,
        update_baselines=args.update_baselines,
        max_diff_ratio=args.max_diff_ratio,
        channel_tolerance=args.channel_tolerance,
    )
    try:
        with DriverSession(binary, window_size, args.timeout) as session:
            spec.run(session, shots)
        return ExampleResult(
            name=spec.name,
            package=spec.package,
            kind=spec.kind,
            passed=True,
            duration_s=time.monotonic() - started,
            screenshots=shots.paths,
            notes=shots.notes,
        )
    except Exception as exc:
        return ExampleResult(
            name=spec.name,
            package=spec.package,
            kind=spec.kind,
            passed=False,
            duration_s=time.monotonic() - started,
            screenshots=shots.paths,
            notes=shots.notes,
            error=str(exc),
        )


def write_reports(out_dir: pathlib.Path, results: list[ExampleResult]) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    passed_count = sum(1 for r in results if r.passed)
    report = {
        "passed": passed_count,
        "failed": len(results) - passed_count,
        "total": len(results),
        "platform": sys.platform,
        "results": [dataclasses.asdict(r) for r in results],
    }
    (out_dir / "report.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    lines = [
        "# Example E2E Verification Summary",
        "",
        f"- Passed: {passed_count}/{len(results)}",
        f"- Platform: `{sys.platform}`",
        "",
        "| Example | Package | Kind | Status | Time (s) | Screenshots / Notes |",
        "| --- | --- | --- | --- | ---: | --- |",
    ]
    for r in results:
        status = "PASS" if r.passed else "FAIL"
        detail = "; ".join(r.notes[:3]) if r.passed else (r.error or "error").splitlines()[0]
        detail = detail.replace("|", "\\|")
        lines.append(
            f"| `{r.name}` | `{r.package}` | `{r.kind}` | {status} | {r.duration_s:.2f} | {detail} |"
        )
    (out_dir / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run automated real-window E2E & screenshot verification on examples."
    )
    parser.add_argument(
        "--suite",
        choices=("core", "all"),
        default="core",
        help="example set to run (default: core)",
    )
    parser.add_argument(
        "--only",
        default=None,
        help="comma-separated example names to run (overrides --suite)",
    )
    parser.add_argument(
        "--out-dir",
        default=str(ROOT / "target" / "e2e-verify"),
        help="output directory for screenshots, report.json, and summary.md",
    )
    parser.add_argument(
        "--size",
        default="1280x800",
        help="logical window size WxH for GPUI_KIT_DRIVER_SIZE (default: 1280x800)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=25.0,
        help="per-command / CLI timeout in seconds (default: 25.0)",
    )
    parser.add_argument(
        "--skip-build",
        action="store_true",
        help="skip cargo build step and run existing debug example binaries",
    )
    parser.add_argument(
        "--no-screenshots",
        action="store_true",
        help="skip PNG screenshot capture and checks (auto-enabled on Windows)",
    )
    parser.add_argument(
        "--baseline-dir",
        default=None,
        help="optional directory containing golden PNG baselines (best for deterministic static examples)",
    )
    parser.add_argument(
        "--update-baselines",
        action="store_true",
        help="overwrite baselines in --baseline-dir instead of comparing",
    )
    parser.add_argument(
        "--max-diff-ratio",
        type=float,
        default=0.005,
        help="maximum allowed fraction of changed sampled pixels vs baseline (default: 0.005)",
    )
    parser.add_argument(
        "--channel-tolerance",
        type=int,
        default=4,
        help="per-channel 8-bit tolerance when comparing PNG pixels (default: 4)",
    )
    return parser.parse_args(argv)


def select_specs(args: argparse.Namespace) -> list[ExampleSpec]:
    if args.only:
        names = [n.strip() for n in args.only.split(",") if n.strip()]
        unknown = [n for n in names if n not in SPEC_BY_NAME]
        if unknown:
            raise VerifyError(
                f"unknown example(s) {unknown}; known: {sorted(SPEC_BY_NAME)}"
            )
        return [SPEC_BY_NAME[n] for n in names]
    if args.suite == "core":
        return [spec for spec in EXAMPLE_SPECS if spec.tier == "core"]
    return list(EXAMPLE_SPECS)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        window_size = parse_size(args.size)
        specs = select_specs(args)
        if args.update_baselines and not args.baseline_dir:
            raise VerifyError("--update-baselines requires --baseline-dir")
        if args.timeout <= 0:
            raise VerifyError("--timeout must be positive")
        if not (0.0 <= args.max_diff_ratio <= 1.0):
            raise VerifyError("--max-diff-ratio must be within [0.0, 1.0]")
        if not (0 <= args.channel_tolerance <= 255):
            raise VerifyError("--channel-tolerance must be within [0, 255]")
    except VerifyError as exc:
        print(f"[error] {exc}", file=sys.stderr)
        return 1
    screenshots_enabled = not args.no_screenshots and sys.platform != "win32"
    if sys.platform == "win32" and not args.no_screenshots:
        print("[info] Windows has no GPUI offscreen renderer; skipping screenshots", flush=True)

    target_dir = cargo_target_dir()
    if not args.skip_build:
        build_examples(specs)

    examples_dir = target_dir / "debug" / "examples"
    results: list[ExampleResult] = []
    for spec in specs:
        binary = examples_dir / f"{spec.name}{EXE_SUFFIX}"
        if not binary.is_file():
            results.append(
                ExampleResult(
                    name=spec.name,
                    package=spec.package,
                    kind=spec.kind,
                    passed=False,
                    duration_s=0.0,
                    screenshots=[],
                    notes=[],
                    error=f"missing example binary: {binary}",
                )
            )
            print(f"[FAIL] {spec.name}: missing binary {binary}", flush=True)
            continue
        if spec.kind == "cli":
            result = run_cli_example(spec, binary, args.timeout)
        else:
            result = run_gui_example(spec, binary, args, window_size, screenshots_enabled)
        results.append(result)
        tag = "PASS" if result.passed else "FAIL"
        detail = f"({result.duration_s:.2f}s)" if result.passed else f"({result.duration_s:.2f}s) {result.error}"
        print(f"[{tag}] {spec.name} {detail}", flush=True)

    out_dir = pathlib.Path(args.out_dir)
    write_reports(out_dir, results)
    failed = sum(1 for r in results if not r.passed)
    print(
        f"[summary] {len(results) - failed}/{len(results)} passed; report: {out_dir / 'summary.md'}",
        flush=True,
    )
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
