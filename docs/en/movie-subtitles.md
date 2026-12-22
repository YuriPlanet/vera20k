---
layout: default
title: Movie subtitles
---

# Movie subtitles

VERA draws a movie's subtitle cue over the Bink frame with the game's own
bitmap font (`GAME.FNT` plus its bundled fallback faces for Hangul, Hanzi and
Thai). The text is measured and wrapped to a 640×255 band centred at the
bottom of the movie, then copied to the frame through a scissor rectangle —
the same path gamemd's `0x006C9D40`/`0x00433270` uses. Cues are read in order:
the interface language's `vera20k.<code>.subtitles.txt`, then the selected mod's
`subtitlemd.txt` (`subtitle.txt` in RA2 Mode), then the installation's copy,
then VERA's built-in English cues (see
[the i18n README](../../src/i18n/README.md)). Each source is consulted per
movie: one that does not name a movie never hides a lower source, so a mod
that leaves a movie out simply falls through. The built-in cues are the retail
movies' lines, so a movie the mod brings itself never gets them.

## Built-in English cues

English retail ships subtitle files that hold only the byte-order mark, so an
English install has no dialogue by default. VERA bundles proofread English
cues for every voiced cinematic as i18n data beside the language files:
`src/i18n/vera20k.en.builtin-subtitles-ra2.txt` (RA2, 75 movies) and
`vera20k.en.builtin-subtitles-md.txt` (YR, 55 movies), in the game's own
UTF-16 `subtitlemd.txt` format. `i18n_build.rs` compiles them in and
`i18n::builtin_english_subtitles` picks the table for the launch's edition.
They are a separate fallback from a language's own `subtitles.txt`: they are
consulted last, so a language pack's, the installation's or a mod's own cues
still win. The two editions name many of the same movies differently —
`A00_F00E` is Carville at the Pentagon in RA2 but the DEF-CON 2 briefing in
YR — so each mode reads its own table and they are never merged. These were
contributed for
[issue 6058](https://github.com/YuriPlanet/vera20k/issues/6058).

## Clipped glyph tops (issue 5381)

Fallback CJK glyphs rise a few pixels above the line box the game measures.
A scissor tight to that box cut the top rows off a single-line cue, most
visibly in Hangul. VERA widens the copy rectangle by `SUBTITLE_MARGIN`
(3 movie pixels) on all four sides, still clamped to the band, so those rows
survive. The text itself, its colour and its position are unchanged; only the
region copied onto the frame is larger.

## Optional dark outline

Retail paints each cue in one flat `R:G:B` colour, so dark colours such as
`0:0:255` over a dark frame, and pale text over a bright frame, are hard to
read. VERA can draw a one-movie-pixel black stroke behind the cue:

```ini
[VERA]
MovieSubtitleOutline=yes
```

`MovieSubtitleOutline=` defaults to `no`, so a stock profile looks exactly
like retail. Turning it on draws eight black offset passes under the coloured
one, all inside the same widened scissor. It is a presentation option only —
cue text, colour, timing and the subtitle file are untouched — and it applies
to every fullscreen movie, campaign intros included. The radar movie's cues
are HUD message rows, not drawn over the movie, and keep their own look.

## Reviewing the rendering offline

`subtitle-preview` renders the shipped Korean, Thai and Vietnamese cues
through that exact production path — production `BitFont`, the shared
`subtitle_draws` instance/scissor builder and `draw_clipped` — into a PNG
contact sheet, with no game install or window required:

```sh
cargo run --bin subtitle-preview -- --out target/subtitle-preview.png
```

Each row is one real cue; the six columns show the old tight copy, the fixed
widened copy, and the widened copy with the outline, each over a dark and a
light frame. A red line marks the scissor rectangle, so a reviewer can see
which glyph rows the old rectangle cut. A `.tsv` beside the PNG maps every
row to its language, movie, cue colour and text. This is a review tool, not a
game feature: the font is the bundled fallback set (`BitFont::without_fnt`),
so it runs on a bare checkout, and the browser build leaves it out.
