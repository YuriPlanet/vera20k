"""Private retention implementation; cargo_run owns its lock, registry and CLI.

Only compiler objects, complete incremental sessions, executables a newer one of
the same name replaced in a Cargo deps directory, the Cargo profile output of a
cache whose checkout is gone and, while free space is short, a cache profile
unused for an hour are disposable. Preserved labels and all surviving references
remain protected. Never infer that linking made its
debug objects disposable: Mach-O executables commonly refer to them by pathname.
"""
from __future__ import annotations

from contextlib import ExitStack
from dataclasses import asdict, dataclass
from decimal import Decimal, InvalidOperation
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple
import uuid

GIB = 1024 ** 3


def gib_bytes(value: str) -> int:
    try:
        number = Decimal(value)
        if not number.is_finite() or number < 0:
            raise ValueError('Cache sizes must be finite and nonnegative')
        if number > Decimal(2 ** 63 - 1) / GIB:
            raise ValueError('Cache sizes must fit a signed 64-bit byte count')
        return int(number * GIB)
    except (InvalidOperation, OverflowError) as error:
        raise ValueError('Expected a finite nonnegative size in GiB') from error


# Each worktree that builds tests and a fast game keeps 0.6-6.4 GiB of
# incremental sessions. A 4 GiB budget covered about one of the ten worktrees
# active on 2026-10-17: passes then removed sessions minutes old, and the next
# one-line edit compiled its crate from scratch (75-110 s instead of 15-20 s).
# 16 GiB keeps the newest sessions of the worktrees active in the last hours.
# The total budget fits this 228 GiB volume, which also holds Ghidra's database
# and backups and captures: at 40 GiB free space settled near 28 GiB rather
# than the reserve, which still trims whenever the volume runs short.
# The reserve covers one build and the writes beside it. In the receipts from
# 2026-09-30 to 10-18, free space starting at 20 GiB or less fell at most
# 7.2 GiB before the next pass. On 2026-10-18 the volume's 12-16 GiB free sat
# below the former 16 GiB reserve for hours, blocking builds 12 GiB admits.
# A pass the reserve starts trims past it by the headroom. Trimming only back to
# the reserve made the next build due another pass: on 2026-10-19 87 passes of
# about a minute each held the build lock for 108 minutes, each freeing 4-6 GiB
# that builds used up within about ten minutes.
@dataclass(frozen=True)
class CachePolicy:
    cache_bytes: int = 40 * GIB
    incremental_bytes: int = 16 * GIB
    min_free_bytes: int = 12 * GIB
    free_headroom_bytes: int = 8 * GIB

    def __post_init__(self):
        if any(type(value) is not int or value < 0 for value in asdict(self).values()):
            raise ValueError('Cache byte limits must be nonnegative integers')

    @classmethod
    def from_env(cls, cache=None, incremental=None, free=None, headroom=None):
        return cls(*(gib_bytes(value if value is not None else os.environ.get(key, default))
                     for value, key, default in (
                         (cache, 'VERA20K_CACHE_GIB', '40'),
                         (incremental, 'VERA20K_INCREMENTAL_GIB', '16'),
                         (free, 'VERA20K_MIN_FREE_GIB', '12'),
                         (headroom, 'VERA20K_FREE_HEADROOM_GIB', '8'))))


# Protect a profile's working set for an hour, even below the admission
# floor. Throwing away a recent incremental graph to make room for a build
# can force that very build to regenerate it. Admission measures space again
# and refuses to start if cold and disposable files did not free enough.
ACTIVE_PROFILE_SECONDS = 60 * 60
# A registered cache whose checkout is gone, unused at least this long, is
# reclaimed whatever the budgets; see _abandoned_roots. A run holds its checkout's
# lock, so the wait only covers a checkout removed and recreated at the same path.
# Feature worktrees live about an hour: at an hour, and with passes up to two
# hours apart, six caches of removed worktrees held 28 GB on 2026-10-20 while
# free space fell to 16 GiB.
ABANDONED_SECONDS = 10 * 60
# Receipts are an audit trail of recent passes: 3,883 held 1.1 GiB on 2026-10-19.
RECEIPT_SECONDS = 7 * 24 * 60 * 60


def _json(path: Path):
    from tools.cargo_run import _manifest_object
    _regular(path)
    return json.loads(path.read_text(), object_pairs_hook=_manifest_object)


def _plain(path: Path):
    """No symlinks/junctions beneath a canonical path, including its parents."""
    for parent in [*reversed(path.parents), path]:
        info = parent.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, 'st_file_attributes', 0) & 0x400:
            raise ValueError(f'Cache path contains a link or reparse point: {parent}')


def _regular(path: Path):
    _plain(path)
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode):
        raise ValueError(f'Expected regular retention input: {path}')
    return info


def _identity(path: Path) -> tuple:
    info = _regular(path)
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns,
            info.st_ctime_ns, info.st_nlink)


def _dependency_identity(path: Path) -> tuple | None:
    """Absent references are degraded evidence; links/errors are not absence."""
    if not path.is_absolute() or '..' in path.parts:
        raise ValueError(f'Unresolved debug dependency: {path}')
    try:
        return _identity(path)
    except FileNotFoundError:
        # _plain walks from root: a dangling symlink is rejected before its
        # nonexistent child can be mistaken for an already missing object.
        return None


def _record_identity(path: Path) -> tuple | None:
    """A runner record's identity (registry, latest record, label manifest).

    The runner only replaces records whole, so each new version has a new inode;
    an edit in place changes size or mtime. Ctime is left out: on the development
    Mac on 2026-10-21 each rewrite of the registry or a latest record was followed
    by a ctime change without a write, usually within a second but sometimes 15 s
    or more later, and a 20 s pass that began just after a run registered blocked
    on it.
    """
    try:
        return ('record', *_identity(path)[:4])
    except FileNotFoundError:
        return None


def _current_identity(path: Path, recorded) -> tuple | None:
    """A watched input's identity now, in the form recorded for it."""
    if recorded is not None and recorded[0] == 'record':
        return _record_identity(path)
    return _dependency_identity(path)


def _apple_dwarfdump() -> Path | None:
    # Apple's objdump is LLVM and does not implement GNU --dwarf=info,no-follow-links.
    tool = Path('/Library/Developer/CommandLineTools/usr/bin/llvm-dwarfdump')
    if sys.platform == 'darwin' and shutil.which('objdump') == '/usr/bin/objdump' and tool.is_file():
        return tool
    return None


def _inspection_revision() -> str:
    # Successful references depend only on the executable and inspector. Their
    # existence/identity is checked afresh each pass, including missing paths.
    files = [Path(__file__), Path(__file__).with_name('_cargo_macho.py'),
             Path(__file__).with_name('_cargo_pe.py'),
             Path(__file__).with_name('_cargo_elf.py'),
             Path(__file__).with_name('cargo_run.py')]
    digest = hashlib.sha256()
    for path in files:
        if path.exists():
            digest.update(path.read_bytes())
    for name in ('readelf', 'objdump'):
        tool = shutil.which(name)
        digest.update(repr((sys.platform, name, tool, _identity(Path(tool).resolve()) if tool else None)).encode())
    if tool := _apple_dwarfdump():
        digest.update(repr((tool, _identity(tool.resolve()))).encode())
    return digest.hexdigest()


def _inspect_cached(store: Path, binary: Path, revision: str, preserved, counters) -> set[Path]:
    """Cache inspection, never the current protection/deletion decision.

    Metadata equality includes ctime and inode, not just mtime/size. Unknown
    inode platforms re-inspect. Cached failures never authorize deletion and
    expire after five minutes, or immediately on binary/inspector changes.
    """
    identity = _identity(binary)
    expected = preserved[1]['sha256'] if preserved else None
    key = hashlib.sha256(str(binary).encode()).hexdigest()
    # Older runners replace <key>.json on every revision change. Keep our two
    # most recently written inspector versions together, separate from theirs.
    # Both formats have a top-level binary path for _prune_inspections.
    path = store / 'inspections' / (key + '-v2.json')
    stamp = {'binary': str(binary), 'identity': list(identity), 'expected_sha256': expected}
    inspectors = {}
    if identity[1] and path.exists():
        data = _json(path)
        if (not isinstance(data, dict) or not isinstance(data.get('inspectors'), dict)
                or not 1 <= len(data['inspectors']) <= 2
                or not all(isinstance(item, dict) for item in data['inspectors'].values())):
            raise ValueError('Malformed dependency inspection cache')
        if all(key in data and data[key] == value for key, value in stamp.items()):
            inspectors = data['inspectors']
        if revision in inspectors:
            record = inspectors[revision]
            retry = record.get('retry_after', 0)
            if isinstance(record.get('error'), str) and isinstance(retry, (int, float)) and time.time() < retry:
                counters['failure_hits'] += 1
                raise ValueError('Unchanged dependency inspection failure (cached up to 300s): ' + record['error'])
            if isinstance(record.get('references'), list) and all(isinstance(v, str) for v in record['references']):
                refs = {Path(v) for v in record['references']}
                if any(not v.is_absolute() or '..' in v.parts for v in refs):
                    raise ValueError('Invalid cached debug reference')
                counters['hits'] += 1
                return refs

    def save(**record):
        inspectors.pop(revision, None)
        if len(inspectors) == 2:
            del inspectors[next(iter(inspectors))]
        inspectors[revision] = record
        _write(path, dict(stamp, inspectors=inspectors))

    counters['misses'] += 1
    try:
        if preserved:
            from tools.cargo_run import preserved_artifact
            preserved_artifact(*preserved)
        refs = _dependencies(binary)
        if _identity(binary) != identity:
            raise ValueError(f'Executable changed during inspection: {binary}')
    except (OSError, ValueError, subprocess.SubprocessError, UnicodeError) as error:
        save(error=str(error), retry_after=time.time() + 300)
        raise
    save(references=sorted(map(str, refs)))
    return refs


