---
layout: default
title: "Laser trails"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Laser trails

Phobos LaserTrails give Technos, Projectiles and VoxelAnims one or more
colourful trails drawn as lasers, EBolts or radiation beams. The feature is in
every build, is switched on by the Phobos switch, and stays off for retail data
that authors no LaserTrail keys.

The tables below describe the implemented subset and its documented residuals;
this page does not claim complete Phobos parity.

LaserTrail data is read from `artmd.ini` and, for AttachEffects and the
VoxelAnim fallback, `rulesmd.ini`:

```ini
[LaserTrailTypes]
0=SOMETRAIL

[SOMETRAIL]                      ; the LaserTrailType section
DrawType=laser                   ; laser | ebolt | radbeam, default laser
FadeDuration=                    ; integer, default 64 / 17 / 15 per DrawType
SegmentLength=128                ; integer, minimum segment length
IgnoreVertical=false             ; boolean
CloakVisible=false               ; boolean
CloakVisible.DetectedOnly=false  ; boolean
; laser
IsHouseColor=false               ; boolean
Color=255,0,0                    ; R,G,B
Thickness=4                      ; integer
IsIntense=false                  ; boolean
; ebolt
IsAlternateColor=false           ; boolean
Bolt.Color1=                     ; R,G,B
Bolt.Disable1=false              ; boolean
Bolt.Color2=                     ; R,G,B
Bolt.Disable2=false              ; boolean
Bolt.Color3=                     ; R,G,B
Bolt.Disable3=false              ; boolean
Bolt.Arcs=8                      ; integer
Bolt.ZAdjust=0                   ; integer
; radbeam
Beam.Color=                      ; R,G,B; default [Radiation] Color
Beam.Amplitude=40.0              ; floating point
DropPodOnly=false                ; boolean; see below
IsHideable=true                  ; boolean; parsed, inert in VERA

[SOMEPROJECTILE]                 ; Projectile image section
LaserTrail.Types=SOMETRAIL       ; type-name list

[SOMETECHNO]                     ; TechnoType image section
LaserTrailN.Type=SOMETRAIL       ; N = 0, 1, 2, ...
LaserTrailN.FLH=0,0,0            ; forward,lateral,height
LaserTrailN.IsOnTurret=false     ; boolean
```

```ini
[AttachEffectTypes]
0=SOMEEFFECT
[SOMEEFFECT]                     ; rulesmd.ini
LaserTrail.Type=SOMETRAIL         ; one non-intrinsic trail per live instance

[SPARK]                          ; rulesmd.ini VoxelAnimType
LaserTrail.Types=SOMETRAIL       ; fallback when ART has no list
```

## Registry and types

`[LaserTrailTypes]` is the registry. Its keys are not significant; each value
is a LaserTrailType name. Names keep first-listed order and are deduplicated
case-insensitively. A listed name whose section is missing keeps the
constructor defaults above. Every type used by a Techno, Projectile or
VoxelAnim must appear in this registry; unknown names in a list are ignored.

`[SOMETRAIL]` is the LaserTrailType's own section (the section name is the
type name, as in Phobos `Enumerable`). Keys are exact-case. `DrawType` is
case-insensitive; an unknown value keeps the current type (`laser`). Integer,
boolean, colour and nullable readers are the shared Phobos/INI owners
(`read_phobos_*`), so an empty or rejected value keeps the previous value.
`FadeDuration` is nullable: when unset the draw type supplies 64 (laser), 17
(ebolt) or 15 (radbeam). `Beam.Color` and `Bolt.Color1..3` are nullable colours.

Read order follows Phobos `LaserTrailTypeClass::LoadFromINI`: `DrawType`,
`IsHouseColor`, `Color`, `Thickness`, `IsAlternateColor`, `Bolt.Color1..3`,
`Bolt.Disable1..3`, `Bolt.Arcs`, `Bolt.ZAdjust`, `Beam.Color`, `Beam.Amplitude`,
`FadeDuration`, `SegmentLength`, `IgnoreVertical`, `IsIntense`, `CloakVisible`,
`CloakVisible.DetectedOnly`, `DropPodOnly`, `IsHideable`. The default values
come from `LaserTrailTypeClass`'s constructor, not from retail INI values.

## Attachments

