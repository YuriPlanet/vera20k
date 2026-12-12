---
layout: default
title: "Optionaler Phobos-KI-Basisaufbau"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Schlüssel für den KI-Basisaufbau

Phobos `[AI]`-Schalter, die ändern, wie ein Computer-Haus seinen MCV einsetzt,
sein Basiszentrum neu setzt, eine Bauzentrale platziert und Mauern verbindet
(`Ext/Rules/Body.cpp`, `Ext/BuildingType/Hooks.Placing.cpp`). Retail-Daten
enthalten keinen davon, ein Retail-Spiel läuft also wie im Original.

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `AIAutoDeployMCV=` | ja | Bei `nein` lässt ein Haus mit eigener Bauzentrale seinen MCV in Guard, statt ihn einzusetzen (`UnitClass_Mission_Guard_AIAutoDeployMCV @ 0x740A11`, überspringt `0x740A50` bei `NumConYards > 0`); `ja` setzt wie im Original ein. |
| `AISetBaseCenter=` | ja | Bei `nein` setzt ein Haus mit mehr als einer Bauzentrale keine neue Mitte, führt `RefreshBuildOptionsAfterDeploy` nicht erneut aus und sammelt nicht neu (`UnitClass_TryToDeploy_AISetBaseCenter @ 0x739889`, überspringt `0x73992B` bei `NumConYards > 1`). |
| `AIBiasSpawnCell=` | nein | Bei `ja` setzt ein Haus mit mehr als einer Bauzentrale die Mitte auf die lebende Bauzentrale, die seinem Spawn-Wegpunkt am nächsten liegt (`HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`). Einzelspieler-Kampagnen ignorieren das; eine Bauzentrale weiter als 131072 im Quadrat lässt die Mitte unverändert. |
| `AIForbidConYard=` | nein | Bei `ja` platziert das Haus kein Gebäude mit `ConstructionYard=yes`: Ein bereits platzierter Bauzentralen-Knoten wird bei der Suche nach einem offenen Knoten abgelehnt (`0x42EB8E`), und der Bau schlägt fehl, wobei der Knoten als platziert ohne Versuche gilt (`0x4451F8`), der Plan läuft weiter. |
| `AINodeWallsOnly=` | nein | Bei `ja` verbindet ein Computer-Haus eine Mauer nur in eine Richtung, deren nächste Zelle (Ausgangszelle plus Richtungsschritt) ein Basisknoten desselben Mauer-Typs ist (`0x5885D1`, `0x5887C1`). |
| `AICleanWallNode=` | nein | Bei `ja` wird eine Mauer ohne Gebäude mit `ProtectWithWall=yes` in den acht Nachbarzellen abgelehnt, ihr Mauerknoten entfernt (`0x4451F8`, Fehlerpfad `0x4454E6`). |

Jeder Schlüssel ist eine Phobos-Eingabe: Ein Dokument mit einem davon schaltet
`[General] Phobos=` ein (siehe [der Phobos-Schalter](phobos.md)); weder
Startargument noch Build-Feature sind nötig. Alle sechs wirken nur bei
eingeschaltetem Schalter; ausgeschaltet werden sie gelesen, tun aber nichts.

## Hinweise

- `AISetBaseCenter=nein` überspringt den ganzen Block `0x7398D9..0x73992B`,
  einschließlich des `GatherWhenMCVDeploy=`-Hooks bei `0x739920`.
- `AIForbidConYard=ja` ist ein Gebäudeverhalten, kein Produktionsstopp: Der Bau
  kostet weiter Zeit, die folgenden Planschritte laufen weiter. Ein platzierter
  Bauzentralen-Knoten wird nur bei der Suche nach einem offenen Knoten
  abgelehnt, nicht bei der Suche nach einem bestimmten Gebäudetyp. In einer
  Kampagne gibt die Suche den Knoten zurück, bevor der Phobos-Test erreicht
  wird (`0x42EB76`); dort ändert der Schlüssel nur den Bau selbst.
- `AINodeWallsOnly=` prüft jede Richtung einzeln: Die nächste Zelle muss ein
  Mauerknoten sein, sonst entfällt die ganze Richtung.
- `AICleanWallNode=` prüft die acht Nachbarzellen auf beliebige Gebäude mit
  `ProtectWithWall=`; der Besitzer spielt keine Rolle.
- `AIBiasSpawnCell=` läuft erst nach Ablauf des Feindsuche-Timers. Es liest die
  beim Start aufgezeichnete Startplatz-Tabelle, die gespeichert und gehasht
  wird; ein geladenes Spiel zentriert daher weiterhin vom selben Start aus.

## Online-Spiel

Die Schlüssel stehen in der Regeln-INI, daher nennen der Mehrspieler-Regel-Digest
und sein `rules`-Dateiteil bereits die Datei und den geänderten `[AI]`-Abschnitt,
wenn zwei Spiele nicht übereinstimmen; eine eigene Einstellung gibt es nicht.
Ein Mod mit einem dieser Schlüssel spielt nur mit Spielen, die ihn lesen.
