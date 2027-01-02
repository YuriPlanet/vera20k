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

[AIRCRAFT]                       ; AircraftType
LandingAnim=                     ; explicit animation, wins over the three above
CrashSpin.Multiplier=1.0         ; visual spin-rate multiplier, default 1.0
```

## Landing animations

Retail Fly's landing callback plays only two hard-coded names: `DROPLAND` for `IsDropship=yes`, otherwise `CARYLAND` for `Aircraft` types with `Carryall=yes`, otherwise nothing. The resolution order is now:

1. the AircraftType's own `LandingAnim`;
2. `IsDropship=yes` uses `[AudioVisual] DefaultLandingAnim.Dropship`;
3. `Aircraft` with `Carryall=yes` uses `[AudioVisual] DefaultLandingAnim.Carryall`;
4. everything else uses `[AudioVisual] DefaultLandingAnim`, or plays nothing when unset.

The name must exist in `[Animations]`/ART. A name the catalog does not hold counts as unset, so a typo still falls through to `DROPLAND`/`CARYLAND`; it does not suppress the fallback. `<default>` and `none`/`<none>` clear the corresponding key; an empty value keeps the API's unset state. With Phobos off, neither the type key nor the three global custom values participate; retail `DROPLAND`/`CARYLAND`/nothing remains.

## Crash-spin multiplier

`CrashSpin.Multiplier` scales only the two visual angular rates written by `FootClass::Crash`. Phobos hook `0x4DECBB` multiplies the multiplier into the double product before the f32 store chop when it is positive; this port does the same inside `spin_rate`, before the store. Above `1.0` spins faster, below `1.0` slower, with no extra upper bound.

For a value `<= 0`, Phobos replaces the whole spin block with `SkipGameCode`: neither the three Scenario draws nor `RockingState` happen. This port follows that rule, so zero or negative is not merely “stop spinning”; it changes the later random stream. That is Phobos's behaviour and cannot be combined with “visual only, no random-stream change”.

Ares `CrashSpin=no` still wins: when it suppresses the spin those two rates are never produced, so the multiplier has nothing to scale. The multiplier applies only while the object's current `Locomotor` is `Fly`; `Crashable=` vehicles and other crash paths keep retail.

## VERA20K ownership

- `rules/object_type.rs`, `rules/object_type/reader.rs` — per-AircraftType `LandingAnim` and per non-building TechnoType `CrashSpin.Multiplier`.
- `rules/ruleset/general.rs` — the three `[AudioVisual]` landing defaults.
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`; Phobos off returns retail, and names are checked against the anim catalog.
- `sim/world/fly_landing.rs` — the landing callback consumes the resolved animation name.
- `sim/world/crash.rs` — applies the multiplier in the double stage; `<=0` skips the whole spin block and its three draws.

## Compatibility notes

- Unknown animation names now fall back with Phobos `AnimTypeClass::Find` semantics instead of only logging at debug level.
- A positive multiplier leaves Crash's random stream unchanged; `<=0` skips the three draws and changes later draws and the state hash, as Phobos does. The same rules still replay consistently; different Phobos settings are separated by the rules/switch.
- These keys add no separate config-hash marker; multiplayer still compares the whole rules file, and a single key opens Phobos for that game.
