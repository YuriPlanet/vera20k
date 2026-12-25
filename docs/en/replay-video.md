---
layout: default
title: "Replay to video"
lang: en
---

# Replay to video

`--replay-video` renders one authored replay through the ordinary game renderer
and streams the composed frames to ffmpeg. It is a VERA20k tool mode, not a
retail switch and not a gameplay feature: no rule, INI key or network message
changes. The renderer is compiled only with the `video` feature, so the default
and shipping game binaries carry none of it:

```sh
cargo build --features video --bin vera20k
vera20k --replay-video \
  --replay replays/replay_tick20000_1795269539.vrep \
  --ra2-dir /path/to/ra2 \
  --out /path/to/match.mp4
```

The replay must be a self-contained diagnostic log with a `startup` block and a
completed endpoint — the same requirement as the visible `--replay` launch and
`--replay-verify`. Diagnostic-only segments cannot be rebuilt and are refused.
The recorded map is resolved beside the replay (or one folder above it) and
must match the startup's SHA-256; otherwise the retail maps folder is used.

## Options

| Option | Default | Meaning |
|---|---|---|
| `--replay <file>` | required | The replay to render, `.json` or `.vrep`. |
| `--ra2-dir <dir>` | required | Retail install with the rules and art the replay was recorded against. `RA2_DIR` is not read by this mode. |
| `--out <new.mp4>` | required | Absolute path to a new MP4. An existing file is never overwritten. Must be outside a source checkout. |
| `--width <px> --height <px>` | `1920 x 1080` | Hidden window and video size. Both must be even and at most 8192. |
| `--every <ticks>` | `3` | Recorded ticks between retained frames. Output rate is the replay's own tick rate divided by this number (45 Hz / 3 = 15 fps). Must divide the replay's tick rate exactly, so the audio track and the pictures cannot drift apart. |
| `--max-ticks <n>` | whole replay | Stop after `n` recorded ticks, for a quick check. |
| `--ffmpeg <program>` | `ffmpeg` | Encoder executable. It must accept raw BGRA frames on stdin. |
| `--full-map` | off | Fit the whole playable map in every frame, instead of following the recorded camera. Needs a zoom below the game's wheel floor, which only this tool build permits. |
| `--hide-ui` | off | Omit the sidebar, command bar, minimap, messages and other screen-fixed HUD. |
| `--hide-cursor` | off | Omit the in-game software cursor. Can be combined with `--hide-ui`. |

The encoder receives tight BGRA8 frames from the same GPU readback path the
shell captures use, and encodes H.264 with `yuv420p` and `-movflags +faststart`.
Every frame carries a watermark above the game's bottom command bar:
`VERA20K v<version> | https://github.com/YuriPlanet/vera20k` on the first line
and `replay: <file name>` on the second. It is drawn by ffmpeg's `drawtext` filter using the
fonts the engine already bundles — Noto Sans, or Noto Sans CJK when the file
name is not ASCII. The font and text are staged in a private temporary folder
that is removed when encoding ends; a name containing quotes or colons cannot
escape into the filter graph. The chosen `ffmpeg` must therefore include
`drawtext` (libfreetype). A missing filter fails the run rather than silently
producing an unmarked video.

`ffmpeg` is a runtime tool dependency only: it is resolved when the run starts,
not at build time. A missing or failing encoder ends the run with an error; the
partial MP4 is left in place for inspection.

The replay JSON carries commands and state hashes, not sound. The video's
audio is captured from the game itself: for a capture run the SFX and Theme
players move from the physical device to rodio offline mixers, and the PCM
they actually play during the replay is recorded and muxed into the MP4. The
audio service is driven by the replay's virtual tick clock, so the recorded
track shares the video's timeline even when rendering is slower than real
time. Both the clock and the number of PCM frames per tick are derived from
the exact tick count and tick rate, not from `1000 / tick_hz` truncated to
whole milliseconds, so the audio track and the frames stay aligned end to
end. If neither output device existed at startup the run stays silent.
The chosen `ffmpeg` must also support AAC encoding and raw `f32le` input.

For a complete replay, the run checks the recorded state hashes through the
production `ReplayPlayback` cursor after the final frame is read back and
before the encoder is closed, then logs the number of checkpoints, final tick
and final state hash. A mismatch ends the run rather than silently producing a
video of a different match. A `--max-ticks` preview stops before the recorded
endpoint and therefore has no endpoint check.

## Checks

`video` is a registered capability ([capabilities.md](capabilities.md)), so
the daily capability run compiles it. Its focused tests need the feature and
the app test group:

```sh
python -m tools.capability_tests build video
python -m tools.cargo_run -- test -p vera20k --lib --features video,tests-app app::diagnostics::replay_video::
```

