"""Coordinate Cargo across worktrees and preserve identified build artifacts.

See tools/README.md. Standard library only; Python >= 3.11.
"""
from __future__ import annotations

import argparse
from contextlib import ExitStack, contextmanager
import errno
import hashlib
import json
import os
from pathlib import Path, PurePosixPath, PureWindowsPath
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time


def invoke(args: list[str], *, cwd: Path, env_extra: dict[str, str] | None = None,
           isolated_ci: bool = False, on_line=None) -> int:
    """Launch a tool's Cargo command through this owner unless CI is isolated.

    Hosted CI jobs have no cooperating worktrees. Callers must opt into that
    case; local tools retain the shared build lock and owned artifact records.
    With ON_LINE, each line of the command's stdout (test output included) goes
    to it instead of the terminal; stderr still reaches the terminal.
    """
    prefix = ['cargo'] if isolated_ci else [sys.executable, '-m', 'tools.cargo_run', '--']
    command = [*prefix, *args]
    print(f"+ {' '.join(command)}", flush=True)
    env = {**os.environ, **(env_extra or {})}
    if on_line is None:
        return subprocess.call(command, cwd=cwd, env=env)
    with subprocess.Popen(command, cwd=cwd, env=env, stdout=subprocess.PIPE,
                          text=True, encoding='utf-8', errors='replace') as child:
        assert child.stdout is not None
        for line in child.stdout:
            on_line(line)
        return child.wait()


def git(root: Path, *args: str) -> str:
    return subprocess.check_output(['git', '-C', str(root), *args], text=True).strip()


def build_processes(peer: int | None = None) -> list[str]:
    """Observe unwrapped builds too; inspection failure must not mean idle."""
    if os.name == 'nt':
        result = subprocess.run([
            'powershell', '-NoProfile', '-NonInteractive', '-Command',
            "Get-Process cargo,rustc -ErrorAction SilentlyContinue | "
            "ForEach-Object { '{0} {1}' -f $_.Id,$_.ProcessName }; exit 0",
        ], check=True, capture_output=True, text=True)
        return result.stdout.splitlines()
    result = subprocess.run(['ps', '-A', '-o', 'pid=,ppid=,comm='],
                            check=True, capture_output=True, text=True)
    processes = {}
    for line in result.stdout.splitlines():
        pid, parent, command = line.strip().split(None, 2)
        processes[int(pid)] = int(parent), command

    def managed(pid: int) -> bool:
        # Only the other live lock owner's descendants can overlap. An
        # orphaned compiler is an ordinary unwrapped build again.
        seen = set()
        while peer is not None and pid in processes and pid not in seen:
            seen.add(pid)
            pid = processes[pid][0]
            if pid == peer:
                return True
        return False

    return [f'{pid} {command}' for pid, (_, command) in processes.items()
            if Path(command).name in {'cargo', 'rustc'} and not managed(pid)]


