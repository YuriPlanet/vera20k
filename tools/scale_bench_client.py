"""The scale benchmark's client half: the game plays the battle, hidden.

`tools.scale_bench` calls [`time_client`]. The game uses the shipping profile
and release features (`--profile shipping --no-default-features`). It starts as
a launcher starts it, `vera20k -SPAWN` in a folder holding
`spawn.ini` and the map (docs/en/spawn.md), one human against 29 computer houses.
Spawn-only test switches make it a benchmark (tools/spawn/README.md).
`VERA20K_SPAWN_HIDDEN_WINDOW=1` keeps the window invisible,
`VERA20K_SPAWN_FRAME_COST=<frame>` records what each picture and each
simulation frame cost the main thread from that frame on, and
`VERA20K_SPAWN_LEAVE_AT_FRAME=<frame>` leaves the match there. The record comes
back in `spawn_result.json` as `frame_cost`. The 70k map also fixes the starts
and uses `VERA20K_SPAWN_CAMERA_CELL` to compare two views of the match.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import subprocess
import time
from typing import Callable

from tools import scale_bench, vera_ini

ROOT = scale_bench.ROOT
# The battle's first contacts and the frames timed after them, as sim-bench's
# battle scenario has them (`BATTLE_WARMUP`, `BATTLE_TICKS`).
WARMUP_FRAMES = 300
MEASURED_FRAMES = 2700
# One human and 29 computer houses fill the map's 30 starts.
COMPUTERS = 29
# Seed and game speed of the launch. Speed 1 is the 45 frames a second the
# simulation's step is named for.
SEED = 0x5EED0001
GAME_SPEED = 1


def spawn_ini(computers: int = COMPUTERS, seed: int = SEED, *, adaptive: bool = False) -> str:
    """A launcher's file for one human against `computers` computer houses
    (docs/en/spawn.md): house Multi1 is the human, Multi2 onward the computers."""
    keys = [f'Multi{index + 2}' for index in range(computers)]
    rows = lambda value: '\n'.join(f'{key}={value(index)}' for index, key in enumerate(keys))
    return (
        '[Settings]\n'
        'Name=Bench\n'
        'Side=0\n'
        'Color=0\n'
        'PlayerCount=1\n'
        f'AIPlayers={computers}\n'
        f'Seed={seed}\n'
        f'GameSpeed={GAME_SPEED}\n'
        'Scenario=spawnmap.ini\n'
        'SpecialHouseIsAlly=No\n'
        'Credits=10000\n'
        '[HouseHandicaps]\n'
        f'{rows(lambda index: 3 if adaptive else index % 3)}\n'
        '[HouseCountries]\n'
        f'{rows(lambda index: index % 10)}\n'
        '[HouseColors]\n'
        f'{rows(lambda index: (index + 1) % 8)}\n'
    )


def launch_folder(folder: Path, map_path: Path, *, computers: int = COMPUTERS, seed: int = SEED,
                  adaptive: bool = False, fixed_starts: bool = False) -> Path:
    """Write the folder a launcher starts the game in. Machine paths stay in
    it and never enter the repository."""
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    launch = spawn_ini(computers, seed, adaptive=adaptive)
    if fixed_starts:
        # Keep the front and home base in the measured player's sight.
        launch += '[SpawnLocations]\n' + ''.join(f'Multi{i + 1}={i}\n' for i in range(computers + 1))
    (folder / 'spawn.ini').write_text(launch, encoding='ascii', newline='\n')
    shutil.copyfile(map_path, folder / 'spawnmap.ini')
    # Supply only the game directory. Captures must never import player options.
    (folder / 'VERA.INI').write_text(
        f'[Paths]\nGameDir={vera_ini.quote(os.environ["RA2_DIR"])}\n',
        encoding='utf-8', newline='\n')
    return folder


def client_run(binary: Path, folder: Path, frames: tuple[int, int], timeout: float,
               camera: str | None = None) -> dict:
    """One hidden match: its `frame_cost` record."""
    first, last = frames
    env = {
        **os.environ,
        'VERA20K_SPAWN_HIDDEN_WINDOW': '1',
        'VERA20K_SPAWN_FRAME_COST': str(first),
        'VERA20K_SPAWN_LEAVE_AT_FRAME': str(last),
    }
    if camera is not None:
        env['VERA20K_SPAWN_CAMERA_CELL'] = camera
    result = folder / 'spawn_result.json'
    result.unlink(missing_ok=True)
    started = time.monotonic()
    with open(folder / 'stdout.log', 'w', encoding='utf-8') as log:
        done = subprocess.run([str(binary), '-SPAWN'], cwd=folder, env=env, stdout=log,
                              stderr=subprocess.STDOUT, timeout=timeout)
    try:
        report = json.loads(result.read_text(encoding='utf-8'))
        cost = report['frame_cost']
    except (OSError, ValueError, KeyError) as error:
        raise scale_bench.BenchError(
            f'the game left no frame cost (exit {done.returncode}, {error!r}); '
            f'see {folder / "stdout.log"} and {folder / "logs"}') from None
    # A win, loss or draw has its own exit code. A crash after writing a
    # complete receipt must still fail the run.
    if done.returncode != report.get('exit_code'):
        raise scale_bench.BenchError(
            f'the game exited with {done.returncode}, but reported {report.get("result")} '
            f'with exit code {report.get("exit_code")}')
    if report.get('result') == 'failed' or cost.get('last_frame', 0) < last:
        raise scale_bench.BenchError(
            f'the match ended early ({report.get("result")}, frame {cost.get("last_frame")} of {last}): '
            f'{report.get("reason")}')
    cost['seconds'] = round(time.monotonic() - started, 1)
    return cost


def time_client(map_path: Path, args, quiet_machine: Callable, summarize: Callable) -> dict:
    binary = (scale_bench.built_binary('vera20k') if args.no_build else scale_bench.shipping_binary(
        'vera20k', 'vera20k', ('--no-default-features',)))
    measured = args.ticks or MEASURED_FRAMES
    frames = (WARMUP_FRAMES, WARMUP_FRAMES + measured)
    folder = ROOT / 'target' / 'scale' / 'client'
    views = {'busy': '123,423', 'quiet': '83,458'} if args.large else {'frame': None}
    runs = {name: [] for name in views}
    for _ in range(args.runs):
        for name, camera in views.items():
            launch = folder.with_name(f'client-{name}') if args.large else folder
            with quiet_machine(args.wait_seconds):
                launch_folder(launch, map_path, adaptive=args.adaptive, fixed_starts=args.large)
                row = client_run(binary, launch, frames, timeout=1800.0, camera=camera)
            if args.large and (row.get('fewest_mobile') or 0) < 70_000:
                raise scale_bench.BenchError('client view did not maintain 70,000 mobile units')
            row.update(camera=camera, ai='adaptive' if args.adaptive else 'mixed')
            runs[name].append(row)
            scale_bench.note_run(f'client {name}', row)
    keys = ('frame_ms', 'draw_ms', 'service_ms', 'tick_ms')
    if args.large:
        keys += ('present_p99_ms', 'draw_p99_ms', 'tick_p99_ms')
    return {name: summarize(f'client {name}', rows, keys, args.spread) for name, rows in runs.items()}
