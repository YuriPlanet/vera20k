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
import re
import subprocess

from tools import group_tests

# Cap diff-scoped test groups per crate so wide refactors stay fast on PRs and
# fall back to clippy + architecture guards + frozen save checks.
MAX_DIFF_GROUPS = 2

# The loadout spans the simulation, commands, saves and UI. When that
# exceeds the group cap, still exercise its changed modules by name.
DROPSHIP_TEST_MODULES = {
    'src/sim/dropship_loadout.rs': 'sim::dropship_loadout::',
    'src/sim/dropship_loadout_tests.rs': 'sim::dropship_loadout::',
    'src/app/dropship_screen.rs': 'app::dropship_screen::',
    'src/app/dropship_overlay.rs': 'app::dropship_overlay::',
}

# The client crate: its guard groups always compile in the guard test run.
CLIENT = 'vera20k'

# Matches `WORKSPACE_CORE_FEATURES` in `tools/cargo_run.py` so `vera20k-core`
# test builds keep the same dependency feature graph as the workspace build.
CORE_BASE_FEATURES = ('dev-overlays', 'test-support')
# Of these, the ones another split crate declares: in the workspace build the
# crates above it enable them on it, and its focused run builds it alike.
SPLIT_BASE_FEATURES = ('dev-overlays', 'test-support')


def base_features(crate: group_tests.Crate) -> tuple[str, ...]:
    if crate.package == 'vera20k-core':
        return CORE_BASE_FEATURES
    return tuple(name for name in SPLIT_BASE_FEATURES if name in crate.features)

# Engine crate and test group that own `release_save_tests` (compiled without `app` or `net`).
SAVE_GUARD_PACKAGE = 'vera20k-sim-snapshot'
SAVE_GUARD_GROUP = 'release-save-tests'

SAVE_FIXTURES_PREFIX = 'tools/save_compatibility/fixtures/'
# libtest matches a filter anywhere in the full test path, so a filter that
# misses the module path selects nothing and the step still passes.
RELEASE_SAVE_TESTS_FILTER = 'sim::snapshot::release_save_tests::'
SAVE_GUARD_FAST_FILTERS = (
    f'{RELEASE_SAVE_TESTS_FILTER}every_frozen_save_has_a_load_case',
    f'{RELEASE_SAVE_TESTS_FILTER}current_writer_has_a_frozen_player_save',
)

RUST_EXACT_PATHS = frozenset({
    'Cargo.toml',
    'Cargo.lock',
    'build.rs',
    'clippy.toml',
    'rust-toolchain.toml',
    'src/Cargo.toml',
    '.github/workflows/pr-fast.yml',
    'tools/pr_fast_plan.py',
    'tools/group_tests.py',
})

RUST_PREFIXES = (
    'src/',
    'crates/',
    'services/',
    'android/lib_main/',
    'android/lib_mappic/',
    'data/Terrain/',
    'tests/',
    SAVE_FIXTURES_PREFIX,
)

PYTHON_TOOL_EXACT_PATHS = frozenset({
    'Cargo.toml',
    'Cargo.lock',
    'src/Cargo.toml',
    'android/lib_main/Cargo.toml',
    'android/lib_mappic/Cargo.toml',
    'integrations/launcher/src-tauri/Cargo.toml',
    'integrations/launcher/src-tauri/Cargo.lock',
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
    'rust-toolchain.toml',
    'src/Cargo.toml',
    'src/core_lib.rs',
    'src/lib.rs',
    'src/main.rs',
    'src/test_group_cfgs.rs',
})

_PATH_ATTR = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')
_MOD_DECL = re.compile(r'\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;')
_SKIP_BETWEEN = re.compile(r'\s*(?://[^\n]*|#\[)')


@dataclass(frozen=True)
class CrateRun:
    """One focused test run of a crate other than the client."""
    package: str
    groups: tuple[str, ...]
    features: str
    filters: tuple[str, ...]

    def to_dict(self) -> dict[str, object]:
        return {'package': self.package, 'groups': list(self.groups), 'features': self.features,
                'filters': list(self.filters)}


