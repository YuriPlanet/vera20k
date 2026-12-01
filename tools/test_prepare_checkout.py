"""Regression checks for the retail-asset preflight, including CSF language identity."""
import hashlib
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import prepare_checkout


class AssetPreflightTests(unittest.TestCase):
    def test_csf_hash_helpers(self):
        # The pinned hash comes from the input oracle, not from a retail install.
        pinned = prepare_checkout.oracle_csf_sha256()
        self.assertIsInstance(pinned, str)
        self.assertEqual(len(pinned), 64)

        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            self.assertIsNone(prepare_checkout.physical_csf_sha256(folder))
            (folder / prepare_checkout.CSF_NAME).write_bytes(b'physical csf bytes')
            self.assertEqual(
                prepare_checkout.physical_csf_sha256(folder),
                hashlib.sha256(b'physical csf bytes').hexdigest(),
            )

    def test_report_flags_a_language_mismatch_as_an_asset_issue(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            game = root / 'game'
            game.mkdir()
            (game / 'ra2md.mix').write_bytes(b'mix')
            (game / 'gamemd.exe').write_bytes(b'exe')
            (game / prepare_checkout.CSF_NAME).write_bytes(b'foreign language csf')
            with patch.dict(os.environ, {'RA2_DIR': str(game)}):
                lines, _ = prepare_checkout.report(root, root)
            text = '\n'.join(lines)
            # The report must name the mismatch and say it is assets, not code,
            # so a full-suite failure is not mistaken for a regression.
            self.assertIn(prepare_checkout.CSF_NAME, text)
            self.assertIn('differs from the oracle', text)
            self.assertIn('fail on asset identity, not on code', text)

    def test_report_accepts_the_pinned_language(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            game = root / 'game'
            game.mkdir()
            (game / 'ra2md.mix').write_bytes(b'mix')
            (game / 'gamemd.exe').write_bytes(b'exe')
            (game / prepare_checkout.CSF_NAME).write_bytes(b'pinned csf')
            actual = hashlib.sha256(b'pinned csf').hexdigest()
            with patch.object(prepare_checkout, 'oracle_csf_sha256', return_value=actual), \
                 patch.dict(os.environ, {'RA2_DIR': str(game)}):
                lines, _ = prepare_checkout.report(root, root)
            self.assertIn(f'{actual} matches the pinned retail language', '\n'.join(lines))


if __name__ == '__main__':
    unittest.main()
