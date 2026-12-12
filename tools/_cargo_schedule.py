"""Coordinate a normal Cargo build and at most one bounded compile on POSIX.

All compilers hold cargo.lock against older runners and exclusive work. Under
that lock, admission.lock serializes registration, seeding and retention. A
runner keeps its slot until it has finished all updates under admission.lock.
Only the checkout's own files may change while admission.lock is released.
"""
from __future__ import annotations

from contextlib import ExitStack, contextmanager
from dataclasses import asdict, dataclass
import os
from pathlib import Path
import shutil
import sys
import time
from typing import BinaryIO

from tools._cargo_cache import CachePolicy, GIB

# Extra space for one incremental writer. A first build needs the full
# retention headroom to accommodate new dependencies and code generation.
WARM_HEADROOM = 2 * GIB


def small_build(options: list[str], focused: bool) -> bool:
    """A filtered test or a single package's library check."""
    from tools.cargo_run import _selection
    packages, _ = _selection(options)
    if '--lib' not in options or len(packages) != 1 or any(c in packages[0] for c in '*?['):
        return False
    if any(arg.startswith(('--all', '--workspace', '--bins', '--tests', '--examples', '--benches'))
           or arg.partition('=')[0] in {'--bin', '--test', '--example', '--bench'} for arg in options):
        return False
    return options[0] == 'check' or (options[0] == 'test' and focused)


def game_build(options: list[str]) -> bool:
    """Only the native fast game. No workspace, extra targets or feature variants."""
    if options[0] != 'build':
        return False
    args = iter(options[1:])
    binary = False
    for arg in args:
        if arg in ('--locked', '--offline', '--frozen', '--message-format=json-render-diagnostics'):
            continue
        name, sep, value = arg.partition('=')
        if name not in {'--bin', '--profile', '--package', '-p'}:
            return False
        if not sep:
            value = next(args, '')
        if value != ('fast' if name == '--profile' else 'vera20k'):
            return False
        binary |= name == '--bin'
    return binary


def _occupied(path: Path) -> bool:
    """Only a kernel lock indicates a live owner. Old files survive crashes."""
    from tools.cargo_run import file_lock
    try:
        with file_lock(path, time.monotonic()):
            return False
    except TimeoutError:
        return True


@dataclass
class Compilation:
    gate: BinaryIO | None = None
    other_slot: Path | None = None
    jobs: int | None = None  # Only the joining command gets a worker limit.

    @property
    def joining(self) -> bool:
        return self.jobs is not None

    def start_cargo(self):
        """Keep the repository and checkout locks while another runner can enter."""
        if self.gate is not None:
            import fcntl
            fcntl.flock(self.gate, fcntl.LOCK_UN)

    def finish_cargo(self) -> bool:
        """Reclaim the registry before writing anything. Only the last job may trim."""
        if self.gate is None:
            return True
        import fcntl
        # The admission deadline does not apply to finalization. A peer only
        # holds this gate for bookkeeping, never for the duration of Cargo.
        fcntl.flock(self.gate, fcntl.LOCK_EX)
        assert self.other_slot is not None
        return not _occupied(self.other_slot)


def _admit(held: ExitStack, store: Path, target: Path, policy: CachePolicy, deadline: float,
           profile: str, small: bool) -> Compilation | None:
    from tools._cargo_cache import _json, _write
    from tools.cargo_run import build_processes, file_lock

    held.enter_context(file_lock(store / 'cargo.lock', deadline, shared=True))
    gate = held.enter_context(file_lock(store / 'admission.lock', deadline))
    primary = store / 'primary.lock'
    secondary = store / 'secondary.lock'
    slot, other = primary, secondary
    occupied = _occupied(primary)
    if _occupied(secondary):
        # A short primary may finish before a longer joining job. Reuse its
        # slot only if the surviving runner publishes its own peer details.
        # Old runners also lock secondary.lock but leave stale JSON untouched.
        if occupied or not _occupied(store / 'secondary-owner.lock'):
            return None
        occupied = True
    elif occupied:
        slot, other = secondary, primary

    warm = (target / profile / '.fingerprint').is_dir()
    if profile == 'fast':
        warm = warm and (target / profile / 'vera20k').is_file()
    jobs = None
    if occupied:
        # Seeding reads another cache. A joining build must already have its own.
        # Either job may finish last and run retention on behalf of both.
        if not warm:
            return None
        peer = _json(other.with_suffix('.json'))
        if peer['cache'] != str(target.parent) or peer['policy'] != asdict(policy):
            return None
        if not small and not (profile == 'fast' and peer.get('small')):
            return None
        margin = policy.free_headroom_bytes
        if peer.get('warm'):
            margin = min(margin, WARM_HEADROOM)
        if shutil.disk_usage(target).free < policy.min_free_bytes + margin:
            return None
        if build_processes(peer['pid']):
            return None
        jobs = max(1, min(2 if small else 4, (os.cpu_count() or 2) // 2))
    elif build_processes():
        return None

    held.enter_context(file_lock(slot, deadline))
    _write(slot.with_suffix('.json'), {'pid': os.getpid(), 'cache': str(target.parent),
                                       'policy': asdict(policy), 'small': small, 'warm': warm})
    if slot == secondary:
        held.enter_context(file_lock(store / 'secondary-owner.lock', deadline))
    if jobs:
        print(f'Sharing the build lock with another checkout (--jobs {jobs}).', file=sys.stderr, flush=True)
    return Compilation(gate, other, jobs)


@contextmanager
def admission(store: Path, target: Path, policy: CachePolicy, deadline: float, options: list[str],
              *, profile: str | None, labelled: bool, focused: bool):
    from tools.cargo_run import build_lock, file_lock

    native = (os.name == 'posix' and not labelled and os.environ.get('VERA20K_SERIAL_CARGO') != '1'
              and not {'CARGO_BUILD_TARGET', 'CARGO_BUILD_BUILD_DIR', 'CARGO_BUILD_JOBS'} & os.environ.keys()
              and not any(arg.startswith('-j') or arg.partition('=')[0] == '--jobs' for arg in options))
    if not native or not (
            profile == 'debug' and options[0] in {'build', 'check', 'test', 'clippy'}
            or profile == 'fast' and game_build(options)):
        with build_lock(store / 'cargo.lock', deadline - time.monotonic()):
            yield Compilation()
        return

    small = small_build(options, focused)
    with ExitStack() as held:
        # Only the next waiter polls. Never hold the registry gate or a
        # repository reader lock while waiting for an existing pair to drain.
        with file_lock(store / 'cargo.queue', deadline):
            report_at = 0.0
            while (session := _admit(held, store, target, policy, deadline, profile, small)) is None:
                held.close()
                if time.monotonic() >= deadline:
                    raise TimeoutError('Timed out waiting for a compatible Cargo build slot')
                if time.monotonic() >= report_at:
                    print('Waiting for a compatible Cargo build slot...', file=sys.stderr, flush=True)
                    report_at = time.monotonic() + 30
                time.sleep(0.1)
        yield session
