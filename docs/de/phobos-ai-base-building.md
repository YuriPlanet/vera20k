# Schlüssel für den KI-Basisaufbau

Phobos `[AI]`-Schalter, die ändern, wie ein Computer-Haus seinen MCV einsetzt,
sein Basiszentrum neu setzt, eine Bauzentrale platziert und Mauern verbindet
(`Ext/Rules/Body.cpp`, `Ext/BuildingType/Hooks.Placing.cpp`). Retail-Daten
enthalten keinen davon, ein Retail-Spiel läuft also wie im Original.

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `AIAutoDeployMCV=` | ja | Ein Haus mit eigener Bauzentrale lässt seinen MCV in Guard, statt ihn einzusetzen (`UnitClass_Mission_Guard_AIAutoDeployMCV @ 0x740A11`, überspringt `0x740A50` bei `NumConYards > 0`). |
| `AISetBaseCenter=` | ja | Bei `nein` setzt ein Haus mit mehr als einer Bauzentrale keine neue Mitte, führt `RefreshBuildOptionsAfterDeploy` nicht erneut aus und sammelt nicht neu (`UnitClass_TryToDeploy_AISetBaseCenter @ 0x739889`, überspringt `0x73992B` bei `NumConYards > 1`). |
| `AIBiasSpawnCell=` | nein | Ein Haus mit mehr als einer Bauzentrale setzt die Mitte auf die lebende Bauzentrale, die seinem Spawn-Wegpunkt am nächsten liegt (`HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`). Einzelspieler-Kampagnen ignorieren das; eine Bauzentrale weiter als 131072 im Quadrat lässt die Mitte unverändert. |
| `AIForbidConYard=` | nein | Das Haus platziert kein Gebäude mit `ConstructionYard=yes`: Der Knoten gilt als platziert, ohne Versuche, und der Bau schlägt fehl (`0x42EB8E`, `0x4451F8`), der Plan läuft weiter. Ein Computer-Haus repariert seine Bauzentrale dann auch nicht mehr (der Auto-Reparatur-Start `0x004506B2` entfällt; der Verkauf bei knappem Guthaben läuft weiter). |
| `AINodeWallsOnly=` | nein | Ein Computer-Haus verbindet einen Mauerlauf nur von einer Zelle aus, die ein Basisknoten desselben Mauer-Typs ist (`0x5885D1`, `0x5887C1`). |
| `AICleanWallNode=` | nein | Eine Mauer ohne Gebäude mit `ProtectWithWall=yes` in den acht Nachbarzellen wird abgelehnt, ihr Mauerknoten entfernt (`0x4451F8`, Fehlerpfad `0x4454E6`). |

Jeder Schlüssel ist eine Phobos-Eingabe: Ein Dokument mit einem davon schaltet
`[General] Phobos=` ein (siehe [der Phobos-Schalter](phobos.md)); weder
Startargument noch Build-Feature sind nötig.

## Hinweise

- `AISetBaseCenter=nein` überspringt den ganzen Block `0x7398D9..0x73992B`,
  einschließlich des `GatherWhenMCVDeploy=`-Hooks bei `0x739920`.
- `AIForbidConYard=ja` ist ein Gebäudeverhalten, kein Produktionsstopp: Der Bau
  kostet weiter Zeit, die folgenden Planschritte laufen weiter.
- `AINodeWallsOnly=` begrenzt nur den Start eines Laufs: Sobald das Haus eine
  Füllzelle gesetzt hat, bleiben die übrigen Richtungen wie bisher zugelassen.
- `AICleanWallNode=` prüft die acht Nachbarzellen auf beliebige Gebäude mit
  `ProtectWithWall=`; der Besitzer spielt keine Rolle.
- `AIBiasSpawnCell=` liest den Startwegpunkt beim Szenariostart. Der Wegpunkt
  bleibt außerhalb des Spielstand-Layouts; ein fortgesetztes Spiel behält daher
  die gespeicherte Mitte, statt neu zu zentrieren.

## Online-Spiel

Die Schlüssel stehen in der Regeln-INI, daher nennen der Mehrspieler-Regel-Digest
und sein `rules`-Dateiteil bereits die Datei und den geänderten `[AI]`-Abschnitt,
wenn zwei Spiele nicht übereinstimmen; eine eigene Einstellung gibt es nicht.
Ein Mod mit einem dieser Schlüssel spielt nur mit Spielen, die ihn lesen.
