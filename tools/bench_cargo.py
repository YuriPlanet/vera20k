"""Measure edited worktrees under one runner. See tools/README.md for the protocol."""
from __future__ import annotations

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys
import threading
import time

from tools.cargo_run import build_store, git

TEST = 'test'
GAME = 'game'
MOTION = 'motion'
REFILL = 'refill'
MOTION_CASE = 'air_motion_matches_original_queries_independently_of_orders_and_restore'
MOTION_HEAD = 'pub fn is_moving(entity: &GameEntity) -> Option<bool> {'
COMMANDS = {
    MOTION: ['test', '--locked', '--lib', '-p', 'vera20k-sim-runtime', MOTION_CASE, '--', '--nocapture'],
    TEST: ['test', '--locked', '--lib', '-p', 'vera20k-sim-pathfinding',
           'sim::pathfinding::zone_map::history_hash_tests'],
    GAME: ['build', '--locked', '--profile', 'fast', '-p', 'vera20k', '--bin', 'vera20k'],
}
EDITS = {
    MOTION: ('src/sim/movement/motion_query.rs', MOTION_HEAD,
             MOTION_HEAD + '\n    #[cfg(test)] { static MARK: std::sync::Once = std::sync::Once::new();'
             ' MARK.call_once(|| eprintln!("motion-TAG")); }'),
    TEST: ('src/sim/pathfinding/zone_history_hash_tests.rs',
           'fn fingerprint_tracks_original_edge_order_and_native_threat_seed()',
           'fn fingerprint_tracks_original_edge_order_and_native_threat_seed_TAG()'),
    GAME: ('src/app/spawn_probe.rs', 'version: crate::app::network_build_version(),',
           'version: format!("{}-TAG", crate::app::network_build_version()),'),
}
TIMES = re.compile(r'cargo_run: [\d.]+ s in all: ([\d.]+) s waiting for the build lock, '
                   r'([\d.]+) s cache retention, ([\d.]+) s Cargo')


@contextmanager
def edit(root: Path, job: str, tag: str):
    name, old, new = EDITS[job]
    path = root / name
    original = path.read_bytes()
    changed = original.replace(old.encode(), new.replace('TAG', tag).encode(), 1)
    if changed == original or path.is_symlink() or git(root, 'status', '--porcelain', '--', name):
        raise ValueError(f'Expected an unchanged benchmark input at {path}')
    path.write_bytes(changed)
    try:
        yield
    finally:
        if path.read_bytes() != changed:
            raise RuntimeError(f'Another writer changed {path}. Left their edits in place.')
        path.write_bytes(original)


