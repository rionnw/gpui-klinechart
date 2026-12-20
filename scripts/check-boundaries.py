#!/usr/bin/env python3
"""Dependency and source boundary checks for the gpui-klinechart workspace.

Rules enforced here:
- `gpui-klinechart-core`: only `thiserror` is allowed as a normal/build dependency.
- `gpui-klinechart`: only `gpui-klinechart-core`, `gpui-kit`, and `thiserror`
  are allowed as normal/build dependencies.
- `gpui-klinechart-indicators`: default normal/build dependencies are limited to
  `gpui-klinechart-core` and `thiserror` (zero GPUI dependency in the resolved
  default-feature graph); optional dependencies (`chart` feature) may add
  `gpui-klinechart` and `gpui-kit`.
- `gpui-klinechart-overlays`: normal/build dependencies are limited to
  `gpui-klinechart`, `gpui-kit`, and `thiserror` (must NOT depend directly on
  `gpui-klinechart-core`; access core types via `gpui_klinechart::core`).
- `gpui-kit` must keep `default-features = false` and must not enable the
  forbidden `component` feature in any workspace package or dependency section.
- No source references to forbidden UI component libraries (`gpui_component`).
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

ALLOWED_CORE_DEPS = {"thiserror"}
ALLOWED_MAIN_DEPS = {"gpui-klinechart-core", "gpui-kit", "thiserror"}
ALLOWED_INDICATORS_DEFAULT_DEPS = {"gpui-klinechart-core", "thiserror"}
ALLOWED_INDICATORS_ALL_DEPS = {
    "gpui-klinechart-core",
    "gpui-klinechart",
    "gpui-kit",
    "thiserror",
}
ALLOWED_OVERLAYS_DEPS = {"gpui-klinechart", "gpui-kit", "thiserror"}
FORBIDDEN_IMPORTS = re.compile(r"\bgpui_component\b")


def cargo_metadata() -> dict:
    cmd = ["cargo", "metadata", "--no-deps", "--format-version", "1"]
    out = subprocess.check_output(cmd, cwd=ROOT)
    return json.loads(out)


def check_gpui_kit_rules(pkg: dict, errors: list[str]) -> None:
    name = pkg["name"]
    for dep in pkg["dependencies"]:
        if dep["name"] != "gpui-kit":
            continue
        if dep.get("uses_default_features", True):
            errors.append(
                f"{name} must depend on gpui-kit with "
                "default-features = false in every dependency section"
            )
        if "component" in dep.get("features", []):
            errors.append(
                f"{name} must not enable the gpui-kit 'component' "
                "feature in any dependency section"
            )


def check_no_transitive_gpui(pkg_name: str, errors: list[str]) -> None:
    """Resolve `pkg_name` with its own default features (normal + build deps only)
    and verify zero UI/GPUI crates appear transitively."""
    out = subprocess.check_output(
        [
            "cargo",
            "tree",
            "-p",
            pkg_name,
            "-e",
            "normal,build",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ],
        cwd=ROOT,
        text=True,
    )
    forbidden = []
    for line in out.splitlines():
        crate_name = line.strip().split(" ", 1)[0]
        if not crate_name or crate_name in {pkg_name, "gpui-klinechart-core"}:
            continue
        if crate_name == "gpui" or crate_name.startswith("gpui-"):
            forbidden.append(crate_name)
    if forbidden:
        errors.append(
            f"{pkg_name} default features transitively pull UI crates: {sorted(set(forbidden))}"
        )


def strip_line_comments(text: str) -> str:
    return "\n".join(line.split("//", 1)[0] for line in text.splitlines())


def check_internal_layer_boundaries(errors: list[str]) -> None:
    """Enforce strictly downward internal layering inside `gpui-klinechart/src/`."""
    src_root = ROOT / "crates" / "gpui-klinechart" / "src"
    layer1_files = {
        "callbacks.rs",
        "error.rs",
        "layout.rs",
        "options.rs",
        "pane.rs",
        "primitive.rs",
    }
    layer2_files = {"interaction.rs"}
    layer4_files = {"chart.rs", "chart_entity_tests.rs", "lib.rs"}

    for path in sorted(src_root.rglob("*.rs")):
        rel = path.relative_to(src_root).as_posix()
        if rel in layer4_files:
            continue
        if rel in layer1_files or rel.startswith("style/"):
            forbidden = re.compile(r"\bcrate::(runtime|render|chart)\b")
            layer = "Layer 1"
        elif rel in layer2_files or rel.startswith("runtime/"):
            forbidden = re.compile(r"\bcrate::(render|chart)\b")
            layer = "Layer 2"
        elif rel.startswith("render/"):
            forbidden = re.compile(r"\bcrate::chart\b")
            layer = "Layer 3"
        else:
            errors.append(
                f"unclassified source file in gpui-klinechart/src: {rel}"
            )
            continue

        code = strip_line_comments(path.read_text(encoding="utf-8"))
        for match in sorted(set(forbidden.findall(code))):
            errors.append(
                f"{layer} violation in crates/gpui-klinechart/src/{rel}: "
                f"forbidden reference to crate::{match}"
            )


BORROW_CALL = re.compile(r"\.borrow(?:_mut)?\s*\(")
KEYWORD_TOKEN = re.compile(r"\b(?:if|while|match|let)\b")


def strip_rust_comments_and_literals(text: str) -> str:
    """Replace Rust comments and string/char literals with spaces while
    preserving newlines so line numbers remain exact."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        # Line comment.
        if ch == "/" and nxt == "/":
            end = text.find("\n", i + 2)
            if end == -1:
                out.append(" " * (n - i))
                break
            out.append(" " * (end - i))
            out.append("\n")
            i = end + 1
            continue
        # Block comment (supports nesting).
        if ch == "/" and nxt == "*":
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if text[j] == "/" and j + 1 < n and text[j + 1] == "*":
                    depth += 1
                    j += 2
                elif text[j] == "*" and j + 1 < n and text[j + 1] == "/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.extend("\n" if c == "\n" else " " for c in text[i:j])
            i = j
            continue
        # Raw string literals: r"...", r#"..."#, br"...", br#"..."#.
        if ch == "r" or (ch == "b" and nxt == "r"):
            j = i + (2 if ch == "b" else 1)
            hashes = 0
            while j < n and text[j] == "#":
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                closing = '"' + ("#" * hashes)
                end = text.find(closing, j + 1)
                if end == -1:
                    end = n
                else:
                    end += len(closing)
                out.extend("\n" if c == "\n" else " " for c in text[i:end])
                i = end
                continue
        # Regular/byte string literal.
        if ch == '"' or (ch == "b" and nxt == '"'):
            j = i + (2 if ch == "b" else 1)
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            out.extend("\n" if c == "\n" else " " for c in text[i:j])
            i = j
            continue
        # Char/byte literal (skip lifetimes like `'a` or `'static`).
        if ch == "'" or (ch == "b" and nxt == "'"):
            j = i + (2 if ch == "b" else 1)
            if j < n:
                if text[j] == "\\" and j + 2 < n:
                    end = text.find("'", j + 2)
                    if end != -1 and end - j <= 10:
                        out.append(" " * (end + 1 - i))
                        i = end + 1
                        continue
                elif j + 1 < n and text[j + 1] == "'":
                    out.append(" " * (j + 2 - i))
                    i = j + 2
                    continue
        out.append(ch)
        i += 1
    return "".join(out)


