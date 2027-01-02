---
layout: default
title: "Optionale benutzerdefinierte Phobos-Erz-Spawner"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale benutzerdefinierte Phobos-Erz-Spawner

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion ist in jedem Build enthalten. Jeder `SpawnsTiberium.*`-Schlüssel auf einem `TerrainTypes`-Eintrag ist ein Phobos-Lesevorgang und schaltet den Phobos-Schalter dieser Partie ein. Bei ausgeschaltetem Schalter behält der Standard-Spawner seine Ausbreitung auf die eigene Zelle und die acht Nachbarn, seinen eigenen Ressourcentyp oder den Riparius-Fallback und Dichte 3. Bei eingeschaltetem Schalter nutzt der Spawner die folgenden Erweiterungsfelder.

In `rulesmd.ini`:

```ini
[TIBTRE01]                         ; TerrainType
SpawnsTiberium=yes                 ; boolean, the stock gate
SpawnsTiberium.Type=0              ; integer, [Tiberiums] list index
SpawnsTiberium.Range=1             ; integer
SpawnsTiberium.GrowthStage=3       ; integer or min,max
SpawnsTiberium.CellsPerAnim=1      ; integer or min,max
SpawnsTiberium.Particle=           ; ParticleType
```

`TerrainTypeExt::LoadFromINI` hängt an `TerrainTypeClass_LoadFromINI @ 0x0071E0A6`, dem Ende jedes `TerrainTypeClass::ReadINI @ 0x0071DEA0`-Durchlaufs, und jeder `Valueable`-Lesevorgang behält das Feld bei, das ihm zugewiesen wurde, wenn sein Schlüssel fehlt oder nicht geparst werden kann. Eine spätere Regel-, Modus- oder Kartenebene überschreibt daher nur die darin benannten Schlüssel. `GrowthStage=` und `CellsPerAnim=` sind `PartialVector2D<int>`: Der Leser scannt höchstens zwei durch Kommas getrennte ganze Zahlen und zeichnet auf, wie viele er erhalten hat, also ist `4,8` der inklusive Bereich `4..=8` und eine einwertige Schreibweise, ein umgekehrtes Paar oder ein Paar, dessen Enden gleich sind, ist ein fester Wert, der nichts zeichnet. Eine längere Liste ist kein Auswahlsatz – der dritte Wert und darüber hinaus werden nie gelesen.

Der Animationsmittelpunkt des Spawners (`TerrainClass_AI_Animated @ 0x0071C84D`) zeichnet `CellsPerAnim=`, ruft dann so oft `CellClass::SpreadTiberium @ 0x00483780` mit `force=1` auf und stoppt beim ersten Aufruf, der nichts hervorbringt. Zwei Phobos-Hooks ändern diesen Aufruf:

- `CellClass_SpreadTiberium_TiberiumType @ 0x00483811` ersetzt den Speicher `mov [esp+0x20],0`, den das Original nur erreicht, wenn die eigene Zelle des Spawners zu keinem `TiberiumClass` aufgelöst wird. `SpawnsTiberium.Type=` ersetzt daher den Original-Riparius-Fallback, und ein Spawner, der auf seinem eigenen Erz steht, verteilt dieses Erz immer noch: Der aufgelöste Index springt bei `0x004837FE`/`0x0048380F` am Speicher vorbei.
- `CellClass_SpreadTiberium_CellSpread @ 0x0048381D` ersetzt die sechs Bytes, die `TiberiumClass::Array`, `Random__RandomRanged @ 0x0065C7E0(0,7)` bei `0x00483839` und die Acht-Richtungs-Schleife laden. Es zeichnet einen Startindex über `AdjacentCellsInRange(Range)`, nimmt die erste Zelle, die `CanTiberiumGerminate @ 0x004838E0` zulässt, klemmt die gezeichnete Wachstumsstufe auf `0..=NumFrames-1` und übergibt sie als Betrag an `IncreaseTiberium @ 0x00487190`. Wie das Original gibt es das erste Platzierungsergebnis zurück und versucht es bei keinem anderen Nachbarn erneut. Eine Zelle, die der Spawner sofort gereift hat, wird auch über `RegisterForSpread @ 0x00722AF0` in die Spread-Warteschlange dieser Ressource aufgenommen, deren eigene Zulassung und Deduplizierung sie behält.

`Range` wird in vorzeichenlos konvertiert, bevor der Enumerator es auf 256 festlegt; Negative Werte wählen daher das begrenzte Maximum aus.

`AdjacentCellsInRange` läuft über YRpps `CellSpreadEnumerator`: Ein `Range=1`-Spawner durchsucht neun Zellen – zuerst die Mitte, dann Ring 1 mit den vertauschten Offsets 2 und 4 aus gamemds eigener CellSpread-Tabelle – und `Range=2` durchsucht die 21 Zellen dieser Tabelle. Die abgedeckte Menge ist dieselbe Scheibe, die ein `CellSpread=2`-Sprengkopf beschädigt; die Laufreihenfolge ist es nicht, daher wählen ein Phobos-Spawner und ein Original-Spawner bei demselben RNG-Zustand unterschiedliche Nachbarn. Die Mitte ist ein Kandidat, und `CanTiberiumGerminate` lehnt sie ab, wie es jede Zelle ablehnt, die ein lebender Spawner besetzt.

`SpawnsTiberium.Particle=` emittiert nach dieser Schleife ein Partikel am eigenen `Location` des Spawners, unabhängig davon, ob eine Zelle Erz akzeptiert hat oder nicht. Phobos ruft `ParticleSystemClass::SpawnParticle @ 0x0062E430` auf der globalen Ebene bei `0xA8ED78` auf, die `ScenarioSetup @ 0x00685040` mit der wörtlichen Instanz `GasCloudSys` füllt, sodass das Erzpartikel das eine gemeinsame System des Szenarios teilt und nicht ein zweites. `ValueableIdx<ParticleTypeClass>::Read` verwendet `FindIndex` und weist niemals zu: Eine erfolgreiche Suche ersetzt die Referenz; eine fehlgeschlagene Suche löscht es nur für `none` / `<none>` (`INIClass::IsBlank`) ohne Berücksichtigung der Groß-/Kleinschreibung. Ein unbekannter, nicht leerer Name behält den vorherigen. `INI_EX::ReadString` gibt Null für einen fehlenden oder leeren Wert zurück, sodass sich die Referenz nicht ändert.

## Kompatibilitätshinweise

- Ein `SpawnsTiberium.Type=` außerhalb von `[Tiberiums]` dereferenziert nativ einen Null-`TiberiumClass::Array`-Slot, wenn die Quelle kein Erz enthält und diesen Fallback benötigt. VERA keimt nicht, daher stößt der Spawner keine Zellen aus und breitet sich nicht weiter aus. Nur benutzerdefinierte Daten erreichen dies.

Die Erweiterungsfelder werden je Typ im Eigentümer des Regelprozesses aufbewahrt, geben den Simulationskonfigurations-Hash nur bei eingeschaltetem Phobos-Schalter ein und überschreiten die Speichergrenze mit den aufbewahrten Regeldatensätzen. Ein Speichervorgang zeichnet nun den Laufzeitschalter statt einer Build-Fähigkeit auf: Ältere Spielstände werden in das aktuelle Layout konvertiert; ein Spielstand mit ausgeschaltetem Schalter spielt den Original-Scan exakt nach, während ein eingeschalteter den benutzerdefinierten Spawner behält. Ein Phobos-Spawner wird daher nie versehentlich im Original-Scan erneut abgespielt.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
