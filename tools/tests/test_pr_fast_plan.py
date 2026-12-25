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
root = ["browser_", "i18n"]
ui = ["ui"]

[features]
test-focus = []
tests-app = []
tests-app-frontend = []
tests-render-a-r = []
tests-render-s-z = []
tests-root = []
tests-ui = []

[workspace]
members = ["src", "src/sim/snapshot_crate", "src/architecture_guards", "src/util"]
'''

ARCH_GUARDS_MANIFEST = '''
[package]
name = "vera20k-arch-guards"
build = "../groups_build.rs"

[lib]
path = "lib.rs"

[package.metadata.test-groups]
architecture-guards = ["architecture_guards"]

[features]
test-focus = []
tests-architecture-guards = []
'''

UTIL_MANIFEST = '''
[package]
name = "vera20k-util"
build = "../groups_build.rs"

[lib]
path = "lib.rs"

[package.metadata.test-groups]
util = ["util"]

[features]
test-support = []
test-focus = []
tests-util = []
'''

CORE_MANIFEST = '''
[package]
name = "vera20k-sim"

[lib]
path = "core_lib.rs"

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
dev-overlays = []
test-support = []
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

SNAPSHOT_MANIFEST = '''
[package]
name = "vera20k-sim-snapshot"

[lib]
path = "lib.rs"

[package.metadata.test-groups]
release-save-tests = ["sim::snapshot::release_save_tests"]
sim-snapshot = ["sim::replay", "sim::snapshot"]

[features]
dev-overlays = []
test-support = []
test-focus = []
tests-release-save-tests = []
tests-sim-snapshot = []
'''

