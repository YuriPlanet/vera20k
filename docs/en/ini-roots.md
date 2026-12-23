# INI roots and archive names

A selected mod can supply replacement filenames in a patch table or declare them
in `mod.ini`. The same loose-file and MIX loaders read the selected resources.
Changing an INI name and changing which archives mount are separate choices.

### Filename replacements without a manifest

Select the mod as usual. VERA can read literal filename replacements from a
32-bit DLL in the mod’s top-level folder. For example, replacing
`EXPANDMD%02d.MIX` with `ORCH%02d.MIX` and `RULESMD.INI` with `ORCHARD.INI`
makes VERA look for `orchard.ini` in the usual loose-file and archive order,
including `orch99.mix` down to `orch00.mix`. VERA reads the records without
executing the DLL (reading the static PETool patch section format).

The DLL must have a readable patch table and declare hooks, either in the DLL
or in a matching `.dll.inj` file. In a loose folder VERA considers eligible
DLLs at the top level. When `Resources/ClientDefinitions.ini` is present,
its launch settings must select Syringe and `gamemd.exe`. VERA honors the
launcher’s DLL include patterns and reads static host declarations. If a DLL
decides at runtime whether to load, set its resource filenames in `mod.ini`
to specify the intended result. A loading declaration there takes precedence.

If two declarations disagree about a filename, VERA reports the affected
resource. Numbered and CD-wildcard media use the filenames for the selected
launch mode. A CD movie layout that needs several different prefixes requires
an explicit archive selection. Set names in `mod.ini` to resolve a conflict. Use `mod.ini`
also for filenames computed at runtime or supplied by an unsupported launcher.

## A mod's files

Put `mod.ini` directly in the mod's folder and [select the mod](modding.md#pick-a-mod).
For example:

```ini
[Mod]
Name=Example Mod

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
```

Each section is optional. A mod with no loading declarations can use its
conventional files as described below. With `[Files]`, omitted entries use the stock names
below, independent of the host's custom names. Rules, Art and AI must then
all resolve to nonempty, readable files before loading continues.

| `[Files]` key | Default | Read by |
| --- | --- | --- |
| `Rules` | `rulesmd.ini` | Ordered scenario Rules loading |
| `Art` | `artmd.ini` | Fixed Art definitions |
| `AI` | `aimd.ini` | AI definitions, extended by the map |
| `Sound` | `soundmd.ini` | Unlayered sound definitions |
| `Eva` | `evamd.ini` | Unlayered EVA definitions |
| `TheaterSuffix` | `md` | Theater control INIs, such as `snowmd.ini` |
| `Theme` | `thememd.ini` | Theme catalog |
| `Battle` | `BATTLEMD.INI` | Campaign catalog |
| `Mission` | `MISSIONMD.INI` | Mission metadata |
| `MapSelect` | `MAPSELMD.INI` | Campaign map-selection stages |
| `Modes` | `MPModesMD.ini` | Skirmish and network mode roster |
| `MapCatalog` | `missionsmd.pkt` | The initial multiplayer map catalog |

These are plain basenames: no directory paths or wildcards. `MapCatalog`
requires a `.pkt` name; the other file entries require `.ini`.
`TheaterSuffix` accepts only letters and digits. It replaces the `MD` in
theater control INI names, not the theater's MIX names. If that selected
theater INI is absent, the existing loader tries the stock name.

The catalog formats stay the same. `Modes` reads the native MPModes sections
and rows; `MapCatalog` reads a PKT's `[MultiMaps]` and per-map sections. Naming
a launcher's unrelated settings file does not convert its format. Loose
Skirmish checks loose PKT catalogs, YRO archives and multiplayer maps after
the initial catalog.

Optional catalogs keep their existing missing-file behavior. Sound and EVA
can produce empty catalogs; absent campaign or mission files do not become
stock campaign data. Selecting a different root does not add support for an
unimplemented gameplay key.

## Classic Red Alert 2 folder mods

For a selected mod without loading declarations or an external client catalog,
VERA looks for `rules.ini`, `art.ini`, `ai.ini` or `mpmodes.ini` in the
mod itself, including standard numbered `expandNN.mix` archives. It chooses
the RA2 family only when the package has no corresponding Yuri’s Revenge
roots or numbered YR expansion archives. An explicit custom INI profile
takes precedence.

