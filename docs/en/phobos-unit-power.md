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
- `rules/object_type.rs` — the shared signed `Power=` value read for units.
- `sim/house_tracking.rs` — `HouseTracking::active_type_counts`, the
  authoritative on-map per-type counters.
- `sim/power_system.rs` — `unit_power_totals_for_house` and the addition after
  the building total.
- `sim/world/sim_house_ownership.rs` — power invalidation for a counted unit's
  add, remove and owner change, including a limbo transfer.

## Residuals

- Phobos combines building and unit contributions in `i64` before clamping
  each final total to `i32`. VERA clamps each unit subtotal to `i32` and then
  adds it to the already-32-bit building totals. Only an abnormal total outside
  `i32` reaches this difference.
- `Power=` is read with VERA's shared techno-type reader for every category;
  only present Infantry, Unit and Aircraft counts consume it here. On a
  non-building category outside those three it is stored but has no power
  effect; buildings keep their native path.
- Phobos' `PowerPlantEnhancer.AffectTypes` corrections and `AI.Power` are not
  ported; totals use each type's base `Power` only.
