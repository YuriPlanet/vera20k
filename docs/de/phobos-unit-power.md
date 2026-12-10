---
layout: default
title: "Optionale Phobos-Einheitenstromversorgung"
lang: de
---

# Phobos-Einheitenstromversorgung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Standardmäßig erzeugen oder verbrauchen nur Gebäude Strom, über ihr eigenes `[BuildingType] Power=`. Mit `[General] UnitPowerDrain=yes` tragen auch Infanterie, Fahrzeuge und Flugzeuge ihr `[TechnoType] Power=` zum Strom ihres Besitzers bei, solange sie auf der Karte sind, wie bei Phobos' `HouseExt::UpdateUnitPower`. Der Schlüssel ist in jedem Build enthalten: Ein Spiel, dessen Regeln, Modus oder Karte ihn enthält, schaltet Phobos für dieses Spiel ein ([der Phobos-Schalter](phobos.md#the-phobos-switch)). Ohne den Schlüssel oder mit `no` ändert das `Power=` einer Einheit nichts und die ursprünglichen Stromsummen bleiben.

```ini
[General]
UnitPowerDrain=false ; Boolean, Standard false

[TechnoType]
Power=0              ; Ganzzahl, Standard 0; positiv erzeugt, negativ verbraucht
```

Jeder anwesende Typ trägt `Power × Anzahl` bei, wobei die Anzahl aus dem ursprünglichen On-Map-Zähler pro Typ stammt: Fahrzeuge `+0x5564`, Infanterie `+0x5578`, Flugzeuge `+0x558C`, gelesen über `HouseClass::CountOwnedAndPresent` (`0x0049FAE0`). Eine Einheit im Limbo hat diese Zähler verlassen und trägt nichts mehr bei; beim erneuten Laden kommt sie zurück. Positive Summen sind Erzeugung, negative Summen Verbrauch, sodass ein Typ einen anderen ausgleichen kann. Die Einheitenwerte werden addiert, nachdem die native Gebäudeerzeugung nach Gesundheit skaliert und bei einem Blackout oder einer erschöpften Quelle genullt wurde, und vor der Niedrigstromprüfung und der KI-Reserveberechnung; ein Blackout löscht daher nicht die eigene Erzeugung einer Einheit, und ihr Verbrauch zählt für Niedrigstrom.

Gebäude behalten ihren bisherigen Pfad und werden nicht doppelt gezählt. Die Erweiterung nutzt das native `Power=`-Feld, das Gebäude bereits lesen; ein zusätzlicher `[BuildingType]`-Schlüssel ist nicht beteiligt.

Quelle: `HouseExt::UpdateUnitPower` in `src/Ext/House/Power.cpp`; der Hook `HouseClass_UpdatePower_AfterBuildings` bei `0x00508D8D` in `src/Ext/House/Hooks.cpp` läuft nach der nativen Gebäudezählung. Bei aktivem `UnitPowerDrain` markiert Phobos das Haus über seine `RegisterGain`/`RegisterLoss`-Tracking-Hooks (`0x00502A80`, `0x005025F0`) für eine neue Zählung; VERA invalidiert den Stromzustand desselben Hauses stattdessen bei Unlimbo, Limbo und Besitzerwechsel einer gezählten Einheit.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs` — Lesen und Standard von `[General] UnitPowerDrain`.
- `rules/ruleset/config_hash.rs` — sein Konfigurationshash im Phobos-Block.
- `rules/object_type.rs` — der gemeinsame vorzeichenbehaftete `Power=`-Wert für Einheiten.
- `sim/house_tracking.rs` — `HouseTracking::active_type_counts`, die maßgeblichen On-Map-Zähler pro Typ.
- `sim/power_system.rs` — `unit_power_totals_for_house` und die Addition nach der Gebäudesumme.
- `sim/world/sim_house_ownership.rs` — Strominvalidierung beim Hinzufügen, Entfernen und Besitzerwechsel einer gezählten Einheit, auch bei einem Wechsel im Limbo.

## Abweichungen

- Phobos kombiniert Gebäude- und Einheitenbeiträge in `i64` und begrenzt anschließend jede Endsumme auf `i32`. VERA begrenzt jede Einheitenzwischensumme auf `i32` und addiert sie dann zu den bereits 32-Bit-Gebäudesummen. Nur eine abnormale Summe außerhalb des `i32`-Bereichs erreicht diesen Unterschied.
- VERAs gemeinsamer Techno-Typ-Leser liest `Power=` für jede Kategorie; nur anwesende Infanterie-, Fahrzeug- und Flugzeugzähler verwenden ihn hier. Bei einer Nicht-Gebäude-Kategorie außerhalb dieser drei wird er gespeichert, hat aber keine Stromwirkung; Gebäude behalten ihren nativen Pfad.
- Phobos' `PowerPlantEnhancer.AffectTypes`-Korrekturen und `AI.Power` sind nicht portiert; die Summen verwenden nur das Basis-`Power` jedes Typs.
