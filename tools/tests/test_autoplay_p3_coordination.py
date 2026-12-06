"""P3 runner checks; not a substitute for native combat tests."""
from pathlib import Path
import unittest
from tools import autoplay_benchmark as b

class P3Tests(unittest.TestCase):
    def receipt(self, profile='Original', mode='true', difficulty='Hard'):
        return (f'autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n'
                f'autoplay-match: ai_profile house=Computer1 human=false profile={profile} difficulty={difficulty}\n'
                f'auto play: p3_standoff_policy enabled={mode}\n')

    def test_profile_commands(self):
        c=dict(seed=21020,map='Deadman.mmx',local='cuba',opponent='yuri')
        for profile in ('original','vera'):
            cmd=b.command(Path('match'),Path('retail'),c,b.CONFIG,profile)
            self.assertIn('--profile-receipt',cmd)
            self.assertEqual('--original-ai' in cmd,profile=='original')
        self.assertNotIn('--profile-receipt',b.command(Path('match'),Path('retail'),c,b.CONFIG))

    def test_native_profile_and_mode_verified(self):
        row=b.native_profile_receipt(self.receipt(),'original','1')
        self.assertTrue(row['profile_verified']);self.assertTrue(row['p3_policy_verified'])
        self.assertFalse(b.native_profile_receipt(self.receipt(),'vera','1')['profile_verified'])
        self.assertFalse(b.native_profile_receipt(self.receipt(),'original','0')['p3_policy_verified'])
        self.assertFalse(b.native_profile_receipt(self.receipt(difficulty='Easy'),'original','1')['profile_verified'])
        self.assertFalse(b.native_profile_receipt('','original','1')['profile_verified'])
        self.assertFalse(b.native_profile_receipt('','original','1')['p3_policy_verified'])
        self.assertTrue(b.native_profile_receipt(self.receipt('Vera','false'),'vera','0')['profile_verified'])

    def test_conflicting_mode_rejected(self):
        self.assertFalse(b.native_profile_receipt(self.receipt()+'auto play: p3_standoff_policy enabled=false\n','original','1')['p3_policy_verified'])

    def identity(self,policy='0',profile='original',binary='same'):
        return dict(config=b.CONFIG,retail_inputs={'rulesmd.ini':'hash'},jobs=1,platform='win32',cpu_count=8,runner_sha256='runner',ai_profile=profile,binary_sha256=binary,performance_env={'AUTOPLAY_P3_STANDOFF':policy,'AUTOPLAY_TRACE':None})

    def test_ab_only_allows_explicit_single_policy_change(self):
        a,c=self.identity(),self.identity('1')
        b.validate_pair_identity(a,c,p3_ab=True)
        with self.assertRaisesRegex(ValueError,'performance_env'): b.validate_pair_identity(a,c)
        with self.assertRaisesRegex(ValueError,'before=0'): b.validate_pair_identity(c,a,p3_ab=True)
        with self.assertRaisesRegex(ValueError,'binary hash'): b.validate_pair_identity(a,self.identity('1',binary='other'),p3_ab=True)
        with self.assertRaisesRegex(ValueError,'opponent AI profile'): b.validate_pair_identity(a,self.identity('1',profile='vera'),p3_ab=True)
        c['performance_env']['AUTOPLAY_TRACE']='42'
        with self.assertRaisesRegex(ValueError,'performance_env'): b.validate_pair_identity(a,c,p3_ab=True)

    def test_legacy_profile_marker(self):
        a,c=self.identity(),self.identity();a['original_ai']='1'
        with self.assertRaisesRegex(ValueError,'opponent AI profile'): b.validate_pair_identity(a,c)

    def test_sample_counts_not_shots(self):
        self.assertIsNone(b.diagnostics('')['p3_standoff_samples'])
        base=self.receipt();self.assertEqual(b.diagnostics(base)['p3_standoff_samples'],0)
        row=b.diagnostics(base+'auto play: p3_standoff_sample tick=150 eligible_pairs=2\n'+'auto play: p3_standoff_sample tick=300 eligible_pairs=5\n'+'auto play: stable_u20_psychic_escape tick=301 actor=4\n'+'auto play: u28_counter_commitment tick=450 target=2\n')
        self.assertEqual(tuple(row[k] for k in b.P3_FIELDS),(2,5,1,1))

    def test_manifest(self):
        data,cases=b.load_manifest(b.ROOT/'autoplay/benchmarks/p3-field15.json','all')
        self.assertEqual(len(cases),15);self.assertEqual(len(data['suites']['smoke']),3);self.assertEqual(len(data['suites']['dev']),7)
        self.assertIn(21020,data['suites']['smoke'])
