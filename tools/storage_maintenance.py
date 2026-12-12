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
QUEUE_BELOW = 28_000_000_000
BACKOFF = 10 * 60


def _open_roots(checkouts: dict[Path, Path]) -> set[Path]:
    """Protect apps, editors, dev servers and terminals outside the build runner."""
    files = subprocess.check_output(['/usr/sbin/lsof', '-nP', '-u', str(os.getuid()), '-Fn0'],
                                    timeout=15)
    names = {field[1:] for raw in files.split(b'\0')
             if (field := raw.lstrip(b'\n')).startswith(b'n/')}
    busy = set()
    for target, checkout in checkouts.items():
        cache_path, source = os.fsencode(target), os.fsencode(checkout)
        # Our own build lock and unrelated caches are under the primary tree.
        ignored = (source + b'/.git/', source + b'/target/')
        if any(name == cache_path or name.startswith(cache_path + b'/') or name == source
               or (name.startswith(source + b'/') and not name.startswith(ignored))
               for name in names):
            busy.add(target)
    return busy


def _cold_roots(root: Path, store: Path, now: float) -> set[Path]:
    """Cheap shortlist only. trim_locked independently proves ownership and closure."""
    directory = root / 'target' / 'owned-worktrees'
    registry = store / 'cache-roots.json'
    if not directory.is_dir() or not registry.exists():
        return set()
    cache._plain(directory)
    if directory.stat().st_dev != root.stat().st_dev:
        return set()
    cold = {}
    abandoned = cache._abandoned_roots(root, store)
    for name, entry in cache._json(registry)['roots'].items():
        target = Path(name)
        used = entry.get('last_use_unix')
        if (target.parent != directory or type(used) not in (int, float)
                or not 0 < used <= now - cache.ABANDONED_SECONDS
                or target.is_symlink() or not target.is_dir()
                or cache._checkout_running(store, target.name)):
            continue
        # A missing checkout on a disconnected drive is not evidence of retirement.
        checkout = Path(entry['checkout'])
        if not checkout.parent.is_dir() or checkout.parent.stat().st_dev != root.stat().st_dev:
            continue
        if target in abandoned:
            # Use the runner's shorter grace period only for proven, removed
            # checkouts. Timing reports alone should never trigger a sweep.
            if any(not item.is_symlink() and item.is_dir() and (
                    (item / '.fingerprint').is_dir() or (item / 'CACHEDIR.TAG').is_file())
                   for item in target.iterdir()):
                cold[target] = checkout
            continue
        times = entry.get('profile_use_unix', {})
        if (checkout.is_dir() and used < now - cache.ACTIVE_PROFILE_SECONDS
                and any(profile in times and (target / profile / '.fingerprint').is_dir()
                        for profile in cargo_run.HOST_PROFILES)):
            cold[target] = checkout
    return cold.keys() - _open_roots(cold) if cold else set()


def maintain(root: Path, *, dry_run=False, wait_seconds=0, sustained=False, on_queue=None) -> dict:
    free = shutil.disk_usage(root).free
    if free >= POLICY.min_free_bytes:
        return {'state': 'reserve_met', 'free_bytes': free}
    store, _ = cargo_run.build_store(root)
    if store != root / '.git' / 'owned-builds' or not store.is_dir():
        raise ValueError('Expected the primary repository with a build store')
    if os.environ.get('CARGO_TARGET_DIR'):
        raise ValueError('Run maintenance without a target override')
    last = store / 'idle-sweep.json'
    scheduled = not dry_run and not wait_seconds

    def cooling_down():
        return scheduled and last.exists() and 0 <= time.time() - last.stat().st_mtime < BACKOFF

    if cooling_down():
        return {'state': 'cooldown', 'free_bytes': free}
    # During continuous builds an idle gap might never come. Only join the
    # regular FIFO for sustained pressure with a known cold cache. Nobody
    # already running or waiting is preempted. Recheck under the build lock.
    if sustained and free < QUEUE_BELOW and _cold_roots(root, store, time.time()):
        wait_seconds = 30 * 60
        if on_queue is not None:
            on_queue({'state': 'queued', 'free_bytes': free})
    if not wait_seconds and cargo_run.build_processes():
        return {'state': 'busy', 'free_bytes': free}
    try:
        with cargo_run.build_lock(store / 'cargo.lock', wait_seconds):
            cargo_run.drain_recorded_tests(store, time.monotonic())
            free = shutil.disk_usage(root).free
            if free >= POLICY.min_free_bytes:
                return {'state': 'reserve_met', 'free_bytes': free}
            if cooling_down():
                return {'state': 'cooldown', 'free_bytes': free}
            cold = _cold_roots(root, store, time.time())
            if not cold:
                return {'state': 'no_idle_cache', 'free_bytes': free}
            receipt = cache.trim_locked(root, store, POLICY, dry_run=dry_run, idle_roots=cold)
            return {'state': receipt['state'], 'free_bytes': shutil.disk_usage(root).free,
                    'receipt': receipt['receipt_path'], 'errors': receipt['errors'],
                    'removed_bytes': receipt['removed_allocated_bytes'],
                    'profiles': receipt.get('evicted_profiles', [])}
    except TimeoutError:
        # A long wait can span another sweep or an archive transfer.
        free = shutil.disk_usage(root).free
        state = 'reserve_met' if free >= POLICY.min_free_bytes else 'busy'
        return {'state': state, 'free_bytes': free}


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
