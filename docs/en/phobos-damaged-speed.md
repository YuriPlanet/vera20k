---
layout: default
title: "Optional Phobos damaged speed"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos damaged speed

VERA20K ports Phobos's global and per-type `DamagedSpeed`. It replaces the
hard-coded `0.75` multiplier that Drive and Ship apply after their terrain and
slope stages while a mover is at or below `[AudioVisual] ConditionYellow`.
Every build contains the code, and the runtime Phobos switch decides whether
the keys play.

```ini
[General]                       ; rulesmd.ini
DamagedSpeed=0.75               ; float, default 0.75, maximum 1.0

[VehicleTypes]
0=MTNK

[MTNK]                          ; rulesmd.ini, optional override
DamagedSpeed=0.75               ; float; absent inherits [General]
```

The stock test is inclusive: a mover sitting exactly on
`ConditionYellow` (retail `50%`) already receives the multiplier. A value above
`1.0` is clamped to `1.0`, so this setting cannot make a damaged mover faster
than its undamaged speed. A non-finite value is refused and keeps `0.75`; a
negative finite value is retained, as Phobos itself has no lower bound.

`DamagedSpeed` is only a multiplier. It does not change the health check, the
terrain or slope stages, or the Drive/Ship acceleration and braking model. The
same `0.75` default means a game without the key keeps the original result.

## Where it applies

Only the Drive and Ship movement paths reach the damaged-speed stage. Infantry,
aircraft, hover and other locomotor families do not consume the value. Phobos
holds the per-type key on `UnitTypeExt`, so a `[VehicleTypes]` section carries
it; a key repeated on another family is ignored and does not switch Phobos on.

The multiplier is the last operation on the requested speed. It is not followed
by a combined `1.0` clamp, so a downhill request can stay above `1.0`, exactly as
the original `fmul` leaves it. It never moves the vehicle faster than its full
speed on flat ground, though: the original setter caps the applied fraction at
`1.0` before each step is paid.

## Native hooks

Phobos hooks the native damaged-mover multiply in both locomotion classes:

| Locomotor | Hook | Replaces |
| --- | --- | --- |
| Drive | `0x004B3DF0` | the stock `fmul` and its `0.75` operand, then resumes at `0x004B3DF6` |
| Ship | `0x006A343F` | the same native multiply, then resumes six bytes later |

The hook reads the linked `UnitExt`'s `Nullable<double>` and falls back to
`RulesExt::Global()->DamagedSpeed`. Phobos reads the global in
`RulesExt::LoadFromINIFile` (`RulesClass_Addition`, `0x668BF0`), so each rules
addition can replace the prior scalar; the constructor default is `0.75`. The
type reader has the same binary32 `Parser<double>` behavior as Phobos, so an
authored `0.4` is widened from `0.4f32`, not parsed as a binary64 literal.

## Where VERA20K owns it

- `rules/native_processing` keeps the layers ordered. `ObjectType::read` reads
  `DamagedSpeed` through `phobos_read` and `read_phobos_nullable_double`;
  `GeneralRules::damaged_speed` reads `[General]` through the same scalar
  reader. Either key alone marks the game as Phobos.
- `rules/ruleset/general.rs` owns the global value (default `0.75`);
  `rules/object_type.rs` owns the nullable type value. Both pass through
  `rules/phobos_damaged_speed.rs`, which applies the `1.0` upper bound.
- `rules/ruleset/country_side.rs` resolves the effective multiplier:
  `RuleSet::damaged_speed_for` returns the type value, then the global value,
  then stock `0.75`; with Phobos off it always returns stock `0.75`.
- `sim/movement/track_speed.rs` and `sim/movement/track_fresh.rs` carry the
  resolved value into the fresh-track target computation.
  `sim/pathfinding/terrain_speed.rs` applies it after terrain and slope, so the
  Drive and Ship paths share one owner.
- `rules/ruleset/config_hash.rs` includes the global value and any per-type
  override, so a multiplayer room cannot mix games with different answers.
- Tests cover the rules lookup, the Phobos-off path, the upper clamp, and the
  fresh Drive target with both a type override and a global fallback.

## Compatibility notes

- Phobos reads the global scalar on each `RulesClass_Addition` and the type
  value when its class is read. VERA20K resolves the effective rules after the
  mode and map layers, following its layered rules model. A later layer that
  sets a value reaches both; layers that only repeat or omit it retain the
  effective scalar. The remaining difference is the layer replay itself, not
  the gameplay formula.
- The per-type key is read only on `[VehicleTypes]` sections, matching Phobos's
  `UnitTypeExt`; other families keep it unset even when a shared file repeats
  the key. Only Drive and Ship movement consumes the value, so the reader stays
  uniform and adds no simulation state.
- Non-finite values are not a documented Phobos input. VERA20K refuses them and
  keeps `0.75` so external data cannot put a non-finite multiplier into the
  deterministic movement chain.
