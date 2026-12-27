---
layout: default
title: "No-queue enter and unload"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# No-queue enter and unload

Phobos lets infantry and vehicles board a passenger transport or enter/leave
an absorber building without waiting in the stock entry/exit queue. This
applies only to the `Passenger` system, not to `Occupier` garrisons, and Ares
tunnels keep their stock behavior.

```ini
[General]
NoQueueUpToEnter=true          ; boolean, default false
NoQueueUpToUnload=true         ; boolean, default false
NoQueueUpToEnter.Buildings=    ; boolean, default to NoQueueUpToEnter
NoQueueUpToUnload.Buildings=   ; boolean, default to NoQueueUpToUnload
NoQueueUpToEnter.BoardDistance=384 ; integer, default 384

[VehicleTypes]
NoQueueUpToEnter=              ; boolean, default to [General].NoQueueUpToEnter
NoQueueUpToUnload=             ; boolean, default to [General].NoQueueUpToUnload

[BuildingTypes]
NoQueueUpToEnter=              ; boolean, default to [General].NoQueueUpToEnter.Buildings
NoQueueUpToUnload=             ; boolean, default to [General].NoQueueUpToUnload.Buildings
NoQueueUpToEnter.BoardDistance= ; integer, default to [General].NoQueueUpToEnter.BoardDistance
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] NoQueueUpToEnter` | `false` | Enables no-queue boarding globally |
| `[General] NoQueueUpToUnload` | `false` | Enables no-queue unloading globally |
| `[General] NoQueueUpToEnter.Buildings` | inherits `NoQueueUpToEnter` | Global building switch |
| `[General] NoQueueUpToUnload.Buildings` | inherits `NoQueueUpToUnload` | Global building switch |
| `[General] NoQueueUpToEnter.BoardDistance` | `384` | Maximum XY distance (leptons) for immediate boarding |
| `[VehicleTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | inherits `[General]` | Per-vehicle override |
| `[BuildingTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | inherits `[General].*.Buildings` | Per-building override |
| `[BuildingTypes] NoQueueUpToEnter.BoardDistance` | inherits `[General]` | Per-building boarding distance |

When enabled, a passenger already in `Enter` with a transport or building as
its destination boards on the same tick when it is within `BoardDistance`
(native `IsCloseEnoughToEnter`: XY distance and Z `< 104`) and `CanEnterNow`
admits it. Otherwise the passenger is sent to a nearby cell with `Move`, or
to the transport's cell for the no-queue unload path. Unloading ejects all
passengers in one dispatch while keeping the turret/keep count rules; the
first passenger is ejected before the water check, and on water the transport
plays its leave sound once, resets to the pick-exit state and retries. Hover,
the `LeaveTransportSound` one-per-unload rule, scatter on a blocked exit, the
`EnteredBy` event and the `VoiceEnter` selection when clicking a no-queue
absorber are also reproduced. When an existing priority link makes
`CanEnterNow` refuse the boarding, the link's destination and both radio
contacts are cleared and, under the `0x6F4C50` conditions, the former link is
sent with `Move` to the transport's cell. A `Grinding=yes` absorber is not
excluded from no-queue entry: when its `CAN_LOAD` admits an `Eaten` vehicle,
it boards the vehicle instead of grinding it. Boarding leaves the passenger's
destination untouched while it still has remaining planning nodes, matching
`DoEnterNow`.

Known residuals: `FrozenStill`, `SetSpeedPercentage(0)` and `ResetLocomotor`
have no VERA equivalent field, so the boarded passenger's persistent speed is
not zeroed; `AmphibiousEnter`/`AmphibiousUnload` are not ported and treated as
false. After a successful fast board, VERA ends that object's post-move tail
for the tick so edge-sound, scatter, piggyback and weapon tails do not run
against a newly limboed entity; Phobos returns to the native Foot tail.
`[General] Phobos=no` or a disabled player Phobos setting keeps vanilla
behavior.

Native hooks: `0x4DA8A0` (fast enter), `0x6F4C50` (unlink destination),
`0x73DC1E`/`0x73DC9C` (unload loop and scatter), `0x51EE36`/`0x740375`
(click action), `0x4DFC83` (bio reactor seek), `0x44DCB1` (building unload
delay), `0x519776`/`0x739FA2` (per-cell enter), `0x73F63F` (cell occupancy)
and `0x6FFD4C` (enter voice).