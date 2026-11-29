---
layout: default
title: "Primärrotation"
lang: de
---

# Primärrotation <a id="primary-rotation"></a>

[English](../primary-rotation.md) · [简体中文](../zh-CN/primary-rotation.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Funktion; Das Originalspiel hat keine solche Befehl.

Das Originalspiel verfügt über eine Primärfabrik jeder Art, aus der jede Einheit dieser Art hervorgeht. Zusätzliche Fabriken machen das Bauen nur schneller. Bei dieser Funktion wechseln sich mehrere Fabriken ab und sind die Hauptfabriken, sodass ihre Einheiten nacheinander aus jeder Fabrik hervorgehen.

Wählen Sie zwei oder mehr Fabriken einer Art aus und drücken Sie die Taste **Primär drehen** (standardmäßig I). In einer Zeile steht, wie viele Fabriken sich jetzt abwechseln. Drücken Sie die Taste erneut, während dieselben Fabriken in beliebiger Befehl ausgewählt sind, um zu stoppen.

- **Runden.** Jedes Mal, wenn Sie ein Objekt dieser Art fertigstellen, wird die nächste Fabrik der Gruppe in der Befehl, in der Sie sie ausgewählt haben, zur primären Fabrik. Die Einheit kommt danach heraus. Die Runden sind ruhig: Das Spiel sagt für sie nicht „Primärgebäude ausgewählt“.
- **Arten.** Kasernen, Kriegsfabriken, Marinewerften und Flugplätze haben jeweils eine eigene Gruppe. Durch die gleichzeitige Auswahl von Fabriken mehrerer Arten wird für jede eine Gruppe erstellt. Kriegsfabriken und Marinewerften zählen jeweils nur ihre eigenen Einheiten, obwohl das Spiel für beide eine Zählung beibehält. Bauhöfe werden in Ruhe gelassen: Ihr Vorgesetzter entscheidet, wo Gebäude platziert werden, nicht darüber, wo etwas herauskommt.
- **Sammelpunkte.** Jede Fabrik behält ihre eigene, sodass eine Gruppe jede zweite Einheit woanders hinschicken kann.
- **Verluste.** Eine Fabrik, die zerstört, verkauft oder erobert wird, verlässt ihre Gruppe. Eine Gruppe mit weniger als zwei Fabriken endet.
- **Eine neue Auswahl ersetzt die Gruppe** dieser Art.

## Was es ist und was nicht <a id="what-it-is-and-is-not"></a>

- Das Spiel sendet nur den Auftrag, den es bereits für die Herstellung einer Fabrik-Grundschule hat, nämlich den, den ein Klick auf eine Fabrik sendet. Über das Netzwerk geht nichts Neues, und die Ein-Primär-Regel selbst bleibt unverändert.
- Der Zug wird ausgeführt, wenn ein Objekt fertig ist, sodass das erste Objekt nach dem Drücken der Taste möglicherweise noch aus der alten Primärseite kommt.
- Der Befehl für eine Runde ist ein Schalter: Wenn er an eine Fabrik gesendet wird, die bereits primär ist, bleibt die Sorte ohne Schalter. Eine Gruppe wartet also, während der Befehl eines Zuges auf dem Weg ist, was online einen Moment dauern kann, und ein inzwischen fertiges Objekt dreht die Gruppe, sobald der Befehl eingetroffen ist.
- Wenn der Befehlswarteschlange voll ist oder das Szenario Spielereingaben gesperrt hat, bleibt die Gruppe am Zug. Es sendet der Befehl, sobald die Eingabe entsperrt ist und Platz in der Warteschlange ist. Lehnt das Spiel den Auftrag dauerhaft ab, wartet die Gruppe auf das nächste fertige Objekt.
- Es funktioniert immer noch, auf eine Fabrik zu klicken, um sie selbst zur Primärfabrik zu machen. Die Gruppe macht von dieser Fabrik aus weiter.
- Eine Gruppe gehört zum eigenen Spiel des Spielers. Es endet mit dem Spiel, es wird nicht in einem gespeicherten Spiel gespeichert und Computerspieler verwenden es nicht.

## Schlüssel <a id="keys"></a>

Der Schlüssel ist **Rotate Primary** in der VERA-Kategorie der Tastaturoptionen und kann dort geändert oder entfernt werden. Durch Entfernen wird die Funktion deaktiviert. Die Original-Tastaturdatei lasse ich ungenutzt.

## Code <a id="code"></a>

`src/app/input/primary_rotation.rs`.
