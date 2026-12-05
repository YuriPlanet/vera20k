"""Plan the fast PR CI gate (.github/workflows/pr-fast.yml) from changed paths.

Decides whether Rust and Python-tool checks need to run and maps changed `src/`
files to their focused test groups through `tools.group_tests` so PR CI reuses
the same `[package.metadata.test-groups]` table as local `tools.cargo_run`.
Standard library only; Python >= 3.12.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import subprocess

from tools import group_tests

# Cap diff-scoped test groups per crate so wide refactors stay fast on PRs and
# fall back to clippy + architecture guards + frozen save checks.
MAX_DIFF_GROUPS = 2

# Matches `WORKSPACE_CORE_FEATURES` in `tools/cargo_run.py` so `vera20k-core`
# test builds keep the same dependency feature graph as the workspace build.
CORE_BASE_FEATURES = ('dev-overlays', 'test-support')

# Client groups always compiled for architecture_guards and release_save_tests.
CLIENT_GUARD_GROUPS = ('root', 'app')

RUST_EXACT_PATHS = frozenset({
    'Cargo.toml',
    'Cargo.lock',
    'build.rs',
    'clippy.toml',
    'src/Cargo.toml',
    '.github/workflows/pr-fast.yml',
    'tools/pr_fast_plan.py',
    'tools/group_tests.py',
})

RUST_PREFIXES = (
    'src/',
    'gui/',
    'services/',
    'wasm-ext/',
    'android/lib_main/',
    'android/lib_mappic/',
    'tools/save_compatibility/fixtures/',
)

PYTHON_TOOL_EXACT_PATHS = frozenset({
    '.github/workflows/pr-fast.yml',
})

PYTHON_TOOL_PREFIXES = (
    'tools/',
    '.agents/skills/',
)

# Files that affect whole-crate behavior rather than one narrow test group.
WIDE_RUST_FILES = frozenset({
    'Cargo.toml',
    'Cargo.lock',
    'build.rs',
    'src/Cargo.toml',
    'src/core_lib.rs',
    'src/core_build.rs',
    'src/lib.rs',
    'src/main.rs',
    'src/test_group_cfgs.rs',
})


@dataclass(frozen=True)
class FastPlan:
    run_rust: bool
    run_python_tools: bool
    core_groups: tuple[str, ...]
    client_groups: tuple[str, ...]
    core_test_features: str
    core_diff_filters: tuple[str, ...]
    client_guard_features: str
    client_diff_filters: tuple[str, ...]
    notes: tuple[str, ...]

    def to_dict(self) -> dict[str, object]:
        return {
            'run_rust': self.run_rust,
            'run_python_tools': self.run_python_tools,
            'core_groups': list(self.core_groups),
            'client_groups': list(self.client_groups),
            'core_test_features': self.core_test_features,
            'core_diff_filters': list(self.core_diff_filters),
            'client_guard_features': self.client_guard_features,
            'client_diff_filters': list(self.client_diff_filters),
            'notes': list(self.notes),
        }

    def github_outputs(self) -> dict[str, str]:
        return {
            'run_rust': 'true' if self.run_rust else 'false',
            'run_python_tools': 'true' if self.run_python_tools else 'false',
            'core_test_features': self.core_test_features,
            'core_diff_filters': ' '.join(self.core_diff_filters),
            'client_guard_features': self.client_guard_features,
            'client_diff_filters': ' '.join(self.client_diff_filters),
        }


def _normalize(path: str) -> str:
    normalized = path.strip().replace('\\', '/')
    while normalized.startswith('./'):
        normalized = normalized[2:]
    return normalized


def _is_rust_path(path: str) -> bool:
    return path in RUST_EXACT_PATHS or path.startswith(RUST_PREFIXES)


def _is_python_tool_path(path: str) -> bool:
    return path in PYTHON_TOOL_EXACT_PATHS or path.startswith(PYTHON_TOOL_PREFIXES)


def _crate_and_group(rel_path: str, crates: dict[str, group_tests.Crate]) -> tuple[str, str] | None:
    if not (rel_path.startswith('src/') and rel_path.endswith('.rs')):
        return None
    parts = Path(rel_path).parts
    if len(parts) < 2:
        return None
    top = parts[1].removesuffix('.rs')
    for crate in crates.values():
        if top in crate.top_modules:
            mod = group_tests.module_path(Path(rel_path))
            group = crate.group_of(mod)
            return (crate.package, group) if group is not None else None
    return None


def _libtest_filter(prefix: str) -> str:
    """Turn a test-group prefix into a libtest filter without substring collisions.

    Complete module segments get a trailing `::` so e.g. `ui` becomes `ui::`
    instead of matching `build` or `quick` in other compiled test groups.
    Partial name prefixes (`browser_`, `render::a`) stay unchanged.
    """
    if prefix.endswith('_') or prefix.endswith('::'):
        return prefix
    last_segment = prefix.rsplit('::', 1)[-1]
    if len(last_segment) == 1:
        return prefix
    return f'{prefix}::'


def _filters_for_groups(crate: group_tests.Crate, groups: tuple[str, ...]) -> tuple[str, ...]:
    wanted = set(groups)
    return tuple(sorted({_libtest_filter(prefix) for prefix, group in crate.prefixes if group in wanted}))


def plan_for_files(
    root: Path,
    changed_files: list[str] | None,
    *,
    run_all: bool = False,
    crates: dict[str, group_tests.Crate] | None = None,
) -> FastPlan:
    """Compute the fast PR gate plan from changed repo-relative paths.

    Passing `changed_files=None` (e.g. when git diff could not run) or
    `run_all=True` falls back safely to running both Rust and Python tool checks
    without narrow diff-scoped test groups.
    """
    crates = crates or group_tests.load(root)
    base_client_features = ','.join([
        group_tests.FOCUS_FEATURE,
        *(group_tests.feature(g) for g in CLIENT_GUARD_GROUPS),
    ])

    if run_all or changed_files is None:
        reason = 'full fast-gate run requested' if run_all else 'changed file list unavailable; defaulting to full fast gate'
        return FastPlan(
            run_rust=True,
            run_python_tools=True,
            core_groups=(),
            client_groups=(),
            core_test_features='',
            core_diff_filters=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=(reason,),
        )

    paths = sorted({_normalize(p) for p in changed_files if p.strip()})
    run_rust = any(_is_rust_path(p) for p in paths)
    run_python_tools = any(_is_python_tool_path(p) for p in paths)
    notes: list[str] = []

    if not run_rust:
        notes.append('no Rust/save-fixture paths changed; skipping Rust gate')
        return FastPlan(
            run_rust=False,
            run_python_tools=run_python_tools,
            core_groups=(),
            client_groups=(),
            core_test_features='',
            core_diff_filters=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=tuple(notes),
        )

    wide_touch = sorted(p for p in paths if p in WIDE_RUST_FILES)
    if wide_touch:
        notes.append(f'wide Rust config/root changed ({", ".join(wide_touch)}); skipping diff-scoped test groups')
        return FastPlan(
            run_rust=True,
            run_python_tools=run_python_tools,
            core_groups=(),
            client_groups=(),
            core_test_features='',
            core_diff_filters=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=tuple(notes),
        )

    core_found: set[str] = set()
    client_found: set[str] = set()
    for rel in paths:
        owner = _crate_and_group(rel, crates)
        if owner is None:
            continue
        package, group = owner
        if package == 'vera20k-core':
            core_found.add(group)
        elif package == 'vera20k':
            client_found.add(group)

    core_groups: tuple[str, ...] = ()
    core_test_features = ''
    core_diff_filters: tuple[str, ...] = ()
    if 1 <= len(core_found) <= MAX_DIFF_GROUPS:
        core_groups = tuple(sorted(core_found))
        core_test_features = ','.join([
            *CORE_BASE_FEATURES,
            group_tests.FOCUS_FEATURE,
            *(group_tests.feature(g) for g in core_groups),
        ])
        core_diff_filters = _filters_for_groups(crates['vera20k-core'], core_groups)
    elif len(core_found) > MAX_DIFF_GROUPS:
        notes.append(
            f'PR touches {len(core_found)} vera20k-core test groups (> {MAX_DIFF_GROUPS}); '
            'skipping diff-scoped core tests to keep PR CI fast'
        )

    client_groups: tuple[str, ...] = ()
    client_guard_features = base_client_features
    client_diff_filters: tuple[str, ...] = ()
    if 1 <= len(client_found) <= MAX_DIFF_GROUPS:
        client_groups = tuple(sorted(client_found))
        combined_client = list(dict.fromkeys([*CLIENT_GUARD_GROUPS, *client_groups]))
        client_guard_features = ','.join([
            group_tests.FOCUS_FEATURE,
            *(group_tests.feature(g) for g in combined_client),
        ])
        client_diff_filters = _filters_for_groups(crates['vera20k'], client_groups)
    elif len(client_found) > MAX_DIFF_GROUPS:
        notes.append(
            f'PR touches {len(client_found)} vera20k client test groups (> {MAX_DIFF_GROUPS}); '
            'skipping diff-scoped client tests to keep PR CI fast'
        )

    return FastPlan(
        run_rust=True,
        run_python_tools=run_python_tools,
        core_groups=core_groups,
        client_groups=client_groups,
        core_test_features=core_test_features,
        core_diff_filters=core_diff_filters,
        client_guard_features=client_guard_features,
        client_diff_filters=client_diff_filters,
        notes=tuple(notes),
    )


def git_pr_merge_changed_files(root: Path) -> list[str] | None:
    """Changed repo-relative paths in GitHub's synthetic PR merge commit.

    Verifies HEAD is a merge commit (`HEAD^2` exists) before comparing `HEAD^1`
    and `HEAD`, so a non-merge checkout falls back safely instead of diffing
    only the newest commit.
    """
    is_merge = subprocess.run(
        ['git', '-C', str(root), 'rev-parse', '--verify', '--quiet', 'HEAD^2'],
        capture_output=True,
        text=True,
        check=False,
    )
    if is_merge.returncode != 0:
        return None
    diff = subprocess.run(
        ['git', '-C', str(root), 'diff', '--name-only', 'HEAD^1', 'HEAD'],
        capture_output=True,
        text=True,
        check=False,
    )
    if diff.returncode != 0:
        return None
    return [line for line in diff.stdout.splitlines() if line.strip()]


def git_changed_files(root: Path, base: str, head: str) -> list[str] | None:
    """Changed repo-relative paths between BASE and HEAD, or None if unavailable."""
    for cmd in (
        ['git', '-C', str(root), 'diff', '--name-only', f'{base}...{head}'],
        ['git', '-C', str(root), 'diff', '--name-only', base, head],
    ):
        result = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if result.returncode == 0:
            return [line for line in result.stdout.splitlines() if line.strip()]
    return None


def write_github_outputs(output_path: Path, outputs: dict[str, str]) -> None:
    with output_path.open('a', encoding='utf-8') as handle:
        for key, value in outputs.items():
            if '\n' in key or '\r' in key or '\n' in value or '\r' in value:
                raise ValueError(f'multiline GitHub output is not allowed: {key}')
            handle.write(f'{key}={value}\n')


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--all', action='store_true', help='Run Rust and Python tool checks without diff scoping')
    source.add_argument('--pr-merge-head', action='store_true', help='Diff HEAD^1..HEAD (GitHub pull_request checkout)')
    source.add_argument('--base', metavar='REF', help='Diff REF...HEAD (pair with --head)')
    source.add_argument('--files', nargs='*', metavar='PATH', help='Explicit changed repo-relative paths')
    parser.add_argument('--head', default='HEAD', help='Head ref used with --base (default: HEAD)')
    parser.add_argument('--github-output', type=Path, help='Append key=value lines to this GITHUB_OUTPUT file')
    args = parser.parse_args(argv)

    root = Path(__file__).resolve().parents[1]
    if args.all:
        plan = plan_for_files(root, None, run_all=True)
    elif args.pr_merge_head:
        changed = git_pr_merge_changed_files(root)
        plan = plan_for_files(root, changed)
    elif args.base is not None:
        changed = git_changed_files(root, args.base, args.head)
        plan = plan_for_files(root, changed)
    else:
        plan = plan_for_files(root, list(args.files))

    print(json.dumps(plan.to_dict(), indent=2))
    if args.github_output is not None:
        write_github_outputs(args.github_output, plan.github_outputs())
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
