---
layout: default
title: "VXL shadows and voxel light"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# VXL shadows and voxel light

This Phobos feature group is in every build and switches on with the Phobos
switch. It adds a turret shadow to a voxel vehicle, draws a body shadow out of
several VXL sections, scales an airborne shadow by its flight height, and lets
a game replace the light every voxel shades with.

```ini
[AudioVisual]
DrawTurretShadow=false            ; boolean, default false
AirShadowBaseScale=0.5            ; double, default 0.5
HeightShadowScaling=false         ; boolean, default false
HeightShadowScaling.MinScale=0.0  ; double, default 0.0
UseFixedVoxelLighting=false       ; boolean, default false
VoxelLightSource=                 ; float x,y,z, default the native light

[TECHNOTYPE]                      ; ART section (art.ini / artmd.ini)
TurretShadow=                     ; boolean, defaults to DrawTurretShadow
ShadowIndices=                    ; int list of VXL section indices
ShadowIndex.Frame=0               ; int, default 0
ShadowIndices.Frame=              ; int list, default -1 (the body's frame)
ShadowSizeCharacteristicHeight=   ; nullable int, default the type's own height
```

`TurretShadow` puts the turret's and the barrel's own stencil beside the body
shadow, at their opaque layers' facing: the turret at its own, the barrel at the
turret's and at the level pitch, because VERA's stencil matrix has no barrel
rotation where Phobos pitches the barrel about its pivot before the native
flatten. The ART key overrides the global switch, and neither applies with
Phobos off.

`ShadowIndices` replaces the single `ShadowIndex=` section with the listed
ones; each entry's `ShadowIndices.Frame=` picks its HVA frame (`-1`, the
default, is the frame the shadow is drawn for, which is frame 0 for a vehicle
whose key carries no body frame). `ShadowIndex.Frame` moves the single
section's frame, which stock leaves at 0. Every section's stencil is composed
into one sprite over the union of their crops, which is what the native stencil
buffer already holds.

`AirShadowBaseScale` replaces the `0.5` the native aircraft shadow caller
multiplies into its viewer. With `HeightShadowScaling=yes` the scale becomes
`Max(AirShadowBaseScale ^ (height / characteristic), MinScale)` instead, where
the characteristic height is `ShadowSizeCharacteristicHeight=`, else the type's
`JumpjetHeight=`/`FlightLevel=`. Phobos closes that height arm at a base of
0.98 or above.

`VoxelLightSource` is the world-relative direction every voxel shades from,
normalized and carried into the voxel camera's space the way Phobos does
(`Matrix3D::VoxelDefaultMatrix`). The source Phobos documents as the stock one,
`0.201,-0.907,-0.362`, reproduces the native camera-space light
`(-0.5,-0.7071,+0.5)` to within 1e-3, so a game that sets no key plays native
shading bit for bit. `UseFixedVoxelLighting` drops the `{0, 0, 1}` vector native
`VXL_CalcNormals` adds to the light before building the Blinn-Phong halfway
vector: stock nudges the light upward with viewer +Z, and the fixed algorithm
uses the light itself.

## Native sites

`VXL_CalcNormals` at `0x00753D86` pushes `{0, 0, 1}` as the secondary vector of
the halfway vector; the light itself comes from `0x00887470`. The stencil
shadow draws through `0x00753F90` (matrix) and `0x00756860` (raster), whose
projected quad the aircraft caller scales by `0.5` (`0x00707319..0x0070732C`).
Phobos replaces that multiplication with its own factor, hooks the light vector
at the `0x00753D86` push, and adds the turret stencil draws through
`Ext/TechnoType/Hooks.MatrixOp.cpp`.

## Where VERA20K owns it

- `rules/phobos_globals.rs` — the six `[AudioVisual]` values, the effective air
  scale and the height formula. They stay out of the rules digest: they change
  only what a draw looks like.
- `rules/art_data.rs` — the five TechnoType ART values.
- `rules/ruleset/lookup.rs` — `phobos_turret_shadow`, the one answer the atlas
  layer list and both draw paths read.
- `render/vxl_normals.rs` — `VxlLight`, the camera-space source and its
  secondary vector, threaded through `blinn_phong_pages`/`diffuse_pages`.
- `render/vxl_shadow.rs` — `ShadowSection`, `render_sections` and the union
  composition.
- `render/unit_atlas.rs` — the section list per model, the baked shadow scale,
  and the model's light.
- `app/presentation/instances/units.rs` — the turret stencil keys, the
  draw-time height scale, and the turret's screen offset.

## Residuals

- `TurretShadow` appends the turret and barrel stencils beside the body shadow.
  Phobos replaces the body shadow when the stock `UseTurretShadow` byte is set;
  VERA has no such byte, so the append path is the only one it plays.
- `ShadowIndices.Frame=-1` (the default) takes the frame the shadow is drawn
  for, but a ground vehicle's shadow cache key carries no body frame (the
  native one), so such units always sample HVA frame zero; an aircraft's key
  does carry the body frame, so its stencil follows the animation.
- `ShadowIndices` keeps at most eight entries, the inline capacity of a
  per-model record. A longer list draws its first eight sections. A
  multi-section stencil becomes one sprite first, and the body mask cuts that
  composite around the first section's centre; Phobos masks only the section
  that equals `ShadowIndex=`.
- The height formula uses `libm::pow`. Phobos evaluates a Padé approximation. The
  two agree to about 1e-3 over the retail height range.
- Height scaling resizes the baked stencil's projected quad when the atlas
  bakes it, and the draw rescales the sprite for a height that changes per
  frame (a jumpjet's). The result is a nearest-neighbour resize of the stencil,
  not a re-raster at the scaled size. A masked jumpjet shadow still samples the
  body mask at the baked stencil's centre; Phobos samples it through the scaled
  matrix.
- `ShadowSizeCharacteristicHeight=` replaces each arm's own height: a `Fly`
  aircraft's `FlightLevel=`, a `Jumpjet` unit's `JumpjetHeight=`, or, for a
  Unit on another locomotion, the global `[JumpjetControls] CruiseHeight=` —
  and that arm scales by `height - 208`, only above 208 leptons. A `Rocket`'s
  shadow never scales; Phobos only rotates it.
- Turret stencils are drawn for ground vehicles only: the lifted/jumpjet path,
  buildings and aircraft keep their body shadow alone. They are baked into the
  atlas per layer, so enabling the key adds a turret and barrel stencil to that
  type's atlas; the barrel stencil bakes once, at the level pitch, because
  VERA's stencil matrix has no barrel rotation (Phobos pitches it), and neither
  gun stencil takes the body mask that Phobos passes to the turret draw.
- A declared model's shadow (`ModelShadowDraw` in `model_units`) still draws
  through `ModelDraw` with the native half viewer;
  `AirShadowBaseScale=`/`HeightShadowScaling=` do not reach that path.
- `VoxelLightSource`/`UseFixedVoxelLighting` reach the unit and building voxel
  atlas. Projectile and voxel-animation draws still shade with the native
  light.
- A `TurretShadow`/`VoxelLightSource` key alone selects Phobos only when it sits
  in the ART file the game loads; the switch records it through the ART scan
  next to `IsAnimDelayedBurst`.