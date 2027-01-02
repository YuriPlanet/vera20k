# Drop a crate on death (`DropCrate`)

A `Nullable<Powerup>` that makes a dying object leave a crate of a fixed
`[Powerups]` kind on the cell it dies on.

## Keys

| Key | Type | Default |
|---|---|---|
| `DropCrate=` | `Nullable<Powerup>` | unset |

Read: `TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:1446`),
declaration `Ext/TechnoType/Body.h:431`, constructor `Body.h:851`. VERA reads it
in `src/rules/phobos_techno_extras.rs`, owner
`ObjectType::phobos_techno_extras.drop_crate`.

`detail::read<Powerup>` (`Utilities/TemplateDef.h:648-676`) is an exact,
case-insensitive scan of the fixed `[Powerups]` name table (`Powerups::Effects`),
so an unknown name is a parse failure and leaves the nullable unset. VERA
resolves the name against `crate::rules::powerups::POWERUP_NAMES`, the same
nineteen names in the same slot order, and stores the slot index.

## Behavior

`TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`) answers
the type's slot when the instance has no per-instance override, else `-1`. Two
call sites, both after a techno's destruction is registered:

```cpp
// 0x702E4E, TechnoClass::RegisterDestruction
const int nSelectedPowerup = TechnoExt::GetDropCrateIndex(pVictim);
if (nSelectedPowerup >= 0)
    TechnoExt::TryToCreateCrate(pVictim->Location, static_cast<Powerup>(nSelectedPowerup));

// 0x70337D, HouseClass::RegisterDestruction (the Chronoshift teleport path)
```

`TryToCreateCrate` (`Ext/Techno/Body.cpp:579-656`) converts the location to
its cell and scans outward in rings of `currentRange = 0..10` — the upper line
`y - r` left to right, the lower line `y + r`, then the left and right columns
between them — calling `MapClass::PlacePowerupCrate @ 0x0056BEC0` at each cell
until one accepts. VERA already owns that callee as
`sim::crates::place_crate` (`src/sim/crates.rs`): it snaps the cell, takes the
first empty crate slot, places the overlay, arms `CrateRegen`, and writes the
powerup byte the pickup reads as its stored selection.

VERA ports the destruction hook as
`Simulation::drop_crate_on_destruction` (`src/sim/phobos_drop_crate.rs`),
called from `Simulation::record_the_kill` before the kill bookkeeping — the
`0x702E4E` position. It reproduces the ring scan over
`Simulation::place_crate_at` (the same `place_crate` owner). The hook runs only
while `RuleSet::phobos()` is true; with `[General] Phobos=no` the loading
branch clears `ObjectType::phobos_techno_extras`, and the digest part
`phobos-drop-crate-v1` names `DropCrate` and folds every type's slot while
Phobos plays. The `HouseClass::RegisterDestruction` (`0x70337D`) teleport call
site has no separate VERA entry; a Chronoshift that destroys its target reaches
the same `record_the_kill` transaction.

## Trigger action 600 (`SetDropCrate`)

`TActionExt::SetDropCrate` (`Ext/TAction/Body.cpp:690-720`) is the per-instance
override:

```cpp
for (TechnoClass* pTechno : TechnoClass::Array) {
    TagClass* pTag = pTechno->AttachedTag;
    if (!pTag) continue;
    for (TriggerClass* pTrigger = pTag->FirstTrigger; pTrigger; pTrigger = pTrigger->NextTrigger) {
        if (_stricmp(pTrigger->Type->ID, pFiringTrigger->Type->ID) == 0) {
            TechnoExt::DropCrate = Value;
            if (Value == 1) TechnoExt::DropCrateType = Param3;
            break;
        }
    }
}
```

Every techno carrying a tag whose trigger chain lists a trigger whose Type ID
matches the firing trigger's (case-insensitive) takes `DropCrate = Value`; a
value of `1` also stores the action's `Param3` raw integer as `DropCrateType`.
`TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`) then
answers the instance value whenever it is set (`>= 0`): `1` with a nonnegative
`DropCrateType` answers that slot, anything else answers none; an unset
instance (`-1`) falls back to the type's `DropCrate=` slot.

VERA stores the two instance integers in
`Seldom::phobos_drop_crate` / `Seldom::phobos_drop_crate_type` (default `-1`,
saved with the entity, folded into the world hash when set). The action arm is
in `Simulation::execute_live_trigger_action` (`src/sim/trigger_runtime/actions.rs`,
kind `600`, only while Phobos plays) and calls
`Simulation::phobos_set_drop_crate` (`src/sim/phobos_drop_crate.rs`); the tag
walk uses `TriggerRuntime::object_tag` and `tag_carries_trigger_type`. The
action's authored parameters travel in the map's trigger tables, and its effect
is saved as the entity fields above and folded into the world hash when set.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` —
  `drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names`,
  `drop_crate_alone_turns_phobos_on_and_names_the_digest_values` and
  `the_phobos_master_switch_off_clears_drop_crate`.
- `src/sim/phobos_drop_crate_tests.rs` — through the production destruction
  transaction: `drop_crate_places_its_powerup_near_the_death_cell`,
  `an_unset_drop_crate_places_nothing` and
  `phobos_master_switch_off_places_no_drop_crate`.
- `src/sim/trigger_runtime_drop_crate_tests.rs` — through the production
  action dispatch and destruction transaction:
  `action_600_retypes_the_crate_of_a_tagged_techno`,
  `action_600_with_zero_suppresses_the_type_key` and
  `action_600_leaves_an_untagged_techno_on_its_type_key`.
