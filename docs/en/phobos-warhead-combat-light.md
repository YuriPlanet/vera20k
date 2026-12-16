---
layout: default
title: "Warhead flash rules and combat lights"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Warhead flash rules and combat lights

These Phobos keys control the combat light a warhead creates: the minimum game
detail level, whether colored flashes obey it, a random creation chance, and a
black flash. They are read in every build and switch on with the Phobos switch.

```ini
[AudioVisual]                 ; rulesmd.ini
CombatLightDetailLevel=0      ; integer, default 0
CombatLightDetailLevel.CheckColored=no ; boolean, default no

[YOURWARHEAD]                 ; a [Warheads] entry
CombatLightDetailLevel=       ; integer, defaults to [AudioVisual]
CombatLightDetailLevel.CheckColored= ; boolean, defaults to [AudioVisual]
CombatLightChance=1.0         ; float or percent, default 1.0
CLIsBlack=no                  ; boolean, default no
```

| Key | Default | Effect |
| --- | --- | --- |
| `[AudioVisual] CombatLightDetailLevel` | `0` | Lowest game detail level at which a `Bright=yes` flash may be created |
| `[AudioVisual] CombatLightDetailLevel.CheckColored` | `no` | Whether flashes with color-disable flags also obey that detail threshold |
| `[Warhead] CombatLightDetailLevel` | inherits | Per-warhead override; `none` or empty inherits the global |
| `[Warhead] CombatLightDetailLevel.CheckColored` | inherits | Per-warhead override; `none` or empty inherits the global |
| `[Warhead] CombatLightChance` | `1.0` | Fraction of flashes created; `50%` and `0.5` mean the same |
| `[Warhead] CLIsBlack` | `no` | Replace the flash's color flags with `SpotlightFlags::NoColor` (the Iron Curtain black flash) |

## Phobos hook and VERA20K ownership

Phobos `DoFlash_CombatLightOptions` hooks `0x48A62E` inside `Flash` (`0x48A620`),
continues at `0x48A668` and skips the flash at `0x48A6FA` (`src/Misc/Hooks.LightEffects.cpp`).
The hook replaces the stock FPS/detail check:

- It queries the FPS gate on every flash: with Ares on, Ares
  `DetailsCurrentlyEnabled` admits at `current >= 60 / clamp(GameSpeed, 1, 6)`
  and otherwise asks the native minimum; without Ares, `!Detail::ReduceEffects()`
  asks the native minimum only. The Ares arm short-circuits the native minimum
  query when the game-speed threshold is met. With Phobos off the stock gate is
  unchanged (`detail_level == 0` short-circuits and never queries the minimum).
- It admits the light when `detailThreshold <= detailLevel && fpsOK`, or when
  `!CheckColored && (originalFlags & 0xF) != 0`. The existing `Bright=yes` /
  forced-creation requirement then still applies.
- `CLIsBlack=yes` sets the stored color flags to `1` (`SpotlightFlags::NoColor`)
  after the admission test; the colored bypass above still reads the original
  flags.
- `CombatLightChance` is rolled before the FPS/detail query: with Phobos on and a
  non-null warhead, every flash consumes one `Randomizer::Global`
  (`main_rng::random_double`) draw and is skipped when
  `CombatLightChance < roll`. The default `1.0` still consumes the draw; a null
  warhead or Phobos off consumes none.

VERA20K owners:

- `rules/phobos_globals.rs` (`PhobosVisuals`): the two `[AudioVisual]` keys.
- `rules/warhead_type.rs`: the four warhead keys, read through `phobos_read`.
- `sim/combat/state.rs`: `CombatLightRequest::phobos_flash_chance_passes`; the
  draw itself runs in each flash-emitting simulation path, so it stays in the
  deterministic Main RNG stream rather than in presentation.
- `sim/combat/world_receiver.rs`, `sim/world/trigger_explosion.rs`,
  `sim/superweapon/`, `sim/world/disk_laser.rs`, `sim/world/ion_blast.rs`,
  `sim/world/voxel_anim_effects.rs`, `sim/anim_class/bounce.rs`,
  `sim/crates/effects.rs`, `sim/movement/per_cell.rs`,
  `sim/trigger_runtime/actions.rs`, `sim/hunter_seeker.rs`: the chance gate
  before each impact request emission.
- `app/presentation/combat_lights.rs`: the Phobos detail/colored/black
  admission and materialization.

The chance draw is presentation-affecting only in outcome, but it consumes the
simulation Main RNG at the flash's place in the simulation call order
(including the hunter-seeker `CallFollowUp::Light` point, after the queued
damage calls), matching Phobos' placement inside `Flash`; presentation only
reads the resulting request. `CombatLightChance`, `CLIsBlack`, the detail-level
keys, and the two `[AudioVisual]` defaults enter the multiplayer rules digest
while Phobos plays when their effective values differ from the constructor
defaults: global deviations use `phobos-warhead-combat-light-globals-v1`, and
per-warhead deviations use `phobos-warhead-combat-light-v1` (with
`CombatLightChance` hashed as its `f64` bits). Phobos games that leave these
keys at their defaults keep their earlier digest, and stock games keep theirs.