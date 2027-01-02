# Health and ammo auto-conversion (`Convert.Health.*`, `Ammo.AutoConvert*`)

Phobos lets a Foot change into another TechnoType when its health ratio or
instance ammo enters a configured band. Both arms run from the `FootClass_AI`
tail (`Ext/Techno/Hooks.cpp:42-47`, hook `0x4DA54E`) and use the shared
in-place type-conversion owner.

```ini
[SOMETECHNO]
Convert.Health=                ; Nullable<TechnoTypeClass*>; absent or none disables
Convert.Health.AbovePercent=-1.0   ; Valueable<double>, exclusive lower ratio bound
Convert.Health.BelowPercent=-1.0   ; Valueable<double>, inclusive upper ratio bound
Ammo.AutoConvertType=          ; Nullable<TechnoTypeClass*>; absent or none disables
Ammo.AutoConvertMinimumAmount=-1   ; Valueable<int>, negative means unbounded
Ammo.AutoConvertMaximumAmount=-1   ; Valueable<int>, negative means unbounded
```

## Behavior

- **Health arm** (`Ext/Foot/Body.cpp:909-927`, `Ext/Techno/Body.cpp:752-759`):
  both bounds negative disables the arm. `Above > Below` is swapped at read
  time (`Ext/TechnoType/Body.cpp:1197`). With the type resolved, the Foot
  converts when `(hp > 0 ? ratio > Above : ratio >= Above) && ratio <= Below`;
  a zero health with zero Strength is inside the band.
- **Ammo arm** (`Ext/Foot/Body.cpp:888-909`): both amounts negative disables
  the arm; the type's own `Ammo=` must be positive; the instance ammo count
  must satisfy `(min < 0 || ammo >= min) && (max < 0 || ammo <= max)`. A
  reversed pair is an empty band and never converts.
- The ammo arm runs before the health arm. A conversion performs the same
  in-place type change as other Phobos/Ares conversion paths: identity, owner,
  passengers, veterancy and state carry over while the destination type's data
  is installed.
- Targets are any TechnoType with a matching category; a missing or unknown
  target leaves the object unchanged.

## Where VERA20K owns it

- `rules::phobos_convert::PhobosConvert` holds all six per-type fields and
  swaps a reversed health pair during parsing;
  `ObjectType::phobos_convert` exposes them.
- `Simulation::phobos_ammo_auto_convert` and
  `Simulation::phobos_health_auto_convert` in
  `sim::game_entity::type_conversion` run from
  `Simulation::object_ai_visit_one_with_effects` after `techno_ai_shell`,
  gated on `rules.phobos()` and non-Structure categories.
- `health_in_threshold` implements the native threshold comparison through
  `Health::compare_ratio`'s masked x87 ordering.
- Digest part `phobos-convert-auto-v1` names all eight keys (the six below
  plus the [owner-change targets](phobos-convert-owner.md)) and folds per-type
  values differing from their defaults when Phobos plays.
- Rules and runtime regression tests live in
  `rules::phobos_convert_tests` and
  `sim::game_entity::type_conversion::auto_tests`; the owner-change tests live
  in `sim::game_entity::type_conversion::owner_tests`.

## Residuals

- **Other `FootClass_AI` tail arms.** `UpdateTiberiumEater` and
  `UpdateWarpInDelay` are not yet ported on this branch; the two conversion
  arms are placed at the native tail position relative to each other. Trigger:
  a type that also configures those unported arms. Impact: none until those
  arms are ported; when they are, the native order is Tiberium Eater, Ammo
  AutoConvert, Health AutoConvert, Warp-In Delay.
