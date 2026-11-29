---
layout: default
title: "Minikarten-Beacons"
lang: de
---

# Minikarten-Beacons <a id="minimap-beacons"></a>

[English](../minimap-beacons.md) · [简体中文](../zh-CN/minimap-beacons.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion; Im Originalspiel kann ein Leuchtfeuer nur auf dem Schlachtfeld platziert werden.

Aktivieren Sie **Minimap-Beacons** auf der Seite „Steuerung“ der Optionen, im Hauptmenü oder im Menü „Esc öffnet sich während eines Spiels“. Drücken Sie dann **B** (Leuchtfeuer platzieren) und klicken Sie mit der linken Maustaste auf die Minikarte: Das Leuchtfeuer geht auf die Zelle, auf die Sie geklickt haben, als ob Sie dorthin gescrollt und auf das Schlachtfeld geklickt hätten. Es ist standardmäßig deaktiviert, wird sofort wirksam und mit Ihren anderen Optionen (`[VERA] MinimapBeacons=` in der Optionsdatei) gespeichert.

## Was es bewirkt <a id="what-it-does"></a>

- Wenn das Kästchen deaktiviert ist, verschiebt ein Klick auf die Minikarte im Place Beacon-Modus nur die Ansicht, wie im Originalspiel.
- Wenn das Kästchen aktiviert ist, zeigt die Minikarte den Beacon-Cursor an, während der Place Beacon-Modus aktiviert ist und nichts ausgewählt ist. Ein Klick platziert das Leuchtfeuer in dieser Zelle und beendet den Modus, genau wie ein Klick auf dem Schlachtfeld: das gleiche Limit von drei Leuchtfeuern, die gleiche Ansage, der gleiche Ton und die gleichen zwei Hilfslinien, und Ihre Verbündeten sehen es auf ihrem Schlachtfeld und auf der Minikarte.
- Es funktioniert auch mit Rechtsklick-Befehlen: Der Leuchtfeuer-Klick bleibt dort wie auf dem Schlachtfeld auf der linken Schaltfläche.
- Ein Klick auf die Minikarte, der bereits etwas bedeutet, behält diese Bedeutung: Bei ausgewählten Einheiten ist es deren Befehl, und bei einer Superwaffe, die zum Abfeuern bereit ist, ist es der Befehl der Superwaffe.

## Was es ist und was nicht <a id="what-it-is-and-is-not"></a>

- Jeder Spieler wählt selbst. Der Beacon wird als normale Beacon-Nachricht gesendet, sodass Verbündete in anderen Versionen oder bei ausgeschaltetem Kästchen ihn sehen können.
- Am Spiel selbst ändert sich nichts: Beacons sind nicht Teil des Spielstatus, der Wiedergabeen oder gespeicherten Spiele.

## Code <a id="code"></a>

`with_minimap_beacon` in `src/app/input/radar.rs` beantwortet den Minikarten-Klick; `band_box_left_up` in `src/app/input/dispatch.rs` platziert den Beacon durch `place_at_cell` in `src/app/input/beacon.rs`.
