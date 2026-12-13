---
layout: default
title: "Optional Phobos landing animations and crash-spin multiplier"
lang: en
---

# Optional Phobos landing animations and crash-spin multiplier

Both behaviours apply only to `Locomotor=Fly` technos. Like `FlyNoWobbles`, they are present in every build and are switched on by the keys below; `[General] Phobos=` and the player's setting remain the master switch, and turning it off restores the retail behaviour.

```ini
[AudioVisual]
DefaultLandingAnim=              ; generic landing animation, none by default
DefaultLandingAnim.Dropship=     ; IsDropship=yes animation, default DROPLAND
DefaultLandingAnim.Carryall=     ; Carryall=yes animation, default CARYLAND

[SOMETECHNO]                     ; TechnoType
LandingAnim=                     ; explicit animation, wins over the three above
CrashSpin.Multiplier=1.0         ; visual spin-rate multiplier, default 1.0
```

## Landing animations

Retail Fly's landing callback plays only two hard-coded names: `DROPLAND` for `IsDropship=yes`, otherwise `CARYLAND` for `Aircraft` types with `Carryall=yes`, otherwise nothing. The resolution order is now:

1. the type's own `LandingAnim`;
2. `IsDropship=yes` uses `[AudioVisual] DefaultLandingAnim.Dropship`;
3. `Aircraft` with `Carryall=yes` uses `[AudioVisual] DefaultLandingAnim.Carryall`;
4. everything else uses `[AudioVisual] DefaultLandingAnim`, or plays nothing when unset.

With Phobos off, neither the type key nor the three global custom values participate; retail `DROPLAND`/`CARYLAND`/nothing remains. The INI store keeps no empty values, so `LandingAnim=` is the same as omitting the key and falls through to the next default.

## Crash-spin multiplier

`CrashSpin.Multiplier` scales only the two visual angular rates written by `FootClass::Crash`; it does not change the fall path, the crash decision or the three Scenario draws. Above `1.0` spins faster, below `1.0` slower, `0` stops the spin; a negative value is clamped to `0` and a value above `4` to `4`, so a bad configuration cannot push the simulation value out of range. Ares `CrashSpin=no` still wins: when it suppresses the spin those two rates are never produced, so the multiplier has nothing to scale. The multiplier applies only while the object's current `Locomotor` is `Fly`; `Crashable=` vehicles and other crash paths keep retail.

## VERA20K ownership

- `rules/object_type.rs`, `rules/object_type/reader.rs` — per-type `LandingAnim` and `CrashSpin.Multiplier`.
- `rules/ruleset/general.rs` — the three `[AudioVisual]` landing defaults.
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`; Phobos off returns retail.
- `sim/world/fly_landing.rs` — the landing callback consumes the resolved animation name.
- `sim/world/crash.rs` — applies the multiplier after the three draws and before writing `RockingState`.

## Residuals

- The animation name must still exist in `[Animations]`/ART; an unknown name only logs at debug level and never blocks the landing.
- The multiplier changes visual angular rates, not Crash's random stream, so it does not affect multiplayer sync or replays.
- These keys add no separate config-hash marker; multiplayer still compares the whole rules file, and a single key opens Phobos for that game.
