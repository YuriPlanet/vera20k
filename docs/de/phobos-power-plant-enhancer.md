---
layout: default
title: "Optionale Phobos-Kraftwerksverstärker"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Kraftwerksverstärker

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Phobos-Merkmal steckt in jedem Build, auch im Release-Build, und spielt in einem Spiel, dessen Regeln einen seiner Schlüssel enthalten; ein solcher Schlüssel schaltet Phobos für dieses Spiel ein ([der Schalter](phobos.md#der-phobos-schalter)). Retail-Daten enthalten keinen, ein Retail-Spiel läuft also wie das Original. Gebäude können damit die Leistung naher Kraftwerke erhöhen, den Schadensverlust einer Anlage skalieren und beim Platzieren einer Anlage die Reichweite der Verstärker anzeigen.

```ini
[SOMEBUILDING]                     ; rulesmd.ini BuildingType
PowerPlantEnhancer.PowerPlants=    ; BuildingTypes this building enhances
PowerPlantEnhancer.Range=0         ; cells, 0 for any distance
PowerPlantEnhancer.Amount=0        ; added to each enhanced plant
PowerPlantEnhancer.Factor=1.0      ; multiplies each enhanced plant
PowerPlantEnhancer.MaxCount=-1     ; enhancers of this type per plant, <= 0 unlimited
PowerPlant.DamageFactor=1.0        ; 0 ignores damage, 1 is the stock loss

[AudioVisual]                      ; rulesmd.ini
ShowPowerPlantEnhancerRange=true

[Phobos]                           ; RA2MD.INI
ShowPowerPlantEnhancerRange=false
```

Ein Gebäude ist ein Enhancer, wenn seine Liste nicht leer ist und `Amount` nicht 0 oder `Factor` nicht 1 ist. Der `BuildingClass_GetPowerOutput_Enhancer`-Hook von Phobos (`0x44E826`) ersetzt die Retail-ausgabesumme:

- eine Anlage ohne Strom (`HasPower`) oder unter EMP gibt 0 aus;
- Jeder der Verstärker des Besitzers, der aktiv und mit Strom versorgt ist, benennt den Typ der Anlage (oder eines installierten Upgrades), liegt innerhalb von `Range` der Anlage um `ObjectClass::Distance_To` (`0x5F6440`, planar, abzüglich des Fundaments der Anlage) und liegt unter `MaxCount` seines Typs, multipliziert `Factor` und fügt `Amount` (`BuildingTypeExt::GetEnhancedPower`) hinzu;
- Die faktorisierte Ausgabe wird gerundet, nach Gesundheit bis `DamageFactor` skaliert und die Beträge werden nach der Gesundheitsskalierung addiert.

`PowerPlant.DamageFactor` wird nur aus `[BuildingType]` gelesen; ein gleichnamiger Schlüssel an einem Unit- oder Aircraft-Typ wird ignoriert und aktiviert Phobos nicht. Bei halber Gesundheit gibt eine Anlage mit 300 Ausgangsleistung und Faktor 0,5 225 aus: Die verlorenen 150 Leistung werden vor dem Abzug mit 0,5 skaliert. Faktor 0,0 behält die vollen 300.

Während ein Gebäude platziert wird, zeichnet jeder aktive Verstärker des aktuellen Spielers, der den Platzierungstyp nennt und über eine Reichweite verfügt, seinen Reichweitenring, wenn beide Schalter eingeschaltet sind und sich der Verstärker innerhalb von 1,5 Reichweiten vom Fundamentzentrum befindet (`TacticalClass_DrawRadialIndicator_Building_Extras`, `0x6DBEA3`).

## Wo VERA20K es besitzt

- `rules/object_type.rs`: die Schlüssel pro Typ, gelesen mit den Lesegeräten von Phobos (`Valueable<Leptons>` bis `ReadDouble`, `Nullable<float>` für `Factor`, deren `<default>` und `none` es auf 0 zurücksetzen).
- `rules/phobos_power_plant_enhancer.rs`: der `[AudioVisual]` Schalter.
- `sim/power_system.rs`: `enhanced_power` und `scaled_power_plant_output` in der Machtbeurteilung des Hauses; `util/native_x87.rs`s `object_planar_distance` ist die gemeinsame `0x5F6440`-Arithmetik.
- `app/presentation/radial_indicators.rs`: die Platzierungsringe; `app/persistence/phobos_settings.rs` liest den Client-Switch.

## Reste

- Verstärker gelten in der Baureihenfolge des Hauses, nicht in der Listenreihenfolge von Phobos (Unlimbo- und Eroberungsreihenfolge). Nur das Float-Produkt der Faktoren verschiedener Verstärkertypen kann unterschiedlich runden.
- Phobos's `BuildingClass_GetRadialIndicatorRange_Extras` (`0x45670D`), das einem ausgewählten Verstärker seinen eigenen Reichweitenring verleiht, ist nicht portiert.
- `[AudioVisual] ShowPowerPlantEnhancerRange=` wird aus den Regeln jedes Szenarios gelesen. Phobos liest es mit den anderen `RulesExt` Skalaren (`LoadBeforeTypeData`, `0x679A15`), die ein Szenario überleben, also einen Wert, den dort nur ein früherer Kartensatz trägt.
- Der Platzierungsring wird auf der `GetCoords` Höhe des Enhancers gezeichnet und nicht auf der Zellenbodenhöhe (`0x578080`); die beiden einigen sich auf ein Gebäude, das auf einem flachen Fundament steht.
- Mit `PowerPlant.DamageFactor=1` behält VERA20K das Standard-x87-Produkt aus Leistung und Gesundheit bei, das zerhackt. Phobos ist mit `/arch:SSE2` aufgebaut, daher wird sein Produkt auf den nächsten Wert gerundet: Bei einigen Gesundheitswerten verleiht eine beschädigte Pflanze einem weniger Kraft als bei Phobos. Ausgaben von 2^24 und mehr, die Phobos über ein Binär32-Produkt weiterleitet, werden ebenfalls nicht modelliert.