@contextmanager
def file_lock(path: Path, deadline: float, *, shared: bool = False):
    """Kernel lock releases on exit/crash; never unlink an active lock inode."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('a+b') as handle:
        handle.seek(0, os.SEEK_END)
        if handle.tell() == 0:
            handle.write(b'\0')
            handle.flush()
        report_at = 0.0
        delay = 0.02  # Registry updates are short. Back off for a long compile.
        while True:
            try:
                handle.seek(0)
                if os.name == 'nt':
                    import msvcrt
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    mode = fcntl.LOCK_SH if shared else fcntl.LOCK_EX
                    fcntl.flock(handle, mode | fcntl.LOCK_NB)
                break
            except (BlockingIOError, PermissionError):
                if time.monotonic() >= deadline:
                    raise TimeoutError('Timed out waiting for another cargo_run owner')
                if time.monotonic() >= report_at:
                    print('Waiting for another cargo_run owner...', file=sys.stderr, flush=True)
                    report_at = time.monotonic() + 30
                time.sleep(min(delay, max(0, deadline - time.monotonic())))
                delay = min(0.25, 2 * delay)
        try:
            yield handle
        finally:
            handle.seek(0)
            if os.name == 'nt':
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle, fcntl.LOCK_UN)


def recorded_test_lock(store: Path, namespace: str):
    """Mark a checkout's tests before releasing cargo.lock.

    The checkout lock already excludes other tests of this namespace. A
    separate file per checkout keeps this handoff nonblocking even where
    shared locks are unavailable.
    """
    return file_lock(store / 'tests' / f'{namespace}.lock', time.monotonic())


def drain_recorded_tests(store: Path, deadline: float) -> None:
    """Called under exclusive cargo.lock, so no new test run can start."""
    directory = store / 'tests'
    directory.mkdir(exist_ok=True)
    for path in directory.iterdir():
        if path.suffix == '.lock':
            # No need to hold every historical checkout's file open at once.
            with file_lock(path, deadline):
                pass


@contextmanager
def build_lock(path: Path, timeout: float):
    """Hold the shared lock once no other Cargo or rustc runs on this host."""
    from tools._cargo_queue import turn

    deadline = time.monotonic() + timeout
    # Take the queue lock before waiting for readers to drain. Further
    # admissions cannot slip in ahead of an exclusive benchmark or trim.
    with turn(path.with_suffix('.queue'), deadline), file_lock(path, deadline):
        report_at = 0.0
        while active := build_processes():
            if time.monotonic() >= deadline:
                raise TimeoutError('Timed out waiting for Cargo/rustc: ' + ', '.join(active))
            if time.monotonic() >= report_at:
                print('Waiting for Cargo/rustc: ' + ', '.join(active), file=sys.stderr, flush=True)
                report_at = time.monotonic() + 30
            time.sleep(0.25)
        yield


# A file written this close to a fingerprint may change again without its
# timestamp moving: FAT rounds timestamps to two seconds, HFS+ to one.
RACY_NS = 2_000_000_000


def source_identity(root: Path, hashes: dict | None = None, seen: set | None = None) -> dict:
    """Fingerprint tracked and nonignored untracked files, including local edits.

    `hashes` carries each file's digest to a later call, in the same run or (see
    load_source_hashes) the checkout's next unlabelled run. That call reads again
    only files whose size, timestamps or file ID changed, or whose timestamp was
    too close to the earlier call to prove there was no later write. A same-size
    write that leaves all of those unchanged (a memory-mapped write on Windows, a
    tool that restores timestamps) is therefore not seen; labelled builds pass no
    table and compare contents. `seen` collects the names listed.
    """
    started = time.time_ns()
    names = subprocess.check_output([
        'git', '-C', str(root), 'ls-files', '--cached', '--others', '--exclude-standard', '-z',
    ]).split(b'\0')
    digest = hashlib.sha256()
    base = os.fspath(root)
    for raw in sorted(set(names) - {b''}):
        full = os.path.join(base, os.fsdecode(raw))
        digest.update(raw + b'\0')
        if seen is not None:
            seen.add(raw)
        # One stat per entry: the listing is tens of thousands of files.
        try:
            info = os.stat(full)
        except OSError as error:
            if not missing(error):
                raise
            info = None
        except ValueError:
            info = None
        if info is not None and stat.S_ISREG(info.st_mode):
            stamp = (info.st_size, info.st_mtime_ns, info.st_ctime_ns, info.st_dev, info.st_ino)
            known = hashes.get(raw) if hashes is not None else None
            if known is None or known[0] != stamp or info.st_mtime_ns > known[2] - RACY_NS:
                # Stamp before reading: a write during the read then shows as a change.
                known = (stamp, hashlib.sha256(Path(full).read_bytes()).digest(), started)
                if hashes is not None:
                    hashes[raw] = known
            digest.update(b'file\0' + known[1])
        elif os.path.islink(full):
            digest.update(b'link\0' + os.fsencode(os.readlink(full)))
        elif info is not None:
            raise ValueError(f'Unsupported source entry (submodule/directory): {full}')
        else:
            digest.update(b'deleted\0')
    return {'head': git(root, 'rev-parse', 'HEAD'),
            'branch': git(root, 'rev-parse', '--abbrev-ref', 'HEAD'),
            'status': git(root, 'status', '--porcelain=v1', '--untracked-files=all'),
            'source_sha256': digest.hexdigest()}


def cargo_args(args: list[str], label: str | None, focus: tuple[str, list[str]] | None = None) -> list[str]:
    if not args or args[0] not in {'build', 'test', 'check', 'clippy', 'rustc'}:
        raise ValueError('Expected Cargo build, test, check, clippy or rustc after --')
    options = args[:args.index('--')] if '--' in args else args
    if any(a.split('=')[0] in {'--target-dir', '--manifest-path', '--message-format', '--config'}
           for a in options):
        raise ValueError('cargo_run owns target-dir, manifest-path, config and message-format')
    if args[0] == 'test' and '--lib' not in options:
        raise ValueError('Repository tests must select --lib')
    if label and not (args[0] == 'build' or (args[0] == 'test' and '--no-run' in options)):
        raise ValueError('--label requires build or test --lib --no-run')
    # Cargo options must precede --; leave libtest's arguments unchanged.
    return [args[0], '--message-format=json-render-diagnostics', *options[1:],
            *test_features(args[0], options, focus), *args[len(options):]]


# `cargo test --workspace` builds core's tests with the features the client
# enables on core. A core-only test run gets the same ones, so both reuse one
# core test executable and its incremental cache; src/Cargo.toml's dev- and
# build-dependencies align the dependency features the same way.
WORKSPACE_CORE_FEATURES = ('dev-overlays', 'test-support')


def _selection(options: list[str]) -> tuple[list[str], list[str]]:
    """The packages a Cargo command names and its feature options."""
    packages, feature_options = [], []
    for i, option in enumerate(options):
        name, _, value = option.partition('=')
        if name in {'-p', '--package'}:
            packages.append(value or (options[i + 1] if i + 1 < len(options) else ''))
        elif option.startswith('-p') and len(option) > 2:
            packages.append(option[2:])
        if name in {'-F', '--features'}:
            feature_options.append(value or (options[i + 1] if i + 1 < len(options) else ''))
        elif name in {'--all-features', '--no-default-features'} or (
                option.startswith('-F') and len(option) > 2):
            feature_options.append(option)
    return packages, feature_options


# Of these, the ones another crate split from the engine or the client
# declares: the crates above it enable them on it in `cargo test --workspace`,
# so its own test run builds it alike.
WORKSPACE_SPLIT_FEATURES = ('dev-overlays', 'test-support')


def _split_crate_features(package: str) -> tuple[str, ...]:
    """WORKSPACE_SPLIT_FEATURES that PACKAGE, a split crate of this checkout, declares."""
    from tools.group_tests import manifests
    try:
        crates = manifests(Path(__file__).resolve().parents[1])
    except (OSError, ValueError, KeyError):
        return ()
    if package not in crates or package in {'vera20k', 'vera20k-core'}:
        return ()
    declared = crates[package][2].get('features', {})
    return tuple(name for name in WORKSPACE_SPLIT_FEATURES if name in declared)


def test_features(command: str, options: list[str], focus: tuple[str, list[str]] | None) -> list[str]:
    packages, feature_options = _selection(options)
    names = []
    if command == 'test' and packages == ['vera20k-core'] and not feature_options:
        names += WORKSPACE_CORE_FEATURES
    elif command == 'test' and len(packages) == 1 and not feature_options:
        names += _split_crate_features(packages[0])
    if focus and focus[1]:
        from tools.group_tests import FOCUS_FEATURE, feature
        names += [FOCUS_FEATURE, *map(feature, focus[1])]
    return ['--features', ','.join(names)] if names else []


# Options that take a separate value: the word after one is not a test filter.
CARGO_VALUE_OPTIONS = frozenset({
    '-p', '--package', '-F', '--features', '--profile', '--target', '-j', '--jobs', '--exclude',
    '--bin', '--test', '--example', '--bench', '--color', '-Z', '--lockfile-path'})
LIBTEST_VALUE_OPTIONS = frozenset({
    '--skip', '--test-threads', '--format', '--color', '-Z', '--logfile', '--shuffle-seed'})


def test_filters(args: list[str]) -> list[str]:
    """The test name filters of a `cargo test` command: Cargo's own, then libtest's."""
    def positionals(words, value_options):
        found, value = [], False
        for word in words:
            if not value and not word.startswith('-'):
                found.append(word)
            value = not value and word in value_options
        return found

    split = args.index('--') if '--' in args else len(args)
    return (positionals(args[1:split], CARGO_VALUE_OPTIONS)
            + positionals(args[split + 1:], LIBTEST_VALUE_OPTIONS))


# A filter that spans more test groups than this compiles every test: each
# combination of groups is one more build in the cache.
FOCUS_GROUPS = 2


def focused_groups(root: Path, args: list[str], *, infer: bool = True) -> tuple[str, list[str]] | None:
    """The (package, test groups) a filtered test run compiles; None compiles every test.

    A single unique test name or explicit module paths within one or two
    groups of one workspace crate build with `test-focus` and those groups' features, so only
    their tests (and the shared test code) compile: tools/group_tests.py. Any
    other run, and one that chooses `test-focus` or `--all-features` itself,
    stays as the caller wrote it. An empty group list marks a recognized
    filter covering the whole crate. Use its normal test build in that case.
    """
    if not args or args[0] != 'test':
        return None
    options = args[:args.index('--')] if '--' in args else args
    packages, feature_options = _selection(options)
    filters = test_filters(args)
    if (len(packages) != 1 or not filters or {'--workspace', '--all', '--all-features'} & set(options)
            or any('test-focus' in names for names in feature_options)):
        return None
    from tools.group_tests import load, unique_test_group
    try:
        crate = load(root).get(packages[0])
    except (OSError, ValueError):
        return None
    if crate is None:
        return None
    found = [crate.groups_for_filter(text) for text in filters]
    # Never infer part of a union: an omitted match can be hidden by
    # another passing test. Keep explicit feature choices and discovery
    # commands on their normal build. Libtest gets the original filter.
    if (infer and found == [[]] and '--lib' in options and not feature_options
            and not {'--no-run', '--tests', '--bins', '--all-targets', '--examples', '--benches',
                     '--list', '--exact'} & set(args)
            and not any(arg.partition('=')[0] in {'--format', '--color'} for arg in args)
            and not any(k.startswith('CARGO_TARGET_') and k.endswith('_RUNNER') for k in os.environ)
            and not any(arg.partition('=')[0] in {'--test', '--bin', '--example', '--bench'} for arg in options)):
        if group := unique_test_group(crate, filters[0]):
            found = [[group]]
    groups = sorted(set().union(*found))
    if not all(found):
        return None
    needed = crate.required_groups(set(groups))
    if len(needed) > FOCUS_GROUPS:
        return None
    # A redundant test-focus feature set makes Cargo compile and retain a
    # second test executable and incremental graph for the exact same tests.
    return packages[0], [] if groups == crate.groups else needed


def common_git_dir(root: Path) -> Path:
    return Path(git(root, 'rev-parse', '--path-format=absolute', '--git-common-dir'))


def checkout_git_dir(root: Path) -> Path:
    """The checkout's own Git directory, which Git removes with a worktree."""
    return Path(git(root, 'rev-parse', '--path-format=absolute', '--git-dir'))