SOURCES = {
    'Cargo.toml': CLIENT_MANIFEST,
    'src/Cargo.toml': CORE_MANIFEST,
    'src/sim/snapshot_crate/Cargo.toml': SNAPSHOT_MANIFEST,
    'src/sim/snapshot_crate/lib.rs': '#[path = ".."]\npub mod sim {\n    pub mod replay;\n    pub mod snapshot;\n}\n',
    'src/sim/snapshot.rs': (
        'pub mod migration;\n'
        '#[cfg(all(test, tests_release_save_tests))]\n'
        '#[path = "snapshot/release_save_tests.rs"]\n'
        'mod release_save_tests;\n'
    ),
    'src/sim/snapshot/migration.rs': '// snapshot migration\n',
    'src/sim/snapshot/release_save_tests.rs': '// frozen save tests\n',
    'src/architecture_guards/Cargo.toml': ARCH_GUARDS_MANIFEST,
    'src/architecture_guards/lib.rs': '#[cfg(all(test, tests_architecture_guards))]\n#[path = "mod.rs"]\nmod architecture_guards;\n',
    'src/util/Cargo.toml': UTIL_MANIFEST,
    'src/util/lib.rs': '#[path = "mod.rs"]\npub mod util;\n',
    'src/groups_build.rs': '#[path = "util/sha256.rs"]\nmod sha256;\n',
    'src/lib.rs': 'pub mod app;\npub mod render;\npub mod ui;\npub mod i18n;\n',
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
        self.assertEqual(plan.crate_runs, ())
        self.assertEqual(plan.client_diff_filters, ())

    def test_core_module_edit_selects_focused_core_group_with_workspace_features(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/sim/combat/world_fire.rs'])
        self.assertTrue(plan.run_rust)
        self.assertFalse(plan.run_python_tools)
        self.assertEqual(plan.crate_runs, (pr_fast_plan.CrateRun(
            'vera20k-sim', ('sim-combat',), 'dev-overlays,test-support,test-focus,tests-sim-combat',
            ('sim::combat',)),))
        self.assertEqual(plan.client_guard_features, '')
        self.assertEqual(plan.client_diff_filters, ())
        self.assertEqual(plan.save_guard_package, pr_fast_plan.SAVE_GUARD_PACKAGE)
        self.assertEqual(
            plan.save_guard_features,
            'dev-overlays,test-support,test-focus,tests-release-save-tests',
        )
        self.assertEqual(plan.save_guard_filters, pr_fast_plan.SAVE_GUARD_FAST_FILTERS)

    def test_partial_submodule_prefixes_keep_plain_prefix_for_libtest(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['src/sim/trigger_runtime/mod.rs', 'src/sim/world/techno_ai/mod.rs'],
        )
        run = plan.run_for('vera20k-sim')
        self.assertEqual(run.groups, ('sim-trigger', 'sim-world-techno'))
        # Must NOT append `::`, which would miss `sim::trigger_runtime::*` and `sim::world::techno_ai::*`.
        self.assertEqual(run.filters, ('sim::trigger', 'sim::world::techno'))

    def test_each_crate_with_test_groups_gets_its_own_focused_run(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/util/config.rs', 'src/sim/combat/fire.rs'])
        # A split crate's run enables what the crates above it enable on it.
        self.assertEqual(plan.run_for('vera20k-util'), pr_fast_plan.CrateRun(
            'vera20k-util', ('util',), 'test-support,test-focus,tests-util', ('util::',)))
        self.assertEqual(plan.run_for('vera20k-sim').groups, ('sim-combat',))
        # A file a build script includes belongs to its own crate's group.
        plan = pr_fast_plan.plan_for_files(self.root, ['src/util/sha256.rs'])
        self.assertEqual([run.package for run in plan.crate_runs], ['vera20k-util'])
        # A crate's own manifest, library root and build script are wide.
        for path in ('src/util/Cargo.toml', 'src/util/lib.rs', 'src/groups_build.rs'):
            plan = pr_fast_plan.plan_for_files(self.root, [path, 'src/sim/combat/fire.rs'])
            self.assertEqual(plan.crate_runs, (), path)
        self.assertTrue(pr_fast_plan.plan_for_files(self.root, ['src/util/Cargo.toml']).run_python_tools)

    def test_client_module_edit_folds_group_into_guard_binary_with_scoped_filters(self):
        plan = pr_fast_plan.plan_for_files(
            self.root,
            ['src/ui/sidebar.rs', 'src/app/frontend/menu.rs'],
        )
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.client_groups, ('app-frontend', 'ui'))
        self.assertEqual(
            plan.client_guard_features,
            'test-focus,tests-app-frontend,tests-ui',
        )
        self.assertEqual(plan.client_diff_filters, ('app::frontend', 'ui::'))

    def test_path_attribute_maps_included_file_to_declaring_modules_group(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/rules/infantry_pip_tests.rs'])
        # Path stem starts with `i` (rules-a-n), but `src/rules/object_type.rs` includes it in rules-o-z.
        self.assertEqual(plan.run_for('vera20k-sim').groups, ('rules-o-z',))
        self.assertEqual(plan.run_for('vera20k-sim').features,
                         'dev-overlays,test-support,test-focus,tests-rules-o-z')

    def test_wide_loadout_changes_keep_their_simulation_and_screen_tests(self):
        files = ['src/app/dropship_screen.rs', 'src/app/dropship_overlay.rs',
                 'src/sim/dropship_loadout.rs', 'src/sim/dropship_loadout_tests.rs']
        narrow = pr_fast_plan.plan_for_files(self.root, files)
        self.assertEqual(narrow.run_for('vera20k-sim').filters, ('sim::',))
        self.assertEqual(narrow.client_diff_filters, ('app::',))
        wide = pr_fast_plan.plan_for_files(self.root, files + [
            'src/assets/shp.rs', 'src/rules/object_type.rs', 'src/ui/menu.rs',
            'src/app/frontend/menu.rs', 'tools/save_compatibility/fixtures/example.sav',
        ])
        self.assertEqual(wide.run_for('vera20k-sim').filters, ('sim::dropship_loadout::',))
        self.assertEqual(wide.client_diff_filters, ('app::dropship_overlay::', 'app::dropship_screen::'))
        self.assertEqual(wide.client_groups, ('app',))
        self.assertEqual(wide.save_guard_filters, (pr_fast_plan.RELEASE_SAVE_TESTS_FILTER,))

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
        self.assertEqual(plan.crate_runs, ())
        self.assertTrue(any('skipping diff-scoped vera20k-sim tests' in note for note in plan.notes))

    def test_cargo_manifest_edit_runs_rust_gate_and_python_tools_without_narrow_groups(self):
        for manifest in ('Cargo.toml', 'src/Cargo.toml', 'Cargo.lock'):
            plan = pr_fast_plan.plan_for_files(self.root, [manifest, 'src/sim/combat/fire.rs'])
            self.assertTrue(plan.run_rust, manifest)
            self.assertTrue(plan.run_python_tools, manifest)
            self.assertEqual(plan.crate_runs, (), manifest)
            self.assertEqual(plan.client_guard_features, '', manifest)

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
        self.assertEqual(plan.client_diff_filters, ())
        self.assertEqual(
            plan.save_guard_filters, ('sim::snapshot::release_save_tests::',)
        )

    def test_release_save_tests_edit_promotes_save_guard_without_duplicating_or_tripping_cap(self):
        # Editing release_save_tests alone promotes the save guard and emits no duplicate crate_run.
        alone = pr_fast_plan.plan_for_files(self.root, ['src/sim/snapshot/release_save_tests.rs'])
        self.assertTrue(alone.run_rust)
        self.assertEqual(alone.crate_runs, ())
        self.assertEqual(alone.client_diff_filters, ())
        self.assertEqual(alone.save_guard_filters, (pr_fast_plan.RELEASE_SAVE_TESTS_FILTER,))

        # Editing release_save_tests alongside 2 sim groups keeps both sim groups under MAX_DIFF_GROUPS.
        combined = pr_fast_plan.plan_for_files(
            self.root,
            [
                'src/sim/combat/world_fire.rs',
                'src/sim/snapshot/migration.rs',
                'src/sim/snapshot/release_save_tests.rs',
                'tools/save_compatibility/fixtures/v0.4.0.sav',
            ],
        )
        self.assertEqual(combined.run_for('vera20k-sim').groups, ('sim-combat',))
        self.assertEqual(combined.run_for('vera20k-sim-snapshot').groups, ('sim-snapshot',))
        self.assertEqual(combined.save_guard_filters, (pr_fast_plan.RELEASE_SAVE_TESTS_FILTER,))
        self.assertEqual(combined.client_diff_filters, ())

    def test_architecture_guards_crate_edit_does_not_compile_client_or_duplicate_guard_step(self):
        plan = pr_fast_plan.plan_for_files(self.root, ['src/architecture_guards/client_layers.rs'])
        self.assertTrue(plan.run_rust)
        self.assertEqual(plan.crate_runs, ())
        self.assertEqual(plan.client_diff_filters, ())
        self.assertEqual(plan.client_guard_features, '')

    def test_release_save_filter_reaches_the_frozen_save_tests(self):
        # A filter that misses the module path selects no test, and the
        # step passes without running the frozen player save checks.
        crates = group_tests.load(REPO_ROOT)
        modules = [
            f'{mod.module}::'
            for mod in group_tests.test_modules(REPO_ROOT, crates)
            if mod.package == pr_fast_plan.SAVE_GUARD_PACKAGE
            and mod.module.rsplit('::', 1)[-1] == 'release_save_tests'
        ]
        self.assertEqual(modules, [pr_fast_plan.RELEASE_SAVE_TESTS_FILTER])
        tests = (REPO_ROOT / 'src/sim/snapshot/release_save_tests.rs').read_text(encoding='utf-8')
        workflow = (REPO_ROOT / '.github/workflows/pr-fast.yml').read_text(encoding='utf-8')
        self.assertIn('-p vera20k-arch-guards --lib', workflow)
        self.assertIn('SAVE_GUARD_PACKAGE:', workflow)
        self.assertIn('SAVE_GUARD_FILTERS:', workflow)
        for test in ('every_frozen_save_has_a_load_case', 'current_writer_has_a_frozen_player_save'):
            self.assertIn(f'\nfn {test}() {{', tests)
            self.assertIn(f'{pr_fast_plan.RELEASE_SAVE_TESTS_FILTER}{test}', pr_fast_plan.SAVE_GUARD_FAST_FILTERS)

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
            self.assertEqual(plan.crate_runs, ())
            self.assertEqual(plan.client_guard_features, '')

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
        self.assertIn('client_guard_features=test-focus,tests-ui\n', text)
        self.assertIn('client_diff_filters=ui::\n', text)
        self.assertIn(f'save_guard_package={pr_fast_plan.SAVE_GUARD_PACKAGE}\n', text)
        with self.assertRaises(ValueError):
            pr_fast_plan.write_github_outputs(out_file, {'bad': 'line1\nline2'})

    def test_cli_main_emits_json_and_github_outputs(self):
        out_file = self.root / 'cli_output.txt'
        buf = io.StringIO()
        with mock.patch('sys.stdout', buf):
            code = pr_fast_plan.main(['--files', 'src/net/mod.rs', '--github-output', str(out_file)])
        self.assertEqual(code, 0)
        parsed = json.loads(buf.getvalue())
        run = {'package': 'vera20k-net', 'groups': ['net'],
               'features': 'test-support,test-focus,tests-net', 'filters': ['net::']}
        self.assertEqual(parsed['crate_test_runs'], [run])
        self.assertIn(f'crate_test_runs={json.dumps([run], separators=(",", ":"))}\n',
                      out_file.read_text(encoding='utf-8'))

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

    def test_motion_subgroup_keeps_the_existing_movement_gate_and_room_for_another_group(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT, ['src/sim/movement/motion_query.rs', 'src/sim/passenger.rs'])
        run = plan.run_for('vera20k-sim-runtime')
        self.assertEqual(set(run.groups), {'sim-motion', 'sim-movement', 'sim-p-s'})
        self.assertIn('sim::movement', run.filters)
        self.assertIn('sim::p', run.filters)

    def test_real_repo_path_included_test_files_resolve_to_declaring_group(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/rules/infantry_speed_type_tests.rs', 'src/app/input/ground_command_native_tests.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {
                'vera20k-rules': ('rules-o-z',),
                'vera20k-headless': ('rules-in-core',),
                'vera20k-app-input': ('app-input-a-c',),
            },
        )
        self.assertEqual(plan.client_groups, ('app-input-a-c',))

    def test_real_repo_input_and_presentation_edit_keeps_focused_client_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/input/camera.rs', 'src/app/presentation/unit_motion.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {
                'vera20k-app-input': ('app-input-a-c',),
                'vera20k-app-presentation': ('app-presentation',),
            },
        )
        self.assertEqual(plan.client_groups, ('app-input-a-c', 'app-input-d-z'))

    def test_real_repo_presentation_only_edit_runs_root_host_integration_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/sidebar_projection.rs', 'src/app/input/chrome_input.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {'vera20k-app-presentation': ('app-presentation-chrome',)},
        )
        self.assertEqual(plan.client_groups, ('app', 'app-input-d-z'))

    def test_controller_registration_keeps_the_changed_menu_tests(self):
        files = ['src/app/leaf/lib.rs', 'src/app/menus_layer/lib.rs',
                 'src/app/input/controller_capture.rs', 'src/app/input/keyboard.rs']
        plan = pr_fast_plan.plan_for_files(REPO_ROOT, files)
        self.assertEqual(plan.run_for('vera20k-app-menus').groups, ('app-menus',))
        self.assertIn('app::', plan.run_for('vera20k-app-menus').filters)
        self.assertEqual(plan.client_groups, ('app',))
        wide = pr_fast_plan.plan_for_files(REPO_ROOT, files + ['Cargo.lock'])
        self.assertTrue(wide.run_rust)
        self.assertEqual(wide.crate_runs, ())

    def test_real_repo_menus_edit_runs_menus_and_root_app_group(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/input/pause_menu.rs', 'src/app/shell_saved_games.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {'vera20k-app-menus': ('app-menus',)},
        )
        self.assertEqual(plan.client_groups, ('app',))

    def test_real_repo_frontend_edit_runs_frontend_and_bounded_root_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/shell_skirmish.rs', 'src/app/frontend/menu_page_render.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {
                'vera20k-app-frontend': (
                    'app-frontend-pages',
                    'app-frontend-render',
                ),
            },
        )
        self.assertEqual(plan.client_groups, ('app', 'app-frontend'))

    def test_real_repo_online_edit_runs_online_and_bounded_root_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/shell_wol/lobby.rs', 'src/app/frontend/shell_transition.rs'],
        )
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {
                'vera20k-app-online': (
                    'app-online',
                    'app-online-wol',
                ),
            },
        )
        self.assertEqual(plan.client_groups, ('app', 'app-frontend'))

    def test_real_repo_tactical_capture_edit_runs_capture_and_frontend_parser_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/diagnostics/tactical_capture/request.rs'],
        )
        run = plan.run_for('vera20k-app-tactical-capture')
        self.assertIsNotNone(run)
        self.assertEqual(run.groups, ('app-tactical-capture',))
        self.assertNotIn('video', run.features.split(','))
        self.assertEqual(plan.client_groups, ('app', 'app-frontend'))

    def test_real_repo_replay_video_edit_enables_video_feature_and_frontend_group(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/diagnostics/replay_video/session.rs'],
        )
        run = plan.run_for('vera20k-app-tactical-capture')
        self.assertIsNotNone(run)
        self.assertEqual(run.groups, ('app-replay-video',))
        self.assertIn('video', run.features.split(','))
        self.assertEqual(plan.client_groups, ('app', 'app-frontend'))

    def test_real_repo_shell_capture_edit_runs_capture_and_frontend_parser_groups(self):
        plan = pr_fast_plan.plan_for_files(
            REPO_ROOT,
            ['src/app/diagnostics/shell_capture/movies.rs'],
        )
        run = plan.run_for('vera20k-app-shell-capture')
        self.assertIsNotNone(run)
        self.assertEqual(run.groups, ('app-shell-capture',))
        self.assertEqual(plan.client_groups, ('app', 'app-frontend'))

    def test_real_repo_rules_change_also_runs_the_rules_tests_that_need_the_engine(self):
        plan = pr_fast_plan.plan_for_files(REPO_ROOT, ['src/rules/process_owner.rs'])
        self.assertEqual(
            {run.package: run.groups for run in plan.crate_runs},
            {'vera20k-rules': ('rules-o-z',), 'vera20k-headless': ('rules-in-core',)},
        )

    def test_real_repo_map_change_also_runs_the_map_tests_that_need_the_engine(self):
        for path in ('src/map/rmg/options.rs', 'src/skirmish_modes.rs'):
            with self.subTest(path=path):
                plan = pr_fast_plan.plan_for_files(REPO_ROOT, [path])
                self.assertEqual(
                    {run.package: run.groups for run in plan.crate_runs},
                    {'vera20k-map': ('map',), 'vera20k-headless': ('map-in-core',)},
                )

    def test_random_cursor_changes_cover_both_producer_and_consumer(self):
        for path in ('src/rng_continuation.rs', 'src/util/native_random.rs'):
            with self.subTest(path=path):
                plan = pr_fast_plan.plan_for_files(REPO_ROOT, [path])
                self.assertEqual(
                    {run.package: run.groups for run in plan.crate_runs},
                    {
                        'vera20k-util': ('util-random',),
                        'vera20k-map': ('map',),
                        'vera20k-headless': ('map-in-core',),
                        'vera20k-sim-execution': ('sim-execution',),
                    },
                )

    def test_real_repo_split_engine_crates_route_edits_to_their_own_crate(self):
        cases = (
            ('src/render/vxl_raster.rs', {'vera20k-render-voxel': ('render-voxel',)}),
            ('src/render/vxl_shadow_tests.rs', {'vera20k-render-voxel': ('render-voxel',)}),
            ('src/render/vxl_native.rs', {'vera20k-render-voxel': ('render-voxel',)}),
            ('src/sim/rng.rs', {'vera20k-sim-execution': ('sim-execution',)}),
            ('src/sim/parallel.rs', {'vera20k-sim-execution': ('sim-execution',)}),
            ('src/sim/parallel/tests.rs', {'vera20k-sim-execution': ('sim-execution',)}),
            ('src/sim/rng/tests.rs', {'vera20k-sim-execution': ('sim-execution',)}),
            ('src/sim/base/sim_geo.rs', {'vera20k-sim-base': ('sim-base',)}),
            (
                'src/sim/pathfinding/core.rs',
                {
                    'vera20k-sim-pathfinding': ('sim-pathfinding',),
                    'vera20k-sim-bridge': ('sim-bridge',),
                    'vera20k-sim-scenario-tests': ('sim-bridge-sim', 'sim-pathfinding-sim'),
                },
            ),
            (
                'src/sim/overlay_grid.rs',
                {
                    'vera20k-sim-bridge': ('sim-bridge',),
                    'vera20k-sim-scenario-tests': ('sim-bridge-sim',),
                },
            ),
            (
                'src/sim/bridge_state/mod.rs',
                {
                    'vera20k-sim-bridge': ('sim-bridge',),
                    'vera20k-sim-scenario-tests': ('sim-bridge-sim',),
                },
            ),
            ('src/sim/base_plan_generation.rs', {'vera20k-sim-runtime': ('sim-a-b',)}),
            ('src/net/lockstep.rs', {'vera20k-net': ('net',)}),
            ('src/skirmish_launch/mod.rs', {'vera20k-skirmish-launch': ('skirmish-launch',)}),
            ('src/play_cli/mod.rs', {'vera20k-play-cli': ('play-cli',)}),
            ('src/headless_scenario/mod.rs', {'vera20k-headless': ('vera-ai',)}),
            ('src/headless_scenario/ext_module_tests/ext_modules_bot_tests.rs',
             {'vera20k-headless': ('sim-ext-modules',)}),
            ('src/sim/headless_scenario/mod.rs', {'vera20k-sim-snapshot': ('scenario',)}),
            ('src/sim/scenario_tests/world/ice_tests.rs', {'vera20k-sim-scenario-tests': ('sim-headless-world',)}),
        )
        for path, expected in cases:
            with self.subTest(path=path):
                plan = pr_fast_plan.plan_for_files(REPO_ROOT, [path])
                self.assertEqual(
                    {run.package: run.groups for run in plan.crate_runs},
                    expected,
                )


if __name__ == '__main__':
    unittest.main()
