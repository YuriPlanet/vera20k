---
layout: default
title: "Optionale Phobos-Kompatibilität"
lang: de
---

# Phobos-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA20K kann teilweise Rust-native Unterstützung für einige Phobos-Erweiterungen einbauen. Es lädt nicht die Phobos-DLL und bietet keine allgemeine Mod-Unterstützung.

<a id="the-phobos-switch"></a>
## Der Phobos-Schalter

Diese Erweiterungen sind in jedem Build enthalten, auch im Release-Build, und spielen in einem Spiel, dessen Regeln, Modus oder Karte einen ihrer Schlüssel enthalten. Ein solcher Schlüssel schaltet Phobos für dieses Spiel ein, wie das Laden von Phobos.dll es täte, und das Protokoll des Spiels benennt ihn, z. B. `Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`. `AllowParallelAIQueues`, das auch Ares liest, schaltet keine der beiden Erweiterungen ein. Retail-Daten enthalten keinen solchen Schlüssel, daher spielt ein Retail-Spiel wie das Original. Ein Speicherstand, eine Wiedergabe und jeder Spieler in einem Online-Spiel erreichen dieselbe Antwort aus denselben Regeln, demselben Modus und derselben Karte ([Networking](Networking.md)). Beispiele für die schlüsselöffnenden Stücke sind:

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [Schlüssel für den KI-Basisaufbau](phobos-ai-base-building.md)
- [AI spare power](phobos-power-surplus.md)
- [Einheitenstromversorgung](phobos-unit-power.md)
- [Target zone scan](phobos-target-zone.md)
- [Zielsuch- und Wachreichweiten](phobos-guard-range.md)
- [Techno-Typen als andere Teammitglieder](phobos-team-member-considered-as.md)
- [Erntefahrzeug-Steuerung](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` und `HarvesterScanAfterUnload`)
- [Globale Standardwerte](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter`, `[AudioVisual] LeptonMindControlOffset` und `MindControlRingOffset`)
- [Kraftwerksverstärker](phobos-power-plant-enhancer.md)
- [Schadensound von Gebäuden abschalten](phobos-disable-damage-sound.md)
- [Der Bildtausch](phobos-art-image-swap.md) (`[General] ArtImageSwap`)
- [Geschwindigkeit bei Schaden](phobos-damaged-speed.md) (`[General]`/`[TechnoType] DamagedSpeed`)
- [Airstrike flare](phobos-airstrike-flare.md)
- [Eignung für Luftangriffsziele](phobos-airstrike-targets.md)
- [AlternateFLH-Raumwahl](phobos-alternate-flh.md)
- [Selbstheilende Gebäude](phobos-self-heal.md)
- [Benutzerdefinierte Pip-Größen und -Frames](phobos-pip-scale.md)
- [Sprengkopf-Selbstschaden](phobos-allow-damage-on-self.md)
- [Gebäudetypauswahl](phobos-building-type-selectable.md)
- [IFV-Typauswahl nach Modus](phobos-ifv-type-select.md) (`TypeSelectUseIFVMode` global und im Client sowie `WeaponGroupAsN` je Fahrzeug)
- [Infanterie-Auto-Deploy](phobos-infantry-auto-deploy.md)
- [Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs](phobos-ammo-add-on-deploy.md)
- [Spawner-Stromausfall und Raketenziel](phobos-spawner-controls.md) (`Powered.KillSpawns` und `MissileSpawnAttackCell`)
- [Unterdrückung von Turm- und Rohr-Rückstoß](phobos-turret-recoil.md) (`TurretRecoil.Suppress` an einer Waffe)
- [CurleyShuffle je Flugzeugtyp](phobos-aircraft-curley-shuffle.md) (nullable `CurleyShuffle` eines AircraftType überschreibt den globalen Positionswechsel zwischen Angriffspässen)

Der Rest ist noch nicht portiert, daher hat ihn kein Build. Sein Code liegt weiterhin hinter `cfg(feature = "phobos")`, was keine Cargo-Funktion mehr ist; jedes Stück wandert beim Portieren in jeden Build hinter den Phobos-Schalter. Dieser Schalter hat die drei Ebenen von NPatch: die Schlüssel oben, den Datenhauptschalter des Spiels und die Starteinstellung.

