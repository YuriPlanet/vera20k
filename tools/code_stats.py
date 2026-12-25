#!/usr/bin/env python3
"""Scan VERA20k Rust metrics, manage AI code-health grades, and build /stats/.

Deterministic git-blob metrics (SLOC, test SLOC, unsafe blocks, production
unwrap/expect density, large-file hotspots, and architecture-guard ratchets) are
combined with hash-pinned AI Rust engineering assessments stored in
``docs/stats/rust-grades.json`` to publish ``docs/stats/index.html``,
``docs/stats/stats-data.json``, and ``docs/stats/badges/*.svg``.

Run from the repository root with ``python -m tools.code_stats <subcommand>``.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass
from datetime import date, datetime, timezone
import hashlib
import html
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
SHELL_TEMPLATE = Path(__file__).resolve().parent / "code_stats_shell.html"

PILLAR_WEIGHTS: dict[str, float] = {
    "idiomatic_rust": 0.20,
    "ownership_modularity": 0.25,
    "safety_resilience": 0.20,
    "engine_craft": 0.20,
    "test_confidence": 0.15,
}

PILLAR_LABELS: dict[str, tuple[str, str]] = {
    "idiomatic_rust": (
        "Idiomatic Rust & Types",
        "Domain types, enums, iterators and borrowing instead of primitive soup or needless clones.",
    ),
    "ownership_modularity": (
        "Ownership & Modularity",
        "Single-owner state, narrow borrows, cohesive file sizes and clean crate/layer boundaries.",
    ),
    "safety_resilience": (
        "Safety & Error Handling",
        "Graceful Result/Option handling on untrusted INI, map and network inputs; minimal, sound unsafe.",
    ),
    "engine_craft": (
        "Engine Craft & Determinism",
        "Deterministic simulation discipline, data-oriented passes and clean gamemd.exe parity.",
    ),
    "test_confidence": (
        "Test & Oracle Confidence",
        "Meaningful unit, scenario and native-oracle verification of edge cases and invariants.",
    ),
}

# (title, domain) metadata for every canonical subsystem id.
SUBSYSTEM_CATALOG: dict[str, tuple[str, str]] = {
    "sim/world": ("Simulation · World & Lifecycle", "Simulation"),
    "sim/entities": ("Simulation · Entities & Animation", "Simulation"),
    "sim/combat": ("Simulation · Combat & Weapons", "Simulation"),
    "sim/movement": ("Simulation · Movement, Aircraft & Missions", "Simulation"),
    "sim/pathfinding": ("Simulation · Pathfinding", "Simulation"),
    "sim/ai-and-scripts": ("Simulation · AI & Team Script VM", "Simulation"),
    "sim/superweapon": ("Simulation · Superweapons", "Simulation"),
    "sim/production": ("Simulation · Production & Economy", "Simulation"),
    "sim/base-and-substrate": ("Simulation · Base, Bridges & Substrate", "Simulation"),
    "sim/extensions": ("Simulation · Extension Modules", "Simulation"),
    "sim/scenario-tests": ("Simulation · Scenario & Parity Tests", "Simulation"),
    "rules": ("Rules & INI Engine", "Rules & Assets"),
    "map": ("Map & Terrain Loader", "Rules & Assets"),
    "assets": ("Asset Formats & Tools", "Rules & Assets"),
    "i18n": ("Internationalization", "Rules & Assets"),
    "render": ("GPU Rendering Engine", "Presentation & UI"),
    "ui": ("In-Game & Shell UI", "Presentation & UI"),
    "crates/gui-and-shared": ("GUI Framework Crate", "Presentation & UI"),
    "audio": ("Audio Engine", "Presentation & UI"),
    "app/presentation": ("App · Presentation & Instances", "Client & App"),
    "app/input": ("App · Input & Orders", "Client & App"),
    "app/frontend-and-menus": ("App · Menus, Lobby & WOL", "Client & App"),
    "app/runtime-and-match": ("App · Match Runtime & Layers", "Client & App"),
    "app/diagnostics": ("App · Diagnostics & Overlays", "Client & App"),
    "app/state-and-platform": ("App · Client State & Platform", "Client & App"),
    "client/entry": ("Client Entry & Binaries", "Client & App"),
    "headless-and-cli": ("Headless Runner & CLI", "Client & App"),
    "net": ("Lockstep & P2P Networking", "Networking & Platform"),
    "services/relay": ("Multiplayer Relay Service", "Networking & Platform"),
    "crates/wasm-ext": ("WebAssembly Mod Host & ABI", "Networking & Platform"),
    "platform/android": ("Android Native Bridge", "Networking & Platform"),
    "integrations/launcher": ("Desktop Launcher (Tauri)", "Networking & Platform"),
    "util": ("Core Utilities & Math", "Foundation & Tooling"),
    "values": ("Shared Values & Vocabulary", "Foundation & Tooling"),
    "architecture_guards": ("Architecture & Ownership Guards", "Foundation & Tooling"),
    "tools/verification": ("Verification & Compatibility Tools", "Foundation & Tooling"),
}

_SIM_SUBDIRS: dict[str, str] = {
    "world": "sim/world",
    "snapshot": "sim/world",
    "trigger_runtime": "sim/world",
    "vision": "sim/world",
    "crates": "sim/world",
    "scenario_bootstrap": "sim/world",
    "combat": "sim/combat",
    "movement": "sim/movement",
    "aircraft": "sim/movement",
    "docking": "sim/movement",
    "miner": "sim/movement",
    "passenger": "sim/movement",
    "radio": "sim/movement",
    "mission": "sim/movement",
    "pathfinding": "sim/pathfinding",
    "pathfinding_sim_tests": "sim/pathfinding",
    "team_script_vm": "sim/ai-and-scripts",
    "vera_commander": "sim/ai-and-scripts",
    "teams": "sim/ai-and-scripts",
    "ai": "sim/ai-and-scripts",
    "superweapon": "sim/superweapon",
    "production": "sim/production",
    "base": "sim/base-and-substrate",
    "substrate": "sim/base-and-substrate",
    "bridge_state": "sim/base-and-substrate",
    "ext_modules": "sim/extensions",
    "ext_state": "sim/extensions",
    "scenario_tests": "sim/scenario-tests",
}

_APP_SUBDIRS: dict[str, str] = {
    "presentation": "app/presentation",
    "input": "app/input",
    "frontend": "app/frontend-and-menus",
    "shell_wol": "app/frontend-and-menus",
    "leaf": "app/runtime-and-match",
    "match_layer": "app/runtime-and-match",
    "match_runtime": "app/runtime-and-match",
    "diagnostics": "app/diagnostics",
}

_UNSAFE_RE = re.compile(r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b)")
_UNWRAP_RE = re.compile(r"\.(?:unwrap|expect)\s*\(")
_CLONE_RE = re.compile(r"\.clone\s*\(\s*\)")
_TODO_RE = re.compile(r"\b(?:TODO|FIXME|HACK|XXX)\b")
_TEST_FN_RE = re.compile(r"(?m)^[ \t]*#\[\s*(?:[A-Za-z0-9_]+::)*test\b")
_STRIP_TOKEN_RE = re.compile(
    r"b?'(?:\\x[0-9a-fA-F]{2}|\\u\{[0-9a-fA-F_]+\}|\\.|[^'\\\n])'"
    r'|b?r(#*)"[\s\S]*?"\1'
    r'|b?"(?:\\[\s\S]|[^"\\])*"'
    r"|/\*[\s\S]*?\*/"
    r"|//[^\n]*"
)
_TEST_MOD_DECL_RE = re.compile(
    r"(?m)^[ \t]*#\[\s*cfg\s*\(([^\[\]]*)\)\s*\]"
    r"(?:\s*#\[[^\[\]]*\])*"
    r"\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*([\{;])"
)


@dataclass(frozen=True)
class FileMetrics:
    raw_lines: int
    prod_sloc: int
    test_sloc: int
    comment_lines: int
    unsafe_blocks: int
    prod_unwraps: int
    prod_clones: int
    todo_markers: int
    test_fns: int = 0


def _replace_strip_token(match: re.Match[str]) -> str:
    tok = match.group(0)
    if tok.startswith("//") or tok.startswith("/*"):
        return "\n" * tok.count("\n")
    if tok == '"test-support"':
        return tok
    if "\n" not in tok:
        return '""'
    return "\n".join('""' if ln.strip() else "" for ln in tok.split("\n"))


def _split_top_level_csv(expr: str) -> list[str]:
    parts: list[str] = []
    depth = 0
    start = 0
    for idx, ch in enumerate(expr):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth = max(0, depth - 1)
        elif ch == "," and depth == 0:
            item = expr[start:idx].strip()
            if item:
                parts.append(item)
            start = idx + 1
    tail = expr[start:].strip()
    if tail:
        parts.append(tail)
    return parts


def _cfg_is_test_only(cfg_inner: str) -> bool:
    """Return True for #[cfg(test)], #[cfg(all(test, ...))], or test-support-only cfgs."""
    expr = " ".join(cfg_inner.split())
    if expr == "test":
        return True
    if expr.startswith("all(") and expr.endswith(")"):
        args = _split_top_level_csv(expr[4:-1])
        return "test" in args
    if expr.startswith("any(") and expr.endswith(")"):
        args = _split_top_level_csv(expr[4:-1])
        return bool(args) and all(
            a == "test" or a.replace(" ", "") == 'feature="test-support"' for a in args
        )
    return False


