---
layout: default
title: "Factory restrictions and the MultipleFactory bonus"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Factory restrictions and the MultipleFactory bonus

Phobos lets a building opt out of the `[General] MultipleFactory=`
speed-up, and lets an industrial plant apply its cost bonus to only some
techno types, with a cap on how many plants of one type count.

```ini
[BUILDING]                         ; BuildingType, rulesmd.ini
ExcludeFromMultipleFactoryBonus=false   ; boolean, default false

[PLANT]                            ; BuildingType, rulesmd.ini
FactoryPlant.AllowTypes=MTNK,Grizzly  ; list of TechnoTypes; empty admits all
FactoryPlant.DisallowTypes=HTNK       ; list of TechnoTypes; empty excludes none
FactoryPlant.MaxCount=-1              ; integer, default -1 (unlimited)
```

`ExcludeFromMultipleFactoryBonus` leaves the building out of the count that
`MultipleFactory=` walks. The building still counts everywhere else: EVA's
funds nag and the raw per-category House counters keep it. The key only
matters for a `Factory=` building; on other types the count is never read.

A `FactoryPlant` type with a non-empty `AllowTypes` or `DisallowTypes` list
becomes a restricted plant. It is not added to the ordinary House+140 plant
product. Instead each priced techno type walks the restricted list: a
non-empty `AllowTypes` must contain the target, a `DisallowTypes` match
excludes it, and `MaxCount` limits how many buildings of the same type count
for that target. `MaxCount=0` disables the type, a negative value is
unlimited. The Ares `FactoryPlant.Multiplier` still folds into the result.
A building with either list is registered even when `FactoryPlant=` is no:
Phobos tests only the lists, then reads the building's cost bonus fields
directly.

Both keys are Rules keys, not ART keys. Their presence selects Phobos when
the game leaves the switch on Auto; `[General] Phobos=no` keeps the stock
behaviour.

## Native sites

- Phobos `HouseClass_ExcludeFromMultipleFactoryBonus` at `0x4FF9C9` and
  `0x4FFA99` (`src/Ext/House/Hooks.cpp:542-559`) updates the House's
  `Num*_NonMFB` counters from `BuildingTypeExt::ExcludeFromMultipleFactoryBonus`
  when a building joins or leaves a House.
- Phobos `HouseClass_GetFactoryCount` at `0x500910`
  (`Hooks.cpp:561-573`, skip `0x50095D`) returns
  `HouseExt::GetFactoryCountWithoutNonMFB`, which subtracts the matching
  `Num*_NonMFB` value and clamps at zero (`src/Ext/House/Body.cpp:515-558`).
  VERA reads that result only from `factory::time_to_build_inputs`
  (`factory_world.rs`); the raw counters stay for EVA.
- Phobos `BuildingClass_Unlimbo_FactoryPlant` at `0x441501`
  (`src/Ext/Building/Hooks.cpp:433-450`, skip `0x441553`) puts a building
  with either target list in `HouseExt::RestrictedFactoryPlants` instead of
  the ordinary House+140 list.
- Phobos `BuildingClass_Captured_FactoryPlant1/2` at `0x448A31` and
  `0x449149` (`Hooks.cpp:452-495`) remove it from the old House and add it to
  the new one.
- Phobos `TechnoTypeClass_CostOf_FactoryPlant` at `0x711F39` and
  `TechnoTypeClass_RefundAmount_FactoryPlant` at `0x711FDF`
  (`src/Ext/TechnoType/Hooks.cpp:98-124`) multiply the stack's FactoryPlant
  factor by `HouseExt::GetRestrictedFactoryPlantMult` before the native
  cost/refund formula reads it.
- `GetRestrictedFactoryPlantMult` (`src/Ext/House/Body.cpp:560-609`) walks
  the restricted list in order, applies `FactoryPlant.MaxCount` per
  `ArrayIndex`, checks `AllowTypes`/`DisallowTypes`, multiplies the matching
  `*CostBonus`, then returns
  `1.0 - (1.0 - mult) * TechnoTypeExt::FactoryPlant_Multiplier`.
- VERA keeps the rules in `ObjectType` (`exclude_from_multiple_factory_bonus`,
  `factory_plant_allow_types`, `factory_plant_disallow_types`,
  `factory_plant_max_count`), the list in `HouseBaseState::restricted_plants`,
  and the per-target factor in `HouseCostFactors::restricted_factory_plant`.
  `Simulation::cost_of`, `type_refund`, the kill-experience cost and the
  refund paths call `HouseState::cost_factors_for(object)` so the same factor
  reaches every production price.

## Residuals

- `FactoryPlant.MaxCount` counts only the restricted list. Unrestricted
  plants keep their ordinary House+140 product and are not capped by this key.
- Phobos stores `FactoryPlant_Multiplier` as a `float`; VERA's Ares field is
  binary64 and is narrowed to binary32 in the final formula. Values that lose
  low bits on that narrowing can differ from Phobos by one f32 ulp.
- A `FactoryPlant.AllowTypes` or `DisallowTypes` entry that names no
  registered techno type never matches and leaves the plant inert for that
  target.
- The RA2 AI base-defense cost weight and the House force-value accounting
  still price with the House-wide factor captured before the target type. A
  restricted plant therefore changes player prices, refunds and kill
  experience, but not those two AI tallies.
