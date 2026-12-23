#!/usr/bin/env python3
"""Dependency and source boundary checks for the gpui-klinechart workspace.

Rules enforced here:
- `gpui-klinechart-core`: only `thiserror` is required as a normal/build
  dependency; optional `serde` is permitted only behind the default-off `serde`
  feature (zero `serde` and zero GPUI in the resolved default-feature graph).
- `gpui-klinechart`: only `gpui-klinechart-core`, `gpui-kit`, and `thiserror`
  are required as normal/build dependencies; optional `serde` is permitted only
  behind the default-off `serde` feature.
- `gpui-klinechart-indicators`: default normal/build dependencies are limited to
  `gpui-klinechart-core` and `thiserror` (zero GPUI and zero `serde` in the
  resolved default-feature graph); optional dependencies (`chart` feature) may
  add `gpui-klinechart` and `gpui-kit`.
- `gpui-klinechart-overlays`: required normal/build dependencies are limited to
  `gpui-klinechart`, `gpui-kit`, and `thiserror` (must NOT depend directly on
  `gpui-klinechart-core`; access core types via `gpui_klinechart::core`);
  optional `serde` is permitted only behind the default-off `serde` feature.
- `gpui-klinechart-charts`: required normal/build dependencies are limited to
  `gpui-klinechart`, `gpui-kit`, and `thiserror` (must NOT depend directly on
  `gpui-klinechart-core`; access core types via `gpui_klinechart::core`);
  optional `serde` is permitted only behind the default-off `serde` feature.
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
ALLOWED_CORE_OPTIONAL_DEPS = {"serde"}
ALLOWED_MAIN_DEPS = {"gpui-klinechart-core", "gpui-kit", "thiserror"}
ALLOWED_MAIN_OPTIONAL_DEPS = {"serde"}
ALLOWED_INDICATORS_DEFAULT_DEPS = {"gpui-klinechart-core", "thiserror"}
ALLOWED_INDICATORS_ALL_DEPS = {
    "gpui-klinechart-core",
    "gpui-klinechart",
    "gpui-kit",
    "thiserror",
}
ALLOWED_OVERLAYS_DEPS = {"gpui-klinechart", "gpui-kit", "thiserror"}
ALLOWED_OVERLAYS_OPTIONAL_DEPS = {"serde"}
ALLOWED_CHARTS_DEPS = {"gpui-klinechart", "gpui-kit", "thiserror"}
ALLOWED_CHARTS_OPTIONAL_DEPS = {"serde"}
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


WORKSPACE_CRATES = {
    "gpui-klinechart-core",
    "gpui-klinechart",
    "gpui-klinechart-indicators",
    "gpui-klinechart-overlays",
    "gpui-klinechart-charts",
}
TREE_LINE_RE = re.compile(r"^(\d+)(\S+)\s+(?:.*?\s)?\[([^\]]*)\](?:\s+\(\*\))?$")


def cargo_tree_entries(pkg_name: str) -> list[tuple[int, str, set[str]]]:
    """Run `cargo tree` once for `pkg_name` (default features, normal + build
    deps only) and return `(depth, crate_name, enabled_features)` rows."""
    out = subprocess.check_output(
        [
            "cargo",
            "tree",
            "-p",
            pkg_name,
            "-e",
            "normal,build",
            "--prefix",
            "depth",
            "--format",
            "{p} [{f}]",
        ],
        cwd=ROOT,
        text=True,
    )
    entries: list[tuple[int, str, set[str]]] = []
    for line in out.splitlines():
        stripped = line.strip()
        if not stripped:
            continue
        match = TREE_LINE_RE.match(stripped)
        if match is None:
            continue
        depth = int(match.group(1))
        crate_name = match.group(2)
        raw_feats = match.group(3).strip()
        feats = {f.strip() for f in raw_feats.split(",") if f.strip()} if raw_feats else set()
        entries.append((depth, crate_name, feats))
    return entries


def check_tree_boundaries(
    pkg_name: str,
    entries: list[tuple[int, str, set[str]]],
    forbid_transitive_gpui: bool,
    forbid_transitive_serde: bool,
    errors: list[str],
) -> None:
    """Validate resolved default-feature dependency graph parsed once."""
    if forbid_transitive_gpui:
        forbidden_gpui = sorted(
            {
                crate_name
                for _, crate_name, _ in entries
                if crate_name not in {pkg_name, "gpui-klinechart-core"}
                and (crate_name == "gpui" or crate_name.startswith("gpui-"))
            }
        )
        if forbidden_gpui:
            errors.append(
                f"{pkg_name} default features transitively pull UI crates: {forbidden_gpui}"
            )
    if forbid_transitive_serde:
        found_serde = sorted(
            {
                crate_name
                for _, crate_name, _ in entries
                if crate_name == "serde" or crate_name.startswith("serde_")
            }
        )
        if found_serde:
            errors.append(
                f"{pkg_name} default features transitively pull serde crates: {found_serde}"
            )
    else:
        direct_serde = sorted(
            {
                crate_name
                for depth, crate_name, _ in entries
                if depth == 1
                and (crate_name == "serde" or crate_name.startswith("serde_"))
            }
        )
        if direct_serde:
            errors.append(
                f"{pkg_name} default features directly depend on serde crates: {direct_serde}"
            )
    ws_with_serde = sorted(
        {
            crate_name
            for _, crate_name, feats in entries
            if crate_name in WORKSPACE_CRATES and "serde" in feats
        }
    )
    if ws_with_serde:
        errors.append(
            f"{pkg_name} default features enable 'serde' on workspace crates: {ws_with_serde}"
        )


def check_no_default_serde_feature(pkg: dict, errors: list[str]) -> None:
    """Verify `serde` is not enabled directly or transitively by `default`."""
    name = pkg["name"]
    features = pkg.get("features", {})
    stack = list(features.get("default", []))
    seen: set[str] = set()
    while stack:
        feat = stack.pop()
        if feat in seen:
            continue
        seen.add(feat)
        if feat in ("serde", "dep:serde") or feat.endswith("/serde"):
            errors.append(
                f"{name} default features must not enable serde (found '{feat}')"
            )
            return
        if feat in features:
            stack.extend(features[feat])


def check_pkg_deps(
    pkg: dict,
    allowed_required: set[str],
    allowed_optional: set[str],
    errors: list[str],
) -> None:
    name = pkg["name"]
    required_extra = sorted(
        {
            dep["name"]
            for dep in pkg["dependencies"]
            if dep.get("kind") in (None, "build") and not dep.get("optional", False)
        }
        - allowed_required
    )
    if required_extra:
        errors.append(
            f"{name} has non-optional dependencies outside "
            f"{sorted(allowed_required)}: {required_extra}"
        )
    allowed_all = allowed_required | allowed_optional
    all_extra = sorted(
        {
            dep["name"]
            for dep in pkg["dependencies"]
            if dep.get("kind") in (None, "build")
        }
        - allowed_all
    )
    if all_extra:
        errors.append(
            f"{name} has dependencies outside the allowlist "
            f"{sorted(allowed_all)}: {all_extra}"
        )
    check_no_default_serde_feature(pkg, errors)
    check_gpui_kit_rules(pkg, errors)


LAYER1_FORBIDDEN_PAINT = re.compile(
    r"\b(?:paint_quad|paint_path|with_content_mask)\b|\btext_system\s*\("
)
CFG_TEST_ATTR = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")


def strip_cfg_test_items(code: str) -> str:
    """Replace `#[cfg(test)]` items (modules, functions, impls) with spaces
    while preserving newlines so Layer-1 purity checks ignore test code."""
    chars = list(code)
    n = len(chars)
    for match in CFG_TEST_ATTR.finditer(code):
        i = match.end()
        # Skip any chained attributes and locate the item's opening `{` or `;`.
        paren = 0
        bracket = 0
        brace_start = -1
        item_end = -1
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
                    brace_start = i
                    break
                if ch == ";":
                    item_end = i + 1
                    break
            i += 1
        if brace_start != -1:
            depth = 1
            j = brace_start + 1
            while j < n and depth > 0:
                if code[j] == "{":
                    depth += 1
                elif code[j] == "}":
                    depth -= 1
                j += 1
            item_end = j
        if item_end != -1:
            for k in range(match.start(), item_end):
                if chars[k] != "\n":
                    chars[k] = " "
    return "".join(chars)


def check_internal_layer_boundaries(errors: list[str]) -> None:
    """Enforce strictly downward internal layering and Layer-1 purity inside
    `gpui-klinechart/src/`."""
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
    layer4_files = {"lib.rs", "prelude.rs"}

    for path in sorted(src_root.rglob("*.rs")):
        rel = path.relative_to(src_root).as_posix()
        if (
            rel in layer4_files
            or rel.startswith("chart/")
            or rel.startswith("chart_entity_tests/")
        ):
            continue
        is_layer1 = rel in layer1_files or rel.startswith("style/")
        if is_layer1:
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

        code = strip_rust_comments_and_literals(path.read_text(encoding="utf-8"))
        for match in sorted(set(forbidden.findall(code))):
            errors.append(
                f"{layer} violation in crates/gpui-klinechart/src/{rel}: "
                f"forbidden reference to crate::{match}"
            )
        if is_layer1:
            non_test_code = strip_cfg_test_items(code)
            for match in sorted(set(LAYER1_FORBIDDEN_PAINT.findall(non_test_code))):
                errors.append(
                    f"Layer 1 purity violation in crates/gpui-klinechart/src/{rel}: "
                    f"forbidden paint/text API `{match.strip()}`"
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
        check_pkg_deps(core, ALLOWED_CORE_DEPS, ALLOWED_CORE_OPTIONAL_DEPS, errors)

    main_pkg = packages.get("gpui-klinechart")
    if main_pkg is None:
        errors.append("missing package gpui-klinechart")
    else:
        check_pkg_deps(main_pkg, ALLOWED_MAIN_DEPS, ALLOWED_MAIN_OPTIONAL_DEPS, errors)

    indicators = packages.get("gpui-klinechart-indicators")
    if indicators is None:
        errors.append("missing package gpui-klinechart-indicators")
    else:
        check_pkg_deps(
            indicators,
            ALLOWED_INDICATORS_DEFAULT_DEPS,
            ALLOWED_INDICATORS_ALL_DEPS - ALLOWED_INDICATORS_DEFAULT_DEPS,
            errors,
        )
        default_features = indicators.get("features", {}).get("default", [])
        if default_features:
            errors.append(
                "gpui-klinechart-indicators default feature list must remain empty: "
                f"{default_features}"
            )

    overlays = packages.get("gpui-klinechart-overlays")
    if overlays is None:
        errors.append("missing package gpui-klinechart-overlays")
    else:
        check_pkg_deps(
            overlays, ALLOWED_OVERLAYS_DEPS, ALLOWED_OVERLAYS_OPTIONAL_DEPS, errors
        )

    charts = packages.get("gpui-klinechart-charts")
    if charts is None:
        errors.append("missing package gpui-klinechart-charts")
    else:
        check_pkg_deps(
            charts, ALLOWED_CHARTS_DEPS, ALLOWED_CHARTS_OPTIONAL_DEPS, errors
        )

    for pkg_name, forbid_gpui, forbid_serde in [
        ("gpui-klinechart-core", True, True),
        ("gpui-klinechart-indicators", True, True),
        ("gpui-klinechart", False, False),
        ("gpui-klinechart-overlays", False, False),
        ("gpui-klinechart-charts", False, False),
    ]:
        entries = cargo_tree_entries(pkg_name)
        check_tree_boundaries(pkg_name, entries, forbid_gpui, forbid_serde, errors)
    check_internal_layer_boundaries(errors)
    check_refcell_scrutinee_borrows(errors)

    for path in sorted((ROOT / "crates").rglob("*.rs")):
        code = strip_rust_comments_and_literals(path.read_text(encoding="utf-8"))
        if FORBIDDEN_IMPORTS.search(code):
            errors.append(f"forbidden import in {path.relative_to(ROOT)}")

    if errors:
        for err in errors:
            print(f"boundary check failed: {err}", file=sys.stderr)
        return 1
    print("boundary check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
