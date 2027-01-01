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
(native `IsCloseEnoughToEnter`: XY distance and Z `< 208`) and `CanEnterNow`
admits it. Otherwise the passenger is sent to a nearby cell with `Move`, or
to the transport's cell for the no-queue unload path. Unloading ejects all
passengers in one dispatch while keeping the turret/keep count rules; the
first passenger is ejected before the water check, and on water the transport
plays its leave sound once, resets to the pick-exit state and retries. Hover,
the `LeaveTransportSound` one-per-unload rule, scatter on a blocked exit, the
`EnteredBy` event and the `VoiceEnter` selection when clicking a no-queue
absorber are also reproduced. When an existing priority link makes
`CanEnterNow` refuse the boarding, `SetDestination(nullptr, true)` clears the
link's destination before `NotifyUnlink` clears both radio contacts. The
`0x6F4C50` hook's `Destination == transport` condition is therefore normally
false and the link is not converted to `Move`; only when the destination
survives the null setter and the other hook conditions hold does it set the
transport's cell with `SetDestination(cell, false)` (mode 0, preserving
NavQueue) and queue `Move`. A `Grinding=yes` building still keeps the per-cell
no-queue entry path: when
an `Eaten` vehicle arrives and its `CAN_LOAD` admits it, it boards the vehicle
instead of grinding it; automatic `FindBioReactor` seeking skips that
candidate as Phobos does, see below. Boarding leaves the passenger's
destination untouched while it still has remaining planning nodes, matching
`DoEnterNow`. `DoEnterNow` runs in this order: boarding Limbo and OnBridge
cleanup first, then clearing the destination when no planning nodes remain and
clearing pending entry, then `AddPassenger`; Limbo therefore sends its BREAK
to the transport first. Clicking an Ares tunnel keeps the tunnel's stock
enter/action result; a Unit's click is not mistaken for Grind. The NoQueue
building cursor override replaces `Enter` with `Grind` (Repair) only when
`CAN_LOAD` answers `ROGER`; `NEGATORY` still returns `NoEnter`, and an absent
answer (for example `None` from a full absorber) leaves the base action, so
`CAN_LOAD` is not bypassed.

Phobos structure finding uses `0x4DFB28` (FindGrinder) and `0x4DFC39`
(FindBioReactor) to filter no-queue candidates: a `NoQueueUpToEnter` candidate
is skipped by FindGrinder when its type has `Passengers > 0` or is an Ares
tunnel, and by FindBioReactor when its type has `Grinding=yes` or is an Ares
tunnel. `CAN_LOAD` and the distance calculation still run for every candidate;
the filter only decides whether that candidate takes part in the final pick.

With Phobos enabled, ordinary unloading (without `NoQueueUpToUnload`) also uses
the `0x73DC1E`/`0x73DC9C` hooks: a successful ejection plays
`LeaveTransportSound` once, and if passengers remain on water the transport
returns to pick-exit with dispatch delay 1. On a failed ejection, whether or not
`NoQueueUpToUnload` is set, the passenger restored to the cargo head receives
native `Undiscover` and allied objects on the eight neighbouring cells are
scattered; the leave sound plays only when an earlier ejection in the dispatch
already succeeded.

Known residuals: `FrozenStill`, `SetSpeedPercentage(0)` and `ResetLocomotor`
have no VERA equivalent field, so the boarded passenger's persistent speed is
not zeroed; `AmphibiousEnter`/`AmphibiousUnload` are not ported and treated as
false, so `CanUnloadNow` is false on water and both unload branches take the
water path. After a successful fast board, VERA ends that object's post-move
tail for the tick so edge-sound, scatter, piggyback and weapon tails do not
run against a newly limboed entity; Phobos returns to the native Foot tail.
`[General] Phobos=no` or a disabled player Phobos setting keeps vanilla
behavior.

Native hooks: `0x4DA8A0` (fast enter), `0x6F4C50` (unlink destination),
`0x73DC1E`/`0x73DC9C` (unload loop, sound and scatter),
`0x51EE36`/`0x740375` (click action), `0x4DFB28`/`0x4DFC39` (structure
candidate filter), `0x4DFC83` (bio reactor seek), `0x44DCB1` (building unload
delay), `0x519776`/`0x739FA2` (per-cell enter), `0x73F63F` (cell occupancy)
and `0x6FFD4C` (enter voice).