# The digest table's layout; a table of another version is not read.
SOURCE_TABLE_VERSION = 1


def missing(error: OSError) -> bool:
    """Whether a stat error means the entry is not there, as `Path.is_file()` reads it."""
    return (error.errno in {errno.ENOENT, errno.ENOTDIR, errno.EBADF, errno.ELOOP}
            or getattr(error, 'winerror', None) in {21, 123, 1921})


def load_source_hashes(path: Path) -> dict:
    """The digest table the checkout's last unlabelled run left (save_source_hashes).

    Its digests are trusted under the same rule as within a run (source_identity):
    a file whose size, timestamps and file ID are unchanged, written well before
    the digest was taken, is not read again. A missing, damaged or older table
    gives an empty one, so every file is read.
    """
    try:
        saved = json.loads(path.read_text(encoding='utf-8'))
        if saved['version'] != SOURCE_TABLE_VERSION:
            return {}
        table = {}
        for name, entry in saved['files'].items():
            numbers = [*entry[:5], entry[6]]
            if (len(entry) != 7 or any(type(number) is not int for number in numbers)
                    or not re.fullmatch(r'[0-9a-f]{64}', entry[5])):
                return {}
            table[os.fsencode(name)] = (tuple(entry[:5]), bytes.fromhex(entry[5]), entry[6])
        return table
    except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError, RecursionError):
        return {}


def save_source_hashes(path: Path, hashes: dict, seen: set) -> None:
    """Keep the digests of the files `seen` listed for the checkout's next run."""
    files = {os.fsdecode(name): [*known[0], known[1].hex(), known[2]]
             for name, known in hashes.items() if name in seen}
    pending = path.with_name(path.name + '.pending')
    try:
        pending.write_text(json.dumps({'version': SOURCE_TABLE_VERSION, 'files': files}),
                           encoding='utf-8')
        os.replace(pending, path)
    except OSError as error:
        print(f'Source table not saved ({error}); the next run keeps the old one',
              file=sys.stderr, flush=True)


def report_stale_groups(wait) -> None:
    """Print what the advisory group check found; a check that fails only advises too."""
    if wait is None:
        return
    try:
        stale = wait()
    except Exception as error:
        print(f'Test groups: not checked ({error})', file=sys.stderr, flush=True)
        return
    if stale:
        print(f'Test groups: {len(stale)} out of step (python -m tools.group_tests check), first: {stale[0]}',
              file=sys.stderr, flush=True)


def in_background(function, *args):
    """Start `function(*args)` on a daemon thread; the returned call waits for it."""
    outcome = {}

    def work():
        try:
            outcome['value'] = function(*args)
        except BaseException as error:  # Raised again by the waiting call.
            outcome['error'] = error

    thread = threading.Thread(target=work, daemon=True)
    thread.start()

    def wait():
        thread.join()
        if 'error' in outcome:
            raise outcome['error']
        return outcome['value']
    return wait