@dataclass(frozen=True)
class FastPlan:
    run_rust: bool
    run_python_tools: bool
    crate_runs: tuple[CrateRun, ...]
    save_guard_package: str
    save_guard_features: str
    save_guard_filters: tuple[str, ...]
    client_groups: tuple[str, ...]
    client_guard_features: str
    client_diff_filters: tuple[str, ...]
    notes: tuple[str, ...]

    def run_for(self, package: str) -> CrateRun | None:
        return next((run for run in self.crate_runs if run.package == package), None)

    def to_dict(self) -> dict[str, object]:
        return {
            'run_rust': self.run_rust,
            'run_python_tools': self.run_python_tools,
            'crate_test_runs': [run.to_dict() for run in self.crate_runs],
            'save_guard_package': self.save_guard_package,
            'save_guard_features': self.save_guard_features,
            'save_guard_filters': list(self.save_guard_filters),
            'client_groups': list(self.client_groups),
            'client_guard_features': self.client_guard_features,
            'client_diff_filters': list(self.client_diff_filters),
            'notes': list(self.notes),
        }

    def github_outputs(self) -> dict[str, str]:
        return {
            'run_rust': 'true' if self.run_rust else 'false',
            'run_python_tools': 'true' if self.run_python_tools else 'false',
            'crate_test_runs': json.dumps([run.to_dict() for run in self.crate_runs], separators=(',', ':')),
            'save_guard_package': self.save_guard_package,
            'save_guard_features': self.save_guard_features,
            'save_guard_filters': ' '.join(self.save_guard_filters),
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
    # A crate manifest under src/ is as relevant to the tool tests as src/Cargo.toml.
    return (path in PYTHON_TOOL_EXACT_PATHS or path.startswith(PYTHON_TOOL_PREFIXES)
            or (path.startswith('src/') and path.endswith('/Cargo.toml')))


def _path_attr_owners(
    root: Path,
    crates: dict[str, group_tests.Crate],
) -> dict[str, list[tuple[str, str]]]:
    """Map target `src/.../*.rs` files included via `#[path = "..."]` to their owning groups.

    Uses the declaring file's module path and declared module name, matching how
    `tools.group_tests` assigns `tests_<group>` cfgs to out-of-line test modules.
    """
    src_dir = root / 'src'
    if not src_dir.is_dir():
        return {}
    resolved_root = root.resolve()
    crate_roots = {crate.crate_root: crate.package for crate in crates.values()}
    owners: dict[str, list[tuple[str, str]]] = {}

    scripts = {crate.build_script for crate in crates.values()}
    for path in sorted(src_dir.rglob('*.rs')):
        rel = path.relative_to(root)
        rel_posix = rel.as_posix()
        if rel_posix in scripts:
            # A build script's `#[path]` includes are no modules of its crate.
            continue
        is_root = rel_posix in crate_roots
        if is_root:
            crate = crates[crate_roots[rel_posix]]
            base = ''
        else:
            crate = group_tests.file_owner(rel_posix, crates)
            if crate is None:
                continue
            base = group_tests.module_path(rel)
        text = path.read_text(encoding='utf-8')
        if '#[path' not in text:
            continue
        scope = group_tests.InlineModules(text) if is_root else None
        for match in _PATH_ATTR.finditer(text):
            target_rel = match.group(1)
            pos = match.end()
            while True:
                skipped = _SKIP_BETWEEN.match(text, pos)
                if not skipped:
                    break
                if skipped.group().endswith('#['):
                    end = group_tests._attribute_end(text, skipped.end() - 2)
                    pos = end if end is not None else len(text)
                else:
                    pos = skipped.end()
            mod_match = _MOD_DECL.match(text, pos)
            if not mod_match:
                continue
            if scope:
                enclosing = scope.at(match.start())
                base_dir = group_tests._inline_base_dir(path.parent, enclosing)
                target_path = (base_dir / target_rel).resolve()
                mod_base = '::'.join(name for name, _ in enclosing)
            else:
                target_path = (path.parent / target_rel).resolve()
                mod_base = base
            try:
                target_posix = target_path.relative_to(resolved_root).as_posix()
            except ValueError:
                continue
            full_mod = f'{mod_base}::{mod_match.group(1)}' if mod_base else mod_match.group(1)
            group = crate.group_of(full_mod)
            if group is not None:
                entry = (crate.package, group)
                bucket = owners.setdefault(target_posix, [])
                if entry not in bucket:
                    bucket.append(entry)
    return owners


def _followers(root: Path, crates: dict[str, group_tests.Crate]) -> list[tuple[str, str, tuple[str, ...]]]:
    """(package, group, leaders) from `[package.metadata.test-groups-follow]`:
    a group holding tests of another crate's code (e.g. core's `rules-in-core`,
    or client's `app-input-a-c`) runs whenever a leader matches. A leader entry
    is either `<package>` (any group of that crate) or `<package>:<group>` (that
    specific group only)."""
    found = []
    try:
        listed = group_tests.manifests(root)
    except (OSError, ValueError, KeyError):
        return found
    for package, (_, _, data) in listed.items():
        if package not in crates:
            continue
        follows = data.get('package', {}).get('metadata', {}).get('test-groups-follow', {})
        for group, leaders in follows.items():
            found.append((package, group, tuple(leaders)))
    return found


def _group_features(root: Path, crates: dict[str, group_tests.Crate]) -> dict[tuple[str, str], tuple[str, ...]]:
    """Extra Cargo features from `[package.metadata.test-groups-features]`
    that a focused test group requires to compile (e.g. `app-replay-video = ["video"]`)."""
    extra: dict[tuple[str, str], tuple[str, ...]] = {}
    try:
        listed = group_tests.manifests(root)
    except (OSError, ValueError, KeyError):
        return extra
    for package, (_, _, data) in listed.items():
        if package not in crates:
            continue
        table = data.get('package', {}).get('metadata', {}).get('test-groups-features', {})
        for group, features in table.items():
            extra[(package, group)] = tuple(features)
    return extra


def _leader_matched(found: dict[str, set[str]], leader: str) -> bool:
    if ':' in leader:
        package, group = leader.split(':', 1)
        return group in found.get(package, set())
    return bool(found.get(leader))


def _crate_and_groups(
    rel_path: str,
    crates: dict[str, group_tests.Crate],
    path_owners: dict[str, list[tuple[str, str]]],
) -> list[tuple[str, str]]:
    if not (rel_path.startswith('src/') and rel_path.endswith('.rs')):
        return []
    if rel_path in path_owners:
        return path_owners[rel_path]
    crate = group_tests.file_owner(rel_path, crates)
    if crate is None:
        return []
    mod = group_tests.module_path(Path(rel_path))
    group = crate.group_of(mod)
    return [(crate.package, group)] if group is not None else []


def _libtest_filter(prefix: str, crate: group_tests.Crate) -> str:
    """Turn a test-group prefix into a libtest filter without dropping modules.

    `[package.metadata.test-groups]` entries are plain string prefixes (e.g.
    `sim::trigger` owns `sim::trigger_runtime::*`, `sim::world::techno` owns
    `sim::world::techno_ai::*`). Only append `::` when PREFIX is an exact top-
    level module of CRATE and no other top-level module shares it as a prefix,
    preventing short-name substring collisions like `ui` matching `build`.
    """
    if prefix in crate.top_modules and not any(
        other != prefix and other.startswith(prefix) for other in crate.top_modules
    ):
        return f'{prefix}::'
    return prefix


def _filters_for_groups(crate: group_tests.Crate, groups: tuple[str, ...]) -> tuple[str, ...]:
    wanted = set(groups)
    return tuple(sorted({_libtest_filter(prefix, crate) for prefix, group in crate.prefixes if group in wanted}))


def _save_guard_features(crates: dict[str, group_tests.Crate]) -> str:
    crate = crates.get(SAVE_GUARD_PACKAGE)
    base = base_features(crate) if crate is not None else CORE_BASE_FEATURES
    return ','.join([
        *base,
        group_tests.FOCUS_FEATURE,
        group_tests.feature(SAVE_GUARD_GROUP),
    ])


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
    save_guard_features = _save_guard_features(crates)
    base_client_features = ''

    if run_all or changed_files is None:
        reason = 'full fast-gate run requested' if run_all else 'changed file list unavailable; defaulting to full fast gate'
        return FastPlan(
            run_rust=True,
            run_python_tools=True,
            crate_runs=(),
            save_guard_package=SAVE_GUARD_PACKAGE,
            save_guard_features=save_guard_features,
            save_guard_filters=SAVE_GUARD_FAST_FILTERS,
            client_groups=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=(reason,),
        )

    paths = sorted({_normalize(p) for p in changed_files if p.strip()})
    run_rust = any(_is_rust_path(p) for p in paths)
    run_python_tools = any(_is_python_tool_path(p) for p in paths)
    save_fixture_changed = any(
        p.startswith(SAVE_FIXTURES_PREFIX) or p == 'src/sim/snapshot/release_save_tests.rs'
        for p in paths
    )
    save_guard_filters = (RELEASE_SAVE_TESTS_FILTER,) if save_fixture_changed else SAVE_GUARD_FAST_FILTERS
    notes: list[str] = []

    if not run_rust:
        notes.append('no Rust/save-fixture paths changed; skipping Rust gate')
        return FastPlan(
            run_rust=False,
            run_python_tools=run_python_tools,
            crate_runs=(),
            save_guard_package=SAVE_GUARD_PACKAGE,
            save_guard_features=save_guard_features,
            save_guard_filters=save_guard_filters,
            client_groups=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=tuple(notes),
        )

    # Every crate's manifest and library root are as wide as the fixed list.
    wide = WIDE_RUST_FILES | {path for crate in crates.values()
                              for path in (crate.manifest, crate.crate_root, crate.build_script) if path}
    wide_touch = sorted(p for p in paths if p in wide)
    # Adding a page to a split app crate also edits its module list. Keep
    # the normal group cap and test the changed modules in those crates.
    # Workspace, manifest and build-script changes still use the wide gate.
    app_roots = {crate.crate_root for crate in crates.values()
                 if crate.package.startswith('vera20k-app-')}
    if wide_touch and set(wide_touch) <= app_roots:
        paths = [p for p in paths if p.endswith('.rs') and p not in wide
                 and (owner := group_tests.file_owner(p, crates)) is not None
                 and owner.crate_root in wide_touch]
    elif wide_touch:
        notes.append(f'wide Rust config/root changed ({", ".join(wide_touch)}); skipping diff-scoped test groups')
        return FastPlan(
            run_rust=True,
            run_python_tools=run_python_tools,
            crate_runs=(),
            save_guard_package=SAVE_GUARD_PACKAGE,
            save_guard_features=save_guard_features,
            save_guard_filters=save_guard_filters,
            client_groups=(),
            client_guard_features=base_client_features,
            client_diff_filters=(),
            notes=tuple(notes),
        )

    path_owners = _path_attr_owners(root, crates)
    found: dict[str, set[str]] = {package: set() for package in crates}
    loadout: dict[str, dict[str, set[str]]] = {}
    for rel in paths:
        for package, group in _crate_and_groups(rel, crates, path_owners):
            found[package].add(group)
            if rel in DROPSHIP_TEST_MODULES:
                loadout.setdefault(package, {}).setdefault(group, set()).add(DROPSHIP_TEST_MODULES[rel])
    for package, group, leaders in _followers(root, crates):
        if any(_leader_matched(found, leader) for leader in leaders):
            found[package].add(group)

    # `Frozen player save check` owns `SAVE_GUARD_GROUP`, so touching it expands
    # that step to the full release-save suite rather than counting against
    # `MAX_DIFF_GROUPS` or compiling and running the same group twice.
    if SAVE_GUARD_GROUP in found.get(SAVE_GUARD_PACKAGE, set()):
        save_guard_filters = (RELEASE_SAVE_TESTS_FILTER,)
        found[SAVE_GUARD_PACKAGE].discard(SAVE_GUARD_GROUP)

    # Leave ordinary group selection and the frozen save check intact.
    focused: dict[str, tuple[str, ...]] = {}
    for package, modules in loadout.items():
        groups = found[package]
        count = len(groups) if package == CLIENT else len(crates[package].required_groups(groups))
        if count > MAX_DIFF_GROUPS:
            found[package] = set(modules)
            focused[package] = tuple(sorted(set().union(*modules.values())))
            notes.append(f'PR touches {count} {package} groups; running focused dropship tests')

    group_features = _group_features(root, crates)
    crate_runs: list[CrateRun] = []
    for package, groups in found.items():
        if package in (CLIENT, 'vera20k-arch-guards') or not groups:
            continue
        # A movement run already builds its motion subgroup. Count only
        # independent groups against the cap, preserving all libtest filters.
        if len(crates[package].required_groups(groups)) > MAX_DIFF_GROUPS:
            notes.append(
                f'PR touches {len(groups)} {package} test groups (> {MAX_DIFF_GROUPS}); '
                f'skipping diff-scoped {package} tests to keep PR CI fast'
            )
            continue
        ordered = tuple(sorted(groups))
        features: list[str] = list(base_features(crates[package]))
        for group in ordered:
            for extra in group_features.get((package, group), ()):
                if extra not in features:
                    features.append(extra)
        features.append(group_tests.FOCUS_FEATURE)
        features.extend(group_tests.feature(g) for g in ordered)
        crate_runs.append(CrateRun(
            package,
            ordered,
            ','.join(features),
            focused.get(package) or _filters_for_groups(crates[package], ordered),
        ))

    client_found = found.get(CLIENT, set())
    client_groups: tuple[str, ...] = ()
    client_guard_features = base_client_features
    client_filters: list[str] = []
    if 1 <= len(client_found) <= MAX_DIFF_GROUPS:
        client_groups = tuple(sorted(client_found))
        client_guard_features = ','.join([
            group_tests.FOCUS_FEATURE,
            *(group_tests.feature(g) for g in client_groups),
        ])
        client_filters.extend(focused.get(CLIENT) or _filters_for_groups(crates[CLIENT], client_groups))
    elif len(client_found) > MAX_DIFF_GROUPS:
        notes.append(
            f'PR touches {len(client_found)} {CLIENT} client test groups (> {MAX_DIFF_GROUPS}); '
            'skipping diff-scoped client tests to keep PR CI fast'
        )

    return FastPlan(
        run_rust=True,
        run_python_tools=run_python_tools,
        crate_runs=tuple(crate_runs),
        save_guard_package=SAVE_GUARD_PACKAGE,
        save_guard_features=save_guard_features,
        save_guard_filters=save_guard_filters,
        client_groups=client_groups,
        client_guard_features=client_guard_features,
        client_diff_filters=tuple(sorted(set(client_filters))),
        notes=tuple(notes),
    )


def _parse_nul_paths(stdout: str) -> list[str]:
    return [entry for entry in stdout.split('\0') if entry]


def git_pr_merge_changed_files(root: Path) -> list[str] | None:
    """Changed repo-relative paths in GitHub's synthetic PR merge commit.

    Verifies HEAD is a merge commit (`HEAD^2` exists) before comparing `HEAD^1`
    and `HEAD`, so a non-merge checkout falls back safely instead of diffing
    only the newest commit. Uses `--no-renames -z` so renamed files report both
    paths and non-ASCII filenames are never C-quoted.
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
        ['git', '-C', str(root), 'diff', '--name-only', '--no-renames', '-z', 'HEAD^1', 'HEAD', '--'],
        capture_output=True,
        text=True,
        check=False,
    )
    if diff.returncode != 0:
        return None
    return _parse_nul_paths(diff.stdout)


def git_changed_files(root: Path, base: str, head: str) -> list[str] | None:
    """Changed repo-relative paths between BASE and HEAD, or None if unavailable."""
    for cmd in (
        ['git', '-C', str(root), 'diff', '--name-only', '--no-renames', '-z', f'{base}...{head}', '--'],
        ['git', '-C', str(root), 'diff', '--name-only', '--no-renames', '-z', base, head, '--'],
    ):
        result = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if result.returncode == 0:
            return _parse_nul_paths(result.stdout)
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
