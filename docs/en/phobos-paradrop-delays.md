---
layout: default
title: "Optional Phobos paradrop drop delays"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos paradrop drop delays

This Phobos feature runs in every build. A paradrop plane returns from every
Overfly visit after `5` frames, the interval at which `Mission_ParadropOverfly`
(`0x00415960`) comes back for its next drop. The keys below change that
interval globally or per `AircraftType`. A stock game, or `[General] Phobos=no`,
keeps five frames on both returns.

In `rulesmd.ini`:

```ini
[General]
ParadropDelay=5                   ; frames between drops
ParadropEndDelay=5                ; frames after the drop that empties the cargo

[PDPLANE]                         ; any AircraftType
ParadropDelay=                    ; integer or none; absent inherits [General]
ParadropEndDelay=                 ; integer or none; absent inherits [General]
```

Both global keys are Phobos inputs: either one turns Phobos on for that game,
like a `[General] Phobos=yes`; the type keys do too. The globals are
`Valueable<int>`: an absent, empty or unparseable value keeps `5`. The type
fields are `Nullable<int>`: `<default>`, `none` or `<none>` clear the override
and inherit the global, while an unparseable value leaves the previous value.
The type keys are read only from `[AircraftType]` sections; the same spelling
on a ground or Infantry type is ignored and does not turn Phobos on.

The Phobos hook replaces the `MOV EAX,5` at `0x00415A00`, the return of the
Overfly visit that just ran `Drop_Payload` (`0x004159FB`). It reads
`Passengers.NumPassengers` after the drop: with passengers left it answers the
type's or the global `ParadropDelay=`; with none left, `ParadropEndDelay=`, and
`INT32_MAX` when that value is negative. The other two returns of the handler
(`0x004159BE`, the visit past the radius, and `0x00415A39`, the give-up) keep
their five frames, so a delay only ever follows a drop.

A negative `ParadropEndDelay=` therefore stops the mission from coming back
altogether: the plane keeps its Overfly mission, its latched heading and its
Target, and flies straight on. Phobos also lets `FlyLocomotionClass`'s edge
check (`0x004CD510`) take such a plane: outside the playfield it treats
`CurrentMission == Retreat` as the case that ejects the remaining passengers
and UnInits the aircraft, and a second hook at `0x004CD54C` extends that
condition to a plane on Overfly with an empty cargo and a negative end delay.
The plane thus leaves the map at the point where its straight line crosses the
edge, instead of coming round again or waiting for the map's edge rules.

VERA answers the drop visit while `RuleSet::phobos()` is on, from `overfly`
through `drop_delay_frames`; with Phobos off the visit keeps its five frames.
The removal is one arm of `remove_aircraft_off_map`
(`paradrop_flies_off_map`), because the `AircraftClass::AI` predicate
(`0x0041B890`) still refuses both paradrop missions and Phobos left it alone.
The straight run itself needs no new movement code: every Overfly visit sets the
plane's aircraft action latch, and `FlyRuntime::write_target_speed` never slows
a latched aircraft for its destination, so a mission that never comes back keeps
flying at full speed and the arm above removes it.

A drop's spacing decides when units land, so the globals and every authored
type override enter `RuleSet::simulation_config_hash` under
`phobos-paradrop-delay-v1`. Default values add no tag.

## Compatibility notes

VERA applies that removal at the `AircraftClass::AI` step, after the object's
mission dispatch, where native's locomotion edge check runs earlier in the
same visit. The aircraft is removed on its first AI visit outside the playfield
either way, so no frame of flight is visibly different.

The native edge check also ejects what the aircraft still carries before
UnInit; Phobos' condition requires an empty cargo, so that branch cannot reach
this case and VERA does not model it here.

This feature does not load Phobos DLLs or establish complete mod compatibility.