def _prune_inspections(directory: Path) -> int:
    """Remove the inspection record of each executable that no longer exists.

    A record answers only for its executable's current identity, so once the
    file is gone no pass reads it again; without this the store keeps one
    record for every executable ever built. An unreadable record stays: the
    read that reaches it decides.
    """
    removed = 0
    for entry in os.scandir(directory):
        if not entry.name.endswith('.json') or not entry.is_file(follow_symlinks=False):
            continue
        try:
            binary = json.loads(Path(entry.path).read_text()).get('binary')
        except (OSError, ValueError, AttributeError):
            continue
        if isinstance(binary, str) and os.path.isabs(binary) and not os.path.exists(binary):
            try:
                os.unlink(entry.path)
            except OSError:
                continue  # Gone already, or the next pass removes it.
            removed += 1
    return removed


def _directory_identity(path: Path) -> tuple:
    _plain(path)
    info = path.stat()
    if not stat.S_ISDIR(info.st_mode):
        raise ValueError(f'Expected retention directory: {path}')
    return (info.st_dev, info.st_ino, info.st_mtime_ns, info.st_ctime_ns)


def _write(path: Path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    _plain(path.parent)
    if path.exists():
        _regular(path)
    with tempfile.NamedTemporaryFile(mode='w', dir=path.parent, delete=False,
                                     prefix='.retention-', encoding='utf-8') as output:
        pending = Path(output.name)
        json.dump(value, output, indent=2)
        output.write('\n')
    try:
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)


def _reported_profile(target: Path, source: Path) -> str | None:
    """Only exact host/cross-target executable layouts actually reported by Cargo."""
    from tools.cargo_run import HOST_PROFILES
    if not source.is_relative_to(target):
        return None
    parts = source.relative_to(target).parts
    if len(parts) in (2, 3) and parts[0] in HOST_PROFILES:
        if len(parts) == 2 or parts[1] in {'deps', 'examples'}:
            return parts[0]
    if len(parts) in (3, 4) and parts[1] in HOST_PROFILES:
        if len(parts) == 3 or parts[2] in {'deps', 'examples'}:
            return '/'.join(parts[:2])
    return None


def register_locked(root: Path, store: Path, target: Path, artifacts=(), profile=None) -> list[Path]:
    """Record even failed/check/unlabelled/custom-target invocations under owner lock.

    `profile` is the host profile directory the run builds into, if known; retention
    ranks each profile of a cache by its last use. Returns this checkout's other
    registered caches that still exist, so the caller can report a split cache.
    """
    from tools.cargo_run import build_store
    target.mkdir(parents=True, exist_ok=True)
    _plain(target)
    _, namespace = build_store(root)
    if target.parent.name != 'owned-worktrees' or target.name != namespace:
        raise ValueError(f'Not this checkout\'s owned target: {target}')
    path = store / 'cache-roots.json'
    data = _json(path) if path.exists() else {'schema': 1, 'roots': {}}
    if not isinstance(data, dict) or type(data.get('schema')) is not int or data['schema'] != 1 or not isinstance(data.get('roots'), dict):
        raise ValueError('Malformed owned cache registry')
    prior = data['roots'].get(str(target), {})
    if not isinstance(prior, dict) or not isinstance(prior.get('profiles', []), list):
        raise ValueError('Malformed owned cache entry')
    profiles = set(prior.get('profiles', []))
    profiles.update(found for source in artifacts if (found := _reported_profile(target, source)))
    now = time.time()
    # Use times only rank caches for eviction; a malformed record starts over.
    uses = dict(recorded) if isinstance(recorded := prior.get('profile_use_unix'), dict) else {}
    if profile is not None:
        uses[profile] = now
    data['roots'][str(target)] = {'checkout': str(root), 'last_use_unix': now,
                                'profiles': sorted(profiles), 'profile_use_unix': uses}
    _write(path, data)
    return [Path(other) for other, entry in data['roots'].items()
            if other != str(target) and isinstance(entry, dict)
            and entry.get('checkout') == str(root) and Path(other).is_dir()]


def _owned_root(checkout: str, target: Path, store: Path, stores: dict) -> Path | None:
    from tools.cargo_run import build_store
    if not isinstance(checkout, str) or not Path(checkout).is_absolute():
        raise ValueError('Cache registry requires an absolute checkout')
    if not target.is_absolute() or '..' in target.parts:
        raise ValueError('Cache registry requires an absolute target')
    # Historical compatibility aliases may point to canonical checkouts. Resolve
    # that anchor, then reject links within the actual cache tree.
    checkout_path = Path(checkout).resolve()
    if not checkout_path.exists() or not target.exists():
        return None  # Never adopt an abandoned/unverifiable cache for deletion.
    # Labels share checkouts; each lookup runs Git once per inventory.
    if checkout_path not in stores:
        stores[checkout_path] = build_store(checkout_path)
    actual_store, namespace = stores[checkout_path]
    if (actual_store.resolve() != store.resolve() or target.parent.name != 'owned-worktrees'
            or target.name != namespace):
        raise ValueError(f'Cache ownership mismatch: {target}')
    _plain(target)
    canonical = target.resolve()
    if not canonical.is_dir():
        raise ValueError(f'Owned target is not a directory: {canonical}')
    return canonical


def _abandoned_roots(root: Path, store: Path) -> set[Path]:
    """Registered caches whose checkout is gone: output nothing can build into again.

    A removed worktree leaves its cache, and _owned_root adopts only caches of live
    checkouts, so on 2026-10-19 five such caches held 17.8 GiB that no budget
    counted. The registry proves ownership: the cache sits in this repository's
    cache root under the namespace of its recorded checkout path, that path no
    longer exists, no run holds the checkout's lock, and the cache has been idle
    for ABANDONED_SECONDS.
    """
    from tools.cargo_run import build_store, owned_target
    registry = store / 'cache-roots.json'
    if not registry.exists():
        return set()
    data = _json(registry)
    if not isinstance(data, dict) or not isinstance(data.get('roots'), dict):
        raise ValueError('Malformed owned cache registry')
    _, namespace = build_store(root)
    cache_root = owned_target(root, namespace).parent
    abandoned = set()
    for name, entry in data['roots'].items():
        if not isinstance(entry, dict):
            raise ValueError('Malformed owned cache entry')
        checkout, used = entry.get('checkout'), entry.get('last_use_unix')
        target = Path(name)
        if (not isinstance(checkout, str) or not Path(checkout).is_absolute()
                or type(used) not in (int, float) or Path(checkout).exists()
                or target.parent != cache_root or not target.is_dir()
                or target.name != hashlib.sha256(os.fsencode(checkout)).hexdigest()[:16]
                or not time.time() - used >= ABANDONED_SECONDS
                or _checkout_running(store, target.name)):
            continue
        try:
            _plain(target)
        except ValueError:
            continue  # A linked cache is unverifiable; never adopt it for deletion.
        abandoned.add(target)
    return abandoned


def _abandoned_output(cache: Path, path: Path) -> bool:
    """Cargo's own output in an abandoned cache: profile trees and root files.

    A host build keeps one tree per profile in the cache root; a `--target` build
    keeps them in <triple>, beside a CACHEDIR.TAG. The profile can be one the runner
    has no name for (tools/scale_bench.py builds `shipping`, tools/wasm/build.py
    `wasm`), so such a tree is known by Cargo's .fingerprint directory, which a
    stopped pass leaves behind: only a finished pass removes directories. Host trees
    alone were reclaimed until four removed worktrees' wasm32 output, 8.3 GB that no
    pass could select, held builds below the free-space reserve on 2026-11-09.
    """
    from tools.cargo_run import HOST_PROFILES
    parts = path.relative_to(cache).parts
    if (len(parts) > 1 and parts[0] in HOST_PROFILES) or parts in (
            ('.rustc_info.json',), ('.future-incompat-report.json',), ('CACHEDIR.TAG',)):
        return True
    return parts[1:] == ('CACHEDIR.TAG',) or any(
        len(parts) > depth and cache.joinpath(*parts[:depth], '.fingerprint').is_dir()
        for depth in (1, 2))