def build_store(root: Path) -> tuple[Path, str]:
    return common_git_dir(root) / 'owned-builds', hashlib.sha256(os.fsencode(root.resolve())).hexdigest()[:16]


def owned_target(root: Path, namespace: str) -> Path:
    """The one compiler cache of a checkout, whichever session builds it.

    The cache root is `CARGO_TARGET_DIR` when the caller sets it, otherwise the
    `target/` of the repository's primary checkout (the parent of the common Git
    directory, which also holds the store). It is never the worktree's own
    `target/`: sessions whose environments differ would then give one checkout two
    complete caches, as Codex worktrees built from Codex (unset) and Claude (set to
    the primary's `target/`) sessions did. The namespace keeps checkouts apart.
    """
    configured = os.environ.get('CARGO_TARGET_DIR')
    cache_root = Path(configured) if configured else common_git_dir(root).parent / 'target'
    return cache_root.resolve() / 'owned-worktrees' / namespace


# Cargo profiles whose host executables the runner records and resolves. `fast`
# is the workspace's incremental release profile (Cargo.toml).
HOST_PROFILES = ('release', 'fast', 'debug')


def resolve_binary(root: Path, name: str, profile: str | None = None) -> tuple[Path | None, str | None]:
    """Discover only unchanged host executables reported by successful owned builds.

    Read per call so a long-running MCP server notices new builds, even when its
    environment differs from the build shell. Never guess a conventional target.
    An explicit profile never falls back. Omitted profile preserves the MCP's
    release-first policy. Byte identity does not establish source freshness.
    """
    if profile not in (None, *HOST_PROFILES):
        raise ValueError('Expected a release, fast or debug host profile')
    store, namespace = build_store(root)
    record = store / 'latest' / f'{namespace}.json'
    if not record.exists():
        return None, None
    records = json.loads(record.read_text())
    for candidate in (profile,) if profile else HOST_PROFILES:
        if entry := records.get(candidate, {}).get(name):
            path = Path(entry['path'])
            if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == entry['sha256']:
                return path, candidate
    return None, None


def validate_label(label: str) -> None:
    if not isinstance(label, str) or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9_.-]{0,79}', label):
        raise ValueError('Label must be 1-80 ASCII letters, digits, dots, dashes or underscores')


def _artifact_parts(relative: str) -> list[str]:
    if (not isinstance(relative, str) or not relative or '\\' in relative or ':' in relative
            or PureWindowsPath(relative).drive
            or PurePosixPath(relative).is_absolute()
            or any(part in ('', '.', '..') for part in relative.split('/'))):
        raise ValueError(f'Invalid preserved artifact path: {relative!r}')
    return relative.split('/')


def _label_path(base: Path, relative: str) -> Path:
    """Require canonical relative artifact paths without symlinks or junctions.

    Labels are shared by worktrees in the Git common directory. That directory
    is the trusted anchor; preserved files may not redirect lookup outside it.
    Windows reparse attributes cover junctions on Python 3.11 as well.
    """
    current = base
    for part in _artifact_parts(relative):
        current /= part
        info = current.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, 'st_file_attributes', 0) & 0x400:
            raise ValueError(f'Preserved artifact path contains a link or reparse point: {current}')
    if not current.resolve().is_relative_to(base):
        raise ValueError(f'Preserved artifact path escapes its store: {current}')
    return current


def _manifest_object(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f'Duplicate preserved manifest field: {key}')
        result[key] = value
    return result


def host_bin_profile(target: Path, executable: Path) -> str | None:
    """Classify Cargo's retained path, without resolving mutable cache paths."""
    for profile in HOST_PROFILES:
        if executable.parent == target / profile:
            return profile
    return None


# Loose terrain data copied beside each preserved executable (`<i>/Terrain/`) so a
# saved game can run after its checkout is gone. Not manifest artifacts; label
# retirement knows them by this list.
TERRAIN_SIDECAR = ('vera_ice.mix', 'vera_ice_tiles.ini')


def preserved_manifest(store: Path, label: str) -> tuple[Path, Path, list[dict]]:
    """Validate the shared schema-1 owner; selection and retention use it alike."""
    validate_label(label)
    anchor = store.parent.resolve()
    relative_label = f'{store.name}/artifacts/{label}'
    directory = _label_path(anchor, relative_label)
    if not directory.is_dir():
        raise ValueError(f'Preserved label is not a directory: {directory}')
    manifest_path = _label_path(anchor, relative_label + '/manifest.json')
    if not manifest_path.is_file():
        raise ValueError('Preserved label manifest is not a regular file')
    manifest = json.loads(manifest_path.read_text(), object_pairs_hook=_manifest_object)
    if not isinstance(manifest, dict) or type(manifest.get('schema')) is not int or manifest['schema'] != 1:
        raise ValueError('Expected preserved build manifest schema 1')
    target_text = manifest.get('target_dir')
    if not isinstance(target_text, str) or not Path(target_text).is_absolute() or '..' in Path(target_text).parts:
        raise ValueError('Preserved manifest needs an absolute original target_dir')
    artifacts = manifest.get('artifacts')
    if not isinstance(artifacts, list):
        raise ValueError('Preserved manifest artifacts must be a list')
    for entry in artifacts:
        if (not isinstance(entry, dict) or not isinstance(entry.get('file'), str)
                or not isinstance(entry.get('source'), str)
                or not isinstance(entry.get('sha256'), str)
                or not re.fullmatch(r'[0-9a-f]{64}', entry['sha256'])):
            raise ValueError('Malformed preserved executable record')
        _artifact_parts(entry['file'])
    return directory, Path(target_text), artifacts


def preserved_artifact(directory: Path, entry: dict) -> Path:
    path = _label_path(directory.resolve(), entry['file'])
    if not stat.S_ISREG(path.stat().st_mode):
        raise ValueError(f'Preserved executable is not a regular file: {path}')
    if hashlib.sha256(path.read_bytes()).hexdigest() != entry['sha256']:
        raise ValueError(f'Preserved executable SHA-256 mismatch: {path}')
    return path


