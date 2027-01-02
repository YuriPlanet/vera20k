---
layout: default
title: "Optionale Phobos-Kompatibilität"
lang: de
---

# Phobos-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Alle VERA20K-Versionen enthalten die [unterstützten Erweiterungen](#supported-extensions).
VERA20K implementiert sie in Rust und lädt dafür keine `Phobos.dll`. Auf den einzelnen Seiten
stehen die verfügbaren Schlüssel und die jeweiligen Einschränkungen.

<a id="the-phobos-switch"></a>
## Der Phobos-Schalter

Unter **Optionen → Spieloptionen → Erweiterungen → Phobos** (`[VERA] Phobos=` in VERA.INI)
aktiviert **Ein** die von diesem Schalter gesteuerten Funktionen samt ihren Standardwerten sowie
die unter [Fix Original Gameplay Bugs](../en/original-bug-fixes.md) aufgeführten Phobos-Korrekturen.
**Aus** deaktiviert diese Funktionen. Andere Einstellungen wie `CenterPauseMenuBackground`
und `BuildingProductionQueue` funktionieren unabhängig davon.

Ein Mod kann außerdem `[Extensions] Phobos=yes` in seiner `mod.ini` deklarieren. Bei der
Einstellung **Auto** startet das Spiel dann mit Phobos; bei **Aus** lehnt VERA20K den Mod ab
und erklärt, wie Phobos wieder eingeschaltet wird, ohne die gespeicherte Einstellung zu ändern.
Ein `[Settings] Phobos=Auto|On|Off` in einer `-SPAWN`-Startdatei ersetzt die Starteinstellung
für diesen Start, und `vera20k --probe --phobos <setting>` meldet den entsprechenden Digest.

In der Standardeinstellung **Auto** gilt folgende Reihenfolge.

1. In `[General]` schaltet `Phobos=yes` Phobos ein und `Phobos=no` schaltet es aus.
2. Fehlt diese Einstellung, sucht VERA20K in den Regeln, Grafikdaten, Spielmodi und Karten nach
   unterstützten Schlüsseln oder Werten, die nur Phobos verwendet. So schaltet der Alias
   `Locomotor=Drive` Phobos ein. `AllowParallelAIQueues` allein genügt nicht, da auch Ares diesen
   Schlüssel liest.

Ein Beispiel aus dem Protokoll ist `Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`.
Mit den unveränderten Originaldaten und den Standardeinstellungen bleibt Phobos aus.

