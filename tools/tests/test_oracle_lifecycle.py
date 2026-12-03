"""Oracle imports and help must never execute native code or publish references."""
import ast
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
PRODUCERS = tuple('tools.projectile_oracle.' + name for name in (
    'fireat_launch', 'directed_launch', 'launch_scatter', 'building_pitch', 'voxel_launch',
    'arc_second_probe', 'fireat_runtime', 'fire_once', 'load_timers', 'ordinary_collision',
    'shared_collision', 'homing_impact', 'arc_domain', 'projectile_trailer',
)) + ('tools.input_oracle.gattling_loop',
     'tools.anim_oracle.boundary', 'tools.palette_oracle.oracle',
     'tools.ramp_height_oracle', 'tools.render_depth_oracle',
     'tools.ai_base_building_oracle', 'tools.ai_base_defense_oracle',
     'tools.ai_strategy_oracle', 'tools.ai_team_oracle', 'tools.ai_nearest_enemy_oracle',
     'tools.control_group_text_oracle',
     'tools.spatial_oracle.rearm_timer', 'tools.spatial_oracle.distributed_fire',
     'tools.spatial_oracle.fly_landing_phase',
     'tools.spatial_oracle.magnetron_aircraft_lift',
     'tools.spatial_oracle.foot_path_window',
     'tools.spatial_oracle.captured_building_sale',
     'tools.spatial_oracle.anim_translucency',
     'tools.spatial_oracle.building_anim_translucency',
     'tools.spatial_oracle.building_sale_triggers',
     'tools.spatial_oracle.campaign_hunt',
     'tools.spatial_oracle.building_anim_detail',
     'tools.spatial_oracle.squid_grapple_light',
     'tools.spatial_oracle.flaming_guy',
     'tools.procedural_drawing_oracle.airstrike_beam',
     'tools.storage_oracle.ini_crc') + tuple('tools.ra2_ai_oracle.' + name for name in (
    'base_defense_values', 'base_defense_choice', 'enemy_search', 'cloak_site_key',
    'super_action', 'mind_control', 'war_factory_exit'))
HELPERS = ('tools.native_slope', 'tools.projectile_oracle.collision_fixture',
           'tools.spatial_oracle.building_anim_translucency_setup',
           'tools.spatial_oracle.building_anim_detail_setup',
           'tools.palette_oracle.check')


def absent_retail_environment():
    environment = dict(os.environ)
    environment['VERA20K_GAMEMD_EXE'] = str(ROOT / 'deliberately-absent-retail.exe')
    environment.pop('RA2_DIR', None)
    environment['PYTHONDONTWRITEBYTECODE'] = '1'
    return environment


# A fresh interpreter prevents earlier imports from hiding module-level work.
# Inspect calls as well as raising: swallowing the guard error must not pass.
GUARDED_LIFECYCLE = r'''
from contextlib import ExitStack
import importlib
import runpy
import sys
from pathlib import Path
from unittest.mock import patch
from tools import native_oracle
operation, module, *arguments = sys.argv[1:]
with ExitStack() as stack:
    guards = [stack.enter_context(patch.object(owner, name,
              side_effect=RuntimeError('forbidden lifecycle operation: ' + name)))
              for owner, name in ((native_oracle, 'image_bytes'),
                                  (native_oracle, 'run_checked'),
                                  (Path, 'write_text'), (Path, 'write_bytes'))]
    if operation == 'retired-cache' or module == 'tools.spatial_oracle.trigger_action_values':
        import pickle
        guards.extend(stack.enter_context(patch.object(owner, name,
                      side_effect=RuntimeError('forbidden cache operation: ' + name)))
                      for owner, name in ((native_oracle, 'configured_gamemd'),
                                          (Path, 'read_bytes'),
                                          (pickle, 'load'), (pickle, 'loads')))
    if module == 'tools.control_group_text_oracle':
        original_import = __import__
        def reject_optional_runtime(name, *args, **kwargs):
            if (name == 'tools.ai_base_building_oracle' or name == 'tools.native_oracle'
                    or name == 'unicorn' or name.startswith('unicorn.')):
                raise RuntimeError('forbidden optional runtime import: ' + name)
            return original_import(name, *args, **kwargs)
        stack.enter_context(patch('builtins.__import__', side_effect=reject_optional_runtime))
        guards.extend(stack.enter_context(patch.object(Path, name,
                      side_effect=RuntimeError('forbidden lifecycle operation: ' + name)))
                      for name in ('read_bytes', 'read_text'))
    if operation == 'import':
        importlib.import_module(module)
    else:
        sys.argv = [module, *(arguments or ['--help'])]
        try:
            runpy.run_module(module, run_name='__main__')
        except SystemExit as error:
            allowed = (2,) if operation == 'retired-cache' else (None, 0)
            if error.code not in allowed:
                raise
        else:
            if operation == 'retired-cache':
                raise AssertionError('retired cache setting must be rejected')
    for guard in guards:
        guard.assert_not_called()
'''


