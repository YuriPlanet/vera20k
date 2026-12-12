# Optional Phobos unit power

By default only buildings produce or drain power, through their own
`[BuildingType] Power=`. With `[General] UnitPowerDrain=yes`, infantry, vehicles
and aircraft also contribute their `[TechnoType] Power=` while they are on the
map, as Phobos' `HouseExt::UpdateUnitPower` does. The key is in every build: a
game whose rules, mode or map holds it turns Phobos on for that game
([the Phobos switch](phobos.md#the-phobos-switch)). Without the key, or with
`no`, a unit's `Power=` changes nothing and the original power totals remain.

```ini
[General]
UnitPowerDrain=false ; boolean, default false

[TechnoType]
Power=0              ; integer, default 0; positive produces, negative drains
```

Every present type contributes `Power × count`, where the count is the
original's on-map, per-type counter: units `+0x5564`, infantry `+0x5578` and
aircraft `+0x558C`, read through `HouseClass::CountOwnedAndPresent`
(`0x0049FAE0`). A unit in limbo has left those counters and stops
contributing; loading it again adds it back. Positive totals are output,
negative totals are drain, so one type can offset another. The unit values are
added after the buildings' native output has been scaled and zeroed for a
blackout or a drained source, and before low power and the AI's spare-power
test, so a blackout does not erase a unit's own generation and a unit's drain
counts toward low power.

Buildings keep their existing path and are not counted twice. The extension
uses the native `Power=` field that buildings already read; no additional
`[BuildingType]` key is involved.

## Power plant enhancers on units

`PowerPlantEnhancer.AffectTypes` works on units too. When an active enhancer
owned by the same house names a present Infantry, Unit or Aircraft type, each
live instance of that type replaces its counted base contribution with
`BuildingTypeExt::GetUnitPower`:

- only positive supply is enhanced: `max(Power, 0)` is scaled by every matching
  enhancer's `Factor`, each `Amount` is added, and the result is clamped at 0;
- drain stays `max(-Power, 0)` and is never changed by an enhancer;
- `PowerPlantEnhancer.Range` is measured from the unit, and `MaxCount` limits
  how many enhancers of one type apply to that instance;
- `PowerPlantEnhancer.PowerPlants` is the deprecated spelling. `AffectTypes`
  is read after it and replaces the list when present.

If any active enhancer with a positive `Range` names a non-building type, VERA
dirties the house's power every tick, matching `HouseExt::RecheckUnitPower`:
moving a unit in or out of the ring can change the total without an add, remove
or owner change.

Source: `HouseExt::UpdateUnitPower` in `src/Ext/House/Power.cpp`; the
`HouseClass_UpdatePower_AfterBuildings` hook at `0x00508D8D`
(`src/Ext/House/Hooks.cpp`) runs after the native building count. Phobos marks
a house for another count from its `RegisterGain`/`RegisterLoss` tracking
hooks (`0x00502A80` and `0x005025F0`) when `UnitPowerDrain` is on; VERA dirties
the same house power state on a counted unit's Unlimbo, Limbo and owner change
instead.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the `[General] UnitPowerDrain` read and default.
- `rules/ruleset/config_hash.rs` — its configuration hash inside the Phobos
  block.
- `rules/object_type.rs` — the shared signed `Power=` value read for units, and
  the `PowerPlantEnhancer.*` fields.
- `rules/object_type/reader.rs` — `PowerPlantEnhancer.PowerPlants` followed by
  `AffectTypes`, the latter replacing the former.
- `sim/house_tracking.rs` — `HouseTracking::active_type_counts`, the
  authoritative on-map per-type counters.
- `sim/power_system.rs` — `unit_power_totals_for_house` for the counted base,
  `unit_power_totals_for_owner` for the per-instance enhancer replacement, and
  `unit_power_requires_recheck` for the moving-unit dirty case.
- `sim/world/sim_house_ownership.rs` — power invalidation for a counted unit's
  add, remove and owner change, including a limbo transfer, and the per-tick
  enhancer recheck.

## Residuals

- `Power=` is read with VERA's shared techno-type reader for every category;
  only present Infantry, Unit and Aircraft counts consume it here. On a
  non-building category outside those three it is stored but has no power
  effect; buildings keep their native path.
- When the native per-type counter exceeds the live instances of that type (a
  removal not yet reflected), Phobos and VERA both enhance only the first
  `count` instances; Phobos takes them in global array order, VERA in
  entity-store order. With a positive `Range` the enhanced units can differ,
  which shifts power only while the counter is stale.
- Phobos' optional `AI.Power` and `AI.Power.AffectedByEnhancers` are not
  ported. They feed the AI's `PowerSurplus`, not the house output/drain totals
  described on this page; the unit enhancer corrections above are ported.
