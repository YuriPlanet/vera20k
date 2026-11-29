---
layout: default
title: "Teamskript-Aktion 56: Chronoverschiebung zu einem Gebäude"
lang: de
---

# Teamskript-Aktion 56: Chronoverschiebung zu einem Gebäude <a id="team-script-action-56-chronoshift-to-a-building"></a>

[English](../script-action-56.md) · [简体中文](../zh-CN/script-action-56.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Die Aktion `56,<argument>` verwendet die Chronosphäre des Hauses des ausgewählten Anführers, um den Quellbereich auf ein ausgewähltes Gebäude zu verschieben. Das Gebäude ist das Ziel, nicht das Objekt, das teleportiert wird. Dies ist eine Vanilla-Aktion von Yuri's Revenge, kein Opcode nur für Ares. Es gewährt keine Superwaffe und umgeht keine gewöhnlichen Chronosphäreneffekte.

Das Argument hat den gleichen gepackten BuildingType-Index/Auswahlmodus wie die Aktionen 46 und 47. Die unteren 16 Bits wählen den registrierten BuildingType aus; Die oberen 16 Bits wählen die geringste Bedrohung (0), die höchste Bedrohung (1), die nächste (2) oder die am weitesten entfernte (3) aus. Beispielsweise wählt `0=56,131072` das nächstgelegene zugelassene Gebäude mit dem Registerindex 0 (`131072 = 2 << 16`) aus. Verwenden Sie den Index in der Registrierung des tatsächlichen Szenarios, keinen fest codierten Gebäudenamen oder eine Koordinate.

## Quelle und Anpassung <a id="source-and-adaptation"></a>

Dieser Beitrag adaptiert das frühere ra2-mono-Werk des Autors und wird unter VERAs GPLv3 eingereicht, ohne separaten Lizenzhinweis. Insbesondere:

- `AIScriptActionWiring.cs::QueryTeamSuperweaponProgress` stellt den gebäudespezifischen Zweig action-56 bereit: Verwenden Sie die Gebäudeeigenschaftsauswahl, keinen allgemeinen sichtbaren/bewaffneten Steinbruch-Scan, und behalten Sie das genaue Gebäudeziel bei.
- `TryResolveTeamSuperweaponSource` stellt dem ausgewählten Mitglied die Autorität des Repräsentantenhauses und die Quellenbeobachtung zur Verfügung. `GameLogicManager.TriggerTargetCells.cs` liefert die Grenze für Bereitschaft vor dem Ziel und Quelle/Ziel-Paar.
- `GameLogicManagerTriggerSuperweaponTests.cs::AiTeamChronosphereBuildingsAction_UsesOriginalBuildingSelectorAndPrimaryHouseLedger` liefert die Regression, bei der Teambesitzer, Anführerbesitzer und ein anderer Feind unterschiedlich sind und nur der aktuelle Feind des Anführers ausgewählt werden sollte.

Der ursprüngliche Helfer ist `TeamClass` Aktion 56 bei `0x006EFE60`, versandt bei `0x006E9DAE`. Es wählt einen Anführer aus, prüft die letzten Supers vom Typ 3 und 4, prüft Bereitschaft/Stärke, ruft `Find_Best_Target_Building @ 0x006EEBD0` an, feuert beide Stufen über `HouseClass::Fire_SW @ 0x004FAE50` ab, weist das genaue Gebäude als Missionsziel zu und beendet die Mission. Wenn die Quelle fast fertig ist, wartet sie; Kein geeignetes Ziel, fehlende Typen oder eine Quelle, die noch nicht fast fertig ist, wird ohne Start beendet.

VERA verwendet seine vorhandene Führungsabfrage, Hauseigene Supers, Gebäudeauswahl, Teamcenter (`TeamClass+0x34`), Koordinatenkonvertierung und Fire_SW wieder. Die Aktionen 56 und 57 teilen sich die gepaarte Feuer-/Bereitschaftsimplementierung. Lediglich ihre Zielauswahl unterscheidet sich. Aktion 57 behält seinen Steinbruch-Scan bei. Es werden keine C#-Welt, kein alternativer Superwaffenstatus, kein benutzerdefinierter Timer oder kein Speicherfeld eingeführt. Der gewöhnliche ScriptType-Reader und seine 50 nummerierten Steckplätze bleiben unverändert.

## Kompatibilitätsgrenze <a id="compatibility-boundary"></a>

- Bei der gemeinsamen Gebäudesuche bleiben die Haus-/Feind-/Allianz-/Passivregeln, die Entfernungs-/Bedrohungsbewertung und die Behandlung von Gleichstand bei Bauaufträgen erhalten. Aktion 56 fügt weder eine Waffe noch ein Nebeltor hinzu.
- Die native Typ-Wert-/Listenindex-Kopplung von Fire_SW und die bestehenden Super-Bereitschafts-/Chronosphere-Einschränkungen gelten weiterhin. Insbesondere lehnt der aktuelle Geldbesitzer `Money.Amount` ungleich Null bei zweistufigen Chronosphere-Typen ab; Diese Aktion umgeht diese Richtlinie nicht.
- Fehlende Teamzentren beenden das Ziel, ohne zu schießen, anstatt den ursprünglichen Null-Objekt-Fehler zu reproduzieren, wie in der bestehenden Aktion 57 von VERA.
- Autorisierte Rust-Regressionen üben Produktionsleser, VM-Versand, Zielauswahl, Ladung und Fire_SW aus. Es handelt sich nicht um Goldens in nativer Ausführung, um einen Spieltest für eine Einzelhandelskampagne oder um einen Spieltest in einem Ares-Mod.
