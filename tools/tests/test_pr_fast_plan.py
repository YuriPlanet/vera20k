"""Tests for the fast PR CI gate planner (tools/pr_fast_plan.py)."""
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

from tools import group_tests, pr_fast_plan

REPO_ROOT = Path(__file__).resolve().parents[2]

CLIENT_MANIFEST = '''
[package]
name = "vera20k"

[package.metadata.test-groups]
app = ["app"]
app-frontend = ["app::frontend"]
render-a-r = ["render::a", "render::b"]
render-s-z = ["render"]
root = ["architecture_guards", "browser_", "i18n"]
ui = ["ui"]

[features]
test-focus = []
tests-app = []
tests-app-frontend = []
tests-render-a-r = []
tests-render-s-z = []
tests-root = []
tests-ui = []
'''

CORE_MANIFEST = '''
[package]
name = "vera20k-core"

[package.metadata.test-groups]
assets = ["assets"]
rules-a-n = ["rules::a", "rules::i"]
rules-o-z = ["rules"]
sim = ["sim"]
sim-combat = ["sim::combat"]
sim-trigger = ["sim::trigger"]
sim-world = ["sim::world"]
sim-world-techno = ["sim::world::techno"]

[features]
test-focus = []
tests-assets = []
tests-rules-a-n = []
tests-rules-o-z = []
tests-sim = []
tests-sim-combat = []
tests-sim-trigger = []
tests-sim-world = []
tests-sim-world-techno = []
'''

SOURCES = {
    'Cargo.toml': CLIENT_MANIFEST,
    'src/Cargo.toml': CORE_MANIFEST,
    'src/lib.rs': 'pub mod app;\npub mod render;\npub mod ui;\npub mod architecture_guards;\npub mod i18n;\n',
    'src/core_lib.rs': 'pub mod assets;\npub mod rules;\npub mod sim;\n',
    'src/rules/object_type.rs': (
        '#[cfg(all(test, tests_rules_o_z))]\n'
        '#[path = "infantry_pip_tests.rs"]\n'
        'mod infantry_pip_tests;\n'
    ),
    'src/rules/infantry_pip_tests.rs': '// path-included test module\n',
}


