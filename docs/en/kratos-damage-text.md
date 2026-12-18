---
layout: default
title: "Damage text"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Damage text

Kratos shows rolling damage and repair numbers over a damaged object, configured
globally in `[AudioVisual]`, per `InfDeath` value, and per warhead section:

```ini
[AudioVisual]
DamageText.Hidden=no
DamageText.Color=252,0,0
DamageText.Detail=yes
DamageText.RollSpeed=1
DamageText.Duration=75
DamageText.4.Color=255,128,0

[HE]
DamageText.Detail=no
DamageText.Rate=10
DamageText.Damage.Color=255,0,0
DamageText.UseSHP=yes
DamageText.Damage.SHP=pipsnum.shp
```

- `[AudioVisual] DamageText.*` is the global value; `DamageText.<InfDeath>.*`
  layers on top for one `InfDeath=` value (missing means `0`); the warhead's own
  `DamageText.*` keys override both. Each layer first reads the generic keys into
  both states, then applies `Damage.` or `Repair.` overrides. `DamageText.Hidden=yes`
  on the audio-visual group disables the feature for the whole game.
- A positive committed damage draws `-N` in the `Damage` state (default colour
  `252,0,0`); healing draws `+N` in the `Repair` state (default `0,252,0`).
- `Detail=` (default yes) creates one label per hit; with `Detail=no`, hits from
  the same target, warhead and state accumulate per target until `Rate=` frames
  have passed, then show the total at the target's current position. `Rate=`
  defaults to `0`.
- `XOffset=` (`-15,15`), `YOffset=` (`-12,12`, with the native extra 15 px upward
  shift), `RollSpeed=` (`1`) and `Duration=` (`75`) control spawn jitter, rolling
  speed and lifetime in frames.
- Text mode uses `Color=`, `ShadowOffset=` (`1,1`), `ShadowColor=` (`82,85,82`),
  and draws with the retail GAME.FNT atlas. `UseSHP=yes` (default no) draws digit
  and operator cells from `SHP=` (default `pipsnum.shp`), using `ImageSize=` (default
  `5,8`) for advance and `ZeroFrameIndex=` for the first frame (`30` for Damage,
  `0` for Repair). `NoNumbers=yes` hides plain numeric labels.
- The extended status sheets (`HIT`, `MISS`, `CRIT`, `GLANCING`, `BLOCK`) accept
  `SHP=` and `Index=` keys (default `pipstext.shp`, frames `1`, `2`, `3`, `4`, `5`;
  Repair `HIT` is `0`). They are parsed and have a draw path for long-text labels;
  since the long-text producer is not ported yet, those status SHPs are not preloaded.
- The local KratosPP source also reads `PrintOffset=`, `Align=`, `Wrap=`,
  `MaxFrameIndex=`, and `IsHouseColor=`. Those keys are accepted and stored; the
  rolling-number path does not use them. Normalised custom SHP files are loaded
  during match loading with the shared `palette.pal`.

RESIDUAL: spawn offsets use a deterministic presentation-only LCG rather than
Kratos' per-process `std::mt19937` seeded from `std::random_device`, so individual
jitter values can differ from Kratos (it never draws from the simulation RNG).
Label lifetime follows the native frame clock, and each rendered
frame runs one visibility check (lifetime, screen bound, and player fog;
observer views skip the player fog check); labels outside the bound or newly under
shroud are deleted when that check fails, and drawing is clipped above the bottom
34-pixel strip. That check and the roll follow `GScreenClass_Render_Late` once per
rendered frame, so labels keep rolling over the chrono superweapon screen and while
paused. A `Detail=no` aggregate with `Rate=0` flushes at the end of the
damage tick (native `OnUpdate` ordering may defer it to the next frame). SHP
labels and bitmap labels are drawn in separate passes, so labels of different
modes can swap draw order when they overlap. `HIT`, `MISS`, `CRIT`, `GLANCING`
and `BLOCK` text producers live in Kratos' damage-reaction state, which is not
yet ported, so damage and repair currently produce numeric labels only (and those
status SHPs are not preloaded); Kratos' `SkipDrawDamageText` flag (`DestroySelf`)
also has no VERA hook yet.