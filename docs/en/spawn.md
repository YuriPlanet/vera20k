# External launches

A launcher outside the game starts a match with `-SPAWN` and a `spawn.ini`. Before it does,
headless commands answer what that launch needs: the version says which build this is, the probe
says what a launch on this installation is checked against, and the random-map command makes the
file of a random-map room. The probe and the random-map command run in a folder whose
`VERA.INI` names the game folder; the version needs none. Each opens no window, prints one
JSON line on stdout and exits 0; on failure it exits non-zero with the reason on stderr. The
browser package exports them as functions ([Wasm guide](wasm.md)).

## Choosing a profile

Pass `--settings-dir DIR` to select the same profile for the game and its
headless commands. Use an absolute path for processes with different working
folders. The desktop launcher passes launch-only choices through the child's
environment. `VERA20K_SETTINGS_DIR` names the profile folder and
`VERA20K_GAME_DIR` selects the installation. `VERA20K_PLAYER_NAME`,
`VERA20K_INPUT_DELAY_TICKS`, `VERA20K_PAUSE_ON_FOCUS_LOSS`,
`VERA20K_TRANSLUCENT_FOG` and `VERA20K_HIGH_TERRAIN_BUILDING_LIFT` override
their saved values for that launch. Use `true` or `false` for switches.
Use matching engine and launcher builds. Engines released before this change
ignore these variables and can open the wrong installation.

## Version

```sh
vera20k --version
vera20k --probe --version
```

Both print the probe's `version` and `build_identity` (below) and nothing else, without a game
folder, retail files or rules:

```json
{"version":"0.3.9:<network build>","build_identity":{"package_version":"0.3.9","network_build":"<sha-256>","phobos":false,"npatch":true,"target":"macos","commit":"00f524cc8…"}}
```

`package_version` is `Cargo.toml`'s, which a release raises right after it is made, so a
development build names the release it leads to. `commit` is the commit the builder named in
`VERA20K_COMMIT` when building (the Release workflow does), or `null`. Neither `commit` nor
`target` decides who plays together; `version` does.

A build from before this command treats `--version` as an unknown launch argument and starts the
game, while it refuses `--probe --version` with a usage error. A launcher that may meet such a
build asks with `--probe --version` and treats a failure as "this build cannot say". In the
browser, `version()` returns the same JSON text; it needs no imported files, and a package without
it lacks the export.

## Probe

```sh
vera20k --probe [--ra2-dir <dir>] [--map <map-file>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] [--lang <tag>] [--room <room-file> [--service-url <lobby>]]
vera20k --probe [--ra2-dir <dir>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] (--start <spawn.ini> | --art-check)
```

