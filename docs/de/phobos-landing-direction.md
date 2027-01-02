---
layout: default
title: "Benutzerdefinierte Landeausrichtung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Benutzerdefinierte Landeausrichtung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`LandingDir`, `AircraftDockingDir*` eines Gebäudes und
`AircraftDockingDir.DefaultToPoseDir` legen fest, in welche Richtung ein
Flugzeug beim Landen schaut. Sie wirken auf die Landeabfrage der
Flugaktualisierung; ohne Phobos bleibt das originale
`AircraftClass::Landing_Direction` unverändert.

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir=0                             ; Ersatzrichtung, 0-255
AircraftDockingDir.DefaultToPoseDir=yes ; Standard true

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                         ; 0-255, Standard PoseDir

[BuildingTypes]                       ; rulesmd.ini
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32                 ; entspricht AircraftDockingDir0
AircraftDockingDir0=32                ; Richtung von Landeplatz 0
AircraftDockingDir1=96                ; Richtung von Landeplatz 1

[GAAIRC]                              ; artmd.ini, optionale Überschreibung je Gebäude
AircraftDockingDir.DefaultToPoseDir=no
```

## Verhalten

Ein Flugzeug, das zu einem Spawner gehört, etwa die Hornet eines Trägers oder
die Osprey eines Zerstörers, landet in der Richtung, in die der Spawner in diesem
Moment zeigt. Das geht allen Schlüsseln dieser Seite vor.

Die Landeplatzrichtung des Gebäudes hat Vorrang vor `LandingDir` des
Flugzeugs. VERA findet den Platz über den Funkkontakt in Slot 0 des Flugzeugs
und den Kontaktslot des Gebäudes für dieses Flugzeug; ein fehlender oder
unbekannter Slot liest die Richtung von Slot 0.

`AircraftDockingDir` ist dieselbe Einstellung wie `AircraftDockingDir0`. Ein
späterer Platz ohne eigenes `AircraftDockingDirN` fällt ebenfalls auf Slot 0
zurück. Die Landeplatzschlüssel werden nur bei `NumberOfDocks > 0` gelesen; Plätze
ab dieser Anzahl werden ignoriert.

Wenn keine ausdrückliche `AircraftDockingDir*`-Angabe greift, entscheidet
`AircraftDockingDir.DefaultToPoseDir` über den Rückfall. Der globale Schlüssel
steht in rulesmd.ini `[AudioVisual]`, ist standardmäßig `true`, und der ART-Schlüssel
eines BuildingType überschreibt ihn. Bei effektiv `false` und einer
Nicht-Produktionsabfrage verwendet das Flugzeug die aktuelle `PrimaryFacing` des
Gebäudes statt einer Pose-Vorgabe. Diese Richtung folgt der gesetzten oder
dynamischen Gebäudeausrichtung, etwa einer kartengestellten Richtung,
`StartFacing` oder einem Gebäude, das sich im Spiel dreht.

Bei effektiv `true` fällt die Landeabfrage auf `LandingDir` des Flugzeugs und
dann auf die Retail-Pose-Standards zurück: Eine Lande- oder Linklandung
verwendet `PoseDir=` als 256-Wege-Byte, eine Feldlandung (ohne Landeplatz oder
Link) verwendet Phobos `PoseDir.Field`, dessen Standard 32 × `[AudioVisual]
PoseDir=` ist; damit bleibt die originale Achtelrichtung für Feldlandungen
erhalten. Der `false`-Zweig wird bei Produktionsabfragen übersprungen, aber
Fabrikausgänge und Grand Opening fragen nach einer ausdrücklichen
Dock-Richtung und vor `PoseDir.Production` weiterhin `LandingDir` des
Flugzeugs ab.

Ein Retail-Spiel (Phobos aus) behält den Retail-Pfad: Kontakt- und
Passagierrichtung werden als Achtelrichtung um 13 verschoben, `PoseDir` ebenso.
Mit Phobos an, aber ohne ausdrückliche Lande- oder Anlege-Richtung, gelten die
obigen Standards.

## Native Stellen

- `AircraftClass::Landing_Direction @ 0x0041B760` ist die originale Abfrage
  (Funkkontakt `0x0065AE30`/`0x0065AD40`, Passagiere, dann Rules `PoseDir +0x44`).
- Phobos `AircraftExt::GetLandingDir` (`src/Ext/Aircraft/Body.cpp:128-193`) speist
  den Flugaktualisierungs-Hook `FlyLocomotionClass_FlightUpdate_LandingDir @
  0x4CF31C`. Der Hook speichert `DirStruct(dir).Raw`; `DirStruct` macht aus einem
  Richtungsbyte `byte << 8`. Bei ausgeschaltetem
  `AircraftDockingDir.DefaultToPoseDir` und einer Nicht-Produktionsabfrage liefert
  er `PrimaryFacing.Current().GetDir()` des Gebäudes.
- Der globale Schlüssel wird in `src/Ext/Rules/Body.cpp:645` aus
  `[AudioVisual]` gelesen (`AircraftDockingDir_DefaultToPoseDir`, Standard
  `true`); der ART-Schlüssel eines BuildingType in
  `src/Ext/BuildingType/Body.cpp:759-779`.
- `BuildingClass::ExitObject` fragt dieselbe Ausrichtung zweimal: Der
  Unlimbo-Aufruf bei `0x443FC7` übergibt `isProduction=false`, sodass der
  `false`-Zweig die Gebäudeausrichtung liefern kann; `0x44402E` übergibt
  `isProduction=true` und schreibt `PoseDir.Production` in `SecondaryFacing`
  (und in `PrimaryFacing`, wenn `ExtendedAircraftMissions` an ist).
- `BuildingClass_GrandOpening` fragt sie bei `0x446F67`, mit dem Gebäude als
  Kontext ab `0x446F57`, für das erste `PadAircraft` eines Gebäudes mit
  `HoverPad=true`; dieser Aufruf ist ebenfalls eine Produktionsabfrage.
- Der originale Aufruf verschiebt den Achtelrichtungswert um 13; der
  Phobos-Wert ist bereits eine 16-Bit-Richtung und darf nicht erneut
  verschoben werden.

## Zuständigkeit in VERA20K

- `src/rules/ruleset/general.rs` — das globale
  `aircraft_docking_dir_default_to_pose_dir`, gelesen über `phobos_read`.
- `src/rules/art_data.rs`, `src/rules/object_type.rs`,
  `src/rules/object_type/reader.rs` — die nullbare ART-Überschreibung je
  BuildingType.
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir` (mit
  Slot-0-Rückfall) und die effektive Standardabfrage.
