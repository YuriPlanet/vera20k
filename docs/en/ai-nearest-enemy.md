# Computer players pick the nearest enemy

A VERA option, off by default. With it off, computer players choose their
enemy as in the original game, or with the original's search fixed under
[Fix Original Gameplay Bugs](original-bug-fixes.md#ai-fixes) (below).

```ini
[General]
AINearestEnemy=yes   ; default no
```

A mod's `rulesmd.ini` or a map can set it. In an online game every player needs the same rules, which the rules
compatibility check compares.

## What the original does

A computer house without an enemy searches for one
(`HouseClass::AI_Building_Strategy`, `0x004FD538..0x004FD71E`). The search
means to take the nearest house, but reads every candidate's base centre from
the searching house itself (`0x004FD635..0x004FD657`), so all distances are
zero and the first house in the house list wins. Human players come first in
that list, so in a free-for-all every computer player starts with the human
as its enemy.

Anger then only grows on a house that deals damage, falls by one every 100
frames down to one, and equal anger again goes to the earlier house
(`HouseClass::UpdateAngerNodes`, `0x00504790`). The computer players rarely
turn on each other, and the human who shoots back keeps the lead.

[Fix Original Gameplay Bugs](original-bug-fixes.md#ai-fixes) fixes only the
search's three reads (`0x004FD63A`, `0x004FD649`, `0x004FD651`), for every
computer player: the nearest house that is not passive and not defeated takes
the anger point, allies included, the earlier house on a tie, measured as
below. The rest of this section still applies. With this option on as well,
the option's search below decides, and its fallback when every candidate is an
ally still gives the point to the first house.

Where the mode allows alliances (`AlliesAllowed=yes`, as in Battle), or in
Cooperative, and no computer player was given a team, there is more: each
time a computer player deploys its Construction Yard, and when one is
defeated, every computer player allies with every other and takes an anger
point against each human (`HouseClass::Computer_Paranoid`, `0x00501640`).
The computer players then fight the humans only.

## What the option changes

- **No banding together.** `Computer_Paranoid` does nothing, so the computer
  players stay enemies of each other and take no anger against the humans
  from it.

- **The search.** The house that is no ally, not defeated and not passive,
  and whose base centre is nearest to the searching house's, takes the anger
  point. Equally near houses are taken in house order. If every candidate is
  an ally, Yuri's Revenge gives the anger point to the first house and RA2
  gives it to the nearest. With a computer on a lobby team, RA2 skips allies
  even in this fallback.
- **Equal anger.** When several houses hold the same highest anger, the one
  with the nearer base centre becomes the enemy instead of the earlier one.

Both measure the distance the original's search means to: each house's base
centre cell (the alternate base centre a trigger set, else the primary) is
taken at its centre point, at the height of its ground, and the distance
between two such points is the game's approximate square root of the summed
squared differences, cut to whole leptons. Houses whose distances cut to the
same number are equally near. A house without a base centre stands at the
map's origin point; a searching house without one does not search, and
finds every house equally near when anger is equal.

In RA2 mode the original's search (game.exe `0x004E8990`) already takes
the nearest house, allies included; the option then measures the distances
that search measures: each house's base centre cell at its centre point at
height 0, with no alternate centre. It still leaves allies out, breaks equal
anger by that distance and keeps the computers from banding together.

Higher anger still wins: a computer player turns on whoever hurts it most,
and returns to its nearest enemy as that anger fades. No random draw is
spent.
