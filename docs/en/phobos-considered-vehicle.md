---
layout: default
title: "Treat a BuildingType as a vehicle"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Treat a BuildingType as a vehicle

In vanilla, the `BuildingTypeClass` virtual at vtable `+0x80` (resolved
through `0x00457620` to `BuildingTypeClass__Is1x1WithUndeploy @ 0x00465D40`,
YRpp `IsVehicle`, VERA's `is_1x1_with_undeploy`) returns true only for a type
that has `UndeploysInto` and a 1x1 foundation. Phobos lets a BuildingType
choose the answer directly.

```ini
[BuildingType]                 ; rulesmd.ini, or the map's type data
ConsideredVehicle=yes          ; yes/no, omit for vanilla
```

| Key | Default | Effect |
| --- | --- | --- |
| `[BuildingType] ConsideredVehicle` | unset (vanilla) | Answer used by the native `IsVehicle` virtual |

`ConsideredVehicle=yes` makes a non-1x1 type count as a vehicle; it also
applies without `UndeploysInto`. `ConsideredVehicle=no` makes a stock 1x1
`UndeploysInto` type stop counting as one. The key is read only from
`[BuildingType]`; a same-named key on a VehicleType is ignored and does not
enable Phobos. `[General] Phobos=no` keeps the vanilla answer.

This answer feeds every native `IsVehicle` use: base-under-attack pings,
band selection, unit counts and target classification. Phobos also clears
`BuildingClass::ChangeOwner`'s announce argument when the virtual holds
(`BuildingClass_SetOwningHouse_Wrapper`, vtable `0x7E4290`), so a capture of a
considered vehicle publishes no radar request and no capture EVA event.

At `0x00465D40`, Phobos hooks `BuildingTypeClass_IsVehicle` for six bytes and
returns the extension's authored value before the stock `UndeploysInto`
(`+0x408`) and foundation checks. VERA's `is_1x1_with_undeploy` is the single
owner of that answer; `ConsideredVehicle` is read only for
`ObjectCategory::Building` with the Phobos switch.

## A Building that changes owner

The same wrapper fixes three things about a captured Building. None has a key:
they play whenever Phobos is on.

- A `Powered=yes` Building keeps its animations moving. The original pauses them
  while it hands the Building over and resumes them only when its power goes off
  and on again, so a captured radar dish or Psychic Sensor stands still. Phobos
  closes the owner change with `0x004549B0`, which starts them if the new owner
  has power for the Building and stops them if not. A `PoweredSpecial=yes`
  Building runs it too.
- The same call makes a captured Robot Control Center (`PowersUnit=`) count for
  its new owner at once, if that owner has power for it. The new owner's Robot
  Tanks that had shut down start again, and EVA announces it. The original counts
  the center only when its power goes off and on again.
- A Building captured while it is going up plays its build-up to the end. The
  original opens it at once. Phobos leaves out the opening call at `0x00448CEF`
  and drops the mission and body mode the owner change queued (`0x0044939F`).

VERA20K keeps them in `sim/world/sim_house_ownership.rs`.