def _split_inline_test_blocks(cleaned: str) -> tuple[str, str]:
    """Separate production code from #[cfg(test)] / #[cfg(all(test, ...))] mod blocks."""
    prod_chunks: list[str] = []
    test_chunks: list[str] = []
    last_prod = 0
    pos = 0
    n = len(cleaned)
    while pos < n:
        m = _TEST_MOD_DECL_RE.search(cleaned, pos)
        if not m:
            break
        if not _cfg_is_test_only(m.group(1)):
            pos = m.end()
            continue
        prod_chunks.append(cleaned[last_prod : m.start()])
        if m.group(2) == ";":
            # External test module declaration (`#[cfg(test)] mod tests;`); code after `;` stays prod.
            test_chunks.append(cleaned[m.start() : m.end()])
            last_prod = pos = m.end()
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
            test_chunks.append(cleaned[m.start() : idx])
            last_prod = pos = idx
    if not test_chunks:
        return cleaned, ""
    prod_chunks.append(cleaned[last_prod:])
    return "".join(prod_chunks), "\n".join(test_chunks)


def analyze_rust_bytes(rel_path: str, data: bytes) -> FileMetrics:
    """Compute deterministic SLOC and hygiene counts for one .rs blob in C-regex speed."""
    text = data.replace(b"\r\n", b"\n").decode("utf-8", errors="replace")
    raw_lines = len(text.splitlines())
    non_blank = sum(1 for ln in text.splitlines() if ln.strip())
    todo_markers = len(_TODO_RE.findall(text))

    cleaned = _STRIP_TOKEN_RE.sub(_replace_strip_token, text)
    if is_pure_test_path(rel_path):
        prod_part = ""
        test_part = cleaned
    else:
        prod_part, test_part = _split_inline_test_blocks(cleaned)

    prod_sloc = sum(1 for ln in prod_part.splitlines() if ln.strip()) if prod_part else 0
    test_sloc = sum(1 for ln in test_part.splitlines() if ln.strip()) if test_part else 0
    comment_lines = max(0, non_blank - prod_sloc - test_sloc)

    unsafe_blocks = len(_UNSAFE_RE.findall(prod_part)) if prod_part else 0
    prod_unwraps = len(_UNWRAP_RE.findall(prod_part)) if prod_part else 0
    prod_clones = len(_CLONE_RE.findall(prod_part)) if prod_part else 0
    test_fns = len(_TEST_FN_RE.findall(cleaned))

    return FileMetrics(
        raw_lines=raw_lines,
        prod_sloc=prod_sloc,
        test_sloc=test_sloc,
        comment_lines=comment_lines,
        unsafe_blocks=unsafe_blocks,
        prod_unwraps=prod_unwraps,
        prod_clones=prod_clones,
        todo_markers=todo_markers,
        test_fns=test_fns,
    )


def subsystem_of(rel_path: str) -> str:
    """Map any repository-relative .rs path to its canonical subsystem id."""
    parts = rel_path.replace("\\", "/").split("/")
    root = parts[0]
    if root == "src":
        if len(parts) == 2:
            return "client/entry"
        top = parts[1]
        if top == "sim":
            if len(parts) >= 4:
                sub = parts[2]
                if sub in _SIM_SUBDIRS:
                    return _SIM_SUBDIRS[sub]
                if "test" in sub:
                    return "sim/scenario-tests"
            return "sim/entities"
        if top == "app" or top.startswith("app_"):
            if top == "app_instances":
                return "app/presentation"
            if top == "app_skirmish_shell_render":
                return "app/frontend-and-menus"
            if top == "app" and len(parts) >= 4 and parts[2] in _APP_SUBDIRS:
                return _APP_SUBDIRS[parts[2]]
            return "app/state-and-platform"
        if top in ("rules", "rules_in_core"):
            return "rules"
        if top in ("map", "map_in_core"):
            return "map"
        if top in ("assets", "asset_tools"):
            return "assets"
        if top in ("headless_scenario", "play_cli", "skirmish_launch"):
            return "headless-and-cli"
        if top in ("render", "ui", "net", "util", "values", "audio", "i18n", "architecture_guards"):
            return top
        return "client/entry"
    if root == "crates":
        if len(parts) >= 2 and parts[1] == "wasm-ext":
            return "crates/wasm-ext"
        return "crates/gui-and-shared"
    if root == "services":
        return "services/relay"
    if root == "android":
        return "platform/android"
    if root == "integrations":
        return "integrations/launcher"
    if root == "tests":
        return "sim/scenario-tests"
    if root == "tools":
        return "tools/verification"
    return "client/entry"


def is_pure_test_path(rel_path: str) -> bool:
    """Return True when the entire file is dedicated to tests or guards."""
    norm = rel_path.replace("\\", "/")
    parts = norm.split("/")
    name = parts[-1]
    if parts[0] == "tests" or "tests" in parts[:-1]:
        return True
    if any(p in ("scenario_tests", "pathfinding_sim_tests", "architecture_guards") for p in parts[:-1]):
        return True
    return (
        name == "tests.rs"
        or name.endswith("_tests.rs")
        or name.endswith("_test.rs")
        or name.startswith("test_")
    )


def score_to_grade(score: float) -> str:
    if score >= 93.0:
        return "A"
    if score >= 90.0:
        return "A-"
    if score >= 87.0:
        return "B+"
    if score >= 83.0:
        return "B"
    if score >= 80.0:
        return "B-"
    if score >= 77.0:
        return "C+"
    if score >= 73.0:
        return "C"
    if score >= 70.0:
        return "C-"
    if score >= 60.0:
        return "D"
    return "F"


def compute_weighted_pillar_score(pillars: dict[str, float]) -> float:
    total = 0.0
    for key, weight in PILLAR_WEIGHTS.items():
        val = float(pillars[key])
        if not (0.0 <= val <= 100.0):
            raise ValueError(f"Pillar {key} out of range 0..100: {val}")
        total += val * weight
    return round(total, 1)


def parse_arch_ratchets(
    mod_rs: str | None,
    client_owners_rs: str | None,
    outside_data_rs: str | None = None,
) -> dict[str, int | None]:
    """Extract ratcheted debt pins from src/architecture_guards when present."""
    out: dict[str, int | None] = {
        "layer_exceptions": None,
        "hot_knots": None,
        "cold_knots": None,
        "legacy_ini_reads": None,
        "cells_to_remove": None,
        "statics_to_remove": None,
        "outside_panic_pins": None,
    }
    if mod_rs:
        m_exc = re.search(r"const\s+FROZEN_EXCEPTIONS\s*:[^=]*=\s*&\[(.*?)\];", mod_rs, re.S)
        if m_exc:
            body = "\n".join(
                ln for ln in m_exc.group(1).splitlines() if ln.strip() and not ln.strip().startswith("//")
            )
            out["layer_exceptions"] = body.count("(")
        for key, const_name in (
            ("hot_knots", "KNOT_COUNT"),
            ("cold_knots", "COLD_KNOT_COUNT"),
            ("legacy_ini_reads", "LEGACY_READ_COUNT"),
        ):
            m = re.search(rf"const\s+{const_name}\s*:\s*usize\s*=\s*([0-9_]+)\s*;", mod_rs)
            if m:
                out[key] = int(m.group(1).replace("_", ""))
    if client_owners_rs:
        m_cells = re.search(r"const\s+CELLS_TO_REMOVE\s*:[^=]*=\s*&\[(.*?)\];", client_owners_rs, re.S)
        if m_cells:
            out["cells_to_remove"] = sum(
                int(n) for n in re.findall(r'\(\s*"[^"]+"\s*,\s*(\d+)\s*,', m_cells.group(1))
            )
        m_statics = re.search(r"const\s+STATICS_TO_REMOVE\s*:[^=]*=\s*&\[(.*?)\];", client_owners_rs, re.S)
        if m_statics:
            out["statics_to_remove"] = sum(
                int(n)
                for n in re.findall(r'\(\s*"[^"]+"\s*,\s*"[^"]+"\s*,\s*(\d+)\s*,', m_statics.group(1))
            )
    if outside_data_rs:
        m_panics = re.search(r"const\s+PANIC_PINS\s*:[^=]*=\s*&\[(.*?)\];", outside_data_rs, re.S)
        if m_panics:
            body = "\n".join(
                ln for ln in m_panics.group(1).splitlines() if not ln.lstrip().startswith("//")
            )
            out["outside_panic_pins"] = sum(
                int(n)
                for n in re.findall(r'\(\s*"[^"]+"\s*,\s*"[^"]+"\s*,\s*(\d+)\s*,', body)
            )
    return out


