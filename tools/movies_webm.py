"""Convert the game's Bink movies to AV1/Opus WebM or H.264/AAC MP4.

Reads the movie archives of a Yuri's Revenge folder (movmd03.mix, and Red
Alert 2's MOVIES01.MIX and MOVIES02.MIX) without changing them, names every
Bink entry and writes a new archive of the same name under --out. Each
`<NAME>.BIK` becomes `<NAME>.webm` or `<NAME>.mp4` (docs/en/webm-movies.md).
All other entries are copied unchanged. Keep the original archives for
platforms without the selected decoder.

Archives, not loose files: Yuri's Revenge and Red Alert 2 ship different
movies under the same names (S01_F00E.BIK is a different film in movmd03.mix
and in MOVIES02.MIX), and the game mounts one family or the other by edition.
Replacement archives keep that split; one folder of loose files cannot.

Names: a MIX stores only a hash of each name. Candidates are every
`[A-Z]NN_[A-Z]NN[A-Z]` / `[A-Z]NN_[A-Z]NN` + `.BIK` name (the campaign and
radar movie pattern, 13.5 million names) and every word in the game's
executables plus `.BIK` (RENEGADE, EMPRTRLR, WESTLOGO); KEY.INI names the
archives' key file. An entry no candidate matches is listed and kept as it is.

By default ffmpeg uses SVT-AV1 `-preset 4 -crf 30` and Opus at 96 kbit/s.
With --format mp4 it uses libx264 `-preset medium -crf 20` and AAC at
128 kbit/s. Each distinct Bink file is encoded once per format and settings.
The cache under `<out>/cache/` lets a stopped run resume. Each encode must
hold as many video frames as the Bink header says.

    python3 -m tools.movies_webm --game-dir DIR --out DIR --jobs 3
    python3 -m tools.movies_webm --game-dir DIR --out DIR --format mp4
    python3 -m tools.movies_webm --game-dir DIR --out DIR --names-only  # no encode

It reads only the game folder it is given and writes only under --out.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import shutil
import string
import struct
import subprocess
import sys
import tempfile
import zlib
from dataclasses import dataclass
from pathlib import Path

from tools.mix_reader import MixArchive, crc_engine, mix_id, write_mix

ARCHIVES = ("movmd03.mix", "MOVIES01.MIX", "MOVIES02.MIX")
EXTRA_NAMES = ("KEY.INI",)
X264_PRESETS = ("ultrafast", "superfast", "veryfast", "faster", "fast", "medium",
                "slow", "slower", "veryslow", "placebo")


def replacement_name(bink_name: str, fmt: str = "webm") -> str:
    """Match the engine's replacement lookup for a Bink name or a bare stem."""
    stem = bink_name[:-4] if bink_name.lower().endswith(".bik") else bink_name
    return f"{stem}.{fmt}"


def find_file(folder: Path, name: str) -> Path | None:
    for entry in folder.iterdir():
        if entry.name.lower() == name.lower() and entry.is_file():
            return entry
    return None


def executable_words(folder: Path) -> set[str]:
    words: set[str] = set()
    for entry in folder.iterdir():
        if entry.suffix.lower() == ".exe" and entry.is_file():
            for match in re.finditer(rb"[A-Za-z0-9_\-]{3,16}", entry.read_bytes()):
                words.add(match.group().decode("ascii").upper())
    return words


def resolve_names(wanted: set[int], folder: Path) -> dict[int, list[str]]:
    """Unsigned id -> every candidate name hashing to it."""
    found: dict[int, list[str]] = {}

    def offer(name: str) -> None:
        crc = crc_engine(name.encode("ascii"))
        if crc in wanted and name not in found.setdefault(crc, []):
            found[crc].append(name)

    for word in executable_words(folder):
        offer(f"{word}.BIK")
    for name in EXTRA_NAMES:
        offer(name)
    remaining = wanted - set(found)
    if not remaining:
        return {crc: names for crc, names in found.items() if names}
    letters = string.ascii_uppercase.encode()
    suffixes = [b""] + [bytes([c]) for c in letters]
    for first in letters:
        for side in range(100):
            prefix = bytes([first]) + f"{side:02d}_".encode()
            for kind in letters:
                for number in range(100):
                    body = prefix + bytes([kind]) + f"{number:02d}".encode()
                    for suffix in suffixes:
                        name = body + suffix + b".BIK"
                        r = len(name) % 4
                        padded = name + (bytes([r]) + bytes([name[-r]]) * (3 - r) if r else b"")
                        crc = zlib.crc32(padded)
                        if crc in remaining:
                            text = name.decode()
                            if text not in found.setdefault(crc, []):
                                found[crc].append(text)
    return {crc: names for crc, names in found.items() if names}


