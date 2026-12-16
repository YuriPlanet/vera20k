---
layout: default
title: "Phobos warhead debris animations and limits"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos warhead debris animations and limits

Every VERA20K build contains this Phobos feature. A Phobos key on a warhead
or `[General] Debris.Conventional=`, or `[General] Phobos=yes`, turns the
game's Phobos switch on. With the switch off, the detonation debris block is
gamemd's stock block and the new keys are ignored.

```ini
[General]                          ; rulesmd.ini
Debris.Conventional=false          ; boolean, default no

[SOMEWARHEAD]                      ; a [Warheads] entry
DebrisAnims=                       ; AnimType list; absent/empty/<default> keeps [General] MetallicDebris
Debris.Conventional=               ; nullable boolean, defaults to [General]
DebrisTypes.Limit=                 ; nullable boolean; defaults to yes when min(DebrisTypes, DebrisMaximums) > 1
DebrisMinimums=                    ; integer list, paired with DebrisTypes / DebrisMaximums
```

`DebrisAnims` is a Phobos nullable type list: an absent or empty value, or
the literal `<default>`, falls back to `[General] MetallicDebris=`. Any other
value replaces that list for the warhead's animation arm. Entries naming an
animation that is not in `[Animations]` are dropped; a list that resolves to
nothing creates no piece and draws no piece-pick RNG. The resolved animation
receives the firing house through Phobos' `SetAnimOwnerHouseKind` call:
`CreateUnit.Owner` and `MakeInfantryOwner` follow their usual selectors, fall
back to the firing owner, and apply the house remap when the animation type is
remappable and the house is not defeated.

`Debris.Conventional`, when yes on either the warhead or `[General]`, skips
the whole debris block — including the `MinDebris..=MaxDebris` budget draw —
when the bullet's cell has `LandType=Water`. The warhead key overrides the
global value. A non-positive `MaxDebris` still skips first, as in gamemd.

With Phobos on, the block follows Phobos' `DebrisTypes` dispatch:

- The entry count is `count = min(DebrisTypes.Count, DebrisMaximums.Count)`.
  A non-empty `DebrisTypes` with no `DebrisMaximums` therefore takes the
  animation arm, where stock tests `DebrisTypes.Count` alone.
- When `count > 0`, each entry draws a count between the minimum and maximum
  and spawns that many VoxelAnim debris. The maximum is raised to at least 1;
  the minimum is clamped to at least 0 and comes from `DebrisMinimums`. A
  shorter `DebrisMinimums` list repeats its last entry; an empty list uses 0.
  Each draw is clamped to the remaining budget. `DebrisTypes.Limit=yes` (the
  default when `count > 1`, otherwise no) stops after one pass through the
  entries, leaving any budget unspent and never falling through to the
  animation arm; `no` restarts at entry 0 until the budget is spent.
- When `count <= 0`, the animation arm runs once per budget point, picking
  `RandomRanged(0, list length - 1)` from `DebrisAnims` (or the global
  `MetallicDebris` fallback) and creating the animation at the bullet
  coordinate with the owner described above.

The Phobos pool draw is `RandomRanged(MinDebris, MaxDebris)` on the scenario
RNG, inclusive at the top; stock draws `MinDebris..=(MaxDebris - 1)`.

## Native sites

- gamemd `BulletClass::DetonateAtCoord` (`0x004690B0`): the debris block at
  `0x00469D0C..0x00469EBA`; `0x00469D12` tests `MaxDebris <= 0` and jumps to
  `0x00469EBA` before the Phobos hook. The stock budget decrements the top to
  `MaxDebris - 1`.
- Phobos `Hooks.DetonateLogics.cpp:218-296` (`DEFINE_HOOK(0x469D1A,
  BulletClass_Logics_Debris, 0x6)`, `SkipGameCode=0x469EBA`) owns the water
  skip, pool draw, typed limit/minimum loop and `DebrisAnims`/`MetallicDebris`
  animation arm.
- Phobos `src/Ext/WarheadType/Body.cpp:327-330` reads `DebrisAnims`,
  `Debris.Conventional`, `DebrisTypes.Limit` and `DebrisMinimums`;
  `src/Ext/Rules/Body.cpp:501` reads `[General] Debris.Conventional`.
- Phobos `src/Ext/Anim/Body.cpp:108-146` (`SetAnimOwnerHouseKind`) selects the
  animation owner and remap; `src/Utilities/Template.h:351-375` gives the
  nullable list `<default>`/empty parsing.

## Where VERA20K owns it

- `rules/warhead_type.rs`: the per-warhead nullable keys and
  `DebrisMinimums`, read through the Phobos switch.
- `rules/ruleset/general.rs`: `[General] Debris.Conventional`.
- `rules/ruleset/country_side.rs`: `RuleSet::debris_conventional_for`.
- `rules/ruleset/config_hash.rs`: the Phobos-only digest block for the new
  settings; stock and Phobos-off games keep their old digest.
- `sim/combat/world_receiver.rs`: `emit_warhead_debris` owns the water gate,
  budget draw, dispatch and owner hand-off.
- `sim/voxel_anim.rs`: `debris_budget_phobos`, `throw_typed_debris_phobos`,
  `typed_debris_count` and `ShpDebrisSource::WarheadDebrisAnims`.
- `sim/combat/destruction_effects.rs`:
  `DeathAnimFollowUp::SetAnimOwnerHouseKind` applies the Phobos owner/remap
  call after the animation is admitted.
- `sim/combat/phobos_warhead_debris_tests.rs`: production detonation tests
  covering the animation arm, water gate, typed limit/minimums and stock
  compatibility.