class GitBlobScanner:
    """Fast batch git blob reader with cross-commit SHA memoization."""

    def __init__(self, repo_root: Path) -> None:
        self.repo_root = repo_root
        self._cache: dict[str, FileMetrics] = {}
        self._proc: subprocess.Popen[bytes] | None = None

    def _ensure_proc(self) -> subprocess.Popen[bytes]:
        if self._proc is None:
            self._proc = subprocess.Popen(
                ["git", "-C", str(self.repo_root), "cat-file", "--batch"],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
            )
        return self._proc

    def close(self) -> None:
        if self._proc is not None:
            if self._proc.stdin:
                self._proc.stdin.close()
            if self._proc.stdout:
                self._proc.stdout.close()
            self._proc.wait()
            self._proc = None

    def __enter__(self) -> GitBlobScanner:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def read_blob(self, sha: str) -> bytes:
        proc = self._ensure_proc()
        assert proc.stdin is not None and proc.stdout is not None
        proc.stdin.write((sha + "\n").encode("ascii"))
        proc.stdin.flush()
        header = proc.stdout.readline().decode("ascii", errors="replace").strip()
        parts = header.split()
        if len(parts) < 3 or parts[1] == "missing":
            raise RuntimeError(f"Missing git object {sha}: {header}")
        size = int(parts[2])
        payload = proc.stdout.read(size)
        proc.stdout.read(1)  # trailing newline
        return payload

    def metrics_for_blob(self, rel_path: str, sha: str) -> FileMetrics:
        # Memoize keyed on (sha, pure_test_flag) since path affects test classification.
        key = f"{sha}:{'T' if is_pure_test_path(rel_path) else 'P'}"
        cached = self._cache.get(key)
        if cached is not None:
            return cached
        data = self.read_blob(sha)
        metrics = analyze_rust_bytes(rel_path, data)
        self._cache[key] = metrics
        return metrics

    def list_rust_blobs(self, rev: str) -> list[tuple[str, str]]:
        """Return sorted [(rel_path, blob_sha)] for all .rs files in rev."""
        raw = subprocess.check_output(
            ["git", "-C", str(self.repo_root), "ls-tree", "-r", "-z", rev]
        )
        entries: list[tuple[str, str]] = []
        for item in raw.split(b"\0"):
            if not item:
                continue
            meta, path_b = item.split(b"\t", 1)
            path = path_b.decode("utf-8", errors="replace")
            if not path.endswith(".rs"):
                continue
            parts = meta.decode("ascii").split()
            if len(parts) >= 3 and parts[1] == "blob":
                entries.append((path, parts[2]))
        entries.sort(key=lambda pair: pair[0])
        return entries

    def scan_commit(self, rev: str, *, detailed: bool = True) -> dict[str, Any]:
        commit_sha = subprocess.check_output(
            ["git", "-C", str(self.repo_root), "rev-parse", rev], text=True
        ).strip()
        commit_date = subprocess.check_output(
            ["git", "-C", str(self.repo_root), "show", "-s", "--format=%cs", commit_sha],
            text=True,
        ).strip()
        entries = self.list_rust_blobs(commit_sha)

        by_sub: dict[str, list[tuple[str, str, FileMetrics]]] = {}
        arch_blobs: dict[str, str] = {}
        for rel_path, blob_sha in entries:
            if rel_path in (
                "src/architecture_guards/mod.rs",
                "src/architecture_guards/client_owners.rs",
                "src/architecture_guards/outside_data.rs",
            ):
                arch_blobs[rel_path] = blob_sha
            fm = self.metrics_for_blob(rel_path, blob_sha)
            sub = subsystem_of(rel_path)
            by_sub.setdefault(sub, []).append((rel_path, blob_sha, fm))

        mod_txt = (
            self.read_blob(arch_blobs["src/architecture_guards/mod.rs"]).decode("utf-8", errors="replace")
            if "src/architecture_guards/mod.rs" in arch_blobs
            else None
        )
        owners_txt = (
            self.read_blob(arch_blobs["src/architecture_guards/client_owners.rs"]).decode(
                "utf-8", errors="replace"
            )
            if "src/architecture_guards/client_owners.rs" in arch_blobs
            else None
        )
        outside_txt = (
            self.read_blob(arch_blobs["src/architecture_guards/outside_data.rs"]).decode(
                "utf-8", errors="replace"
            )
            if "src/architecture_guards/outside_data.rs" in arch_blobs
            else None
        )
        ratchets = parse_arch_ratchets(mod_txt, owners_txt, outside_txt)
        return _assemble_snapshot(commit_sha, commit_date, by_sub, ratchets, detailed=detailed)


def scan_worktree(repo_root: Path) -> dict[str, Any]:
    """Scan tracked .rs files directly from the working tree."""
    try:
        commit_sha = subprocess.check_output(
            ["git", "-C", str(repo_root), "rev-parse", "HEAD"], text=True
        ).strip()
        commit_date = subprocess.check_output(
            ["git", "-C", str(repo_root), "show", "-s", "--format=%cs", "HEAD"], text=True
        ).strip()
    except subprocess.CalledProcessError:
        commit_sha = "0000000000"
        commit_date = date.today().isoformat()

    raw_stage = subprocess.check_output(
        ["git", "-C", str(repo_root), "ls-files", "--stage", "-z", "--", "*.rs"]
    )
    index_shas: dict[str, str] = {}
    for entry in raw_stage.split(b"\0"):
        if not entry:
            continue
        meta_b, path_b = entry.split(b"\t", 1)
        meta_parts = meta_b.decode("ascii", errors="replace").split()
        if len(meta_parts) >= 3 and meta_parts[2] == "0":
            index_shas[path_b.decode("utf-8", errors="replace")] = meta_parts[1]

    raw_dirty = subprocess.check_output(
        ["git", "-C", str(repo_root), "diff-files", "--name-only", "-z", "--", "*.rs"]
    )
    dirty_paths = {p.decode("utf-8", errors="replace") for p in raw_dirty.split(b"\0") if p}

    by_sub: dict[str, list[tuple[str, str, FileMetrics]]] = {}
    for rel_path in sorted(index_shas.keys()):
        full = repo_root / rel_path
        if not full.is_file():
            continue
        data = full.read_bytes()
        if rel_path not in dirty_paths:
            # Reuse the Git index's exact blob SHA so Windows core.autocrlf=true checkouts
            # match Linux/macOS git ls-tree hashes byte-for-byte.
            git_blob_sha = index_shas[rel_path]
        else:
            lf_data = data.replace(b"\r\n", b"\n")
            git_blob_sha = hashlib.sha1(
                f"blob {len(lf_data)}\0".encode("ascii") + lf_data
            ).hexdigest()
        fm = analyze_rust_bytes(rel_path, data)
        by_sub.setdefault(subsystem_of(rel_path), []).append((rel_path, git_blob_sha, fm))

    mod_p = repo_root / "src/architecture_guards/mod.rs"
    own_p = repo_root / "src/architecture_guards/client_owners.rs"
    out_p = repo_root / "src/architecture_guards/outside_data.rs"
    ratchets = parse_arch_ratchets(
        mod_p.read_text(encoding="utf-8", errors="replace") if mod_p.is_file() else None,
        own_p.read_text(encoding="utf-8", errors="replace") if own_p.is_file() else None,
        out_p.read_text(encoding="utf-8", errors="replace") if out_p.is_file() else None,
    )
    extra_meta = _collect_repo_meta(repo_root)
    return _assemble_snapshot(
        commit_sha, commit_date, by_sub, ratchets, detailed=True, extra_meta=extra_meta
    )


def _collect_repo_meta(repo_root: Path) -> dict[str, int]:
    """Read workspace crate count, retail oracle capture count, and git commit velocity."""
    crates = 0
    cargo_p = repo_root / "Cargo.toml"
    if cargo_p.is_file():
        try:
            cargo_doc = tomllib.loads(cargo_p.read_text(encoding="utf-8", errors="replace"))
            members = set(cargo_doc.get("workspace", {}).get("members", []))
            if "package" in cargo_doc:
                members.add(".")
            crates = len(members)
        except (OSError, tomllib.TOMLDecodeError):
            crates = 0

    retail_captures = 0
    commits_total = 0
    commits_30d = 0
    try:
        raw_tools = subprocess.check_output(
            ["git", "-C", str(repo_root), "ls-files", "-z", "tools/"]
        )
        retail_captures = sum(
            1 for entry in raw_tools.split(b"\0") if entry.endswith(b".meta.json")
        )
        commits_total = int(
            subprocess.check_output(
                ["git", "-C", str(repo_root), "rev-list", "--count", "HEAD"], text=True
            ).strip()
        )
        commits_30d = int(
            subprocess.check_output(
                [
                    "git",
                    "-C",
                    str(repo_root),
                    "rev-list",
                    "--count",
                    "--since=30 days ago",
                    "HEAD",
                ],
                text=True,
            ).strip()
        )
    except (subprocess.CalledProcessError, ValueError):
        pass
    return {
        "workspace_crates": crates,
        "retail_captures": retail_captures,
        "commits_total": commits_total,
        "commits_30d": commits_30d,
    }


