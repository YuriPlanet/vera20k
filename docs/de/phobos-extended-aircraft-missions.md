---
layout: default
title: "Erweiterte Flugzeugmissionen"
lang: de
---

# Erweiterte Flugzeugmissionen

Die `ExtendedAircraftMissions`-Familie von Phobos erlaubt Flugzeugen mit
`AirportBound=yes` Wegpunktmissionen, Wasserziele und Missionen, die nach dem
Verschwinden ihres Ziels weiterfliegen. Jeder Build liest diese Schlüssel; bei
`[General] ExtendedAircraftMissions=no` (Standard) läuft der unveränderte
Vanilla-Rumpf der Flugzeugmissionen.

```ini
[General]                                      ; rulesmd.ini
ExtendedAircraftMissions=                      ; boolean, Standard false
ExtendedAircraftMissions.UnlandDamage=         ; integer, Standard -1

[AIRCRAFTTYPE]                                 ; ein [AircraftTypes]-Eintrag
ExtendedAircraftMissions=                      ; boolean, erbt von General
ExtendedAircraftMissions.SmoothMoving=         ; boolean, erbt den effektiven Typwert
ExtendedAircraftMissions.EarlyDescend=         ; boolean, erbt den effektiven Typwert
ExtendedAircraftMissions.RearApproach=         ; boolean, erbt den effektiven Typwert
ExtendedAircraftMissions.FastScramble=         ; boolean, erbt den effektiven Typwert
ExtendedAircraftMissions.UnlandDamage=         ; integer, erbt von General
```

`UnlandDamage` ist der Schaden, den ein fliegendes `AirportBound=yes`-Flugzeug
alle vier Frames ohne freien Landeplatz erleidet. `-1` lässt es sofort
abstürzen (nur mit erweiterten Missionen sinnvoll), `0` schaltet den Schaden
ab, während das Flugzeug weiter kreist.

## Missionsverhalten

- **Wegpunkte und Wasserziele.** Der Planer akzeptiert Wegpunkte, und die
  Landezonenprüfung verwendet `SpeedType=`/`MovementZone=` des Flugzeugs statt
  `Track`/`Normal`, sodass ein Winged-Flugzeug ein Wasserziel behalten kann.
- **Guard / Area Guard.** `[G]` und `[Ctrl]+[Alt]` suchen um die aktuelle
  Position und kehren sofort zurück, wenn das Ziel zerstört ist oder die
  Munition ausgeht. Guard legt das Ziel in `ArchiveTarget`; Area Guard kreist
  seitlich um dieses Archiv, erwirbt dort mit der Area-Maske ein neues Ziel und
  verwirft das Archiv beim Angriff.
- **Attack Move.** `[Ctrl]+[Shift]` fliegt zum Ziel und sucht unterwegs nach
  Zielen. Leere Munition oder das Erreichen des Ziels beendet den Flug; wird
  ein automatisch erworbenes Ziel zerstört und ist noch Munition übrig, fliegt
  das Flugzeug weiter zum Ziel.
- **Geschlossene Wegpunktschleifen.** Das Flugzeug patrouilliert die Knoten
  und sucht innerhalb seines `GuardRange`; bei leerer Munition kehrt es
  zurück, lädt nach und setzt die Schleife fort.
- **Fast Scramble.** Stirbt ein `Helipad=yes`-Gebäude, erhält ein dort
  geparktes Flugzeug mit effektivem `FastScramble` `RUN_AWAY` statt des
  Vanilla-`Strength*10`-C4-Schadens.
- **Kein Absturz beim Idle.** Bei nicht-negativem effektivem `UnlandDamage`
  kreist ein Flugzeug, das ohne Landeplatz idle würde, unter Area Guard über
  einer freundlichen Flugfeldzelle, statt abzustürzen.