def _inputs(root: Path, store: Path, *, preserved_checks=None, profiles=None, notes=None, uses=None):
    """Owned cache roots, protected executables and the inputs a pass watches.

    `uses` receives each registered root's last use and, where its runs recorded
    one, each host profile directory's; a malformed time only loses its rank.
    """
    from tools.cargo_run import HOST_PROFILES, preserved_manifest, build_store, owned_target
    roots, binaries, watched, stores = set(), set(), {}, {}
    registry = store / 'cache-roots.json'
    if registry.exists():
        data = _json(registry)
        if not isinstance(data, dict) or type(data.get('schema')) is not int or data['schema'] != 1 or not isinstance(data.get('roots'), dict):
            raise ValueError('Malformed owned cache registry')
        watched[registry] = _record_identity(registry)
        for name, entry in data['roots'].items():
            if not isinstance(entry, dict):
                raise ValueError('Malformed owned cache entry')
            if path := _owned_root(entry.get('checkout'), Path(name), store, stores):
                roots.add(path)
                if uses is not None:
                    times = [(path, entry.get('last_use_unix'))]
                    if isinstance(recorded := entry.get('profile_use_unix'), dict):
                        times += [(path / profile, used) for profile, used in recorded.items()
                                  if profile in HOST_PROFILES]
                    for key, used in times:
                        if type(used) in (int, float):
                            uses[key] = max(uses.get(key, used), used)
                declared = entry.get('profiles', [])
                if not isinstance(declared, list):
                    raise ValueError('Malformed cache profiles')
                for profile in declared:
                    if (not isinstance(profile, str) or len(profile.split('/')) not in (1, 2)
                            or profile.split('/')[-1] not in HOST_PROFILES
                            or any(part in ('', '.', '..') or '\\' in part or ':' in part for part in profile.split('/'))):
                        raise ValueError('Malformed cache profile directory')
                    if profiles is not None:
                        profiles.add(path / profile)
    artifacts = store / 'artifacts'
    if artifacts.exists():
        _plain(artifacts)
        for label in sorted(artifacts.iterdir()):
            if label.name.startswith('.pending-'):
                raise ValueError(f'Incomplete preserved build: {label}')
            directory, target, entries = preserved_manifest(store, label.name)
            manifest_path = directory / 'manifest.json'
            data = _json(manifest_path)
            watched[manifest_path] = _record_identity(manifest_path)
            # Schema-1 historical manifests did not necessarily record checkout.
            # Still verify/protect every executable; adopt only proven roots.
            if data.get('checkout') is not None:
                if path := _owned_root(data['checkout'], target, store, stores):
                    roots.add(path)
                    if profiles is not None:
                        for entry in entries:
                            if profile := _reported_profile(target, Path(entry['source'])):
                                profiles.add(path / profile)
            for entry in entries:
                from tools.cargo_run import _label_path
                binary = _label_path(directory, entry['file'])
                _regular(binary)
                if preserved_checks is not None:
                    preserved_checks[binary] = (directory, entry)
                binaries.add(binary)
                watched[binary] = _identity(binary)
    latest = store / 'latest'
    if latest.exists():
        _plain(latest)
        # Latest is mutable, unlike validation labels. The resolver already
        # excludes missing/replaced outputs. Retain the record, report stale
        # entries, and inspect any replacement binary as a live cache consumer.
        for record in sorted(latest.iterdir()):
            data = _json(record)
            watched[record] = _record_identity(record)
            if not isinstance(data, dict):
                raise ValueError(f'Malformed latest build: {record}')
            for profile, entries in data.items():
                if profile not in HOST_PROFILES or not isinstance(entries, dict):
                    raise ValueError(f'Malformed latest profile: {record}')
                for entry in entries.values():
                    if not isinstance(entry, dict) or not isinstance(entry.get('path'), str):
                        raise ValueError(f'Malformed latest executable: {record}')
                    binary = Path(entry['path'])
                    if not binary.is_absolute() or '..' in binary.parts:
                        raise ValueError(f'Invalid latest executable: {binary}')
                    if not binary.exists():
                        if notes is not None:
                            notes.append(f'Stale latest output is absent (record retained): {binary}')
                        continue
                    watched[binary] = _identity(binary)
                    if notes is not None:
                        notes.append(f'Protecting actual output at mutable latest path: {binary}')
                    binaries.add(binary)
    # The current default root is safe to discover without a prior label.
    _, namespace = build_store(root)
    if path := _owned_root(str(root), owned_target(root, namespace), store, stores):
        roots.add(path)
    if profiles is not None:
        profiles.update(cache / profile for cache in roots for profile in HOST_PROFILES)
    return roots, binaries, watched


def _files(root: Path, directory_states=None, skipped=None):
    """Inventory without following directory links or accepting special files.

    `skipped` receives each directory that holds a link, reparse point or special file.
    """
    pending = [root]
    while pending:
        base = pending.pop()
        # Snapshot BEFORE scandir discovers entries; after-inventory snapshots
        # accept a new executable published in the discovery gap.
        identity = _directory_identity(base)
        if directory_states is not None:
            directory_states[base] = identity
        with os.scandir(base) as entries:
            for entry in entries:
                path = Path(entry.path)
                # DirEntry.stat reports st_ino/st_dev/st_nlink as zero on Windows.
                # Real lstat is required for inode accounting and hardlink safety.
                # https://docs.python.org/3.12/library/os.html#os.DirEntry.stat
                info = path.lstat()
                if stat.S_ISDIR(info.st_mode) and not getattr(info, 'st_file_attributes', 0) & 0x400:
                    pending.append(path)
                elif stat.S_ISREG(info.st_mode) and not getattr(info, 'st_file_attributes', 0) & 0x400:
                    yield path, info
                elif skipped is not None:
                    skipped.add(base)


def _allocated(info) -> int:
    # st_blocks is actual allocated space on Unix, logical size is the conservative
    # portable fallback. Observed volume free space is recorded separately.
    return getattr(info, 'st_blocks', (info.st_size + 511) // 512) * 512


def _allocated_total(infos) -> int:
    unique, unidentified = {}, 0
    for info in infos:
        if info.st_ino:
            unique[info.st_dev, info.st_ino] = info
        else:
            # A filesystem may not expose inode identity. Never collapse all
            # unknown files into one entry and falsely report an empty budget.
            unidentified += _allocated(info)
    return unidentified + sum(_allocated(info) for info in unique.values())


class _CacheLinks:
    """Account for paths separately from the allocation shared by their inode."""

    def __init__(self, inventory, increments):
        self.keys = {path: (info.st_dev, info.st_ino) if info.st_ino else path
                     for path, info in inventory.items()}
        self.aliases = {}
        for path, key in self.keys.items():
            self.aliases.setdefault(key, set()).add(path)
        self.remaining = {key: set(paths) for key, paths in self.aliases.items()}
        self.incremental = {key: paths & increments for key, paths in self.aliases.items()}
        self.sizes = {key: _allocated(inventory[next(iter(paths))])
                      for key, paths in self.aliases.items()}
        self.closed = set()
        for key, paths in self.aliases.items():
            identities = {(info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns,
                           info.st_ctime_ns, info.st_nlink)
                          for path in paths for info in (inventory[path],)}
            if len(identities) == 1 and next(iter(identities))[-1] == len(paths):
                self.closed.add(key)

    def eligible(self, path):
        # Unknown outside links cannot establish a complete allocation closure.
        return self.keys[path] in self.closed

    def projected_release(self, path, chosen):
        """Count an allocation when its last alias joins the plan.

        Share the inventory with the preflight. The projection never advances
        the actual unlink counters, which can follow a different plan.
        """
        key = self.keys[path]
        incremental, size = self.incremental[key], self.sizes[key]
        return (size if self.aliases[key] <= chosen else 0,
                size if path in incremental and incremental <= chosen else 0)

    def remove(self, path):
        key = self.keys[path]
        paths, incremental = self.remaining[key], self.incremental[key]
        paths.remove(path)
        was_incremental = path in incremental
        incremental.discard(path)
        return (self.sizes[key] if not paths else 0,
                self.sizes[key] if was_incremental and not incremental else 0)


def _magic(path: Path) -> bytes:
    with path.open('rb') as source:
        return source.read(4)


MACH = {b'\xcf\xfa\xed\xfe', b'\xce\xfa\xed\xfe', b'\xfe\xed\xfa\xcf',
        b'\xfe\xed\xfa\xce', b'\xca\xfe\xba\xbe', b'\xbe\xba\xfe\xca',
        b'\xca\xfe\xba\xbf', b'\xbf\xba\xfe\xca'}
# Compiler intermediates, Cargo bookkeeping and dep-info are never executables, so a
# pass reads no magic from them: on 2026-10-21 it read 160,000 such files twice.
NOT_EXECUTABLES = {'.o', '.obj', '.rlib', '.rmeta', '.a', '.bin', '.pdb', '.dwo', '.dwp',
                   '.bc', '.d', '.json', '.timestamp'}
# What rustc writes into an incremental session: the dependency graph, query cache,
# work-product index and metadata, each codegen unit's object and, under ThinLTO
# (the fast profile), its pre-LTO bitcode and the import keys. Before the last two
# were listed no fast-profile session was eligible: on 2026-10-21 they held 17.5 of
# the 38 GiB of incremental sessions in live caches.
# https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_codegen_ssa/src/back/write.rs
# https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_codegen_llvm/src/back/lto.rs
SESSION_FILES = {'dep-graph.bin', 'dep-graph.part.bin', 'query-cache.bin', 'work-products.bin',
                 'metadata.rmeta', 'thin-lto-past-keys.bin'}
SESSION_SUFFIXES = ('.o', '.pre-lto.bc')


def _stream(command: list[str], consume, *, env=None):
    # Large lib-test debug maps can exceed 70MiB; don't buffer symbols. Stderr
    # may exceed a pipe buffer too. Zero status alone does not prove completeness.
    with tempfile.TemporaryFile(mode='w+t', encoding='utf-8') as diagnostic:
        with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=diagnostic,
                              text=True, encoding='utf-8', errors='strict', env=env) as child:
            assert child.stdout is not None
            try:
                result = consume(child.stdout)
            except Exception:
                # Drain instead of killing anything; this is only our inspector.
                for _ in child.stdout:
                    pass
                child.wait()
                raise
            status = child.wait()
        diagnostic.seek(0)
        error = diagnostic.read(4096)
        if status or error:
            raise ValueError(f'Debug dependency inspection failed ({status}): {error.strip()}')
        return result