def _assemble_snapshot(
    commit_sha: str,
    commit_date: str,
    by_sub: dict[str, list[tuple[str, str, FileMetrics]]],
    ratchets: dict[str, int | None],
    *,
    detailed: bool,
    extra_meta: dict[str, int] | None = None,
) -> dict[str, Any]:
    total_raw = 0
    total_prod = 0
    total_test = 0
    total_comment = 0
    total_files = 0
    total_unsafe = 0
    total_files_with_unsafe = 0
    total_unwraps = 0
    total_clones = 0
    total_todos = 0
    total_test_fns = 0
    large_1500 = 0
    large_3000 = 0

    subsystems_out: dict[str, Any] = {}
    for sub_id in sorted(by_sub.keys()):
        items = by_sub[sub_id]
        h = hashlib.sha256()
        s_raw = s_prod = s_test = s_comment = 0
        s_unsafe = s_files_unsafe = s_unwraps = s_clones = s_todos = s_test_fns = 0
        s_1500 = s_3000 = s_max_lines = 0
        for rel_path, blob_sha, fm in items:
            h.update(f"{rel_path}\0{blob_sha}\n".encode("utf-8"))
            s_raw += fm.raw_lines
            s_prod += fm.prod_sloc
            s_test += fm.test_sloc
            s_comment += fm.comment_lines
            s_unsafe += fm.unsafe_blocks
            if fm.unsafe_blocks > 0:
                s_files_unsafe += 1
            s_unwraps += fm.prod_unwraps
            s_clones += fm.prod_clones
            s_todos += fm.todo_markers
            s_test_fns += fm.test_fns
            if fm.raw_lines >= 1500:
                s_1500 += 1
            if fm.raw_lines >= 3000:
                s_3000 += 1
            if fm.raw_lines > s_max_lines:
                s_max_lines = fm.raw_lines

        total_files += len(items)
        total_raw += s_raw
        total_prod += s_prod
        total_test += s_test
        total_comment += s_comment
        total_unsafe += s_unsafe
        total_files_with_unsafe += s_files_unsafe
        total_unwraps += s_unwraps
        total_clones += s_clones
        total_todos += s_todos
        total_test_fns += s_test_fns
        large_1500 += s_1500
        large_3000 += s_3000

        if detailed:
            title, domain = SUBSYSTEM_CATALOG.get(sub_id, (sub_id, "Other"))
            ranked_prod = sorted(
                items,
                key=lambda it: (it[2].prod_sloc, it[2].raw_lines),
                reverse=True,
            )
            hotspots = [
                {
                    "file": rel,
                    "raw_lines": fm.raw_lines,
                    "prod_sloc": fm.prod_sloc,
                    "test_sloc": fm.test_sloc,
                    "unwraps": fm.prod_unwraps,
                    "unsafe_blocks": fm.unsafe_blocks,
                }
                for rel, _, fm in ranked_prod[:6]
            ]
            subsystems_out[sub_id] = {
                "id": sub_id,
                "title": title,
                "domain": domain,
                "tree_hash": h.hexdigest(),
                "files": len(items),
                "raw_lines": s_raw,
                "prod_sloc": s_prod,
                "test_sloc": s_test,
                "total_sloc": s_prod + s_test,
                "test_fns": s_test_fns,
                "comment_lines": s_comment,
                "max_file_lines": s_max_lines,
                "large_files_1500": s_1500,
                "large_files_3000": s_3000,
                "unsafe_blocks": s_unsafe,
                "files_with_unsafe": s_files_unsafe,
                "prod_unwraps": s_unwraps,
                "unwrap_per_1k": round(s_unwraps * 1000.0 / max(1, s_prod), 2),
                "clone_per_1k": round(s_clones * 1000.0 / max(1, s_prod), 2),
                "todo_markers": s_todos,
                "hotspots": hotspots,
            }

    meta = extra_meta or {}
    total_sloc = total_prod + total_test
    summary = {
        "commit": commit_sha[:10],
        "full_commit": commit_sha,
        "date": commit_date,
        "files": total_files,
        "subsystems_count": len(by_sub),
        "workspace_crates": meta.get("workspace_crates", 0),
        "retail_captures": meta.get("retail_captures", 0),
        "commits_total": meta.get("commits_total", 0),
        "commits_30d": meta.get("commits_30d", 0),
        "raw_lines": total_raw,
        "prod_sloc": total_prod,
        "test_sloc": total_test,
        "total_sloc": total_sloc,
        "test_share_pct": round(total_test * 100.0 / max(1, total_sloc), 1),
        "test_fns": total_test_fns,
        "comment_lines": total_comment,
        "test_to_prod_ratio": round(total_test / max(1, total_prod), 3),
        "unsafe_blocks": total_unsafe,
        "files_with_unsafe": total_files_with_unsafe,
        "safe_files_pct": round((1.0 - total_files_with_unsafe / max(1, total_files)) * 100.0, 1),
        "unsafe_per_10k": round(total_unsafe * 10000.0 / max(1, total_prod), 2),
        "prod_unwraps": total_unwraps,
        "unwrap_per_1k": round(total_unwraps * 1000.0 / max(1, total_prod), 2),
        "clone_per_1k": round(total_clones * 1000.0 / max(1, total_prod), 2),
        "todo_markers": total_todos,
        "large_files_1500": large_1500,
        "large_files_3000": large_3000,
        "ratchets": ratchets,
    }
    return {"summary": summary, "subsystems": subsystems_out}


def daily_commits(repo_root: Path, days: int, ref: str = "HEAD") -> list[tuple[str, str]]:
    """Return chronological [(YYYY-MM-DD, full_commit_sha)] along first-parent main history."""
    out = subprocess.check_output(
        [
            "git",
            "-C",
            str(repo_root),
            "log",
            "--first-parent",
            f"--since={days} days ago",
            "--format=%cs %H",
            ref,
        ],
        text=True,
    ).splitlines()
    by_day: dict[str, str] = {}
    for line in out:
        parts = line.split()
        if len(parts) == 2:
            # First encountered in git log is the latest commit on that calendar day.
            by_day.setdefault(parts[0], parts[1])
    return sorted(by_day.items(), key=lambda pair: pair[0])


def select_checkpoints(daily: list[tuple[str, str]], step_days: int = 10) -> list[tuple[str, str]]:
    """Pick evenly-spaced historical checkpoints plus recent days and final HEAD."""
    if not daily:
        return []
    chosen: dict[str, str] = {}
    for idx in range(0, len(daily), max(1, step_days)):
        d, sha = daily[idx]
        chosen[d] = sha
    # Always include 3 days ago and latest day for smooth recent resolution.
    if len(daily) >= 4:
        d, sha = daily[-4]
        chosen[d] = sha
    d_last, sha_last = daily[-1]
    chosen[d_last] = sha_last
    return sorted(chosen.items(), key=lambda pair: pair[0])


def empty_ledger() -> dict[str, Any]:
    return {
        "version": 1,
        "description": (
            "Hash-pinned AI Rust engineering grades and historical checkpoints for "
            "VERA20k (built into docs/stats/ by tools/code_stats.py)."
        ),
        "rubric_version": 1,
        "updated": date.today().isoformat(),
        "subsystems": {},
        "history_checkpoints": [],
        "daily_metrics": [],
    }


def load_ledger(path: Path) -> dict[str, Any]:
    if not path.is_file():
        return empty_ledger()
    data = json.loads(path.read_text(encoding="utf-8"))
    for key, default in empty_ledger().items():
        data.setdefault(key, default)
    return data


