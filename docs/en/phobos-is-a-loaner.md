---
layout: default
title: "Customize whether an aircraft is a cargo plane"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Customize whether an aircraft is a cargo plane

In vanilla, `AircraftClass` decides `IsALoaner` (`TechnoClass +0x3D4`, VERA's
`MissionOnly`) while the aircraft enters the map (`UnLimbo`). The flag is set
when the aircraft is not selectable, cannot land, or its current primary weapon
has `Camera=yes`; otherwise it stays clear.

Phobos lets an AircraftType choose the flag directly. Leaving the key unset
keeps the vanilla decision.

```ini
[AircraftType]                 ; rulesmd.ini, or the map's type data
IsALoaner=yes                  ; yes/no, omit for vanilla
```

| Key | Default | Effect |
| --- | --- | --- |
| `[AircraftType] IsALoaner` | unset (vanilla) | Value written to the aircraft's `IsALoaner` flag on UnLimbo |

`IsALoaner=yes` sets the flag even for a selectable, landable aircraft without
a Camera weapon. `IsALoaner=no` clears it even when the vanilla conditions
would set it. The key is read only from `[AircraftType]`; a same-named key on a
ground type is ignored and does not enable Phobos. `[General] Phobos=no` keeps
the vanilla behavior.

At `0x4143A8`, `AircraftClass::UnLimbo` reads `Selectable` at `Type +0x230`,
`Landable` at `Type +0xE0A`, and checks GetWeapon(0) / the weapon's
`Camera` byte at `+0x147`. The `0x4143EB` arm writes
`byte ptr [esi + 0x3D4] = 1`; the `0x4143F2` arm skips that write. Phobos'
`AircraftClass_UnLimbo_CargoPlane` hook writes the authored value and jumps to
`0x4143F2`, so the rest of UnLimbo still runs. VERA's
`GameEntity::retain_aircraft_unlimbo_control` owns the same decision, and
`MissionOnly::set` lets the explicit `no` answer survive.
