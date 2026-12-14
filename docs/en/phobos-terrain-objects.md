---
layout: default
title: "Terrain damaged frames, crumbling and passability"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Terrain damaged frames, crumbling and passability

These TerrainType keys are read by Phobos and switch the Phobos extension on for the match. With the switch off, the stock one-hit-point damage frame and the immediate UnInit tail remain.

## Damaged frames and crumbling

```ini
[AudioVisual]
ConditionYellow.Terrain=  ; double, defaults to [AudioVisual] ConditionYellow

[SOMETERRAINTYPE]         ; TerrainType
HasDamagedFrames=false    ; boolean
HasCrumblingFrames=false  ; boolean
CrumblingSound=           ; sound entry
AnimationLength=          ; integer, optional
```

`HasDamagedFrames` replaces the stock `Health < 2` draw test with `Health / Strength <= ConditionYellow.Terrain` (`TerrainClass_Draw_PickFrame @ 0x0071C1FE`). Static damaged frames draw frame 1; animated terrain draws `Stage + AnimationLength * HasDamagedFrames` and restarts Stage at `AnimationLength`, or at `Frames / (2 * (HasDamagedFrames + 1))` when the key is absent (`TerrainClass_AI_Animated @ 0x0071C84D`).

`HasCrumblingFrames` keeps a zero-health object alive and in Logic instead of running the ordinary lethal UnInit in the damage call (`TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C`). Crumbling starts with `Stage = 0` and a two-frame timer (`TerrainClass::Start_To_Crumble @ 0x0071C8E0`); `TerrainClass_AI_Crumbling @ 0x0071C812` advances Stage every two frames and removes the object once `Stage + 1 == Frames / 2`. `CrumblingSound` plays once when the collapse starts; the destroy animation and sound run after the collapse frames.

During the collapse, the static draw is `1 + Stage` and the animated draw is `AnimationLength * (HasDamagedFrames + 1) + 1 + Stage` (`0x0071C1FE`). VERA uses `>=` rather than Phobos's exact `==` for the final frame, so an explicit `AnimationLength` that already passed the midpoint cannot leave a zero-health object in Logic forever.

## Passable and buildable-upon terrain

```ini
[General]
Terrain.IsPassable=false      ; boolean
Tibtree.IsPassable=false      ; boolean
Terrain.CanBeBuiltOn=false    ; boolean
Tibtree.CanBeBuiltOn=false    ; boolean

[SOMETERRAINTYPE]             ; TerrainType
IsPassable=                   ; boolean
CanBeBuiltOn=                 ; boolean
```

A missing TerrainType key takes the `Tibtree.*` pair when `SpawnsTiberium=yes`, otherwise the `Terrain.*` pair.

`IsPassable=true` skips the occupy-bit write (`TerrainClass_SetOccupyBit_PassableTerrain @ 0x0071C110`), so the cell keeps its projected zero terrain bits and units may enter it. The move cursor replaces the attack cursor unless force-firing (`TechnoClass_WhatAction_PassableTerrain @ 0x007002E9`); ground movement admissions skip the object (`CellClass_CheckPassability_PassableTerrain @ 0x00483DDF`, `UnitClass_CanEnterCell_PassableTerrain @ 0x0073FB71`).

`CanBeBuiltOn=true` admits the object during placement, both for ordinary buildings and walls, and removes it from its cell after the building is placed (`0x0047C640`, `0x005684B1`, `0x005FD2B6`). The object keeps its identity until removal.

## Residuals

- Phobos's static crumbling draw is literally `1 + Stage`, even when `HasDamagedFrames` is set. Its first collapse frame therefore overlaps the static damaged frame; VERA reproduces that layout instead of inventing a separate offset.
- VERA does not port Phobos's `FindBuildLocation` `EvaluatingBuildLocation` flag. Buildability checks used by player and AI placement share `is_clear_to_build`, but an AI location search that bypasses that owner would still see the terrain object as an obstruction.
- When a building is placed, Phobos first looks for the `HasCustomFoundation` terrain matching the foundation and only removes a head terrain without that flag in its fallback branch (`0x005684B1`, `0x005FD2B6`). VERA removes the buildable head terrain of each foundation cell, so the object it removes can differ when the terrain carries `HasCustomFoundation`.
- The laser fence placement preview does not draw buildable terrain (Phobos `TacticalClass_DrawLaserFencePlacement_BuildableTerrain @ 0x006D57C1` is not ported), so the preview still treats the cell as occupied.
- When the collapse starts Phobos also calls `Mark(Change)` and `Disappear(true)` (`0x71BB2C`). VERA keeps the object's cell occupation and selectability until the collapse ends, because this repository has no checked `Disappear` semantics; if that call does clear the occupation, units should be able to walk through the cell during the collapse.
- Phobos `TerrainClass_FireOut_Crumbling @ 0x0071C6EE` starts the collapse of a not-yet-crumbling `HasCrumblingFrames` type when its last fire animation leaves. VERA only starts a collapse from lethal damage, so a terrain object that finishes burning while still alive keeps standing.

The fields are retained on the rules owner and participate in the simulation configuration hash only when the Phobos switch is on. Save data records the runtime switch, not the build capability.
