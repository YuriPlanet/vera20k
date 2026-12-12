"""One-off APFS sharing of identical sources or launcher dependencies in a dormant linked checkout.

This explicit operation stays separate from the worker and the new checkout
hook. Replacing an inode invalidates file identity caches. Never do this to a
checkout with build output, open files, local changes or recent activity.
"""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import sys
import time

from tools import _cargo_cache as cache
from tools import cargo_run, share_worktree_assets, storage_maintenance

IDLE = 2 * 60 * 60
PATHS = ('src', 'crates', 'tools', 'docs', 'tests', 'data/Maps', 'integrations/launcher/src')
SUFFIXES = {'.rs', '.py', '.md', '.ts', '.js', '.json', '.map'}


def _sources(root: Path, head: str):
    tree = subprocess.check_output(['git', '-C', root, 'ls-tree', '-rlz', head, '--', *PATHS])
    for item in tree.split(b'\0'):
        if not item:
            continue
        meta, name = item.split(b'\t', 1)
        mode, _, oid, size = meta.split()
        path = Path(os.fsdecode(name))
        if (mode == b'100644' and 4096 <= int(size) <= 8 * 1024**2
                and path.suffix in SUFFIXES and not path.is_absolute()
                and all(not part.startswith('.') for part in path.parts)):
            yield path, oid.decode(), int(size)


MODULES = Path('integrations/launcher/node_modules')
MODULE_SUFFIXES = {'.js', '.mjs', '.cjs', '.ts', '.mts', '.css', '.map', '.node', '.wasm'}


def _installed(root: Path, cutoff: float):
    folder = root / MODULES
    lock = folder / '.package-lock.json'
    if (not lock.is_file() or lock.resolve() != lock or folder.stat().st_mtime > cutoff
            or cache._regular(lock).st_mtime > cutoff):
        return {}
    data = cache._json(lock)
    packages = data.get('packages')
    if data.get('lockfileVersion') != 3 or not isinstance(packages, dict):
        return {}
    return {name: package['integrity'] for name, package in packages.items()
            if isinstance(package, dict) and isinstance(package.get('integrity'), str)
            and package['integrity'].startswith('sha512-') and not package.get('link')}


def _dependencies(checkout: Path, primary: Path, cutoff: float):
    # Limit traversal to plain, installed npm packages. Never traverse a
    # package link or a nested node_modules, including npm's .bin and .vite.
    if cargo_run.git(checkout, 'ls-files', '--', str(MODULES)):
        raise ValueError('Refusing tracked launcher dependencies')
    local, origin = _installed(checkout, cutoff), _installed(primary, cutoff)
    for name in sorted(local.keys() & origin.keys()):
        parts = Path(name).parts
        if (local[name] != origin[name] or not name.startswith('node_modules/')
                or len(parts) != (3 if name.startswith('node_modules/@') else 2)
                or any(part.startswith('.') for part in parts)):
            continue
        folder = checkout / MODULES.parent / name
        if not folder.is_dir() or folder.resolve() != folder:
            continue
        for directory, subdirs, files in os.walk(folder):
            subdirs[:] = [d for d in subdirs if not d.startswith('.') and d != 'node_modules']
            for filename in files:
                path = Path(directory) / filename
                if filename.startswith('.') or path.suffix not in MODULE_SUFFIXES:
                    continue
                info = path.lstat()
                if (info.st_mode != stat.S_IFREG | 0o644 or info.st_nlink != 1
                        or not 16384 <= info.st_size <= 64 * 1024**2
                        or info.st_mtime > cutoff or path.resolve() != path):
                    continue
                # npm integrity identifies the package tarball, not individual
                # files. Pin the local bytes too. share_file checks both copies.
                data = path.read_bytes()
                oid = hashlib.sha256(f'blob {len(data)}\0'.encode() + data).hexdigest()
                yield path.relative_to(checkout), oid, info.st_size


