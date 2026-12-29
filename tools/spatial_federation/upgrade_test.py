import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from tools.spatial_federation import upgrade


class UpgradeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.repo = self.root / 'repo'
        self.repo.mkdir()
        self.g('init', '-q')
        self.g('config', 'user.name', 'Test')
        self.g('config', 'user.email', 'test@example.invalid')
        # Minimal package graph accepted by the static exporter's dependency checks.
        self.write('Cargo.toml', '[workspace]\nmembers = ["spatial/crates/core", "spatial/crates/upstream-adapter"]\n')
        self.write('spatial/crates/core/Cargo.toml', '[package]\nname = "vera20k-spatial-core"\nversion = "0.1.0"\n')
        self.write('spatial/crates/upstream-adapter/Cargo.toml',
                   '[package]\nname = "vera20k-spatial-upstream-adapter"\nversion = "0.1.0"\n')
        self.write('engine.txt', 'original\n' + 'unchanged\n' * 8 + 'last\n')
        self.base = self.commit('upstream')
        self.write('engine.txt', 'spatial\n' + 'unchanged\n' * 8 + 'last\n')
        self.write('spatial/owned.txt', 'independent\n')
        self.old = self.commit('spatial')
        self.series = self.root / 'series'
        self.series.mkdir()
        manifest = {'upstream_revision': self.base, 'base_tree': self.g('rev-parse', self.base+'^{tree}'),
                    'target_tree': self.g('rev-parse', self.old+'^{tree}'), 'groups': []}
        for name, paths in [('01-spatial-owned.patch', ['spatial']), ('03-build-and-tooling.patch', ['engine.txt'])]:
            data = subprocess.check_output(['git', '-C', str(self.repo), 'diff', '--binary', '--full-index', self.base, self.old, '--', *paths])
            (self.series/name).write_bytes(data)
            manifest['groups'].append({'file': name, 'sha256': upgrade.digest(data)})
        upgrade.save(self.series/'manifest.json', manifest)
        self.g('checkout', '--detach', self.base)

    def g(self, *args):
        return subprocess.check_output(['git', '-C', str(self.repo), *args], stderr=subprocess.PIPE).decode().strip()

    def write(self, name, text):
        p = self.repo/name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding='utf-8')

    def commit(self, message):
        self.g('add', '.')
        self.g('commit', '-qm', message)
        return self.g('rev-parse', 'HEAD')

    def plan(self, new, audit=False, **kwargs):
        if upgrade.SHA.fullmatch(new):
            self.g('update-ref', 'refs/remotes/test/main', new)
        return upgrade.replay(self.repo, self.series, new, self.root/'out', audit=audit,
                              upstream_ref='refs/remotes/test/main', **kwargs)

    def test_clean_three_way_preserves_both_changes_and_dirty_checkout(self):
        self.write('engine.txt', 'original\n' + 'unchanged\n'*8 + 'upstream last\n')
        new = self.commit('new upstream')
        self.write('local.txt', 'not touched')
        before = self.g('status', '--porcelain')
        tree = self.g('write-tree')
        result = self.plan(new, rehearsal=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.assertEqual(result['kind'], 'synthetic-rehearsal')
        self.assertEqual(result['overlap_paths'], ['engine.txt'])
        self.assertEqual(self.g('show', result['candidate_tree']+':engine.txt'), 'spatial\n'+'unchanged\n'*8+'upstream last')
        self.assertEqual(self.g('status', '--porcelain'), before)
        self.assertEqual(self.g('write-tree'), tree)
        self.assertEqual(self.g('rev-parse', 'HEAD'), new)
        with self.assertRaisesRegex(ValueError, 'real-upstream'):
            upgrade.validate(self.repo, self.root/'out/report.json', self.root/'validate.log', None)

    def test_conflict_fails_closed(self):
        self.write('engine.txt', 'upstream replacement\n'+'unchanged\n'*8+'last\n')
        new = self.commit('conflicting upstream')
        result = self.plan(new)
        self.assertEqual(result['status'], 'replay_conflict_or_error')
        self.assertEqual(result['conflict_paths'], ['engine.txt'])
        self.assertFalse((self.root/'out/candidate.patch').exists())
        self.assertEqual(self.g('status', '--porcelain'), '')

    def test_manual_resolution_requires_note_and_reports_dropped_changes(self):
        self.write('engine.txt', 'upstream replacement\n'+'unchanged\n'*8+'last\n')
        self.write('upstream.txt', 'must retain')
        new = self.commit('conflicting upstream')
        self.write('engine.txt', 'reviewed combined value\n'+'unchanged\n'*8+'last\n')
        (self.repo/'upstream.txt').unlink()
        self.g('add', '-A')
        resolved = self.g('write-tree')
        with self.assertRaisesRegex(ValueError, 'review note'):
            self.plan(new, resolved_tree=resolved)
        r = self.plan(new, resolved_tree=resolved, resolution_note='fixture intentionally drops two files')
        self.assertEqual(r['status'], 'candidate_ready_for_review')
        self.assertEqual(r['candidate_tree'], resolved)
        self.assertTrue(r['resolution_requires_review'])
        self.assertEqual(r['nonoverlap_review_paths'], ['spatial/owned.txt', 'upstream.txt'])

    def test_checksum_and_tree_tamper_rejected(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        p = self.series/'01-spatial-owned.patch'
        old = p.read_bytes()
        p.write_bytes(old+b'\n')
        with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
            self.plan(new)
        p.write_bytes(old)
        m = json.loads((self.series/'manifest.json').read_text())
        original_group_sha = m['groups'][0]['sha256']
        m['groups'][0]['sha256'] = '0' * 64
        upgrade.save(self.series/'manifest.json', m)
        with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
            self.plan(new)
        m['groups'][0]['sha256'] = original_group_sha
        m['target_tree'] = m['base_tree']
        upgrade.save(self.series/'manifest.json', m)
        with self.assertRaisesRegex(ValueError, 'does not reproduce'):
            self.plan(new)

    def test_same_revision_and_branch_name_rejected(self):
        with self.assertRaisesRegex(ValueError, 'distinct descendant'):
            self.plan(self.base)
        with self.assertRaisesRegex(ValueError, 'full immutable'):
            self.plan('HEAD')

    def test_new_revision_must_match_fetched_ref(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        with self.assertRaisesRegex(ValueError, 'fetched refs/remotes'):
            upgrade.replay(self.repo, self.series, new, self.root/'out', audit=False)
        self.g('update-ref', 'refs/remotes/test/main', self.base)
        with self.assertRaisesRegex(ValueError, 'match the fetched upstream'):
            upgrade.replay(self.repo, self.series, new, self.root/'out', audit=False,
                           upstream_ref='refs/remotes/test/main')

    def test_audit_false_records_null_output_manifest_digest(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        input_bytes = (self.series/'manifest.json').read_bytes()
        result = self.plan(new)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.assertEqual(result['static_audit'], 'not_run')
        self.assertEqual(result['series_manifest_sha256'], upgrade.digest(input_bytes))
        self.assertEqual(result['input_series_manifest_sha256'], upgrade.digest(input_bytes))
        self.assertIn('output_series_manifest_sha256', result)
        self.assertIsNone(result['output_series_manifest_sha256'])
        self.assertFalse((self.root/'out/upstream-series').exists())
        saved = json.loads((self.root/'out/report.json').read_text(encoding='utf-8'))
        self.assertEqual(saved['series_manifest_sha256'], upgrade.digest(input_bytes))
        self.assertEqual(saved['input_series_manifest_sha256'], upgrade.digest(input_bytes))
        self.assertIsNone(saved['output_series_manifest_sha256'])

    def test_input_and_output_manifests_differ_with_correct_hashes(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        input_path = self.series/'manifest.json'
        input_bytes = input_path.read_bytes()
        result = self.plan(new, audit=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.assertEqual(result['static_audit'], 'passed')
        output_path = self.root/'out/upstream-series/manifest.json'
        output_bytes = output_path.read_bytes()
        self.assertNotEqual(input_bytes, output_bytes)
        input_sha = upgrade.digest(input_bytes)
        output_sha = upgrade.digest(output_bytes)
        self.assertNotEqual(input_sha, output_sha)
        self.assertEqual(result['series_manifest_sha256'], input_sha)
        self.assertEqual(result['input_series_manifest_sha256'], input_sha)
        self.assertEqual(result['output_series_manifest_sha256'], output_sha)
        saved = json.loads((self.root/'out/report.json').read_text(encoding='utf-8'))
        self.assertEqual(saved['series_manifest_sha256'], input_sha)
        self.assertEqual(saved['input_series_manifest_sha256'], input_sha)
        self.assertEqual(saved['output_series_manifest_sha256'], output_sha)
        for manifest_path, manifest_bytes in [(input_path, input_bytes), (output_path, output_bytes)]:
            manifest = json.loads(manifest_bytes)
            self.assertTrue(manifest['groups'])
            for row in manifest['groups']:
                self.assertEqual(upgrade.digest((manifest_path.parent/row['file']).read_bytes()), row['sha256'])
        output_manifest = json.loads(output_bytes)
        self.assertEqual(output_manifest['upstream_revision'], new)
        self.assertEqual(output_manifest['base_tree'], result['new_upstream_tree'])
        self.assertEqual(output_manifest['target_tree'], result['candidate_tree'])

    def test_tampered_output_manifest_and_patch_bytes_rejected(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        result = self.plan(new, audit=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.g('apply', '--index', str(self.root/'out/candidate.patch'))
        report_path = self.root/'out/report.json'
        manifest_path = self.root/'out/upstream-series/manifest.json'
        original = manifest_path.read_bytes()
        manifest_path.write_bytes(original + b'\n')
        with self.assertRaisesRegex(ValueError, 'output series manifest checksum mismatch'):
            upgrade.validate(self.repo, report_path, self.root/'validate.log', None)
        manifest_path.write_bytes(original)
        output_manifest = json.loads(original)
        patch_path = manifest_path.parent/output_manifest['groups'][0]['file']
        patch_bytes = patch_path.read_bytes()
        patch_path.write_bytes(patch_bytes + b'\n')
        with self.assertRaisesRegex(ValueError, 'exported patch checksum mismatch'):
            upgrade.validate(self.repo, report_path, self.root/'validate.log', None)

    def test_self_consistent_tampered_report_and_manifest_rejected(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        result = self.plan(new, audit=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.g('apply', '--index', str(self.root/'out/candidate.patch'))
        report_path = self.root/'out/report.json'
        manifest_path = self.root/'out/upstream-series/manifest.json'
        patch_path = self.root/'out/candidate.patch'
        original_report = report_path.read_bytes()
        original_manifest = manifest_path.read_bytes()
        original_patch = patch_path.read_bytes()
        def save_consistent(report, manifest=None):
            if manifest is not None:
                upgrade.save(manifest_path, manifest)
            report['output_series_manifest_sha256'] = upgrade.digest(manifest_path.read_bytes())
            upgrade.save(report_path, report)
        def validate_rejected(regex):
            with self.assertRaisesRegex(ValueError, regex):
                upgrade.validate(self.repo, report_path, self.root/'validate.log', None)
        # Hashes and manifest identity match, but the exported group list is empty.
        report = json.loads(original_report)
        manifest = json.loads(original_manifest)
        manifest['groups'] = []
        save_consistent(report, manifest)
        self.assertEqual(report['output_series_manifest_sha256'], upgrade.digest(manifest_path.read_bytes()))
        validate_rejected('patch groups')
        # Hashes and manifest identity match, but base_tree/new_upstream_tree is wrong.
        report = json.loads(original_report)
        manifest = json.loads(original_manifest)
        manifest['base_tree'] = report['base_tree']
        report['new_upstream_tree'] = manifest['base_tree']
        save_consistent(report, manifest)
        self.assertEqual(upgrade.verify_exported_series(manifest_path.parent, report['new_revision'],
                         report['new_upstream_tree'], report['candidate_tree']),
                         report['output_series_manifest_sha256'])
        self.assertNotEqual(report['new_upstream_tree'], self.g('rev-parse', 'HEAD^{tree}'))
        validate_rejected('HEAD tree')
        # Hashes and manifest identity match, but target_tree/candidate_tree is wrong.
        report = json.loads(original_report)
        manifest = json.loads(original_manifest)
        manifest['target_tree'] = report['base_tree']
        report['candidate_tree'] = manifest['target_tree']
        save_consistent(report, manifest)
        self.assertEqual(upgrade.verify_exported_series(manifest_path.parent, report['new_revision'],
                         report['new_upstream_tree'], report['candidate_tree']),
                         report['output_series_manifest_sha256'])
        validate_rejected('exported series does not reproduce')
        # Report hash matches a tampered candidate.patch that reproduces a different tree.
        report = json.loads(original_report)
        manifest_path.write_bytes(original_manifest)
        wrong_patch = subprocess.check_output(
            ['git', '-C', str(self.repo), 'diff', '--binary', '--full-index', '--no-renames',
             report['new_revision'], report['base_tree']])
        self.assertNotEqual(wrong_patch, original_patch)
        patch_path.write_bytes(wrong_patch)
        report['candidate_patch_sha256'] = upgrade.digest(wrong_patch)
        save_consistent(report)
        self.assertEqual(report['candidate_patch_sha256'], upgrade.digest(patch_path.read_bytes()))
        validate_rejected('candidate.patch does not reproduce')
        manifest_path.write_bytes(original_manifest)
        patch_path.write_bytes(original_patch)
        report_path.write_bytes(original_report)

    def test_wrong_manifest_upstream_pin_rejected(self):
        self.write('pin.txt', 'wrong pin target\n')
        pinned = self.commit('wrong pin')
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        manifest_path = self.series/'manifest.json'
        manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
        manifest['upstream_revision'] = pinned
        upgrade.save(manifest_path, manifest)
        with self.assertRaisesRegex(ValueError, 'manifest base/target identity invalid'):
            self.plan(new)
        manifest['base_tree'] = self.g('rev-parse', pinned + '^{tree}')
        upgrade.save(manifest_path, manifest)
        with self.assertRaisesRegex(ValueError, 'does not reproduce'):
            self.plan(new)

    def test_synthetic_rehearsal_rejected_even_with_passing_audit(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        result = upgrade.replay(self.repo, self.series, new, self.root/'out',
                                rehearsal=True, audit=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.assertEqual(result['static_audit'], 'passed')
        self.assertEqual(result['kind'], 'synthetic-rehearsal')
        self.assertFalse(result['upstream_ref_verified_locally'])
        self.assertEqual(result['output_series_manifest_sha256'],
                         upgrade.digest((self.root/'out/upstream-series/manifest.json').read_bytes()))
        with self.assertRaisesRegex(ValueError, 'real-upstream'):
            upgrade.validate(self.repo, self.root/'out/report.json', self.root/'validate.log', None)

    def test_validation_checks_identity_and_requires_retail(self):
        self.write('other.txt', 'upstream')
        new = self.commit('new upstream')
        result = self.plan(new, audit=True)
        self.assertEqual(result['status'], 'candidate_ready_for_review')
        self.assertEqual(result['static_audit'], 'passed')
        path = self.root/'out/report.json'
        log = self.root/'validate.log'
        with self.assertRaisesRegex(ValueError, 'stage only'):
            upgrade.validate(self.repo, path, log, None)
        self.g('apply', '--index', str(self.root/'out/candidate.patch'))
        def mocked_run(command, cwd):
            log.write_text('unit-test simulated verifier output')
            self.write('spatial/Cargo.lock', 'unit-test fake lock')
            return subprocess.CompletedProcess(command, 0)
        # Mock only the verifier, not Git identity checks.
        actual = subprocess.run
        verifier_envs = []
        def dispatch(command, *args, **kw):
            if command[0] != 'git':
                verifier_envs.append(kw.get('env'))
                return mocked_run(command, kw['cwd'])
            return actual(command, *args, **kw)
        with patch('tools.spatial_federation.upgrade.subprocess.run', side_effect=dispatch):
            self.assertEqual(upgrade.validate(self.repo, path, log, None), 1)
        evidence = json.loads((self.root/'validate.log.json').read_text())
        self.assertEqual(evidence['status'], 'partial_gates_passed_no_retail')
        self.assertTrue(evidence['tree_unchanged'])
        self.assertFalse(evidence['retail_requested'])
        self.assertTrue(evidence['server_lock_sha256'])
        self.assertTrue(evidence['log_sha256'])
        self.assertEqual(len(verifier_envs), 1)
        self.assertEqual(verifier_envs[0]['PYTHONUTF8'], '1')
        self.assertEqual(verifier_envs[0]['PYTHONIOENCODING'], 'utf-8')