def save_ledger(path: Path, ledger: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    ledger["updated"] = date.today().isoformat()
    # Keep keys sorted and deterministic for clean git diffs.
    ledger["subsystems"] = dict(sorted(ledger.get("subsystems", {}).items()))
    ledger["history_checkpoints"] = sorted(
        ledger.get("history_checkpoints", []), key=lambda item: item["date"]
    )
    ledger["daily_metrics"] = sorted(
        ledger.get("daily_metrics", []), key=lambda item: item["date"]
    )
    path.write_text(
        json.dumps(ledger, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def validate_subsystem_grade(entry: dict[str, Any]) -> dict[str, Any]:
    """Validate and normalize an AI subsystem grade record."""
    pillars_in = entry.get("pillars")
    if not isinstance(pillars_in, dict):
        raise ValueError("Missing 'pillars' object")
    pillars = {k: int(round(float(pillars_in[k]))) for k in PILLAR_WEIGHTS}
    score = compute_weighted_pillar_score(pillars)
    debt = entry.get("tech_debt_pct")
    if debt is None:
        debt_val = round(max(0.0, 100.0 - score), 1)
    else:
        debt_val = round(float(debt), 1)
    if not (0.0 <= debt_val <= 100.0):
        raise ValueError(f"tech_debt_pct out of range: {debt_val}")

    debt_items_clean = []
    for item in entry.get("debt_items", [])[:5]:
        if isinstance(item, dict) and item.get("issue"):
            impact = str(item.get("impact", "medium")).lower()
            if impact not in ("high", "medium", "low"):
                impact = "medium"
            raw_file = str(item.get("file", "")).strip().replace("\\", "/")
            while raw_file.startswith("./") or raw_file.startswith("/"):
                raw_file = raw_file[2:] if raw_file.startswith("./") else raw_file[1:]
            # Normalize trailing :123 or :123-145 line citations to GitHub #L anchors.
            raw_file = re.sub(
                r":(\d+)(?:-(\d+))?$",
                lambda m: f"#L{m.group(1)}" + (f"-L{m.group(2)}" if m.group(2) else ""),
                raw_file,
            )
            debt_items_clean.append(
                {
                    "file": raw_file,
                    "issue": str(item["issue"]).strip(),
                    "impact": impact,
                }
            )

    strengths = [str(s).strip() for s in entry.get("strengths", [])[:4] if str(s).strip()]
    return {
        "tree_hash": str(entry["tree_hash"]),
        "graded_commit": str(entry.get("graded_commit", ""))[:10],
        "updated": str(
            entry.get("updated") or datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        ),
        "pillars": pillars,
        "score": score,
        "grade": score_to_grade(score),
        "tech_debt_pct": debt_val,
        "summary": str(entry.get("summary", "")).strip(),
        "strengths": strengths,
        "debt_items": debt_items_clean,
    }


def rollup_repo_health(
    snapshot: dict[str, Any], ledger: dict[str, Any]
) -> dict[str, Any]:
    """Compute SLOC-weighted overall Rust health, pillar scores, and hash freshness."""
    subs = snapshot["subsystems"]
    graded_map = ledger.get("subsystems", {})

    weighted_pillars = {k: 0.0 for k in PILLAR_WEIGHTS}
    weighted_score = 0.0
    weighted_debt = 0.0
    graded_weight = 0.0
    total_sloc = 0
    graded_sloc = 0
    verified_sloc = 0
    graded_count = 0
    verified_count = 0
    drifted_ids: list[str] = []
    ungraded_ids: list[str] = []

    for sub_id, meta in subs.items():
        sloc = meta["total_sloc"]
        total_sloc += sloc
        weight = max(250.0, meta["prod_sloc"] + 0.35 * meta["test_sloc"])
        rec = graded_map.get(sub_id)
        if not rec:
            ungraded_ids.append(sub_id)
            continue
        graded_count += 1
        graded_sloc += sloc
        is_exact = rec.get("tree_hash") == meta["tree_hash"]
        if is_exact:
            verified_count += 1
            verified_sloc += sloc
        else:
            drifted_ids.append(sub_id)

        graded_weight += weight
        for k in PILLAR_WEIGHTS:
            weighted_pillars[k] += float(rec["pillars"][k]) * weight
        weighted_score += float(rec["score"]) * weight
        weighted_debt += float(rec["tech_debt_pct"]) * weight

    if graded_weight > 0:
        final_pillars = {
            k: round(weighted_pillars[k] / graded_weight, 1) for k in PILLAR_WEIGHTS
        }
        score = round(weighted_score / graded_weight, 1)
        debt = round(weighted_debt / graded_weight, 1)
        grade = score_to_grade(score)
    else:
        final_pillars = {k: 0.0 for k in PILLAR_WEIGHTS}
        score = 0.0
        debt = 0.0
        grade = "N/A"

    return {
        "has_grades": graded_weight > 0,
        "score": score,
        "grade": grade,
        "tech_debt_pct": debt,
        "pillars": final_pillars,
        "subsystems_total": len(subs),
        "subsystems_graded": graded_count,
        "subsystems_verified": verified_count,
        "graded_sloc_pct": round(graded_sloc * 100.0 / max(1, total_sloc), 1),
        "verified_sloc_pct": round(verified_sloc * 100.0 / max(1, total_sloc), 1),
        "drifted_subsystems": drifted_ids,
        "ungraded_subsystems": ungraded_ids,
    }


def format_compact_loc(sloc: int) -> str:
    if sloc >= 1_000_000:
        return f"{sloc / 1_000_000:.2f}M"
    if sloc >= 1_000:
        return f"{sloc / 1_000:.0f}k"
    return str(sloc)


def _approx_text_px(text: str) -> int:
    """Estimate Verdana 11px text width in pixels for shields-style SVG badges."""
    narrow = set("iIl1|.,:;!'` ")
    wide = set("MW@#%&mQw")
    width = 0.0
    for ch in text:
        if ch in narrow:
            width += 4.2
        elif ch in wide:
            width += 8.8
        elif ch.isupper():
            width += 7.2
        else:
            width += 6.3
    return int(round(width)) + 12


def render_badge_svg(label: str, value: str, color: str, label_color: str = "#555") -> str:
    """Render a crisp, standalone shields.io-compatible flat 20px SVG badge."""
    lw = _approx_text_px(label)
    vw = _approx_text_px(value)
    tw = lw + vw
    lx = round(lw / 2.0, 1) * 10
    vx = round((lw + vw / 2.0), 1) * 10
    esc_label = html.escape(label)
    esc_val = html.escape(value)
    esc_title = html.escape(f"{label}: {value}")
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{tw}" height="20" '
        f'role="img" aria-label="{esc_title}">\n'
        f"  <title>{esc_title}</title>\n"
        '  <linearGradient id="s" x2="0" y2="100%">\n'
        '    <stop offset="0" stop-color="#bbb" stop-opacity=".1"/>\n'
        '    <stop offset="1" stop-opacity=".1"/>\n'
        "  </linearGradient>\n"
        f'  <clipPath id="r"><rect width="{tw}" height="20" rx="3" fill="#fff"/></clipPath>\n'
        '  <g clip-path="url(#r)">\n'
        f'    <rect width="{lw}" height="20" fill="{label_color}"/>\n'
        f'    <rect x="{lw}" width="{vw}" height="20" fill="{color}"/>\n'
        f'    <rect width="{tw}" height="20" fill="url(#s)"/>\n'
        "  </g>\n"
        '  <g fill="#fff" text-anchor="middle" '
        'font-family="Verdana,Geneva,DejaVu Sans,sans-serif" text-rendering="geometricPrecision" '
        'font-size="110">\n'
        f'    <text aria-hidden="true" x="{int(lx)}" y="150" fill="#010101" fill-opacity=".3" '
        f'transform="scale(.1)">{esc_label}</text>\n'
        f'    <text x="{int(lx)}" y="140" transform="scale(.1)" fill="#fff">{esc_label}</text>\n'
        f'    <text aria-hidden="true" x="{int(vx)}" y="150" fill="#010101" fill-opacity=".3" '
        f'transform="scale(.1)">{esc_val}</text>\n'
        f'    <text x="{int(vx)}" y="140" transform="scale(.1)" fill="#fff">{esc_val}</text>\n'
        "  </g>\n"
        "</svg>\n"
    )


def _health_badge_color(score: float, has_grades: bool) -> str:
    if not has_grades:
        return "#6e7681"
    if score >= 87.0:
        return "#2ea043"
    if score >= 80.0:
        return "#3fb950"
    if score >= 73.0:
        return "#d29922"
    return "#da3633"


def _debt_badge_color(debt_pct: float, has_grades: bool) -> str:
    if not has_grades:
        return "#6e7681"
    if debt_pct <= 15.0:
        return "#2ea043"
    if debt_pct <= 22.0:
        return "#3fb950"
    if debt_pct <= 30.0:
        return "#d29922"
    return "#da3633"


def _fmt_short_date(iso_date: str) -> str:
    months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    parts = iso_date.split("-")
    if len(parts) == 3:
        try:
            m = int(parts[1])
            d = int(parts[2])
            if 1 <= m <= 12:
                return f"{months[m - 1]} {d}"
        except ValueError:
            pass
    return iso_date


def _stat_cell_svg(
    x: float, y: float, value: str, label: str, detail: str, value_color: str = "#111827"
) -> str:
    return (
        f'<text x="{x:.1f}" y="{y:.1f}" fill="{value_color}" font-size="21" font-weight="700">{html.escape(value)}</text>'
        f'<text x="{x:.1f}" y="{y + 18:.1f}" fill="#1f2937" font-size="12.5" font-weight="500">{html.escape(label)}</text>'
        f'<text x="{x:.1f}" y="{y + 34:.1f}" fill="#6b7280" font-size="11.5">{html.escape(detail)}</text>'
    )


def render_repo_stats_svg(payload: dict[str, Any]) -> str:
    """Render a minimal, light-mode README figure: 1 Lines-of-Rust graph + 2x3 factual grid."""
    s = payload["summary"]
    daily = payload.get("daily_metrics") or []
    r = s.get("ratchets") or {}

    total_str = format_compact_loc(s["total_sloc"])
    prod_str = format_compact_loc(s["prod_sloc"])
    test_str = format_compact_loc(s["test_sloc"])
    font = "-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif"

    # Single full-width chart: Lines of Rust over the last 150 calendar days (x: 62..846, y: 56..266)
    x0, x1, y0, y1 = 62.0, 846.0, 56.0, 266.0
    pw, ph = x1 - x0, y1 - y0

    dated_pts: list[tuple[date, dict[str, Any]]] = []
    for pt in daily:
        try:
            dated_pts.append((date.fromisoformat(pt["date"]), pt))
        except (KeyError, ValueError):
            continue
    dated_pts.sort(key=lambda pair: pair[0])
    if dated_pts:
        latest_day = dated_pts[-1][0]
        cutoff_ord = latest_day.toordinal() - 150
        dated_pts = [(d, pt) for d, pt in dated_pts if d.toordinal() >= cutoff_ord]

    max_sloc = max([pt["total_sloc"] for _, pt in dated_pts] + [s["total_sloc"], 100_000])
    step_m = 500_000
    ceil_sloc = ((int(max_sloc * 1.05) + step_m - 1) // step_m) * step_m

    chart_elems: list[str] = []
    num_ticks = 4
    for i in range(num_ticks + 1):
        frac = i / num_ticks
        val = int(round(ceil_sloc * frac))
        yy = y1 - frac * ph
        lbl = "0" if val == 0 else format_compact_loc(val).replace(".00M", "M").replace(".50M", ".5M")
        stroke = "#cbd5e1" if i == 0 else "#f1f5f9"
        chart_elems.append(
            f'<line x1="{x0:.1f}" y1="{yy:.1f}" x2="{x1:.1f}" y2="{yy:.1f}" stroke="{stroke}" stroke-width="1"/>'
        )
        chart_elems.append(
            f'<text x="{x0 - 10:.1f}" y="{yy + 3.5:.1f}" text-anchor="end" fill="#6b7280" font-size="11">{html.escape(lbl)}</text>'
        )

    if len(dated_pts) >= 2:
        d_min = dated_pts[0][0]
        d_max = dated_pts[-1][0]
        span_days = max(1, (d_max - d_min).days)

        def x_of_day(d_val: date) -> float:
            return x0 + ((d_val - d_min).days / span_days) * pw

        tot_pts = []
        eng_pts = []
        for d_val, pt in dated_pts:
            xx = x_of_day(d_val)
            yt = y1 - (min(ceil_sloc, pt["total_sloc"]) / ceil_sloc) * ph
            ye = y1 - (min(ceil_sloc, pt["prod_sloc"]) / ceil_sloc) * ph
            tot_pts.append((xx, yt))
            eng_pts.append((xx, ye))
        tot_d = " ".join(f"{'M' if i == 0 else 'L'}{x:.1f},{y:.1f}" for i, (x, y) in enumerate(tot_pts))
        tot_area = f"{tot_d} L{tot_pts[-1][0]:.1f},{y1:.1f} L{tot_pts[0][0]:.1f},{y1:.1f} Z"
        eng_d = " ".join(f"{'M' if i == 0 else 'L'}{x:.1f},{y:.1f}" for i, (x, y) in enumerate(eng_pts))
        chart_elems.append(f'<path d="{tot_area}" fill="#2563eb" fill-opacity="0.07"/>')
        chart_elems.append(
            f'<path d="{tot_d}" fill="none" stroke="#2563eb" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
        )
        chart_elems.append(
            f'<path d="{eng_d}" fill="none" stroke="#64748b" stroke-width="1.6" stroke-dasharray="4,3" stroke-linecap="round" stroke-linejoin="round"/>'
        )

        # True calendar-date month ticks placed at each YYYY-MM-01 inside [d_min, d_max].
        months_names = ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        cur_y, cur_m = d_min.year, d_min.month
        if d_min.day > 1:
            cur_m += 1
            if cur_m > 12:
                cur_m = 1
                cur_y += 1
        last_label_x = -999.0
        while True:
            m_start = date(cur_y, cur_m, 1)
            if m_start > d_max:
                break
            xx = x_of_day(m_start)
            if xx - last_label_x >= 55.0:
                chart_elems.append(
                    f'<line x1="{xx:.1f}" y1="{y1:.1f}" x2="{xx:.1f}" y2="{y1 + 4:.1f}" stroke="#cbd5e1" stroke-width="1"/>'
                )
                chart_elems.append(
                    f'<text x="{xx:.1f}" y="{y1 + 17:.1f}" text-anchor="middle" fill="#6b7280" font-size="11">{months_names[cur_m]}</text>'
                )
                last_label_x = xx
            cur_m += 1
            if cur_m > 12:
                cur_m = 1
                cur_y += 1

    layer_viol = r.get("layer_exceptions")
    layer_suffix = f" · {layer_viol} layer violations" if layer_viol is not None else ""

    hot_knots = r.get("hot_knots")
    cold_knots = r.get("cold_knots")
    if hot_knots is not None and cold_knots is not None:
        knots_val = f"{hot_knots + cold_knots:,}"
    else:
        knots_val = "—"

    panic_pins = r.get("outside_panic_pins")
    panic_val = f"{panic_pins:,}" if panic_pins is not None else f"{s['prod_unwraps']:,}"

    crates_n = s.get("workspace_crates", 0)
    crates_val = f"{crates_n} crates" if crates_n else f"{s['subsystems_count']} areas"
    captures = s.get("retail_captures", 0)
    tests_detail = (
        f"{s.get('test_share_pct', 0.0):.0f}% of code · {captures:,} retail captures"
        if captures
        else f"{s.get('test_share_pct', 0.0):.0f}% of codebase ({test_str} lines)"
    )

    div1_y = y1 + 34.0
    row1_hdr_y = div1_y + 22.0
    row1_val_y = row1_hdr_y + 27.0
    div2_y = row1_val_y + 51.0
    row2_hdr_y = div2_y + 22.0
    row2_val_y = row2_hdr_y + 27.0
    total_h = int(row2_val_y + 53.0)

    cells_svg = "".join(
        [
            # Row 1: Engine & Verification (3 spacious columns)
            f'<text x="32" y="{row1_hdr_y:.0f}" fill="#6b7280" font-size="11" font-weight="600" letter-spacing="0.05em">ENGINE &amp; VERIFICATION</text>',
            _stat_cell_svg(
                32.0,
                row1_val_y,
                f"{s.get('test_fns', 0):,}",
                "Automated Rust tests",
                tests_detail,
            ),
            _stat_cell_svg(
                314.0,
                row1_val_y,
                crates_val,
                "Workspace architecture",
                f"{s['files']:,} Rust files{layer_suffix}",
            ),
            _stat_cell_svg(
                596.0,
                row1_val_y,
                f"{s.get('safe_files_pct', 0.0):.1f}%",
                "Safe Rust files",
                f"{s['unsafe_blocks']:,} unsafe blocks in {prod_str} engine lines",
            ),
            f'<line x1="32" y1="{div2_y:.0f}" x2="848" y2="{div2_y:.0f}" stroke="#f1f5f9" stroke-width="1"/>',
            # Row 2: Technical Debt (3 spacious columns, all CI-tracked toward 0)
            f'<text x="32" y="{row2_hdr_y:.0f}" fill="#6b7280" font-size="11" font-weight="600" letter-spacing="0.05em">TECHNICAL DEBT</text>',
            f'<text x="848" y="{row2_hdr_y:.0f}" text-anchor="end" fill="#6b7280" font-size="11">CI-tracked toward 0</text>',
            _stat_cell_svg(
                32.0,
                row2_val_y,
                f"{s['large_files_3000']:,}",
                "Oversized files",
                f"≥ 3,000 lines ({s['large_files_1500']:,} ≥ 1,500 lines)",
            ),
            _stat_cell_svg(
                314.0,
                row2_val_y,
                knots_val,
                "Coupled sim functions",
                "Take whole simulation state (target 0)",
            ),
            _stat_cell_svg(
                596.0,
                row2_val_y,
                panic_val,
                "Input-parser panic pins",
                "INI, map & net readers (target 0)",
            ),
        ]
    )

    title_attr = html.escape(
        f"VERA20K repository statistics: {total_str} lines of Rust, {s.get('test_fns', 0):,} tests, {s.get('safe_files_pct', 0.0):.1f}% safe files, {s['large_files_3000']} files over 3,000 lines"
    )
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="880" height="{total_h}" viewBox="0 0 880 {total_h}" role="img" aria-label="{title_attr}">
  <title>{title_attr}</title>
  <rect x="0.5" y="0.5" width="879" height="{total_h - 1}" rx="8" fill="#ffffff" stroke="#e5e7eb" stroke-width="1"/>
  <g font-family="{font}">
    <!-- Header & single Lines-of-Rust chart -->
    <text x="32" y="36" fill="#111827" font-size="18" font-weight="700">{html.escape(total_str)}</text>
    <text x="92" y="36" fill="#4b5563" font-size="13">lines of Rust ({html.escape(prod_str)} engine · {html.escape(test_str)} tests · last 150 days)</text>

    <line x1="686" y1="32" x2="702" y2="32" stroke="#2563eb" stroke-width="2"/>
    <text x="708" y="36" fill="#4b5563" font-size="11.5">Total</text>
    <line x1="752" y1="32" x2="768" y2="32" stroke="#64748b" stroke-width="1.6" stroke-dasharray="4,3"/>
    <text x="774" y="36" fill="#4b5563" font-size="11.5">Engine only</text>

    {"".join(chart_elems)}

    <line x1="32" y1="{div1_y:.0f}" x2="848" y2="{div1_y:.0f}" stroke="#e5e7eb" stroke-width="1"/>
    {cells_svg}
  </g>
</svg>
"""


def build_stats_site(
    repo_root: Path,
    *,
    docs_root: Path | None = None,
    ledger_path: Path | None = None,
) -> dict[str, Any]:
    """Build docs/stats/index.html, stats-data.json, and badges/*.svg."""
    d_root = docs_root or (repo_root / "docs")
    out_dir = d_root / "stats"
    l_path = ledger_path or (out_dir / "rust-grades.json")

    snapshot = scan_worktree(repo_root)
    ledger = load_ledger(l_path)
    health = rollup_repo_health(snapshot, ledger)

    # Merge per-subsystem live metrics + AI grade entries for the frontend payload.
    graded_map = ledger.get("subsystems", {})
    subsystems_list: list[dict[str, Any]] = []
    debt_items_total = 0
    for sub_id, meta in snapshot["subsystems"].items():
        rec = graded_map.get(sub_id)
        if rec:
            status = "verified" if rec.get("tree_hash") == meta["tree_hash"] else "drifted"
            debt_items_total += len(rec.get("debt_items", []))
            grade_payload = {
                "status": status,
                "score": rec["score"],
                "grade": rec["grade"],
                "tech_debt_pct": rec["tech_debt_pct"],
                "pillars": rec["pillars"],
                "summary": rec.get("summary", ""),
                "strengths": rec.get("strengths", []),
                "debt_items": rec.get("debt_items", []),
                "graded_commit": rec.get("graded_commit", ""),
                "updated": rec.get("updated", ""),
            }
        else:
            grade_payload = {
                "status": "ungraded",
                "score": None,
                "grade": "—",
                "tech_debt_pct": None,
                "pillars": None,
                "summary": "",
                "strengths": [],
                "debt_items": [],
                "graded_commit": "",
                "updated": "",
            }
        subsystems_list.append({**meta, "ai": grade_payload})

    # Ensure today's HEAD point is reflected on the daily chart and checkpoint curve.
    daily_series = list(ledger.get("daily_metrics", []))
    head_sum = snapshot["summary"]
    today_point = {
        "date": head_sum["date"],
        "commit": head_sum["commit"],
        "files": head_sum["files"],
        "prod_sloc": head_sum["prod_sloc"],
        "test_sloc": head_sum["test_sloc"],
        "total_sloc": head_sum["total_sloc"],
        "unsafe_blocks": head_sum["unsafe_blocks"],
        "unwrap_per_1k": head_sum["unwrap_per_1k"],
        "large_files_1500": head_sum["large_files_1500"],
    }
    if not daily_series or daily_series[-1]["date"] < today_point["date"]:
        daily_series.append(today_point)
    elif daily_series[-1]["date"] == today_point["date"]:
        daily_series[-1] = today_point

    checkpoints = list(ledger.get("history_checkpoints", []))
    if health["has_grades"]:
        fully_verified = (
            health["subsystems_verified"] == health["subsystems_total"]
            and health["subsystems_total"] > 0
        )
        default_note = (
            f"Full {health['subsystems_total']}-subsystem AI audit at HEAD ({head_sum['commit']})."
            if fully_verified
            else (
                f"Live rollup at HEAD ({head_sum['commit']}): "
                f"{health['subsystems_verified']}/{health['subsystems_total']} subsystems "
                f"hash-verified ({health['verified_sloc_pct']}% SLOC)."
            )
        )
        head_cp = {
            "date": head_sum["date"],
            "commit": head_sum["commit"],
            "prod_sloc": head_sum["prod_sloc"],
            "test_sloc": head_sum["test_sloc"],
            "score": health["score"],
            "grade": health["grade"],
            "tech_debt_pct": health["tech_debt_pct"],
            "pillars": health["pillars"],
            "note": default_note,
        }
        if not checkpoints or checkpoints[-1]["date"] < head_cp["date"]:
            checkpoints.append(head_cp)
        elif checkpoints[-1]["date"] == head_cp["date"]:
            existing_note = checkpoints[-1].get("note")
            if (
                fully_verified
                and existing_note
                and not existing_note.startswith("Full ")
                and not existing_note.startswith("Live rollup ")
            ):
                head_cp["note"] = existing_note
            checkpoints[-1] = head_cp

    pillars_meta = [
        {
            "key": k,
            "weight": int(round(w * 100)),
            "label": PILLAR_LABELS[k][0],
            "description": PILLAR_LABELS[k][1],
            "score": health["pillars"].get(k, 0.0),
        }
        for k, w in PILLAR_WEIGHTS.items()
    ]

    payload = {
        "generated": date.today().isoformat(),
        "rubric_version": ledger.get("rubric_version", 1),
        "summary": head_sum,
        "health": {**health, "debt_items_total": debt_items_total},
        "pillars": pillars_meta,
        "subsystems": subsystems_list,
        "daily_metrics": daily_series,
        "history_checkpoints": checkpoints,
    }

    out_dir.mkdir(parents=True, exist_ok=True)
    badges_dir = out_dir / "badges"
    badges_dir.mkdir(parents=True, exist_ok=True)

    loc_str = f"{format_compact_loc(head_sum['total_sloc'])} LoC"
    (badges_dir / "rust-loc.svg").write_text(
        render_badge_svg("Rust", loc_str, "#d96b27"), encoding="utf-8", newline="\n"
    )
    if health["has_grades"]:
        health_val = f"{health['grade']} ({health['score']:.0f}/100)"
        debt_val = f"{health['tech_debt_pct']:.0f}%"
    else:
        health_val = "pending"
        debt_val = "pending"

    (badges_dir / "rust-health.svg").write_text(
        render_badge_svg(
            "Rust Health",
            health_val,
            _health_badge_color(health["score"], health["has_grades"]),
        ),
        encoding="utf-8",
        newline="\n",
    )
    (badges_dir / "tech-debt.svg").write_text(
        render_badge_svg(
            "Tech Debt",
            debt_val,
            _debt_badge_color(health["tech_debt_pct"], health["has_grades"]),
        ),
        encoding="utf-8",
        newline="\n",
    )
    (out_dir / "repo-stats.svg").write_text(
        render_repo_stats_svg(payload),
        encoding="utf-8",
        newline="\n",
    )

    (out_dir / "stats-data.json").write_text(
        json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    shell_html = SHELL_TEMPLATE.read_text(encoding="utf-8")
    # Escape '<' as \u003c (standard RFC 8259 JSON) so neither </script> nor <!-- can
    # interact with the HTML5 script tokenizer.
    safe_json = json.dumps(payload, ensure_ascii=False).replace("<", "\\u003c")
    rendered_html = shell_html.replace("__VERA20K_STATS_PAYLOAD__", safe_json)
    (out_dir / "index.html").write_text(rendered_html, encoding="utf-8", newline="\n")
    return payload


def build_checkpoint_pack(repo_root: Path, rev: str) -> dict[str, Any]:
    """Assemble deterministic metrics + representative code hotspots for a commit."""
    with GitBlobScanner(repo_root) as scanner:
        snap = scanner.scan_commit(rev, detailed=True)
        entries = scanner.list_rust_blobs(snap["summary"]["full_commit"])
        blob_map = dict(entries)

        # Pick top 8 largest subsystems and extract brief code samples from their top hotspot.
        top_subs = sorted(
            snap["subsystems"].values(),
            key=lambda s: s["prod_sloc"],
            reverse=True,
        )[:10]
        samples = []
        for sub in top_subs:
            if not sub["hotspots"]:
                continue
            top_file = sub["hotspots"][0]["file"]
            sha = blob_map.get(top_file)
            excerpt = ""
            if sha:
                text = scanner.read_blob(sha).decode("utf-8", errors="replace")
                excerpt_lines = text.splitlines()[:45]
                excerpt = "\n".join(excerpt_lines)
            samples.append(
                {
                    "subsystem": sub["id"],
                    "prod_sloc": sub["prod_sloc"],
                    "test_sloc": sub["test_sloc"],
                    "unwrap_per_1k": sub["unwrap_per_1k"],
                    "unsafe_blocks": sub["unsafe_blocks"],
                    "large_files_1500": sub["large_files_1500"],
                    "hotspot_file": top_file,
                    "hotspot_lines": sub["hotspots"][0]["raw_lines"],
                    "hotspot_head": excerpt,
                }
            )
    return {"summary": snap["summary"], "top_subsystems": samples}


def _cmd_scan(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    if args.rev is None:
        snap = scan_worktree(repo)
    else:
        with GitBlobScanner(repo) as scanner:
            snap = scanner.scan_commit(args.rev)
    if args.json:
        print(json.dumps(snap, indent=2, ensure_ascii=False))
    else:
        s = snap["summary"]
        print(
            f"Commit {s['commit']} ({s['date']}): {s['files']:,} .rs files across "
            f"{s['subsystems_count']} subsystems"
        )
        print(
            f"  SLOC: {s['total_sloc']:,} total ({s['prod_sloc']:,} engine/prod + "
            f"{s['test_sloc']:,} test; {s['raw_lines']:,} raw lines)"
        )
        print(
            f"  Hygiene: {s['unsafe_blocks']} unsafe blocks ({s['unsafe_per_10k']}/10k), "
            f"{s['prod_unwraps']} prod unwraps ({s['unwrap_per_1k']}/1k), "
            f"{s['large_files_1500']} files >=1500 lines"
        )
    return 0


def _cmd_drift(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    ledger_path = Path(args.ledger).resolve() if args.ledger else repo / "docs/stats/rust-grades.json"
    snap = scan_worktree(repo)
    ledger = load_ledger(ledger_path)
    graded = ledger.get("subsystems", {})

    drifted = []
    for sub_id, meta in sorted(snap["subsystems"].items()):
        rec = graded.get(sub_id)
        if rec is None or rec.get("tree_hash") != meta["tree_hash"]:
            drifted.append(
                {
                    "status": "ungraded" if rec is None else "drifted",
                    **meta,
                }
            )
    out = {
        "commit": snap["summary"]["commit"],
        "date": snap["summary"]["date"],
        "total_subsystems": len(snap["subsystems"]),
        "needs_grading_count": len(drifted),
        "subsystems": drifted,
    }
    print(json.dumps(out, indent=2, ensure_ascii=False))
    return 0


def _cmd_backfill_daily(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    ledger_path = Path(args.ledger).resolve() if args.ledger else repo / "docs/stats/rust-grades.json"
    ledger = load_ledger(ledger_path)
    existing_by_date = (
        {} if args.force else {row["date"]: row for row in ledger.get("daily_metrics", [])}
    )

    commits = daily_commits(repo, args.days, args.ref)
    scanned = 0
    with GitBlobScanner(repo) as scanner:
        for day_str, sha in commits:
            prev = existing_by_date.get(day_str)
            if prev and prev.get("commit") == sha[:10] and not args.force:
                continue
            snap = scanner.scan_commit(sha, detailed=False)
            s = snap["summary"]
            existing_by_date[day_str] = {
                "date": day_str,
                "commit": s["commit"],
                "files": s["files"],
                "prod_sloc": s["prod_sloc"],
                "test_sloc": s["test_sloc"],
                "total_sloc": s["total_sloc"],
                "unsafe_blocks": s["unsafe_blocks"],
                "unwrap_per_1k": s["unwrap_per_1k"],
                "large_files_1500": s["large_files_1500"],
            }
            scanned += 1
    ledger["daily_metrics"] = sorted(existing_by_date.values(), key=lambda r: r["date"])
    save_ledger(ledger_path, ledger)
    print(
        f"Updated {ledger_path}: {len(ledger['daily_metrics'])} daily points "
        f"({scanned} newly scanned)."
    )
    return 0


def _cmd_checkpoints(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    ledger_path = Path(args.ledger).resolve() if args.ledger else repo / "docs/stats/rust-grades.json"
    ledger = load_ledger(ledger_path)
    done_commits = {cp["commit"] for cp in ledger.get("history_checkpoints", [])}
    daily = daily_commits(repo, args.days, args.ref)
    picked = select_checkpoints(daily, args.step_days)
    items = []
    for day_str, sha in picked:
        short = sha[:10]
        if args.missing_only and short in done_commits:
            continue
        pack = build_checkpoint_pack(repo, sha) if args.with_packs else None
        items.append({"date": day_str, "commit": short, "full_commit": sha, "pack": pack})
    print(json.dumps({"count": len(items), "checkpoints": items}, indent=2, ensure_ascii=False))
    return 0


def _cmd_record(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    ledger_path = Path(args.ledger).resolve() if args.ledger else repo / "docs/stats/rust-grades.json"
    ledger = load_ledger(ledger_path)
    raw_in = (
        Path(args.input).read_text(encoding="utf-8")
        if args.input and args.input != "-"
        else sys.stdin.read()
    )
    payload = json.loads(raw_in)

    sub_updates = payload.get("subsystems", {})
    if isinstance(sub_updates, list):
        sub_updates = {item["id"]: item for item in sub_updates}
    for sub_id, entry in sub_updates.items():
        if sub_id not in SUBSYSTEM_CATALOG:
            raise ValueError(f"Unknown subsystem id: {sub_id}")
        ledger["subsystems"][sub_id] = validate_subsystem_grade(entry)

    cp_by_date = (
        {}
        if getattr(args, "replace_checkpoints", False)
        else {cp["date"]: cp for cp in ledger.get("history_checkpoints", [])}
    )
    for cp in payload.get("history_checkpoints", []):
        pillars = {k: int(round(float(cp["pillars"][k]))) for k in PILLAR_WEIGHTS}
        score = compute_weighted_pillar_score(pillars)
        debt = round(float(cp.get("tech_debt_pct", max(0.0, 100.0 - score))), 1)
        cp_by_date[str(cp["date"])] = {
            "date": str(cp["date"]),
            "commit": str(cp["commit"])[:10],
            "prod_sloc": int(cp["prod_sloc"]),
            "test_sloc": int(cp["test_sloc"]),
            "score": score,
            "grade": score_to_grade(score),
            "tech_debt_pct": debt,
            "pillars": pillars,
            "note": str(cp.get("note", "")).strip(),
        }
    ledger["history_checkpoints"] = sorted(cp_by_date.values(), key=lambda r: r["date"])
    save_ledger(ledger_path, ledger)
    print(
        f"Recorded {len(sub_updates)} subsystem grade(s) and "
        f"{len(payload.get('history_checkpoints', []))} checkpoint(s) into {ledger_path}."
    )
    return 0


def _cmd_build(args: argparse.Namespace) -> int:
    repo = Path(args.repo).resolve()
    docs_root = Path(args.docs_root).resolve() if args.docs_root else None
    ledger_path = Path(args.ledger).resolve() if args.ledger else None
    payload = build_stats_site(repo, docs_root=docs_root, ledger_path=ledger_path)
    h = payload["health"]
    s = payload["summary"]
    print(
        f"Built stats site: {s['total_sloc']:,} SLOC | Grade {h['grade']} ({h['score']}/100) | "
        f"Tech Debt {h['tech_debt_pct']}% | Verified {h['verified_sloc_pct']}% SLOC"
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--repo", default=str(REPO_ROOT), help="Repository root path")
    sub = p.add_subparsers(dest="cmd", required=True)

    p_scan = sub.add_parser("scan", help="Scan Rust metrics at working tree or git revision")
    p_scan.add_argument("--rev", help="Git revision to scan (defaults to working tree)")
    p_scan.add_argument("--json", action="store_true", help="Output full JSON snapshot")
    p_scan.set_defaults(func=_cmd_scan)

    p_drift = sub.add_parser("drift", help="List ungraded or hash-drifted subsystems at HEAD")
    p_drift.add_argument("--ledger", help="Path to rust-grades.json")
    p_drift.set_defaults(func=_cmd_drift)

    p_bf = sub.add_parser("backfill-daily", help="Scan 1 commit/day of deterministic Rust metrics")
    p_bf.add_argument("--days", type=int, default=150, help="Lookback window in days")
    p_bf.add_argument("--ref", default="HEAD", help="Git ref to walk")
    p_bf.add_argument("--ledger", help="Path to rust-grades.json")
    p_bf.add_argument("--force", action="store_true", help="Rescan already-recorded dates")
    p_bf.set_defaults(func=_cmd_backfill_daily)

    p_cp = sub.add_parser("checkpoints", help="List historical commits for AI checkpoint grading")
    p_cp.add_argument("--days", type=int, default=150)
    p_cp.add_argument("--step-days", type=int, default=10)
    p_cp.add_argument("--ref", default="HEAD")
    p_cp.add_argument("--ledger", help="Path to rust-grades.json")
    p_cp.add_argument("--missing-only", action="store_true")
    p_cp.add_argument("--with-packs", action="store_true")
    p_cp.set_defaults(func=_cmd_checkpoints)

    p_rec = sub.add_parser("record", help="Merge validated AI JSON grades into rust-grades.json")
    p_rec.add_argument("--input", default="-", help="JSON file path or '-' for stdin")
    p_rec.add_argument("--ledger", help="Path to rust-grades.json")
    p_rec.add_argument(
        "--replace-checkpoints",
        action="store_true",
        help="Replace existing history_checkpoints instead of merging by date",
    )
    p_rec.set_defaults(func=_cmd_record)

    p_bld = sub.add_parser("build", help="Generate docs/stats/index.html, JSON, and SVG badges")
    p_bld.add_argument("--docs-root", help="Override docs/ output root")
    p_bld.add_argument("--ledger", help="Override rust-grades.json input path")
    p_bld.set_defaults(func=_cmd_build)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