- **TechnoType**: `LaserTrailN.Type`, `.FLH` and `.IsOnTurret` are read from the
  Techno's ART image section from `N = 0` upward. The scan stops at the first
  missing or unregistered `.Type`; later slots are not read. `FLH` defaults to
  `0,0,0` and `IsOnTurret` to `false`. Each slot keeps its own type, offset and
  turret flag, so several trails of different colours, thicknesses and opacity
  can leave the body and the turret at different points. The offset uses
  Phobos `TechnoExt::GetFLHAbsoluteCoords` semantics (`laser_trail_coordinate`
  in `sim::combat::fire_coord`), without weapon, garrison or pixel offsets.
  At most 64 intrinsic `LaserTrailN` slots are read per object.
- **AttachEffect**: `AttachEffectTypeClass` reads `LaserTrail.Type` from its
  `[AttachEffectTypes]` Rules section as a `[LaserTrailTypes]` name; blank and
  `none` names are null. A live `AttachEffectClass` appends one non-intrinsic
  trail (FLH `0,0,0`, `IsOnTurret=false`) when it is constructed and removes
  that exact trail when it is destroyed. Multiple AttachEffects, including
  cumulative duplicates of the same type, each own a separate trail and
  history in attach order; a refresh that creates no new instance creates no
  new trail. The intrinsic 64-slot cap does not apply to this list. Type changes
  rebuild only intrinsic trails and preserve AttachEffect trails, while a
  removed instance removes its trail.
- **Projectile**: `LaserTrail.Types` is read from the Projectile's ART section.
  The `Image=` section is preferred when present, otherwise the type ID; this
  matches Phobos `BulletTypeExt`. Trails are rebuilt when a projectile's type
  changes and cleared when the type is `Inviso`.
- **VoxelAnim**: VERA reads `LaserTrail.Types` from the VoxelAnim's ART image
  section first, so all LaserTrail statements can stay in `artmd.ini` as the
  specification asks. If that list is absent or empty, VERA falls back to the
  native Phobos `[VoxelAnimType] LaserTrail.Types` in `rulesmd.ini` for
  compatibility with existing Phobos mods. An ART list overrides the Rules
  fallback.

## Runtime behaviour

These rules live in the presentation owner
(`app::presentation::laser_trails`), read from the live simulation each logic
frame, and never write `Simulation`, saves, hashes or RNG.

- A trail starts by recording its current location; it emits only when the
  squared distance to the last location is **strictly greater** than
  `SegmentLength²`. Once that threshold is passed, the last location is always
  replaced, even if no segment was drawn.
- A segment draws only when the owner is visible, not cloaked, and, with
  `IgnoreVertical=yes`, either `|dx| > 16` or `|dy| > 16`. Vertical-only motion
  still advances the history.
- **Cloaking**: `CloakVisible=no` hides the trail while the Techno is cloaked.
  With `CloakVisible=yes` and `CloakVisible.DetectedOnly=yes`, the trail is
  hidden only from a non-observer, non-allied viewer who has no sensor in the
  owner's cell; an allied viewer or observer sees it. While `Uncloaking` with
  `CloakVisible=no`, the history resets to the current location and no segment
  is drawn. Entering a transport/limbo clears the history.
- **Tunnels**: Phobos' `FootExt::IsInTunnelState` comes from the native
  FootClass `TunnelAI` enter/exit hooks, not from VERA's custom `TunnelRuntime`
  locomotor. VERA maps it to the native TubeClass state exposed by
  `GameEntity::active_tube()`. Entering a tube sets the trails invisible and
  clears `LastLocation`; leaving a tube clears it again so the first outside
  sample starts a fresh history and cannot draw a line across the map.
- **Type changes**: a Techno type change (`FootExt::UpdateTypeData`) rebuilds
  the intrinsic trails from the new type's `LaserTrailN` slots, including its
  FLH and `IsOnTurret`, and keeps existing non-intrinsic AttachEffect trails
  after them. If the new type has no intrinsic slots and no AttachEffects
  remain, the owner is retired. Projectile type replacement rebuilds its trail
  list in the same spirit.
- **Owner colour**: when a Techno's owner changes (capture, mind control,
  `ChangeOwner`), `IsHouseColor=yes` trails receive the new owner's house laser
  colour, mirroring Phobos' `HouseClass::ChangeOwnership` hook; non-house-colour
  trails keep their type colour.
