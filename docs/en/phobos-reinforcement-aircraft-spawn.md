# Optional Phobos reinforcement aircraft spawn settings

This port lets an `AircraftType` place a spy plane, paradrop plane or Boris
airstrike aircraft a fixed distance from its target, at an authored height, and
facing its target, and lets reinforcement aircraft choose which map edge they
enter from and retreat to. It is in every build and switches on from the keys
below; `[General] Phobos=` and the player's setting stay the master switches, so
a game without the keys keeps the retail edge placement and north facing.

```ini
[General]
AircraftSpawnFromEdge=owner   ; owner|closest|random
AircraftRetreatToEdge=owner   ; owner|closest|random

[AircraftType]
SpawnFromEdge=                ; owner|closest|random, defaults to the global
RetreatToEdge=                ; owner|closest|random, defaults to the global
SpawnDistanceFromTarget=      ; double, cells from the target; negative reverses
SpawnHeight=                  ; integer leptons, overrides FlightLevel
```

`owner` uses the house's `Edge=` (else its waypoint edge), `closest` picks the
side nearest the target, and `random` picks one of the four sides. `closest`
scatters the target cell by a `[-5, 5]` X/Y offset before choosing, so several
planes sent to one target do not overlap; `random` draws the side, then runs the
stock edge scan. Both globals default to `owner` and are read as
`Valueable<EdgeType>`: only `owner|closest|random` are accepted, and every
other text, including `none`, `<none>` and `<default>`, keeps the earlier
rules layer's value instead of resetting it. The type keys are nullable, and
`none` or `<default>` clears them back to the global.

`SpawnDistanceFromTarget` is measured from the `PickEdgeCell` result through the
target, so a positive value sits between the target and the picked edge and a
negative value lands on the opposite side. Without the key the plane still
spawns at the picked edge cell. `SpawnHeight` replaces the type's
`FlightLevel` after Unlimbo; without it the effective flight level is kept.
Both keys are nullable and Aircraft-only, and either one alone turns Phobos on.

Phobos implements this in `AircraftExt::PlaceReinforcementAircraft`
(`src/Ext/Aircraft/Body.cpp`): it replaces the edge coordinate with
`GeneralUtils::CalculateCoordsFromDistance`, sets the Unlimbo direction toward
the target, calls `SetHeight`, then sets `PrimaryFacing` toward the target.
`AircraftExt::PickEdgeCellForPlane` applies the edge mode before placement. Its
House hooks call it from the spy-plane (`0x65EB8D`), airstrike (`0x65E997`) and
paradrop (`0x65E73A`) placement paths, with edge selection at `0x65EB17`,
`0x65E881` and `0x65E6DB`; Mission_Retreat's `0x415A7A` uses `RetreatToEdge`.
The Ares paradrop hook in `src/Misc/Hooks.Ares.cpp` shares the same helper.

## Where VERA20K owns it

- `rules/object_type.rs` — the four nullable Aircraft fields.
- `rules/object_type/reader.rs` — `read_phobos_nullable_leptons` for the
  distance, `read_phobos_nullable_int` for the height, and
  `read_phobos_nullable_with` plus `AircraftEdgeMode::parse` for the edges.
- `rules/ruleset/general.rs` — `AircraftSpawnFromEdge` and
  `AircraftRetreatToEdge`, defaulting to `Owner`.
- `rules/ruleset/lookup.rs` — `aircraft_edge_mode` merges the type override and
  the global.
- `sim/world/edge_cell.rs` — `find_aircraft_edge_cell`: `Owner` is the stock
  scan, `Closest` scatters the reference then picks the nearest side, and
  `Random` draws a side index first.
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn`, which
  resolves the target, computes the distance coordinate through the retail
  sine/cosine table, and returns the Unlimbo facing and post-Unlimbo facing.
- `sim/aircraft/retreat_mission.rs` — Mission_Retreat uses `RetreatToEdge`, with
  the aircraft's current cell as the reference.
- `sim/superweapon/paradrop.rs` and `sim/world/airstrike_aircraft.rs` — the
  shared callers for spy planes, paradrops and airstrikes.
- `rules/ruleset/config_hash.rs` — `phobos-reinforcement-aircraft-edge-v1`
  hashes the new edge keys; `phobos-reinforcement-aircraft-spawn-v1` keeps its
  old shape.

## Compatibility notes

- The distance uses the retail sine/cosine table and x87 truncation, not
  Phobos' C++ `Math::cos`/`Math::sin`; a coordinate can differ by a lepton
  where the two rounding paths disagree.
- The height and target facing are applied after a successful Unlimbo. A
  refused Ares plane stays in limbo, as the stock path leaves it.
- `RetreatToEdge` owns only Mission_Retreat's edge choice. The spy plane's own
  Overfly still heads for the side opposite its house waypoint edge, because
  Phobos does not hook that path either.
- `closest` without a reference cell falls back to `owner` and spends no
  scatter draws.
