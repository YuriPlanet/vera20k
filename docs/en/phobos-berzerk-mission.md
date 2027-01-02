# Berserk mission

`[CombatDamage] BerzerkMission=` selects the mission a target is ordered to
after a Psychedelic hit makes it berserk. Default `Hunt`.

```ini
[CombatDamage]
BerzerkMission=Area Guard
```

Phobos reads it as `Valueable<Mission>` (`Ext/Rules/Body.cpp:615`,
`Ext/Rules/Body.h:513,1010`, constructor `Hunt`) through the
`[MissionControl]` name table: blank or unknown names keep the previous value.

## Native evidence

The stock block queues Hunt at `0x701DAE` (`push 0; push 0xF; call
vt+0x1E8`). Phobos replaces those six bytes (`Ext/Techno/Hooks.ReceiveDamage.cpp:543-553`,
returns `0x701DBA`) with `SetDestination(NULL, false)` — vt+0x480 mode 0, which
clears NavCom and keeps NavQueue — followed by
`QueueMission(BerzerkMission, false)`. `MissionClass::Queue_Mission @ 0x005B35E0`
stores the queue entry and returns without commencing it when
`commence_now=0`, as VERA's deferred queue does. The target itself is cleared
by the preceding `vt+0x3C8(0)` at `0x701DA0`, which stock and Phobos both run.

## Where VERA20K owns it

- `rules::phobos_globals::PhobosGlobals::berzerk_mission`.
- `sim::combat::world_receiver` commits the berserk postlude: clears the
  target, calls `Simulation::assign_destination_keeping_queue` with `None`
  (Phobos only) and queues the configured mission (Hunt when Phobos is off).
- Digest part `phobos-berzerk-mission-v1` folds a non-default mission while
  Phobos plays.
- Tests live in `sim::combat::combat_tests::damage_response_tests`.
