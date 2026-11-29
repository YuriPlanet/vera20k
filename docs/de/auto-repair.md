---
layout: default
title: "Automatische Reparatur"
lang: de
---

# Automatische Reparatur <a id="auto-repair"></a>

[English](../auto-repair.md) · [简体中文](../zh-CN/auto-repair.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion; Im Originalspiel warten die Gebäude eines Spielers auf den Schraubenschlüssel.

Aktivieren Sie **Automatische Reparatur** auf der Gameplay-Seite der Optionen, im Hauptmenü oder im Menü, in dem Esc während eines Spiels geöffnet wird. Von da an repariert sich jedes Ihrer beschädigten Gebäude von selbst, als hätten Sie es mit dem Schraubenschlüssel angeklickt. Es ist standardmäßig deaktiviert, wird sofort wirksam und mit Ihren anderen Optionen (`[VERA] AutoRepair=` in der Optionsdatei) gespeichert.

## Was es bewirkt <a id="what-it-does"></a>

- Mehrmals pro Sekunde (alle 15 Spielframes) schaut sich Ihr Spiel Ihre eigenen Gebäude an und sendet den gewöhnlichen Reparaturbefehl an jedes Gebäude, das beschädigt ist und nicht repariert wird.
- Die Reparatur selbst ist spieleigene: die gleiche Geschwindigkeit, die gleichen Kosten pro Schritt, der gleiche Schraubenschlüssel über dem Gebäude und der gleiche Blitz wie ein Klick.
- Ein automatischer Start ist für Ihr Spiel geräuschlos: kein Klicken und keine „Reparatur“-Ansage. Ihre eigenen Schraubenschlüsselklicks machen immer noch beides. Die Spiele anderer Spieler können nicht erkennen, dass der Befehl automatisch erfolgte, sodass jemand, der sich in der Nähe Ihres Gebäudes befindet, das Klicken hört, wie es bei einem Schraubenschlüsselklick der Fall wäre.
- Ein Gebäude bleibt in Ruhe, während es gebaut oder verkauft wird und sein Typ nicht durch einen Klick repariert werden kann.
- Es werden nur so viele Reparaturen gestartet, wie Ihr Geld einen Schritt bezahlt, nachdem die Schritte der bereits laufenden Reparaturen abgeschlossen sind. Das Spiel stoppt eine Reparatur, die es nicht bezahlen kann; Auto Repair startet den Vorgang erneut, sobald Sie können.
- Nach einem Befehl wartet ein Gebäude, bis der Befehl sicher eingetroffen ist, mindestens 90 Frames, bevor es eine weitere bekommen kann. Bei der Befehl handelt es sich um einen Schalter, daher würde eine zweite Befehl, die vor dem Eintreffen der ersten gesendet wurde, die Reparatur wieder ausschalten. Online kann es eine Weile dauern, bis der Befehl eintrifft, beispielsweise während Ihr Spiel aufholt.
- Pro Look werden höchstens 16 Gebäude bestellt; der Rest folgt im nächsten Schritt.

## Was es ist und was nicht <a id="what-it-is-and-is-not"></a>

- Jeder Spieler wählt selbst. Das Spiel sendet nur einen Befehl, den es bereits hat, es geht also nichts Neues über das Netzwerk, die Spiele anderer Spieler müssen nichts davon wissen und es funktioniert im Match mit Spielern anderer Versionen.
- Das manuelle Ausschalten der Reparatur eines Gebäudes dauert nicht, solange das Kästchen angekreuzt ist: Das Gebäude wird nach seiner Wartezeit erneut bestellt. Deaktivieren Sie das Kontrollkästchen, um Reparaturen zu stoppen.
- Computerspieler nutzen es nicht; Sie behalten die eigene Reparaturregel des Originalspiels bei (`[IQ] RepairSell=`).
- Es ist eine Option Ihres eigenen Spiels, nicht Teil des Spiels. Eine Wiedergabe zeigt die Reparaturen trotzdem an, da sie die gesendeten Aufträge enthält.

## Code <a id="code"></a>

`src/app/input/auto_repair.rs`; welche Gebäude der Befehl haben wollen ist `buildings_wanting_repair` in `src/sim/production/production_repair.rs`; Die übersprungenen Töne sind `QuietSounds` in `src/app/match_audio.rs`.
