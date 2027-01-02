---
layout: default
title: "WebM and MP4 movies"
lang: en
---

# WebM and MP4 movies

For a full-screen movie (intro, campaign briefing, sneak peek) or radar clip
named `NAME.BIK`, VERA tries these files in order.

1. `NAME.webm` with AV1 video and optional Opus audio on native builds.
2. `NAME.mp4` with H.264 video and optional AAC audio on Windows, macOS and
   Linux with FFmpeg installed.
3. `NAME.BIK` on every platform, including the browser.

## Naming and lookup

Put a replacement directly in the game or mod folder, or in a mounted MIX
archive. Names are case insensitive. If a file is missing, fails to parse or
cannot produce its first picture, VERA tries the next format. If none play,
VERA skips the movie. With original game files only, playback stays the same.

Keep the original frame rate and frame count so that subtitles still match.
Both formats use the Bink movie clock and support skipping and looping. The
player decodes audio at 48 kHz up to 750 ms ahead of the picture.

The main menu still needs `ra2ts_l.bik` or `ra2ts_s.bik`. With HD art enabled,
a pack can provide a silent [HD copy](hd-art.md#hd-interface) under
`interface/<hash>.webm` or `interface/<hash>.mp4`.

## WebM

Use one `V_AV1` video track, 8-bit 4:2:0, with a frame duration (ffmpeg writes
it) and optionally one mono or stereo `A_OPUS` track. Blocks must be unlaced, as
`ffmpeg -f webm` writes them. The retail movies take 270 MB as WebM, down
from 1,056 MB as Bink.

AV1 is decoded by `rav1d`, the Rust port of dav1d, built without assembly.
It decodes about 150 frames a second for an 800×600 movie on one Apple
M-series core (retail movies run at 15).

```sh
ffmpeg -i A00_F00E.bik -map 0:v:0 -map '0:a:0?' -c:v libsvtav1 -preset 4 -crf 30 \
  -pix_fmt yuv420p -fps_mode passthrough -c:a libopus -b:a 96k -f webm A00_F00E.webm
```

## MP4

Install `ffmpeg` and `ffprobe` with the [fd protocol](https://ffmpeg.org/ffmpeg-protocols.html#fd)
in the same directory. Add its absolute path to the game's `PATH`. VERA skips
the current working directory and relative entries. It writes a temporary
copy of the compressed MP4 and reads it through a seekable file descriptor,
so the index can be at either end of the file.

Use one H.264 video track, 8-bit 4:2:0, with even dimensions up to 4096×2160,
a constant rate of 1–120 frames per second and a recorded frame count.
B-frames are supported. The duration must match the video frame count.
With an optional mono or stereo AAC track, video must start at time zero.
The limits are one hour and 512 MiB per movie. HD interface files have a
separate 64 MiB limit.

```sh
ffmpeg -i A00_F00E.bik -map 0:v:0 -map '0:a:0?' -c:v libx264 -preset medium -crf 20 \
  -pix_fmt yuv420p -fps_mode passthrough -vf scale=out_range=tv -color_range tv \
  -c:a aac -ar 48000 -b:a 128k -movflags +faststart A00_F00E.mp4
```

VERA requests hardware decoding with `-hwaccel auto`. FFmpeg can use the CPU
when the device, driver or video profile rules out acceleration. If the first
picture fails, VERA retries in software before falling back to Bink.

## Converting archives

Yuri's Revenge and Red Alert 2 ship different movies under the same names
(`S01_F00E.BIK` in `movmd03.mix` is not the film in `MOVIES02.MIX`), and the
game mounts one family of movie archives or the other by edition. To preserve
that split, run the converter from the repository root with an output folder
separate from the game.

```sh
python3 -m tools.movies_webm --game-dir /path/to/game --out /path/to/output --format mp4
```

Omit `--format mp4` for WebM. The tool rebuilds the movie archives it finds
(`movmd03.mix`, `MOVIES01.MIX`, `MOVIES02.MIX`), replacing each named Bink
entry and checking the video frame count. Keep the original archives before
installing the converted copies. A converted archive alone leaves no Bink
fallback for the browser or other platforms without the selected decoder.

## Online play

Loose movie files with ASCII names (`.webm`, `.mp4`, `.bik`) are excluded from
[mod comparison](modding.md). MIX archives still need to match.
