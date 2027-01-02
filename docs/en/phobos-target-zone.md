# Optional Phobos target zone scan

This key decides whether a unit looking for something to attack may pick a
target it cannot drive to: across water, up a cliff or in a closed-off pocket.
It works in every build: the key in the rules, mode or map turns Phobos on for
the game ([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[SOMETECHNO]             ; TechnoType
TargetZoneScanType=same  ; same, any or inrange
```

A hunting unit, a team member whose script attacks a kind of target
(script actions 0 and 57), or a team member running one of Phobos' own attack
actions (10000–10017) looks over every object on the map and skips those
outside its own movement zone, the area its `MovementZone` lets it reach from
where it stands.

- `same` (the default): it skips them, as in the original.
- `any`: it may pick them.
- `inrange`: it may pick one when the weapon it would use against it reaches
  it from the passable cell nearest it, found as for a unit of its
  `SpeedType` and `MovementZone`.

Aircraft and buildings have no movement zone and are never limited, and the
ring scans of guarding units are not changed. Once Phobos plays, `same` looks
a building target's zone up at its top-left cell rather than its centre, as
Phobos does.

Source: `TechnoTypeExt` reads the key (`src/Ext/TechnoType/Body.cpp`), and
`TechnoExt::AllowedTargetByZone` (`src/Ext/Techno/Body.cpp`) makes the test
from the hooks `TechnoClass_GreatestThreat_MapZoneSetContext` (0x6F9C67) and
`TechnoClass_EvaluateObject_MapZone` (0x6F7E47) in
`src/Ext/Techno/Hooks.TargetEvaluation.cpp`, which replace the original's
test at 0x6F7E47..0x6F7EA1 in `TechnoClass::Evaluate_Candidate`.

## Phobos attack actions

Actions 10000–10017 are Phobos' own attack missions. Their action argument is
`EvaluateObjectWithMask`'s target type 1–37, not the stock `Greatest_Threat`
mask. The scan therefore walks `TechnoClass::Array` directly instead of using
the stock radius, class bits and ring walk:

- `10000`–`10004` pick the closest target; `10005`–`10009` the farthest.
- `10010`–`10013` pick the closest threat; `10014`–`10017` the farthest.
  They use Phobos' threat value: `ThreatPosed`, a positive
  `SpecialThreatValue` times `TargetSpecialThreatCoefficientDefault`, the
  target house's `EnemyHouseThreatBonus`, damage, and distance attenuation.
  The value keeps Phobos' C++ `double` arithmetic and is compared as `f64`;
  a native integer score converts exactly, so the shared scan keeps Phobos'
  fractional differences.
- The `…Type…` actions read the action argument as an `[AITargetTypes]` key.
  The `RandomAttackType…` actions draw one entry from that list and save it as
  Phobos' `IdxSelectedObjectFromAIList` on the team, so a later random action
  reuses it; a plain `…Type…` action clears it. Phobos'
  `EvaluateObjectWithMask` ignores the drawn index while checking candidates,
  so every entry in the list remains eligible. A random action whose list has
  no live, available enemy steps at once; a plain list action with a missing
  or empty list leaves the line in place.
- Target types 1–37 (`Ext/Script/Mission.Attack.cpp`,
  `EvaluateObjectWithMask`; all require a non-neutral owner unless noted):
  1 Anything; 2 non-vehicle structures; 3 ore miners or resource gatherers;
  4 infantry; 5 vehicles, aircraft and vehicle-like buildings; 6 factories;
  7 base defenses; 8 house threats (the target's current target is the
  leader, or it is within four times its own current/secondary weapon ranges
  or twice the leader's `GuardRange`); 9 positive-power buildings; 10 occupied buildings
  (neutral allowed); 11 `Capturable=yes` and `NeedsEngineer=yes` buildings
  (neutral allowed); 12 refineries/resource buildings and non-harvester
  resource vehicles; 13 mind-controlling weapons; 14 aircraft, jumpjets or
  airborne objects; 15 naval or water-borne objects; 16 disruptors; 17
  non-naval ground vehicles, vehicle-like buildings or landed aircraft; 18
  economy units and buildings; 19 infantry factories; 20 non-naval vehicle
  factories; 21 aircraft factories/helipads; 22 radar or spy-sat buildings;
  23 `[AI] BuildTech=` buildings; 24 naval unit factories; 25 super-weapon
  buildings; 26 construction yards or `BaseUnit=` vehicles; 27 neutrals
  (neutral required); 28 cloak/gap generators; 29 radar jammers; 30
  inhibitors; 31 non-building naval or water-borne objects; 32 non-buildings
  or vehicle-like/resource buildings; 33 capturable buildings (neutral
  allowed) or bridge repair huts on a destroyed linked bridge; 34 objects
  inside the leader's effective guard range (`GetGuardRange(1)`: on Area
  Guard, `AreaGuardRange` replaces `GuardRange`; the range is then doubled
  and capped by `MaxGuardRange`); 35 any unit factory; 36 non-defensive,
  non-vehicle buildings; 37 bridge repair huts on a destroyed linked bridge
  (`MapClass::IsLinkedBridgeDestroyed(GetMapCoords())`).
- When scanning naval targets, a fully cloaked `Naval=yes`, `Underwater=yes`
  submarine is skipped by a leader with `NavalTargeting=0`
  (`Underwater_Never`) or `6` (`Naval_None`); other values keep it.
- Action `12000` (`WaitIfNoTarget`) only stores its argument in the next
  attack or move action's `WaitNoTargetAttempts`. Phobos' `WaitNoTargetTimer`
  is never started, and `Completed()` is false for that state, so neither
  branch that would start a 30-frame wait runs: the action never actually
  pauses. VERA reproduces this Phobos behavior. A failed scan still drops the
  saved random pick.
- Action `14004` (`ForceGlobalOnlyTargetHouseEnemy`) accepts `-1..2` and
  resets other values to `-1`, then writes the leader house: `-1` clears, `0`
  disables, `1` enables, and `2` draws 0/1 from the Scenario RNG. That house
  value overrides the team-level `OnlyTargetHouseEnemy=` for every Phobos
  attack and move action.
- Actions `10050–10061` use `Mission_Move`'s own `FindBestObject`: nearest or
  farthest by `DistanceFrom` only, without zone, legal-target, immunity,
  weapon, mind-control or teleport checks. A list argument indexes
  `[AITargetTypes]`; a random pick persists into the next call. The plain
  variants take non-allies and the `PickAllies` variants take allies.
  `OnlyTargetHouseEnemy=` and the house-wide override still filter by the
  leader house and the first member's enemy index.
- When `Mission_Move` selects a new target it writes the team focus and gives
  every available member a cleared target and destination,
  `ForceMission(Guard)`, `QueueMission(Move)`, then a destination from
  `PassengerKickOutLocation` around the target, falling back to the target's
  cell when no nearby cell exists; if all ten widening attempts stay occupied,
  the last candidate is kept, as in the native routine. An underwater member
  with `LandTargeting=Land_Not_OK` on land goes to an immediately started
  `Area_Guard` (`QueueMission(Area_Guard, true)`); a landed aircraft with ammo
  queues `Move` again. With
  no target the action completes at once (the `12000` wait never starts in
  this implementation). An existing focus is judged by
  `MoveMissionEndStatus`: mode `2` needs every available member inside
  `CloseEnough`, mode `1` any member, and mode `0` any initiated member.
  Aircraft outside with ammo keep moving; aircraft inside without ammo enter
  idle.
- Action `12001` (`ModifyTargetDistance`) stores a positive argument as cells
  in the team's `CloseEnough`, and a non-positive one restores
  `[General] CloseEnough=` / 256. The value is a one-time arrival radius and
  resets after a completed check. `12002` (`SetMoveMissionEndMode`) accepts
  only `0..=2`; other arguments keep the old mode.
- No leader, any live (`IsAlive`, health > 0), on-map, non-sinking
  airport-bound landed aircraft below its type's `Ammo=`, or a team whose live
  members are all unarmed and not in agent/engineer mode clears the retry
  count and the random pick and steps without coordinating an attack.
- A retained focus is rechecked on every visit: it must be alive, selectable
  by the leader's current weapon, not friendly (unless mind-controlled), and
  neither immune nor illegal. A failed check clears it and selects again.
- An underwater member with `LandTargeting=Land_Not_OK` and a land target
  switches to `Area_Guard`; a landed aircraft with ammo gets an attack
  destination; spies enter, C4 infantry sabotage and engineers capture.
- `OnlyTargetHouseEnemy=` uses the leader house's current `EnemyHouseIndex`;
  with no enemy house the filter is off. `Repeat…` keeps attacking until the
  target dies or a team condition ends the action; `Single…` finishes after
  one target. A team member's kill of the focus sets
  `LastKillWasTeamTarget`: a non-repeat action ends, a repeat action selects
  again.

```ini
[AITargetTypes]
0=HTNK,MTNK
```

## Where VERA20K owns it

- `rules/object_type.rs` — the per-type read (`TargetZoneScanType`).
- `rules/ruleset/loading.rs` — the `[AITargetTypes]` lists.
- `rules/phobos_switch.rs` — whether Phobos plays (`RuleSet::phobos`).
- `sim/combat/greatest_threat.rs` — target types 1–37
  (`phobos_target_matches`), the direct object walk
  (`phobos_greatest_threat`), the bridge query
  (`phobos_linked_bridge_destroyed`), the zone test (`zone_admits`) and the
  keep order.
- `sim/bridge_state/repair_query.rs` — the complete
  `MapClass::IsLinkedBridgeDestroyed` (`0x00587410`) query.
- `sim/team_script_vm/actions/phobos_attack.rs` — the action table, list
  selection, team preconditions, focus recheck, target assignment, member
  branches, 12000 and 14004.
- `sim/team_script_vm/actions/phobos_move.rs` — `Mission_Move`, its
  `FindBestObject`, `MoveMissionEndStatus`, `PassengerKickOutLocation`, 12001
  and 12002.
- `sim/team_script_vm/coordinate_move.rs` — `team_phobos_attack_mission` and
  `team_phobos_move_mission` apply the house-wide override to attack and move
  missions.
- `sim/world/techno_ai/target_scan.rs` — carries the live bridge records into
  the direct Phobos attack scan used by 33/37.
- `sim/team_script_vm/mod.rs` — the team-level `CloseEnough` and
  `MoveMissionEndMode` state and its world hash.
- `sim/teams/orders.rs` — `team_member_set_destination_keeping_queue`
  for `SetDestination(cell, true)`, which keeps the `Move` queued just before
  it.
- `sim/house_state.rs` — the `ForceOnlyTargetHouseEnemy` mode and result.

## Safe divergence

- With `inrange`, a weapon slot that holds no weapon (a type without one)
  makes Phobos dereference the missing `WeaponType` while reading `Range` and
  fault there. VERA models the missing weapon as zero range: a non-coincident
  target is refused and the scan continues. A negative `SelectWeapon` index is
  refused separately, as Phobos does before the dereference.

## Residuals

- Native `TeamExt::TeamLeader` keeps the selected leader until it becomes
  unavailable and only then runs `FindTheTeamLeader`; VERA's move action still
  recomputes it through the existing `team_leader()` on every visit. The usual
  path selects the same member; only the frame where the leader becomes
  unavailable can differ.
- `PassengerKickOutLocation`'s cell choice combines the existing
  `nearby_passable_cell` and `mover_can_enter` as an approximation of
  `MapClass::NearByLocation` plus `TechnoClass::IsCellOccupied`. Where the
  native occupancy, building footprint or overlay refusal boundary differs
  from that combination, the chosen cell can differ; the fallback to the
  target cell when no nearby cell exists is the same.

The Phobos availability checks reject an object that is in the `Absorbed`
state or sinking, matching `ScriptExt::IsUnitAvailable(..., true)` for the
focus, member and random-list scans.
