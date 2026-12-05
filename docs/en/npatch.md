# NPatch compatibility

NPatch is a long-standing binary patch for Yuri's Revenge that predates the DLL-based Ares and
Phobos extensions. VERA20K implements the supported behavior in Rust. NPatch is in every
build and switches on from a game's data, like Ares: adding `NPatch=yes` to the Rules layers,
the selected mode or the map turns the extension on; a single feature key turns on only that
feature. The global bug-fix chains need `NPatch=yes`.

```ini
[General]
NPatch=yes
```

`[General] NPatch=` is the explicit master switch. `yes` turns every NPatch path on even
when no NPatch-only key is present; `no` keeps them off even when one is; absent leaves the
answer to the keys below. The key is a plain read, so its own presence never turns NPatch on.
The log names either this answer or the deciding NPatch-only key.

"NPatch" here names the family: CnCVK's original NPatch and its SE/AE editions, LH_Mouse's
2011 NPExt extension on top of them, and the current NPSE 2.0 continuation. NPExt is newer
than the original NPatch but older than NPSE 2.0 #359 (2026-07-07); `NPatch=yes` turns on the
implemented family, not a claim that every later NPSE build is ported.

Bug-fix chains are stricter: `RuleSet::npatch_fixes` is on only with `NPatch=yes`. An
individual NPatch key turns on its own feature paths (the canopy, AI queue or build-limit
behavior it names), not every NPExt fix. `NPatch=no` or an absent master key keeps the
fixes off while their automatic feature detection still runs.

The player's launch setting, `[VERA] NPatch=Auto|On|Off` (Options → Game Options →
Extensions), is the stronger outer answer and holds from one start to the next. **On**
plays every NPatch feature and NPExt fix, `[General] NPatch=no` included; **Off** ignores
the global and every feature key; **Auto** keeps the data answer above. The processed
rules carry the setting, so a save, a replay and every peer reach the same answer, and the
effective switches are part of the network agreement (`settings.npatch` and
`settings.npatch_fixes`); the loaded match's start also compares the NPatch answer a
map or mode can change.

Without the global key, `rules::npatch_switch` decides per game from any key only an NPatch
reader found (`VehicleParachute`, `DisableParallelAIQueues` or its ext173 name
`DisableAIParallelProduction`, `EnableAIBuildLimitation`, a TechnoType's `AIBuildLimit=`,
a BuildingType's `AIPlanningCount=`, a SuperWeaponType's `Action=` naming
`NewIronCurtain`, `NewChronoSphere` or `NewChronoWarp`, `OverlayWalls`,
`PlayableCountries`, and `SideGateOne/Two`). Retail data holds none of them, so a
retail game plays as gamemd.
There is no build feature: a plain `cargo run` carries the code, and a mod that ships
`NPatch=yes` or NPatch keys plays NPatch.

The older automatic example remains valid:

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

The keys the processing passes read travel with the processed rules
(`ProcessedRulesLayers::npatch_inputs`), so a save, a replay and every peer decide the same
answer from the same files. A save written before the switch existed converts with an empty
read list and keeps NPatch off, as those matches played ([save compatibility](save-compatibility.md)
lists each layout).

## Features

The feature paths are on [NPatch features and NPExt fixes](npatch-features.md),
which also covers extra sides without Ares and indexes the NPExt bug-fix chains by behavior.

- `VehicleParachute=` chooses the canopy for airdropped non-infantry.
- `AIPlanningCount=`, `AIBuildLimit=`, `EnableAIBuildLimitation=` and
  `DisableParallelAIQueues=` cover AI planning, production limits and queues.
- `[Sides]`, `SideGateOne/Two`, `OverlayWalls` and `PlayableCountries` cover
  extra sides without Ares.
- The NPExt bug-fix chains are indexed by behavior, from Rules reads to
  scenario lifetime.

## Original project and authors

VERA20K implements the documented behavior in Rust. It neither loads nor patches
`gamemd.exe`, and it does not redistribute NPatch binaries.

NPatch (NewPatch) is a RockPatch-based YR platform created by **CnCVK (VK)**,
a former RockPatch developer. The project has several editions:

- **NPatch 1.00** - the original release, published by CnCVK.
- **NPatch Extended (NPExt)** - released by **LH_Mouse** in January 2011 as an extension
  of NPatch SE/AE; its manual is NPExt #169 (2011), and it thanks pd and CnCVK. It is newer
  than the original NPatch but older than NPSE 2.0. VERA's legacy
  `EnableAIBuildLimitation` path cites the NPExt `ext173` reader
  (`0xC2D132`, gate `0xC2CF67`).
- **NPatch Special Edition (NPSE)** - installer #0020 on CnCVK's NPatch
  download page. The **NPSE 2.0 #359** manual and changelog are authored by
  **lydjjlyd**; its latest entry is dated 2026-07-07.
- **NPatch Autumn Edition (NPAE)** - installer #0011 on the same page.

The NPSE 2.0 manual credits its testers **我爱二次元**, **蓝天白云fd**,
**好人先昇**, **行少** and **凌敏SHOS**. That manual and its release are the
source for the `0xC3xxxx` addresses cited above.

简体中文：[扩展支持与原作者](../zh-CN/credits.md)。

## Cross-extension compatibility

Ares, Phobos and NPatch are orthogonal and mixable. Ares and NPatch are in every build and a
game's data switches them on ([Ares](ares.md), `rules::npatch_switch`), as it does the ported part
of Phobos; the rest of Phobos is not ported yet, so no build has it ([Phobos](phobos.md)).

Every implemented feature must keep working when Ares plays or the other capabilities are
compiled in. A chain
may depend on another **capability's own** state (for example a Phobos key that only a Phobos type
reads), but it must not assume the other features are absent, and it must not re-own state another
capability already owns. When two extensions touch the same native site, one of them wins by native
precedence and the other keeps its own owner — the Phobos radiation activation replacing the retail
one, with the retail substitution kept for builds that lack the capability, is the pattern to
follow.

There is one vocabulary for extra sides: the Ares per-Side section (`[Fourth]`, `[Fifth]`,
...). NPatch turns on that reader for sides 3 and later when Ares is off, but defines no
parallel `[General] Fourth*`, `[AI] FourthBaseDefenses=`, EVAMD `Fourth=` or `FourthLoad`
set. Ares and NPatch therefore cannot disagree field by field: both read the same key, and
the stock initialized value is the only fallback.

The build capability is recorded per combination: a save from one combination cannot load in
another, so a mixed build never reads a save written by a single-extension build. NPatch left
that matrix when it became a per-game switch: every build carries it, and a game with NPatch
keys differs from a stock game through its rules digest, not through the build stamp. A save
written by a build that still had the `npatch` feature names that capability and is refused by
the current build, which names the mismatch.
