---
layout: default
title: "Extra Upgrade Crates"
lang: en
---

# Extra Upgrade Crates

The retail rules give the Explosion, Napalm, Gas and Tiberium crates a weight of 0, so
a random crate never picks them. With Extra Upgrade Crates on, those four slots hold
four more upgrade crates, each at the Firepower crate's weight:

- **Range**: +25% weapon range a crate.
- **Rate of Fire**: +25% rate of fire a crate.
- **HP**: +50% hit points a crate (the damage taken is divided like the Armor crate's).
- **Healing**: heals 2% of the unit's Strength every 45 frames a crate, at least 1
  hit point.

Without an Upgrade Crate Limit a unit takes each of them once; with one, as often as
the limit allows, like the stock upgrades. Range and Rate of Fire only go to units with
a weapon. HP and Healing speak the Armor crate's line, Range and Rate of Fire the
Firepower crate's.

The upgrades also work from inside a building or transport: a garrison reaches as far
as its best Range occupant and fires at its firing occupant's rate and Firepower, and
occupants and passengers heal through their host.

It is off by default, which plays the original game's crates. On the skirmish screen,
press **Game Options** and tick **Extra Upgrade Crates**; `[Skirmish]
ExtraUpgradeCrates=` in VERA.INI and each saved setup keep it. A launcher's network
match (`tools/spawn`) may set `[Settings] ExtraUpgradeCrates=yes` in its spawn file.
The Game Options box of LAN and online rooms doesn't offer the checkbox yet; LAN
rooms still carry the value in their options. Campaign missions play without it. A save
keeps the setting its match started with.

## How it works

`GameOptions::extra_upgrade_crates` holds the option and
`CrateMultipliers::extra_levels` a unit's counts; `ScenarioSession` reads the option only
where the scenario plays its room's options. With it off the crate draw, weapons, reach,
rate of fire and self-heal run as before, and the desync hash adds the option and the
counts only once they are set.
