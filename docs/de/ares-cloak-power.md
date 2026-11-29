---
layout: default
title: "Optionale Ares-Tarnkappen, Stromquellen, Radarstörsender und Sensoranordnungen"
lang: de
---

# Optionale Ares-Tarnkappen, Stromquellen, Radarstörsender und Sensoranordnungen <a id="optional-ares-stealth-power-sources-radar-jammers-and-sensor-arrays"></a>

[English](../ares-cloak-power.md) · [简体中文](../zh-CN/ares-cloak-power.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, spielt jeder Build die folgenden Tasten. Andere Spiele ignorieren sie und behalten das Standardverhalten von Tarnung, Roboterpanzer, Radar und Sensoranordnung bei.

```ini
[SUBX]                     ; TechnoType
Cloakable.Stages=3         ; progress stages, else [General]CloakingStages
Cloakable.Powered=yes      ; Building: self-cloaks only while online
Cloakable.Deployed=yes     ; Infantry: self-cloaks only while deployed
CloakSound=SubDive         ; else [AudioVisual]CloakSound; none silences
DecloakSound=SubSurface    ; else [AudioVisual]DecloakSound, else CloakSound
PoweredBy=GAPOWR,NAPOWR    ; works only while one of these is online
RadarJamRadius=8           ; cells; jams enemy Radar/SpySat buildings
SensorArray.Warn=no        ; no radar event when this type is sensed

[General]
CloakHeight=120            ; generator cloak ceiling, else HoverHeight
[AudioVisual]
DeactivateDimPowered=0.5   ; Unit voxel dim while deactivated
DeactivateDimEMP=0.8       ; ... while under EMP
DeactivateDimOperator=0.65 ; ... while missing its Operator
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_cloak_power.rs`: die TypeExt- und RulesExt-Leser (`1003DFB0`, `1002AB60`, `1002A800`), die pro Durchgang von der Registrierung beibehalten werden; Die Sounds sind mit den anderen Sounds des festen Katalogs verknüpft. ValidateThings `100677B0` löscht `PoweredUnit=` für einen PoweredBy-Typ und einen `PowersUnit=` benennenden Typ.
- `sim/world/techno_ai_cloak.rs`: CloakDisallowed `10043A40` und CloakAllowed `10043990` innerhalb des einen Cloak-Produzenten (Hooks `6FB757`, `6FBDC0`, `6FBC90`); Die Stufen und Klänge der Hooks `7036EB`, `703A79`, `70380A` und `70375B` durchlaufen `ObjectType::cloaking_stages` und `emit_configured_cloak_sound`. Ein Tarnparasitenwirt behält seinen Parasiten (`10048280`, `100482D0`).
- `sim/powered_by.rs`: PoweredUnitClass `1006A6F0` mit EnableEMPEffect2 `10062980` und DisableEMPEffect2 `10062650`; IsPowered `100454F0` ist das gemeinsame Veto von Activate, dem Operator Update und dem Unit Spark Block.
- `sim/powered_unit.rs`: Aktivieren Sie `1004CCB0` und deaktivieren Sie `1004CDC0`. Überspringen Sie den Ton des Typs unter IKnowWhatImDoing und aktualisieren Sie die Fabrikwarteschlangen eines Gebäudes beim Übergang (`10013250`).
- `sim/radar_jammer.rs`: JammerClass `10068500` und seine Unjam/UnjamAll; Die Radar- und SpySat-Scans überspringen einen blockierten oder EMPed-Anbieter (`10024550`, `10024620`).
- `sim/sensor_lifecycle.rs`: der Sensor-Array-Aktivierungszähler (`10016D60`, `10016DB0`, `10016E30`) und seine Erfassungs-/Zerstörungsbewegungen.
- `app/presentation/lighting.rs`: die Voxeldimmung der Einheit (`1004CEA0`); `render/radar/tracker.rs`: `SensorArray.Warn` (`10016E60`); `app/presentation/ui_overlays.rs`: der Gesundheitsstreifen eines erfassten Objekts unter der Oberfläche (`10048350`).

## Nicht abgedeckt <a id="not-covered"></a>

- Die Zeilen `EVA_CloakedUnitDetected`/`EVA_SubterraneanUnitDetected` und `[AudioVisual]StealthSpeakDelay`/`SubterraneanSpeakDelay`: Der Radar-Tracker hat keinen EVA-Kanal. Die Schlüssel werden gelesen; keine Linienspiele.
- Der TechnoExt SonarTimer-Begriff des Sonarimpulses ist CloakDisallowed.
- Die deaktivierten Cursor- und Klickaktionen (`10044AD0`, die What_Action-Hooks und der deaktivierte Arm von Building ClickedAction `10016F60`) befinden sich in [ares-techno-hooks.md](ares-techno-hooks.md).
- Prisma-Forward-Jammer-Retention bei der Erfassung. (PoweredBys Teambefreiung, stille Neuauswahl und die Spawn-/Slave-Manager-Updates von EnableEMPEffect2 `10062980`, DisableEMPEffect2 `10062650` und updateSpawnManager `10063070` sind in `sim/powered_by.rs`.)
