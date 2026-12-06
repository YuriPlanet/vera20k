"""Make a smaller copy of a Yuri's Revenge folder whose audio is Ogg Opus.

Every sound of both editions (the samples of each `audio.bag` and the WAV
entries beside it), every music track of `thememd.mix` and `THEME.MIX` and
every taunt becomes `<name>.opus`, which the game plays in place of the
original (docs/en/opus-audio.md). The sounds and music go back into the
archives they came from, rebuilt without the WAV data, so each edition finds
them exactly where it found the originals:

- YR sounds: `langmd.mix -> audiomd.mix`.
- RA2 sounds that differ from YR's (or that YR lacks): `language.mix ->
  audio.mix`. A RA2 launch mounts it first and YR's `audiomd.mix` after it,
  so a sample both editions share plays from the YR copy.
- Music: `thememd.mix` and `THEME.MIX`.
- Taunts: loose `Taunts/<name>.opus`.

Everything else of those archives stays. Files the game never opens
(installers, DLLs, manuals, the map editor, WOL and launcher files, and every
executable but `GAME.EXE` and `RA2.EXE`, whose red star icon the window takes)
are left out. Video archives are copied as they are.

    python3 -m tools.opus_pack --asset <asset binary> \\
        --src "<retail folder>" --out "<new folder>"

`asset` is this checkout's tool: `python -m tools.cargo_run -- build
--profile fast -p vera20k --bin asset`, then `python -m tools.cargo_run
--resolve asset --profile fast`. ffmpeg with libopus must be on PATH.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

# Opus rates (kbit/s, VBR). The originals are 22.05 kHz IMA ADPCM (sounds,
# mostly mono) and 22.05 kHz stereo IMA ADPCM (music), so nothing lies above
# 11 kHz. From 24 kbit/s up libopus keeps the whole 8-11 kHz band of a mono
# sample; these rates sit at twice that for sounds and at the commonly
# transparent 96 kbit/s for stereo music.
SOUND_KBPS = {1: 48, 2: 96}
MUSIC_KBPS = 96
RESAMPLE = 'aresample=48000:filter_size=128:phase_shift=12:cutoff=0.98'

# Archive edits: (archive file, nested archive or None, opus set).
YR_SOUNDS = ('langmd.mix', 'audiomd.mix')
RA2_SOUNDS = ('language.mix', 'audio.mix')
MUSIC_ARCHIVES = ('thememd.mix', 'THEME.MIX')
SOUND_INIS = ('soundmd.ini', 'evamd.ini', 'sound.ini', 'eva.ini')
THEME_INIS = ('thememd.ini', 'theme.ini')

# Never opened by the game (checked against the engine's file readers; see
# the report in the commit). Matched case-insensitively against the top level.
LEFT_OUT_DIRS = {'manuals', 'finalalert2', 'internet', 'html', 'rmcache'}
LEFT_OUT_SUFFIXES = {
    '.exe', '.dll', '.tlb', '.ico', '.lcf', '.dsk', '.doc', '.vdf', '.bmp',
    '.016', '.256', '.key', '.dat',
}
LEFT_OUT_NAMES = {
    'ddrawcompat.ini', 'ddrawcompat_license.txt', 'ipxemu license.txt',
    'ipxemu readme.txt', 'steam_appid.txt', 'launcher.txt', 'readme.txt',
    'tuc_credits_updated.txt',
}
LEFT_OUT_PATTERNS = (re.compile(r'mapinfo\d+\.txt'), re.compile(r'readmeyuri\d+\.txt'))
# Kept although their suffix is left out: the window takes its red star icon
# from them (`ICON_SOURCES` in src/app/window_icon.rs).
KEPT_NAMES = {'game.exe', 'ra2.exe'}


def left_out(relative: Path) -> bool:
    """Whether the game folder's `relative` path is left out of the copy."""
    name = relative.parts[0].lower()
    if name in LEFT_OUT_DIRS or len(relative.parts) > 1:
        return name in LEFT_OUT_DIRS
    if name in KEPT_NAMES:
        return False
    return (
        name in LEFT_OUT_NAMES
        or Path(name).suffix in LEFT_OUT_SUFFIXES
        or any(pattern.fullmatch(name) for pattern in LEFT_OUT_PATTERNS)
    )


