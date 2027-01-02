#!/usr/bin/env python3
"""Shared structural code index and PR blast-radius / canon-drift analyzer.

One stdlib-only Python pipeline (Python >= 3.12, zero external dependencies)
serving both:

1. Local agent harnesses (fast incremental SQLite + FTS5 cache under
   ``<git-dir>/vera-index.sqlite``):
     - ``map``    : workspace crate & subsystem topology in ~150 lines
     - ``search`` : BM25 FTS5 search over split identifiers, docs, and VAs
     - ``symbol`` : exact ``pub`` definitions and importing files
     - ``va``     : bidirectional ``gamemd.exe`` virtual-address lookup
     - ``slice``  : compact API skeleton for a crate, subsystem, or path
     - ``impact`` : direct + transitive downstream crates & reverse-importers

2. GitHub Actions PR triage & local ``review-pr`` / critic packets:
     - ``pr-assess`` : blast radius, ``pub`` API churn, ``LAYER_RULES``,
       ``sim-scale deviation``, competing VA owners, protected/ABI/save paths,
       and ranked Top-5 review targets.
     - ``pr-packet`` : compact Markdown briefing for review/critic agents.

Reuses ``tools.code_stats``, ``tools.group_tests``, ``tools.pr_fast_plan``, and
``LAYER_RULES`` from ``src/architecture_guards/mod.rs``.
"""
from __future__ import annotations

import argparse
from collections import deque
from dataclasses import dataclass, field
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import sqlite3
import struct
import subprocess
import sys
import tomllib
from typing import Any

from tools import code_stats
from tools import group_tests
from tools import pr_fast_plan

SCHEMA_VERSION = 2

EVA_EXPORT_MAGIC = b"EVACOD01"
EVA_EXPORT_SCHEMA_VERSION = 1
_EVA_SYM_KIND_ID: dict[str, int] = {
    "fn": 0,
    "struct": 1,
    "enum": 2,
    "trait": 3,
    "type": 4,
    "const": 5,
    "static": 6,
    "mod": 7,
}

# Workspace directories containing production/test Rust source files.
SOURCE_ROOTS = ("src", "crates", "services", "android")

# Fallback copy of LAYER_RULES from src/architecture_guards/mod.rs. When the
# guard file exists in the target checkout, parse_layer_rules() reads it live.
DEFAULT_LAYER_RULES: dict[str, tuple[str, ...]] = {
    "assets": ("sim", "rules", "map", "render", "ui", "app"),
    "util": ("sim", "rules", "map", "render", "ui", "app"),
    "rules": ("sim", "map"),
    "map": ("sim", "render", "app", "net", "ui"),
    "render": ("app",),
    "ui": ("app", "render", "skirmish_scenarios"),
    "sim": ("render", "ui", "audio", "net"),
}

PROTECTED_EXACT = frozenset({
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "clippy.toml",
    "rust-toolchain.toml",
    "src/Cargo.toml",
    "tools/code_index.py",
})

PROTECTED_PREFIXES = (
    ".github/",
    ".agents/",
    ".claude/",
    "src/architecture_guards/",
    "android/",
    "crates/wasm-ext/abi/",
    "services/relay-protocol/",
    "tools/save_compatibility/fixtures/",
)

CORE_CRATES = frozenset({
    "vera20k-core",
    "vera20k-rules",
    "vera20k-sim",
    "vera20k-sim-world",
    "vera20k-sim-combat-core",
    "vera20k-sim-movement-core",
    "vera20k-sim-snapshot",
    "vera20k-net",
})

MONOLITH_PROD_SLOC = 2000

_PUB_ITEM_RE = re.compile(
    r"(?m)^[ \t]*(pub(?:\([^)\n]*\))?)[ \t]+"
    r"(?:(?:async|const|unsafe|extern(?:\s+\"[^\"]*\")?)[ \t]+)*"
    r"(fn|struct|enum|trait|type|const|static|mod)[ \t]+"
    r"([A-Za-z_][A-Za-z0-9_]*)"
)
_USE_RE = re.compile(r"(?m)^[ \t]*(?:pub(?:\([^)\n]*\))?[ \t]+)?use[ \t]+([^;]+);")
_VA_RE = re.compile(r"\b(0x00[4-8][0-9a-fA-F]{5})\b")
_SIM_SCALE_RE = re.compile(r"sim-scale deviation", re.IGNORECASE)
_DOC_LINE_RE = re.compile(r"(?m)^[ \t]*///?[! ]?(.*)$")
_CAMEL_SPLIT_RE = re.compile(r"([a-z0-9])([A-Z])|([A-Z]+)([A-Z][a-z])")
_TOKEN_RE = re.compile(r"[A-Za-z0-9_]+")
_LAYER_RULE_ENTRY_RE = re.compile(r'\(\s*"([a-z_]+)"\s*,\s*&\[([^\]]*)\]\s*\)')
_LAYER_TARGET_RE = re.compile(r'"([a-z_]+)"')
_RUST_PATH_REF_RE = re.compile(
    r"\b(?:crate|vera20k(?:_[a-z0-9]+)?)::([a-z_][a-z0-9_]*)"
)
_HUNK_RE = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
_USE_LEAF_CLEAN_RE = re.compile(r"\s+")


@dataclass(frozen=True)
class CrateInfo:
    package: str
    manifest_dir: str  # posix relative to repo root, "." for root package
    deps: tuple[str, ...]  # direct production workspace deps


@dataclass(frozen=True)
class SymbolEntry:
    name: str
    kind: str
    vis: str
    line: int
    sig: str
    sig_hash: str


@dataclass(frozen=True)
class VaRef:
    va: str
    line: int
    item_name: str


@dataclass(frozen=True)
class ParsedFile:
    rel_path: str
    size: int
    mtime_ns: int
    sha1: str
    crate_pkg: str
    subsystem: str
    is_test: bool
    prod_sloc: int
    test_sloc: int
    unsafe_blocks: int
    prod_unwraps: int
    prod_clones: int
    symbols: tuple[SymbolEntry, ...]
    uses: tuple[str, ...]  # normalized target module/symbol stems
    vas: tuple[VaRef, ...]
    sim_scale_lines: tuple[int, ...]
    layer_violations: tuple[str, ...]
    fts_tokens: str
    prod_digest: str = ""
    test_digest: str = ""


@dataclass
class WorkspaceGraph:
    root: Path
    crates: dict[str, CrateInfo]
    reverse_deps: dict[str, tuple[str, ...]]
    dir_to_crate: tuple[tuple[str, str], ...]  # longest manifest_dir prefix first
    layer_rules: dict[str, tuple[str, ...]]
    group_crates: dict[str, group_tests.Crate] = field(default_factory=dict)
    explicit_files: dict[str, str] = field(default_factory=dict)
    _crate_cache: dict[str, str] = field(default_factory=dict, repr=False)

    def crate_of(self, rel_path: str) -> str:
        norm = rel_path.replace("\\", "/")
        cached = self._crate_cache.get(norm)
        if cached is not None:
            return cached
        pkg = self.explicit_files.get(norm)
        if pkg is None and self.group_crates:
            owner = group_tests.file_owner(norm, self.group_crates)
            if owner is not None:
                pkg = owner.package
            else:
                for crate in self.group_crates.values():
                    if crate.build_script == norm:
                        pkg = crate.package
                        break
        if pkg is None:
            for prefix, candidate in self.dir_to_crate:
                if prefix == ".":
                    continue
                if norm == prefix or norm.startswith(prefix + "/"):
                    pkg = candidate
                    break
        if pkg is None:
            pkg = "vera20k"
        self._crate_cache[norm] = pkg
        return pkg

    def transitive_downstream(self, packages: set[str]) -> list[str]:
        seen: set[str] = set()
        queue = deque(p for p in packages if p in self.reverse_deps)
        while queue:
            cur = queue.popleft()
            for nxt in self.reverse_deps.get(cur, ()):
                if nxt not in seen and nxt not in packages:
                    seen.add(nxt)
                    queue.append(nxt)
        return sorted(seen)


def _strip_comments_and_strings(text: str) -> str:
    """Mask Rust strings, C/byte/raw strings, char literals, and comments.

    Preserves line count so downstream line-number lookups stay exact.
    """
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        # Line comment: // ... \n
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            nl = text.find("\n", i + 2)
            if nl == -1:
                break
            out.append("\n")
            i = nl + 1
            continue
        # Nested block comment: /* /* ... */ */
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            i += 2
            while i < n and depth > 0:
                c = text[i]
                if c == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    i += 2
                elif c == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    if c == "\n":
                        out.append("\n")
                    i += 1
            continue
        # Raw string: r#"..."#, br#"..."#, or cr#"..."#
        raw_prefix_len = 0
        if ch == "r":
            raw_prefix_len = 1
        elif ch in ("b", "c") and i + 1 < n and text[i + 1] == "r":
            raw_prefix_len = 2
        if raw_prefix_len:
            prev_ok = i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")
            if prev_ok:
                j = i + raw_prefix_len
                hashes = 0
                while j < n and text[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and text[j] == '"':
                    end_delim = '"' + ("#" * hashes)
                    end = text.find(end_delim, j + 1)
                    if end == -1:
                        newlines = text.count("\n", j + 1)
                        out.append('""' + ("\n" * newlines))
                        break
                    newlines = text.count("\n", j + 1, end)
                    out.append('""' + ("\n" * newlines))
                    i = end + len(end_delim)
                    continue
        # Normal / byte / C string: "...", b"...", or c"..."
        if ch == '"' or (
            ch in ("b", "c")
            and i + 1 < n
            and text[i + 1] == '"'
            and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))
        ):
            j = i + (2 if ch in ("b", "c") else 1)
            newlines = 0
            while j < n:
                c = text[j]
                if c == "\\" and j + 1 < n:
                    if text[j + 1] == "\n":
                        newlines += 1
                    j += 2
                    continue
                if c == '"':
                    j += 1
                    break
                if c == "\n":
                    newlines += 1
                j += 1
            # Preserve `"test-support"` so code_stats._cfg_is_test_only matches
            # `#[cfg(any(test, feature = "test-support"))]`.
            if ch == '"' and newlines == 0 and text[i:j] == '"test-support"':
                out.append('"test-support"')
            else:
                out.append('""' + ("\n" * newlines))
            i = j
            continue
        # Char / byte literal (avoid confusing Rust lifetimes like &'a T)
        if ch == "'" or (ch == "b" and i + 1 < n and text[i + 1] == "'"):
            j = i + (2 if ch == "b" else 1)
            if j < n and text[j] == "\\":
                k = text.find("'", j + 2)
                if k != -1 and k - j <= 12:
                    out.append('""')
                    i = k + 1
                    continue
            elif j + 1 < n and text[j + 1] == "'" and text[j] != "\n":
                out.append('""')
                i = j + 2
                continue
        out.append(ch)
        i += 1
    return "".join(out)


