"""Check or update all 10 release version entries across engine, Android and desktop launcher.

The Release workflow requires the root client, core library, Android bridge crates,
and desktop Tauri launcher (plus their Cargo.lock entries) to carry the same
canonical `MAJOR.MINOR.PATCH` version:

1. `Cargo.toml` (`vera20k`)
2. `src/Cargo.toml` (`vera20k-core`)
3. `android/lib_main/Cargo.toml` (`vera20k-android`)
4. `android/lib_mappic/Cargo.toml` (`vera20k-mappic`)
5. `integrations/launcher/src-tauri/Cargo.toml` (`vera20k-desktop-launcher`)
6-9. `Cargo.lock` entries for `vera20k`, `vera20k-core`, `vera20k-android`, `vera20k-mappic`
10. `integrations/launcher/src-tauri/Cargo.lock` entry for `vera20k-desktop-launcher`

Usage:
    python -m tools.version_sync --check
    python -m tools.version_sync --set 0.5.0
"""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]

MANIFEST_TARGETS: tuple[tuple[str, str], ...] = (
    ('Cargo.toml', 'vera20k'),
    ('src/Cargo.toml', 'vera20k-core'),
    ('android/lib_main/Cargo.toml', 'vera20k-android'),
    ('android/lib_mappic/Cargo.toml', 'vera20k-mappic'),
    ('integrations/launcher/src-tauri/Cargo.toml', 'vera20k-desktop-launcher'),
)

LOCKFILE_TARGETS: tuple[tuple[str, tuple[str, ...]], ...] = (
    ('Cargo.lock', ('vera20k', 'vera20k-core', 'vera20k-android', 'vera20k-mappic')),
    ('integrations/launcher/src-tauri/Cargo.lock', ('vera20k-desktop-launcher',)),
)

_SEMVER_PART = r'(?:0|[1-9][0-9]{0,8})'
_CANONICAL_SEMVER = re.compile(rf'^{_SEMVER_PART}\.{_SEMVER_PART}\.{_SEMVER_PART}$')
_PACKAGE_VERSION_LINE = re.compile(r'(?m)^(\[package\](?:\n(?![\[])[^\n]*)*?\nversion\s*=\s*")([^"]+)(")')


def is_canonical_semver(version: str) -> bool:
    return bool(_CANONICAL_SEMVER.match(version))


def read_versions(root: Path = ROOT) -> list[tuple[str, str, str]]:
    """Return `(relative_path, package_name, version)` for all 10 release entries."""
    entries: list[tuple[str, str, str]] = []
    for rel_path, expected_name in MANIFEST_TARGETS:
        path = root / rel_path
        data = tomllib.loads(path.read_text(encoding='utf-8'))
        pkg = data.get('package', {})
        actual_name = pkg.get('name')
        if actual_name != expected_name:
            raise ValueError(f'{rel_path} declares package {actual_name!r}, expected {expected_name!r}')
        version = pkg.get('version')
        if not isinstance(version, str):
            raise ValueError(f'{rel_path} has no string [package].version')
        entries.append((rel_path, expected_name, version))

    for rel_path, expected_packages in LOCKFILE_TARGETS:
        path = root / rel_path
        data = tomllib.loads(path.read_text(encoding='utf-8'))
        by_name: dict[str, list[str]] = {}
        for pkg in data.get('package', []):
            name = pkg.get('name')
            ver = pkg.get('version')
            if isinstance(name, str) and isinstance(ver, str) and 'source' not in pkg:
                by_name.setdefault(name, []).append(ver)
        for pkg_name in expected_packages:
            found = by_name.get(pkg_name, [])
            if len(found) != 1:
                raise ValueError(
                    f'{rel_path} has {len(found)} local [[package]] entries for {pkg_name!r} (expected 1)'
                )
            entries.append((rel_path, pkg_name, found[0]))

    return entries


def check_versions(root: Path = ROOT) -> tuple[bool, str]:
    try:
        entries = read_versions(root)
    except (OSError, tomllib.TOMLDecodeError, ValueError) as exc:
        return False, f'Version sync check failed: {exc}'

    if len(entries) != 10:
        return False, f'Expected 10 version entries, found {len(entries)}'

    target_version = entries[0][2]
    problems: list[str] = []
    if not is_canonical_semver(target_version):
        problems.append(f'{entries[0][0]} ({entries[0][1]}) has non-canonical SemVer {target_version!r}')

    mismatches = [
        f'  - {rel} ({pkg}): {ver!r} (expected {target_version!r})'
        for rel, pkg, ver in entries
        if ver != target_version or not is_canonical_semver(ver)
    ]
    if mismatches:
        problems.append('Mismatched or invalid release versions across the 10 tracked entries:')
        problems.extend(mismatches)

    if problems:
        return False, '\n'.join(problems)
    return True, f'All 10 release version entries match: {target_version}'


def _rewrite_manifest_version(text: str, new_version: str, rel_path: str) -> str:
    updated, count = _PACKAGE_VERSION_LINE.subn(rf'\g<1>{new_version}\g<3>', text, count=1)
    if count != 1:
        raise ValueError(f'Could not locate [package].version in {rel_path}')
    return updated


def _rewrite_lockfile_versions(
    text: str,
    packages: tuple[str, ...],
    new_version: str,
    rel_path: str,
) -> str:
    updated = text
    for pkg_name in packages:
        # Match only local workspace [[package]] blocks (which have no `source = "..."` line before `version`).
        pattern = re.compile(
            rf'(?m)^(\[\[package\]\]\nname = "{re.escape(pkg_name)}"\nversion = ")([^"]+)("\n(?!source = ))'
        )
        updated, count = pattern.subn(rf'\g<1>{new_version}\g<3>', updated)
        if count != 1:
            raise ValueError(
                f'Expected exactly 1 local [[package]] block for {pkg_name!r} in {rel_path}, updated {count}'
            )
    return updated


def set_versions(new_version: str, root: Path = ROOT) -> str:
    if not is_canonical_semver(new_version):
        raise ValueError(
            f'Invalid version {new_version!r}: expected canonical MAJOR.MINOR.PATCH (e.g. 0.5.0)'
        )

    staged: list[tuple[Path, str]] = []
    for rel_path, _ in MANIFEST_TARGETS:
        path = root / rel_path
        original = path.read_text(encoding='utf-8')
        staged.append((path, _rewrite_manifest_version(original, new_version, rel_path)))

    for rel_path, packages in LOCKFILE_TARGETS:
        path = root / rel_path
        original = path.read_text(encoding='utf-8')
        staged.append((path, _rewrite_lockfile_versions(original, packages, new_version, rel_path)))

    for path, content in staged:
        path.write_text(content, encoding='utf-8', newline='\n')

    ok, summary = check_versions(root)
    if not ok:
        raise RuntimeError(f'Post-write verification failed:\n{summary}')
    return summary


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--check', action='store_true', help='Verify all 10 release versions match')
    mode.add_argument('--set', metavar='X.Y.Z', dest='new_version', help='Set all 10 release versions')
    parser.add_argument('--root', type=Path, default=ROOT, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    if args.check:
        ok, message = check_versions(args.root)
        stream = sys.stdout if ok else sys.stderr
        print(message, file=stream)
        return 0 if ok else 1

    try:
        summary = set_versions(args.new_version, args.root)
    except (OSError, RuntimeError, ValueError) as exc:
        print(f'Failed to set versions: {exc}', file=sys.stderr)
        return 1
    print(summary)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
