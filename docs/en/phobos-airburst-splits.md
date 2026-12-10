# Airburst, splits and shrapnel

These Phobos projectile extensions replace the native airburst tail
(`0x00469EBA..0x0046A290`) and extend the shrapnel walk at
`BulletClass::SpawnShrapnel @ 0x0046A310`. They are compiled into every build
and play only when the game's Phobos switch is on (`rules.phobos()`); retail
data carries none of the keys.

## Splits and airburst

```ini
[SOMEPROJECTILE]
Splits=no                         ; Phobos split arm; Ares reads the same key
Splits.TargetingDistance=5.0      ; cells
Splits.TargetingDistance.Cylindrical=no
Splits.TargetCellRange=3          ; cells; negative disables cell targets
Splits.AllowRepeatTargets=no
Splits.UseWeaponTargeting=no
RetargetAccuracy=0.0              ; probability of keeping the original target
RetargetSelf=yes
RetargetSelf.Probability=0.5
AroundTarget=                     ; defaults to the Splits value

AirburstSpread=1.5                ; cells
Airburst.UseCluster=no
Airburst.RandomClusters=no
Airburst.TargetAsSource=no
Airburst.TargetAsSource.SkipHeight=no
AirburstWeapon.ApplyFirepowerMult=no
AirburstWeapon.SourceScatterMin=0.0
AirburstWeapon.SourceScatterMax=0.0
AirburstWeapon.UseFiringEffects=no
AirburstWeapon.HeadToTarget=no
AirburstWeapon.RadialFireSegments=0
```

`Airburst=` or `Splits=` takes the airburst arms of
`BulletClass::Explodes` and the Phobos emitter, so the native outer cluster
loop draws no coordinate. A Phobos `Splits=` wins over Ares' key when Phobos
plays; without Phobos the Ares split arm remains available.

## Scatter

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; cells; native RandomRanged(0x100,0x200) default
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; cells; FlakScatter= + Inviso= only
BallisticScatter.Max=              ; defaults to [CombatDamage] BallisticScatter
```

`ClusterScatter` replaces the native `RandomRanged(0x100, 0x200)` after each
cluster. `BallisticScatter` replaces the `0..[CombatDamage] BallisticScatter`
bounds of Fire's flak placement; the native `*2` conversion still applies to
both bounds.

## Shrapnel

```ini
[CombatDamage]
Shrapnel.AffectsGround=no
Shrapnel.AffectsBuildings=no
Shrapnel.IgnoreHitBuildings=no
Shrapnel.UseWeaponTargeting=no
Shrapnel.ObeyWarheadTriggerConditions=yes
IgnoreInvokerState=yes

[SOMEPROJECTILE]
Shrapnel.AffectsGround=
Shrapnel.AffectsBuildings=
Shrapnel.IgnoreHitBuildings=
Shrapnel.UseWeaponTargeting=
Shrapnel.ObeyWarheadTriggerConditions=
```

The per-projectile nullable keys override the `[CombatDamage]` values.
`AffectsGround` admits an impact cell with no ground object;
`AffectsBuildings` admits a building head and makes it the emission's initial
building, which later ring fragments skip. `IgnoreHitBuildings` stops later
fragments from targeting a multi-cell building already hit by this emission.
`UseWeaponTargeting` replaces the stock ally test with the shrapnel weapon's
own `LegalTarget`, `Verses`, `CanTargetHouses`, `CanTarget` health/veterancy and
AttachEffect gates. `ObeyWarheadTriggerConditions` applies the warhead's
`AffectsAbovePercent`/`AffectsBelowPercent`, `AffectsVeterancy`, neutral and
`AffectsInvokerOnly` conditions to a Techno impact before the shake draws and
the warhead body; failing them jumps to the impact extras (`0x469AA4`).

## Residuals

- The random-cell phase of the shrapnel walk still targets a building's
  foundation even with `Shrapnel.IgnoreHitBuildings=yes`, matching Phobos'
  fallback when too few ring targets exist.
- Terrain is still admitted without `Shrapnel.UseWeaponTargeting`; Phobos
  gives Terrain no weapon-targeting filter either.
- `Splits.UseWeaponTargeting` applies the child projectile's `AA`/`AAOnly`
  after the weapon's own filters, as Phobos does; the shrapnel arm reads only
  the child weapon.
