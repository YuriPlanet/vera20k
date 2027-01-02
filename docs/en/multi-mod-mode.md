# Playing several mods together

VERA20k can play up to 32 installed mods at once, in the order the player
chooses, without changing any mod's folder. For the player's side of it, see
[Mix mods](modding.md#mix-mods).

```ini
[Paths]
Mod=VERA20k Extended 3.2

[MultiMod]
FollowsMod=yes
0=VERA20k Extended 3.2
1=MyUnitPack
2=StrongerAI

[ModMix1]
Name=My favourites
0=VERA20k Extended 3.2
1=MyUnitPack
2=StrongerAI
```

**Options → Mods** saves this in `VERA.INI`: what to play, and the player's
mixes. One mod plays straight from its own folder, and none is the original
game; only two or more are combined.

## Why this architecture exists: limiting blast radius and protecting determinism

Across VERA20k, dozens of subsystems consume a mod through a single resolved
directory path: `AssetManager` loose-file overlays and `mmap` backing, MIX
archive mounting, `map::source` map lookup, `render::hd_art` packs,
`render::movie_backdrop` widescreen art, `app::mod_files` pre-match digests,
`app::mod_additions`, Play Profiles, crash recovery (`mod-start.txt`), and
hidden map-picture helpers (`--prepared-mod`).

Retrofitting every one of those consumers to understand `Vec<Mod>` would
create an enormous blast radius and multiply the places where platform
filesystem ordering, partial failures, or subtle precedence mismatches could
introduce non-determinism across peers, platforms, or thread counts.

Mixing avoids that entire class of risk by narrowing composition to a
single boundary: **a composer behind `app::mods` + `util::mod_package` that
assembles the selected mods into the exact existing `ActiveMod` contract
(`ModFolder::Prepared` + merged `ModDefinition`)**.

- Every asset, rules, map, render, audio, i18n, and network consumer sees
  **one** mod folder and **one** manifest, exactly as it already does for a
  single multi-part packaged mod.
- Single-mod launches never enter the composer and keep bit-for-bit identical
  paths, RNG streams, saves, replays, and state hashes.
- Two players who select the same mods in the same order produce the exact
  same staged tree, the exact same `FileList::digest()`, and the exact same
  `multiplayer_rules_digest`. Different orders produce different digests and
  refuse to start together before a match ever begins.

## Configuration, precedence, and fast paths

- `[Paths] Mod` names the first mod in the order, so an older version or a
  launcher that knows only this key still finds a mod it can play. An empty one
  is the original game.
- `[MultiMod]` lists the whole order as indexed entries (`0=<folder>`,
  `1=<folder>`, ... up to 32 mods) when there are two or more mods, and is
  removed otherwise. Indexed keys avoid delimiter ambiguity for folder names
  containing commas, semicolons, or spaces.
- The list counts only while its first entry is the mod in `[Paths] Mod`. A
  `Mod=` that a player, a launcher or an older version has written since
  therefore plays that mod alone.
- Mixing used to be an experimental option with `[VERA] MultiModMode=yes` and
  `ExperimentalMaster=yes`, which kept `[Paths] Mod` apart from the list. With
  both still set, the list counts whatever `[Paths] Mod` says, and an emptied
  one (`0=`) is the original game. The next save of the settings or of an order
  turns what those settings play into the form above and removes
  `MultiModMode`, so changing `ExperimentalMaster` later changes no mod.
- `FollowsMod=yes` marks a list in this form. A version from the experimental
  days writes `MultiModMode` back whenever it saves its settings, and the mark
  keeps the mix then, while its switch is off. A list that version saves
  itself has no mark.
- `[ModMix1]`, `[ModMix2]` and so on are the player's mixes, each with its mods
  as `[MultiMod]` lists them. They say nothing about what is played. `Name` is
  empty where the player kept the name on offer, and the mix is then called
  after its first two mods. A mix that only `[MultiMod]` lists is one of them
  too, also when `[Paths] Mod` names another mod by now; the next change to the
  mixes or to what is played gives it a section of its own. Each change is made
  to the file as it is then, so two open games keep each other's mixes, and
  `[ModMixN]` sections that cannot be read as a mix are left alone.
- Two mixes never have the same mods in the same order. A `[MultiMod]` order
  that counts and is no mix yet, saved before mixes had names or by an older
  version, is listed as one too, and written as one with the next change.
- The order and the mixes are not Play Profile settings.
- An ordinary mod that ships a `vera-multimod` folder of its own is refused.
- `PathsConfig` reads both at startup so the desktop game, `--probe`,
  `desktop_options`, random-map generation, and browser builds all resolve the
  exact same mod stack without plumbing drift.
- **CLI switches still win for one launch:** `--mod <folder>` and `--no-mod`
  override both `[Paths] Mod` and `[MultiMod]`, preserving external launcher
  and shortcut behavior.
- **Zero-overhead fast paths:**
  - **No mods** → `Mods.active = None` (the original unmodded game).
  - **1 mod** → bypasses composition and resolves straight through the
    existing single-mod `ModFolder::open` path.
  - **2+ mods (`[M_0, M_1, ..., M_{n-1}]`)** → enters the composer,
    where earlier indices are the base and later indices override earlier ones.

## How the composite `ModFolder::Prepared` is built

On desktop and Android, VERA20k's file access (`util::file_system`) delegates
to native `std::fs` so large MIX archives and HD art pictures can be
memory-mapped without copying gigabytes into RAM. The engine already solves
ephemeral multi-layer assembly with `ModFolder::Prepared(Arc<tempfile::TempDir>)`
in `util::mod_package`. Mixing reuses that exact primitive (and stages
into `/mods/<composite_key>` inside `file_system::memory` on Web):

1. **Per-mod validation before staging:** Each selected folder is opened
   through `ModFolder::open` (so ZIP-packaged mods work seamlessly as inputs),
   checked for encryption (`content_crypt`) when no content decoder is
   installed, and checked against its `mod.ini` `Needs=` minimum engine
   version. Any failed mod refuses the stack cleanly with a main-menu notice
   and falls back to the original game.
2. **Incompatible-stack refusal:** Mixing a classic RA2 mod with a Yuri's
   Revenge mod, or stacking two mods that each ship an external client catalog
   (`Resources/ClientDefinitions.ini`), is refused up front rather than
   silently dropping half a catalog or misreading an INI family.
3. **Hardlink-or-copy staging:** Regular files from each mod are linked into
   the private staging directory in load order (`0..n`), falling back to
   streaming copies across filesystems and rejecting symlinks or unsafe path
   components. The directory (`util::mod_package::StackFolder`) is
   `Mods/.vera20k-stack-*`, on the mods' own drive so that links work, and the
   system's temporary folder only where `Mods` cannot be written or its drive
   has no hard links. It is deleted when the game closes. A running game keeps
   it locked, and every start, with or without a stack, deletes the unlocked
   ones over a minute old that a crash left in either place. No
   installed mod folder under `Mods/` is ever modified, so a staged name is
   removed before new text is written to it (it can be a hard link).

### Deterministic composition rules per artifact class

A naive file-by-file overwrite would silently break INI chaining, colliding
expansion MIX slots, mixed map-addition packs, and multi-mod Wasm execution.
The composer handles each artifact class explicitly inside the staged folder:

| Artifact class | How the composer combines `[M_0, ..., M_{n-1}]` | Why |
| --- | --- | --- |
| **Loose art, audio, 3D models, maps, campaigns, `hd_art/pack/`, `widescreen/`, `Taunts/`** | Ordered overlay; later mod wins on case-insensitive relative path collisions, non-colliding files union. | Matches standard retail and `ModPackage` override semantics with zero consumer changes. |
| **Core INI roots** (`rulesmd.ini`, `artmd.ini`, `aimd.ini`, `soundmd.ini`, `evamd.ini`, `thememd.ini`, `battlemd.ini`, `missionmd.ini`, `mapselmd.ini`, `mpmodesmd.ini`, `missionsmd.pkt`) | If 0 mods supply a root, stock loads. If 1 mod supplies it, that filename stays in `[Files]`. If 2+ mods supply it: stock-named loose roots (e.g. `rulesmd.ini`) are staged under non-shadowing basenames (`mm-00-rules.ini`, `mm-01-rules.ini`), and the composer emits a synthetic root `mm-rules.ini` referenced by `[Files] Rules=mm-rules.ini` that includes stock `rulesmd.ini` first and then each contributing mod's root in exact user order. | Modular VERA20k mods (such as VERA20k Extended's `tc-rules.ini`) declare custom `[Files]` roots that `[$Include]` retail `rulesmd.ini`. Naive overwrite would discard earlier mods or invert order. Placing retail `rulesmd.ini` first lets Phobos `SavedIncludes` read stock once and skip duplicate `1=rulesmd.ini` lines while layering every mod in exact order. Because `rules::ini_directives::process_directives` selects one include dialect per root load, the composer emits `[$Include]`, which every game expands, and rewrites the `[#include]` headers of root and nested Ares files to it (`[#include]` expands only in a game read the Ares way). `missionsmd.pkt` holds no includes: the mods' map lists merge into one `mm-mapcatalog.pkt`, and the later mod describes a map both list. |
| **Included INIs** (`units.ini` listed in `[$Include]` or `[#include]`) | Where two mods ship a file of the same name and an INI lists it, each mod's lists keep meaning its own copy: one copy keeps the name (the last mod's) and the others are staged as `mm-<mod>-inc-<name>` with the lists that mean them rewritten (`multi_mod::includes`). Copies with the same bytes stay one file, unless a mod between them has another. A later mod that ships the file without including it itself is a patch and replaces it for every mod before it. A list that names a file its mod does not ship means the nearest earlier mod's. A mod's own copy of `rulesmd.ini` beside a root of another name is included right after the original game's, before any mod's own root. | An include names a file but not whose, and every name is looked up in the one staged folder. The game reads each name once per root, so a shared file read again in a later mod's turn would undo what the mods between changed. |
| **`strings.ini`, `strings.<tag>.ini`** | Merged key-by-key in mod order (case-insensitive key match keeping original spelling, later value wins) per language tag. Requires valid UTF-8 and refuses invalid encodings explicitly instead of corrupting characters. | Lossless text composition across mods with zero changes to `i18n`. |
| **`veraui.ini`** | Merged section-by-section and key-by-key in mod order (later wins). Requires valid UTF-8. | Lets HUD and `[VeraStatus]` mods stack without touching `ui::match_layout`. |
| **Colliding MIX archives** (`expandmdNN.mix`, `ecache*.mix`, `elocal*.mix`) | Later mods keep higher `expandmdNN` slots (`99` down) and colliding archives from earlier mods shift into unused lower `NN` slots, preserving both intra-mod and cross-mod priority. Whenever 2+ mods contribute to the `ecache*` or `elocal*` family, every archive in that family receives an inverted order-preserving prefix (`{family}_{inv_mod:02}_{rank:03}_{stem}.mix`) so later mods sort alphabetically first (matching `mount_wildcard_archives`'s first-match-wins index) while preserving each mod's internal ascending order. Over 100 total expansion archives returns an explicit error. | Prevents Mod 2's `expandmd99.mix` or `ecache*`/`elocal*` archives from silently erasing or losing to Mod 1's archives, with zero `AssetManager` changes. |
| **`mod.ini` (`ModDefinition` + `ResourceConfig`)** | Per-mod manifests are resolved individually first, then synthesized into one staged `mod.ini`: `requires_ares`, `requires_kratos`, `requires_phobos`, `unit_command_panel`, and `radar_coverage` are OR-combined; titles are sanitized against `;`/newlines and combine as `"Mod A + Mod B"` (or `"Mod A + Mod B (+N)"`); a single `ClientInstall` base mod (such as Mental Omega) preserves its resolved INI roots (`rulesmo.ini`, `artmo.ini`, `TheaterSuffix`, etc.), archive prefixes (`expandmo`, `mapsmo`, etc.), and `ClientInstall` catalog (re-attached by `app::mods::resources_for`) while addons layer on top (stripping stock `rulesmd.ini` self-includes so addon deltas apply cleanly on top of the custom base). Stacking two `ClientInstall` mods is refused explicitly. | Preserves every mod's extension requirements, HUD defaults, and external client catalogs while keeping `AssetManager` and `ModDefinition::read` unchanged. |
| **Pure map-addition mods** (`app::mod_additions`) | Detected per source mod *before* merging. If all selected mods are pure map-addition mods, their INIs stage at root with order prefixes for ordinary `MapAdditions::read`. If combined with a full mod, their INIs stage under `vera-multimod/additions/` and are listed in `vera-multimod/map-additions.ini`, which `ProcessAssets::map_additions` loads in order. | Without this, combining an AI map-addition mod with any full mod would cause `MapAdditions::read` to see `rulesmd.ini` / `.mix` files and silently disqualify the additions. |
| **Wasm modules** (`rules.wasm`, `ui.wasm`) | A lone `rules.wasm` or `ui.wasm` stages at root; 2+ `rules.wasm` (or 2+ `ui.wasm`) stage under `vera-multimod/00-rules.wasm`, `vera-multimod/01-rules.wasm`, ... alongside `vera-multimod/wasm-order.ini`. Every `[UI]` entry (including a lone `ui.wasm` in a 2+ mod stack) records its original `storage_key` and optional `RulesLayer` index linking it to the same source mod's `rules.wasm` layer (or omitting `RulesLayer` when that mod ships no `rules.wasm`). | Preserves every mod's Wasm package in exact execution order, keeps per-mod `ui.wasm` storage intact, prevents cross-mod message routing when only a subset of mods ship `rules.wasm`/`ui.wasm`, and hashes everything automatically for multiplayer. |

> **Full-copy INIs vs. delta INIs:** If a later mod ships a complete copy of
> `rulesmd.ini` (such as one created by **Make Your Own**) rather than a delta
> included via `[$Include]`, its stock-copied keys will overwrite earlier mods'
> edits to those same keys when merged after them. Put total-conversion or
> full-copy mods earlier in the load order and modular/delta mods after them.

## Sequential Wasm execution (`rules.wasm` and `ui.wasm`)

Wasm modules cannot be combined by file overlay or binary concatenation: each
module owns independent linear memory, mutable globals, `vera.vars`,
`vera.notify` IDs, operation budgets, and fault boundaries. Nor can two loaded
slots simply share the same `ModuleSource::Mod` / `Source::Mod` key, because
event delivery (`triggers.take(source)`), message queues (`messages.take(source)`),
decision dispatch, fault retirement (`retire_ext_module_source`), and UI tree
cleanup (`remove_source`) all key on module identity.

VERA20k's Wasm hosts (`ExtRuntime.slots` and `UiModules.slots`) already store
a `Vec<Slot>` and execute slots sequentially. Mixing extends only that
narrow host boundary while keeping single-mod launches and the guest Wasm ABI
untouched:

### Simulation side (`rules.wasm`)

- **Ordered source identity:** `ModuleSource` gains `ModLayer(u8)` ordered
  strictly between `Mod` (layer 0) and `Map`:
  `Mod < ModLayer(1) < ModLayer(2) < ... < Map < Bot(u8)`.
- **Deterministic execution order:** `insert_ext_slot` already inserts in
  `ModuleSource` order, so `on_rules`, `vera_init`, `on_scenario_start`,
  `on_message`, `on_events`, `on_decide`, and `on_frame` run every mod's
  `rules.wasm` in exact selected order, all ahead of the map module and bots.
- **Isolation and budgets:** Each `ModLayer(k)` gets its own deterministic RNG
  substream and checksum tag (`tag = 0x1080 + k`, non-overlapping both as `u64`
  past `Bot(255) = 257` and when truncated `as u8` into `0x80..0x9F`, leaving
  `Mod = 0`, `Map = 1`, `Bot(s) = 2 + s` unchanged), its own trigger/message
  queues, its own per-frame notification cap, and independent fault isolation
  (a fault in one mod disables only that mod's slot, triggers, claims, and
  orders). Pairwise `check_notify_collision` checks all loaded modules at
  scenario load.
- **Cross-layer variable visibility:** `VarStore::lookup_opt` checks the
  caller's own `Mod` or `ModLayer(k)` declaration first, then searches all
  `Mod` / `ModLayer(_)` entries in reverse load order. Engine callers passing
  `ModuleSource::Mod` (such as `sim::world::fuel`'s `FuelUsed`) therefore bind
  slot 0 if it declares the variable, or fall back to the latest `ModLayer(k)`
  that declares it.
- **Controller AI seats:** When `[VeraWasm] Controller=yes`, `mod_ai_seats`
  memory is granted to slot 0 (`ModuleSource::Mod`) only; place controller
  mods first in Multi-Mod order.
- **Save and hash invariance:** `HouseClaim` stores layer claims in
  `by_mod_layer: BTreeMap<u8, u8>` omitted from hashing when empty (binary
  saves always write it, matching `bot_policy`); `ModuleSource::ModLayer` sits
  last in declaration order with an explicit `Ord` impl
  (`Mod < ModLayer(k) < Map < Bot(s)`) so existing save discriminants never
  shift, and `snapshot/migration/history.rs` records the schema addition so
  older saves migrate cleanly.
- **Client-to-sim messages:** `Command::ModuleMessage` (`ModuleMessageRecord`)
  keeps wire source `0` for `Mod` (layer 0) and `1` for `Map`, and opens a
  reserved wire band `128..160` mapping `128 + k` ↔ `ModuleSource::ModLayer(k)`.

### Client UI side (`ui.wasm`)

- **Zero guest ABI breakage:** `vera20k_wasm_ext_abi::Source` (`Mod = 0`,
  `Map = 1`, `Player = 2`) does not change. Every mod `ui.wasm` still sees
  `Source::Mod` in `ClientEventRecord` and `ClientView`.
- **Host-side isolation:** `app::ui_modules` tracks a host-internal
  `SlotOrigin` (`Mod(u8) | Map | Player`):
  - GUI nodes use `vera20k_gui::Origin::External(1)` (`MOD_MODULE`) for
    layer 0 and `Origin::External(100 + k)` for layer `k >= 1`, isolating node
    ownership, pointer routing, and fault teardown with zero changes to
    `vera20k-gui`.
  - `LocalState` routes pending events, hotkeys, and rate-limit windows per
    `SlotOrigin`, and sends `Command::ModuleMessage` via each `[UI]` entry's
    paired `RulesLayer` (`Some(0) → 0`, `Some(k) → 128 + k`, `None → Refused`)
    so messages always reach the same source mod's `rules.wasm` layer regardless
    of which other mods ship Wasm modules.
  - Each `ui.wasm` layer opens its persistent key-value store
    (`wasm-storage/<key>/store.bin`) under its **original mod's name/folder**
    (recorded in `vera-multimod/wasm-order.ini`), so a mod keeps its own
    storage whether played alone or in a multi-mod stack.

## Identity, crash recovery, multiplayer agreement, and helper processes

- **Composite stack key:** A 2+ mod stack receives a deterministic
  `ActiveMod::folder` key of the form `multimod:<16-hex-sha256>` computed from
  the ordered, ASCII-lowercased folder names. Because it is short, ASCII-safe,
  and order-sensitive:
  - `mod-start.txt` crash recovery (1024-byte limit) skips a crashing stack
    once on the next start with zero changes to `StartRecord`.
  - Play Profiles (`ActiveModProfile`) and `MapPreviews` generation folders
    isolate each ordered stack automatically.
- **Multiplayer hashing without touching `mod_files.rs`:** Because
  `vera-multimod/` is a regular non-dot directory inside `ModFolder::Prepared`,
  `app::mod_files::FileList::scan` automatically hashes every staged file,
  every Wasm binary, `vera-multimod/wasm-order.ini`, and
  `vera-multimod/map-additions.ini`. Peers agree if and only if they run the
  same mod contents in the same order.
- **Map-picture child processes (`--prepared-mod`):** `app::mods::resolve`
  accepts `ModSwitch::Picture { folder, prepared }` directly from the parent's
  already-staged `prepared` path without requiring `folder` (`multimod:...`)
  to exist as a literal subfolder under `Mods/`.

## Mods screen UX

**Options → Mods** lists the original game as **No mod**, then the player's
mixes, oldest first, and every installed mod in `Mods/` by title. It plays one
row, and leads to two more pages. Highlighting a row shows the mod's metadata
(`Author`, `About`, `Terms`, `Needs`), or the mods of a mix in load order.

- **The Mods page:**
  - **Play:** asks, then restarts with the selected row alone. It is dark for
    what this run and the next start already play, and for a mix that lacks one
    of its mods. The box under the list then names the mods it lacks.
  - **Mix Mods / Edit Mix:** opens the page below. With a mix selected it reads
    **Edit Mix** and opens with that mix's mods in their saved order; saving
    then rewrites that mix in place. Mix Mods is dark until two mods are
    installed; Edit Mix is lit for any selected mix.
  - **Delete:** asks, then deletes the selected mod's folder and takes the mod
    out of the saved order and out of every mix, which the question names. A mix
    with one mod left, or that then equals another, is dropped. For a mix it only
    drops the mix, and refuses
    that for the one this run plays. On desktop, a mod this run plays is refused,
    because the game still reads its files. The folder is renamed to
    `.vera20k-deleted-<number>` first, so one that another program holds open
    is refused whole rather than half deleted. The next deletion or library
    download clears what could not be removed.
  - **Get Mods** (desktop) selects a mod it has added when the player comes
    back.
  - **Add Mod** adds a new mod, or parts to the selected one, on disk.
- **The Mix Mods page** lists the mods without the original game: first those in
  the mix, in load order, marked `[1] <Title>`, `[2] <Title>`, ..., then the
  others by title. It starts with an empty mix, or the selected mix's when
  opened with **Edit Mix**; one the player has not created yet is kept until the
  Mods page closes.
  - **Add to Mix / Remove from Mix:** adds the selected mod to the end of the
    mix or takes it out, without deleting anything on disk.
  - **Move Up / Move Down:** moves the selected mod one place earlier or later
    in the load order. Move Up is dark for the first mod in the mix and Move
    Down for the last; both are dark for a mod outside the mix.
  - **Create Mix / Save Mix:** asks for a name over the page, saves the mix and
    goes back to the Mods page with it selected. While editing a mix from
    **Edit Mix**, the button reads **Save Mix** and updates that mix in place,
    keeping its place in the list; a mix that is what the next start plays
    follows the new order too. It is dark with fewer than two mods in the mix.
    Mods that already are a mix in that order give that mix the new name.
  - **Conflicting full-conversion warning banner:** the page allows several
    full-conversion mods (e.g. an external `ClientInstall` mod plus a
    standalone `rulesmd.ini`/`aimd.ini` overhaul). With two or more in the mix
    it shows a non-blocking warning above the list prompt that names their
    `[n]` slots and advises the player to pick only one.

## Where VERA20k owns it

- `util/config.rs`, `util/config/profile.rs` — `[Paths] Mod`, the `[MultiMod]`
  list and when it counts, and the `[ModMix1]` mixes.
- `util/multi_mod_manifest.rs`, `util/mod_package.rs` — shared
  `vera-multimod/` manifest parser (`WasmOrderManifest`,
  `MapAdditionsManifest`), `composite_folder_key`, and `ModFolder` staging
  helpers.
- `app/multi_mod.rs` — the composite `ModFolder` (in a `StackFolder`) +
  merged `ModDefinition` builder; `app/multi_mod/includes.rs` tells apart
  included files of one name.
- `app/mods.rs` — `begin` / `launch_mod` / `resolve`, `keep_order`,
  `delete_folder`, `ModSwitch::Picture` prepared-path handling, the player's
  mixes, and the one being put together on Mix Mods.
- `app/process_assets.rs`, `app/mod_additions.rs` — explicit manifest reader
  for pure map-addition mods stacked with full mods.
- `sim/ext_state/`, `sim/ext_modules/`, `sim/command.rs`,
  `sim/snapshot/migration/history.rs` — `ModuleSource::ModLayer(u8)`,
  cross-layer `VarStore` lookup, optional `HouseClaim::by_mod_layer`, and
  `ModuleMessageRecord` wire band `128..160`.
- `app/ui_modules/` — host-side `SlotOrigin`, `Origin::External(100 + k)` GUI
  isolation, and per-layer persistent `Storage`.
- `ui/mods_shell.rs`, `app/shell_mods.rs`, `ui/mix_mods_shell.rs`,
  `app/shell_mix_mods.rs`, `app/frontend/mods_render.rs` — the Mods page and
  Mix Mods.
- **Untouched by design:** `assets/asset_manager/*`, `rules/*`, `map/*`,
  `render/*`, `audio/*`, `i18n/*`, `net/*`, `app/mod_files.rs`,
  `app/restart.rs`.

## Residuals and boundaries

- Stacking two full-copy `rulesmd.ini` mods overwrites keys baked into the
  later copy; modular mods using `[$Include]` deltas compose cleanly.
- Mixing a classic RA2 mod with a Yuri's Revenge mod or stacking two external
  `ClientInstall` launcher folders is refused at startup with an explanation.
  A single `ClientInstall` base mod (such as Mental Omega) can layer
  non-`ClientInstall` addons on top; its custom INI root (e.g. `rulesmo.ini`)
  always acts as the base layer (`1={base_name}`), and stock self-includes
  (`1=rulesmd.ini`) are stripped from layered addons. If a `ClientInstall` base
  root lives inside a MIX archive rather than loose on disk and itself uses
  `[#include]`/`[$Include]` directives, the composer does not peek inside the
  MIX to rewrite its dialect: the stack then loads with `[#include]` when an
  addon uses it and none uses `[$Include]`, because
  `rules::ini_directives::process_directives` selects one dialect per root load.
- Include lists inside a MIX archive, an encrypted INI or a map are not
  rewritten. Where two mods ship the file such a list names, it gets the copy
  that keeps the plain name: that of the last mod whose encrypted INIs, or
  core INIs in its numbered expansion archives, list the file (a
  `ClientInstall` counts as one), else the last mod's. Lists in other archives
  (`ecache*`, `elocal*`) are not searched. A copy inside a MIX archive gives
  way to another mod's loose one.
- A core INI that a mod has only inside an archive is not layered: another
  mod's loose one hides it.
- A folder with nothing but INIs of its own names is a pack of map additions,
  also where one of them has the name of a file an earlier mod includes. It
  changes Skirmish and online maps, not that file.
- Two mods' different copies of an included file both load, so a later mod's
  shorter copy does not take out what the earlier one adds.
- Where the `Mods` drive has no hard links (exFAT, some Android storage) or
  `Mods` cannot be written, every start copies the mods to the system's
  temporary folder.
- The merged rules don't say which mod wrote an INI trigger. Its `Wasm:` names
  go to the last mod that has them all, while a variable two mods both declare
  is the first mod's, so mods should use names of their own.
- A stack loads under `[$Include]`, where a listed file that does not exist
  stops the load; Ares alone skips it.
- More than 32 mods in a mix or more than 100 combined expansion
  `expandmdNN.mix` archives across the stack is refused at startup.
- `policy.controller` `mod_ai_seats` are granted to slot 0 only; place
  controller mods first in the load order.
