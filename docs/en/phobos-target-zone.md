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
  allowed); 34 objects inside the leader's `GuardRange`; 35 any unit factory;
  36 non-defensive, non-vehicle buildings; 37 bridge repair huts (neutral
  allowed).
- When scanning naval targets, a fully cloaked `Naval=yes`, `Underwater=yes`
  submarine is skipped by a leader with `NavalTargeting=0`
  (`Underwater_Never`) or `6` (`Naval_None`); other values keep it.
- Action `12000` (`WaitIfNoTarget`) sets the next attack action's retry count:
  a positive argument waits that many times, a non-positive one waits without
  limit. A failed scan drops the saved random pick; with retries left the
  action starts a 30-frame timer and stays on the line. A scan that finds a
  target drops the waits.
- No leader, any airport-bound landed aircraft below its type's `Ammo=`, or a
  team whose live members are all unarmed and not in agent/engineer mode clears
  the waits and the random pick and steps without coordinating an attack.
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
  (`phobos_greatest_threat`), the zone test (`zone_admits`) and the keep order.
- `sim/team_script_vm/actions/phobos_attack.rs` — the action table, list
  selection, team preconditions, focus recheck, target assignment, member
  branches and repeat handling.

## Safe divergence

- With `inrange`, a weapon slot that holds no weapon (a type without one)
  makes Phobos dereference the missing `WeaponType` while reading `Range` and
  fault there. VERA models the missing weapon as zero range: a non-coincident
  target is refused and the scan continues. A negative `SelectWeapon` index is
  refused separately, as Phobos does before the dereference.
- Phobos' `CDTimerClass::Completed` is false when never started; VERA's
  `CdTimer::expired` treats a never-started timer as expired. The attack action
  starts its 30-frame timer only while `phobos_wait_no_target_attempts != 0`,
  so without 12000 the first miss still finishes at once, while with 12000 it
  waits 30 frames.

## Residuals

- Target types 33/37 only check `Capturable=` / `BridgeRepairHut=`; they do
  not read `MapClass::IsLinkedBridgeDestroyed`, so a hut on an intact bridge
  can still be selected.
- `ForceGlobalOnlyTargetHouseEnemy` (action 14004) is not wired to VERA's
  house state; the team-level `OnlyTargetHouseEnemy=` rule above is.
