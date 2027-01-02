# Owner-change conversion (`Convert.HumanToComputer`, `Convert.ComputerToHuman`)

Phobos converts a Foot when its owner changes between a human-controlled house
and a computer-controlled house. The call sits in the Foot arm of
`TechnoClass_Captured_UpdateTracking @ 0x7015C9`
(`Ext/House/Hooks.cpp:203-300`) and uses the shared in-place type-conversion
owner.

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Valueable<TechnoTypeClass*>; none/<none> clears, unknown/<default> retains
Convert.ComputerToHuman=      ; Valueable<TechnoTypeClass*>; none/<none> clears, unknown/<default> retains
```

## Behavior

- **Outer gate.** The Foot arm first sets its `humanAndComputer` flag only
  when the old type sets `AutoDeath.Behavior=` (a nullable value), carries an
  active attached effect whose type has `DiscardOn=OwnerChange`, or either
  `Convert.HumanToComputer` or `Convert.ComputerToHuman` resolves to a type
  (an unknown target name is not a resolved pointer). Without any of them,
  neither the conversion nor the mission fix runs.
- **Owner transition.** With that gate set, the conversion applies only when
  the old and new owners differ in human/computer control. Human-to-human and
  computer-to-computer changes keep the type even when the keys are set.
  Human-to-computer reads the old type's `Convert.HumanToComputer`;
  computer-to-human reads the old type's `Convert.ComputerToHuman`.
- **Conversion.** A configured target that resolves to a compatible type is
  installed through the shared in-place type-conversion owner: identity,
  owner, passengers, veterancy and state carry over while the destination
  type's data is installed. A missing or unknown target leaves the type
  unchanged.
- **Mission fix.** A gated computer-to-human change is followed by
  `TechnoExt::ChangeOwnerMissionFix` (`Ext/Techno/Body.Internal.cpp:234-260`),
  whether or not the direction's own valid conversion target was installed
  (for example when only the opposite `Convert.*` key resolves, or
  `AutoDeath.Behavior=` / an active `DiscardOn=OwnerChange` effect opened the
  gate). It reads the old
  type's `ResourceGatherer` and `DefaultToGuardArea` fields and clears the
  `ShouldScanForTarget` byte (`Foot+0x68A`) plus the building-entry seek
  latches `+0x68F`, `+0x690` and `ShouldGarrisonStructure` (`+0x691`), before
  any early return. It then skips the override when the Foot still has a live radio link, when
  the old type sets `ResourceGatherer=yes`, or when its current mission is
  Harvest, Sleep, Harmless or Repair. Otherwise it overrides the mission to
  Guard, marks the next scan to drop its target, and queues `AreaGuard` when
  the old type sets `DefaultToGuardArea=yes`, otherwise `Guard`, with the
  immediate flag.
- The owner-change hook runs only when Phobos is enabled
  (`rules.phobos()`).

## Where VERA20K owns it

- `rules::phobos_convert::PhobosConvert` exposes both target pointers;
  `PhobosConvertTargets` resolves each reachable Rules pass against the types
  registered at that pass (`Valueable` semantics: `none`/`<none>` clears,
  unknown names and `<default>` retain the earlier pointer).
  `ObjectType::phobos_convert` exposes them.
- `Simulation::phobos_convert_on_owner_change` and
  `Simulation::phobos_change_owner_mission_fix` in
  `sim::game_entity::type_conversion` implement the hook. They are called from
  `change_owner_impl_inner` in `sim::world::sim_house_ownership`, after the
  automatic-death owner check and before the house-tracking update, so the old
  owner is still installed when the old type's keys and flags are read.
- `BuildingEntryLatches::clear_mission_fix_seeks` in
  `sim::building_entry_state` clears `+0x68F`, `+0x690` and `+0x691`;
  `FootPathRuntime::clear_scold_latch` (`sim::components`) clears the `+0x68A`
  byte that Phobos calls `ShouldScanForTarget`.
- Digest part `phobos-convert-auto-v1` names both keys and folds per-type
  targets differing from their defaults when Phobos plays.
- Rules and runtime regression tests live in `rules::phobos_convert_tests` and
  `sim::game_entity::type_conversion::owner_tests`.
