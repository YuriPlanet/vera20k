---
layout: default
title: "Optional Phobos Shields"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos Shields

This feature is in every build. A game plays it when its rules, mode or map
hold a `[ShieldTypes]` entry, a TechnoType's `ShieldType=` or another shield
key; with Phobos off `ShieldType=` resolves to no shield and no shield state is
constructed.

```ini
[ShieldTypes]
0=SOMESHIELDTYPE

[SOMESHIELDTYPE]                    ; ShieldType
Strength=0                          ; integer
InitialStrength=0                   ; integer, defaults to Strength
Armor=none                          ; ArmorType
InheritArmorFromTechno=false        ; boolean
InheritArmor.Allowed=               ; List of TechnoTypes
InheritArmor.Disallowed=            ; List of TechnoTypes
ApplyArmorMult=                     ; boolean, defaults to [CombatDamage] ShieldApplyArmorMult
Powered=false                       ; boolean
AbsorbPercent=1.0                   ; floating point value
PassPercent=0.0                     ; floating point value
AbsorbOverDamage=false              ; boolean
Respawn=0.0                         ; floating point value, percents or absolute
Respawn.Rate=0.0                    ; floating point value, ingame minutes
Respawn.RestartInCombat=true        ; boolean
Respawn.RestartInCombatDelay=0      ; integer, game frames
SelfHealing=0.0                     ; floating point value, percents or absolute
SelfHealing.Rate=0.0                ; floating point value, ingame minutes
SelfHealing.RestartInCombat=true    ; boolean
SelfHealing.RestartInCombatDelay=0  ; integer, game frames
SelfHealing.EnabledBy=              ; List of BuildingTypes
AllowTransfer=true                  ; boolean, default attached
AllowTransfer.Convert=              ; boolean, falls back to AllowTransfer
ReceivedDamage.Minimum=-2147483648  ; integer
ReceivedDamage.Maximum=2147483647   ; integer
ImmuneToBerserk=false               ; boolean
Pips=-1,-1,-1                       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Building=-1,-1,-1              ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Background=                    ; filename
Pips.Building.Empty=0               ; integer, PIPS.SHP frame
Pips.HideIfNoStrength=false         ; boolean

[SOMETECHNO]                        ; TechnoType
ShieldType=SOMESHIELDTYPE           ; ShieldType; none by default

[CombatDamage]
ShieldApplyArmorMult=false          ; boolean

[AudioVisual]
Shield.ConditionYellow=             ; floating point value, percents or absolute
Shield.ConditionRed=                ; floating point value, percents or absolute
Pips.Shield=-1,-1,-1                ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Building=-1,-1,-1       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Background=PIPBRD.SHP   ; filename
Pips.Shield.Building.Empty=0        ; integer, PIPS.SHP frame

[SOMEWARHEAD]                       ; WarheadType
Shield.Penetrate=false              ; boolean
Shield.AffectTypes=                 ; List of ShieldTypes
Shield.Penetrate.Types=             ; List of ShieldTypes
Shield.AbsorbPercent=               ; floating point value
Shield.PassPercent=                 ; floating point value
Shield.ReceivedDamage.Minimum=      ; integer
Shield.ReceivedDamage.Maximum=      ; integer
Shield.ReceivedDamage.MinMultiplier=1.0 ; floating point value
Shield.ReceivedDamage.MaxMultiplier=1.0 ; floating point value
```

A techno creates a shield only when the bound entry resolves and `Strength` is
above zero; the points start at `min(InitialStrength, Strength)`.

## Damage

Phobos's installed hook `0x701900+0x6` runs at the entry of
`TechnoClass::ReceiveDamage` and runs before gamemd's armour divides
(`src/Ext/Techno/Hooks.ReceiveDamage.cpp`). VERA's stage sits at the same
place: `sim::shield::pre_receive_damage` runs before
`combat::damage::receive_damage` and substitutes its surviving damage for the
receiver input.

- A shield only absorbs while it has points and is online; a warped-out
  object, a zero packet, an `Immune`/`TypeImmune` target and an active
  Iron Curtain/Force Shield keep the hit unchanged. VERA has no Ares
  `PenetratesIronCurtain` reader, so any active curtain blocks absorption.
- `Shield.Penetrate=yes` (subject to `Shield.Penetrate.Types`) passes the
  whole hit through, as does a Psychedelic warhead unless the shield type sets
  `ImmuneToBerserk=yes`.
- The shield's damage uses its own armour: `InheritArmorFromTechno` with the
  allowed/disallowed name gates, otherwise the type's `Armor=`.
  `ApplyArmorMult` divides by the techno's armour multiplier first, as the
  native `GetCurrentArmorMultiplier` path does, then the shared warhead kernel
  applies falloff and the shield armour's Verses.
