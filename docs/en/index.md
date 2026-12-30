---
layout: default
title: VERA20k Engine
---

# VERA20k

**English** · [简体中文](../zh-CN/) · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · [Türkçe](../tr/)

Red Alert 2: Yuri's Revenge — rebuilt from scratch in Rust.

A short map of the code. If it disagrees with the code, the code is right. Each module's `//!` header says what it does and what it may depend on.

## The code

Source paths below are under `src/`. The workspace has these crates:

- `vera20k-util` (`src/util/Cargo.toml`) contains the shared utilities.
- `vera20k-assets` (`src/assets/Cargo.toml`) contains the asset format readers.
- `vera20k-rules` (`src/rules/Cargo.toml`) contains the game rules: the retail INI
  files, their layers and the types they define.
- `vera20k-map` (`src/map/Cargo.toml`) contains maps, terrain, theaters, triggers,
  the skirmish modes and the random map generator.
- `vera20k-core` (`src/Cargo.toml`) contains the simulation, networking and the
  headless/skirmish entry points. It re-exports util, assets, rules and map.
- `vera20k-i18n` (`src/i18n/Cargo.toml`) contains VERA's localized text.
- `vera20k-ui` (`src/ui/Cargo.toml`) contains the menus' and sidebar's layout
  and state.
- `vera20k-audio` (`src/audio/Cargo.toml`) contains sound and music playback.
- `vera20k-render` (`src/render/Cargo.toml`) contains the wgpu renderer.
- `vera20k-asset-tools` (`src/asset_tools/Cargo.toml`) contains the asset inspection behind the `asset` program.
- `vera20k` (`Cargo.toml`) contains the app and the game executable. It re-exports the other crates' modules.

- `sim/` — all game state and deterministic gameplay.
- `render/` — the wgpu renderer.
- `app/` — window, input, loading and saving; wires sim, render, ui, audio and net together.
- `ui/` — menus, dialogs, in-game screens and the sidebar.
- `audio/` — sound effects and music.
- `net/` — LAN and online UDP transport, reliable delivery and synchronized command exchange.
  [Networking.md](Networking.md) describes how LAN and online play work.
- `rules/` — the retail INI files and their layers.
- `map/` — maps, theaters, terrain, triggers and the random map generator.
- `assets/` — parsers for the original file formats (`.mix`, `.shp`, `.vxl`, `.pal`, Bink video and more).
- `util/`, `asset_tools/` and `bin/` — shared helpers, asset inspection and extra programs.

## How it fits together

`Simulation` (`src/sim/world/mod.rs`) owns mutable gameplay state.
`SimRuntime` binds it to match resources; `SimRuntime::advance_frame()` advances
the deterministic frame phases.

The app turns player input into commands for the simulation. After each frame it hands the new state to the renderer and plays the sounds the frame produced. Rendering only reads simulation state, and `sim/` never depends on `render/`, `ui/`, `audio/` or `net/`.

![Application sends commands to simulation, which returns world state; application sends draw data to rendering.](../images/architecture.png)

## Determinism

The same state, inputs and random seed must give the same result on every platform and CPU.

- Simulation math prefers `SimFixed` fixed-point over floats.
- Three random streams match the original's three generators. A draw on the wrong stream changes every later draw.
- Objects take their turns in the original's active-object order.

Normal play hashes the whole state once every 15 frames for its diagnostic replay
log; tests and benchmarks can hash every frame. Multiplayer has a separate
per-frame sync checksum, with calculation, exchange and comparison handled by the
simulation, session and network command owners.

## Feature docs

