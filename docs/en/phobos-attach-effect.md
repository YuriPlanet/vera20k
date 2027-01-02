# Optional Phobos AttachEffect

This feature is compiled into every build. It registers `[AttachEffectTypes]`,
attaches those effects from warheads, weapons and TechnoTypes, and reads the stat,
weapon, tint, discard and critical-hit blocks each effect carries only when the
game's Phobos switch is on: `[VERA] Phobos=` or the Options setting, `[General]
Phobos=`, or any Phobos-only key in the loaded rules (see [Phobos](phobos.md)).
With retail data the switch is off, so a stock game has no attach vector,
instance lifecycle or weapon trigger, and plays as `gamemd.exe` does.

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; game frames; negative = indefinite
Duration.ApplyFirepowerMult=no      ; invoker firepower folds into the refreshed duration
Duration.ApplyArmorMultOnTarget=no  ; target armor divides the refreshed duration
Cumulative=no                       ; same-type instances stack
Cumulative.MaxCount=0               ; 0 = uncapped
Powered=no                          ; an unpowered carrier pauses the effect
Cloakable=no                        ; the carrier gains cloak ability
ForceDecloak=no                     ; attach decloaks the carrier
Unkillable=no                       ; clamps lethal damage; the carrier survives
PenetratesIronCurtain=no
AllowTransfer=                      ; a type conversion keeps the effect; default no for the type's own, yes for others
AllowTransfer.Convert=              ; overrides AllowTransfer for a type conversion
Animation=                          ; AnimType shown on the carrier
Animation.ResetOnReapply=no         ; refresh kills and recreates the AnimClass
Animation.TemporalAction=none       ; none/hides/temporal/paused/pausedtemporal
CumulativeAnimations=               ; per layer count, in attach order
CumulativeAnimations.RestartOnChange=yes ; no changes type in place
Animation.UseInvokerAsOwner=no
Animation.HideIfAttachedWith=       ; hide while these AttachEffectTypes are held
Tint.Color=255,0,0                  ; 0..255 per channel
Tint.Intensity=0.0
Tint.Cumulative=no
FirepowerMultiplier=1.0
ArmorMultiplier=1.0                 ; conditional block below
ArmorMultiplier.Chance=0.0
ArmorMultiplier.Delay=0
ArmorMultiplier.AffectsHouse=       ; owner/allies/enemies/neutral flags
ArmorMultiplier.HitAnim=            ; one plays when the multiplier applies
SpeedMultiplier=1.0
ROFMultiplier=1.0
WeaponRange.Multiplier=1.0
WeaponRange.ExtraRange=0.0          ; cells
WeaponRange.AllowWeapons=           ; empty list = every weapon
WeaponRange.DisallowWeapons=
Crit.Multiplier=1.0                 ; critical-hit block, see the crit page
Crit.ExtraChance=0.0
Crit.AllowWarheads=
Crit.DisallowWarheads=
DisableWeapons=no                   ; active effect answers Rearm
AffectsTarget=All                   ; All/None/Infantry/Units/Aircraft/Buildings
AffectTypes=                        ; only these TechnoTypes carry the effect
IgnoreTypes=                        ; never these TechnoTypes
Groups=                             ; ownership groups for Count gates
DiscardOn=                          ; comma-separated discard conditions
DiscardOn.Health.BelowPercent=0.0
DiscardOn.Health.AbovePercent=0.0
DiscardOn.Ammo.MinimumAmount=0
DiscardOn.Ammo.MaximumAmount=0
DiscardOn.Firing.Count=0
DiscardOn.Missions=                 ; carrier enters one of these Missions
DiscardOn.AIMissions=
DiscardOn.LandTypes=
DiscardOn.Sequences=
LaserTrail.Type=                    ; reserved; no LaserTrail owner yet
ExpireWeapon=                       ; WeaponType fired when the effect ends;
                                    ; ExpireWeapon.TriggerOn=expire/remove/
                                    ; death/discard (comma-separated flags)
ExpireWeapon.UseInvokerAsOwner=no   ; live invoker's current owner, else InvokerHouse
RevengeWeapon=                      ; WeaponType fired back at a damaging firer
RevengeWeapon.AffectsHouse=         ; owner/allies/enemies/neutral flags
RevengeWeapon.UseInvokerAsOwner=no  ; live invoker owner first, then InvokerHouse
ReflectDamage=yes/no                ; reflect a hit back at its firer
ReflectDamage.Warhead=              ; the reflected warhead
ReflectDamage.Override=             ; fixed damage instead of the mirror
ReflectDamage.Multiplier=1.0
ReflectDamage.Chance=1.0            ; 0..1 probability
ReflectDamage.Delay=0
ReflectDamage.AffectsHouse=         ; owner/allies/enemies/neutral flags
                                    ; (the .AffectsHouses spelling is honoured)
```

TechnoTypes attach effects to themselves when created:

```ini
[TANK]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=                ; per-list-position attach delay, frames
AttachEffect.InitialDelays=         ; per-list-position initial delay, frames
AttachEffect.DurationOverrides=     ; per-list-position Duration override
AttachEffect.RecreationDelays=      ; per-list-position re-create delay, frames
OpenTopped.CheckTransportDisableWeapons= ; unset inherits [General]
OpenTopped.UseTransportRangeModifiers=   ; unset inherits [General]
```

A country's list attaches when a Techno is created, and again after an owner
change when `AttachOnOwnerChange=yes` (or the `[General]`
`AttachEffects.AttachOnOwnerChange` default when unset):

```ini
[Americans]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=
AttachEffect.InitialDelays=
AttachEffect.DurationOverrides=
AttachEffect.RecreationDelays=
AttachEffect.AttachOnOwnerChange=no  ; attach when the new owner is this country
```

`OpenTopped.CheckTransportDisableWeapons=yes` makes a passenger in an
open-topped transport refuse fire with `OutOfRange` while the transport's
weapons are disabled (an active `DisableWeapons` effect, a Wasm module
modifier or the Ares timer). A TechnoType's own key overrides
`[General] OpenTopped.CheckTransportDisableWeapons`.

Warheads attach effects on detonation:

```ini
EXAMPLEWH
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=
AttachEffect.InitialDelays=          ; per-list-position first delay
AttachEffect.CumulativeSourceMaxCount=-1   ; negative = no cap
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

Weapons attach effects when they fire (`TechnoClass_FireAt_BeforeTruelyFire`):

```ini
[SOMEWEAPON]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=      ; per-list-position Duration override
AttachEffect.InitialDelays=          ; per-list-position first delay
AttachEffect.CumulativeSourceMaxCount=-1   ; negative = no cap
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

Weapons gate their shots on the carrier's held effects
(`TechnoClass_CanFire 0x6FC339`):

```ini
[SOMEWEAPON]
AttachEffect.RequiredTypes=               ; carrier must hold these
AttachEffect.RequiredGroups=
AttachEffect.RequiredMinCounts=           ; per list position
AttachEffect.RequiredMaxCounts=
AttachEffect.Required.Any=no              ; any one suffices instead of all
AttachEffect.Required.Houses=             ; carrier's owner among these
AttachEffect.DisallowedTypes=
AttachEffect.DisallowedGroups=
AttachEffect.DisallowedMinCounts=
AttachEffect.DisallowedMaxCounts=
AttachEffect.Disallowed.Any=no
AttachEffect.Disallowed.Houses=
AttachEffect.CheckOnFirer=no              ; test the firer instead of the target
AttachEffect.IgnoreFromSameSource=no
AttachEffect.SameSourceOnly=no            ; match only same-source instances
```

The duration factors read the existing combat stages. Each per-type key is a
Phobos nullable: absent uses the global stock value. The stages follow
`[General] Phobos=`, so `no` keeps them out even when the keys exist.

```ini
[CombatDamage]
OpenTransport.DamageMultiplier=1.0   ; global for the passenger's own stage
[BFRT]
OpenTopped.DamageMultiplier=         ; the transport's open-topped stage
[E1]
OpenTransport.DamageMultiplier=       ; the passenger's own stage
[BARRACKS]
OccupyDamageMultiplier=              ; an occupiable building's garrison stage
[BUNKER]
BunkerDamageMultiplier=              ; the tank bunker's stage
```

`OccupyDamageMultiplier` and `BunkerDamageMultiplier` are `BuildingTypeExt`
keys: VERA20K reads them only from a `[BuildingTypes]` section, so a
Vehicle/Infantry/Aircraft section with the same key neither inherits the value
nor turns Phobos on.

The same `BuildingTypeExt` nullable rules cover the combat stages' reload
divisors and a tank bunker's wall cues:

```ini
[CombatDamage]
OccupyROFMultiplier=1.0              ; global garrison reload divisor
BunkerROFMultiplier=1.0              ; global tank-bunker reload divisor
[AudioVisual]
BunkerWallsUpSound=                  ; global entering cue
BunkerWallsDownSound=                ; global leaving cue
[BARRACKS]
OccupyROFMultiplier=                 ; absent inherits [CombatDamage]
[BUNKER]
BunkerROFMultMultiplier=             ; Phobos's spelling; absent inherits [CombatDamage]
BunkerWallsUpSound=                  ; absent inherits [AudioVisual]
BunkerWallsDownSound=                ; absent inherits [AudioVisual]
```

`BunkerROFMultMultiplier` keeps Phobos's doubled `Mult` and applies only to
buildings. Omit a wall sound to use the global cue. An unregistered `none`
or `<none>` selects silence. Other unknown names, including `<default>`, leave
the previous choice in place. All four keys follow `[General] Phobos=`.

## Where VERA20K owns it