@dataclass
class Movie:
    archive: str
    entry_id: int
    name: str | None
    data: bytes

    @property
    def is_bink(self) -> bool:
        return self.data[:3] == b"BIK"

    @property
    def frames(self) -> int:
        return struct.unpack_from("<I", self.data, 8)[0]

    @property
    def audio_tracks(self) -> int:
        return struct.unpack_from("<I", self.data, 40)[0]

    @property
    def digest(self) -> str:
        return hashlib.sha256(self.data).hexdigest()


def video_frames(path: Path) -> int:
    result = subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "v:0", "-count_packets",
         "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", str(path)],
        check=True, capture_output=True, text=True)
    return int(result.stdout.strip())


def encode(movie: Movie, cache: Path, preset: int | str, crf: int, audio_rate: str,
           fmt: str = "webm") -> Path:
    mp4 = fmt == "mp4"
    rate_tag = re.sub(r"[^A-Za-z0-9_-]", "_", audio_rate)
    target = cache / f"{movie.digest[:24]}_p{preset}_c{crf}_{rate_tag}.{fmt}"
    if target.exists():
        return target
    with tempfile.TemporaryDirectory(dir=cache) as work:
        source = Path(work) / "in.bik"
        source.write_bytes(movie.data)
        output = Path(work) / f"out.{fmt}"
        command = ["ffmpeg", "-nostdin", "-v", "error", "-y", "-i", str(source),
                   "-map", "0:v:0", "-c:v", "libx264" if mp4 else "libsvtav1",
                   "-preset", str(preset), "-crf", str(crf), "-pix_fmt", "yuv420p",
                   "-fps_mode", "passthrough"]
        if mp4:
            # A full-range BIKk otherwise produces yuvj420p even with -pix_fmt yuv420p.
            command += ["-vf", "scale=out_range=tv", "-color_range", "tv", "-movflags", "+faststart"]
        else:
            command += ["-svtav1-params", "lp=4"]
        if movie.audio_tracks:
            command += ["-map", "0:a:0", "-c:a", "aac" if mp4 else "libopus", "-b:a", audio_rate]
            if mp4:
                command += ["-ar", "48000"]
        command += ["-f", fmt, str(output)]
        result = subprocess.run(command, capture_output=True, text=True)
        if result.returncode != 0:
            raise RuntimeError(f"ffmpeg failed for {movie.name}: {result.stderr[-2000:]}")
        frames = video_frames(output)
        if frames != movie.frames:
            raise RuntimeError(f"{movie.name}: {frames} video frames, Bink has {movie.frames}")
        os.replace(output, target)
    return target


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--game-dir", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--format", choices=("webm", "mp4"), default="webm",
                        help="WebM (AV1/Opus, default) or MP4 (H.264/AAC)")
    parser.add_argument("--preset", help="SVT-AV1 integer (4) or x264 preset name (medium)")
    parser.add_argument("--crf", type=int, help="default 30 for WebM, 20 for MP4")
    parser.add_argument("--audio-bitrate", help="default 96k for WebM, 128k for MP4")
    parser.add_argument("--names-only", action="store_true",
                        help="resolve and list names, encode nothing")
    args = parser.parse_args(argv)
    if not args.names_only:
        out = args.out.resolve()
        if out.is_dir() and args.game_dir.is_dir() and out.samefile(args.game_dir):
            parser.error("--out must be separate from --game-dir to preserve the original MIX files")
    if args.format == "mp4":
        preset = args.preset or "medium"
        if preset not in X264_PRESETS:
            parser.error(f"MP4 --preset must be one of {', '.join(X264_PRESETS)}")
    else:
        try:
            preset = int(args.preset) if args.preset is not None else 4
        except ValueError:
            parser.error("WebM --preset must be an integer")
    crf = args.crf if args.crf is not None else (20 if args.format == "mp4" else 30)
    audio_rate = args.audio_bitrate or ("128k" if args.format == "mp4" else "96k")

    for tool in ("ffmpeg", "ffprobe"):
        if not args.names_only and shutil.which(tool) is None:
            parser.error(f"{tool} is not on PATH")

    archives: dict[str, list[Movie]] = {}
    original_bytes: dict[str, int] = {}
    for archive_name in ARCHIVES:
        path = find_file(args.game_dir, archive_name)
        if path is None:
            print(f"missing {archive_name}; skipped", file=sys.stderr)
            continue
        mix = MixArchive(path)
        archives[path.name] = [Movie(path.name, entry.id, None, mix.read(entry))
                               for entry in mix.entries]
        original_bytes[path.name] = path.stat().st_size
        mix.close()
    if not archives:
        parser.error(f"no movie archive in {args.game_dir}")

    wanted = {movie.entry_id & 0xFFFFFFFF for movies in archives.values() for movie in movies}
    names = resolve_names(wanted, args.game_dir)
    ambiguous = {f"{crc:08X}": found for crc, found in names.items() if len(found) > 1}
    if ambiguous:
        print(f"ambiguous names, refusing: {ambiguous}", file=sys.stderr)
        return 1
    unmatched = []
    for movies in archives.values():
        for movie in movies:
            found = names.get(movie.entry_id & 0xFFFFFFFF)
            movie.name = found[0] if found else None
            if movie.is_bink and (movie.name is None or not movie.name.endswith(".BIK")):
                unmatched.append(f"{movie.archive}:{movie.entry_id & 0xFFFFFFFF:08X}")

    binks = [movie for movies in archives.values() for movie in movies
             if movie.is_bink and movie.name and movie.name.endswith(".BIK")]
    if args.names_only:
        for movie in binks:
            print(f"{movie.archive}\t{movie.name}\t{len(movie.data)}\t{movie.frames}")
        print(json.dumps({"bink_entries": len(binks), "unmatched": unmatched}))
        return 0 if not unmatched else 1

    cache = args.out / "cache"
    cache.mkdir(parents=True, exist_ok=True)
    distinct = {movie.digest: movie for movie in binks}
    print(f"{len(binks)} Bink entries, {len(distinct)} distinct; encoding with {args.jobs} jobs")
    encoded: dict[str, Path] = {}
    failures = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = {pool.submit(encode, movie, cache, preset, crf, audio_rate, args.format): digest
                   for digest, movie in sorted(distinct.items(),
                                               key=lambda item: -len(item[1].data))}
        for done, future in enumerate(concurrent.futures.as_completed(futures), 1):
            digest = futures[future]
            try:
                encoded[digest] = future.result()
                print(f"[{done}/{len(futures)}] {distinct[digest].name} "
                      f"{len(distinct[digest].data)} -> {encoded[digest].stat().st_size}",
                      flush=True)
            except Exception as error:  # report every failure, then stop
                failures.append(str(error))
                print(f"[{done}/{len(futures)}] FAILED {error}", file=sys.stderr, flush=True)
    if failures:
        return 1

    summary = {"format": args.format, "archives": {}, "bink_entries": len(binks),
               "distinct_binks": len(distinct), "unmatched": unmatched}
    for archive_name, movies in archives.items():
        entries = []
        for movie in movies:
            if movie.is_bink and movie.name and movie.name.endswith(".BIK"):
                entries.append((mix_id(replacement_name(movie.name, args.format)),
                                encoded[movie.digest].read_bytes()))
            else:
                entries.append((movie.entry_id, movie.data))
        target = args.out / archive_name
        partial = target.with_name(target.name + ".partial")
        write_mix(partial, entries)
        os.replace(partial, target)
        summary["archives"][archive_name] = {
            "entries": len(movies),
            "bink_bytes": sum(len(m.data) for m in movies if m.is_bink),
            "original_bytes": original_bytes[archive_name],
            "new_bytes": target.stat().st_size,
        }
    summary["original_bytes"] = sum(a["original_bytes"] for a in summary["archives"].values())
    summary["new_bytes"] = sum(a["new_bytes"] for a in summary["archives"].values())
    (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return 0 if not unmatched else 1


if __name__ == "__main__":
    sys.exit(main())
