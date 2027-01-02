---
layout: default
title: "Optional Phobos grinder extras"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos grinder extras

These BuildingType keys extend a `Grinding=yes` grinder: they widen or narrow
admission, replace the sound, and let the grinder fire a weapon at itself from
the refunds it accumulates. They are read from `rules.ini`:

```ini
[GRINDER]                            ; rules.ini, BuildingType
Grinding.AllowAllies=false           ; boolean
Grinding.AllowOwner=true             ; boolean
Grinding.AllowTypes=CIV,E1           ; type list
Grinding.DisallowTypes=TANK          ; type list
Grinding.PlayDieSound=true           ; boolean
Grinding.Sound=GrinderSound          ; sound name
Grinding.Weapon=GrinderWeapon        ; weapon name
Grinding.Weapon.RequiredCredits=0    ; integer
```

## Admission

`Grinding.AllowOwner` decides whether a unit of the same house may enter,
default true. `Grinding.AllowAllies` decides whether an allied unit may enter,
default false; in `CanGrindTechno` itself enemy units pass neither ownership
switch, while a unit's click still keeps the stock hostile-relation gate.
`Grinding.AllowTypes` admits only the listed types once it is non-empty, and
`Grinding.DisallowTypes` refuses the listed types. Both lists match the unit
type name case-insensitively and cover infantry and vehicles.

The order follows Phobos `BuildingExt::CanGrindTechno`
(`Ext/Building/Body.cpp:228..262`): the victim must be Infantry or Unit, the
building must carry `Grinding=yes`, `InfantryAbsorb`/`UnitAbsorb` must admit its
category, then ownership, the ally switch and both type lists decide. Automatic
grinder seeking, a unit's click on the grinder and an engineer's target action
all use this one decision; a refused target no longer leaves the grinder as the
unit's destination.

## Sound

`Grinding.PlayDieSound=false` skips both death sounds of the victim, `VoiceDie`
and `DieSound`, not just one of them. `Grinding.Sound` plays the named sound at
the victim's coordinates and replaces the stock
`[AudioVisual] EnterGrinderSound`; when it is unset, or names a sound the
registry does not know, the previously bound or stock sound continues.

## Weapon

`Grinding.Weapon` names a weapon that the grinder fires at its own position
when accumulated refunds reach the gate, as Phobos `DoGrindingExtras`
(`Ext/Building/Body.cpp:264..290`) does. `Grinding.Weapon.RequiredCredits` is
the refund total needed before firing, default 0. Refunds accumulate across
victims and reset when the weapon fires. The interval is the weapon's `ROF`,
counted from frame 0 for the first shot and from the last shot afterwards; the
first shot needs both the ROF interval and the credit gate. A weapon with no
`Warhead` produces no damage.

The behavior sits at the Phobos hooks: `0x5198B3` and `0x73A1C3` for the
post-grind extras, and `0x519790` and `0x739FBC` around the sound replacement.
The stock `EnterGrinderSound` is skipped after a custom sound plays.

## Refund display removed in Build #36

Phobos Build #36 removed `Grinding.DisplayRefund`,
`Grinding.DisplayRefund.Houses` and `Grinding.DisplayRefund.Offset`. VERA20K
does not read those three keys and does not draw floating refund text; the
eight keys above are the complete current `Grinding.*` surface.

## Where VERA20K owns it

- `rules/object_type.rs`, `rules/object_type/reader.rs` — the eight per-type
  fields and their `phobos_read` reads.
- `rules/phobos_switch.rs` — the keys join the Phobos key list, so one authored
  key turns Phobos on.
- `rules/ruleset/config_hash.rs` — non-default values enter the
  `phobos-grinding-extras-v1` digest.
- `sim/building_entry.rs` — `can_grind_techno`, refund accumulation,
  `grinding_extras` and the self-fired weapon.
- `sim/world/world_orders.rs`, `sim/mission/eaten.rs` — click admission and the
  destination cleanup after a refusal.

## Compatibility notes

- A building's firing state (last fired frame and accumulated refunds) is saved
  with the building; an older save without it starts both at 0.
- The refund that gates the weapon is the grinder owner's actual balance
  increase, including Ares hijacker refunds. If it does not reach
  `RequiredCredits`, the weapon waits and the accumulated value is kept.
