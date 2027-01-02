---
layout: default
title: "Optionale Phobos-Generierungseinstellungen für Verstärkungsflugzeuge"
lang: de
---

# Optionale Phobos-Generierungseinstellungen für Verstärkungsflugzeuge

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Portierung lässt einen `AircraftType` ein Spähflugzeug, ein Fallschirmflugzeug oder ein Boris-Luftangriffsflugzeug in einem festen Abstand zum Ziel, auf einer vorgegebenen Höhe und mit Blick zum Ziel generieren; Verstärkungsflugzeuge wählen außerdem, von welcher Kartenseite sie einfliegen und zu welcher sie sich zurückziehen. Sie steckt in jedem Build und schaltet sich über die Schlüssel unten ein; `[General] Phobos=` und die Einstellung des Spielers bleiben die Hauptschalter, ein Spiel ohne die Schlüssel behält also die Retail-Randgenerierung und Nordausrichtung.

```ini
[General]
AircraftSpawnFromEdge=owner   ; owner|closest|random
AircraftRetreatToEdge=owner   ; owner|closest|random

[AircraftType]
SpawnFromEdge=                ; owner|closest|random, sonst global
RetreatToEdge=                ; owner|closest|random, sonst global
SpawnDistanceFromTarget=      ; double, Zellenabstand zum Ziel; negativ kehrt die Richtung um
SpawnHeight=                  ; Ganzzahl in Leptons, überschreibt FlightLevel
```

`owner` nutzt die `Edge=` des Hauses (sonst dessen Wegpunktkante), `closest` die dem Ziel nächste Seite und `random` eine der vier Seiten. `closest` streut die Zielzelle vor der Auswahl um `[-5, 5]` in X und Y, damit mehrere Flugzeuge auf dasselbe Ziel nicht überlappen; `random` zieht zuerst die Seite und führt dann den Retail-Kantenscan aus. Beide globalen Schlüssel sind standardmäßig `owner` und werden als `Valueable<EdgeType>` gelesen: Nur `owner|closest|random` werden akzeptiert, jeder andere Text — auch `none`, `<none>` und `<default>` — behält den Wert der vorherigen Regelschicht bei, statt ihn zurückzusetzen. Die Typschlüssel sind nullable, `none` oder `<default>` löscht die Überschreibung und fällt auf den globalen Wert zurück.

`SpawnDistanceFromTarget` wird vom `PickEdgeCell`-Ergebnis durch das Ziel gemessen: ein positiver Wert liegt zwischen Ziel und gewählter Kante, ein negativer auf der anderen Seite des Ziels. Ohne den Schlüssel erscheint das Flugzeug weiterhin in der gewählten Randzelle. `SpawnHeight` ersetzt nach dem Unlimbo die `FlightLevel` des Typs; ohne den Schlüssel bleibt die wirksame Flughöhe erhalten. Beide Schlüssel sind nullable und nur für Flugzeugtypen; ein einzelner Schlüssel schaltet Phobos ein.

Phobos implementiert dies in `AircraftExt::PlaceReinforcementAircraft` (`src/Ext/Aircraft/Body.cpp`): Es ersetzt die Randkoordinate durch `GeneralUtils::CalculateCoordsFromDistance`, richtet die Unlimbo-Richtung zum Ziel aus, ruft `SetHeight` auf und setzt anschließend `PrimaryFacing` zum Ziel; `AircraftExt::PickEdgeCellForPlane` wendet den Kantenmodus vor der Platzierung an. Seine House-Hooks rufen dies aus den Spähflugzeug- (`0x65EB8D`), Luftangriffs- (`0x65E997`) und Fallschirm- (`0x65E73A`) Platzierungspfaden auf, mit Kantenauswahl bei `0x65EB17`, `0x65E881` und `0x65E6DB`; Mission_Retreats `0x415A7A` nutzt `RetreatToEdge`. Der Ares-Fallschirm-Hook in `src/Misc/Hooks.Ares.cpp` nutzt denselben Helfer.

## Wo VERA20K es besitzt

- `rules/object_type.rs` — die vier nullable Aircraft-Felder.
- `rules/object_type/reader.rs` — `read_phobos_nullable_leptons` für den Abstand, `read_phobos_nullable_int` für die Höhe und `read_phobos_nullable_with` plus `AircraftEdgeMode::parse` für die Kanten.
- `rules/ruleset/general.rs` — `AircraftSpawnFromEdge` und `AircraftRetreatToEdge`, standardmäßig `Owner`.
- `rules/ruleset/lookup.rs` — `aircraft_edge_mode` führt Typüberschreibung und Globalwert zusammen.
- `sim/world/edge_cell.rs` — `find_aircraft_edge_cell`: `Owner` ist der Retail-Scan, `Closest` streut die Referenz und wählt die nächste Seite, `Random` zieht zuerst einen Seitenindex.
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn` löst das Ziel auf, berechnet die Abstandskoordinate über die Retail-Sinus-/Kosinustabelle und liefert die Unlimbo-Richtung und die danach gewünschte Richtung.
- `sim/aircraft/retreat_mission.rs` — Mission_Retreat nutzt `RetreatToEdge` mit der aktuellen Zelle des Flugzeugs als Referenz.
- `sim/superweapon/paradrop.rs` und `sim/world/airstrike_aircraft.rs` — die gemeinsamen Aufrufer für Spähflugzeuge, Fallschirme und Luftangriffe.
- `rules/ruleset/config_hash.rs` — `phobos-reinforcement-aircraft-edge-v1` hasht die neuen Kantenschlüssel; `phobos-reinforcement-aircraft-spawn-v1` behält seine alte Form.

## Kompatibilitätshinweise

- Der Abstand nutzt die Retail-Sinus-/Kosinustabelle und x87-Trunkierung, nicht Phobos' C++-`Math::cos`/`Math::sin`; wo die beiden Rundungspfade nicht übereinstimmen, kann eine Koordinate um ein Lepton abweichen.
- Höhe und Zielausrichtung werden nach einem erfolgreichen Unlimbo angewandt. Ein abgelehntes Ares-Flugzeug bleibt im Limbo, wie im Retail-Pfad.
- `RetreatToEdge` übernimmt nur die Kantenauswahl in Mission_Retreat. Der eigene Overfly des Spähflugzeugs fliegt weiterhin zur Gegenseite seiner Haus-Wegpunktkante, weil Phobos auch diesen Pfad nicht anhängt.
- `closest` ohne Referenzzelle fällt auf `owner` zurück und verbraucht keine Streuungsziehungen.
