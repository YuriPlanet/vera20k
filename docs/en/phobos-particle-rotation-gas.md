---
layout: default
title: "Fire particle aim and gas drift"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Fire particle aim and gas drift

Two Phobos particle keys: one decides whether a Fire particle system follows
its owner's turning body, the other sets how far a gas particle may drift.

```ini
[ParticleSystemType]
AdjustTargetCoordsOnRotation=yes  ; boolean, default yes

[ParticleType]
Gas.MaxDriftSpeed=2               ; integer, default 2 (Tiberian Sun used 5)
```

| Key | Default | Effect |
| --- | --- | --- |
| `[ParticleSystemType] AdjustTargetCoordsOnRotation` | `yes` | `no` keeps a Fire system's last location and aim while its owner turns |
| `[ParticleType] Gas.MaxDriftSpeed` | `2` | Absolute limit for each horizontal gas-drift word |

`Gas.MaxDriftSpeed=` belongs to the **particle** (`[ParticleType]`) named by
the system's `HoldsWhat=`, not to the particle system. Phobos reads it from
`ParticleTypeExt`; putting it in a `[ParticleSystemType]` section has no
effect.

## The native paths

`ParticleSystemClass::AI_Fire @ 0x0062F9A0` checks the owner's body rotation
and reaches `0x0062FA41` only while it turns. That block computes the aim point
along the owner's heading, stores it at system `+0xD4`, and calls `SetLocation`
with the owner's FLH. It also sets the "aim swung" byte that lets the spawn
cadence run every third frame. Phobos'
`ParticleSystemClass_FireAI_TargetCoords` hook at `0x0062FA41` jumps to
`0x0062FBAF` when the key is `no`, skipping all of it: the system keeps its
last location, aim and normal `SpawnFrames=` cadence.

`ParticleClass::Gas_AI @ 0x0062BD50` rolls a drift only when
`Random() % 8 == 0`, then adds `-1..=1` to one axis and clamps both axes. The
native bounds are the literal `-2` and `2` at `0x0062BE0C` and `0x0062BE2B`.
Phobos' `ParticleClass_Gas_AI_DriftSpeed` hook at `0x0062BE30` replaces those
bounds with `-Gas.MaxDriftSpeed` and `Gas.MaxDriftSpeed`. It checks `> max`
first and `< -max` second; the native code checks the lower bound first, which
only differs for a negative value.

## Where VERA20K owns it

- `rules/particle_system_type.rs`: `adjust_target_coords_on_rotation`.
- `rules/particle_type.rs`: `gas_max_drift_speed`.
- `rules/ruleset/lookup.rs`: the Phobos-switched resolvers
  (`particle_system_adjust_target_coords_on_rotation`,
  `particle_gas_max_drift_speed`); with Phobos off they answer the stock
  `yes`/`2`.
- `sim/particles/fire.rs`: `tick_system_with` applies the sweep only when the
  resolver says yes.
- `sim/particles/gas.rs`: `roll_drift` clamps with the resolver's limit, using
  the native ordered bounds checks rather than `i32::clamp`.
- `rules/ruleset/config_hash.rs`: the `phobos-particle-settings-v1` part, added
  only when a non-default key is authored.

## Compatibility notes

- A negative `Gas.MaxDriftSpeed=` keeps Phobos' ordered checks (`> max` first,
  then `< -max`), so the effective range inverts. VERA mirrors that instead of
  rejecting the value, as Phobos does.