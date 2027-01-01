---
layout: default
title: "Optional Phobos custom radiation types"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos custom radiation types

With the Phobos switch on, the game registers `[RadiationTypes]`, binds object
weapons with `RadType=`, and reads the per-type radiation keys. With the switch
off it retains the original single global `[Radiation]` configuration.

Each weapon's `RadType=` names a `[RadiationTypes]` entry; an absent or empty
name binds the default `Radiation` entry, which reads the vanilla `[Radiation]`
section. An unlisted name is a distinct type with the global parameters, as
Phobos's `FindOrAllocate` read creates it; a weapon `RadType=` also joins the
catalog before the per-type reads, so its own `[Name]` section applies even when
`[RadiationTypes]` never lists it. A name longer than Phobos' 31-byte
`Name[32]` payload keeps its full spelling as the site identity, so it stays a
different type from a listed name that fills the payload even when their
prefixes match. Every key is nullable: an omitted key
falls back to the global value, so a later Rules layer that omits a key retains
the earlier layer's read.

In `rulesmd.ini`:

```ini
[RadiationTypes]
0=SOMERADTYPE

[SOMEWEAPON]                       ; WeaponType
RadType=SOMERADTYPE                ; RadType to use instead of default of [Radiation]

[SOMERADTYPE]                      ; RadType
RadDurationMultiple=1              ; integer
RadApplicationDelay=16             ; integer
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadLevelMax=500                    ; integer
RadLevelDelay=90                   ; integer
RadLightDelay=90                   ; integer
RadLevelFactor=0.2                 ; floating point value
RadLightFactor=0.1                 ; floating point value
RadTintFactor=1.0                  ; floating point value
RadColor=0,255,0                   ; integer - Red,Green,Blue
RadSiteWarhead=RadSite             ; WarheadType
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean

[Radiation]
UseGlobalRadApplicationDelay=true  ; boolean
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean
```

The bound type owns the site's lifetime (`RadDurationMultiple`), decay cadence
(`RadLevelDelay`), light (`RadLightDelay`, `RadLightFactor`, `RadTintFactor`,
`RadColor`), the creation-time level clamp (`min(RadLevel, RadLevelMax)`), and
the damage a foot takes: the per-cell levels group by bound type, each type's
sites apply `min(level, remaining share of RadLevelMax) x RadLevelFactor`
through the type's own `RadSiteWarhead`. When `UseGlobalRadApplicationDelay` is
false, each type's own `RadApplicationDelay` gates its sites instead of the
shared global gate. An unlisted `RadSiteWarhead` is allocated as Phobos'
constructor-default warhead (`Damage=0`, no effects), so a typo never inherits
the real `[Radiation]` warhead and the site still resolves a valid type handle.

A direct radiation hit that kills a unit ends its movement for that frame,
unless the unit was already sinking, or falling with no Magnetron holding it.
An attack dog or other `NotHuman=yes` infantry can stay active while its death
animation plays. If a `RadSiteWarhead.Detonate=yes` blast kills it, it still
takes that step, even if it survived a direct hit earlier in the same frame.

A second detonation merges into an existing site only when its center, spread,
bound type and invoker agree; otherwise it becomes an independent site even at
the same center. Each cell keeps one integer contribution per site, so two
sources of the same type at one cell sum there while different types are
damaged separately. This differs from retail, which adds every detonation at a
center into one site and whose cell total then passes through one global
`RadLevelFactor`; where a mod relies on that, its numbers may need retuning.
The per-site contributions enter the simulation state hash and the save.
A detonation whose center falls outside the map creates no site and consumes no
site id, matching `MapClass::IsWithinUsableArea` / `TryGetCellAt` before native
site creation.

A merge adds `min(RadLevel, RadLevelMax - what is left of the site)`, so a shot
into a faded field refreshes it up to the cap. A deployed Desolator fires again
once its field is gone, not below a third of the weapon's `RadLevel` as in the
original. With Ares on as well, any level left at its cell holds it back; with
Phobos alone, a field that started below that third does not.

