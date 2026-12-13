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
from tools._cargo_queue import turn

# Extra space for one incremental writer. A first build needs the full
# retention headroom to accommodate new dependencies and code generation.
WARM_HEADROOM = 2 * GIB
# The std-only guard test executable is about 7 MiB on the M4. When it
# has a drive to itself, reserve extra space for its incremental objects.
GUARD_HEADROOM = GIB // 4


def guard_test(options: list[str]) -> bool:
    """Only the native source scanner. Don't grant other tests a cold slot."""
    if options[0] != 'test' or '--lib' not in options:
        return False
    package = False
    args = iter(options[1:])
    for arg in args:
        if arg in ('--lib', '--locked', '--offline', '--frozen', '--no-fail-fast',
                   '--message-format=json-render-diagnostics'):
            continue
        if package:
            return False
        if arg in ('--package', '-p'):
            package = next(args, '') == 'vera20k-arch-guards'
        else:
            package = arg in ('--package=vera20k-arch-guards', '-pvera20k-arch-guards')
        if not package:
            return False
    return package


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
    peer_volume: Path | None = None  # Final retention checks both roots for an isolated guard build.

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
           profile: str, small: bool, *, join_only: bool, guards: bool) -> Compilation | None:
    from tools._cargo_cache import _json, _write
    from tools._cargo_seed import warm_profile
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

    warm = warm_profile(target / profile)
    if profile == 'fast':
        warm = warm and (target / profile / 'vera20k').is_file()
    jobs = None
    peer_volume = None
    if occupied:
        # A guard run has no third-party dependencies to seed.
        # Either job may finish last and run retention on behalf of both.
        if not warm and not guards:
            return None
        peer = _json(other.with_suffix('.json'))
        if peer['policy'] != asdict(policy):
            return None
        if not small and not (profile == 'fast' and peer.get('small')):
            return None
        margin = policy.free_headroom_bytes
        if peer.get('warm'):
            margin = min(margin, WARM_HEADROOM)
        # A dependency-free scanner can use a spare worker on a different
        # drive. It never reads the peer's cache or seeds dependencies.
        if peer['cache'] != str(target.parent):
            if not guards or slot != secondary:
                return None
            peer_volume = Path(peer['cache'])
            if (not peer_volume.is_absolute() or not peer_volume.is_dir()
                    or not target.parent.is_dir() or peer_volume.stat().st_dev == target.parent.stat().st_dev):
                return None
            margin = min(margin, GUARD_HEADROOM)
        # A new checkout doesn't have a target directory until registration.
        if shutil.disk_usage(target if warm else target.parent).free < policy.min_free_bytes + margin:
            return None
        if build_processes(peer['pid']):
            return None
        jobs = 1 if guards else max(1, min(2 if small else 4, (os.cpu_count() or 2) // 2))
    elif join_only or build_processes():
        return None

    held.enter_context(file_lock(slot, deadline))
    _write(slot.with_suffix('.json'), {'pid': os.getpid(), 'cache': str(target.parent),
                                       'policy': asdict(policy), 'small': small, 'warm': warm})
    # Don't refill a vacated primary slot while the guard owns both
    # volume checks. Its pending retention work cannot pass to a new peer.
    if slot == secondary and peer_volume is None:
        held.enter_context(file_lock(store / 'secondary-owner.lock', deadline))
    if jobs:
        print(f'Sharing the build lock with another checkout (--jobs {jobs}).', file=sys.stderr, flush=True)
    return Compilation(gate, other, jobs, peer_volume)


@contextmanager
def admission(store: Path, target: Path, policy: CachePolicy, deadline: float, options: list[str],
              *, profile: str | None, labelled: bool, focused: bool, guards: bool = False):
    from tools.cargo_run import build_lock

    native = (os.name == 'posix' and not labelled and os.environ.get('VERA20K_SERIAL_CARGO') != '1'
              and not {'CARGO_BUILD_TARGET', 'CARGO_BUILD_BUILD_DIR', 'CARGO_BUILD_JOBS'} & os.environ.keys()
              and not any(arg.startswith('-j') or arg.partition('=')[0] == '--jobs' for arg in options))
    if not native or not (
            profile == 'debug' and options[0] in {'build', 'check', 'test', 'clippy'}
            or profile == 'fast' and game_build(options)):
        with build_lock(store / 'cargo.lock', deadline - time.monotonic()):
            yield Compilation()
        return

    guards = guards and profile == 'debug' and guard_test(options)
    small = guards or small_build(options, focused)
    with ExitStack() as held:
        def reserve(join_only: bool) -> Compilation | None:
            if join_only and not (small or profile == 'fast'):
                return None
            session = _admit(held, store, target, policy, deadline, profile, small,
                             join_only=join_only, guards=guards)
            if session is None:
                # Never hold the registry or repository while waiting.
                held.close()
            return session

        with turn(store / 'cargo.queue', deadline, try_compile=reserve) as session:
            yield session
