# Modding VERA20k

VERA20k is a new engine that reads Red Alert 2: Yuri's Revenge files directly. It is not a
patch on `gamemd.exe`: mods supply data files (and optional sandboxed Wasm modules), while
VERA20k implements the engine behavior that reads them. Your mods live in their own folder
and never change your original game installation.

## Jump to what you want to do

| Goal | Go to |
| --- | --- |
| Download a mod without leaving the game | [Downloading mods in-game](#downloading-mods-in-game-get-mods) |
| Make your first mod in two minutes | [Quick start: make your first mod](#quick-start-make-your-first-mod) |
| See what VERA20k supports and how it differs from `gamemd.exe` | [At a glance: VERA20k vs. original game](#at-a-glance-vera20k-vs-original-game) |
| Find your `Mods`, `Maps`, and game folders | [Where files live](#where-files-live) |
| Edit units, stats, AI, and VERA-only rules | [Editing rules, units, AI, and gameplay](#editing-rules-units-ai-and-gameplay) |
| Replace sprites, 3D models, audio, movies, UI, or text | [Art, 3D models, audio, movies, and UI](#art-3d-models-audio-movies-and-ui) · [Changing the game's text](#changing-the-games-text) |
| Add maps, map-wide INI layers, or custom campaigns | [Add a map](#add-a-map) · [Add to every map](#add-to-every-map) |
| Use Ares, Phobos, NPatch, Kratos, or Wasm modules | [Extensions and custom code](#extensions-and-custom-code) |
| Set metadata, custom filenames, or extension requirements | [`mod.ini`](#modini) |
| Install, select, or port a classic RA2 / external client mod | [Installing, selecting, and porting mods](#installing-selecting-and-porting-mods) |
| Play a mod over LAN or online | [Playing with others](#playing-with-others) |
| Share a mod, or troubleshoot problems | [Sharing your mod](#sharing-your-mod) · [Troubleshooting](#troubleshooting) |
| Browse every modding reference page | [More detail](#more-detail) |

---

<a id="try-the-trade-center-mod"></a>
## Try VERA20k Extended

Open **Options → Mods**, choose **VERA20k Extended** and press **Play**.
Start a local skirmish with any faction. Select a unit to open its command
panel. Select several types to see the commands they share. Click a portrait to
select just that type.

After building a War Factory, put down a powered **Oil Refinery** ($1,500)
and train a **Fuel Truck** ($600). Leave room by the two front edges. The
truck starts empty and parks beside the refinery to load. Each captured
Oil Derrick boosts production by 50%, up to two. The refinery works without one.

Leave trucks on **Auto** to visit vehicles at 90% fuel or less, or select
**Hold** to supply passing vehicles from one spot. Click the amber low-fuel
warning to select vehicles at 20% or less. Parked vehicles burn 30% of their
cruising rate. An empty tank cuts speed to a quarter until a refill.

Build an Allied War Factory and a Battle Lab to produce **Skywarden** for $900.
Keep your radar powered. Select the vehicle to steer its beam, adjust the arc
or change its scan mode. Ground sweeps take four seconds. **Air Track** follows
up to three aircraft continuously, with a separate beam for each contact.
Extended uses a GLB model with a smoothly turning antenna. The standalone
Skywarden mod keeps its voxel model.

Turn on **Fog of War** before starting the match and build a **Spy Satellite
Uplink**. The satellite scans a different strip every game minute. The fog
lifts for six seconds at each point. A faint blue tint on the minimap shows
the area in view. Keep the base powered to receive the scan. With fog off,
the uplink reveals the whole map as usual.

Build a power plant, an Ore Refinery and an Airforce Command HQ. The **Treasury**
then appears on the buildings tab. It costs $1,500, uses 25 power and has 750 HP
with steel armour. Only Allied countries can build one.

Select your Treasury to open the bond market. Drag the drawer up to
open a floating window, or drag its title bar back to the command bar to dock it.
Use **Market** to lend or borrow and **Holdings** to sell a bond or repay a loan.
You can hold six contracts. They stay with you if the bank is sold or captured.

The fixed rate applies for the entire term. **None** in the floating column
means fixed only. A number, including **+0.0%**, adds the current market rate
to the fixed rate. That part can change during the term. Both rates are per
game minute on face value. The price of a fixed bond generally rises when
market rates fall. Holding it to maturity returns its face value.

Choose **No mod** to return to the original game. The game installs the release copy
in `Mods/VERA20kExtended` once. It leaves existing copies of Extended and the
older `Mods/BullionVault` installation alone.

To restore a deleted copy or replace an older one, choose **Open Mods Folder**, then quit
the game. Show hidden files in that folder, rename or delete `VERA20kExtended` if it is
still there, delete `.VERA20kExtended.installed`, and start the game again. A renamed copy
still opens the saves made with it.
You can also import the release ZIP as a **New mod** with **Add Mod**.
See [the mod source and build instructions](https://github.com/YuriPlanet/vera20k/tree/main/tools/bullion_vault).

## Quick start: make your first mod

The fastest way to start is **Make Your Own** inside the game. It copies the original game's
core INI files into a fresh mod folder for you, so you don't need any extra tools.

1. Start VERA20k and open **Options → Mods → Add Mod → Make Your Own** (see
   [Start a new mod](#start-a-new-mod) for details on what it creates).
2. Open the new mod's folder, rename it if you like (for example `Mods/MyMod`), and open its
   `rulesmd.ini` in a plain text editor. Find `[E1]` (the GI) and change a couple of keys:

   ```ini
   [E1]
   Cost=100
   Strength=200
   ```

   > **Important:** A mod's `rulesmd.ini` or `artmd.ini` replaces the entire original file.
   > Always edit a full copy (like the one **Make Your Own** creates), never a file containing
   > only your changed section. To layer a small INI snippet onto every Skirmish and online map
   > without copying `rulesmd.ini`, see [Add to every map](#add-to-every-map).

3. Back in **Options → Mods**, select your mod and press **Play**. VERA20k restarts
   with your mod active (its name appears on the main menu), ready to test in Skirmish.

---

## At a glance: VERA20k vs. original game

| | Original game (`gamemd.exe`) | VERA20k |
| --- | --- | --- |
| Platforms | Windows | Windows, macOS, Linux, Android, and Web (browser) |
| Game files | MIX, INI, SHP, VXL, CSF, BIK, maps | Same retail files in the same search order, plus PNG/APNG/WebP pictures, `.glb` 3D models, `.opus` audio, `.webm` and `.mp4` movies, `strings.ini`, `veraui.ini`, and Wasm modules |
| DLL mods and exe patches | Run inside `gamemd.exe` | Cannot run (VERA20k implements supported extension keys natively and runs sandboxed Wasm modules) |
| Map size (`Width + Height`) | Up to 512 | Up to 1024 (with waypoints `0`–`18277`, `A`–`ZZZ`) |
| Players | 8 | Up to 120 in offline Skirmish and random maps; up to 30 in LAN or online matches |
| Player colours | 8 | 30, and a mod can [list its own](skirmish-colors.md) |
| Playing online | With `gamemd.exe` | Only with other VERA20k players |

### What you can and can't do

**You can:**

- Change costs, health, damage, speed, AI, game modes, and text.
- Add new units, buildings, weapons, superweapons, and commander personalities.
- Replace art, sounds, music, and movies using either original formats (`.shp`, `.vxl`,
  `.wav`, `.aud`, `.bik`) or modern ones (PNG/APNG/WebP, `.glb` 3D models, `.opus`, `.webm`, `.mp4`).
- Build larger maps with up to 120 starting positions (up to 120 offline, up to 30 in LAN
  and online matches) and multi-stage custom campaign series (`campaigns/<series>/campaign.ini`).
- Customize the match HUD layout (`veraui.ini`), battlefield status overlays (`[VeraStatus]`),
  lobby colours (`[SkirmishColors]`), end-game verdict cards (`[EndGameScreens]`), and random
  map extras (`RMGMD.INI [Extras]`).
- Use built-in extension keys from **Ares**, **NPatch**, **Kratos**, and the ported subset of
  **Phobos** in every official download, without compiling VERA20k yourself.
- Play your mod over LAN (which shares the host's gameplay INIs automatically), in direct
  `-SPAWN` launcher matches, or in online rooms (note that VERA Online rooms pin the official
  base gameplay INIs; see [Playing with others](#playing-with-others)).

**Only partly:**

- **Menus.** You can replace menu artwork (`widescreen/`, `ra2ts_l.bik`/`ra2ts_s.bik`,
  external client theme PNGs), but you cannot rearrange menu widgets.
- **The match screen.** With an [interface layout](interface-layout.md) (`veraui.ini`), you
  can place the sidebar on any edge, move or hide the command bar and sidebar parts, change
  sidebar size and build-grid columns, reposition messages, timers, banners, and tooltips,
  and add buttons, text, and extra build grids. Players can also drag panels in a match and
  keep their own layout. Arbitrary new widget types aren't supported yet.
- **Extensions and large conversions.** Official builds ship **Ares**, **NPatch**, **Kratos**,
  and the **ported subset of Phobos** (see [Extensions and custom code](#extensions-and-custom-code)).
  Selecting a large conversion's files does not guarantee support for unported extension keys.
- **Custom code ([Wasm modules](wasm-modules/guide.md)).** A mod or map can ship a sandboxed
  `rules.wasm` (simulation, AI, custom INI keys) and/or `ui.wasm` (client HUD and battlefield
  overlays) written in **Rust** or **TypeScript**. It is a `0.x` preview: API names and numbers
  may still change before 1.0.

**You can't:**

- Load DLLs, Syringe, or a patched `gamemd.exe`.
- Run native scripts or plugins outside sandboxed [Wasm modules](wasm-modules/guide.md)
  (which have no filesystem, network, or wall-clock access).
- Play without your own copy of the original game files.

### Engine and rules limits

Weapon and guard ranges can span the full map. To prevent runaway object creation and keep
matches deterministic, VERA20k caps single-entry spawn and count keys:

| Rule keys | Limit |
| --- | --- |
| `Cluster`, `ShrapnelCount` (magnitude), `MinDebris`/`MaxDebris`/lightning debris, `SpawnCount`, `NumParticles`, `NumberOfDocks` | 256 |
| `SpawnsNumber`, `SlavesNumber` | 128 |
| `CrateMinimum`, `CrateMaximum` | 512 |
| `ParticleCap`, `WeaponCount`, `Prerequisite.Lists`, `ParaDrop`/`SpyPlane` plane counts, `Lightning.ScatterCount` | 1024 |
| `[AI] AIBaseSpacing` | −16 through 16 cells |

---

## Where files live

VERA20k uses two folders: its own **VERA20k folder** (settings, mods, maps, logs) and your
original **game folder** (read-only). Put your mods in the first; your original install is
never modified.

### The VERA20k folder

| Platform | Where it is |
| --- | --- |
| Windows | With the official installer: next to `vera20k.exe` (Start menu → **VERA20K Mods** opens `Mods`). Unconfigured or portable builds default to `%LOCALAPPDATA%\VERA20k\`. |
| macOS | `~/Library/Application Support/VERA20k/` |
| Linux | `~/.local/share/VERA20k/` (or `$XDG_DATA_HOME/VERA20k/` if `XDG_DATA_HOME` is set to an absolute path) |
| Android | App-private storage (`files/`), managed inside **Options → Mods** (see [Android](android.md)) |
| Web (browser) | Virtual filesystem (`/mods/<folder>`) populated by the host page (see [Browser build](wasm.md)) |

| What you can put here | What it does |
| --- | --- |
| `Mods/<YourMod>/` | One subfolder per mod. See [The Mods folder](#the-mods-folder). |
| `Maps/` | Loose `.map`, `.yrm`, or `.mpr` files added to Skirmish (create the folder if absent). Online downloaded maps land here too. Mods with their own external client catalog use that catalog instead. |
| `vera20k.<language>.ini` | Adds a language or edits VERA20k UI text; optional `vera20k.<language>.subtitles.txt` and `vera20k.<language>.cameos` localize movie subtitles and sidebar cameos. See [translating](../../src/i18n/README.md). |
| `veraui.ini` | Player's own match-screen layout (layered on top of any mod's layout). See [interface layout](interface-layout.md#a-players-own-layout). |
| `musics/` | Custom background music (`music.ini` + `.wav`, `.aud`, or `.opus`). See [Opus sounds and music](opus-audio.md#custom-music). |
| Widescreen PNGs beside `VERA.INI` | Personal widescreen menu/loading/score PNGs (not inside a `widescreen/` subfolder) so you can keep **No mod** for Quick Match and unmodded rooms. See [widescreen pictures](widescreen.md#playing-with-others). |

The game keeps the game folder, active mod, options and hotkeys in **VERA.INI**.
On desktop, `--settings-dir DIR` selects a profile for that launch. Otherwise VERA20k
looks in its working folder, beside the executable and then in the platform folder
above. The macOS app and Linux AppImage start in the platform folder.
Keep your profile outside the original game folder. Saves, replays and logs
use the working folder. While you are in an online match, a small note on it stands
beside VERA.INI in `OnlineMatches/`, which [tells the lobby](lobby-protocol.md#matches-a-game-went-away-from)
if the game crashes. The game deletes it itself.

On upgrade, the first normal start with game files available imports the former
`config.toml` settings. If an old launcher crashed during a match, VERA uses its
backup of your original settings. Preferences already in your INI take priority.
Both old files are left untouched for older builds. Once the installation is
linked to its INI, changes to either old file have no effect.

- A custom profile keeps its folder. A small `VERA.INI` with `[Paths] SettingsDir`
  points to it. If the program folder is read-only or inside the original game,
  VERA keeps that link under `Profiles` in the platform folder.
- A portable installation that used the platform folder keeps its profile there.
  `[Paths] InstallDir` records the program folder and `InstallId` lets VERA
  recognize the same folder after a rename or drive-letter change, even if
  another drive has an identical game layout. A second copy upgrading from
  that shared folder gets its own INI beside the program when possible, or
  under `Profiles` when the folder is read-only or contains the original game.
  The launcher follows the same selection as the game.
- Relative `GameDir` paths start at the profile folder unless `InstallDir` gives
  the program folder as their base. Keep the same folder layout when moving
  a portable copy. A development checkout keeps its own profile.

The installer and [example](../../VERA.INI.example) set
`ImportSettings=yes` for fresh profiles. The first successful import of the original
game's options and hotkeys removes this flag.

> **Don't share your VERA20k folder with anyone** — it contains `Account.json`, your online
> sign-in. Also note that `rulesmd.ini`, art, and sounds do nothing if placed directly in the
> VERA20k folder; put them inside a mod folder under `Mods/`.

### The Mods folder

`Mods/` holds one subfolder per mod (VERA20k creates `Mods/` and a `README.txt` on first run).
When a mod is selected, VERA20k reads its files as if you had copied them on top of the game
folder — so any mod made to drop into a YR install works from its own folder here.

| What you can put in `Mods/<YourMod>/` | What it does |
| --- | --- |
| Loose game files (`rulesmd.ini`, `artmd.ini`, `aimd.ini`, `RMGMD.INI`, `.shp`, `.vxl`, `.hva`, `.pal`, `.wav`, `.aud`, `.bik`, etc.) | Replaces the original game's copy. Place directly in the mod folder, not in an arbitrary subfolder (retail subfolders like `Taunts/` keep their original relative path). |
| `expandmd00.mix`–`expandmd99.mix` | Replaces copies inside lower archives; higher numbers win. In non-Ares games, `langmd.mix` and `language.mix` load ahead of expansion archives; in Ares games, expansion and base archives mount ahead of `langmd.mix` and `language.mix`. Use `mod.ini` `[Archives]` for another expansion prefix. Same-named archives replace the install's archive in place. |
| `ares.mix` | With Ares set to **Auto**, a selected mod mounting `ares.mix` launches in [Ares](ares.md) mode from startup. Mounts after expansion archives and before `ra2md.mix`. |
| `ecache*.mix` and `elocal*.mix` | Loads after `expandmd*` and the core main, cache, and local archives (which win on shared names), and before the art, cameo, and theater archives (whose copies they replace). All `ecache*` archives load before all `elocal*` ones, sorted case-insensitively by name. |
| `mod.ini` | Optional display metadata, custom INI/archive filenames, and `[Extensions]` requirements. See [`mod.ini`](#modini). |
| `strings.ini`, `strings.<language>.ini` | Overrides individual game texts without replacing `ra2md.csf`. Client-only. See [Changing the game's text](#changing-the-games-text). |
| `veraui.ini` | Custom match HUD layout and `[VeraStatus]` unit overlays. Client-only. See [interface layout](interface-layout.md). |
| `veraprofile.json` | Legacy [Play Profile](play-profiles.md). The game ignores this file when loading a mod. |
| Modern media (`.png`/`.webp`, `.glb`, `.opus`, `.webm`, `.mp4`) | Replaces classic sprites, models, audio, and fullscreen/radar movies. See [Art, 3D models, audio, movies, and UI](#art-3d-models-audio-movies-and-ui). |
| `hd_art/pack/` | Client-only 2x/4x HD battlefield and sidebar art pack. See [HD art](hd-art.md). |
| `widescreen/` | Widescreen menu, loading, and score screen PNGs. See [widescreen pictures](widescreen.md). |
| Loose maps (`.yrm`, `.mpr`) | Listed in Skirmish while the mod is active. (Loose `.map` files in a mod folder aren't auto-listed unless named in a `.pkt` or external client catalog; see [Add a map](#add-a-map).) |
| `campaigns/<series>/campaign.ini` | Authored single-player or co-op/multiplayer campaign series. See [campaign manifests](campaign-manifest.md). |
| `rules.wasm`, `ui.wasm` | Sandboxed Wasm simulation or client UI modules. See [Wasm modules](wasm-modules/guide.md). |
| Non-game `.ini` files *only* | When a folder holds no game-readable files besides non-game `.ini` files (and allowed notes/metadata), those INIs merge onto every Skirmish and online map. See [Add to every map](#add-to-every-map). |
| `mod-files.txt` | Checksum list of the mod's files, so others can tell whether their copy is complete. See [A mod's file list](#a-mods-file-list). |

**Unmodded baseline (No mod) and safety notes:**

- With **No mod** selected, an `ares.mix` already sitting in your game folder is ignored when
  Ares is on **Auto** (it loads only if Ares is **On**, never if **Off**). Selecting any mod
  with Ares on **Auto** inherits that game-folder `ares.mix` (activating Ares mode) unless
  the mod provides its own `ares.mix`, which takes precedence. The optional `langrule.ini`
  override is also skipped with **No mod** (whether loose or archived), while translated
  `.csf` tables still load; selected mods keep `langrule.ini`.
- A mod is a data package (plus optional sandboxed Wasm). VERA20k **never** runs a mod's
  `.exe`, `.dll`, or launcher; a manifest only selects resources and supported engine features.
- A mod's own license and terms still apply. Some authors prohibit running their mod in other
  engines — check a mod's terms before using it; VERA20k does not support mods whose terms
  forbid it.

### The game folder

This is your Red Alert 2: Yuri's Revenge installation folder (containing `ra2md.mix`, etc.).
VERA20k only reads it. `[Paths] GameDir` in `VERA.INI` points to it:

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
```

Windows backslashes are literal. A folder containing a semicolon needs double quotes.

Until `GameDir` names a folder with the game, the macOS `.app` and the Linux AppImage set it
for you when they start. A game copied into `ra2` in the VERA20k folder, or into one folder
inside it, is used without a question (on Linux that is `~/.local/share/VERA20k/ra2`, or
`$XDG_DATA_HOME/VERA20k/ra2` when `XDG_DATA_HOME` is set). Otherwise they look for the game:
on macOS in Wine wrappers, CrossOver bottles and `~/.wine`; on Linux next to the AppImage, in
Steam and Wine prefixes, then up to three folders down in your home folder and on removable
drives (`/media`, `/run/media`). They offer the first folder found, or open a folder chooser.
On Linux, these questions need Zenity or KDialog. Without either, the AppImage uses the first
folder found, unless `GameDir` already names another folder, which it keeps. When it has no
game, the error screen asks you to copy the game into that `ra2` folder, with buttons that
start VERA20k again and open the folder.

You do not need to put anything in the game folder. Loose files placed there apply to every
launch (with or without a mod), so keep mod work in `Mods/` instead.

---

## Creating and editing a mod

### Start a new mod

Open **Options → Mods → Add Mod** and press **Make Your Own**. If a mod is highlighted in the
list, choose **New mod** first.

- VERA20k creates `Mods/New Mod` (`New Mod 2`, …, up to `New Mod 99` if taken) on desktop,
  or asks you for a folder name first on Android.
- It copies six core files from your unmodded game install: `rulesmd.ini`, `artmd.ini`,
  `aimd.ini`, `soundmd.ini`, `evamd.ini`, and `thememd.ini`.
- It writes commented starter templates for `mod.ini` and `veraui.ini` (with a ready-to-try
  sidebar-left example).

Until you edit those copies, the new mod plays identically to the original game. Press
**Open Folder** (desktop) to edit them, rename the folder if you want, then
[pick the mod](#pick-a-mod). To start over, delete the folder and press **Make Your Own** again.
It never overwrites an existing folder and never touches your original install.

> Returning users: the older `VERARULES.INI` personal-rules file has been retired in favor of
> **Make Your Own** (see [personal-rules.md](personal-rules.md)).

### Inspecting and extracting original files

- **Core INIs (no extra tools):** **Make Your Own** already copies the six main INI files.
- **Windows GUI tool:** XCC Mixer can browse and extract any file from `.mix` archives
  (`rulesmd.ini` is normally inside `expandmd01.mix`; `artmd.ini` is inside `localmd.mix`
  nested in `ra2md.mix`).
- **Source-build CLI tools (Windows, macOS, Linux):** After
  [building VERA20k from source](../../README.md#build-and-run), two helper binaries make
  modding much easier without Windows-only tools:
  - **Dump all stock YR & mode INIs:**
    ```sh
    cargo run --bin extract-ini -- "<game folder>"
    ```
    (The path argument is optional if `$RA2_DIR` or `VERA.INI` is already configured.)
    Files land in `./ini/`.
  - **Inspect archives, INIs, art, campaigns, and Wasm (`asset`):**
    ```sh
    cargo run --bin asset -- --help
    ```
    `asset` prints JSON. Archive, INI, and art inspection verbs accept `--mod-dir <path>` to
    inspect your mod overlaid on retail files (standalone verbs `audio-export`, `mix-rebuild`,
    `wasm-*`, and `campaign-check` take direct file paths or `--ra2-dir` instead):
    - *Browse & extract:* `find`, `ls`, `archives`, `info`, `extract`, `art-for`, `render`,
      `csf-get`, `csf-grep`, `sound`, `bag-ls`, `compare`
    - *Inspect resolved INIs:* `ini-roots`, `ini-get`, `ini-type`, `ini-expand`
    - *Export retail art to modern formats:* `export-picture` (SHP/TMP → APNG + mask),
      `export-model` (VXL/HVA → `.glb` + mask), `audio-export` (bag/WAV → PCM WAV)
    - *Repack unencrypted MIX archives:* `mix-rebuild`
    - *Validate campaigns & Wasm:* `campaign-check`, `wasm-check`, `wasm-embed`, `wasm-extract`
- **Retail INI key reference:** [ModEnc](https://modenc.renegadeprojects.com/) documents what
  original Yuri's Revenge INI sections and keys do.

### Editing rules, units, AI, and gameplay

Edit `rulesmd.ini`, `artmd.ini`, or `aimd.ini` directly in your mod's folder (or declare custom
filenames in [`mod.ini` `[Files]`](#modini)). To add new units, buildings, or weapons, register
them in `rulesmd.ini` and `artmd.ini` just as in the original game and place their art in the
mod folder. As in `gamemd.exe`, rules inside a map file override the mod's rules for that match.

Key things VERA20k adds for rules and AI modders:

- **Computer opponents** use your mod’s AI scripts at Easy, Medium and Brutal.
  Selecting [VERA AI](vera-ai.md#which-rules-apply) explicitly starts the adaptive
  commander. The legacy `[General] VeraAI=` setting only affects historical controllers.
- **INI directives** let a mod extend the player's own files. Every build supports
  `[$Include]` and `$Inherits=`. VERA20k Extended lists `rulesmd.ini` first and its own
  `vault-rules.ini` second so the bank can use the existing rules. When Ares is active,
  `[#include]` works in documents without `[$Include]`. See [INI directives](ini-directives.md).
- **Large-map & AI rules keys:**
  - `[General] AINearestEnemy=yes` — makes free-for-all AI pick the nearest enemy instead of
    ganging up on the human player ([ai-nearest-enemy.md](ai-nearest-enemy.md)).
  - `[General] AIMassTeamPhase=yes` — recommended for 9–120 player maps so high-index AI houses
    don't wait 20+ minutes for their first team check ([ai-mass-team-phase.md](ai-mass-team-phase.md)).
  - `[AIPersonalities]` and `[CommanderFeedback]` — reweight or deny AI triggers per commander
    and attach radar video clips + subtitles for match events ([ini-commander-personalities.md](ini-commander-personalities.md)).
- **VERA-only rules keys:**
  - [Corridor A*](../../src/sim/pathfinding/README.md#corridor-a) coordinates group movement through narrow passages and over bridges by default. Set `[General] AStarCorridor=no` in the map or rules INI to restore the original pathfinder offline. In a network room the host’s pathfinding choice takes precedence.
  - Concurrent Lightning Storms: `[General] LightningStormMaxConcurrent=` ([lightning-storm-concurrency.md](lightning-storm-concurrency.md))
  - Per-building superweapons: `SuperWeaponPerBuilding=yes` ([superweapon-limit.md](superweapon-limit.md#rules-keys))
  - Jumpjet landing & facing: `[JumpjetControls] LandNearby=` ([jumpjet-land-nearby.md](jumpjet-land-nearby.md)) and `SmoothFacing=yes` ([jumpjet-smooth-facing.md](jumpjet-smooth-facing.md))
  - Terrain deformation keys (`[CombatDamage] TerrainDeformation=yes`, warhead `Deform*`) ([terrain-deformation.md](terrain-deformation.md))
  - Random map extras (`RMGMD.INI [Extras]`: farms, landmarks, fair tech, derelicts, fences, lighting moods) ([random-map-extras.md](random-map-extras.md#for-modders))
- **Dormant stock & Tiberian Sun mechanics** (off in stock YR; opt-in per mod or map):
  - Dormant `gamemd` keys such as garrison-clearing `Assaulter=yes`, `CanDetonateTimeBomb=`,
    and visceroid types ([dormant-stock-rules.md](dormant-stock-rules.md))
  - 32-frame SHP building turrets (`TurretAnim=`) ([ini-shp-turret-anims.md](ini-shp-turret-anims.md))
  - Breakable ice and custom snow theaters ([ts-ice.md](ts-ice.md))
  - Ion Cannon superweapon (`Type=IonCannon`) ([ts-ion-cannon.md](ts-ion-cannon.md))
  - Limpet mines & drones ([ts-limpets.md](ts-limpets.md))
  - Webby warheads (`Webby=`, `Struggle`) ([ts-webs.md](ts-webs.md))
  - Debris `BounceSound=` and `ExpireSound=` ([ts-anim-sounds.md](ts-anim-sounds.md))

### Art, 3D models, audio, movies, and UI

You can replace any asset in its original format, or use VERA20k's modern formats:

- **Pictures (PNG / APNG / WebP) & 3D models (`.glb`):** Declare `Picture=`, `PictureSize=`,
  `CameoPicture=`, `AltCameoPicture=`, `Model=`, `ModelSize=`, or `ModelVoxels=` in `artmd.ini`
  (or `PictureFileName=` in theater INIs, or `NAME.png`/`.webp` for cursors, pips, beacons,
  insignia, and sidebar art). Works for units, buildings, cameos, animations, overlays, trees,
  tiles, projectiles, and debris, and stays crisp when zoomed in. Use `asset export-picture`
  and `asset export-model` to export starter files from retail SHP/VXL art. Start with the
  [picture and model tutorial](picture-model-tutorial.md), or read the full
  [reference](picture-model-art.md).
- **Client-only HD art packs (`hd_art/pack/`):** Ship 2x upscaled battlefield sprites,
  terrain, and overlays, plus 4x voxel pictures and sidebar art, as PNG or WebP (toggled
  in-game with **Page Up**). Purely visual — players don't need matching packs online
  ([HD art](hd-art.md)).
- **Opus audio & custom music:** Drop `<name>.opus` in your mod folder or archive to replace
  any sound effect, voice, EVA line, taunt (`Taunts\*.opus`), or music track — even without
  `audio.bag` or `THEME.MIX` ([Opus sounds and music](opus-audio.md)). Players can also add
  custom background music in `<VERA20k>/musics/` ([custom music](opus-audio.md#custom-music)).
- **[Movies](webm-movies.md) and subtitles.** For fullscreen movies and radar clips,
  VERA tries `<name>.webm` (AV1/Opus), then `<name>.mp4` (H.264/AAC on Windows, macOS
  and Linux with FFmpeg), then `<name>.bik`. Browsers play only Bink. Main-menu loops still
  require Bink (`ra2ts_l.bik` or `ra2ts_s.bik`, loose or in a mod MIX; VERA tries the slot
  for the current window size first, falls back to the other size, and requires width and
  height within a factor of two so brief wide launcher banners are skipped). Movie subtitles
  support `vera20k.<lang>.subtitles.txt` and `[VERA] MovieSubtitleOutline=yes`
  ([movie subtitles](movie-subtitles.md)).
- **Menu, loading, and end-game art:** Compatible mod art overrides stock art in the startup
  splash, setup screens, loading screens, match controls, and score screens, using matching
  palettes with built-in style fallbacks. Add a `widescreen/` folder for widescreen menus,
  loading screens, and score pages ([widescreen pictures](widescreen.md)), and
  `[EndGameScreens]` for per-country victory/defeat verdict cards and music
  ([end-game screens](ini-end-game-screens.md)).
- **Match screen layout (`veraui.ini`) & unit status bars (`[VeraStatus]`):** Move, resize,
  or hide the sidebar, command bar, build grids, messages, timers, banners, and tooltips, or
  add custom buttons, text, and extra grids ([interface layout](interface-layout.md), copyable
  starter [`docs/examples/veraui.ini`](../examples/veraui.ini), built-in default
  [`src/ui/veraui_default.ini`](../../src/ui/veraui_default.ini)). Use `[VeraStatus]` in
  `veraui.ini`, a map, or `ui.wasm` to draw custom bars, pips, icons, and numbers over units
  and buildings ([status templates](wasm-modules/status-templates.md)).
- **Lobby player colours:** Define up to 22 custom skirmish colours beyond the 8 stock ones in
  `[SkirmishColors]` ([lobby player colours](skirmish-colors.md#the-list)).

### Changing the game's text

To change individual labels (unit names, buttons, tooltips) without replacing the whole string
table (`ra2md.csf`), place a UTF-8 `strings.ini` in your mod's folder (or inside a mounted MIX
archive):

```ini
; strings.ini: UTF-8 text
[Strings]
GUI:ExitGame=Leave the battlefield
NAME:MTNK=Grizzly Battle Tank
VERA:ChooseMap=Pick a battlefield
```

- **Finding label keys:** Tick **`Show String Keys (Ctrl+Alt+K)`** under
  **Options → Experimental** (or **Options → General**), then press `Ctrl+Alt+K` (rebindable)
  to toggle keys on any screen.
- **Formatting:** `\n` inserts a line break. A line starting with `;` is a comment; `;` after
  text is kept as part of the text. Plural forms (`LABEL[one]=`) are not supported here.
- **Per-language overrides:** `strings.<language>.ini` (such as `strings.th.ini` or
  `strings.de.ini`, matching VERA20k's `vera20k.<tag>.ini` language tag) applies only when
  that language is selected under **Options → Enhancements → Language** (or
  **Options → General**). It wins over `strings.ini`, which applies in every language.
- **Precedence:** `strings.<language>.ini` > `strings.ini` > `vera20k.<tag>.ini` > `.csf`
  tables. With **Show String Keys** toggled on, keys still display instead of text.
- **Scope & online play:** A `strings.ini` in the game folder also works; a mod's `strings.ini`
  replaces it as a whole file (not label by label). Restart (or start a new match) after edits.
  `strings*.ini` files are client-only, so players with different texts can play together.
- **Ares string tables:** Whenever Ares is active at startup (via `ares.mix`, `mod.ini`, or
  Options), `ares.csf`, `ares_<lang>.csf` (using retail CSF language codes such as `us`, `ge`,
  `fr`), `stringtable00.csf`–`stringtable99.csf` (later files win), and inline `NOSTR:text`
  labels (such as `UIName=NOSTR:Heavy Tank`) work automatically.

### Add to every map

Some INI files are designed to merge into maps (such as standalone AI trigger/team packs).
Put such files in their own folder under `Mods/`, such as
`Mods/Stronger AI/Stronger AI.ini`, and [pick that folder](#pick-a-mod). VERA20k merges them
into every Skirmish and LAN/online match (Battle, Free For All, Man Battle, Siege, and Unholy).
Campaigns, Cooperative matches, and Random/Generated maps do not apply them.

This mode activates **only when the folder contains no other game-readable files**:

- **Allowed alongside the addition INIs:** subfolders, system files (dotfiles, `Thumbs.db`,
  `desktop.ini`, `__MACOSX`), `mod.ini`, `veraui.ini`, `strings.ini`, `strings.<tag>.ini`,
  `mod-files.txt`, extensionless files (such as `LICENSE`), and notes/web/image files
  (`.txt`, `.md`, `.pdf`, `.png`, `.jpg`, `.jpeg`, `.gif`, `.url`, `.htm`, `.html`).
- **Disqualifies the folder (treats it as a normal mod instead):** any file ending in `md.ini`
  (such as `rulesmd.ini` or `all04dmd.ini`), any stock or `[Files]`-selected game INI, or any
  archive, art, audio, or other file (such as `.mix`, `.shp`, `.bmp`). `logs/ra2.log` reports
  which files were added or which file disqualified the folder.

Rules for map additions:

- Per-file limit is 8 MiB. Where the map and the addition set the same key, the addition wins;
  all other sections and keys are added.
- Multiple addition INIs merge in case-insensitive filename order, so later files win on
  conflicts.
- List sections such as `[TeamTypes]` merge by key; an existing key replaces the map's entry,
  so give each new entry a unique key.
- Ares-only keys work only when [Ares](ares.md) is active.
- Files are read at startup — restart VERA20k after editing. Everyone in an online match needs
  the same files. If a file cannot be parsed, VERA20k names it when a match starts.

### Add a map

- **Standalone maps and packs** can go directly in VERA20k's `Maps/` folder or in
  subfolders. Extract the `.map`, `.yrm`, or `.mpr` files and restart the game.
  In Skirmish, look under the map's game mode (usually Battle). The desktop launcher
  also scans subfolders in your custom maps directory.
- **Mod-specific maps:** Put loose `.yrm` or `.mpr` files directly in that mod's folder (or
  the game folder). Loose `.map` files in a mod folder aren't auto-scanned unless listed in a
  `.pkt` or external client catalog — name them `.yrm`/`.mpr` or put them in `Maps/`. As in
  the original game, a map can override any rule for that match.
- **Downloads & deduplication:** New map exports and online downloads save as `.map`. If you
  already have an identical file (including `.yrm` or `.mpr`), VERA20k reuses it under its
  existing name.

VERA20k map extensions:

- **Bigger maps:** Under `[Map]`, `Size=` width + height can add up to **1024**.
- **More players:** Under `[Basic]`, add `MaxPlayers=` from **9 to 120** (requires start
  waypoints numbered `0` through `MaxPlayers - 1`). Offline Skirmish can use up to 120; LAN
  and online matches seat up to 30. For large AI matches, also set
  `[General] AIMassTeamPhase=yes` ([ai-mass-team-phase.md](ai-mass-team-phase.md)).
- **Breakable ice:** Set `VeraIce=yes` under `[Map]` on a `SNOW` map and paint crossings with
  the bundled ice tiles — players need only your map file
  ([ice setup](ts-ice.md#use-the-bundled-ice-in-a-map)).
- **Level high-bridge decks:** High bridges automatically keep a level deck over dips and
  slopes ([level-bridge-decks.md](level-bridge-decks.md#for-mapmakers)).
- **Map editor / tool details:** See [map format](map-format.md).

**Custom campaign series:** Put `campaigns/<series>/campaign.ini` inside your mod (or game
folder) to author single-player or co-op/multiplayer multi-stage campaigns with role-to-House
bindings, branching routes, state carry-over, per-stage rules, and headless validation via
`asset campaign-check`. See [campaign manifests](campaign-manifest.md) and
[manifest keys](campaign-manifest-keys.md).

---

## Extensions and custom code

### Built-in engine extensions

Official VERA20k downloads compile **Ares**, **NPatch**, **Kratos**, and the **ported subset
of Phobos** into every build — you do not need to compile a custom binary to use them. Each
has an **Auto / On / Off** switch under the main menu's **Options → Extensions**.

| Extension | In official builds? | How it turns on (under **Auto**) | Reference |
| --- | --- | --- | --- |
| **Ares** | Yes (ported features) | `mod.ini` `[Extensions] Ares=yes`, selected mod's `ares.mix`, client-folder `ares.dll` + `ares.dll.inj`, `[General] Ares=yes`, or Ares-only keys | [ares.md](ares.md) |
| **Phobos** | Yes (ported subset; unported parts not compiled) | `mod.ini` `[Extensions] Phobos=yes`, `[General] Phobos=yes`, or supported Phobos keys *(note: `Phobos.dll` is ignored)* | [phobos.md](phobos.md) |
| **NPatch** | Yes (ported features + NPExt bug fixes) | Individual NPatch keys / superweapon actions activate their own features; `[General] NPatch=yes` (or **On**) also enables the NPExt bug fixes | [npatch.md](npatch.md) |
| **Kratos** | Yes (5 features: `*CrawlingFLH`, `ShowMeTheMoney`, `AAOnly`, `NoMoneyNoTalk`/`DontNeedMoney`, `Wreck`) | `mod.ini` `[Extensions] Kratos=yes`, `[General] Kratos=yes`, or Kratos keys | [kratos.md](kratos.md) |
| **RA2 Mode** | Yes (desktop & Android) | Main-menu edition toggle (desktop), **Options → Experimental → RA2 Mode** (Android), or `-ra2` CLI flag; classic RA2 mods also auto-detect their INI family | [ra2-mode.md](ra2-mode.md) |

### Sandboxed Wasm modules (`0.x` preview)

When INI keys aren't enough, a mod or map can include deterministic WebAssembly modules:

- **`rules.wasm`:** Runs inside the simulation (custom INI keys and events, combat/movement
  hooks, custom AI house controllers). Embedded in a map via `asset wasm-embed` or dropped
  into a mod folder.
- **`ui.wasm`:** Runs on the client (custom HUD panels, battlefield decorations, map markers,
  and `[VeraStatus]` templates).
- **Languages:** First-class SDKs and step-by-step tutorials exist for both **Rust** and
  **TypeScript** (`@vera20k/sdk` via AssemblyScript).
- **Sandbox:** No filesystem, network, or wall-clock access; deterministic across desktop,
  Android, and browser.

Start with the [Wasm modules guide](wasm-modules/guide.md) or browse the full
[Wasm docs index](wasm-modules/README.md) (including [Rust](wasm-modules/rust-tutorial.md)
and [TypeScript](wasm-modules/ts-tutorial.md) tutorials, UI tutorials, SDK references, and
[implementation status](wasm-modules/status.md)).

---

## Configuring a mod

### mod.ini

`mod.ini` is optional and lives directly inside `Mods/<YourMod>/`. Save it as UTF-8, at most
64 KiB. Section and key names ignore case, and `;` starts a comment (strips the rest of the
line, so avoid `;` inside text values). Display values under `[Mod]` keep their first 300
characters; loading values under `[Files]`, `[Archives]`, and `[Extensions]` are strictly
validated.

```ini
[Mod]
Name=My Mod
Version=1.2
Author=Your name
About=A heavier Rhino tank and a new snow tank.
Terms=Free to share. Ask before you reuse the art.
Needs=0.4.8
```

- `Name` and `Version` label the mod in the Mods menu and main menu (defaults to the folder
  name if omitted).
- `Author`, `About`, and `Terms` appear in the Mods menu when the mod is highlighted.
- `Needs` sets the minimum VERA20k version required to play the mod. An older build shows the
  required version in the Mods menu (and cannot play or mix it), and if already configured in
  `VERA.INI`, explains why and starts unmodded. Leave it out unless your mod depends on a
  newer engine feature.

Mods can opt into the same unit controls and local skirmish radar as Extended.
Both default to off. These presentation defaults follow the selected mod even
if its folder is renamed. Explicit settings under `[VERA]` in `VERA.INI` take
precedence. A radar vehicle also needs `Radar=yes` on its unit type.

```ini
[HUD]
UnitCommandPanel=yes
RadarCoverage=yes
```

An unarmed radar vehicle with `Turret=yes` and `TurretSpins=no` can set
`Radar.Arc=120` to use Skywarden’s directional controls. The 120°, 90° and 60° arcs reach 30, 36 and 45 cells on the ground.
Ground range changes gradually as the arc adjusts. Air Track searches out to
45, 54 and 67.5 cells respectively. Auto uses the extra range for established
air tracks. Radar buildings keep their 30-cell radius.

Extended also sets `SpySatPasses=yes` under `[General]` in its rules INI.
This applies to buildings with `SpySat=yes` in matches with Fog of War.
The scan follows the match clock even when the local radar display is off.
The setting defaults to off and campaigns retain their usual visibility rules.

To use custom INI/catalog filenames, archive prefixes, or startup extension requirements, add
loading sections (these fictional names show the format; your mod must supply the named files):

```ini
[Files]
Rules=example-rules.ini
Art=example-art.ini
AI=example-ai.ini
Modes=example-modes.ini
MapCatalog=example-maps.pkt

[Archives]
ExpansionPrefix=expand_example
MapPrefix=maps_example
Multiplayer=example-multiplayer.mix
Theme=example-music.mix
MoviePrefix=movies_example

[Extensions]
Ares=yes
Kratos=no
Phobos=no
```

- **`[Files]`** selects INI roots and catalogs (`Rules`, `Art`, `AI`, `Sound`, `Eva`,
  `TheaterSuffix`, `Theme`, `Battle`, `Mission`, `MapSelect`, `Modes`, `MapCatalog` — see the
  [complete filename table](ini-roots.md#a-mods-files)). Values must be plain basenames (no
  paths or wildcards). Including `[Files]` resets omitted keys to stock YR defaults rather than
  inheriting custom host `VERA.INI [INI]` settings.
- **`[Archives]`** renames existing startup archive slots (`ExpansionPrefix`, `MapPrefix`,
  `Multiplayer`, `Theme`, `MoviePrefix`) while keeping their order and fallback rules. Omitted
  keys keep stock names; it never scans for arbitrary extra archives.
- **`[Extensions]`** declares startup extension requirements. Currently supported keys are
  **`Ares`**, **`Kratos`**, and **`Phobos`**:
  - `Ares=yes`, `Kratos=yes`, or `Phobos=yes` promotes the player's **Auto** setting to **On**
    for this launch without altering saved options; if the player set that extension to **Off**,
    VERA20k refuses the mod and explains how to turn it back on.
  - `no` (the default) declares no requirement — it does not force an extension off.
  - **Watch out:** Unlike `[Mod]`, `[Files]`, and `[Archives]` (where unknown keys are
    ignored), every key in `[Extensions]` is checked as a boolean, and **any unrecognized key
    set to `yes`/`true`/`1` (such as `NPatch=yes`) refuses the mod**.
    NPatch turns on automatically from `[General]` or its INI keys instead.
- Adding any `[Files]`, `[Archives]`, or `[Extensions]` section disables automatic classic RA2
  and external client folder detection so your manifest has full control. Invalid values refuse
  the mod. Restart VERA20k after changing `mod.ini`.

---

## Installing, selecting, and porting mods

### Pick a mod

1. Open **Options → Mods**. The list shows **No mod** (original game), your [mixes](#mix-mods)
   and every folder in `Mods/`.
2. Select a mod and press **Play**. VERA20k restarts into it and shows its name on the
   main menu. Pick **No mod** the same way to return to the original game.
3. On desktop, **Open Mods Folder** opens `Mods/` in your file manager.

To remove a mod, select it and press **Delete**. VERA20k asks first, then deletes the mod's
folder for good. On desktop, play something else first if the mod is in use. If a mix uses the
mod, the question names the mix: it goes on without the mod, or goes too when only one mod is
left in it or another mix has the same mods in the same order.

<a id="mix-mods"></a>
### Mix mods

You can put up to 32 mods together in a mix, which you then play like a single mod:

1. In **Options → Mods**, press **Mix Mods**. It lists your installed mods.
   To change an existing mix, select it and press **Edit Mix**: the same page
   opens with its mods in order. Make your changes, press **Save Mix**, confirm
   its name, and the mix is updated in place.
2. Select each mod you want and press **Add to Mix**. Mods in the mix move to the top of the list
   with their place in the order: `[1]`, `[2]` and so on. For a mod that is in the mix, the same
   button is **Remove from Mix**.
3. The mods load in the order they stand in the list. Where two mods change the same thing, the
   later one wins, so keep a big mod that changes the whole game first and small ones after it.
   Select a mod in the mix and press **Move Up** or **Move Down** to change its place.
4. For a new mix, press **Create Mix**, give it a name and press **OK**. It is now in the list
   on the Mods page, marked with how many mods it has.
5. Press **Play** there. VERA20k restarts with the mods in that order.

Make as many mixes as you like and switch between them on the Mods page. To change a saved mix,
select it, press **Edit Mix** and then **Save Mix**: its name, mods and order are updated in place.
To remove one, select it and press **Delete**: the mods in it stay installed.

Mixing doesn't change your mod folders. Not every pair of mods works together: the page warns you
when two of them each replace the whole game's rules. For online and LAN games, everyone needs
the same mods in the same order. [Playing several mods together](multi-mod-mode.md) explains how
files are combined.

Skirmish keeps your saved choices where the mod supports them; an unavailable faction reverts
to **Random**. The Mods menu saves your selection under `[Paths] Mod` in `VERA.INI` (in the
VERA20k working/data folder), which you can also edit directly:

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
Mod=MyMod
```

#### Command-line switches

Command-line flags override `VERA.INI` for one launch (handy for desktop shortcuts):

| Switch | What it does |
| --- | --- |
| `--mod MyMod` | Starts with `Mods/MyMod`. |
| `--no-mod` | Starts the original game. |
| `-ra2` | Starts in Red Alert 2 mode (original RA2 INI/archive family). |
| `--probe --mod MyMod` | Prints rules/mod compatibility info headlessly (see [external launches](spawn.md)). |

#### Downloading mods in-game (`Get Mods`)

On Windows, macOS and Linux, **Options → Mods → Get Mods** lists mods, opponent bots
and co-pilots. For a mod, follow these steps.

1. Select a mod to see its size, its maker, what it does and its terms, then press
   **Download**. The button stays dark for a mod that needs a newer VERA20k.
2. VERA20k checks the file, installs it in its own folder in `Mods/` and asks whether to play
   it now. **Restart** starts it; **Later** keeps it for when you want it.

- After a short break in the connection the download continues by itself. When it stops, or
  you press **Cancel**, press **Download** again and it continues where it was. `Mods/` keeps
  the latest unfinished download, in a file whose name starts with `.vera20k-download-`.
- **New version** marks a mod you have an older version of. The new one gets a folder of its
  own, and the old one stays until you delete it on the Mods page.
- **Uninstall** takes the place of **Download** for a mod, bot or co-pilot you already have. It
  asks first, then deletes the files. If you have several versions, it takes the one the library
  has. The question names the folder when a mod's name doesn't tell it.

#### Downloading bots and co-pilots

Choose **Download** for a bot or co-pilot in **Get Mods**.
Each download is a single checked WebAssembly file. You can use it without restarting
or changing your active mod.

- **Bot** takes a computer seat. Choose it in that seat's AI list. Bots go in `Bots/`.
- **Co-pilot** helps you play your own side in Skirmish. It cannot give orders in Campaign or
  online. After the download the game asks whether to use it. **Yes** picks it and turns on
  **Allow Automation**. **No** leaves it installed and unused.
- **Options → Extensions** shows the **Co-pilot** list when a co-pilot is installed.
  Select **Off** to clear the choice. Uninstalling the selected co-pilot in Get Mods also
  clears it.
- **Allow Automation** starts off. It lets client modules give orders, including those
  of mods and maps. The switch appears with an installed co-pilot, an active mod or local
  map with a client module, or a configured controller. It stays available while on so you
  can revoke permission even after uninstalling. Clearing the co-pilot leaves it unchanged.
- A co-pilot from Get Mods supplies its own controls in the match. The separate delegation
  and beacon shortcuts in **Keyboard** are for a configured controller or an approved LAN
  guest.
- While an installed co-pilot is picked and may give orders, Skirmish also shows a **Co-pilot**
  menu with the same two settings. Without the permission the co-pilot does not load into
  matches, nor into a save begun without it, so none of its buttons show.

Changed your mind during a module download? **Cancel** discards the unfinished file.
Updates keep the old version. Choose a new bot in its seat's AI list, and a new co-pilot in
**Options → Extensions**.

#### Importing mods in-game (`Add Mod`)

On both desktop and Android, **Options → Mods → Add Mod** imports ZIP archives or extracted
folders without copying files by hand. (Its **Make Your Own** starts a new mod instead: see
[Start a new mod](#start-a-new-mod).)

1. Open **Options → Mods → Add Mod**. If a mod is already highlighted, choose **New mod** or
   **Add parts to `<mod>`**.
2. Pick all ZIPs or folders for the mod, including patches:
   - On **Windows, Linux, and Android**, click **Choose ZIPs** or **Choose Folders**. (Linux
     uses Zenity or KDialog; without either, click **Open Mods Folder** or drag and drop.)
   - On **macOS**, click **Choose Parts** (hold Command to pick multiple ZIPs or folders).
   - Use **Add More** to pick additional parts, or drag and drop parts onto the window while
     the **Add Mod** dialog is open. For an extracted mod, pick the folder holding its files.
3. Parts start sorted by filename (ignoring letter case and `.zip`). Use **Move Up** and
   **Move Down** to match the mod's install order — later parts replace files at the same path.
4. Click **Install & Play** (creates the mod and restarts into it) or **Install Only** (adds
   it for later). When extending an existing mod, confirm **Append** — existing filenames
   match case-insensitively, an existing `mod.ini` and Android shortcut are kept, and you
   should restart if you are currently playing that mod. Your original downloads stay untouched.

On **Android**, **Options → Mods** also includes **Export Mod** (as a ZIP or folder),
**Rename Mod** and **Add Desktop Entry** (pins a home-screen shortcut for
that mod). See [Android](android.md).

### Mods distributed in parts

On desktop and Android, you can also keep multi-part downloads inside one folder under `Mods/`
without merging them by hand — either as ZIPs (`Mods/My Mod/01 Base.zip`,
`Mods/My Mod/02 Patch.zip`) or as extracted subfolders (`Mods/My Mod/01 Base/`,
`Mods/My Mod/02 Patch/`).

- VERA20k sorts parts by name, ignoring case and `.zip`, and overlays later parts onto earlier
  ones at matching paths. Prefix parts with `01`, `02`, etc. if their shipped names don't sort
  in install order.
- Pick the containing mod in **Options → Mods** as usual; VERA20k assembles its files for the
  launch and leaves the parts in place.
- Top-level `mod.ini`, `veraui.ini`, `veraprofile.json`, `strings.ini`, `strings.<tag>.ini`,
  and `mod-files.txt` beside the parts override copies inside the parts.
- Limits: up to 32 parts, 50,000 entries, and 8 GiB total. Folder-only packages (with no ZIPs)
  must contain **at least 2** part subfolders (at least one holding game files), with no loose
  game files or standard asset folders (such as `ini/` or `maps/`) at top level.

### Porting a classic RA2 mod or external client folder

- **Classic Red Alert 2 mods:** Keep original filenames (`rules.ini`, `art.ini`, `ai.ini`,
  `mpmodes.ini`, `expand00.mix`–`expand99.mix`) with no `*md.ini` counterparts. VERA20k
  automatically loads the RA2 file family for Skirmish — even if the mod replaces only part of
  it (for example, shipping `rules.ini` and `mpmodes.ini` while falling back to the installed
  game's `ai.ini`). See [INI roots and archive names](ini-roots.md).
- **Extracted external client folders:** Drop the folder containing
  `Resources/ClientDefinitions.ini` and the game archives directly into `Mods/` and select it:
  - Uses the client's `MPMapsPath` catalog for offline Skirmish maps and modes. (Missing or
    unreadable catalogs leave those maps unavailable. Random maps and multiplayer through the
    client catalog are not supported.)
  - Honors mode-level `ForceNoTeams` and forced-off checkboxes for `BuildOffAlly` and
    `AlliesAllowed` in teamless modes. Other forced options remain unsupported. When
    `[FreeForAll]` shares the `standard` filter and its override is missing, VERA uses the
    client's teamless `Free for All` entry and its eligible maps if available.
  - Reads static filename rewrites from eligible DLL patch tables (or uses explicit names from
    `mod.ini`).
  - Automatically activates VERA20k's Ares reader when `ares.dll` and `ares.dll.inj` are
    present.
  - Displays the client theme's `splashScreen.png` and skirmish lobby background
    (`SkirmishLobby.ini` `BackgroundTexture`, falling back to `gamelobbybg.png`) under VERA20k's
    controls. It also applies the client's default-enabled `GameOptions.ini` map-code files;
    when a map-code `Superweapons` dropdown exists, turning VERA20k's Superweapons lobby
    option off applies the dropdown's last item.
  - Lists the client's missions in **Single Player → New Campaign** from `CampaignStory.ini`
    (`[ChapterButtons]`) or `INI/` battle lists (`Battle.ini`, `BattleFSFileName*`), as long as
    the mission maps are readable loose files or in mounted archives (no multiplayer catalog
    needed).
  - Adding any `[Files]`, `[Archives]`, or `[Extensions]` section in `mod.ini` takes precedence
    over client auto-detection.

---

## Playing with others

Multiplayer matches check compatibility before starting so every player stays in sync.

**How gameplay INIs work across match types:**

- **Custom LAN rooms:** The host automatically sends a snapshot of its Rules, Art, match AI,
  mode, and applicable `langrule.ini` (plus resolved `#include`s) to guests for that match,
  and local INIs are restored when leaving. Non-INI mod assets (art, sounds, archives, Wasm)
  still need to be installed locally on every machine.
- **VERA Online rooms:** Online rooms load a maintainer-published official gameplay INI release
  in memory for everyone (including the host), overriding local Rules, Art, AI, stock mode,
  and `langrule.ini` files (including custom `[Files]` roots and RA2 Mode equivalents). Map
  rule overrides and non-INI mod assets/Wasm still apply on top, and every player's mod files
  must match. To play a full `rulesmd.ini` / `artmd.ini` mod with friends, use a **LAN** room
  or a **direct `-SPAWN`** launcher session (which uses each player's local mod INIs).
- **Authored LAN campaigns & direct `-SPAWN` sessions:** Keep each player's local INI
  selection, so everyone must hold matching gameplay INIs.

| Category | What it covers |
| --- | --- |
| **Must match** | VERA20k version & build, map, effective gameplay INIs (shared by the host on LAN, pinned to the official release in VERA Online rooms, or matched locally in direct `-SPAWN`/campaigns), active extensions (**Ares**, **Phobos**, **NPatch**, **Kratos**, **RA2 Mode**), `mod.ini` loading declarations, theater INIs & terrain tiles (when using a mod), and every mod file not listed as client-only below (including `.mix` archives, `.wav`/`.aud`/`.opus` audio, `.pal` palettes, `.glb` models, `rules.wasm`, and `ui.wasm`). |
| **Host decides** *(need not match locally)* | **Terrain Deformation**, **Superweapon Limit**, **Building Production Queue**, **No Harvester Auto-Attack**, **Upgrade Crate Limit**, **Extra Upgrade Crates**, **Unit Rebalance**, **Dropships**, `WasmBudget`, and Wasm client automation. *Direct `-SPAWN` launches always play without the Building Production Queue and Dropships.* |
| **Client-only** *(ignored in mod comparison)* | Top-level `mod.ini` (display metadata only — keep loading declarations identical!), `veraui.ini`, `mod-files.txt`, `strings.ini`, `strings.<language>.ini`, top-level `hd_art/` folder, OS junk files (`.hidden`, `Thumbs.db`, `desktop.ini`, `__MACOSX`), and ASCII-named presentation/doc files anywhere in the mod: text (`.csf`), fonts (`.fnt`), movies (`.bik`, `.webm`, `.mp4`, `.vqa`), screen pictures (`.pcx`, `.png`, `.webp`, `.jpg`, `.jpeg`, `.bmp`, `.gif`, `.ico`, `mouse.sha`), and docs (`.txt`, `.md`, `.pdf`, `.rtf`, `.htm`, `.html`, `.url`, `.log`). |

Important multiplayer details:

- **Mod folder names & translations:** The mod's folder name does not need to match between
  players, and a translated `.csf` or `strings.ini` plays alongside the original. Filenames
  containing non-ASCII characters are hashed by content regardless of extension.
- **Why mod-folder sounds, palettes, and `.mix` archives are still compared:** Inside a mod
  folder, audio/theme/palette presence can affect map triggers and building death animations,
  and a `.mix` archive can contain gameplay files. Loose pictures and sounds placed directly
  in the **game folder** are not compared online. Meanwhile, VERA20k's `Picture=`/`Model=`
  drawing keys in `artmd.ini` are excluded from the rules digest while simulation facts (frame
  counts, rubble, bounds) are certified at match start.
- **Any selected mod differs from No mod:** Even a picture-only mod counts as a selected mod
  for Quick Match, direct `-SPAWN`, and game-folder terrain/`ares.mix` handling. To use custom
  widescreen art in Quick Match or keep unmodded behavior in rooms, pick **No mod** and place
  the PNGs next to `VERA.INI` instead ([widescreen pictures](widescreen.md#playing-with-others)).
- **Maps:** Guests in an online room who lack the host's map are asked whether to download it;
  LAN rooms transfer maps automatically.
- **Unmodded terrain & LAN human-only rooms:** Without a mod, terrain files in your game folder
  (such as `clear01.sno`, `isosnomd.mix`, or a tile pack in `expandmd06.mix`) are bypassed on
  maps that only use retail tiles, so everyone loads original terrain; maps naming custom tiles
  require matching terrain files at match start. In an unmodded **LAN** match with no computer
  players, the host's snapshot uses the shipped `aimd.ini`, so a loose `aimd.ini` in the game
  folder won't block human-only games (online rooms always use the official release's `aimd.ini`,
  with or without AI).
- **Mismatch errors & Patch 1.001:** When files differ, each player's game reports what changed
  from stock (their mod, loose files, missing Yuri's Revenge patch 1.001, or an edited
  `expandmd01.mix` / `ra2md.mix`). An unpatched or edited install also shows a warning when
  entering the online lobby and can only play with peers whose files match; patching to 1.001
  or repairing/reinstalling the game fixes it.

### Quick Match

Quick Match pairs you with anyone on the same VERA20k version using the unmodded original game
and all extra match options turned off. Like other VERA Online rooms, it loads the lobby's
published official gameplay INIs (which override loose `rulesmd.ini`, `artmd.ini`, `aimd.ini`,
and stock mode INIs in the game folder), so before queueing you only need:

- **No mod** selected in **Options → Mods**, Yuri's Revenge mode (not RA2 Mode), no custom
  `[INI]` mode/catalog/theater overrides, and default extension settings (**Auto** Ares; no
  Kratos, Phobos, or NPatch forced on).
- No extra rule archives or non-replaced loose INIs in the game folder (such as an
  `expandmd99.mix` left behind by an old mod or a loose `MPModesMD.ini`), and an intact,
  patched 1.001 retail install. Terrain files in the game folder do not interfere because
  Quick Match reads original terrain.

---

## Sharing your mod

- Package only the files you created or changed inside one folder (or ordered ZIP parts).
  Players install it via **Options → Mods → Add Mod** or by dropping it into `Mods/`.
- Fill in `Terms=` in `mod.ini` so the Mods menu tells players what they may do with your work.
- Never bundle retail game files with VERA20k or your mod — everyone needs their own copy of
  Red Alert 2: Yuri's Revenge.
- If you distribute a modified VERA20k binary, you must share its source code and give it your
  own name. See the [legal notice](../../LEGAL.md).

### A mod's file list

A mod can carry a `mod-files.txt`, a list of its files, so others can tell whether their copy is
complete. It is optional. VERA20k reads the list but doesn't write one, so let the script that
packs your mod make it
([example](https://github.com/YuriPlanet/vera20k/blob/main/tools/bullion_vault/package.py)):

- The first line is `VERA20K mod files 1`. Every other line is one file:
  `<sha256> <bytes> <path>`, with `/` between folders.
- Leave out top-level `mod.ini`, `veraui.ini`, `veraprofile.json`, `strings.ini`,
  `strings.<language>.ini`, `mod-files.txt` and `hd_art/`, and OS junk files.
- Make the list again after every change, or delete it, even one that an older VERA20k wrote for
  you. An outdated list makes the log report your own changes.
- When a player opens a multiplayer menu with the mod in use, VERA20k compares their copy with
  the list. `logs/ra2.log` names each changed, missing or unlisted file, and a launcher can show
  the same as `mod_check` ([rules parts](spawn.md#rules-parts)).
- Online play never trusts the list: it always hashes the actual files on disk.

---

## Troubleshooting

### If a change doesn't work

- **Restart and start a new match.** Loaded saves keep the rules they were saved with.
- **Confirm your mod is active.** The main menu shows your mod's name, and the top of
  `logs/ra2.log` has a line starting with `Mod in use:`.
- **Check spelling and capitalization.** Game INIs (`rulesmd.ini`, `artmd.ini`, etc.) are
  strictly case-sensitive: `Cost=` works, `cost=` is silently ignored. (`mod.ini` ignores case.)
- **Check comment syntax.** `;` starts a comment; `#` does not.
- **Check file placement.** Loose game files belong directly in `Mods/<YourMod>/`, and loose
  mod-folder maps must end in `.yrm` or `.mpr`.
- **Read `logs/ra2.log`** in the VERA20k folder (or the current working directory for portable
  ZIP and from-source desktop builds) for parse errors, skipped lines, and loaded file paths.

### If a mod doesn't start

- **Missing folder or newer `Needs=` version:** VERA20k starts unmodded and explains why on the
  main menu. Pick **No mod → Play** to clear the notice.
- **Invalid `mod.ini`:** Fix the reported loading key (remember `[Extensions]` rejects unknown
  keys set to `yes`, such as `NPatch=yes`) and restart.
- **Required Ares, Kratos, or Phobos turned Off:** Open **Options → Extensions**, switch that
  extension to **Auto** or **On**, restart, and pick the mod again. Refusal never overwrites your
  saved preference.
- **Crash or hang on startup:** If VERA20k cannot finish starting with a mod, the next launch
  automatically skips the mod once so you always get back to the menu. Start once more to retry
  after fixing the mod.

### Something wrong?

Stock single-player campaigns are still unfinished, so test general mods in Skirmish (custom
campaign series can be validated with `campaign.ini` and `asset campaign-check`). If a mod that
only changes data files looks or plays differently here than in `gamemd.exe`, that's a bug —
tell us on [Discord](https://discord.gg/kmjRUn5m5F) or
[open an issue](https://github.com/YuriPlanet/vera20k/issues).

---

## More detail

### Loading, INI syntax, and roots

- [INI roots and archive names](ini-roots.md): complete `mod.ini` `[Files]` / `[Archives]` tables and CLI inspection.
- [INI directives](ini-directives.md): `[#include]`, `$Inherits`, and `asset ini-expand`.
- [Playing several mods together](multi-mod-mode.md): how mods in a load order are composed into one ephemeral `ActiveMod`, including sequential Wasm execution.
- [Personal rules](personal-rules.md): why `VERARULES.INI` was retired in favor of **Make Your Own**.

### Art, audio, movies, text, and UI

- [Picture and 3D model tutorial](picture-model-tutorial.md) and [full reference](picture-model-art.md): PNG/APNG/WebP pictures and `.glb` 3D models.
- [HD art](hd-art.md): client-only 2x/4x `hd_art/pack/` art packs.
- [Widescreen pictures](widescreen.md): `widescreen/` and No-mod widescreen PNGs.
- [Opus sounds and music](opus-audio.md): `.opus` replacements and `<VERA20k>/musics/`.
- [WebM and MP4 movies](webm-movies.md) and [movie subtitles](movie-subtitles.md) cover video replacements and subtitle outlines.
- [Interface layout](interface-layout.md), [sample `veraui.ini`](../examples/veraui.ini), and [status templates](wasm-modules/status-templates.md): match HUD and `[VeraStatus]` overlays.
- [Lobby player colours](skirmish-colors.md), [end-game screens](ini-end-game-screens.md), [SHP building turrets](ini-shp-turret-anims.md), and [translating](../../src/i18n/README.md).

### Maps, campaigns, and random maps

- [Map format](map-format.md): 1024-size maps, extended waypoints, and up to 120 player starts.
- [Campaign manifests](campaign-manifest.md) and [manifest keys](campaign-manifest-keys.md): single-player and co-op campaign series.
- [Random map extras](random-map-extras.md#for-modders): `RMGMD.INI [Extras]`.
- [Level high-bridge decks](level-bridge-decks.md#for-mapmakers): bridge height behavior.

### VERA gameplay rules, AI, and Tiberian Sun mechanics

- [VERA AI](vera-ai.md), [nearest-enemy AI](ai-nearest-enemy.md), [mass-skirmish team phasing](ai-mass-team-phase.md), and [commander personalities](ini-commander-personalities.md).
- [Dormant stock rules](dormant-stock-rules.md), [concurrent Lightning Storms](lightning-storm-concurrency.md), [Superweapon Limit](superweapon-limit.md#rules-keys), [terrain deformation](terrain-deformation.md), [Jumpjet LandNearby](jumpjet-land-nearby.md), and [smooth Jumpjet facing](jumpjet-smooth-facing.md).
- Tiberian Sun / Firestorm mechanics: [breakable ice](ts-ice.md), [Ion Cannon](ts-ion-cannon.md), [limpets](ts-limpets.md), [webs](ts-webs.md), and [debris sounds](ts-anim-sounds.md).

### Extensions and Wasm modules

- Extensions & editions: [Ares](ares.md), [Phobos](phobos.md), [NPatch](npatch.md), [Kratos](kratos.md), and [RA2 Mode](ra2-mode.md).
- [Wasm modules index](wasm-modules/README.md), [guide](wasm-modules/guide.md), [status](wasm-modules/status.md):
  - Rust: [simulation tutorial](wasm-modules/rust-tutorial.md), [UI tutorial](wasm-modules/rust-ui-tutorial.md), [SDK reference](wasm-modules/rust-sdk.md).
  - TypeScript: [simulation tutorial](wasm-modules/ts-tutorial.md), [UI tutorial](wasm-modules/ts-ui-tutorial.md), [SDK reference](wasm-modules/ts-sdk.md).

### Platforms and tooling

- [Android](android.md), [browser build](wasm.md), and [external launches (`--probe`, `-SPAWN`)](spawn.md).
