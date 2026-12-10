# Optional Phobos target scan and guard ranges

Two optional `[TechnoType]` keys change how far a unit looks for targets.
`AreaGuardRange=` replaces the type's explicit `GuardRange=` while the unit is
on the Area Guard mission, and `MaxGuardRange=` caps the range after the
original doubles it. Both are in every build: a game whose rules, mode or map
holds either key turns Phobos on for that game
([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[TechnoType]
MaxGuardRange=16  ; floating point, distance in cells, default 16
AreaGuardRange=   ; floating point, distance in cells, unset keeps GuardRange
```

`GuardRange=` remains the original key. When it is absent or zero, the
original falls back to the wider of weapon slots 0 and 1. Phobos' replacement
takes `GetWeaponRange(CurrentWeaponNumber)` instead for a non-gattling type
with `TurretCount>0` — the turret it currently fires — so that shape needs
Phobos on. Setting `AreaGuardRange=0` therefore does not keep a nonzero
`GuardRange`: it is an explicit zero and takes the same weapon-range fallback.
The override applies only while the object's current mission is Area Guard, so
the same type on plain Guard, Patrol, Move or Hunt keeps its native value.
Without Phobos neither key binds: both are cleared once the switch is decided,
and `GetGuardRange` keeps the original shape and its 0x1000-lepton cap.

The original doubles the effective Area Guard range before it applies the cap.
An eight-cell `AreaGuardRange` therefore already reaches the default
`MaxGuardRange=16`; a `GuardRange=9` becomes 18 cells and is capped at 16.
`MaxGuardRange` also applies to the mode-1 range used by threat scans and to
Patrol, whose seven-cell floor (1792 leptons) is applied before the cap. The
undoubled mode-0 result that answers a `ThreatType=Range` query is returned
unchanged, so the cap is not a general cap on that query. Both keys are read as
signed lepton values, as Phobos reads them. A negative value stays negative:
the control-0 query returns it unchanged and a scan on that mask walks no
rings, while the doubled controls clamp it to zero (Patrol's floor still
replaces it on control 2). A negative `MaxGuardRange` clamps a doubled range to
that negative value the same way.

Source: Phobos replaces `TechnoClass::GetGuardRange @ 0x00707E60` with a hook
at `0x00707E63` and resumes at `0x00707F4B` (`src/Ext/Techno/Hooks.cpp`). Its
`GetGuardRange` reads `AreaGuardRange` before the control argument, doubles both
the override and the `GuardRange`/weapon fallback, and caps the doubled value
with `MaxGuardRange`. `AreaGuardRange` is a `Nullable<Leptons>` and
`MaxGuardRange` a `Valueable<Leptons>` constructed with `Leptons(4096)` (16
cells) in `src/Ext/TechnoType/Body.h`; both are read in
`src/Ext/TechnoType/Body.cpp`.

## Where VERA20K owns it

- `rules/object_type.rs` — the per-type `area_guard_range` and
  `max_guard_range` lepton values and the 16-cell constructor default.
- `rules/object_type/reader.rs` — the two Phobos reads, including
  `AreaGuardRange`'s `<default>` clearing.
- `rules/ini_value.rs` — `read_phobos_nullable_leptons`, the `Nullable<Leptons>`
  reader and its `ReadDouble`/F2I conversion.
- `rules/ruleset/config_hash.rs` — the non-default type values in the Phobos
  configuration hash.
- `sim/combat/threat_range.rs` — `guard_range_leptons` (the override and zero
  decision), `guard_weapon_range` (the weapon fallback's shape, selected by the
  switch), `stock_guard_weapon_range`/`turret_guard_weapon_range` (the original
  wider of slots 0/1 and Phobos' current turret) and `threat_range_leptons`
  (doubling, Patrol floor and cap).
- `sim/combat/greatest_threat.rs` — decides whether the live weapon ranges are
  needed from the same effective guard value, and the Phobos `AreaThreats`
  target type asks the same owner for `GetGuardRange(1)`.
- `sim/world/techno_ai/foot_patrol.rs` — Patrol passes its mission to the same
  range owner.

## Residuals

- Phobos' `MultiWeapon` extension adds a second weapon-fallback shape: for a
  type *without* multiple turrets, `GetMultiWeaponRange` takes the widest of
  `MultiWeapon.SelectCount` slots, and the same maximum replaces the
  zero-radius walk bound at `0x6F90DE` (`src/Ext/Techno/Hooks.MultiWeapon.cpp`).
  VERA has not ported `MultiWeapon`, `MultiWeapon.SelectCount` or
  `MultiWeapon.IsSecondary`, so that arm is dormant and such a type keeps the
  wider of slots 0 and 1. Trigger: a modded `MultiWeapon` type with no explicit
  `GuardRange=`; retail data sets no `MultiWeapon` key.
- An `AreaGuardRange=` value that is only whitespace is unverified: Phobos'
  `Nullable::Read` has an `INIClass::IsBlank` reset branch for it
  (`src/Utilities/TemplateDef.h`), while VERA reads a blank value as absent and
  keeps the layer below. Settling it needs a native `INIClass::ReadString`
  check; retail data and Phobos' own documentation use no such value.