def find_header_open_brace(code: str, start: int) -> int:
    """Return index of the first `{` at paren/bracket depth 0 starting at `start`,
    or -1 if a statement separator (`;`) is hit first or EOF is reached."""
    paren = 0
    bracket = 0
    i = start
    n = len(code)
    while i < n:
        ch = code[i]
        if ch == "(":
            paren += 1
        elif ch == ")" and paren > 0:
            paren -= 1
        elif ch == "[":
            bracket += 1
        elif ch == "]" and bracket > 0:
            bracket -= 1
        elif paren == 0 and bracket == 0:
            if ch == "{":
                return i
            if ch == ";":
                return -1
        i += 1
    return -1


def has_top_level_let(header: str) -> bool:
    paren = 0
    bracket = 0
    for idx, ch in enumerate(header):
        if ch == "(":
            paren += 1
        elif ch == ")" and paren > 0:
            paren -= 1
        elif ch == "[":
            bracket += 1
        elif ch == "]" and bracket > 0:
            bracket -= 1
        elif (
            paren == 0
            and bracket == 0
            and header.startswith("let", idx)
            and (idx == 0 or not (header[idx - 1].isalnum() or header[idx - 1] == "_"))
            and (
                idx + 3 >= len(header)
                or not (header[idx + 3].isalnum() or header[idx + 3] == "_")
            )
        ):
            return True
    return False


