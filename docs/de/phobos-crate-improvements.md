---
layout: default
title: "Phobos-Kistenverbesserungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Kistenverbesserungen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Alle Builds enthalten diese Funktion; sie wird über den Phobos-Schalter aktiviert. Fünf Schlüssel ändern, wo Kisten erscheinen und was die Einheiten-Kiste liefert: Kisten lassen sich vom Wasser fernhalten, die Fahrzeugobergrenze wird konfigurierbar, einem Haus ohne Gebäude kann der freie MCV verweigert werden, und ein gezogener Goodie kann neu ausgewürfelt werden. Läuft Phobos, zieht der Zufallsplatzierer außerdem gleichmäßig über die spielbaren Zellen der Szene statt im Stock-`MapRect`-Quadrat.

```ini
[CrateRules]                     ; rulesmd.ini
CrateOnlyOnLand=no               ; Boolean, Standard no
UnitCrateVehicleCap=50           ; Integer, Standard 50; negativ = keine Obergrenze
FreeMCV=no                       ; Stock-Boolean; unter Phobos bedeutet fehlend yes
FreeMCV.CreditsThreshold=1500    ; Integer, Standard 1500

[UNIT]                           ; ein [VehicleTypes]-Eintrag
CrateGoodie.RerollChance=0.0     ; Double, Standard 0.0
```

Das Lesen von `CrateOnlyOnLand`, `UnitCrateVehicleCap`, `FreeMCV.CreditsThreshold` oder `CrateGoodie.RerollChance` ist eine Phobos-Eingabe und schaltet Phobos für dieses Spiel ein. `FreeMCV` ist das Stock-Byte und schaltet allein nichts ein. `[General] Phobos=no` hält alle fünf Schlüssel aus dem Spiel, und die Starteinstellung ist die äußere Antwort. Ein Spielstand, ein Replay und jeder Spieler im Onlinematch tragen dieselben geparsten Werte mit den Regeln.

## `CrateOnlyOnLand`

Der Zufallsplatzierer zieht eine Zelle; ist dieser Schlüssel an und die Zelle Wasser, wird sie vor jedem Snapping übersprungen. Er gilt für die Startkisten und für die Ersatzkiste nach dem Aufnehmen. `no` behält das Stock-Verhalten, bei dem eine Wasserziehung eine Wasserkiste platziert. Phobos hakt `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`; VERA prüft denselben Schlüssel in seinem Stock-Sammler über das Kartenrechteck.

## `UnitCrateVehicleCap`

Der Einheiten-Zweig ist zulässig, solange die verfolgte Fahrzeugzahl des Hauses höchstens der Obergrenze entspricht (`0x00481C27`); darüber zahlt das Aufnehmen Geld. Stock-gamemd schreibt 50 fest; dieser Schlüssel ersetzt die Zahl. Ein negativer Wert hebt die Obergrenze auf, sodass der Einheiten-Zweig immer zulässig ist. Gezählt wird die verfolgte Fahrzeugsumme des Stock-Vergleichs (`HouseClass+0x2E8`), nicht pro Typ.

## `FreeMCV` und `FreeMCV.CreditsThreshold`

Mit der Lobby-Option Bases wird ein Haus ohne verfolgtes Gebäude, ohne verfolgten ersten eigenen `BaseUnit=` und mit mehr als der Credit-Untergrenze auf den Einheiten-Slot gezwungen, der dann diese Basiseinheit vergibt. Das Stock-Aufnehmen ignoriert `FreeMCV=` und nutzt 1500 als Untergrenze. Unter Phobos liest der Hook `CellClass_GoodieCheck_FreeMCV @ 0x481BB8` das Byte, und Phobos patcht den Konstruktor-Standard auf yes (`0x6656B3`), sodass ein fehlender Schlüssel den MCV weiterhin erzwingt; `FreeMCV=no` unterdrückt ihn. `FreeMCV.CreditsThreshold` ersetzt 1500, und der Test ist strikt: genau die Schwelle reicht nicht.

`FreeMCV` allein schaltet Phobos nicht ein: ein Spiel ohne anderen Phobos-Schlüssel behält das Stock-Verhalten, das das Byte ignoriert.

## `CrateGoodie.RerollChance`

Nach dem Ziehen eines zufälligen Fahrzeugtyps wird ein `CrateGoodie=yes`-Kandidat mit dieser Wahrscheinlichkeit verworfen und erneut gezogen (`CellClass_GoodieCheck_CrateGoodie @ 0x4821BD`). Die Prüfung lautet `Wahrscheinlichkeit >= Scenario RandomDouble()`, verbraucht also eine zusätzliche Zufallszahl pro gezogenem Goodie; eine Wahrscheinlichkeit von 0 zieht nie, 1.0 verwirft jedes Goodie. Das Reroll läuft vor dem BaseUnit-Gate und verbraucht die Ziehung daher auch für eine Basiseinheit, die dieses Aufnehmen anschließend ablehnt. Der benannte `UnitCrateType=`, die MCV-Vorwegnahme und die Erntefahrzeug-Abkürzungen würfeln nicht: sie wählen einen Typ ohne die Zufallsschleife.

gamemd wiederholt endlos, wenn jedes Goodie immer wieder verworfen wird. VERA stoppt nach 100.000 Ziehungen und liefert keinen Typ, sodass nur die Animation des Einheiten-Slots läuft und kein Fahrzeug erscheint; eine Regeldatei mit Wahrscheinlichkeit 1.0 kann damit keinen Tick aufhängen. Eine gültige Wahrscheinlichkeit knapp unter 1.0 gelingt weiterhin: 0.9999 braucht im Mittel etwa 10.000 Ziehungen.

## Verteilung

Phobos ersetzt auch die Ziehung selbst: Es sampelt ein Rautenmuster innerhalb des clientseitigen `VisibleRect` und snappt mit `MapClass::NearByLocation`, sodass Kisten gleichmäßiger über das verteilt sind, was der lokale Spieler sieht. Eine headless Simulation hat keine Client-Ansicht, daher zieht ein Phobos-Spiel gleichmäßig über die spielbaren Zellen der Szene: Es zieht über das Stock-`MapRect`-Quadrat auf dem Scenario-RNG und verwirft jede Ziehung außerhalb von `IsCellInPlayfield` oder ohne `CellClass`, wodurch jede spielbare Zelle dieselbe Chance hat. Der Stock-Sammler behält diese Ziehungen und lässt den Nearby-Passable-Snap sie nach innen ziehen, was den Kartenrand übergewichtet. Die Live-Viewport-Einschränkung gehört nicht zur Simulation: Eine Kamera ist Darstellung, und sie über Kistenzellen entscheiden zu lassen würde Spielstände, Replays und Onlinematches ändern. Stock-Spiel behält Ziehung und Zufallsstrom; der Strom eines Phobos-Spiels unterscheidet sich von Stock und von Phobos selbst.

## Restabweichung

Der Live-Client-Viewport ist der einzige Teil von Phobos' Sammler, den diese Portierung nicht tragen kann: VERA platziert Kisten über das gesamte Spielfeld statt nur innerhalb der aktuellen Kamera. Alles andere — der Land-Only-Skip, die gleichmäßige Spielfeld-Ziehung und der Stock-Snap — liegt in der Simulation.