def resolve_labeled_binary(root: Path, label: str, name: str,
                           profile: str | None) -> tuple[Path | None, str | None]:
    """Resolve one unchanged preserved host bin; never use latest or cache paths.

    Schema 1 retains Cargo's original executable path and owned target root.
    An exact target/profile parent is the same host-bin classification used by
    publish_binaries: dependency/test binaries, examples and cross-target paths
    do not qualify. Original build outputs need no longer exist; only the
    preserved bytes are opened. This proves recorded byte identity, not source
    freshness, executable format, or a hermetic/authenticated build. A label
    holds one Cargo invocation's profile: profile None accepts that host profile
    and returns it.
    """
    validate_label(label)
    if profile is not None and profile not in HOST_PROFILES:
        raise ValueError('Expected a release, fast or debug host profile')
    if not isinstance(name, str) or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9_.-]*', name):
        raise ValueError('Expected an executable basename, not a path')
    store, _ = build_store(root)
    try:
        directory, target, artifacts = preserved_manifest(store, label)
    except FileNotFoundError:
        if not (store / 'artifacts' / label).exists():
            return None, None
        raise
    expected = name + '.exe' if os.name == 'nt' else name
    matches = []
    for entry in artifacts:
        relative = entry['file']
        if PurePosixPath(relative).name == expected:
            matches.append(entry)
    if not matches:
        return None, None
    if len(matches) != 1:
        raise ValueError(f'Ambiguous preserved executable basename: {expected}')
    entry, = matches
    source = Path(entry['source'])
    found = host_bin_profile(target, source)
    if (not source.is_absolute() or '..' in source.parts or found is None
            or profile not in (None, found) or source.name != expected):
        kind = f'{profile} host bin' if profile else 'host bin'
        raise ValueError(f'Preserved executable is not a {kind}: {entry["source"]}')
    path = preserved_artifact(directory, entry)
    return path, found


def publish_binaries(store: Path, namespace: str, target: Path, artifacts: set[Path]):
    """Record native host release/fast/debug bins; test/dependency/cross-target bins are excluded."""
    record = store / 'latest' / f'{namespace}.json'
    records = json.loads(record.read_text()) if record.exists() else {}
    for path in artifacts:
        if profile := host_bin_profile(target, path):
            name = path.stem if path.suffix == '.exe' else path.name
            records.setdefault(profile, {})[name] = {
                'path': str(path), 'sha256': hashlib.sha256(path.read_bytes()).hexdigest(),
            }
    record.parent.mkdir(parents=True, exist_ok=True)
    # The checkout lock serializes writers to this record. Readers see an atomic replace.
    pending = record.with_suffix('.pending')
    pending.write_text(json.dumps(records, indent=2) + '\n')
    pending.replace(record)


def test_runner_config(record: Path) -> str:
    """Cargo option handing each test executable to the recorder instead of starting it."""
    runner = [sys.executable, str(Path(__file__).resolve().with_name('_cargo_test_record.py')), str(record)]
    return 'target."cfg(all())".runner=' + json.dumps(runner, ensure_ascii=False)


# libtest's summary of one test executable (pretty and terse formats).
TEST_SUMMARY = re.compile(rb'^test result: \S+ (\d+) passed; (\d+) failed; (\d+) ignored;')


def reap_recorded_test(child: subprocess.Popen) -> None:
    """Close the pipe and reap the child before the checkout lock is released."""
    with child:
        if child.poll() is None:
            child.kill()


def run_recorded_tests(record: Path, *, inferred: bool = False) -> int | object:
    """Start the recorded test executables together; report them in Cargo's order.

    Each gets the arguments, environment and working directory Cargo gave the
    recorder. They run at once: the core suite ends waiting on a few long tests
    while other cores idle, and the client suite fills them. The first streams
    its output; each later one's is held and printed once those before it end.
    Every executable runs to its end, so a failure no longer skips the others,
    and any failure reports status 101 as Cargo does. So does a run whose
    executables all report that no test matched: a filter, or a test group, that
    names nothing must not pass. No record means another configured runner took
    precedence and Cargo already ran the tests.
    """
    calls = [json.loads(line) for line in record.read_text(encoding='utf-8').splitlines()] if record.exists() else []
    record.unlink(missing_ok=True)  # It holds the environment; keep it no longer than needed.
    return run_test_calls(calls, inferred=inferred)


def run_test_calls(calls: list[dict], *, inferred: bool = False) -> int | object:
    failed = 0
    counts = []  # One libtest summary per executable that printed one.
    with ExitStack() as outputs:
        children = []
        for i, call in enumerate(calls):
            print(f'Running {call["command"][0]} (build lock released)', file=sys.stderr, flush=True)
            output = outputs.enter_context(tempfile.TemporaryFile()) if i else None
            child = subprocess.Popen(
                call['command'], cwd=call['cwd'], env=call['env'], stdout=output or subprocess.PIPE,
                stderr=subprocess.STDOUT if output else None)
            outputs.callback(reap_recorded_test, child)
            children.append((call['command'][0], output, child))
        for executable, output, child in children:
            # The first executable's lines pass through as they arrive.
            sys.stdout.flush()
            if output is None:
                for line in child.stdout:
                    sys.stdout.buffer.write(line)
                    sys.stdout.buffer.flush()
                    counts.append(TEST_SUMMARY.match(line))
            status = child.wait()
            if output:
                output.seek(0)
                for line in output:
                    sys.stdout.buffer.write(line)
                    counts.append(TEST_SUMMARY.match(line))
                sys.stdout.buffer.flush()
            if status:
                print(f'error: test failed: {executable} exited with status {status}', file=sys.stderr, flush=True)
                failed = 101
    counts = [tuple(map(int, summary.groups())) for summary in counts if summary]
    # A configured runner can bypass our recorder. Without a summary we
    # cannot prove a match or safely repeat a test that might have run.
    if inferred and not counts and not failed:
        print('error: cannot verify the inferred group without a libtest summary. '
              'Use --all-tests before -- to disable inference.', file=sys.stderr, flush=True)
        return 101
    if counts and not any(map(sum, counts)):
        if inferred and not failed:
            return FOCUS_MISSED
        print('error: no test matched: the filter names no test, or none in the test group '
              'that was compiled (tools/README.md, "Test groups")', file=sys.stderr, flush=True)
        failed = 101
    elif counts and not any(passed + failed_tests for passed, failed_tests, _ in counts):
        # A match, but nothing ran: a module whose tests are all slow is one.
        print('warning: every test the filter matched is ignored, so none ran; slow and retail tests '
              'run with `python -m tools.retail_tests run --filter TEXT`', file=sys.stderr, flush=True)
    return failed