Die verarbeiteten Regeln halten die Entscheidung für Spielstände und Wiederholungen fest.
Online stimmen die Teilnehmer sie über `settings.phobos` und die gemeinsame INI ab ([Networking](Networking.md)).
Phobos funktioniert eigenständig und zusammen mit [Ares](ares.md) und
[NPatch](npatch.md#cross-extension-compatibility).

### Beispiele für die automatische Erkennung

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [AI spare power](phobos-power-surplus.md)
- [Einheitenstromversorgung](phobos-unit-power.md)
- [Target zone scan](phobos-target-zone.md)
- [Zielsuch- und Wachreichweiten](phobos-guard-range.md)
- [Wiederholungsverzögerung bewaffneter Gebäude auf Wache](phobos-guard-retry-delay.md) (`[General] BuildingGuardRetryDelay` und `GuardRetryDelay` je BuildingType)
- [Techno-Typen als andere Teammitglieder](phobos-team-member-considered-as.md)
- [Baulimit-Gruppen](phobos-build-limit-group.md) (`BuildLimitGroup.Types`, `Nums`, `Factor`, `ContentIfAnyMatch`, `NotBuildableIfQueueMatch` und `ExtraLimit.*`)
- [Erntefahrzeug-Steuerung](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` und `HarvesterScanAfterUnload`)
- [Gespeicherte Tiberiumart](phobos-harvester.md#gespeicherte-tiberiumart) (`Storage.TiberiumIndex`)
- [Globale Standardwerte](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter`, `[AudioVisual] LeptonMindControlOffset` und `MindControlRingOffset`)
- [Kraftwerksverstärker](phobos-power-plant-enhancer.md)
- [Schadensound von Gebäuden abschalten](phobos-disable-damage-sound.md)
- [Kettenschaden an Mauern](phobos-adjacent-wall-damage.md) (`[CombatDamage] AdjacentWallDamage=` ersetzt die nativen 200, die eine Mauer an verbundene Nachbarn weitergibt)
- [Airstrike flare](phobos-airstrike-flare.md)
- [Eignung für Luftangriffsziele](phobos-airstrike-targets.md)
- [AlternateFLH-Raumwahl](phobos-alternate-flh.md)
- [Selbstheilende Gebäude](phobos-self-heal.md)
- [Sprengkopf-Selbstschaden](phobos-allow-damage-on-self.md)
- [Gebäudetypauswahl](phobos-building-type-selectable.md)
- [IFV-Typauswahl nach Modus](phobos-ifv-type-select.md) (`TypeSelectUseIFVMode` global und im Client sowie `WeaponGroupAsN` je Fahrzeug)
- [Infanterie-Auto-Deploy](phobos-infantry-auto-deploy.md)
- [Startleben und Klon-Leben](phobos-initial-strength.md) (`InitialStrength` an TechnoTypes und `InitialStrength.Cloning` an BuildingTypes)
- [Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs](phobos-ammo-add-on-deploy.md)
- [Fallschirme pro Typ](phobos-drop-pod.md)
- [Spawner-Stromausfall und Raketenziel](phobos-spawner-controls.md) (`Powered.KillSpawns` und `MissileSpawnAttackCell`)
- [Unterdrückung von Turm- und Rohr-Rückstoß](phobos-turret-recoil.md) (`TurretRecoil.Suppress` an einer Waffe)
- [Sprengkopf-Blitzregeln und Kampflicht](phobos-warhead-combat-light.md) (`[AudioVisual] CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored` und pro Sprengkopf `CombatLightDetailLevel`, `CombatLightDetailLevel.CheckColored`, `CombatLightChance` und `CLIsBlack`)
- [Automatisches Feuer auf die eigene Position und Rachewaffen](phobos-autofire-revenge.md) (`AutoTargetOwnPosition`/`.Self`, `RevengeWeapon`, `SuppressRevengeWeapons`)
- [Dropship-Beladung](phobos-dropship-loadout.md) (`[Basic] DropshipLoadout.*`, Aktion 901)

<a id="supported-extensions"></a>
## Unterstützte Erweiterungen

- [Schlüssel für den KI-Basisaufbau](phobos-ai-base-building.md)
- [Der Bildtausch](phobos-art-image-swap.md) (`[General] ArtImageSwap`)
- [Geschwindigkeit bei Schaden](phobos-damaged-speed.md) (`[General]`/`[TechnoType] DamagedSpeed`)
- [Benutzerdefinierte Pip-Größen und -Frames](phobos-pip-scale.md)
- [CurleyShuffle je Flugzeugtyp](phobos-aircraft-curley-shuffle.md) (nullable `CurleyShuffle` eines AircraftType überschreibt den globalen Positionswechsel zwischen Angriffspässen)
- [Platzierung von Signalen](phobos-beacon-placement.md)
- Eine Einheit, die die Karte lebend verlässt, etwa ein Schiff im Griff eines Riesenkraken oder ein Flugzeug, das auf seinem Träger landet, gilt nur als außer Sicht (Hook `0x5F530B`): Einheiten desselben Hauses und solche, deren Haus dort Sensoren hat, behalten sie als Ziel
- [Eigene Kielwassereffekte](phobos-custom-wake.md)
- Rampenneigung: Fahrzeuge liegen auf den vier geraden Rampen flacher (21 statt 29 Grad), wie schon auf den gewöhnlichen Eckrampen. Ihre Mündungen sowie Gas, Trümmer und Geschosse, die von einer solchen Rampe abprallen, folgen demselben Winkel
- [Bodeneinheiten bei Luftangriffen zerstreuen](phobos-firing-force-scatter.md)
- Infanterie in einem Gebäude bewertet ihre Ziele allein nach `OccupyWeaponRange=` und nicht nach der Reichweite ihrer Waffe; nähere Ziele werden dadurch bevorzugt (Hook `0x70CF6F`). Wie weit sie feuern kann, bleibt gleich
- [Update für Schussanimationen](phobos-firing-anim-update.md) (`[AudioVisual] FiringAnim.Update`, `[WeaponType] Anim.Update`)
- [Laser-Z-Anpassung](phobos-laser-z-adjust.md) (`[AudioVisual] LaserZAdjust`, `[WeaponType] LaserZAdjust`)
- Werftziel: Schüsse und Angriffslinien auf ein Gebäude gehen auf den Punkt, den sein `TargetCoordOffset=` angibt (in den Originalregeln die drei Werften), statt auf seine Mitte
- [Laser-Spuren (LaserTrail)](phobos-laser-trail.md) (`[LaserTrailTypes]`, `LaserTrailN.*`, `LaserTrail.Types`)
- [Landeanimationen und Drehung beim Absturz](phobos-fly-landing-and-crash-spin.md)
- [Steigflug und Drehung von Jumpjets](phobos-jumpjet-climb.md)
- Jumpjet-Neigung: Ein gelandetes Jumpjet-Fahrzeug neigt sich mit dem Hang, auf dem es steht, und schwankt, wenn eine Explosion es erschüttert. Die Startpunkte seiner Schüsse folgen. Beim Absturz rollt und nickt es weiterhin nur mit `TiltCrashJumpjet=yes`
- [Sprengkopf-Overrides für Jumpjet-Eigenschaften](phobos-jumpjet-overrides.md)
- [Ziel beim Bewegen beibehalten](phobos-keep-target-on-move.md)
- [Sprengkopfanimationen](phobos-warhead-animation.md)
- [Sprengkopf-Auslösebedingungen](phobos-warhead-trigger-conditions.md) (Gesundheitsgrenzen, Rang, neutrale Ziele und `EffectsRequireVerses`)
- [Custom radiation types](phobos-custom-radiation.md)
- Eine Einheit, die bereits abstürzt oder sinkt, tut das auch in dem Frame weiter, in dem ein direkter Strahlungstreffer ihr die letzte Gesundheit nimmt (Hook `0x4D7431`)
- [Shields](phobos-shields.md) (Schadensabsorption, Schildleiste, Schildtönung, Bruch, Respawn und Selbstheilung)
- [Benutzerdefinierte TechnoType-Tönung](phobos-techno-tint.md) (`Tint.Color`, `Tint.Intensity` und `Tint.VisibleToHouses` an einem TechnoType)
- [Custom ore spawners](phobos-ore-spawners.md)
- [Animiertes Gelände und Zerstörungseffekte](phobos-terrain-animation.md) (`IsAnimated` für Nicht-Spawner, `AnimationLength`, `DestroyAnim` und `DestroySound`)
- [Radarfarbe und Kunstpalette von Geländeobjekten](phobos-terrain-radar-palette.md) (`MinimapColor` und eine ART-`Palette`)
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [Eigene Fallschirm-Missionen](phobos-paradrop-missions.md) (`ParadropMission` und `AIParadropMission` für Infanterie und Fahrzeuge)
- [Abwurf-Intervalle im Fallschirmabwurf](phobos-paradrop-delays.md) (`ParadropDelay` und `ParadropEndDelay` zwischen den Abwürfen eines Fallschirmflugzeugs)
- [Ore-stage animation hiding](phobos-hide-if-no-ore-threshold.md)
- [Optionale aktive Animationen der Raffinerie](phobos-refinery-active-anims.md) (`Refinery.UseNormalActiveAnim` verwendet die gewöhnlichen Gebäudeanimations-Slots)
- [Schreddererweiterungen](phobos-grinder-extras.md) (Aufnahme, Ton, die Waffe aus gesammelten Rückerstattungen und die in Build #36 entfernte Rückerstattungsanzeige)
- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Digital display](phobos-digital-display.md) (numerische Werte für Gesundheit/Munition/Ladung/Timer in der Nähe der Gesundheitsleiste)
- [Placement preview](phobos-placement-preview.md) (Aufbau von Kunstwerken und Rastertransluzenz beim Platzieren)
- [Benutzerdefinierte Insignien](phobos-custom-insignia.md) (`[InsigniaTypes]`, Formen und Frames pro Typ, Turm-/Passagiervarianten und Zeichnungsversätze)
- [Sturzanfallschaden](phobos-falling-damage.md) (`FallingDownDamage` für Brückenstürze, mit Land-/Wasservarianten und EMP)
- Explosionen an Brücken: Flächenschaden und das Schwanken, das er auslöst, treffen im Explosionsradius Einheiten auf und unter einer hohen Brücke. Das Original trifft nur die Seite, auf der das Geschoss explodierte
- Explosionen und tief fliegende Einheiten: Eine Einheit, die gerade abhebt oder landet, nimmt von einer Explosion über dem Boden einmal Schaden. Das Original kann sie zweimal treffen, als Flieger und als Einheit in ihrer Zelle
- Torpedos am Ufer: Ein Geschoss mit `Level=yes`, das das Wasser verlässt, explodiert einen Schritt später als im Original, also etwas weiter an Land (Hook `0x468C86`)
- [Infantry auto deploy](phobos-infantry-auto-deploy.md) (`InfantryAutoDeploy` für KI-GI-ähnliche Infanterie)
- [Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs](phobos-ammo-add-on-deploy.md) (`Ammo.AddOnDeploy` ändert die Munition eines Fahrzeugtyps beim abgeschlossenen Entfalten oder Einfalten)
- [Fallschirme pro Typ](phobos-drop-pod.md) (`DropPod.*` überschreibt Flug, Landung, Waffe und Aussehen, samt `HitLandOnly`)
- [Dauerhaft stehende Fahrzeuge](phobos-fixed-vehicles.md) (`Speed=0` lässt einen Fahrzeugtyp Bewegung und Rumpfdrehung ablehnen)
- [Turmlose Fahrzeuge zielen während der Abkühlung](phobos-no-turret-track-target.md) (`NoTurret.TrackTarget` dreht einen turmlosen Rumpf während der Waffenabkühlung)
- [Fly wobble switch](phobos-fly-no-wobbles.md) (`FlyNoWobbles` für `Locomotor=Fly`, pro Typ und global)
- [Generierungseinstellungen für Verstärkungsflugzeuge](phobos-reinforcement-aircraft-spawn.md) (`SpawnFromEdge`, `RetreatToEdge`, `SpawnDistanceFromTarget` und `SpawnHeight` für Spähflugzeuge, Fallschirme und Luftangriffe)
- [Sinkregeln](phobos-sinking.md) (`Sinkable`, `SinkSpeed` und `Sinkable.SquidGrab` für sterbende Oberflächenfahrzeuge)
- [DestroyAnim-Auswahl](phobos-destroy-anim-random.md) (`DestroyAnim.Random` wählt die Todesanimation eines zerstörten Fahrzeugs nach Richtung oder mit einem Scenario-Zug)
- [Reparaturschrittkosten](phobos-fix-repair-step-cost.md) (`FixRepairStepCost` teilt die Kosten eines Reparaturschritts auf die gebrochene `Strength / RepairStep`-Zahl)
- [Prüfung vor der nächsten Mission](phobos-ready-to-next-mission-moving-check.md) (`ReadyToNextMission.MovingCheck` lässt eine bewegte Einheit ihre nächste Mission annehmen)
- [Stopp-Befehl](phobos-stop-order.md) (Stopp beendet Angriffsbewegung, Gebietswache und das Feuer einer Entfaltungswaffe; Flugzeuge und Jumpjets zögern nicht mehr)
- [Gebäude-Salven, Wegpunkte und Klonstrom](phobos-building-firing-waypoints.md) (`IsAnimDelayedBurst`, `BuildingWaypoints` und `Cloning.Powered`)
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md) (Gebäude in die Warteschlange stellen und nach der Platzierung mit dem nächsten beginnen)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md) (Sale/Hunt-Wechsel der letzten Legislative und MCV-Deployment-Neugruppierung)
- [Parallel AI queue limits](phobos-parallel-ai-queues.md) (KI-Klon pro Kategorie und pro Typ verbietet)
- [AI spare power](phobos-power-surplus.md) (`[AI] EnablePowerSurplus` hält `PowerSurplus` Stromreserve in der KI-Basisplanung)
- [Einheitenstromversorgung](phobos-unit-power.md) (`UnitPowerDrain` lässt anwesende Infanterie, Fahrzeuge und Flugzeuge ihr `Power=` zum Hausstrom beitragen)
- [Target zone scan](phobos-target-zone.md) (`TargetZoneScanType` lässt Jagdeinheiten und Phobos-Angriffsskriptaktionen Ziele außerhalb ihrer Bewegungszone auswählen)
- [Zielsuch- und Wachreichweiten](phobos-guard-range.md) (`AreaGuardRange` ersetzt `GuardRange` auf Area Guard, und `MaxGuardRange` begrenzt die verdoppelte Suchreichweite)
- [Zielerfassungs-Verzögerungen und Verteilung des ersten Scans](phobos-targeting-delay.md) (`[General]` und `...TargetingDelay` je Typ nach Seite, und `DistributeTargetingFrame` verteilt die ersten Scans eines Spawns)
- [Zielausrichtung von Feuerpartikeln und Gasdrift](phobos-particle-rotation-gas.md) (`AdjustTargetCoordsOnRotation` am Partikelsystem und `Gas.MaxDriftSpeed` am Gas-ParticleType)
- [Wiederholungsverzögerung bewaffneter Gebäude auf Wache](phobos-guard-retry-delay.md) (`BuildingGuardRetryDelay` global und `GuardRetryDelay` je Gebäudetyp ersetzen die AARate-Wartezeit des bewaffneten `Mission_Guard`)
- [Techno-Typen als andere Teammitglieder](phobos-team-member-considered-as.md) (`TeamMember.ConsideredAs` lässt eine vorhandene Einheit den TaskForce-Platz eines aufgelisteten Typs bei KI- und `Create Team`-Rekrutierung füllen)
- [Unterdrückung von Turm- und Rohr-Rückstoß](phobos-turret-recoil.md) (`TurretRecoil.Suppress` hält eine abgefeuerte Waffe aus dem nativen Rückstoßarm; die Rückstoßschlüssel selbst sind nativ)
- [Erntefahrzeug-Steuerung](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` und `HarvesterScanAfterUnload` steuern Wache, Entladen und Ernten)
- [Gespeicherte Tiberiumart](phobos-harvester.md#gespeicherte-tiberiumart) (`Storage.TiberiumIndex` füllt in einem Gebäude mit `Refinery.UseStorage` einen gewählten Slot)
- [Entfaltungsrichtung und -animation](phobos-deploy-direction.md) (`DeployDir`, `DeployingAnims`, `DeployingAnim.*` und `IsSimpleDeployer.*` für Fahrzeuge)
- [Benutzerdefinierte Landeausrichtung](phobos-landing-direction.md) (`LandingDir` je Flugzeug, `AircraftDockingDirN` je Landeplatz und `AircraftDockingDir.DefaultToPoseDir` für den Rückfall auf die Gebäudeausrichtung)
- [Chronosphäre: Teleport und Bewegung](phobos-chrono-teleport.md) (`ChronoSparkleDisplayDelay`, Funkenpositionen am Gebäude, Vor-/Nachverzögerungen, Warp-Animationslisten pro Typ und Teleport-Verzögerungsschlüssel)
- [Eigene Ausrückzelle für Kasernen](phobos-barracks-exit-cell.md) (`BarracksExitCell` je Gebäudetyp ersetzt die originalen bevorzugten Zellversätze und setzt `ExitCoord` auf die gewählte Dockzelle)
- [Eigentümerwechsel der Funkverbindung](phobos-building-radio-link-sync-owner.md) (`BuildingRadioLink.SyncOwner` global und je Gebäudetyp steuert, ob ein Gebäude seine angedockten und verbundenen Einheiten beim Eigentümerwechsel mitnimmt)
- [Ein- und Aussteigen ohne Warteschlange](phobos-no-queue-enter-unload.md) (`NoQueueUpToEnter`/`NoQueueUpToUnload` lassen Passagiere Transporter oder Absorber ohne die originale Warteschlange betreten und verlassen)
- [Befehle einer übernommenen Einheit](phobos-captive-orders.md) (eine per Gedankenkontrolle übernommene Einheit setzt ihre Angriffsbewegung fort)
- [Spawner-Stromausfall und Raketenziel](phobos-spawner-controls.md) (`Powered.KillSpawns` leert und tötet die Kinder eines abgeschalteten Spawners; `MissileSpawnAttackCell` zielt auf die Zelle des Ziels)
- V3-Raketenwerfer, Dreadnoughts, Boomer und Flugzeugträger neben einer hohen Brücke: Bei einem Angriffsbefehl fahren sie auf eine Zelle abseits der Brücke und feuern. Im Original bleiben sie stehen
- [Globale Standardwerte für einige Vanilla-/Ares-Schlüssel](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter=` sowie `[AudioVisual] LeptonMindControlOffset=` / `MindControlRingOffset=` als Vorgabe für die typweisen Schlüssel)
- [Eiserner Vorhang und Kraftfeld: Organik, Tönung und Übernahme beim Entfalten](phobos-invulnerability.md) (`IronCurtain.*` und `ForceShield.*` in `[CombatDamage]`, `[AudioVisual]` und TechnoTypes)
- [Superweapon sidebar](phobos-superweapon-sidebar.md) (Superwaffen-Cameos am linken Rand, Umschalt- und Positions-Hotkeys)
- Trigger-Aktion 506: Ein Kartentrigger löst eine Superwaffe an einem Wegpunkt aus, auch für ein Haus, das sie nicht besitzt. Die Parameter sind die Nummer der Superwaffe, das Haus (`-1` ein zufälliger Spieler, `-2` das neutrale Haus, `-3` ein zufälliger menschlicher Spieler) und der Wegpunkt
- [Prone movement speed](phobos-prone-speed.md) (`ProneSpeed` für kriechende und nicht kriechende Infanterie)
- [Sekundärfeuer-Sequenzen nur an Land](phobos-wet-secondary-fire.md) (`SecondaryFireSequenceLandOnly` hält `SecondaryFire`/`SecondaryProne` vom Wasser)
- [Type select for buildings](phobos-building-type-selectable.md) (`BuildingTypeSelectable` für jeden Gebäudetyp)
- [ZShapePointMove während des Gebäudeaufbaus](phobos-zshape-point-move-buildup.md) (`ZShapePointMove.OnBuildup` behält den Z-Shape-Versatz beim Bauen und Verkaufen)
- [DeployFire für Gebäude](phobos-building-deploy-fire.md) (`DeployFire`, `DeployFireWeapon` und `DeployFireDelay` feuern die Waffe eines Gebäudes aus `Unload` auf die eigene Zelle)
- [Kein AlphaImage während des Aufbaus](phobos-building-no-alpha-image-on-buildup.md) (globales und Gebäude-`NoAlphaImageOnBuildup` verstecken das AlphaImage während der Aufbauanimation)
- [Benutzerdefinierte Verkaufsaufbau-Länge](phobos-sell-buildup-length.md) (`SellBuildupLength` ändert, wie viele Aufbau-Frames ein verkauftes `UndeploysInto=`-Gebäude spielt)
- [Erweiterte Gattling-Rate-Down-Logik](phobos-rate-down.md) (`RateDown.Delay`, `RateDown.Reset` und `RateDown.Cover.*` passen den Gattling-Abbau an)
- [Fabrikbeschränkungen und MultipleFactory](phobos-factory-plant-restrictions.md) (`ExcludeFromMultipleFactoryBonus` und `FactoryPlant.AllowTypes`/`DisallowTypes`/`MaxCount`)
- [IFV-Typauswahl nach Modus](phobos-ifv-type-select.md) (`TypeSelectUseIFVMode`, global und im Client, sowie `WeaponGroupAsN` je Fahrzeug)
- [Erweiterte Flugzeugmissionen](phobos-extended-aircraft-missions.md) (Wegpunkte, Wasserziele, Guard/AreaGuard/Attack Move, Schleifenpatrouille, FastScramble und alle `ExtendedAircraftMissions.*`-Schlüssel)
- [Timer blink colour](phobos-timer-blink-color.md) (`[AudioVisual] TimerBlinkColorScheme=` benennt einen `[Colors]` Eintrag)
- [Missing cameo](phobos-missing-cameo.md) (`[AudioVisual] MissingCameo=` für Typen ohne Cameo-Grafik)
- [Power plant enhancers](phobos-power-plant-enhancer.md) (`PowerPlantEnhancer.*` Ausgangsverstärkungen, `PowerPlant.DamageFactor` und Platzierungsbereichsringe)
- [Schadensound von Gebäuden abschalten](phobos-disable-damage-sound.md) (`DisableDamageSound` eines BuildingType unterdrückt den eigenen und den globalen Treffersound)
- [Überlastungslogik anpassen](phobos-custom-overpower.md) (`Overpower.KeepOnline`, `Overpower.ChargeWeapon` und `ElectricAssaultLevel` setzen die Ladeschwellen der Tesla-Spule)
- [Verbesserungen am Panzerbunker](phobos-tank-bunker-improvements.md) (ungerade Fundamente nutzen die Fundamentmitte, `BunkerStateUpdateDelay` setzt den Installationsrhythmus und `BunkerableAnyway` erlässt die statischen Zulassungsprüfungen)
- [Reparaturgebäude anpassen](phobos-custom-unit-repair.md) (`Units.RepairRate`, `Units.RepairStep`, `Units.RepairPercent` und `Units.UseRepairCost` stimmen Depot-, Hospital-, Lade- und Waffenkammer-Service ab)
- [Warhead self-damage](phobos-allow-damage-on-self.md) (`AllowDamageOnSelf` pro Gefechtskopf und global, und die luftgestützte `DamageSelf` Lösung)
- [Projectile gravity](phobos-projectile-gravity.md) (`Gravity=` in einem `[Projectiles]`-Eintrag)
- [Benutzerdefiniertes Explosionsverhalten](phobos-explodes-customization.md) (`Explodes.KillPassengers` und `Explodes.DuringBuildup`, global und pro Typ)
- [Gebäude als Fahrzeug behandeln](phobos-considered-vehicle.md) (`ConsideredVehicle` eines BuildingType ersetzt die Originalantwort von `IsVehicle` für Auswahl, Einheitenzählung und Angriffs-/Eroberungs-EVA)
- [Parasit-Wasserausstieg](phobos-parasite-water-exit.md) (`Parasite.AllowWaterExit`, global und pro TechnoType)
- [Überrollneigung und -verlangsamung](phobos-crush-tilt.md) (`TiltsWhenCrushes.*`, `CrushForwardTiltPerFrame`, `CrushOverlayExtraForwardTilt`, `CrushSlowdownMultiplier` und `SkipCrushSlowdown`)
- [Airburst, Splits und Shrapnel](phobos-airburst-splits.md) (`Splits.*`, `Airburst.*`, `ClusterScatter.*`, `BallisticScatter.*` und `Shrapnel.*`)
- [Warhead decloaking](phobos-decloak-damaged-targets.md) (`DecloakDamagedTargets` pro Sprengkopf und weltweit)
- [Tarnen während Nachladen und in Reichweite](phobos-recloak-reload.md) (U-Boote, Delfine und Riesenkraken tauchen auch während eines Angriffs wieder ab: Eine Waffe mit `DecloakToFire=no` hält den Schützen weder beim Nachladen noch durch ein Ziel in Reichweite sichtbar. Das Boomer-U-Boot tut das mit seinen Torpedos. Ein Geschoss im Flug zählt weiter für einen Schützen, der sich inzwischen tarnt)
- [Screen-Shake nur lokal](phobos-local-screen-shake.md) (`ShakeIsLocal` pro Sprengkopf und weltweit)
- [Trümmeranimationen und -grenzen für Sprengköpfe](phobos-warhead-debris-anims.md) (`DebrisAnims`, `Debris.Conventional`, `DebrisTypes.Limit` und `DebrisMinimums` pro Sprengkopf sowie global `Debris.Conventional`)
- [Kippamplituden für Sprengköpfe](phobos-rocker-amplitude.md) (`Rocker.AmplitudeMultiplier` und `Rocker.AmplitudeOverride` pro Sprengkopf)
- [Sprengkopf-Overrides für Jumpjet-Eigenschaften](phobos-jumpjet-overrides.md) (neun nullbare `Jumpjet*`-Tasten pro Sprengkopf, angewendet beim Jumpjet-Anheben der Magnetron-Art)
- Ein Fahrzeug, das ein Magnetron anhebt, hört auf zu entladen und steht vom Moment des Anhebens bis zum ersten Frame seines Flugs nicht mehr auf seinem Feld und seiner Brücke (Hook `0x710352`). Dieser Frame setzt es wieder auf das Feld, bei einer Brücke unter sie, und beim Steigen verlässt es das Feld wie ohne Phobos
- Ein Infanterist, der an der Tür eines Transporters oder eines Gebäudes mit `Tunnel=` abgewiesen wird, geht ab seinem nächsten Frame weg (Hook `0x51D45B`). Im Original geht er sofort los. Dabei kann er an der Tür stehen bleiben, und das Feld, zu dem er gehen sollte, bleibt als besetzt markiert. Ein Soldat mit Jumpjet oder Teleporter bleibt in beiden Fällen an der Tür stehen
- [Parasiten-Grapple und Partikel-Overrides](phobos-parasite-grapple.md) (`Parasite.GrappleAnim`, `Parasite.ParticleSystem`, `Parasite.DisableParticleSystem` und `Parasite.CullingTarget`, global und pro Sprengkopf)
- [Temporal-Schaden und Psychedelic-Stapelung](phobos-temporal-psychedelic.md) (`Temporal.ApplyVersus`, `Temporal.ApplyMultiplier`, `Damage.Deployed` und `Psychedelic.StackingMode`, global und pro Sprengkopf)
- [Chrono-Legionäre in einer Kampffestung](phobos-temporal-psychedelic.md) (`OpenToppedWarpDistance=` reicht bis zum Rand eines Gebäudes statt bis zu seiner Mitte und lässt die Höhe außer Acht)
- [Frachtflugzeug-Flag](phobos-is-a-loaner.md) (`IsALoaner` pro AircraftType ersetzt die Originalentscheidung bei UnLimbo)
- [Airstrike flare](phobos-airstrike-flare.md) (`LaserTargetColor` und `AirstrikeLineColor` pro TechnoType und die Zeilentiefenkorrektur)
- [AttachEffect](phobos-attach-effect.md) (`[AttachEffectTypes]` Katalog, Sprengkopf- und TechnoType-Anhängelisten, Stat-Multiplikatoren, Tönung, Ablegebedingungen, Waffen ablaufen/vergelten/reflektieren und die waffenseitigen Tore)
- [Critical hits](phobos-critical-hit.md) (pro Sprengkopf `Crit.*` Chance, zusätzlicher Schaden, zweiter Sprengkopf und Animationen, `ImmuneToCrit`, Rangfähigkeiten)
- [Semantic locomotor aliases](phobos-locomotor-aliases.md) (`Locomotor=Drive` und Freunde neben den verklammerten CLSIDs)
- [Airstrike target eligibility](phobos-airstrike-targets.md) (`AllowAirstrike` pro TechnoType, `AirstrikeTargets` pro Sprengkopf und Objektziele für Nicht-Gebäude)
- [AlternateFLH-Raumwahl](phobos-alternate-flh.md) (Phobos-Portliste mit `AlternateFLH5` und weiteren, `AlternateFLH.OnTurret`/`ApplyVehicle` für Turm-/Rumpfraum, Unit `ExtraTurretCount`/`ExtraTurretOffsetN`/`BurstPerTurret` und verschachtelte Transporte mit offenem Dach)
- [Schuss-FLH für kauernde/eingesetzte Infanterie](phobos-infantry-flh.md) (einfache FLH-Schlüssel für Kauern/Einsatz und Burst-Zeilen, mit `GetSimpleFLH`- und `LaserRT`-Regeln)
- [Selbstheilende Gebäude](phobos-self-heal.md) (Limits, Teilen mit Spielerkontrolle/Verbündeten, `SelfHealGainType` und eigene `Pips.SelfHeal.*`-Frames/Offsets)
- [Radarunsichtbarkeit nach Haus](phobos-radar-invisible-to-house.md) (`RadarInvisibleToHouse` beschränkt die verborgenen Pixel des originalen `RadarInvisible` auf gewählte Hausgruppen)
- [Startausrichtung von Gebäuden](phobos-building-start-facing.md) (global `BuildingStartFacing`/`BuildingStartFacing.Random` und je Gebäudetyp `StartFacing`/`StartFacing.Random`)
- [Ausrichtung produzierter und auf dem Feld landender Flugzeuge](phobos-pose-dir-split.md) (`[AudioVisual] PoseDir.Production` und `PoseDir.Field` trennen die Standards für Produktion und Feldlandung)
- [Kistenverbesserungen](phobos-crate-improvements.md) (`CrateOnlyOnLand`, `UnitCrateVehicleCap`, `FreeMCV.CreditsThreshold` und `CrateGoodie.RerollChance` eines Fahrzeugtyps)
- [Gesteuerter MCV-Einsatz und Sichtbarkeit des Reichweitenrings](phobos-controlled-mcv-radial-visibility.md) (`[General] AllowDeployControlledMCV`, `[AudioVisual] RadialIndicatorVisibility`)
- [Schalter gegen die Überoptimierung der Zielwahl](phobos-disable-targeting-overoptimization.md) (`DisableOveroptimizationInTargeting` lässt einen Ringscan jeden Ring besuchen, statt bei `radius/4` oder `radius/2` anzuhalten)
- [Ziel während ApproachTarget direkt verfolgen](phobos-approach-target-pursuit.md) (`ApproachTarget.PursuitTarget` macht das Ziel selbst zum Zielort und `ApproachTarget.StopWhenInRange` hält in Reichweite an, samt alter Aliasse)
- [Kettenschaden an Mauern](phobos-adjacent-wall-damage.md) (`[CombatDamage] AdjacentWallDamage=` bestimmt den Schaden, den eine Mauer in der vorletzten Stufe an ihre vier verbundenen Nachbarn weitergibt)
- [Waffenkampf-Schlüssel](phobos-weapon-keys.md) (`ROF.RandomDelay`-Bereich, `DiskLaser.Radius`, `Bolt.Disable1..3`/`Bolt.Arcs` und `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget`)
- [MultiWeapon, Waffenstimmen und Warp-Waffen](phobos-multiweapon.md) (`MultiWeapon`, `MultiWeapon.SelectCount`, `MultiWeapon.IsSecondary`, `VoiceWeaponNAttack`/`VoiceEliteWeaponNAttack`, `WarpInWeapon`, `WarpInMinRangeWeapon`, `WarpInWeapon.UseDistanceAsDamage` und `WarpOutWeapon`)
- [Sprengkopf-Blitzregeln und Kampflicht](phobos-warhead-combat-light.md) (`[AudioVisual]` und pro Sprengkopf `CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored`, dazu `CombatLightChance` und `CLIsBlack`)
- [FireOnce-Reset, Ladegeschwindigkeit des Ladeturms und Auswurf von Flugzeugpassagieren](phobos-fireonce-charge-kick.md) (`FireOnce.ResetSequence`, `ChargeTurret.Delays` und `KickOutPassengers` mit `[General] AircraftWeapon.KickOutPassengers`)
- [Verzögerte automatische Angriffe auf ferngesteuerte Einheiten](phobos-mind-control-threat-delay.md) (`[General]` und pro Warhead `MindControl.ThreatDelay`)
- [Gedankenkontroll-Verstärkungen, benutzerdefinierte Überlast und Umwandlungs-Reset](phobos-mind-control.md) (`MindControlRangeLimit`, `MindControlSize`, `MindControl.IgnoreSize`, `MindControlLink.VisibleToHouse`, `MultiMindControl.ReleaseVictim`, Warhead `MindControl.Anim`, `Overload.*` und `Convert.ResetMindControl`)
- [Warhead: Entfernen, Töten, Parasiten und Flächenkontrolle](phobos-warhead-removal.md) (`RemoveDisguise`, `RemoveMindControl` mit stillen Globals, `CanKill`, `RemoveParasite` mit Allow/Disallow und `CellSpread.Cylinder`)
- [Nonprovocative-Warheads](phobos-nonprovocative-warheads.md) (`[Warhead] Nonprovocative`)
- Flugabwehr auf Brücken: Eine Einheit auf einer hohen Brücke kann Flugzeuge über derselben Brücke beschießen. Das Original verweigert den Schuss
- [Berserk auf Verbündete](phobos-allow-berzerk-on-allies.md) (`[CombatDamage] AllowBerzerkOnAllies`)
- [Feuer-Kinderanimationen und Trümmer-Wasseraufprall](phobos-anim-fire-and-water.md) (`SmallFire*`/`LargeFire*` für `Scorch=`/`Flamer=`, `FireAnimDisallowedLandTypes`, `ConstrainFireAnimsToCellSpots`, `AttachFireAnimsToParent` sowie `ExplodeOnWater`, `Warhead.Detonate`, `WakeAnim`, `SplashAnims*` und `ExtraShadow`)
- [Animationswaffen, Schaden und Anhängen](phobos-animation-weapon-attach.md) (`Animation.Weapon=`, Phobos-`Damage.*`-Schlüssel, `AttachedAnimPosition=` und `Layer.UseObjectLayer=`)
- [Krater-Erzzerstörung und unabhängiger Animationsbericht](phobos-anim-crater-sound.md) (`[General] AnimCraterDestroyTiberium`, `Crater.DestroyTiberium` pro Animation und `DetachedReport`)
- [Animationspaletten und Beleuchtung](phobos-anim-palette.md) (`AltPalette` Besitzer-/Standardschema, `NO_REMAP` und Nebelschicht, Vorrang des Zellzeichners, `AltPalette.ApplyLighting=`, `[AudioVisual] AnimRemapDefaultColorScheme=`/`AnimRemapUseInvokerFallback=`, Gebäudeslots und `TheaterPalette=`)
- [Tiled-Animationsabstand und -ausrichtung](phobos-tiled-anim.md) (`Tiled.Interval=`, `Tiled.AlignToCenter=` und der Tiled-`CustomPalette=`-Palettenhook)
- [Transparenz getarnter Anhänge und Keyframes](phobos-cloaked-translucency.md) (`Translucency.Cloaked=`, Keyframes für `Translucency`/`Translucency.Cloaked`, verzögerte `Absolute=`-Auflösung, Gebäudeslot-Frames und Interpolation)
- [Automatisches Feuer auf die eigene Position und Rachewaffen](phobos-autofire-revenge.md) (`AutoTargetOwnPosition=`, `AutoTargetOwnPosition.Self=`, `RevengeWeapon=`, `RevengeWeapon.AffectsHouse=` und `SuppressRevengeWeapons*=`)
- [Transportpassagiere, offene Feuerluken und geteilte Munition](phobos-transport-passengers.md) (`PassengerDeletion.*`, Overrides für `OpenTopped.*`/`OpenTransport.*`, `Ammo.Shared*`, `Passengers.SyncOwner*` und `ReloadInTransport`)
- [Ein Ivan im Transporter behält seine Bomben](ares-ivan-bomb-abductor.md) (wer einsteigt, bekommt die Abschüsse weiter gutgeschrieben; kein Schlüssel)
- [Berzerk-Zielauswahl](phobos-berzerk-targeting.md) (`[CombatDamage] BerzerkTargeting`)
- [IgnoreForBaseCenter](phobos-ignore-for-base-center.md) (`[TechnoType] IgnoreForBaseCenter`)
- [Bedrohungslose Gebäude automatisch angreifen](phobos-no-threat-buildings.md) (`[General] AutoTarget(.AI).NoThreatBuildings`, `[Weapon] AttackNoThreatBuildings`)
- [Nachladegeschwindigkeit nach Beförderung](phobos-veteran-reload.md) (`[General]`/`[TechnoType]` `VeteranReload`, `VeteranEmptyReload`)
- [Niedrige Einsatzpriorität](phobos-low-deploy-priority.md) (`[Phobos] PriorityDeployFiltering`, `[TechnoType] LowDeployPriority`)
- [Berserk-Mission](phobos-berzerk-mission.md) (`[CombatDamage] BerzerkMission`)
- [Burst neu zählen](phobos-recount-burst.md) (`[General]`/`[TechnoType]` `RecountBurst`)
- [Kein Nachladen und kein Munitionsnachladen](phobos-no-rearm.md) (`[General]`/`[TechnoType]` `NoRearm.*`, `NoReload.*`)
- [Beförderungsanimationen und beförderte Spawns](phobos-promote.md) (`[General]`/`[AudioVisual]`/`[TechnoType]` `Promote.*`)
- [Passagierbehandlung beim Fahrertod](phobos-driver-killed.md) (`[CombatDamage]`/`[TechnoType]` `DriverKilled.*`)
- [Automatische Gesundheits- und Munitionsumwandlung](phobos-convert-auto.md) (`[TechnoType]` `Convert.Health.*`, `Ammo.AutoConvert*`)
- [Besitzerwechsel-Umwandlung](phobos-convert-owner.md) (`[TechnoType]` `Convert.HumanToComputer`, `Convert.ComputerToHuman`)
- [Tiberiumfresser](phobos-tiberium-eater.md) (`[TechnoType]` `TiberiumEater.*`)
- [Verkaufs-EVA-Cue](phobos-eva-sold.md) (`[TechnoType]` `EVA.Sold`)
- [Ton bei Einheitenerstellung](phobos-voice-created.md) (`[TechnoType]` `VoiceCreated`, `[AudioVisual] IsVoiceCreatedGlobal`)
- [Kiste beim Tod abwerfen](phobos-drop-crate.md) (`[TechnoType]` `DropCrate`)