def _embedded_dwarf(binary: Path, tool_name: str, option: str, *, required=False):
    # GNU binutils 2.38 lacks do-not-use-debuginfod. No link following plus an
    # empty server list keeps inspection local on both old and new versions.
    # https://sourceware.org/binutils/docs/binutils/readelf.html
    # https://sourceware.org/binutils/docs/binutils/objdump.html
    tool = shutil.which(tool_name)
    if not tool:
        raise ValueError(f'DWARF dependency inspection requires GNU {tool_name}')
    def dwarf(lines):
        found_header = False
        for line in lines:
            found_header |= 'Contents of the .debug_info section:' in line or 'Contents of the .debug_types section:' in line
            if any(name in line for name in ('DW_AT_dwo_name', 'DW_AT_GNU_dwo_name',
                                             'DW_AT_GNU_dwo_id', 'DW_UT_skeleton',
                                             'DW_UT_split_compile', 'DW_UT_split_type')):
                raise ValueError('Unsupported split-DWARF dependency closure')
        if required and not found_header:
            raise ValueError('Unrecognized PE DWARF inspection')
    env = dict(os.environ, DEBUGINFOD_URLS='', LC_ALL='C')
    _stream([tool, option + 'info,no-follow-links', str(binary)], dwarf, env=env)


def _dependencies(binary: Path) -> set[Path]:
    magic = _magic(binary)
    if magic in MACH:
        from tools._cargo_macho import dependencies
        return dependencies(binary)
    if magic[:2] == b'MZ':
        from tools._cargo_pe import check_llvm_dwarf, dwarf_sections
        sections = dwarf_sections(binary)
        if sections and (tool := _apple_dwarfdump()):
            command = [str(tool), '--debug-info', '--debug-types', '--debug-abbrev',
                       '--recurse-depth=0', str(binary)]
            _stream(command, lambda lines: check_llvm_dwarf(lines, sections),
                    env=dict(os.environ, DEBUGINFOD_URLS='', LC_ALL='C'))
        elif sections:
            _embedded_dwarf(binary, 'objdump', '--dwarf=', required=True)
        return set()
    if magic == b'\x7fELF':
        from tools._cargo_elf import may_hold_debug_information
        if not may_hold_debug_information(binary):
            return set()
        # GNU readelf supports this complete DWARF/link inspection. llvm-readelf
        # does not expose --debug-dump=info; do not infer compatible options.
        # https://sourceware.org/binutils/docs/binutils/readelf.html
        tool = shutil.which('readelf')
        if not tool:
            raise ValueError('ELF dependency inspection requires GNU readelf')
        def sections(lines):
            external = ('.gnu_debuglink', '.gnu_debugaltlink', '.debug_sup',
                        '.debug_cu_index', '.debug_tu_index', '.zdebug_')
            found_header = False
            for line in lines:
                found_header |= 'Section Headers:' in line
                if any(name in line for name in external):
                    raise ValueError('Unsupported external/compressed ELF debug closure')
            if not found_header:
                raise ValueError('Unrecognized ELF section inspection')
        _stream([tool, '--wide', '--sections', str(binary)], sections)
        _embedded_dwarf(binary, 'readelf', '--debug-dump=')
        return set()  # Embedded DWARF needs no original compiler object.
    raise ValueError(f'Unsupported executable debug dependency format: {binary}')


def _checkout_running(store: Path, namespace: str) -> bool:
    """Whether a cargo_run holds this checkout's lock; this process's own run counts.

    Probes cargo_run.file_lock's lock without creating it: a run creates the file
    before locking it, and the pass watches the store directory for changes.
    """
    try:
        handle = (store / 'checkouts' / f'{namespace}.lock').open('rb')
    except FileNotFoundError:
        return False
    with handle:
        try:
            if os.name == 'nt':
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                fcntl.flock(handle, fcntl.LOCK_UN)
        except (BlockingIOError, PermissionError):
            return True
    return False


def _superseded(store: Path, roots, profiles, inventory, links, executables) -> tuple[set[Path], set[str]]:
    """Cache executables an equally named newer one in its deps directory replaced.

    Cargo keeps every test and bin executable whose hash changed with features,
    flags or the toolchain. Each kept itself and every object its debug map names
    protected, so a pass under pressure met neither budget: on 2026-10-18 26 such
    Mach-O executables held 3.2 GiB plus 5.5 GiB of objects only they named. The
    newest of each name stays, as does any executable of a checkout whose run
    holds its lock: that run may execute its own recorded tests after Cargo.
    Windows executables and their PDBs stay unless a later change pairs them.

    The second value names the checkouts whose held lock alone kept an otherwise
    reclaimable executable alive. Releasing such a lock makes that executable
    reclaimable, so a pass that found nothing removable because of it names them,
    and a later pass does not trust its receipt once they are free.
    """
    names = {}
    deps = {profile / 'deps' for profile in profiles}
    for path in executables:
        match = re.fullmatch(r'(.+)-[0-9a-f]{16}', path.name)
        if match and path.parent in deps and _magic(path) in MACH | {b'\x7fELF'}:
            names.setdefault((path.parent, match[1]), []).append(path)
    running = {}
    superseded = set()
    locked = set()
    for paths in names.values():
        paths.sort(key=lambda path: (inventory[path].st_mtime_ns, path.name))
        for path in paths[:-1]:
            namespace = next(cache.name for cache in roots if path.is_relative_to(cache))
            if namespace not in running:
                running[namespace] = _checkout_running(store, namespace)
            if inventory[path].st_nlink == 1 and links.eligible(path):
                if running[namespace]:
                    locked.add(namespace)
                else:
                    superseded.add(path)
    return superseded, locked


def _profile_uses(roots, profiles, uses: dict) -> dict:
    """Each cache profile directory's last use, which ranks its working set.

    The last run the registry records for the profile, else its cache's last run
    (a run registers when it starts and when Cargo ends); 0 for a root no run
    registered.
    """
    used = {}
    for profile in profiles:
        cache = next(cache for cache in roots if profile.is_relative_to(cache))
        used[profile] = uses.get(profile, uses.get(cache, 0.0))
    return used


