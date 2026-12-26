"""Install or remove local, opt-in VERA20k storage maintenance on macOS."""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import threading
import time

from tools import _cargo_cache as cache, _cargo_compress
from tools import cargo_run, share_worktree_assets, storage_maintenance

HOOKS = ('post-checkout', 'post-commit', 'post-merge')
MODULES = ('_cargo_cache', '_cargo_compress', '_cargo_elf', '_cargo_macho', '_cargo_pe', '_cargo_queue',
           'cargo_run', 'share_worktree_assets', 'storage_maintenance', 'storage_hooks')
MARKER = '# VERA20k local storage maintenance v1'


def _visit(root, sustained, compress, report):
    """Continue independent, nonblocking compaction while queued for a sweep.

    Only the main thread enters the FIFO. Compaction never takes a ticket or
    holds a lock while waiting, and its shared lock excludes the sweep itself.
    Join after the exclusive job releases all locks, including on failure.
    """
    finished = threading.Event()
    helper = None

    def while_waiting(status):
        while not finished.is_set():
            progress = compress(status)
            report(status)
            finished.wait(5 if progress else 10)

    def start(status):
        nonlocal helper
        report(status)
        helper = threading.Thread(target=while_waiting, args=(status,))
        helper.start()

    try:
        return storage_maintenance.maintain(root, sustained=sustained, on_queue=start)
    finally:
        finished.set()
        if helper is not None:
            helper.join()


def _worker(root: Path, folder: Path):
    # Keep one low-priority process across worktrees. Never hold a build lock
    # while sleeping. The next Git event restarts it after logout or a crash.
    os.nice(10)
    busy_since = None
    compressed = saved = 0
    recovering = False
    trigger = storage_maintenance.POLICY.min_free_bytes
    goal = trigger + storage_maintenance.POLICY.free_headroom_bytes
    queue = root / '.git/owned-builds/cargo.waiters'

    def queued_builds():
        # A burst of builds can consume several GB before the next visit.
        # Tickets are a hint for compression only. Never acquire, remove or
        # otherwise manage them here, even if a crashed job left one behind.
        return sum(1 for _ in queue.glob('[0-9]*.wait')) >= 2

    def report(status):
        cache._write(folder / 'status.json', dict(status, pid=os.getpid(), checked_unix=time.time(),
                                                   compressed_files=compressed, saved_allocated_bytes=saved))

    def compress(status):
        nonlocal compressed, saved, recovering
        recovering = False
        try:
            status.pop('compression_error', None)
            status['free_bytes'] = shutil.disk_usage(root).free
            if status['free_bytes'] >= goal:
                return False
            batch = _cargo_compress.compact(root, folder, goal)
            compressed += batch['files']
            saved += batch['saved_allocated_bytes']
            status['free_bytes'] = shutil.disk_usage(root).free
            recovering = batch['files'] > 0 and status['free_bytes'] < goal
        except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
            status['compression_error'] = str(error)[:500]
        return recovering

    with cargo_run.file_lock(folder / 'worker.lock', time.monotonic()):
        while ((folder / 'enabled').is_file() and
               cache._json(folder / 'enabled')['version'] == Path(__file__).parents[1].name):
            try:
                sustained = busy_since is not None and time.monotonic() - busy_since >= 180
                status = _visit(root, sustained, compress, report)
            except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
                status = {'state': 'error', 'error': str(error)[:500]}
            if (status['state'] in ('busy', 'cooldown', 'no_idle_cache', 'trimmed', 'reserve_met')
                    and (status['free_bytes'] < trigger or recovering
                         or (status['free_bytes'] < goal and queued_builds()))):
                compress(status)
                # The build may have used the reserve during the batch.
                if status['state'] == 'reserve_met' and status['free_bytes'] < trigger:
                    status['state'] = 'below_reserve'
            else:
                recovering = False
            if status['state'] == 'busy' and status['free_bytes'] < storage_maintenance.QUEUE_BELOW:
                busy_since = busy_since or time.monotonic()
            else:
                busy_since = None
            report(status)
            interval = 10 if status['state'] in ('busy', 'below_reserve') else 60
            time.sleep(5 if recovering else interval)


