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

`LandingDir` und `AircraftDockingDirN` legen fest, in welche Richtung ein
Flugzeug beim Landen schaut. Sie wirken auf die Landeabfrage der
Flugaktualisierung; ohne Phobos bleibt das originale
`AircraftClass::Landing_Direction` unverändert.

```ini
[AudioVisual]
PoseDir=0                          ; Ersatzrichtung, 0-255

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                      ; 0-255, Standard PoseDir

[BuildingTypes]
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32              ; entspricht AircraftDockingDir0
AircraftDockingDir0=32             ; Richtung von Landeplatz 0
AircraftDockingDir1=96             ; Richtung von Landeplatz 1
```

## Verhalten

Die Landeplatzrichtung des Gebäudes hat Vorrang vor `LandingDir` des
Flugzeugs. VERA findet den Platz über den Funkkontakt in Slot 0 des Flugzeugs
und den Kontaktslot des Gebäudes für dieses Flugzeug; ein fehlender oder
unbekannter Slot liest die Richtung von Slot 0.

`AircraftDockingDir` ist dieselbe Einstellung wie `AircraftDockingDir0`. Ein
späterer Platz ohne eigenes `AircraftDockingDirN` fällt ebenfalls auf Slot 0
zurück. Die Landeplatzschlüssel werden nur bei `NumberOfDocks > 0` gelesen; Plätze
ab dieser Anzahl werden ignoriert.

`LandingDir` ist ein Richtungsbyte von 0 bis 255. Bei einem Flugzeug mit
`AirportBound=false` bedeutet ein negativer Wert „mit der aktuellen Richtung
landen“; andere Werte verwenden ihr niederes Byte. Eine Gebäude-Landeplatzrichtung
hat auch dann Vorrang, wenn `LandingDir` negativ ist.

Ist Phobos aktiv und keine der beiden Angaben gesetzt, verwendet eine
Lande- oder Linklandung `PoseDir=` als 256-Wege-Byte. Eine Feldlandung
(ohne Landeplatz oder Link) verwendet Phobos `PoseDir.Field`, dessen Standard
32 × `[AudioVisual] PoseDir=` ist; damit bleibt die originale
Achtelrichtung für Feldlandungen erhalten. Ohne Phobos bleibt der originale
Pfad unverändert: Kontakt- und Passagierrichtung werden als Achtelrichtung um
13 verschoben, `PoseDir` ebenso.

## Native Stellen

- `AircraftClass::Landing_Direction @ 0x0041B760` ist die originale Abfrage
  (Funkkontakt `0x0065AE30`/`0x0065AD40`, Passagiere, dann Rules `PoseDir +0x44`).
- Phobos `AircraftExt::GetLandingDir` speist den Flugaktualisierungs-Hook
  `FlyLocomotionClass_FlightUpdate_LandingDir @ 0x4CF31C`. Der Hook speichert
  `DirStruct(dir).Raw`; `DirStruct` macht aus einem Richtungsbyte `byte << 8`.
- Der originale Aufruf verschiebt den Achtelrichtungswert um 13; der
  Phobos-Wert ist bereits eine 16-Bit-Richtung und darf nicht erneut
  verschoben werden.

## Zuständigkeit in VERA20K

- `src/rules/object_type.rs`, `src/rules/object_type/reader.rs` — das nullable
  `LandingDir` und der Vektor der Landeplatzrichtungen, gelesen über die
  globale `phobos_read`-Sonde, sodass ein Schlüssel allein Phobos aktivieren kann.
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir` mit
  Slot-0-Rückfall.
- `src/sim/aircraft/landing_base.rs` — der originale und der Phobos-Zweig von
  `landing_direction`.
- `src/sim/world/fly_process.rs` — beide Aufrufer verwenden die zurückgegebene
  16-Bit-Richtung direkt.

Regressionstests: `phobos_reads_landing_and_docking_directions`,
`nonpositive_docks_leave_no_docking_direction`,
`aircraft_docking_dir_alone_is_slot_zero`,
`building_slot_direction_overrides_the_aircraft_landing_dir`,
`aircraft_landing_dir_is_a_256_way_heading`,
`positive_landing_dir_applies_to_non_airport_bound_aircraft`,
`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`,
`phobos_dock_default_is_pose_dir_as_a_256_way_byte`,
`phobos_field_default_scales_pose_dir_by_32` und
`stock_landing_direction_keeps_the_eight_way_pose_shift`.

## Restpunkte

- Die Hooks für Produktionsausgang und GrandOpening (`0x446F57`, `0x443FC7`,
  `0x44402E`) sind nicht portiert; diese Änderung betrifft die Landung von
  Flugzeugen, nicht die Ausrichtung einer Einheit beim Verlassen der Fabrik.
- `AircraftDockingDir.DefaultToPoseDir` und der separate Produktionsstandard
  `PoseDir` neuerer Phobos-Builds sind nicht portiert. `PoseDir.Field` selbst
  wird nicht gelesen; für Feldlandungen gilt sein Standardwert 32 × `PoseDir`.
- Der Spawner-Owner-Zweig von `AircraftExt::GetLandingDir` ist nicht portiert.
- Für einen gültigen Landeplatz ohne eigenes `AircraftDockingDirN` folgt VERA
  dem angeforderten Slot-0-Rückfall. Phobos `GetLandingDir` fällt in diesem
  Fall auf die Gebäude-/Flugzeugstandards zurück; der Rückfall ist beabsichtigt.
