"""Reclaim APFS blocks without discarding rustc's finalized incremental data or libraries.

Only a private copy is passed to the compressor. A short, nonblocking admission
check protects the snapshot and another protects publication. No build waits
for compression or verification, and new builds invalidate pending copies.
"""
from __future__ import annotations

from contextlib import contextmanager
import ctypes
from functools import lru_cache
import hashlib
import mmap
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time

from tools import _cargo_cache as cache
from tools import cargo_run
from tools.share_worktree_assets import LIBC, CLONE_NOFOLLOW_ANY, _check

COMPRESSOR = Path('/opt/homebrew/bin/afsctool')
SESSION = re.compile('s-[0-9a-z]{10}-[0-9a-z]{7}-[0-9a-z]{25}')
CRATE = re.compile('[a-zA-Z0-9_]+-[0-9a-z]{13}')
METADATA = ('dep-graph.bin', 'query-cache.bin')
CROSS_TARGETS = ('x86_64-pc-windows-gnu', 'aarch64-linux-android', 'wasm32-wasip1')
CARGO_TAG = (b'Signature: 8a477f597d28d172789f06886806bc55\n'
             b'# This file is a cache directory tag created by cargo.\n')
LIBRARY = re.compile(r'lib([A-Za-z0-9_]+)-([0-9a-f]{16})\.(?:rlib|rmeta)')
# macOS sys/attr.h, ATTR_CMNEXT_PRIVATESIZE. A shared clone can cost
# more disk space after compression, even with an excellent ratio.
PRIVATE_SIZE = struct.pack('=HH5I', 5, 0, 0, 0, 0, 0, 8)
MIN_AGE = 10 * 60
MIN_BYTES = 1024**2
UF_COMPRESSED = 0x20
# Large graphs can consume several GiB in one ten-minute interval. When the
# runner has less than one build of headroom, compact finalized graphs sooner.
# Keep the admission floor, a metadata margin and twice each file's size.
_DEFAULT = cache.CachePolicy()
STAGING_RESERVE = _DEFAULT.min_free_bytes + 64 * 1024**2
LOW_SPACE = _DEFAULT.min_free_bytes + _DEFAULT.free_headroom_bytes
LARGE_GRAPH = 8 * 1024**2
LOW_SPACE_AGE = 2 * 60
# Do not spend each visit retrying already compressed bitcode or other
# incompressible data. This can only postpone compression, never authorize it.
_skipped: dict[Path, tuple] = {}


def _private(path: Path, size: int) -> bool:
    buf = ctypes.create_string_buffer(12)
    # FSOPT_ATTR_CMN_EXTENDED | FSOPT_NOFOLLOW
    if LIBC.getattrlist(os.fsencode(path), PRIVATE_SIZE, buf, len(buf), 0x21):
        return False
    length, private = struct.unpack('=IQ', buf.raw)
    return length == len(buf) and private >= size


# A name in a completed rustc work-products index is just a hint. If rustc
# changes the framing or naming, skip objects in that session. Never infer
# ownership from the file extension or search arbitrary directory trees.
OBJECT_RECORD = re.compile(rb'\x1b([0-9a-z]{25}\.o)\xc1')


def _products(index: Path) -> bytes:
    info = index.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_size > 64 * 1024
            or info.st_mtime > time.time() - 2 * MIN_AGE):
        return b''
    with index.open('rb') as handle:
        data = handle.read(64 * 1024 + 1)
    return data if len(data) == info.st_size and data.startswith(b'RSIC') else b''


@lru_cache(maxsize=2048)
def _large_objects(index: Path, identity: tuple) -> tuple[Path, ...]:
    # Avoid a stat per tiny object on every visit. Never cache approval to
    # change a file. The index, header, locks and file identity are rechecked.
    result = []
    for name in OBJECT_RECORD.findall(_products(index)):
        path = index.with_name(name.decode('ascii'))
        try:
            if path.lstat().st_size >= MIN_BYTES:
                result.append(path)
        except FileNotFoundError:
            pass
    return tuple(result)


def _listed_object(path: Path) -> bool:
    # Apple's mach-o/loader.h, little-endian MH_MAGIC_64 and MH_OBJECT.
    # An executable or dynamic library named like an object is not eligible.
    with path.open('rb') as handle:
        header = handle.read(16)
    if len(header) != 16:
        return False
    magic, _, _, filetype = struct.unpack('<4I', header)
    if magic != 0xfeedfacf or filetype != 1:
        return False
    index = path.with_name('work-products.bin')
    return os.fsencode(path.name) in OBJECT_RECORD.findall(_products(index))


def _cross_profile(profile: Path) -> bool:
    # Cross builds have no host profile_use_unix entry. Require Cargo's own
    # target directory marker and completed profile layout, also at publication.
    tag = profile.parent / 'CACHEDIR.TAG'
    lock = profile / '.cargo-lock'
    units = profile / '.fingerprint'
    if (profile.parent.name not in CROSS_TARGETS or profile.name not in cargo_run.HOST_PROFILES
            or profile.parent.is_symlink() or profile.is_symlink() or units.is_symlink()
            or not units.is_dir() or tag.is_symlink() or lock.is_symlink()
            or not tag.is_file() or not lock.is_file()):
        return False
    if cache._regular(tag).st_nlink != 1 or cache._regular(lock).st_nlink != 1:
        return False
    with tag.open('rb') as handle:
        return handle.read(len(CARGO_TAG)) == CARGO_TAG