- `rules/attach_effect.rs`: the `[AttachEffectTypes]` catalog
  (`AttachEffectTypeClass`, an `Enumerable` whose entries re-read their own
  section on every reached rules pass, keeping the previous value for an
  absent key).
- `rules/phobos_crit.rs` and `sim/combat/crit.rs`: the `Crit.*` block and the
  per-target warhead pass; see [critical hits](phobos-critical-hit.md).
- `rules/warhead_type.rs`, `rules/weapon_type.rs` and
  `rules/object_type.rs`: the warhead-, weapon- and TechnoType-side
  `AttachEffect.*` lists and `OpenTopped.CheckTransportDisableWeapons`.
- `sim/attach_effect.rs`: one instance's timing state and the per-frame AI
  walk — initial delay, re-creation delay, duration refresh, duration tick,
  and the animation each effect shows (`AttachEffectClass::AI`).
- `sim/attach_effect/combat.rs`: one shared `AttachEffectAttachInfo` pass for
  warhead detonations and weapon firing; `sim/combat/world_fire.rs` calls the
  weapon pass at `FireAt_BeforeTruelyFire`.
- `sim/combat/world_fire.rs` and `sim/combat/rof.rs`: the occupant and bunker
  damage and reload stages read the building type's nullable values, falling
  back to `[CombatDamage]`.
- `sim/docking/bunker_link.rs`: the tank bunker's up/down wall sounds read the
  building type's cue, falling back to `[AudioVisual]`.
- `sim/game_entity/attach_effect.rs`: the carrier-side attach sites
  (`CreateAndAttach` gate, stacking counts, source House).
- `sim/combat/world_receiver.rs`: damage-time arms — expire/revenge weapons
  on death (`0x702050`), reflect damage, and the per-target pass that runs
  AttachEffect lists and crit before the native area damage
  (`BulletClass_Detonate 0x46920B`, `MapClass_DamageArea 0x489286`).
- `sim/combat/fire_error.rs` and the weapon-side gate: `Required`/
  `Disallowed` types and groups, counts, `CheckOnFirer`,
  `IgnoreFromSameSource`, `SameSourceOnly`, `Required.Any`/
  `Disallowed.Any`, `Required.Houses`/`Disallowed.Houses`
  (`TechnoClass_CanFire 0x6FC339`); `DisableWeapons` answers Rearm
  (`0x6FC0C5`) and `OpenTopped.CheckTransportDisableWeapons` answers
  OutOfRange after T32/T33 and before T34 (`0x6FC5C7`).
- Presentation: the tint block feeds the existing damage-tint lane; a
  carrier's `ForceDecloak` runs through the stock cloak transitions.
- `sim/world/fly_process.rs`: an aircraft's speed. As in Phobos (`0x4CDA78`),
  `SpeedMultiplier`, the house's speed bonus, a speed crate and a rank with
  `FASTER` reach aircraft as well as ground units. A speed crate gives an
  aircraft its multiplier only with Ares on; the original leaves aircraft out.

With `ApplyPerTargetEffectsOnDetonate=yes`, special impacts such as mind control apply effects before their main action. A positive `CellSpread` checks each nearby ground or airborne target once.

## Residuals

- `LaserTrail.Type` is retained as the raw key text: VERA20K has no
  LaserTrail catalog or trail owner yet, so no trail is drawn.
- `AllowTransfer` and `AllowTransfer.Convert` apply to a type conversion
  only: the old type's own effects leave unless the key keeps them or the new
  type attaches them too, effects from elsewhere stay unless the key or
  `AffectTypes`/`IgnoreTypes`/`AffectsTarget` rules the new type out, and the
  new type's `AttachEffect.AttachTypes` list attaches. No effect moves from
  one techno to another yet.
- `Duration.ApplyFirepowerMult` and `Duration.ApplyArmorMultOnTarget` fold
  the invoking Techno's current firepower and the target's current armor into
  `RefreshDuration`, including an override duration. A refreshed animation
  follows `Animation.ResetOnReapply`; a warped target applies
  `Animation.TemporalAction` in its temporal pass; and a cumulative list
  whose `CumulativeAnimations.RestartOnChange=no` changes the existing
  AnimClass's type in place while keeping the percentage through `End`.
  `DiscardOn.OwnerChange.IgnoreRevertOnExit` reads the transport-exit
  revert latch, which `Passengers.SyncOwner` holds across the owner restore
  when a passenger leaves a transport.
- The duration armor factor now folds the unit armor, the owner country's
  category armor, the unconditional AttachEffect product and the STRONGER rank
  stage; construction also multiplies the new type's own unrestricted
  `ArmorMultiplier` into that divisor, and a reapply applies its own
  `DurationOverrides` value. The restricted-attachment armor arm, whose chance
  is drawn per applicable effect with a warhead and source house, is still not
  modeled. The duration firepower factor now folds the occupied-building,
  bunker and per-type open-topped/transport stages over their globals.
