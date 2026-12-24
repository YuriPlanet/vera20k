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
slot 0 directly; exactly 2 falls back to the stock selection ladder; 3 or more
enters multi-weapon selection: it first checks secondary candidates (indices in
`MultiWeapon.IsSecondary`, otherwise slots from 1), giving anti-air, anti-naval,
drain and electric-assault weapons priority through `MultiWeaponCanFire` and
remembering the others, then scans the remaining slots from 0 for the first
weapon that can fire. `NeverUse=yes`, failed anti-air requirements, zero
`Verses`, and disallowed target kinds are skipped; if none can fire, slot 0 is
returned. Weapons outside `SelectCount` remain reachable through explicit
weapon-index paths such as `DeployFireWeapon`; guard range
(`GetMultiWeaponRange`) covers the selectable slots and threat bits cover every
active slot. `ForceWeapon*` is not implemented (see Known gaps).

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
  slot storage, `IsSecondary`, voices, warp references and rules digest.
- `sim/combat/combat_weapon.rs`, `fire_error.rs`, `greatest_threat.rs`,
  `threat_range.rs`: selection, damage average, threat bits and guard range.
- `sim/combat/phobos_multiweapon.rs`: live-world checks for
  `MultiWeaponCanFire`.
- `sim/world/selection_voice.rs`: weapon voice priority.
- `sim/world/object_turn.rs`: warp weapon detonations.
- `sim/world/sim_combat_commit.rs`: shared immediate-detonation helper.

## Known gaps

- `ForceWeapon*`, `MultiWeapon.NoSecondaryWeaponFallback` and
  `MultiWeapon.NoSecondaryWeaponFallback.AllowAA` are not implemented and stay
  at their constructor defaults (off).
- The batch-approach cache still uses only its geometry/ownership invalidations;
  live `MultiWeaponCanFire` state such as an attached bomb that changes none of
  those keys can reuse the previous pass's selected weapon.