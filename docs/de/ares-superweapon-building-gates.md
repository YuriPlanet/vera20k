---
layout: default
title: "Optionale Ares-Superwaffen-Bautore"
lang: de
---

# Optionale Ares-Superwaffen-Bautore <a id="optional-ares-superweapon-building-gates"></a>

[English](../ares-superweapon-building-gates.md) · [简体中文](../zh-CN/ares-superweapon-building-gates.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest und spielt diese Tasten in jedem Build ([Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

Ursprüngliche Implementierung von **baixiong443**, der die Verfügbarkeitslogik und die Regressionsszenarien ihrer früheren ra2-mono-Arbeit zuschreibt und diese Änderung unter VERAs GPLv3 beisteuert. Dieses Spender-Repository war während der Überprüfung nicht verfügbar. Seine Quelle und Geschichte wurden nicht unabhängig überprüft. Die Tore bestehen aus vorhandenen Superwaffentypen, einschließlich GenericWarhead.

```ini
[BlackWidowSpecial]
Type=SpyPlane
SW.AuxBuildings=GASCEA,GASCPF
SW.NegBuildings=GAMERC

[BlackWidowAlphaSpecial]
Type=SpyPlane
SW.AuxBuildings=GAMERC
```

Die normale Waffe benötigt entweder GASCEA oder GASCPF und ist nicht verfügbar, solange ihr Besitzer GAMERC hat. Die Alternative braucht GAMERC. Beide benötigen noch ein Gebäude, in dem sie ihr `SuperWeapon=` / `SuperWeapon2=` Stipendium bereitstellen können. Natives `AuxBuilding=` bleibt eine separate UND-Anforderung. Eine ausgelassene Erweiterungsliste behält ihren früheren Wert auf der Regelebene; `none` löscht es. Jede nicht leere erstellte Liste ersetzt die vorherige Liste und bindet nur BuildingTypes, die an diesem Lesepunkt registriert sind. Unbekannte Namen werden übersprungen und erstellen nie einen Typ. Eine spätere Typenregistrierung behebt nicht rückwirkend einen früheren Fehler.

## Herkunft und Anpassung des Hafens <a id="port-provenance-and-adaptation"></a>

Von Mitwirkenden gemeldete Quelldateien (für eine unabhängige Überprüfung nicht verfügbar):

- `src/Ra2.Logic/GameLogicManager.SuperweaponAvailability.cs`: `IsSuperweaponBlockedByMissingAuxBuildings` und `IsSuperweaponBlockedByNegativeBuildings`.
- `src/Ra2.Tests/GameLogicManagerTriggerSuperweaponTests.cs`: `UnitDeliverySuperweapon_AuxBuildings_BlockUseBeforeCostAndCharge` und `BlackWidowStructureBoundSuperweapons_FilterMutualExclusiveUpgradeState`.

Die ursprüngliche UnitDelivery-Nutzlast des Tests und die erweiterte `SuperWeapons`-Gebäudeliste werden hier nicht portiert: Synthetische PsychicReveal-Typen und die beiden vorhandenen Anbieter-Slots nutzen die gleiche Verfügbarkeits-/Gebührentransaktion und den gleichen gegenseitigen Ausschlussmechanismus ohne diese nicht implementierten Abhängigkeiten.

Der Mitwirkende beschreibt die C#-Quelle als Aufzählung fertiger/lebendiger Strukturen im Besitz. Diese Anpassung verwendet VERAs vorhandenes autorisierendes `HouseTracking::active_count` (derselbe Eigentümer wie natives `AuxBuilding`) und entspricht der eigenen und gegenwärtigen Abfrage von Ares. Es werden kein neuer Gebäudeindex, periodischer Weltscan, persistenter Verfügbarkeitscache oder Strom-/Online-Anforderungen eingeführt. Konstruierte Limbo-Objekte zählen nicht; Bei normalen Gebäuden auf der Karte ist dies der Fall, auch bei Gebäuden ohne Strom. Gebäudeverbesserungen sind keine unabhängigen Voraussetzungsgebäude.

Kompatibilitätsreferenz: [Ares availability documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/availability.html) und die Hilfs-/negativen Prädikate in [`SWTypeExt::ExtData::IsAvailable`](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Body.cpp). Diese legen die Tag-Bedeutung fest. Der Zeigervektorleser von Ares verwendet `Find`, nicht `FindOrAllocate` (`Utilities/TemplateDef.h` und `Utilities/Parser.h` beim Ares-Commit `4f1d929920aca31924c6cd4d3dfa849daa65252a`). Es wird keine C++-Implementierung importiert.

## Integration und Grenzen <a id="integration-and-boundaries"></a>

Das Prädikat für gemeinsam genutzte Gebäude speist die vorhandenen Gewährungs-/Widerrufs-/Halteausweise und die Erkennungs-EVA-Berechtigung des Anbieters ein. Die Platzierung von Gebäuden, die Schwebe/Entfernung und der Eigentümerwechsel werden durch den bestehenden Dirty-Tail-Eigentümer des Hauses fortgesetzt. Die Erweiterung lehnt außerdem letzte Feuerbefehle vor gepaarter Super-Mutation, Ladungsverbrauch, Starteffekten oder Verteidigungsalarmen ab und lehnt die KI-Zielsuche vor jedem Zielsuch-RNG ab. Dieser Befehls-Preflight ist eine explizite ra2-mono-Sicherheitsanpassung, auch für durch Auslöser gewährte Instanzen; es handelt sich nicht um einen Anspruch auf ausführbare Ares-Parität für erzwungene/skriptgesteuerte Starts. Trigger-Zuschüsse behalten die bestehenden unverlierbaren/einmaligen Flags und den Lebenszyklus der Seitenleiste von VERA bei.

Wenn die Erweiterung fehlt, werden diese neuen Befehls-/KI-Prüfungen übersprungen und es wird keine Erweiterungs-Hash-Eingabe hinzugefügt. Ansonsten bleibt das Verhalten der nativen Lagerbestände in Bezug auf Zündung, Ladung, Leistung und Anbieter unverändert. Aufgelöste Erweiterungslisten nehmen am Simulationskonfigurations-Hash teil und behalten die verarbeiteten Regeln bei; Die Verfügbarkeit selbst wird aus den wiederhergestellten Hauszahlen neu berechnet. Das Snapshot-Format wird von 438 auf 439 erweitert, da persistent verarbeitete Typdatensätze über ein neues optionales Feld verfügen. Ältere Binärdatensätze müssen zurückgewiesen werden und dürfen nicht stillschweigend mit dem neuen Positionslayout dekodiert werden.

Nicht enthalten: `SW.RequiredHouses`, `SW.ForbiddenHouses`, `SW.AllowPlayer`, `SW.AllowAI`, `SW.AlwaysGranted`, Schusslimits, Anbieter-Upgrades, UnitDelivery oder Änderungen an den vorhandenen Nutzlastimplementierungen und Gebäudeanimationen.

Fokussierte Regressionen sind in `sim::superweapon::building_requirements_tests`. Sie erfordern keine Einzelhandelsressourcen und üben die Verarbeitung von Produktionsregeln, Hausgewährung/-entzug, Besitz/Limbo, Befehlsabwicklung, KI-Preflight und Speichern/Laden aus. Sie stellen keine native Parität der ausführbaren Dateien, keinen vollständigen Pass oder einen Live-Spieltest in einem Ares-Mod her.
