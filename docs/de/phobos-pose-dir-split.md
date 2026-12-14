---
layout: default
title: "Ausrichtung produzierter und auf dem Feld landender Flugzeuge"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ausrichtung produzierter und auf dem Feld landender Flugzeuge

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Alle Builds enthalten diese Phobos-Funktion; sie wird über den Phobos-Schalter aktiviert. Sie trennt die Standardausrichtung eines produzierten Flugzeugs von der Standardausrichtung bei einer Feldlandung. Retail liest für beides ein einziges `[AudioVisual] PoseDir` und behandelt es bei der Produktion als 256tel eines Kreises, bei einer Feldlandung aber als acht Richtungen.

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir.Production=                   ; Ganzzahl, 256tel eines Kreises, Standard aus PoseDir
PoseDir.Field=                        ; Ganzzahl, 256tel eines Kreises, Standard 32 * PoseDir
```

Beide sind Phobos-`Nullable`-Ganzzahlen, gelesen nach dem Retail-`PoseDir`: Ein fehlender, leerer, `none`- oder ungültiger Wert erbt den obigen Standard, ein gesetzter Wert wird wie Phobos' `static_cast<DirType>` auf ein Byte gekürzt. Jeder der beiden Schlüssel schaltet Phobos für dieses Spiel ein (`rules::phobos_switch`); `[General] Phobos=no` behält beide Retail-Ausrichtungen, auch wenn die Sektion die Schlüssel trägt.

`PoseDir.Production` wird in die `SecondaryFacing` eines Flugzeugs geschrieben, also in die Ausrichtung, mit der ein Fly-Locomotor zeichnet und dreht. Die `PrimaryFacing` des Rumpfs behält die Unlimbo-Ausrichtung, außer die effektive `ExtendedAircraftMissions` des Flugzeugs ist an; dann schreibt Phobos `PoseDir.Production` auch dorthin. Der Produktionsausgang fragt `GetLandingDir` zweimal: Der erste Aufruf (`0x443FC7`, `isProduction=false`) liefert die Unlimbo-Ausrichtung, also gewinnt eine ausdrückliche `AircraftDockingDir*`-Angabe; sonst verwendet ein effektives `AircraftDockingDir.DefaultToPoseDir=false` die aktuelle `PrimaryFacing` des Gebäudes; sonst wird das Retail-`PoseDir` erreicht. Der zweite Aufruf (`0x44402E`, `isProduction=true`) liefert die Produktionsausrichtung: eine ausdrückliche Dock-Richtung, sonst `PoseDir.Production`. Ein Retail-Spiel schreibt das Retail-`PoseDir` in beide Ausrichtungen.

Ein Gebäude mit `HoverPad=true` und `[General] SeparateAircraft=false` erzeugt beim Grand Opening außerdem sein erstes `[General] PadAircraft` am Dock, richtet es mit einer ausdrücklichen `AircraftDockingDir*`-Angabe oder `PoseDir.Production` aus, stellt Guard in die Warteschlange und beantwortet HELLO und TETHER. Der native Block prüft das Capture-Argument statt ScenarioInit, daher öffnet auch ein auf der Karte platziertes HoverPad mit einem Flugzeug.

`PoseDir.Field` liefert den Feldlandungs-Fallback, wenn kein Kontakt und keine
andere Landungsüberschreibung greift. Sein Standard `32 * PoseDir` entspricht
genau der Retail-Achtwege-Lesung: Das niedrige Byte von `PoseDir * 32`, um 8 nach
links verschoben, ist für jedes `PoseDir` dieselbe 16-Bit-Ausrichtung wie Retail
`Landing_Direction() << 13`. Das Retail-`PoseDir=2` zeigt daher weiterhin nach
Osten (`0x4000`).

## Native Websites

- `RulesExt` hält `PoseDir_Production` und `PoseDir_Field` als `Nullable<int>` (`src/Ext/Rules/Body.h:545-546`), liest beide nach dem Retail-`PoseDir` aus `[AudioVisual]` (`src/Ext/Rules/Body.cpp:646-647`) und verarbeitet sie mit den übrigen globalen Regeln (`1176-1177`).
- `AircraftExt::GetLandingDir` (`src/Ext/Aircraft/Body.cpp:128-193`) liefert ein `DirType`: Retail-`PoseDir` ohne Flugzeug; `GetDir()` des SpawnOwner für einen Spawnee; einen `AircraftDockingDirs`-Eintrag des Docks oder `GetDir()` des Gebäudes, wenn `AircraftDockingDir.DefaultToPoseDir` aus ist; `LandingDir` eines Typs; `PoseDir_Production.Get(poseDir)` bei `isProduction`; Retail-`PoseDir`, solange ein Dock oder Link besteht; sonst `PoseDir_Field.Get(poseDir * 32)`, jeweils mit `& 0xFF` maskiert.
- `BuildingClass::ExitObject` fragt `AircraftClass::PoseDir` (`0x00417FD0`, Retail-`PoseDir`) für die Unlimbo-Ausrichtung. Phobos' `BuildingClass_ExitObject_PoseDir1` (`0x443FC7`) ersetzt diesen Aufruf durch `GetLandingDir(pAircraft, pThis)`; der zweite Hook `BuildingClass_ExitObject_PoseDir2` (`0x44402E`) ruft ihn mit `isProduction=true` auf und schreibt das Ergebnis nur bei `ExtendedAircraftMissions` in `PrimaryFacing`, immer aber in `SecondaryFacing`.
- `FlyLocomotionClass::FlightUpdate` berechnet die Landeausrichtung bei `0x4CF31C` als `Landing_Direction() << 13`; Phobos' `FlyLocomotionClass_FlightUpdate_LandingDir` ersetzt das durch `DirStruct(GetLandingDir(pAircraft)).Raw` und setzt bei `0x4CF351` fort. `DirStruct` eines `DirType` ist dieses Byte um 8 nach links verschoben.
- `FlyLocomotionClass_FlightUpdate_SetPrimaryFacing` (`0x4CF190`, rückwärtiger Anflug) und `FlyLocomotionClass_FlightUpdate_SetFlightLevel` (`0x4CF3D0`, früher Abstieg) fragen `GetLandingDir` ebenfalls nach dieser Ausrichtung.
- `BuildingClass_GrandOpening` fragt sie bei `0x446F67`, mit dem Gebäude als Kontext ab `0x446F57`, für das Flugzeug, das ein Gebäude mit `HoverPad=true` bei `[General] SeparateAircraft=false` erzeugt.

Quelle: `src/Ext/Rules/Body.h`, `src/Ext/Rules/Body.cpp`, `src/Ext/Aircraft/Body.cpp` und `src/Ext/Aircraft/Hooks.cpp`.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: die beiden nullbaren Überschreibungen, gelesen über `phobos_switch::phobos_read`.
- `rules/ruleset/lookup.rs`: `pose_dir_production` und `pose_dir_field` wenden die Standards an und kürzen auf ein Byte; `[General] Phobos=no` liefert die Retail-Bytes.
- `sim/production/production_queue.rs`: `exit_aircraft` wählt die Unlimbo-Richtung aus einer ausdrücklichen Dock-Überschreibung, der aktuellen Gebäudeausrichtung bei effektivem `AircraftDockingDir.DefaultToPoseDir=false` oder dem Retail-`PoseDir`; die Produktionsrichtung aus einer ausdrücklichen Überschreibung oder `pose_dir_production`. Danach richtet es `barrel_facing` (SecondaryFacing, mit der Fly zeichnet) auf diese Produktionsrichtung aus, bei `ExtendedAircraftMissions` auch `body_facing`.
- `sim/building_art.rs`: Der HoverPad-Block in `grand_opening` konstruiert das erste `[General] PadAircraft` am Dock, richtet es mit einer ausdrücklichen `AircraftDockingDir*`-Angabe oder `pose_dir_production` aus, stellt Guard ein und sendet HELLO/TETHER. Das effektive `DefaultToPoseDir=false` wird bei dieser Produktionsabfrage nicht berücksichtigt.
- `sim/aircraft/landing_base.rs`: Der Feld-Fallback von `landing_direction` liefert `rules.pose_dir_field() << 8`; der Retail-Pfad behält die Achtwege-Rundung für Kontakt und Passagiere, und die benutzerdefinierten Landungszweige besitzen ihre Dock-/Link-/`LandingDir`-Überschreibungen.
- `sim/world/fly_process.rs`: Die sekundäre Landeausrichtung und die Landeausrichtung übergeben Retail-`PoseDir` mit Rules und Interner; der Feld-Fallback liest `pose_dir_field` innerhalb von `landing_direction`.
- `rules/ruleset/config_hash.rs`: Jede der beiden Überschreibungen geht in die Mehrspieler-Regelübersicht ein, solange Phobos spielt.

## Restpunkte

VERA20K deckt weiterhin die `SpawnOwner`-Ausrichtung eines Spawnee nicht ab.
`LandingDir`, `AircraftDockingDir*` sowie die Kontakt- und Dockzweige gehören
zur Funktion für benutzerdefinierte Landungsausrichtungen im Flight-Update;
diese Funktion ergänzt ihren `PoseDir.Field`-Fallback.

Fabrikausgänge und GrandOpening lesen `LandingDir` des Flugzeugs nicht: Eine
ausdrückliche Dock-Richtung und `PoseDir.Production` sind abgedeckt, aber ein
Typ, dessen `LandingDir` vor dem Produktionsstandard gelten soll, verwendet
weiterhin den Pose-Standard. `AircraftDockingDir.DefaultToPoseDir=false` ist für
die erste Fabrikabfrage (`0x443FC7`, Nicht-Produktion) abgedeckt, die Unlimbo
liefert. GrandOpening ist eine Produktionsabfrage; dieser `false`-Standard
ändert sie nicht.