def _idle_outputs(store: Path, roots, profiles, inventory, used: dict,
                  idle_before: float) -> tuple[dict, set[str], float | None]:
    """The files of each cache profile unused for an hour; see ACTIVE_PROFILE_SECONDS.

    A short reserve takes everything Cargo and rustc wrote there: libraries, build
    scripts, fingerprints and executables, the latest build --resolve names
    included, and what the finalized sessions' own groups leave: rustc's lock file
    beside each session and sessions a stopped build left. The next build seeds
    dependencies from another cache (_cargo_seed) and compiles the rest. The pass
    keeps what an executable it keeps names, PE images and debug sidecars, which
    it does not pair with their executables. Retained units are never reseeded.

    On 2026-11-29 the live caches held 40 GiB, almost none of it incremental, while
    free space sat at 11.6 GiB: a pass found the reserve short and nothing it could
    remove, so the runner refused builds below it. Seeded files share blocks with
    their source, so this reclaims less than it unlinks: clearing ten profiles idle
    1.5-4 days by hand unlinked 9.2 GiB and freed 3.5 GiB.

    Also report locked checkouts and when the next file-age hold expires.
    An interrupted build can leave new files behind a stale registry entry.
    """
    prefixes = {os.path.join(profile, ''): profile for profile in profiles if used[profile] < idle_before}
    outputs, locked, running = {}, set(), {}
    starts = tuple(prefixes)
    for path in inventory:
        text = str(path)
        if starts and text.startswith(starts):
            outputs.setdefault(prefixes[next(start for start in starts if text.startswith(start))], []).append(path)
    retry_at = None
    for profile in sorted(outputs):
        newest = max(inventory[path].st_mtime for path in outputs[profile])
        if newest >= idle_before:
            expires = newest + ACTIVE_PROFILE_SECONDS
            retry_at = expires if retry_at is None else min(retry_at, expires)
            del outputs[profile]
            continue
        namespace = next(cache.name for cache in roots if profile.is_relative_to(cache))
        if namespace not in running:
            running[namespace] = _checkout_running(store, namespace)
        if running[namespace]:
            locked.add(namespace)
            del outputs[profile]
    return outputs, locked, retry_at


# Kinds of retention group, in the order a pass considers them.
ABANDONED, DISPOSABLE, WORKING_SET = -1, 0, 1


class _Group(NamedTuple):
    """Files a pass removes together."""
    paths: list
    incremental: bool
    age: int  # Newest st_mtime_ns of its paths.
    kind: int
    after: frozenset  # Older executables that must go first.
    profile: Path | None  # The cache profile directory a working set belongs to.
    output: bool = False  # An idle profile's files; see _idle_outputs.


class _Eviction:
    """Which groups one pass takes, in order; a profile's working set leaves whole.

    An abandoned cache's output always goes; disposable files (superseded sessions,
    orphaned objects, older executables) while any target is unmet. Only idle
    profiles contribute working sets, for either a short reserve or an exceeded
    budget. Their other outputs go only for a short reserve.
    """

    def __init__(self, policy: CachePolicy, free_target: int):
        self.policy, self.free_target = policy, free_target
        self.evicted = []  # Profiles in the order their working sets went.

    def wanted(self, group: _Group, total: int, incremental: int, free: int) -> bool:
        if group.output:
            return free < self.free_target
        if group.kind == ABANDONED or group.profile in self.evicted:
            return True
        if free < self.free_target:
            return True
        over = total > self.policy.cache_bytes or (
            group.incremental and incremental > self.policy.incremental_bytes)
        return over

    def take(self, group: _Group) -> bool:
        """Note a group the pass takes; True when it starts its profile's eviction."""
        if group.kind != WORKING_SET or group.profile in self.evicted:
            return False
        self.evicted.append(group.profile)
        return True


