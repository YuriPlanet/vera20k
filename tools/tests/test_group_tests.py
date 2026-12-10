"""Test groups: a filter's groups, and the cfg each test module carries."""
from pathlib import Path
import re
import tempfile
import unittest
from unittest import mock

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
    'src/sim/fixture.rs': 'pub fn spawn() {}\n',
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

    def reported(self):
        """What `check` reports about single tests and module files, sorted."""
        return sorted(problem for problem in group_tests.problems(self.root)
                      if re.search(r'\.rs:\d+: (?:test (?!module )|module .* has no file)', problem))

    def write(self, files):
        for name, text in files.items():
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_bytes(text if isinstance(text, bytes) else text.encode('utf-8'))

    def test_a_filter_names_every_group_its_tests_can_be_in(self):
        crate = group_tests.load(self.root)['vera20k-core']
        self.assertEqual(crate.groups_for_filter('sim::combat::armor'), ['sim-combat'])
        self.assertEqual(crate.groups_for_filter('sim::ammo::tests::reloads'), ['sim'])
        # A filter that stops inside a longer prefix reaches that group's tests too.
        self.assertEqual(crate.groups_for_filter('sim::'), ['sim', 'sim-combat', 'sim-world'])
        # libtest matches anywhere in a test's path: only a path from the crate root names a group.
        self.assertEqual(crate.groups_for_filter('reloads'), [])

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

    def test_a_shared_modules_tests_each_carry_their_own_group(self):
        self.write({
            'src/sim/mod.rs': 'pub mod ammo;\npub mod world;\n#[cfg(test)] // shared by test groups\nmod fixture;\n',
            'src/sim/world/mod.rs': ('#[cfg(all(test, tests_sim_world))]\nmod tests;\n'
                                     '#[cfg(test)] // shared by test groups\n#[path = "world_support.rs"]\n'
                                     '#[path = "not_read.rs"]\nmod support;\n'),
            'src/sim/world/tests.rs': '',
            # rustc reads the first #[path].
            'src/sim/world/not_read.rs': '#[test]\nfn wrongly_found() {}\n',
            'src/sim/world/world_support.rs': ('pub fn spawn() {}\n\nmod cases {\n    #[test]\n    fn spawns() {}\n\n'
                                               '    #[cfg(feature = "phobos")] #[test]\n    fn spawns_with_phobos() {}\n}\n'),
            # Comments and literals hold no module, test or brace.
            'src/sim/fixture.rs': (
                '//! `#[test]` in a doc comment is no test, nor is `mod doc;`.\n'
                '/* A block comment /* nested */ with #[test] fn in_comment() {} and mod block; */\n'
                'const TEXT: &str = "#[test] fn in_string() {} mod string;";\n'
                'const RAW: &str = r#"a "quoted" #[test] mod raw;"#;\n'
                "const QUOTE: char = '\"';\n"
                '\n'
                'mod cases {\n'
                "    const BRACE: char = '}';\n"
                '    const TEXT: &str = "} \\" }";\n'
                '    const RAW: &str = r##"} "# }"##;\n'
                '    /* } */\n'
                '    // }\n'
                "    pub fn borrow<'a>(text: &'a str) -> &'a str {\n"
                '        text\n'
                '    }\n'
                "    struct Holder<'a> { text: &'a str }\n"
                '    const C_RAW: &core::ffi::CStr = cr"} \\";\n'
                '\n'
                '    #[test]\n'
                '    fn inside() {}\n'
                '}\n'
                '\n'
                '#[test]\n'
                'fn outside() {}\n'
                '\n'
                '#[cfg(tests_sim_combat)]\n'
                '#[test]\n'
                'fn already_grouped() {}\n'),
            **{f'src/sim/fixture/{name}.rs': '#[test]\nfn wrongly_found() {}\n'
               for name in ('doc', 'block', 'string', 'raw')},
        })
        self.assertEqual(self.reported(), sorted([
            *(f'{file}:{line}: test {test} compiles in every test build of vera20k-core; give it {group}: '
              'run python -m tools.group_tests tag'
              for file, line, test, group in (
                  ('src/sim/fixture.rs', 19, 'sim::fixture::cases::inside', 'tests_sim'),
                  ('src/sim/fixture.rs', 23, 'sim::fixture::outside', 'tests_sim'),
                  ('src/sim/world/world_support.rs', 4, 'sim::world::support::cases::spawns', 'tests_sim_world'),
                  ('src/sim/world/world_support.rs', 7, 'sim::world::support::cases::spawns_with_phobos',
                   'tests_sim_world'),
              )),
            # Moved from sim::combat with the group it had there.
            'src/sim/fixture.rs:27: test sim::fixture::already_grouped belongs to tests_sim but its cfg names '
            'tests_sim_combat; run python -m tools.group_tests tag']))
        before = self.read('src/sim/fixture.rs')
        group_tests.tag(self.root)
        self.assertEqual(self.read('src/sim/fixture.rs'), before.replace(
            '    #[test]\n    fn inside', '    #[cfg(tests_sim)]\n    #[test]\n    fn inside').replace(
            '\n#[test]\nfn outside', '\n#[cfg(tests_sim)]\n#[test]\nfn outside').replace(
            'tests_sim_combat', 'tests_sim'))
        self.assertEqual(self.read('src/sim/world/world_support.rs'), (
            'pub fn spawn() {}\n\nmod cases {\n    #[cfg(tests_sim_world)]\n    #[test]\n    fn spawns() {}\n\n'
            '    #[cfg(feature = "phobos")] #[cfg(tests_sim_world)] #[test]\n    fn spawns_with_phobos() {}\n}\n'))
        self.assertEqual(self.read('src/sim/fixture/raw.rs'), '#[test]\nfn wrongly_found() {}\n')
        self.assertEqual(group_tests.tag(self.root), 0)
        self.assertEqual(group_tests.problems(self.root), [])

    def test_a_tests_group_is_written_with_the_files_line_endings(self):
        self.write({
            'src/sim/mod.rs': b'pub mod ammo;\r\n#[cfg(test)] // shared by test groups\r\nmod fixture;\r\n',
            'src/sim/fixture.rs': b'pub fn f() {}\r\n\r\n#[test]\r\nfn g() {}\r\n',
        })
        group_tests.tag(self.root)
        self.assertEqual((self.root / 'src/sim/fixture.rs').read_bytes(),
                         b'pub fn f() {}\r\n\r\n#[cfg(tests_sim)]\r\n#[test]\r\nfn g() {}\r\n')

    def test_a_crate_of_one_group_and_the_clients_folder_keep_their_tests_ungrouped(self):
        self.write({
            'Cargo.toml': ('[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src", "src/util"]\n\n'
                           '[package.metadata.test-groups]\napp = ["app"]\napp-input = ["app::input"]\n\n'
                           '[features]\ntest-focus = []\ntests-app = []\ntests-app-input = []\n'),
            'src/app/mod.rs': '#[cfg(test)] // shared by test groups\nmod support;\n',
            'src/app/support.rs': '#[test]\nfn waits() {}\n',
            'src/util/Cargo.toml': ('[package]\nname = "vera20k-util"\nbuild = "../groups_build.rs"\n\n'
                                    '[lib]\npath = "lib.rs"\n\n[package.metadata.test-groups]\nutil = ["util"]\n\n'
                                    '[features]\ntest-focus = []\ntests-util = []\n'),
            'src/util/lib.rs': '#[path = "mod.rs"] pub mod util;\n',
            'src/util/mod.rs': '#[cfg(test)] // shared by test groups\nmod tests {\n    #[test]\n    fn parses() {}\n}\n',
            'src/groups_build.rs': 'fn main() {}\n',
        })
        # Every focused build of a one-group crate compiles that group.
        self.assertEqual(group_tests.misgrouped_tests(self.root, group_tests.load(self.root)), ([], [], []))
        with mock.patch.object(group_tests, 'UNGROUPED_TESTS_ALLOWED_UNDER', ()):
            tests, _, _ = group_tests.misgrouped_tests(self.root, group_tests.load(self.root))
        self.assertEqual([(test.test, test.group) for test in tests], [('app::support::waits', 'tests_app')])

    def test_a_test_two_crates_compile_in_different_groups_is_left_to_move(self):
        self.write({
            'Cargo.toml': '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src", "src/sim/base"]\n',
            'src/sim/base/Cargo.toml': (
                '[package]\nname = "vera20k-sim-base"\nbuild = "../../groups_build.rs"\n\n'
                '[lib]\npath = "lib.rs"\n\n[package.metadata.test-groups]\n'
                'base-clock = ["sim::clock"]\nbase-rest = ["sim"]\n\n'
                '[features]\ntest-focus = []\ntests-base-clock = []\ntests-base-rest = []\n'),
            'src/sim/base/lib.rs': '#[path = ".."]\npub mod sim {\n    pub mod clock;\n}\n',
            'src/sim/mod.rs': 'pub mod ammo;\npub mod clock;\n',
            'src/sim/clock.rs': '#[cfg(test)] // shared by test groups\nmod tests {\n    #[test]\n    fn ticks() {}\n}\n',
            'src/groups_build.rs': 'fn main() {}\n',
        })
        self.assertIn('src/sim/clock.rs:3: test sim::clock::tests::ticks belongs to tests_sim in vera20k-core and to '
                      'tests_base_clock in vera20k-sim-base; move it to a file one crate compiles',
                      group_tests.problems(self.root))
        before = self.read('src/sim/clock.rs')
        group_tests.tag(self.root)
        self.assertEqual(self.read('src/sim/clock.rs'), before)

    def test_a_test_a_crate_of_one_group_also_compiles_is_left_to_move(self):
        self.write({
            'Cargo.toml': '[package]\nname = "vera20k"\n\n[workspace]\nmembers = ["src", "src/sim/base"]\n',
            'src/sim/base/Cargo.toml': (
                '[package]\nname = "vera20k-sim-base"\nbuild = "../../groups_build.rs"\n\n'
                '[lib]\npath = "lib.rs"\n\n[package.metadata.test-groups]\nsim-base = ["sim"]\n\n'
                '[features]\ntest-focus = []\ntests-sim-base = []\n'),
            'src/sim/base/lib.rs': '#[path = ".."]\npub mod sim {\n    pub mod clock;\n}\n',
            'src/sim/mod.rs': 'pub mod ammo;\npub mod clock;\n',
            'src/sim/clock.rs': '#[cfg(test)] // shared by test groups\nmod tests {\n    #[test]\n    fn ticks() {}\n}\n',
            'src/groups_build.rs': 'fn main() {}\n',
        })
        # vera20k-sim-base declares no tests_sim: tagged, the test would never compile there.
        self.assertIn('src/sim/clock.rs:3: test sim::clock::tests::ticks belongs to tests_sim in vera20k-core and to '
                      'tests_sim_base in vera20k-sim-base; move it to a file one crate compiles',
                      group_tests.problems(self.root))
        before = self.read('src/sim/clock.rs')
        group_tests.tag(self.root)
        self.assertEqual(self.read('src/sim/clock.rs'), before)

    def test_a_test_naming_another_group_is_given_its_own(self):
        self.write({
            'src/sim/ammo.rs': 'pub fn reload() {}\n',
            'src/sim/mod.rs': 'pub mod ammo;\npub mod combat;\n',
            'src/sim/combat/mod.rs': ('#[cfg(all(test, tests_sim_combat))]\nmod tests;\n'
                                      '#[cfg(test)] // shared by test groups\nmod support;\n'),
            'src/sim/combat/tests.rs': ('#[cfg(tests_sim_world)]\n#[test]\nfn left_from_world() {}\n\n'
                                        '#[cfg(all(tests_sim_world, feature = "phobos"))]\n#[test]\nfn phobos() {}\n'),
            # Moved here from sim::world with the group it had there.
            'src/sim/combat/support.rs': ('pub fn spawn() {}\n#[cfg(tests_sim_world)]\n#[test]\nfn spawns() {}\n\n'
                                          '#[cfg(any(tests_sim_world, tests_rules))]\n#[test]\nfn both() {}\n'),
        })
        by_hand = ('src/sim/combat/support.rs:7: test sim::combat::support::both belongs to tests_sim_combat but '
                   'its cfg names tests_sim_world, tests_rules; fix that cfg by hand')
        self.assertEqual(self.reported(), sorted([
            *(f'src/sim/combat/{file}:{line}: test sim::combat::{test} belongs to tests_sim_combat but its cfg names '
              'tests_sim_world; run python -m tools.group_tests tag'
              for file, line, test in (('support.rs', 3, 'support::spawns'),
                                       ('tests.rs', 2, 'tests::left_from_world'),
                                       ('tests.rs', 6, 'tests::phobos'))),
            by_hand]))
        self.assertEqual(group_tests.tag(self.root), 3)
        # In a module of its own group the test needs no cfg of its own.
        self.assertEqual(self.read('src/sim/combat/tests.rs'), (
            '#[test]\nfn left_from_world() {}\n\n'
            '#[cfg(all(tests_sim_combat, feature = "phobos"))]\n#[test]\nfn phobos() {}\n'))
        self.assertEqual(self.read('src/sim/combat/support.rs'), (
            'pub fn spawn() {}\n#[cfg(tests_sim_combat)]\n#[test]\nfn spawns() {}\n\n'
            '#[cfg(any(tests_sim_world, tests_rules))]\n#[test]\nfn both() {}\n'))
        self.assertEqual(self.reported(), [by_hand])

    def test_the_walk_follows_paths_and_includes_as_rustc_does_and_names_missing_files(self):
        self.write({
            'src/sim/ammo.rs': 'pub fn reload() {}\n',
            'src/sim/mod.rs': ('pub mod ammo;\npub mod clock;\npub mod gone;\n'
                               '#[cfg(test)] // shared by test groups\nmod fixture;\n'),
            # In a file that is no mod.rs, an inline module's #[path] starts from the file's directory.
            'src/sim/clock.rs': ('#[cfg(test)] // shared by test groups\n#[path = "clock_support"]\nmod support {\n'
                                 '    mod cases;\n    mod inner {\n        #[path = "deep.rs"]\n        mod deep;\n'
                                 '    }\n}\n'),
            'src/sim/clock_support/cases.rs': '#[test]\nfn ticks() {}\n',
            'src/sim/clock_support/inner/deep.rs': '#[test]\nfn deep() {}\n',
            'src/sim/clock/clock_support/cases.rs': '#[test]\nfn wrongly_found() {}\n',
            'src/sim/fixture.rs': 'mod cases {\n    include!("fixture_cases.rs");\n}\n',
            'src/sim/fixture_cases.rs': '#[test]\nfn spliced() {}\n',
        })
        missing = ('src/sim/mod.rs:3: module sim::gone of vera20k-core has no file src/sim/gone.rs; '
                   'group_tests cannot see its tests')
        self.assertEqual(self.reported(), sorted([
            *(f'src/sim/{file}:1: test sim::{test} compiles in every test build of vera20k-core; give it '
              'tests_sim: run python -m tools.group_tests tag'
              for file, test in (('clock_support/cases.rs', 'clock::support::cases::ticks'),
                                 ('clock_support/inner/deep.rs', 'clock::support::inner::deep::deep'),
                                 ('fixture_cases.rs', 'fixture::cases::spliced'))),
            missing]))
        group_tests.tag(self.root)
        self.assertEqual(self.read('src/sim/fixture_cases.rs'), '#[cfg(tests_sim)]\n#[test]\nfn spliced() {}\n')
        self.assertEqual(self.reported(), [missing])


if __name__ == '__main__':
    unittest.main()
