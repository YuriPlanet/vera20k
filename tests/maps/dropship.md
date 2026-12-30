# Dropship loadout test map

`tests/maps/dropship.map` is the Tiberian Sun dropship loadout scene. Its
`[Basic]` keys open the loadout screen before the first frame, and two timed
triggers bring a dropship with each loadout. See
[the mapper's guide](../../docs/en/dropship-loadout.md) for the keys.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/dropship.map --size 80 --starts 2 --dropship
```

Run it:

```powershell
python -m tools.run_test_map dropship --interactive
```

The map runs in the default Modern style. Add `[General] DropshipType=Legacy`
to the map to exercise the TS hangar presentation with the same picks and
timed arrivals; see [the style guide](../../docs/en/dropship-loadout.md#modern-style).

## Scene

| Key or object | Value |
| --- | --- |
| `StartingDropships` | `2` (ten slots) |
| `AllowableUnits` | `E1,E2,GGI,MTNK,HTNK,FV` |
| `AllowableUnitMaximums` | `3,3,2`: GI and Conscript 3, Guardian GI 2, the rest unlimited (padded) |
| `DropshipLoadout.Money` | `6000`, a budget separate from the house's money |
| `VDROP` | `IsDropship=yes`, `Passengers=5`, Nighthawk art (`SHAD`) |
| `TTDS`, `TTDB` | `<Player @ A>`'s and `<Player @ B>`'s teams: one `VDROP` each, from waypoint 10, script move to waypoint 8 (A) or 9 (B) then unload |
| `RDS1`, `RDS2` | elapsed 3 s and 40 s: action 7, reinforce `TTDS` and `TTDB` |
| `AMCV` | the human player's, six cells left of start 0 |

Waypoints 8 and 9, the landing cells, are six cells right of starts 0 and 1
(waypoints 0 to 7 are start positions). Both teams' own waypoint is 10, on the top edge away from both bases: action 7
creates a team at that waypoint, so a team starting at the other player's
start would appear over the enemy base and be shot down in a skirmish.

## Expected result

1. The loadout screen opens before the battlefield, with a visible cursor and
   the credits at 6000. Only the listed units the player's country owns show.
2. Three GIs are accepted and a fourth GI is refused; the Guardian GI stops
   at two, and credits never go below 0. Right-clicking a filled slot sells it
   back; a left click only selects it.
3. Space, Enter or Continue starts the five-second start countdown, then the
   match. The house's own money is unchanged (the budget is separate).
4. After 3 seconds a dropship flies in with the first five picks, lands at
   waypoint 8 for player A (waypoint 9 for player B), unloads them all and
   leaves; after 40 seconds the second one brings picks six to ten. Units
   bought up to their maximum ride too.
5. With fewer than six picks, the second trigger brings nothing.
