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
Phobos plays.

## Residual

**The per-instance override is unported.** `TechnoExt::DropCrate` /
`DropCrateType` (`Ext/Techno/Body.Internal.cpp:285-295`) are written only by
the Phobos trigger action `SetDropCrate=600`
(`Ext/TAction/Body.cpp:690-720`), which VERA does not implement. Trigger: a
map fires that action on a tagged techno. Effect: the type's `DropCrate=`
decides instead of the action's parameter, and an action setting `0`
("disable") is ignored. Frequency: mod-authored maps. Risk: a crate drops that
the map meant to suppress or retype.

The `HouseClass::RegisterDestruction` (`0x70337D`) teleport call site has no
separate VERA entry; a Chronoshift that destroys its target reaches the same
`record_the_kill` transaction.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` —
  `drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names`,
  `drop_crate_alone_turns_phobos_on_and_names_the_digest_values` and
  `the_phobos_master_switch_off_clears_drop_crate`.
- `src/sim/phobos_drop_crate_tests.rs` — through the production destruction
  transaction: `drop_crate_places_its_powerup_near_the_death_cell`,
  `an_unset_drop_crate_places_nothing` and
  `phobos_master_switch_off_places_no_drop_crate`.
