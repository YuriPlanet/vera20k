---
layout: default
title: "Phobos dropship loadout"
lang: en
---

# Phobos dropship loadout

This page follows **FS-21**'s Phobos dropship loadout,
[Phobos pull request 2270](https://github.com/Phobos-developers/Phobos/pull/2270)
at commit `1f10a34`. That pull request is **not merged** into Phobos yet, so
its keys may still change there.

VERA20K's own [Dropship loadout](dropship-loadout.md) port (Tiberian Sun's
screen and delivery) does the work; this page lists the Phobos keys on top of
it. Any `DropshipLoadout.*` key in a map's `[Basic]` turns
[Phobos](phobos.md) on for that game, and the keys play only while Phobos
does.

## Ported keys

These go in the map's `[Basic]`, or in a country's own section (in the rules
or the map) for that country's players; a country's key beats `[Basic]`'s.

| Key | Default | Meaning |
| --- | --- | --- |
| `DropshipLoadout.StartingDropships` | the native `StartingDropships` | Dropships, 0 to 3 in VERA20K. |
| `DropshipLoadout.Money` | `-1` | `0` or more: a budget for the loadout alone. Negative: the house's own money. |
| `DropshipLoadout.CostMultiplier` | `1.0` | Every price on the screen is multiplied and rounded; negative counts as 0. |
| `DropshipLoadout.OpenAtStart` | `yes` | `no` keeps the screen from opening before the first frame. |
| `DropshipLoadout.AddUnusedMoneyToPlayer` | `no` | `yes`: what is left of a separate budget goes to the house when the loadout is accepted. |

```ini
[Americans]
DropshipLoadout.Money=4000
DropshipLoadout.CostMultiplier=0.8
DropshipLoadout.AddUnusedMoneyToPlayer=yes
```

## Trigger action 901, Create Dropship Loadout Transport

```ini
ID=1,901,1,[TeamType],[DropshipIndex],[OverwriteOwner],[OwnerIndex],[PersistentCargo],A
```

The TeamType's team arrives at the TeamType's own waypoint with the loadout of
dropship `DropshipIndex` (0-based) of the team's house. With
`PersistentCargo=1` that loadout stays and the action can bring it again;
otherwise it is emptied. An empty or missing dropship brings nothing. The
action runs in campaign and skirmish games only, unless VERA20K's
[`DropshipDelivery=Trigger`](dropship-loadout.md#how-the-loadout-arrives)
turns it on for every game.

With `OverwriteOwner=1`, `OwnerIndex` names the house the team and its carrier
belong to: a multiplayer slot (`<Player @ A>` and on) or a country index. The
cargo stays the loadout house's. An index that names no house brings nothing
and keeps the cargo. The TeamType's `VeteranLevel` applies to the cargo as to
every member of the team.

In VERA20K the carrier is the TeamType's task force, which must hold exactly
one dropship class (an `IsDropship=yes` aircraft, or `DSHP`), as for the
Tiberian Sun delivery.

## Drag and drop

The screen's drag and drop, frames, tooltip, title, pilot and row lights
follow PR 2270 in every game, with or without Phobos keys
([dropship loadout](dropship-loadout.md)). A unit's own `UIDescription=`, a
Phobos key that turns Phobos on, adds its text to the tooltip.

## Not read under their Phobos names

Pull request 2270 is not merged, so VERA20K reads only the keys above under
Phobos's names. The rest of what fits a loadout at the start of a game works
now under [VERA names](dropship-loadout.md#vera-keys): the carriers and their
size limit, the fixed and initial units, a country's own unit lists, and the
art, position, palette, theme, EVA and sound keys. These have no VERA name:

- The SuperWeapon keys and `RememberPurchasedCargo`.
- Trigger action 900, Open Dropship Loadout Window, and the screen opening
  during a mission.
- `AllowableUnitsN` lists.
- PCX pictures for the arrows, title, pilot light and row lights (a PCX
  background works).

One price differs:

- Phobos prices cameos with the house's actual cost (`GetActualCost`);
  VERA20K multiplies the raw `Cost=`.

## Credits

- **FS-21**: the Phobos dropship loadout
  ([PR 2270](https://github.com/Phobos-developers/Phobos/pull/2270), commit
  `1f10a34`).
