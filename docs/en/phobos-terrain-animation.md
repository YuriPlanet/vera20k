---
layout: default
title: "Animated terrain and terrain destruction effects"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animated terrain and terrain destruction effects

This Phobos feature is in every build. `AnimationLength=`, `DestroyAnim=` or
`DestroySound=` on a `TerrainTypes` entry is a Phobos read and opens that game's
Phobos switch. With the switch off, only a `SpawnsTiberium=yes` terrain type
runs the stock animation; other animated types stay on their first frame.

With it on, every `IsAnimated=yes` type animates. A non-spawner cycles through
its frames without performing the ore spread. In `rulesmd.ini`:

```ini
[TREE_ANIM]                        ; TerrainType
IsAnimated=yes                     ; stock animation gate
AnimationLength=17                 ; integer, frames; omitted = image Frames / 2
HasDamagedFrames=no                ; boolean; when yes, omitted default is Frames / 4
DestroyAnim=DUST,EXPLOSION         ; AnimType list; one is drawn at death
DestroySound=TERRDIE               ; VocClass entry played at death
```

`AnimationLength=` overrides the cycle length. Without it, the length is half
the image's frame count, or a quarter when `HasDamagedFrames=yes`. The reader
retains each field across every `TerrainTypeClass::ReadINI @ 0x0071DEA0` pass
through the hook at `0x0071E0A6`, so a later Rules, mode or map layer changes
only the keys it names. `DestroyAnim=` is a list: each pass replaces it with the
registered AnimTypes it names, and an unknown name is skipped. `DestroySound=`
uses the live Voc registry; `none` / `<none>` clears it, while an unknown
nonblank name retains the previous entry.

`TerrainClass_AI_Animated @ 0x0071C84D` replaces the stock body up to
`0x0071C8D5`. The original reaches its animation only for a spawner; Phobos
enters for every `IsAnimated` type, resets the stage at `AnimationLength` and
then spreads ore only when `SpawnsTiberium=yes`. VERA keeps the stock reset for
the switch-off path and the Phobos cycle for the switch-on path. A spawner still
uses its `SpawnsTiberium.*` fields; a plain tree only changes frames.

On death, the standard `TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C` path
calls `PlayDestroyEffects`: `DestroySound=` first, then one list entry chosen by
`ScenarioClass::Random.RandomRanged(0, size - 1)`, so the draw is part of the
scenario's deterministic RNG stream. An empty list draws no animation.

## Residuals

- `HasDamagedFrames=yes` changes the default cycle length only. Phobos' damaged
  frame offset and its crumbling-frame arm (`TerrainClass_Draw_PickFrame @
  0x0071C1FE` and `TerrainClass_AI_Crumbling @ 0x0071C812`) are not ported;
  VERA keeps the stock frame choice, so a damaged animated terrain may show the
  wrong half of its image.
- `HasCrumblingFrames=` and `CrumblingSound=` are not read by this chain.
- `AnimationLength=0` is an accepted integer but cannot form a usable cycle;
  treat it as unsupported custom data.

The fields are retained per type in the Rules process owner, enter the
simulation configuration hash only while the Phobos switch is on, and cross the
save boundary with the retained Rules records. A save with the switch off
replays the stock animation exactly; one with it on keeps the custom cycle and
destruction effects.

This feature does not load Phobos DLLs or establish complete mod compatibility.