```ini
[General]
Phobos=yes
```

`[General] Phobos=` ist der Datenhauptschalter. `yes` spielt die Phobos-Stücke, die jeder Build enthält, einschließlich ihrer Standardwerte, auch wenn kein Phobos-Schlüssel vorhanden ist; `no` hält sie ausgeschaltet, auch wenn einer vorhanden ist; fehlt er, entscheiden die Schlüssel. Der Schlüssel wird nur gelesen; sein bloßes Vorhandensein schaltet Phobos nie ein, und das Protokoll benennt die entscheidende Eingabe.

**Optionen → Spieloptionen → Erweiterungen → Phobos** (`[VERA] Phobos=` in VERA.INI) ist die stärkere äußere Antwort für einen ganzen Start: **Ein** spielt jedes solche Stück, seine Standardwerte eingeschlossen, **Aus** spielt keines, sodass ein Phobos-Mod wie das Originalspiel gelesen wird, und **Auto**, der Standard, überlässt die Antwort den Daten. Die verarbeiteten Regeln tragen die Einstellung und die Passlesung, sodass ein Speicherstand, eine Wiedergabe und jeder Peer dieselbe Antwort entscheiden, und der effektive Schalter ist Teil der Netzwerkvereinbarung (`settings.phobos`, `[VERA] Phobos=` in der vereinbarten INI). **Ein** erreicht nur die Stücke, die jeder Build kompiliert: Code, der noch hinter der Build-Funktion liegt, läuft ohne den Schalter zu fragen.

