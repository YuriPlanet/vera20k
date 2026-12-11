---
layout: default
title: "Startausrichtung von Gebäuden"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Startausrichtung von Gebäuden

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Alle Builds enthalten diese Phobos-Funktion; sie wird über den Phobos-Schalter aktiviert. Ein Gebäude kann in eine beliebige Richtung erscheinen statt nach Norden, und ein Typ kann seine eigene oder eine zufällige Richtung wählen.

```ini
[General]                         ; rulesmd.ini
BuildingStartFacing=0             ; Ganzzahl, 256tel eines Kreises, Standard 0 (Norden)
BuildingStartFacing.Random=false  ; Boolean, Standard nein

[GAPOWR]                          ; ein Eintrag in [BuildingTypes]
StartFacing=                      ; Ganzzahl, Standard aus [General]
StartFacing.Random=               ; Boolean, Standard aus [General]
```

Die Richtung läuft auf einem 256-Punkte-Kreis (`0..255`), anders als das 8-Punkte-`StartFacing` von Tiberian Sun, und wird wie Phobos' `static_cast<BYTE>` auf ein Byte gekürzt. Die Typschlüssel sind Phobos-`Nullable`-Werte: `StartFacing=32` überschreibt den globalen Wert, während ein leerer, `none`- oder ungültiger Wert ihn erbt, und `StartFacing.Random=no` schaltet den globalen Zufallsstart für diesen Typ ab.

Alle vier Schlüssel werden in jedem Build gelesen. Ein Schlüssel schaltet Phobos für dieses Spiel ein (`rules::phobos_switch`); `[General] Phobos=no` hält die Funktion aus, auch wenn die Sektionen die Schlüssel tragen, und Retail-Regeln lassen jedes Gebäude nach Norden zeigen.

Eine zufällige Startausrichtung zieht einmal pro Gebäude `RandomRanged(0, 255)` aus der Szenario-Zufallsreihe; der Konstruktor behält den gezogenen Wert, sodass ein abgelehnter Platzierungsversuch beim Wiederholen nicht erneut zieht.

## Native Websites

- `BuildingClass::Mission_Construction` schreibt die Rumpfausrichtung bei `0x00449AFE` aus dem ruhenden Byte `BuildingType+0xED8` (`mov ch,[eax+0xED8]`), das Retail-Daten auf 0 lassen. Phobos `BuildingClass_Mission_Construction_StartFacing` ersetzt dieses Byte durch die geregelte Richtung und setzt bei `0x00449B04` fort.
- `Mission_Selling` liest dasselbe Byte bei `0x00449DAA` für den Vergleich (`mov ebx,[eax+0xED8]`) und schreibt es bei `0x00449DE9` (`mov ch,[eax+0xED8]`). Phobos `BuildingClass_Mission_Selling_StartFacing_Compare` und `..._Set` ersetzen beides und setzen bei `0x00449DB0` und `0x00449DEF` fort.
- `TechnoClass::Unlimbo` übernimmt den `DirType` des Aufrufers (`0x006F6D9A mov ah,[esp+0x30]`, gespeichert bei `0x006F6DA5`) und dreht den Rumpf bei `0x006F6DAA` (`FacingClass::Snap`, `0x004C9300`) dorthin. Phobos `TechnoClass_Unlimbo_BuildingStartFacing` (`0x006F6D9E`, ersetzt `push ecx` und `lea ecx,[esi+0x388]`) ersetzt AH durch die geregelte Richtung und überspringt `AbstractFlags::Foot`, einen `LaserFence`-Typ und ein Gebäude, das das Szenario aus einer Kartendatei erstellt hat.

Quelle: `src/Ext/Building/Hooks.cpp`, `src/Ext/Building/Body.h`, `src/Ext/BuildingType/Body.cpp` und `src/Ext/Rules/Body.cpp` (von Noble Fish).

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: `[General] BuildingStartFacing` und `BuildingStartFacing.Random`, gelesen über `phobos_switch::phobos_read`.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: `StartFacing` und `StartFacing.Random` eines BuildingType als nullbare Überschreibungen; ein Nicht-Gebäudetyp liest sie nie.
- `sim/world/world_spawn/construction.rs`: `structure_start_facing` entscheidet die Richtung einmal beim Konstruieren der Entität und behält sie in der Rumpfausrichtung, wie Phobos sie in `ConstructionStartFacing` behält.
- `sim/world/world_spawn/constructed_reveal.rs`: `ruled_structure_facing` behält diese Richtung durch Unlimbo statt der des Platzierungsaufrufers; ein aus der Karte stammendes Gebäude behält seine kartierte Richtung, ein Laserzaun ist ausgenommen.
- `sim/world/techno_ai/building_missions.rs`: Der Bereitschaftsschritt der Konstruktionsmission schreibt dieselbe Richtung an der Portierung von `0x00449AFE` zurück statt des ruhenden Nordens des Typs.
- `rules/ruleset/config_hash.rs`: Die globalen und typspezifischen Werte gehen in die Mehrspieler-Regelübersicht ein, solange Phobos spielt.

VERA20K legt die Richtung beim Konstruieren fest statt beim ersten Unlimbo-Versuch; ein vor der Platzierung abgebrochenes Fabrikprodukt verbraucht daher einen Szenario-Zug, den Phobos nicht verbrauchen würde. Der Bereitschaftsschritt der Konstruktionsmission schreibt den beim Konstruieren behaltenen Wert erneut, sodass ein Gebäude nach seinem Aufbau die geregelte Richtung hält; der Verkauf in VERA20K schreibt keine Rumpfausrichtung, sodass Phobos' zwei Verkaufs-Hooks nichts zu ersetzen haben.