It reports the multiplayer `version` (`[Settings] ExpectedVersion`) and its parts
(`build_identity`, as [Version](#version) prints it), the default mode's `rules_digest` (`ExpectedRulesDigest`) and every loaded
mode's digest in `game_modes`, the `map` given (`file`, `byte_length`, `digest` for the room's
`map_metadata.digest`, `source_sha256` for `ExpectedMapDigest`, `effective_digest`) and its
`max_start_waypoints`, the `Side=` values (`countries`), the `Color=` values (`colors`), the
`campaigns` a single-player launch may start (each mission's `scenario`, `name` and the `briefing`
text the game shows, empty when it has none), the official 2-player Yuri's Revenge retail maps from
`missionsmd.pkt` eligible for Quick Match (`quick_match_maps`, `{file, name}` in catalog order;
empty in classic RA2 mode and on standalone client installs), and `"generate_map": true` when the
build has the random-map command below. A build without it
lacks the field and would start the game for `--generate-map`, so check it first.
`replay_version` reports the recording format the game reads. Compare it with
a replay's `header.version` before offering playback. Older builds omit this
field, so leave playback available when the version is unknown.
`max_offline_houses` is the most houses a launch with one human and no `[Relay]` section seats,
120, as offline Skirmish does: `AIPlayers` up to 119, AI rows `Multi2` to `Multi120`, starts
(`[SpawnLocations]`) and `[HouseTeams]` numbers 0 to 119. Every other launch seats at most 30
houses, with starts and teams 0 to 29. A build that lacks the field seats 30 in every launch.
`"shared_starts": true` says the build reads [shared starts](#shared-starts); a build without it
lacks the field and refuses a shared start. `"cooperative_shared_starts": true` says it reads them
in Cooperative too; a build without that field refuses one there. `"spectators_alone": true` says it
starts a launch in which every human [watches](#spectators) two or more AI, with or without
`[Relay]`; a build without it refuses such a single-player launch. `"house_bots": true` says it
seats [bot modules](#bot-seats), and `bots` lists the
installation's Bots folder (`file` and `sha256` of each); a build without them lacks both fields
and refuses `[HouseBots]`. `"start_probe": true` and `"art_check": true` say the build has the
[start probe](#start-probe) and the [art check](#art-check); a build without them lacks the fields.
The game folder comes from `VERA.INI` unless `--ra2-dir` names one, the mod from `VERA.INI`
unless `--mod` or `--no-mod` chooses, the Ares and Phobos settings from VERA.INI unless `--ares`
or `--phobos` names the one `spawn.ini`'s `[Settings] Ares=` or `[Settings] Phobos=` will, the interface language (which translates `countries`'s
labels and `campaigns`'s titles, descriptions and briefings via VERA's language files and mod
`strings.ini` / `strings.<tag>.ini`) from VERA.INI or the system locale unless `--lang` names a
language tag such as `zh-CN` (regional/script tags such as `zh-Hans-CN` or `de-DE` match the closest
installed language, and unknown tags fall back to `en`), and [RA2 Mode](ra2-mode.md) from VERA.INI or `-ra2`, as
the game takes it; `--generate-map` takes RA2 Mode the same way. In the browser, `probe(map_name)` returns the same JSON
text. With `--room` the probe also reports `room`, what the game will tell an
[online room](#online-rooms).

The mode catalog is the selected mod's `[Files] Modes`, or `MPModesMD.ini` by default. The
probe's default is loaded mode 1 when its class supports Skirmish, otherwise the first loaded
Skirmish mode. For a launch selecting another `GameMode`, use that row's digest from
`game_modes`. Custom ids are reported too; if the catalog has no mode 1, the launcher must name
its chosen id explicitly in `spawn.ini`.

For offline Skirmish (one human and no `[Relay]`), set `ExpectedRulesDigest` to
the selected `game_modes` row's `offline_rules_digest`. It includes the player's
own settings, including per-factory queues, Building Production Queue, Original
AI and individual superweapon limits. If an older engine omits the field, omit
`ExpectedRulesDigest` for offline Skirmish. Network launches keep using
`rules_digest` from the selected mode or the room agreement.

For a client folder with no usable Skirmish mode, `game_modes` is empty.
The top-level digest then covers the selected base rules with no mode
override. A launcher can still offer the enabled missions in `campaigns`.
For imported campaign lists, each entry is one authored mission, in selector
order, with the author's display text and scenario filename.

### Rules parts

`rules_parts`, beside `rules_digest` and in each `game_modes` row, is that digest in parts, so a
launcher can say what differs when two players' digests do. A build that lacks the field reports
only the digest. The parts never decide a match: games play together when their `rules_digest`s
agree.

```json
{"v":2,"digest":"<16 hex>",
 "files":[{"id":"rules","name":"rulesmd.ini","digest":"<16 hex>","source":"retail","changed":false},
          {"id":"art","name":"artmd.ini","digest":"<16 hex>","source":"loose","changed":true,
           "sections":["General","NUKE"],"sections_more":0}],
 "settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,
             "ini_roots_stock":true,"mod":null,
             "ini":{"VERA":{"Ares":"Auto","FixOriginalBugs":"no","Kratos":"Auto",
                            "NPatch":"Auto","Phobos":"Auto","RA2Mode":"no","SuperweaponLimit":"0",
                            "TerrainDeformation":"no","UnitRebalance":"no","WasmBudget":"0"}}},
 "mod_check":null}
```

`v` is 2: the agreed INI always names `VERA.Phobos`, including when Phobos is off.
A launcher that reads the fields needs no change; this is a later form, not a new
decision.

- `digest`: the first 16 hex digits of the SHA-256 of the object as compact JSON without `digest`,
  keys in the order shown. The same parts give the same digest on every platform.
- `files`: one part per component of `rules_digest`, in its order: `rules` (the Rules root
  without the Options switches, which `settings` names), `langrule` (only when read), `art`, `ai`,
  `mode` (the mode's INI; none for a mode without one), `theater:<ini name>` for each theater's INI,
  `tiles` (the theater tiles the game folder changes), and with a mod `mod_files` (its folder) and
  `map_additions` (when it has any). Without a mod the theater parts are the copies a retail
  install ships (`source` `retail`, unchanged) and `tiles` is `absent`: the original game leaves
  its folder's terrain files to each match ([Networking](Networking.md)), so they are in no part. `name` is the file name, never a path; `digest` the first 16
  hex digits of the part's digest, or `absent`; `source` `retail` (the original archives), `loose`
  (a file in the game folder), `mix:<archive>` (another archive by its lowercased name, such as `expandmd99.mix`), `mod`
  or `unknown`; `changed` whether it differs from the retail copy in what the part's digest
  reads. The art and theater parts leave out VERA's drawing keys (`Picture=`, `PictureSize=`,
  `CameoPicture=`, `AltCameoPicture=`, `Model=`, `ModelSize=`, `ModelVoxels=` in the Art INI,
  `PictureFileName=` in a theater INI; [picture and model art](picture-model-art.md)) and a
  section they leave empty, as their digests do: an art pack's INI that only adds them is
  `changed: false` and its digest is the retail one's. A changed INI names in
  `sections` the sections that differ from the retail copy (added, removed or changed), sorted, at
  most 20, and counts the rest in `sections_more`, those keys left out alike. A launcher
  that compares `digest`, `changed` and `sections` as before needs no change: a build
  without this reads such an INI as changed (its digest differs too).
  The `ai` part and `rules_digest` name the game folder's AI INI. A network match that seats no
  computer reads the retail copy instead ([Networking](Networking.md)), so two games that differ
  only in `ai` would play such a match together, though their digests differ: a launcher that
  compares `rules_digest` keeps them apart as before.
- `settings`: the Options switches the game plays (`terrain_deformation`, `superweapon_limit`,
  and `building_production_queue`, which is omitted when off and only enabled
  in single-player games), the Ares setting as the digest
  counts it (`on` or `off` where the setting decides which game opens; `auto` for Auto and for a
  setting that opens the game Auto opens, such as Off without a mod), whether
  `ares.mix` is mounted, `kratos: true` when the startup rules enable Kratos,
  `npatch: true` when any NPatch feature or fix plays and `npatch_fixes: true`
  when its fix chains play, `phobos: true` when the startup rules play Phobos
  (each omitted while off), whether the INI roots listed under `resources` and the theater suffix are
  all YR's (`ini_roots_stock`), `ra2: true` when [RA2 Mode](ra2-mode.md) is on (left out while
  off), and the mod (`title` and `version`, from its `mod.ini`, else its folder's
  name; `version` is empty without one). When a mod requires Ares or the game reads one of these INI roots
  or archives under another name than YR's, `resources` names them as the digest compares them, lowercased:
  `requires_ares`, `roots` (Rules, Art, AI, mode and map catalog) and `archives` (expansion and
  map prefixes, multiplayer and theme archives, movie prefix); otherwise it is left out. The
  sound, EVA, theme, campaign, mission and map-selection roots are in no part: the digest does
  not compare their names.
  A filename read from a mod’s static patch table contributes the same resource
  name and digest input as the equivalent declaration in `mod.ini`.
  When the host enables automation, the rules parts include
  `settings.automation_allowed: true`. The player-facing label is “Allow automation”.
  While the switch is off, the field is omitted.
  `settings.ini` lists the effective launch settings in VERA.INI form, including defaults.
  The `[VERA]` keys are `Ares`, `Kratos`, `NPatch`, `Phobos`, `RA2Mode`,
  `TerrainDeformation`, `SuperweaponLimit`, `FixOriginalBugs`, `UnitRebalance` and `WasmBudget`. With
  [Fix Original Gameplay Bugs](original-bug-fixes.md) on, the settings also carry
  `fix_original_bugs: true`; with Unit Rebalance on, they carry `unit_rebalance: true`; with
  Dropships on, `dropship_loadout: true`, which only an offline game or a room's host turns on; while
  off, each field is omitted. A launcher can show
  a difference by section and key.
  To apply the host's settings, use the player's own probe to determine which section and key
  pairs may be written. Ignore unknown pairs. Accept only single-line scalar strings in the
  format the game writes for that key, and assign each value through an INI writer. Probe
  again and compare `rules_digest` before starting. On leaving the room, restore the player's
  original file entries and remove keys that were originally absent.
  A new build can expose another key through its own probe. Settings from the game folder
  (`ares_mix`) or VERA.INI (`ini_roots_stock` and `resources`) are reported separately.
- `mod_check`: with a mod that carries a `mod-files.txt`, where its files part from that list
  (`changed`, `missing`, `extra`, at most 20 paths each); otherwise null. It can name a file the
  `mod_files` part leaves out: one that only shows, plays or tells something, such as a `.csf`
  ([Networking](Networking.md)).

The object is at most 8192 bytes: longer lists are cut first, then free text (file names,
sources, the mod's title and version, the `resources` names) to 64 characters, and last the files from the end; `digest`
is always that of the object as sent.

A `-SPAWN` launch whose `ExpectedRulesDigest` differs fails as before, with the reason, and its
`spawn_result.json` (in the browser, the `spawn:finished:` report) adds
`"failure": "rules_mismatch"` and this game's `rules_parts` for the launched mode. A network match
logs its `Rules parts:` when it starts. When a launcher's match is refused at the start, the
game's box says what this game changes from the original game and that the launcher shows the
details.

### Start probe

```sh
vera20k --probe [--ra2-dir <dir>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] --start <spawn.ini>
```

A match start certifies more than `rules_digest`: its build, its rules as the match loads them
and what its simulation took from picture and model files. The rules part adds the map's terrain
files when the map names a tile the original game lacks, and whether Ares, Kratos, Phobos and
NPatch play once the mode's and the map's keys are read; the asset part is the facts the
[picture and model art](picture-model-art.md) table lists, which the rules digest and its parts
leave out. Two games whose `rules_digest`s agree can still be refused at the start
(`agreement_mismatch`). The start probe reports what the start would certify, so a launcher's
room can compare exactly that before anyone launches.

It reads the launch file and the map beside it as the launch reads them, with the same mode,
seats, computer players, bots, `[Settings] Ares=` and `[Settings] Phobos=`, but not its transport: neither `[Relay]` nor
the `[OtherN]` addresses are read, so a lobby can render the file before it grants a relay. A
multiplayer launch reads as a network one; `[Relay] Room` is refused. Then it loads the sources
the launch's game would (`--mod` or `--no-mod` as the launch passes them), binds the match's Rules
for that map as a match load binds them, and prints one JSON line:

```json
{"v":1,"version":"<package version>:<network build>","build":"<16 hex>","rules":"<16 hex>",
 "asset_files":"<16 hex>","rules_parts":{...},"art_files":["expandmd97.mix"],"terrain_files":[],
 "plays":{"ares":false,"kratos":false,"phobos":false,"npatch":false,"npatch_fixes":false}}
```

- `build`, `rules` and `asset_files` are the start parts of the same names, as a refused start's
  `network_quality.outcome.start_hash` gives them ([lobby protocol](lobby-protocol.md)): two games
  whose three agree start together, given the same launch. `version` is what `build` digests.
  A network match logs the same three when it starts (`Match start parts: build=… rules=…
  asset_files=…`), so a player's log can be read against a probe or another player's log.
- `rules_parts`: the launched mode's [rules parts](#rules-parts), which say what differs when two
  games' `rules` do.
- `art_files`: the game-folder files (a loose file's name, else its archive's) whose pictures or
  models give this match's simulation other facts than a retail install's, sorted; a selected
  mod's own files are left out, its rules compare them. Empty for the original game. Two games
  whose `asset_files` differ differ in these files.
- `terrain_files`: the game-folder terrain files this match reads.
- `plays`: whether each extension plays in this match.

The binding is the match load's own except for one step: the load also binds the animations of
the Tile##Anim rows its terrain construction resolves, which need the match's seed. Those draw only.
In the browser, import the launch file and its map with `import_spawn_file`, then call
`probe_start(spawn_name)`; it returns the same JSON text.

### Art check

```sh
vera20k --probe [--ra2-dir <dir>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] --art-check
```

It names the game-folder art files that would change what a match start certifies, in any
theater, without a launch file: the default Skirmish mode's Rules under the rules a network match
plays, bound in each theater on a map that adds nothing. It prints
`{"v":1,"art_files":[{"file":"expandmd97.mix","theaters":["TEMPERATE","SNOW"]}]}`, each file with
the theaters whose matches it changes; an empty list for a folder whose art keeps the original
game's facts. A map's own Rules can read more art, which a room's start probe names. In the
browser, `probe_art()` returns the same JSON text.

## Shared starts

In any mode, Cooperative too, two or more playing humans may write the same explicit
`[SpawnLocations] MultiN` start. They then control one House together, as players who pick the
same start in VERA's own rooms do ([Networking](Networking.md)). The human with the lowest
`SourceIndex` on that start leads it: the House plays the leader's `Side`, `Color` and team, and
the other players' are ignored. The House counts once wherever houses are counted: the map's
starts, the distinct colours of up to eight houses, the two playing participants a multiplayer
launch needs (except in Cooperative, where both partners count), and the teams the mode admits.
In Cooperative the House also stands for the human start the second partner leaves free, so the
mission's units and reinforcements for that player still reach the pair.
Each player keeps their own `SourceIndex`, relay grant and `ResumePings` entry, so `PlayerCount`
and the 30-participant limit still count every human. In `spawn.ini` an AI never shares a start,
with a human or another AI, and a spectator still has none. Check the probe's `shared_starts`
first, and for Cooperative its `cooperative_shared_starts`. A [room file](#online-rooms) seats
everyone as its room does instead: there the person on the room's lowest row leads a shared
start, with the country, colour and team the room gives them, and a computer player may stand on
a start a person holds.

## Spectators

`[IsSpectator] MultiN=yes` has human `MultiN` watch: it takes no country, colour, start or team,
so its `[SpawnLocations]` entry is left out and it is in no `[MultiN_Alliances]`. A multiplayer
launch admits spectators beside the players, and watching two or more AI play as everyone in a VERA
room may ([Networking](Networking.md)). A single-player launch (`PlayerCount=1`, no `[Relay]`) admits
one too, as Skirmish's Observer does: its one human watches while two or more AI play
(`AIPlayers=2` or more, not all on one team), and the game takes the observer's colour for it.
The match runs until one AI, or one team of them, is left. The spectator sees no verdict, but its
`spawn_result.json` reports its observer House's `lost`, and it names no winner. A build from
before this refuses a single-player spectator, and says so: check the probe's
`spectators_alone` first.

A launch whose humans all watch may carry `[Relay]` too. The relay then orders the one source,
which the lobby's certificate must mark ordered alone, as for one human against AI
([Watching](#watching)); without the mark the relay never starts the match. Pure watchers follow
it from the spectator's seat: the observer's sidebar and the whole map.

```ini
[Settings]
Name=Watcher
Scenario=spawnmap.ini
PlayerCount=1
AIPlayers=2
[IsSpectator]
Multi1=yes
[HouseHandicaps]
Multi2=0
Multi3=0
[HouseCountries]
Multi2=0
Multi3=8
[HouseColors]
Multi2=0
Multi3=1
```

## Bot seats

A computer player can be played by a bot module instead of the game's own AI
([RFC 0001 section 6j](rfcs/0001-wasm-extension-modules.md#6j-bot-seats)): a `.wasm` file in the
Bots folder of the player's settings folder (beside `Maps` and `Mods`; in the browser, the folder
its page fills with `import_bot_file`, [Wasm](wasm.md#bots)). `[HouseBots] MultiN=` names
the file for computer player `MultiN`, and `[HouseBotDigests] MultiN=` gives the SHA-256 of its
bytes. Each seat needs both. Two seats may name the same file, and each gets its own copy of the
bot. With a spectator, people can watch two bots play each other:

```ini
[Settings]
Name=Watcher
Scenario=spawnmap.ini
PlayerCount=1
AIPlayers=2
[IsSpectator]
Multi1=yes
[HouseHandicaps]
Multi2=1
Multi3=1
[HouseCountries]
Multi2=0
Multi3=8
[HouseColors]
Multi2=0
Multi3=1
[HouseBots]
Multi2=rush.wasm
Multi3=armor.wasm
[HouseBotDigests]
Multi2=92af3623c351a9560fe42c5f5e747d0d1f9df88ca347d6aa1894d36906a6f5f0
Multi3=5bcd353ba5c6d65a8f5d31705c642f820c346e943f69894705144ba68994273d
```

- The file name has no folder: letters, digits, `-`, `_`, `.` and spaces, at most 64 bytes, ending
  in `.wasm`. The probe's `bots` lists the Bots folder with each file's digest.
- When the match loads, the game reads each file from its Bots folder and checks its digest. A
  missing file, a different digest or a module that cannot be a bot fails the launch and says
  which seat and file. `spawn_result.json` reports it as a failed launch.
- A bot seat keeps its `[HouseHandicaps]` difficulty and its country, colour, start and team. Its
  house plays by a player's economy at any difficulty: a Brutal bot seat gets no extra starting
  money, harvest or sale refund ([RFC 0001 section 6j](rfcs/0001-wasm-extension-modules.md#6j-bot-seats)).
- In a network launch every player's `spawn.ini` names the same bots and digests, and every player
  needs the files in their Bots folder. The game downloads no bot. Games that seat different bots,
  or a build without bot seats, do not start together: the start compares each world's state,
  which includes the bot seats.
- With `[Relay] Room` the room's own launch seats the bots, as it seats everyone: its
  `bot_seats` play. `spawn.ini` may leave `[HouseBots]` out; when it names bots, they must be the
  room's, on its computer players in order, or the launch is refused and says which differ.
  VERA's own room pages do not offer bot seats yet.
- A bot that stops during the match (a trap or its budget run out) hands its house to the game's
  AI, which plays it to the end of the match. Every player is told the seat, the file and the
  reason, and the `ext_module` log has the same line. A headless run that scores a match by its
  result should read that line: after a stop, the game's AI plays the bot's house.

## Random maps

A random-map room carries no map file. It carries the random map's share code (`VR1-…`, the
Generate Map dialog's [Share Code](random-map-extras.md#tools)) and the SHA-256 of the file the
host made from it. Every player makes the file from the code, checks the digest, and plays the file
as an ordinary map, with that digest as `ExpectedMapDigest`.

```sh
vera20k --generate-map (--code <VR1-…> | --sed <file>) --output <map-file> [--mod <folder> | --no-mod]
```

The input is a share code, in either case, or a `.SED` file whose `[RandomMap]` section holds the
options:

| Key | Values |
| --- | --- |
| `Width`, `Height` | the same value: 0 to 3 for Small to Very Large, 4 to 7 for 160, 250, 350 and 500 cells |
| `NumPlayers` | 2 to 120; a map for more than 30 plays offline |
| `Seed` | 0 to 65535; required |
| `MapType` | 0 archipelago, 1 continent, 2 team continent, 3 inland, 4 mountainous |
| `Theater` | 0 temperate, 1 snow, 2 urban, 3 desert |
| `VeraFair` | `yes` for Fair Starts |
| `Ruggedness`, `WaterAmount`, `Tiberium`, `TiberiumLayout`, `Vegetation`, `Resources`, `Time`, `Accessibility`, `RegionSize` | optional, as the dialog's sliders |
| `VeraUrban`, `UrbanPresence` | `yes` and 0 to 100 for Urban Presence (the Buildings slider) |
| `VeraTechBuildings`, `VeraDerelicts`, `VeraDamage`, `VeraCivilians`, `VeraAnimals`, `VeraWild` | optional, 0 to 100, as the Neutral tab's sliders |
| `VeraOreVariant`, `VeraTownVariant`, `VeraTownStyle`, `VeraCountryside`, `VeraLandmark`, `VeraFences`, `VeraRoads`, `VeraRuins`, `VeraBaseRoom`, `VeraSeaAccess`, `VeraFairTech`, `VeraCentreGems`, `VeraMood` | optional, as the [Extras](random-map-extras.md) choices; omitted or 0 is off or Original |

Out-of-range numbers are clamped as the dialog clamps them. A theater outside 0 to 3 and a map
that cannot place every player are refused. Every option and Extra the Generate Map dialog offers
is accepted with the dialog's meaning; Ares's Urban Areas box is not read, as the options come
from the code without Ares. Generation uses the same default mode and its rules as the probe.
If that mode disallows random maps, generation reports the mode id and refuses the request.

It writes the map to `--output`, replacing that file only once the new one is complete: a
multiplayer map named `Random Map <seed>` with its preview and start header. Then it prints

```json
{"code":"VR1-…","sha256":"<64 hex digits>","byte_length":123456,"seed":4242,"players":2}
```

`code` is the options' code as this build writes it, `sha256` the file's digest in lowercase hex,
`seed` the options' seed (Fair Starts may have built the map from a later one), and `players` the
starts the map holds, which is the options' player count.

The file depends only on the options, this build's generator and the game's files, so the same
input makes the same bytes on Windows, macOS, Linux and in the browser. A mod's files would change
it: rooms pass `--no-mod`. VERA.INI's Ares setting and Options switches are not read. Another VERA
version may make another map from the same code, which the digest check then reports.

In the browser, `generate_map(input)` takes the code or the `.SED` text and returns a promise of
`{ report, bytes }`: `report` is the JSON line above and `bytes` the file. It reads the retail files
mounted with `mount_retail`, never a mod, and rejects with an `Error` saying what is wrong. Call it
before a launch or between launches, as `probe`. It runs on the page's thread, which it holds until
the map is made, on the threaded package too: only that thread reads the retail files
([Game files](wasm.md#game-files)).

## Online rooms

A launcher can seat players in a room of VERA20k's online lobby ([lobby protocol](lobby-protocol.md))
beside players who joined it in the game. It holds the room's session and, when the match starts,
hands it to the game in `[Relay]` (`ServiceUrl`, `Token`), as for any relay match. Two optional
keys make the game play the room as an in-game player's game does:

```ini
[Relay]
Room=room.json   ; the room's options, in spawn.ini's folder
Cursor=4096      ; where the launcher stopped reading the session's events
BackToRoom=Yes   ; optional: ask the lobby for `room_reopened` on `finish` (custom rooms)
```

The lobby waits up to 60 seconds from `game_started` for all players to connect.
The launcher's preparation and the engine's startup both count toward that limit.
`[Relay] AdmissionTimeout` sets the client's local connection timeout in seconds
(default 60, range 30–180). A longer local timeout cannot extend the lobby's deadline.
After all players connect, the game has a fresh 30 seconds to measure peer latency.

`Room` names a file in spawn.ini's folder (a name without a folder, at most 256 KiB) that holds
the room's `official_ruleset` and `options` as the lobby last sent them:

```json
{"official_ruleset": {"version": "…", "source_sha256": "…", "byte_length": 0, "files": […]},
 "options": {"launch": {…}},
 "tournament": 0,
 "quick_coop": false}
```

`tournament` (integer, optional, default `0`) and `quick_coop` (boolean, optional, default `false`)
carry the room's WOL start terms (`channel.tournament` / `watch_started.tournament` and
`watch_started.quick_coop`; `1` for Quick Match and tournament rooms), since every player's world
hashes `tournament` and Quick Co-op adjusts start placement. Other fields are ignored. The launch is
read as an in-game player reads it, so a room this build cannot play is refused. So is a campaign
room (an authored campaign or Co-op), whose campaign `spawn.ini` cannot ask for. With the file the
game:

- plays the room's `GameMode` with the room's mode settings, and refuses a `spawn.ini` that names
  another mode;
- plays the room's options whole, as in-game players' games do, in place of what `spawn.ini`'s
  option keys say (they must still be valid), since every player's world hashes them. They include
  the room's [host rules](Networking.md#room-rules), bans, No Harvester Auto-Attack and Teams
  setting, which `spawn.ini` has no keys for, in place of the player's own rules. The room's Game
  Speed must be the relay clock's;
- seats everyone as the room does, in place of `spawn.ini`'s players, computer players, spectators
  and teams: on the rows and starts the room's host gave them, which every player's start check
  binds, with the spectators' own colour, by which every game orders the Houses. A computer player
  the room puts on a person's start takes that start, and the person starts on another, or beside
  it in a room with Teams set, as in in-game players' games. `spawn.ini`'s people, spectators
  included, must be the room's in `SourceIndex` order (the lobby's `game_started` order), and only
  `SourceIndex` places the local player; `spawn.ini`'s own seats must still read. A room whose
  host left a Random country or colour is refused, naming the seat: hosts settle them before the
  start;
- names the map as the room does (`selected_map_file`), since every player's world hashes that
  name, except in a random-map room (below); when `Scenario` matches that bare logical map name and
  no loose copy is staged beside `spawn.ini`, the game resolves the retail MIX map directly and
  verifies `ExpectedMapDigest` against it;
- selects classic Red Alert 2 or Yuri's Revenge from the room's pinned `official_ruleset`,
  overriding `-ra2` and VERA.INI's `RA2Mode=`, and loads the [official ruleset](lobby-protocol.md#official-online-rulesets) the lobby pinned: from
  the game folder when its files match the pin, else from the profile's `OfficialRules/` folder,
  where the in-game lobby and the probe keep downloads. The game downloads nothing itself: without
  the files it refuses the launch and says so;
- then checks `ExpectedRulesDigest` against the rules it plays.

Without `Room`, a launcher's relay match plays each player's own rules, as before. A game that
replaces a crashed one (`ResumeCursor`) and a [watcher](#watching) of the room's match need the
same `Room`, as their worlds play the room's rules too.

`Cursor` is the last lobby event the launcher read on the session. The game reads on after it, so
it neither replays the launcher's events nor asks for ones the lobby no longer keeps. It is 0 when
left out, as before, and cannot go with `ResumeCursor`, which a returning game reads after instead.

`BackToRoom=Yes` asks the lobby to keep the player in their custom game room for a rematch
(`finish` sets `back_to_room: true`, and a locally failed fresh start aborts the pending match via
`finish` without sending `leave`). Leave it out (or `No`) for Quick Match or standalone spawners.
It cannot go with a watch ticket.

If another player ends the match while this game loads it, the game tells its player so in a box. It
sends `finish` and exits after the OK, or after 15 seconds without one, with the result
`disconnected`. A game that has loaded and waits for the others says so in the match's own box and
waits for the OK.

The game's lobby commands carry `request_id`s under a prefix it draws at random, so they never
repeat the launcher's or another game's on the same session (the lobby answers a repeated ID
without acting, or refuses it). If the lobby has lost the session's event history, the game stops
using the session and leaves it to the launcher instead of logging it out. With `Room`, its `finish`
carries the [`network_quality`](lobby-protocol.md) report of a match that was played, the one in
`spawn_result.json`. Without it, for a launcher's own game service, `finish` says instead whether
every opponent had left (`opponents_left`); a service that refuses that field gets the same `finish`
again without it.

### Coming back

A player whose game ends without leaving the match (a crash) can return within ten minutes: the
launcher starts another game with `ResumePings`, `ResumeCursor` and a fresh grant
([Networking](Networking.md#current-production-path)). With `[Relay] LeaveKeepsPlace=Yes` a
launcher says that it offers the same to a player who quits. It then also needs the match's
recovery file, in the folder `VERA20K_REJOIN_DIRECTORY` names.

The game keeps the player's place only where the computer plays their base meanwhile. The room has
[Computer Takeover](computer-takeover.md) on, the match has begun and is undecided, the player's
base still stands, and somebody else plays on. The game then tells the other players' games that its
player leaves for now, and closes its relay connection without a Leave. It leaves the recovery file
in place and adds `"can_return": true` to `spawn_result.json` and to the lobby's `finish`. `result`
says `quit` or `disconnected`, as for any player who leaves. In every other case, and without the
key, quitting is final and neither has `can_return`.

A game that crashes, is stopped or can't open sends no `finish`, and the lobby then counts its
player as still there and keeps the others' room closed after the match. In a match with Computer
Takeover the launcher sends it instead, with `disconnected` and `can_return`, and waits for the
answer before it asks for the way back.

`LeaveKeepsPlace` cannot go with a watch ticket. A build from before it ignores the key.

### Probing a room

Probe the room to learn what the game will report to it:

```sh
vera20k --probe [--map <map-file>] --room <room-file> [--service-url <lobby>]
```

With `--room`, the probe selects classic Red Alert 2 or Yuri's Revenge from the room's pinned
`official_ruleset` (overriding `-ra2` and VERA.INI's `RA2Mode=`). `--map` accepts either a local
map file path or a bare logical retail MIX map name (such as `HECK.MAP`).

The report then adds

```json
"room": {"rules_digest": "<64 hex digits>", "official_rules_version": "…", "official_rules_digest": "<64 hex digits>"}
```

`rules_digest` is the rules digest under the room's official ruleset and host rules. Write it as
`ExpectedRulesDigest`, and send it with `official_rules_version` and `official_rules_digest` in
the room's `ready`, `map_status` and `start`, as the in-game lobby does: the lobby starts the
match only when they match its pin and every player's `rules_digest` agrees. Probe again whenever
the room's options or pin change. When neither the game folder nor `OfficialRules/` holds the
pinned files, `--service-url` names the lobby to fetch them from (an `https://` origin, or
`http://` on this computer); the probe checks them and keeps them in `OfficialRules/` for the
game, or fails if it cannot. Without it the probe fails and says so. The browser's `probe` takes
no room.

In a random-map room the in-game players hash the room's random-map choice, while a launcher's
game plays the generated file under its own name. Their digests differ, so the lobby does not
start a random-map room that mixes them; one whose players all use launchers plays.

## Watching

A launcher can start a game that watches a match being played, from its first frame, without
taking part in it. Its `spawn.ini` is the one the human with the lowest `SourceIndex` (source 0)
gets, with the same `[Settings]`, `[OtherK]`, AI rows, `[IsSpectator]` and teams, and
`PlayerCount` counting every human, spectators included. Only `[Relay]` differs:

```ini
[Relay]
Address=203.0.113.5:5000
MatchId=<the match's UUID>
PlayerId=<the watcher's UUID>
Ticket=<a version 3 watch ticket, base64url>
PacketKey=<base64url>
PayloadKey=<the match's payload key>
OrderingCertificate=<the match's certificate>
ServiceUrl=https://match.example.com
Token=<the watcher's watch token>
GatewayUrl=wss://gateway.example.com   ; optional
AdmissionTimeout=60                     ; optional
```

The ticket alone makes the game a watcher (relay README "Watchers"): a player's ticket starts a
player, byte for byte as before. `ResumePings`, `ResumeCursor`, `Federation`, `BackToRoom` and
`LeaveKeepsPlace` are refused with a watch ticket: a watcher joins one relay and is nobody
returning. The ticket and
certificate must be `MatchId`'s, and the certificate must name all `PlayerCount` humans.

A match of one human against AI is watchable only when the relay orders it: its certificate must be
a `VO2C` marked ordered alone (`OrderingCertificate::ordered_alone`, flags bit 1, see
[Watching](Networking.md#watching)). Without the mark the player's game runs its commands locally,
the relay never starts the match, and a watcher's launch fails once its admission wait runs out.
With it the player plays through the relay as in any relay match, and its watcher, whose
connections hold no other source, takes source 0's seat as always.

The watcher's world stands in source 0's seat, because a world needs a current House, but the
watcher is none of the players: it starts on the observer's sidebar, which lists every player and
sees the whole map, and Tab moves it to each player's view and back, as the
[online lobby's watcher](Networking.md#watching) does. It controls nothing: its orders are dropped
and it sends nothing into the match (`SequencedSession`'s watch). On the observer's sidebar it
hears no House's verdict.
Its relay lets it in once the match has started and is journaled; until then its handshake is
left unanswered and the game tries again for up to 240 seconds (or `AdmissionTimeout`, if
longer), then fails the launch. It then reads the match from its first frame at speed until it
has caught up, and plays on with the players.

`Token` is for renewing the watch ticket (and, on the online lobby, live spectator open chat).
The watch ticket, like a player's, lives at most 300 seconds: once the relay has let the watcher
in, then 150 seconds after each grant, and every 10 seconds until one comes, the game asks
`GET {ServiceUrl}/v1/events?after=<cursor>` with it, which answers with a `watch_renewed` event,
`{"match_id": "…", "relay": {"address", "ticket", "packet_key", "payload_key",
"ordering_certificate"}}`, and may also deliver `watch_kicked` and `watcher_chat`. Pressing open
chat while watching sends `watch_chat` through `POST /v1/commands` without disturbing renewal polls
if a standalone match service rejects it; the watcher sends no player command, report, `finish`,
`leave` or `logout`, and ignores any other event. A renewal refusal (401, 403, 409
`unknown_match` once the match ended, any 4xx but 408 and 429) stops its polls for good; a network
failure, 408, 429 or 5xx is tried again.

The game ends by itself, with no score page, once the match is decided or every player has left
it, or when the watcher closes it (Escape). Its `spawn_result.json` says `"watch": true`, with
`result` always `quit` and no `source_index`. Its log names the launch `Relay spawn: … watch=true`,
says `External launch: match on screen at frame N` once the match is on screen and then
`External launch: frame N` every 900 frames, which a watcher passes quickly while it catches up.

`tools/spawn/run.sh relay` with `WATCHERS=N` starts N such watchers beside its players once p0's
match is on screen ([tools/spawn/README.md](../../tools/spawn/README.md)).