- **SmoothMoving.** Innerhalb von `max(SlowdownDistance/2, Wendekreis)` wird
  der nächste Planungsknoten versucht; ohne Knoten und ohne wartenden Area
  Guard geht das Flugzeug in Idle, statt über den Punkt hinauszufliegen.
- **EarlyDescend / RearApproach.** Ein landendes Flugzeug darf innerhalb der
  `SlowdownDistance` sinken (EarlyDescend) und aus der Gegenrichtung von
  `LandingDir` anfliegen (RearApproach); RearApproach richtet sich vor dem
  Sinkflug auf die Landrichtung aus.

## Native Stellen

| Verhalten | Hook |
| --- | --- |
| Wegpunkt-Zulassung, `NoAircraft`-Umgehung | `AircraftClass::CanUseWaypoint`, `0x41CB50` |
| Wasserlandezone | `FootClass_IsLandZoneClear_ReplaceHardcode`, `0x4DDD66` |
| SmoothMoving | `0x4168C7`, `0x416A0A` |
| Guard -> Area Guard | `0x41A5C7` |
| Area-Guard-Kreisen / Nachladen | `0x41A96C`, `0x41A982` |
| Attack-Ziel verschwunden | `0x418CD1` |
| Spezielle Landung | `0x4CF190` |
| Schaden ohne Landeplatz, kein Absturz | `0x414DA8`, `0x4179F7`, `0x417B82` |
| FastScramble | `0x4425B6`, Sprung `0x44259D` |

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs` — globaler Schalter und `UnlandDamage`.
- `rules/object_type.rs`, `rules/object_type/reader.rs`,
  `rules/object_type/queries.rs` — sechs nullable Typfelder, Leser und geerbte
  Zugriffe.
- `sim/world/planning.rs` — Wegpunkt-Zulassung, Schleifenstopp bei leerer
  Munition, `Simulation::try_next_planning_node`.
- `sim/world/fly_landing.rs` — eigener SpeedType / eigene MovementZone.
- `sim/world/aircraft_move.rs`, `sim/aircraft/move_mission.rs` — SmoothMoving.
- `sim/aircraft/guard_mission.rs`,
  `sim/world/techno_ai/aircraft_guard.rs` — Guard / Area Guard und seitliches
  Kreisen.
- `sim/aircraft/attack_mission.rs`, `sim/combat/aircraft_release.rs` — Attack
  nach Zielverlust.
- `sim/world/fly_process.rs` — EarlyDescend / RearApproach.
- `sim/world/techno_ai/aircraft_guard.rs`, `sim/aircraft/idle_entry.rs` —
  UnlandDamage, Landekurs-Ausstieg und absturzfreies Idle.
- `sim/world/lifecycle/detach.rs` — FastScramble beim Tod des Flugfelds.
- `sim/docking/airfield_reload.rs` — Fortsetzung der Schleife nach dem Nachladen.

## Restpunkte

- `TargetingTimer` und `IsLocked` sind nicht modelliert; die Area-Guard-
  Zielsuche läuft bei jedem Update, und das Kreisziel wird ohne Lock-Flag neu
  berechnet.
- `DockNowHeadingTo` wird als erster Funkkontakt zum Landeplatz gelesen; der
  native Gebäudezeiger wird nicht separat gespeichert.
- RearApproach ändert die Anflugrichtung, nicht den zusätzlichen
  Zielversatz von Phobos für die letzte Kurve; der Versatz betrifft nur den
  sichtbaren Wendekreis.
- `TryNearestDockBuilding` läuft bei erweiterten Missionen nicht jeden Frame;
  die Landeplatzsuche bleibt bei der `Enter`-Mission und dem Vanilla-Pfad alle
  vier Frames.
- Die MouseOver-Ersetzung des Guard-Ziels und `GreatestThreat` sind nicht
  portiert.
- Das seitliche Kreisen nutzt `f64` und das direkte Fly-`Move_To`, keine
  x87-exakte Kopie; der Versatz liegt innerhalb der Bewegungsauflösung eines
  Frames.