In that family, `rules.ini`, `art.ini` and `ai.ini` resolve through the normal
mod and installation lookup. `mpmodes.ini` names the actual mode INIs, and
Skirmish uses `missions.pkt` and `multi.mix` for the classic map catalog.
Selecting **No mod** returns to the configured installation defaults.

## Archive names

`[Archives]` changes names in the existing startup slots:

| Key | Default | Files selected |
| --- | --- | --- |
| `ExpansionPrefix` | `expandmd` | Prefix plus `99.mix` down to `00.mix` |
| `MapPrefix` | `mapsmd` | Numbered map media, or the prefix's `*.mix` files in CD mode |
| `Multiplayer` | `multimd.mix` | Multiplayer archive |
| `Theme` | `thememd.mix` | Expansion theme archive |
| `MoviePrefix` | `movmd` | Numbered movie media, or the prefix's `*.mix` files in CD mode |

Prefixes accept ASCII letters, digits, `_` and `-`. The two filenames use
the same characters followed by `.mix`, and cannot name Windows devices.
Paths, empty names and wildcards are refused.

Mount order and fallback rules do not change. Expansions still mount in
descending numeric order; the native language, master, cache, local, audio,
conquer and cameo slots keep their names. Ares retains its own archive-order
rules. Numbered map and movie media keep their base `mapsNN.mix` and
`moviesNN.mix` fallbacks, and VERA still adds `theme.mix` after the selected
expansion theme archive. No directory-wide archive scan is added.

`[Extensions]` declares extension requirements before startup reads any game
INI (`Ares=yes`, `Kratos=yes`, or `Phobos=yes`). With the player's setting for
that extension on Auto, it turns that extension on for this launch. Off refuses
the mod and explains how to enable it. The saved player setting is unchanged.
See [Ares](ares.md#the-ares-setting), [Kratos](kratos.md), and
[Phobos](phobos.md#the-phobos-switch). A declaration does not load a DLL or
supply missing files. Any other extension marked as required is refused instead
of being silently ignored.

The process asset owner freezes the chosen files and archive names. Recovery
uses that same choice rather than rereading a changed manifest or guessing
from newly available files. Restart after changing a mod's definition.

## Host configuration

The host can supply default INI roots in `VERA.INI`. A selected mod can override them with the declarations above.

```ini
[INI]
Profile=custom
Rules=example-rules.ini
Art=example-art.ini
AI=example-ai.ini
Sound=example-sound.ini
EVA=example-eva.ini
TheaterSuffix=example
Theme=example-theme.ini
Battle=example-battle.ini
Mission=example-mission.ini
MapSel=example-mapselect.ini
Modes=example-modes.ini
MapCatalog=example-maps.pkt
```

`yr` is the default profile and uses the stock triplet. `custom` requires all
three Rules/Art/AI names. `auto` validates the stock triplet; it does not
discover a mod. The optional entries use the same defaults and validation
as `[Files]`. Host `[INI]` settings do not select archive names.

## Inspection

Use the same definition with the asset tool:

```text
asset ini-roots --ra2-dir <game directory> --mod-dir <mod directory>
asset ini-get TEST Voxel --domain art --reader bool --default false --ra2-dir <game directory> --mod-dir <mod directory>
```

`--mod-dir` uses the same filename selection as the game, overlays the selected
folder’s files and applies its extension requirement. It does not use the desktop's selected mod.
Without it, INI commands use the host's `[INI]` settings unless
`--ini-profile yr|auto|custom` replaces them as a unit. A CLI custom profile
must supply `--rules-ini`, `--art-ini` and `--ai-ini` together.

`ini-roots --all-mixes` remains an explicit tooling-only wider search, not the
game's mounting policy. Source names and hashes describe consumed inputs;
they do not establish compatibility with a whole mod.

## Source and scope

baixiong443 adapted root selection from the ra2-mono files
`Ra2.Shared/GameConfig.cs`, `Ra2.IO/GameIniLoader.cs` and `Ra2.IO/IniMerger.cs`.
VERA keeps one root per family. The author contributed the adaptation under
VERA's GPLv3. [Original contribution](https://github.com/YuriPlanet/vera20k/commit/abe98da40b836f73de99902bc109f1aa43ce14af)

[Include and inheritance](ini-directives.md) run at the selected source
boundary when the game reads the [Ares way](ares.md), or in a `phobos` build.
Resource selection itself needs no extension build feature. Native archive
and layer ordering remain owned by the existing loaders.
