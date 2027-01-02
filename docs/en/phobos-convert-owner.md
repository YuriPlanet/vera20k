# Owner-change conversion (`Convert.HumanToComputer`, `Convert.ComputerToHuman`)

Phobos converts a Foot when its owner changes between a human-controlled house
and a computer-controlled house. The call sits in the Foot arm of
`TechnoClass_Captured_UpdateTracking @ 0x7015C9`
(`Ext/House/Hooks.cpp:203-300`) and uses the shared in-place type-conversion
owner.

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Nullable<TechnoTypeClass*>; absent or none disables
Convert.ComputerToHuman=      ; Nullable<TechnoTypeClass*>; absent or none disables
```

## Behavior

- **Owner transition.** The conversion applies only when the old and new
  owners differ in human/computer control. Human-to-human and
  computer-to-computer changes keep the type even when the keys are set.
  Human-to-computer reads the old type's `Convert.HumanToComputer`;
  computer-to-human reads the old type's `Convert.ComputerToHuman`.
- **Conversion.** A configured target that resolves to a compatible type is
  installed through the shared in-place type-conversion owner: identity,
  owner, passengers, veterancy and state carry over while the destination
  type's data is installed. A missing or unknown target leaves the type
  unchanged.
- **Mission fix.** A computer-to-human change is followed by
  `TechnoExt::ChangeOwnerMissionFix` (`Ext/Techno/Body.Internal.cpp:234-260`),
  whether or not a valid conversion target was installed. It reads the old
  type's `ResourceGatherer` and `DefaultToGuardArea` fields and clears the
  building-entry seek latches `+0x68F` and `+0x690` while preserving `+0x691`.
  It then skips the override when the Foot still has a live radio link, when
  the old type sets `ResourceGatherer=yes`, or when its current mission is
  Harvest, Sleep, Harmless or Repair. Otherwise it overrides the mission to
  Guard, marks the next scan to drop its target, and queues `AreaGuard` when
  the old type sets `DefaultToGuardArea=yes`, otherwise `Guard`, with the
  immediate flag.
- The owner-change hook runs only when Phobos is enabled
  (`rules.phobos()`).

## Where VERA20K owns it

- `rules::phobos_convert::PhobosConvert` holds both target keys as
  nullable type names (`none` clears); `ObjectType::phobos_convert` exposes
  them.
- `Simulation::phobos_convert_on_owner_change` and
  `Simulation::phobos_change_owner_mission_fix` in
  `sim::game_entity::type_conversion` implement the hook. They are called from
  `change_owner_impl_inner` in `sim::world::sim_house_ownership`, after the
  automatic-death owner check and before the house-tracking update, so the old
  owner is still installed when the old type's keys and flags are read.
- `BuildingEntryLatches::clear_mission_fix_seeks` in
  `sim::building_entry_state` clears the two seek latches and leaves the
  nearest-occupiable seek latch untouched.
- Digest part `phobos-convert-auto-v1` names both keys and folds per-type
  targets differing from their defaults when Phobos plays.
- Rules and runtime regression tests live in `rules::phobos_convert_tests` and
  `sim::game_entity::type_conversion::owner_tests`.

## Residuals

- **Unported mission-fix bytes.** Native `ChangeOwnerMissionFix` also clears
  `ShouldScanForTarget` and `ShouldGarrisonStructure`. VERA has no owner for
  either byte, so only `+0x68F` and `+0x690` are cleared. Trigger: any
  computer-to-human owner change that reaches the mission fix. Effect: the two
  flags keep their previous values. Frequency: once per such owner change.
  Downstream risk: target scanning or structure-garrison entry can keep stale
  state until those flags gain an owner.