def trim_locked(root: Path, store: Path, policy: CachePolicy, *, dry_run=False,
                idle_roots: set[Path] | None = None, old_variants: set[Path] | None = None,
                recheck_idle=None) -> dict:
    """Called ONLY while cargo_run holds its build lock; never apply an old plan.

    An optional background sweep narrows deletion to idle, unlocked caches
    and explicitly selected old variants of incremental sessions.
    Still inspect every live binary, including those outside the sweep.
    """
    from tools.cargo_run import build_processes, file_lock
    if old_variants and idle_roots is None:
        raise ValueError('Old variants require a restricted background sweep')
    old_variants = old_variants or set()
    receipt = {'schema': 1, 'started_unix': time.time(), 'dry_run': dry_run,
               'policy': asdict(policy), 'state': 'blocked', 'errors': [], 'notes': [],
               'removed_files': [], 'removed_allocated_bytes': 0, 'removed_logical_bytes': 0}
    devices = {}
    receipt['degraded_debug_inputs'] = {}
    receipt['inspection_cache'] = {'hits': 0, 'misses': 0, 'failure_hits': 0}
    checkout_guards = ExitStack()
    try:
        abandoned = _abandoned_roots(root, store)
        if idle_roots is not None:
            abandoned &= idle_roots
        receipt['abandoned_roots'] = sorted(map(str, abandoned))
        if not dry_run:
            # Only resolve_binary reads a latest record, for its live checkout.
            for cache in sorted(abandoned):
                record = store / 'latest' / f'{cache.name}.json'
                if record.exists():
                    _regular(record)
                    record.unlink()
                    receipt['notes'].append(f'Removed the latest record of abandoned cache {cache}')
        (store / 'inspections').mkdir(parents=True, exist_ok=True)
        _plain(store / 'inspections')
        if not dry_run:
            (store / 'checkouts').mkdir(exist_ok=True)
            _plain(store / 'checkouts')
        revision = _inspection_revision()
        store_directories = {path: _directory_identity(path) for path in (
            store, store / 'artifacts', store / 'latest') if path.exists()}
        profiles, uses, skipped = set(), {}, set()
        roots, binaries, watched = _inputs(root, store, profiles=profiles, notes=receipt['notes'], uses=uses)
        directory_states = {}
        inventory = {path: info for cache in sorted(roots) for path, info in _files(cache, directory_states, skipped)}
        leftovers = {path: (cache, info) for cache in sorted(abandoned)
                     for path, info in _files(cache, directory_states)}
        inventory.update((path, info) for path, (_, info) in leftovers.items())
        # _files captured each directory before scanning it. Use this same
        # snapshot for the receipt instead of traversing every cache twice.
        used = _profile_uses(roots, profiles, uses)
        idle_before = time.time() - ACTIVE_PROFILE_SECONDS
        receipt['cache_state'] = _state_digest(roots, profiles, used, idle_before, abandoned,
                                                binaries, watched, directory_states)
        directory_states.update(store_directories)
        total = _allocated_total(inventory.values())
        # Paths compare as strings below: Path.is_relative_to builds every parent,
        # and over about 100,000 cache files it took most of each 40-60 s pass.
        incremental_dirs = {os.path.join(profile, 'incremental', ''): profile for profile in profiles}
        increments = {path for path in inventory if str(path).startswith(tuple(incremental_dirs))}
        incremental = _allocated_total(inventory[path] for path in increments)
        # An abandoned cache may be gone by the final measurement; its parent stays.
        devices = {cache.stat().st_dev: cache for cache in [
            *(cache.parent for cache in sorted(abandoned)), *sorted(roots)]}
        free = {str(device): shutil.disk_usage(cache).free for device, cache in devices.items()}
        short = any(count < policy.min_free_bytes for count in free.values())
        receipt.update(roots=[str(path) for path in sorted(roots)], cache_allocated_bytes=total,
                       incremental_allocated_bytes=incremental, free_before=free, reserve_short=short,
                       selected_files=[], protected_files=0)
        pressure = bool(leftovers) or total > policy.cache_bytes or incremental > policy.incremental_bytes or short
        if not pressure:
            receipt['state'] = 'under_budget'
        else:
            preserved_checks = {}
            verified_roots, verified_binaries, watched = _inputs(
                root, store, preserved_checks=preserved_checks, notes=receipt['notes'])
            if verified_roots != roots or verified_binaries != binaries:
                raise ValueError('Build registry changed during cache inventory')
            # Watch discovery directories too: a newly published label/bin may
            # introduce a dependency not present in the original inventory.
            directories = {path.parent for path in watched}
            directories.update(path for path in (store / 'artifacts', store / 'latest') if path.exists())
            for path in directories:
                directory_states.setdefault(path, _directory_identity(path))
            published = set(binaries)
            images = set()  # PE images: an idle profile keeps them; see _idle_outputs.
            # Include unlabelled lib tests, examples and build-script executables.
            # No dependence on Unix executable bits (Windows does not have them).
            for path, info in inventory.items():
                # An abandoned cache's own executables protect nothing; it goes whole.
                if path in leftovers or not info.st_size or path.suffix in NOT_EXECUTABLES:
                    continue
                magic = _magic(path)
                if magic in MACH | {b'\x7fELF'} or magic[:2] == b'MZ':
                    binaries.add(path)
                    if magic[:2] == b'MZ':
                        images.add(path)
            links = _CacheLinks(inventory, increments)
            superseded, lock_protected = _superseded(
                store, roots, profiles, inventory, links, binaries - published)
            idle_profiles, output_locked, retry_at = _idle_outputs(
                store, roots, profiles, inventory, used, idle_before)
            if retry_at is not None:
                receipt['recheck_after_unix'] = retry_at
            outputs = idle_profiles if short else {}
            if idle_roots is not None:
                # The worker narrows the ordinary eligible set further.
                superseded = set()
                outputs = {profile: files for profile, files in outputs.items()
                           if profile.parent in idle_roots and profile in uses}
            idle = {path: profile for profile, paths in outputs.items() for path in paths}
            receipt['superseded_executables'] = sorted(map(str, superseded))
            # The checkouts whose held lock alone kept an otherwise reclaimable
            # executable or idle profile alive. Releasing one makes it reclaimable,
            # so a later pass must not read this receipt as evidence that no
            # file was removable.
            receipt['lock_protected_namespaces'] = sorted(lock_protected | output_locked)
            protected = binaries - superseded
            needed = {}  # Objects only superseded executables name, and those executables.
            held = set()  # Idle profiles' files that an executable the pass keeps names.
            # Immutable validation inputs first: an already broken label can
            # stop safely before scanning numerous rebuildable cache binaries.
            for binary in sorted(binaries, key=lambda path: (path not in preserved_checks, str(path))):
                watched[binary] = _identity(binary)
                missing = []
                # The idle profile this executable leaves with; one outside any,
                # or one the pass keeps (see below), keeps all it names.
                owner = idle.get(binary)
                if owner is not None and (binary in images or not links.eligible(binary)):
                    owner = None
                for dependency in _inspect_cached(store, binary, revision,
                                                  preserved_checks.get(binary), receipt['inspection_cache']):
                    previously_seen = dependency in watched
                    identity = watched[dependency] if previously_seen else _dependency_identity(dependency)
                    watched[dependency] = identity
                    if identity is None:
                        missing.append(str(dependency))
                    else:
                        if not previously_seen:
                            with dependency.open('rb') as source:
                                if source.read(8) == b'!<thin>\n':
                                    raise ValueError(f'Unsupported thin-archive debug closure: {dependency}')
                        if binary in superseded:
                            needed.setdefault(dependency, set()).add(binary)
                        else:
                            protected.add(dependency)
                            if owner is None or idle.get(dependency) != owner:
                                held.add(dependency)
                if missing:
                    receipt['degraded_debug_inputs'][str(binary)] = sorted(missing)
            receipt['protected_files'] = len(protected)
            groups = [_Group([path], False, inventory[path].st_mtime_ns, DISPOSABLE, frozenset(), None)
                      for path in sorted(superseded - protected)]
            # Only exact Cargo profile/deps *.rcgu.o; never arbitrary *.o.
            deps = {profile / 'deps' for profile in profiles}
            for path, info in inventory.items():
                if (path.name.endswith('.rcgu.o') and path.parent in deps
                        and links.eligible(path) and path not in protected):
                    groups.append(_Group([path], False, info.st_mtime_ns, DISPOSABLE,
                                         frozenset(needed.get(path, ())), None))
            # Cargo output of an abandoned cache goes first, whatever the budgets.
            for path, (cache, info) in leftovers.items():
                if _abandoned_output(cache, path) and links.eligible(path) and path not in protected:
                    groups.append(_Group([path], False, info.st_mtime_ns, ABANDONED, frozenset(), None))
            sessions, session_profiles = {}, {}
            for path in increments:
                # Cargo incremental/<crate-hash>/s-<session>/<files>.
                text = str(path)
                prefix = next(prefix for prefix in incremental_dirs if text.startswith(prefix))
                crate, _, rest = text[len(prefix):].partition(os.sep)
                name, _, rest = rest.partition(os.sep)
                if name.startswith('s-') and rest:
                    session = prefix + crate + os.sep + name
                    sessions.setdefault(session, []).append(path)
                    session_profiles[session] = incremental_dirs[prefix]
            sessions = {Path(session): paths for session, paths in sessions.items()}
            session_profiles = {Path(session): profile for session, profile in session_profiles.items()}
            newest = {}
            for session, paths in sessions.items():
                # rustc starts from a crate's newest finalized session; one still
                # being written, or left by a stopped build, never replaces it.
                if session.name.endswith('-working'):
                    continue
                age = max(inventory[path].st_mtime_ns for path in paths)
                previous = newest.get(session.parent)
                if previous is None or (age, str(session)) > (previous[0], str(previous[1])):
                    newest[session.parent] = (age, session)
            for session, paths in sessions.items():
                # rustc publishes complete immutable sessions and reuses objects
                # through hardlinks. Evict the full finalized cache, preserving
                # required deps paths even when they share its object inodes.
                # https://doc.rust-lang.org/stable/nightly-rustc/src/rustc_incremental/persist/fs.rs.html
                if session.name.endswith('-working'):
                    continue
                if any(path in protected or not links.eligible(path)
                       or not (path.name in SESSION_FILES or path.name.endswith(SESSION_SUFFIXES))
                       for path in paths):
                    continue
                # Links and special entries are not in inventory: don't partially
                # delete a session containing any such unknown input. A file added
                # since the inventory changes a directory the preflight compares.
                if any(directory == session or directory.is_relative_to(session) for directory in skipped):
                    continue
                kind = WORKING_SET if newest[session.parent][1] == session else DISPOSABLE
                age = max(inventory[path].st_mtime_ns for path in paths)
                if (session in old_variants and session_profiles[session] in uses
                        and age < idle_before * 1e9):
                    # An old hash loses only this finalized incremental session.
                    # Never start working-set or profile eviction on its behalf.
                    kind = DISPOSABLE
                groups.append(_Group(sorted(paths), True, age,
                                     kind, frozenset().union(*(needed.get(path, ()) for path in paths)),
                                     session_profiles[session] if kind == WORKING_SET else None))
            # The rest of an idle profile, for a short reserve; see _idle_outputs.
            # PDBs and dSYM bundles stay: the pass does not pair a debug sidecar
            # with its executable.
            grouped = {path for group in groups for path in group.paths}
            for profile, paths in outputs.items():
                paths = [path for path in paths if path not in grouped and path not in held
                         and path not in images and path.suffix.lower() != '.pdb'
                         and not any(part.endswith('.dSYM') for part in path.parts) and links.eligible(path)]
                if paths:
                    # Executables before the objects they name, should the pass stop.
                    paths.sort(key=lambda path: (path not in binaries, str(path)))
                    groups.append(_Group(paths, False, max(inventory[path].st_mtime_ns for path in paths),
                                         WORKING_SET, frozenset(), profile, True))
            if idle_roots is not None:
                # A warm profile can lose only a nominated, complete old
                # session. Even its orphaned deps and fingerprints stay.
                groups = [group for group in groups
                          if group.kind == ABANDONED or group.paths[0] in idle
                          or (group.incremental and group.kind == DISPOSABLE
                              and group.paths[0].parent in old_variants
                              and group.age < idle_before * 1e9)]
                receipt['eligible_old_variants'] = sorted(str(group.paths[0].parent) for group in groups
                                                         if group.paths[0].parent in old_variants)
            # Disposable files go oldest first; an object an older executable names
            # sorts after it, never alone first. Working sets follow, whole cache
            # profiles least recently used first.
            groups.sort(key=lambda group: (
                group.kind, used[group.profile] if group.kind == WORKING_SET else 0.0,
                str(group.profile or ''), max([group.age, *(inventory[path].st_mtime_ns for path in group.after)]),
                bool(group.after), str(group.paths[0])))
            # A short reserve is restored with headroom; see CachePolicy.
            free_target = policy.min_free_bytes + (policy.free_headroom_bytes if short else 0)
            receipt['profile_last_use'] = {str(profile): used[profile] for profile in sorted(
                {group.profile for group in groups if group.kind == WORKING_SET})}
            # Apply the same guard before preview, preflight and every fallback
            # on a volume where deleting shared files releases fewer blocks.
            groups = [group for group in groups
                      if group.kind != WORKING_SET or group.profile in idle_profiles]
            unchanged = _Eviction(policy, free_target)
            receipt['removable_groups'] = sum(
                unchanged.wanted(group, total, incremental, free[str(inventory[group.paths[0]].st_dev)])
                for group in groups)
            selected, projected_free, projected_total, projected_incremental = [], dict(free), total, incremental
            chosen = set()
            plan = _Eviction(policy, free_target)
            for group in groups:
                device = str(inventory[group.paths[0]].st_dev)
                if not plan.wanted(group, projected_total, projected_incremental, projected_free[device]):
                    continue
                if not group.after <= chosen:
                    continue
                plan.take(group)
                selected.append(group.paths)
                for path in group.paths:
                    chosen.add(path)
                    released, incremental_released = links.projected_release(path, chosen)
                    projected_total -= released
                    projected_incremental -= incremental_released
                    projected_free[device] += released
            receipt['selected_files'] = [str(path) for paths in selected for path in paths]
            receipt['evicted_profiles'] = list(map(str, plan.evicted))
            receipt['projected_removed_allocated_bytes'] = total - projected_total
            receipt['projected_remaining_cache_bytes'] = projected_total
            receipt['projected_remaining_incremental_bytes'] = projected_incremental
            receipt['projected_free_after'] = projected_free
            # Complete preflight before FIRST deletion. Kernel lock serializes
            # cooperating tasks; stat checks also detect external mutation.
            if build_processes():
                raise ValueError('Unwrapped Cargo/rustc became active; no deletion')
            if idle_roots is not None:
                protected_roots = idle_roots | {session.parents[3] for session in old_variants}
                if any(_checkout_running(store, path.name) for path in protected_roots):
                    raise ValueError('A build requested an idle cache during inspection; no deletion')
                if recheck_idle is not None and not recheck_idle():
                    raise ValueError('Cache activity changed during inspection; no deletion')
            # A cache abandoned since inventory waits for the next pass.
            if not abandoned <= _abandoned_roots(root, store):
                raise ValueError('Abandoned cache ownership changed during inspection')
            for path, identity in watched.items():
                if _current_identity(path, identity) != identity:
                    raise ValueError(f'Debug dependency changed during inspection: {path}')
            # Preflight every eligible fallback too: APFS clones/snapshots can
            # reclaim less than allocated bytes, requiring further cold entries.
            candidate_paths = {path for paths, *_ in groups for path in paths}
            # Every known alias participates in preflight, including required debug
            # paths which must survive removal of a sibling incremental alias.
            alias_paths = {alias for path in candidate_paths
                           for alias in links.aliases[links.keys[path]]}
            candidates = {path: _identity(path) for path in alias_paths}
            for path, identity in candidates.items():
                info = inventory[path]
                if identity != (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns, info.st_nlink):
                    raise ValueError(f'Compiler cache changed during inspection: {path}')
            receipt['state'] = 'planned' if dry_run else 'trimmed'
            for path, identity in directory_states.items():
                if _directory_identity(path) != identity:
                    raise ValueError(f'Cache/build discovery directory changed: {path}')
            # A request takes its checkout lock before queuing for the build
            # lock we hold. Recheck every possible working set (including
            # fallbacks) after inspection and keep it reserved through deletion.
            # Never wait in this lock order. A queued build wins immediately.
            profiles_at_risk = {g.profile for g in groups if g.kind == WORKING_SET}
            namespaces = {next(root.name for root in roots if profile.is_relative_to(root))
                          for profile in profiles_at_risk}
            for namespace in sorted(namespaces):
                if dry_run:
                    if _checkout_running(store, namespace):
                        raise ValueError('A build requested an idle cache during inspection; no deletion')
                    continue
                lock = store / 'checkouts' / f'{namespace}.lock'
                if os.path.lexists(lock):
                    _regular(lock)
                try:
                    checkout_guards.enter_context(file_lock(lock, time.monotonic()))
                except TimeoutError as error:
                    raise ValueError('A build requested an idle cache during inspection; no deletion') from error
            if not dry_run:
                receipt['selected_files'], receipt['evicted_profiles'] = [], []
                remaining_total, remaining_incremental, checked_at = total, incremental, 0.0
                removed = set()
                cleared = []  # Idle profiles whose compiled output went.
                eviction = _Eviction(policy, free_target)
                # Cache parents change from our unlinks; label/latest
                # directories do not. Keep checking those publications.
                caches = tuple(os.path.join(cache, '') for cache in roots | abandoned)
                publications = {path: identity for path, identity in directory_states.items()
                                if not os.path.join(path, '').startswith(caches)}
                for group in groups:
                    paths = group.paths
                    device = inventory[paths[0]].st_dev
                    actual_free = shutil.disk_usage(devices[device]).free
                    if not eviction.wanted(group, remaining_total, remaining_incremental, actual_free):
                        continue
                    if not group.after <= removed:
                        continue
                    if time.monotonic() - checked_at >= 1:
                        if build_processes():
                            raise ValueError('Unwrapped Cargo/rustc became active; stopping deletion')
                        if abandoned and not abandoned <= _abandoned_roots(root, store):
                            raise ValueError('Abandoned cache ownership changed before deletion')
                        for path, identity in watched.items():
                            if _current_identity(path, identity) != identity:
                                raise ValueError(f'Debug dependency changed before deletion: {path}')
                        for path, identity in publications.items():
                            if _directory_identity(path) != identity:
                                raise ValueError(f'Build publication changed before deletion: {path}')
                        checked_at = time.monotonic()
                    if eviction.take(group):
                        receipt['evicted_profiles'].append(str(group.profile))
                    receipt['selected_files'].extend(str(path) for path in paths)
                    for path in paths:
                        key = links.keys[path]
                        # Validate the entire inode closure before each unlink.
                        # Checking only this path would miss mutation of a retained
                        # alias after a previous removal changed inode ctime/nlink.
                        survivors = links.remaining[key] - {path}
                        for alias in links.remaining[key]:
                            if _identity(alias) != candidates[alias]:
                                raise ValueError(f'Compiler cache changed before unlink: {alias}')
                        prior = candidates[path]
                        path.unlink()
                        removed.add(path)
                        # An older executable and its objects are inspected inputs.
                        watched.pop(path, None)
                        receipt['removed_files'].append(str(path))
                        released, incremental_released = links.remove(path)
                        receipt['removed_allocated_bytes'] += released
                        receipt['removed_logical_bytes'] += inventory[path].st_size
                        remaining_total -= released
                        remaining_incremental -= incremental_released
                        receipt['remaining_cache_allocated_bytes'] = remaining_total
                        receipt['remaining_incremental_allocated_bytes'] = remaining_incremental
                        # Own unlinks change ctime/nlink of every surviving alias.
                        # Accept exactly that scoped transition, never changes to
                        # inode, contents metadata or an unexpected link count.
                        updates = {}
                        for alias in survivors:
                            identity = _identity(alias)
                            if identity[:4] != prior[:4] or identity[5] != prior[5] - 1:
                                raise ValueError(f'Compiler cache alias changed after unlink: {alias}')
                            updates[alias] = identity
                        for alias, identity in updates.items():
                            candidates[alias] = identity
                            if alias in watched:
                                watched[alias] = identity
                    # Remove empty session directories only. Never recursive rmtree.
                    if paths and paths[0].parent.name.startswith('s-'):
                        try:
                            paths[0].parent.rmdir()
                        except OSError:
                            pass
                    if group.output:
                        cleared.append(group.profile)
                projected_total, projected_incremental = remaining_total, remaining_incremental
                # An idle profile's emptied directories go too, deepest first (never
                # rmtree). Even an empty fingerprint tree prevents reseeding.
                for profile in cleared:
                    for directory, _, _ in os.walk(profile, topdown=False):
                        try:
                            os.rmdir(directory)
                        except OSError:
                            pass
                # Empty directories of abandoned caches go too, deepest first (never
                # rmtree); a cache left empty leaves the registry.
                emptied = set()
                for cache in sorted(abandoned):
                    for directory, _, _ in os.walk(cache, topdown=False):
                        try:
                            os.rmdir(directory)
                        except OSError:
                            pass
                    if not cache.exists():
                        emptied.add(str(cache))
                if emptied:
                    registry = store / 'cache-roots.json'
                    data = _json(registry)
                    data['roots'] = {name: entry for name, entry in data['roots'].items() if name not in emptied}
                    _write(registry, data)
                    receipt['removed_abandoned_roots'] = sorted(emptied)
            receipt['free_after'] = {str(device): shutil.disk_usage(cache).free
                                     for device, cache in devices.items()}
            receipt['unmet_targets'] = {
                'cache_bytes': max(0, projected_total - policy.cache_bytes),
                'incremental_bytes': max(0, projected_incremental - policy.incremental_bytes),
                'free_bytes': {key: max(0, policy.min_free_bytes - count)
                               for key, count in (projected_free if dry_run else receipt['free_after']).items()}}
        if not dry_run:
            receipt['removed_inspection_records'] = _prune_inspections(store / 'inspections')
    except (OSError, ValueError, subprocess.SubprocessError, UnicodeError) as error:
        receipt['state'] = 'partial' if receipt['removed_files'] else 'blocked'
        receipt['errors'].append(str(error))
    finally:
        checkout_guards.close()
    if devices:
        measured = {}
        for device, cache in devices.items():
            try:
                measured[str(device)] = shutil.disk_usage(cache).free
            except OSError as error:
                measured[str(device)] = None
                receipt['errors'].append(f'Final free-space measurement unavailable: {error}')
                receipt['state'] = 'partial' if receipt['removed_files'] else 'blocked'
        receipt['free_after'] = measured
        receipt['observed_free_delta_bytes'] = {
            device: count - receipt['free_before'][device]
            if count is not None and device in receipt.get('free_before', {}) else None
            for device, count in measured.items()}
    receipt['finished_unix'] = time.time()
    receipt['notes'] = list(dict.fromkeys(receipt['notes']))
    if idle_roots is not None:
        # A restricted sweep says nothing about whether a normal pass is due.
        # Keep a bounded summary outside the build runner's receipt history.
        path = store / ('idle-preview.json' if dry_run else 'idle-sweep.json')
        summary = {k: v for k, v in receipt.items()
                   if k not in ('selected_files', 'removed_files', 'notes', 'degraded_debug_inputs')}
        summary.update(selected_count=len(receipt.get('selected_files', ())),
                       removed_count=len(receipt['removed_files']),
                       degraded_count=len(receipt['degraded_debug_inputs']))
        _write(path, summary)
        receipt['receipt_path'] = str(path)
        return receipt
    path = store / 'retention' / f'{time.time_ns()}-{uuid.uuid4().hex[:8]}.json'
    _write(path, receipt)
    receipt['receipt_path'] = str(path)
    cutoff = time.time_ns() - RECEIPT_SECONDS * 1_000_000_000
    for name in os.listdir(path.parent):
        if (match := re.fullmatch(r'(\d+)-[0-9a-f]{8}\.json', name)) and int(match[1]) < cutoff:
            try:
                (path.parent / name).unlink()
            except OSError:
                pass  # The pass is complete; an old receipt can go next time.
    return receipt


