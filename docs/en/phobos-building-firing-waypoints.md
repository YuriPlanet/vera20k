---
layout: default
title: "Building burst, waypoints and cloning power"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Building burst, waypoints and cloning power

VERA20K ports three Phobos building controls: a burst's later shots can skip
the delayed-fire charge, buildings can enter planning mode, and a cloning
source can keep cloning while low on power. Every build contains the code.
`BuildingWaypoints`, `Cloning.Powered` and the `IsAnimDelayedBurst` ART key
are all Phobos inputs; any one of them alone switches Phobos on, while
`[General] Phobos=no` keeps all three off.

## Burst shots without a charge

`IsAnimDelayedFire=` holds a building's shot behind its `SpecialAnim`.
`IsAnimDelayedBurst=` decides whether that charge also plays on every shot of
a multi-shot burst, not only the first.

```ini
[BuildingType]                  ; artmd.ini
IsAnimDelayedFire=yes
DelayedFireDelay=15
IsAnimDelayedBurst=true         ; boolean, default true
```

`true` is the original behaviour: every burst shot charges. With `false`, the
first shot (`CurrentBurstIndex == 0`) still charges, and every later shot fires
immediately after the burst index advances. The key does nothing without
`IsAnimDelayedFire=yes`. A Prism tower's forwarding beam is a separate hard-coded
delay and never passes through this branch, so it is unaffected. Phobos scans
the fixed ART file when it builds the switch, so this key alone turns Phobos on;
with `[General] Phobos=no` the parsed value stays in the ART registry but stock
charge behaviour remains.

Phobos hooks `BuildingClass::Mission_Attack_AnimDelayedFire` at `0x0044B630`;
for `CurrentBurstIndex != 0` and the flag off it jumps to `FireAt`
(`0x0044B6C4`) instead of the vanilla arm. VERA reads the native burst index
from the building's `weapon_burst` and queues `CallFollowUp::BuildingFireAt`
directly in `sim/world/techno_ai/building_missions.rs`; the first shot and the
`true` default take the existing `arm_delayed_fire` path.

## Building waypoints

```ini
[General]                       ; rulesmd.ini
BuildingWaypoints=false         ; boolean, default false
```

The stock building type's `CanUseWaypoint` returns false. With this key on,
buildings may be selected in planning mode and keep ordinary Attack nodes.
Only an Attack order is dispatched, matching Phobos's Display click hook at
`0x4AE95E`: a planned Move, Area Guard or other non-attack order is refused
rather than queued for a building that cannot execute it. `0x4AE95E` skips the
rest of the click handler for every non-attack action while planning is active.

VERA gates `planning_selection_refusal` on the Phobos switch and
`rules.general.building_waypoints`, passes the same value to
`ObjectType::can_use_waypoint`, and rejects a non-`MegaMissionOrder::Attack`
record for a Structure in `planning_append`. The key is read through
`phobos_read`, so it alone enables the Phobos switch.

## Cloning while low on power

```ini
[BuildingType]                  ; rulesmd.ini
Cloning=yes
Cloning.Powered=true            ; boolean, default true
```

Ares 2.0 made a `Cloning=yes` source check `IsPowerOnline`; the original game
kept cloning during a brownout. `Cloning.Powered=false` restores that original
behaviour. It only removes the power/operational gate: the source must still be
alive, have positive health, be out of limbo and not be warped out. `true` keeps
the Ares gate. In a game without Ares the stock cloning loop never checked
power, so the key has no visible effect there.

Phobos reads the key on `BuildingTypeExt` and consumes it in
`BuildingExt::KickOutClone`. VERA reads `Cloning.Powered` on an
`ObjectCategory::Building` through `phobos_read` and applies it in
`kick_out_ares_clones`: with the flag off, only the alive/positive-health/
limbo/warp checks remain; with it on, `building_operational_state` must also be
true.

## Where VERA20K owns it

- `rules/art_data.rs` owns `is_anim_delayed_burst`, default `true`.
- `rules/object_type.rs` owns `cloning_powered`, default `true`; its reader
  only reads the key on a BuildingType.
- `rules/ruleset/general.rs` owns `building_waypoints`, default `false`.
- `rules/ruleset/config_hash.rs` names each non-default choice in the
  multiplayer rules digest; stock data adds no tag.
