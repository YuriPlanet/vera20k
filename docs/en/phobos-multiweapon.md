---
layout: default
title: "MultiWeapon, weapon voices and warp weapons"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# MultiWeapon, weapon voices and warp weapons

These TechnoType keys let an object use more than two weapons, select an attack
voice per weapon, and fire weapons while a warp animation plays. They belong to
the Phobos extension: with `[General] Phobos=` unset (automatic mode), their
presence in the rules enables Phobos by itself;
with an explicit `[General] Phobos=no` or the launcher setting Off, the stock
reader stays in charge, these keys are not read, and the warp-weapon fields are
cleared during rule processing.

```ini
[TechnoType]
MultiWeapon=yes                  ; boolean, default no
MultiWeapon.SelectCount=3        ; integer, default 2; read only with MultiWeapon=yes
MultiWeapon.IsSecondary=1,2      ; zero-based weapon index list, default empty; read only with MultiWeapon=yes
VoiceWeaponNAttack=               ; sound entry, N starts at 1
VoiceEliteWeaponNAttack=          ; absent: inherit VoiceWeaponNAttack at slot creation
VoiceIFVRepair=                   ; per-type repair weapon voice; FV falls back to [General]
WarpInWeapon=                     ; weapon
WarpInMinRangeWeapon=             ; default same as WarpInWeapon
WarpInWeapon.UseDistanceAsDamage=no
WarpOutWeapon=                    ; weapon
ForceWeapon.Buildings=0           ; forced weapon index; -1 unset (same below)
ForceWeapon.Cloaked=2             ; target cloak state
ForceWeapon.Disguised=            ; target disguise state
ForceWeapon.UnderEMP=             ; target EMP state
ForceWeapon.Naval.Decloaked=      ; uncloaked cloaking naval unit
ForceWeapon.Infantry=             ; target category; Naval.Units, Units, Aircraft likewise
ForceAAWeapon.Infantry=           ; airborne override for ForceWeapon.Infantry
ForceAAWeapon.Units=              ; airborne override for ForceWeapon.Units
ForceAAWeapon.Aircraft=           ; airborne override for ForceWeapon.Aircraft
ForceWeapon.InRange=              ; integer list, -1 is a stop marker
ForceWeapon.InRange.Overrides=    ; float list, cells; <=0 performs no override
ForceWeapon.InRange.TechnoOnly=   ; [General], default yes
ForceWeapon.InRange.ApplyRangeModifiers= ; [General], default no
ForceAAWeapon.InRange=            ; airborne targets try this before ForceWeapon.InRange
ForceAAWeapon.InRange.Overrides=
ForceAAWeapon.InRange.ApplyRangeModifiers=
NoSecondaryWeaponFallback=no      ; do not fall back from primary to secondary
NoSecondaryWeaponFallback.AllowAA=no ; still allow fallback for AA projectiles
```