`RadColor` reaches the field through the site's light, and the theater has no
say when the Phobos switch is on. Retail `RadSiteClass::Activate` substitutes
signed -128 for the red and blue channels when `Scenario+1258 == SNOW1`
(`RadSite65B5EA..65B684`), so a retail field takes its color from the theater on
snow maps. Phobos never runs that code: it replaces the whole activation with
`RadSiteExt::CreateLight`, which tints from the bound type's `RadColor` alone —
all three channels, `min((1000 * channel / 255) * RadTintFactor, 2000)` — with
no theater test anywhere in `Ext/RadSite`. A `RadColor=255,0,255` type is
therefore purple on every scenario, snow included, while a game with the switch
off keeps the retail substitution.

The retained Rules registry owns the ordered catalog; the type's canonical
name, every global radiation value that changes play, weapon `RadType=` and
`RadLevel=` and the bound weapon IDs enter the simulation configuration hash,
and the catalog crosses the save boundary with the retained Rules records. A save
written before this writer stores retail's center-keyed sites and gains
identities when loaded; a Phobos save stores the identity-keyed sites and
per-site cell contributions directly. Both shapes load into the same world.

`RadHasOwner` and `RadHasInvoker` attribute a site's damage.
`RadSiteExt::CreateInstance` copies the detonating round's house and firer onto
the site only when the bound type asks for them, a merge keeps the existing
site's copies, and each Foot damage call passes them to `ReceiveDamage` — the house
as its source house (native alliance and credit rules) and the firer as its
source object. A type without the flags keeps neither, so its radiation keeps
hitting every house neutrally.

Buildings take radiation with the Phobos switch on through
`BuildingClass_AI_Radiation @ 0x0043FB23`, the branch that follows the
operational edge sample at `0x0043FB20`. It runs for every live building each
frame over the building's foundation cells, groups each cell's sites by bound
type, clamps each type's summed level at its `RadLevelMax` and applies its
`RadLevelFactor` through its own warhead to the building. The shared gate is
`RadApplicationDelay.Building`; its default `0` means "skip", so stock rules
leave buildings immune even with the switch on and a mod opts in by setting a
delay. Immune buildings, warp-out and temporal states skip the branch, and the
type's warhead verses still decide the damage. `RadBuildingDamageMaxCount`
limits how many accepted hits one site may deal to the building in one
building AI pass, shared across every foundation cell; it defaults to `-1`
(unlimited) and resets for each pass. Current Phobos tests that counter without
ever incrementing it; VERA applies the limit as documented.

`RadSiteWarhead.Detonate` turns a site's Foot damage into a warhead detonation at
the target instead of a direct `ReceiveDamage` call, so the warhead's own
`CellSpread`, verses and effects apply around the victim.
`RadSiteWarhead.Detonate.Full` selects the `WarheadTypeExt::DetonateAt` form,
which reaches `BulletExt::Detonate` and runs the ordinary detonation animation
and flash; its animation uses the same Phobos `AnimList`/`SplashList`
selection, `Conventional.IgnoreUnits` gate, `CreateAll`, `Scatter*`,
`CreationInterval`, `PlayAnimAboveSurface`/`PlayAnimUnderground` and
`AnimZAdjust` tail as a fired non-`Inviso` Bullet, with the victim's
coordinates as impact and the casting House as invoker. Without it the site
makes the bare area call that `DamageAreaWithTarget` makes; the intended target
is kept even when the warhead has `CellSpread=0` by adding it as a direct
receiver if the ordinary scan omitted it, and the per-target
`DetonateOnOneUnit` crit and attach effects still run. An unlisted
`RadSiteWarhead` resolves to the constructor-default warhead, not to the real
`[Radiation]` warhead.

Malformed data can make a site's lifetime zero, and a valid short-lived site
whose duration is shorter than one `RadLevelDelay` can also have zero level
steps. VERA keeps outside data from stopping the game: a zero-lifetime site
publishes no light and retires on the next tick, and a decay step with zero
level steps clears the cell without dividing. In native code, a zero-lifetime
light fade divides by zero with a signed IDIV, whereas Phobos' level-step
decay divides by `LevelSteps` in floating point.

Phobos' `CellExt::RadLevels` is a `std::vector<RadLevel>` appended when each
site activates, so a cell's type groups form in site-creation order. VERA
stores each cell's sites in an ordered map keyed by stable site ID, allocated
in creation order, so the groups act in the same order; each group's level
clamp and per-site damage are unchanged.

This feature does not load Phobos DLLs or establish complete mod compatibility.
