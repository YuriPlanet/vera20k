"""Tests for the fast PR CI gate planner (tools/pr_fast_plan.py)."""
from pathlib import Path
import subprocess
import tempfile
import unittest

from tools import pr_fast_plan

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
rules = ["rules"]
sim = ["sim"]
sim-combat = ["sim::combat"]
sim-world = ["sim::world"]

[features]
test-focus = []
tests-assets = []
tests-rules = []
tests-sim = []
tests-sim-combat = []
tests-sim-world = []
'''

SOURCES = {
    'Cargo.toml': CLIENT_MANIFEST,
    'src/Cargo.toml': CORE_MANIFEST,
    'src/lib.rs': 'pub mod app;\npub mod render;\npub mod ui;\npub mod architecture_guards;\npub mod i18n;\n',
    'src/core_lib.rs': 'pub mod assets;\npub mod rules;\npub mod sim;\n',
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
        self.assertEqual(plan.core_diff_filters, ('sim::combat::',))
        self.assertEqual(plan.client_guard_features, 'test-focus,tests-root,tests-app')
        self.assertEqual(plan.client_diff_filters, ())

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
        self.assertEqual(plan.client_diff_filters, ('app::frontend::', 'ui::'))

    def test_single_letter_and_underscore_prefixes_keep_exact_libtest_filter_shape(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['src/render/atlas.rs', 'src/i18n/mod.rs'],
        )
        self.assertEqual(plan.client_groups, ('render-a-r', 'root'))
        self.assertEqual(
            plan.client_diff_filters,
            ('architecture_guards::', 'browser_', 'i18n::', 'render::a', 'render::b'),
        )

    def test_more_than_two_groups_caps_diff_tests_to_keep_ci_fast(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            [
                'src/assets/shp.rs',
                'src/rules/ini.rs',
                'src/sim/combat/fire.rs',
            ],
        )
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.core_groups, ())
        self.assertEqual(plan.core_test_features, '')
        self.assertTrue(any('skipping diff-scoped core tests' in note for note in plan.notes))

    def test_cargo_manifest_edit_skips_narrow_diff_groups_but_runs_rust_gate(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['Cargo.toml', 'src/sim/combat/fire.rs'],
        )
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.core_test_features, '')
        self.assertEqual(plan.client_guard_features, 'test-focus,tests-root,tests-app')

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

    def test_pr_merge_head_reads_merge_diff_and_rejects_linear_commit(self):
        def git(*args):
            subprocess.run(['git', '-C', str(self.root), *args], check=True, capture_output=True)

        git('init', '-b', 'main')
        git('config', 'user.email', 'test@example.com')
        git('config', 'user.name', 'Test')
        git('add', '.')
        git('commit', '-m', 'base')
        # Linear commit is not a PR merge commit -> falls back to None.
        self.assertIsNone(pr_fast_plan.git_pr_merge_changed_files(self.root))

        git('checkout', '-b', 'feature')
        (self.root / 'src/ui/sidebar.rs').parent.mkdir(parents=True, exist_ok=True)
        (self.root / 'src/ui/sidebar.rs').write_text('// a\n', encoding='utf-8')
        git('add', 'src/ui/sidebar.rs')
        git('commit', '-m', 'ui change')
        git('checkout', 'main')
        (self.root / 'README.md').write_text('main update\n', encoding='utf-8')
        git('add', 'README.md')
        git('commit', '-m', 'main update')
        git('merge', '--no-ff', 'feature', '-m', 'synthetic PR merge')
        self.assertEqual(pr_fast_plan.git_pr_merge_changed_files(self.root), ['src/ui/sidebar.rs'])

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


if __name__ == '__main__':
    unittest.main()