- `src/rules/ruleset/assets.rs` — projiziert die ART-Überschreibung auf den
  BuildingType.
- `src/sim/aircraft/landing_base.rs` — der originale und der Phobos-Zweig von
  `landing_direction`, `phobos_dock_direction`, die gemeinsame Gebäudeseite
  für Flugupdate, Produktionsausgang und Grand Opening, sowie
  `phobos_type_landing_dir` für den Flugzeugtyp-Schritt.
- `src/sim/production/production_queue.rs` — die Unlimbo-Richtung bei
  `0x443FC7` verwendet die Gebäudeausrichtung bei effektivem Standard `false`,
  dann `LandingDir` des Flugzeugs, dann das originale `PoseDir`; die
  Produktionsrichtung bei `0x44402E` verwendet die ausdrückliche
  Überschreibung, `LandingDir` oder `PoseDir.Production`.
- `src/sim/building_art.rs` — das Grand Opening eines HoverPad verwendet die
  ausdrückliche Gebäuderichtung, `LandingDir` des `PadAircraft`-Typs, dann
  `PoseDir.Production`; der `false`-Standard betrifft
  Nicht-Produktionsabfragen und ändert es nicht.
- `src/sim/world/fly_process.rs` — beide Aufrufer verwenden die zurückgegebene
  16-Bit-Richtung direkt.
- `src/rules/ruleset/config_hash.rs` — `phobos-landing-direction-v1` deckt das
  aufgelöste `LandingDir` und die Landeplatzrichtungen je Gebäude ab;
  `phobos-aircraft-docking-default-v1` deckt einen globalen `false`-Standard und
  eine davon abweichende BuildingType-ART-Überschreibung ab.
- `src/rules/phobos_switch.rs` — führt den globalen Schlüssel und die
  ART-Überschreibung als Phobos-Eingaben.

Regressionstests: `phobos_reads_landing_and_docking_directions`,
`nonpositive_docks_leave_no_docking_direction`,
`aircraft_docking_dir_alone_is_slot_zero`,
`building_slot_direction_overrides_the_aircraft_landing_dir`,
`a_spawned_aircraft_lands_facing_as_its_spawner_does`,
`a_returning_hornet_lands_facing_as_its_carrier_does_with_phobos`,
`aircraft_landing_dir_is_a_256_way_heading`,
`positive_landing_dir_applies_to_non_airport_bound_aircraft`,
`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`,
`phobos_dock_default_is_pose_dir_as_a_256_way_byte`,
`phobos_field_default_scales_pose_dir_by_32`,
`stock_landing_direction_keeps_the_eight_way_pose_shift`,
`phobos_reads_docking_default_to_pose_dir`,
`docking_default_false_uses_the_building_facing_before_landing_dir`,
`building_art_docking_default_can_override_the_global_value`,
`explicit_docking_dir_wins_over_default_false`,
`a_false_docking_default_uses_the_factory_facing_on_unlimbo_only`,
`simulation_config_hash_covers_phobos_landing_and_docking_directions`,
`an_airfield_puts_each_aircraft_it_builds_on_its_own_pad` und
`a_hover_pad_grand_opening_spawns_its_pad_aircraft`.

## Kompatibilitätshinweise

- `AircraftDockingDir.DefaultToPoseDir` wird nur bei aktivem Phobos gelesen. Eine
  reine ART-Überschreibung schaltet Phobos nicht selbst ein; wie bei anderen
  ART-only-Phobos-Schlüsseln braucht die Mod den globalen Schlüssel oder
  `[General] Phobos=yes`.
- Produktionsausgang und Grand Opening laufen vor dem HELLO-Link des neuen
  Flugzeugs und sehen daher den Slot-0-Rückfall; ein `AircraftDockingDirN` je
  Slot gilt, sobald das Flugzeug einen Landeplatz hat.
- Für einen gültigen Landeplatz ohne eigenes `AircraftDockingDirN` folgt VERA
  dem angeforderten Slot-0-Rückfall. Phobos `GetLandingDir` fällt in diesem
  Fall auf die Gebäude-/Flugzeugstandards zurück; der Rückfall ist beabsichtigt.
