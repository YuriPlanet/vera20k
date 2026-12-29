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

Phobos holt auch Fahrzeuge aus einer Waffenfabrik an Land (`WeaponsFactory=yes`,
`Factory=UnitType`). Beide Regeln haben keinen Schlüssel und gelten, sobald
Phobos an ist.

- Eine Waffenfabrik im Aufbau lässt kein Fahrzeug heraus (`0x004444A0`). Ein
  fertiges Fahrzeug verlässt eine untätige Waffenfabrik desselben Typs oder
  wartet. Das Original setzt es in das unfertige Gebäude, wo es feststeckt.
- Alle 15 Frames sucht eine Waffenfabrik in Guard oder eine, die auf ihre freie
  Ausfahrt wartet, nach einem Fahrzeug, das nie herausgefahren ist
  (`0x00450248`). Steht ihr Funkkontakt still, wird er freigegeben. Sonst öffnet
  die Fabrik ihr Tor erneut für ein eigenes Fahrzeug auf der Ausfahrtzelle oder
  der Zelle östlich davon, und es fährt an die Vorderkante der Halle. Im Original
  bleibt ein Panzer, der vor dem Öffnen des Tors weggeschickt wird, in der Fabrik
  und befolgt keinen Befehl mehr. Ein noch an die Fabrik gebundenes Fahrzeug
  bleibt unberührt, etwa wenn sie beim Öffnen des Tors erobert wurde.

VERA20K hält die erste Regel in `sim/production/production_queue.rs` und die
zweite in `sim/production/factory_ai.rs`.
[Spielfehler des Originals beheben](original-bug-fixes.md) hat eigene
Korrekturen für unfertige und eroberte Waffenfabriken. Ist beides an, behält eine
unfertige Fabrik ihr Fahrzeug bis zur Fertigstellung und gibt es an keine andere
weiter.
