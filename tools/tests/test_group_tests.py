"""Test groups: a filter's groups, and the cfg each test module carries."""
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

from tools import group_tests

CORE_MANIFEST = '''
[package]
name = "vera20k-core"

[lib]
path = "core_lib.rs"

[package.metadata.test-groups]
sim = ["sim"]
sim-combat = ["sim::combat"]
sim-world = ["sim::world"]
rules = ["rules"]

[features]
test-focus = []
tests-sim = []
tests-sim-combat = []
tests-sim-world = []
tests-rules = []
'''
SOURCES = {
    'Cargo.toml': '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src"]\n',
    'src/Cargo.toml': CORE_MANIFEST,
    'src/lib.rs': 'mod app;\n',
    'src/core_lib.rs': 'pub mod rules;\npub mod sim;\n',
    'src/rules/mod.rs': '#[cfg(all(test, tests_rules))]\nmod tests {}\n',
    'src/sim/mod.rs': (
        'pub mod ammo;\n'
        '#[cfg(test)]\n'
        'fn helper() {}\n'
        '#[cfg(test)] // shared by test groups\n'
        'mod fixture;\n'),
    'src/sim/ammo.rs': '#[cfg(test)]\nmod tests {\n    #[test]\n    fn reloads() {}\n}\n',
    'src/sim/combat/mod.rs': (
        '    #[cfg(all(test, feature = "phobos"))]\n'
        '    #[path = "phobos_tests.rs"]\n'
        '    mod phobos_tests;\n'
        '#[cfg(all(\n'
        '    test,\n'
        '    any(tests_sim_combat, tests_sim_world)\n'
        '))]\n'
        'mod oracle_tests;\n'),
    'src/sim/world/mod.rs': '#[cfg(all(test, tests_sim_world))]\nmod tests;\n',
}


class TestGroupTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        for name, text in SOURCES.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding='utf-8')

    def read(self, name):
        return (self.root / name).read_text(encoding='utf-8')

    def test_inline_scopes_follow_source_order_including_siblings_and_paths(self):
        source = (
            '#[path = "../shared"]\n'
            'pub(crate) mod outer {\n'
            '    fn f() { let s = "quoted \\" } mod decoy {"; }\n'
            '    // } mod another_decoy {\n'
            '    mod first { mod inside; }\n'
            '    mod second { mod next; }\n'
            '    mod last;\n'
            '}\n'
            'mod outside;\n'
        )
        scope = group_tests.InlineModules(source)
        outer = ('outer', '../shared')
        self.assertEqual(scope.at(source.index('mod outer')), [])
        self.assertEqual(scope.at(source.index('mod inside')), [outer, ('first', None)])
        self.assertEqual(scope.at(source.index('mod next')), [outer, ('second', None)])
        self.assertEqual(scope.at(source.index('mod last')), [outer])
        self.assertEqual(scope.at(source.index('mod outside')), [])
        with self.assertRaises(ValueError):
            scope.at(0)

    def test_nested_redirects_keep_multiple_attributes_and_exclude_plain_modules(self):
        (self.root / 'src/core_lib.rs').write_text('#[path = "sim/ammo.rs"]\nmod ammo;\n')
        (self.root / 'src/sim/ammo.rs').write_text(
            'mod plain;\n#[cfg(test)]\n#[path = "alternate.rs"]\npub(crate) mod tests;\n')
        (self.root / 'src/sim/alternate.rs').write_text('#[path = "more.rs"]\nmod more;\n')
        crate = group_tests.load(self.root)['vera20k-core']
        self.assertIn('src/sim/alternate.rs', crate.owned_files)
        self.assertIn('src/sim/more.rs', crate.owned_files)
        self.assertNotIn('src/sim/plain.rs', crate.owned_files)

    def test_a_filter_names_every_group_its_tests_can_be_in(self):
        crate = group_tests.load(self.root)['vera20k-core']
        self.assertEqual(crate.groups_for_filter('sim::combat::armor'), ['sim-combat'])
        self.assertEqual(crate.groups_for_filter('sim::ammo::tests::reloads'), ['sim'])
        # A filter that stops inside a longer prefix reaches that group's tests too.
        self.assertEqual(crate.groups_for_filter('sim::'), ['sim', 'sim-combat', 'sim-world'])
        # libtest matches anywhere in a test's path: only a path from the crate root names a group.
        self.assertEqual(crate.groups_for_filter('reloads'), [])

    def test_filter_selection_needs_only_manifests_and_ownership_is_local_to_one_load(self):
        with patch.object(group_tests, '_root_ownership', wraps=group_tests._root_ownership) as scan:
            crates = group_tests.load(self.root)
            self.assertEqual(crates['vera20k-core'].groups_for_filter('sim::world::'), ['sim-world'])
            scan.assert_not_called()
            for source in ('src/sim/world/mod.rs', 'src/sim/combat/mod.rs'):
                self.assertEqual(group_tests.file_owner(source, crates).package, 'vera20k-core')
            self.assertEqual(scan.call_count, 1)
        (self.root / 'src/core_lib.rs').write_text('pub mod rules;\n', encoding='utf-8')
        self.assertIsNone(group_tests.file_owner('src/sim/world/mod.rs', group_tests.load(self.root)))

    def test_tag_writes_each_group_and_keeps_borrowers_shared_modules_and_other_terms(self):
        untagged = group_tests.problems(self.root)
        self.assertEqual(len(untagged), 2, untagged)
        self.assertIn('src/sim/ammo.rs:1: test module sim::ammo::tests belongs to tests_sim', untagged[0])
        # The third is the hand-wrapped borrower list, rewritten on one line.
        self.assertEqual(group_tests.tag(self.root), 3)
        self.assertEqual(group_tests.tag(self.root), 0)
        self.assertEqual(group_tests.problems(self.root), [])
        self.assertTrue(self.read('src/sim/ammo.rs').startswith('#[cfg(all(test, tests_sim))]\nmod tests {'))
        self.assertTrue(self.read('src/sim/combat/mod.rs').startswith(
            '    #[cfg(all(test, tests_sim_combat, feature = "phobos"))]\n    #[path'))
        self.assertIn('#[cfg(all(test, any(tests_sim_combat, tests_sim_world)))]\nmod oracle_tests;',
                      self.read('src/sim/combat/mod.rs'))
        self.assertEqual(self.read('src/sim/mod.rs'), SOURCES['src/sim/mod.rs'])

    def test_lend_lets_another_group_or_every_test_build_compile_a_module(self):
        group_tests.tag(self.root)
        group_tests.lend(self.root, 'sim::world::tests', 'sim-combat')
        self.assertEqual(self.read('src/sim/world/mod.rs'),
                         '#[cfg(all(test, any(tests_sim_world, tests_sim_combat)))]\nmod tests;\n')
        group_tests.lend(self.root, 'sim::world::tests', 'all')
        self.assertEqual(self.read('src/sim/world/mod.rs'), '#[cfg(test)] // shared by test groups\nmod tests;\n')
        self.assertEqual(group_tests.problems(self.root), [])
        with self.assertRaisesRegex(ValueError, 'no test group'):
            group_tests.lend(self.root, 'sim::ammo::tests', 'combat')

    def test_split_crates_are_read_from_workspace_members(self):
        (self.root / 'Cargo.toml').write_text(
            '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src", "src/util"]\n', encoding='utf-8')
        files = {
            'src/util/Cargo.toml': ('[package]\nname = "vera20k-util"\nbuild = "../groups_build.rs"\n\n'
                                    '[lib]\npath = "lib.rs"\n\n[package.metadata.test-groups]\nutil = ["util"]\n\n'
                                    '[features]\ntest-focus = []\ntests-util = []\n'),
            # A root on one line, attribute first, still declares its module.
            'src/util/lib.rs': '#[path = "mod.rs"] pub mod util;\n',
            'src/util/mod.rs': '#[cfg(test)]\nmod tests {}\n',
            'src/groups_build.rs': '#[cfg(test)]\nmod tests {}\n',
        }
        for name, text in files.items():
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text(text, encoding='utf-8')
        crate = group_tests.load(self.root)['vera20k-util']
        self.assertEqual(crate.top_modules, frozenset({'util'}))
        self.assertEqual((crate.manifest, crate.crate_root, crate.build_script, crate.library),
                         ('src/util/Cargo.toml', 'src/util/lib.rs', 'src/groups_build.rs', 'vera20k_util'))
        modules = [mod.module for mod in group_tests.test_modules(self.root, group_tests.load(self.root))]
        self.assertIn('util::tests', modules)
        group_tests.tag(self.root)
        self.assertEqual(group_tests.problems(self.root), [])

        # A crate Cargo reaches only as a path dependency is no member the tools read.
        (self.root / 'Cargo.toml').write_text(
            '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src"]\n', encoding='utf-8')
        self.assertIn('src/util/Cargo.toml: lists test groups but is not in [workspace] members',
                      group_tests.problems(self.root))

    def test_a_low_crate_may_not_reach_a_higher_one_in_production(self):
        def crate(path, name, tail=''):
            (self.root / path).mkdir(parents=True, exist_ok=True)
            (self.root / path / 'Cargo.toml').write_text(f'[package]\nname = "{name}"\n{tail}', encoding='utf-8')

        crate('.', 'vera20k', '[workspace]\nmembers = ["src/util", "src/values", "src/command", "src/net"]\n'
              '[workspace.dependencies]\nupper = { path = "src/world" }\n')
        crate('src/util', 'vera20k-util')
        crate('src/values', 'vera20k-values', '[dependencies]\nserde = "1"\n')
        crate('src/world', 'vera20k-sim-world')
        crate('src/command', 'vera20k-sim-command',
              '[dependencies]\nvera20k-util = { path = "../util" }\nvera20k-values = { path = "../values" }\n')
        net = '[dependencies]\nvera20k-sim-command = { path = "../command" }\n'
        crate('src/net', 'vera20k-net', net + '[dev-dependencies]\nvera20k-sim-world = { path = "../world" }\n')
        self.assertEqual(group_tests.layer_problems(self.root), [])

        # Through another crate, a renamed workspace entry, or one target's table.
        crate('src/command', 'vera20k-sim-command', '[dependencies]\nupper.workspace = true\n')
        found = group_tests.layer_problems(self.root)
        self.assertEqual(len(found), 2)
        self.assertIn('src/net/Cargo.toml: vera20k-net must not be built on vera20k-sim-world '
                      '(vera20k-net -> vera20k-sim-command -> vera20k-sim-world)', found)
        crate('src/command', 'vera20k-sim-command')
        for table in ("target.'cfg(unix)'.dependencies", 'build-dependencies'):
            crate('src/net', 'vera20k-net', net + f"[{table}]\nx = {{ path = '../world' }}\n")
            self.assertEqual(len(group_tests.layer_problems(self.root)), 1)

    def test_spatial_leaf_must_remain_dependency_free(self):
        leaf = self.root / 'spatial/crates/core/Cargo.toml'
        leaf.parent.mkdir(parents=True)
        manifest = '[package]\nname = "vera20k-spatial-core"\n'
        leaf.write_text(manifest, encoding='utf-8')
        self.assertEqual(group_tests.layer_problems(self.root), [])
        leaf.write_text(manifest + '[dependencies]\nserde = "1"\n', encoding='utf-8')
        self.assertTrue(any('dependency-free leaf' in p for p in group_tests.layer_problems(self.root)))

    def test_every_low_crate_is_a_workspace_member(self):
        root = Path(group_tests.__file__).resolve().parents[1]

        def manifest(folder):
            return tomllib.loads((root / folder / 'Cargo.toml').read_text(encoding='utf-8'))
        names = {manifest(member)['package']['name'] for member in manifest('.')['workspace']['members']}
        self.assertEqual(set(group_tests.LOW_CRATES) - names, set())

    def test_a_long_borrower_list_is_written_the_way_rustfmt_writes_it(self):
        terms = ['test', 'any(tests_sim_world_c_o, tests_sim_world_a_b, tests_sim_world_p_s, tests_sim_world_t_z)']
        self.assertEqual(group_tests.attribute(terms, ''), (
            '#[cfg(all(\n'
            '    test,\n'
            '    any(\n'
            '        tests_sim_world_c_o,\n'
            '        tests_sim_world_a_b,\n'
            '        tests_sim_world_p_s,\n'
            '        tests_sim_world_t_z\n'
            '    )\n'
            '))]'))

    def test_tag_preserves_crlf_offsets_without_corrupting_file(self):
        path = self.root / 'src/sim/ammo.rs'
        path.write_bytes(b'pub fn a() {}\r\npub fn b() {}\r\n#[cfg(test)]\r\nmod tests {}\r\n')
        group_tests.tag(self.root)
        self.assertEqual(
            path.read_bytes(),
            b'pub fn a() {}\r\npub fn b() {}\r\n#[cfg(all(test, tests_sim))]\r\nmod tests {}\r\n',
        )

    def test_nested_split_crate_with_path_modules_owns_only_its_declared_files(self):
        (self.root / 'Cargo.toml').write_text(
            '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src", "src/sim/base"]\n',
            encoding='utf-8',
        )
        files = {
            'src/sim/base/Cargo.toml': (
                '[package]\nname = "vera20k-sim-base"\nbuild = "../../groups_build.rs"\n\n'
                '[lib]\npath = "lib.rs"\n\n[package.metadata.test-groups]\n'
                'sim-base = ["sim"]\n\n[features]\ntest-focus = []\ntests-sim-base = []\n'
            ),
            'src/sim/base/lib.rs': '#[path = ".."]\npub mod sim {\n    pub mod rng;\n}\n',
            'src/sim/rng.rs': '#[cfg(test)]\n#[path = "rng_extra_tests.rs"]\nmod tests;\n',
            'src/sim/rng_extra_tests.rs': '#[cfg(test)]\nmod inner {}\n',
            'src/sim/base_plan.rs': '#[cfg(test)]\nmod tests {}\n',
            'src/sim/mod.rs': 'pub mod ammo;\npub mod base_plan;\n',
            'src/groups_build.rs': 'fn main() {}\n',
        }
        for name, text in files.items():
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text(text, encoding='utf-8')
        crates = group_tests.load(self.root)
        by_file = {
            mod.path.relative_to(self.root).as_posix(): mod.package
            for mod in group_tests.test_modules(self.root, crates)
        }
        self.assertEqual(by_file['src/sim/rng.rs'], 'vera20k-sim-base')
        self.assertEqual(by_file['src/sim/rng_extra_tests.rs'], 'vera20k-sim-base')
        self.assertEqual(by_file['src/sim/base_plan.rs'], 'vera20k-core')
        self.assertEqual(by_file['src/sim/ammo.rs'], 'vera20k-core')


if __name__ == '__main__':
    unittest.main()
