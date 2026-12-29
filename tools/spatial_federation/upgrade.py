"""Replay a pinned Spatial patch series on a newer upstream without editing a checkout.

Planning writes Git objects (not refs) and an external report. A clean replay is
not semantic acceptance. Validation is explicit, in a separate candidate checkout.
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from tools.spatial_federation import patchset
from tools.spatial_federation import console_io
from tools.spatial_federation.upstream_audit import inventory

SHA = re.compile(r'[0-9a-f]{40}')
SHA256 = re.compile(r'[0-9a-f]{64}')


def git(repo, *args, env=None, data=None, check=True):
    return subprocess.run(['git', '-C', str(repo), *args], input=data,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          env=env, check=check)


def oid(repo, value, kind):
    if not isinstance(value, str) or not SHA.fullmatch(value):
        raise ValueError('require full immutable Git SHA: ' + repr(value))
    return git(repo, 'rev-parse', '--verify', value + '^{' + kind + '}').stdout.decode().strip()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def save(path, report):
    path.write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')


def load_exported_series(series, new, new_tree, candidate_tree):
    """Verify exported patch files and identity; return digest, manifest and patch bytes."""
    manifest_path = series / 'manifest.json'
    manifest_bytes = manifest_path.read_bytes()
    manifest = json.loads(manifest_bytes)
    if (manifest.get('upstream_revision') != new
            or manifest.get('base_tree') != new_tree
            or manifest.get('target_tree') != candidate_tree):
        raise ValueError('exported series manifest identity mismatch')
    groups = manifest.get('groups')
    if not isinstance(groups, list) or not groups:
        raise ValueError('exported series patch groups missing or empty')
    allowed = [key + '.patch' for key in patchset.GROUPS]
    names = [row['file'] for row in groups]
    if names != [name for name in allowed if name in names]:
        raise ValueError('unexpected or duplicate exported patch group')
    patches = []
    for row in groups:
        data = (series / row['file']).read_bytes()
        if digest(data) != row['sha256']:
            raise ValueError('exported patch checksum mismatch: ' + row['file'])
        patches.append(data)
    return digest(manifest_bytes), manifest, patches


def verify_exported_series(series, new, new_tree, candidate_tree):
    """Verify exported patch files and identity; return the manifest byte digest."""
    return load_exported_series(series, new, new_tree, candidate_tree)[0]


def replay_patch_series(repo, base, patches):
    """Replay patches on an isolated temporary index and return the resulting tree."""
    with tempfile.TemporaryDirectory(prefix='spatial-upgrade-verify-') as temp:
        env = dict(os.environ, GIT_INDEX_FILE=str(Path(temp) / 'index'))
        git(repo, 'read-tree', base, env=env)
        for data in patches:
            applied = git(repo, 'apply', '--cached', '--whitespace=nowarn', '-',
                          env=env, data=data, check=False)
            if applied.returncode:
                raise ValueError('series patch application failed during validation')
        return git(repo, 'write-tree', env=env).stdout.decode().strip()


def replay(repo, series, new, out, rehearsal=False, audit=True, resolved_tree=None, resolution_note=None, upstream_ref=None):
    repo, series, out = map(Path.resolve, (repo, series, out))
    if out.exists():
        raise ValueError('output directory must not exist')
    if out.is_relative_to(repo):
        raise ValueError('output directory must be outside source checkout')
    manifest_path = series / 'manifest.json'
    manifest_bytes = manifest_path.read_bytes()
    manifest_sha256 = digest(manifest_bytes)
    manifest = json.loads(manifest_bytes)
    base = oid(repo, manifest['upstream_revision'], 'commit')
    new = oid(repo, new, 'commit')
    if base == new or git(repo, 'merge-base', '--is-ancestor', base, new, check=False).returncode:
        raise ValueError('new revision must be a distinct descendant of pinned upstream; fetch missing history if shallow')
    if not rehearsal:
        if (not upstream_ref or not upstream_ref.startswith('refs/remotes/')
                or git(repo, 'check-ref-format', upstream_ref, check=False).returncode):
            raise ValueError('real upgrade planning requires a fetched refs/remotes/... upstream ref')
        tip = git(repo, 'rev-parse', '--verify', upstream_ref + '^{commit}').stdout.decode().strip()
        if tip != new:
            raise ValueError('new revision must match the fetched upstream ref exactly')
    base_tree = oid(repo, base, 'tree')
    if oid(repo, new, 'tree') == base_tree:
        raise ValueError('new upstream has identical source tree; not a meaningful upgrade')
    if bool(resolved_tree) != bool(resolution_note and resolution_note.strip()):
        raise ValueError('manual resolution requires both a tree SHA and a nonempty review note')
    if resolved_tree and oid(repo, resolved_tree, 'tree') != resolved_tree:
        raise ValueError('manual resolution must name an exact tree object')
    if base_tree != manifest['base_tree'] or not SHA.fullmatch(manifest['target_tree']):
        raise ValueError('manifest base/target identity invalid')
    # Never accept a path from a manifest as an arbitrary file name.
    groups = manifest['groups']
    names = [row['file'] for row in groups]
    allowed = [key + '.patch' for key in patchset.GROUPS]
    if not names or names != [name for name in allowed if name in names]:
        raise ValueError('unexpected or duplicate patch group')
    patches = []
    for row in groups:
        data = (series / row['file']).read_bytes()
        if digest(data) != row['sha256']:
            raise ValueError('patch checksum mismatch: ' + row['file'])
        patches.append(data)
    # Git handles binary patches and original blob identities; no fuzzy shell patches.
    with tempfile.TemporaryDirectory(prefix='spatial-upgrade-index-') as temp:
        env = dict(os.environ, GIT_INDEX_FILE=str(Path(temp) / 'index'))
        git(repo, 'read-tree', base_tree, env=env)
        for data in patches:
            git(repo, 'apply', '--cached', '--whitespace=nowarn', '-', env=env, data=data)
        reconstructed = git(repo, 'write-tree', env=env).stdout.decode().strip()
        if reconstructed != manifest['target_tree']:
            raise ValueError('series does not reproduce pinned Spatial target tree')
        # Refuse obvious accidental use of a Spatial feature branch as upstream.
        if git(repo, 'cat-file', '-e', new + ':spatial/Cargo.toml', check=False).returncode == 0:
            raise ValueError('new upstream already contains Spatial workspace; supply clean upstream revision')
        changed = inventory(repo, base_tree, new)
        ours = inventory(repo, base_tree, reconstructed)
        overlap = sorted({row['path'] for row in changed} & {row['path'] for row in ours})
        out.mkdir(parents=True)
        report = {'schema': 1, 'kind': 'synthetic-rehearsal' if rehearsal else 'upstream-candidate',
                  'base_revision': base, 'base_tree': base_tree, 'old_spatial_tree': reconstructed,
                  'new_revision': new, 'new_upstream_tree': oid(repo, new, 'tree'),
                  'upstream_ref': upstream_ref, 'upstream_ref_verified_locally': not rehearsal,
                  'series_manifest_sha256': manifest_sha256,
                  'input_series_manifest_sha256': manifest_sha256,
                  'output_series_manifest_sha256': None,
                  'upstream_changed_paths': len(changed), 'overlap_paths': overlap,
                  'old_patch_paths': len(ours), 'old_existing_paths': sum(row['status'] != 'A' for row in ours),
                  'overlap_categories': dict(Counter(row['category'] for row in ours if row['path'] in overlap)),
                  'upstream_changes': changed, 'status': 'replay_pending',
                  'native_acceptance': 'not_run', 'manual_semantic_review_required': True}
        git(repo, 'read-tree', new, env=env)
        diff = git(repo, 'diff', '--binary', '--full-index', '--no-renames', base_tree, reconstructed).stdout
        applied = git(repo, 'apply', '--cached', '--3way', '--whitespace=nowarn', '-', env=env, data=diff, check=False)
        (out / 'replay.log').write_bytes(applied.stdout + applied.stderr)
        report['replay_exit'] = applied.returncode
        unmerged = git(repo, 'ls-files', '-u', '-z', env=env).stdout
        report['conflict_paths'] = sorted({line.split(b'\t', 1)[1].decode('utf-8', errors='replace')
                                           for line in unmerged.split(b'\0') if line})
        if applied.returncode or unmerged:
            report['status'] = 'replay_conflict_or_error'
            if not resolved_tree:
                save(out / 'report.json', report)
                return report
            candidate = resolved_tree
            report['manual_resolution_note'] = resolution_note
            report['resolution_requires_review'] = True
            # Surface every divergence outside overlap, including missing changes.
            # No silent assumption that a hand-resolved tree retained both sides.
            from_upstream = {row['path'] for row in inventory(repo, new, candidate)}
            from_spatial = {row['path'] for row in inventory(repo, reconstructed, candidate)}
            only_upstream = {row['path'] for row in changed} - set(overlap)
            only_spatial = {row['path'] for row in ours} - set(overlap)
            report['nonoverlap_review_paths'] = sorted((from_upstream - only_spatial - set(overlap))
                | (from_spatial - only_upstream - set(overlap))
                | (only_spatial - from_upstream) | (only_upstream - from_spatial))
        else:
            if resolved_tree:
                raise ValueError('manual resolution is only permitted for a failed automatic replay')
            candidate = git(repo, 'write-tree', env=env).stdout.decode().strip()
        report['candidate_tree'] = candidate
        remaining = inventory(repo, new, candidate)
        report['remaining_patch_paths'] = len(remaining)
        report['remaining_existing_paths'] = sum(row['status'] != 'A' for row in remaining)
        report['remaining_categories'] = dict(Counter(row['category'] for row in remaining))
        rebased = git(repo, 'diff', '--binary', '--full-index', '--no-renames', new, candidate).stdout
        git(repo, 'read-tree', new, env=env)
        if rebased:
            git(repo, 'apply', '--cached', '--whitespace=nowarn', '-', env=env, data=rebased)
        if git(repo, 'write-tree', env=env).stdout.decode().strip() != candidate:
            raise ValueError('rebased patch reproduction mismatch')
        (out / 'candidate.patch').write_bytes(rebased)
        report['candidate_patch_sha256'] = digest(rebased)
        try:
            if audit:
                exported = out / 'upstream-series'
                patchset.export(repo, new, candidate, exported)
                # Raw-byte hash of the actually exported manifest; null when
                # static audit is skipped or fails.
                report['output_series_manifest_sha256'] = verify_exported_series(
                    exported, new, report['new_upstream_tree'], candidate)
            report['static_audit'] = 'passed' if audit else 'not_run'
            report['status'] = 'candidate_ready_for_review'
        except (ValueError, KeyError, OSError, subprocess.SubprocessError) as exc:
            report['static_audit'] = 'failed'
            report['output_series_manifest_sha256'] = None
            report['audit_error'] = str(exc)
            report['status'] = 'static_audit_failed'
        save(out / 'report.json', report)
        return report


def validate(repo, report_path, log, retail_dir):
    repo, log = repo.resolve(), log.resolve()
    report_path = Path(report_path).resolve()
    report = json.loads(report_path.read_text(encoding='utf-8'))
    if (report['status'] != 'candidate_ready_for_review' or report['kind'] != 'upstream-candidate'
            or report['static_audit'] != 'passed' or not report.get('upstream_ref_verified_locally')):
        raise ValueError('only a reviewed real-upstream candidate with passing static audit may validate')
    input_sha256 = report.get('input_series_manifest_sha256')
    output_sha256 = report.get('output_series_manifest_sha256')
    if (report.get('series_manifest_sha256') != input_sha256
            or not isinstance(input_sha256, str) or not SHA256.fullmatch(input_sha256)
            or not isinstance(output_sha256, str) or not SHA256.fullmatch(output_sha256)):
        raise ValueError('report series manifest hashes missing or invalid')
    exported = report_path.parent / 'upstream-series'
    if not (exported / 'manifest.json').is_file():
        raise ValueError('exported upstream series manifest missing')
    actual_output_sha256, _, exported_patches = load_exported_series(
        exported, report['new_revision'], report['new_upstream_tree'], report['candidate_tree'])
    if actual_output_sha256 != output_sha256:
        raise ValueError('output series manifest checksum mismatch')
    candidate_patch_sha256 = report.get('candidate_patch_sha256')
    if not isinstance(candidate_patch_sha256, str) or not SHA256.fullmatch(candidate_patch_sha256):
        raise ValueError('report candidate patch hash missing or invalid')
    candidate_patch_path = report_path.parent / 'candidate.patch'
    if not candidate_patch_path.is_file():
        raise ValueError('candidate patch missing')
    candidate_patch = candidate_patch_path.read_bytes()
    if digest(candidate_patch) != candidate_patch_sha256:
        raise ValueError('candidate patch checksum mismatch')
    if log.exists() or log.with_suffix(log.suffix + '.json').exists() or log.is_relative_to(repo):
        raise ValueError('use a fresh log outside candidate checkout')
    if git(repo, 'symbolic-ref', '-q', 'HEAD', check=False).returncode != 1:
        raise ValueError('validate only in a detached candidate worktree, not a development or main branch')
    if git(repo, 'rev-parse', 'HEAD').stdout.decode().strip() != report['new_revision']:
        raise ValueError('candidate checkout must be at the exact new upstream revision')
    new_tree = report.get('new_upstream_tree')
    if not isinstance(new_tree, str) or not SHA.fullmatch(new_tree):
        raise ValueError('report new upstream tree missing or invalid')
    if git(repo, 'rev-parse', 'HEAD^{tree}').stdout.decode().strip() != new_tree:
        raise ValueError('candidate checkout HEAD tree does not match report new_upstream_tree')
    if replay_patch_series(repo, report['new_revision'], exported_patches) != report['candidate_tree']:
        raise ValueError('exported series does not reproduce candidate tree')
    if replay_patch_series(repo, report['new_revision'], [candidate_patch]) != report['candidate_tree']:
        raise ValueError('candidate.patch does not reproduce candidate tree')
    def exact_tree(allow_generated_lock=False):
        untracked = set(git(repo, 'ls-files', '--others', '--exclude-standard', '-z').stdout.split(b'\0')) - {b''}
        if allow_generated_lock:
            untracked -= {b'spatial/Cargo.lock'}
        return (git(repo, 'write-tree').stdout.decode().strip() == report['candidate_tree']
                and git(repo, 'diff', '--quiet', check=False).returncode == 0
                and not untracked)
    if not exact_tree():
        raise ValueError('stage only candidate.patch in a fresh checkout; no additional tracked/untracked changes')
    retail = retail_dir.resolve() if retail_dir else None
    if retail is not None and not retail.is_dir():
        raise ValueError('retail directory does not exist')
    log.parent.mkdir(parents=True, exist_ok=True)
    command = [sys.executable, '-m', 'tools.spatial_federation.verify', '--repo', str(repo), '--log', str(log)]
    if retail:
        command += ['--retail-dir', str(retail)]
    # The operator explicitly invokes this only after reviewing upstream source.
    proc = subprocess.run(command, cwd=repo, env=console_io.utf8_child_env())
    lock = repo / 'spatial/Cargo.lock'
    evidence = {'new_revision': report['new_revision'], 'candidate_tree': report['candidate_tree'],
                'verifier_exit': proc.returncode, 'retail_requested': bool(retail),
                'tree_unchanged': exact_tree(allow_generated_lock=True), 'log_sha256': digest(log.read_bytes()) if log.is_file() else None,
                'server_lock_sha256': digest(lock.read_bytes()) if lock.is_file() else None,
                'status': 'blocked_or_failed', 'manual_semantic_review_required': True}
    if (proc.returncode == 0 and evidence['tree_unchanged'] and evidence['log_sha256']
            and evidence['server_lock_sha256']):
        evidence['status'] = 'gates_passed_pending_review' if retail else 'partial_gates_passed_no_retail'
    save(log.with_suffix(log.suffix + '.json'), evidence)
    return 0 if evidence['status'] == 'gates_passed_pending_review' else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest='command', required=True)
    plan = subs.add_parser('plan')
    plan.add_argument('--repo', type=Path, default=Path.cwd())
    plan.add_argument('--series', required=True, type=Path)
    plan.add_argument('--new', required=True)
    plan.add_argument('--upstream-ref', help='Fetched remote-tracking ref, required except for synthetic rehearsals')
    plan.add_argument('--out', required=True, type=Path)
    plan.add_argument('--resolved-tree', help='Manually reviewed resolution tree after an earlier replay conflict')
    plan.add_argument('--resolution-note', help='Explain manual conflict resolutions; mandatory with --resolved-tree')
    plan.add_argument('--rehearsal', action='store_true', help='Label synthetic revision; cannot pass native upgrade acceptance')
    check = subs.add_parser('validate')
    check.add_argument('--repo', type=Path, required=True)
    check.add_argument('--report', type=Path, required=True)
    check.add_argument('--log', type=Path, required=True)
    check.add_argument('--retail-dir', type=Path)
    args = parser.parse_args()
    try:
        if args.command == 'validate':
            return validate(args.repo, args.report, args.log, args.retail_dir)
        result = replay(args.repo, args.series, args.new, args.out, args.rehearsal,
                        resolved_tree=args.resolved_tree, resolution_note=args.resolution_note, upstream_ref=args.upstream_ref)
        console_io.safe_print(result['status'], '| overlapping paths:', len(result['overlap_paths']))
        return 0 if result['status'] == 'candidate_ready_for_review' else 1
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as exc:
        console_io.safe_print('Upgrade blocked or failed:', exc, file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