def find_refcell_scrutinee_borrows(text: str) -> list[int]:
    """Return 1-based line numbers where `if let`, `while let`, or `match`
    scrutinees call `.borrow(` or `.borrow_mut(`."""
    code = strip_rust_comments_and_literals(text)
    lines: list[int] = []
    for match in KEYWORD_TOKEN.finditer(code):
        kw = match.group(0)
        if kw == "let":
            continue
        brace = find_header_open_brace(code, match.end())
        if brace == -1:
            continue
        header = code[match.end() : brace]
        if kw in ("if", "while") and not has_top_level_let(header):
            continue
        if BORROW_CALL.search(header):
            lines.append(code.count("\n", 0, match.start()) + 1)
    return lines


def check_refcell_scrutinee_borrows(errors: list[str]) -> None:
    """Flag `.borrow()` / `.borrow_mut()` inside `if let` / `while let` / `match`
    scrutinees, where Rust keeps the Ref/RefMut guard alive for the entire body."""
    for path in sorted((ROOT / "crates").rglob("*.rs")):
        rel = path.relative_to(ROOT)
        text = path.read_text(encoding="utf-8")
        for line in find_refcell_scrutinee_borrows(text):
            errors.append(
                f"{rel}:{line}: RefCell borrow inside if-let/while-let/match scrutinee "
                "stays alive through the block body; bind the result in a separate let "
                "statement first"
            )


def main() -> int:
    errors: list[str] = []
    meta = cargo_metadata()
    packages = {pkg["name"]: pkg for pkg in meta["packages"]}

    core = packages.get("gpui-klinechart-core")
    if core is None:
        errors.append("missing package gpui-klinechart-core")
    else:
        normal_or_build = sorted(
            {
                dep["name"]
                for dep in core["dependencies"]
                if dep.get("kind") in (None, "build")
            }
            - ALLOWED_CORE_DEPS
        )
        if normal_or_build:
            errors.append(
                "gpui-klinechart-core has dependencies outside the allowlist "
                f"{sorted(ALLOWED_CORE_DEPS)}: {normal_or_build}"
            )
        check_gpui_kit_rules(core, errors)

    main_pkg = packages.get("gpui-klinechart")
    if main_pkg is None:
        errors.append("missing package gpui-klinechart")
    else:
        normal_or_build = sorted(
            {
                dep["name"]
                for dep in main_pkg["dependencies"]
                if dep.get("kind") in (None, "build")
            }
            - ALLOWED_MAIN_DEPS
        )
        if normal_or_build:
            errors.append(
                "gpui-klinechart has dependencies outside the allowlist "
                f"{sorted(ALLOWED_MAIN_DEPS)}: {normal_or_build}"
            )
        check_gpui_kit_rules(main_pkg, errors)

    indicators = packages.get("gpui-klinechart-indicators")
    if indicators is None:
        errors.append("missing package gpui-klinechart-indicators")
    else:
        required_deps = sorted(
            {
                dep["name"]
                for dep in indicators["dependencies"]
                if dep.get("kind") in (None, "build") and not dep.get("optional", False)
            }
            - ALLOWED_INDICATORS_DEFAULT_DEPS
        )
        if required_deps:
            errors.append(
                "gpui-klinechart-indicators has non-optional dependencies outside "
                f"{sorted(ALLOWED_INDICATORS_DEFAULT_DEPS)}: {required_deps}"
            )
        all_deps = sorted(
            {
                dep["name"]
                for dep in indicators["dependencies"]
                if dep.get("kind") in (None, "build")
            }
            - ALLOWED_INDICATORS_ALL_DEPS
        )
        if all_deps:
            errors.append(
                "gpui-klinechart-indicators has dependencies outside "
                f"{sorted(ALLOWED_INDICATORS_ALL_DEPS)}: {all_deps}"
            )
        default_features = indicators.get("features", {}).get("default", [])
        if default_features:
            errors.append(
                "gpui-klinechart-indicators default feature list must remain empty: "
                f"{default_features}"
            )
        check_gpui_kit_rules(indicators, errors)

    overlays = packages.get("gpui-klinechart-overlays")
    if overlays is None:
        errors.append("missing package gpui-klinechart-overlays")
    else:
        normal_or_build = sorted(
            {
                dep["name"]
                for dep in overlays["dependencies"]
                if dep.get("kind") in (None, "build")
            }
            - ALLOWED_OVERLAYS_DEPS
        )
        if normal_or_build:
            errors.append(
                "gpui-klinechart-overlays has dependencies outside the allowlist "
                f"{sorted(ALLOWED_OVERLAYS_DEPS)}: {normal_or_build}"
            )
        check_gpui_kit_rules(overlays, errors)

    check_no_transitive_gpui("gpui-klinechart-core", errors)
    check_no_transitive_gpui("gpui-klinechart-indicators", errors)
    check_internal_layer_boundaries(errors)
    check_refcell_scrutinee_borrows(errors)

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
