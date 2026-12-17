#!/usr/bin/env python3
"""Dependency and source boundary checks for the gpui-klinechart workspace.

Rules enforced here:
- `gpui-klinechart-core`: zero normal/build dependencies (pure engine).
- `gpui-klinechart`: only `gpui-klinechart-core` and `gpui-kit` are allowed as
  normal dependencies.
- No source imports of forbidden UI component libraries (`gpui_component`).

The check intentionally inspects `cargo metadata` instead of parsing manifests by
hand, so Cargo remains the source of truth for dependency kinds. Build and
dev-dependencies are ignored for the main crate allowlist; the core crate is
stricter and rejects build-dependencies as well.
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys

# Repository root, resolved from this script's location so the check works from
# any current working directory.
ROOT = pathlib.Path(__file__).resolve().parent.parent

ALLOWED_MAIN_DEPS = {"gpui-klinechart-core", "gpui-kit"}
# Matches `use gpui_component...` (optionally `pub use`) and
# `extern crate gpui_component`, including indented or crate-root imports.
FORBIDDEN_IMPORTS = re.compile(
    r"^\s*(?:pub\s+)?use\s+gpui_component\b|^\s*extern\s+crate\s+gpui_component\b",
    re.MULTILINE,
)


def cargo_metadata() -> dict:
    """Return workspace metadata without resolving external dependencies."""
    out = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT
    )
    return json.loads(out)


def main() -> int:
    """Run all boundary checks and return a process exit code."""
    errors: list[str] = []
    meta = cargo_metadata()
    packages = {pkg["name"]: pkg for pkg in meta["packages"]}

    # Core crate: allow only dev-dependencies (kind == "dev"); the pure engine
    # must not require anything at build or runtime.
    core = packages.get("gpui-klinechart-core")
    if core is None:
        errors.append("missing package gpui-klinechart-core")
    else:
        # Cargo omits `kind` for normal dependencies and uses "build" for
        # build-dependencies; both are forbidden for the core crate.
        normal_or_build = [
            dep["name"]
            for dep in core["dependencies"]
            if dep.get("kind") in (None, "build")
        ]
        if normal_or_build:
            errors.append(
                "gpui-klinechart-core must have zero normal/build dependencies, found: "
                + ", ".join(sorted(normal_or_build))
            )

    # Main crate: normal dependencies (kind is None) must stay within the
    # approved allowlist. Dev-dependencies are permitted for tests and benches.
    main_pkg = packages.get("gpui-klinechart")
    if main_pkg is None:
        errors.append("missing package gpui-klinechart")
    else:
        normal = [
            dep["name"]
            for dep in main_pkg["dependencies"]
            if dep.get("kind") is None
        ]
        unexpected = sorted(set(normal) - ALLOWED_MAIN_DEPS)
        if unexpected:
            errors.append(
                "gpui-klinechart has dependencies outside the allowlist "
                f"{sorted(ALLOWED_MAIN_DEPS)}: {unexpected}"
            )

    # Source-level guard: forbid direct imports of UI component libraries even
    # if a manifest change slips past the dependency checks above.
    for path in sorted((ROOT / "crates").rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        if FORBIDDEN_IMPORTS.search(text):
            errors.append(f"forbidden import in {path.relative_to(ROOT)}")

    if errors:
        for err in errors:
            print(f"boundary check failed: {err}", file=sys.stderr)
        return 1
    print("boundary check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
