"""Low-priority idle maintenance for a Mac with many VERA20k worktrees."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

from tools import _cargo_cache as cache
from tools import cargo_run

# This is a soft trigger, independent of the minimum that admits Cargo.
# Refill with room for a build. A shortfall must never cost a warm working set.
POLICY = cache.CachePolicy(cache_bytes=sys.maxsize, incremental_bytes=sys.maxsize,
                           min_free_bytes=30_000_000_000, free_headroom_bytes=6 * cache.GIB)
BACKOFF = 10 * 60


def _open_roots(directory: Path) -> set[Path]:
    """Protect binaries in use outside the build runner as well."""
    files = subprocess.check_output(['/usr/sbin/lsof', '-nP', '-u', str(os.getuid()), '-Fn0'],
                                    timeout=15)
    prefix = b'n' + os.fsencode(directory) + b'/'
    return {directory / os.fsdecode(name[len(prefix):].split(b'/', 1)[0])
            for name in files.split(b'\0') if name.startswith(prefix)}


def _cold_roots(root: Path, store: Path, now: float) -> set[Path]:
    """Cheap shortlist only. trim_locked independently proves ownership and closure."""
    directory = root / 'target' / 'owned-worktrees'
    registry = store / 'cache-roots.json'
    if not directory.is_dir() or not registry.exists():
        return set()
    cache._plain(directory)
    if directory.stat().st_dev != root.stat().st_dev:
        return set()
    cold = set()
    for name, entry in cache._json(registry)['roots'].items():
        target = Path(name)
        used = entry.get('last_use_unix')
        if (target.parent != directory or type(used) not in (int, float)
                or not 0 < used < now - cache.ACTIVE_PROFILE_SECONDS
                or target.is_symlink() or not target.is_dir()
                or cache._checkout_running(store, target.name)):
            continue
        # A missing checkout on a disconnected drive is not evidence of retirement.
        checkout = Path(entry['checkout'])
        if not checkout.parent.is_dir() or checkout.parent.stat().st_dev != root.stat().st_dev:
            continue
        times = entry.get('profile_use_unix', {})
        if any((target / profile / '.fingerprint').is_dir() and
               (not checkout.exists() or profile in times) for profile in cargo_run.HOST_PROFILES):
            cold.add(target)
    return cold - _open_roots(directory) if cold else set()


def maintain(root: Path, *, dry_run=False, wait_seconds=0, sustained=False) -> dict:
    free = shutil.disk_usage(root).free
    if free >= POLICY.min_free_bytes:
        return {'state': 'reserve_met', 'free_bytes': free}
    store, _ = cargo_run.build_store(root)
    if store != root / '.git' / 'owned-builds' or not store.is_dir():
        raise ValueError('Expected the primary repository with a build store')
    if os.environ.get('CARGO_TARGET_DIR'):
        raise ValueError('Run maintenance without a target override')
    last = store / 'idle-sweep.json'
    if not dry_run and not wait_seconds and last.exists() and 0 <= time.time() - last.stat().st_mtime < BACKOFF:
        return {'state': 'cooldown', 'free_bytes': free}
    # During continuous builds an idle gap might never come. Only join the
    # regular FIFO for sustained pressure with a known cold cache. Nobody
    # already running or waiting is preempted. Recheck under the build lock.
    if sustained and free < 26_000_000_000 and _cold_roots(root, store, time.time()):
        wait_seconds = 600
    if not wait_seconds and cargo_run.build_processes():
        return {'state': 'busy', 'free_bytes': free}
    try:
        with cargo_run.build_lock(store / 'cargo.lock', wait_seconds):
            cargo_run.drain_recorded_tests(store, time.monotonic())
            free = shutil.disk_usage(root).free
            if free >= POLICY.min_free_bytes:
                return {'state': 'reserve_met', 'free_bytes': free}
            cold = _cold_roots(root, store, time.time())
            if not cold:
                return {'state': 'no_idle_cache', 'free_bytes': free}
            receipt = cache.trim_locked(root, store, POLICY, dry_run=dry_run, idle_roots=cold)
            return {'state': receipt['state'], 'free_bytes': shutil.disk_usage(root).free,
                    'receipt': receipt['receipt_path'], 'errors': receipt['errors'],
                    'removed_bytes': receipt['removed_allocated_bytes'],
                    'profiles': receipt.get('evicted_profiles', [])}
    except TimeoutError:
        return {'state': 'busy', 'free_bytes': free}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('primary', type=Path)
    parser.add_argument('--dry-run', action='store_true')
    parser.add_argument('--wait-seconds', type=int, default=0, help='Queue an explicit one-off visit')
    args = parser.parse_args()
    result = maintain(args.primary.resolve(strict=True), dry_run=args.dry_run,
                      wait_seconds=args.wait_seconds)
    print(json.dumps(result, indent=2))
    if result.get('errors'):
        sys.exit(1)


if __name__ == '__main__':
    main()
