---
layout: default
title: "ZShapePointMove during building buildup"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# ZShapePointMove during building buildup

A building normally drops `ZShapePointMove=` while it shows its Construction
(placing) or Selling (sale or undeploy) buildup. `ZShapePointMove.OnBuildup`
keeps the offset for both, so art that needs the z-shape correction also keeps
its depth position while the structure grows or sells.

```ini
[BuildingType]                         ; artmd.ini
ZShapePointMove.OnBuildup=             ; boolean, default false
```

The key is read from the building's ART section in every build. When true it
applies the type's ordinary `ZShapePointMove=` during Construction and Selling;
when false, absent or invalid, the original missions still skip it. An ART key
does not decide the Phobos switch, so a mod that sets only this key also asks
for Phobos with `[General] Phobos=yes` (or another Phobos Rules key). The key
adds no offset of its own.

## Native sites

- `BuildingClass::DrawIt` reads the mission at `0x0043D6DB`. `0x0043D6E5`
  compares Construction (`0x12`) and `0x0043D6EA` compares Selling (`0x13`);
  either one jumps to Skip at `0x0043D712`. Every other mission reaches Apply
  at `0x0043D6EF`, which adds `BuildingType+0x1530` (the `ZShapePointMove`
  X/Y pair) to the BUILDNGZ origin.
- Phobos' `BuildingClass_Draw_ZShapePointMove` hooks five bytes at
  `0x0043D6E5` (`src/Ext/Building/Hooks.cpp:364-379`). It asks
  `ZShapePointMove_OnBuildup`: true resumes Apply at `0x0043D6EF`, false
  resumes Skip at `0x0043D712`. `Body.cpp:375` reads
  `"ZShapePointMove.OnBuildup"` and `Body.h:64` defaults it to false.
- VERA reads the key into `ArtEntry::z_shape_point_move_on_buildup`
  (`src/rules/art_data.rs`). `building_zshape_point_move`
  (`src/app/presentation/instances/shp.rs`) keeps the ART offset when
  `RuleSet::phobos()` is on, the type has the key, and the building is in
  Construction or Selling. Stock play, or Phobos without the key, still returns
  zero for those two missions.

The key changes drawing only. It is not part of `config_hash` or the multiplayer
rules digest, like `ZShapePointMove` itself.
