import copy
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock
from tools.spatial_federation.build_server import (check_metadata, check_smoke_events, seed_check,
                                                   SERVER, ADAPTER, CORE)
from tools.spatial_federation import build_server


class ServerBuildTests(unittest.TestCase):
    def fixture(self, workspace):
        names = [SERVER, ADAPTER, CORE, 'vera20k-play-cli', 'vera20k-sim-runtime', 'wgpu']
        paths = [workspace/'services/server/Cargo.toml', workspace/'crates/upstream-adapter/Cargo.toml',
                 workspace/'crates/core/Cargo.toml', workspace.parent/'src/play_cli/Cargo.toml',
                 workspace.parent/'src/sim/runtime_crate/Cargo.toml', workspace/'registry/wgpu/Cargo.toml']
        def dep(name, kind=None):
            return {'pkg': name, 'dep_kinds': [{'kind': kind, 'target': None}]}
        edges = [[dep(ADAPTER)], [dep('vera20k-play-cli')], [], [dep('vera20k-sim-runtime')],
                 [dep(CORE), dep('wgpu', 'dev')], []]
        return {'workspace_root': str(workspace), 'workspace_members': names[:2],
                'packages': [{'id': n, 'name': n, 'manifest_path': str(p)} for n,p in zip(names,paths)],
                'resolve': {'nodes': [{'id': n, 'deps': e} for n,e in zip(names,edges)]}}

    def test_resolved_independent_workspace_rejects_graphics_and_wrong_root(self):
        with tempfile.TemporaryDirectory() as d:
            workspace = Path(d)/'spatial'
            good = self.fixture(workspace)
            self.assertEqual(len(check_metadata(good, workspace)), 5)
            bad = copy.deepcopy(good)
            bad['resolve']['nodes'][4]['deps'][1]['dep_kinds'][0]['kind'] = 'build'
            with self.assertRaisesRegex(ValueError, 'graphical dependency'):
                check_metadata(bad, workspace)
            with self.assertRaisesRegex(ValueError, 'independent Spatial workspace'):
                check_metadata(good, workspace.parent)
            bad = copy.deepcopy(good)
            bad['resolve']['nodes'][0]['deps'].append({'pkg': CORE, 'dep_kinds': [{'kind': None}]})
            with self.assertRaisesRegex(ValueError, 'only through its adapter'):
                check_metadata(bad, workspace)

    def test_lock_seed_refuses_new_external_versions(self):
        def lock(version):
            return f'[[package]]\nname="some-registry"\nversion="{version}"\nsource="registry+https://example.com"\nchecksum="abc"\n'.encode()
        seed_check(lock('1'),lock('1'))
        with self.assertRaisesRegex(ValueError, 'unreviewed external package'):
            seed_check(lock('1'),lock('2'))

    def test_native_smoke_requires_read_only_state_and_single_tick(self):
        events = [{'event': event, 'observation': {'tick': tick, 'state_hash': digest}}
                  for event,tick,digest in [('ready',0,'a'),('state',0,'a'),('state',1,'b'),('finished',1,'b')]]
        events[0].update(schema='vera20k.play.v1', map='fixture', seed=17)
        def stream(): return '\n'.join(json.dumps(e) for e in events).encode()
        check_smoke_events(stream(),'fixture',17)
        events[2]['observation']['tick'] = 2
        with self.assertRaisesRegex(ValueError,'exactly once'):
            check_smoke_events(stream(),'fixture',17)
        events[2]['observation']['tick'] = 1
        events[1]['observation']['state_hash'] = 'c'
        with self.assertRaisesRegex(ValueError,'state request advanced'):
            check_smoke_events(stream(),'fixture',17)

    def test_run_capture_sets_utf8_env_and_decodes_unicode(self):
        captured = {}
        def fake_run(command, **kwargs):
            captured.update(kwargs)
            return subprocess.CompletedProcess(command, 0, stdout='✔ 中文')
        with mock.patch.object(build_server.subprocess, 'run', side_effect=fake_run), \
             mock.patch.object(build_server.console_io, 'safe_print'):
            output = build_server.run_capture(['python', '-c', 'pass'], Path('.'), text=True)
        self.assertEqual(output, '✔ 中文')
        self.assertEqual(captured['env']['PYTHONUTF8'], '1')
        self.assertEqual(captured['env']['PYTHONIOENCODING'], 'utf-8')
        self.assertEqual(captured['encoding'], 'utf-8')
        self.assertEqual(captured['errors'], 'replace')
