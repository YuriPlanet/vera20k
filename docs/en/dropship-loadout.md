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

It is off until you tick **Dropships** in Game Options, or a map, a mode or a
mod's rules turn it on. Stock maps play as before.

## Quick start

To play with it on any map, tick **Dropships** in the Game Options of a
skirmish, or of a LAN or custom online room you host. Every player can then buy
up to ten units with their own credits, and two dropships land them. The box is
off in every new room and stays ticked when your room comes back after a match.
Online games with it are unranked. Quick Match, campaigns and co-op campaign
rooms play without it; the Cooperative game mode can use it. Computer players buy
no units.

A mod, a mode or a map that sets `DropshipCount` in `[General]` keeps its own
number, `0` included, and so does a map with `StartingDropships` in `[Basic]`. A
count set only for some countries or sides applies to those, and everyone else
gets two. With Phobos forced off, a map that sets only
`DropshipLoadout.StartingDropships` has no dropships.

For your own map, one key is enough:

```ini
[Basic]
StartingDropships=1        ; 1 to 3 dropships, five slots each
```

Every player then picks from the units their country owns, and pays with their
own credits. As the battle starts, [the engine's own
dropship](#the-engines-own-dropship) lands the units at each player's start.
Common additions:

```ini
[Basic]
StartingDropships=2
AllowableUnits=E1,E2,GGI,MTNK,HTNK,FV
AllowableUnitMaximums=3,3,2

[General]
DropshipCountdown=45       ; seconds to choose
DropshipDelivery=Paradrop  ; or Chrono, or Trigger
```

To turn it on for every map of a mode or mod, random maps too, put
`DropshipCount=1` in `[General]` of the mode INI or `rulesmd.ini`.

To turn it on for every map without a full mod, use a
[map addition](modding.md#add-to-every-map): an INI file alone in its own
folder, such as `Mods/Dropship loadout/Dropship loadout.ini`. Pick that folder
in **Options → Mods**. Its keys beat the map's. Campaigns, Cooperative matches
and random maps do not apply it.

```ini
[General]
DropshipCount=1
DropshipDelivery=Paradrop
```

Leave each player something besides the loadout, such as the usual MCV. With
**Short Game** on, a player without a building or an MCV is out of the match
as soon as the battle starts, whatever their dropship carries.

## How it plays

1. When the map has loaded, before the first frame, the loadout screen opens.
   It shows the units the player may buy, their credits, and one group of
   five slots per dropship. The match waits behind the screen, and a
   countdown (60 seconds by default) limits choosing: when it runs out, the
   picks made so far are accepted (see [Multiplayer](#multiplayer)).
2. Click a unit's picture to buy it into the first free slot. Drag a picture
   onto a slot to buy it there: onto a taken slot it pushes that dropship's
   units down a slot, or, when the dropship is full or the money is short,
   replaces the unit there if its refund covers the difference.
3. Drag a bought unit onto another slot to move it, onto a taken slot to swap
   the two (across dropships too), or back onto the list to sell it. A click
   on a bought unit only selects it. Right-click a slot to sell its unit (the
   dropship's later units move up), and right-click a picture to sell the
   last one of that unit. **Esc** opens the in-game menu; closing it returns
   to the screen with the picks kept. In campaign and skirmish the countdown
   waits while the menu is open; online it runs on.
4. The wheel and the arrow keys scroll the list. Hover a picture or a slot
   for the unit's name, how many are left of its maximum and its cost.
   Frames show what a click or a drop does. On the list: green, a click buys
   it; blue, it can only replace a unit; red, neither; yellow, the last unit
   picked. On a slot while dragging: blue, the unit lands or swaps; red, it
   replaces the unit there; violet, the dropship cannot carry it; no frame, it
   costs too much. Otherwise red marks a unit that a right-click sells.
5. Press **Space** or **Enter**, or click the hint, to start the mission
   (after the start countdown; online, once every player is ready).
6. Each time a dropship reinforcement fires, the next dropship arrives with
   the units in its slots. A map can choose [another way](#how-the-loadout-arrives).

The interaction, frames, tooltip and lights come from FS-21's Phobos pull
request 2270 ("Dropship Loadout"); VERA20K uses them with or without Phobos
keys. The picks are a draft until they are accepted: they cost nothing before
that.

## Install and host a loadout map

Put the map in the `Maps` folder of
[the VERA20k folder](modding.md#the-vera20k-folder) and restart. Online and on
LAN only the host needs it: the game offers it to everyone who joins, browser
players too. A browser player hosts a map of their own from the game folder
they import: its file must be a `.yrm` or `.mpr` at the top of that folder,
since a loose `.map` there is not listed. The desktop game draws the map's
picture itself. The browser build shows only the map's own preview, so save
one in the map when browser players will join.

## The keys

These keys go in the map's `[Basic]` section. [VERA20K's own keys](#vera-keys)
go in `[General]`.

| Key | Values | Meaning |
| --- | --- | --- |
| `StartingDropships` | `0` to `3` (default `0`, or `2` with **Dropships** ticked in Game Options) | How many dropships, five slots each. `0` turns the feature off, even with Dropships ticked. Higher values count as `3`. |
| `AllowableUnits` | list of infantry and vehicle IDs | The units the screen offers. Empty or missing: every infantry and vehicle the player's country owns at its tech level (not civilians, not `TechLevel=-1`, costing more than 10). |
| `AllowableUnitMaximums` | list of numbers, one per `AllowableUnits` entry | How many of that unit may be bought. `-1` is no limit, `0` hides the unit. Missing entries are `-1`. |
| `DropshipLoadout.Money` | number | `0` or more: a budget for the loadout alone, which leaves the house's money untouched. Negative or missing: picks are paid from the house's own money. A Phobos key: it turns [Phobos](phobos.md) on. |

A listed unit appears only if the player's country could build it: its
`Owner=` includes the country, `RequiredHouses=` and `ForbiddenHouses=` allow
it, and any `RequiresStolen…Tech=` is met. The original screen checked
`Owner=` alone and offered the rest too; VERA20K does not. The screen offers at
most 200 units; name them in `AllowableUnits` when a mod has more. As in the
original game, only the first 511 characters of an INI line are read, so a
longer list loses its last units.

`DropshipLoadout.Money` and the other `DropshipLoadout.*` keys come from
Phobos's dropship work; see [Phobos dropship loadout](phobos-dropship-loadout.md)
for the ones VERA20K reads and for trigger action 901.

## How the loadout arrives

`DropshipDelivery`, in `[General]` of the rules, the mode INI or the map,
chooses it (a VERA20K key; it needs neither Ares nor Phobos):

| Value | What happens |
| --- | --- |
| `Default` | Tiberian Sun's way. The map's own trigger fires a reinforcement team whose task force is one lone dropship, and it carries the next loadout. See [Making a dropship](#making-a-dropship) and [The team](#the-team). A map with no such team gets [the engine's own dropship](#the-engines-own-dropship). |
| `Trigger` | Only trigger action 901 brings a loadout, so the map decides which dropship comes, where, when and how often. It works here in every game, online too, without Phobos. A plain dropship team does not come. |
| `Paradrop` | Cargo planes fly in from the player's edge and drop the loadout at the player's start, one plane for each dropship with units in it. The plane is the player's paradrop plane (`PDPLANE`, or Ares's `ParaDrop.Aircraft=`). |
| `Chrono` | Every unit warps in around the player's start, as a Chrono reinforcement does (`[General] ChronoReinfDelay=`). |

`Paradrop` and `Chrono` deliver every loadout on the battle's first frame and
need no aircraft, team or trigger on the map. A map that has them for
`Default` can stay as it is: outside `Default`, a team of one lone dropship
stays away instead of flying in empty. The screen then offers no ships,
which could not land there, and `DropshipOpenAtStart=no` delivers nothing. A
unit that finds no room to land is lost. The start is the player's start
position; in a campaign it is the house's base centre, else waypoint 98.
Unknown values count as `Default`.

```ini
[Basic]
StartingDropships=2

[General]
DropshipDelivery=Paradrop
```

With `Trigger`, the action is
`901,1,[TeamType],[DropshipIndex],[OverwriteOwner],[OwnerIndex],[PersistentCargo],A`
([details](phobos-dropship-loadout.md#trigger-action-901-create-dropship-loadout-transport)).
The dropship index counts from 0. In multiplayer, use one action for each
start, with a team owned by `<Player @ A>`, `<Player @ B>` and so on.

### The engine's own dropship

When no team on the map is one lone dropship, the engine sends its own: a
dropship in the Nighthawk Transport's look flies in from the player's edge,
lands beside the player's start, unloads and leaves. It picks free ground near
the start, clear of a construction yard deployed there, and another place when
someone builds on it. The first comes as the battle starts, the next ones 600
frames apart (20 seconds at 30 frames a second). In
a campaign it lands at waypoint 98, for the `[Basic] Player=` house; without
that waypoint, cargo planes drop the loadout as `Paradrop` does. The screen
offers no ships, `DropshipCarriers` still chooses the aircraft, and
`DropshipOpenAtStart=no` delivers nothing.

The aircraft is `VERADROP`. A map, a mode or a mod may change it in that
section, for example its look or its strength; a key they leave out keeps the
engine's value:

```ini
[VERADROP]
Image=PDPLANE
Strength=1000
```

A dropship team of the map's own turns all of this off, whether or not a
trigger ever fires it. The AI file's teams do not.

Yuri's Revenge itself (`gamemd.exe`) never delivers a loadout: it reads the
keys and has the screen, but its reinforcement code (`0x0065D8E0`) has no
dropship branch.

## Making a dropship

`Trigger` needs this, and so does a `Default` map that wants its own dropship
instead of [the engine's](#the-engines-own-dropship).

Yuri's Revenge has no dropship aircraft, so the map adds one. Any aircraft
with `IsDropship=yes` works (an aircraft named `DSHP` works too, as in Tiberian
Sun). Give it room for five passengers:

```ini
[AircraftTypes]
90=VDROP

[VDROP]
Name=Dropship
Image=SHAD        ; the Nighthawk Transport's model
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

The dropship lands on the waypoint while that cell is free. When a building or a
wall stands there, or no land unit could, it lands on free ground near it.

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

- If the next dropship is empty, that firing brings nothing. While a later
  dropship has units, each firing still moves on by one dropship, so dropship 3
  comes with the third firing.
- Once dropship 3 has brought its units, later firings bring the team as an
  ordinary one: a lone empty dropship. When dropship 3 has no units, firings
  after the last loaded dropship bring nothing.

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

## Legacy style

`[General] DropshipType=Legacy` (`Classic` is still accepted) draws the
original Tiberian Sun 640x400 hangar screen with its native unit list, eight
list cells, dropship slots, arrows, title, pilot and row lights. It is also
the fallback screen for `Sidebar` when the side's sidebar art cannot load.

- The native 640x400 hangar is scaled uniformly and centred, filling the
  limiting side of the window instead of sitting at 1x in the middle. At
  1024x768 it fills the width at 1024x640 (1.6x) with 64-pixel bars top and
  bottom; at 1280x720 it fills the height at 1152x720 (1.8x) with side bars;
  at 1920x1080 it fills the height at 1728x1080 (2.7x). The art is 16:10, so
  a 4:3 or 16:9 window keeps narrow black bars instead of stretching or
  cropping the screen.
- Clicks, drags, right-clicks, scrolling, tooltips and the "Press SPACE"
  line all follow the fitted layout. `DropshipStyle=` is ignored; opening
  music is still chosen by `DropshipTheme=` or the edition's `LOADING`
  track.
- Layout editing positions stay in native hangar pixels and saved drags are
  converted back to them, so `DropshipLayout.ini` is the same at any scale.
  `DropshipHangarScale=` applies to `Sidebar` only.

## Modern style

`[General] DropshipType=Modern` (VERA20K, the default when the key is absent)
draws the loadout screen as a full-window dark-glass hangar. Its backdrop is
an original VERA20K 4:3 scene compiled into the program; the unit pictures
are the same real game cameos as in the other types. `DropshipStyle=` picks
one of the faction looks
(see [Modern styles and backdrops](#modern-styles-and-backdrops)), or `Auto`
picks the look for the player's side. `DropshipTheme=` sets only the opening
music.

| `DropshipType=` | Screen |
| --- | --- |
| `Modern` (default) | Full-window dark-glass layout described here. |
| `Legacy` | Original TS hangar screen, fitted to the window (`Classic` is still accepted). |
| `Sidebar` | The player's side sidebar art beside the hangar. |

`DropshipType` is case-insensitive; an unknown value uses `Modern`. The old
names `Remastered` (for `Modern`) and `Classic` (for `Legacy`) are still
accepted. When `DropshipType` is absent, an old rules file that still writes
`DropshipStyle=Legacy`, `Classic`, `Sidebar`, `Modern` or `Remastered` is
read as the screen type.

- Each dropship has its own ornate bay on the left with five large slots,
  laid out two above three as on the Legacy screen. The right tray is a
  two-column unit catalog with a proportional scrollbar and Up/Down buttons.
  The bottom command bar shows the Credits readout, a Continue button in
  the pause menu's art of the player's side (`SIDEBTTN.SHP`), the "Press SPACE to continue" hint and the current status.
- Everything works as in the other types: click or drag to buy, drag between
  slots or ships, right-click to sell, **Esc** for the in-game menu, wheel and
  arrow keys or the tray buttons to scroll, tooltips on hover, the selection
  countdown and start countdown, and ready marks with the wait timer
  online. Green, blue, red, yellow and violet keep the same meanings.
- The 1024x768 layout is fitted and centred to the window, so it fills
  1024x768 and scales up on larger screens. The backdrop is centre-cropped to
  fill the window without stretching. `DropshipBackground=` and
  `DropshipBackgroundPCX=` apply to Legacy and Sidebar only; the Legacy title, arrow,
  pilot-light and row-light SHPs are not used here.
- Layout editing (**Edit Layout**) is not applied to Modern. Pressing its key
  leaves the screen in normal play and shows a short status note; switch to
  `DropshipType=Legacy` or `Sidebar` to edit layout positions.

### Modern styles and backdrops

Each Modern look bundles a colour palette with its own original backdrop
scene. The looks change only the presentation (the backdrop scene and its
grade, glass plates, accent trim, cards, placeholders, buttons and
scrollbar); the layout, gameplay and the green/blue/red/yellow/violet
highlight meanings stay the same. The browser build fetches only the scene a
screen shows, so the look's plain colour may show for a moment.

| `DropshipStyle=` | Side | Backdrop scene | Look |
| --- | --- | --- | --- |
| `Auto` (default) | player's side | that side's default look | Allied opens `Flightline`, Soviet opens `RedAlert`, Yuri opens `Dominion`. |
| `Flightline` | Allied | `allied-flightline.webp`: blue and gold aircraft hangar | Navy and steel-blue glass, gold accents. |
| `CoastalAirbase` | Allied | `allied-coastal-airbase.webp`: dusk coastal airbase | Sea-slate and teal glass, amber accents. |
| `SignalCorps` | Soviet | `soviet-signal-corps.webp`: olive field airbase | Olive glass, brass trim. |
| `RedAlert` | Soviet | `soviet-red-alert.webp`: charcoal and red industrial depot | Charcoal steel glass, red accents. |
| `WinterDepot` | Soviet | `soviet-winter-depot.webp`: snowbound rail depot | Icy steel-blue glass, red beacon accents. |
| `Dominion` | Yuri | `yuri-dominion.webp`: violet and gold underground chamber | Imperial violet glass, restrained gold trim. |
| `PsiGrid` | Yuri | `yuri-psi-grid.webp`: violet energy bay | Indigo-violet glass, psychic-green accents. |
| `CliffsideDock` | Yuri | `yuri-cliffside-dock.webp`: violet cliffside dock | Twilight plum glass, orchid trim, sea-green focus glow. |
| `TransportHarbor` | Amphibious Transport concept | `amphibious-transport-harbor.webp`: dusk harbor with a landing craft | Teal harbor glass, sunset-amber accents. |
| `Hangar` | neutral | `dropship_remastered_hangar.webp`: original hangar illustration | Navy and steel glass with gold trim. |

`TransportHarbor` is an Amphibious Transport **concept backdrop only**. The
Amphibious Transport is still not a unit that can be bought, built or
deployed.

Set the look in the same rules, mode or map layer as `DropshipType=`:

```ini
[General]
DropshipType=Modern
DropshipStyle=RedAlert
DropshipTheme=Grinder
```

`Auto` (the default) uses the player's side: Allied opens `Flightline`,
Soviet opens `RedAlert`, and Yuri opens `Dominion`. Any other or unknown side
uses `Flightline`. An explicit look always wins, whatever the player's side.

Values are case-insensitive; spaces, hyphens and underscores are ignored, so
`Red Alert`, `red-alert` and `redalert` are the same. Accepted aliases include
`Allied` (`Flightline`), `Coastal`/`Airbase` (`CoastalAirbase`),
`Signal`/`Olive` (`SignalCorps`), `Soviet`/`Red` (`RedAlert`),
`Winter`/`Depot` (`WinterDepot`), `Yuri`/`Imperial` (`Dominion`),
`Psi`/`Psychic` (`PsiGrid`), `Dock`/`Cliffside` (`CliffsideDock`), and
`Amphibious`/`Harbor` (`TransportHarbor`). Unknown values fall back to the
neutral `Hangar` look.

The look is chosen in the INI and applied when the screen opens. There is no
style picker on the screen and no key that changes it while the screen is
open. `Legacy` and `Sidebar` ignore `DropshipStyle`. The older spelling
`DropshipRemasteredTheme` is still accepted for the look when `DropshipStyle`
is absent from the same section (or holds an old screen-type value).

### Opening music

`DropshipTheme` is the screen's opening music theme only; it never chooses a
look. When it is absent, empty or `Auto`, the loadout screen opens with the
active edition's own `LOADING` track: RA2 Mode reads its `THEME.INI` loading
music and Yuri's Revenge reads its `THEMEMD.INI` loading music. Any other
value names the music theme to play (a track name from the active edition's
theme file), for example `DropshipTheme=Grinder`. A look name put in
`DropshipTheme` is still only a music request; the look comes from
`DropshipStyle`.

When the screen closes, the match takes its music back: the map's
`[Basic] Theme=` if it sets one, otherwise the normal in-match playlist.

## Sidebar style

`[General] DropshipType=Sidebar` (VERA20K; default `Modern`) keeps the
Tiberian Sun hangar and uses the player's own side's sidebar art for the unit
list. A mod sets it once in its `rulesmd.ini`; a mode INI or a map's
`[General]` overrides it. It leaves Phobos off.

- It is the same full screen as the Legacy one, with the battlefield hidden,
  and it works the same way: clicks, drags, right-clicks, **Esc**, the wheel,
  the frames, the tooltip, the online wait and the start countdown.
- The hangar fills the space left of one sidebar column. Its original
  dropship slots, title, pilot light, hint and online status stay in place.
  The hangar's old unit-list frame is cut away.
- The cut hangar grows by the largest whole factor that fits beside the column
  and within the screen height (1× at 1024×768, 2× at 1920×1080). Set
  `DropshipHangarScale=1` to keep it at 1×, or `2` through `4` to cap the factor.
- The right-edge column shows the money on its credits plate and the units in
  SIDE2 rows, with as many rows as fit the screen. It has the side's scroll
  buttons and no Continue button. Click the hangar's "Press SPACE to continue"
  line, or press **Space** or **Enter**, to continue.
- The hangar uses `DROP000n.SHP` with `DROPSHIP.PAL` by default.
  `DropshipBackground=` or `DropshipBackgroundPCX=` replaces it for Legacy and
  Sidebar.
- The art follows the side's sidebar (Allied, Soviet or Yuri, and a mod's
  own); without it the Legacy screen opens.

## Editing the layout

On the loadout screen, press the **Edit Layout** key (Ctrl+Alt+E by default)
to outline the parts you can move. Drag a labelled part to place it. Unit
picks are frozen while editing. **Save** writes the changed positions to
`DropshipLayout.ini` in the player's settings folder; copy its `[General]`
keys into a mod or map INI to ship the layout. **Reset** restores the
positions supplied by the mod and map so you can save that result. **Esc** or
the Edit Layout key again leaves without saving and restores the positions
from when editing began.

In Legacy style, slots, list cells, arrows, title, pilot light, row lights
and the "Press SPACE" line can move. In Sidebar style, the sidebar list cells
and arrows stay in the sidebar column; the hangar parts can move. Modern
uses its own fitted layout and does not enter layout editing. Saved `x,y`
coordinates are native hangar pixels at 1x scale, even when the Legacy or
sidebar hangar is shown scaled. The hint line uses
`DropshipContinueLocation`.

## Multiplayer

- The screen opens in campaign, skirmish, LAN and online games, and the match
  runs the same loadout phase in all of them: nothing moves, no trigger counts
  and frames keep counting at the match's speed, while the countdown runs in
  real seconds. Each pick is recorded as it is made, so a replay, a
  skirmish's too, shows the choosing.
- The screen shows the time left ("Choose your units: N"). When it runs out,
  the match accepts the picks made so far; a unit still held by the mouse
  counts where it was. Space, Enter or Continue accepts at once. The picks are
  then locked, the bottom left shows each player's ready mark and how many
  still choose, and when everyone is ready a start countdown runs and every
  player enters the battle on the same frame. The time limit always holds
  when several players choose, so one who is away cannot hold the others up;
  `DropshipWait=All` turns it off only for a player who chooses alone. The
  picks of a player who leaves or loses the connection are confirmed as they
  stand, at once. Quitting from the menu or losing the connection destroys the
  House when the battle starts, so nothing arrives for it. Online, a player who
  drops out can still reconnect and keeps their place. Once every other player
  is ready, the match waits 30 seconds from the last sign of such a player and
  then accepts their picks so far. A player who is still choosing, however
  slowly, has the whole time limit. One whose PC is still loading when the
  others begin has given no sign yet: once the others are ready and the choosing has
  gone on for 30 seconds, the battle starts without that player's picks.
- Map triggers count from the battle's start, so a "3 seconds" dropship comes
  3 seconds into the battle.
- Observer (spectator) Houses and live watchers never choose a loadout:
  they are not counted as loadout players and cannot hold the wait open. While
  the players choose,
  they keep the match on screen, with their camera and keys, and an overlay
  at its top left lists every player: ready or still choosing, the credits
  left, the slots taken and a picture and count for each unit type picked,
  updated on the frame after each change, under the shared countdown. It
  takes no input and is gone when the battle begins. A replay of an online
  match or a skirmish shows the same overlay, and so does a watcher who
  joins while the players still choose.
- These keys, in `[General]` of the rules, the mode INI or the map, set the
  wait (VERA20K keys; they leave Phobos off):

  | Key | Values (default) | Meaning |
  | --- | --- | --- |
  | `DropshipWait` | `Countdown`, `All` (`Countdown`) | `Countdown` ends the wait when everyone is ready or the countdown runs out; the picks made so far count. `All` has no time limit for a player who chooses alone (campaign, skirmish); with several players it works as `Countdown`. |
  | `DropshipCountdown` | 5 to 300 (60) | Real seconds to choose. A slow network or computer can make the wait longer, never shorter. |
  | `DropshipStartCountdown` | 0 to 10 (5) | Real seconds for the 5-4-3-2-1 before battle. 0 skips it. |

- Computer players never buy a loadout, so a computer house's dropship teams
  bring nothing.
- The loadout is part of the saved game and of the match's sync check. A game
  saved on the loadout screen opens it again with the picks made so far. No
  timed autosave is made while the player chooses.
- Players in one match need the same rules files, look and sound keys
  included: the check that lets them in compares the whole rules.
- Players who share one House share its loadout. They can choose at the same
  time: each sees the others' changes a moment later, and a change adds to
  theirs instead of undoing them. The first **Continue** accepts the loadout
  for all of them, with every teammate's units, and the others see who pressed
  it. The time limit always applies. When one of them leaves or loses the
  connection, the House stays and the others go on choosing; only the last one
  to go ends it as above.

## Fixed from the original

| Original fault | VERA20K |
| --- | --- |
| The mouse cursor is invisible on the screen. | Shown. |
| Nothing says that Space continues. | A hint line, which a click also accepts. |
| Unit text uses the wrong character set; the highlight box is TS-sized. | Proper text; the box fits RA2 cameos. |
| The credits shown are never charged. | The picks are paid for. |
| Units bought up to their maximum are dropped from the dropship. | They ride. |
| A short `AllowableUnitMaximums` list gives some units an invalid cost. | Missing maximums are `-1`. |
| A name in `AllowableUnits` that no rules know gives the units after it the wrong maximums. | Each maximum stays with its own unit. |
| `StartingDropships` above 3 crashes. | Counts as 3. |
| The dropship is never filled in Yuri's Revenge. | Filled, from the team house's own loadout. |

## VERA keys

Every key of Phobos pull request 2270 (FS-21, "Dropship Loadout") that fits a
loadout at the start of a game has a plain VERA20K name here that works without
Phobos. Credit for the design of these keys: FS-21, Phobos PR 2270. The tables
give the pull request's own name for each. VERA20K also reads five of those
names, the ones in [Phobos dropship loadout](phobos-dropship-loadout.md); they
switch Phobos on, and a VERA name beats them.

Not there yet: PCX pictures for the arrows, title, pilot light and row lights,
more than eight cells in the Legacy list, more than five slots a dropship, and
the numbered `AllowableUnitsN` lists.

- `[General]`'s unit list replaces `[Basic] AllowableUnits`; a country's or
  side's replaces both for its players.
- Fixed units fill each dropship's first slots, are drawn darkened, and are
  never sold or moved. Initial units follow them, free; selling one pays its
  price.
- A `DropshipCarrierSizeLimit` of `0` uses the `SizeLimit=` of the aircraft
  `DropshipCarriers` names for that dropship. Without such an aircraft, or with
  none or `-1`, there is no limit. Slots that cannot take a unit show a violet frame.
- A list may name as many units as a rules line can hold.

Unless marked otherwise, a key is read from `[General]` in `rulesmd.ini`, the
mode INI and the map, each later layer overriding the earlier. A country
section (`[Americans]`) overrides `[General]` for that country's players.

### Per-side loadouts

Every VERA loadout key above that works in a country section can also be
written once for a whole side: the allowed units and their maximums, the
count, money, cost multiplier, pre-placed fixed and initial units, carriers,
and the look and sound keys. A side section applies to every country on that
side, so one block replaces repeating the same list in `[Americans]`,
`[French]` and every other country section.

- **Section names:** the keys of `[Sides]` in `rulesmd.ini` (retail: `[GDI]`,
  `[Nod]`, `[ThirdSide]`, plus any custom side a mod registers). For the
  first three stock sides, `[Allied]`, `[Soviet]` and `[Yuri]` are also read
  as friendly names. If both sections exist, the `[Sides]`-named section wins
  key by key; for a list key such as `DropshipAllowableUnits`, its whole list
  replaces the friendly one. `DropshipAllowableUnitMaximums` goes with the list
  in its own section and does nothing without one.
- **Priority:** country section > side section > `[General]` > `[Basic]`. A
  country's own key beats its side's, and a side beats `[General]` for that
  side's countries only. Countries with no matching side section keep the
  previous behavior.
- **Which side a country is on:** its own `Side=` if set, otherwise the
  `[Sides]` list that contains its name. This is the same country-to-side
  lookup the rest of the game uses.

```ini
; Example unit IDs; use IDs from your own rules.
[Allied]
DropshipAllowableUnits=E1,GGI,MTNK
DropshipAllowableUnitMaximums=3,2,1

[Soviet]
DropshipAllowableUnits=E1,HTNK
DropshipAllowableUnitMaximums=2,1

[Yuri]
DropshipAllowableUnits=INIT,BRUTE
DropshipAllowableUnitMaximums=-1,2

; Optional country override: France uses this list instead of [Allied]'s.
[French]
DropshipAllowableUnits=E1,MTNK
DropshipAllowableUnitMaximums=2,2
```

Like country keys, side keys must be the same for every player in a match.

### Screen, money and units

| VERA key | PR 2270's name | Default | Meaning |
| --- | --- | --- | --- |
| `[Basic] StartingDropships` | `DropshipLoadout.StartingDropships` | 0; 2 with **Dropships** ticked in Game Options | Dropships, 0 to 3 (unchanged TS key). A country may set `DropshipCount`. |
| `DropshipCount` | (country) `DropshipLoadout.StartingDropships` | `StartingDropships` | A country's own dropship count. |
| `DropshipMoney` | `DropshipLoadout.Money` | -1 | Separate budget; negative spends the player's money. |
| `DropshipCostMultiplier` | `DropshipLoadout.CostMultiplier` | 1.0 | Multiplies buy and sell prices (negative counts as 0). |
| `DropshipAddUnusedMoney` | `DropshipLoadout.AddUnusedMoneyToPlayer` | no | Unspent budget goes to the player. |
| `DropshipOpenAtStart` | `DropshipLoadout.OpenAtStart` | yes | Open the screen before the first frame. |
| `DropshipAllowableUnits` | `DropshipLoadout.AllowableUnits` | `[Basic] AllowableUnits` | Units offered. |
| `DropshipAllowableUnitMaximums` | `DropshipLoadout.AllowableUnitMaximums` | -1 each | Per-unit limits. |
| `DropshipNFixedUnits` (N = 1..3) | `DropshipLoadout.Dropship(N-1).FixedUnits` | none | Pre-placed units that cannot be sold or moved to another dropship. |
| `DropshipNInitialUnits` (N = 1..3) | `DropshipLoadout.Dropship(N-1).InitialUnits` | none | Pre-placed, free, sellable units; used once. |
| `DropshipCarriers` | `DropshipLoadout.Carriers` | the team's dropship | Aircraft per dropship, in order. |
| `DropshipCarrierSizeLimit` | `DropshipLoadout.Carriers.SizeLimit` | none | Capacity per carrier (units' `Size=`); too-large units cannot be placed there (violet frame). |

VERA numbers dropships from 1, so `Dropship1FixedUnits` is the first one.
Phobos numbers them from 0.

### Online and screen type (VERA only)

These keys are read from `[General]` only, except `DropshipTheme`, which a
country or side section may set too.

| VERA key | Default | Meaning |
| --- | --- | --- |
| `DropshipType` | Modern | `Modern` (the full-window dark-glass layout; see [Modern style](#modern-style)), `Legacy` (the TS hangar art fitted to the window; `Classic` is still accepted), or `Sidebar` (the side's sidebar art; see [Sidebar style](#sidebar-style)). Case-insensitive; an unknown value uses `Modern`. `Remastered` is still accepted for `Modern`. When `DropshipType` is absent, an old `DropshipStyle=Legacy`, `Classic`, `Sidebar`, `Modern` or `Remastered` is read as the screen type. |
| `DropshipStyle` | Auto | Modern look and backdrop: `Auto`, `Flightline`, `CoastalAirbase`, `SignalCorps`, `RedAlert`, `WinterDepot`, `Dominion`, `PsiGrid`, `CliffsideDock`, `TransportHarbor` or `Hangar` (see [Modern styles and backdrops](#modern-styles-and-backdrops)). `Auto` picks by the player's side; unknown values use `Hangar`. `Legacy` and `Sidebar` ignore it. `DropshipRemasteredTheme` is the older look key, still accepted when `DropshipStyle` is absent. |
| `DropshipTheme` | Auto | Opening music theme only; it never chooses a look. Absent, empty or `Auto` plays the active edition's `LOADING` music. Any other value names a music track from the active edition's theme file (RA2 Mode `THEME.INI`, Yuri's Revenge `THEMEMD.INI`), for example `Grinder`. |
| `DropshipDelivery` | Default | `Default`, `Trigger`, `Paradrop` or `Chrono`: how the loadout reaches the battle (see [How the loadout arrives](#how-the-loadout-arrives)). |
| `DropshipWait` | Countdown | `Countdown` ends the wait when everyone is ready or the timer runs out; `All` has no time limit for a player who chooses alone (campaign, skirmish); with several players it works as `Countdown`. |
| `DropshipCountdown` | 60 | Real seconds to choose, 5 to 300. |
| `DropshipStartCountdown` | 5 | Real seconds for the 5-4-3-2-1 before battle, 0 to 10; 0 skips it. |

### Look and sound

| VERA key | PR 2270's name | Default |
| --- | --- | --- |
| `DropshipPalette` | `DropshipLoadout.Palette` | `DROPSHIP.PAL` |
| `DropshipBackground` / `DropshipBackgroundPCX` | `.Background` / `.BackgroundPCX` | `DROP000n.SHP` / none. `DropshipBackground` takes an SHP (with `DROPSHIP.PAL`) or a PNG/WebP (full colour); `%d` is the dropship count. PCX wins. |
| `DropshipHangarScale` | none | `Auto` (largest whole factor that fits); `1` through `4` caps it in Sidebar style |
| `DropshipUpArrow`, `DropshipUpArrowLocation` | `.UpArrow`, `.UpArrowPCX`, `.UpArrowLocation` | `DROPUP.SHP`, none, under the list |
| `DropshipDownArrow`, `DropshipDownArrowLocation` | `.DownArrow`, ... | `DROPDOWN.SHP`, none, under the list |
| `DropshipTitle`, `DropshipTitleLocation` | `.Loadout`, `.LoadoutPCX`, `.LoadoutLocation` | `LOADOUT.SHP`, none, `45,2` |
| `DropshipContinueLocation` | none | `142,383`, the corner of the "Press SPACE" hint rectangle |
| `DropshipPilotLight`, `DropshipPilotLightLocation` | `.PilotLit`, `.PilotLitPCX`, `.PilotLitLocation` | `PILOTLIT.SHP`, none, `284,151` |
| `DropshipRowLights`, `DropshipRowLightLocation1..4` | `.DGreenList`, `.DGreenListPCX`, `.DGreenAnimationsCount`, `.DGreenLocationN` | `DGREEN1..4.SHP`, none, 4, `371,10` + 50 per row |
| `DropshipListCameoLocation1..8` | `.SidebarCameosCount`, `.SidebarCameoLocationN` | 8, the TS grid |
| `DropshipSlotLocation1..15`, `Dropship1SlotLocation1..5` (per dropship) | `.DropshipCameosCount`, `.DropshipN.CameosCount`, `.CameoLocationM`, `.DropshipN.CameoLocationM` | 5, the TS layout |
| `DropshipTheme` | `.Theme` | the active edition's `LOADING` music when absent, empty or `Auto`. Otherwise the screen's opening music theme, a track name from the active edition's theme file. It never chooses a look; use `DropshipStyle` for that (see [Modern styles and backdrops](#modern-styles-and-backdrops)) |
| `DropshipStartEVA` | `.StartEVA` | none |
| `DropshipBuySound`, `DropshipSellSound`, `DropshipArrowSound`, `DropshipDragSound`, `DropshipDropSound` | `.BuyClickSound`, `.SellClickSound`, `.ArrowsClickSound`, `.StartingDragDropSound`, `.EndingDragDropSound` | `GenericClick`, `SellSound`, `GUITabSound`, none, none |

For the Legacy loadout screen, `DropshipBackground=` may name an SHP with
`DROPSHIP.PAL` or a full-colour PNG/WebP; `%d` expands to the dropship count.
An unreadable picture falls back to `DROP000n.SHP`. Sidebar takes the same
keys for its hangar, beside the game's sidebar. Modern uses its own built-in
backdrop.

### Texts

The screen speaks the game's language. A mod may write its own words in its
string table: `TXT_DROPSHIP_CREDITS` (`%d` is the money),
`TXT_DROPSHIP_START_MISSION` (the "Press SPACE" line), `TXT_DROPSHIP_CONTINUE`,
`TXT_DROPSHIP_AVAILABLE` and `TXT_DROPSHIP_COST`, PR 2270's names.

### Not planned for now

The loadout is for the start of a game only. These PR 2270 features get no
VERA name for now: the superweapon keys (`OpenWindow`, `Launch`, `Carrier`,
`PersistentCargo`, `VeteranLevel`, `PreloadCargo` and the per-superweapon
overrides), `RememberPurchasedCargo`, trigger action 900 (open the screen
again), and VERA versions of action 901. The Phobos action 901 already ported
stays as it is, behind the Phobos switch.

The stock rules digest stays the same: a game that sets none of these keys
reads exactly what it reads today.
