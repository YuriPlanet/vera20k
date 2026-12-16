---
layout: default
title: "Optional Phobos local-only screen shake"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos local-only screen shake

Every VERA20K build contains this Phobos feature. The game's Phobos switch
turns it on when the rules, mode or map hold `ShakeIsLocal` in `[General]` or
on a warhead listed in `[Warheads]`, or `[General] Phobos=yes`. With the
switch off, a warhead's shake writes play on every detonation as in gamemd.

```ini
[General]                  ; rulesmd.ini
ShakeIsLocal=false         ; boolean, default no

[SOMEWARHEAD]              ; a [Warheads] entry
ShakeIsLocal=              ; boolean, defaults to [General]
```

The warhead key is a Phobos `Nullable<bool>`: `yes` and `no` override the
global, while an empty, `none` or invalid value leaves it to `[General]`.
When the effective value is yes, a detonation whose impact point is outside
the local tactical view skips the screen-shake block entirely, including its
Main RNG axis draws; damage, animations and other detonation effects still
run. Visibility matches native `TacticalClass::CoordsToClient`: the tactical
battlefield rectangle padded by 360 pixels left and right and 180 pixels up
and down, with inclusive edges. When the effect is yes and the point is in
that padded view, the shake plays normally. Headless simulation has no local
camera and treats every point as visible.

## Native sites

- `BulletClass_DetonateAtCoord` (`0x004690B0`) normally reads the warhead's
  `ShakeXlo`/`ShakeXhi` and `ShakeYlo`/`ShakeYhi` pairs at
  `0x004690CE..0x0046912B`, drawing each nonzero axis through `RandomRanged`
  (`0x0065C7E0`) on `g_MainRng` (`0x00886B88`), X before Y.
- Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`, hook `0x6`) first runs the
  warhead trigger-condition check (a failure returns `GoToExtras=0x469AA4`).
  It then asks `TacticalClass::CoordsToClient` whether the impact coordinate
  is visible. If the effective `ShakeIsLocal` is true and the point is hidden,
  it returns `SkipShaking=0x469130`, skipping the shake block (and both Main
  RNG draws) while resuming the ordinary detonation body.
- `RulesExt::ShakeIsLocal` (`[General]`, default false) and
  `WarheadTypeExt::ShakeIsLocal` (`[Warhead]`, nullable) are read by
  `src/Ext/Rules/Body.cpp` and `src/Ext/WarheadType/Body.cpp`, and the hook lives
  in `src/Ext/Bullet/Hooks.DetonateLogics.cpp`.

## Where VERA20K owns it

- `rules/warhead_type.rs`: the per-warhead nullable `ShakeIsLocal`.
- `rules/ruleset/general.rs`: `[General] ShakeIsLocal`.
- `rules/ruleset/country_side.rs`: `RuleSet::shake_is_local_for`, which
  falls back from the warhead to the global and requires the Phobos switch.
- `app/input/camera.rs`: `local_tactical_view` builds the current battlefield
  rectangle in world pixels at the view's zoom; `TacticalAdmission::of_state`
  and the tick driver share it, and the tick driver copies it onto the
  simulation before each tick through `Simulation::publish_local_tactical_view`.
- `sim/combat/state.rs`: `LocalTacticalView::contains_world_point` owns the
  native padded, inclusive visibility test; `projection_admitted` delegates to
  it.
- `sim/combat/world_receiver.rs`: the detonation shake block checks
  `local_view_shows_coord` before drawing either axis.