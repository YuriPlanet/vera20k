# CnCNet options

Three match options of the CnCNet Yuri's Revenge client, for offline skirmish. They
set what the client's own files under `INI/Game Options/` set (its lobby is
`Resources/GameLobbyBase.ini`), and need no CnCNet install:

- **Engineers Dog Immune** (the client's *Engi Dog Immune*, `No Dog Engi Eat.ini`):
  attack dogs don't attack engineers. Every infantry type with `Engineer=yes`
  (the Allied, Soviet and Yuri engineers) gets `Unnatural=yes`, which a `Natural=`
  unit such as a dog doesn't attack.
- **Super Weapon Set** (the client's *Super Weapons*, `SuperWeapons/*.ini`): which
  superweapons can be built while the page's Super Weapons box is on.
  - *All*: every one, as in the original game.
  - *Strategic* (`Offensive.ini`): the Nuclear Missile Silo, Weather Control Device
    and Psychic Dominator, without the Iron Curtain, Chronosphere and Genetic Mutator.
  - *Tactical* (`Defensive.ini`): the Iron Curtain, Chronosphere and Genetic Mutator,
    without the three strategic ones.
  - *None* (`Disabled.ini`): none of the six, and the Battle Labs give no Force Shield.

  A left-out superweapon's building gets `TechLevel=-1`, `AIBuildThis=no` and
  `BuildLimit=0`, so neither players nor the AI build it; which ones go is read from
  each building's superweapon `Type=`. The client's files also make the kept
  superweapons ignore the Super Weapons box; here that box still decides. Superweapon
  Limit doesn't lift a left-out building.
- **Crate Frequency** (the client's *Crate Frequency*, `Crates/*.ini`): how many crates
  the map keeps while the page's Crates box is on. *Minimal* sets `[CrateRules]
  CrateMaximum=1`, *Normal* leaves the rules' own, *Increased* `CrateMinimum=8` and
  *Extreme* `CrateMinimum=40`, both with `CrateMaximum=255`.

On the skirmish screen, press **Game Options**: Engineers Dog Immune is a box, Super
Weapon Set and Crate Frequency are sliders with their choice beside them. They are
off, All and Normal by default, which play the original game; `[VERA]
EngineersDogImmune=`, `SuperweaponSet=` and `CrateFrequency=` in VERA.INI keep them.
Every later offline skirmish plays them; campaign missions, LAN and online rooms and a
launcher's network match play without them. A save keeps the rules it was started
with.

The client merges its files over the map; here they are added to the rules before the
map's own, so a map that sets the same keys, such as its own `[CrateRules]`, keeps its
values. The client's other options are VERA's already: Auto Repair is the Options
page's [Auto Repair](auto-repair.md) box, Ingame Allying a room's checkbox. Its *YR
Rebalance* patch and custom AIs are files of their own, which a player can add to every
map as a mod ([Add to every map](modding.md#add-to-every-map)).

## How it works

`PersonalRules` (`src/rules/personal_rules.rs`) holds the three and composes their keys
into each new scenario's rules root, as it does Superweapon Limit's; the network rules
digest counts them while they are on. `HostRules` carries none of them, so a room plays
them off, and a campaign start plays the player's switches without them
(`ProcessAssets::use_own_campaign_personal_rules`).
