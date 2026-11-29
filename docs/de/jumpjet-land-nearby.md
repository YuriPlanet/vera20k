---
layout: default
title: "Sprungjets landen neben einer besetzten Zelle"
lang: de
---

# Sprungjets landen neben einer besetzten Zelle <a id="jumpjets-land-beside-a-taken-cell"></a>

[English](../jumpjet-land-nearby.md) · [简体中文](../zh-CN/jumpjet-land-nearby.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Option, standardmäßig deaktiviert. Wenn es ausgeschaltet ist, landen Jumpjet-Einheiten wie der Nighthawk wie im Originalspiel.

```ini
[JumpjetControls]
LandNearby=3   ; cells to search, default 0 (off), at most 8
```

Das `rulesmd.ini` eines Mods oder eine Karte kann es festlegen. In einem Online-Spiel benötigt jeder Spieler die gleichen Regeln, die der Regelkompatibilitätscheck vergleicht.

## Was das Original macht <a id="what-the-original-does"></a>

Eine auf einen Platz bestellte Gruppe erhält bei der Befehl jeweils ein Feld. Ein Jumpjet landet dann auf seiner Zelle, und wenn bei seiner Ankunft etwas dort steht, wird die Landung verweigert und er stoppt und schwebt über der Zelle (`JumpjetLocomotionClass::State4_Descend`, `0x0054C550`). Es wird nicht nach einer anderen Zelle gesucht. Einheiten, die von den ersten Transportern oder anderen eingezogenen Einheiten abgesetzt wurden, lassen die späteren in der Luft.

## Was sich durch die Option ändert <a id="what-the-option-changes"></a>

Ein Sprungjet, dessen Landezelle eingenommen wird, wählt einen anderen aus: unter den Zellen innerhalb von `LandNearby=` Zellen des genommenen, die Zelle, die ihm am nächsten liegt, damit er direkt eintreten kann, die weder Wasser noch Strand ist, die kein anderes Flugobjekt hält und auf die kein anderer in der Luft befindlicher Sprungjet zusteuert. Gleich nahe gelegene Zellen werden zuerst von der unteren Reihe und dann von der unteren Spalte eingenommen; Es wird keine zufällige Ziehung ausgegeben. Wenn keine solche Zelle in Reichweite ist, schwebt sie wie im Original.

Es sieht an drei Stellen aus:

- **Bei Auftragserteilung.** Die Zellen einer Gruppe werden wie bisher verteilt. Dann nimmt ein Jumpjet, dessen Zelle bereits ein anderer Jumpjet in der Luft anfliegt oder ein früherer Jumpjet desselben Befehls erteilt wurde, stattdessen die nächstgelegene freie Zelle. Eine zweite Gruppe, die an denselben Ort geschickt wird, erhält Zellen neben der ersten. Ein Befehl an eine einzelne Einheit wird nicht verteilt und basiert auf der Annäherungsprüfung.

- **Im Anflug.** Jedes achte Bild innerhalb von vier Zellen um sein Ziel überprüft ein Jumpjet bei einer normalen Bewegung seine Landezelle. Wenn die Zelle besetzt ist oder ein in der Luft befindlicher Sprungjet mit einer niedrigeren ID auf dieselbe Zelle zusteuert, wählt er dann seine neue Zelle aus, sodass er keine Zeit verliert.
- **Bei der Ankunft.** Wenn die Zelle erst beim Abstieg abgelehnt wird, wählt sie dann eine aus und fliegt dorthin.

Nicht verändert: eine Landung über Wasser oder Strand, die wie zuvor gilt.

Code: `nearby_landing_cell` und `state4_descend` in `src/sim/movement/jumpjet_flight.rs`.
