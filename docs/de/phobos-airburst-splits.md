# Airburst, Splits und Shrapnel

Diese Phobos-Projektil-Erweiterungen ersetzen den nativen Airburst-Schwanz
(`0x00469EBA..0x0046A290`) und erweitern den Shrapnel-Lauf in
`BulletClass::SpawnShrapnel @ 0x0046A310`. Sie sind in jedem Build enthalten
und spielen nur bei aktivem Phobos-Schalter (`rules.phobos()`); Retail-Daten
enthalten keinen dieser Schlüssel.

## Splits und Airburst

```ini
[SOMEPROJECTILE]
Splits=no                         ; Phobos-Split; Ares liest denselben Schlüssel
Splits.TargetingDistance=5.0      ; Zellen
Splits.TargetingDistance.Cylindrical=no
Splits.TargetCellRange=3          ; Zellen; negativ deaktiviert Zellziele
Splits.AllowRepeatTargets=no
Splits.UseWeaponTargeting=no
RetargetAccuracy=0.0              ; Wahrscheinlichkeit für das Originalziel
RetargetSelf=yes
RetargetSelf.Probability=0.5
AroundTarget=                     ; Standard ist der Splits-Wert

AirburstSpread=1.5                ; Zellen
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

`Airburst=` oder `Splits=` nimmt die Airburst-Zweige von
`BulletClass::Explodes` und den Phobos-Emitter, sodass die native äußere
Cluster-Schleife keine Koordinate mehr zieht. Bei aktivem Phobos gewinnt
Phobos' `Splits=` über den Ares-Schlüssel; ohne Phobos bleibt der
Ares-Split-Zweig verfügbar.

## Streuung

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; Zellen; native RandomRanged(0x100,0x200)
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; Zellen; nur FlakScatter= und Inviso=
BallisticScatter.Max=              ; Standard [CombatDamage] BallisticScatter
Gravity=6.5                       ; Ballistik-Gravitation; bei Phobos aus ignoriert
```

`ClusterScatter` ersetzt das native `RandomRanged(0x100, 0x200)` nach jedem
Cluster. `BallisticScatter` ersetzt die Grenzen `0..[CombatDamage]
BallisticScatter` der Flak-Platzierung; die native `*2`-Umrechnung gilt weiter
für beide Grenzen.

`Gravity=` ist eine Phobos-spezifische Überschreibung der
Projektil-Gravitation. Der Schlüssel wird auch bei ausgeschaltetem Phobos
gelesen, aber dann läuft der native Pfad über `[General] Gravity=`; die
Überschreibung gilt nur bei aktivem `rules.phobos()`.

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

Die nullbaren Projektil-Schlüssel überschreiben die `[CombatDamage]`-Werte.
`AffectsGround` lässt eine Einschlagzelle ohne Bodenobjekt zu;
`AffectsBuildings` lässt einen Gebäudekopf zu und merkt ihn als initiales
Gebäude, das spätere Ringfragmente überspringen. `IgnoreHitBuildings`
verhindert, dass spätere Fragmente dasselbe mehrzellige Gebäude erneut
anvisieren. `UseWeaponTargeting` ersetzt den Alliierten-Test durch
`LegalTarget`, `Verses`, `CanTargetHouses`, `CanTarget`-Lebens-/Veteranzen-
und AttachEffect-Filter der Shrapnel-Waffe. Phobos leitet
`SkipWeaponPicking` für eine Waffe ab, deren `CanTarget`, `CanTargetHouses`,
Lebensbereich, `CanTargetVeterancy` und AttachEffect-Listen alle ihre
Standardwerte haben; dann bleiben `LegalTarget` und `Verses`, der Rest
einschließlich der Zellprüfung entfällt. Terrain läuft durch denselben Zweig:
Ohne Techno entfallen Haus-, Kategorie-, Lebens-, Veteranzen- und
AttachEffect-Prüfungen.
`ObeyWarheadTriggerConditions` prüft vor den Shake-Zügen und dem
Warhead-Körper die Bedingungen `AffectsAbovePercent`/`AffectsBelowPercent`,
`AffectsVeterancy`, neutral und `AffectsInvokerOnly`; bei Fehlschlag springt
die Detonation zu den Einschlag-Extras (`0x469AA4`).

## Restpunkte

- Die Zufalls-Zellphase wählt eine Zelle, kein Objekt; ein Gebäude in dieser
  Zelle kann daher auch mit `Shrapnel.IgnoreHitBuildings=yes` getroffen werden.
  Auch Phobos' Fallback filtert keine Objekte, das ist also das native/
  Phobos-Verhalten und keine zusätzlich fehlende Prüfung.
- `Splits.UseWeaponTargeting` wendet `AA`/`AAOnly` des Kindprojektils nach den
  Waffenfiltern an; der Shrapnel-Zweig liest nur die Kindwaffe.
