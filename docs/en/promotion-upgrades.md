# Promotion Upgrades

In the original game an elite unit's kills earn it nothing more. With Promotion Upgrades
set, they keep counting: past elite, each further promotion grants the bonus of one
random upgrade crate the unit still has room for under the
[Upgrade Crate Limit](upgrade-crate-limit.md) (once without one): Armor, Firepower or
Speed (for a ground unit), and with
[Extra Upgrade Crates](extra-upgrade-crates.md) also HP, Healing and, for an armed unit,
Range and Rate of Fire. The unit's owner hears that crate's line.

The setting is the factor each promotion's points take over the one before. Rookie to
veteran and veteran to elite each take the unit's cost times `[General] VeteranRatio=`;
the first promotion past elite takes the factor times that, and each one after the
factor times the one before:

| Setting | Points of promotions 1, 2, 3, 4 past elite (elite's step = 1) |
| --- | --- |
| 1x | 1, 1, 1, 1 |
| 1.25x | 1.25, 1.56, 1.95, 2.44 |
| 1.5x | 1.5, 2.25, 3.38, 5.06 |
| 2x | 2, 4, 8, 16 |
| 3x | 3, 9, 27, 81 |
| 4x | 4, 16, 64, 256 |
| 5x | 5, 25, 125, 625 |

Points left over carry to the next promotion. A garrison occupant's kill pays the
occupant and an open-topped passenger's pays its transport, as their experience does; a
unit that costs nothing earns none. Under Ares rules, which pay experience their own way,
the option does nothing yet.

It is off by default, which plays the original game's rule. On the skirmish screen,
press **Game Options** and set the **Promotion Upgrades** slider; `[Skirmish]
PromotionUpgrades=` in VERA.INI and each saved setup keep the factor in percent (`150`
is 1.5x, `0` is off). A launcher's network match (`tools/spawn`) may set `[Settings]
PromotionUpgrades=` in its spawn file the same way. LAN and online rooms don't offer it
yet, and campaign missions play without it. A save keeps the setting its match started
with.

## How it works

`GameOptions::promotion_upgrades` holds the factor and
`CrateMultipliers::promotion_points` and `promotions` a unit's progress past elite. The
steps are computed in whole points, rounded up at each step, so every machine agrees.
The pick is a hash of the unit, the frame and its place in the kill's promotions, not a
draw from the game's random numbers, so those stay as they are. The desync hash adds
the option and the progress only once they are set.