def _split_ident_tokens(text: str) -> str:
    parts: list[str] = []
    for tok in _TOKEN_RE.findall(text):
        low = tok.lower()
        parts.append(low)
        spaced = _CAMEL_SPLIT_RE.sub(r"\1 \3 \2\4", tok).replace("_", " ")
        for piece in spaced.split():
            p_low = piece.lower()
            if len(p_low) >= 2 and p_low != low:
                parts.append(p_low)
    # Deduplicate preserving order while capping runaway doc dumps.
    seen: set[str] = set()
    out: list[str] = []
    for p in parts:
        if p not in seen:
            seen.add(p)
            out.append(p)
            if len(out) >= 2500:
                break
    return " ".join(out)


def parse_layer_rules(root: Path) -> dict[str, tuple[str, ...]]:
    guard_file = root / "src" / "architecture_guards" / "mod.rs"
    if not guard_file.is_file():
        return dict(DEFAULT_LAYER_RULES)
    try:
        text = guard_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return dict(DEFAULT_LAYER_RULES)
    start = text.find("const LAYER_RULES:")
    if start == -1:
        return dict(DEFAULT_LAYER_RULES)
    end = text.find("];", start)
    block = text[start:end] if end != -1 else text[start : start + 1500]
    rules: dict[str, tuple[str, ...]] = {}
    for match in _LAYER_RULE_ENTRY_RE.finditer(block):
        src_layer = match.group(1)
        targets = tuple(_LAYER_TARGET_RE.findall(match.group(2)))
        rules[src_layer] = targets
    return rules if rules else dict(DEFAULT_LAYER_RULES)


def _collect_deps(manifest: dict[str, Any]) -> set[str]:
    names: set[str] = set()
    for key in ("dependencies", "build-dependencies"):
        table = manifest.get(key)
        if isinstance(table, dict):
            names.update(table.keys())
    targets = manifest.get("target")
    if isinstance(targets, dict):
        for tdata in targets.values():
            if isinstance(tdata, dict):
                for key in ("dependencies", "build-dependencies"):
                    table = tdata.get(key)
                    if isinstance(table, dict):
                        names.update(table.keys())
    return names


def _manifest_rel_path(resolved_root: Path, mdir: Path, raw_path: str) -> str | None:
    try:
        return (mdir / raw_path).resolve().relative_to(resolved_root).as_posix()
    except (OSError, ValueError):
        return None


def load_workspace_graph(root: Path) -> WorkspaceGraph:
    resolved_root = root.resolve()
    root_manifest_path = root / "Cargo.toml"
    crates: dict[str, CrateInfo] = {}
    raw_deps: dict[str, set[str]] = {}
    explicit_files: dict[str, str] = {}
    manifest_dirs: list[Path] = [root]

    if root_manifest_path.is_file():
        try:
            root_data = tomllib.loads(root_manifest_path.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError):
            root_data = {}
        members = root_data.get("workspace", {}).get("members", [])
        if isinstance(members, list):
            for member in members:
                if isinstance(member, str):
                    p = root / member
                    if (p / "Cargo.toml").is_file():
                        manifest_dirs.append(p)
        for mdir in manifest_dirs:
            mpath = mdir / "Cargo.toml"
            try:
                data = tomllib.loads(mpath.read_text(encoding="utf-8"))
            except (OSError, tomllib.TOMLDecodeError):
                continue
            pkg_table = data.get("package", {})
            pkg = pkg_table.get("name") if isinstance(pkg_table, dict) else None
            if not isinstance(pkg, str) or not pkg:
                continue
            rel_dir = mdir.relative_to(root).as_posix() if mdir != root else "."
            raw_deps[pkg] = _collect_deps(data)
            crates[pkg] = CrateInfo(package=pkg, manifest_dir=rel_dir, deps=())

            lib_table = data.get("lib")
            if isinstance(lib_table, dict) and isinstance(lib_table.get("path"), str):
                rel_lib = _manifest_rel_path(resolved_root, mdir, lib_table["path"])
                if rel_lib:
                    explicit_files[rel_lib] = pkg
            bins = data.get("bin")
            if isinstance(bins, list):
                for entry in bins:
                    if isinstance(entry, dict) and isinstance(entry.get("path"), str):
                        rel_bin = _manifest_rel_path(resolved_root, mdir, entry["path"])
                        if rel_bin:
                            explicit_files[rel_bin] = pkg
            build_field = pkg_table.get("build") if isinstance(pkg_table, dict) else None
            if isinstance(build_field, str):
                rel_build = _manifest_rel_path(resolved_root, mdir, build_field)
                if rel_build:
                    explicit_files[rel_build] = pkg
            elif build_field is not False and (mdir / "build.rs").is_file():
                rel_build = _manifest_rel_path(resolved_root, mdir, "build.rs")
                if rel_build:
                    explicit_files[rel_build] = pkg

    group_crates: dict[str, group_tests.Crate] = {}
    if root_manifest_path.is_file():
        try:
            group_crates = group_tests.load(root)
        except (OSError, KeyError, tomllib.TOMLDecodeError):
            group_crates = {}

    # Resolve only workspace-internal production dependencies.
    ws_names = set(crates.keys())
    rev_map: dict[str, set[str]] = {p: set() for p in ws_names}
    resolved_crates: dict[str, CrateInfo] = {}
    for pkg, info in crates.items():
        deps = tuple(sorted(d for d in raw_deps.get(pkg, set()) if d in ws_names and d != pkg))
        resolved_crates[pkg] = CrateInfo(package=pkg, manifest_dir=info.manifest_dir, deps=deps)
        for d in deps:
            rev_map[d].add(pkg)

    dir_to_crate = tuple(
        sorted(
            ((info.manifest_dir, pkg) for pkg, info in resolved_crates.items()),
            key=lambda item: (-len(item[0]) if item[0] != "." else 0, item[0]),
        )
    )
    reverse_deps = {pkg: tuple(sorted(rdeps)) for pkg, rdeps in rev_map.items()}
    return WorkspaceGraph(
        root=root,
        crates=resolved_crates,
        reverse_deps=reverse_deps,
        dir_to_crate=dir_to_crate,
        layer_rules=parse_layer_rules(root),
        group_crates=group_crates,
        explicit_files=explicit_files,
    )


def _expand_use_targets(expr: str) -> list[str]:
    """Expand a Rust ``use`` body into compact searchable stems."""
    cleaned = _USE_LEAF_CLEAN_RE.sub(" ", expr.strip())
    if "{" not in cleaned:
        stem = cleaned.split(" as ", 1)[0].strip()
        return [stem] if stem else []
    prefix_part, _, rest = cleaned.partition("{")
    prefix = prefix_part.strip().rstrip(":")
    inner = rest.rsplit("}", 1)[0]
    out: list[str] = []
    for raw_item in inner.split(","):
        item = raw_item.strip().split(" as ", 1)[0].strip()
        if not item or item == "self" or item == "*":
            if prefix:
                out.append(prefix)
            continue
        if "{" in item or "}" in item:
            if prefix:
                out.append(prefix)
            continue
        if prefix:
            out.append(f"{prefix}::{item}")
        else:
            out.append(item)
    return out


def _normalize_sig(code: str, start: int) -> str:
    end = len(code)
    for stop in ("{", ";"):
        idx = code.find(stop, start)
        if idx != -1 and idx < end:
            end = idx
    # Keep header concise and ignore formatting whitespace.
    header = code[start:min(end, start + 320)]
    return " ".join(header.split())


def _line_offsets(text: str) -> list[int]:
    offsets = [0]
    pos = 0
    while True:
        nl = text.find("\n", pos)
        if nl == -1:
            break
        offsets.append(nl + 1)
        pos = nl + 1
    return offsets


def _line_of_offset(offsets: list[int], idx: int) -> int:
    lo, hi = 0, len(offsets) - 1
    while lo <= hi:
        mid = (lo + hi) // 2
        if offsets[mid] <= idx:
            lo = mid + 1
        else:
            hi = mid - 1
    return hi + 1


def _partition_inline_test_blocks(
    cleaned: str,
) -> tuple[str, str, list[tuple[int, int]]]:
    """Split prod/test code and return the 1-based line ranges of inline test mods."""
    prod_chunks: list[str] = []
    test_chunks: list[str] = []
    spans: list[tuple[int, int]] = []
    last_prod = 0
    pos = 0
    n = len(cleaned)
    while pos < n:
        m = code_stats._TEST_MOD_DECL_RE.search(cleaned, pos)
        if not m:
            break
        if not code_stats._cfg_is_test_only(m.group(1)):
            pos = m.end()
            continue
        prod_chunks.append(cleaned[last_prod : m.start()])
        if m.group(2) == ";":
            end = m.end()
        else:
            depth = 1
            idx = m.end()
            while idx < n and depth > 0:
                ch = cleaned[idx]
                if ch == "{":
                    depth += 1
                elif ch == "}":
                    depth -= 1
                idx += 1
            end = idx
        test_chunks.append(cleaned[m.start() : end])
        spans.append((m.start(), end))
        last_prod = pos = end
    if not test_chunks:
        return cleaned, "", []
    prod_chunks.append(cleaned[last_prod:])
    prod_code = "".join(prod_chunks)
    test_code = "\n".join(test_chunks)
    offsets = _line_offsets(cleaned)
    line_ranges = [
        (_line_of_offset(offsets, start), _line_of_offset(offsets, max(start, end - 1)))
        for start, end in spans
    ]
    return prod_code, test_code, line_ranges


def _line_in_ranges(line: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= line <= end for start, end in ranges)


def _block_digests(text: str, test_line_ranges: list[tuple[int, int]]) -> tuple[str, str]:
    test_lines: set[int] = set()
    for start, end in test_line_ranges:
        test_lines.update(range(start, end + 1))
    lines = text.split("\n")
    prod_text = "\n".join(
        ln for idx, ln in enumerate(lines, 1) if idx not in test_lines and ln.strip()
    )
    test_text = "\n".join(ln for idx, ln in enumerate(lines, 1) if idx in test_lines)
    return (
        hashlib.sha1(prod_text.encode("utf-8")).hexdigest(),
        hashlib.sha1(test_text.encode("utf-8")).hexdigest(),
    )


def _find_layer_violations(
    rel_path: str,
    prod_code: str,
    is_test: bool,
    layer_rules: dict[str, tuple[str, ...]],
) -> tuple[str, ...]:
    if is_test:
        return ()
    norm = rel_path.replace("\\", "/")
    parts = norm.split("/")
    if len(parts) < 3 or parts[0] != "src":
        return ()
    src_layer = parts[1]
    forbidden = layer_rules.get(src_layer)
    if not forbidden:
        return ()
    forbidden_set = set(forbidden)
    found: set[str] = set()
    for match in _RUST_PATH_REF_RE.finditer(prod_code):
        target = match.group(1)
        if target in forbidden_set:
            found.add(f"{src_layer}->{target}")
    return tuple(sorted(found))


