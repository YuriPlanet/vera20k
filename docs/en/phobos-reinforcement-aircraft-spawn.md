# Optional Phobos reinforcement aircraft spawn settings

This port lets an `AircraftType` place a spy plane, paradrop plane or Boris
airstrike aircraft a fixed distance from its target, at an authored height, and
facing its target. It is in every build and switches on from the keys below;
`[General] Phobos=` and the player's setting stay the master switches, so a
game without the keys keeps the retail edge placement and north facing.

```ini
[AircraftType]
SpawnDistanceFromTarget=   ; double, cells from the target; negative reverses
SpawnHeight=               ; integer leptons, overrides FlightLevel
```

`SpawnDistanceFromTarget` is measured from the `PickEdgeCell` result through the
target, so a positive value sits between the target and the picked edge and a
negative value lands on the opposite side. Without the key the plane still
spawns at the picked edge cell. `SpawnHeight` replaces the type's
`FlightLevel` after Unlimbo; without it the effective flight level is kept.
Both keys are nullable and Aircraft-only, and either one alone turns Phobos on.

Phobos implements this in `AircraftExt::PlaceReinforcementAircraft`
(`src/Ext/Aircraft/Body.cpp`): it replaces the edge coordinate with
`GeneralUtils::CalculateCoordsFromDistance`, sets the Unlimbo direction toward
the target, calls `SetHeight`, then sets `PrimaryFacing` toward the target. Its
House hooks call it from the spy-plane (`0x65EB8D`), airstrike (`0x65E997`) and
paradrop (`0x65E73A`) placement paths; the Ares paradrop hook in
`src/Misc/Hooks.Ares.cpp` shares the same helper.

## Where VERA20K owns it

- `rules/object_type.rs` — the two nullable fields, read for `AircraftTypes`
  only.
- `rules/object_type/reader.rs` — `read_phobos_nullable_leptons` for the
  distance and `read_phobos_nullable_int` for the height.
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn`, which
  resolves the target, computes the distance coordinate through the retail
  sine/cosine table, and returns the Unlimbo facing and post-Unlimbo facing.
- `sim/superweapon/paradrop.rs` and `sim/world/airstrike_aircraft.rs` — the
  shared callers for spy planes, paradrops and airstrikes.
- `rules/ruleset/config_hash.rs` — `phobos-reinforcement-aircraft-spawn-v1`
  hashes authored values in a Phobos game.

## Residuals

- The distance uses the retail sine/cosine table and x87 truncation, not
  Phobos' C++ `Math::cos`/`Math::sin`; a coordinate can differ by a lepton
  where the two rounding paths disagree.
- The height and target facing are applied after a successful Unlimbo. A
  refused Ares plane stays in limbo, as the stock path leaves it.
- No key changes the picked edge itself; the existing edge draws and the Ares
  away-from-edge fallback for a targetless plane remain.
