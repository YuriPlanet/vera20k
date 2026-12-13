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

This feature is in every build. A game plays it when Phobos reads one of the
keys below from its rules or Art entries, or when `[General] Phobos=yes` turns
Phobos on; with Phobos off the original fire origin stays. The keys choose
whether an alternate firing offset follows the turret or the hull, whether a
Unit passenger may fire from its open-topped carrier's ports, optional ports
after the stock five, and a per-burst extra-turret offset for unit types.

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; boolean, default yes
AlternateFLH.ApplyVehicle=no      ; boolean, default no

[SOMETECHNO]                      ; a TechnoType, Art section
AlternateFLH.OnTurret=            ; nullable boolean, unset uses [General]
AlternateFLH.ApplyVehicle=        ; nullable boolean, unset uses [General]
AlternateFLH5=100,20,0            ; optional sixth port
AlternateFLH6=110,0,0             ; optional seventh port, and so on

[UNIT]                            ; a VehicleType, Art section
ExtraTurretCount=2                ; integer, default 0
ExtraTurretOffset0=0,40,0         ; CoordStruct, default 0,0,0
ExtraTurretOffset1=0,80,0
BurstPerTurret=2                  ; integer, default 0
```

Both per-type gates are nullable. An unset or empty value takes the `[General]`
default; `yes` and `no` set it for that type. Any key above that Phobos finds
in either layer is a Phobos input and turns Phobos on for that game; Phobos
looks for `AlternateFLH6` and up only after a set `AlternateFLH5`, so they
alone change nothing. `[General] Phobos=no` keeps this feature off, and the
launch setting is the outer answer. A save, replay and every player in an
online match carry the same parsed values with the rules.

A save from an earlier VERA build has no Phobos port list (see below). Under
Phobos it answers as it did: the five stock ports, then `AlternateFLH5`, then
the zero FLH. With Phobos off its sixth passenger now fires from the zero FLH
too, where those builds wrongly took `AlternateFLH5`.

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

## `AlternateFLH0` and up, Phobos' port list

The stock reader fills `AlternateFLH0` through `AlternateFLH4` for every type;
each missing entry defaults to the first weapon's FLH, not zero: `Weapon1FLH`
when `TurretCount` is above zero, else `PrimaryFireFLH`. Phobos'
`MultiWeapon=yes` makes it `Weapon1FLH` for any type; VERA has not ported
`MultiWeapon` yet ([guard range](phobos-guard-range.md)). Phobos reads those
five keys again into a list of its own, with its own number parser, which also
accepts `$`-prefixed and `h`-suffixed numbers and a space before a comma. It
then keeps reading `AlternateFLH5`, `AlternateFLH6` and up, and the first of
these that sets nothing ends the list: an absent key, an empty value,
`<default>`, `none`, `<none>`, or text that is not three numbers. So
`AlternateFLH6` is read only after a set `AlternateFLH5`, and a key after a
gap is never read. A set `0,0,0` is a real port at the origin.

Every read of a type appends to the list. `ReadTypeData @ 0x00679A10` reads a
type again on each later rules pass with the type's own section, such as a
game mode or map that changes the type, and Phobos then reads its Art again.
VERA processes a module's rules writes as one more such pass
([extension modules](wasm-modules/status.md)), so a module that writes to the
type's section appends too. Phobos means its loop to overwrite a port it
already holds, but its test, `AlternateFLHs.size() < i`, is never true, so the
second read's ports follow the first read's, and so on. VERA does the same: a
five-port carrier read twice gives its sixth passenger `AlternateFLH0` again.
When the later pass also changes `Image=`, the first five ports keep the
earlier Art section's values.

With Phobos on, every port answers from this list, the first five included,
and a port after its last entry is the zero FLH. An open-topped carrier maps
cargo position `k` (one-based from the head of its cargo list) to port `k-1`,
so a sixth passenger asks the sixth entry, which a single read fills from
`AlternateFLH5`. These ports follow the same turret/hull gate as the first
five, and mind-control links start from the first five. With Phobos off only
the five stock ports exist, read anew by each pass, so every position after
the fifth is the zero FLH whatever Art holds.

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
fire from the carrier's port `k-1` (see above), where `k` is its one-based
position from the head of the cargo list. `no` (the default) falls back to the
passenger's own weapon FLH.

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

With Phobos enabled, alternate ports keep their lateral offset throughout
a burst. For a regular weapon, an odd burst index mirrors the weapon's
lateral offset before adding the launch offset. Stock play adds the two
first, then mirrors the sum. `BurstPerTurret` uses the full burst
index to select the turret.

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
  reading `AlternateFLH5`, `AlternateFLH6` and up until a key sets nothing,
  and appends them all to `AlternateFLHs` on every read of the type. The
  GetFLH hook answers a negative index from that list, and zero past its end.
- `ReadTypeData @ 0x00679A10` reads a type again on every later rules pass
  with the type's own section.
- `Ext/Techno/Body.Internal.cpp` is `GetFLHAbsoluteCoords`: it applies the
  turret matrix only when `allowOnTurret && (pType->Turret || !isFoot)`, and
  applies the selected multi-turret offset before that transform.
- `InfantryClass::GetFLH @ 0x00523250` and `CargoClass::IndexOf @ 0x00473500`
  supply the stock open-topped port and cargo position.

## Where VERA20K owns it

- `rules/weapon_offsets.rs` — the retained nullable ART fields, Phobos' port
  list beside the stock five, the sparse extra-turret table and their getters.
- `rules/object_type/queries.rs` — the TechnoType queries, including
  `alternate_fire_flh()`, `alternate_fire_flh_five()`,
  `distinct_phobos_alternate_fire_flhs()`, `extra_turret_count()`,
  `extra_turret_offset()` and `burst_per_turret()`.
- `rules/native_processing/pass_techno.rs` — reads the unit multi-turret keys
  only for the Vehicle family.
- `rules/ruleset/general.rs` — the `[General]` defaults and reads.
- `rules/ruleset/config_hash.rs` — the global and per-type values in the
  Phobos rules digest, with an open-topped type's port list where it answers
  apart from the stock five and `AlternateFLH5`.
- `util/flh_transform.rs` — the three-axis turret-offset transform shared by
  stock X offsets and Phobos `CoordStruct` offsets.
- `sim/combat/fire_coord.rs` — the alternate-arm choice, hull-space facings,
  the Phobos ports, burst/turret selection, recursive open-topped carrier port
  and the focused regressions.
- `sim/snapshot/migration.rs` — converts an older save without Phobos' port
  list.
