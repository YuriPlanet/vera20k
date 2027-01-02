---
layout: default
title: "Optionale Phobos-Jumpjet-Steigflug- und OmniFire-Drehung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Jumpjet-Steigflug- und OmniFire-Drehung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im
Zweifel gilt das englische Original.*

Dieses Phobos-Feature ist in jedem Build enthalten, auch im Release-Build, und
spielt in einer Partie, deren Regeln einen seiner Schlüssel enthalten; ein
solcher Schlüssel schaltet Phobos für diese Partie ein
([der Schalter](phobos.md#the-phobos-switch)). Retail-Daten enthalten keinen,
eine Retail-Partie spielt daher wie das Original. Es lässt einen Jumpjet
mehrere Zellen vorausschauen, beim Steigen weiterfliegen, Gebäude als
Höhenhindernis ignorieren, beim Absturz nicht mehr rotieren (oder ein eigenes
Absturz-ROT nutzen), seine Voreinstellungen wieder aus `[JumpjetControls]`
nehmen, in der Air-Ebene bleiben und sich bei einer `OmniFire=yes`-Waffe zum
Ziel drehen.

```ini
[General]                          ; rulesmd.ini
JumpjetClimbPredictHeight=false    ; bis zu fünf Zellen vorausschauen
JumpjetClimbWithoutCutOut=false    ; horizontale Geschwindigkeit beim Steigen halten
JumpjetClimbIgnoreBuilding=false   ; Geländeboden statt Gebäudedach messen
OmniFire.TurnToTarget=false        ; OmniFire-Einheiten drehen beim Feuern den Rumpf
NoTurret.TrackTarget=false         ; auch REARM dreht einen turmlosen/OmniFire-Rumpf

[SOMETECHNO]                       ; TechnoType
JumpjetClimbIgnoreBuilding=        ; Boolean, Vorgabe aus [General]
JumpjetRotateOnCrash=true          ; beim Absturz rotieren
JumpjetAllowLayerDeviation=        ; Boolean, Vorgabe aus [JumpjetControls]
CrashROT=-1                        ; Absturz-Drehrate, -1 behält 0x2D00
NoTurret.TrackTarget=              ; Boolean, ein Fahrzeugtyp erbt [General]

[JumpjetControls]                  ; rulesmd.ini, nur mit Phobos
TurnRate=4                         ; Vorgabe für JumpjetTurnRate
Speed=14                           ; Vorgabe für JumpjetSpeed
Climb=5.0                          ; Vorgabe für JumpjetClimb
CruiseHeight=500                   ; Vorgabe für JumpjetHeight
Acceleration=2.0                   ; Vorgabe für JumpjetAccel
WobblesPerSecond=0.15              ; Vorgabe für JumpjetWobbles
WobbleDeviation=40                 ; Vorgabe für JumpjetDeviation
Crash=5.0                          ; Phobos-Ergänzung, Vorgabe für JumpjetCrash
NoWobbles=false                    ; Phobos-Ergänzung, Vorgabe für JumpjetNoWobbles
RotateOnCrash=true                 ; Phobos-Ergänzung, Vorgabe je Typ
AllowLayerDeviation=true           ; Phobos-Ergänzung, Vorgabe je Typ

[SOMEWEAPON]                       ; WeaponType
OmniFire.TurnToTarget=             ; Boolean, Vorgabe aus [General]
```

## Steigflug-Vorausschau

`JumpjetClimbPredictHeight=yes` ersetzt die ursprüngliche Ein-Zellen-Referenzhöhe
durch das Maximum über die nächsten fünf Zellen (1280 Leptons) entlang der
Locomotor-Ausrichtung. Jede Probe ist `GetFloorHeight` an genau diesem Punkt
plus der Belegungshöhe der Zelle: `Dimension2.Z` eines Gebäudes, sonst 85
Leptons für einen Techno plus `CellClass::BridgeHeight`, wenn die Zelle eine
Brücke trägt. Bei einem diagonalen Schritt misst ein kleiner erster Schritt
auch die Nachbarzelle, mit Phobos' `getSideHeight` (Zellenebene plus
derselben Belegungshöhe, Brücke eingeschlossen). `getSideHeight` liest nur das
`ignoreOccupy`-Flag aus Typ/[General] und nicht den `LocomotorSource`-Reset in
`GetFloorZ`; ein angehobener Jumpjet ignoriert die Belegung der Seitenzelle
daher weiterhin, während seine Vorwärtsproben sie nicht mehr ignorieren.

Die Vorausschau setzt ein `Skip`-Byte, wenn die aktuelle Höhe bereits
`JumpjetHeight=` über diesem Maximum liegt. `Skip` überspringt in diesem Frame
das ursprüngliche `0x0054D4FD..D52D`-Abschalten der horizontalen Geschwindigkeit.
Ein weiterhin zu hoher Pfad stoppt die horizontale Bewegung daher, sofern nicht
auch `JumpjetClimbWithoutCutOut=yes` gesetzt ist; dieser Schlüssel überspringt
das Abschalten direkt, sodass die Einheit beim Steigen weiterfliegt.

`JumpjetClimbIgnoreBuilding=yes` misst sowohl die vorausschauende als auch die
ursprüngliche Referenzhöhe an `CellClass::GetGroundHeight` statt am Gebäudedach.
Die Einheit fliegt dann durch die oberen Gebäudestockwerke statt darüber,
was wie ein Clipping aussehen kann.

## Erster Start

Mit aktivem Phobos übernimmt ein Jumpjet beim Betreten der Karte die Richtung
seines Rumpfs als Flugrichtung (`0x007ECDB8`) und hebt in dieser Richtung ab.
Im Original beginnt jede Flugrichtung im Osten; beim ersten Start dreht der
Rumpf dorthin. Sichtbar ist das bei fliegender Infanterie aus der Kaserne und bei
Jumpjets, die eine Karte in anderer Richtung platziert; eine Waffenfabrik
schickt ihre Einheiten immer nach Osten hinaus.

## Absturzrotation und Ebene

`JumpjetRotateOnCrash=yes` ist das ursprüngliche Verhalten: State 5 addiert
`0x2D00` pro Frame auf die animierte Ausrichtung. Mit aktivem Phobos und dem
Schlüssel `no` fällt der Absturz gerade nach unten, ohne unkontrollierte
Drehung. Der Schlüssel ist auch aus `[JumpjetControls]` als Vorgabe je Typ
lesbar.

`CrashROT=` überschreibt die Drehrate des Facing-Controllers für einen Typ.
`-1`, der Konstruktorwert, behält die ursprüngliche Rate und den Zielversatz
`0x2D00`; ein nichtnegativer Wert wird an `LocomotionFacing.SetROT` übergeben
(dort auf 127 begrenzt und das niedrige Byte um acht verschoben), während der
ursprüngliche Zielversatz `0x2D00` erhalten bleibt. `JumpjetRotateOnCrash=no`
gewinnt weiterhin und unterdrückt jede Drehung.

Mit aktivem Phobos misst ein Wrack seine Höhe vom Boden aus und fällt durch ein
Gebäude so schnell wie im Freien (`0x0054D326`). Das Wrack
des Originals steigt beim Fallen gegen das Gebäudedach an und sinkt langsam
hindurch. Ein abstürzender Jumpjet feuert außerdem nicht mehr (`0x007ECDF4`).
Beides gilt auch für ein intaktes Fahrzeug, das ein Magnetron fallen lässt.

`JumpjetAllowLayerDeviation=no` sperrt einen luftgestützten Jumpjet in die
Air-Anzeigeeebene. Das Original wechselt zwischen Air und Top, indem es die
aktuelle Höhe mit `JumpjetHeight=` vergleicht; Phobos übergibt stattdessen
`INT32_MAX` als Reisehöhe an `In_Which_Layer`. Ein gelandeter Jumpjet wird
weiterhin auf dem Boden gezeichnet.

## `[JumpjetControls]`

Phobos aktiviert den veralteten Abschnitt wieder und liest seine Werte als
Startblock des `TechnoTypeClass`-Jumpjets. Jeder obige Schlüssel je Typ erbt
dann, was der Abschnitt ungesetzt lässt; die Konstruktorwerte gelten nur, wenn
der Abschnitt fehlt. `Crash` und `NoWobbles` sind neue Labels, die das Original
dort nie las, und `RotateOnCrash` sowie `AllowLayerDeviation` speisen die beiden
Typ-Flags.

Mit aktivem Phobos schaukelt ein Jumpjet unter EMP oder ohne sein
Energiegebäude nicht mehr, wie mit `JumpjetNoWobbles=yes` (`0x0054D208`).

Der Abschnitt prägt die Typvorgaben nur, wenn der Phobos-Schalter der Partie
an ist. Bei ausgeschaltetem Schalter gelten gamemd-Konstruktorwerte; ein
geändertes `[JumpjetControls]` ändert nur den separat gelesenen
`CruiseHeight`-Anzeigeschwellwert des Originals.

Mit aktivem Phobos werden `Speed=` in diesem Abschnitt und `JumpjetSpeed=` am
Typ mit den Tempoboni der Einheit multipliziert (`0x0054D138`): Kisten, der
Typfaktor des Hauses, AttachEffect-Tempo und `VeteranSpeed=` bei einem
beförderten Typ mit `FASTER`. Im Original ignoriert ein Jumpjet sie alle. Ein
Fahrzeug, das ein Magnetron anhebt, fliegt mit einem Jumpjet-Antrieb und erhält
ebenfalls seine eigenen Boni.

## OmniFire

`OmniFire.TurnToTarget=yes` lässt eine stehende Einheit ohne Turm mit
`OmniFire=yes` in der gewählten Waffe den Rumpf zum Ziel drehen, wenn
`GetFireError` `OK` antwortet, oder `REARM`, wenn
`NoTurret.TrackTarget=yes` gilt. Der Waffenschlüssel gewinnt gegen `[General]`;
beide standardmäßig `no`. Der Typschlüssel `NoTurret.TrackTarget=` gewinnt gegen
`[General]`; sein Standardwert `no` hält den Rumpf einer nachladenden
OmniFire-Einheit still, während `OK` immer dreht. Bei einem Jumpjet wird die
Drehung in die Locomotor-Ausrichtung geschrieben, sodass die normale
Ausrichtungsaktualisierung den Rumpf mitnimmt; ein Nicht-Jumpjet-Rumpf wird
direkt geschrieben, und ein bereits passendes `GetRealFacing` bleibt
unangetastet. Eine Einheit mit `Turret=yes` erreicht diesen Hook nicht.

Wenn `GetFireError` `Facing` antwortet, schreibt B36s erster Zweig für eine
Einheit mit `Turret=yes` nur `SecondaryFacing`, auch während `Cruising`. Der
Jumpjet-Zweig ohne Turm dreht seinen Locomotor nur außerhalb von `Cruising`; im
Zustand `Ground` setzt er außerdem `PrimaryFacing`. Der normale Zweig ohne Turm
schreibt `PrimaryFacing` und `SecondaryFacing` nur stehend ohne Ziel. Ein
`Cruising`-Jumpjet ohne Turm bleibt unverändert.

Mit aktivem Phobos ruht der Turm eines Jumpjets ohne Ziel auf dem Rumpf, im Flug
wie beim Schweben (`0x00736BA3`). Das Original richtet ihn auf das Bewegungsziel,
das beim Schweben gesetzt bleibt; von der Zielzelle selbst aus zeigt das nach
Osten.

## Wo VERA20K es besitzt

- `src/rules/jumpjet_params.rs`: `JumpjetDefaults` und der Leser je Typ mit
  geerbten Vorgaben.
- `src/rules/ruleset/general.rs`: die `[General]`-Schalter und der
  `[JumpjetControls]`-Block.
- `src/rules/object_type.rs` und `src/rules/object_type/reader.rs`: die
  `TechnoType`-Flags (`CrashROT=`, `NoTurret.TrackTarget=`) und ihr Rückfall
  auf die globalen Werte, plus die Stock-/Phobos-Jumpjet-Blöcke.
- `src/rules/weapon_type.rs`: `OmniFire.TurnToTarget=`.
- `src/sim/movement/jumpjet_flight.rs`: die Fünf-Zellen-Vorausschau (Punkt-
  Boden plus Gebäude-/Techno-/Brücken-Belegungshöhe), `Skip`, das
  Abschalt-Gate, Absturzrotation und `CrashROT=`, sowie die ursprüngliche
  Referenzhöhe mit Gebäude-Ignorieren.
- `src/sim/movement/jumpjet_movement.rs` und `src/sim/movement/locomotor.rs`:
  die beim Link kopierten Typ-Flags und der Zielausrichtungs-Schreiber.
- `src/sim/world/jumpjet_cruise.rs`: die Zellhöhen der Welt und die beiden
  globalen Schalter.
- `src/sim/world/display_registry.rs`: die Air-Ebenen-Sperre.
- `src/sim/combat/parallel_fire.rs` und `src/sim/combat/world_fire.rs`: die
  `OmniFire`-Ausrichtung von der Phase-3-Entscheidung bis zum Feuern.
- `tools/spatial_oracle/jumpjet_climb.py`: native Bodenproben der ausgewählten
  diagonalen Eckzellen.

## Kompatibilitätshinweise

- Die Vorausschau tastet ganzzahlige Zellschritte mit Phobos' abschneidender
  Trigonometrie ab; die Eck-Nachbarzellenregel ist nachgebildet, und
  `tools/spatial_oracle/jumpjet_climb.json` führt die ursprüngliche
  Bodenabfrage für die ausgewählten Eckzellen aus, einschließlich Level- und
  Brückenfällen. Die vollständige Vorausschau bleibt ein Phobos-Extension-
  Rumpf, keine nachgespielte gamemd-Routine.
- `JumpjetClimbIgnoreBuilding=` ist eine Höhenregel, keine Kollision: Ein
  tieffliegender Jumpjet kann sichtbar durch ein Gebäude fliegen, wie Phobos
  dokumentiert.
- `JumpjetRotateOnCrash=` ist in Phobos als später eventuell anzupassen
  markiert; VERA folgt dem aktuellen `develop`-Verhalten.
- `JumpjetAllowLayerDeviation=` ändert nur die Anzeigeeebene; Objektsortierung
  und Zielregeln nutzen weiterhin die ursprünglichen Höhenvergleiche.