class RunTimes:
    """Where one run's wall time went, printed as its last stderr line.

    Callers mostly keep only the tail of the output, and Codex collapses the
    repeated lock-wait lines: in the October 2026 transcripts one 1432 s focused
    test showed 51 s of compile and three wait lines, so its queue was invisible.
    """

    PARTS = ('waiting for the build lock', 'cache retention', 'Cargo', 'tests')

    def __init__(self):
        self.started = time.monotonic()
        self.seconds = dict.fromkeys(self.PARTS, 0.0)

    @contextmanager
    def timing(self, part: str):
        started = time.monotonic()
        try:
            yield
        finally:
            self.seconds[part] += time.monotonic() - started

    def summary(self) -> str:
        return (f'cargo_run: {time.monotonic() - self.started:.1f} s in all: '
                + ', '.join(f'{seconds:.1f} s {part}' for part, seconds in self.seconds.items()))


def run(root: Path, args: list[str], label: str | None, timeout: float, *, policy=None,
        all_tests: bool = False) -> int:
    times = RunTimes()
    try:
        status = _run(root, args, label, timeout, policy, times, all_tests)
        if status is FOCUS_MISSED:
            print('Test groups: could not confirm the inferred group. Retrying with every test compiled.',
                  file=sys.stderr, flush=True)
            status = _run(root, args, label, timeout, policy, times, True)
        elif status is FOCUS_OUTGROWN:
            print('Test groups: the group uses test code that only another group compiles (the errors '
                  'above); compiling every test instead. To repair the group: python -m tools.group_tests '
                  'lend <test module> <group> (tools/README.md, "Test groups")', file=sys.stderr, flush=True)
            status = _run(root, args, label, timeout, policy, times, True)
        return status
    finally:
        print(times.summary(), file=sys.stderr, flush=True)


# What _run returns when a focused test build failed on an item rustc reports as
# configured out: a test of the group now uses another group's test code.
FOCUS_OUTGROWN = object()
# A short name changed while waiting or its inferred group had no match.
FOCUS_MISSED = object()


