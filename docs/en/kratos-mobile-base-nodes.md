---
layout: default
title: "Mobile base nodes"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Mobile base nodes

Kratos extends stock's `[BuildingType]` `BaseNormal=` and `EligibileForAllyBuilding=`
keys to non-building TechnoTypes and lets live units lend their cell as build-area
proximity for placement:

```ini
[CombatDamage]
AllowUnitAsBaseNormal=no
AllowJumpjetAsBaseNormal=no
AllowStandAsBaseNormal=no

[TANK]
BaseNormal=yes
EligibileForAllyBuilding=no
```

- `[CombatDamage] AllowUnitAsBaseNormal=` (default no) admits ordinary non-building
  units (`UnitType` and `InfantryType`). `AllowJumpjetAsBaseNormal=` (default no)
  admits jumpjet units even while moving; `AllowStandAsBaseNormal=` (default no) is
  read for Kratos Stand objects. All three keys turn Kratos on in Auto.
- On a non-building `[TechnoType]`, `EligibileForAllyBuilding=` defaults no and
  `BaseNormal=` defaults to the effective `EligibileForAllyBuilding=` value
  ("覆盖上一条" in Kratos `BaseNormalData::Read`); an explicit `BaseNormal=no` still
  disables the type completely (`Enable = BaseNormal`). Both keys are Kratos reads
  and turn Kratos on in Auto; stock `[BuildingType]` defaults stay `BaseNormal=yes`,
  `EligibileForAllyBuilding=no`.
- Mobile base nodes exclude `AircraftType` entirely. A stationary jumpjet counts as
  an ordinary unit under `AllowUnitAsBaseNormal=yes`; a moving jumpjet needs
  `AllowJumpjetAsBaseNormal=yes`. `EligibileForAllyBuilding=yes` admits allied
  providers directly as Kratos' `CanBeBase` does, without the stock `BuildOffAlly`
  option gate.
- Kratos registers matching objects in `BaseUnitArray` and its
  `DisplayClass::Passes_Proximity_Check` hook at `0x4A904E`
  (`src/Hooks/MapExtHook.cpp`) tests their `GetCoords()` cell against the pending
  building's build ring when stock proximity failed. VERA uses the shared provider
  query in
  `sim::production::production_placement` for placement admission, the placement
  outline, AI base providers and tech-site boxes, so all of them see the same mobile
  cells. The provider carries the Kratos base-normal inputs in the rules digest; games
  without these keys keep the previous digest and old saves remain compatible.

RESIDUAL: VERA has no Kratos Stand owner yet, so `AllowStandAsBaseNormal=` is read
(and can turn Kratos on in Auto) but no object uses it. Kratos' upstream hook gates its
whole mobile scan on `AllowUnitAsBaseNormal=` and reads `AllowJumpjetAsBaseNormal=`
without using it; VERA lets `AllowJumpjetAsBaseNormal=` work independently as documented
and keeps the stationary/moving jumpjet split.
