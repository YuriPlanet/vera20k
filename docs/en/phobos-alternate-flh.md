---
layout: default
title: "Phobos alternate FLH origins"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos alternate FLH origins

This feature is in every build. A game plays it when its rules or Art entries
hold any Phobos alternate-FLH key, or when `[General] Phobos=yes` turns Phobos
on; with Phobos off the original fire origin stays, with one exception listed
under Residuals. The keys choose whether an alternate firing offset follows
the turret or the hull, whether a Unit passenger may fire from its open-topped
carrier's ports, an optional sixth port, and a per-burst extra-turret offset
for unit types.

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; boolean, default yes
AlternateFLH.ApplyVehicle=no      ; boolean, default no

[SOMETECHNO]                      ; a TechnoType, Art section
AlternateFLH.OnTurret=            ; nullable boolean, unset uses [General]
AlternateFLH.ApplyVehicle=        ; nullable boolean, unset uses [General]
AlternateFLH5=100,20,0            ; optional sixth port

[UNIT]                            ; a VehicleType, Art section
ExtraTurretCount=2                ; integer, default 0
ExtraTurretOffset0=0,40,0         ; CoordStruct, default 0,0,0
ExtraTurretOffset1=0,80,0
BurstPerTurret=2                  ; integer, default 0
```

Both per-type gates are nullable. An unset or empty value takes the `[General]`
default; `yes` and `no` set it for that type. Reading any key above in either
layer is a Phobos input and turns Phobos on for that game. `[General]
Phobos=no` keeps this feature off, and the launch setting is the outer answer.
A save, replay and every player in an online match carry the same parsed values
with the rules.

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

Under Phobos, `TurretOffset=` is a partial three-axis coordinate: `40` means
`40,0,0`, while `100,20,30` moves X, Y and Z. Stock gamemd keeps only X. Fire
coordinates, target lines and the voxel, SHP and building turret renderers all
use the three axes, each through its existing native unit conversion.

With Phobos on, a regular (non-negative-index) weapon also uses hull space
when its type is neither a building nor `Turret=yes`. That is Phobos'
`TechnoClass_GetFLH` hook passing `allowOnTurret=true` and its
`GetFLHAbsoluteCoords` still testing `Turret || !isFoot`; no third key
controls it. With Phobos off, VERA keeps the stock transform.

## `AlternateFLH5`, the sixth port

The stock reader fills `AlternateFLH0` through `AlternateFLH4` for every type;
each missing entry defaults to the first weapon's FLH, not zero.
`AlternateFLH5=` is a separate optional entry: absent means there is no sixth
port, while a present `0,0,0` is a real sixth port at the origin. Reading the
key alone turns Phobos on. Phobos keeps reading `AlternateFLH6`,
`AlternateFLH7` and up until the first missing key; VERA stops at
`AlternateFLH5` (see Residuals).

An open-topped carrier maps cargo position `k` (one-based from the head) to
port `k-1`. A sixth passenger therefore asks `AlternateFLH5`. In VERA a
position past the sixth stays the stock zero FLH; under Phobos it takes
`AlternateFLH6` and up when those keys were read. The sixth port follows the
same turret/hull gate as ports zero through four.

## `ExtraTurretCount`, `ExtraTurretOffsetN` and `BurstPerTurret`

These are `UnitType` Art keys, not building or infantry keys. `ExtraTurretCount`
defaults to zero; only when it is greater than zero does Phobos read the
numbered `ExtraTurretOffset0..N-1` values and `BurstPerTurret`. Each offset is a
full three-axis `CoordStruct` and defaults to `0,0,0`.

For a unit with `ExtraTurretCount > 0` and `BurstPerTurret > 0`, a shot at
burst index `b` selects:

```text
turIdx = (b / BurstPerTurret) % (ExtraTurretCount + 1) - 1
```

`turIdx < 0` is the stock turret and uses `TurretOffset=`; `turIdx >= 0` uses
`ExtraTurretOffset[turIdx]` instead. The cycle therefore visits the stock
turret once and every extra turret once before repeating. The full burst
index reaches this calculation: a caller must not reduce it to odd/even
parity, though the lateral stock mirror still uses only parity.

`ExtraTurretCount` is not capped. VERA stores only the non-zero numbered
offsets that ART actually supplies, sorted by index; an absent slot reads as
`0,0,0`, so a large count does not allocate a large table. The count itself
enters the simulation config hash, and the selected offsets and
`BurstPerTurret` still follow the formula above.

## `AlternateFLH.ApplyVehicle`

The key is read from the **transport's** Art section, never from the
passenger's. For a Unit passenger in an open-topped transport, `yes` lets it
fire from the carrier's `AlternateFLH[k-1]`, where `k` is its one-based cargo
position from the head. `no` (the default) falls back to the passenger's own
weapon FLH.

An Infantry passenger keeps the carrier port regardless of
`AlternateFLH.ApplyVehicle`; the carrier's `AlternateFLH.OnTurret` still picks
whether that port is transformed in turret or hull space. An Aircraft
passenger keeps its own FLH because Phobos installs this override on
`UnitClass` only. A passenger's own `AlternateFLH.ApplyVehicle` is ignored.

A Unit carrier can itself be an open-topped passenger. Phobos calls
`pTransporter->GetFLH(-idx, ...)`, so the lookup recurses through that carrier's
own `UnitClass` override. VERA follows the same chain: it starts with the
direct carrier, then while that carrier is a Unit inside another open-topped
transport and the outer carrier has `AlternateFLH.ApplyVehicle=yes`, it moves
to the outer carrier. The walk never enters an outer carrier with `no`, even
when a carrier further out says `yes`. The final port, position, transform and
facings come from the last carrier it entered; the rider's aim facing is still
the rider's. An Infantry rider recurses in the same way because its stock
GetFLH also asks the transport.

## Burst parity

Under Phobos the alternate arm and an open-topped carrier port skip the stock
burst-parity lateral mirror, so their lateral offset does not flip on
alternate shots. Regular weapons keep the stock mirror. The full burst index
is retained for `BurstPerTurret`; only the mirror reduces it to parity.

## Native sites

- `Ext/Techno/Hooks.Firing.cpp` installs the `UnitClass` GetFLH override
  (vtable `0x7F5D20`) and reads the carrier's `AlternateFLH.ApplyVehicle`; the
  passenger's extension is not consulted.
- The same hook reads the negative-index `AlternateFLHs` entry, applies
  `AlternateFLH.OnTurret`, selects `ExtraTurretOffsetN` by `turIdx`, and skips
  burst parity. `TechnoClass_GetFLH` is hooked at `0x6F3AEB`.
- `Ext/UnitType/Body.cpp` gates the numbered offsets and `BurstPerTurret` on
  `ExtraTurretCount > 0`, and `ApplyTurretOffsetUnit` chooses between
  `TurretOffset` and `ExtraTurretOffsets[turIdx]`.
- `Ext/TechnoType/Body.cpp` always reads `AlternateFLH0` through
  `AlternateFLH4`, each defaulting to the primary weapon FLH, then keeps
  reading `AlternateFLH5`, `AlternateFLH6` and up until the first missing key.
  The GetFLH hook uses any entry it read.
- `Ext/Techno/Body.Internal.cpp` is `GetFLHAbsoluteCoords`: it applies the
  turret matrix only when `allowOnTurret && (pType->Turret || !isFoot)`, and
  applies the selected multi-turret offset before that transform.
- `InfantryClass::GetFLH @ 0x00523250` and `CargoClass::IndexOf @ 0x00473500`
  supply the stock open-topped port and cargo position.

## Where VERA20K owns it

- `rules/weapon_offsets.rs` — the retained nullable ART fields, the optional
  sixth port, the sparse extra-turret table and their getters.
- `rules/object_type/queries.rs` — the TechnoType queries, including
  `alternate_fire_flh_five()`, `extra_turret_count()`, `extra_turret_offset()`
  and `burst_per_turret()`.
- `rules/native_processing/pass_techno.rs` — reads the unit multi-turret keys
  only for the Vehicle family.
- `rules/ruleset/general.rs` — the `[General]` defaults and reads.
- `rules/ruleset/config_hash.rs` — the global and per-type values in the
  Phobos rules digest.
- `util/flh_transform.rs` — the three-axis turret-offset transform shared by
  stock X offsets and Phobos `CoordStruct` offsets.
- `sim/combat/fire_coord.rs` — the alternate-arm choice, hull-space facings,
  sixth port, burst/turret selection, recursive open-topped carrier port and
  the focused regressions.

## Residuals

- VERA reads the alternate ports only through `AlternateFLH5`. Phobos also
  reads `AlternateFLH6` and up until the first missing key, so under Phobos a
  seventh or later passenger of an open-topped carrier that takes the carrier
  port (an Infantry passenger, or a Unit passenger when the carrier has
  `AlternateFLH.ApplyVehicle=yes`) fires from those ports; in VERA it keeps
  the stock zero FLH.
- With Phobos off, VERA still answers port 5 from an authored `AlternateFLH5`,
  for example for a sixth Infantry passenger of an open-topped carrier. Stock
  gamemd has no sixth port and uses the zero FLH there. This needs `[General]
  Phobos=no` or the launch setting off, since the key otherwise turns Phobos
  on.
