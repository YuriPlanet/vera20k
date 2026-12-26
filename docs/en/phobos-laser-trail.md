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
IsHideable=true                  ; boolean; hidden while HideLaserTrailEffects=yes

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
- **Tunnels**: Phobos' `FootExt::IsInTunnelState` comes only from the native
  `FootClass::TunnelAI` enter/exit hooks (`UnitClass` `0x735A26`/`0x736005`,
  `InfantryClass` `0x51B389`/`0x51BA94`) inside the map-tube movement
  (`UnitClass::TubeMovement` `0x7359F0`, `CellClass::GetTubeAtCell` `0x484F20`).
  VERA maps it to the same native TubeClass state exposed by
  `GameEntity::active_tube()`. VERA's `TunnelRuntime` locomotor is the separate
  `TunnelLocomotionClass` (CLSID `{4A582743-9839-11D1-B709-00A024DDAFD1}`,
  `0x7E9A50`, constructor `0x728A00`, vtable `0x7F5A24`); no retail type selects
  it, and it does not set Phobos' `IsInTunnelState`, so it is deliberately
  excluded. Entering a tube sets the trails invisible and clears
  `LastLocation`; leaving a tube clears it again so the first outside sample
  starts a fresh history and cannot draw a line across the map.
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
  filtered by `DropPodOnly`. On landing, `DropPodTypeClass.cpp:155-157` erases
  every trail whose type is `DropPodOnly` from the linked unit's list,
  intrinsic or AttachEffect; VERA performs that removal instead of just
  clearing history, keeps all other intrinsic and AttachEffect trails, and does
  not recreate an erased AttachEffect trail while the same effect instance
  remains attached. When VERA reuses one entity for a later Ares DropPod
  launch, it restores the type's intrinsic `DropPodOnly` slots on entering the
  new drop with fresh history, so the new drop starts at its own location
  (Phobos initialises those slots when a fresh unit is created).
- **History and loads**: trail history is presentation-only and is not stored
  in saves or hashes. Phobos serialises `LaserTrailClass` state (Visible,
  Cloaked, FLH, IsOnTurret, CurrentColor, LastLocation, Intrinsic); VERA
  instead calls `LaserTrails::clear_on_load` from
  `MatchEffectsPresentation::reset_for_load` and rebuilds trail state from the
  loaded live simulation objects. The first post-load sample only seeds each
  trail, so no segment can connect pre-load history to the loaded world.
- **IsHideable**: the client switch is
  `[Phobos] HideLaserTrailEffects` in the imported profile (`VERA.INI`, imported
  from `RA2MD.INI`), read at startup with exact-case section/key and default
  `false` (`Phobos.INI.cpp:124`; the static `true` at `:71` is overwritten).
  When it is on, `LaserTrailClass::Update` returns before touching
  `LastLocation` for types with `IsHideable=yes` (constructor default `true`);
  non-hideable types keep updating. VERA mirrors the early return in Techno,
  Projectile and VoxelAnim updates, including Bullet/VoxelAnim sample seeding
  and the Techno Uncloaking reset that bypass `Update` natively. With the
  default `false` every type behaves as before and existing player data is
  unaffected.

## Switch and limits

With `Phobos=auto`, a `[LaserTrailTypes]` section or any `LaserTrail*` ART key
turns the Phobos switch on; the player's `Phobos=off` still wins. With Phobos
off, or with no LaserTrail data (retail), the presentation owner stays empty
and creates no effects. A malformed section can define at most 64 Techno trail
slots and thickness is capped at 64; normal definitions use 1–4 slots and
thickness 1–8.

## Residuals

- EBolt `phase` is derived from a presentation-only sequence instead of
  Phobos' process-wide Main RNG, so the presentation never perturbs simulation
  randomness.
- Trail history is not serialised; a load rebuilds presentation state from the
  live simulation with fresh histories, whereas Phobos serialises
  `LaserTrailClass` fields. This keeps saves and simulation hashes independent
  of presentation and starts the first loaded sample without a cross-load line.
- Malformed-data caps are deliberate robustness limits: at most 64 Techno
  `LaserTrailN` slots and `Thickness` clamped to `0..=64` (normal definitions
  use 1–4 slots and thickness 1–8), as noted under Switch and limits.
- `TunnelRuntime` and `DropPodOnly` have no remaining semantic to-do: the
  former is deliberately excluded from `IsInTunnelState` (native map-tube
  evidence above), and the latter erases the trails on landing with the
  reuse mapping documented above.