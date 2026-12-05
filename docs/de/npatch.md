---
layout: default
title: "NPatch-Kompatibilität"
lang: de
---

# NPatch-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

NPatch ist ein seit Langem bestehender binärer Patch für Yuri's Revenge, der älter ist als die DLL-basierten Erweiterungen Ares und Phobos. VERA20K implementiert das unterstützte Verhalten in Rust. NPatch steckt in jedem Build und wird von den Daten eines Spiels eingeschaltet, wie Ares: `NPatch=yes` in den Rules-Ebenen, im gewählten Modus oder in der Karte schaltet die Erweiterung ein; ein einzelner Funktionsschlüssel schaltet nur diese Funktion ein. Die globalen Fehlerbehebungs-Ketten brauchen `NPatch=yes`.

```ini
[General]
NPatch=yes
```

`[General] NPatch=` ist der ausdrückliche Hauptschalter. `yes` schaltet jeden NPatch-Pfad ein, auch wenn kein NPatch-eigener Schlüssel vorhanden ist; `no` hält sie aus, auch wenn einer vorhanden ist; fehlt er, entscheiden die Schlüssel weiter unten. Der Schlüssel wird schlicht gelesen, sein bloßes Vorhandensein schaltet NPatch also nicht ein. Das Log nennt entweder diese Antwort oder den entscheidenden NPatch-eigenen Schlüssel.

„NPatch" benennt hier die Familie: CnCVKs ursprüngliches NPatch und seine SE-/AE-Ausgaben, LH_Mouses NPExt-Erweiterung von 2011 darauf und die aktuelle NPSE-2.0-Fortführung. NPExt ist neuer als das ursprüngliche NPatch, aber älter als NPSE 2.0 #359 (2026-07-07); `NPatch=yes` schaltet die implementierte Familie ein, nicht die Behauptung, jeder spätere NPSE-Build sei portiert.

Fehlerbehebungs-Ketten sind strenger: `RuleSet::npatch_fixes` ist nur mit `NPatch=yes` an. Ein einzelner NPatch-Schlüssel schaltet seine eigenen Funktionspfade ein (die Kabinenhaube, das KI-Warteschlangen- oder Build-Limit-Verhalten, das er benennt), nicht jede NPExt-Korrektur. `NPatch=no` oder ein fehlender Hauptschlüssel hält die Korrekturen aus, während ihre automatische Funktionserkennung weiterläuft.

Die Starteinstellung des Spielers, `[VERA] NPatch=Auto|On|Off` (Optionen → Spieloptionen → Erweiterungen), ist die stärkere äußere Antwort und gilt von einem Start zum nächsten. **On** spielt jede NPatch-Funktion und jede NPExt-Korrektur, `[General] NPatch=no` eingeschlossen; **Off** ignoriert den globalen Schalter und jeden Funktionsschlüssel; **Auto** behält die Datenantwort oben. Die verarbeiteten Regeln tragen die Einstellung, sodass ein Spielstand, eine Wiedergabe und jeder Teilnehmer dieselbe Antwort erreichen, und die wirksamen Schalter sind Teil der Netzwerkvereinbarung (`settings.npatch` und `settings.npatch_fixes`); der Start der geladenen Partie vergleicht außerdem die NPatch-Antwort, die eine Karte oder ein Modus ändern kann.

Ohne den globalen Schlüssel entscheidet `rules::npatch_switch` pro Spiel aus jedem Schlüssel, den nur ein NPatch-Leser findet (`VehicleParachute`, `DisableParallelAIQueues` oder dessen ext173-Name `DisableAIParallelProduction`, `EnableAIBuildLimitation`, ein `AIBuildLimit=` eines TechnoTyps, ein `AIPlanningCount=` eines BuildingTyps, `OverlayWalls`, `PlayableCountries`, `SideGateOne/Two`). Retail-Daten enthalten keinen davon, ein Retail-Spiel spielt also wie gamemd. Es gibt keine Build-Funktion: ein schlichtes `cargo run` trägt den Code, und ein Mod, der `NPatch=yes` oder NPatch-Schlüssel mitliefert, spielt NPatch.

Das ältere automatische Beispiel bleibt gültig:

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

Die Schlüssel, die die Verarbeitungspässe lesen, wandern mit den verarbeiteten Regeln (`ProcessedRulesLayers::npatch_inputs`), sodass ein Spielstand, eine Wiedergabe und jeder Teilnehmer dieselbe Antwort aus denselben Dateien entscheiden. Ein Spielstand, der vor dem Schalter geschrieben wurde, konvertiert mit leerer Leseliste und behält NPatch aus, wie diese Partien gespielt wurden ([Speicherkompatibilität](save-compatibility.md) listet jedes Layout).

## Funktionen

