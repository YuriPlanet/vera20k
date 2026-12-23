---
layout: default
title: "Gesteuerter MCV-Einsatz und Sichtbarkeit des Reichweitenrings"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Gesteuerter MCV-Einsatz und Sichtbarkeit des Reichweitenrings

Zwei unabhängige Phobos-Globals: eines erlaubt den Einsatz eines ferngesteuerten MCV, das andere bestimmt, welche Häuser den Waffenreichweitenring eines Gebäudes sehen.

## Gesteuerter MCV-Einsatz

```ini
[General]
AllowDeployControlledMCV=false       ; Boolean, Standard false
```

Mit `true` darf ein mental kontrollierter MCV in sein Bauhofgebäude eingesetzt werden, und ein kontrollierter Bauhof darf wieder zum MCV werden. Das Ersatzobjekt übernimmt den Controller, den Capture-Knoten des Controllers und den Capture-Ring. Der Besitzer bleibt das Haus des Controllers; beim Freigeben der Kontrolle kehrt das Objekt zum ursprünglichen Besitzer zurück.

Die ursprünglichen Prüfstellen sind `UnitClass::CanDeploySlashUnload @ 0x00700ED0`, `BuildingClass::CanUndeployMCV @ 0x00449C15`, `BuildingClass::IsControllable @ 0x0044F614`, `BuildingClass::CellClickedAction @ 0x00443770` und `BuildingClass::SetRallyPoint @ 0x00443AB0`. Phobos hakt `0x00700ED0`, `0x0044F614`, `0x00443770` und `0x00443AB0` in `Ext/Unit/Hooks.DeploysInto.cpp:9..16` ab; der Einsatz überträgt die Verbindung an `0x00739956` und `0x0044A03C`. VERA20K implementiert Zulassung und Übertragung direkt, ohne die Originalinstruktionen zu patchen.

Die Kontrolle wird in beide Richtungen übertragen:

- MCV zum Bauhof: Das neue Gebäude übernimmt die Verbindung, bevor der MCV entfernt wird.
- Bauhof zum MCV: Das neue Fahrzeug übernimmt die Verbindung, bevor der Bauhof entfernt wird.

Ein kontrolliertes Gebäude bleibt für alle anderen Zwecke kontrolliert; nur die Zulassung für Einsatz und Rückbau ändert sich.

> Ein neutraler MCV, der in einen Bauhof eingesetzt wird, erreicht weiterhin die ursprünglichen Besitzpfade, die ein spielbares Haus erwarten. Vergib in der Mod dem Kraftwerk, der Raffinerie und der Kriegsfabrik ein neutrales `Owner=`, bevor du einen solchen Einsatz erlaubst; VERA20K fügt für diese Originalkonfiguration keinen zusätzlichen Absturzschutz hinzu.

## Sichtbarkeit des Reichweitenrings

```ini
[AudioVisual]
RadialIndicatorVisibility=allies     ; owner/self, allies/ally, enemies/enemy, all
```

Der Standard ist `allies`. Der Schlüssel steuert den Waffenreichweitenring, den ein Gebäude bei Auswahl oder in der Platzierungsvorschau zeichnet.

- Das eigene Gebäude des aktuellen Spielers zeichnet seinen Ring immer.
- Der Ring eines anderen Hauses ist nur sichtbar, wenn der eingestellte Bereich die Beziehung dieses Hauses enthält: Verbündete, Feinde oder beides (`all`).
- `owner`/`self` beschränkt den Ring auf seinen Besitzer. Bei ausgeschaltetem Phobos ruft das Original `0x00456776` `HouseClass::IsHumanPlayer` auf, sodass im Mehrspieler jedes menschliche Haus weiterhin seinen eigenen Ring zeichnet.
- Ein Betrachter ohne aktuelles Haus ist der Beobachter und sieht jeden Ring, passend zu Phobos' `IsCurrentPlayerObserver`-Zweig.

Der Phobos-Hook `BuildingClass_DrawRadialIndicator_Visibility` liegt in `Misc/Hooks.UI.cpp` an `0x00456776`. Er behält den eigenen Ring des Besitzers und prüft die Beziehung des Betrachters zum Gebäudebesitzer. VERA20K besitzt die Abfrage in `app/presentation/radial_indicators.rs`; die Regel wird in `rules/ruleset/general.rs` gelesen. Ares-Ringe von Nicht-Gebäuden behalten ihre bisherige Nur-Besitzer-Prüfung und gehören nicht zu diesem Schlüssel.

Der gemeinsame `AffectedHouse`-Leser akzeptiert auch `neutral`, aber dieser Hook kennt nur die Zweiteilung Verbündete/Feinde; eine neutrale Beziehung wird wie `enemies` behandelt, passend zu Phobos' binärem `IsAlliedWith`-Test.

## Mehrspieler

`AllowDeployControlledMCV` ändert, welche Befehle ein Match zulässt. Ein aktivierter Schlüssel geht daher bei eingeschaltetem Phobos in die Simulationskonfigurations-Prüfsumme ein. Die Ring-Sichtbarkeit ist reine Darstellung und geht nicht ein.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: beide Felder und ihre Phobos-Leser; Standard `false` und `allies`.
- `sim/deploy.rs`: Zulassung von `CanDeploySlashUnload`.
- `sim/world/world_spawn.rs`: Zulassung des Bauhof-Rückbaus und beide Konvertierungspfade.
- `sim/capture_manager.rs`: `transfer_mind_control_on_deploy`, das den Controller-Knoten umhängt und den Ring auf das Ersatzobjekt verschiebt.
- `app/presentation/radial_indicators.rs`: die Beziehungsabfrage zwischen Betrachter und Besitzer.

## Restabweichungen

- Der Capture-Ring folgt dem Ersatzobjekt mit der Z-Anpassung für Gebäude bzw. Einheiten. Ein frisch erobertes Objekt würde außerdem seinen Angriffslinien-Timer neu starten; die Einsatzübertragung behält den bestehenden Knoten-Timer, weil dies eine durchgehende Kontrolle und keine neue Eroberung ist.
- Der Einsatz eines neutralen MCV bleibt wie oben unsicher; das ist eine Datenkonfiguration des Originalspiels und kein unterstützter VERA20K-Pfad.