- **Draw types**: `laser` creates a `LaserDrawClass` segment with the type
  colour (or the owner's house laser colour when `IsHouseColor=yes`; without
  an owner the type colour is kept), `Thickness` (clamped to `0..=64` for
  malformed data), `IsIntense` as `supported`, and `FadeDuration` defaulting to
  64. `ebolt` creates an EBolt with `Bolt.DisableN`/`Bolt.ColorN`, `Bolt.Arcs`,
  `Bolt.ZAdjust`, `IsAlternateColor`, and lifetime
  `1 << (clamp(FadeDuration, 1, 31) - 1)` (default 17 frames). Its phase comes
  from a presentation-only sequence, not the simulation Main RNG. `radbeam`
  creates a radiation beam with source/target endpoints, `FadeDuration`
  defaulting to 15, `Beam.Amplitude` (default 40.0) and `Beam.Color` falling
  back to the rules radiation colour.
- **Projectile timing**: Phobos updates a Bullet trail at the start of its AI,
  before flight moves it, using the pre-move `location` and
  `location + Velocity`. VERA emits a read-only `ProjectileLaserTrailSample`
  before bullet flight (in batched Phase 4a, and before each projectile's
  serial live-object turn when turn streams are off) and the presentation
  consumes those samples after the frame. Sampling does not mutate simulation
  state, RNG, ordering, saves or hashes. The first sample can emit its first
  segment, and a projectile destroyed later in the same frame still
  contributes its last segment.
- **DropPodOnly**: on mobile Technos (Foot classes), `DropPodOnly=yes` skips the
  trail unless the unit uses the Ares DropPod locomotor; buildings are not Foot
  classes and therefore keep the trail. Projectiles and VoxelAnims are not
  filtered by `DropPodOnly`. On landing, Phobos' `DropPodTypeClass` deletes the
  linked unit's `DroppodOnly` trails; VERA performs the equivalent cleanup by
  clearing that trail's `LastLocation` and hiding it while the unit is neither
  in a DropPod nor a Structure, so a later drop starts from its new landing
  path instead of continuing from the old one.
- **History and loads**: trail history is presentation-only and is not stored
  in saves or hashes. Phobos serialises `LaserTrailClass` state (Visible,
  Cloaked, FLH, IsOnTurret, CurrentColor, LastLocation, Intrinsic); VERA
  rebuilds trail state from live simulation objects and clears the owner when
  presentation state resets (for example on load), so histories restart.
- **IsHideable**: Phobos only consults this key through its client global
  `HideLaserTrailEffects`, read from `RA2MD.INI [Phobos]` with a default of
  `false` when absent. VERA has no equivalent global client toggle, so the key
  is parsed and carried but has no runtime effect; setting it does not hide
  anything. This is a documented residual.

## Switch and limits

With `Phobos=auto`, a `[LaserTrailTypes]` section or any `LaserTrail*` ART key
turns the Phobos switch on; the player's `Phobos=off` still wins. With Phobos
off, or with no LaserTrail data (retail), the presentation owner stays empty
and creates no effects. A malformed section can define at most 64 Techno trail
slots and thickness is capped at 64; normal definitions use 1–4 slots and
thickness 1–8.

## Residuals

- `IsHideable` has no runtime effect in VERA because Phobos' controlling
  `HideLaserTrailEffects` is a client-only global setting (`RA2MD.INI [Phobos]`,
  default `false` when unset), not game rules data; VERA has no equivalent
  client toggle.
- EBolt `phase` is derived from a presentation-only sequence instead of
  Phobos' process-wide Main RNG, so the presentation never perturbs simulation
  randomness.
- VERA's custom `TunnelRuntime` locomotor is not treated as
  `IsInTunnelState`. Phobos' `FootClass::TunnelAI` hooks sit in the native
  map-tube movement (`UnitClass` `0x7359F0`, enter/exit hooks `0x735A26` /
  `0x736005`; `InfantryClass` `0x51B350`, hooks `0x51B389` / `0x51BA94`),
  which VERA models as the native tube state exposed by
  `GameEntity::active_tube()`; that state drives tunnel hiding.
- `DropPodOnly` landing cleanup clears the trail history instead of physically
  removing the trail from the unit's list; the next drop therefore starts
  fresh, but the slot remains allocated.
- Trail history is not serialised; a load rebuilds presentation state from the
  simulation and starts histories fresh, whereas Phobos serialises
  `LaserTrailClass` fields.