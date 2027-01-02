# Berzerk targeting

`[CombatDamage] BerzerkTargeting=` restricts the houses a berserk firer may
target. It is an `AffectedHouse` list (`owner`/`self`, `allies`/`ally`,
`enemies`/`enemy`, `neutral`, `team`, `others`, `all`, `none` or comma-separated
combinations), default `all`.

```ini
[CombatDamage]
BerzerkTargeting=enemies   ; a berserk unit shoots only enemy houses
```

The key is read by Phobos `Ext/Rules/Body.cpp:420` (`Valueable<AffectedHouse>`,
constructor `Ext/Rules/Body.h:846`). Only a berserk firer shooting at a techno
target checks it; cells and terrain objects skip the arm. With the Phobos switch
off, or with the default `all`, the check admits everything as in the original
game.

`CanTargetHouse` answers `owner` for the same house, `neutral` for a
`MultiplayPassive` target when that flag is included, otherwise `allies` or
`enemies` from the alliance graph; `all` admits every house.

## Where VERA20K owns it

- `rules::phobos_globals::PhobosGlobals::berzerk_targeting`, read from
  `[CombatDamage]` with `phobos_shields::read_affected_house`.
- `sim::combat::fire_error::FireFacts::berzerk_targeting` and
  `FireQuery::can_target_berzerk_house`: the berzerk arm asks after the stock
  illegal-target checks and returns `Illegal` when the target house is outside
  the admitted set.
- `sim::combat::fire_error_world` carries the global on `FirerPart` and answers
  through `sim::combat::can_target_house` with the firer's and target's houses,
  the house table and the alliance graph.
- The value enters the rules digest as `phobos-berzerk-targeting-v1` only when
  Phobos is active and the value differs from `all`.

## Native evidence

`Ext/Techno/Hooks.Firing.cpp:370-371`, in the `pTargetTechno` block:

```cpp
if (pThis->Berzerk && !EnumFunctions::CanTargetHouse(
        RulesExt::Global()->BerzerkTargeting, pThis->Owner, pTargetTechno->Owner))
    return CannotFire;
```
