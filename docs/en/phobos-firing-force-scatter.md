---
layout: default
title: "Optional Phobos aircraft FiringForceScatter"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos aircraft FiringForceScatter

After an aircraft fires its initial burst, it forces eligible ground units on
the target cell to scatter. Follow-up and strafing shots do the same.
Phobos lets you turn this off for individual aircraft types or for all aircraft.
The default keeps the original behaviour.

```ini
[General]                              ; rulesmd.ini
AircraftFiringForceScatter=yes         ; default for aircraft that set no key

[AircraftType]                         ; rulesmd.ini, or the map's own type data
FiringForceScatter=no                  ; this aircraft no longer scatters the cell
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] AircraftFiringForceScatter` | `yes` | default for every AircraftType whose own key is absent |
| `[AircraftType] FiringForceScatter` | the `[General]` value | `no` skips the forced cell scatter after this aircraft's attack shots |

An AircraftType's own value wins over the global; an absent key inherits the
global. The key is read only from `[AircraftType]`; the same spelling on a
ground type is ignored and does not turn Phobos on. `[General] Phobos=no` keeps
retail behaviour even when both keys ask for `no`.

The attack mission calls `CellClass::Scatter_Objects @ 0x00481670` on the
struck cell after the state-4 burst, after the state-5 follow-up shot, and
after every shot of the strafe and last-bomb states, always with the aircraft's
`Location` as the source and force set. Phobos patches six sites around those calls (`0x0041847E`, `0x004186DD`,
`0x0041882C`, `0x0041893B`, `0x00418A4A`, `0x00418B46`) with
`AircraftClass_MissionAttack_ScatterCell1/2`; they return past the calls when
`AircraftTypeExt::FiringForceScatter.Get(RulesExt::Global()->
AircraftFiringForceScatter)` is false. VERA reads the same type-then-global
chain in `rules::phobos_firing_force_scatter`, and the strike visit in
`combat::aircraft_release` leaves the cell alone when the answer is false.

This switch gates only the scatter that an aircraft attack forces on its target
cell. Scatter from damage, placement, building sell or other sources is
unchanged, and the attack itself still fires, spends ammo and advances through
the same mission states.

## Which units of the cell scatter

An aircraft's strike, an infantryman's slow shot (such as a grenade) and a
crushing vehicle about to enter ask a cell to scatter without insisting. In
the original one elite unit in the cell then moves everyone in it. With Phobos
on, each unit answers for itself (`CellClass_ScatterContent_Scatter`, hook
`0x00481778`): one with the `SCATTER` ability at its rank moves, a human
player's other units move only with `[CombatDamage] PlayerScatter=yes`, and a
computer's only when its IQ reaches `[IQ] Scatter=`. An elite unit without
`SCATTER` stays too. Calls that do insist, such as clearing a factory exit,
still move every unit.