<a id="reference-only"></a>
## Nur zur Referenz

Die folgenden Seiten beschreiben Phobos-Funktionen, die sich in VERA20K noch nicht aktivieren lassen.

- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Sidebar positions](phobos-sidebar-gdi.md) (GDI/NOD-Seitenleistenkoordinaten pro Seite)
- [Selection flash](phobos-selection-flash.md) (`[AudioVisual] SelectionFlashDuration` hinter `[Phobos] ShowFlashOnSelecting`)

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
- Schuss-FLH für kauernde/eingesetzte Infanterie (`Ext/InfantryType/Body.cpp` und `Ext/Infantry/Body.cpp`) – **Phobos Developers**.
- Fliegen-Wobble-Schalter (`FlyNoWobbles`) – **Noble_Fish**.
- Dropship-Beladung (nicht zusammengeführter PR 2270) – **FS-21**.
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
- Benutzerdefinierte Tiberiumart für die Speicherung (`Storage.TiberiumIndex`) – **FS-21**.
- Globale Standardwerte für `PreventScatter`, `LeptonMindControlOffset` und `MindControlRingOffset` – **Noble_Fish**.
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

- **1372704087** – die hier genannten Phobos-Ketten: Schilde, benutzerdefinierte Strahlungstypen, die drei Erzketten, Superwaffen-Techno-Tore, digitale Anzeige, Platzierungsvorschau, GDI/NOD-Positionen in der Seitenleiste, automatische Infanteriebereitstellung, `FlyNoWobbles` und der Hintergrund des zentrierten Pausenmenüs. Dazu Gebäudeproduktionswarteschlange, Dehardcodierung der Gefechts-KI, Verbote der parallelen KI-Warteschlange, Superwaffen-Seitenleiste, Liegendgeschwindigkeit, Typauswahl für Gebäude, Timer-Blinkfarbe, fehlender Cameo, Kraftwerksverstärker, semantische Aliase für den Locomotor und Auswahlblitz. Schließlich `AllowDamageOnSelf`, `DecloakDamagedTargets`, Projektilschwerkraft, benutzerdefiniertes Explosionsverhalten, die Luftangriffs-Fackelfarben, AttachEffect mit der Kette für kritische Treffer, die Kette für selbstheilende Gebäude, die Kette für Teammitglieder als andere Typen, die Kette für globale Standardwerte, die Kette für Zielsuch- und Wachreichweiten, den `DisableOveroptimizationInTargeting`-Schalter und die nativen `$Include`/`$Inherits`-Hooks.
- **Krisztiaan** – der Fix für die Hakenreihenfolge bei Schildschaden/Wiederherstellung.

Die vollständige Mitwirkendenliste des Projekts finden Sie unter [Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md). VERAs Include- und Vererbungsdurchlauf passt auch `IniFile` von ra2-mono an; siehe [INI directives](ini-directives.md#source-mapping).

简体中文:[Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md).