def parse_rust_bytes(
    rel_path: str,
    data: bytes,
    graph: WorkspaceGraph,
    *,
    size: int | None = None,
    mtime_ns: int = 0,
    compute_digests: bool = False,
    build_fts: bool = True,
) -> ParsedFile:
    norm = rel_path.replace("\\", "/")
    text = data.replace(b"\r\n", b"\n").decode("utf-8", errors="replace")
    sha1 = hashlib.sha1(data).hexdigest()
    is_test = code_stats.is_pure_test_path(norm)
    crate_pkg = graph.crate_of(norm)
    subsystem = code_stats.subsystem_of(norm)

    cleaned = _strip_comments_and_strings(text)
    prod_digest = ""
    test_digest = ""
    if is_test:
        prod_code = ""
        test_code = cleaned
        test_line_ranges: list[tuple[int, int]] = []
        if compute_digests:
            prod_digest = hashlib.sha1(b"").hexdigest()
            test_digest = hashlib.sha1(text.encode("utf-8")).hexdigest()
    else:
        prod_code, test_code, test_line_ranges = _partition_inline_test_blocks(cleaned)
        if compute_digests:
            prod_digest, test_digest = _block_digests(text, test_line_ranges)

    prod_sloc = sum(1 for ln in prod_code.splitlines() if ln.strip()) if prod_code else 0
    test_sloc = sum(1 for ln in test_code.splitlines() if ln.strip()) if test_code else 0
    unsafe_blocks = len(code_stats._UNSAFE_RE.findall(prod_code)) if prod_code else 0
    prod_unwraps = len(code_stats._UNWRAP_RE.findall(prod_code)) if prod_code else 0
    prod_clones = len(code_stats._CLONE_RE.findall(prod_code)) if prod_code else 0

    offsets = _line_offsets(text)
    clean_offsets = _line_offsets(cleaned)

    symbols: list[SymbolEntry] = []
    symbol_lines: list[tuple[int, str]] = []
    for match in _PUB_ITEM_RE.finditer(cleaned):
        line = _line_of_offset(clean_offsets, match.start())
        if test_line_ranges and _line_in_ranges(line, test_line_ranges):
            continue
        vis, kind, name = match.group(1), match.group(2), match.group(3)
        sig = _normalize_sig(cleaned, match.start())
        sig_hash = hashlib.sha1(sig.encode("utf-8")).hexdigest()[:12]
        symbols.append(SymbolEntry(name=name, kind=kind, vis=vis, line=line, sig=sig, sig_hash=sig_hash))
        symbol_lines.append((line, name))

    uses_set: set[str] = set()
    for match in _USE_RE.finditer(cleaned):
        if test_line_ranges:
            line = _line_of_offset(clean_offsets, match.start())
            if _line_in_ranges(line, test_line_ranges):
                continue
        for target in _expand_use_targets(match.group(1)):
            uses_set.add(target)

    vas: list[VaRef] = []
    if "0x00" in text or "0X00" in text:
        sym_idx = 0
        for match in _VA_RE.finditer(text):
            line = _line_of_offset(offsets, match.start())
            if test_line_ranges and _line_in_ranges(line, test_line_ranges):
                continue
            va_norm = "0x" + match.group(1)[2:].upper()
            while sym_idx + 1 < len(symbol_lines) and symbol_lines[sym_idx + 1][0] <= line:
                sym_idx += 1
            if symbol_lines and symbol_lines[sym_idx][0] <= line:
                item_name = symbol_lines[sym_idx][1]
            elif symbol_lines and symbol_lines[sym_idx][0] - line <= 8:
                item_name = symbol_lines[sym_idx][1]
            else:
                item_name = ""
            # Prefer an immediately following symbol when the VA appears in its doc comment.
            if sym_idx + 1 < len(symbol_lines):
                nxt_line, nxt_name = symbol_lines[sym_idx + 1]
                line_start = offsets[line - 1]
                if text[line_start:].lstrip().startswith("///") and nxt_line - line <= 8:
                    item_name = nxt_name
            vas.append(VaRef(va=va_norm, line=line, item_name=item_name))

    sim_scale_lines: list[int] = []
    if "sim-scale" in text.lower():
        for match in _SIM_SCALE_RE.finditer(text):
            line = _line_of_offset(offsets, match.start())
            if test_line_ranges and _line_in_ranges(line, test_line_ranges):
                continue
            sim_scale_lines.append(line)

    layer_violations = _find_layer_violations(norm, prod_code, is_test, graph.layer_rules)

    if build_fts:
        doc_chunks: list[str] = []
        for match in _DOC_LINE_RE.finditer(text):
            if test_line_ranges:
                line = _line_of_offset(offsets, match.start())
                if _line_in_ranges(line, test_line_ranges):
                    continue
            doc_chunks.append(match.group(1))
        fts_source = " ".join([
            norm.replace("/", " ").replace(".", " "),
            crate_pkg,
            subsystem,
            " ".join(s.name for s in symbols),
            " ".join(v.va for v in vas),
            " ".join(doc_chunks[:120]),
        ])
        fts_tokens = _split_ident_tokens(fts_source)
    else:
        fts_tokens = ""

    return ParsedFile(
        rel_path=norm,
        size=len(data) if size is None else size,
        mtime_ns=mtime_ns,
        sha1=sha1,
        crate_pkg=crate_pkg,
        subsystem=subsystem,
        is_test=is_test,
        prod_sloc=prod_sloc,
        test_sloc=test_sloc,
        unsafe_blocks=unsafe_blocks,
        prod_unwraps=prod_unwraps,
        prod_clones=prod_clones,
        symbols=tuple(symbols),
        uses=tuple(sorted(uses_set)),
        vas=tuple(vas),
        sim_scale_lines=tuple(sim_scale_lines),
        layer_violations=layer_violations,
        fts_tokens=fts_tokens,
        prod_digest=prod_digest,
        test_digest=test_digest,
    )


def discover_rust_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for base in SOURCE_ROOTS:
        base_dir = root / base
        if not base_dir.is_dir():
            continue
        for p in base_dir.rglob("*.rs"):
            if "target" in p.parts:
                continue
            if p.is_file():
                files.append(p)
    files.sort()
    return files


def default_cache_path(root: Path) -> Path | None:
    proc = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--git-dir"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    git_dir = Path(proc.stdout.strip())
    if not git_dir.is_absolute():
        git_dir = (root / git_dir).resolve()
    if not git_dir.is_dir():
        return None
    return git_dir / "vera-index.sqlite"


def _init_db(con: sqlite3.Connection) -> None:
    con.executescript(
        """
        CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS files (
            rel_path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            mtime_ns INTEGER NOT NULL,
            sha1 TEXT NOT NULL,
            crate_pkg TEXT NOT NULL,
            subsystem TEXT NOT NULL,
            is_test INTEGER NOT NULL,
            prod_sloc INTEGER NOT NULL,
            test_sloc INTEGER NOT NULL,
            unsafe_blocks INTEGER NOT NULL,
            prod_unwraps INTEGER NOT NULL,
            prod_clones INTEGER NOT NULL,
            sim_scale_json TEXT NOT NULL,
            layer_violations_json TEXT NOT NULL,
            uses_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS symbols (
            rel_path TEXT NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            vis TEXT NOT NULL,
            line INTEGER NOT NULL,
            sig TEXT NOT NULL,
            sig_hash TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(name);
        CREATE INDEX IF NOT EXISTS idx_symbols_path ON symbols(rel_path);
        CREATE TABLE IF NOT EXISTS vas (
            va TEXT NOT NULL,
            rel_path TEXT NOT NULL,
            line INTEGER NOT NULL,
            item_name TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_vas_va ON vas(va);
        CREATE INDEX IF NOT EXISTS idx_vas_path ON vas(rel_path);
        CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
            rel_path UNINDEXED,
            crate_pkg UNINDEXED,
            subsystem UNINDEXED,
            is_test UNINDEXED,
            tokens
        );
        """
    )
    row = con.execute("SELECT value FROM meta WHERE key = 'schema_version'").fetchone()
    if row is None or row[0] != str(SCHEMA_VERSION):
        con.executescript(
            """
            DELETE FROM files;
            DELETE FROM symbols;
            DELETE FROM vas;
            DELETE FROM docs_fts;
            """
        )
        con.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('schema_version', ?)",
            (str(SCHEMA_VERSION),),
        )
        con.commit()


