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

`Airburst.RandomClusters=yes` zieht jeden Cluster als `RandomRanged(0, Count)`
einschließlich `Count`; der Zusatzwert ist der `ProjectileTarget::None`-Sentinel,
der diesen Cluster überspringt. Das entspricht Phobos' Aus-dem-Bereich-Ziehen
und nicht einem eindeutigen Zufalls-Shuffle.

## Streuung

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; Zellen; native RandomRanged(0x100,0x200)
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; Zellen; nur FlakScatter= und Inviso=
BallisticScatter.Max=              ; Standard [CombatDamage] BallisticScatter
Gravity=6.5                       ; Ballistik-Gravitation; nur bei Phobos=no ignoriert
```

`ClusterScatter` ersetzt das native `RandomRanged(0x100, 0x200)` nach jedem
Cluster. `BallisticScatter` ersetzt die Grenzen `0..[CombatDamage]
BallisticScatter` der Flak-Platzierung; die native `*2`-Umrechnung gilt weiter
für beide Grenzen.

`Gravity=` ist eine Phobos-spezifische Überschreibung der
Projektil-Gravitation. Der Schlüssel schaltet Phobos ein; erst ein explizites
`[General] Phobos=no` hält es aus, dann läuft der native Pfad über
`[AudioVisual] Gravity=`. Die Überschreibung gilt nur bei aktivem
`rules.phobos()`. Phobos parst den Wert über binary32, sodass `1e39` unendlich
wird und akzeptiert wird. VERA behält diese Autor-Bits für die
Konfigurationsidentität, behandelt einen nicht-finiten Wert zur Laufzeit aber
als nicht gesetzt, weil die deterministische x87-Teilmenge keine Unendlichkeit
kennt; dann gilt `[AudioVisual] Gravity=`.

## Laser-Tracking

```ini
[AudioVisual]
LaserPositionUpdate.StopOnFirerConvert=no   ; globaler Standard

[SOMEWEAPON]
LaserPositionUpdate=none                    ; none | firer | target | all
LaserPositionUpdate.StopOnFirerConvert=     ; waffenweite Nullable-Überschreibung
```

`LaserPositionUpdate=` liest die Endpunkte eines lebenden Lasers in jedem Frame
neu. `firer` folgt dem Welt-FLH des Schützen plus dem beim Erzeugen gespeicherten
Offset, `target` folgt dem Zielobjekt und `all` beiden. Ein Gebäude mit
`MaxNumberOccupants > 0` verfolgt seinen Schützen nie, entsprechend Phobos'
Besatzungszweig. `LaserPositionUpdate.StopOnFirerConvert=yes` löscht den
Schützen-Endpunkt, wenn sein Typ nach dem Schuss wechselt; der Waffenschlüssel
überschreibt den `[AudioVisual]`-Standard. Ein entferntes Objekt löscht nur
seinen Endpunkt und behält die zuletzt gezeichnete Koordinate. Shrapnel-Laser
und Airburst-/Split-Kindlaser übergeben `IgnoreShooter=true` und verfolgen daher
nur ihr Ziel. Der aktivierte Hauptstrahl eines `DiskLaser` nutzt dieselben
Tracking-Daten; seine rotierenden Segmentstrahlen behalten feste Endpunkte.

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
`LegalTarget`, `Verses`, `CanTargetHouses`, `CanTarget`-Lebens-/Veteranzen- und
AttachEffect-Filter der Shrapnel-Waffe. `IsStrange`-Gebäude
(`ConsideredVehicle=yes` oder ein 1x1-`UndeploysInto`-Gebäude) verwenden das
`units`-Bit, gewöhnliche Gebäude das `buildings`-Bit. Phobos leitet
`SkipWeaponPicking` für
eine Waffe ab, deren `CanTarget`, `CanTargetHouses`, Lebensbereich,
`CanTargetVeterancy`, `CanTarget.DriverKilled` und AttachEffect-Listen alle ihre
Standardwerte haben; dann bleiben `LegalTarget` und `Verses`, der Rest
einschließlich der Zellprüfung entfällt. `CanTarget.DriverKilled` ist
standardmäßig yes; nur ein explizites `no` schaltet den Schnellpfad ab, und die
Shrapnel-/Split-Hooks prüfen den DriverKilled-Zustand selbst nicht. (Phobos'
`CanFire`/`PickWeaponIndex`-Hooks lehnen ein solches Ziel ab, aber diese
Waffenauswahl-Hooks liegen außerhalb dieser Kette.) Terrain läuft durch
denselben Zweig: Ohne Techno entfallen Haus-, Kategorie-, Lebens-, Veteranzen-,
DriverKilled- und AttachEffect-Prüfungen.
`ObeyWarheadTriggerConditions` prüft vor den Shake-Zügen und dem
Warhead-Körper die Bedingungen `AffectsAbovePercent`/`AffectsBelowPercent`,
`AffectsVeterancy`, neutral und `AffectsInvokerOnly`; bei Fehlschlag springt
die Detonation zu den Einschlag-Extras (`0x469AA4`).

## Verhalten und Zahlenpolitik

- Die Zufalls-Zellphase wählt eine Zelle, kein Objekt; ein Gebäude in dieser
  Zelle kann daher auch mit `Shrapnel.IgnoreHitBuildings=yes` getroffen werden.
  Auch Phobos' Fallback filtert keine Objekte; das ist natives/Phobos-Verhalten,
  das VERA beibehält.
- `SplitsProjectileCheck` läuft vor `IsAllowedSplitsTarget`, wie in Phobos;
  der Shrapnel-Zweig liest nur die Kindwaffe. Beide sind reine `&&`-Gates.
- Ein `Gravity=`, dessen binary32-Cast unendlich ist (etwa `1e39`), wird als
  Autorwert gelesen und gehasht. VERA klemmt ihn für die finiten x87-Pfade auf
  `i32::MAX` (`2147483647`, binary64 `0x41df_ffff_ffc0_0000`) statt auf
  `[AudioVisual] Gravity=` zurückzufallen. Phobos würde die Unendlichkeit in
  die Startberechnung übernehmen; die Klemmung hält den Autorwert endlich und
  deterministisch.
