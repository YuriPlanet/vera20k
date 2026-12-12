---
layout: default
title: "Optionale Phobos-Generierungseinstellungen für Verstärkungsflugzeuge"
lang: de
---

# Optionale Phobos-Generierungseinstellungen für Verstärkungsflugzeuge

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Portierung lässt einen `AircraftType` ein Spähflugzeug, ein Fallschirmflugzeug oder ein Boris-Luftangriffsflugzeug in einem festen Abstand zum Ziel, auf einer vorgegebenen Höhe und mit Blick zum Ziel generieren. Sie steckt in jedem Build und schaltet sich über die Schlüssel unten ein; `[General] Phobos=` und die Einstellung des Spielers bleiben die Hauptschalter, ein Spiel ohne die Schlüssel behält also die Retail-Randgenerierung und Nordausrichtung.

```ini
[AircraftType]
SpawnDistanceFromTarget=   ; double, Zellenabstand zum Ziel; negativ kehrt die Richtung um
SpawnHeight=               ; Ganzzahl in Leptons, überschreibt FlightLevel
```

`SpawnDistanceFromTarget` wird vom `PickEdgeCell`-Ergebnis durch das Ziel gemessen: ein positiver Wert liegt zwischen Ziel und gewählter Kante, ein negativer auf der anderen Seite des Ziels. Ohne den Schlüssel erscheint das Flugzeug weiterhin in der gewählten Randzelle. `SpawnHeight` ersetzt nach dem Unlimbo die `FlightLevel` des Typs; ohne den Schlüssel bleibt die wirksame Flughöhe erhalten. Beide Schlüssel sind nullable und nur für Flugzeugtypen; ein einzelner Schlüssel schaltet Phobos ein.

Phobos implementiert dies in `AircraftExt::PlaceReinforcementAircraft` (`src/Ext/Aircraft/Body.cpp`): Es ersetzt die Randkoordinate durch `GeneralUtils::CalculateCoordsFromDistance`, richtet die Unlimbo-Richtung zum Ziel aus, ruft `SetHeight` auf und setzt anschließend `PrimaryFacing` zum Ziel. Seine House-Hooks rufen dies aus den Spähflugzeug- (`0x65EB8D`), Luftangriffs- (`0x65E997`) und Fallschirm- (`0x65E73A`) Platzierungspfaden auf; der Ares-Fallschirm-Hook in `src/Misc/Hooks.Ares.cpp` nutzt denselben Helfer.

## Wo VERA20K es besitzt

- `rules/object_type.rs` — die beiden nullable Felder, nur für `AircraftTypes` gelesen.
- `rules/object_type/reader.rs` — `read_phobos_nullable_leptons` für den Abstand und `read_phobos_nullable_int` für die Höhe.
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn` löst das Ziel auf, berechnet die Abstandskoordinate über die Retail-Sinus-/Kosinustabelle und liefert die Unlimbo-Richtung und die danach gewünschte Richtung.
- `sim/superweapon/paradrop.rs` und `sim/world/airstrike_aircraft.rs` — die gemeinsamen Aufrufer für Spähflugzeuge, Fallschirme und Luftangriffe.
- `rules/ruleset/config_hash.rs` — `phobos-reinforcement-aircraft-spawn-v1` hasht vorgegebene Werte in einem Phobos-Spiel.

## Restpunkte

- Der Abstand nutzt die Retail-Sinus-/Kosinustabelle und x87-Trunkierung, nicht Phobos' C++-`Math::cos`/`Math::sin`; wo die beiden Rundungspfade nicht übereinstimmen, kann eine Koordinate um ein Lepton abweichen.
- Höhe und Zielausrichtung werden nach einem erfolgreichen Unlimbo angewandt. Ein abgelehntes Ares-Flugzeug bleibt im Limbo, wie im Retail-Pfad.
- Kein Schlüssel ändert die gewählte Kante selbst; die bestehenden Kantenziehungen und die Ares-Ausrichtung vom Rand weg für ein zielloses Flugzeug bleiben erhalten.