Die Funktionspfade stehen in [NPatch-Funktionen und NPExt-Korrekturen](npatch-features.md);
dieselbe Seite indexiert die NPExt-Fehlerbehebungs-Ketten nach Verhalten.

- `VehicleParachute=` wählt die Kabinenhaube für aus der Luft abgeworfene Nicht-Infanterie.
- `AIPlanningCount=`, `AIBuildLimit=`, `EnableAIBuildLimitation=` und
  `DisableParallelAIQueues=` decken KI-Planung, Produktionslimits und -warteschlangen ab.
- `[Sides]`, `SideGateOne/Two`, `OverlayWalls` und `PlayableCountries` decken zusätzliche Seiten ohne Ares ab.
- Die NPExt-Korrektur-Ketten sind nach Verhalten indexiert, von Rules-Lesevorgängen bis zur Szenariolebensdauer.

## Originalprojekt und Autoren

VERA20K implementiert das dokumentierte Verhalten in Rust. Es lädt `gamemd.exe` weder noch patcht es sie, und es verteilt keine NPatch-Binärdateien weiter.

NPatch (NewPatch) ist eine RockPatch-basierte YR-Plattform, die von **CnCVK (VK)**, einem ehemaligen RockPatch-Entwickler, erstellt wurde. Das Projekt hat mehrere Ausgaben:

- **NPatch 1.00** – die Originalversion, veröffentlicht von CnCVK.
- **NPatch Extended (NPExt)** – im Januar 2011 von **LH_Mouse** als Erweiterung von NPatch SE/AE veröffentlicht; das Handbuch ist NPExt #169 (2011) und dankt pd und CnCVK. Es ist neuer als das ursprüngliche NPatch, aber älter als NPSE 2.0. VERAs Legacy-Pfad `EnableAIBuildLimitation` zitiert den NPExt-Leser `ext173` (`0xC2D132`, Gate `0xC2CF67`).
- **NPatch Special Edition (NPSE)** – Installer #0020 auf CnCVKs NPatch-Downloadseite. Das Handbuch und das Änderungsprotokoll von **NPSE 2.0 #359** stammen von **lydjjlyd**; der letzte Eintrag ist auf den 2026-07-07 datiert.
- **NPatch Autumn Edition (NPAE)** – Installationsprogramm Nr. 0011 auf derselben Seite.

Das NPSE-2.0-Handbuch nennt seine Tester **我爱二次元**, **蓝天白云fd**, **好人先昇**, **行少** und **凌敏SHOS**. Dieses Handbuch und seine Veröffentlichung sind die Quelle für die oben genannten `0xC3xxxx`-Adressen.

简体中文：[Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md)。

<a id="cross-extension-compatibility"></a>
## Kompatibilität zwischen Erweiterungen

Ares, Phobos und NPatch sind orthogonal und mischbar. Ares und NPatch stecken in jedem Build, und die Daten eines Spiels schalten sie ein ([Ares](ares.md), `rules::npatch_switch`), ebenso wie den portierten Teil von Phobos; der Rest von Phobos ist noch nicht portiert, daher hat ihn kein Build ([Phobos](phobos.md)).

Jede implementierte Funktion muss weiterhin arbeiten, wenn Ares läuft oder die anderen Fähigkeiten einkompiliert sind. Eine Kette darf vom **eigenen** Zustand einer anderen Fähigkeit abhängen (zum Beispiel einem Phobos-Schlüssel, den nur ein Phobos-Typ liest), aber sie darf nicht annehmen, dass die anderen Funktionen fehlen, und sie darf keinen Zustand erneut besitzen, den eine andere Fähigkeit bereits besitzt. Wenn zwei Erweiterungen dieselbe native Stelle berühren, gewinnt eine von ihnen durch nativen Vorrang, und die andere behält ihren eigenen Eigentümer — die Phobos-Strahlungsaktivierung, die die Retail-Aktivierung ersetzt, wobei die Retail-Substitution für Builds ohne die Fähigkeit erhalten bleibt, ist das Muster, dem zu folgen ist.

Die Build-Fähigkeit wird pro Kombination aufgezeichnet: Ein Spielstand aus einer Kombination lässt sich nicht in einer anderen laden, sodass ein gemischter Build nie einen Spielstand liest, der von einem Build mit einer einzelnen Erweiterung geschrieben wurde. NPatch verließ diese Matrix, als es ein Schalter pro Spiel wurde: Jeder Build trägt es, und ein Spiel mit NPatch-Schlüsseln unterscheidet sich von einem Stock-Spiel durch seinen Rules-Digest, nicht durch den Build-Stempel. Ein Spielstand, der von einem Build mit noch vorhandener `npatch`-Funktion geschrieben wurde, nennt diese Fähigkeit und wird vom aktuellen Build abgelehnt, der die Abweichung benennt.
