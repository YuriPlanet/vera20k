"""Export a reproducible, non-overlapping upstream patch series from immutable Git trees.

This is a migration/debt ledger, NOT a claim that the existing patch set is minimal.
It never stages the user's worktree or contacts upstream. All three layers are needed.
"""
import argparse
import hashlib
import json
from pathlib import Path
from tools.spatial_federation.upstream_audit import UPSTREAM, closure, git, inventory, local_graph, tree

GROUPS = ('01-spatial-owned', '02-engine-integration', '03-build-and-tooling')


def group(path):
    if path.startswith(('spatial/', 'docs/en/spatial-federation/', 'tools/spatial_federation/')):
        return GROUPS[0]
    if path.startswith('src/'):
        return GROUPS[1]
    return GROUPS[2]


POLICY = {
    'native-execution': ('Native rule execution seam; preserve ordered callbacks and actual state writes.', 'Replace only with a tested upstream execution/transaction interface; never copy gameplay.', 'P1-J native runtime gates; cross-region consistency and retail'),
    'storage-navigation': ('Native storage/access or navigation seam; preserve canonical order and save format.', 'Replace with an upstream generic storage/access interface and remove the native-specific patch.', 'world/map/pathfinding/bridge/util parity'),
    'client-adapter': ('Native client attachment or presentation integration.', 'Use an upstream simulation-host/projection interface; keep Classic and lockstep unchanged.', 'native attachment, Classic/lockstep and end-to-end'),
    'server-adapter': ('Existing headless session/command integration.', 'Reuse an upstream headless API through the external adapter.', 'play-cli and adapter native stream'),
    'native-tests': ('Regression evidence for native semantics.', 'Move to external fixture/API tests when no private native access is required; never drop coverage.', 'matching original native gate'),
    'scheduler-contract': ('Engine-side injection of native workers or ownership observation.', 'Upstream generic worker/ownership seam; core algorithms remain independent.', 'standalone core plus native cohort/ownership gates'),
    'build': ('Local Cargo graph/lock integration.', 'Separate server workspace and pin resolved upstream dependencies.', 'locked Cargo check, dependency graph, clean server build'),
    'tooling': ('Verification or architecture guard.', 'Upstream compatible generic guard or external tooling; preserve checks.', 'Python tooling and dependency checks'),
}


def export(repo, base_revision, target_revision, out):
    base, target = tree(repo, base_revision), tree(repo, target_revision)
    rows = inventory(repo, base, target)
    graph = local_graph(repo, target)
    if graph['unresolved_local_paths']:
        raise ValueError('unresolved local path dependencies')
    adapter = 'vera20k-spatial-upstream-adapter'
    core = 'vera20k-spatial-core'
    closure_core = closure(graph, core, include_dev=True)
    closure_adapter = closure(graph, adapter)
    forbidden = {'vera20k', 'vera20k-render', 'vera20k-ui', 'vera20k-audio', 'vera20k-core'}
    server = 'vera20k-spatial-server'
    reverse_adapter = [e for e in graph['edges'] if e['to'] == adapter and e['from'] != server]
    closure_server = closure(graph, server) if server in graph['packages'].values() else None
    if closure_server is not None:
        from tools.spatial_federation.build_server import forbidden as forbidden_name
        direct = {e['to'] for e in graph['edges'] if e['from'] == server and e['kind'] != 'dev-dependencies'}
        if direct != {adapter} or any(forbidden_name(name) for name in closure_server) or any(e['to'] == server for e in graph['edges']):
            raise ValueError('spatial server dependency boundary violated')
    if closure_core != [core] or forbidden.intersection(closure_adapter) or reverse_adapter:
        raise ValueError('spatial dependency boundary violated')
    out.mkdir(parents=True, exist_ok=True)
    groups = []
    for key in GROUPS:
        selected = [row for row in rows if group(row['path']) == key]
        if not selected:
            continue
        paths = [row['path'] for row in selected]
        patch = git(repo, 'diff', '--binary', '--full-index', '--no-renames', base, target, '--', *paths)
        name = key + '.patch'
        (out / name).write_bytes(patch)
        for row in selected:
            reason, exit_condition, gate = POLICY.get(row['category'], (
                'Independent project material or existing unclassified change; review before removal.',
                'Keep independent project material outside upstream; assess unclassified changes individually.',
                'corresponding focused regression'))
            row.update({'group': key, 'rationale': reason, 'exit_condition': exit_condition, 'gate': gate})
        groups.append({'file': name, 'sha256': hashlib.sha256(patch).hexdigest(), 'paths': len(paths),
                       'existing_upstream_paths': sum(row['status'] != 'A' for row in selected)})
    manifest = {'upstream_revision': base_revision, 'base_tree': base, 'target_tree': target,
                'groups': groups, 'files': rows, 'core_static_closure': closure_core,
                'adapter_static_closure': closure_adapter, 'server_static_closure': closure_server,
                'limitations': ['All groups together reproduce the target; no group is a standalone engine.',
                    'Path-level policies are triage, not proof of individual hunk necessity.',
                    'The full patch inventory remains migration debt, not a minimal patch set.',
                    'No Cargo feature resolution or actual upgrade test.']}
    (out / 'manifest.json').write_text(json.dumps(manifest, indent=2, ensure_ascii=False)+'\n', encoding='utf-8')
    return manifest


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--repo', type=Path, default=Path.cwd())
    ap.add_argument('--base', default=UPSTREAM)
    ap.add_argument('--target', required=True)
    ap.add_argument('--out', required=True, type=Path)
    args = ap.parse_args()
    report = export(args.repo, args.base, args.target, args.out)
    print(f"{len(report['files'])} paths, {len(report['groups'])} groups, target {report['target_tree']}")


if __name__ == '__main__':
    main()
