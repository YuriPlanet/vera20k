---
layout: default
title: "Dropship loadout"
lang: en
---

# Dropship loadout

Tiberian Sun let a mission open with a **loadout screen**: the player bought
units for up to three dropships, and later in the mission each dropship flew in
with its cargo. Yuri's Revenge still reads the keys and still has the screen,
but its screen is broken and its reinforcements never fill a dropship. VERA20K
brings the whole Tiberian Sun path back, for campaign and skirmish maps.

It is off unless a map sets `StartingDropships`. Stock maps play as before.

## How it plays

1. When the map has loaded, before the first frame, the loadout screen opens.
   It shows the units the player may buy, their credits, and one group of
   five slots per dropship. Online, the match runs behind the screen and a
   "Starting in" countdown accepts the picks after 60 seconds.
2. Click a unit's picture to buy it into the first free slot. Drag a picture
   onto a slot to buy it there: onto a taken slot it pushes that dropship's
   units down a slot, or, when the dropship is full or the money is short,
   replaces the unit there if its refund covers the difference.
3. Drag a bought unit onto another slot to move it, onto a taken slot to swap
   the two (across dropships too), or back onto the list to sell it. A click
   on a bought unit only selects it. Right-click a slot to sell its unit (the
   dropship's later units move up), right-click a picture to sell the last
   one of that unit, and press **Esc** to sell everything.
4. The wheel and the arrow keys scroll the list. Hover a picture or a slot
   for the unit's name, how many are left of its maximum and its cost.
   Frames show what a click or a drop does: green, buy; blue, place, swap or
   replace; red, sell or not possible; yellow, the last unit picked.
5. Press **Space** or **Enter**, or click the hint, to start the mission.
6. Each time a dropship reinforcement fires, the next dropship arrives with
   the units in its slots.

The interaction, frames, tooltip and lights come from FS-21's Phobos pull
request 2270 ("Dropship Loadout"); VERA20K uses them with or without Phobos
keys. They change only the player's own draft: the match receives the same
single loadout event.

## The keys

All keys go in the map's `[Basic]` section.

| Key | Values | Meaning |
| --- | --- | --- |
| `StartingDropships` | `0` to `3` (default `0`) | How many dropships, five slots each. `0` turns the feature off. Higher values count as `3`. |
| `AllowableUnits` | list of infantry and vehicle IDs | The units the screen offers. Empty or missing: every infantry and vehicle the player's country owns at its tech level (not civilians, not `TechLevel=-1`, costing more than 10). |
| `AllowableUnitMaximums` | list of numbers, one per `AllowableUnits` entry | How many of that unit may be bought. `-1` is no limit, `0` hides the unit. Missing entries are `-1`. |
| `DropshipLoadout.Money` | number | `0` or more: a budget for the loadout alone, which leaves the house's money untouched. Negative or missing: picks are paid from the house's own money. A Phobos key: it turns [Phobos](phobos.md) on. |

A listed unit appears only if the player's country could build it: its
`Owner=` includes the country, `RequiredHouses=` and `ForbiddenHouses=` allow
it, and any `RequiresStolen…Tech=` is met. The original screen checked
`Owner=` alone and offered the rest too; VERA20K does not.

`DropshipLoadout.Money` and the other `DropshipLoadout.*` keys come from
Phobos's dropship work; see [Phobos dropship loadout](phobos-dropship-loadout.md)
for the ones VERA20K reads and for trigger action 901.

## Making a dropship

Yuri's Revenge has no dropship aircraft, so the map adds one. Any aircraft
with `IsDropship=yes` works (an aircraft named `DSHP` works too, as in Tiberian
Sun). Give it room for five passengers:

```ini
[AircraftTypes]
90=VDROP

[VDROP]
Name=Dropship
Image=BEAG
Strength=600
Armor=heavy
Speed=14
Passengers=5
SizeLimit=20
IsDropship=yes
Landable=yes
MovementZone=Fly
Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}
PipScale=Passengers
TechLevel=-1
Cost=0
```

## The team

The reinforcement team must have a task force of **exactly one class, the
dropship**. VERA20K then builds the team from one dropship plus the next
loadout's units, which ride inside it. A task force with anything else in it is
an ordinary team.

```ini
[TaskForces]
0=TFDS

[TFDS]
Name=Dropship
0=1,VDROP
```

Give it a script that flies to the landing spot and unloads. Leaving
afterwards is optional: `TransportsReturnOnUnload=yes` on the team sends the
empty dropship home.

```ini
[ScriptTypes]
0=SCDS

[SCDS]
Name=Dropship landing
0=3,2        ; move to waypoint 2
1=8,2        ; unload; the dropship leaves the team, the units stay
```

The team type names the house whose loadout it carries: each house's own
dropships carry that house's loadout. In skirmish use `<Player @ A>` and so
on; in a campaign use the player's country.

On a skirmish or multiplayer map, give **every start its own team**
(`<Player @ A>`, `<Player @ B>`, ...), each with its own script landing
beside that start, and fire all of them from the same trigger: any player
can sit at any start, and each must get their own dropship. The team's
`Waypoint=` is where the dropship appears (the reinforcement creates the
team there), so put it on a map edge away from every base, never on
another player's start, or the dropship arrives over the enemy base. Use
waypoints 8 and up for landing and entry cells: 0 to 7 are start positions,
and each one there adds a start to the map.

```ini
[TeamTypes]
0=TTDS

[TTDS]
Name=Dropship
House=<Player @ A>
TaskForce=TFDS
Script=SCDS
Waypoint=K    ; an edge waypoint (10) away from every base
Max=5
Priority=5
TransportsReturnOnUnload=yes
```

## The trigger

Fire trigger action **7, "Reinforcement (team)"**, or **80, "Reinforcement
(team) [at waypoint]"**, once for each dropship. The first firing brings
dropship 1, the second dropship 2, and so on.

- If the next dropship is empty, the reinforcement does nothing and that
  dropship stays next.
- From the fourth firing on, the team arrives as an ordinary team: a lone
  empty dropship.

```ini
[Triggers]
RDS1=Neutral,<none>,Dropship 1,0,1,1,1,0
RDS2=Neutral,<none>,Dropship 2,0,1,1,1,0

[Events]
RDS1=1,13,0,3     ; 3 seconds in
RDS2=1,13,0,40    ; 40 seconds in

[Actions]
RDS1=1,7,1,TTDS,0,0,0,0,A
RDS2=1,7,1,TTDS,0,0,0,0,A

[Tags]
GDS1=0,Dropship 1,RDS1
GDS2=0,Dropship 2,RDS2
```

If the team's script is empty, it guards, as every Yuri's Revenge
reinforcement does (Tiberian Sun attacked the waypoint instead).

## Full example

`tests/maps/dropship.map` holds all of the above with:

```ini
[Basic]
StartingDropships=2
AllowableUnits=E1,E2,GGI,MTNK,HTNK,FV
AllowableUnitMaximums=3,3,2
DropshipLoadout.Money=6000
```

GI and Conscript are limited to three, the Guardian GI to two, the rest are
unlimited. Each player sees only the units their country owns.

## Multiplayer

- The screen opens in campaign, skirmish and online games. Online, it shows a
  60-second countdown and continues automatically with the picks made so far.
  Each player's picks travel as one command event. The existing online start
  gate waits for everyone before the screen opens.
- Computer players never buy a loadout, so a computer house's dropship teams
  bring nothing.
- The loadout is part of the saved game and of the match's sync check.

## Fixed from the original

| Original fault | VERA20K |
| --- | --- |
| The mouse cursor is invisible on the screen. | Shown. |
| Nothing says that Space continues. | A hint line and a Continue button. |
| Unit text uses the wrong character set; the highlight box is TS-sized. | Proper text; the box fits RA2 cameos. |
| The credits shown are never charged. | The picks are paid for. |
| Units bought up to their maximum are dropped from the dropship. | They ride. |
| A short `AllowableUnitMaximums` list gives some units an invalid cost. | Missing maximums are `-1`. |
| `StartingDropships` above 3 crashes. | Counts as 3. |
| The dropship is never filled in Yuri's Revenge. | Filled, from the team house's own loadout. |
