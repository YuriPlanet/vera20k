"""Install in an isolated Git repository. Exercise real hooks with worker startup locked."""
import ast
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from tools import cargo_run, share_worktree_assets, storage_hooks


@unittest.skipUnless(sys.platform == 'darwin', 'macOS only')
class Hooks(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve() / 'main'
        env = patch.dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        env.start()
        self.addCleanup(env.stop)
        self.root.mkdir()
        self.git = ['git', '-C', self.root, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid']
        subprocess.run([*self.git, 'init', '-q'], check=True)
        self.folder = self.root / '.git/vera20k-storage'
        self.hooks = self.root / '.git/hooks'
        self.hooks.mkdir(exist_ok=True)

    def test_existing_hook_survives(self):
        existing = self.hooks / 'post-commit'
        existing.write_text('# custom')
        with self.assertRaises(ValueError):
            storage_hooks.configure(self.root)
        self.assertEqual(existing.read_text(), '# custom')
        self.assertFalse((self.hooks / 'post-checkout').exists())

    def test_uninstall_after_hooks_path_changes_preserves_the_new_hooks(self):
        custom = self.root / 'custom'
        custom.mkdir()
        hook = custom / 'post-commit'
        hook.write_text('# custom')
        with cargo_run.file_lock(self.folder / 'worker.lock', time.monotonic() + 1):
            storage_hooks.configure(self.root)
            subprocess.run([*self.git, 'config', 'core.hooksPath', str(custom)], check=True)
            storage_hooks.configure(self.root, remove=True)
            self.assertFalse((self.folder / 'enabled').exists())
            self.assertFalse(any((self.hooks / name).exists() for name in storage_hooks.HOOKS))
            self.assertEqual(hook.read_text(), '# custom')
            with self.assertRaisesRegex(ValueError, 'custom Git hooks path'):
                storage_hooks.configure(self.root)

    def test_initial_checkout_shares_without_running_branch_code(self):
        data = self.root / 'tools/data.json'
        data.parent.mkdir()
        data.write_bytes(b'a' * 70000)
        data.with_name('__init__.py').write_text('raise RuntimeError("untrusted")')
        subprocess.run([*self.git, 'add', '.'], check=True)
        subprocess.run([*self.git, 'commit', '-qm', 'seed'], check=True)
        linked = self.root.with_name('linked')
        with cargo_run.file_lock(self.folder / 'worker.lock', time.monotonic() + 1):
            storage_hooks.configure(self.root)
            subprocess.run([*self.git, 'worktree', 'add', '-q', '--detach', linked], check=True)
            copy = linked / 'tools/data.json'
            self.assertEqual(share_worktree_assets._clone_id(data), share_worktree_assets._clone_id(copy))
            copy.unlink()
            copy.write_bytes(data.read_bytes())
            before = copy.stat().st_ino
            subprocess.run([self.hooks / 'post-checkout', 'a' * 40, 'b' * 40, '1'], cwd=linked, check=True)
            self.assertEqual(before, copy.stat().st_ino)
            user_edit = self.hooks / 'post-commit'
            original = user_edit.read_bytes()
            user_edit.write_bytes(original + b'# edited')
            with self.assertRaises(ValueError):
                storage_hooks.configure(self.root, remove=True)
            user_edit.write_bytes(original)
            storage_hooks.configure(self.root, remove=True)
            self.assertFalse((self.folder / 'enabled').exists())
            self.assertFalse(any((self.hooks / name).exists() for name in storage_hooks.HOOKS))


class WorkerScheduling(unittest.TestCase):
    def test_the_worker_copy_holds_every_module_a_sweep_imports(self):
        # cargo_run and _cargo_queue also import modules that only a build needs.
        for name in set(storage_hooks.MODULES) - {'cargo_run', '_cargo_queue'}:
            source = Path(storage_hooks.__file__).with_name(f'{name}.py').read_text(encoding='utf-8')
            imported = set()
            for node in ast.walk(ast.parse(source)):
                if isinstance(node, ast.ImportFrom) and node.module == 'tools':
                    imported.update(alias.name for alias in node.names)
                elif isinstance(node, ast.ImportFrom) and node.module and node.module.startswith('tools.'):
                    imported.add(node.module.removeprefix('tools.'))
            with self.subTest(name):
                self.assertLessEqual(imported, set(storage_hooks.MODULES))

    def test_only_queued_visits_get_a_concurrent_batch(self):
        import threading
        batched = threading.Event()
        batch_threads = []
        reports = []

        def compress(status):
            batch_threads.append(threading.current_thread())
            batched.set()
            return False

        def maintain(root, sustained, on_queue):
            if sustained:
                on_queue({'state': 'queued'})
                self.assertTrue(batched.wait(3))
                raise ValueError('sweep failed')
            return {'state': 'busy'}

        with patch.object(storage_hooks.storage_maintenance, 'maintain', side_effect=maintain):
            result = storage_hooks._visit(None, False, compress, reports.append)
            self.assertEqual(result['state'], 'busy')
            self.assertFalse(batch_threads)
            with self.assertRaisesRegex(ValueError, 'sweep failed'):
                storage_hooks._visit(None, True, compress, reports.append)
        self.assertEqual(len(batch_threads), 1)
        self.assertFalse(batch_threads[0].is_alive())
        self.assertEqual(reports[0]['state'], 'queued')

    def test_refill_continues_across_trigger_only_while_saving_space(self):
        from types import SimpleNamespace
        from tools import _cargo_cache as cache
        low = storage_hooks.storage_maintenance.POLICY.min_free_bytes
        statuses = [dict(state='reserve_met', free_bytes=low + 1),
                    dict(state='busy', free_bytes=low - 1),
                    dict(state='reserve_met', free_bytes=low + 1),
                    dict(state='reserve_met', free_bytes=low + 1)]
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp).resolve()
            marker = path / 'enabled'
            cache._write(marker, {'version': Path(storage_hooks.__file__).parents[1].name})
            def next_visit(seconds):
                if visit.call_count == len(statuses):
                    marker.unlink()
            with (patch.object(storage_hooks, '_visit', side_effect=statuses) as visit,
                  patch.object(storage_hooks.os, 'nice', create=True),
                  patch.object(storage_hooks.time, 'sleep', side_effect=next_visit),
                  patch.object(storage_hooks.shutil, 'disk_usage', return_value=SimpleNamespace(free=low + 1)),
                  patch.object(storage_hooks._cargo_compress, 'compact', side_effect=[
                      {'files': 2, 'saved_allocated_bytes': 400},
                      {'files': 0, 'saved_allocated_bytes': 0},
                  ]) as compact):
                storage_hooks._worker(path, path)
            self.assertEqual(compact.call_count, 2)
            compact.assert_called_with(path, path, low + storage_hooks.storage_maintenance.POLICY.free_headroom_bytes)
            self.assertEqual(cache._json(path / 'status.json')['saved_allocated_bytes'], 400)

    def test_build_backlog_can_start_compression_but_does_not_change_the_queue(self):
        from types import SimpleNamespace
        from tools import _cargo_cache as cache
        low = storage_hooks.storage_maintenance.POLICY.min_free_bytes
        goal = low + storage_hooks.storage_maintenance.POLICY.free_headroom_bytes
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp).resolve()
            marker = path / 'enabled'
            cache._write(marker, {'version': Path(storage_hooks.__file__).parents[1].name})
            queue = path / '.git/owned-builds/cargo.waiters'
            queue.mkdir(parents=True)
            first, second = queue / '1-first.wait', queue / '2-next.wait'
            first.touch()
            (queue / 'register.lock').touch()
            reports = []
            def tick(seconds):
                reports.append((cache._json(path / 'status.json')['state'], seconds, compact.call_count))
                if len(reports) == 1:
                    second.write_bytes(b'join')
                if len(reports) == 3:
                    marker.unlink()
            readings = [dict(state='reserve_met', free_bytes=n) for n in (low + 1, goal, goal - 1)]
            with (patch.object(storage_hooks, '_visit', side_effect=readings),
                  patch.object(storage_hooks.os, 'nice', create=True),
                  patch.object(storage_hooks.time, 'sleep', side_effect=tick),
                  patch.object(storage_hooks.shutil, 'disk_usage', side_effect=[
                      SimpleNamespace(free=goal - 1), SimpleNamespace(free=low - 1)]),
                  patch.object(storage_hooks._cargo_compress, 'compact', return_value={
                      'files': 0, 'saved_allocated_bytes': 0}) as compact):
                storage_hooks._worker(path, path)
            compact.assert_called_once_with(path, path, goal)
            self.assertEqual(reports, [('reserve_met', 60, 0), ('reserve_met', 60, 0),
                                       ('below_reserve', 10, 1)])
            self.assertEqual(first.read_bytes(), b'')
            self.assertEqual(second.read_bytes(), b'join')