def _upsert_parsed_file(
    con: sqlite3.Connection,
    pf: ParsedFile,
    *,
    build_fts: bool = True,
) -> None:
    con.execute("DELETE FROM symbols WHERE rel_path = ?", (pf.rel_path,))
    con.execute("DELETE FROM vas WHERE rel_path = ?", (pf.rel_path,))
    if build_fts:
        con.execute("DELETE FROM docs_fts WHERE rel_path = ?", (pf.rel_path,))
    con.execute(
        """
        INSERT OR REPLACE INTO files (
            rel_path, size, mtime_ns, sha1, crate_pkg, subsystem, is_test,
            prod_sloc, test_sloc, unsafe_blocks, prod_unwraps, prod_clones,
            sim_scale_json, layer_violations_json, uses_json
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (
            pf.rel_path,
            pf.size,
            pf.mtime_ns,
            pf.sha1,
            pf.crate_pkg,
            pf.subsystem,
            1 if pf.is_test else 0,
            pf.prod_sloc,
            pf.test_sloc,
            pf.unsafe_blocks,
            pf.prod_unwraps,
            pf.prod_clones,
            json.dumps(list(pf.sim_scale_lines)),
            json.dumps(list(pf.layer_violations)),
            json.dumps(list(pf.uses)),
        ),
    )
    if pf.symbols:
        con.executemany(
            "INSERT INTO symbols(rel_path, name, kind, vis, line, sig, sig_hash) VALUES (?, ?, ?, ?, ?, ?, ?)",
            [(pf.rel_path, s.name, s.kind, s.vis, s.line, s.sig, s.sig_hash) for s in pf.symbols],
        )
    if pf.vas:
        con.executemany(
            "INSERT INTO vas(va, rel_path, line, item_name) VALUES (?, ?, ?, ?)",
            [(v.va, pf.rel_path, v.line, v.item_name) for v in pf.vas],
        )
    if build_fts:
        con.execute(
            "INSERT INTO docs_fts(rel_path, crate_pkg, subsystem, is_test, tokens) VALUES (?, ?, ?, ?, ?)",
            (pf.rel_path, pf.crate_pkg, pf.subsystem, "1" if pf.is_test else "0", pf.fts_tokens),
        )


def open_and_sync_index(
    root: Path,
    graph: WorkspaceGraph,
    *,
    use_cache: bool = True,
    build_fts: bool = True,
) -> tuple[sqlite3.Connection, int]:
    """Open SQLite index (persistent under git dir or in-memory) and sync diffs."""
    db_path: str | Path = ":memory:"
    if use_cache:
        cache = default_cache_path(root)
        if cache is not None:
            db_path = cache
    # Always populate FTS5 in persistent caches so subsequent `search` queries work.
    effective_fts = True if use_cache else build_fts
    con = sqlite3.connect(str(db_path))
    con.row_factory = sqlite3.Row
    _init_db(con)

    existing: dict[str, tuple[int, int]] = {}
    for row in con.execute("SELECT rel_path, size, mtime_ns FROM files"):
        existing[row["rel_path"]] = (row["size"], row["mtime_ns"])

    disk_files = discover_rust_files(root)
    seen: set[str] = set()
    updated = 0
    for path in disk_files:
        rel = path.relative_to(root).as_posix()
        seen.add(rel)
        try:
            st = path.stat()
        except OSError:
            continue
        prev = existing.get(rel)
        if prev is not None and prev[0] == st.st_size and prev[1] == st.st_mtime_ns:
            continue
        try:
            data = path.read_bytes()
        except OSError:
            continue
        pf = parse_rust_bytes(
            rel,
            data,
            graph,
            size=st.st_size,
            mtime_ns=st.st_mtime_ns,
            build_fts=effective_fts,
        )
        _upsert_parsed_file(con, pf, build_fts=effective_fts)
        updated += 1

    removed = set(existing.keys()) - seen
    for rel in removed:
        con.execute("DELETE FROM files WHERE rel_path = ?", (rel,))
        con.execute("DELETE FROM symbols WHERE rel_path = ?", (rel,))
        con.execute("DELETE FROM vas WHERE rel_path = ?", (rel,))
        con.execute("DELETE FROM docs_fts WHERE rel_path = ?", (rel,))
        updated += 1

    if updated:
        con.commit()
    return con, updated


GENERIC_LEAF_STEMS = frozenset({
    "common",
    "config",
    "constants",
    "consts",
    "context",
    "data",
    "error",
    "errors",
    "event",
    "events",
    "helpers",
    "index",
    "info",
    "item",
    "items",
    "model",
    "models",
    "options",
    "params",
    "prelude",
    "result",
    "state",
    "test",
    "tests",
    "types",
    "util",
    "utils",
})


def _file_stem_tokens(rel_path: str) -> tuple[str, ...]:
    norm = rel_path.replace("\\", "/")
    no_ext = norm.removesuffix(".rs")
    if no_ext.endswith("/mod"):
        no_ext = no_ext[:-4]
    parts = [p for p in no_ext.split("/") if p]
    if parts and parts[0] == "src":
        parts = parts[1:]
    if not parts:
        return ()
    stems = ["::".join(parts)]
    if len(parts) >= 2:
        stems.append("::".join(parts[-2:]))
    if parts[-1] not in GENERIC_LEAF_STEMS:
        stems.append(parts[-1])
    return tuple(dict.fromkeys(stems))


def find_reverse_importers(con: sqlite3.Connection, target_paths: list[str]) -> list[str]:
    target_set = {p.replace("\\", "/") for p in target_paths}
    needles: set[str] = set()
    for p in target_set:
        for stem in _file_stem_tokens(p):
            if len(stem) >= 4:
                needles.add(stem)
    if not needles:
        return []
    importers: set[str] = set()
    for row in con.execute("SELECT rel_path, uses_json FROM files"):
        rel = row["rel_path"]
        if rel in target_set:
            continue
        uses = json.loads(row["uses_json"])
        for u in uses:
            for needle in needles:
                if (
                    u == needle
                    or u.startswith(needle + "::")
                    or u.endswith("::" + needle)
                    or ("::" + needle + "::") in u
                ):
                    importers.add(rel)
                    break
            else:
                continue
            break
    return sorted(importers)


def _fts_query_escape(raw: str) -> str:
    # Preserve explicit OR/AND/NOT operators; quote everything else safely.
    out: list[str] = []
    for tok in raw.split():
        if tok in ("OR", "AND", "NOT"):
            out.append(tok)
            continue
        clean = _split_ident_tokens(tok)
        for part in clean.split():
            out.append(f'"{part}"*')
    return " ".join(out)


# Keep the general path rules aligned with the repository review guard.
_GUARDED_PATH = re.compile(
    r'(?i)(^|/)(AGENTS(\.override)?|CLAUDE(\.local)?)\.md$|^\.(agents|claude|codex|github|cargo|vscode)/'
    r'|(^|/)build\.rs$|(^|/)Cargo\.(toml|lock)$|^rust-toolchain|^\.git(attributes|modules|ignore)$'
    r'|^tools/(cargo_run|prepare_checkout|run_tests|skill_sync)\.py$|\.(sh|ps1|bat|cmd)$'
    r'|(^|/)gradlew$|\.gradle(\.kts)?$|(^|/)gradle(-wrapper)?\.(properties|jar)$')

def _is_protected_path(rel_path: str) -> bool:
    norm = rel_path.replace("\\", "/")
    return (
        norm in PROTECTED_EXACT
        or norm.startswith(PROTECTED_PREFIXES)
        or bool(_GUARDED_PATH.search(norm))
    )


def _git_merge_base(root: Path, base: str, head: str) -> str:
    """Resolve three-dot merge-base so branch diffs ignore newer commits on base."""
    if not base or not head or head == "WORKTREE":
        return base
    mb = subprocess.run(
        ["git", "-C", str(root), "merge-base", base, head],
        capture_output=True,
        text=True,
        check=False,
    )
    if mb.returncode != 0:
        return base
    mb_sha = mb.stdout.strip()
    if not mb_sha:
        return base
    head_rev = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--verify", f"{head}^{{commit}}"],
        capture_output=True,
        text=True,
        check=False,
    )
    if head_rev.returncode == 0 and head_rev.stdout.strip() == mb_sha:
        return base
    return mb_sha


def _git_show_bytes(root: Path, ref: str, rel_path: str) -> bytes | None:
    proc = subprocess.run(
        ["git", "-C", str(root), "show", f"{ref}:{rel_path}"],
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    return proc.stdout


def _git_diff_hunks(root: Path, base: str, head: str, rel_path: str) -> list[tuple[int, int]]:
    """Return (old_start, old_end_exclusive) ranges modified in ``base..head``."""
    diff_args = [base] if head == "WORKTREE" else [base, head]
    proc = subprocess.run(
        ["git", "-C", str(root), "diff", "-U0", *diff_args, "--", rel_path],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return []
    ranges: list[tuple[int, int]] = []
    for line in proc.stdout.splitlines():
        m = _HUNK_RE.match(line)
        if not m:
            continue
        old_start = int(m.group(1))
        old_count = int(m.group(2)) if m.group(2) is not None else 1
        ranges.append((old_start, old_start + max(old_count, 1)))
    return ranges


@dataclass
class Assessment:
    base_ref: str
    head_ref: str
    tier: str
    score: int
    files_touched: int
    prod_files: int
    test_files: int
    prod_sloc_delta: int
    test_sloc_delta: int
    touched_crates: list[str]
    downstream_crates: list[str]
    touched_subsystems: list[str]
    pub_added: list[dict[str, Any]]
    pub_removed: list[dict[str, Any]]
    pub_changed: list[dict[str, Any]]
    direct_importers: list[str]
    unsafe_delta: int
    unwrap_delta: int
    clone_delta: int
    monoliths_touched: list[dict[str, Any]]
    alerts: list[dict[str, str]]
    top_targets: list[dict[str, Any]]
    protected_paths: list[str]
    clean_checks: list[str]

    def to_dict(self) -> dict[str, Any]:
        return {
            "base_ref": self.base_ref,
            "head_ref": self.head_ref,
            "tier": self.tier,
            "score": self.score,
            "files_touched": self.files_touched,
            "prod_files": self.prod_files,
            "test_files": self.test_files,
            "prod_sloc_delta": self.prod_sloc_delta,
            "test_sloc_delta": self.test_sloc_delta,
            "touched_crates": self.touched_crates,
            "downstream_crates": self.downstream_crates,
            "touched_subsystems": self.touched_subsystems,
            "pub_added": self.pub_added,
            "pub_removed": self.pub_removed,
            "pub_changed": self.pub_changed,
            "direct_importers": self.direct_importers,
            "unsafe_delta": self.unsafe_delta,
            "unwrap_delta": self.unwrap_delta,
            "clone_delta": self.clone_delta,
            "monoliths_touched": self.monoliths_touched,
            "alerts": self.alerts,
            "top_targets": self.top_targets,
            "protected_paths": self.protected_paths,
            "clean_checks": self.clean_checks,
        }


def _score_to_tier(score: int, has_layer_violation: bool) -> str:
    if has_layer_violation or score >= 85:
        return "CRITICAL"
    if score >= 50:
        return "HIGH"
    if score >= 20:
        return "MEDIUM"
    if score >= 5:
        return "LOW"
    return "TRIVIAL"


def _index_symbols(symbols: tuple[SymbolEntry, ...]) -> dict[tuple[str, str, int], SymbolEntry]:
    """Key symbols by (kind, name, occurrence) so duplicate impl methods don't collide."""
    counts: dict[tuple[str, str], int] = {}
    indexed: dict[tuple[str, str, int], SymbolEntry] = {}
    for sym in symbols:
        base = (sym.kind, sym.name)
        ordinal = counts.get(base, 0)
        counts[base] = ordinal + 1
        indexed[(sym.kind, sym.name, ordinal)] = sym
    return indexed


def assess_changes(
    root: Path,
    changed_paths: list[str],
    base_ref: str,
    head_ref: str,
    *,
    use_cache: bool = True,
    head_from_git: bool = False,
) -> Assessment:
    norm_paths = sorted({p.replace("\\", "/") for p in changed_paths if p.strip()})
    protected = [p for p in norm_paths if _is_protected_path(p)]
    rust_paths = [p for p in norm_paths if p.endswith(".rs")]

    graph = load_workspace_graph(root)
    con: sqlite3.Connection | None = None
    if rust_paths:
        con, _ = open_and_sync_index(root, graph, use_cache=use_cache, build_fts=False)
    try:
        diff_base = _git_merge_base(root, base_ref, head_ref) if head_from_git else base_ref

        touched_crates: set[str] = set()
        prod_crates: set[str] = set()
        prod_paths: list[str] = []
        touched_subsystems: set[str] = set()
        prod_files = 0
        test_files = 0
        prod_sloc_delta = 0
        test_sloc_delta = 0
        unsafe_delta = 0
        unwrap_delta = 0
        clone_delta = 0
        pub_added: list[dict[str, Any]] = []
        pub_removed: list[dict[str, Any]] = []
        pub_changed: list[dict[str, Any]] = []
        monoliths_touched: list[dict[str, Any]] = []
        alerts: list[dict[str, str]] = []
        file_scores: dict[str, tuple[int, list[str], list[str]]] = {}
        has_layer_violation = False
        untested_core_prod = False
        sim_or_rules_prod_edited = False
        any_test_change = False

        parsed_pairs: list[tuple[str, ParsedFile | None, ParsedFile | None]] = []
        for rel in rust_paths:
            base_bytes = _git_show_bytes(root, diff_base, rel) if diff_base else None
            if head_from_git:
                head_bytes = _git_show_bytes(root, head_ref, rel)
            else:
                fp = root / rel
                head_bytes = fp.read_bytes() if fp.is_file() else None

            base_pf = (
                parse_rust_bytes(rel, base_bytes, graph, compute_digests=True, build_fts=False)
                if base_bytes is not None
                else None
            )
            head_pf = (
                parse_rust_bytes(rel, head_bytes, graph, compute_digests=True, build_fts=False)
                if head_bytes is not None
                else None
            )
            parsed_pairs.append((rel, base_pf, head_pf))

        # Existing VA ownership across production files, overlaid with head_pf
        # for changed files so moves/replays reflect head_ref accurately.
        va_owners: dict[str, list[tuple[str, int, str]]] = {}
        if con is not None:
            changed_rust_set = set(rust_paths)
            for row in con.execute(
                "SELECT v.va, v.rel_path, v.line, v.item_name FROM vas v "
                "JOIN files f ON f.rel_path = v.rel_path WHERE f.is_test = 0"
            ):
                if head_from_git and row["rel_path"] in changed_rust_set:
                    continue
                va_owners.setdefault(row["va"], []).append((row["rel_path"], row["line"], row["item_name"]))
            if head_from_git:
                for rel, _, head_pf in parsed_pairs:
                    if head_pf and not head_pf.is_test:
                        for v in head_pf.vas:
                            va_owners.setdefault(v.va, []).append((rel, v.line, v.item_name))

        for rel, base_pf, head_pf in parsed_pairs:
            ref_pf = head_pf or base_pf
            if ref_pf is None:
                continue

            touched_crates.add(ref_pf.crate_pkg)
            touched_subsystems.add(ref_pf.subsystem)

            reasons: list[str] = []
            anchors: list[str] = []
            fscore = 0

            if base_pf is not None and head_pf is not None:
                if base_pf.test_digest != head_pf.test_digest:
                    any_test_change = True
            if ref_pf.is_test:
                test_files += 1
                any_test_change = True
            elif (
                base_pf is not None
                and head_pf is not None
                and base_pf.prod_digest == head_pf.prod_digest
                and base_pf.test_digest != head_pf.test_digest
            ):
                # Only an inline #[cfg(test)] block changed in a production file.
                test_files += 1
                any_test_change = True
            else:
                prod_files += 1
                prod_crates.add(ref_pf.crate_pkg)
                prod_paths.append(rel)
                if rel.startswith(("src/sim/", "src/rules/")):
                    sim_or_rules_prod_edited = True

            b_prod = base_pf.prod_sloc if base_pf else 0
            h_prod = head_pf.prod_sloc if head_pf else 0
            b_test = base_pf.test_sloc if base_pf else 0
            h_test = head_pf.test_sloc if head_pf else 0
            prod_sloc_delta += h_prod - b_prod
            test_sloc_delta += h_test - b_test
            if h_test > b_test:
                any_test_change = True

            d_unsafe = (head_pf.unsafe_blocks if head_pf else 0) - (base_pf.unsafe_blocks if base_pf else 0)
            d_unwrap = (head_pf.prod_unwraps if head_pf else 0) - (base_pf.prod_unwraps if base_pf else 0)
            d_clone = (head_pf.prod_clones if head_pf else 0) - (base_pf.prod_clones if base_pf else 0)
            unsafe_delta += d_unsafe
            unwrap_delta += d_unwrap
            clone_delta += d_clone

            if d_unsafe > 0:
                fscore += 12 * d_unsafe
                reasons.append(f"+{d_unsafe} prod unsafe")
                alerts.append({
                    "kind": "unsafe",
                    "severity": "high",
                    "file": rel,
                    "message": f"Added {d_unsafe} production `unsafe` block(s) in `{rel}`.",
                })
            if d_unwrap > 0:
                fscore += 3 * min(d_unwrap, 5)
                reasons.append(f"+{d_unwrap} prod unwrap/expect")

            if head_pf and not head_pf.is_test and head_pf.prod_sloc >= MONOLITH_PROD_SLOC:
                monoliths_touched.append({"file": rel, "prod_sloc": head_pf.prod_sloc})
                fscore += 4
                reasons.append(f"monolith ({head_pf.prod_sloc} prod SLOC)")

            # Public API diff (production files only; inline #[cfg(test)] already excluded)
            if not ref_pf.is_test:
                base_syms = _index_symbols(base_pf.symbols if base_pf else ())
                head_syms = _index_symbols(head_pf.symbols if head_pf else ())
                for key, sym in sorted(head_syms.items()):
                    if key not in base_syms:
                        pub_added.append({"file": rel, "crate": ref_pf.crate_pkg, "kind": sym.kind, "name": sym.name, "line": sym.line})
                        fscore += 3
                    elif base_syms[key].sig_hash != sym.sig_hash:
                        pub_changed.append({
                            "file": rel,
                            "crate": ref_pf.crate_pkg,
                            "kind": sym.kind,
                            "name": sym.name,
                            "line": sym.line,
                            "before": base_syms[key].sig,
                            "after": sym.sig,
                        })
                        fscore += 10
                        anchors.append(f"`pub {sym.kind} {sym.name}`")
                        reasons.append(f"pub signature changed: `{sym.name}`")
                for key, sym in sorted(base_syms.items()):
                    if key not in head_syms:
                        pub_removed.append({"file": rel, "crate": ref_pf.crate_pkg, "kind": sym.kind, "name": sym.name, "line": sym.line})
                        fscore += 12
                        anchors.append(f"removed `pub {sym.kind} {sym.name}`")
                        reasons.append(f"pub removed: `{sym.name}`")

            # Static LAYER_RULES check (only newly introduced violations)
            if head_pf:
                old_viol = set(base_pf.layer_violations if base_pf else ())
                new_viol = [v for v in head_pf.layer_violations if v not in old_viol]
                if new_viol:
                    has_layer_violation = True
                    fscore += 40
                    reasons.append(f"LAYER_RULES violation: {', '.join(new_viol)}")
                    alerts.append({
                        "kind": "layer-rule",
                        "severity": "critical",
                        "file": rel,
                        "message": f"New `LAYER_RULES` violation(s) in `{rel}`: {', '.join(f'`{v}`' for v in new_viol)}.",
                    })

            # sim-scale deviation marker checks
            if base_pf and base_pf.sim_scale_lines and not ref_pf.is_test:
                removed_marker = len(head_pf.sim_scale_lines if head_pf else ()) < len(base_pf.sim_scale_lines)
                hunks = _git_diff_hunks(root, diff_base, head_ref, rel) if diff_base else []
                touched_lines = [
                    ln for ln in base_pf.sim_scale_lines
                    if any(start - 2 <= ln <= end + 2 for start, end in hunks)
                ]
                if removed_marker or touched_lines:
                    fscore += 15
                    anchors.append("`sim-scale deviation`")
                    reasons.append("touches `sim-scale deviation`")
                    kind_txt = "removed" if removed_marker else "touched"
                    line_txt = f"L{touched_lines[0]}" if touched_lines else f"L{base_pf.sim_scale_lines[0]}"
                    alerts.append({
                        "kind": "sim-scale",
                        "severity": "high",
                        "file": rel,
                        "message": (
                            f"`sim-scale deviation` {kind_txt} in `{rel}:{line_txt}` — "
                            "confirm 20k-unit / 30-house perf is preserved or attach `--release` `sim-bench` numbers."
                        ),
                    })

            # Competing gamemd.exe VA owner check (zero-ML duplicate-port detector)
            if head_pf and not head_pf.is_test:
                base_va_set = {v.va for v in (base_pf.vas if base_pf else ())}
                new_vas = sorted({v.va for v in head_pf.vas if v.va not in base_va_set})
                reported_vas = 0
                for va in new_vas:
                    others = [o for o in va_owners.get(va, []) if o[0] != rel]
                    if others:
                        other_files = sorted({o[0] for o in others})[:3]
                        fscore += 12
                        anchors.append(va)
                        reasons.append(f"competing VA {va}")
                        alerts.append({
                            "kind": "competing-va",
                            "severity": "high",
                            "file": rel,
                            "message": (
                                f"VA `{va}` added in `{rel}` is already cited in "
                                f"{', '.join(f'`{of}`' for of in other_files)} — verify no second port or competing owner."
                            ),
                        })
                        reported_vas += 1
                        if reported_vas >= 3:
                            break

            if fscore > 0 or abs(h_prod - b_prod) > 0:
                size_score = min(10, abs(h_prod - b_prod) // 50)
                file_scores[rel] = (fscore + size_score, reasons, anchors)

        if sim_or_rules_prod_edited and not any_test_change:
            untested_core_prod = True
            alerts.append({
                "kind": "missing-tests",
                "severity": "medium",
                "file": "",
                "message": "Production edits under `src/sim/` or `src/rules/` with no test file or inline test additions.",
            })

        if protected:
            alerts.append({
                "kind": "protected-path",
                "severity": "high",
                "file": protected[0],
                "message": f"Touches {len(protected)} protected/bridge/ABI/fixture path(s): {', '.join(f'`{p}`' for p in protected[:4])}.",
            })

        downstream = graph.transitive_downstream(prod_crates)
        direct_importers = (
            find_reverse_importers(con, prod_paths)
            if con is not None and prod_paths
            else []
        )

        # Transparent additive score
        score = 0
        if prod_files > 0:
            score += min(12, prod_files * 2)
        score += min(10, abs(prod_sloc_delta) // 80)
        if prod_crates & CORE_CRATES and prod_files > 0:
            score += 8
        if pub_changed or pub_removed:
            score += min(20, len(pub_changed) * 6 + len(pub_removed) * 8)
            score += min(16, len(downstream))
        elif prod_files > 0:
            score += min(6, len(downstream) // 3)
        if prod_files > 0:
            score += min(10, len(direct_importers) // 3)
        if protected:
            score += 18
        if unsafe_delta > 0:
            score += min(20, unsafe_delta * 10)
        if unwrap_delta > 0:
            score += min(8, unwrap_delta * 2)
        if untested_core_prod:
            score += 10
        competing_count = sum(1 for a in alerts if a["kind"] == "competing-va")
        sim_scale_count = sum(1 for a in alerts if a["kind"] == "sim-scale")
        score += min(20, competing_count * 10)
        score += min(20, sim_scale_count * 15)
        if has_layer_violation:
            score += 40

        tier = _score_to_tier(score, has_layer_violation)

        clean_checks: list[str] = []
        if not has_layer_violation:
            clean_checks.append("0 `LAYER_RULES` violations")
        if not protected:
            clean_checks.append("No matching protected paths detected")
        if not sim_scale_count:
            clean_checks.append("0 `sim-scale deviation` touches")
        if not competing_count:
            clean_checks.append("0 competing VA owners")
        if not untested_core_prod:
            clean_checks.append("0 untested sim/rules edits")

        ranked = sorted(file_scores.items(), key=lambda kv: (-kv[1][0], kv[0]))[:5]
        top_targets = [
            {
                "file": rel,
                "score": val[0],
                "reasons": val[1] if val[1] else ["prod SLOC change"],
                "anchors": val[2][:3],
            }
            for rel, val in ranked
        ]

        return Assessment(
            base_ref=base_ref,
            head_ref=head_ref,
            tier=tier,
            score=score,
            files_touched=len(norm_paths),
            prod_files=prod_files,
            test_files=test_files,
            prod_sloc_delta=prod_sloc_delta,
            test_sloc_delta=test_sloc_delta,
            touched_crates=sorted(touched_crates),
            downstream_crates=downstream,
            touched_subsystems=sorted(touched_subsystems),
            pub_added=pub_added,
            pub_removed=pub_removed,
            pub_changed=pub_changed,
            direct_importers=direct_importers,
            unsafe_delta=unsafe_delta,
            unwrap_delta=unwrap_delta,
            clone_delta=clone_delta,
            monoliths_touched=monoliths_touched,
            alerts=alerts,
            top_targets=top_targets,
            protected_paths=protected,
            clean_checks=clean_checks,
        )
    finally:
        if con is not None:
            con.close()


def format_assessment_markdown(a: Assessment, *, packet: bool = False) -> str:
    if a.tier in ("TRIVIAL", "LOW") and not a.alerts and not packet:
        crates = ", ".join(f"`{c}`" for c in a.touched_crates) or "none"
        return (
            f"### VERA20k Blast Radius & Canon Drift — **{a.tier}** (score: {a.score})\n\n"
            f"**{a.files_touched} file(s)** (`{a.prod_files}` prod, `{a.test_files}` test · "
            f"`{a.prod_sloc_delta:+d}` prod SLOC) · **crate(s):** {crates} · "
            f"**{len(a.pub_changed) + len(a.pub_removed)} `pub` break(s)** · **0 canon-drift alerts**\n"
            f"*Advisory only. Review the full diff and required checks.*\n"
        )

    lines = [
        f"### VERA20k Blast Radius & Canon Drift — **{a.tier}** (score: {a.score})",
        "",
        "| Metric | Value |",
        "| --- | --- |",
        f"| **Files touched** | {a.files_touched} (`{a.prod_files}` prod, `{a.test_files}` test) |",
        f"| **SLOC delta** | `{a.prod_sloc_delta:+d}` prod · `{a.test_sloc_delta:+d}` test |",
        f"| **Touched crates ({len(a.touched_crates)})** | " + (", ".join(f"`{c}`" for c in a.touched_crates[:8]) or "none") + " |",
        f"| **Transitive downstream crates** | **{len(a.downstream_crates)}** |",
        f"| **Subsystems ({len(a.touched_subsystems)})** | " + (", ".join(f"`{s}`" for s in a.touched_subsystems[:8]) or "none") + " |",
        f"| **Public API churn** | `{len(a.pub_changed)}` changed · `{len(a.pub_added)}` added · `{len(a.pub_removed)}` removed |",
        f"| **Direct reverse-importers** | **{len(a.direct_importers)} file(s)** |",
        f"| **Prod hygiene delta** | `unsafe`: `{a.unsafe_delta:+d}` · `unwrap/expect`: `{a.unwrap_delta:+d}` · `clone`: `{a.clone_delta:+d}` · monoliths: `{len(a.monoliths_touched)}` |",
        "",
    ]

    if a.alerts:
        lines.append(f"#### Canon-Drift Alerts ({len(a.alerts)})")
        for alert in a.alerts:
            lines.append(f"- **[{alert['kind']}]** {alert['message']}")
        lines.append("")

    if a.clean_checks:
        lines.append(f"*(Clean checks: {' · '.join(a.clean_checks)})*")
        lines.append("")

    if a.top_targets:
        lines.append("#### Top Review Targets")
        lines.append("| # | File | Why Inspect First | Anchors |")
        lines.append("| --- | --- | --- | --- |")
        for idx, t in enumerate(a.top_targets, start=1):
            why = "; ".join(t["reasons"][:3])
            anc = " · ".join(t["anchors"]) or "—"
            lines.append(f"| {idx} | `{t['file']}` | {why} | {anc} |")
        lines.append("")

    if not packet and (a.pub_changed or a.pub_removed or a.downstream_crates):
        lines.append("<details>")
        lines.append("<summary>Public API diff & downstream fan-out</summary>")
        lines.append("")
        api_diff = a.pub_changed + a.pub_removed
        for item in api_diff[:20]:
            label = "removed" if item in a.pub_removed else "changed"
            lines.append(f"- **{label}** `{item['crate']}`: `pub {item['kind']} {item['name']}` (`{item['file']}:{item['line']}`)")
        if len(api_diff) > 20:
            lines.append(f"- *(+{len(api_diff) - 20} more API changes)*")
        if a.downstream_crates:
            shown_downstream = a.downstream_crates[:20]
            more_downstream = len(a.downstream_crates) - len(shown_downstream)
            more_note = f" (+{more_downstream} more)" if more_downstream > 0 else ""
            lines.append(
                f"- **Downstream crates:** {', '.join(f'`{c}`' for c in shown_downstream)}{more_note}"
            )
        lines.append("")
        lines.append("</details>")
        lines.append("")

    return "\n".join(lines)


def _cmd_map(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, updated = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        crate_rows: dict[str, dict[str, Any]] = {}
        sub_rows: dict[str, dict[str, Any]] = {}
        for row in con.execute(
            "SELECT crate_pkg, subsystem, is_test, prod_sloc, test_sloc, unsafe_blocks, prod_unwraps FROM files"
        ):
            c = crate_rows.setdefault(
                row["crate_pkg"],
                {"files": 0, "prod_sloc": 0, "test_sloc": 0, "unsafe": 0, "unwraps": 0},
            )
            c["files"] += 1
            c["prod_sloc"] += row["prod_sloc"]
            c["test_sloc"] += row["test_sloc"]
            c["unsafe"] += row["unsafe_blocks"]
            c["unwraps"] += row["prod_unwraps"]

            s = sub_rows.setdefault(row["subsystem"], {"files": 0, "prod_sloc": 0, "test_sloc": 0})
            s["files"] += 1
            s["prod_sloc"] += row["prod_sloc"]
            s["test_sloc"] += row["test_sloc"]

        payload = {
            "crates": len(graph.crates),
            "subsystems": len(sub_rows),
            "updated_files": updated,
            "crate_summary": [
                {
                    "crate": pkg,
                    "dir": info.manifest_dir,
                    "deps": len(info.deps),
                    "rdeps": len(graph.reverse_deps.get(pkg, ())),
                    **crate_rows.get(pkg, {"files": 0, "prod_sloc": 0, "test_sloc": 0, "unsafe": 0, "unwraps": 0}),
                }
                for pkg, info in sorted(graph.crates.items(), key=lambda kv: (-crate_rows.get(kv[0], {}).get("prod_sloc", 0), kv[0]))
            ],
            "subsystem_summary": [
                {"subsystem": sub, **stats}
                for sub, stats in sorted(sub_rows.items(), key=lambda kv: (-kv[1]["prod_sloc"], kv[0]))
            ],
        }
        if args.json:
            print(json.dumps(payload, indent=2))
            return 0

        print(f"# VERA20k Workspace Map ({payload['crates']} crates, {payload['subsystems']} subsystems)")
        print()
        print("## Crates (by prod SLOC)")
        print("| Crate | Dir | Files | Prod SLOC | Test SLOC | Deps | RevDeps |")
        print("| --- | --- | ---: | ---: | ---: | ---: | ---: |")
        for c in payload["crate_summary"]:
            print(
                f"| `{c['crate']}` | `{c['dir']}` | {c['files']} | {c['prod_sloc']:,} | "
                f"{c['test_sloc']:,} | {c['deps']} | {c['rdeps']} |"
            )
        print()
        print("## Subsystems (by prod SLOC)")
        print("| Subsystem | Files | Prod SLOC | Test SLOC |")
        print("| --- | ---: | ---: | ---: |")
        for s in payload["subsystem_summary"]:
            print(f"| `{s['subsystem']}` | {s['files']} | {s['prod_sloc']:,} | {s['test_sloc']:,} |")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_search(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        q = _fts_query_escape(args.query)
        if not q:
            print("Empty search query.", file=sys.stderr)
            return 2
        clauses = ["docs_fts MATCH ?"]
        params: list[Any] = [q]
        if not args.include_tests:
            clauses.append("is_test = '0'")
        if args.subsystem:
            clauses.append("subsystem = ?")
            params.append(args.subsystem)
        if args.crate:
            clauses.append("crate_pkg = ?")
            params.append(args.crate)
        params.append(args.limit)
        sql = (
            f"SELECT rel_path, crate_pkg, subsystem, bm25(docs_fts) AS rank "
            f"FROM docs_fts WHERE {' AND '.join(clauses)} ORDER BY rank LIMIT ?"
        )
        rows = [dict(r) for r in con.execute(sql, params)]
        if args.json:
            print(json.dumps(rows, indent=2))
            return 0
        if not rows:
            print(f"No matches for `{args.query}`.")
            return 0
        for idx, r in enumerate(rows, start=1):
            print(f"{idx}. `{r['rel_path']}` ({r['crate_pkg']} · {r['subsystem']})")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_symbol(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        clauses = ["s.name = ?"]
        params: list[Any] = [args.name]
        if not args.include_tests:
            clauses.append("f.is_test = 0")
        params.append(args.limit)
        sql = (
            f"SELECT s.rel_path, f.crate_pkg, f.subsystem, s.kind, s.vis, s.line, s.sig "
            f"FROM symbols s JOIN files f ON f.rel_path = s.rel_path "
            f"WHERE {' AND '.join(clauses)} ORDER BY f.is_test, s.rel_path, s.line LIMIT ?"
        )
        defs = [dict(r) for r in con.execute(sql, params)]
        importers = find_reverse_importers(con, [d["rel_path"] for d in defs])[:30]
        if args.json:
            print(json.dumps({"symbol": args.name, "definitions": defs, "importers": importers}, indent=2))
            return 0
        if not defs:
            print(f"No `pub` definitions found for `{args.name}`.")
            return 0
        print(f"### Symbol `{args.name}` ({len(defs)} definition(s))")
        for d in defs:
            print(f"- `{d['rel_path']}:{d['line']}` ({d['crate_pkg']} · {d['subsystem']}): `{d['sig']}`")
        if importers:
            print(f"\n### Reverse Importers ({len(importers)} shown)")
            for imp in importers[:20]:
                print(f"- `{imp}`")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_va(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        raw = args.address.strip()
        if not raw.lower().startswith("0x"):
            raw = "0x" + raw
        va_norm = "0x" + raw[2:].upper().zfill(8)
        clauses = ["v.va = ?"]
        params: list[Any] = [va_norm]
        if not args.include_tests:
            clauses.append("f.is_test = 0")
        sql = (
            f"SELECT v.va, v.rel_path, v.line, v.item_name, f.crate_pkg, f.subsystem "
            f"FROM vas v JOIN files f ON f.rel_path = v.rel_path "
            f"WHERE {' AND '.join(clauses)} ORDER BY f.is_test, v.rel_path, v.line LIMIT 50"
        )
        rows = [dict(r) for r in con.execute(sql, params)]
        if args.json:
            print(json.dumps({"va": va_norm, "references": rows}, indent=2))
            return 0
        if not rows:
            print(f"No references found for `{va_norm}`.")
            return 0
        print(f"### `gamemd.exe` VA `{va_norm}` ({len(rows)} reference(s))")
        for r in rows:
            item = f" in `{r['item_name']}`" if r["item_name"] else ""
            print(f"- `{r['rel_path']}:{r['line']}`{item} ({r['crate_pkg']} · {r['subsystem']})")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_slice(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        target = args.target.replace("\\", "/").rstrip("/")
        if target in graph.crates:
            file_rows = list(con.execute(
                "SELECT * FROM files WHERE crate_pkg = ? ORDER BY is_test, prod_sloc DESC LIMIT ?",
                (target, args.limit),
            ))
        elif any(r[0] == target for r in con.execute("SELECT DISTINCT subsystem FROM files")):
            file_rows = list(con.execute(
                "SELECT * FROM files WHERE subsystem = ? ORDER BY is_test, prod_sloc DESC LIMIT ?",
                (target, args.limit),
            ))
        else:
            file_rows = list(con.execute(
                "SELECT * FROM files WHERE rel_path = ? OR rel_path LIKE ? ORDER BY is_test, rel_path LIMIT ?",
                (target, target + "/%", args.limit),
            ))

        result = []
        for frow in file_rows:
            syms = [
                dict(s) for s in con.execute(
                    "SELECT kind, name, line, sig FROM symbols WHERE rel_path = ? ORDER BY line LIMIT 40",
                    (frow["rel_path"],),
                )
            ]
            vas = sorted({r[0] for r in con.execute("SELECT va FROM vas WHERE rel_path = ?", (frow["rel_path"],))})
            result.append({
                "file": frow["rel_path"],
                "crate": frow["crate_pkg"],
                "subsystem": frow["subsystem"],
                "prod_sloc": frow["prod_sloc"],
                "test_sloc": frow["test_sloc"],
                "sim_scale_lines": json.loads(frow["sim_scale_json"]),
                "vas": vas[:20],
                "symbols": syms,
            })

        if args.json:
            print(json.dumps(result, indent=2))
            return 0
        if not result:
            print(f"No files matched `{target}`.")
            return 0
        for item in result:
            print(f"### `{item['file']}` ({item['prod_sloc']} prod / {item['test_sloc']} test SLOC · {item['crate']})")
            if item["sim_scale_lines"]:
                print(f"- **sim-scale deviation:** lines {', '.join(str(x) for x in item['sim_scale_lines'])}")
            if item["vas"]:
                print(f"- **VAs ({len(item['vas'])}):** {', '.join(item['vas'][:10])}")
            for s in item["symbols"][:15]:
                print(f"  - L{s['line']}: `{s['sig']}`")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_impact(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=not args.no_cache)
    try:
        paths = [p.replace("\\", "/") for p in args.paths]
        touched_crates = {graph.crate_of(p) for p in paths}
        downstream = graph.transitive_downstream(touched_crates)
        importers = find_reverse_importers(con, paths)
        payload = {
            "paths": paths,
            "touched_crates": sorted(touched_crates),
            "downstream_crates": downstream,
            "direct_importers": importers,
        }
        if args.json:
            print(json.dumps(payload, indent=2))
            return 0
        print(f"### Impact for {len(paths)} path(s)")
        print(f"- **Touched crates:** {', '.join(f'`{c}`' for c in payload['touched_crates'])}")
        print(f"- **Transitive downstream crates ({len(downstream)}):** {', '.join(f'`{c}`' for c in downstream[:25]) or 'none'}")
        print(f"- **Direct reverse-importers ({len(importers)}):**")
        for imp in importers[:30]:
            print(f"  - `{imp}`")
        return 0
    finally:
        if con is not None:
            con.close()


def _cmd_pr_assess(args: argparse.Namespace, *, force_packet: bool = False) -> int:
    root = Path(args.root).resolve()
    head_from_git = False
    if args.pr_merge_head:
        changed = pr_fast_plan.git_pr_merge_changed_files(root)
        if changed is None:
            print("HEAD is not a PR merge commit (`HEAD^2` missing); nothing assessed.", file=sys.stderr)
            return 0
        base_ref, head_ref = "HEAD^1", "HEAD"
        head_from_git = True
    elif args.base is not None:
        changed = pr_fast_plan.git_changed_files(root, args.base, args.head)
        if changed is None:
            print(f"Could not diff `{args.base}`..`{args.head}`.", file=sys.stderr)
            return 2
        base_ref, head_ref = args.base, args.head
        head_from_git = True
    else:
        changed = list(args.files)
        base_ref, head_ref = "HEAD", "WORKTREE"

    assessment = assess_changes(
        root,
        changed,
        base_ref,
        head_ref,
        use_cache=not args.no_cache,
        head_from_git=head_from_git,
    )
    is_packet = force_packet or args.packet
    md = format_assessment_markdown(assessment, packet=is_packet)

    if args.json_out:
        Path(args.json_out).write_text(json.dumps(assessment.to_dict(), indent=2) + "\n", encoding="utf-8")
    if args.summary_out:
        with Path(args.summary_out).open("a", encoding="utf-8") as fh:
            fh.write(md + "\n")
    if args.json:
        print(json.dumps(assessment.to_dict(), indent=2))
    else:
        print(md)
    return 0


def _git_head_sha(root: Path) -> str:
    proc = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "HEAD"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode == 0:
        sha = proc.stdout.strip()
        if len(sha) == 40:
            return sha
    return "unknown"


def _pad4(buf: bytearray) -> None:
    rem = len(buf) & 3
    if rem:
        buf.extend(b"\x00" * (4 - rem))


def _pack_string_postings_section(
    items: list[tuple[str, list[int]]],
) -> tuple[bytearray, int, int]:
    """Pack a sorted (key, sorted_file_ids) section into 4-byte-aligned bytes.

    Returns ``(section_bytes, entry_count, payload_rel_offset)``.
    """
    entries = bytearray()
    string_pool = bytearray()
    postings = bytearray()
    post_idx = 0
    for key, file_ids in items:
        key_bytes = key.encode("utf-8")
        str_off = len(string_pool)
        string_pool.extend(key_bytes)
        entries.extend(struct.pack("<IHHI", str_off, len(key_bytes), len(file_ids), post_idx))
        for fid in file_ids:
            postings.extend(struct.pack("<H", fid))
        post_idx += len(file_ids)

    buf = bytearray()
    buf.extend(entries)
    buf.extend(string_pool)
    _pad4(buf)
    payload_rel_offset = len(buf)
    buf.extend(postings)
    _pad4(buf)
    return buf, len(items), payload_rel_offset


def _pack_evacod01(
    prod_file_count: int,
    fts_items: list[tuple[str, list[int]]],
    sym_items: list[tuple[str, list[tuple[int, int, int]]]],
    va_items: list[tuple[int, list[tuple[int, int]]]],
    rev_items: list[tuple[str, list[int]]],
) -> bytes:
    """Pack sorted production code-index tables into the EVACOD01 binary format."""
    fts_buf, fts_cnt, fts_pay_rel = _pack_string_postings_section(fts_items)
    rev_buf, rev_cnt, rev_pay_rel = _pack_string_postings_section(rev_items)

    # sym section: 12B entries + string_pool (padded) + 8B <HBBI records
    sym_entries = bytearray()
    sym_strings = bytearray()
    sym_records = bytearray()
    def_idx = 0
    for name, defs in sym_items:
        name_bytes = name.encode("utf-8")
        sym_entries.extend(struct.pack("<IHHI", len(sym_strings), len(name_bytes), len(defs), def_idx))
        sym_strings.extend(name_bytes)
        for fid, kind_id, line in defs:
            sym_records.extend(struct.pack("<HBBI", fid, kind_id, 0, line))
        def_idx += len(defs)
    sym_buf = bytearray()
    sym_buf.extend(sym_entries)
    sym_buf.extend(sym_strings)
    _pad4(sym_buf)
    sym_pay_rel = len(sym_buf)
    sym_buf.extend(sym_records)
    _pad4(sym_buf)

    # va section: 12B <IHHI entries + 8B <HHI records
    va_entries = bytearray()
    va_records = bytearray()
    ref_idx = 0
    for va_u32, refs in va_items:
        va_entries.extend(struct.pack("<IHHI", va_u32, len(refs), 0, ref_idx))
        for fid, line in refs:
            va_records.extend(struct.pack("<HHI", fid, 0, line))
        ref_idx += len(refs)
    va_buf = bytearray()
    va_buf.extend(va_entries)
    _pad4(va_buf)
    va_pay_rel = len(va_buf)
    va_buf.extend(va_records)
    _pad4(va_buf)

    header_size = 64
    fts_off = header_size
    sym_off = fts_off + len(fts_buf)
    va_off = sym_off + len(sym_buf)
    rev_off = va_off + len(va_buf)

    header = struct.pack(
        "<8sHHI" + "III" * 4,
        EVA_EXPORT_MAGIC,
        EVA_EXPORT_SCHEMA_VERSION,
        0,
        prod_file_count,
        fts_off, fts_cnt, fts_off + fts_pay_rel,
        sym_off, len(sym_items), sym_off + sym_pay_rel,
        va_off, len(va_items), va_off + va_pay_rel,
        rev_off, rev_cnt, rev_off + rev_pay_rel,
    )
    assert len(header) == header_size
    return bytes(header + fts_buf + sym_buf + va_buf + rev_buf)


def export_eva_bundle(
    root: Path,
    out_dir: Path,
    *,
    use_cache: bool = False,
    generated_utc: str | None = None,
) -> dict[str, Any]:
    """Export compact topology.json + EVACOD01 code-index.bin for EVA."""
    graph = load_workspace_graph(root)
    con, _ = open_and_sync_index(root, graph, use_cache=use_cache, build_fts=True)
    try:
        prod_rows = list(con.execute(
            "SELECT rel_path, crate_pkg, subsystem, prod_sloc, unsafe_blocks, sim_scale_json, uses_json "
            "FROM files WHERE is_test = 0 ORDER BY rel_path"
        ))
        test_file_count = con.execute("SELECT count(*) FROM files WHERE is_test = 1").fetchone()[0]

        crate_stats: dict[str, dict[str, int]] = {}
        sub_stats: dict[str, dict[str, int]] = {}
        for row in con.execute(
            "SELECT crate_pkg, subsystem, is_test, prod_sloc, test_sloc, unsafe_blocks, prod_unwraps FROM files"
        ):
            cs = crate_stats.setdefault(
                row["crate_pkg"],
                {"files": 0, "prod_sloc": 0, "test_sloc": 0, "unsafe": 0, "unwraps": 0},
            )
            cs["files"] += 1
            cs["prod_sloc"] += row["prod_sloc"]
            cs["test_sloc"] += row["test_sloc"]
            cs["unsafe"] += row["unsafe_blocks"]
            cs["unwraps"] += row["prod_unwraps"]

            ss = sub_stats.setdefault(
                row["subsystem"],
                {"files": 0, "prod_sloc": 0, "test_sloc": 0},
            )
            ss["files"] += 1
            ss["prod_sloc"] += row["prod_sloc"]
            ss["test_sloc"] += row["test_sloc"]

        crates_payload = []
        for pkg, info in graph.crates.items():
            trans = graph.transitive_downstream({pkg})
            rdeps = list(graph.reverse_deps.get(pkg, ()))
            cs = crate_stats.get(pkg, {"files": 0, "prod_sloc": 0, "test_sloc": 0, "unsafe": 0, "unwraps": 0})
            crates_payload.append({
                "package": pkg,
                "dir": info.manifest_dir,
                "is_core": pkg in CORE_CRATES,
                "files": cs["files"],
                "prod_sloc": cs["prod_sloc"],
                "test_sloc": cs["test_sloc"],
                "unsafe": cs["unsafe"],
                "unwraps": cs["unwraps"],
                "deps": len(info.deps),
                "rdeps": len(rdeps),
                "transitive_rdeps": len(trans),
                "dep_list": list(info.deps),
                "rdep_list": rdeps,
            })
        crates_payload.sort(key=lambda c: (-c["transitive_rdeps"], -c["prod_sloc"], c["package"]))
        crate_idx_map = {c["package"]: idx for idx, c in enumerate(crates_payload)}

        subsystems_payload = [
            {"name": sub, **stats}
            for sub, stats in sorted(sub_stats.items(), key=lambda kv: (-kv[1]["prod_sloc"], kv[0]))
        ]
        sub_idx_map = {s["name"]: idx for idx, s in enumerate(subsystems_payload)}

        fid_map: dict[str, int] = {}
        files_payload: list[list[Any]] = []
        monoliths: list[dict[str, int]] = []
        rev_map: dict[str, set[int]] = {}
        for fid, row in enumerate(prod_rows):
            rel = row["rel_path"]
            fid_map[rel] = fid
            sim_lines = json.loads(row["sim_scale_json"])
            files_payload.append([
                rel,
                crate_idx_map.get(row["crate_pkg"], -1),
                sub_idx_map.get(row["subsystem"], -1),
                row["prod_sloc"],
                row["unsafe_blocks"],
                sim_lines,
            ])
            if row["prod_sloc"] >= MONOLITH_PROD_SLOC:
                monoliths.append({"file_id": fid, "prod_sloc": row["prod_sloc"]})
            for u in json.loads(row["uses_json"]):
                for seg in u.split("::"):
                    stem = seg.strip().lower()
                    if len(stem) >= 4 and stem not in GENERIC_LEAF_STEMS and stem not in ("crate", "self", "super"):
                        rev_map.setdefault(stem, set()).add(fid)

        # FTS postings (prod files only, len >= 3, df <= 40%)
        fts_map: dict[str, set[int]] = {}
        for row in con.execute("SELECT rel_path, tokens FROM docs_fts WHERE is_test = '0'"):
            fid = fid_map.get(row["rel_path"])
            if fid is None:
                continue
            for tok in row["tokens"].split():
                if len(tok) >= 3:
                    fts_map.setdefault(tok, set()).add(fid)
        df_cutoff = max(1, int(len(prod_rows) * 0.40)) if len(prod_rows) >= 10 else len(prod_rows)
        fts_items = sorted(
            ((tok, sorted(fids)) for tok, fids in fts_map.items() if len(fids) <= df_cutoff),
            key=lambda kv: kv[0].encode("utf-8"),
        )

        # Symbols (prod files only, vis == 'pub')
        sym_groups: dict[str, tuple[str, list[tuple[int, int, int]]]] = {}
        for row in con.execute(
            "SELECT s.rel_path, s.name, s.kind, s.line FROM symbols s "
            "JOIN files f ON f.rel_path = s.rel_path "
            "WHERE f.is_test = 0 AND s.vis = 'pub' "
            "ORDER BY s.name, s.rel_path, s.line"
        ):
            fid = fid_map.get(row["rel_path"])
            if fid is None:
                continue
            kind_id = _EVA_SYM_KIND_ID.get(row["kind"], 0)
            low = row["name"].lower()
            entry = sym_groups.get(low)
            if entry is None:
                sym_groups[low] = (row["name"], [(fid, kind_id, row["line"])])
            else:
                entry[1].append((fid, kind_id, row["line"]))
        sym_items = [
            (orig_name, sorted(defs))
            for _, (orig_name, defs) in sorted(sym_groups.items(), key=lambda kv: kv[0].encode("utf-8"))
        ]

        # VAs (prod files only)
        va_groups: dict[int, list[tuple[int, int]]] = {}
        for row in con.execute(
            "SELECT v.va, v.rel_path, v.line FROM vas v "
            "JOIN files f ON f.rel_path = v.rel_path "
            "WHERE f.is_test = 0 ORDER BY v.va, v.rel_path, v.line"
        ):
            fid = fid_map.get(row["rel_path"])
            if fid is None:
                continue
            va_u32 = int(row["va"], 16)
            va_groups.setdefault(va_u32, []).append((fid, row["line"]))
        va_items = sorted(
            ((va_u32, sorted(refs)) for va_u32, refs in va_groups.items()),
            key=lambda kv: kv[0],
        )

        rev_items = sorted(
            ((stem, sorted(fids)) for stem, fids in rev_map.items()),
            key=lambda kv: kv[0].encode("utf-8"),
        )

        ts = generated_utc or datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        topology = {
            "meta": {
                "schema_version": EVA_EXPORT_SCHEMA_VERSION,
                "code_index_schema": SCHEMA_VERSION,
                "commit_sha": _git_head_sha(root),
                "generated_utc": ts,
                "crate_count": len(crates_payload),
                "subsystem_count": len(subsystems_payload),
                "prod_file_count": len(files_payload),
                "test_file_count": test_file_count,
            },
            "crates": crates_payload,
            "subsystems": subsystems_payload,
            "layer_rules": {k: list(v) for k, v in sorted(graph.layer_rules.items())},
            "monoliths": sorted(monoliths, key=lambda m: (-m["prod_sloc"], m["file_id"])),
            "files": files_payload,
        }

        bin_bytes = _pack_evacod01(
            len(files_payload),
            fts_items,
            sym_items,
            va_items,
            rev_items,
        )

        out_dir.mkdir(parents=True, exist_ok=True)
        topo_path = out_dir / "topology.json"
        bin_path = out_dir / "code-index.bin"
        topo_path.write_text(
            json.dumps(topology, ensure_ascii=False, separators=(",", ":")),
            encoding="utf-8",
        )
        bin_path.write_bytes(bin_bytes)

        return {
            "out_dir": str(out_dir),
            "commit_sha": topology["meta"]["commit_sha"],
            "prod_files": len(files_payload),
            "fts_tokens": len(fts_items),
            "pub_symbols": len(sym_items),
            "vas": len(va_items),
            "rev_stems": len(rev_items),
            "topology_bytes": topo_path.stat().st_size,
            "bin_bytes": len(bin_bytes),
        }
    finally:
        if con is not None:
            con.close()


def _cmd_export_eva(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    summary = export_eva_bundle(
        root,
        Path(args.out),
        use_cache=not args.no_cache,
        generated_utc=args.generated_utc,
    )
    if args.json:
        print(json.dumps(summary, indent=2))
    else:
        print(
            f"Exported EVA bundle to {summary['out_dir']}: "
            f"{summary['prod_files']} prod files, {summary['fts_tokens']} fts tokens, "
            f"{summary['pub_symbols']} pub symbols, {summary['vas']} VAs "
            f"(topology.json={summary['topology_bytes']}B, code-index.bin={summary['bin_bytes']}B)"
        )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", default=str(Path(__file__).resolve().parents[1]), help="Repository root path")
    parser.add_argument("--no-cache", action="store_true", help="Use an in-memory SQLite index instead of <git-dir>/vera-index.sqlite")
    sub = parser.add_subparsers(dest="command", required=True)

    p_map = sub.add_parser("map", help="Show workspace crate and subsystem topology")
    p_map.add_argument("--json", action="store_true")

    p_search = sub.add_parser("search", help="BM25 FTS5 search over split identifiers, docs, and VAs")
    p_search.add_argument("query")
    p_search.add_argument("--subsystem")
    p_search.add_argument("--crate")
    p_search.add_argument("--include-tests", action="store_true")
    p_search.add_argument("--limit", type=int, default=15)
    p_search.add_argument("--json", action="store_true")

    p_sym = sub.add_parser("symbol", help="Find pub definitions and reverse importers for a symbol")
    p_sym.add_argument("name")
    p_sym.add_argument("--include-tests", action="store_true")
    p_sym.add_argument("--limit", type=int, default=20)
    p_sym.add_argument("--json", action="store_true")

    p_va = sub.add_parser("va", help="Find all citations of a gamemd.exe virtual address")
    p_va.add_argument("address")
    p_va.add_argument("--include-tests", action="store_true")
    p_va.add_argument("--json", action="store_true")

    p_slice = sub.add_parser("slice", help="Print a compact API skeleton for a crate, subsystem, or path")
    p_slice.add_argument("target")
    p_slice.add_argument("--limit", type=int, default=20)
    p_slice.add_argument("--json", action="store_true")

    p_impact = sub.add_parser("impact", help="Show downstream crates and direct reverse-importers")
    p_impact.add_argument("paths", nargs="+")
    p_impact.add_argument("--json", action="store_true")

    p_eva = sub.add_parser("export-eva", help="Export compact topology.json and EVACOD01 code-index.bin for EVA")
    p_eva.add_argument("--out", required=True, help="Output directory for topology.json and code-index.bin")
    p_eva.add_argument("--generated-utc", default=None, help="Override UTC timestamp for deterministic builds")
    p_eva.add_argument("--json", action="store_true")

    for cmd_name, help_txt in (
        ("pr-assess", "Assess blast radius and canon drift for a PR or diff"),
        ("pr-packet", "Emit a compact review/critic packet for a PR or diff"),
    ):
        p_pr = sub.add_parser(cmd_name, help=help_txt)
        src = p_pr.add_mutually_exclusive_group(required=True)
        src.add_argument("--pr-merge-head", action="store_true", help="Diff HEAD^1..HEAD")
        src.add_argument("--base", metavar="REF", help="Diff REF...HEAD (pair with --head)")
        src.add_argument("--files", nargs="+", metavar="PATH", help="Assess explicit repo-relative paths")
        p_pr.add_argument("--head", default="HEAD")
        p_pr.add_argument("--summary-out", help="Append Markdown report to this file (e.g. $GITHUB_STEP_SUMMARY)")
        p_pr.add_argument("--json-out", help="Write full JSON assessment to this file")
        p_pr.add_argument("--packet", action="store_true", help="Emit compact packet format")
        p_pr.add_argument("--json", action="store_true")

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.command == "map":
        return _cmd_map(args)
    if args.command == "search":
        return _cmd_search(args)
    if args.command == "symbol":
        return _cmd_symbol(args)
    if args.command == "va":
        return _cmd_va(args)
    if args.command == "slice":
        return _cmd_slice(args)
    if args.command == "impact":
        return _cmd_impact(args)
    if args.command == "export-eva":
        return _cmd_export_eva(args)
    if args.command == "pr-assess":
        return _cmd_pr_assess(args, force_packet=False)
    if args.command == "pr-packet":
        return _cmd_pr_assess(args, force_packet=True)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