Phobos ist unabhängig von Ares und NPatch und braucht keines von beiden, da beide in jedem Build enthalten sind und die Spieldaten sie einschalten ([Ares](ares.md), [NPatch](npatch.md)). Jede implementierte Phobos-Kette muss weiterhin funktionieren, wenn Ares oder NPatch spielt oder die anderen Funktionen einkompiliert sind – die Kompatibilitätsregel und das Muster für zwei Erweiterungen, die eine native Site berühren, stehen in [NPatch](npatch.md#cross-extension-compatibility).

Die Build-Beschreibung wird oben rechts in der taktischen Ansicht gezeichnet, während Phobos in einem Spiel spielt. Diese Beschreibung ist der eigene Text von Phobos: Der Produktname, die Version und die Build-Typ-Warnung werden genau so abgeleitet, wie `Phobos.version.h` sie ableitet, sodass ein Phobos-Spiel gedruckt wird

```
Phobos v0.5.0.0-alpha1. Please test the build before shipping.
```

in Rot auf Schwarz, zehn Pixel vom rechten Rand der Ansicht entfernt – dieselbe Zeichenfolge, dieselbe Stelle und dieselben Farben wie der `GScreenClass::DrawText`-Hook von Phobos. Fenstertitel und Startprotokoll stammen weiterhin aus dem nicht portierten Code; ein Spiel mit ausgeschaltetem Phobos behält den Retail-Bildschirm. Speicherungen behalten die Build-Fähigkeit und können nicht im anderen Modus geladen werden, selbst mit identischen Retail-INIs.

Unterstützte Erweiterungen:

- [Custom radiation types](phobos-custom-radiation.md)
- [Shields](phobos-shields.md) (Schadensabsorption, Schildleiste, Schildtönung, Bruch, Respawn und Selbstheilung)
- [Custom ore spawners](phobos-ore-spawners.md)
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [Eigene Fallschirm-Missionen](phobos-paradrop-missions.md) (`ParadropMission` und `AIParadropMission` für Infanterie und Fahrzeuge)
- [Abwurf-Intervalle im Fallschirmabwurf](phobos-paradrop-delays.md) (`ParadropDelay` und `ParadropEndDelay` zwischen den Abwürfen eines Fallschirmflugzeugs)
- [Ore-stage animation hiding](phobos-hide-if-no-ore-threshold.md)
- [Optionale aktive Animationen der Raffinerie](phobos-refinery-active-anims.md) (`Refinery.UseNormalActiveAnim` verwendet die gewöhnlichen Gebäudeanimations-Slots)
- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Digital display](phobos-digital-display.md) (numerische Werte für Gesundheit/Munition/Ladung/Timer in der Nähe der Gesundheitsleiste)
- [Placement preview](phobos-placement-preview.md) (Aufbau von Kunstwerken und Rastertransluzenz beim Platzieren)
- [Benutzerdefinierte Insignien](phobos-custom-insignia.md) (`[InsigniaTypes]`, Formen und Frames pro Typ, Turm-/Passagiervarianten und Zeichnungsversätze)
- [Sturzanfallschaden](phobos-falling-damage.md) (`FallingDownDamage` für Brückenstürze, mit Land-/Wasservarianten und EMP)
- [Sidebar positions](phobos-sidebar-gdi.md) (GDI/NOD-Seitenleistenkoordinaten pro Seite)
- [Infantry auto deploy](phobos-infantry-auto-deploy.md) (`InfantryAutoDeploy` für KI-GI-ähnliche Infanterie)
- [Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs](phobos-ammo-add-on-deploy.md) (`Ammo.AddOnDeploy` ändert die Munition eines Fahrzeugtyps beim abgeschlossenen Entfalten oder Einfalten)
- [Dauerhaft stehende Fahrzeuge](phobos-fixed-vehicles.md) (`Speed=0` lässt einen Fahrzeugtyp Bewegung und Rumpfdrehung ablehnen)
- [Turmlose Fahrzeuge zielen während der Abkühlung](phobos-no-turret-track-target.md) (`NoTurret.TrackTarget` dreht einen turmlosen Rumpf während der Waffenabkühlung)
- [Fly wobble switch](phobos-fly-no-wobbles.md) (`FlyNoWobbles` für `Locomotor=Fly`, pro Typ und global)
- [Generierungseinstellungen für Verstärkungsflugzeuge](phobos-reinforcement-aircraft-spawn.md) (`SpawnFromEdge`, `RetreatToEdge`, `SpawnDistanceFromTarget` und `SpawnHeight` für Spähflugzeuge, Fallschirme und Luftangriffe)
- [Sinkregeln](phobos-sinking.md) (`Sinkable`, `SinkSpeed` und `Sinkable.SquidGrab` für sterbende Oberflächenfahrzeuge)
- [DestroyAnim-Auswahl](phobos-destroy-anim-random.md) (`DestroyAnim.Random` wählt die Todesanimation eines zerstörten Fahrzeugs nach Richtung oder mit einem Scenario-Zug)
- [Reparaturschrittkosten](phobos-fix-repair-step-cost.md) (`FixRepairStepCost` teilt die Kosten eines Reparaturschritts auf die gebrochene `Strength / RepairStep`-Zahl)
- [Prüfung vor der nächsten Mission](phobos-ready-to-next-mission-moving-check.md) (`ReadyToNextMission.MovingCheck` lässt eine bewegte Einheit ihre nächste Mission annehmen)
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md) (Gebäude in die Warteschlange stellen und nach der Platzierung mit dem nächsten beginnen)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md) (Sale/Hunt-Wechsel der letzten Legislative und MCV-Deployment-Neugruppierung)
- [Parallel AI queue limits](phobos-parallel-ai-queues.md) (KI-Klon pro Kategorie und pro Typ verbietet)
- [AI spare power](phobos-power-surplus.md) (`[AI] EnablePowerSurplus` hält `PowerSurplus` Stromreserve in der KI-Basisplanung)
- [Einheitenstromversorgung](phobos-unit-power.md) (`UnitPowerDrain` lässt anwesende Infanterie, Fahrzeuge und Flugzeuge ihr `Power=` zum Hausstrom beitragen)
- [Target zone scan](phobos-target-zone.md) (`TargetZoneScanType` lässt Jagdeinheiten und Phobos-Angriffsskriptaktionen Ziele außerhalb ihrer Bewegungszone auswählen)
- [Zielsuch- und Wachreichweiten](phobos-guard-range.md) (`AreaGuardRange` ersetzt `GuardRange` auf Area Guard, und `MaxGuardRange` begrenzt die verdoppelte Suchreichweite)
- [Techno-Typen als andere Teammitglieder](phobos-team-member-considered-as.md) (`TeamMember.ConsideredAs` lässt eine vorhandene Einheit den TaskForce-Platz eines aufgelisteten Typs bei KI- und `Create Team`-Rekrutierung füllen)
- [Unterdrückung von Turm- und Rohr-Rückstoß](phobos-turret-recoil.md) (`TurretRecoil.Suppress` hält eine abgefeuerte Waffe aus dem nativen Rückstoßarm; die Rückstoßschlüssel selbst sind nativ)
- [Erntefahrzeug-Steuerung](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` und `HarvesterScanAfterUnload` steuern Wache, Entladen und Ernten)
- [Entfaltungsrichtung und -animation](phobos-deploy-direction.md) (`DeployDir`, `DeployingAnims`, `DeployingAnim.*` und `IsSimpleDeployer.*` für Fahrzeuge)
- [Benutzerdefinierte Landeausrichtung](phobos-landing-direction.md) (`LandingDir` je Flugzeug und `AircraftDockingDirN` je Landeplatz, mit `PoseDir` / `PoseDir.Field` als Ersatz)
- [Spawner-Stromausfall und Raketenziel](phobos-spawner-controls.md) (`Powered.KillSpawns` leert und tötet die Kinder eines abgeschalteten Spawners; `MissileSpawnAttackCell` zielt auf die Zelle des Ziels)
- [Globale Standardwerte für einige Vanilla-/Ares-Schlüssel](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter=` sowie `[AudioVisual] LeptonMindControlOffset=` / `MindControlRingOffset=` als Vorgabe für die typweisen Schlüssel)
- [Unlimited skirmish colours](phobos-skirmish-unlimited-colors.md) (Spawner-Farbindizes adressieren jeden `[Colors]`-Eintrag)
- [Superweapon sidebar](phobos-superweapon-sidebar.md) (Superwaffen-Cameos am linken Rand, Umschalt- und Positions-Hotkeys)
- [Prone movement speed](phobos-prone-speed.md) (`ProneSpeed` für kriechende und nicht kriechende Infanterie)
- [Sekundärfeuer-Sequenzen nur an Land](phobos-wet-secondary-fire.md) (`SecondaryFireSequenceLandOnly` hält `SecondaryFire`/`SecondaryProne` vom Wasser)
- [Type select for buildings](phobos-building-type-selectable.md) (`BuildingTypeSelectable` für jeden Gebäudetyp)
- [ZShapePointMove während des Gebäudeaufbaus](phobos-zshape-point-move-buildup.md) (`ZShapePointMove.OnBuildup` behält den Z-Shape-Versatz beim Bauen und Verkaufen)
- [IFV-Typauswahl nach Modus](phobos-ifv-type-select.md) (`TypeSelectUseIFVMode`, global und im Client, sowie `WeaponGroupAsN` je Fahrzeug)
- [Erweiterte Flugzeugmissionen](phobos-extended-aircraft-missions.md) (Wegpunkte, Wasserziele, Guard/AreaGuard/Attack Move, Schleifenpatrouille, FastScramble und alle `ExtendedAircraftMissions.*`-Schlüssel)
- [Timer blink colour](phobos-timer-blink-color.md) (`[AudioVisual] TimerBlinkColorScheme=` benennt einen `[Colors]` Eintrag)
- [Missing cameo](phobos-missing-cameo.md) (`[AudioVisual] MissingCameo=` für Typen ohne Cameo-Grafik)
- [Power plant enhancers](phobos-power-plant-enhancer.md) (`PowerPlantEnhancer.*` Ausgangsverstärkungen, `PowerPlant.DamageFactor` und Platzierungsbereichsringe)
- [Schadensound von Gebäuden abschalten](phobos-disable-damage-sound.md) (`DisableDamageSound` eines BuildingType unterdrückt den eigenen und den globalen Treffersound)
- [Warhead self-damage](phobos-allow-damage-on-self.md) (`AllowDamageOnSelf` pro Gefechtskopf und global, und die luftgestützte `DamageSelf` Lösung)
- [Projectile gravity](phobos-projectile-gravity.md) (`Gravity=` in einem `[Projectiles]`-Eintrag)
- [Benutzerdefiniertes Explosionsverhalten](phobos-explodes-customization.md) (`Explodes.KillPassengers` und `Explodes.DuringBuildup`, global und pro Typ)
- [Gebäude als Fahrzeug behandeln](phobos-considered-vehicle.md) (`ConsideredVehicle` eines BuildingType ersetzt die Originalantwort von `IsVehicle` für Auswahl, Einheitenzählung und Angriffs-/Eroberungs-EVA)
- [Parasit-Wasserausstieg](phobos-parasite-water-exit.md) (`Parasite.AllowWaterExit`, global und pro TechnoType)
- [Überrollneigung und -verlangsamung](phobos-crush-tilt.md) (`TiltsWhenCrushes.*`, `CrushForwardTiltPerFrame`, `CrushOverlayExtraForwardTilt`, `CrushSlowdownMultiplier` und `SkipCrushSlowdown`)
- [Airburst, Splits und Shrapnel](phobos-airburst-splits.md) (`Splits.*`, `Airburst.*`, `ClusterScatter.*`, `BallisticScatter.*` und `Shrapnel.*`)
- [Warhead decloaking](phobos-decloak-damaged-targets.md) (`DecloakDamagedTargets` pro Sprengkopf und weltweit)
- [Frachtflugzeug-Flag](phobos-is-a-loaner.md) (`IsALoaner` pro AircraftType ersetzt die Originalentscheidung bei UnLimbo)
- [Airstrike flare](phobos-airstrike-flare.md) (`LaserTargetColor` und `AirstrikeLineColor` pro TechnoType und die Zeilentiefenkorrektur)
- [AttachEffect](phobos-attach-effect.md) (`[AttachEffectTypes]` Katalog, Sprengkopf- und TechnoType-Anhängelisten, Stat-Multiplikatoren, Tönung, Ablegebedingungen, Waffen ablaufen/vergelten/reflektieren und die waffenseitigen Tore)
- [Critical hits](phobos-critical-hit.md) (pro Sprengkopf `Crit.*` Chance, zusätzlicher Schaden, zweiter Sprengkopf und Animationen, `ImmuneToCrit`, Rangfähigkeiten)
- [Selection flash](phobos-selection-flash.md) (`[AudioVisual] SelectionFlashDuration` hinter `[Phobos] ShowFlashOnSelecting`)
- [Semantic locomotor aliases](phobos-locomotor-aliases.md) (`Locomotor=Drive` und Freunde neben den verklammerten CLSIDs)
- [Airstrike target eligibility](phobos-airstrike-targets.md) (`AllowAirstrike` pro TechnoType, `AirstrikeTargets` pro Sprengkopf und Objektziele für Nicht-Gebäude)
- [AlternateFLH-Raumwahl](phobos-alternate-flh.md) (Phobos-Portliste mit `AlternateFLH5` und weiteren, `AlternateFLH.OnTurret`/`ApplyVehicle` für Turm-/Rumpfraum, Unit `ExtraTurretCount`/`ExtraTurretOffsetN`/`BurstPerTurret` und verschachtelte Transporte mit offenem Dach)
- [Selbstheilende Gebäude](phobos-self-heal.md) (Limits, Teilen mit Spielerkontrolle/Verbündeten, `SelfHealGainType` und eigene `Pips.SelfHeal.*`-Frames/Offsets)
- [Radarunsichtbarkeit nach Haus](phobos-radar-invisible-to-house.md) (`RadarInvisibleToHouse` beschränkt die verborgenen Pixel des originalen `RadarInvisible` auf gewählte Hausgruppen)
- [Startausrichtung von Gebäuden](phobos-building-start-facing.md) (global `BuildingStartFacing`/`BuildingStartFacing.Random` und je Gebäudetyp `StartFacing`/`StartFacing.Random`)
- [Ausrichtung produzierter und auf dem Feld landender Flugzeuge](phobos-pose-dir-split.md) (`[AudioVisual] PoseDir.Production` und `PoseDir.Field` trennen die Standards für Produktion und Feldlandung)
- [Kistenverbesserungen](phobos-crate-improvements.md) (`CrateOnlyOnLand`, `UnitCrateVehicleCap`, `FreeMCV.CreditsThreshold` und `CrateGoodie.RerollChance` eines Fahrzeugtyps)
- [Schalter gegen die Überoptimierung der Zielwahl](phobos-disable-targeting-overoptimization.md) (`DisableOveroptimizationInTargeting` lässt einen Ringscan jeden Ring besuchen, statt bei `radius/4` oder `radius/2` anzuhalten)
- [Ziel während ApproachTarget direkt verfolgen](phobos-approach-target-pursuit.md) (`ApproachTarget.PursuitTarget` macht das Ziel selbst zum Zielort und `ApproachTarget.StopWhenInRange` hält in Reichweite an, samt alter Aliasse)

