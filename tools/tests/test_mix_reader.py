"""The pure-Python MIX reader and writer behind tools/movies_webm.py."""

from __future__ import annotations

import contextlib
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from tools import movies_webm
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
        self.assertEqual(replacement_name("intro.BiK", "mp4"), "intro.mp4")
        self.assertEqual(replacement_name("RENEGADE", "mp4"), "RENEGADE.mp4")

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


class MovieConversionTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.game = Path(folder.name)
        self.out = self.game / "converted"
        # The name search finds RENEGADE in this text without scanning campaign IDs.
        (self.game / "names.exe").write_bytes(b"RENEGADE")
        self.commands = []
        self.frames = 10

    def write_source(self, tracks: int) -> None:
        bink = struct.pack("<4sII28xI", b"BIKi", 0, 10, tracks)
        write_mix(self.game / "movmd03.mix", [(mix_id("RENEGADE.BIK"), bink),
                                             (mix_id("KEY.INI"), b"key")])

    def run_tool(self, args, **kwargs):
        if args[0] == "ffmpeg":
            self.commands.append(args)
            Path(args[-1]).write_bytes(args[-2].encode())
            return subprocess.CompletedProcess(args, 0)
        self.assertEqual(args[0], "ffprobe")
        return subprocess.CompletedProcess(args, 0, stdout=str(self.frames))

    def convert(self, *options: str) -> int:
        with (patch("tools.movies_webm.shutil.which", return_value="installed"),
              patch("tools.movies_webm.subprocess.run", side_effect=self.run_tool),
              contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO())):
            return movies_webm.main(["--game-dir", str(self.game), "--out", str(self.out), *options])

    def test_output_cannot_replace_the_game_archives(self) -> None:
        self.write_source(tracks=1)
        source = self.game / "movmd03.mix"
        original = source.read_bytes()
        for directory in (self.game, self.out / ".."):
            with self.subTest(directory=directory):
                self.out = directory
                with self.assertRaises(SystemExit) as error:
                    self.convert("--format", "mp4")
                self.assertEqual(error.exception.code, 2)
                self.assertEqual(source.read_bytes(), original)
                self.assertFalse((self.game / "cache").exists())
                self.assertEqual(self.commands, [])

    def test_output_format_selects_codecs_mix_ids_and_cache(self) -> None:
        self.write_source(tracks=1)
        for fmt, options, expected in [
            ("webm", [], ["libsvtav1", "4", "30", "libopus", "96k"]),
            ("mp4", ["--format", "mp4"], ["libx264", "medium", "20", "aac", "128k"]),
        ]:
            with self.subTest(fmt=fmt):
                self.assertEqual(self.convert(*options), 0)
                command = self.commands[-1]
                flags = ["-c:v", "-preset", "-crf", "-c:a", "-b:a"]
                self.assertEqual([command[command.index(k) + 1] for k in flags], expected)
                self.assertEqual(Path(command[-1]).suffix, "." + fmt)
                if fmt == "mp4":
                    self.assertIn("+faststart", command)
                    self.assertIn("scale=out_range=tv", command)
                    self.assertIn("48000", command)
                    self.assertNotIn("-svtav1-params", command)
                archive = MixArchive(self.out / "movmd03.mix")
                try:
                    entries = {e.id: archive.read(e) for e in archive.entries}
                finally:
                    archive.close()
                self.assertEqual(entries, {mix_id("RENEGADE." + fmt): fmt.encode(),
                                           mix_id("KEY.INI"): b"key"})
                summary = json.loads((self.out / "summary.json").read_text())
                self.assertEqual(summary["format"], fmt)
                self.assertEqual(self.convert(*options), 0)
        self.assertEqual(len(self.commands), 2)
        self.assertEqual({p.suffix for p in (self.out / "cache").iterdir()}, {".webm", ".mp4"})

    def test_mp4_frame_mismatch_never_replaces_existing_output(self) -> None:
        self.write_source(tracks=0)
        self.assertEqual(self.convert(), 0)
        archive = self.out / "movmd03.mix"
        previous = archive.read_bytes()
        self.frames = 9
        self.assertEqual(self.convert("--format", "mp4", "--preset", "fast", "--crf", "0"), 1)
        self.assertEqual(archive.read_bytes(), previous)
        self.assertFalse(list((self.out / "cache").glob("*.mp4")))
        command = self.commands[-1]
        self.assertNotIn("-c:a", command)
        self.assertEqual(command[command.index("-preset") + 1], "fast")
        self.assertEqual(command[command.index("-crf") + 1], "0")


if __name__ == "__main__":
    unittest.main()