def ini_tokens(text: str) -> set[str]:
    """Every value token of an INI, lowercased, as a candidate `<name>.wav`."""
    names = set()
    for line in text.splitlines():
        line = line.split(';', 1)[0]
        if '=' not in line:
            continue
        for token in re.split(r'[\s,]+', line.split('=', 1)[1]):
            token = token.strip().lstrip('$#~').lower()
            if token:
                names.add(token if token.endswith('.wav') else f'{token}.wav')
    return names


def run_json(command: list[str]) -> dict:
    result = subprocess.run(command, capture_output=True, text=True)
    try:
        report = json.loads(result.stdout)
    except json.JSONDecodeError:
        raise SystemExit(f'{command[1]} failed: {result.stdout}{result.stderr}')
    if result.returncode != 0:
        raise SystemExit(f'{command[1]} failed: {report}')
    return report


def find_case(folder: Path, name: str) -> Path:
    for entry in folder.iterdir():
        if entry.name.lower() == name.lower():
            return entry
    raise SystemExit(f'{folder} has no {name}')


def encode(source: Path, target: Path, kbps: int) -> None:
    subprocess.run(
        ['ffmpeg', '-v', 'error', '-y', '-i', str(source), '-af', RESAMPLE,
         '-c:a', 'libopus', '-b:a', f'{kbps}k', '-vbr', 'on',
         # A phone speaker may play stereo as mono; intensity stereo's phase
         # inversion would then cancel part of the sound.
         '-apply_phase_inv', '0',
         '-compression_level', '10', '-map_metadata', '-1',
         '-fflags', '+bitexact', '-flags:a', '+bitexact', str(target)],
        check=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--asset', required=True, type=Path)
    parser.add_argument('--src', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--work', type=Path, help='scratch folder (default: a temporary one)')
    parser.add_argument('--jobs', type=int, default=os.cpu_count() or 4)
    args = parser.parse_args(argv)
    if args.out.exists():
        raise SystemExit(f'{args.out} exists; name a new folder')
    asset = str(args.asset.resolve(strict=True))
    src = args.src.resolve(strict=True)
    out_resolved = args.out.resolve()
    if out_resolved == src or out_resolved.is_relative_to(src):
        raise SystemExit(f'{args.out} must not be inside {args.src}')
    with tempfile.TemporaryDirectory(dir=args.work) as work_name:
        work = Path(work_name)
        report = build(asset, src, args.out, work, args.jobs)
    print(json.dumps(report, indent=1))
    return 0


def build(asset: str, src: Path, out: Path, work: Path, jobs: int) -> dict:
    # 1. Candidate names of WAV entries: every value of the sound, EVA and
    #    theme INIs both editions read.
    names = set()
    theme_sounds = set()
    for ini in SOUND_INIS + THEME_INIS:
        run_json([asset, 'extract', ini, '--ra2-dir', str(src), '--out', str(work / 'ini')])
        text = (work / 'ini' / 'extract' / ini).read_text(encoding='latin-1')
        names |= ini_tokens(text)
        if ini in THEME_INIS:
            theme_sounds |= {
                match.lower().removesuffix('.wav')
                for match in re.findall(r'(?im)^\s*Sound\s*=\s*([^\s;]+)', text)
            }
    (work / 'names.txt').write_text('\n'.join(sorted(names)), encoding='utf-8')

    # 2. Decode every sound with the game's readers.
    def spec(archive: str, nested: str | None) -> str:
        path = str(find_case(src, archive))
        return f'{path}::{nested}' if nested else path

    sets = {
        'yr': spec(*YR_SOUNDS),
        'ra2': spec(*RA2_SOUNDS),
        **{archive: spec(archive, None) for archive in MUSIC_ARCHIVES},
    }
    exports = {}
    for key, archive in sets.items():
        exports[key] = run_json([asset, 'audio-export', archive, str(work / 'pcm' / key),
                                 '--names', str(work / 'names.txt')])
        if exports[key]['failed']:
            raise SystemExit(f'{archive}: could not decode {exports[key]["failed"]}')
        (work / f'{key}.drop').write_text('\n'.join(exports[key]['entries']), encoding='utf-8')

    # 3. Encode. A RA2 sample identical to YR's plays from YR's archive.
    jobs_list = []
    shared = []
    for key, export in exports.items():
        music = key in MUSIC_ARCHIVES
        (work / 'opus' / key).mkdir(parents=True)
        for sound in export['sounds']:
            pcm = work / 'pcm' / key / f'{sound["name"]}.wav'
            if key == 'ra2':
                twin = work / 'pcm' / 'yr' / pcm.name
                if twin.exists() and twin.read_bytes() == pcm.read_bytes():
                    shared.append(sound['name'])
                    continue
            if music and sound['name'] not in theme_sounds:
                raise SystemExit(f'{key}: {sound["name"]} is no [Themes] Sound=')
            kbps = MUSIC_KBPS if music else SOUND_KBPS[sound['channels']]
            jobs_list.append((pcm, work / 'opus' / key / f'{sound["name"]}.opus', kbps))
    taunts = find_case(src, 'Taunts')
    (work / 'taunts').mkdir()
    for wav in sorted(taunts.iterdir()):
        if wav.suffix.lower() == '.wav':
            jobs_list.append((wav, work / 'taunts' / f'{wav.stem}.opus', SOUND_KBPS[1]))
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        list(pool.map(lambda job: encode(*job), jobs_list))

    # 4. Copy the folder, leaving out what the game never opens. Nothing is
    #    written outside `out`, which did not exist; a run that stops leaves
    #    it incomplete, and the next run asks for a new folder.
    staging = out
    staging.mkdir(parents=True)
    left = []
    for path in sorted(src.rglob('*')):
        relative = path.relative_to(src)
        if left_out(relative) or (relative.parts[0].lower() == 'taunts' and path.suffix.lower() == '.wav'):
            if path.is_file():
                left.append(str(relative))
            continue
        target = staging / relative
        if path.is_dir():
            target.mkdir(parents=True, exist_ok=True)
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, target)
    for opus in sorted((work / 'taunts').iterdir()):
        shutil.copy2(opus, staging / taunts.name / opus.name)

    # 5. Rebuild the archives: the WAV data out, the Opus files in.
    def rebuild(archive_spec: str, output: Path, key: str) -> dict:
        return run_json([asset, 'mix-rebuild', archive_spec, str(output),
                         '--drop-list', str(work / f'{key}.drop'),
                         '--add-dir', str(work / 'opus' / key)])

    rebuilt = {}
    for key, (outer, nested) in (('yr', YR_SOUNDS), ('ra2', RA2_SOUNDS)):
        inner = work / nested
        rebuilt[nested] = rebuild(sets[key], inner, key)
        outer_path = find_case(src, outer)
        rebuilt[outer] = run_json([asset, 'mix-rebuild', str(outer_path),
                                   str(staging / outer_path.name), '--add', f'{nested}={inner}'])
    for archive in MUSIC_ARCHIVES:
        path = find_case(src, archive)
        rebuilt[archive] = rebuild(str(path), staging / path.name, archive)
    for name, result in rebuilt.items():
        if result['absent']:
            raise SystemExit(f'{name}: {result["absent"]} not found to drop')

    def size(folder: Path) -> int:
        return sum(f.stat().st_size for f in folder.rglob('*') if f.is_file())

    return {
        'source_bytes': size(src),
        'output_bytes': size(out),
        'encoded': len(jobs_list),
        'ra2_shared_with_yr': len(shared),
        'unnamed_entries_kept': {key: export['unnamed'] for key, export in exports.items()},
        'archives': {name: {k: v for k, v in result.items() if k in ('kept', 'added', 'bytes')}
                     for name, result in rebuilt.items()},
        'left_out': left,
    }


if __name__ == '__main__':
    sys.exit(main())
