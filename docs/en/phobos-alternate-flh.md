# Optional Phobos alternate FLH gating

This feature is in every build. A game plays it when its rules or Art entries
hold `AlternateFLH.OnTurret=` or `AlternateFLH.ApplyVehicle=`, or when
`[General] Phobos=yes` turns Phobos on; with Phobos off the original fire
origin stays. The two keys choose whether an alternate firing offset follows
the turret or the hull, and whether a Unit passenger may fire from its
open-topped carrier's ports.

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; boolean, default yes
AlternateFLH.ApplyVehicle=no      ; boolean, default no

[SOMETECHNO]                      ; a TechnoType, Art section
AlternateFLH.OnTurret=            ; nullable boolean, unset uses [General]
AlternateFLH.ApplyVehicle=        ; nullable boolean, unset uses [General]
```

Both per-type ART keys are nullable. An unset or empty value takes the `[General]`
default; `yes` and `no` set it for that type. Reading either key in either
layer is a Phobos input and turns Phobos on for that game.
`[General] Phobos=no` keeps this feature off, and the launch setting is the
outer answer. A save, replay and every player in an online match carry the
same parsed values with the rules.

## `AlternateFLH.OnTurret`

The key applies to the alternate weapon arm, selected by a negative firing
index. With `yes`, the alternate offset uses the turret's facing and
`TurretOffset=`; with `no`, it stays relative to the hull. The hull-space
transform skips `TurretOffset=` and the turret's relative rotation, and uses
the body facing instead.

The type passes the turret-space test when it is a building or has
`Turret=yes`. A building therefore stays in turret space with the default
`yes`, and moves to hull space when the key is `no`. A building has no
locomotor, so its hull-space point is the raw FLH on world X rather than a
rotation by its authored body heading.

With Phobos on, a regular (non-negative-index) weapon also uses hull space
when its type is neither a building nor `Turret=yes`. That is Phobos'
`TechnoClass_GetFLH` hook passing `allowOnTurret=true` and its
`GetFLHAbsoluteCoords` still testing `Turret || !isFoot`; no third key
controls it. With Phobos off, VERA keeps the stock transform.

## `AlternateFLH.ApplyVehicle`

The key is read from the **transport's** Art section, never from the
passenger's. For a Unit passenger in an open-topped transport, `yes` lets it
fire from the carrier's `AlternateFLH[k-1]`, where `k` is its one-based cargo
position from the head. `no` (the default) falls back to the passenger's own
weapon FLH.

An Infantry passenger keeps the carrier port regardless of `AlternateFLH.ApplyVehicle`; the carrier's `AlternateFLH.OnTurret` still picks whether that port is transformed in turret or hull space. An Aircraft
passenger keeps its own FLH because Phobos installs this override on
`UnitClass` only. A passenger's own `AlternateFLH.ApplyVehicle` is ignored.

The carrier's `AlternateFLH.OnTurret` also decides whether its port is
transformed in turret space or hull space. For an open-topped port, the
carrier's type must be a building or have `Turret=yes` for turret space.

## Burst parity

Under Phobos the alternate arm and an open-topped carrier port skip the stock
burst-parity lateral mirror, so their lateral offset does not flip on
alternate shots. Regular weapons keep the stock mirror.

## Scope

This chain reads the stock five alternate ports, `AlternateFLH0` through
`AlternateFLH4`. Phobos' optional sixth `AlternateFLH5` entry is a separate
read and is not part of this chain. A cargo position beyond the fifth uses a
zero FLH.

## Native sites

- `Ext/Techno/Hooks.Firing.cpp:1004-1028` installs the `UnitClass` GetFLH
  override (vtable `0x7F5D20`). Line 1012 reads the carrier's
  `AlternateFLH.ApplyVehicle`; the passenger's extension is not consulted.
- `Ext/Techno/Hooks.Firing.cpp:1062-1071` reads the negative-index
  `AlternateFLHs` entry, applies `AlternateFLH.OnTurret`, and skips burst
  parity. `TechnoClass_GetFLH` is hooked at `0x6F3AEB`.
- `Ext/Techno/Body.Internal.cpp:48-66` is `GetFLHAbsoluteCoords`: it applies
  the turret matrix only when `allowOnTurret && (pType->Turret || !isFoot)`.
- `Ext/TechnoType/Body.cpp:1365-1366` reads the two ART keys as
  `Nullable<bool>` values.
- `InfantryClass::GetFLH @ 0x00523250` and `CargoClass::IndexOf @ 0x00473500`
  supply the stock open-topped port and cargo position.

## Where VERA20K owns it

- `rules/weapon_offsets.rs` — the retained nullable ART fields, their
  `phobos_read` pass and their getters.
- `rules/object_type/queries.rs` — the two TechnoType queries.
- `rules/ruleset/general.rs` — the `[General]` defaults and reads.
- `rules/ruleset/config_hash.rs` — the global and per-type values in the
  Phobos rules digest.
- `sim/combat/fire_coord.rs` — the alternate-arm choice, hull-space facings,
  open-topped carrier port, burst-parity skip and the three regression tests.
