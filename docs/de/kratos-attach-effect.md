---
layout: default
title: "AttachEffectTypes"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# AttachEffectTypes

Kratos AttachEffectTypes hat keine eigene Typenregistrierung: Jeder Rules-Abschnitt mit einer
`Duration` ungleich null und Effektschlüsseln kann eine AttachEffect-Definition sein. VERA liest
die Kernfelder in `src/rules/kratos_attach_effect.rs` nach `AttachEffectData.h`, `EffectData.h`
und `AttachEffectScript.cpp` (`Duration`, `HoldDuration`, `Delay`, `RandomDelay`, `InitialDelay`,
`InitialRandomDelay`, `Next`, `Group`, `Cumulative`, `MaxStack`, `ResetDurationOnReapply`,
`AttachWithOutTypes`, `AttachOnceInTechnoType`, `Inheritable`/`DiscardOnTransform` und weitere)
und pflegt Instanzliste, Verzögerungen, Lebensdauer, Gruppen und den gefalteten Status-Cache
jeder Entität in `src/sim/kratos_attach_effect.rs`.

Anbringungsquellen:

- `[TechnoType]` `AttachEffectTypes=` und `AttachEffectTypeN`-Gruppen werden beim ersten
  Kratos-Frame einmalig ausgesät;
- Warhead `AttachEffectTypes=`, `AttachToSource=`, `GetEffectTypes=`,
  `CellSpread.MaxAttachTechno=`, `AffectShooter=`, `AffectInAir=` und `AffectStand=` laufen am
  `MapClass::DamageArea`-Hook (`0x489280`) in Entfernungsreihenfolge; `AffectStand=no` überspringt
  Stände und `CanDamageMe` prüft `AllowZeroDamage=`, `EffectsRequireVerses=` und
  `EffectsRequireDamage=` (MaxDamage-Vorschau und realer Schaden in Zielentfernung); Kratos-
  Float-/Prozentlisten folgen der `Parser<double>`-Einfachpräzisions-`%`-Auswertung (`50%` ist 0.5);
- Waffe `Feedback.AttachEffects=` / `Feedback.AttachChances=` /
  `Feedback.AttachToTransporter=` geben beim Feuern Effekte an den Schützen oder dessen
  Transporter zurück;
- `Status.RangeCell`/`RangeMultiplier` addieren sich zur Reichweitenberechnung von
  `In_WeaponRange`/`In_Range`.

