---
layout: default
title: "Per-type drop pods"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Per-type drop pods

Every VERA20K build contains this Phobos feature. A game's rules, mode or map turns the Phobos switch on with one of these keys or with `[General] Phobos=yes`; with stock data the switch stays off and the Ares/stock drop-pod globals alone decide the flight.

Ares `Type=DropPod` superweapons drop infantry in a pod. A non-Building TechnoType can override the pod's flight, landing, weapon and look; an absent key keeps the previous layer and ultimately the Ares/stock global, `<default>` resets the type's value so the global applies, and `none` clears the type's own value.

```ini
[InfantryTypes]
0=E1
[E1]
DropPod.Height=900
DropPod.Speed=40
DropPod.Angle=1.2
DropPod.Trailer=SMOKEY
DropPod.Trailer.SpawnDelay=4
DropPod.Trailer.Attached=yes
DropPod.Weapon=CRAPOD
DropPod.Weapon.HitLandOnly=yes
```

- `[TechnoType] DropPod.Angle=` (double, default `[General] DropPodAngle=`): the descending angle in radians. The entry point is `height / tan(angle)` cells to the side of the landing cell.
- `[TechnoType] DropPod.AtmosphereEntry=` (Animation, default `[AudioVisual] AtmosphereEntry=`): the entry animation at the pod's starting coordinate. `none` clears it.
- `[TechnoType] DropPod.GroundAnim=` (Animation list): the landing animation. Item 0 is the normal landing, item 1 the out-of-map landing; a one-item list uses item 0 for both. An empty read leaves the previous list unchanged, as Phobos does. Default: `[General] DropPod=`.
- `[TechnoType] DropPod.AirImage=` (SHP, default `POD`): the image an Infantry draws while the pod carries it. `none` draws no body; `<default>` uses `POD`. Only Infantry use it: the pod is the infantry's replaced body draw, as in Phobos.
- `[TechnoType] DropPod.Height=` (integer, default `[General] DropPodHeight=`): the entry height in leptons.
- `[TechnoType] DropPod.Puff=` (Animation, default `[AudioVisual] DropPodPuff=`): the landing puff.
- `[TechnoType] DropPod.Speed=` (integer, default `[General] DropPodSpeed=`): the descent speed. The effective speed is at least `height / 10 + 2`, so a small value cannot stall the pod.
- `[TechnoType] DropPod.Trailer=` (Animation, default `[General] DropPodTrailer=`, else `SMOKEY` when that animation exists): the flight trail, drawn at the pod's previous coordinate.
- `[TechnoType] DropPod.Trailer.SpawnDelay=` (integer frames, default 6): the trail interval. The trail spawns when `frames since the pod began moving % delay == 1`. A non-positive value is clamped to 1 instead of dividing by zero.
- `[TechnoType] DropPod.Trailer.Attached=` (boolean, default no): bind the trail to the pod so it follows it.
- `[TechnoType] DropPod.Weapon=` (Weapon, default `[General] DropPodWeapon=`): the weapon the pod strafes the landing cell with. `none` clears it.
- `[TechnoType] DropPod.Weapon.HitLandOnly=` (boolean, default no): do not strafe during the descent; fire the weapon once at the landing coordinate. The blast resolves after the ground animation and before `Mark(DOWN)` and the landing scatter, as Phobos' `DetonateAt` does.

The Phobos switch stays off unless a game authors one of these keys, `[General] Phobos=yes`, or the Options switch turns Phobos on. A stock game therefore reads none of the overrides and plays the existing Ares/stock pod.

## Native locations

- Keys: Phobos `DroppodTypeClass::LoadFromINI` (`src/New/Type/Affiliated/DroppodTypeClass.cpp`) reads `DropPod.Angle`, `AtmosphereEntry`, `GroundAnim`, `AirImage`, `Height`, `Puff`, `Speed`, `Trailer`, `Trailer.SpawnDelay`, `Trailer.Attached`, `Weapon` and `Weapon.HitLandOnly`, in that order. A non-Building `TechnoTypeExt::LoadFromINI` creates the type; a Building resets it.
- Defaults: `DroppodTypeClass.h` gives `Trailer_SpawnDelay = 6`, `Trailer_Attached = false` and `Weapon_HitLandOnly = false`; every other field is a `Nullable` that falls back through `Get` to the named stock/Ares global.
- Flight: `DEFINE_HOOK(0x4B5B70, DroppodLocomotionClass_ILoco_Process, 0x5)` computes the angle, `max(Speed, height / 10 + 2)`, the trailer at `timeSinceCreation % delay == 1`, and the strafe at `timeSinceCreation % max(ROF, 3) == 1`.
- Move_To: `DEFINE_HOOK(0x4B607D, DroppodLocomotionClass_ILoco_MoveTo, 0x8)` sets the out-of-map flag from the destination (stock tests the offset entry point), moves the entry point by `height / tan(angle)`, unlimbos south and creates `AtmosphereEntry` at that entry point.
- Landing: the same Process hook spawns `Puff` and `GroundAnim[OutOfMap]`, calls `WeaponTypeExt::DetonateAt` for `HitLandOnly`, erases `LaserTrail` entries with `DroppodOnly`, then marks down and scatters.
- Draw: `DEFINE_HOOK(0x519168, InfantryClass_Draw_Droppod, 0x5)` replaces the drawn SHP with `AirImage.Get([General] PodImage)`, the stock `POD.SHP`.
- Sources: `src/New/Type/Affiliated/DroppodTypeClass.cpp`, `DroppodTypeClass.h` and `src/Ext/TechnoType/Body.cpp`.

## VERA20K ownership

- `rules/object_type/phobos_drop_pod.rs`: `PhobosDropPod` holds the raw keys; `ResolvedDropPod` applies them over `AresDropPodGlobalRules`. `DropPod.GroundAnim` keeps raw names because ART loads after the rules passes; `DropPod.Trailer.SpawnDelay`, `Trailer.Attached` and `Weapon.HitLandOnly` use the non-nullable `Valueable` readers.
- `rules/native_processing/pass_techno.rs`: every non-Building TechnoType reads the block inside `phobos_read`, so the keys alone select Phobos.
- `rules/native_processing/processed_type.rs`, `type_projections.rs`, `ruleset/loading.rs`: the values travel with the processed rules and project onto `ObjectType`.
- `sim/superweapon/drop_pod.rs`: `resolve_drop_pod` picks the type's values; `Move_To`, the flight, the trailer, the strafe and the landing use `native_x87` arithmetic and the existing blast path. `HitLandOnly` fires before `Mark(DOWN)` and the scatter.
- `app/presentation/instances/helpers.rs`, `shp.rs`, `render/sprite_atlas*.rs`: the pod body is a separate SHP at frame 0 with the Infantry body's legacy palette; the atlas admits that image and an explicit `none` draws nothing.
- `rules/ruleset/config_hash.rs`: `phobos-drop-pod-v1`, only while Phobos is on and at least one type authors a value.

## Residuals

- Phobos' `LaserTrail` list and its `DroppodOnly` erasure are not modelled: VERA20K has no LaserTrail runtime, so `LaserTrail.Type=` remains raw ART text and the pod draws the trail animation it always did.
- `DropPod.AirImage` reaches Infantry only. Phobos documents the same limitation.
- A pod's `AtmosphereEntry`, `Puff`, `GroundAnim` and `Trailer` names are spawned through the existing animation path and are skipped when no such animation exists. Phobos' `AnimTypeClass::Find` also yields null for an unknown name.