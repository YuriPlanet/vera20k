# Play a skirmish from the CLI

`vera20k-play` starts an offline Yuri’s Revenge skirmish using the headless
scenario loader. It needs the local retail game files. Its process has no
window, graphics adapter, audio device or network listener.

```sh
python3 -m tools.cargo_run -- build --profile fast -p vera20k-core --bin vera20k-play
play_bin=$(python3 -m tools.cargo_run --resolve vera20k-play --profile fast)
"$play_bin" --map Dustbowl.mmx --opponents 1 --difficulty normal --seed 0x5eed
```

Use `--ra2-dir DIR`, `RA2_DIR` or `[Paths] GameDir` in `VERA.INI` to select
retail files, in that order. `--map` accepts a name in the retail game or a
loose map from the local filesystem. `--opponents` accepts 0–7, subject to the
map’s available starts. `--script FILE` streams requests from a file.
`--max-ticks N` caps committed ticks for a bounded run.

`--spectate` has the local player watch, as Skirmish's Observer does: the
opponents play each other, so it needs `--opponents 2` or more, each on a start
of its own. The local house holds nothing and takes no order; `tick` runs the
match, and it ends with `finished` and `match_ended` when one opponent is left.

```sh
"$play_bin" --map Dustbowl.mmx --opponents 2 --difficulty hard --spectate --max-ticks 40000
```