- [Replay to video](replay-video.md): render a recorded match to an MP4 with the real game renderer and ffmpeg.
- [Campaign manifests](campaign-manifest.md) covers stages, roles, carry-over, local checks and room setup.
- [Auto Repair](auto-repair.md): tick it in Options and your damaged buildings start repairing by themselves.
- [Campaign game speed](campaign-game-speed.md): Game Controls shows Game Speed in every campaign mission, and Restart and the next mission keep the speed you played at.
- [Autosave](autosave.md): `[VERA] AutosaveMinutes=` saves an offline match every few minutes.
- [Save compression](save-compression.md): `[VERA] SaveCompression=` compresses new saves while the Load page still reads their header.
- [Movie subtitles](movie-subtitles.md): the fixed CJK glyph clipping, the `[VERA] MovieSubtitleOutline=` option and the offline `subtitle-preview` renderer.
- [Colour-vision filter](color-vision-config.md): the `[VERA] ColorVisionMode=` whole-viewport daltonization option.
- [Fog hides objects](fog-hides-objects.md): the `[VERA] FogHidesObjects=` client option that hides unseen enemy objects under Fog of War with the original shroud look.
- [Widescreen pictures](widescreen.md): a mod's or a player's own pictures for the `[VERA] WideMainMenu=` menus, score pages and loading screens.
- [HD art](hd-art.md): the `[VERA] HdArtWithPack=` switch, AI-upscaled art over the wheel-zoomed battlefield and an HD sidebar (Page Up flips it).
- [Opus sounds and music](opus-audio.md): a `<name>.opus` file plays in place of a sound, a music track or a taunt.
- [WebM movies](webm-movies.md): a `<name>.webm` file (AV1 and Opus) plays in place of a Bink movie.
- [End-game screens](ini-end-game-screens.md): the verdict card, its theme and the score page's own art.
- [Ferry order](ferry.md): press J and click a drop spot to have a transport carry units there and come back for more.
- [Formation line](formation-line.md): hold F and drag with the left button to line a group up along a drawn line.
- [Health-strip modes](health-bars.md): the `[VERA] HealthBars=` client option.
- [RA2 Mode](ra2-mode.md): switch between original Red Alert 2 and Yuri’s Revenge.
- [Lobby player colours](skirmish-colors.md): the thirty colours a lobby lists, and `[SkirmishColors]` for a mod's own.
- [Interface layout](interface-layout.md): `veraui.ini`, a mod's own places for the sidebar, the command bar and the sidebar's parts.
- [VERA AI](vera-ai.md): the stronger computer opponent skirmish and online matches play, and the Options box that brings back the original game's AI.
- [Logs and crash diagnostics](logging.md): log line format, queue limits, emergency log, crash reports and the browser log export.
- [Computer players pick the nearest enemy](ai-nearest-enemy.md): the `[General] AINearestEnemy=` rules key that stops every computer player in a free-for-all from choosing the human as its enemy.
- [Jumpjets land beside a taken cell](jumpjet-land-nearby.md): the `[JumpjetControls] LandNearby=` rules key that sends a Nighthawk refused its landing cell to the nearest clear one.
- [Smooth Jumpjet facing](jumpjet-smooth-facing.md): the `[JumpjetControls] SmoothFacing=` rules key that stops a Nighthawk's body snapping at take-off and unload.
- [Level high-bridge decks](level-bridge-decks.md): a high bridge keeps one deck height, so a map can run it over a valley or a slope.
- [Minimap beacons](minimap-beacons.md): tick it in Options, press B and click the minimap to place a beacon far away.
- [Teammate cursors](teammate-cursors.md): see where the players sharing your starting point are pointing in an online or LAN match.
- [Menu reference](menu-reference.md): every page and menu a player can open, in or out of a match, with where each setting is saved.
- [Map format](map-format.md): bigger maps and maps for up to 30 players, for people who write map editors and tools.
- [Primary rotation](primary-rotation.md): select several factories and press I to have them take turns being the primary.
- [Per-factory production queues](multi-factory-production.md): the experimental Options box that gives every factory its own production queue and a bottom bar to pick the factories an order goes to; offline games only.
- [Playing several mods together](multi-mod-mode.md): how **Options → Mods** composes several installed mods in a chosen load order into one ephemeral `ActiveMod` without modifying folders on disk, including sequential `rules.wasm` and `ui.wasm` execution.
- [Random map Extras](random-map-extras.md): share codes, presets and choices that add to a generated map, and `RMGMD.INI [Extras]` for a mod's own.
- [External launches](spawn.md): `vera20k --probe` and `--generate-map`, which a launcher runs before a `-SPAWN` match, and the browser's `probe()` and `generate_map()`.
- [In-match chat box](in-match-chat-box.md): an experimental chat panel at the bottom left with All, Allies, PM and System tabs; online, PMs reach players outside the match.
- [Relation colours](relation-colours.md): press Alt+A to draw your side blue, your allies green and your enemies red, or Alt+T to give each enemy team a colour of its own.
- [SHP building turrets](ini-shp-turret-anims.md): the rules keys for a building turret drawn as a 32-frame animation.
- [Sidebar build-list columns](sidebar-columns.md): the Options list that lays three to five build pictures a row inside the sidebar's own width.
- [Skirmish cheat codes](skirmish-cheats.md) let you grant credits, reveal the map and spawn vehicles in an offline match.
- [Terrain deformation](terrain-deformation.md): the skirmish Game Options box that lets explosions dent the ground and nukes leave craters.
- [Superweapon Limit](superweapon-limit.md): the skirmish Game Options slider that allows up to 20 of each superweapon, each charging its own shot, and the `SuperWeaponPerBuilding=` key.
- [Fix Original Gameplay Bugs](original-bug-fixes.md): the skirmish Game Options box that fixes the original game's gameplay bugs and rules slips VERA otherwise plays as the original does, such as 150-times Prism Towers and elite Flak weapons weaker than their rookie forms.
- [No Harvester Auto-Attack](no-harvester-auto-attack.md): the Game Options box that stops units choosing harvesters as targets by themselves, while harvesters still take damage.
- [Computer Takeover](computer-takeover.md): the computer plays on the base of a player who left their team, online that of anyone who is away until they are back, and in a skirmish yours while you look on.
- [Upgrade Crate Limit](upgrade-crate-limit.md): the skirmish Game Options slider that lets one unit take the same Armor, Firepower or Speed crate up to 1024 times.
- [Extra Upgrade Crates](extra-upgrade-crates.md): the skirmish Game Options checkbox that adds Range, Rate of Fire, HP and Healing crates.
- [Upgrade Symbols](upgrade-symbols.md): the symbols under a unit for the upgrade crates it holds, and the pop-up of a gain.
- [Dropship loadout](dropship-loadout.md): `[Basic] StartingDropships=`, Tiberian Sun's screen for buying units before a mission and the dropship reinforcements that bring them.
- [Tiberian Sun ice](ts-ice.md): Ice Lake, the bundled ice tiles for snow maps, and Firestorm's ice mechanics.
- [Stock rules retail leaves off](dormant-stock-rules.md): `Assaulter=`, `CanDetonateTimeBomb=` and other gamemd keys only a mod or map switches on.
- [Tiberian Sun Ion Cannon](ts-ion-cannon.md): `Type=IonCannon`, the Tiberian Sun superweapon that fires an ion blast at a cell, which a mod or map switches on by listing it.
- [Concurrent Lightning Storms](lightning-storm-concurrency.md): `[General] LightningStormMaxConcurrent=`, which lets a mod or map run several storms at once; without it the retail one-storm game plays on.
- [Tiberian Sun limpets](ts-limpets.md): `LimpetFactor=`, `AV=`, `IsLimpetMine=` and `IsLimpetDrone=`, Firestorm's limpet mines that slow a vehicle and let its attacker see through it.
- [Tiberian Sun debris sounds](ts-anim-sounds.md): the `BounceSound=` and `ExpireSound=` keys Yuri's Revenge dropped, for bouncing debris and `[VoxelAnims]`.
- [Tiberian Sun webs](ts-webs.md): Firestorm's `Webby=` warheads, which pin infantry in place, with `IsWebImmune=` and the `Struggle` sequence.