def _profiles(target: Path, entry: dict):
    for name in (*cargo_run.HOST_PROFILES, 'shipping'):
        profile = target / name
        if not (profile / '.fingerprint').is_dir():
            continue
        if name == 'shipping':
            marker = profile / '.cargo-lock'
            if marker.is_symlink() or not marker.is_file():
                continue
        elif name not in entry.get('profile_use_unix', {}):
            continue
        yield profile
    for triple in CROSS_TARGETS:
        directory = target / triple
        if not directory.is_symlink() and directory.is_dir():
            for name in cargo_run.HOST_PROFILES:
                profile = directory / name
                if _cross_profile(profile):
                    yield profile


def _outputs(profile: Path):
    # Match the package directory AND Cargo's completed library fingerprint.
    # This also recognizes shipping builds, which the host binary resolver
    # does not register as a profile. Executables are never candidates.
    deps = profile / 'deps'
    if deps.is_dir():
        cache._plain(deps)
        for path in deps.iterdir():
            match = LIBRARY.fullmatch(path.name)
            if not match:
                continue
            crate, suffix = match.groups()
            unit = profile / '.fingerprint' / (crate.replace('_', '-') + '-' + suffix)
            if unit.is_symlink() or not unit.is_dir():
                continue
            stamp = unit / ('lib-' + crate)
            if not stamp.is_file() or stamp.is_symlink() or not stamp.stat().st_size:
                continue
            local_debug = profile.name == 'debug' and crate.startswith('vera20k_')
            yield path, 2 * MIN_AGE if local_debug else cache.ACTIVE_PROFILE_SECONDS
    if profile.name == 'shipping':
        return
    base = profile / 'incremental'
    if not base.is_dir():
        return
    cache._plain(base)
    for crate in base.iterdir():
        if not CRATE.fullmatch(crate.name) or crate.is_symlink() or not crate.is_dir():
            continue
        for session in crate.iterdir():
            if SESSION.fullmatch(session.name) and not session.is_symlink() and session.is_dir():
                for filename in METADATA:
                    yield session / filename, MIN_AGE
                index = session / 'work-products.bin'
                try:
                    info = index.lstat()
                    if (profile.parent.name not in CROSS_TARGETS and stat.S_ISREG(info.st_mode)
                            and info.st_mtime <= time.time() - 2 * MIN_AGE):
                        identity = (info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
                        for path in _large_objects(index, identity):
                            yield path, 2 * MIN_AGE
                except FileNotFoundError:
                    continue


def _candidates(root: Path, store: Path, now: float, *, low_space=False):
    directory = root / 'target' / 'owned-worktrees'
    registry = store / 'cache-roots.json'
    if not directory.is_dir() or not registry.exists():
        return
    cache._plain(directory)
    if directory.stat().st_dev != store.stat().st_dev:
        return
    data = cache._json(registry)
    if (not isinstance(data, dict) or type(data.get('schema')) is not int or data['schema'] != 1
            or not isinstance(data.get('roots'), dict)):
        return
    stores = {}
    for name, entry in data['roots'].items():
        target = Path(name)
        if (target.parent != directory or not target.is_dir()
                or cache._checkout_running(store, target.name)
                or not Path(entry['checkout'], '.git').exists()
                or cache._owned_root(entry['checkout'], target, store, stores) != target):
            continue
        for profile in _profiles(target, entry):
            cache._plain(profile / '.fingerprint')
            for path, age in _outputs(profile):
                try:
                    info = path.lstat()
                except FileNotFoundError:
                    continue
                if low_space and path.name in METADATA and info.st_size >= LARGE_GRAPH:
                    age = LOW_SPACE_AGE
                if (info.st_mode == (stat.S_IFREG | 0o644) and info.st_nlink == 1
                        and info.st_uid == os.getuid() and not info.st_flags
                        and MIN_BYTES <= info.st_size <= cache.GIB
                        and info.st_mtime <= now - age and _private(path, info.st_size)):
                    if path not in _skipped or _skipped[path] != cache._identity(path):
                        # Use short gaps between jobs for the largest savings first.
                        yield -info.st_size, info.st_mtime_ns, path, target, entry


@contextmanager
def _guard(store: Path, target: Path, entry: dict):
    # Same acquisition order as cargo_run. The checkout lock also excludes
    # recorded tests. Shared cargo.lock excludes exclusive jobs and older
    # runners, admission.lock excludes registration, seeding and retention.
    deadline = time.monotonic()
    with (cargo_run.file_lock(store / 'checkouts' / (target.name + '.lock'), deadline),
          cargo_run.file_lock(store / 'cargo.lock', deadline, shared=True),
          cargo_run.file_lock(store / 'admission.lock', deadline)):
        record = cache._json(store / 'cache-roots.json')['roots'].get(str(target))
        if record != entry or not Path(entry['checkout'], '.git').exists():
            raise FileNotFoundError('Cache ownership or last use changed')
        yield


def _digest(path: Path):
    # rustc reads the data via mmap. Verify the logical bytes through that path.
    with path.open('rb') as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as data:
        return hashlib.sha256(data).digest()


def _compress(store: Path, scratch: Path, candidate) -> int:
    negative_size, stamp, path, target, entry = candidate
    parts = path.relative_to(target).parts
    cross = target / parts[0] / parts[1] if parts[0] in CROSS_TARGETS else None
    with tempfile.TemporaryDirectory(dir=scratch) as work:
        copy = Path(work) / 'metadata'
        with _guard(store, target, entry):
            cache._regular(path)
            before = path.lstat()
            if (before.st_mtime_ns != stamp or before.st_size != -negative_size
                    or before.st_flags or before.st_nlink != 1
                    or before.st_uid != os.getuid() or before.st_mode != (stat.S_IFREG | 0o644)
                    or before.st_dev != scratch.stat().st_dev
                    or shutil.disk_usage(scratch).free < STAGING_RESERVE + 2 * before.st_size):
                return 0
            if cross is not None:
                if not _cross_profile(cross) or path.suffix == '.o':
                    return 0
                if path.name in METADATA:
                    with path.open('rb') as handle:
                        if handle.read(4) != b'RSIC':
                            return 0
            if path.suffix == '.o' and not _listed_object(path):
                return 0
            if path.suffix in ('.rlib', '.rmeta'):
                with path.open('rb') as handle:
                    header = handle.read(8)
                expected = b'!<arch>\n' if path.suffix == '.rlib' else b'rust\x00'
                if not header.startswith(expected):
                    return 0
            identity = cache._identity(path)
            _check(LIBC.clonefile(os.fsencode(path), os.fsencode(copy), CLONE_NOFOLLOW_ANY | 4))  # CLONE_ACL
        # The compressor may edit its input in place. Never give it a cache path.
        if copy.stat().st_ino == before.st_ino or copy.stat().st_nlink != 1:
            return 0
        checksum = _digest(copy)
        subprocess.run([COMPRESSOR, '-c', '-s', '15', '-T', 'LZFSE', copy],
                       check=True, capture_output=True, timeout=90)
        os.utime(copy, ns=(before.st_atime_ns, before.st_mtime_ns))
        after = copy.lstat()
        saved = cache._allocated(before) - cache._allocated(after)
        if saved <= 0 or not after.st_flags & UF_COMPRESSED:
            if len(_skipped) >= 4096:
                _skipped.pop(next(iter(_skipped)))
            _skipped[path] = identity
            return 0
        if (after.st_flags != UF_COMPRESSED or after.st_nlink != 1 or
                any(getattr(before, field) != getattr(after, field) for field in
                    ('st_size', 'st_mtime_ns', 'st_mode', 'st_uid', 'st_gid')) or _digest(copy) != checksum):
            raise ValueError(f'Compressed cache verification failed for {path.name}')
        verified = cache._identity(copy)
        with _guard(store, target, entry):
            cache._regular(path)
            if (cache._identity(path) != identity or cache._identity(copy) != verified
                    or (cross is not None and not _cross_profile(cross))
                    or not _private(path, before.st_size)
                    or (path.suffix == '.o' and not _listed_object(path))):
                return 0
            os.replace(copy, path)
        return saved


def compact(root: Path, scratch: Path, goal: int, *, seconds=20) -> dict:
    """One bounded, low-priority batch. A busy checkout or changed session waits."""
    summary = {'files': 0, 'saved_allocated_bytes': 0}
    if sys.platform != 'darwin' or not COMPRESSOR.is_file():
        return summary
    free = shutil.disk_usage(root).free
    if not STAGING_RESERVE + 2 * MIN_BYTES <= free < goal:
        return summary
    store = root / '.git' / 'owned-builds'
    cache._plain(scratch)
    deadline = time.monotonic() + seconds
    try:
        with cargo_run.file_lock(scratch / 'compression.lock', time.monotonic()):
            # A benchmark may own the machine even when no compiler is running.
            with cargo_run.file_lock(store / 'cargo.lock', time.monotonic(), shared=True):
                pass
            candidates = _candidates(root, store, time.time(), low_space=free < LOW_SPACE)
            for candidate in sorted(candidates):
                available = shutil.disk_usage(root).free
                if time.monotonic() >= deadline or available >= goal:
                    break
                # Skip oversized files without taking any build locks. The
                # publication protocol checks headroom again before staging.
                size = -candidate[0]
                if available < STAGING_RESERVE + 2 * size:
                    continue
                try:
                    saved = _compress(store, scratch, candidate)
                except (TimeoutError, FileNotFoundError):
                    continue
                summary['files'] += bool(saved)
                summary['saved_allocated_bytes'] += saved
    except (TimeoutError, FileNotFoundError):
        pass
    return summary
