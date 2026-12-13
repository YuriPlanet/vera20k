---
layout: default
title: "Optionale Phobos-Scharmützel-KI-Dehardcodierung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Scharmützel-KI-Dehardcodierung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Schlüssel stimmen das hartcodierte Verhalten der letzten Beine eines Scharmützel-Computerhauses und seine Neugruppierung nach einem MCV-Einsatz ab. Sie funktionieren in jedem Build: Jeder von ihnen in den Regeln, im Modus oder auf der Karte schaltet Phobos für das Spiel ein ([the Phobos switch](phobos.md#the-phobos-switch)), und ohne Phobos im Haus wird wie im Original verkauft, gejagt und neu gruppiert.

```ini
[General]
AIFireSale=true           ; boolean
AIFireSaleDelay=0         ; integer, frames
AIAllToHunt=true          ; boolean
GatherWhenMCVDeploy=true  ; boolean
```

Ein Computerhaus ohne Live-Gebäude, dessen Typ `Factory=` hat, verkauft jedes Gebäude und schickt jeden Techno auf die Jagd. `AIFireSale` und `AIAllToHunt` leiten diese beiden Aufrufe unabhängig voneinander weiter. Bei einem positiven `AIFireSaleDelay` aktiviert der erste Auslöser einen Haus-Timer und der Verkauf wartet, bis er abgeschlossen ist; `All_To_Hunt` passiert immer noch bei jedem Tick. Zustand vier der Notrufsperre und `Manage_Build_Queue`s eigene Sammelrufe werden nicht durchgesteuert.

Wenn das MCV eines Computerhauses in seinem Bauhof stationiert wird, überspringt `GatherWhenMCVDeploy=no` `HouseClass::MoveGroundForcesToBase` und lässt die Starttruppe bei ihren bestehenden Aufträgen zurück. Der native Block wird nur für ein Scharmützel-Computerhaus eingegeben: `0x50B730` überspringt ihn für von Menschen oder Spielern gesteuerte Häuser.

Quelle: `src/Ext/House/Hooks.cpp` Hook bei `0x4FD8F7` (der `sell all and all in` Block), `AIFireSaleDelayTimer` in `src/Ext/House/Body.h` und `src/Ext/Techno/Hooks.Misc.cpp` Hook bei `0x739920` (`UnitClass::TryToDeploy`, wobei der `0x50C920` Aufruf übersprungen wird). Der Verzögerungstimer verwendet den gleichen aktuellen Frame-Anker und `start + delay` Ablauf wie YRpps `TimerStruct<FrameTimer>`; sein `-1` Startwächter ist VERAs `None`.

## Wo VERA20K es besitzt

- `rules/ruleset.rs` – die vier `[General]` Lesevorgänge und ihr Konfigurations-Hash.
- `rules/phobos_switch.rs` – ob Phobos (`RuleSet::phobos`) spielt, was jeder unten aufgeführte Verbraucher zuerst überprüft.
- `sim/house_strategy.rs` – steuert die Fire_Sale- und All_To_Hunt-Aufrufe des No-Factory-Blocks; der Timer lebt mit dem Strategiestatus.
- `sim/house_state.rs` – der beibehaltene Timer für die Verkaufsverzögerung pro Haus.
- `sim/world/world_spawn.rs` – überspringt den Aufruf zur Neugruppierung der Bodentruppen des Einsatzes.

## Geltungsbereich

Die Ares/Phobos-Tasten gelten nur für den No-Factory-Block; der Notstandsverkauf für den vierten Bundesstaat und die Jagden von `Manage_Build_Queue` bleiben bedingungslos, wie in Phobos.

## Unterschied zu Phobos

Ein Wasm-Erweiterungsmodul, das `Forces` für das Haus beansprucht, überspringt diese Neugruppierung unabhängig vom Schlüsselwert ([was ein Anspruch übernimmt](../en/wasm-modules/status.md)); Phobos kennt keinen solchen Anspruch, und ohne einen verläuft der Pfad wie sein Hook.