def measure(root: Path, job: str, runner: Path, started: threading.Event) -> dict:
    # Select the runner independently of the sources, checkout locks and warm target.
    command = [sys.executable, '-P', '-m', 'tools.cargo_run']
    env = dict(os.environ, PYTHONPATH=str(runner))
    tag = f'edit{time.time_ns()}'
    with edit(root, job, tag):
        start = time.monotonic()
        lines = []
        with subprocess.Popen([*command, '--', *COMMANDS[job]], cwd=root, env=env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as child:
            for line in child.stdout:
                lines.append(line)
                if line.startswith('Command: '):
                    started.set()
            result = child.wait()
        elapsed = time.monotonic() - start
        output = ''.join(lines)
        times = TIMES.search(output)
        if result or not times:
            raise RuntimeError(output[-3000:])
        details = {}
        if job == MOTION:
            summary = re.search(r'test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; (\d+) filtered out',
                                output)
            if (not summary or f'motion-{tag}' not in output.splitlines()
                    or f'sim::movement::motion_query::tests::{MOTION_CASE} ... ok' not in output):
                raise RuntimeError(f'The motion edit did not run: {output[-1500:]}')
            details['registered'] = int(summary[1]) + 1
        elif job == TEST:
            if not any(tag in line and ' ... ok' in line for line in lines):
                raise RuntimeError(f'The edited test did not pass: {output[-1500:]}')
        else:
            binary = subprocess.check_output([*command, '--resolve', 'vera20k', '--profile', 'fast'],
                                             cwd=root, env=env, text=True).strip()
            version = json.loads(subprocess.check_output([binary, '--version'], cwd=root))
            if not version['version'].endswith(tag):
                raise RuntimeError('The verified executable did not contain the edit')
        wait, retention, cargo = map(float, times.groups())
        return dict(job=job, seconds=round(elapsed, 3), wait=wait, retention=retention, cargo=cargo,
                    shared='Sharing the build lock' in output, **details,
                    compiled=[line.split()[1] for line in lines if line.lstrip().startswith('Compiling ')])


def summarize(rows: list[dict]):
    samples = defaultdict(list)
    for row in rows:
        if row['round'] == 0:
            continue
        for index, run in enumerate(row['runs']):
            position = 'solo' if len(row['runs']) == 1 else ('first', 'second', 'third')[index]
            samples[run['job'], position].append(run)
    for (job, position), runs in sorted(samples.items()):
        elapsed = median(run['seconds'] for run in runs)
        wait = median(run['wait'] for run in runs)
        shared = sum(run['shared'] for run in runs)
        print(f'{job} {position}  {elapsed:.3f} s median  {wait:.1f} s median wait'
              f'  {shared}/{len(runs)} joined', file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('test_tree', type=Path)
    parser.add_argument('game_tree', type=Path)
    parser.add_argument('--runner', type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument('--rounds', type=int, default=3)
    workload = parser.add_mutually_exclusive_group()
    workload.add_argument('--refill-tree', type=Path, help='Third worktree for a test, game, test sequence')
    workload.add_argument('--motion', action='store_true',
                         help='Edit a movement query and run its test by short name')
    args = parser.parse_args()
    test = MOTION if args.motion else TEST
    roots = {test: args.test_tree.resolve(), GAME: args.game_tree.resolve()}
    if args.refill_tree:
        roots[REFILL] = args.refill_tree.resolve()
    runner = args.runner.resolve()
    if (len(set(roots.values())) != len(roots) or len({build_store(root)[0] for root in roots.values()}) != 1
            or len({git(root, 'rev-parse', 'HEAD') for root in roots.values()}) != 1
            or any(Path(git(root, 'rev-parse', '--show-toplevel')).resolve() != root
                   or git(root, 'rev-parse', '--abbrev-ref', 'HEAD') != 'HEAD'
                   or git(root, 'status', '--porcelain') for root in roots.values())):
        parser.error('Supply distinct clean, detached worktrees of the same repository and commit')
    if not (runner / 'tools/cargo_run.py').is_file() or args.rounds < 1:
        parser.error('Expected a runner checkout and a positive round count')
    commands = {job: COMMANDS[TEST if job == REFILL else job] for job in roots}
    print(json.dumps(dict(source=git(roots[test], 'rev-parse', 'HEAD'),
                          runner=git(runner, 'rev-parse', 'HEAD'), commands=commands)), flush=True)
    rows = []
    with ThreadPoolExecutor(len(roots)) as pool:
        for iteration in range(args.rounds + 1):
            pairs = [(test,), (GAME,), (test, GAME), (GAME, test)]
            if iteration == 0:
                pairs = [(job,) for job in roots]  # Warm each worktree. Exclude round zero.
            elif args.refill_tree:
                pairs = [(TEST, GAME, REFILL)]
            elif iteration % 2 == 0:
                pairs.reverse()
            for order in pairs:
                jobs = []
                for job in order:
                    started = threading.Event()
                    work = TEST if job == REFILL else job
                    jobs.append(pool.submit(measure, roots[job], work, runner, started))
                    # The next edit arrives just as the first runner starts Cargo.
                    jobs[-1].add_done_callback(lambda _, event=started: event.set())
                    started.wait()
                    if jobs[-1].done():
                        jobs[-1].result()  # Propagate a failed edit or launch before the next job.
                row = dict(round=iteration, order=order, runs=[future.result() for future in jobs])
                rows.append(row)
                print(json.dumps(row), flush=True)
    summarize(rows)


if __name__ == '__main__':
    main()
