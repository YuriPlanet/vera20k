import subprocess
import tempfile
import unittest
from pathlib import Path
from tools.spatial_federation.upstream_audit import category, closure, inventory, local_graph


class AuditTests(unittest.TestCase):
    def test_local_graph_and_immutable_inventory(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory)
            def git(*args):
                return subprocess.check_output(['git', '-C', directory, *args]).decode().strip()
            git('init', '-q')
            (repo / 'Cargo.toml').write_text('''[workspace]
members = ["a", "b", "c"]
[workspace.dependencies]
b_alias = { path = "b", package = "b" }
''')
            for name in ('a', 'b', 'c'):
                (repo / name).mkdir()
                (repo / name / 'Cargo.toml').write_text(f'[package]\nname = "{name}"\nversion = "0.1.0"\n')
            with (repo / 'a/Cargo.toml').open('a') as manifest:
                manifest.write('''[target.'cfg(unix)'.dependencies]
b_alias = { workspace = true, optional = true }
[dev-dependencies]
c = { path = "../c" }
''')
            git('add', '.')
            base = git('write-tree')
            (repo / 'a/Cargo.toml').write_text((repo / 'a/Cargo.toml').read_text() + '\n# edit\n')
            (repo / 'new.txt').write_text('new\n')
            git('add', '.')
            target = git('write-tree')
            (repo / 'new.txt').write_text('untracked edit after snapshot\n')
            rows = {r['path']: r for r in inventory(repo, base, target)}
            self.assertEqual(rows['new.txt']['status'], 'A')
            self.assertEqual(rows['new.txt']['added'], 1)
            self.assertEqual(rows['a/Cargo.toml']['status'], 'M')
            graph = local_graph(repo, target)
            self.assertEqual(closure(graph, 'a'), ['a', 'b'])
            self.assertEqual(closure(graph, 'a', include_dev=True), ['a', 'b', 'c'])
            self.assertFalse(graph['unresolved_local_paths'])
            self.assertEqual(next(e for e in graph['edges'] if e['alias'] == 'b_alias')['target'], 'cfg(unix)')

    def test_nested_spatial_workspace_resolves_own_inherited_dependencies(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory)
            def put(path, text):
                dest = repo / path
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_text(text)
            subprocess.run(['git','init','-q',directory],check=True)
            put('Cargo.toml','[workspace]\nmembers=["native"]\nexclude=["spatial","spatial/crates/core"]\n')
            put('native/Cargo.toml','[package]\nname="native"\n')
            put('spatial/Cargo.toml','[workspace]\nmembers=["server","adapter"]\n[workspace.dependencies]\nadapter={path="adapter"}\n')
            put('spatial/server/Cargo.toml','[package]\nname="server"\n[dependencies]\nadapter.workspace=true\n')
            put('spatial/adapter/Cargo.toml','[package]\nname="adapter"\n[dependencies]\nnative={path="../../native"}\n')
            put('spatial/crates/core/Cargo.toml','[package]\nname="core"\n[workspace]\n')
            subprocess.run(['git','-C',directory,'add','.'],check=True)
            target = subprocess.check_output(['git','-C',directory,'write-tree']).decode().strip()
            graph = local_graph(repo,target)
            self.assertFalse(graph['unresolved_local_paths'])
            self.assertEqual(closure(graph,'server'),['adapter','native','server'])

    def test_category(self):
        self.assertEqual(category('src/sim/world/spatial_contract.rs'), 'scheduler-contract')
        self.assertEqual(category('src/app/input/state.rs'), 'client-adapter')
        self.assertEqual(category('src/sim/combat/receiver_health.rs'), 'native-execution')


if __name__ == '__main__':
    unittest.main()
