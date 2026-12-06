"""The pure-Python MIX reader and writer behind tools/movies_webm.py."""

from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest

from tools.mix_reader import Blowfish, MixArchive, crc_engine, mix_id, write_mix
from tools.movies_webm import replacement_name


class MixReaderTest(unittest.TestCase):
    def test_crc_engine_matches_native_execution(self) -> None:
        # gamemd 0x004A1DE0 under the Unicorn runner (src/assets/mix_hash.rs).
        self.assertEqual(crc_engine(b"Network"), 0x70CAA741)
        self.assertEqual(crc_engine(b"RandomMap"), 0x1597B573)

    def test_mix_ids_are_signed_and_case_blind(self) -> None:
        self.assertEqual(mix_id("rules.ini"), mix_id("RULES.INI"))
        self.assertLess(mix_id("RULES.INI"), 0)  # 0xF025A96C read as i32

    def test_blowfish_decrypts_schneiers_vectors(self) -> None:
        # Eric Young's Blowfish test vectors (key, plaintext, ciphertext).
        for key, plain, cipher in [
            ("0000000000000000", "0000000000000000", "4EF997456198DD78"),
            ("FFFFFFFFFFFFFFFF", "FFFFFFFFFFFFFFFF", "51866FD5B85ECB8A"),
            ("0123456789ABCDEF", "1111111111111111", "61F9C3802281B096"),
        ]:
            decrypted = Blowfish(bytes.fromhex(key)).decrypt(bytes.fromhex(cipher))
            self.assertEqual(decrypted.hex().upper(), plain)

    def test_written_archive_reads_back_sorted_by_signed_id(self) -> None:
        entries = [(mix_id("A00_F00E.webm"), b"movie"), (mix_id("KEY.INI"), b"key"),
                   (5, b""), (-7, b"negative")]
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "movmd03.mix"
            write_mix(path, entries)
            archive = MixArchive(path)
            ids = [entry.id for entry in archive.entries]
            self.assertEqual(ids, sorted(entry_id for entry_id, _ in entries))
            read = {entry.id: archive.read(entry) for entry in archive.entries}
            archive.close()
        self.assertEqual(read, dict(entries))

    def test_duplicate_ids_are_refused(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaises(ValueError):
                write_mix(Path(folder) / "x.mix", [(1, b"a"), (1, b"b")])

    def test_replacement_names_follow_the_engine(self) -> None:
        self.assertEqual(replacement_name("A00_F00E.BIK"), "A00_F00E.webm")
        self.assertEqual(replacement_name("RENEGADE"), "RENEGADE.webm")

    @unittest.skipUnless(os.environ.get("RA2_DIR"), "requires RA2_DIR")
    def test_retail_movie_archive_index_decrypts(self) -> None:
        folder = Path(os.environ["RA2_DIR"])
        path = next((p for p in folder.iterdir() if p.name.lower() == "movmd03.mix"), None)
        if path is None:
            self.skipTest("no movmd03.mix")
        archive = MixArchive(path)
        intro = next(e for e in archive.entries if e.id == mix_id("A00_F00E.BIK"))
        self.assertEqual(archive.read(intro)[:4], b"BIKi")
        archive.close()


if __name__ == "__main__":
    unittest.main()
