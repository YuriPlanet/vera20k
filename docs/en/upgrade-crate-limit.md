---
layout: default
title: "Upgrade Crate Limit"
lang: en
---

# Upgrade Crate Limit

The original game gives each unit one Armor, one Firepower and one Speed crate. With
Upgrade Crate Limit set, a unit can take the same crate again, up to the limit (2, 4, 8
... 1024 times on the slider). Each crate adds the first one's bonus: with the retail
rules a second Armor crate makes a unit 2x as tough instead of 1.5x, a second Firepower
crate 3x as strong instead of 2x, and a second Speed crate 1.4x as fast. Speed stops at
three times a unit's speed: a unit already that fast doesn't take another Speed crate,
which then pays money, as it does for a unit that took its one Speed crate in the
original game.

It is off by default, which plays the original game's rule. On the skirmish screen,
press **Game Options** and set the **Upgrade Crate Limit** slider; `[Skirmish]
UpgradeCrateLimit=` in VERA.INI and each saved setup keep it. A launcher's network match
(`tools/spawn`) may set `[Settings] UpgradeCrateLimit=` in its spawn file. The Game
Options box of LAN and online rooms doesn't offer the slider yet; LAN rooms still carry
the value in their options. Campaign missions play without it. A save keeps the setting
its match started with.

## How it works

gamemd skips a unit whose multiplier is no longer 1.0, both when it picks the crate's
kind (`0x00481C69`, `0x00481CDE`, `0x00481D0B`) and in each crate's arm. With the
option, VERA counts how many of each kind a unit took (`CrateMultipliers::levels`) and
lets it take one more while it is below the limit. A unit with `n` crates of magnitude
`m` has `1 + n * (m - 1)`; a magnitude below one multiplies `n` times instead.

`ScenarioSession::upgrade_crate_limit` reads `GameOptions::upgrade_crate_limit` only
where the scenario plays its room's options, clamped to 2-1024, and 0 or 1 play the
original arms unchanged. The desync hash adds the option and a unit's counts only once
they are set.
