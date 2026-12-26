---
layout: default
title: "Warhead payout"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Warhead payout

`ShowMeTheMoney` on a `[WarheadType]` credits the attacking house every time that warhead's
area damage runs, before any victim is chosen:

```ini
[MONEY]
CellSpread=2
ShowMeTheMoney=250
```

A negative value charges the house instead. The payout happens once per area damage, so a
CellSpread explosion does not pay per victim. It needs an attacking house: an area damage
without one pays nothing.

Kratos runs it from its `MapClass::DamageArea` hook (`0x489280`, the payout at `0x489286`,
[source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/MapExtHook.cpp)): `VERA`
reads the key into `WarheadType::show_me_the_money` and pays at the start of
`world_receiver::detonation_phases::enter_area_damage`, the shared `0x489280` entry, so direct callers, damage
transactions and a bullet's detonation all pay. The floating `+$` text is not ported: VERA
has no damage-text owner, so `ShowMeTheMoneyDisplay` is not read and does not turn the
switch on.