def _run(root: Path, args: list[str], label: str | None, timeout: float, policy, times: RunTimes,
         all_tests: bool = False):
    from tools import _cargo_guards
    from tools._cargo_cache import CachePolicy, register_locked, automatic_locked, retention_due
    from tools._cargo_schedule import admission
    from tools._cargo_seed import profile_directory, seed, warm_profile
    policy = policy if policy is not None else CachePolicy.from_env()
    original = args
    selection = None if all_tests else focused_groups(root, args, infer=not label)
    inferred = bool(selection and selection[1] and any('::' not in f for f in test_filters(args)))
    focus = selection if selection and selection[1] else None
    stale_groups = None
    args = cargo_args(args, label, focus)
    if focus:
        origin = 'inferred from the test name' if inferred else 'selected by module path'
        print(f'Test groups: {", ".join(focus[1])} of {focus[0]} ({origin})', file=sys.stderr, flush=True)
    if label:
        validate_label(label)
    store, namespace = build_store(root)
    # A target root may be shared, but never its package fingerprints/artifacts.
    target = owned_target(root, namespace)
    output = store / 'artifacts' / label if label else None
    deadline = time.monotonic() + timeout
    options = args[:args.index('--')] if '--' in args else args
    # `cargo test` holds the shared lock only while Cargo compiles: Cargo hands each
    # test executable to a recorder, and they start once the shared lock is
    # released. This checkout's lock stays held, so its next run cannot relink them.
    with ExitStack() as checkout, ExitStack() as shared:
        with times.timing('waiting for the build lock'):
            checkout.enter_context(file_lock(store / 'checkouts' / f'{namespace}.lock', deadline))
        scan_key = _cargo_guards.scanner_key(root, options) if not label else None
        if scan_key:
            scanner_record = checkout_git_dir(root) / 'cargo-arch-guards.json'
            scanner = _cargo_guards.lookup(scanner_record, target, scan_key)
            if scanner:
                # This is already a test executable. Register before letting an
                # exclusive benchmark enter, without claiming a compiler slot.
                with times.timing('waiting for the build lock'):
                    with file_lock(store / 'cargo.queue', deadline), \
                            file_lock(store / 'cargo.lock', deadline, shared=True):
                        checkout.enter_context(recorded_test_lock(store, namespace))
                print('Architecture guards: verified scanner, rescanning this checkout.',
                      file=sys.stderr, flush=True)
                hashes = load_source_hashes(checkout_git_dir(root) / 'cargo-run-sources.json')
                before = source_identity(root, hashes)
                call = {'command': [str(scanner), *args[len(options) + 1:]],
                        'cwd': root / 'src/architecture_guards', 'env': None}
                with times.timing('tests'):
                    result = run_test_calls([call], inferred=inferred)
                if source_identity(root, hashes) != before or _cargo_guards.scanner_key(root, options) != scan_key:
                    raise ValueError('Source changed during the tests; result is not a validation')
                return result
        record = None
        if args[0] == 'test' and '--no-run' not in options:
            record = Path(checkout.enter_context(tempfile.TemporaryDirectory(prefix='cargo-tests-'))) / 'tests.jsonl'
            args = [args[0], '--config', test_runner_config(record), *args[1:]]
        profile = profile_directory(options)
        with times.timing('waiting for the build lock'):
            session = shared.enter_context(admission(
                store, target, policy, deadline, options,
                profile=profile, labelled=output is not None, focused=selection is not None,
                guards=scan_key is not None))
        if session.joining:
            args = [args[0], '--jobs', str(session.jobs), *args[1:]]
        if output and output.exists():
            raise ValueError(f'Label already exists; choose a new label: {output}')
        # Retention ranks each profile of a cache by its runs; see _cargo_cache.
        if others := register_locked(root, store, target, profile=profile):
            print('Note: this checkout also has caches at ' + ', '.join(map(str, others))
                  + '; one cache per checkout is intended (CARGO_TARGET_DIR differs between '
                  'sessions, or the other cache predates the primary-checkout default)',
                  file=sys.stderr, flush=True)
        # Check both paths even if platform device identifiers are unavailable
        # or collide; an artifact copy may consume a different volume.
        volumes = [target, store] if output else [target]

        def below_reserve():
            return [(volume, free) for volume in volumes
                    if (free := shutil.disk_usage(volume).free) < policy.min_free_bytes]

        # A retention pass inventories every registered cache, which takes seconds
        # and grows with each worktree. Before Cargo it can matter only by
        # restoring the reserve, and the reserve is cheap to measure.
        if not session.joining and below_reserve():
            with times.timing('cache retention'):
                automatic_locked(root, store, policy, volumes)
        # Admission uses a fresh measurement after cleanup, not projected file
        # allocation or a retention receipt. A protected cache must never cause
        # another compile to consume the remaining volume reserve.
        if short := below_reserve():
            volume, available = short[0]
            raise ValueError(
                f'Build blocked: {available / (1024 ** 3):.2f} GiB free at {volume}; '
                f'{policy.min_free_bytes / (1024 ** 3):.2f} GiB required. '
                'Review owned superseded builds and the cache retention receipt '
                'before retrying; protected files were preserved.')
        # A profile's first build in this cache starts from another cache's
        # dependency outputs; see tools/_cargo_seed.py.
        if not scan_key and not session.joining and profile and not warm_profile(target / profile):
            try:
                if summary := seed(root, store, target, profile):
                    print(summary, file=sys.stderr, flush=True)
            except (OSError, ValueError) as error:
                print(f'Cache seeding stopped ({error}); Cargo builds what it lacks',
                      file=sys.stderr, flush=True)
        artifacts = set()
        configured_out = False
        try:
            # All work through publication is private to this checkout.
            session.start_cargo()
            # An unlabelled run starts from the table the checkout's last one
            # left, so it reads only files that changed since; see source_identity.
            # The table lives in the checkout's own Git directory, so it goes
            # when the worktree does.
            table = None if label else checkout_git_dir(root) / 'cargo-run-sources.json'
            hashes = load_source_hashes(table) if table else {}
            seen = set()
            before = source_identity(root, hashes, seen)
            # Another edit while queued may have added a second match.
            if inferred and focused_groups(root, original) != selection:
                return FOCUS_MISSED
            if table:
                save_source_hashes(table, hashes, seen)
            if selection:
                # The group check reads every test module (about a second) and
                # only advises: it runs while Cargo builds, which leaves this
                # thread waiting, and reports once the build lock is free.
                from tools.group_tests import problems
                stale_groups = in_background(problems, root)
            env = dict(os.environ, CARGO_TARGET_DIR=str(target))
            command = ['cargo', *args]
            print(f'Checkout: {root}\nTarget: {target}\nCommand: {command}', file=sys.stderr, flush=True)
            with times.timing('Cargo'), subprocess.Popen(
                    command, cwd=root, env=env, stdout=subprocess.PIPE,
                    text=True, encoding='utf-8', errors='replace') as child:
                assert child.stdout is not None
                for line in child.stdout:
                    try:
                        message = json.loads(line)
                    except ValueError:
                        print(line, end='', flush=True)
                        continue
                    if not isinstance(message, dict):
                        print(line, end='', flush=True)
                    elif message.get('reason') == 'compiler-artifact' and message.get('executable'):
                        artifacts.add(Path(message['executable']))
                    elif message.get('reason') == 'compiler-message':
                        rendered = message['message'].get('rendered', line)
                        print(rendered, end='', file=sys.stderr, flush=True)
                        configured_out |= 'configured out' in rendered
                    elif message.get('reason') not in {'compiler-artifact', 'build-script-executed', 'build-finished'}:
                        print(line, end='', flush=True)
                result = child.wait()
            if result:
                report_stale_groups(stale_groups)
                return FOCUS_OUTGROWN if focus and configured_out else result
            # A label's manifest records this identity: compare contents exactly
            # there. Elsewhere the stat table is enough; see source_identity.
            after = source_identity(root, None if label else hashes)
            if before != after:
                raise ValueError('Source changed during Cargo; result is not a labeled validation')
            if scan_key and record and record.is_file() and _cargo_guards.scanner_key(root, options) == scan_key:
                _cargo_guards.remember(scanner_record, target, scan_key, artifacts)
            publish_binaries(store, namespace, target, artifacts)
            if output:
                if not artifacts:
                    raise ValueError('Cargo succeeded but emitted no executable to preserve')
                output.parent.mkdir(parents=True, exist_ok=True)
                with tempfile.TemporaryDirectory(prefix='.pending-', dir=output.parent) as staging_name:
                    staging = Path(staging_name)
                    records = []
                    for i, path in enumerate(sorted(artifacts)):
                        # Cargo JSON, not guessed target paths, establishes the produced executable.
                        if not path.resolve().is_relative_to(target.resolve()):
                            raise ValueError(f'Cargo artifact outside owned target: {path}')
                        destination = staging / str(i) / path.name
                        destination.parent.mkdir()
                        shutil.copy2(path, destination)
                        # Preserved games/tools can outlive their source checkout.
                        terrain = root / 'data' / 'Terrain'
                        if terrain.is_dir():
                            loose = destination.parent / terrain.name
                            loose.mkdir()
                            for name in TERRAIN_SIDECAR:
                                shutil.copyfile(terrain / name, loose / name)
                        records.append({'source': str(path), 'file': destination.relative_to(staging).as_posix(),
                                        'sha256': hashlib.sha256(destination.read_bytes()).hexdigest()})
                    manifest = {'schema': 1, 'checkout': str(root), 'source': before,
                                'command': command, 'target_dir': str(target),
                                'rustc': subprocess.check_output(['rustc', '-Vv'], text=True),
                                'cargo': subprocess.check_output(['cargo', '-V'], text=True),
                                'build_environment': {key: env[key] for key in (
                                    'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTC',
                                    'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER',
                                    'RUSTUP_TOOLCHAIN', 'CARGO_BUILD_TARGET',
                                ) if key in env},
                                'artifacts': records}
                    (staging / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
                    staging.rename(output)
                print(f'Preserved build: {output}', flush=True)
        finally:
            alone = session.finish_cargo()
            register_locked(root, store, target, artifacts, profile=profile)
            if session.peer_volume is not None:
                volumes.append(session.peer_volume)
            if alone and retention_due(root, store, policy, volumes):
                with times.timing('cache retention'):
                    automatic_locked(root, store, policy, volumes)
        if record:
            checkout.enter_context(recorded_test_lock(store, namespace))
        shared.close()
        report_stale_groups(stale_groups)
        if record:
            with times.timing('tests'):
                failed = run_recorded_tests(record, inferred=inferred)
            if failed:
                return failed
            if source_identity(root, hashes) != before:
                raise ValueError('Source changed during the tests; result is not a validation')
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--label', help='Preserve executables and source manifest under a unique label')
    mode.add_argument('--resolve', metavar='BIN', help='Print a verified recorded host executable path; never builds')
    mode.add_argument('--trim-cache', action='store_true', help='Trim owned compiler caches without building')
    parser.add_argument('--all-tests', action='store_true',
                        help='Compile every test of the crate, even when the filter names one test group')
    mode.add_argument('--retire-label', action='append', metavar='LABEL',
                      help='Retire an exact saved build; repeat for multiple labels')
    mode.add_argument('--retire-export-plan', metavar='PLAN',
                      help='Retire reviewed exact legacy Rust libtest exports from a pinned JSON plan')
    parser.add_argument('--dry-run', action='store_true', help='Preview cache or saved/exported build retirement')
    parser.add_argument('--if-low-space', action='store_true',
                        help='With --trim-cache --dry-run, queue a full preview only below the free-space reserve')
    parser.add_argument('--cache-gib', help='Total compiler cache budget (default/env: 40 GiB)')
    parser.add_argument('--incremental-gib', help='Incremental cache budget (default/env: 16 GiB)')
    parser.add_argument('--min-free-gib', help='Minimum volume free-space target (default/env: 12 GiB)')
    parser.add_argument('--from-label', metavar='LABEL', help='Resolve from one preserved build label, not latest')
    parser.add_argument('--profile', choices=HOST_PROFILES, help='Required with --resolve; no fallback')
    parser.add_argument('--wait-seconds', type=float,
                        help='Maximum build-owner wait (default: 3600)')
    parser.add_argument('cargo', nargs=argparse.REMAINDER)
    options = parser.parse_args(argv)
    cache_options = any(value is not None for value in (
        options.cache_gib, options.incremental_gib, options.min_free_gib))
    if options.resolve is not None:
        if not options.profile or options.cargo or options.wait_seconds is not None or cache_options or options.dry_run:
            parser.error('--resolve requires --profile and accepts no Cargo arguments or --wait-seconds')
    elif options.profile or options.from_label is not None:
        parser.error('--profile and --from-label are only valid with --resolve')
    if options.dry_run and not (options.trim_cache or options.retire_label or options.retire_export_plan):
        parser.error('--dry-run requires --trim-cache, --retire-label or --retire-export-plan')
    if options.if_low_space and not (options.trim_cache and options.dry_run):
        parser.error('--if-low-space requires --trim-cache --dry-run')
    if (options.retire_label or options.retire_export_plan) and (options.cargo or cache_options):
        parser.error('Retirement accepts no Cargo arguments or cache budgets')
    if options.trim_cache and options.cargo:
        parser.error('--trim-cache accepts no Cargo arguments')
    wait_seconds = 3600 if options.wait_seconds is None else options.wait_seconds
    if not 0 <= wait_seconds < float('inf'):
        parser.error('--wait-seconds must be finite and nonnegative')
    args = options.cargo[1:] if options.cargo[:1] == ['--'] else options.cargo
    try:
        root = Path(git(Path.cwd(), 'rev-parse', '--show-toplevel')).resolve()
        if options.retire_export_plan:
            from tools._cargo_labels import retire_exports
            receipt = retire_exports(root, Path(options.retire_export_plan), wait_seconds, dry_run=options.dry_run)
            print(json.dumps(receipt, indent=2))
            return 2 if receipt['errors'] else 0
        if options.retire_label:
            from tools._cargo_labels import retire
            receipt = retire(root, options.retire_label, wait_seconds, dry_run=options.dry_run)
            print(json.dumps(receipt, indent=2))
            return 2 if receipt['errors'] else 0
        if options.resolve is not None:
            if options.from_label is not None:
                path, _ = resolve_labeled_binary(root, options.from_label, options.resolve, options.profile)
                context = f'in preserved label {options.from_label!r}'
            else:
                path, _ = resolve_binary(root, options.resolve, options.profile)
                context = 'recorded for this checkout; build it through tools.cargo_run first'
            if path is None:
                raise ValueError(f'No verified {options.profile} host executable {options.resolve!r} {context}')
            print(path)
            return 0
        from tools._cargo_cache import CachePolicy, trim
        focus = {'all_tests': True} if options.all_tests else {}
        if options.trim_cache or cache_options:
            policy = CachePolicy.from_env(options.cache_gib, options.incremental_gib, options.min_free_gib)
            if options.trim_cache:
                receipt = trim(root, policy, wait_seconds, dry_run=options.dry_run, if_low_space=options.if_low_space)
                print(json.dumps(receipt, indent=2))
                return 2 if receipt['errors'] else 0
            return run(root, args, options.label, wait_seconds, policy=policy, **focus)
        return run(root, args, options.label, wait_seconds, **focus)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'cargo_run: {error}', file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print('cargo_run interrupted; no build label published', file=sys.stderr)
        return 130


if __name__ == '__main__':
    raise SystemExit(main())