def _free_bytes(path: Path) -> int:
    """A first build may have neither a target directory nor a build store yet."""
    while True:
        try:
            return shutil.disk_usage(path).free
        except FileNotFoundError:
            if path.parent == path or path.is_symlink():
                raise
            path = path.parent


def trim(root: Path, policy: CachePolicy, timeout: float, *, dry_run=False, if_low_space=False) -> dict:
    from tools.cargo_run import build_lock, build_store, owned_target
    store, namespace = build_store(root)
    if if_low_space and not dry_run:
        raise ValueError('Conditional cache checks are previews only')

    def reserve_check():
        # Advisory only. Cargo admission always measures again under the lock.
        free = {'target': _free_bytes(owned_target(root, namespace)), 'store': _free_bytes(store)}
        state = 'reserve_met' if min(free.values()) >= policy.min_free_bytes else 'reserve_short'
        return {'dry_run': True, 'state': state, 'errors': [], 'free_bytes': free,
                'min_free_bytes': policy.min_free_bytes}

    if if_low_space and (check := reserve_check())['state'] == 'reserve_met':
        return check
    with build_lock(store / 'cargo.lock', timeout):
        # Another owner may have restored the reserve while we waited.
        if if_low_space and (check := reserve_check())['state'] == 'reserve_met':
            return check
        receipt = trim_locked(root, store, policy, dry_run=dry_run)
        if if_low_space:
            # A new target can be on a volume with no registered caches yet.
            receipt['prebuild_check'] = check
        return receipt