`MultiWeapon.SelectCount` and `MultiWeapon.IsSecondary` depend on
`MultiWeapon=yes`. The voice keys are read when `ReadMultiWeapon` is active
(`TurretCount > 0` or `MultiWeapon=yes`) and `WeaponCount > 0`;
`VoiceIFVRepair` is read for every type and turns Phobos reading on by itself.
The voice state follows Phobos' per-pass `ParseVoiceWeaponAttacks`: it clears
when `ReadMultiWeapon` is false, trims to `WeaponCount`, an absent key keeps the
previous pass's value, and only a newly created slot inherits that pass's
normal voice into the elite slot (an existing slot's elite voice is retained).

## MultiWeapon system

`MultiWeapon=yes` makes the type read `Weapon1..WeaponCount` (and matching
`EliteWeaponN`) instead of `Primary`/`Secondary`, with no turret required. The
Phobos hook at `0x7128B2` also sends `TurretCount > 0` types through the numbered
path, so a turreted unit with `Gunner=no` can use the extra slots.

Selection follows `SelectMultiWeapon` (`0x6F3428`): the candidate count is
`min(WeaponCount, MultiWeapon.SelectCount)`. Fewer than 2 candidates returns
slot 0 directly; exactly 2 falls back to the stock selection ladder unless
`NoSecondaryWeaponFallback=yes`; 3 or more enters multi-weapon selection: it
first checks secondary candidates (indices in `MultiWeapon.IsSecondary`,
otherwise slots from 1), giving anti-air, anti-naval, drain and electric-assault
weapons priority through `MultiWeaponCanFire` and remembering the others, then
scans the remaining slots from 0 for the first weapon that can fire.
`NeverUse=yes`, failed anti-air requirements, zero `Verses`, and disallowed
target kinds are skipped; if none can fire, slot 0 is returned. Weapons outside
`SelectCount` remain reachable through explicit weapon-index paths such as
`DeployFireWeapon`; guard range (`GetMultiWeaponRange`) covers the selectable
slots and threat bits cover every active slot.

`0x6F3428` runs Phobos `SelectForceWeapon` (`Ext/TechnoType/Body.cpp:66`) and
then `SelectMultiWeapon` before the stock branches. `ForceWeapon*` returns the
first non-negative weapon index in this order: target state keys
(`Naval.Decloaked`, `Cloaked`, `Disguised`, `UnderEMP`),
`ForceWeapon.InRange` / `ForceAAWeapon.InRange` (the AA list is tried first
against airborne targets and respects `TechnoOnly`), then target category keys
(`Buildings`/`Defenses` split by `BuildCat=Combat`, `Infantry`/`Units`/`Aircraft`
with their `ForceAAWeapon` airborne overrides, `Naval.Units` naval override).
InRange entries are checked in order: positive entries use the cell distance
from `Overrides`, or the weapon `Range` with modifiers when
`ApplyRangeModifiers=yes`; a negative entry stops without forcing as soon as the
current distance is within the effective range. In VERA `ApplyRangeModifiers`
reuses `range_with_attach_effects` (crate upgrades, AttachEffects, WASM modules
and transport range sources). Without an override and with
`ApplyRangeModifiers=no`, the reference Phobos source keeps the range at 0.

`NoSecondaryWeaponFallback=yes` stops the stock `PickWeaponIndex` hook
(`0x6F36DB`) from falling back to the secondary weapon while the primary can
fire. `NoSecondaryWeaponFallback.AllowAA=yes` keeps that fallback for airborne
targets whose secondary projectile has `AA=yes` (plus the existing no-ammo
weapon exception). In `SelectMultiWeapon`, `AllowAA=yes` turns off the
secondary-first sweep for airborne targets, scanning from slot 0 in order
(the secondary is still tried when slot 0 cannot fire).

`MultiWeapon.IsSecondary` is a zero-based weapon index list. Without it, the
Phobos source rule `IsSecondary(index) = index != 0` applies (slot 0 primary,
slot 1 and up secondary); Gattling types and `TurretCount > 0 && Gunner=yes`
keep stock selection.

The live-world checks of Phobos `MultiWeaponCanFire` are wired into the runtime
selection entry points: weapons without `SkipWeaponPicking` check terrain/class
eligibility, `CanTargetHouses`, `MinHealth`/`MaxHealth` and AttachEffects; live
targets additionally check attached bombs and bomb-disarm weapons, Temporal
warp-out, parasite, mind-control and draining states. Upgraded buildings and
`CanOccupyFire=yes` buildings keep the stock slot 0/1 path for threat bits and
average damage.

## Per-weapon attack voices

With `ReadMultiWeapon` active (a turret or `MultiWeapon=yes`) and weapons
present, the type reads `VoiceWeaponNAttack` and `VoiceEliteWeaponNAttack` per
slot. Hook `0x7090A0` tries the repair-weapon voice first, then the current
weapon's specific voice, then the primary/secondary override chosen through
`IsSecondary`, and finally the random `VoiceAttack` list. A missing elite voice
inherits the normal one when the slot is created; explicit `none` or `<none>`
suppresses the elite voice without falling back to the normal one. Under Phobos
the repair-weapon voice is the type's own `VoiceIFVRepair`, or for `FV` without
one `[General] VoiceIFVRepair`; the Ares `VoiceRepair` key is not consulted.

## WarpIn and WarpOut weapons

Normal teleport movement (`process_teleport_locomotor`) detonates
`WarpOutWeapon` at the departure point right after the WarpOut animation. It
then measures the distance crossed and, after the WarpIn animation, detonates
`WarpInWeapon`, or `WarpInMinRangeWeapon` when the distance crossed (leptons)
is below `ChronoRangeMinimum`. `WarpInWeapon.UseDistanceAsDamage=yes` replaces the
selected WarpIn weapon's damage with the whole cells crossed (distance divided
by leptons per cell). Both weapons use the teleporter itself as caller and
affect it; `WarpInWeapon.FireAsSelf` and `WarpOutWeapon.FireAsSelf` were removed
in Phobos DevBuild #28 and are not read. Chronosphere warps remain unchanged.

## VERA20K implementation

- `rules/object_type`, `rules/native_processing/pass_techno.rs`: key reading,
  slot storage, `IsSecondary`, `ForceWeapon*`/`NoSecondaryWeaponFallback`,
  voices, warp references and rules digest.
- `sim/combat/combat_weapon.rs`, `fire_error.rs`, `greatest_threat.rs`,
  `threat_range.rs`: selection, forced weapons, `PickWeaponIndex`, damage
  average, threat bits and guard range.
- `sim/combat/phobos_multiweapon.rs`: live-world range/AttachEffects checks for
  `MultiWeaponCanFire` and forced weapons.
- `sim/world/object_entry.rs`, `sim/movement/path_batch.rs`: world-sensitive
  weapon selection for terrain objects and batch-cache bypasses.
- `sim/world/selection_voice.rs`: weapon voice priority.
- `sim/world/object_turn.rs`: warp weapon detonations.
- `sim/world/sim_combat_commit.rs`: shared immediate-detonation helper.

## Remaining differences

- `ForceWeapon.InRange.ApplyRangeModifiers` only covers VERA's
  `range_with_attach_effects` sources; Phobos `VeteranRange` and the `RANGE`
  promotion-ability modifier are not read yet.
- Phobos `GetWeaponIndexAgainstWall` (`0x6F33CD`) and `NoAmmoWeapons`
  (`0x6F3415`) are not ported yet, so `NoSecondaryWeaponFallback` on wall
  targets and `NoAmmoWeapons` combinations are not covered.