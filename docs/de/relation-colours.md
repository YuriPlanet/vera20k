---
layout: default
title: "Beziehungsfarben"
lang: de
---

# Beziehungsfarben <a id="relation-colours"></a>

[English](../relation-colours.md) · [简体中文](../zh-CN/relation-colours.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion; Das Originalspiel hat keine solche Ansicht.

Da sich viele Spieler auf der Karte befinden, ist es schwierig, ihre Farben voneinander zu unterscheiden. Drücken Sie die Taste **Beziehungsfarben** (standardmäßig Alt+A), und das Spiel zeichnet stattdessen jeden anhand seiner Einstellung zu Ihnen an: Ihre eigene Seite ist blau, Ihre Verbündeten sind grün und Ihre Feinde sind rot. Drücken Sie die Taste erneut, um die echten Spielerfarben anzuzeigen.

- **Was die Farbe ändert:** Einheiten und Gebäude, der Umriss eines Gebäudes, das Sie platzieren, Kugeln in den Farben ihres Abfeuerrs, die Punkte auf dem Radar und die Superwaffen-Timer.
- **Was die echten Farben beibehält:** die Seitenleiste, der Punktebildschirm, die Nachrichtenliste, Ziel- und Planungslinien, Entfernungsringe, Laser und Baken.
- **Zivilisten und andere Passivhäuser** behalten ihre eigenen Farben.
- **Allianzen.** Ein Haus, mit dem Sie sich während des Spiels verbünden, wird grün und eines, dessen Allianz endet, wird rot.
- **Beobachter** haben keine eigene Seite, daher ändert der Schlüssel nichts für sie.

## Was es ist und was nicht <a id="what-it-is-and-is-not"></a>

- Nur Ihr eigener Bildschirm ändert sich. Es geht nichts über das Netzwerk, andere Spieler sehen ihre eigenen Farben und Wiedergabeen und Speicherungen werden nicht beeinträchtigt.
- Jedes Spiel beginnt in den echten Spielerfarben.

## Schlüssel <a id="keys"></a>

Der Schlüssel ist **Beziehungsfarben** in der VERA-Kategorie der Tastaturoptionen und kann dort geändert oder entfernt werden. In einer Tastaturdatei ist es `[Hotkey] RelationColors=` und `RelationColors=0` entfernt es.

## Code <a id="code"></a>

`MatchPresentationState::rebuild_relation_color_map` und `relation_house_colors` in `src/app/presentation/state.rs`; die drei Farben sind die `RELATION_*` Einträge in `src/rules/house_colors.rs`.
