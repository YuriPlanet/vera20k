"""Order build requests across worktrees without a resident scheduler.

The existing cargo.queue lock still arbitrates with older runners. POSIX
callers register before waiting for that lock so a newly arrived job (or a
benchmark between samples) cannot win every race to reacquire it.
"""
from __future__ import annotations

from collections.abc import Callable, Iterator
from contextlib import contextmanager, ExitStack
import os
from pathlib import Path
import sys
import tempfile
import time
from typing import TYPE_CHECKING, BinaryIO

if TYPE_CHECKING:
    from tools._cargo_schedule import Compilation


@contextmanager
def _request(queue: Path, deadline: float) -> Iterator[BinaryIO]:
    """Keep a live lock on a unique ticket until admission or cancellation."""
    import fcntl
    from tools.cargo_run import file_lock

    folder = queue.with_suffix('.waiters')
    with ExitStack() as pending:
        # Serialize just publication. Every older ticket already has its
        # owner lock when a later ticket can see it, even with a busy queue.
        with file_lock(folder / 'register.lock', deadline):
            ticket = pending.enter_context(tempfile.NamedTemporaryFile(
                dir=folder, prefix=f'{time.monotonic_ns():020d}-', suffix='.wait',
                delete=False, buffering=0))
            pending.callback(Path(ticket.name).unlink, missing_ok=True)
            fcntl.flock(ticket, fcntl.LOCK_EX)
        yield ticket


@contextmanager
def _first(mine: Path) -> Iterator[BinaryIO | None]:
    """Inspect tickets under cargo.queue. A crashed owner leaves no lock."""
    import fcntl

    for path in sorted(mine.parent.glob('[0-9]*.wait')):
        if path == mine:
            yield None
            return
        if path.is_symlink() or not path.is_file():
            continue
        try:
            earlier = path.open('r+b', buffering=0)
        except FileNotFoundError:
            continue  # The waiter timed out during the scan.
        with earlier:
            try:
                fcntl.flock(earlier, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                pass
            else:
                path.unlink(missing_ok=True)
                continue
            yield earlier
            return
    raise RuntimeError('Missing Cargo queue ticket')


@contextmanager
def turn(queue: Path, deadline: float, *,
         try_compile: Callable[[bool], Compilation | None] | None = None) -> Iterator[Compilation | None]:
    """Exclusive jobs retain cargo.queue. Compilers release it once admitted.

    A waiting compiler can lend a spare slot once. The borrower must join
    an existing worker, so it can never take the first free primary slot.
    """
    from tools.cargo_run import file_lock

    if os.name != 'posix':
        with file_lock(queue, deadline):
            yield None
        return

    with _request(queue, deadline) as ticket:
        mine = Path(ticket.name)
        report_at = 0.0
        offered = False
        while True:
            with file_lock(queue, deadline), _first(mine) as earlier:
                if earlier is None:
                    if try_compile is None:
                        yield None
                        return
                    session = try_compile(False)
                    if session is not None:
                        break
                    if not offered:
                        ticket.write(b'join')
                        offered = True
                elif try_compile is not None and earlier.read(4) == b'join':
                    session = try_compile(True)
                    if session is not None:
                        earlier.truncate(0)
                        break
            now = time.monotonic()
            if now >= deadline:
                raise TimeoutError('Timed out waiting for a compatible Cargo build slot')
            if now >= report_at:
                print('Waiting for a compatible Cargo build slot...', file=sys.stderr, flush=True)
                report_at = now + 30
            time.sleep(min(0.1, deadline - now))
    yield session