# The soft budgets are enforced after a build at most this often; see retention_due.
# They take no working set of a profile used within ACTIVE_PROFILE_SECONDS, and a
# short reserve always gets a pass, so an interval pass reclaims only idle caches.
AUTOMATIC_INTERVAL_SECONDS = 2 * 60 * 60


def _last_applied_pass(store: Path) -> tuple[Path, dict, float] | None:
    """Newest receipt that was not a dry run, with its finish time; None if unknown."""
    directory = store / 'retention'
    try:
        names = [name for name in os.listdir(directory) if re.fullmatch(r'\d+-[0-9a-f]{8}\.json', name)]
        for name in sorted(names, key=lambda name: int(name.split('-')[0]), reverse=True):
            receipt = json.loads((directory / name).read_text())
            if receipt['dry_run'] is False:
                return directory / name, receipt, float(receipt['finished_unix'])
    except (OSError, ValueError, KeyError, TypeError):
        pass
    return None


def _state_digest(roots, profiles, used, idle_before, abandoned, binaries, watched, directories) -> str:
    """Digest of every input that decides which files a pass may remove.

    Removability depends on the registered roots and profiles, the protected
    executables, the cache trees and which profiles are idle, never on the budgets
    or free space. Creating, removing or relinking a cache file changes its
    directory's identity.
    """
    state = [sorted(map(str, roots)), sorted(map(str, profiles)),
             sorted((str(path), watched[path]) for path in binaries),
             sorted(str(profile) for profile, last_use in used.items() if last_use < idle_before),
             sorted(map(str, abandoned)),
             sorted((str(path), *identity) for path, identity in directories.items())]
    return hashlib.sha256(json.dumps(state).encode()).hexdigest()


def _cache_state(root: Path, store: Path) -> str:
    """Recheck a previous no-op pass without inventorying individual files."""
    profiles, uses = set(), {}
    roots, binaries, watched = _inputs(root, store, profiles=profiles, uses=uses)
    used = _profile_uses(roots, profiles, uses)
    idle_before = time.time() - ACTIVE_PROFILE_SECONDS
    directories = {}
    abandoned = _abandoned_roots(root, store)
    for cache in sorted(roots | abandoned):
        _plain(cache)
        pending = [cache]
        while pending:
            base = pending.pop()
            info = base.lstat()
            directories[base] = (info.st_dev, info.st_ino, info.st_mtime_ns, info.st_ctime_ns)
            with os.scandir(base) as entries:
                for entry in entries:
                    # The directories _files walks: no links or reparse points.
                    if entry.is_dir(follow_symlinks=False):
                        path = Path(entry.path)
                        if not getattr(path.lstat(), 'st_file_attributes', 0) & 0x400:
                            pending.append(path)
    return _state_digest(roots, profiles, used, idle_before, abandoned, binaries, watched, directories)


def _futile_pass(root: Path, store: Path, policy: CachePolicy, volumes) -> Path | None:
    """Receipt of a recent pass whose result a new pass would only repeat.

    That pass found nothing removable, and nothing that decides removability has
    changed since. The interval bounds trust in the digest, as for the budgets. A
    short reserve takes idle profile outputs the budgets leave, so while it is short only a
    pass that found it short counts.

    A receipt written before the locks were recorded proves nothing about them,
    and a checkout whose lock has since been released holds executables a new
    pass can reclaim: neither is evidence that nothing is removable now.
    """
    if (last := _last_applied_pass(store)) is None:
        return None
    path, receipt, finished = last
    # File timestamps can age out even when no directory or registration
    # changed. Do not let a cached no-op delay a newly eligible cleanup.
    retry_at = receipt.get('recheck_after_unix')
    if retry_at is not None and (type(retry_at) not in (int, float) or time.time() >= retry_at):
        return None
    try:
        short = any(shutil.disk_usage(volume).free < policy.min_free_bytes for volume in volumes)
    except OSError:
        short = True
    if (receipt.get('state') != 'trimmed' or receipt.get('errors') != []
            or receipt.get('removable_groups') != 0 or (short and receipt.get('reserve_short') is not True)
            or not 0 <= time.time() - finished < AUTOMATIC_INTERVAL_SECONDS):
        return None
    protected = receipt.get('lock_protected_namespaces')
    if not isinstance(protected, list):
        return None
    try:
        if any(not _checkout_running(store, namespace) for namespace in protected):
            return None
    except (OSError, ValueError):
        return None
    try:
        return path if receipt.get('cache_state') == _cache_state(root, store) else None
    except (OSError, ValueError, subprocess.SubprocessError, UnicodeError):
        return None


def retention_due(root: Path, store: Path, policy: CachePolicy, volumes) -> bool:
    """Whether a pass after a build can matter now.

    A pass inventories every registered cache, which takes seconds and grows with
    each worktree, so the soft budgets are enforced at most once per interval. A
    volume below the reserve, or one that cannot be measured, always gets a pass,
    as does a cache abandoned since the newest applied pass: it is reclaimed
    whatever the budgets. A cache that pass already reported and left (files a
    live or saved build still names) starts no further pass.
    """
    try:
        if any(shutil.disk_usage(volume).free < policy.min_free_bytes for volume in volumes):
            return True
    except OSError:
        return True
    last = _last_applied_pass(store)
    if last is None or not 0 <= time.time() - last[2] < AUTOMATIC_INTERVAL_SECONDS:
        return True
    reported = last[1].get('abandoned_roots')
    try:
        abandoned = _abandoned_roots(root, store)
    except (OSError, ValueError, subprocess.SubprocessError):
        return False  # The interval pass reports a malformed registry.
    return not isinstance(reported, list) or not {str(path) for path in abandoned} <= set(reported)


def automatic_locked(root: Path, store: Path, policy: CachePolicy, volumes=()):
    # Below the reserve every build requests a pass before and after Cargo. Once
    # the rest of the cache is protected, each pass inventoried it again to remove
    # nothing: on 2026-10-18 ten such passes of 78-140 s held the shared lock
    # between 09:35 and 11:15 while builds queued. Admission still measures.
    if futile := _futile_pass(root, store, policy, volumes):
        print(f'Cache retention: skipped; no removable cache since {futile}',
              file=sys.stderr, flush=True)
        return
    receipt = trim_locked(root, store, policy)
    print(f"Cache retention: {receipt['state']}, removed {receipt['removed_allocated_bytes']} "
          f"allocated bytes; {receipt['receipt_path']}", file=sys.stderr, flush=True)
    if receipt.get('degraded_debug_inputs'):
        print(f"Saved/live builds with already missing debug inputs: {len(receipt['degraded_debug_inputs'])}; see receipt",
              file=sys.stderr, flush=True)
    if receipt['errors']:
        print('Cache deletion stopped: ' + receipt['errors'][0].splitlines()[0][:500],
              file=sys.stderr, flush=True)
