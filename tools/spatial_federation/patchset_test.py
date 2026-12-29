import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from tools.spatial_federation.patchset import export


class PatchsetTests(unittest.TestCase):
    def test_series_is_disjoint_exact_and_rejects_reverse_adapter(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repo = root / 'repo'
            repo.mkdir()
            def git(*args, env=None):
                return subprocess.check_output(['git', '-C', str(repo), *args], env=env).decode().strip()
            def write(path, value):
                p = repo / path
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(value, encoding='utf-8')
            git('init', '-q')
            write('Cargo.toml', '[workspace]\nmembers = ["native"]\n')
            write('native/Cargo.toml', '[package]\nname = "native"\n')
            write('src/engine.rs', '// original\n')
            git('add', '.')
            base = git('write-tree')
            write('Cargo.toml', '[workspace]\nmembers = ["native", "spatial/crates/upstream-adapter"]\nexclude = ["spatial/crates/core"]\n')
            write('spatial/crates/core/Cargo.toml', '[package]\nname = "vera20k-spatial-core"\n[workspace]\n')
            write('spatial/crates/upstream-adapter/Cargo.toml', '[package]\nname = "vera20k-spatial-upstream-adapter"\n[dependencies]\nnative = { path = "../../../native" }\n')
            write('src/engine.rs', '// engine seam\n')
            git('add', '.')
            target = git('write-tree')
            out = root / 'patches'
            manifest = export(repo, base, target, out)
            self.assertEqual(len(manifest['groups']), 3)
            self.assertEqual(len(manifest['files']), 4)
            env = dict(os.environ, GIT_INDEX_FILE=str(root / 'isolated-index'))
            git('read-tree', base, env=env)
            for entry in manifest['groups']:
                git('apply', '--cached', '--check', str(out / entry['file']), env=env)
                git('apply', '--cached', str(out / entry['file']), env=env)
            self.assertEqual(git('write-tree', env=env), target)
            write('native/Cargo.toml', '[package]\nname = "native"\n[dependencies]\nadapter = {path = "../spatial/crates/upstream-adapter"}\n')
            git('add', '.')
            with self.assertRaisesRegex(ValueError, 'boundary violated'):
                export(repo, base, git('write-tree'), out)
