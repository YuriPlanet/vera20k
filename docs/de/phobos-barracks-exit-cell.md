---
layout: default
title: "Eigene Ausrückzelle für Kasernen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Eigene Ausrückzelle für Kasernen

Im Original ruft `BuildingClass::GetDockCellForObject` die Funktion
`BuildingClass::FindExitCell` (`0x0044EFB0` / `0x0044EFD8..0x0044F13B`) auf.
Hat der Produzent `GDIBarracks=yes`, `NODBarracks=yes` oder
`YuriBarracks=yes`, probiert sie vor der Marine-, der angebotenen Zelle und der
Fundament-Suche die feste Zelle des jeweiligen Flags:

| Flag | Zellversatz zur Kartenkoordinate des Gebäudes |
| --- | --- |
| `GDIBarracks=yes` | `(1, 2)` |
| `NODBarracks=yes` | `(2, 2)` |
| `YuriBarracks=yes` | `(2, 1)` |

Phobos ergänzt einen Versatz pro Gebäude. Ohne den Schlüssel bleiben alle
Originalzweige erhalten.

```ini
[BuildingType]                 ; rulesmd.ini oder Typdaten der Karte
BarracksExitCell=1,0           ; X,Y-Versatz, für Originalverhalten weglassen
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[BuildingType] BarracksExitCell` | nicht gesetzt (Original) | Bevorzugter Dockzellen-Versatz zur Kartenkoordinate des Gebäudes |

Wenn der Schlüssel gesetzt ist:

- `FindExitCell` probiert nur `(map_x + X, map_y + Y)`. Ist die Zelle legal und
  antwortet `IsCellOccupied(..., true)` des bewegten Objekts mit `Move::OK`,
  übernimmt die Suche diese Zelle.
- Ist die Zelle illegal oder belegt, setzt die Suche nach allen drei
  Original-Flagzellen fort (`0x44F13B`) und geht zur Marine-, angebotenen Zellen-
  und Fundament-Suche über. Sie fällt **nicht** auf `GDIBarracks`,
  `NODBarracks` oder `YuriBarracks` zurück.
- Der Infanterie-Zweig von `BuildingClass::ExitObject` addiert `ExitCoord` des
  Typs auf die tatsächlich gewählte Dockzelle (`0x444B83`), nicht nur auf eine
  originale bevorzugte Zelle. Die generischen und Land-Zweige behalten ihre
  originalen `ExitCoord`-Prüfungen.
- Die Fabrikkontakt-Prüfung von Jumpjet-Zustand 1 (`0x54BC99`) sendet
  `INotifyProc::Notify(0x117B, 0)`, wenn der Kontakttyp `BarracksExitCell=`
  gesetzt hat, auch ohne `WeaponsFactory=`, `GDIBarracks=`, `NODBarracks=` oder
  `YuriBarracks=`.

Der Wert ist ein `Point2D`: Erst wenn beide Ganzzahl-Token gelesen werden,
wirkt der Schlüssel. `<default>` und `none` löschen ihn. Der Schlüssel wird nur
aus einem `[BuildingType]`-Abschnitt gelesen; ein gleichnamiger Schlüssel an
einem anderen Typ wird ignoriert und aktiviert Phobos nicht.
`[General] Phobos=no` und die Phobos-Einstellung des Spielers erzwingen das
Originalverhalten.

Native Hooks: `BuildingClass_FindExitCell_BarracksExitCell` `0x44EFD8`
(`SkipGameCode 0x44F13B`, `ReturnFromFunction 0x44F037`);
`BuildingClass_ExitObject_BarracksExitCell` `0x444B83`
(`SkipGameCode 0x444C7C`);
`JumpjetLocomotionClass_Ascending_BarracksExitCell` `0x54BC99`
(`Continue 0x54BCA3`).

## Fahrzeuge, die in einer Waffenfabrik feststecken

Phobos holt auch Fahrzeuge aus einer Waffenfabrik (`WeaponsFactory=yes`). Diese
Regeln haben keinen Schlüssel und gelten, sobald Phobos an ist. Sie folgen Phobos
`develop`. Version 0.4.0.2 suchte stattdessen alle 15 Frames nach einem
feststeckenden Fahrzeug.

- Eine Waffenfabrik im Aufbau lässt kein Fahrzeug heraus (`0x004444A0`). Ein
  fertiges Fahrzeug fährt aus einer anderen untätigen Waffenfabrik oder wartet.
  Diese muss vom selben Typ sein. Mit Ares genügt jeder Typ mit gleichem
  `Factory=` und `Naval=`, wenn das Fahrzeug dort laut `CanBeBuiltAt` gebaut
  werden darf. Das Original setzt es in das unfertige Gebäude, wo es feststeckt.
- Hat eine Waffenfabrik nach einer Ausfahrt ihr Tor geschlossen, sucht sie nach
  einem eigenen ruhenden Fahrzeug zwischen Tor und Ausfahrtzelle (`0x0044E260`).
  Für das dem Tor nächste öffnet sie das Tor erneut, es fährt an die Vorderkante
  der Halle, und sie sucht wieder. Im Original bleibt ein Panzer, der vor dem
  Öffnen des Tors weggeschickt wird, in der Fabrik und befolgt keinen Befehl mehr.
  Mit Phobos kommt er heraus, aber dieser erste Befehl geht verloren. Bekommt er
  genau in dem Frame einen Befehl, in dem die Fabrik nachsieht, wartet er auf die
  nächste Ausfahrt.
  Ein Chrono Miner bleibt weiterhin in der Fabrik: Sein Antrieb meldet immer ein
  Ziel, deshalb gilt er der Fabrik nicht als feststeckend.
- Bleibt das ausfahrende Fahrzeug stehen, solange es noch an die Fabrik gebunden
  ist, räumt sie die Zelle vor dem Tor erneut und schickt es weiter
  (`0x0044E202`). Das Original wartet bei offenem Tor.
- Die Fabrik räumt die Zelle vor ihrem Tor nur für ein Fahrzeug, das gleich
  darüberfährt (`0x0044955D`): nicht mehr, wenn dieses weggeschickt wurde, und
  nicht für einen Typ mit `JumpJet=yes` und `BalloonHover=yes`.

Ein feststeckendes Fahrzeug, das zu einem Reparaturdepot oder einer Raffinerie
geschickt wird, verbindet sich mit diesem Gebäude und lehnt die Verbindung zur
Fabrik ab. Wie in Phobos öffnet und schließt die Fabrik dann immer wieder ihr Tor
und liefert nichts aus, bis das Fahrzeug einen Bewegungsbefehl bekommt.

Im [RA2-Modus](ra2-mode.md) bringt die Regel bei `0x0044E202` das Fahrzeug nicht
in Fahrt: Dort lässt eine Fabrik ihr Fahrzeug nur zur Zelle eine weiter außen.

Wird eine Fabrik beim Öffnen des Tors erobert, gehört das Fahrzeug darin weiter
dem früheren Besitzer, und Phobos lässt es dort.

VERA20K hält die erste Regel in `sim/production/production_queue.rs` und die
anderen in `sim/world/techno_ai/building_missions.rs`.
[Spielfehler des Originals beheben](original-bug-fixes.md) hat eigene
Korrekturen für unfertige und eroberte Waffenfabriken. Ist beides an, behält eine
unfertige Fabrik ihr Fahrzeug bis zur Fertigstellung und gibt es an keine andere
weiter.