`--bot N=FILE` has the bot module `FILE` play opponent `N` (1–7) instead of the game's AI
([bot seats](../../docs/en/rfcs/0001-wasm-extension-modules.md#6j-bot-seats)). Every bot file must
be in one folder, which the run uses as its Bots folder. With `--spectate`, two bots play each other
and `finished` reports the final state hash:

```sh
"$play_bin" --map Dustbowl.mmx --opponents 2 --spectate --bot 1=bots/rush.wasm --bot 2=bots/armor.wasm
```


## Expanded roster (opt-in)

`--roster-file FILE` starts from a version-1 JSON expanded roster instead of
`--opponents`. It admits exactly one human seat and 0–119 native AI seats
(120 total), each mapped to its unique native Skirmish player row and native
House: the human is row/House 0, AI seat `i` is row/House `i+1`
(`Computer<i+1>`), followed by Neutral/Special and six reserved House slots
inside the 128-slot House space. It is a separate document and never changes
the legacy `--opponents 0..7` flags, their errors, Classic defaults or wire.

```json
{
  "version": 1,
  "human": {
    "seat": "human",
    "controller": "human",
    "country": "America",
    "start": 0
  },
  "ai": [
    {
      "seat": "ai-1",
      "controller": "ai",
      "difficulty": "normal",
      "country": "Russia",
      "start": 1
    }
  ]
}
```

- `version` must be `1`.
- `seat` is a unique key of 1–64 ASCII bytes (`A-Z`, `a-z`, `0-9`, `_`, `-`, `.`);
  uniqueness is ASCII case-insensitive.
- `controller` is `human` for the human seat and `ai` for every AI seat.
  Observers, spectating dummies and bot/mod-AI controllers are refused.
- `difficulty` is required for an AI seat (`easy`, `normal`, `hard`, `vera`)
  and forbidden on the human seat. The resulting Houses keep the real native
  AI controller (Original for Easy/Normal/Hard, Adaptive for Vera).
- `country` accepts a stock country name (`America`, `Korea`, `France`,
  `Germany`, `GreatBritain`, `Libya`, `Iraq`, `Cuba`, `Russia`, `Yuri`) or
  index 0–9. Other countries are refused by version 1.
- `start` is an explicit waypoint index. Seat starts must be unique and cover
  `0..seat_count-1`; the map must author those starts (for example
  `python -m tools.scale_map wide.map --size 512 --starts 120`). No random or
  out-of-range start is silently reassigned.
- Optional `color` (0–7) and `team` (0–14) are checked. Defaults leave teams
  unset and reuse the retail colour palette (human 0, AI cycles 1–7), because
  120 distinct lobby colours do not exist.

The file is read from the path given after `--roster-file` (relative paths
resolve from the process working directory) and is bounded to 256 KiB.
`--roster-file` cannot be combined with `--opponents`, `--difficulty`,
`--spectate` or `--bot`; those legacy flags keep their old behavior and
errors. Startup validates the checked seats, counts and native launch rows
before the map loads. The same checked launch builder is used by the spatial
server (`vera20k-spatial-server --roster-file FILE`).

## Spatial compute (opt-in)

`--spatial-mode classic|ordinary|serial|parallel` and
`--spatial-tile 8..512` opt the session into per-session spatial execution
before the first tick. `classic`/`ordinary` is the unchanged default;
`serial` and `parallel` use tile side 64 unless `--spatial-tile` is given.
`--spatial-tile` is refused on the classic path instead of being ignored.
The spatial server exposes the same flags. The legacy `VERA20K_SPATIAL_*`
environment variables remain independent development switches; an explicit
per-session flag takes the product path through
`Simulation::set_spatial_compute_mode`.

## Agent protocol

Read the `ready` event and check its `schema` (`vera20k.play.v1`). Its
`observation` includes the first roster and the local house. Send one UTF-8
JSON object per line on standard input, then read one flushed response on
standard output. Blank lines are ignored. Each request can occupy at most
64 KiB including the newline. Startup and I/O errors go to standard error.

An agent can look up its MCV in `observation.units`, use the returned `id` in
an order, then step the match and examine the resulting roster. The example
ID below is a placeholder and depends on the map and seed.

```jsonl
{"cmd":"state"}
{"cmd":"order","order":{"action":"deploy","unit":2182}}
{"cmd":"tick","ticks":60}
{"cmd":"build_options"}
{"cmd":"order","order":{"action":"build","type_name":"GAPOWR"}}
{"cmd":"tick","ticks":400}
{"cmd":"placement","type_name":"GAPOWR","x":81,"y":33}
```

`order` returns `queued` at the current tick. The simulation decides whether
the order takes effect when it dispatches it. Check the later observation to
verify the result. Several orders can be queued before advancing. Only
`tick` advances the match, in batches of 1–4096 ticks. Time stays paused while
the process waits for the next request. The CLI keeps the current match in
memory and streams responses without accumulating a transcript.

| Request | Response |
| --- | --- |
| `state` | `state` with tick, binary frame, state hash, map dimensions, local economy, own units, contacts and factory queue heads |
| `tick` with `ticks` | `state` for the committed tick or `finished` on a terminal frame or the tick limit |
| `build_options` | `build_options` with currently enabled types, their factory category and cost |
| `placement` with `type_name`, `x`, `y` | `placement` with the simulation’s placement preview |
| `cell` with `x`, `y` | `cell` with fog status and terrain level and native land type for revealed cells |
| `view` with `rect` (`x`, `y`, `width`, `height`) | `view` with a bounded, read-only native presentation projection |
| `order` with `order` | `queued` or `error` |
| `quit`, or end of input | `finished` with a reason and the final observation |

Coordinates are map cells (`rx`, `ry`). Object IDs are scoped to the match.
`units` includes local buildings. `contacts` is a diagnostic projection of
non-owned objects in currently visible cells. It can expose the actual type
of a cloaked or disguised object in such a cell. The hash is a 16-digit hex
string. Factory heads report `Building`, `Paused` or `Done`. Placement and
cell and view reads leave the simulation tick unchanged. The optional spatial
server view uses decimal string object IDs; orders accept either canonical
decimal strings or legacy numeric `u64` IDs. See the spatial server README
for the experimental view scope and limitations.

| Order action | Fields |
| --- | --- |
| `deploy`, `stop` | `unit` |
| `move`, `attack_move`, `attack_cell`, `guard` | `unit`, `x`, `y` |
| `attack` | `unit`, `target` |
| `capture` | `unit`, `building` |
| `rally` | `producers` (array of IDs), `x`, `y` |
| `build` | `type_name` |
| `cancel_build` | `type_name`, optional `all` (defaults to `false`) |
| `place`, `super_weapon` | `type_name`, `x`, `y` |
| `place_mobile` | `category` (`Infantry`, `Vehicle`, `Ship` or `Aircraft`) |
| `sell`, `repair` | `building` |
| `unload` | `transport` |

`error` with `fatal: false` leaves the process ready for another request. A
terminal `finished` event is followed by exit status 0. A startup, I/O or
fatal frame failure exits nonzero.

An external agent owns decisions and restart policy. For continuous play, it
can keep the child’s stdin open, alternate orders and step requests, record
responses it needs, and start a new child after `finished`. The first version
covers offline skirmish. Campaign, save/resume and online rooms are outside the
current protocol.