class TestPrFastPlan(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        for name, text in SOURCES.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding='utf-8')

    def test_docs_only_pr_skips_rust_and_python_tools(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['README.md', 'docs/en/index.md'])
        self.assertFalse(plan.run_rust)
        self.assertFalse(plan.run_python_tools)
        self.assertEqual(plan.core_test_features, '')
        self.assertEqual(plan.core_diff_filters, ())
        self.assertEqual(plan.client_diff_filters, ())

    def test_core_module_edit_selects_focused_core_group_with_workspace_features(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/sim/combat/world_fire.rs'])
        self.assertTrue(plan.run_rust)
        self.assertFalse(plan.run_python_tools)
        self.assertEqual(plan.core_groups, ('sim-combat',))
        self.assertEqual(
            plan.core_test_features,
            'dev-overlays,test-support,test-focus,tests-sim-combat',
        )
        self.assertEqual(plan.core_diff_filters, ('sim::combat',))
        self.assertEqual(plan.client_guard_features, 'test-focus,tests-root,tests-app')
        self.assertEqual(plan.client_diff_filters, ())

    def test_partial_submodule_prefixes_keep_plain_prefix_for_libtest(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['src/sim/trigger_runtime/mod.rs', 'src/sim/world/techno_ai/mod.rs'],
        )
        self.assertEqual(plan.core_groups, ('sim-trigger', 'sim-world-techno'))
        # Must NOT append `::`, which would miss `sim::trigger_runtime::*` and `sim::world::techno_ai::*`.
        self.assertEqual(plan.core_diff_filters, ('sim::trigger', 'sim::world::techno'))

    def test_client_module_edit_folds_group_into_guard_binary_with_scoped_filters(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['src/ui/sidebar.rs', 'src/app/frontend/menu.rs'],
        )
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.client_groups, ('app-frontend', 'ui'))
        self.assertEqual(
            plan.client_guard_features,
            'test-focus,tests-root,tests-app,tests-app-frontend,tests-ui',
        )
        self.assertEqual(plan.client_diff_filters, ('app::frontend', 'ui::'))

    def test_path_attribute_maps_included_file_to_declaring_modules_group(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/rules/infantry_pip_tests.rs'])
        # Path stem starts with `i` (rules-a-n), but `src/rules/object_type.rs` includes it in rules-o-z.
        self.assertEqual(plan.core_groups, ('rules-o-z',))
        self.assertEqual(plan.core_test_features, 'dev-overlays,test-support,test-focus,tests-rules-o-z')

    def test_more_than_two_groups_caps_diff_tests_to_keep_ci_fast(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            [
                'src/assets/shp.rs',
                'src/rules/object_type.rs',
                'src/sim/combat/fire.rs',
            ],
        )
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.core_groups, ())
        self.assertEqual(plan.core_test_features, '')
        self.assertTrue(any('skipping diff-scoped core tests' in note for note in plan.notes))

    def test_cargo_manifest_edit_runs_rust_gate_and_python_tools_without_narrow_groups(self):
        for manifest in ('Cargo.toml', 'src/Cargo.toml', 'Cargo.lock'):
            plan = pr_fast_plan.plan_for_files(self.root, [manifest, 'src/sim/combat/fire.rs'])
            self.assertTrue(plan.run_rust, manifest)
            self.assertTrue(plan.run_python_tools, manifest)
            self.assertEqual(plan.core_test_features, '', manifest)
            self.assertEqual(plan.client_guard_features, 'test-focus,tests-root,tests-app', manifest)

    def test_toolchain_terrain_and_tests_fixtures_trigger_rust_gate(self):
        for path in ('rust-toolchain.toml', 'data/Terrain/ice.bin', 'tests/maps/battle.map',
                     'crates/gui/src/lib.rs', 'crates/wasm-ext/src/lib.rs'):
            plan = pr_fast_plan.plan_for_files(self.root, [path])
            self.assertTrue(plan.run_rust, path)
            self.assertFalse(plan.run_python_tools, path)

    def test_save_fixture_edit_adds_full_release_save_tests_filter(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['tools/save_compatibility/fixtures/v0.4.0.sav'])
        self.assertTrue(plan.run_rust)
        self.assertTrue(plan.run_python_tools)
        self.assertEqual(
            plan.client_diff_filters, ('app::persistence::resource_load::release_save_tests::',)
        )

    def test_release_save_filter_reaches_the_frozen_save_tests(self):
        # A filter that misses the module path selects no test, and the
        # step passes without running the frozen player save checks.
        crates = group_tests.load(REPO_ROOT)
        modules = [
            f'{mod.module}::'
            for mod in group_tests.test_modules(REPO_ROOT, crates)
            if mod.package == 'vera20k' and mod.module.rsplit('::', 1)[-1] == 'release_save_tests'
        ]
        self.assertEqual(modules, [pr_fast_plan.RELEASE_SAVE_TESTS_FILTER])
        tests = (REPO_ROOT / 'src/app/persistence/release_save_tests.rs').read_text(encoding='utf-8')
        workflow = (REPO_ROOT / '.github/workflows/pr-fast.yml').read_text(encoding='utf-8')
        for test in ('every_frozen_save_has_a_load_case', 'current_writer_has_a_frozen_player_save'):
            self.assertIn(f'\nfn {test}() {{', tests)
            self.assertIn(f' {pr_fast_plan.RELEASE_SAVE_TESTS_FILTER}{test}', workflow)

    def test_python_tool_only_edit_runs_python_tests_without_rust(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['tools/map_observation.py'])
        self.assertFalse(plan.run_rust)
        self.assertTrue(plan.run_python_tools)

    def test_workflow_or_planner_edit_runs_both_rust_and_python_checks(self):
        for path in ('.github/workflows/pr-fast.yml', './.github/workflows/pr-fast.yml', 'tools/pr_fast_plan.py'):
            plan = pr_fast_plan.plan_for_files(self.root, [path])
            self.assertTrue(plan.run_rust, path)
            self.assertTrue(plan.run_python_tools, path)

    def test_skill_mirror_source_edit_runs_python_tools_without_rust(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['.agents/skills/review-pr/SKILL.md'])
        self.assertFalse(plan.run_rust)
        self.assertTrue(plan.run_python_tools)

    def test_missing_diff_or_run_all_defaults_safely_to_running_both(self):
        for plan in (
            pr_fast_plan.plan_for_files(self.root, None),
            pr_fast_plan.plan_for_files(self.root, ['README.md'], run_all=True),
        ):
            self.assertTrue(plan.run_rust)
            self.assertTrue(plan.run_python_tools)
            self.assertEqual(plan.core_test_features, '')
            self.assertEqual(plan.client_guard_features, 'test-focus,tests-root,tests-app')

    def test_git_diffs_preserve_both_rename_paths_and_non_ascii_names(self):
        def git(*args):
            subprocess.run(['git', '-C', str(self.root), *args], check=True, capture_output=True)

        git('init', '-b', 'main')
        git('config', 'user.email', 'test@example.com')
        git('config', 'user.name', 'Test')
        (self.root / 'src/ui/sidebar.rs').parent.mkdir(parents=True, exist_ok=True)
        (self.root / 'src/ui/sidebar.rs').write_text('pub fn draw() {}\n' * 10, encoding='utf-8')
        git('add', '.')
        git('commit', '-m', 'base')
        # Linear commit is not a PR merge commit -> falls back to None.
        self.assertIsNone(pr_fast_plan.git_pr_merge_changed_files(self.root))

        git('checkout', '-b', 'feature')
        (self.root / 'src/render').mkdir(parents=True, exist_ok=True)
        git('mv', 'src/ui/sidebar.rs', 'src/render/sidebar.rs')
        non_ascii = self.root / 'docs/café.md'
        non_ascii.parent.mkdir(parents=True, exist_ok=True)
        non_ascii.write_text('hi\n', encoding='utf-8')
        git('add', '.')
        git('commit', '-m', 'rename across groups and add non-ascii doc')

        self.assertEqual(
            sorted(pr_fast_plan.git_changed_files(self.root, 'main', 'feature') or []),
            ['docs/café.md', 'src/render/sidebar.rs', 'src/ui/sidebar.rs'],
        )

        git('checkout', 'main')
        (self.root / 'README.md').write_text('main update\n', encoding='utf-8')
        git('add', 'README.md')
        git('commit', '-m', 'main update')
        git('merge', '--no-ff', 'feature', '-m', 'synthetic PR merge')
        self.assertEqual(
            sorted(pr_fast_plan.git_pr_merge_changed_files(self.root) or []),
            ['docs/café.md', 'src/render/sidebar.rs', 'src/ui/sidebar.rs'],
        )

    def test_write_github_outputs_writes_single_line_pairs_and_rejects_newlines(self):
        out_file = self.root / 'github_output.txt'
        plan = pr_fast_plan.plan_for_files(self.root, ['src/ui/sidebar.rs'])
        pr_fast_plan.write_github_outputs(out_file, plan.github_outputs())
        text = out_file.read_text(encoding='utf-8')
        self.assertIn('run_rust=true\n', text)
        self.assertIn('client_guard_features=test-focus,tests-root,tests-app,tests-ui\n', text)
        self.assertIn('client_diff_filters=ui::\n', text)
        with self.assertRaises(ValueError):
            pr_fast_plan.write_github_outputs(out_file, {'bad': 'line1\nline2'})

    def test_cli_main_emits_json_and_github_outputs(self):
        out_file = self.root / 'cli_output.txt'
        buf = io.StringIO()
        with mock.patch('sys.stdout', buf):
            code = pr_fast_plan.main(['--files', 'src/net/mod.rs', '--github-output', str(out_file)])
        self.assertEqual(code, 0)
        parsed = json.loads(buf.getvalue())
        self.assertEqual(parsed['core_groups'], ['net'])
        self.assertEqual(parsed['core_diff_filters'], ['net::'])
        self.assertIn('core_diff_filters=net::\n', out_file.read_text(encoding='utf-8'))

    def test_real_repo_every_groups_filters_match_all_of_its_test_modules(self):
        crates = group_tests.load(REPO_ROOT)
        unmatched = []
        for mod in group_tests.test_modules(REPO_ROOT, crates):
            if mod.shared:
                continue
            crate = crates[mod.package]
            group = crate.group_of(mod.module)
            if group is None:
                continue
            filters = pr_fast_plan._filters_for_groups(crate, (group,))
            if not any(f in f'{mod.module}::' for f in filters):
                unmatched.append((mod.package, group, mod.module, filters))
        self.assertEqual(unmatched, [], f'test modules missed by group filters: {unmatched[:10]}')

    def test_real_repo_path_included_test_files_resolve_to_declaring_group(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/rules/infantry_pip_tests.rs', 'src/app/input/ground_command_native_tests.rs'],
        )
        self.assertEqual(plan.core_groups, ('rules-o-z',))
        self.assertEqual(plan.client_groups, ('app-input-a-c',))


if __name__ == '__main__':
    unittest.main()