- `AbsorbPercent` takes damage from the shield; `PassPercent` takes it from
  health, measured on the raw receiver value (not the shield-armour kernel).
  Both signs use these coefficients and matching warhead overrides.
- `ReceivedDamage.Minimum/Maximum` and the warhead multipliers clamp the
  shield packet.
- A packet that exceeds the remaining points breaks the shield. With
  `AbsorbOverDamage` the surplus is dropped; otherwise the share of the
  original packet beyond the points is converted back to techno damage.
- A negative packet heals the shield, and stops at full points without leaking
  into health.
- Real damage restarts the recovery timers, whether or not the shield absorbed
  it, through `Respawn.RestartInCombat*` and `SelfHealing.RestartInCombat*`.
- A hit that stays inside the points plays `HitAnim` (the warhead's
  `Shield.HitAnim` first, else the type's) and, when both the type and the
  warhead set `HitFlash`, emits the doubled shield damage's spotlight with the
  type's `HitFlash.Red/Green/Blue/Black` channel masks. `Black=yes` clears all
  three colour channels; a `no` on any other channel clears that one. A break
  plays `BreakAnim`/`Shield.BreakAnim` and fires `BreakWeapon`/`Shield.BreakWeapon`
  at the shield owner.

## Shield bar

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` are installed at
`TechnoClass::DrawHealthBar` (`0x6F65D1` buildings, `0x6F683C` mobiles) and run
before the stock health fill. VERA's `ui_overlays` emits the same commands:

- A building draws `num_pips` shield pips at the Top bracket anchor minus
  `(6,3)`, stepping `(-4,+2)`; filled pips use the shield frame, the rest the
  empty frame (`Pips.Building.Empty`, default `0`).
- A mobile draws up to its 17 (8 for Infantry) pips at the foot Left/Top
  bracket, stepping `+2` X. A selected object also draws the shield
  `PIPBRD.SHP` background at `length+1` (`+length+1` more for Infantry).
- `Pips`/`Pips.Building` select the green/yellow/red PIPS.SHP frame through the
  shield condition thresholds; an entry whose X is `-1` falls back to
  `[AudioVisual] Pips.Shield`/`Pips.Shield.Building`, then the native 16/5.
- `Pips.HideIfNoStrength` suppresses a broken shield's bar, and the filled
  count is `round(hp / Strength * length)` clamped to `[1,length]` while active
  and `0` while offline.

Custom `Pips.Background` names, the per-type background and
`Pips.Building.Empty` are loaded at match start and drawn by the shield bar;
a missing strip falls back to the stock PIPBRD frames with a warning.

## Recovery

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` runs from
`TechnoClass_AI @ 0x6F9E50+0x5`. VERA's `sim::shield::tick` runs at the same
boundary after the category's Temporal prologue in `sim::world::techno_ai`.
Temporal-beam visits pause recovery through `ShieldClass::AI_Temporal` semantics;
normal recovery runs only after the object can resume its Techno AI.

For a broken shield the respawn timer counts down and restores
`Respawn` (percent of `Strength` when in -1..=1, otherwise the literal amount);
for a damaged shield the self-healing timer does the same with `SelfHealing`.
Rates are `* 900` frames. `Powered` shields go offline while their building is
without power. Offlining or a temporal beam pauses the active recovery timer,
resuming where it stopped. A Chronosphere warp suppresses recovery while the
object is immobilized, but its countdown continues until warp-in resumes AI.

A `Powered` shield also goes offline while the techno is deactivated or under
an Ares EMP (`IsUnderEMP`), matching `ShieldClass::OnlineCheck`.

`IdleAnim` keeps one attached animation alive while the shield is online and
has points. Its `Damageable` slots are `IdleAnim`, `IdleAnim.ConditionYellow`
and `IdleAnim.ConditionRed`; `IdleAnimDamaged` and its two condition
overrides replace them while the techno itself is in the yellow health band.
Red wins over yellow, a missing override falls back to the base entry, and
selection uses the shield's own health ratio. The animation is rebuilt when
the chosen entry changes (yellow band crossing, damage, recovery) and
`RemainingIterations` is `0xFF`. `IdleAnim.OfflineAction` and
`IdleAnim.TemporalAction` take `none`, `hides`, `temporal`, `paused` or
`pausedtemporal` (default `hides`): `hides` removes the animation, `paused`
pauses it, and `temporal` carries the temporal-attachment pause. Restoring
power clears both states.

## Type conversion

`ShieldClass::ConvertCheck` runs when the same object changes type. A shield
whose old type allows `AllowTransfer.Convert` (falling back to
`AllowTransfer.Get(Attached)`) survives with its points, type and timers
unchanged. Otherwise, if the destination has a `ShieldType=` entry, the shield
adopts it, scales its points by the two `Strength` values and rescales or
restarts the recovery timer. A destination with no shield entry parks the old
shield on the object without recovery; a later conversion to a shielded
type restores it through the same `AllowTransfer.Convert` decision (returning
to its original type keeps its points and type, while a different destination
shield type either keeps the old type or retypes and rescales). `Attached` is true for a shield
applied by `Shield.AttachTypes` and false for an innate `ShieldType=`, which is
the default `AllowTransfer` answer.

`ShieldClass::SyncShieldToAnother` also runs on `DeploysInto` and
`UndeploysInto`. The receiving unit or building takes the source shield's
type and full state when it has a shield entry; `AllowTransfer` decides whether
the source type is kept or the shield is retyped by the destination's own
`ShieldType` as above. That decision uses the receiving shield's existing
`Attached` flag (false when the receiver had no shield); the source's
`Attached` is copied only afterward. A destination with no shield entry parks
the source shield until a later conversion restores it. The source Building
drops its shield; the source Unit is uninitialized immediately after.

## Targeting and threat

`TechnoClass_ReplaceArmorWithShields` is installed at four call sites:
`TechnoClass_EvalThreatRating` (`0x70CF39`), `CanAutoTargetObject`
(`0x6F7D31`), `CanFire` (`0x6FCB64`) and `ShouldRetaliate` (`0x708AEB`). Each
uses the target's shield armour when the shield `IsActive` and the candidate
warhead does not satisfy `CanBePenetrated`; otherwise the techno's own armour
stands. VERA applies the same substitution in greatest-threat scoring,
passive acquisition, auto-target engagement, retaliation and the
primary/secondary `Verses` choice of `CanFire`.

A negative-damage weapon treats a target whose health is full but which has an
active, damaged shield as healable/repairable in `GetFireError`, cursor action
and greatest-threat selection when the selected warhead cannot penetrate that
shield. `Shield.Penetrate` (and a matching `Shield.Penetrate.Types`) skips the
shield health check and returns to the techno's own health ratio.

## Where VERA20K owns it

- `rules/phobos_shields.rs` — `[ShieldTypes]` catalog, globals and warhead
  override reads.
- `rules/native_processing.rs` — the ordered per-pass read, retained with the
  other extension catalogs.
- `rules/ruleset.rs` — immutable projection, config hash and the `ShieldType=`
  bindings.
- `sim/shield.rs` — the single owner of shield points and recovery timers.
- `sim/combat/world_receiver.rs` / `receiver_call.rs` — the receiver pre-stage.
- `sim/world/world_spawn/construction.rs` — creation at the techno constructor.
- `app/presentation/ui_overlays.rs` — the shield bar commands; `render/selection_overlay.rs`
  supplies the PIPS/PIPBRD frames.
- `app/presentation/lighting.rs` — the shield `Tint.Color`/`Tint.Intensity`
  word and intensity on SHP bodies, building draws/animations and voxel
  bodies, bucketed for the viewer as `ApplyCustomTintValues` does and gated by
  `Tint.VisibleToHouses`.

The shield state is saved, with active shields hashed under
`phobos-shield-v1` and parked shields under `phobos-shield-saved-v1`; a save
records the build capability. A catalog without a bound entry leaves the
object shield-less.

## Residuals

This chain owns damage, recovery, break/respawn state, the shield bar, the
shield tint, the break/hit/respawn animations and weapons, idle animations,
the warhead `Shield.*` modifiers, type conversion and deploy transfer. These
parts are still open:

- `IdleAnim.DetachOnCloak`: VERA's `AnimType` does not read this flag, so a
  cloaked object keeps its idle animation where Phobos would remove it.
- `AreAnimsHidden` has no VERA producer; no external state hides the idle
  animation yet.
- `SyncShieldToAnother` moves the shield state but starts a fresh idle
  animation on the destination's next visit instead of carrying the source's
  attached `AnimClass` pointer across. A destination that already had a shield
  loses that shield's `AnimClass` without `KillAnim`, and a source Building
  dropped through `clear_source_building_shield` has the same gap.
- `ShieldBroken`: a shield that absorbs damage and returns a non-negative
  remainder does not raise Phobos's attached-tag `TriggerEvent::ShieldBroken`,
  so triggers listening for that break event do not fire.
- `ResponseAttack`/`Nonprovocative`: when a shield absorbs the whole packet
  (`Shield.PassPercent=0`) VERA does not emit Phobos's building-under-attack
  or harvester-attacked radar/EVA response, and `Nonprovocative` is unread.

The negative-damage parasite arm is already covered upstream in VERA: the
`FootClass::ReceiveDamage` prefix removes the eater on any negative packet
before the shield stage runs, so the Phobos `ParasiteEatingMe` branch adds no
second removal.
