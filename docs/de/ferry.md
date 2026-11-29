---
layout: default
title: "Fährenbestellung"
lang: de
---

# Fährenbestellung <a id="ferry-order"></a>

[English](../ferry.md) · [简体中文](../zh-CN/ferry.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion; Das Originalspiel hat keine solche Befehl.

Wählen Sie einen oder mehrere Transporter aus, die am Abholort stehen, drücken Sie die **Fähre**-Taste (standardmäßig J) und klicken Sie mit der linken Maustaste auf den Abholort. Jeder Transporter transportiert dann Einheiten von seinem Standort zur angeklickten Stelle und kommt zurück, um weitere Einheiten zu holen, bis ihm gesagt wird, dass er etwas anderes tun soll. Der Drop-Spot ist die Zelle, zu der ein Verschieben-Klick dort den Transport senden würde. Durch einen zweiten Tastendruck oder einen Rechtsklick wird der aktivierte Klick wieder gelöscht.

Nachdem die Taste gedrückt wurde, wird ein dünner blauer Kreis um jedes ausgewählte Transportmittel (wo es geladen wird) und ein dünner gelber Kreis um die Zelle unter dem Cursor (wo es entladen wird) angezeigt. Wo der Klick keinem Transport eine Route geben würde (zu nahe am Abholort oder einer Zelle, zu der er nicht fahren kann), sind beide Kreise rot und der Cursor ist der Ablehnungscursor.

Während ein Fährtransportmittel ausgewählt ist, markieren dieselben blauen und gelben Kreise seine Route und dazwischen werden seine Wegpunkte angezeigt.

Die Kreise liegen auf dem Boden: Auf ihnen stehende Gebäude, Einheiten und Bäume bedecken sie, so wie sie den Boden selbst bedecken.

## Wegpunkte <a id="waypoints"></a>

Halten Sie nach der Fähre-Taste die **Planungsmodus**-Taste (standardmäßig Z) gedrückt und klicken Sie mit der linken Maustaste, um einen Wegpunkt hinzuzufügen. bis zu 8. Lassen Sie es los und klicken Sie, um den Abwurfpunkt festzulegen. Der Transporter passiert die Wegpunkte der Reihe nach auf dem Hinweg und in umgekehrter Befehl auf dem Rückweg, sodass ein Umweg um einen Feind beide Richtungen abdeckt.

Die Wegpunkte sehen genauso aus wie im Planungsmodus: jeweils eine quadratische Markierung, verbunden durch die sich bewegende gestrichelte Linie in Ihrer Farbe, vom Abholpunkt über die Wegpunkte bis zum Abgabepunkt. Während Sie noch darauf klicken, werden sie in der helleren Farbe der noch nicht festgelegten Wegpunkte gezeichnet. Wenn Sie die Taste gedrückt halten, ertönen die Start- und Endtöne des Planungsmodus sowie der Cursor zum Bewegen; Über einer Zelle kann keiner der ausgewählten Transporte anfahren, der Cursor zeigt die Ablehnung an und der Klick wird nicht ausgeführt. Eine Route ohne Wegpunkte hat keine Linie, sondern nur zwei Kreise.

Die Fähre behält diese Wegpunkte selbst; Sie sind keine eigenen Knoten des Planungsmodus, die das Spiel nicht an Flugzeuge verteilt. Sie können also nicht wie bei anderen angeklickt, gelöscht oder in einer Schleife zusammengefügt werden: Um sie zu ändern, geben Sie den Fährbefehl erneut ein.

- **Kein Anhalten.** Ein Bodentransporter wird zum nächsten Punkt im Umkreis von 2 Zellen um einen Wegpunkt geschickt, ein Flugzeug im Umkreis von 4, bevor er langsamer wird und landet.
- **Mehrere Transporte.** Werden sie gemeinsam zu einem Wegpunkt geschickt, erhalten sie wie bei jeder Gruppenbewegung jeweils eine Zelle in deren Nähe. Jeder wird von seiner eigenen Zelle aus weitergeleitet.
- **Blockiert.** Ein Transporter, der in der Nähe eines Wegpunkts (innerhalb von 8 Zellen) anhält, fährt zum nächsten Punkt weiter. Einer, der weiter entfernt anhält, wurde an einen anderen Ort geschickt, und seine Fähre endet. Ein Wegpunkt, zu dem ein Transport überhaupt nicht geschickt werden kann, wird weggelassen.

## Die vier Beine <a id="the-four-legs"></a>

- **Laden.** Der Transport wartet am Abholort. Jede Ihrer Infanterieeinheiten und Fahrzeuge, die innerhalb des Kreises (4 Zellen um die Stelle herum) zum Stehen kommen, wird angewiesen, einzusteigen, zuerst als Nächstes, solange noch Platz ist und der Transporter sie aufnehmen würde. Einheiten, die nur durchfahren, werden in Ruhe gelassen. Einheiten können auch wie gewohnt auf den Transporter geklickt werden.
- **Verlassen.** Es geht, wenn es voll ist oder wenn es jemanden festhält und seit 75 Spielbildern (5 Sekunden bei 15 Bildern pro Sekunde) niemand an Bord gegangen ist. Ein leerer Transport wartet. Eine Einheit, die unterwegs ist, aber nicht an Bord kommt, hält den Transport für höchstens 300 Frames.
- **Kreuzung.** Es steuert die freie Zelle an, die der Abwurfstelle innerhalb der Abwurfzone am nächsten liegt (3 Zellen um die Stelle herum): eine, die nichts enthält, auf die kein anderer Fährtransporter zusteuert, zu der sie fahren kann und neben der sich eine leere Zelle für die Passagiere befindet. Mehrere Transporter oder bereits abgesetzte Einheiten blockieren den Abwurf also nicht. Wenn jede dieser Zellen der Zone besetzt ist, landet sie auf der nächstgelegenen Zelle bis zu 4 Zellen außerhalb der Zone.
- **Entladen.** An der Stelle, an der es stoppt, wird es entladen, so wie es auch geschieht, wenn auf sich selbst geklickt wird. Ein Transporter auf dem Wasser fährt zunächst zum nächstgelegenen Land, wie es bei dieser Befehl immer der Fall ist. Wenn einige Passagiere keinen Ausweg finden, fährt es in eine andere freie Zelle, die Platz für sie bietet, und entlädt dort den Rest.
- **Rückkehr.** Leer fährt es zurück zum Abholort und wird erneut geladen.

## Was endet eine Fähre <a id="what-ends-a-ferry"></a>

- Beginne ein weiteres Spiel.
- Die **Stop**-Taste bei ausgewähltem Transportmittel.
- Ein neuer Fährauftrag für den Transport, der die alte Route ersetzt.
- Das Transportmittel wird zerstört, wechselt den Besitzer oder übernimmt ein anderes Transportmittel.
- Der Transport wird abseits seiner Route angetroffen: mehr als 7 Zellen vom Abholort beim Beladen entfernt oder mehr als 3 Zellen vom Ende einer Kreuzung entfernt angehalten. Wenn Sie es also woanders befehlen, endet die Fähre und damit auch ein Ablegeplatz, den sie nicht erreichen kann.

Ein Abwurfpunkt innerhalb von 7 Feldern vom Abholpunkt wird abgelehnt, da innerhalb des Kreises abgesetzte Einheiten erneut an Bord gehen würden.

## Was es ist und was nicht <a id="what-it-is-and-is-not"></a>

- Jedes Fahrzeug oder Flugzeug eines Typs mit `Passengers=` kann befördern: die Amphibientransporter, Landtransporter wie der Flak Track und der Nighthawk.
- Das Spiel sendet nur Befehle, die es bereits hat: Eintreten für die Entereinheiten, eine gewöhnliche Bewegung für jede Überfahrt und das eigene Entladen des Transportmittels. Über das Netzwerk geht nichts Neues, und die Spiele anderer Spieler erfordern keine Kenntnis davon.
- Eine Route gehört zum eigenen Spiel des Spielers. Es wird nicht in einem gespeicherten Spiel gespeichert und von Computerspielern nicht verwendet.
- Einheiten, die innerhalb des Kreises untätig stehen, werden ebenfalls aufgenommen. Einheiten, die zurückbleiben sollten, bleiben also außerhalb des Kreises.

## Schlüssel <a id="keys"></a>

Der Schlüssel ist **Ferry** in der VERA-Kategorie der Tastaturoptionen und kann dort geändert oder entfernt werden. Durch Entfernen wird die Funktion deaktiviert. Die ursprüngliche Tastaturdatei lässt J ungenutzt.

## Code <a id="code"></a>

`src/app/input/ferry.rs`.
