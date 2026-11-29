---
layout: default
title: "Computerspieler wählen den nächsten Feind aus"
lang: de
---

# Computerspieler wählen den nächsten Feind aus <a id="computer-players-pick-the-nearest-enemy"></a>

[English](../ai-nearest-enemy.md) · [简体中文](../zh-CN/ai-nearest-enemy.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Option, standardmäßig deaktiviert. Wenn es ausgeschaltet ist, wählen Computerspieler ihren Feind wie im Originalspiel.

```ini
[General]
AINearestEnemy=yes   ; default no
```

Das `rulesmd.ini` eines Mods oder eine Karte kann es festlegen. In einem Online-Spiel benötigt jeder Spieler die gleichen Regeln, die der Regelkompatibilitätscheck vergleicht.

## Was das Original macht <a id="what-the-original-does"></a>

Ein Computerhaus ohne Feind sucht nach einem (`HouseClass::AI_Building_Strategy`, `0x004FD538..0x004FD71E`). Die Suche bedeutet, das nächstgelegene Haus zu nehmen, liest jedoch das Basiszentrum jedes Kandidaten aus dem suchenden Haus selbst (`0x004FD635..0x004FD657`), sodass alle Abstände Null sind und das erste Haus in der Häuserliste gewinnt. In dieser Liste stehen die menschlichen Spieler an erster Stelle, sodass jeder Computerspieler in einem Wettkampf mit dem Menschen als Feind beginnt.

Die Wut wächst dann nur bei einem Haus, das Schaden verursacht, sinkt alle 100 Frames um eins auf eins, und die gleiche Wut geht wieder auf das frühere Haus (`HouseClass::UpdateAngerNodes`, `0x00504790`) über. Die Computerspieler gehen selten aufeinander los und der Mensch, der zurückschießt, behält die Führung.

Wenn der Modus Allianzen (`AlliesAllowed=yes`, wie im Kampf) oder im Kooperativen Modus zulässt und keinem Computerspieler ein Team zugewiesen wurde, gibt es noch mehr: Jedes Mal, wenn ein Computerspieler seinen Bauhof aufstellt und wenn einer besiegt wird, verbündet sich jeder Computerspieler mit jedem anderen und erhält einen Wutpunkt gegen jeden Menschen (`HouseClass::Computer_Paranoid`, `0x00501640`). Die Computerspieler kämpfen dann nur noch gegen die Menschen.

## Was sich durch die Option ändert <a id="what-the-option-changes"></a>

- **Kein Zusammenschluss.** `Computer_Paranoid` macht nichts, also bleiben die Computerspieler Feinde untereinander und nehmen dadurch keine Wut gegen die Menschen auf.

- **Die Suche.** Das Haus, das kein Verbündeter, nicht besiegt und nicht passiv ist und dessen Basiszentrum dem des suchenden Hauses am nächsten liegt, erhält den Wutpunkt. Ebenso nahegelegene Häuser werden in Hausordnung übernommen. Wenn jeder Kandidat ein Verbündeter ist, bleibt die Wahl des Originals bestehen.
- **Gleicher Zorn.** Wenn mehrere Häuser den gleichen höchsten Zorn haben, wird dasjenige mit der näheren Basismitte zum Feind und nicht das frühere.

Höhere Wut gewinnt immer noch: Ein Computerspieler wendet sich gegen denjenigen, der ihn am meisten verletzt, und kehrt zu seinem nächsten Feind zurück, wenn die Wut nachlässt. Als am weitesten entfernt gilt ein Haus ohne Basiszentrum. Es wird keine zufällige Ziehung ausgegeben.
