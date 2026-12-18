# Kratos compatibility

VERA20K is starting a Rust-native port of [Kratos PP](https://github.com/ChrisLv-CN/KratosPP),
the C++ extension for Yuri's Revenge. Like Ares it is in every build, the release build too,
and the default Auto setting enables it when a game's data calls for it.

## The Kratos switch

Kratos plays in a game whose rules, art, mode or map hold a key that only a Kratos reader reads
(`src/rules/kratos_switch.rs`). The prone firing reader uses the final infantry Image after rules, mode and map overrides. Its ART reads
travel with the processed rules; the dedicated AnimType ART keys (`Damage.InitDelay`,
`Damage.KillByCreater`, `Warhead.PlayAnim`, `Weapon.AllowDamage`, `WakeAnimOnWater`,
`ExpireAnimOnWater`) are read when the ART registry
is installed, after the Rules projection, and can still turn Auto on unless `[General] Kratos=`
or the launch setting decides. Startup rules also scan the fixed ART snapshot for these keys, so
the multiplayer rules digest and rules parts carry that answer before a match installs the
registry. The answer is stored with the Rules, so a save, a replay and
every player in an online match reach it again from the same files. The log names the deciding
key, e.g.
`Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`, so a modder can see why.

A key that a stock, Ares or Phobos reader also reads in that section does not turn Kratos on:
Kratos readers parse with those readers, as Phobos' do, and a key two extensions read turns
neither on. Retail data holds no Kratos key, so a retail game plays as the original.

`RuleSet::kratos()` is the one answer sim and presentation read. A Kratos key that no ported
piece reads yet does not turn the switch on, so adding a key alone never changes a game.

## The Kratos setting

Kratos PP has no master switch: installing `Kratos.dll` plays it, its default values included.
VERA has no DLL, so the switch follows NPatch's three layers: the game's data master switch
`[General] Kratos=`, the launch setting below, and the automatic key detection above.

```ini
[General]
Kratos=yes
```

`[General] Kratos=` is the data master switch. `yes` plays Kratos with its default values even
when no Kratos key is present; `no` keeps them off even when one is; absent leaves the answer
to the keys. The key is a plain read, so its own presence never turns Kratos on, and the log
names it when it decides.

The Options screen's Extensions page carries the launch setting,
`[VERA] Kratos=Auto|On|Off` in VERA.INI:

- **Auto**, the default, lets the game's data decide (the keys above).
- **On** plays Kratos in every game, so a mod that only relies on Kratos' default values, such
  as the prone `Z=20`, gets them without writing a key.
- **Off** plays none: a Kratos key turns nothing on, so a Kratos mod reads as the original game.

A mod can also declare `[Extensions] Kratos=yes` in its `mod.ini`. That makes this launch play
Kratos, as if it shipped the extension; with the player's setting Off VERA refuses the mod and
says how to turn Kratos back on. The setting is read at start, like the Ares one, and the rules
a game loads carry it, so a save, a replay and every peer reach the same answer.

## Supported features

- [Prone firing offset](kratos-prone-firing-offset.md) (`PrimaryCrawlingFLH`, `ElitePrimaryCrawlingFLH`, `SecondaryCrawlingFLH`)
- [Warhead payout](kratos-warhead-payout.md) (`ShowMeTheMoney`)
- [Anti-air-only projectile](kratos-aa-only-projectile.md) (`AAOnly`)
- [Weapon money gate](kratos-weapon-money-gate.md) (`NoMoneyNoTalk`, `DontNeedMoney`)
- [Frozen types](kratos-frozen-types.md) (`Wreck`)
- [Animation damage takeover](kratos-animation-damage.md) (`AllowAnimDamageTakeOverByKratos`, `Damage.*`, `Weapon.*`, `Warhead.PlayAnim`)
- [Allow AI attack friendlies](kratos-ai-attack-friendlies.md) (`AllowAIAttackFriendlies`)
- [Debris water behavior, animation damage and VXL debris](kratos-debris-water-and-vxl.md) (`AllowDamageIfDebrisHitWater`, `WakeAnimOnWater`, `ExpireAnimOnWater`, `AllowMakeVoxelDebrisByKratos`)
- [Mobile base nodes](kratos-mobile-base-nodes.md) (`AllowUnitAsBaseNormal`, `AllowJumpjetAsBaseNormal`, `AllowStandAsBaseNormal`, `BaseNormal`, `EligibileForAllyBuilding`)
- [Health text](kratos-health-text.md) (`HealthText.*`)
- [Building range](kratos-building-range.md) (`BuildingRange.Mode`, `BuildingRange.Color`, `BuildingRange.Dashed`, `BuildingRange.SHP`, `BuildingRange.ZeroFrameIndex`)
- [Aircraft pitch and spawn taking-off/landing facing](kratos-aircraft-attitude.md) (`DisableAircraftAutoPitch`, `SpawnTakingOffDir`, `SpawnLandingDir`)
- [Damage text](kratos-damage-text.md) (`DamageText.*`)
- [AttachEffectTypes](kratos-attach-effect.md) (`AttachEffectTypes`, effect keys)

## Original project and authors

VERA20K implements the behavior in Rust. It does not load `Kratos.dll` and does not redistribute
Kratos binaries; each ported piece is translated from the Kratos source named beside it.

This product includes software developed by the Kratos Authors.

[Kratos PP](https://github.com/ChrisLv-CN/KratosPP) is the C++ port of **DPKratos**, created by
**双杀步枪 (ChrisLv_CN)** (developer), with **艾木魁 (M.Kenosis)** (design) and
**冲冲冲14782** (testing). It builds on **Xkein**'s
[DynamicPatcher](https://github.com/Xkein/YRDynamicPatcher), and credits the Ares and Phobos
developers. Kratos PP is licensed under the LGPLv3
([license](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/KratosPP.txt)), which
VERA20K's GPLv3 combined work keeps.

The features ported here originate with:

- Infantry firing offsets (`CrawlingFLH`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/CrawlingFLH.cpp` and `CrawlingFLHData.h`.
- Warhead payout (`ShowMeTheMoney`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Hooks/MapExtHook.cpp`.
- Anti-air-only projectiles (`AAOnly`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- Weapon money gate (`NoMoneyNoTalk`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- Frozen types (`Wreck`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/Freeze.cpp` and
  `src/Hooks/TechnoExtHook.cpp`.
- Animation damage takeover (`AllowAnimDamageTakeOverByKratos`, `Damage.*`, `Warhead.PlayAnim`,
  `Weapon.AllowDamage`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/AnimType/AnimStatus.cpp`, `src/Ext/Helper/Status.cpp`,
  `src/Hooks/AnimExtHook.cpp` and `src/Hooks/BulletExtHook.cpp`.
- AI attacking friendlies (`AllowAIAttackFriendlies`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/Common/CommonStatus.h` and
  `src/Hooks/StandExtHook.cpp`.
- Debris water behavior, animation damage and VXL debris (`AllowDamageIfDebrisHitWater`,
  `AllowAnimDamageTakeOverByKratos`, `WakeAnimOnWater`, `ExpireAnimOnWater`,
  `Weapon.AllowDamage`, `Warhead.PlayAnim`, `AllowMakeVoxelDebrisByKratos`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Hooks/AnimExtHook.cpp`,
  `src/Ext/AnimType/AnimStatus.cpp`, `src/Ext/AnimType/AnimDamageData.h`,
  `src/Hooks/TechnoExtHook.cpp`, `src/Hooks/BulletExtHook.cpp` and
  `src/Ext/Common/ExpandAnimsManager.cpp`.
- Mobile base nodes (`AllowUnitAsBaseNormal`, `AllowJumpjetAsBaseNormal`,
  `AllowStandAsBaseNormal`, `BaseNormal`, `EligibileForAllyBuilding`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/BaseNormalData.h`,
  `src/Ext/TechnoType/BaseNormal.cpp` and `src/Hooks/MapExtHook.cpp`.
- Health text (`HealthText.*`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/HealthTextData.h`,
  `src/Ext/TechnoType/HealthText.cpp`, `src/Ext/Common/PrintTextData.h`,
  `src/Ext/Common/PrintTextManager.cpp` and `src/Hooks/TechnoExtHook.cpp`.
- Building range (`BuildingRange.*`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/BuildingRangeData.h` and
  `src/Hooks/MapExtHook.cpp`.
- Damage text (`DamageText.*`) -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/DamageTextData.h`,
  `src/Ext/TechnoType/DamageText.cpp`, `src/Ext/Common/PrintTextData.h`,
  `src/Ext/Common/PrintTextManager.cpp`, `src/Hooks/TechnoExtHook.cpp` and
  `src/Hooks/GScreenHook.cpp`.
- AttachEffectTypes core and the implemented effect modules -
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/EffectType/AttachEffectData.h`,
  `src/Ext/ObjectType/AttachEffect.cpp`, `src/Ext/Helper/Finder.cpp`,
  `src/Ext/Helper/Weapon.cpp`, `src/Ext/EffectType/Effect/ImmuneEffect.cpp`,
  `DamageSelfEffect.cpp` and `src/Ext/StateType/State/DestroySelfState.cpp`.

## VERA20K porting credits

The Rust ports are individual VERA20K contributions; GitHub usernames name the merged pull
requests that carried each chain:

- **1372704087** — the Kratos switch, the prone firing offset (`CrawlingFLH`), the warhead
  payout (`ShowMeTheMoney`), the anti-air-only projectile (`AAOnly`), the weapon money gate
(`NoMoneyNoTalk`), frozen types (`Wreck`), animation damage takeover, the AI friendly-target
  switch (`AllowAIAttackFriendlies`), debris water behavior/VXL debris
  (`AllowDamageIfDebrisHitWater`, `WakeAnimOnWater`, `ExpireAnimOnWater`,
`AllowMakeVoxelDebrisByKratos`), mobile base nodes (`Allow*AsBaseNormal`, non-building
  `BaseNormal`/`EligibileForAllyBuilding`), health text (`HealthText.*`),
  building range (`BuildingRange.*`), and the AttachEffectTypes core.

简体中文：[Kratos 扩展支持](../zh-CN/kratos.md) · [扩展支持与原作者](../zh-CN/credits.md).

## Adding a piece

A ported piece reads its keys inside `kratos_read`, which marks those reads as a Kratos
reader's; the switch then counts a key that no other reader found. The keys, their defaults
and their clamps come from Kratos PP and from `gamemd.exe` where Kratos hooks it, not from a
list; the address of the native site goes next to the Rust. A game without the key keeps the
native path.

### One piece, one module

Put a piece’s keys, defaults and decision in `src/rules/<ext>_<feature>.rs`, with
tests in `<ext>_<feature>_tests.rs`. Its reader follows the corresponding Kratos
`Read` method. The simulation uses the decision where it needs that value.

For example, `kratos_crawling_flh.rs` implements `Ext/TechnoType/CrawlingFLHData.h`.
Its reader fills `WeaponOffsets.crawling` and `WeaponOffsets.elite_crawling`.
`get_weapon_record` asks a borrowed view for `flh(slot, elite, prone)`. Keeping both
fields in their original order preserves the player-save layout, which records
field names and types as well as their order.

Type-level data belongs in the shared `RuleSet` so all units of a type use the
same offsets at 20,000 units.
