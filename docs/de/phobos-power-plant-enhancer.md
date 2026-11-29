---
layout: default
title: "Optionale Phobos-Kraftwerksverstärker"
lang: de
---

# Optionale Phobos-Kraftwerksverstärker <a id="optional-phobos-power-plant-enhancers"></a>

[English](../phobos-power-plant-enhancer.md) · [简体中文](../zh-CN/phobos-power-plant-enhancer.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, damit Gebäude die Leistung von Kraftwerken in der Nähe erhöhen, den Schadensverlust einer Anlage skalieren und beim Platzieren einer Anlage die Reichweite der Verstärker anzeigen können.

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

Ein Gebäude ist ein Enhancer, wenn seine Liste nicht leer ist und `Amount` nicht 0 oder `Factor` nicht 1 ist. Der `BuildingClass_GetPowerOutput_Enhancer`-Hook von Phobos (`0x44E826`) ersetzt die Bestandsausgabesumme:

- eine Anlage ohne Strom (`HasPower`) oder unter EMP gibt 0 aus;
- Jeder der Verstärker des Eigentümers, der aktiv und mit Strom versorgt ist, benennt den Typ der Anlage (oder eines installierten Upgrades), befindet sich innerhalb von `Range` der Anlage um `ObjectClass::Distance_To` (`0x5F6440`, planar, abzüglich des Fundaments der Anlage) und liegt unter `MaxCount` seines Typs, multipliziert `Factor` und addiert `Amount` (`BuildingTypeExt::GetEnhancedPower`);
- Die faktorisierte Ausgabe wird gerundet, nach Gesundheit bis `DamageFactor` skaliert und die Beträge werden nach der Gesundheitsskalierung addiert.

Während ein Gebäude platziert wird, zeichnet jeder der aktiven Verstärker des aktuellen Spielers, der den Platzierungstyp nennt und über eine Reichweite verfügt, seinen Reichweitenring, wenn beide Schalter eingeschaltet sind und sich der Verstärker innerhalb von 1,5 Reichweiten vom Fundamentzentrum befindet (`TacticalClass_DrawRadialIndicator_Building_Extras`, `0x6DBEA3`).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs`: die Schlüssel pro Typ, gelesen mit den Lesegeräten von Phobos (`Valueable<Leptons>` bis `ReadDouble`, `Nullable<float>` für `Factor`, deren `<default>` und `none` es auf 0 zurücksetzen).
- `rules/phobos_power_plant_enhancer.rs`: der `[AudioVisual]`-Schalter.
- `sim/power_system.rs`: `enhanced_power` und `scaled_power_plant_output` in der Machtbeurteilung des Repräsentantenhauses; `util/native_x87.rs`s `object_planar_distance` ist die gemeinsame `0x5F6440`-Arithmetik.
- `app/presentation/radial_indicators.rs`: die Platzierungsringe; `app/persistence/phobos_settings.rs` liest den Client-Switch.

## Reste <a id="residuals"></a>

- Verstärker gelten in der Baureihenfolge des Hauses, nicht in der Listenreihenfolge von Phobos (Unlimbo- und Eroberungsreihenfolge). Nur das Float-Produkt der Faktoren verschiedener Verstärkertypen kann unterschiedlich runden.
- Phobos's `BuildingClass_GetRadialIndicatorRange_Extras` (`0x45670D`), das einem ausgewählten Verstärker seinen eigenen Reichweitenring verleiht, wird nicht portiert.
- `[AudioVisual] ShowPowerPlantEnhancerRange=` wird aus den Regeln jedes Szenarios gelesen. Phobos liest es mit den anderen `RulesExt` Skalaren (`LoadBeforeTypeData`, `0x679A15`), die ein Szenario überleben, also ein Wert, den dort nur ein früherer Kartensatz trägt.
- Der Platzierungsring wird auf der `GetCoords` Höhe des Enhancers gezeichnet und nicht auf der Zellenbodenhöhe (`0x578080`); Die beiden einigen sich auf ein Gebäude, das auf einem flachen Fundament steht.
- Mit `PowerPlant.DamageFactor=1` behält VERA20K das Standard-x87-Produkt aus Leistung und Gesundheit bei, das zerhackt. Phobos ist mit `/arch:SSE2` aufgebaut, daher wird sein Produkt auf den nächsten Wert gerundet: Bei einigen Gesundheitswerten verleiht eine beschädigte Pflanze einem weniger Kraft als bei Phobos. Ausgaben von 2^24 und mehr, die Phobos über ein Binär32-Produkt weiterleitet, werden ebenfalls nicht modelliert.