class OracleLifecycleTests(unittest.TestCase):
    def test_named_asset_inputs_exclude_unrequested_files_and_directories(self):
        from unittest.mock import patch
        from tools.rules_oracle.bridge_anim_inputs import read_asset_inputs
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            selected = root / 'dragon.shp'
            selected.write_bytes(b'named input')
            (root / 'audio.bag').write_bytes(b'unrequested')
            (root / 'private.json').write_bytes(b'unrequested')
            (root / 'subdirectory').mkdir()
            original = Path.read_bytes
            reads = []
            def guarded(path):
                self.assertEqual(path, selected)
                reads.append(path.name)
                return original(path)
            with patch.object(Path, 'read_bytes', guarded):
                self.assertEqual(read_asset_inputs(root, ()), {})
                self.assertEqual(read_asset_inputs(root, ('DRAGON.SHP',)), {'DRAGON.SHP': b'named input'})
            self.assertEqual(reads, ['dragon.shp'])

    def test_airburst_retained_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation, 'tools.projectile_oracle.airburst_retained', optimized)

    def check_lifecycle(self, operation, module, optimized, *, arguments=(), environment=None):
        command = [sys.executable] + (['-O'] if optimized else [])
        child_environment = absent_retail_environment()
        child_environment.update(environment or {})
        result = subprocess.run(
            command + ['-c', GUARDED_LIFECYCLE, operation, module, *arguments],
            cwd=ROOT, env=child_environment, capture_output=True,
            text=True, timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        if operation == 'help':
            options = (('--font', '--check', '--write')
                       if module == 'tools.control_group_text_oracle'
                       else ('--check', '--write', '--output'))
            for option in options:
                self.assertIn(option, result.stdout)
        return result

    def test_imports_are_inert_without_retail_in_normal_and_optimized_python(self):
        for optimized in (False, True):
            for module in PRODUCERS + HELPERS:
                with self.subTest(module=module, optimized=optimized):
                    self.check_lifecycle('import', module, optimized)

    def test_help_is_inert_without_retail_in_normal_and_optimized_python(self):
        for optimized in (False, True):
            for module in PRODUCERS:
                with self.subTest(module=module, optimized=optimized):
                    self.check_lifecycle('help', module, optimized)

    def test_fixture_checks_and_source_edits_fail_in_optimized_python(self):
        # A missing or repeated edit anchor, or a failed fixture check, stops the
        # producer even where `python -O` strips assert statements.
        script = (
            'from tools.native_oracle import OracleError, edited_source, require\n'
            'if "pass" not in edited_source(require, ("raise OracleError(message)", "pass")):\n'
            '    raise SystemExit("edit not applied")\n'
            'for attempt in (lambda: edited_source(require, ("condition", "")),\n'
            '                lambda: edited_source(require, ("absent anchor", "")),\n'
            '                lambda: require(False, "fixture")):\n'
            '    try:\n        attempt()\n    except OracleError:\n        continue\n'
            '    raise SystemExit("accepted")\n')
        result = subprocess.run([sys.executable, '-O', '-c', script], cwd=ROOT,
                                capture_output=True, text=True, timeout=60)
        self.assertEqual((result.returncode, result.stderr), (0, ''))

    def test_producer_asserts_never_execute_native_code_or_consume_rows(self):
        # `python -O` strips asserts, and with them any native call or row pop
        # inside one: a producer must use native_oracle.require instead.
        effects = {'invoke', 'call', 'run', 'emu_start', 'pop', 'cstring', 'light_constructor'}
        found = []
        for path in sorted((ROOT / 'tools').rglob('*.py')):
            if 'tests' in path.relative_to(ROOT).parts:
                continue
            for node in ast.walk(ast.parse(path.read_bytes(), str(path))):
                if not isinstance(node, ast.Assert):
                    continue
                for part in ast.walk(node.test):
                    name = getattr(getattr(part, 'func', None), 'attr',
                                   getattr(getattr(part, 'func', None), 'id', None))
                    if isinstance(part, ast.NamedExpr) or (isinstance(part, ast.Call)
                                                          and name in effects):
                        found.append(f'{path.relative_to(ROOT)}:{node.lineno}')
        self.assertEqual(found, [])

    def test_anim_translucency_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation, 'tools.spatial_oracle.anim_translucency',
                                         optimized)

    def test_flaming_guy_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation, 'tools.spatial_oracle.flaming_guy',
                                         optimized)

    def test_building_anim_translucency_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation,
                                         'tools.spatial_oracle.building_anim_translucency',
                                         optimized)
        for optimized in (False, True):
            with self.subTest(helper=True, optimized=optimized):
                self.check_lifecycle('import',
                                     'tools.spatial_oracle.building_anim_translucency_setup',
                                     optimized)

    def test_building_anim_detail_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation,
                                         'tools.spatial_oracle.building_anim_detail',
                                         optimized)
        for optimized in (False, True):
            with self.subTest(helper=True, optimized=optimized):
                self.check_lifecycle('import',
                                     'tools.spatial_oracle.building_anim_detail_setup',
                                     optimized)

    def test_squid_grapple_light_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation,
                                         'tools.spatial_oracle.squid_grapple_light',
                                         optimized)

    def test_building_flh_direct_import_and_help_are_inert(self):
        for operation in ('import', 'help'):
            for optimized in (False, True):
                with self.subTest(operation=operation, optimized=optimized):
                    self.check_lifecycle(operation,
                                         'tools.spatial_oracle.building_flh_direct',
                                         optimized)

    def test_explosion_rejects_retired_cache_before_inputs_deserialization_or_publication(self):
        module = 'tools.spatial_oracle.trigger_action_values'
        with tempfile.TemporaryDirectory() as directory:
            checkpoint = Path(directory) / 'untrusted.pickle'
            original = b'untrusted checkpoint must not be read'
            checkpoint.write_bytes(original)
            for optimized in (False, True):
                for option in ('--check', '--write', '--wr', '--wri'):
                    with self.subTest(optimized=optimized, option=option):
                        result = self.check_lifecycle(
                            'retired-cache', module, optimized,
                            arguments=('--do-explosion', option),
                            environment={'VERA20K_NATIVE_STATE_CACHE': directory},
                        )
                        self.assertIn('VERA20K_NATIVE_STATE_CACHE is no longer supported',
                                      result.stderr)
                        self.assertEqual(checkpoint.read_bytes(), original)

    def test_explosion_help_without_cache_never_reads_inputs_or_writes(self):
        for optimized in (False, True):
            with self.subTest(optimized=optimized):
                self.check_lifecycle(
                    'help', 'tools.spatial_oracle.trigger_action_values', optimized,
                    arguments=('--do-explosion', '--help'),
                    environment={'VERA20K_NATIVE_STATE_CACHE': ''},
                )


if __name__ == '__main__':
    unittest.main()