Verdrahtete Effekt-/Statusmodule: `Status.FirepowerMultiplier`, `ArmorMultiplier`,
`SpeedMultiplier`, `ROFMultiplier`, `RangeMultiplier`, `RangeCell`, `Cloakable`,
`ForceDecloak`; `Weapon.Disable`; `NoMoneyNoTalk`-Lieferung; `Freeze.Enable`; `DamageSelf`
(`Damage`, `ROF`, `Warhead`, `IgnoreArmor`, `FirepowerMultiplier`, `Peaceful`,
`TriggeredTimes`); `DestroySelf` (`Delay`, `Peaceful`, `InTransport`); `Immune`
(`AntiWarheads`, `AcceptWarheads`, `Radiation`, `Poison`, `PsionicWeapons`, `EMP` sowie
`MindControl`/`Berserk`, `Psychic`, `Chrono`, `EMP` und Parasit-Immunitätsprüfungen; `AntiWarheads`/`AcceptWarheads` sowie `Temporal`/`IsLocomotor`-Immunität des Ziels verweigern außerdem in `CanFire` Zielerfassung und Schuss — die
Immunitätspartikel für „keine Wirkung auf derselben Seite wie der Schütze" fehlen noch);
das übergeordnete Aktivierungsband für Gesundheitsprozente (`ActiveWhenHealthPercent`/
`DeactiveWhenHealthPercent` pausieren/fortsetzen und überspringen die Statusfaltung);
`Transform` (`Transform.Type` wechselt den Einheitentyp während der Laufzeit und stellt den
Originaltyp bei Ende/Tod wieder her); `Counter`/`CountTrigger`
(`Mark`, `Num`/`Max`/`Min`, `RemoveWhenNums`, `ReactionMode`/`Reaction.*`-Schild und
Trefferpunkt-Verbrauch im Schadensempfänger); `Stack` (`Watch`, `WatchMission`,
`Level`/`Condition`, Anhängen/Quell-Abruf und Entfernen); `Ammo`/`AmmoTrigger` (`Num`/`NumType`/
`NumFromSource`, `Action`, `ResetNum`, `RemoveWhenNums`, Trefferreaktion); `Copy` (`From`,
`Watch`, `AttachTo`, `AttachFrom`, `Cut`, `Delay`, `TriggeredTimes`) und `Trace`
(Watch-Filter, Anhanglisten, Ziel-/Quell-/Initialquell-Entfernung, `AttachTo`/`AttachFrom`,
`Delay`, `TriggeredTimes`); `Vampire` (Heilung des Angreifers nach echtem Schaden mit
Chance/Filter/`TriggeredTimes`), `BodySpin` (`Speed`, `SweepPeriod` Rumpf-Drehung),
`DamageReaction` (`Evasion`/`Reduce`/`Fortitude`/`Prevent` mit Chance, Verzögerung,
`TriggeredTimes`, ausgelösten AE-Anhängen und `Anim`/`AnimFLH`/`AnimDelay`-Antwortanimationen) und `DamageControl` (prioritätsgeordnete
Add/Mul-Ausweichen- und Reduce/Fortitude-Segmente, Prevent mit Regroup, Frame-Zähler,
ausgelöste AE-Anhänge und `Anim`/`AnimFLH`/`AnimDelay`-Antwortanimationen) vor Rüstung/Verses; `Revenge` (`DamageSelfPercent`,
`DamageEnemyPercent`, `DamageSourcePercent`, `Realtime`/Todesende, `FromSource`/`ToSource`,
`ActiveOnce`, Chance-/Warhead-Filter, ausgelöste AE am Racheziel und `WeaponIndex` bzw.
benutzerdefinierte Waffenliste `Types`, die am Schadensende über einen Follow-up auf das
Racheziel feuern) bei echtem Schaden;
`TurretSpin` (`Speed`/`SweepPeriod` Turm-Drehung) und `Broadcast` (`Rate`-getakteter
Bereichsscan mit `Types`/`GetTypes`, Filtern, Entfernungssortierung und `MaxAttachTechno`);
`Teleport` (`MoveTo`/`Offset` als ausrichtungsrelative FLH, `RangeMin`/`RangeMax`,
`Distance`, `Delay`, `ClearTarget` und `TriggeredTimes` versetzen den Host), `Scatter`
(erster Frame wandelt `MoveToFLH` in eine Zielzelle um, danach Scatter-Follow-up),
`BlackHole` (frame-weiser `Range`/Elite-`EliteRange`/Filter-/Entfernungsscan zieht Nicht-Host-Einheiten mit
`CaptureSpeed`, `FullAirspace`/`ClearTarget` zum Host), `GiftBox` (spawnt beim Host-Tod oder beim
Absinken der Gesundheit auf `OpenWhenHealthPercent` nach `Delay`/`RandomDelay` Geschenke über
`Types`/`RandomType`/Gewichte, `Chances`, `Nums`, `Dynamic`/`DynamicFromSource`, mit
`OnlyOpenWhenMarks`, Elite-`EliteTypes`-Wechsel mit Neuberechnung der Verzögerung, `RandomRange`-Zufallszellen und
erzwungene Host-Zelle bei `RandomRange<=0`, `Remove`/`Explodes`-Aufräumen,
`HealthNumber`/`InheritHealthNumber`/`IsTransform`-Gesundheitsvererbung und Transformationszwang,
`InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE` (inklusive `RemoveEffects` und Übernahme überlebender AE),
`ForceMission`, `InheritTarget` (übernimmt Ziel und Mission, wenn angreifbar), `RealCoords` (Abwurf an Host-Koordinaten, also der Fundamentmitte eines Gebäudes), `RandomToEmptyCell`/`EmptyCell`-Belegungsprüfung mit Rückfall auf die Host-Zelle ohne freie Kandidaten, Streuen ohne Ziel sowie Auswahlübernahme vom Host);
`Host` (nutzt denselben Spawn-Pfad und erzwingt `Remove=no`, `Destroy=no`, `EmptyCell=yes`,
Standard-`RandomRange=1` und deaktiviert Passagier-/ROF-/Munitions-/AE-Vererbung gemäß `HostData`),
`DestroyAnim` (spielt beim Host-Tod die konfigurierte `Types`/`Random`-Animation) und
`AttackBeacon` (`Rate`/`TriggeredTimes`-getakteter Scan nach wartenden/Wach-Einheiten in Reichweite;
Basis- oder `EliteData`-`Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell`
und Gesamt-`Count` begrenzen die Rekrutierung auf Host bzw. Host-Zelle, markiert rekrutierte Einheiten mit `AttackBeaconRecruited` und löscht ihr erzwungenes Ziel nach ihrem nächsten Schuss, standardmäßig nur
das eigene Haus und bei zivilen Hosts deaktiviert; nutzt 3D-Lepton-Entfernung mit 0,5-facher Skalierung
für Luftfahrzeuge und filtert Kandidaten über `SelectWeapon` + Warhead-Rüstungs-Multiplikator + `GetFireError`-`CanAttack`) und `Animation` (spielt beim Start
`ActiveAnim`, hält `IdleAnim` am Host und entfernt sie beim Ende synchron, danach
`DoneAnim`; Slot-`Offset` dreht mit der Körperausrichtung des Hosts, `IsOnWorld` bindet ihn an die Weltachsen, und `IsOnTurret` addiert den Art-`TurretOffset` und dreht mit der Turmausrichtung; `Anim.Idle.RemoveInCloak` (standardmäßig aktiv) beendet die Leerlaufanimation, während der Host getarnt ist oder übergeht, und erzeugt sie bei Sichtbarkeit neu; `Anim.Idle.TranslucentInCloak` (mit `RemoveInCloak=no`) macht die Leerlaufanimation bei Tarnung halbtransparent und stellt sie beim Enttarnen wieder her; `Anim.Idle.Visibility` filtert sie für den lokalen Beobachter nach `OWNER`/`ALLIES`/`ENEMIES`/`NONE`), `DamageSelf.WarheadAnim`
(spielt bei jedem Auslösen die Einschlaganimation des Warheads) und
`DamageSelf.Decloak` (ohne es verliert ein getarnter Host direkt Gesundheit statt
`ReceiveDamage` zu durchlaufen, außer der Treffer ist tödlich; mit ihm normaler
Receiver), `DamageSelf`/`BlackHole`-`Powered`/`DeactiveWhenCivilian`-Gates (`BlackHole` erhöht
den Cooldown vor der Zivilistenprüfung wie im Upstream), Basis-`Dynamic`/`DynamicFromSource`,
das für `GiftBox`/`Host` sowohl die Basis- als auch die Eliteliste füllt (`EliteTypes` wird
überschrieben), `Feedback`-`DeactiveWhenCivilian`-Filter für Schützen der Zivilistenseite, und `FireSuper` (löst nach einem erfolgreichen Schuss konfigurierte Superwaffen
über Basis- oder Elite-`WeaponIndex`, `Reload`, `ToTarget`, Elite-`EliteTypes`/`EliteChances`/`EliteRealLaunch`,
`Chances`, `RealLaunch`, `TriggeredTimes` und Zivilisten-Gate aus; bei nicht-`RealLaunch`
wird vor dem Stock-`Launch` zwangsweise aufgeladen), `AutoWeapon` (bei gesetztem `WeaponIndex` den eigenen Waffenslot des Schützen, sonst Auswahl aus `Types`/Elite-`EliteTypes` mit `RandomTypesNum`/`RandomWeights`, feuert über `AttachFire::FireCustomWeapon`; `FireToTarget=yes` nutzt das aktuelle Hostziel, während das Standard-`FireToTarget=no` auf ein Punkt-Scheinziel an der exakten aus `TargetFLH` abgeleiteten Weltkoordinate feuert (nicht das Zellzentrum; überschrieben von `FireFLH + MoveTo` bei nicht-Null-`MoveTo`), und Reichweite, Zielen und Aufschlag nutzen dieses eigenständige Punktziel; `FireFLH` (Elite-`EliteFireFLH`) ersetzt den benutzerdefinierten Abschusspunkt über Kratos' `AttachFire`-FLH-Koordinatenauflösung — Gebäude drehen nur per `PrimaryFacing`, andere Einheiten setzen Lokomotor-Matrix, ART-`TurretOffset` und Turm-minus-Rumpf-Winkel zusammen; `IsOnTarget=yes` dreht diese FLH entsprechend der Schütze-zu-Ziel-Richtung um die Zielkoordinate (Elite-`EliteTargetFLH`/`EliteMoveTo` überschreiben die Ziel-FLH); `LaunchFromProjectile=yes` nutzt bei einem per Warhead mit nicht-leerer Detonationskoordinate angehängten AE diese Warhead-Position als Abschusspunkt und überspringt die FLH-Auflösung (die Instanz speichert `FromWarhead`/`WarheadLocation`); `IsAttackerMark=yes` wechselt den Schützen je nach `ReceiverAttack` zwischen Host-schießt-auf-Quelle und Quelle-schießt-auf-Host und beendet den AE, wenn die Quelle stirbt; `ReceiverOwnBullet=no` schreibt den Schuss dem Haus der AE-Quelle statt dem des Schützen zu, und `AttackFromSpawnOwner=yes` ersetzt dieses Angreiferhaus durch ein lebendes SpawnOwner-Haus, wenn das angreifende Objekt eines besitzt; hält einen ROF-Timer pro AE und Waffen-ID und beendet nach einem Schuss bei `FireOnce`), `ExtraFire` (feuert bei jedem erfolgreichen Host-Schuss die konfigurierten Zusatzwaffen aus `ExtraFire.Primary`/`Secondary` bzw. der `ExtraFire.WeaponN`-Slotzuordnung bei `WeaponCount>0`, einschließlich Elite-`ElitePrimary`/`EliteSecondary`/`EliteWeaponN`; hält einen ROF-Timer pro Instanz und Waffe gemäß `AttachFire.UseROF`/`CheckROF` und beachtet `AttachFire.CheckRange`, `AttachFire.OnlyFireInTransport`, `AttachFire.UseAlternateFLH` sowie `AttachFire.Feedback` (Ziel ist der Host selbst); benutzerdefiniertes Feuer prüft vor dem Schuss die `AttachFireData`-Zielgates (`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`, `OnlyFireWhenHP`/`OnlyFireWhenTargetHP`, `AffectTerrain`/`AffectCell`, `AffectTypes`/`NotAffectTypes`, Kategorie-/Haus-/Markierungsfilter), und `CheckRange` addiert den `AirRangeBonus` des Schützen gegen Luftziele; benutzerdefinierte Schüsse laufen über `AttachFire::FireCustomWeapon` und überspringen `TechnoClass::Fire`, sodass sie `ExtraFire` nicht erneut auslösen; `ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` ersetzen den benutzerdefinierten Abschusspunkt mit denselben Slot-Regeln, und `PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` drehen diese FLH entsprechend der Schütze-zu-Ziel-Richtung um das Ziel, `PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` belassen sie auf der Rumpfrichtung und überspringen `TurretOffset` sowie den Turmwinkel (`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`), wobei bei `WeaponCount>0` nur eine konfigurierte `WeaponNFLH` verwendet wird; die FLH-Daten folgen Upstream: eine aktivierte Basis-FLH initialisiert Basis und Elite zugleich (Elite überschreibt danach Elite), und eine deaktivierte Regel-FLH fällt auf die ART-Schlüssel `ExtraFire.*FLH` von `WhoIsShooter(pTechno)`, dem äußersten Transport, zurück; bei `UseAlternateFLH=yes` ersetzt ein eingeschiffter Host die ART-`AlternateFLH0..4` des Transporttyps gemäß seiner 1-basierten `Passengers.IndexOf`-Position 1–5, während `OnTarget` den ursprünglich gewählten FLH-Modus beibehält; `AttachFire.RadialFire`/`RadialAngle`/`RadialZ` fächern alle `Burst`-Schüsse benutzerdefinierter Waffen über `RadialFire::GetBulletVelocity` um die Schussrichtung auf (`RadialZ` fügt die vertikale Neigung hinzu), und ohne `SimulateBurst` werden alle `Burst`-Schüsse im selben Frame abgefeuert; mit `SimulateBurst` wird eine benutzerdefinierte Waffe mit `Burst>1` über `AttachFire.SimulateBurstDelay` eingereiht und schrittweise freigegeben, mit `SimulateBurstMode` 0/1/2/3 samt FLH-Y-Spiegelung (Modus 3 feuert pro Schritt ein gespiegeltes Paar) und erneuter Prüfung von Schütze/Ziel/Reichweite/AA vor jeder Freigabe), `OverrideWeapon` (ersetzt die abgefeuerte Waffe auf den echten Fire- und `Fire_Death_Weapon`-Pfaden des Hosts durch die `Types` des letzten aktiven AE, wählt bei mehreren Kandidaten per `Weights` mit den inklusiven `MakeTargetPad`/`Hit`-Regeln, beachtet `Index`-Slot-Filter, `Chance`, Elite-`EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance`-Überschreibungen sowie das `UseToDeathWeapon`-Gate nur für Todeswaffen; `AttachFire::FireCustomWeapon`-Waffen umgehen `TechnoClass::Fire` und werden nicht ersetzt), `Broadcast` (wählt Basis-/Elite-Daten nach
Veteranenstufe des Hosts mit Strom-Aus-/Zivilisten-Gate) und `Deselect` (hebt die Host-Auswahl auf und
verweigert Auswahlzulassung, solange aktiv) und `Paintball` (faltet den aktiven
Zustand mit `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier`
und Quellhaus; SHP- und VXL-Hauptzeichnung überschreiben damit das RGB565-Farbwort
und skalieren die Helligkeit über `GetBright`, sofern nicht Berserk oder
Eiserner Vorhang/unverwundbar; `IsHouseColor` bevorzugt die Laserfarbe des
Quellhauses und fällt sonst auf das Besitzerhaus zurück). Die Anhänge-Vorbedingungen implementieren `PenetratesIronCurtain` (verweigert
das Anhängen an ein Ziel mit aktivem Eisenem Vorhang/Unverwundbarkeit, sofern nicht gesetzt)
sowie `AttachNeedMoney`/`ReceiverNeedMoney` (beide lesen das verfügbare Geld des
Quellhauses: positive Schwellen verlangen mindestens diesen Betrag, negative verweigern
Geld oberhalb des Absolutwerts); `Stand` (erzeugt die Stand-Einheit aus `Stand.Type` im
AE-Quellhaus am `Stand.Offset`-FLH-Offset, gedreht um `Stand.Direction` in 16teln, folgt
jeden Frame der Live-Position und Ausrichtung des Hosts mit `LockDirection`/`FreeDirection`,
gleicht das Haus über `SameHouse` ab, sofern `ReceiverOwn` oder `IsVirtualTurret` gesetzt
ist, unterstützt `SameAmmo` und `PromoteFromMaster`/`PromoteFromSpawnOwner`, gleicht
`ForceAttackMaster`, `AttackSource`, `SameTarget`/`SameLoseTarget`, die `Targeting`-LAND/AIR-
Gates und die `MobileFire`-Stopp-/Wachmissionen ab, teilt eingehenden Schaden bzw. Reparatur per
`DamageFromMaster`/`DamageToMaster` (`AllowShareRepair`) auf, setzt eingehenden Schaden bei einem
`Immune`-Stand auf null und liest Warhead `IgnoreStandShareDamage`, um die Aufteilung zu
überspringen, zieht bei einem `UseMasterAmmo`-Stand-Schuss eine Runde vom Master ab und
startet dessen Nachladeuhr neu, verweigert die Auswahl eines `VirtualUnit`-Stands, leitet
die Auswahl mit `SelectToMaster` an den Master um, leitet die Kill-Erfahrung eines Stands mit
`ExperienceToMaster` anteilig an den trainierbaren Master um (und überspringt dessen native
Eigenauszeichnung) und bei gespawntem Master mit `ExperienceToSpawnOwner` diese Erfahrung sowie
den Kugelbesitz der Todeswaffe an den lebenden Spawn-Owner; die Tasten `Guard` und `Stop` gelten außer für den ausgewählten Master auch für dessen lebende, nicht ausgewählte Stände derselben Haustruppe und deren eigene Stände (`Guard` erteilt AreaGuard auf der eigenen aktuellen Zelle des Stands, `Stop` erteilt IDLE); hängt `AttachEffects`/
`AttachEffectsFromMaster`/`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner` an,
entfernt den Stand bei Effektende oder Pause, explodiert oder verschwindet beim Host-Tod
gemäß `ExplodesWithMaster` und lässt ihn beim Detonieren eines `MissileSpawn=yes`-Raketenmasters
sofort verschwinden (explodiert, wenn `ExplodesWithMaster=no` und `Explodes`/`ExplodesWithRocket`
aktiv ist, sonst friedlich); `Stand.SameTilter` kopiert die um die Blickrichtungsdifferenz
gedrehte Host-Neigung und löscht die Eigenwinkelgeschwindigkeiten des Stands,
`Stand.StickOnFloor` setzt einen Nicht-Jumpjet-Stand auf den Boden seiner eigenen Zelle,
solange der Host am Boden ist, `Stand.RemoveAtSinking` entfernt den Stand beim Sinken des
Hosts, und ein sinkender oder abstürzender Host leert das Ziel des Stands und versetzt ihn
in Sleep; `SameMoving` (denselben Ast nimmt auch `IsTrain`) richtet die Fahrzeugausrichtung
eines Nicht-Zug-Stands an der aktuellen Ausrichtung des bewegten Hosts aus, sobald sich
dessen Ankerposition geändert hat, erhöht alle `WalkRate` Frames dessen
Körperanimationszähler, setzt `StandIsMoving` sowie das Walk-`IsReallyMoving`- bzw.
Mech-`IsMoving`-Byte und löscht diese Flags beim Anhalten des Hosts; die SHP-Fahrzeugzeichnung
liest `StandIsMoving` und umgeht damit die Bewegungsprüfung; Gebäude- und Nicht-Gebäude-Stände führen `UpdatePlacement(Remove)` beim Erzeugen und jedem Sync aus, um die Zellbelegungslisten zu verlassen (Gebäude-Stände nutzen die Gebäude-`Mark(REMOVE)`-Transaktion, um jede Zelle eines mehrzelligen Fundaments freizugeben; keine Zellbelegung, Blockierung oder zellbasierte Zielerfassung/Splash), und `Stand.SamePassengers` bleibt wie der auskommentierte Upstream-Block ohne Wirkung; `Stand.Offset` nutzt dieselben `IsOnWorld`/`IsOnTurret`-
Drehungsregeln); `Stand.ZOffset` ersetzt den Ground-YSort-Schlüssel durch die Renderkoordinaten des Hosts plus `2 * ZOffset` (bei einem Gebäude-Host mit `ZOffset >= 0` zusätzlich dessen maximales Animations-`YSort` + 16), ordnet Air-Stände mit negativem Offset vor und mit nicht-negativem Offset nach ihrem Host und lässt Nicht-`IsTrain`-Stände mit Drive/Walk/Mech/Hover/Ship der aktuellen Anzeigeschicht des Hosts folgen (mit Neu-Submit bei Schichtwechsel; `IsTrain` behält eigene Schicht und normale Schlüssel)); der `FootClass::GetZAdjustment`-Hook gibt einem Nicht-`IsTrain`-Stand den ZAdjustment des Hosts zurück, mit einem Gebäude-Host bei `ZOffset < 0` zuzüglich 3, sonst `-AdjustForZ(Stand-Z)`, dem minimalen Animations-`ZAdjust` des Gebäudes (inklusive Turret-Slot 9) und -14); `IsTrain`-Zugwaggons werden unterstützt: Der Host nutzt sein eigenes `StandTrainCabinLength` (Standard 512, nichtpositive Werte gelten als 512) als Waggonabstand, zeichnet an der Spitze einen Spurpunkt aus aktueller Koordinate und Ausrichtung auf, sobald er sich mehr als `min(16, Abstand)` Leptons bewegt, und entfernt den ältesten Punkt ohne Erhöhung der Gesamtstrecke, wenn die Punktzahl `(AE-Instanzzahl + 1) * Abstand` überschreitet; Zug-Stände teilen einen in Kindreihenfolge ansteigenden Spurpunktzeiger, wählen den Punkt mit mindestens einem Waggonabstand entlang der Spur (Rückfall auf `Stand.Offset`, wenn kein Punkt existiert) und übernehmen dessen Koordinate und Ausrichtung; beim Anhängen eines Zug-AEs werden Kinder nach `CabinHead`/`CabinGroup` geordnet (`CabinHead=no` fügt standardmäßig vorne ein, `CabinHead=yes` hängt an, und bei `CabinGroup>=0` kommt ein Nicht-Kopf-Kind vor das erste Gruppenkind, ein Kopf-Kind vor das letzte Gruppenkind), sodass aufeinanderfolgende Waggons aufeinanderfolgende Spurpunkte belegen).

