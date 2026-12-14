---
layout: default
title: "Optional Phobos no AlphaImage during buildup"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos no AlphaImage during buildup

While a building is still under construction and playing its buildup animation,
stock keeps drawing its `AlphaImage` (usually a glow or an overlay). Phobos can
hide it for that period, globally or per building type:

```ini
[AudioVisual]
NoAlphaImageOnBuildup=no      ; boolean, global default false

[GAPOWR]                      ; rulesmd.ini, BuildingType
NoAlphaImageOnBuildup=yes     ; boolean, per-type override
```

Phobos marks a building inactive in `ObjectClass_AI_UpdateAlphaShape` (hook
`0x5F3E78`) when `NoAlphaImageOnBuildup` is true and its current mission is
`Mission::Construction`: the existing `AlphaShapeClass` is deleted and no new
one is created for that frame. Once the building leaves Construction, the
normal power/limbo checks and drawing resume. The `ObjectClass::Place` hook
`0x5F5045` also skips the initial AlphaShape creation at placement. An unset
type value falls back to `RulesExt::Global()->NoAlphaImageOnBuildup`.

The key is a Phobos rule read, so writing it alone selects Phobos for that game;
`[General] Phobos=no`, Phobos set to Off or a disabled master switch keeps the
stock behavior ([switch documentation](phobos.md#the-phobos-switch)). It acts on
Ares' `AlphaShape`; with Ares off there is no such overlay to hide. Like
Phobos' `BuildingTypeExt`, only a `BuildingType` section reads it; the same key
in a unit or infantry section is inert and does not select Phobos.

## Where VERA20K keeps it

- `rules/ruleset/general.rs` — the `[AudioVisual]` global, default false.
- `rules/object_type` — the building-only `Nullable<bool>` override.
- `sim/world/alpha_shape.rs` — `alpha_shape_withheld` returns withheld during
  Construction with the type/global answer on, so `update_alpha_shape` deletes
  the existing shape and creates none that frame; `unlimbo_alpha_shape` skips
  the initial creation at placement. The test also requires `RuleSet::phobos()`.
- `sim/world/no_alpha_buildup_tests.rs` — placement skip, deletion during
  buildup, recreation on Guard, a false type override and `Phobos=no` keeping
  the shape.
