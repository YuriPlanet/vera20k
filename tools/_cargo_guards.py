"""Reuse the unchanged source scanner in one checkout, never its test results.

The architecture package uses only std. Its Cargo build depends on the guard
sources and test-group scripts. The rest of the repository is input at run
time. Keep no test environment, arguments, or executable copies in this record.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib


def scanner_key(root: Path, options: list[str]) -> str | None:
    """Stay on Cargo for toolchain overrides, special runners or new dependencies."""
    from tools._cargo_schedule import guard_test
    if (os.name != 'posix' or not guard_test(options) or os.environ.get('VERA20K_SERIAL_CARGO') == '1'
            or any(k.startswith(('CARGO_BUILD_', 'CARGO_PROFILE_', 'CARGO_ENCODED_', 'RUSTC', 'RUSTFLAGS'))
                   or k.startswith('CARGO_TARGET_') and k != 'CARGO_TARGET_DIR' for k in os.environ)):
        return None
    package = root / 'src/architecture_guards'
    home = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo'))
    configs = [home, *(p / '.cargo' for p in (root, *root.parents))]
    try:
        if any((folder / name).exists() for folder in configs for name in ('config', 'config.toml')):
            return None
        manifest = tomllib.loads((package / 'Cargo.toml').read_text(encoding='utf-8'))
        if (set(manifest) - {'package', 'lib', 'features', 'lints'}
                or manifest['package']['name'] != 'vera20k-arch-guards'
                or manifest['package'].get('build') != '../test_groups_build.rs'
                or manifest.get('lib', {}).get('path') != 'lib.rs'):
            return None
        files = [root / 'Cargo.lock', root / 'src/test_groups_build.rs', root / 'src/test_group_cfgs.rs']
        manifests = subprocess.check_output(
            ['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', '*Cargo.toml'],
            cwd=root)
        files.extend(root / os.fsdecode(name) for name in manifests.split(b'\0') if name)
        files.extend(package.rglob('*.rs'))
        key = hashlib.sha256(os.fsencode(root))
        for tool in ('rustc', 'cargo'):
            key.update(subprocess.check_output([tool, '-Vv'], cwd=root))
        for path in sorted(files):
            key.update(os.fsencode(path.relative_to(root)) + b'\0')
            key.update(hashlib.sha256(path.read_bytes()).digest())
        return key.hexdigest()
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError):
        return None


def _scanner(target: Path, name: str) -> Path | None:
    if not isinstance(name, str) or not re.fullmatch(r'vera20k_arch_guards-[0-9a-f]{16}', name):
        return None
    path = target / 'debug' / 'deps' / name
    if path.resolve() != path or not path.is_file() or not os.access(path, os.X_OK):
        return None
    return path


def lookup(record: Path, target: Path, key: str) -> Path | None:
    """Only reuse the same Cargo-emitted executable while holding the checkout lock."""
    try:
        data = json.loads(record.read_text(encoding='utf-8'))
        if not isinstance(data, dict) or data.get('inputs') != key:
            return None
        path = _scanner(target, data.get('name'))
        if path and hashlib.sha256(path.read_bytes()).hexdigest() == data.get('sha256'):
            return path
    except (OSError, ValueError):
        pass
    return None


def remember(record: Path, target: Path, key: str, artifacts: set[Path]) -> None:
    if len(artifacts) != 1:
        return
    path, = artifacts
    try:
        if _scanner(target, path.name) != path:
            return
        data = dict(inputs=key, name=path.name, sha256=hashlib.sha256(path.read_bytes()).hexdigest())
        pending = record.with_suffix('.pending')
        pending.write_text(json.dumps(data), encoding='utf-8')
        pending.replace(record)
    except OSError:
        pass  # The next invocation can always go through Cargo.
