"""The opus package's file choice and WAV name candidates."""

from __future__ import annotations

from pathlib import Path
import unittest

from tools.opus_pack import ini_tokens, left_out


class OpusPackTest(unittest.TestCase):
    def test_every_ini_value_is_a_wav_candidate(self) -> None:
        text = (
            '[GISelect]\n'
            'Sounds= igisea $igiseb, #igisec ; igisex\n'
            '[EVA_UnitLost]\nAllied=ceva064\n'
            '[Intro]\nSound=Drok.wav\n'
            '; Sounds=commented\n'
        )
        self.assertEqual(
            ini_tokens(text),
            {'igisea.wav', 'igiseb.wav', 'igisec.wav', 'ceva064.wav', 'drok.wav'},
        )

    def test_game_data_stays_and_installer_files_go(self) -> None:
        for name in ('ra2md.mix', 'MOVIES01.MIX', 'RA2MD.INI', 'Dustbowl.mmx',
                     'Ice_Age.yro', 'Taunts/TAUAM01.opus', 'langmd.mix',
                     'Game.EXE', 'RA2.EXE'):
            self.assertFalse(left_out(Path(name)), name)
        for name in ('gamemd.exe', 'RA2MD.EXE', 'BINKW32.DLL', 'RA2.ICO', 'README.DOC',
                     'Manuals', 'Manuals/Yuri_s Revenge - English - Manual.pdf',
                     'FinalAlert2/FinalAlert2YR.exe', 'Internet/WOLAPI.dll',
                     'MAPINFO10.TXT', 'readmeyuri1.txt', 'DDrawCompat.ini', 'Woldata.key'):
            self.assertTrue(left_out(Path(name)), name)


if __name__ == '__main__':
    unittest.main()