## Originalprojekt und Autoren

VERA20K implementiert das Verhalten in Rust. Es lädt weder `Phobos.dll` noch importiert es den Phobos C++-Quellcode und verteilt keine Phobos-Binärdateien weiter. Die auf diesen Seiten zitierten nativen Identitäten sind die auf jeder Seite genannten Phobos-Quellen.

Dieses Produkt enthält von den Phobos-Entwicklern entwickelte Software.

Phobos wurde 2020 von **Belonit** (Gluk-v48) und **Kerbiter** (Metadorius) gegründet und wird von [Phobos Developers](https://github.com/Phobos-developers/Phobos#credits) entwickelt:

- Betreuer: **Kerbiter** (Leitung), **Starkku** (Co-Leitung), **CrimRecya**, **ZivDero**, **Ollerus**, **NetsuNegi**, **TaranDahl** und **Noble_Fish** (auch Dokumentation und Triage).
- Triage: **FlyStar** und **Fryone**.
- Inaktive Betreuer: **Belonit** (ehemaliger Leiter), **Uranusian** (auch chinesischer Community-Botschafter), **secsome**, **Otamaa**, **FS-21**, **Morton** und **Trsdy**.

Die hier portierten Funktionen stammen aus:

- Benutzerdefinierte Strahlungstypen – **Otamaa**, der den unvollendeten RadTypes-Code der **Ares-Entwickler** portiert und korrigiert hat.
- Schilde – **Uranusian**, **secsome**, **Belonit**; Schildgefechtskopfmodifikationen **Starkku**; Absorption/Passthrough **Morton**; Respawn-Animation und Waffe **Ollerus**.
- Benutzerdefinierte Erz-Spawner – **Kerbiter**.
- Benutzerdefinierte Sammelanimationen – **secsome**, **Uranusian**.
- Animation im Erzstadium versteckt (`HideIfNoOre` Schwelle) – **Otamaa**.
- Superwaffen-Techno-Tore (`SW.AuxTechnos`, `SW.NegTechnos`, `SW.TechLevel`) – **NetsuNegi**; ihre Gebäude-Upgrade-Zähler – **NetsuNegi**, **Ollerus**.
- Digitalanzeige – **ststl**, **FlyStar**, **NaotoYuuki**, **Saigyouji**, **JunJacobYoung**, **CrimRecya**.
- Platzierungsvorschau – **Otamaa**, **Belonit**.
- GDI/NOD-Positionen in der Seitenleiste – **Belonit**.
- Automatischer Einsatz der Infanterie – **TaranDahl**.
- Fliegen-Wobble-Schalter (`FlyNoWobbles`) – **Noble_Fish**.
- Zentrierter Pausenmenü-Hintergrund – **Starkku**.
- Nicht fest codiertes Timer-Blinkfarbschema – **Starkku**.
- Semantische Aliase für den Locomotor (`Locomotor=Drive` und dergleichen) – **Belonit**.
- Fehlender Cameo – **Uranusian**.
- Kraftwerksverstärker – **secsome**, **NetsuNegi** (Reihe), **Ollerus** (`MaxCount`), **Trsdy** (EMP).
- Kraftwerksschadensfaktor – **Otamaa**, **Ollerus**.
- Schadensound von Gebäuden abschalten – **Otamaa**.
- Produktionswarteschlange erstellen – **CrimRecya**.
- INI `$Include` / `$Inherits` - **Morton**.
- Scharmützel-KI-Dehardcodierung (Verkauf/Jagd der letzten Beine, Neugruppierung des MCV-Einsatzes) – **TaranDahl**.
- Parallele KI-Warteschlange verbietet – **Trsdy**, **NetsuNegi** (nach Kategorie), **Starkku** (nach TechnoType).
- Zielbewertungskartenzonenprüfung (`TargetZoneScanType`) – **Starkku**.
- Anpassung von Zielsuch- und Wachreichweite (`AreaGuardRange`, `MaxGuardRange`) –
  **Starkku**.
- Techno-Typen als andere Teammitglieder (`TeamMember.ConsideredAs`) – **NetsuNegi**.
- Erntefahrzeug-Steuerung (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate`, `HarvesterScanAfterUnload`) – **Noble Fish**.
- Globale Standardwerte für `PreventScatter`, `LeptonMindControlOffset` und `MindControlRingOffset` – **Noble_Fish**.
- Unbegrenzte Gefechtsfarben – **Morton**.
- Superwaffen-Seitenleiste – **NetsuNegi**, **CrimRecya**.
- Anpassung der Liegegeschwindigkeit – **TaranDahl**.
- Sekundärfeuer-Sequenzen nur an Land – **TaranDahl**.
- Typauswahl für Gebäude: **TaranDahl** (Code), **Ollerus** (Dokument).
- Blinkende Technos bei Auswahl – **Fryone**.
- Selbstschädigender Sprengkopf-Schalter (`AllowDamageOnSelf`) – **Starkku**; es ist und `DamageSelf`s Luft-Fix – **NetsuNegi**.
- Benutzerdefinierte Schwerkraft für Projektile – **secsome**.
- Sprengkopf-Enttarnungsschalter (`DecloakDamagedTargets`) – **Starkku**.
- Visuelle Anpassungen und Korrekturen für Luftangriffsfackeln – **Starkku**.
- AttachEffect – **Starkku**, mit Zielfilterung **Flactine** und Attach-Event 606 **FS-21**.
- Kritische Treffer – **Starkku** (Logik), **AutoGavy** (Kritischer Sprengkopf) und **Trsdy** (Schild `ImmuneToCrit`).
- AlternateFLH-Raumwahl (`AlternateFLH.OnTurret`) – **Starkku**; `AlternateFLH.ApplyVehicle` – **Trsdy**, **NetsuNegi**.
- Anpassung der von Gebäuden bereitgestellten Selbstheilung – **Starkku**; Teilen mit verbündeten oder `PlayerControl`-Häusern – **Ollerus**.
- Schalter gegen die Überoptimierung der Zielwahl (`DisableOveroptimizationInTargeting`) – **TaranDahl**.

## VERA20K-Portierungsguthaben

Bei den Rust-Ports handelt es sich um einzelne VERA20K-Beiträge; GitHub-Benutzernamen benennen die zusammengeführten Pull-Anfragen, die jede Kette trugen:

- **1372704087** – die hier genannten Phobos-Ketten: Schilde, benutzerdefinierte Strahlungstypen, die drei Erzketten, Superwaffen-Techno-Tore, digitale Anzeige, Platzierungsvorschau, GDI/NOD-Positionen in der Seitenleiste, automatische Infanteriebereitstellung, `FlyNoWobbles` und der Hintergrund des zentrierten Pausenmenüs. Dazu Gebäudeproduktionswarteschlange, Dehardcodierung der Gefechts-KI, Verbote der parallelen KI-Warteschlange, unbegrenzte Gefechtsfarben, Superwaffen-Seitenleiste, Liegendgeschwindigkeit, Typauswahl für Gebäude, Timer-Blinkfarbe, fehlender Cameo, Kraftwerksverstärker, semantische Aliase für den Locomotor und Auswahlblitz. Schließlich `AllowDamageOnSelf`, `DecloakDamagedTargets`, Projektilschwerkraft, benutzerdefiniertes Explosionsverhalten, die Luftangriffs-Fackelfarben, AttachEffect mit der Kette für kritische Treffer, die Kette für selbstheilende Gebäude, die Kette für Teammitglieder als andere Typen, die Kette für globale Standardwerte, die Kette für Zielsuch- und Wachreichweiten, den `DisableOveroptimizationInTargeting`-Schalter, den Schadensound-Schalter für Gebäude und die nativen `$Include`/`$Inherits`-Hooks.
- **Krisztiaan** – der Fix für die Hakenreihenfolge bei Schildschaden/Wiederherstellung.
- **CCDawn** – die Beschreibung des Phobos-Builds oben rechts in der taktischen Ansicht.

Die vollständige Mitwirkendenliste des Projekts finden Sie unter [Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md). VERAs Include- und Vererbungsdurchlauf passt auch `IniFile` von ra2-mono an; siehe [INI directives](ini-directives.md#source-mapping).

简体中文:[Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md).