def _wake(root: Path, folder: Path):
    try:
        with cargo_run.file_lock(folder / 'worker.lock', time.monotonic()):
            pass
    except TimeoutError:
        return
    # A worker must not inherit Git's per-command repository or index, a
    # developer's Cargo overrides, file descriptors, or the branch's Python path.
    subprocess.Popen([*_command(Path(__file__).resolve().parents[1], root), 'worker'],
                     cwd='/', env={'HOME': str(Path.home()), 'PATH': '/usr/bin:/bin:/usr/sbin:/sbin'},
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     start_new_session=True)


def _command(snapshot: Path, root: Path) -> list[str]:
    return [sys.executable, '-I', '-S', '-B', '-c',
            'import sys; sys.path.insert(0,sys.argv.pop(1)); from tools.storage_hooks import dispatch; dispatch()',
            str(snapshot), str(root)]


def dispatch():
    root, action, *args = sys.argv[1:]
    root = Path(root)
    folder = root / '.git' / 'vera20k-storage'
    if action == 'worker':
        _worker(root, folder)
        return
    _wake(root, folder)
    if (action == 'post-checkout' and len(args) == 3 and args[2] == '1'
            and args[0] in ('0' * 40, '0' * 64)):
        # Git uses a null previous ref for the initial checkout. Never rescan
        # on branch changes, path restores, commits, or periodic visits.
        share_worktree_assets.share(Path.cwd(), apply=True)


def configure(root: Path, *, remove=False):
    common = cargo_run.common_git_dir(root)
    if common != root / '.git' or common.is_symlink() or sys.platform != 'darwin':
        raise ValueError('Run on macOS with the primary repository path')
    # Uninstall always checks the original hooks against their recorded
    # hashes, even if Git has since been pointed at a different directory.
    if not remove:
        config = subprocess.run(['git', '-C', root, 'config', '--get', 'core.hooksPath'],
                                capture_output=True)
        if config.returncode != 1:
            raise ValueError('Cannot install over a custom Git hooks path')
    hooks = common / 'hooks'
    folder = common / 'vera20k-storage'
    hooks.mkdir(exist_ok=True)
    cache._plain(hooks)
    installed_hashes = cache._json(folder / 'enabled')['hooks'] if remove else {}
    for name in HOOKS:
        path = hooks / name
        if os.path.lexists(path):
            cache._regular(path)
            if hashlib.sha256(path.read_bytes()).hexdigest() != installed_hashes.get(name):
                raise ValueError(f'Leaving existing hook alone: {path}')
    if remove:
        (folder / 'enabled').unlink()
        for name in HOOKS:
            (hooks / name).unlink(missing_ok=True)
        return
    # Use a private, fixed snapshot. Git can check out arbitrary branches
    # after installation. No hook or recurring visit imports code from them.
    modules = {name + '.py': Path(__file__).with_name(name + '.py').read_bytes() for name in MODULES}
    folder.mkdir(mode=0o700, exist_ok=True)
    cache._plain(folder)
    version = hashlib.sha256(b''.join(modules.values())).hexdigest()[:16]
    snapshot = folder / version
    snapshot.mkdir(mode=0o700, exist_ok=True)
    cache._plain(snapshot)
    tools = snapshot / 'tools'
    tools.mkdir(mode=0o700, exist_ok=True)
    cache._plain(tools)
    for name, data in {'__init__.py': b'', **modules}.items():
        path = tools / name
        if os.path.lexists(path):
            cache._regular(path)
            if path.read_bytes() != data:
                raise ValueError(f'Unexpected installed module: {path}')
        else:
            with path.open('xb') as handle:
                handle.write(data)
    installed = []
    try:
        for name in HOOKS:
            path = hooks / name
            command = shlex.join([*_command(snapshot, root), name])
            with path.open('x') as handle:
                installed.append(path)
                handle.write(f'#!/bin/sh\n{MARKER}\n{command} "$@" || :\n')
            path.chmod(0o700)
        cache._write(folder / 'enabled', {
            'version': version,
            'hooks': {path.name: hashlib.sha256(path.read_bytes()).hexdigest() for path in installed},
        })
    except BaseException:
        for path in installed:
            path.unlink()
        raise
    subprocess.run([hooks / 'post-merge', '0'], cwd=root, check=True)
    print(f'Installed {version} in {folder}. Status is recorded in status.json.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('primary', type=Path)
    parser.add_argument('--remove', action='store_true')
    options = parser.parse_args()
    configure(options.primary.resolve(strict=True), remove=options.remove)