Residuen: Die übrigen Effekt-/Statusmodule werden in `KratosAeType` gelesen, ihre
Laufzeitkonsumenten sind aber noch nicht angeschlossen (`ECM`, `Info`, `Pump`,
`AntiBullet`, `Vector`, die Immunitätspartikel für „gleiche Seite wie Schütze",
Bullet-Zielanbringung und dynamische `EffectData`-Aktivierungsgates wie `AffectWho` sowie
`Powered`/`DeactiveWhenCivilian` auf noch nicht angeschlossenen Modulen); `AttachFire.SimulateBurst` ist angeschlossen, aber Kratos' `TrajectoryData.ReverseVelocity` (legt das anfängliche `FlipY`-Vorzeichen fest) wird noch nicht gelesen, daher ist die Anfangsspiegelung stets `+1`; `GiftBox` `InheritPassenger` (wird in Upstream v0.2.4 nur gelesen/serialisiert und als Host-Standardwert genutzt, ohne Laufzeitkonsumenten);
`DamageReaction`/`DamageControl`-DamageText-UI
ist nicht angeschlossen (die Antwortanimationen über `Anim`/`AnimFLH`/`AnimDelay` laufen jetzt); reflektierter Schaden nutzt den direkten Schadens-Follow-up mit C4-Warhead und
`ignore_defenses` statt gamemds warheadlosem `TakeDamage(amount, crewed)`. Die meisten
Schlüssel werden bereits gelesen, aber noch nicht verwendet.

Quellen:
[AttachEffectData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectData.h),
[AttachEffectScript.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectScript.cpp),
[AttachEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/ObjectType/AttachEffect.cpp),
[Finder.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Finder.cpp),
[Weapon.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Weapon.cpp),
[ImmuneEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/ImmuneEffect.cpp),
[DamageSelfEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/DamageSelfEffect.cpp)
und
[DestroySelfState.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/StateType/State/DestroySelfState.cpp).
