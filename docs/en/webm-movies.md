---
layout: default
title: "WebM movies"
lang: en
---

# WebM movies

VERA plays a WebM file (AV1 video, Opus audio) in place of a Bink movie of the
same name. gamemd plays only Bink. A package uses this to make the movies much
smaller: the retail movie archives hold 1,056 MB of Bink; as WebM they take
270 MB.

The original game has no `.webm` files, so with retail data nothing changes.

## Naming and lookup

The replacement of `NAME.BIK` is `NAME.webm`, found where the game finds its
other files: loose in the game folder or the mod's folder, or inside any MIX
archive the game mounts. Names are not case sensitive. The replacement is
looked for first; when it is missing, does not parse, or its first picture
does not decode (for example AV1 that is not 8-bit 4:2:0), the Bink file
plays, and with no Bink file of that name the movie is skipped.
This covers full-screen movies (intro, campaign briefings, sneak peeks) and
radar movies. The main menu's looping `ra2ts_l.bik`/`ra2ts_s.bik` still play
only from Bink, or from the HD copy an HD art pack brings while HD art is on
(docs/en/hd-art.md, "HD interface").

Yuri's Revenge and Red Alert 2 ship different movies under the same names
(`S01_F00E.BIK` in `movmd03.mix` is not the film in `MOVIES02.MIX`), and the
game mounts one family of movie archives or the other by edition. So convert
by archive: `tools/movies_webm.py` writes a `movmd03.mix`, `MOVIES01.MIX` and
`MOVIES02.MIX` whose entries are the originals' with every `NAME.BIK` replaced
by `NAME.webm`; drop them in place of the originals.

## The files

One video track, `V_AV1`, 8-bit 4:2:0, with a frame duration (ffmpeg writes
it); optionally one mono or stereo `A_OPUS` track. Blocks must be unlaced, as
`ffmpeg -f webm` writes them. Everything the Bink movie does still happens:
subtitles by frame number, the frame clock, skipping, looping and the end of
the movie. Opus audio is decoded at 48 kHz up to 750 ms ahead of the picture,
about as far ahead as a Bink file interleaves its audio.

```
ffmpeg -i A00_F00E.bik -map 0:v:0 -map 0:a:0 -c:v libsvtav1 -preset 4 -crf 30 \
  -pix_fmt yuv420p -fps_mode passthrough -c:a libopus -b:a 96k -f webm A00_F00E.webm
```

`python3 -m tools.movies_webm` does this for every movie of a game folder
(`--game-dir`, `--out`); see its docstring.

## Decoder

AV1 is decoded by `rav1d`, the Rust port of dav1d, built without assembly:
pure Rust on every platform, about 150 frames a second for a 800x600 movie
on one Apple M-series core (movies run at 15). The browser build has no AV1
decoder: it never opens a `.webm` file and plays the Bink movie. An
installation converted with `tools/movies_webm.py`, whose archives hold the
`.webm` files in place of the `.BIK` files, therefore plays no movies in the
browser.

## Online play

Movies are presentation only. A mod's `.webm` files, like its `.bik` files,
are left out of the mod comparison between players.