def _require_idle(checkout: Path, gitdir: Path, store: Path, target: Path, cutoff: float):
    if any(os.path.lexists(gitdir / name) for name in (
            'index.lock', 'locked', 'MERGE_HEAD', 'rebase-merge', 'rebase-apply',
            'CHERRY_PICK_HEAD', 'REVERT_HEAD', 'sequencer', 'BISECT_LOG')):
        raise ValueError('Worktree is locked or has a pending Git operation')
    watched = [checkout, gitdir / 'HEAD', gitdir / 'index', gitdir / 'logs/HEAD']
    if any(p.lstat().st_mtime > cutoff for p in watched if p.exists()):
        raise ValueError('Recently used worktree')
    registry = store / 'cache-roots.json'
    if registry.exists():
        for path, entry in cache._json(registry)['roots'].items():
            if entry['checkout'] == str(checkout) and (
                    Path(path) != target or entry['last_use_unix'] > cutoff):
                raise ValueError('Recent or nonstandard build cache')
    if (os.path.lexists(checkout / 'target') or target.is_symlink() or
            target.exists() and any(p.name != '.rustc_info.json' for p in target.iterdir())):
        raise ValueError('Checkout has build outputs')
    if storage_maintenance._open_roots({target: checkout}):
        raise ValueError('Checkout or cache is open')


def share(checkout: Path, *, apply=False, launcher_dependencies=False) -> tuple[int, int]:
    if sys.platform != 'darwin' or os.environ.get('CARGO_TARGET_DIR'):
        raise ValueError('Requires macOS with the standard target directory')
    checkout = checkout.resolve(strict=True)
    store, ns = cargo_run.build_store(checkout)
    primary = store.parent.parent
    gitdir = cargo_run.checkout_git_dir(checkout)
    if (store.parent != primary / '.git' or gitdir.parent != store.parent / 'worktrees'
            or not (checkout / '.git').is_file() or checkout.stat().st_dev != primary.stat().st_dev
            or Path(cargo_run.git(checkout, 'rev-parse', '--show-toplevel')) != checkout):
        raise ValueError('Expected a linked worktree on the primary volume')
    cache._plain(gitdir)
    target = primary / 'target/owned-worktrees' / ns
    git = ['git', '--no-optional-locks', '-C', checkout]
    cutoff = time.time() - IDLE
    count = total = 0

    def clean_head():
        if subprocess.check_output([*git, 'status', '--porcelain', '-z', '--untracked-files=normal']):
            raise ValueError('Checkout has local changes')
        return cargo_run.git(checkout, 'rev-parse', 'HEAD')

    with cargo_run.file_lock(store / 'checkouts' / (ns + '.lock'), time.monotonic()):
        _require_idle(checkout, gitdir, store, target, cutoff)
        head = clean_head()
        checked = time.monotonic()
        candidates = (_dependencies(checkout, primary, cutoff) if launcher_dependencies
                      else _sources(checkout, head))
        for name, oid, size in candidates:
            if time.monotonic() - checked > 2:
                _require_idle(checkout, gitdir, store, target, cutoff)
                if cargo_run.git(checkout, 'rev-parse', 'HEAD') != head:
                    raise ValueError('Checkout changed')
                checked = time.monotonic()
            path = checkout / name
            if not path.is_file() or path.lstat().st_mtime > cutoff:
                continue
            shared = share_worktree_assets.share_file(primary / name, path, oid, size, apply=apply)
            count += bool(shared)
            total += shared
        if clean_head() != head:
            raise ValueError('Checkout changed')
    return count, total


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path)
    parser.add_argument('--apply', action='store_true')
    parser.add_argument('--launcher-dependencies', action='store_true',
                        help='Select installed npm dependencies only')
    args = parser.parse_args()
    try:
        count, size = share(args.checkout, apply=args.apply, launcher_dependencies=args.launcher_dependencies)
        print(f'{count} files ({size / 1e6:.1f} MB) {"shared" if args.apply else "eligible"}')
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f'Worktree sharing stopped: {error}')
