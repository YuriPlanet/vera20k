"""Resolve, validate, build and smoke-test the standalone Spatial workspace.

Use the root lock only as a first-resolution seed, never as a claimed server
lock. A generated server lock must be retained for subsequent --locked builds.
Native path dependencies remain in the pinned engine checkout.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib

from tools.cargo_run import build_lock, build_store
from tools.spatial_federation.launch_native import child_environment
from tools.spatial_federation import console_io, disk_space

SERVER = 'vera20k-spatial-server'
ADAPTER = 'vera20k-spatial-upstream-adapter'
CORE = 'vera20k-spatial-core'
FORBIDDEN = {'vera20k', 'vera20k-core', 'vera20k-ui', 'vera20k-audio',
             'vera20k-render', 'vera20k-render-voxel', 'vera20k-gui',
             'wgpu', 'winit', 'rodio', 'cpal', 'egui', 'eframe', 'sdl2'}


def forbidden(name):
    return name in FORBIDDEN or name.startswith(('vera20k-app-', 'wgpu-', 'egui-', 'bevy_', 'vulkano'))


def check_metadata(data, workspace):
    """Traverse resolved normal/build edges, not the workspace member list."""
    if Path(data['workspace_root']).resolve() != workspace.resolve():
        raise ValueError('Cargo did not select the independent Spatial workspace')
    packages = {p['id']: p for p in data['packages']}
    names = {p: row['name'] for p, row in packages.items()}
    members = {names[p]: p for p in data['workspace_members']}
    if set(members) != {SERVER, ADAPTER} or len(data['workspace_members']) != 2:
        raise ValueError(f'unexpected workspace members: {sorted(members)}')
    for name, relative in ((SERVER, 'services/server/Cargo.toml'), (ADAPTER, 'crates/upstream-adapter/Cargo.toml')):
        if Path(packages[members[name]]['manifest_path']).resolve() != (workspace / relative).resolve():
            raise ValueError('unexpected Spatial package source: ' + name)
    graph = {node['id']: {dep['pkg'] for dep in node['deps'] if any(
        kind['kind'] in (None, 'normal', 'build') for kind in dep['dep_kinds'])}
        for node in data['resolve']['nodes']}
    start = members[SERVER]
    if graph[start] != {members[ADAPTER]}:
        raise ValueError('server must call native engine only through its adapter')
    seen, queue = set(), [start]
    while queue:
        current = queue.pop()
        if current in seen:
            continue
        seen.add(current)
        queue.extend(graph[current] - seen)
    closure = sorted({names[p] for p in seen})
    if not {CORE, 'vera20k-play-cli', 'vera20k-sim-runtime'} <= set(closure):
        raise ValueError('native spatial authority is missing from resolved graph')
    bad = [name for name in closure if forbidden(name)]
    if bad:
        raise ValueError('forbidden graphical dependency: ' + ', '.join(bad))
    for p in seen - {start}:
        if start in graph[p] or (p != members[ADAPTER] and members[ADAPTER] in graph[p]):
            raise ValueError('reverse native-to-server/adapter dependency')
    for name, relative in ((CORE, 'spatial/crates/core/Cargo.toml'),
                           ('vera20k-play-cli', 'src/play_cli/Cargo.toml'),
                           ('vera20k-sim-runtime', 'src/sim/runtime_crate/Cargo.toml')):
        matches = [packages[p] for p in seen if names[p] == name]
        if len(matches) != 1 or Path(matches[0]['manifest_path']).resolve() != (workspace.parent / relative).resolve():
            raise ValueError('native dependency not from the pinned checkout: ' + name)
    return closure


def external_packages(data):
    return {(p['name'], p['version'], p['source'], p.get('checksum'))
            for p in tomllib.loads(data.decode('utf-8'))['package'] if 'source' in p}


def seed_check(root_lock, server_lock):
    unexpected = external_packages(server_lock) - external_packages(root_lock)
    if unexpected:
        raise ValueError('server resolution introduced unreviewed external package versions: '
                         + repr(sorted(unexpected, key=repr)))


def run_capture(command, repo, **kwargs):
    console_io.safe_print('> ' + subprocess.list2cmdline([str(x) for x in command]), flush=True)
    kwargs.setdefault('env', console_io.utf8_child_env())
    if kwargs.get('text'):
        kwargs.setdefault('encoding', 'utf-8')
        kwargs.setdefault('errors', 'replace')
    return subprocess.run(command, cwd=repo, check=True, stdout=subprocess.PIPE, **kwargs).stdout


def run_visible(command, repo):
    console_io.safe_print('> ' + subprocess.list2cmdline([str(x) for x in command]), flush=True)
    subprocess.run(command, cwd=repo, env=console_io.utf8_child_env(), check=True)


def check_smoke_events(output, map_name, seed):
    events = [json.loads(line) for line in output.splitlines() if line.strip()]
    if [event.get('event') for event in events] != ['ready', 'state', 'state', 'finished']:
        raise ValueError('unexpected native JSONL sequence')
    first = events[0]
    if (first.get('schema'), first.get('map'), first.get('seed')) != ('vera20k.play.v1', map_name, seed):
        raise ValueError('native launch identity mismatch')
    observations = [event['observation'] for event in events]
    if observations[1]['tick'] != observations[0]['tick'] or observations[1]['state_hash'] != observations[0]['state_hash']:
        raise ValueError('state request advanced native authority')
    if observations[2]['tick'] != observations[1]['tick'] + 1:
        raise ValueError('tick did not advance exactly once')
    if observations[3]['tick'] != observations[2]['tick'] or observations[3]['state_hash'] != observations[2]['state_hash']:
        raise ValueError('quit unexpectedly advanced authority')


def smoke(binary, repo, retail_dir=None, map_name='Dustbowl.mmx'):
    help_text = run_capture([str(binary), '--help'], repo, text=True, timeout=30)
    if 'vera20k-spatial-server' not in help_text:
        raise ValueError('server help smoke failed')
    invalid = subprocess.run([str(binary), '--opponents', '8'], cwd=repo,
                             env=console_io.utf8_child_env(), capture_output=True,
                             text=True, encoding='utf-8', errors='replace', timeout=30)
    if invalid.returncode == 0 or invalid.stdout.strip() or '--opponents' not in invalid.stderr:
        raise ValueError('server invalid argument smoke failed')
    if retail_dir is not None:
        commands = b'{"cmd":"state"}\n{"cmd":"tick","ticks":1}\n{"cmd":"quit"}\n'
        for mode, storage, cohorts in [('ordinary', 'dense', 'fixed'), ('parallel', 'regional-world', 'observed')]:
            env = child_environment(dict(os.environ), retail_dir, mode, 64, storage=storage, cohorts=cohorts)
            env = console_io.utf8_child_env(env)
            env['RUST_LOG'] = 'info'
            command = [str(binary), '--ra2-dir', str(retail_dir), '--map', map_name, '--seed', '17', '--opponents', '1']
            console_io.safe_print('> ' + subprocess.list2cmdline(command) + f' [mode={mode}, storage={storage}]', flush=True)
            proc = subprocess.run(command, cwd=repo, env=env, input=commands,
                                  capture_output=True, timeout=180)
            console_io.safe_print(proc.stderr.decode('utf-8', errors='replace'), file=sys.stderr, end='')
            proc.check_returncode()
            check_smoke_events(proc.stdout, map_name, 17)
            if mode == 'parallel':
                lines = proc.stderr.decode('utf-8', errors='replace').splitlines()
                if not any('spatial_world_columns_installed' in line and 'mode=parallel' in line
                           and 'actual_rows=true' in line for line in lines):
                    raise ValueError('regional-world native physical installation not observed')
            console_io.safe_print(f'Native retail JSONL ready/state/tick/quit smoke passed ({mode})', flush=True)
    else:
        console_io.safe_print('Retail smoke NOT RUN (pass --retail-dir to exercise native session)', flush=True)


def build(args):
    repo = args.repo.resolve()
    workspace = repo / 'spatial'
    manifest = workspace / 'Cargo.toml'
    lock = workspace / 'Cargo.lock'
    native_lock = repo / 'Cargo.lock'
    target = workspace / 'target'
    disk_space.require_free_space('independent Spatial server build', {
        'server workspace target': target,
        'checkout root': repo,
    })
    common, _ = build_store(repo)
    base_cmd = ['cargo']
    offline = ['--offline'] if args.offline else []
    with build_lock(common / 'cargo.lock', 1800):
        before = native_lock.read_bytes()
        created = not lock.exists()
        if created and not args.bootstrap_lock:
            raise ValueError('Spatial lock absent; first run requires --bootstrap-lock')
        if created:
            lock.write_bytes(before)
        try:
            host = run_capture(['rustc', '-vV'], repo, text=True)
            host = next(line.split(': ',1)[1] for line in host.splitlines() if line.startswith('host: '))
            metadata_args = ['metadata', '--format-version', '1', '--manifest-path', str(manifest),
                             '--filter-platform', host, *offline]
            if created:
                # Cargo, not a hand-maintained dependency graph, writes this lock.
                run_capture(base_cmd + metadata_args, repo)
            seed_check(before, lock.read_bytes())
            resolved = json.loads(run_capture(base_cmd + metadata_args + ['--locked'], repo))
            closure = check_metadata(resolved, workspace)
            console_io.safe_print(f'Resolved {len(closure)} normal/build packages, no forbidden graphical dependencies', flush=True)
            console_io.safe_print('Spatial lock sha256:', hashlib.sha256(lock.read_bytes()).hexdigest(), flush=True)
            if native_lock.read_bytes() != before:
                raise ValueError('native Cargo.lock changed during Spatial resolution')
        except BaseException:
            if created:
                lock.unlink(missing_ok=True)
            raise
        # The lock has now been resolved and checked; preserve it even if a
        # compiler error follows, so the next attempt uses the same graph.
        options = ['--manifest-path', str(manifest), '--locked', '--target-dir', str(target), '--target', host, *offline]
        if not args.skip_tests:
            run_visible(base_cmd + ['test', *options, '-p', ADAPTER, '--lib', 'spatial_adapter_', '--', '--format=pretty'], repo)
            run_visible(base_cmd + ['test', *options, '-p', SERVER, '--bin', SERVER, 'spatial_server_', '--', '--format=pretty'], repo)
        command = base_cmd + ['build', *options, '-p', SERVER, '--bin', SERVER,
                              '--message-format=json-render-diagnostics']
        if args.release:
            command.append('--release')
        try:
            raw = run_capture(command, repo, text=True)
        except subprocess.CalledProcessError as exc:
            # Cargo JSON diagnostics are on stdout, including compiler errors.
            console_io.safe_print(exc.stdout or '', file=sys.stderr)
            raise
        executables = []
        for line in raw.splitlines():
            message = json.loads(line)
            if message.get('reason') == 'compiler-message' and message['message'].get('rendered'):
                console_io.safe_print(message['message']['rendered'], file=sys.stderr, end='')
            if message.get('reason') == 'compiler-artifact' and message.get('target', {}).get('name') == SERVER and message.get('executable'):
                executables.append(Path(message['executable']))
        if len(set(executables)) != 1 or not executables[0].is_file():
            raise ValueError('could not identify built server executable from Cargo output')
        binary = executables[0].resolve()
        if native_lock.read_bytes() != before:
            raise ValueError('native Cargo.lock changed during independent build')
        smoke(binary, repo, args.retail_dir, args.map)
        console_io.safe_print('Spatial server executable:', binary, flush=True)
        console_io.safe_print('Independent workspace build and selected smoke gates passed; not F2 acceptance.', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo', type=Path, default=Path.cwd())
    parser.add_argument('--bootstrap-lock', action='store_true')
    parser.add_argument('--offline', action='store_true')
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--skip-tests', action='store_true')
    parser.add_argument('--retail-dir', type=Path)
    parser.add_argument('--map', default='Dustbowl.mmx')
    args = parser.parse_args()
    if args.retail_dir is not None:
        args.retail_dir = args.retail_dir.resolve()
        if not args.retail_dir.is_dir():
            parser.error('--retail-dir must be an existing directory')
    try:
        build(args)
    except (ValueError, OSError, subprocess.SubprocessError, TimeoutError, KeyError, StopIteration) as exc:
        console_io.safe_print(f'Spatial server build blocked or failed: {exc}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
