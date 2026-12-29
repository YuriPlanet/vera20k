"""Read-only, reproducible tree-to-tree inventory (Python 3.11+, no Cargo).
Static local dependency graph is an upper bound, not Cargo feature resolution.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import posixpath
import subprocess
import tomllib

UPSTREAM = 'f6e98531778c01784956454277a903eb20a7a837'
P1J = '0887426b818898c48576b3031b9849cbaf707c38'


def category(path):
    if path.startswith('spatial/'):
        return 'independent-spatial'
    if path.startswith('docs/'):
        return 'documentation'
    if path.startswith('tools/') or 'architecture_guards' in path:
        return 'tooling'
    if path.endswith(('Cargo.toml', 'Cargo.lock')):
        return 'build'
    if path.startswith('src/app/'):
        return 'client-adapter'
    if path.startswith('src/play_cli/'):
        return 'server-adapter'
    if path.endswith('_tests.rs') or path.endswith('/tests.rs') or 'fixture' in path:
        return 'native-tests'
    if path == 'src/sim/regional_cohorts.rs' or path.endswith('/spatial_contract.rs'):
        return 'scheduler-contract'
    if path.startswith(('src/map/', 'src/util/', 'src/sim/entity_store', 'src/sim/pathfinding/', 'src/sim/projectile/regional')) or path in {'src/sim/cell_map.rs', 'src/sim/cell_rect.rs', 'src/sim/overlay_grid.rs', 'src/sim/occupancy.rs'}:
        return 'storage-navigation'
    if path.startswith('src/sim/'):
        return 'native-execution'
    return 'review-needed'


def git(repo, *args):
    return subprocess.check_output(['git', '-C', str(repo), *args])


def tree(repo, revision):
    return git(repo, 'rev-parse', '--verify', revision + '^{tree}').decode().strip()


def inventory(repo, base, target):
    old = set(git(repo, 'ls-tree', '-r', '--name-only', '-z', base).decode().split('\0'))
    new = set(git(repo, 'ls-tree', '-r', '--name-only', '-z', target).decode().split('\0'))
    rows = []
    for record in git(repo, 'diff', '--no-renames', '--numstat', '-z', base, target, '--').decode().split('\0'):
        if not record:
            continue
        added, removed, path = record.split('\t', 2)
        rows.append({'path': path, 'status': 'A' if path not in old else 'D' if path not in new else 'M',
                     'added': int(added) if added != '-' else None, 'removed': int(removed) if removed != '-' else None,
                     'category': category(path)})
    return rows


def local_graph(repo, revision):
    def read(path):
        return tomllib.loads(git(repo, 'show', revision + ':' + path).decode())
    root = read('Cargo.toml')
    ws = root['workspace']
    paths = {'Cargo.toml'} if 'package' in root else set()
    manifest_workspaces = {'Cargo.toml': ('', ws)}
    def add_members(workspace, prefix):
        for member in workspace['members']:
            if any(ch in member for ch in '*?['):
                raise ValueError('unsupported workspace glob: ' + member)
            path = posixpath.normpath(posixpath.join(prefix, member, 'Cargo.toml'))
            if path in manifest_workspaces:
                raise ValueError('duplicate workspace membership: ' + path)
            paths.add(path)
            manifest_workspaces[path] = (prefix, workspace)
    add_members(ws, '')
    workspace_paths = set(paths)
    # Explicit independent Spatial workspaces, not arbitrary repository manifests.
    for member in ws.get('exclude', []):
        if member == 'spatial/crates/core':
            path = member + '/Cargo.toml'
            paths.add(path)
            manifest_workspaces[path] = (member, read(path).get('workspace', {}))
        elif member == 'spatial':
            spatial_ws = read('spatial/Cargo.toml')['workspace']
            add_members(spatial_ws, 'spatial')
    manifests = {p: read(p) for p in sorted(paths)}
    packages = {p: d['package']['name'] for p, d in manifests.items()}
    edges = []
    external_paths = []
    for path, data in manifests.items():
        for condition, sections in [('', data), *data.get('target', {}).items()]:
            for kind in ('dependencies', 'build-dependencies', 'dev-dependencies'):
                for alias, spec in sections.get(kind, {}).items():
                    if not isinstance(spec, dict):
                        continue
                    source_dir = posixpath.dirname(path)
                    if spec.get('workspace'):
                        workspace_dir, owner_ws = manifest_workspaces[path]
                        inherited = owner_ws.get('dependencies', {}).get(alias, {})
                        if not isinstance(inherited, dict):
                            continue
                        spec = {**inherited, **spec}
                        source_dir = workspace_dir
                    if 'path' not in spec:
                        continue
                    dest = posixpath.normpath(posixpath.join(source_dir, spec['path'], 'Cargo.toml'))
                    row = {'from': packages[path], 'alias': alias, 'to': packages.get(dest, dest), 'kind': kind, 'target': condition,
                           'optional': bool(spec.get('optional')), 'manifest': dest}
                    (edges if dest in packages else external_paths).append(row)
    return {'packages': packages, 'edges': edges, 'unresolved_local_paths': external_paths, **({'standalone_packages': sorted(packages[p] for p in paths - workspace_paths)} if paths - workspace_paths else {})}


def closure(graph, root, include_dev=False):
    if root not in graph['packages'].values():
        raise ValueError('unknown package: ' + root)
    seen = {root}
    while True:
        expanded = seen | {e['to'] for e in graph['edges'] if e['from'] in seen and (include_dev or e['kind'] != 'dev-dependencies')}
        if expanded == seen:
            return sorted(seen)
        seen = expanded


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--repo', type=Path, default=Path.cwd())
    ap.add_argument('--base', default=UPSTREAM)
    ap.add_argument('--target', default=P1J)
    ap.add_argument('--out', type=Path, required=True)
    args = ap.parse_args()
    base, target = tree(args.repo, args.base), tree(args.repo, args.target)
    rows = inventory(args.repo, base, target)
    graph = local_graph(args.repo, target)
    report = {'base_tree': base, 'target_tree': target, 'status_counts': dict(Counter(r['status'] for r in rows)),
              'category_counts': dict(Counter(r['category'] for r in rows)), 'files': rows, 'graph': graph,
              'play_cli_static_closure': closure(graph, 'vera20k-play-cli'),
              'limitations': ['Path classification is triage, not proof of an API seam.', 'All target and optional local normal/build edges included; no Cargo feature or external dependency resolution.', 'No live remote or upgrade test.']}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')
    print(f"{len(rows)} changed paths; {len(graph['packages'])} local packages; {len(graph['edges'])} local dependency edges; {len(graph['unresolved_local_paths'])} unresolved local paths")


if __name__ == '__main__':
    main()
